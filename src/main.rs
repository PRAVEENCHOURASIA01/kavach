use kavach::approval::{self, Approved, Keys, Lock, Status};
use kavach::ast::Project;
use kavach::saved::{Attempts, MAX_ATTEMPTS, Saved};
use kavach::project::{self, LoadError};
use kavach::report::{Checked, Report, diff, problems_json};
use kavach::ast::{Expr, Problem};
use kavach::interp;
use kavach::{parser, types};
use kavach::wasm::{Ending, Program};
use kavach::{check, solver};
use std::io::{BufRead, BufReader, IsTerminal, Write};
use std::path::Path;
use std::process::ExitCode;
use std::time::Instant;

mod mcp;

const HELP: &str = "\
Kavach checks code against rules that a person approved.

  kavach check [folder]            check every function against its contract
  kavach check [folder] --json     the same, for an AI assistant to read
  kavach check [folder] --fresh    the same, without reusing saved results
  kavach approve [folder]          read and lock contracts (needs your passphrase)
  kavach review [folder]           review approvals, results and weak contracts
  kavach mcp [folder]              serve the language guide and checker over stdio
  kavach run <folder> <function> [inputs]
                                   run the compiled program, like
                                   kavach run examples/ship ship 5 3 1

A project is a folder of .kav files. Without a folder, `check`
and `approve` use this one.

`check` exits with 0 if everything passed, 1 if anything did not, and 2 if the
code could not be read. `run` exits with 1 if the function stopped with an
error or `requires` does not allow the inputs.
";

/// The three ways a command can end.
enum End {
    Passed,
    NotPassed,
    Error(String),
}

fn main() -> ExitCode {
    // Deeply nested code needs a deep stack; this only reserves address space.
    let work = std::thread::Builder::new().stack_size(512 << 20).spawn(command).expect("starting a thread");
    match work.join() {
        Ok(End::Passed) => ExitCode::from(0),
        Ok(End::NotPassed) => ExitCode::from(1),
        Ok(End::Error(message)) => {
            eprintln!("{message}");
            ExitCode::from(2)
        }
        // The panic message is already on screen. A crash is never a pass.
        Err(_) => {
            eprintln!("Kavach crashed. Nothing was checked. Please report this.");
            ExitCode::from(2)
        }
    }
}

fn command() -> End {
    let args: Vec<String> = std::env::args().skip(1).collect();
    // Inputs can start with `-`, so `run` reads its own words.
    if args.first().is_some_and(|a| a == "run") {
        return run_function(&args[1..]).unwrap_or_else(End::Error);
    }
    let (flags, words): (Vec<&str>, Vec<&str>) = args.iter().map(String::as_str).partition(|a| a.starts_with('-'));
    if flags.iter().any(|f| matches!(*f, "--help" | "-h")) || args.is_empty() {
        print!("{HELP}");
        return End::Passed;
    }
    if flags.contains(&"--version") {
        println!("kavach {}", env!("CARGO_PKG_VERSION"));
        return End::Passed;
    }
    let folder = Path::new(words.get(1).copied().unwrap_or("."));
    match (words.first().copied(), flags.as_slice()) {
        _ if words.len() > 2 => End::Error("Give one folder at most.\n\n".to_string() + HELP),
        (Some("check"), flags) if flags.iter().all(|f| matches!(*f, "--json" | "--fresh")) => {
            run_check(folder, flags.contains(&"--json"), flags.contains(&"--fresh"), false)
        }
        (Some("approve"), []) => run_approve(folder).unwrap_or_else(End::Error),
        (Some("review"), [] | ["--fresh"]) => run_check(folder, false, flags.contains(&"--fresh"), true),
        (Some("mcp"), []) => run_mcp(folder),
        _ => End::Error(format!("Kavach does not understand `{}`.\n\n{HELP}", args.join(" "))),
    }
}

fn load(folder: &Path, json: bool) -> Result<Project, End> {
    project::load(folder).map_err(|e| match e {
        LoadError::Folder(message) if json => {
            println!("{:#}", serde_json::json!({ "ok": false, "error": message }));
            End::Error(message)
        }
        LoadError::Folder(message) => End::Error(message),
        LoadError::Code(problems) => {
            if json {
                println!("{:#}", problems_json(&problems));
            } else {
                problems.iter().for_each(|p| println!("{p}\n"));
            }
            End::Error("Nothing was checked, because the code has mistakes.".into())
        }
    })
}

fn run_check(folder: &Path, json: bool, fresh: bool, review: bool) -> End {
    let start = Instant::now();
    let project = match load(folder, json) {
        Ok(project) => project,
        Err(end) => return end,
    };
    let report = match check_report(folder, &project, fresh, review, start) {
        Ok(report) => report,
        Err(e) => return End::Error(e),
    };
    if review {
        print!("{}", report.review(&project));
    } else if json {
        println!("{:#}", report.json());
    } else {
        print!("{}", report.text(std::io::stdout().is_terminal() && std::env::var_os("NO_COLOR").is_none()));
    }
    if report.ok() { End::Passed } else { End::NotPassed }
}

fn run_mcp(folder: &Path) -> End {
    let check = |fresh| {
        let start = Instant::now();
        match project::load(folder) {
            Ok(project) => match check_report(folder, &project, fresh, false, start) {
                Ok(report) => report.json(),
                Err(error) => serde_json::json!({"ok": false, "error": error}),
            },
            Err(LoadError::Code(problems)) => problems_json(&problems),
            Err(LoadError::Folder(error)) => serde_json::json!({"ok": false, "error": error}),
        }
    };
    match mcp::serve(check) {
        Ok(()) => End::Passed,
        Err(error) => End::Error(format!("MCP connection ended: {error}")),
    }
}

fn check_report(folder: &Path, project: &Project, fresh: bool, review: bool, start: Instant) -> Result<Report, String> {
    let keys = Keys::of_this_person()?;
    let lock = approval::read_lock(folder, &keys);
    let contracts = lock.contracts();
    let missing = approval::missing(&contracts, &project.functions).into_iter().map(|(n, a)| (n.clone(), a.clone())).collect();
    let mut saved = if fresh { Saved::fresh(folder) } else { Saved::open(folder) };
    let mut attempts = Attempts::open(folder);
    let skip = |f: &kavach::ast::Function| {
        if matches!(approval::status(&contracts, f), Status::Changed { .. }) {
            Some("its contract was changed without approval".into())
        } else if attempts.stopped(&f.name) {
            Some("the repair limit was reached; a person must allow more attempts".into())
        } else {
            None
        }
    };
    let results = check::check_all(project, skip, &mut saved);
    saved.save();
    let mut functions: Vec<Checked> = Vec::new();
    for (f, results) in project.functions.iter().cloned().zip(results) {
        if !review { attempts.record(&f, &results); }
        functions.push(Checked { status: approval::status(&contracts, &f), attempts: attempts.failed(&f.name), results, function: f });
    }
    if !review { attempts.save(); }
    // In the order a person reads them, not the order they call each other.
    functions.sort_by(|a, b| (&a.function.file, a.function.pos.line).cmp(&(&b.function.file, b.function.pos.line)));
    let lock_problem = if let Lock::Untrusted(why) = lock { Some(why) } else { None };
    Ok(Report { functions, missing, lock_problem, key: keys.code(), time: start.elapsed() })
}

fn run_function(words: &[String]) -> Result<End, String> {
    let [folder, name, inputs @ ..] = words else {
        return Err("Give the folder, the function and its inputs, like `kavach run examples/ship ship 5 3 1`.".into());
    };
    let project = match load(Path::new(folder), false) {
        Ok(project) => project,
        Err(end) => return Ok(end),
    };
    let functions = &project.functions;
    let Some(f) = functions.iter().find(|f| f.name == *name) else {
        let names: Vec<&str> = functions.iter().map(|f| f.name.as_str()).collect();
        return Err(format!("There is no function `{name}` in `{folder}`. It has: {}.", names.join(", ")));
    };
    let params: Vec<String> = f.params.iter().map(|p| format!("{}: {}", p.name, p.ty)).collect();
    let takes = if params.is_empty() { "no inputs".into() } else { params.join(", ") };
    if let Some(name) = &f.missing_code {
        return Err(format!("`{name}` has rules but no code yet, so there is nothing to run."));
    }
    if inputs.len() != f.params.len() {
        return Err(format!("`{name}` takes {takes}, but you gave {} input{}.", inputs.len(), if inputs.len() == 1 { "" } else { "s" }));
    }
    let mut args = Vec::new();
    for (p, text) in f.params.iter().zip(inputs) {
        let read = || {
            let mut value = parser::parse_value(text)?;
            types::check_value(&mut value, &p.ty)?;
            Ok::<Expr, Problem>(value)
        };
        let fail = |why: String| format!("`{text}` cannot be used for `{}: {}`. {why}", p.name, p.ty);
        let value = interp::value(&read().map_err(|p| fail(format!("{}.\n  fix: {}", p.message, p.fix)))?).map_err(|stop| fail(stop.reason))?;
        if !value.fits() {
            return Err(fail("It is too big or too small to store.".into()));
        }
        args.push(value);
    }
    for r in &f.requires {
        match interp::holds(f, &r.expr, &args, None) {
            Ok(true) => {}
            Ok(false) => {
                eprintln!("Not run: `{name}` does not allow these inputs, because it requires {r}");
                return Ok(End::NotPassed);
            }
            Err(stop) => {
                eprintln!("Not run: `requires {r}` cannot be worked out for these inputs: {}", stop.reason);
                return Ok(End::NotPassed);
            }
        }
    }
    match Program::new(&project).run(f, &args) {
        Ending::Returned(value) => {
            println!("{value}");
            Ok(End::Passed)
        }
        Ending::Stopped(kind, function, pos) => {
            eprintln!("`{function}` stopped at {}:{}: {kind}", project.get(&function).file, pos.line);
            Ok(End::NotPassed)
        }
        Ending::Broken(why) => Err(format!("{why}. That is a bug in Kavach; please report it.")),
    }
}

/// The person at the keyboard. This talks to the terminal itself, so approval
/// cannot be piped in from a file or another program's output.
struct Person {
    input: BufReader<std::fs::File>,
    output: std::fs::File,
}

impl Person {
    fn find() -> Result<Person, String> {
        let open = || Ok::<_, std::io::Error>(Person {
            input: BufReader::new(std::fs::File::open("/dev/tty")?),
            output: std::fs::OpenOptions::new().write(true).open("/dev/tty")?,
        });
        open().map_err(|_| "`kavach approve` needs a person at a terminal. An assistant cannot approve contracts.".into())
    }

    fn say(&mut self, text: &str) {
        let _ = writeln!(self.output, "{text}");
    }

    fn agrees(&mut self, question: &str) -> bool {
        let _ = write!(self.output, "{question} [y/N] ");
        let mut answer = String::new();
        let _ = self.input.read_line(&mut answer);
        matches!(answer.trim(), "y" | "Y" | "yes")
    }

    fn passphrase(&mut self, prompt: &str) -> Result<String, String> {
        rpassword::prompt_password(prompt).map_err(|e| format!("Could not read the passphrase: {e}"))
    }
}

fn run_approve(folder: &Path) -> Result<End, String> {
    let mut person = Person::find()?;
    let functions = match load(folder, false) {
        Ok(project) => project.functions,
        Err(end) => return Ok(end),
    };
    let keys = Keys::of_this_person()?;
    let lock = approval::read_lock(folder, &keys);
    if let Lock::Untrusted(why) = &lock {
        person.say(&format!("Earlier approvals are not trusted: {why}.\nEvery contract needs your approval again.\n"));
    }
    let mut contracts = lock.contracts();
    let mut decided = 0;

    for f in &functions {
        match approval::status(&contracts, f) {
            Status::Approved { .. } => continue,
            Status::New => person.say(&format!("NEW CONTRACT, {}:{}\n\n{}\n", f.file, f.pos.line, indent(&f.contract()))),
            Status::Changed { approved, now } => {
                person.say(&format!("CHANGED CONTRACT, {}:{}\n(- is what you approved, + is the change)\n\n{}\n", f.file, f.pos.line, indent(&diff(&approved, &now).join("\n"))));
            }
        }
        if f.ensures.is_empty() {
            person.say("Warning: this contract has no `ensures`, so it says nothing about the result.\n");
        }
        let audit = solver::audit(f);
        if audit.impossible {
            person.say("Warning: no input can satisfy these `requires`, so this contract checks nothing.\n");
        }
        for rule in audit.always_true {
            person.say(&format!("Warning: `{rule}` is always true in this contract.\n"));
        }
        if person.agrees(&format!("Approve `{}`?", f.name)) {
            contracts.insert(f.name.clone(), Approved { contract: f.contract(), approved_on: approval::today() });
            decided += 1;
        }
        person.say("");
    }
    let missing: Vec<(String, Approved)> = approval::missing(&contracts, &functions).into_iter().map(|(n, a)| (n.clone(), a.clone())).collect();
    for (name, approved) in missing {
        person.say(&format!("REMOVED FUNCTION\nYou approved this, and it is no longer in the code:\n\n{}\n", indent(&approved.contract)));
        if person.agrees(&format!("Remove the approval of `{name}`?")) {
            contracts.remove(&name);
            decided += 1;
        }
        person.say("");
    }
    // Resetting the repair limit also needs the person's approval key.
    let mut attempts = Attempts::open(folder);
    let mut allowed = false;
    for name in attempts.all_stopped() {
        if person.agrees(&format!("`{name}` failed {MAX_ATTEMPTS} times. Allow {MAX_ATTEMPTS} more attempts?")) {
            attempts.allow_more(&name);
            allowed = true;
        }
    }
    if decided == 0 && !allowed {
        person.say("Nothing was approved or changed.");
        return Ok(End::Passed);
    }

    let key = if keys.exist() {
        let code = keys.code().unwrap_or_else(|| "unreadable".into());
        let passphrase = person.passphrase(&format!("Passphrase for approval key {code}: "))?;
        keys.unlock(passphrase).map_err(|e| format!("{e}. Nothing was approved."))?
    } else {
        person.say(&format!(
            "This is your first approval, so choose a passphrase.\n\
             Never give it to an AI assistant: whoever knows it can approve contracts.\n\
             If you forget it, delete approval.key and approval.pub in `{}`, and approve everything again.\n",
            keys.folder().display()
        ));
        let first = person.passphrase("New passphrase (8 characters or more): ")?;
        if first.chars().count() < 8 {
            return Err("That is too short. Nothing was approved.".into());
        }
        if person.passphrase("The same passphrase again: ")? != first {
            return Err("Those were different. Nothing was approved.".into());
        }
        keys.create(first)?
    };
    if decided > 0 {
        approval::write_lock(folder, contracts, &key)?;
        person.say(&format!("\nLocked {decided} decision{} with approval key {}.", if decided == 1 { "" } else { "s" }, keys.code().unwrap_or_default()));
    }
    if allowed {
        attempts.save();
        person.say("Allowed more repair attempts.");
    }
    Ok(End::Passed)
}

fn indent(text: &str) -> String {
    text.lines().map(|l| format!("    {l}")).collect::<Vec<_>>().join("\n")
}

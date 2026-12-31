use kavach::approval::{self, Approved, Keys, Lock, Status};
use kavach::ast::Function;
use kavach::project::{self, LoadError};
use kavach::report::{Checked, Report, diff, problems_json};
use kavach::{check, solver};
use std::io::{BufRead, BufReader, IsTerminal, Write};
use std::path::Path;
use std::process::ExitCode;
use std::time::Instant;

const HELP: &str = "\
Kavach checks code against rules that a person approved.

  kavach check [folder]            check every function against its contract
  kavach check [folder] --json     the same, for an AI assistant to read
  kavach approve [folder]          read and lock contracts (needs your passphrase)

A project is a folder of .kav files. Without a folder, Kavach uses this one.

`check` exits with 0 if everything passed, 1 if anything did not, and 2 if the
code could not be read.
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
        (Some("check"), []) => run_check(folder, false),
        (Some("check"), ["--json"]) => run_check(folder, true),
        (Some("approve"), []) => run_approve(folder).unwrap_or_else(End::Error),
        (Some("run" | "review"), _) => End::Error("This command is planned, but it is not in this version yet.".into()),
        _ => End::Error(format!("Kavach does not understand `{}`.\n\n{HELP}", args.join(" "))),
    }
}

fn load(folder: &Path, json: bool) -> Result<Vec<Function>, End> {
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

fn run_check(folder: &Path, json: bool) -> End {
    let start = Instant::now();
    let functions = match load(folder, json) {
        Ok(functions) => functions,
        Err(end) => return end,
    };
    let keys = match Keys::of_this_person() {
        Ok(keys) => keys,
        Err(e) => return End::Error(e),
    };
    let lock = approval::read_lock(folder, &keys);
    let contracts = lock.contracts();
    let missing = approval::missing(&contracts, &functions).into_iter().map(|(n, a)| (n.clone(), a.clone())).collect();
    let functions = functions
        .into_iter()
        .map(|f| {
            let status = approval::status(&contracts, &f);
            let rules = if matches!(status, Status::Changed { .. }) {
                check::not_checked(&f, "its contract was changed without approval")
            } else {
                check::check(&f)
            };
            Checked { function: f, status, rules }
        })
        .collect();
    let lock_problem = if let Lock::Untrusted(why) = lock { Some(why) } else { None };
    let report = Report { functions, missing, lock_problem, key: keys.code(), time: start.elapsed() };
    if json {
        println!("{:#}", report.json());
    } else {
        print!("{}", report.text(std::io::stdout().is_terminal() && std::env::var_os("NO_COLOR").is_none()));
    }
    if report.ok() { End::Passed } else { End::NotPassed }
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
        Ok(functions) => functions,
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
        if solver::requires_impossible(f) {
            person.say("Warning: no input can satisfy these `requires`, so this contract checks nothing.\n");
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
    if decided == 0 {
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
    approval::write_lock(folder, contracts, &key)?;
    person.say(&format!("\nLocked {decided} decision{} with approval key {}.", if decided == 1 { "" } else { "s" }, keys.code().unwrap_or_default()));
    Ok(End::Passed)
}

fn indent(text: &str) -> String {
    text.lines().map(|l| format!("    {l}")).collect::<Vec<_>>().join("\n")
}

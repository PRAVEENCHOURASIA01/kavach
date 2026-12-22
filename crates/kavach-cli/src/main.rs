use kavach_check::approval::{
    Ledger, add_grants, describe_list, parse_permission, write_atomically,
};
use kavach_check::project::{LOCK_FILE, check_project, parse_lock, read_package, render_lock};
use kavach_check::{check_file, parse_manifest};
use kavach_syntax::format::{FormatError, format_source};
use std::process::ExitCode;

mod review;

const USAGE: &str = "usage:
  kavach --version | --help
  kavach check [--json] <file.kv>   (reads kavach.toml from the same directory; runs the examples)
  kavach fmt [--check] <file.kv>...
  kavach build <file.kv> [-o <out.wasm>]
  kavach run [--seed <n>] <file.kv>
  kavach explain <code>
  kavach review [--base <git-rev> | --base-file <old.kv>] [--timeout <seconds>] [--markdown] <file.kv>
                                       (what a change can touch and which promises hold)
  kavach lock [--check] [dir]          (hash dependencies into kavach.lock)
  kavach approve [dir]                 (review and approve a project's permissions for kavach-mcp)
  kavach grant <dir> <permission>...   (add permissions such as 'fs.read(\"./data\")' and approve them)

exit codes of `kavach run`: 0 ok, 1 main returned Err, 2 trap, 3 runtime refused to start,
4 the program does not check, 64 usage error
";

fn read(path: &str) -> Result<String, ExitCode> {
    std::fs::read_to_string(path).map_err(|e| {
        eprintln!("kavach: cannot read {path}: {e}");
        ExitCode::from(2)
    })
}

fn check(args: &[String]) -> ExitCode {
    let json = args.iter().any(|a| a == "--json");
    let files: Vec<&String> = args.iter().filter(|a| !a.starts_with("--")).collect();
    if files.len() != 1 {
        eprintln!("{USAGE}");
        return ExitCode::from(2);
    }
    let path = files[0];
    let source = match read(path) {
        Ok(s) => s,
        Err(code) => return code,
    };
    let dir = std::path::Path::new(path)
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(std::path::Path::new("."));
    let manifest_path = dir.join("kavach.toml");
    let manifest_name = manifest_path.display().to_string();
    let manifest_text = std::fs::read_to_string(&manifest_path).ok();
    let has_deps = manifest_text
        .as_deref()
        .and_then(|t| parse_manifest(t).ok())
        .is_some_and(|m| !m.dependencies.is_empty());
    let mut reports = if has_deps {
        let text = manifest_text.clone().unwrap_or_default();
        match check_project(dir, path, &source, &manifest_name, &text) {
            Ok(_) => Vec::new(),
            Err(r) => r,
        }
    } else {
        check_file(path, &source, &manifest_name, manifest_text.as_deref())
    };
    if reports.is_empty()
        && let Some(text) = &manifest_text
        && let Ok(project) = check_project(dir, path, &source, &manifest_name, text)
    {
        reports = kavach_interp::promise_reports(&project.program, &project.checked, path, &source);
    }
    if json {
        for r in &reports {
            println!("{}", r.to_json());
        }
    } else {
        for r in &reports {
            eprint!("{}", r.render());
            eprintln!();
        }
        if reports.is_empty() {
            eprintln!("{path}: ok");
        } else {
            eprintln!(
                "{path}: {} error{}",
                reports.len(),
                if reports.len() == 1 { "" } else { "s" }
            );
        }
    }
    if reports.is_empty() {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(1)
    }
}

struct Compiled {
    wasm: Vec<u8>,
    manifest: kavach_perm::Manifest,
    root: std::path::PathBuf,
}

fn compile(path: &str) -> Result<Compiled, ExitCode> {
    let source = read(path).map_err(|_| ExitCode::from(64))?;
    let root = std::path::Path::new(path)
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(std::path::Path::new("."))
        .to_path_buf();
    let manifest_path = root.join("kavach.toml");
    let manifest_name = manifest_path.display().to_string();
    let text = std::fs::read_to_string(&manifest_path).map_err(|_| {
        eprintln!(
            "error[E0401]: {manifest_name} not found: every program needs a kavach.toml next to it"
        );
        ExitCode::from(4)
    })?;
    let manifest = parse_manifest(&text).map_err(|errs| {
        for d in &errs {
            eprint!("{}", d.render(&manifest_name, &text));
            eprintln!();
        }
        ExitCode::from(4)
    })?;
    let project =
        check_project(&root, path, &source, &manifest_name, &text).map_err(|reports| {
            for r in &reports {
                eprint!("{}", r.render());
                eprintln!();
            }
            eprintln!(
                "{path}: {} error{}; run `kavach check {path}`",
                reports.len(),
                if reports.len() == 1 { "" } else { "s" }
            );
            ExitCode::from(4)
        })?;
    let (program, checked) = (project.program, project.checked);
    let wasm = kavach_codegen::compile(&program, &checked).map_err(|e| {
        eprintln!("kavach: {e}");
        ExitCode::from(70)
    })?;
    Ok(Compiled {
        wasm,
        manifest,
        root,
    })
}

fn build(args: &[String]) -> ExitCode {
    let mut out = None;
    let mut files = Vec::new();
    let mut it = args.iter();
    while let Some(a) = it.next() {
        if a == "-o" {
            out = it.next().cloned();
        } else {
            files.push(a.clone());
        }
    }
    if files.len() != 1 {
        eprintln!("{USAGE}");
        return ExitCode::from(64);
    }
    let compiled = match compile(&files[0]) {
        Ok(c) => c,
        Err(code) => return code,
    };
    let out = out.map(std::path::PathBuf::from).unwrap_or_else(|| {
        let home = std::env::var("HOME").unwrap_or_else(|_| ".".into());
        std::path::Path::new(&home)
            .join(".cache/kavach/build")
            .join(format!("{}.wasm", compiled.manifest.name))
    });
    if let Some(dir) = out.parent()
        && let Err(e) = std::fs::create_dir_all(dir)
    {
        eprintln!("kavach: cannot create {}: {e}", dir.display());
        return ExitCode::from(64);
    }
    if let Err(e) = std::fs::write(&out, &compiled.wasm) {
        eprintln!("kavach: cannot write {}: {e}", out.display());
        return ExitCode::from(64);
    }
    eprintln!("{}: {} bytes", out.display(), compiled.wasm.len());
    ExitCode::SUCCESS
}

fn run(args: &[String]) -> ExitCode {
    let mut seed = None;
    let mut files = Vec::new();
    let mut it = args.iter();
    while let Some(a) = it.next() {
        if a == "--seed" {
            match it.next().and_then(|s| s.parse::<u64>().ok()) {
                Some(n) => seed = Some(n),
                None => {
                    eprintln!("{USAGE}");
                    return ExitCode::from(64);
                }
            }
        } else {
            files.push(a.clone());
        }
    }
    if files.len() != 1 {
        eprintln!("{USAGE}");
        return ExitCode::from(64);
    }
    let compiled = match compile(&files[0]) {
        Ok(c) => c,
        Err(code) => return code,
    };
    let mut opts = kavach_run::Options::new(&compiled.root);
    opts.seed = seed;
    if let Some(path) = std::env::var_os("KAVACH_TRACE") {
        match std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
        {
            Ok(f) => opts.trace = Some(Box::new(f)),
            Err(e) => {
                eprintln!("kavach: cannot open KAVACH_TRACE file: {e}");
                return ExitCode::from(64);
            }
        }
    }
    let outcome = kavach_run::run(&compiled.wasm, &compiled.manifest, opts);
    if let Some(m) = outcome.message() {
        eprintln!("{m}");
    }
    ExitCode::from(outcome.exit_code() as u8)
}

fn fmt(args: &[String]) -> ExitCode {
    let check_only = args.iter().any(|a| a == "--check");
    let files: Vec<&String> = args.iter().filter(|a| !a.starts_with("--")).collect();
    if files.is_empty() {
        eprintln!("{USAGE}");
        return ExitCode::from(2);
    }
    let mut failed = false;
    for path in files {
        let source = match read(path) {
            Ok(s) => s,
            Err(code) => return code,
        };
        match format_source(&source) {
            Ok(formatted) if formatted == source => {}
            Ok(formatted) => {
                if check_only {
                    eprintln!("{path}: not canonically formatted");
                    failed = true;
                } else if let Err(e) = std::fs::write(path, formatted) {
                    eprintln!("kavach: cannot write {path}: {e}");
                    return ExitCode::from(2);
                }
            }
            Err(FormatError::Syntax(diags)) => {
                for d in &diags {
                    eprint!("{}", d.render(path, &source));
                    eprintln!();
                }
                eprintln!("{path}: cannot format a file with syntax errors");
                failed = true;
            }
        }
    }
    if failed {
        ExitCode::from(1)
    } else {
        ExitCode::SUCCESS
    }
}

fn explain(args: &[String]) -> ExitCode {
    let Some(code) = args.first() else {
        eprintln!("{USAGE}");
        return ExitCode::from(2);
    };
    match kavach_check::explain::explain(code) {
        Some(text) => {
            println!("{text}");
            ExitCode::SUCCESS
        }
        None => {
            eprintln!("kavach: unknown diagnostic code {code}");
            ExitCode::from(2)
        }
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some((cmd, rest)) = args.split_first() else {
        eprintln!("{USAGE}");
        return ExitCode::from(2);
    };
    match cmd.as_str() {
        "-V" | "--version" => {
            println!("kavach {}", env!("CARGO_PKG_VERSION"));
            ExitCode::SUCCESS
        }
        "-h" | "--help" => {
            print!("{USAGE}");
            ExitCode::SUCCESS
        }
        "check" => check(rest),
        "fmt" => fmt(rest),
        "explain" => explain(rest),
        "build" => build(rest),
        "run" => run(rest),
        "lock" => lock(rest),
        "approve" => approve(rest),
        "grant" => grant(rest),
        "review" => review_cmd(rest),
        _ => {
            eprintln!("{USAGE}");
            ExitCode::from(2)
        }
    }
}

fn lock(args: &[String]) -> ExitCode {
    let verify = args.iter().any(|a| a == "--check");
    let dirs: Vec<&String> = args.iter().filter(|a| !a.starts_with("--")).collect();
    if dirs.len() > 1 {
        eprintln!("{USAGE}");
        return ExitCode::from(64);
    }
    let dir = std::path::Path::new(dirs.first().map(|s| s.as_str()).unwrap_or("."));
    let manifest_name = dir.join("kavach.toml").display().to_string();
    let text = match read(&manifest_name) {
        Ok(t) => t,
        Err(code) => return code,
    };
    let manifest = match parse_manifest(&text) {
        Ok(m) => m,
        Err(errs) => {
            for d in &errs {
                eprint!("{}", d.render(&manifest_name, &text));
                eprintln!();
            }
            return ExitCode::from(1);
        }
    };
    let mut packages = Vec::new();
    for dep in &manifest.dependencies {
        match read_package(dir, &dep.name, &dep.path) {
            Ok(p) => packages.push(p),
            Err(e) => {
                eprintln!("kavach: {e}");
                return ExitCode::from(1);
            }
        }
    }
    let lock_path = dir.join(LOCK_FILE);
    let rendered = render_lock(&packages);
    if verify {
        let current = std::fs::read_to_string(&lock_path).unwrap_or_default();
        let ok = parse_lock(&current).is_ok() && current == rendered;
        eprintln!(
            "{}: {}",
            lock_path.display(),
            if ok {
                "up to date"
            } else {
                "out of date; run `kavach lock`"
            }
        );
        return if ok {
            ExitCode::SUCCESS
        } else {
            ExitCode::from(1)
        };
    }
    for p in &packages {
        let pm = parse_manifest(&p.manifest_text).map(|m| {
            m.grants
                .iter()
                .map(|g| g.to_string())
                .collect::<Vec<_>>()
                .join(", ")
        });
        eprintln!(
            "locked {} ({}) sha256 {}\n  package permissions: {}",
            p.name,
            p.path,
            p.hash,
            pm.unwrap_or_else(|_| "invalid manifest".into())
        );
    }
    if let Err(e) = std::fs::write(&lock_path, rendered) {
        eprintln!("kavach: cannot write {}: {e}", lock_path.display());
        return ExitCode::from(1);
    }
    ExitCode::SUCCESS
}

fn confirm(question: &str) -> Result<bool, ExitCode> {
    use std::io::IsTerminal;
    if !std::io::stdin().is_terminal() {
        eprintln!(
            "kavach: approving permissions needs a person at a terminal; run this command yourself"
        );
        return Err(ExitCode::from(1));
    }
    eprint!("{question} [y/N] ");
    let mut line = String::new();
    std::io::stdin()
        .read_line(&mut line)
        .map_err(|_| ExitCode::from(1))?;
    Ok(matches!(line.trim(), "y" | "Y" | "yes" | "Yes" | "YES"))
}

struct Project {
    dir: std::path::PathBuf,
    text: String,
    manifest: kavach_perm::Manifest,
}

fn load_project(dir: &str) -> Result<Project, ExitCode> {
    let dir = std::fs::canonicalize(dir).map_err(|e| {
        eprintln!("kavach: {dir}: {e}");
        ExitCode::from(1)
    })?;
    let name = dir.join("kavach.toml").display().to_string();
    let text = read(&name)?;
    let manifest = parse_manifest(&text).map_err(|errs| {
        for d in &errs {
            eprint!("{}", d.render(&name, &text));
            eprintln!();
        }
        ExitCode::from(1)
    })?;
    Ok(Project {
        dir,
        text,
        manifest,
    })
}

fn approve(args: &[String]) -> ExitCode {
    if args.len() > 1 {
        eprintln!("{USAGE}");
        return ExitCode::from(64);
    }
    let p = match load_project(args.first().map(|s| s.as_str()).unwrap_or(".")) {
        Ok(p) => p,
        Err(code) => return code,
    };
    let ledger = Ledger::default_location();
    eprintln!(
        "Programs run by kavach-mcp in {} would be able to:\n{}",
        p.dir.display(),
        describe_list(&p.manifest.grants, Some(&p.dir))
    );
    for d in &p.manifest.dependencies {
        eprintln!("  using package `{}` from {}", d.name, d.path);
    }
    if ledger.is_approved(&p.dir, &p.text) {
        eprintln!("These permissions are already approved.");
        return ExitCode::SUCCESS;
    }
    match confirm("Approve these permissions?") {
        Ok(true) => match ledger.approve(&p.dir, &p.text) {
            Ok(()) => {
                eprintln!("Approved. Recorded in {}", ledger.file().display());
                ExitCode::SUCCESS
            }
            Err(e) => {
                eprintln!("kavach: could not record the approval: {e}");
                ExitCode::from(1)
            }
        },
        Ok(false) => {
            eprintln!("Not approved.");
            ExitCode::from(1)
        }
        Err(code) => code,
    }
}

fn grant(args: &[String]) -> ExitCode {
    if args.len() < 2 {
        eprintln!("{USAGE}");
        return ExitCode::from(64);
    }
    let mut wanted = Vec::new();
    for a in &args[1..] {
        match parse_permission(a) {
            Ok(p) => wanted.push(p),
            Err(e) => {
                eprintln!("kavach: {e}");
                return ExitCode::from(64);
            }
        }
    }
    let p = match load_project(&args[0]) {
        Ok(p) => p,
        Err(code) => return code,
    };
    let ledger = Ledger::default_location();
    let new = kavach_perm::missing(&wanted, &p.manifest.grants);
    if new.is_empty() {
        eprintln!("Already granted in {}/kavach.toml.", p.dir.display());
        if !ledger.is_approved(&p.dir, &p.text) {
            eprintln!(
                "The file is not approved yet; run `kavach approve {}`.",
                p.dir.display()
            );
        }
        return ExitCode::SUCCESS;
    }
    eprintln!(
        "New permissions for programs in {}:\n{}\nAlready in kavach.toml{}:\n{}",
        p.dir.display(),
        describe_list(&new, Some(&p.dir)),
        if ledger.is_approved(&p.dir, &p.text) {
            ""
        } else {
            " (not approved yet)"
        },
        describe_list(&p.manifest.grants, Some(&p.dir))
    );
    match confirm("Grant the new permissions and approve all of the above?") {
        Ok(true) => {}
        Ok(false) => {
            eprintln!("Nothing was changed.");
            return ExitCode::from(1);
        }
        Err(code) => return code,
    }
    let text = match add_grants(&p.text, &new) {
        Ok(t) => t,
        Err(e) => {
            eprintln!("kavach: {e}");
            return ExitCode::from(1);
        }
    };
    let path = p.dir.join("kavach.toml");
    if let Err(e) = write_atomically(&path, &text).and_then(|_| ledger.approve(&p.dir, &text)) {
        eprintln!("kavach: could not update {}: {e}", path.display());
        return ExitCode::from(1);
    }
    eprintln!("Granted and approved.");
    ExitCode::SUCCESS
}

fn git_show(dir: &std::path::Path, rev: &str, name: &str) -> Result<Option<String>, String> {
    let git = |args: &[&str]| {
        std::process::Command::new("git")
            .arg("-C")
            .arg(dir)
            .args(args)
            .stdin(std::process::Stdio::null())
            .output()
    };
    let known = git(&[
        "rev-parse",
        "--verify",
        "--quiet",
        &format!("{rev}^{{commit}}"),
    ])
    .map_err(|e| format!("cannot run git: {e}"))?;
    if !known.status.success() {
        return Err(format!("`{rev}` is not a commit in this git repository"));
    }
    let out =
        git(&["show", &format!("{rev}:./{name}")]).map_err(|e| format!("cannot run git: {e}"))?;
    if !out.status.success() {
        return Ok(None);
    }
    String::from_utf8(out.stdout)
        .map(Some)
        .map_err(|_| format!("{name} at {rev} is not UTF-8"))
}

fn review_cmd(args: &[String]) -> ExitCode {
    let mut base_rev = None;
    let mut base_file = None;
    let mut timeout = 10;
    let mut markdown = false;
    let mut files = Vec::new();
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--base" => base_rev = it.next().cloned(),
            "--base-file" => base_file = it.next().cloned(),
            "--markdown" => markdown = true,
            "--timeout" => match it.next().and_then(|t| t.parse::<u64>().ok()) {
                Some(t) if t > 0 => timeout = t,
                _ => {
                    eprintln!("{USAGE}");
                    return ExitCode::from(64);
                }
            },
            _ => files.push(a.clone()),
        }
    }
    if files.len() != 1 || (base_rev.is_some() && base_file.is_some()) {
        eprintln!("{USAGE}");
        return ExitCode::from(64);
    }
    let path = &files[0];
    let source = match read(path) {
        Ok(s) => s,
        Err(_) => return ExitCode::from(64),
    };
    let p = std::path::Path::new(path);
    let dir = p
        .parent()
        .filter(|d| !d.as_os_str().is_empty())
        .unwrap_or(std::path::Path::new("."));
    let file_name = p.file_name().and_then(|n| n.to_str()).unwrap_or(path);
    let current = review::Side {
        source,
        manifest_text: std::fs::read_to_string(dir.join("kavach.toml")).ok(),
    };
    let base = if let Some(rev) = base_rev {
        let side = git_show(dir, &rev, file_name).and_then(|src| {
            Ok(review::Side {
                source: src.unwrap_or_default(),
                manifest_text: git_show(dir, &rev, "kavach.toml")?,
            })
        });
        match side {
            Ok(s) => Some((rev, s)),
            Err(e) => {
                eprintln!("kavach: {e}");
                return ExitCode::from(64);
            }
        }
    } else if let Some(f) = base_file {
        let source = match read(&f) {
            Ok(s) => s,
            Err(_) => return ExitCode::from(64),
        };
        let bdir = std::path::Path::new(&f)
            .parent()
            .filter(|d| !d.as_os_str().is_empty())
            .unwrap_or(std::path::Path::new("."));
        Some((
            f.clone(),
            review::Side {
                source,
                manifest_text: std::fs::read_to_string(bdir.join("kavach.toml")).ok(),
            },
        ))
    } else {
        None
    };
    let ledger = Ledger::default_location();
    let input = review::Input {
        dir,
        file: path,
        current,
        base,
        ledger: &ledger,
        timeout: std::time::Duration::from_secs(timeout),
    };
    let r = review::review(&input);
    if markdown {
        print!("{}", review::markdown(&r));
    } else {
        print!("{}", review::text(&r));
    }
    if r.ok {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(1)
    }
}

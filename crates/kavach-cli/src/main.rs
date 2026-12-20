use kavach_check::{check_with_manifest, parse_manifest};
use kavach_syntax::format::{FormatError, format_source};
use kavach_syntax::{Code, Diagnostic, Span};
use std::process::ExitCode;

const USAGE: &str = "usage:
  kavach check [--json] <file.kv>   (reads kavach.toml from the same directory)
  kavach fmt [--check] <file.kv>...
  kavach build <file.kv> [-o <out.wasm>]
  kavach run [--seed <n>] <file.kv>
  kavach explain <code>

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
    let mut reports: Vec<(Diagnostic, String, String)> = Vec::new();
    match std::fs::read_to_string(&manifest_path) {
        Err(_) => reports.push((
            Diagnostic::new(
                Code::E0401,
                Span::new(0, 0),
                format!("{manifest_name} not found: every program needs a kavach.toml next to it"),
            )
            .with_suggestion("ask the reviewer for a kavach.toml that grants the permissions this program may use"),
            path.to_string(),
            source.clone(),
        )),
        Ok(text) => match parse_manifest(&text) {
            Err(errs) => {
                for d in errs {
                    reports.push((d, manifest_name.clone(), text.clone()));
                }
            }
            Ok(m) => {
                for d in check_with_manifest(&source, &m) {
                    reports.push((d, path.to_string(), source.clone()));
                }
            }
        },
    }
    if json {
        for (d, file, text) in &reports {
            println!("{}", d.to_json(file, text));
        }
    } else {
        for (d, file, text) in &reports {
            eprint!("{}", d.render(file, text));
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
    let parsed = kavach_syntax::parse(&source);
    let mut diags = parsed.diagnostics.clone();
    let checked = if diags.is_empty() {
        let c = kavach_check::check_program_with(&parsed.program, Some(&manifest));
        diags = c.diagnostics.clone();
        Some(c)
    } else {
        None
    };
    if !diags.is_empty() {
        for d in &diags {
            eprint!("{}", d.render(path, &source));
            eprintln!();
        }
        eprintln!(
            "{path}: {} error{}; run `kavach check {path}`",
            diags.len(),
            if diags.len() == 1 { "" } else { "s" }
        );
        return Err(ExitCode::from(4));
    }
    let checked = checked.expect("checked");
    let wasm = kavach_codegen::compile(&parsed.program, &checked).map_err(|e| {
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
        "check" => check(rest),
        "fmt" => fmt(rest),
        "explain" => explain(rest),
        "build" => build(rest),
        "run" => run(rest),
        _ => {
            eprintln!("{USAGE}");
            ExitCode::from(2)
        }
    }
}

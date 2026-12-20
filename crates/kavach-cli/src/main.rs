use kavach_check::check_source;
use kavach_syntax::format::{FormatError, format_source};
use std::process::ExitCode;

const USAGE: &str = "usage:
  kavach check [--json] <file.kv>
  kavach fmt [--check] <file.kv>...
  kavach build <file.kv>      (Phase 3)
  kavach run <file.kv>        (Phase 3)
  kavach explain <code>";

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
    let diags = check_source(&source);
    if json {
        for d in &diags {
            println!("{}", d.to_json(path, &source));
        }
    } else {
        for d in &diags {
            eprint!("{}", d.render(path, &source));
            eprintln!();
        }
        if diags.is_empty() {
            eprintln!("{path}: ok");
        } else {
            eprintln!(
                "{path}: {} error{}",
                diags.len(),
                if diags.len() == 1 { "" } else { "s" }
            );
        }
    }
    if diags.is_empty() {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(1)
    }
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
        "build" | "run" => {
            eprintln!("kavach {cmd}: not implemented yet (Phase 3)");
            ExitCode::from(2)
        }
        _ => {
            eprintln!("{USAGE}");
            ExitCode::from(2)
        }
    }
}

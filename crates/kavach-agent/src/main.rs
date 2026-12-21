use kavach_agent::ollama::{self, Endpoint};
use kavach_agent::prompt;
use kavach_agent::*;
use std::path::PathBuf;
use std::process::ExitCode;

const USAGE: &str = "usage:
  kavach-agent --version | --help
  kavach-agent solve --model ollama:<name> --task <task.md> --manifest <kavach.toml>
                     [--max-attempts N] [--seed N] [--runs-dir DIR] [--out FILE]
  kavach-agent reference [--model ollama:<name>]

solve exit codes: 0 kavach check passed, 1 gave up after N attempts,
  3 model host is not on this machine, 5 the model asks for permissions that need approval,
  64 usage, 65 bad task or manifest, 69 Ollama unavailable, 70 kavach.toml changed during the run.
Ollama is reached at OLLAMA_HOST (default 127.0.0.1:11434); only loopback addresses are accepted.
Attempts are logged to --runs-dir (default ~/.cache/kavach/runs/<id>/).";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("solve") => ExitCode::from(solve_cmd(&args[1..])),
        Some("reference") => ExitCode::from(reference_cmd(&args[1..])),
        Some("-V" | "--version") => {
            println!("kavach-agent {}", env!("CARGO_PKG_VERSION"));
            ExitCode::SUCCESS
        }
        Some("-h" | "--help") => {
            println!("{USAGE}");
            ExitCode::SUCCESS
        }
        _ => {
            eprintln!("{USAGE}");
            ExitCode::from(EXIT_USAGE)
        }
    }
}

fn flags(args: &[String], allowed: &[&str]) -> Result<Vec<(String, String)>, String> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < args.len() {
        let name = &args[i];
        if !allowed.contains(&name.as_str()) {
            return Err(format!("unknown argument {name:?}"));
        }
        let value = args.get(i + 1).ok_or(format!("{name} needs a value"))?;
        if out.iter().any(|(n, _): &(String, String)| n == name) {
            return Err(format!("{name} given twice"));
        }
        out.push((name.clone(), value.clone()));
        i += 2;
    }
    Ok(out)
}

fn get<'a>(f: &'a [(String, String)], name: &str) -> Option<&'a str> {
    f.iter().find(|(n, _)| n == name).map(|(_, v)| v.as_str())
}

fn usage(msg: &str) -> u8 {
    eprintln!("kavach-agent: {msg}\n\n{USAGE}");
    EXIT_USAGE
}

fn endpoint() -> Result<Endpoint, u8> {
    Endpoint::from_env().map_err(|e| {
        eprintln!("kavach-agent: {e}");
        EXIT_REFUSED_HOST
    })
}

fn solve_cmd(args: &[String]) -> u8 {
    let f = match flags(
        args,
        &[
            "--model",
            "--task",
            "--manifest",
            "--max-attempts",
            "--seed",
            "--runs-dir",
            "--out",
        ],
    ) {
        Ok(f) => f,
        Err(e) => return usage(&e),
    };
    let (Some(model), Some(task), Some(manifest)) =
        (get(&f, "--model"), get(&f, "--task"), get(&f, "--manifest"))
    else {
        return usage("--model, --task and --manifest are required");
    };
    let model = match parse_model(model) {
        Ok(m) => m,
        Err(e) => return usage(&e),
    };
    let max_attempts = match get(&f, "--max-attempts").map(str::parse::<u32>) {
        None => 5,
        Some(Ok(n)) if (1..=50).contains(&n) => n,
        _ => return usage("--max-attempts must be between 1 and 50"),
    };
    let seed = match get(&f, "--seed").map(str::parse::<u64>) {
        None => 0,
        Some(Ok(n)) => n,
        Some(Err(_)) => return usage("--seed must be a non-negative integer"),
    };
    let endpoint = match endpoint() {
        Ok(e) => e,
        Err(code) => return code,
    };
    let manifest = PathBuf::from(manifest);
    let out = get(&f, "--out").map(PathBuf::from);
    if let Some(o) = &out
        && o.file_name().is_some_and(|n| n == "kavach.toml")
    {
        return usage("--out may not be a kavach.toml; kavach-agent never writes manifests");
    }
    let config = Config {
        model,
        task: PathBuf::from(task),
        manifest,
        max_attempts,
        seed,
        runs_dir: get(&f, "--runs-dir")
            .map(PathBuf::from)
            .unwrap_or_else(default_runs_dir),
        out,
        endpoint,
    };
    let run = match solve(&config, &mut |line| eprintln!("{line}")) {
        Ok(r) => r,
        Err((code, msg)) => {
            eprintln!("kavach-agent: {msg}");
            return code;
        }
    };
    match &run.outcome {
        Outcome::Solved { program } => {
            println!(
                "solved in {} attempt{}: {}",
                run.attempts,
                if run.attempts == 1 { "" } else { "s" },
                program.display()
            );
            if let Some(o) = &config.out {
                println!("written to {}", o.display());
            }
        }
        Outcome::GaveUp => println!(
            "gave up after {} attempts; see {}",
            run.attempts,
            run.dir.display()
        ),
        Outcome::NeedsApproval {
            permissions,
            reason,
            source,
        } => {
            println!(
                "APPROVAL NEEDED: the model asks for permissions that kavach.toml does not grant."
            );
            println!("source: {source}");
            for p in permissions {
                if p.parsed.is_some() {
                    println!("  + {}", p.text);
                } else {
                    println!(
                        "  + {}   (not a valid permission; cannot be granted)",
                        p.text
                    );
                }
            }
            if !reason.is_empty() {
                println!("reason given: {reason}");
            }
            let lines = manifest_lines(permissions);
            println!();
            println!(
                "kavach-agent never edits kavach.toml. If you approve, add this yourself to [permissions] in {} and run again:",
                config.manifest.display()
            );
            for l in lines {
                println!("    {l}");
            }
            println!(
                "request saved to {}",
                run.dir.join("permission-request.json").display()
            );
        }
        Outcome::ModelUnavailable(e) => eprintln!("kavach-agent: {e}"),
        Outcome::ManifestChanged => eprintln!(
            "kavach-agent: {} changed during the run; the result is discarded",
            config.manifest.display()
        ),
    }
    run.outcome.exit_code()
}

fn reference_cmd(args: &[String]) -> u8 {
    let f = match flags(args, &["--model"]) {
        Ok(f) => f,
        Err(e) => return usage(&e),
    };
    let system = prompt::system_prompt();
    println!(
        "reference: {} bytes, {} words",
        prompt::REFERENCE.len(),
        prompt::REFERENCE.split_whitespace().count()
    );
    println!(
        "system prompt (reference + answer rules): {} bytes",
        system.len()
    );
    let Some(model) = get(&f, "--model") else {
        return 0;
    };
    let model = match parse_model(model) {
        Ok(m) => m,
        Err(e) => return usage(&e),
    };
    let endpoint = match endpoint() {
        Ok(e) => e,
        Err(code) => return code,
    };
    for (name, text) in [
        ("reference", prompt::REFERENCE.to_string()),
        ("system prompt", system),
    ] {
        match ollama::count_tokens(&endpoint, &model, &text) {
            Ok(n) => println!("{name}: {n} tokens ({model} tokenizer)"),
            Err(e) => {
                eprintln!("kavach-agent: {e}");
                return EXIT_MODEL_UNAVAILABLE;
            }
        }
    }
    0
}

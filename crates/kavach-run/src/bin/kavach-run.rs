use std::path::PathBuf;
use std::process::ExitCode;

const USAGE: &str =
    "usage: kavach-run <module.wasm> --manifest <kavach.toml> [--root <dir>] [--seed <n>]

The project root defaults to the directory that holds kavach.toml.
exit codes: 0 ok, 1 main returned Err, 2 trap, 3 refused to start, 64 usage error";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut module = None;
    let mut manifest = None;
    let mut root = None;
    let mut seed = None;
    let mut it = args.into_iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--manifest" => manifest = it.next(),
            "--root" => root = it.next(),
            "--seed" => seed = it.next().and_then(|s| s.parse::<u64>().ok()),
            _ if module.is_none() => module = Some(a),
            _ => {
                eprintln!("{USAGE}");
                return ExitCode::from(64);
            }
        }
    }
    let (Some(module), Some(manifest)) = (module, manifest) else {
        eprintln!("{USAGE}");
        return ExitCode::from(64);
    };
    let bytes = match std::fs::read(&module) {
        Ok(b) => b,
        Err(e) => {
            eprintln!("refused: cannot read {module}: {e}");
            return ExitCode::from(3);
        }
    };
    let text = match std::fs::read_to_string(&manifest) {
        Ok(t) => t,
        Err(e) => {
            eprintln!("refused: cannot read {manifest}: {e}");
            return ExitCode::from(3);
        }
    };
    let parsed = match kavach_perm::Manifest::parse(&text) {
        Ok(m) => m,
        Err(errs) => {
            for e in errs {
                eprintln!("refused: {manifest}: {}", e.message);
            }
            return ExitCode::from(3);
        }
    };
    let root = root.map(PathBuf::from).unwrap_or_else(|| {
        PathBuf::from(&manifest)
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("."))
    });
    let mut opts = kavach_run::Options::new(root);
    opts.seed = seed;
    let outcome = kavach_run::run(&bytes, &parsed, opts);
    if let Some(m) = outcome.message() {
        eprintln!("{m}");
    }
    ExitCode::from(outcome.exit_code() as u8)
}

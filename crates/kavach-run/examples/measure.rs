use kavach_perm::Manifest;
use kavach_run::{Options, Outcome, RT_WASM};
use std::path::Path;
use std::time::{Duration, Instant};

const PROGRAMS: [(&str, &str); 5] = [
    ("01-hello", ""),
    ("02-pure-math", ""),
    ("04-word-count", ""),
    ("13-higher-order", ""),
    ("15-recursion-effects", ""),
];

fn median(mut xs: Vec<Duration>) -> Duration {
    xs.sort();
    xs[xs.len() / 2]
}

fn ms(d: Duration) -> String {
    format!("{:.2}", d.as_secs_f64() * 1000.0)
}

fn main() {
    let started = Instant::now();
    let runs: usize = std::env::args()
        .nth(1)
        .and_then(|s| s.parse().ok())
        .unwrap_or(21);
    let examples = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/accept");
    println!(
        "rt.wasm: {} bytes, {runs} runs per program, medians",
        RT_WASM.len()
    );
    println!();
    println!(
        "| program | source bytes | program .wasm bytes | parse+check ms | codegen ms | load+run ms | outcome |"
    );
    println!("|---|---:|---:|---:|---:|---:|---|");
    let cold = Instant::now();
    let _ = kavach_run::rt_module_ready();
    let cold = cold.elapsed();
    for (name, _) in PROGRAMS {
        let dir = examples.join(name);
        let source = std::fs::read_to_string(dir.join("main.kv")).unwrap();
        let manifest =
            Manifest::parse(&std::fs::read_to_string(dir.join("kavach.toml")).unwrap()).unwrap();
        let mut front = Vec::new();
        let mut back = Vec::new();
        let mut exec = Vec::new();
        let mut wasm = Vec::new();
        let mut outcome = Outcome::Ok;
        for _ in 0..runs {
            let t = Instant::now();
            let parsed = kavach_syntax::parse(&source);
            let checked = kavach_check::check_program_with(&parsed.program, Some(&manifest));
            assert!(checked.diagnostics.is_empty());
            front.push(t.elapsed());
            let t = Instant::now();
            wasm = kavach_codegen::compile(&parsed.program, &checked).unwrap();
            back.push(t.elapsed());
            let mut opts = Options::new(&dir);
            opts.stdout = Box::new(std::io::sink());
            let t = Instant::now();
            outcome = kavach_run::run(&wasm, &manifest, opts);
            exec.push(t.elapsed());
        }
        println!(
            "| {name} | {} | {} | {} | {} | {} | {:?} |",
            source.len(),
            wasm.len(),
            ms(median(front)),
            ms(median(back)),
            ms(median(exec)),
            outcome
        );
    }
    println!();
    println!(
        "one-time runtime-library compile: {} ms; total {} ms",
        ms(cold),
        ms(started.elapsed())
    );
}

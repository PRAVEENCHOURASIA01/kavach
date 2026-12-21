use std::env;
use std::path::{Path, PathBuf};
use std::process::Command;

fn has_wasm_target(rustc: &[String]) -> bool {
    let out = Command::new(&rustc[0])
        .args(&rustc[1..])
        .args([
            "--print",
            "target-libdir",
            "--target",
            "wasm32-unknown-unknown",
        ])
        .output();
    match out {
        Ok(o) if o.status.success() => {
            let dir = String::from_utf8_lossy(&o.stdout).trim().to_string();
            Path::new(&dir).is_dir()
        }
        _ => false,
    }
}

fn find_rustc() -> Vec<String> {
    let mut candidates = Vec::new();
    if let Ok(r) = env::var("KAVACH_RT_RUSTC") {
        candidates.push(vec![r]);
    }
    if let Ok(r) = env::var("RUSTC") {
        candidates.push(vec![r]);
    }
    candidates.push(vec!["rustc".to_string()]);
    candidates.push(vec![
        "rustup".to_string(),
        "run".to_string(),
        "stable".to_string(),
        "rustc".to_string(),
    ]);
    for c in candidates {
        if has_wasm_target(&c) {
            return c;
        }
    }
    panic!(
        "no rustc with the wasm32-unknown-unknown target was found; install it with `rustup target add wasm32-unknown-unknown`"
    );
}

fn main() {
    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
    let src = std::fs::canonicalize(manifest_dir.join("../kavach-rt/rt.rs"))
        .expect("find the Kavach runtime library source");
    println!("cargo:rerun-if-changed={}", src.display());
    let remap = format!(
        "--remap-path-prefix={}=kavach-rt",
        src.parent().expect("source folder").display()
    );
    println!("cargo:rerun-if-env-changed=KAVACH_RT_RUSTC");
    let out = PathBuf::from(env::var("OUT_DIR").unwrap()).join("rt.wasm");
    let rustc = find_rustc();
    let status = Command::new(&rustc[0])
        .args(&rustc[1..])
        .env_remove("RUSTFLAGS")
        .env_remove("CARGO_ENCODED_RUSTFLAGS")
        .args([
            "--edition",
            "2024",
            "--crate-type",
            "cdylib",
            "--target",
            "wasm32-unknown-unknown",
            "-C",
            "opt-level=s",
            "-C",
            "panic=abort",
            "-C",
            "strip=debuginfo",
            "-C",
            "lto=fat",
            "-C",
            "codegen-units=1",
        ])
        .arg(&remap)
        .arg("-o")
        .arg(&out)
        .arg(&src)
        .status()
        .expect("run rustc for the Kavach runtime library");
    assert!(
        status.success(),
        "building the Kavach runtime library failed"
    );
}

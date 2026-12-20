#![allow(dead_code)]

use kavach_perm::Manifest;
use kavach_run::{Options, Outcome};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

#[derive(Clone, Default)]
pub struct SharedBuf(pub Arc<Mutex<Vec<u8>>>);

impl Write for SharedBuf {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(buf);
        Ok(buf.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl SharedBuf {
    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.0.lock().unwrap()).into_owned()
    }
}

pub fn compile(source: &str, manifest: &Manifest) -> Vec<u8> {
    let parsed = kavach_syntax::parse(source);
    assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
    let checked = kavach_check::check_program_with(&parsed.program, Some(manifest));
    assert!(
        checked.diagnostics.is_empty(),
        "{}",
        checked
            .diagnostics
            .iter()
            .map(|d| d.render("main.kv", source))
            .collect::<Vec<_>>()
            .join("\n")
    );
    kavach_codegen::compile(&parsed.program, &checked).expect("codegen")
}

pub fn manifest(perms: &str) -> Manifest {
    Manifest::parse(&format!(
        "[package]\nname = \"t\"\n\n[permissions]\n{perms}\n"
    ))
    .unwrap()
}

pub struct Run {
    pub outcome: Outcome,
    pub stdout: String,
}

pub fn options(root: &Path) -> (Options, SharedBuf) {
    let out = SharedBuf::default();
    let mut opts = Options::new(root);
    opts.stdout = Box::new(out.clone());
    opts.stdin = Box::new(std::io::Cursor::new(Vec::new()));
    opts.env = Vec::new();
    opts.seed = Some(7);
    (opts, out)
}

pub fn run_with(wasm: &[u8], m: &Manifest, root: &Path, f: impl FnOnce(&mut Options)) -> Run {
    let (mut opts, out) = options(root);
    f(&mut opts);
    let outcome = kavach_run::run(wasm, m, opts);
    Run {
        outcome,
        stdout: out.text(),
    }
}

pub fn scratch(name: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

pub fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_dir(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), target).unwrap();
        }
    }
}

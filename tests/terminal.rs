//! Runs terminal.py, which needs a real terminal that Rust cannot easily make.

#[test]
fn approving_through_a_terminal() {
    let script = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/terminal.py");
    let out = std::process::Command::new("python3").args([script, env!("CARGO_BIN_EXE_kavach")]).output().expect("this test needs python3");
    print!("{}", String::from_utf8_lossy(&out.stdout));
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
}

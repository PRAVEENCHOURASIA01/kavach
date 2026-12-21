use kavach_check::project::{LOCK_FILE, check_project, read_package, render_lock};
use std::path::{Path, PathBuf};

const LIB: &str = "fn shout(s: Str) -> Str {\n    str.upper(s)\n}\n\nfn load(p: Str) -> Result<Str, Error> needs fs.read(\"./data\") {\n    fs.read_text(p)\n}\n";
const MAIN: &str = "fn main() -> Result<Unit, Error> needs fs.read(\"./data\"), stdout {\n    let t = textutil.load(\"./data/a.txt\")?;\n    stdout.print(textutil.shout(t));\n    Ok(())\n}\n";
const APP: &str = "[package]\nname = \"app\"\n\n[permissions]\nfs_read = [\"./data\"]\nstdout = true\n\n[dependencies]\ntextutil = { path = \"./deps/textutil\" }\n";

fn project(name: &str, lib_manifest: &str, lib: &str, lock: bool) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("kavach-pkg-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("deps/textutil")).unwrap();
    std::fs::write(dir.join("deps/textutil/kavach.toml"), lib_manifest).unwrap();
    std::fs::write(dir.join("deps/textutil/lib.kv"), lib).unwrap();
    if lock {
        let p = read_package(&dir, "textutil", "./deps/textutil").unwrap();
        std::fs::write(dir.join(LOCK_FILE), render_lock(&[p])).unwrap();
    }
    dir
}

fn errors(dir: &Path, app: &str, main: &str) -> Vec<String> {
    match check_project(dir, "main.kv", main, "kavach.toml", app) {
        Ok(_) => Vec::new(),
        Err(r) => r
            .iter()
            .map(|r| {
                format!(
                    "{} {} {}",
                    r.file,
                    r.diagnostic.code.as_str(),
                    r.diagnostic.message
                )
            })
            .collect(),
    }
}

const LIB_TOML: &str = "[package]\nname = \"textutil\"\n\n[permissions]\nfs_read = [\"./data\"]\n";

#[test]
fn a_locked_package_checks() {
    let d = project("ok", LIB_TOML, LIB, true);
    assert_eq!(errors(&d, APP, MAIN), Vec::<String>::new());
}

#[test]
fn an_unlocked_package_is_refused() {
    let d = project("unlocked", LIB_TOML, LIB, false);
    let e = errors(&d, APP, MAIN);
    assert!(e.len() == 1 && e[0].contains("not in kavach.lock"), "{e:?}");
}

#[test]
fn a_changed_package_is_refused() {
    let d = project("changed", LIB_TOML, LIB, true);
    std::fs::write(
        d.join("deps/textutil/lib.kv"),
        format!("{LIB}\nfn extra() -> Int {{\n    1\n}}\n"),
    )
    .unwrap();
    let e = errors(&d, APP, MAIN);
    assert!(
        e.len() == 1 && e[0].contains("changed since it was locked"),
        "{e:?}"
    );
}

#[test]
fn a_package_cannot_exceed_its_own_permissions() {
    let lib = LIB.replace(
        "fs.read(\"./data\") {",
        "fs.read(\"./data\"), env.read(\"API_KEY\") {",
    );
    let d = project("ceiling", LIB_TOML, &lib, true);
    let e = errors(&d, APP, MAIN);
    assert!(
        !e.is_empty()
            && e.iter().all(|x| x.starts_with("deps/textutil/lib.kv")
                || x.starts_with("./deps/textutil/lib.kv")),
        "{e:?}"
    );
}

#[test]
fn the_app_must_grant_what_its_packages_use() {
    let d = project("grant", LIB_TOML, LIB, true);
    let app = APP.replace("fs_read = [\"./data\"]\n", "");
    let main = MAIN.replace("needs fs.read(\"./data\"), stdout", "needs stdout");
    let e = errors(&d, &app, &main);
    assert!(
        !e.is_empty() && e.iter().any(|x| x.starts_with("main.kv")),
        "{e:?}"
    );
}

#[test]
fn unknown_package_functions_are_named() {
    let d = project("unknown", LIB_TOML, LIB, true);
    let e = errors(&d, APP, &MAIN.replace("textutil.shout", "textutil.yell"));
    assert!(
        e.len() == 1 && e[0].contains("has no function `yell`"),
        "{e:?}"
    );
}

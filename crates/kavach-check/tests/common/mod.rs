use kavach_check::{check_with_manifest, parse_manifest};
use kavach_syntax::{Code, Diagnostic};

pub fn manifest(perms: &str) -> String {
    format!("[package]\nname = \"t\"\n\n[permissions]\n{perms}\n")
}

pub fn check(perms: &str, src: &str) -> Vec<Diagnostic> {
    let text = manifest(perms);
    match parse_manifest(&text) {
        Ok(m) => check_with_manifest(src, &m),
        Err(errs) => errs,
    }
}

pub fn summary(diags: &[Diagnostic]) -> Vec<(Code, Vec<String>)> {
    diags
        .iter()
        .map(|d| (d.code, d.missing_permissions.clone()))
        .collect()
}

pub fn render(diags: &[Diagnostic], src: &str) -> String {
    diags
        .iter()
        .map(|d| d.render("main.kv", src))
        .collect::<Vec<_>>()
        .join("\n")
}

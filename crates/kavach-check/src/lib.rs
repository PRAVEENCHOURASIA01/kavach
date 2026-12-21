pub mod approval;
pub mod builtins;
pub mod check;
pub mod exhaust;
pub mod explain;
pub mod project;
pub mod types;

use kavach_perm::{ErrorClass, Manifest};
use kavach_syntax::{Code, Diagnostic, Span, parse};

pub use check::{CheckResult, Env, FnSig, check_library, check_program, check_program_with};

pub fn check_source(source: &str) -> Vec<Diagnostic> {
    check(source, None)
}

pub fn check_with_manifest(source: &str, manifest: &Manifest) -> Vec<Diagnostic> {
    check(source, Some(manifest))
}

fn check(source: &str, manifest: Option<&Manifest>) -> Vec<Diagnostic> {
    let parsed = parse(source);
    if !parsed.diagnostics.is_empty() {
        return parsed.diagnostics;
    }
    check_program_with(&parsed.program, manifest).diagnostics
}

pub struct Report {
    pub diagnostic: Diagnostic,
    pub file: String,
    pub text: String,
}

impl Report {
    pub fn to_json(&self) -> String {
        self.diagnostic.to_json(&self.file, &self.text)
    }

    pub fn render(&self) -> String {
        self.diagnostic.render(&self.file, &self.text)
    }
}

pub fn check_file(
    file: &str,
    source: &str,
    manifest_name: &str,
    manifest_text: Option<&str>,
) -> Vec<Report> {
    let report = |diagnostic, file: &str, text: &str| Report {
        diagnostic,
        file: file.to_string(),
        text: text.to_string(),
    };
    match manifest_text {
        None => vec![report(
            Diagnostic::new(
                Code::E0401,
                Span::new(0, 0),
                format!("{manifest_name} not found: every program needs a kavach.toml next to it"),
            )
            .with_suggestion(
                "ask the reviewer for a kavach.toml that grants the permissions this program may use",
            ),
            file,
            source,
        )],
        Some(text) => match parse_manifest(text) {
            Err(errs) => errs
                .into_iter()
                .map(|d| report(d, manifest_name, text))
                .collect(),
            Ok(m) => check_with_manifest(source, &m)
                .into_iter()
                .map(|d| report(d, file, source))
                .collect(),
        },
    }
}

pub fn parse_manifest(text: &str) -> Result<Manifest, Vec<Diagnostic>> {
    Manifest::parse(text).map_err(|errors| {
        errors
            .into_iter()
            .map(|e| {
                let code = match e.class {
                    ErrorClass::NonCanonical => Code::E0309,
                    ErrorClass::EscapesRoot => Code::E0306,
                    ErrorClass::UnknownKind => Code::E0310,
                    ErrorClass::InvalidUrl => Code::E0312,
                    ErrorClass::InvalidManifest => Code::E0401,
                };
                let mut d = Diagnostic::new(code, Span::new(e.span.start, e.span.end), e.message);
                if let Some(s) = e.suggestion {
                    d = d.with_suggestion(s);
                }
                d
            })
            .collect()
    })
}

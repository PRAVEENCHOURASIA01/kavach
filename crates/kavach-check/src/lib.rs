pub mod builtins;
pub mod check;
pub mod exhaust;
pub mod explain;
pub mod types;

use kavach_perm::{ErrorClass, Manifest};
use kavach_syntax::{Code, Diagnostic, Span, parse};

pub use check::{CheckResult, Env, FnSig, check_program, check_program_with};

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

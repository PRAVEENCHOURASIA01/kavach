pub mod builtins;
pub mod check;
pub mod exhaust;
pub mod explain;
pub mod types;

use kavach_syntax::{Diagnostic, parse};

pub use check::{CheckResult, Env, FnSig, check_program};

pub fn check_source(source: &str) -> Vec<Diagnostic> {
    let parsed = parse(source);
    if !parsed.diagnostics.is_empty() {
        return parsed.diagnostics;
    }
    check_program(&parsed.program).diagnostics
}

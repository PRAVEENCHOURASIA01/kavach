#![allow(dead_code)]
pub mod random;

use kavach::ast::Function;
use kavach::check::{Outcome, RuleResult};
use kavach::interp::Value;
use kavach::wasm::Program;
use kavach::{check, parser, types};

/// Parse and type-check, or panic with the messages.
pub fn program(source: &str) -> Vec<Function> {
    let functions = parser::parse("test.kav", source).unwrap_or_else(|p| panic!("{p}\n{source}"));
    let problems = types::check(&functions);
    assert!(problems.is_empty(), "{}\n{source}", problems[0]);
    functions
}

pub fn function(source: &str) -> Function {
    program(source).remove(0)
}

/// The first message Kavach gives for a program with a mistake.
pub fn mistake(source: &str) -> String {
    match parser::parse("test.kav", source) {
        Err(p) => p.to_string(),
        Ok(functions) => types::check(&functions).first().unwrap_or_else(|| panic!("no mistake found in:\n{source}")).to_string(),
    }
}

pub fn results(source: &str) -> Vec<RuleResult> {
    let f = function(source);
    check::check(&f, &mut Program::new(std::slice::from_ref(&f))).rules
}

pub fn words(source: &str) -> Vec<&'static str> {
    results(source).iter().map(|r| word(&r.outcome)).collect()
}

pub fn word(o: &Outcome) -> &'static str {
    match o {
        Outcome::Proved => "proved",
        Outcome::Tested { .. } => "tested",
        Outcome::Failed(_) => "failed",
        Outcome::NotChecked { .. } => "not checked",
    }
}

pub fn int(n: i64) -> Value {
    Value::Int(n.into())
}

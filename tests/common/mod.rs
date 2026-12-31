#![allow(dead_code)]
pub mod random;

use kavach::ast::{Function, Project};
use kavach::check::{Outcome, Results, RuleResult};
use kavach::interp::{Returned, Stop, Value};
use kavach::wasm::Program;
use kavach::{check, interp, parser, types};

/// Parse and type-check, or panic with the messages.
pub fn project(source: &str) -> Project {
    let mut project = Project::default();
    parser::parse("test.kav", source, &mut project).unwrap_or_else(|p| panic!("{p}\n{source}"));
    let problems = types::check(&mut project);
    assert!(problems.is_empty(), "{}\n{source}", problems[0]);
    project
}

/// A project, used through the last function in its source.
pub struct One {
    pub project: Project,
    name: String,
}

impl std::ops::Deref for One {
    type Target = Function;
    fn deref(&self) -> &Function {
        self.project.get(&self.name)
    }
}

pub fn function(source: &str) -> One {
    let project = project(source);
    let name = project.functions.iter().max_by_key(|f| f.pos.line).unwrap().name.clone();
    One { project, name }
}

impl One {
    pub fn run(&self, args: &[Value]) -> Result<Returned, Stop> {
        interp::run(&self.project, self, args)
    }

    pub fn compiled(&self) -> Program {
        Program::new(&self.project)
    }

    pub fn check(&self) -> Results {
        self.check_compiled(&mut self.compiled())
    }

    pub fn check_compiled(&self, program: &mut Program) -> Results {
        check::check(&self.project, self, program)
    }
}

/// The first message Kavach gives for a program with a mistake.
pub fn mistake(source: &str) -> String {
    let mut project = Project::default();
    match parser::parse("test.kav", source, &mut project) {
        Err(p) => p.to_string(),
        Ok(()) => types::check(&mut project).first().unwrap_or_else(|| panic!("no mistake found in:\n{source}")).to_string(),
    }
}

pub fn results(source: &str) -> Vec<RuleResult> {
    function(source).check().rules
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

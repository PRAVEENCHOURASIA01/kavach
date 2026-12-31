//! Single-use worker interface. The worker owns one instance per submission.
use crate::ast::Project;
use crate::check::{self, Compiled, Outcome};
use crate::solver::{Answer, Answers};
use crate::{parser, types, wasm};
use std::cell::RefCell;
use std::fmt::Write;

thread_local! {
    static BUFFER: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
}

#[unsafe(no_mangle)]
pub extern "C" fn input(length: usize) -> *mut u8 {
    BUFFER.with_borrow_mut(|bytes| {
        bytes.resize(length, 0);
        bytes.as_mut_ptr()
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn verify() -> usize {
    BUFFER.with_borrow_mut(|bytes| {
        let source = std::str::from_utf8(bytes).expect("UTF-8 editor input");
        *bytes = run(source).into_bytes();
        bytes.len()
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn output() -> *const u8 {
    BUFFER.with_borrow(|bytes| bytes.as_ptr())
}

fn run(source: &str) -> String {
    let mut project = Project::default();
    if let Err(problem) = parser::parse("editor.kav", source, &mut project) {
        return format!("Not checked\n{problem}");
    }
    if let Some(problem) = types::check(&mut project).first() {
        return format!("Not checked\n{problem}");
    }
    if project.functions.is_empty() {
        return "Not checked\nWrite a function to check.".into();
    }
    let mut program = wasm::Program::new(&project);
    let mut results = Vec::new();
    for function in &project.functions {
        let unknown = Answer::Unknown("Z3 is unavailable in the browser".into());
        let answers = Answers {
            impossible: unknown.clone(),
            requires_clear: unknown.clone(),
            safe: unknown.clone(),
            ensures: vec![unknown; function.ensures.len()],
        };
        results.push(check::check_with(
            &project,
            function,
            &mut program,
            Some(&answers),
        ));
    }
    check::rely_on_called_functions(&project, &mut results);
    let rank = results.iter().map(check::Results::rank).min().unwrap();
    let mut report = String::from(["Failed", "Not checked", "Tested", "Proved"][usize::from(rank)]);
    for (function, result) in project.functions.iter().zip(results) {
        let _ = write!(report, "\n\n{}", function.name);
        for rule in result.rules {
            let _ = write!(report, "\n\n{}", rule.name);
            match rule.outcome {
                Outcome::Failed(failure) => {
                    let args = failure
                        .input
                        .iter()
                        .map(|(n, v)| format!("{n} = {v}"))
                        .collect::<Vec<_>>()
                        .join(", ");
                    let _ = write!(
                        report,
                        "\nFailed · {} line {}\nInput   {}\nExpected   {}\nActual   {}",
                        failure.function, failure.line, args, failure.expected, failure.actual
                    );
                }
                Outcome::Tested { inputs, .. } => {
                    let _ = write!(report, "\nTested · {inputs} inputs");
                }
                Outcome::NotChecked { why } => {
                    let _ = write!(report, "\nNot checked · {why}");
                }
                Outcome::Proved => unreachable!("browser checks use generated inputs"),
            }
        }
        report.push_str("\n\nCompiled WebAssembly");
        match result.compiled {
            Compiled::Same { inputs } => {
                let _ = write!(report, "\nTested · {inputs} matches");
            }
            Compiled::NotCompared { why } => {
                let _ = write!(report, "\nNot checked · {why}");
            }
            Compiled::Different {
                input,
                interpreter,
                compiled,
            } => {
                let _ = write!(
                    report,
                    "\nFailed · {input:?}\nInterpreter {interpreter}\nWebAssembly {compiled}"
                );
            }
        }
    }
    report
}

//! Kavach checks code against rules that a person approved.

pub mod approval;
pub mod ast;
pub mod check;
pub mod inputs;
pub mod interp;
pub mod lexer;
pub mod parser;
pub mod project;
pub mod report;
pub mod review;
pub mod saved;
pub mod solver;
pub mod types;
pub mod wasm;
mod wasm_values;

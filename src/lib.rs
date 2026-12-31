//! Kavach checks code against rules that a person approved.

#[cfg(not(target_arch = "wasm32"))]
pub mod approval;
pub mod ast;
pub mod check;
pub mod inputs;
pub mod interp;
pub mod lexer;
pub mod parser;
pub mod project;
#[cfg(not(target_arch = "wasm32"))]
pub mod report;
pub mod review;
#[cfg(not(target_arch = "wasm32"))]
pub mod saved;
pub mod solver;
pub mod types;
pub mod wasm;
mod wasm_values;

#[cfg(target_arch = "wasm32")]
mod browser;

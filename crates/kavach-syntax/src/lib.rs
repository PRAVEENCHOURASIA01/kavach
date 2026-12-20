pub mod ast;
pub mod diag;
pub mod doc;
pub mod format;
pub mod lexer;
pub mod parser;
pub mod span;

pub use diag::{Code, Diagnostic};
pub use parser::{Parsed, parse};
pub use span::{LineIndex, Span};

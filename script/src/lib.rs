#![cfg_attr(not(test), no_std)]

extern crate alloc;

mod ast;
mod compiler;
mod error;
mod lexer;
mod parser;
mod value;
mod vm;

pub use error::{Error, ErrorKind, Span};
pub use value::Value;
pub use vm::{Host, Interpreter, Limits, Outcome};

#[cfg(test)]
mod tests;

use alloc::string::String;
use core::fmt::{Display, Formatter};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Span {
    pub line: u32,
    pub col: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ErrorKind {
    Lex(String),
    Parse(String),
    Undefined(String),
    Type { expected: &'static str, found: &'static str },
    NotUnderstood { receiver: &'static str, selector: String },
    Arity { expected: usize, found: usize },
    DivisionByZero,
    Overflow,
    OutOfRange,
    DeadReturn,
    Limit(&'static str),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Error {
    pub kind: ErrorKind,
    pub span: Span,
}

impl Error {
    pub(crate) fn new(kind: ErrorKind, span: Span) -> Self {
        Self { kind, span }
    }
}

impl Display for Error {
    fn fmt(&self, f: &mut Formatter<'_>) -> core::fmt::Result {
        write!(f, "{}:{}: ", self.span.line, self.span.col)?;
        match &self.kind {
            ErrorKind::Lex(message) | ErrorKind::Parse(message) => write!(f, "{message}"),
            ErrorKind::Undefined(name) => write!(f, "undefined: {name}"),
            ErrorKind::Type { expected, found } => write!(f, "expected {expected}, found {found}"),
            ErrorKind::NotUnderstood { receiver, selector } => {
                write!(f, "{receiver} does not understand {selector}")
            }
            ErrorKind::Arity { expected, found } => {
                write!(f, "block takes {expected} arguments, given {found}")
            }
            ErrorKind::DivisionByZero => write!(f, "division by zero"),
            ErrorKind::Overflow => write!(f, "integer overflow"),
            ErrorKind::OutOfRange => write!(f, "out of range"),
            ErrorKind::DeadReturn => write!(f, "^ from a block whose method already returned"),
            ErrorKind::Limit(limit) => write!(f, "limit exceeded: {limit}"),
        }
    }
}

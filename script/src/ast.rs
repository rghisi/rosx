use crate::error::Span;
use alloc::boxed::Box;
use alloc::rc::Rc;
use alloc::vec::Vec;

#[derive(Debug)]
pub(crate) enum Literal {
    Null,
    Bool(bool),
    Int(i64),
    Str(Rc<str>),
}

#[derive(Debug)]
pub(crate) struct Message {
    pub(crate) selector: Rc<str>,
    pub(crate) arguments: Vec<Expr>,
    pub(crate) span: Span,
}

#[derive(Debug)]
pub(crate) enum Step {
    Send(Message),
    SafeSend(Message),
    Index(Message),
    OrElse(Box<Expr>, Span),
}

#[derive(Debug)]
pub(crate) enum Expr {
    Literal(Literal, Span),
    Variable(Rc<str>, Span),
    Declare { name: Rc<str>, mutable: bool, value: Box<Expr>, span: Span },
    Assign(Rc<str>, Box<Expr>, Span),
    Return(Box<Expr>, Span),
    Chain(Box<Expr>, Vec<Step>),
    Call(Box<Message>),
    Lambda(Box<Lambda>),
    List(Vec<Expr>, Span),
    Map(Vec<(Expr, Expr)>, Span),
}

#[derive(Debug)]
pub(crate) struct Lambda {
    pub(crate) parameters: Vec<Rc<str>>,
    pub(crate) implicit: bool,
    pub(crate) body: Vec<Expr>,
    pub(crate) span: Span,
}

#[derive(Debug)]
pub(crate) struct Function {
    pub(crate) receiver: Option<Rc<str>>,
    pub(crate) name: Rc<str>,
    pub(crate) body: Lambda,
    pub(crate) span: Span,
}

#[derive(Debug)]
pub(crate) struct Program {
    pub(crate) functions: Vec<Function>,
    pub(crate) body: Lambda,
}

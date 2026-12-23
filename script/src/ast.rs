use crate::error::Span;
use alloc::boxed::Box;
use alloc::rc::Rc;
use alloc::vec::Vec;

#[derive(Debug)]
pub(crate) enum Literal {
    Nil,
    Bool(bool),
    Int(i64),
    Str(Rc<str>),
    Symbol(Rc<str>),
}

#[derive(Debug)]
pub(crate) struct Message {
    pub(crate) selector: Rc<str>,
    pub(crate) arguments: Vec<Expr>,
    pub(crate) span: Span,
}

#[derive(Debug)]
pub(crate) enum Expr {
    Literal(Literal, Span),
    Variable(Rc<str>, Span),
    Assign(Rc<str>, Box<Expr>, Span),
    Return(Box<Expr>, Span),
    Chain(Box<Expr>, Vec<Message>),
    Cascade(Box<Expr>, Vec<Message>),
    Word(Message),
    Block(Block),
    Array(Vec<Expr>, Span),
    Map(Vec<(Rc<str>, Expr)>, Span),
}

#[derive(Debug)]
pub(crate) struct Block {
    pub(crate) parameters: Vec<Rc<str>>,
    pub(crate) body: Vec<Expr>,
    pub(crate) span: Span,
}

#[derive(Debug)]
pub(crate) struct Definition {
    pub(crate) selector: Rc<str>,
    pub(crate) body: Block,
}

#[derive(Debug)]
pub(crate) struct Program {
    pub(crate) definitions: Vec<Definition>,
    pub(crate) body: Block,
}

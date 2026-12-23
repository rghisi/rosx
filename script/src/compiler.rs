use crate::ast::{Block, Expr, Literal, Message};
use crate::error::Span;
use crate::value::Value;
use alloc::rc::Rc;
use alloc::vec::Vec;

#[derive(Debug)]
pub(crate) enum Op {
    Push(Value),
    Load(Rc<str>),
    Store(Rc<str>),
    Block(Rc<Proto>),
    Array(usize),
    Map(Vec<Rc<str>>),
    Send(Rc<str>, usize),
    Word(Rc<str>, usize),
    Duplicate,
    Pop,
    Return,
}

#[derive(Debug)]
pub(crate) struct Proto {
    pub(crate) parameters: Vec<Rc<str>>,
    pub(crate) code: Vec<(Op, Span)>,
}

pub(crate) fn compile(block: &Block) -> Rc<Proto> {
    let mut code = Vec::new();
    for (index, statement) in block.body.iter().enumerate() {
        if index > 0 {
            code.push((Op::Pop, block.span));
        }
        expression(statement, &mut code);
    }
    if block.body.is_empty() {
        code.push((Op::Push(Value::Nil), block.span));
    }
    Rc::new(Proto { parameters: block.parameters.clone(), code })
}

fn expression(node: &Expr, code: &mut Vec<(Op, Span)>) {
    match node {
        Expr::Literal(literal, span) => code.push((Op::Push(constant(literal)), *span)),
        Expr::Variable(name, span) => code.push((Op::Load(name.clone()), *span)),
        Expr::Assign(name, value, span) => {
            expression(value, code);
            code.push((Op::Store(name.clone()), *span));
        }
        Expr::Return(value, span) => {
            expression(value, code);
            code.push((Op::Return, *span));
        }
        Expr::Chain(receiver, messages) => {
            expression(receiver, code);
            for message in messages {
                send(message, code);
            }
        }
        Expr::Cascade(receiver, messages) => {
            expression(receiver, code);
            for (index, message) in messages.iter().enumerate() {
                let last = index + 1 == messages.len();
                if !last {
                    code.push((Op::Duplicate, message.span));
                }
                send(message, code);
                if !last {
                    code.push((Op::Pop, message.span));
                }
            }
        }
        Expr::Word(message) => {
            for argument in &message.arguments {
                expression(argument, code);
            }
            let op = Op::Word(message.selector.clone(), message.arguments.len());
            code.push((op, message.span));
        }
        Expr::Block(block) => code.push((Op::Block(compile(block)), block.span)),
        Expr::Array(items, span) => {
            for item in items {
                expression(item, code);
            }
            code.push((Op::Array(items.len()), *span));
        }
        Expr::Map(entries, span) => {
            for (_, value) in entries {
                expression(value, code);
            }
            let keys = entries.iter().map(|(key, _)| key.clone()).collect();
            code.push((Op::Map(keys), *span));
        }
    }
}

fn send(message: &Message, code: &mut Vec<(Op, Span)>) {
    for argument in &message.arguments {
        expression(argument, code);
    }
    let op = Op::Send(message.selector.clone(), message.arguments.len());
    code.push((op, message.span));
}

fn constant(literal: &Literal) -> Value {
    match literal {
        Literal::Nil => Value::Nil,
        Literal::Bool(value) => Value::Bool(*value),
        Literal::Int(value) => Value::Int(*value),
        Literal::Str(text) => Value::Str(text.clone()),
        Literal::Symbol(name) => Value::Symbol(name.clone()),
    }
}

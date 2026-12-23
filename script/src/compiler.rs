use crate::ast::{Expr, Lambda, Literal, Message, Step};
use crate::error::Span;
use crate::value::Value;
use alloc::rc::Rc;
use alloc::vec::Vec;

#[derive(Debug)]
pub(crate) enum Op {
    Push(Value),
    Load(Rc<str>),
    Declare(Rc<str>, bool),
    Assign(Rc<str>),
    Lambda(Rc<Proto>),
    List(usize),
    Map(usize),
    Send(Rc<str>, usize),
    Call(Rc<str>, usize),
    JumpIfNull(usize),
    JumpIfPresent(usize),
    Pop,
    Return,
}

#[derive(Debug)]
pub(crate) struct Proto {
    pub(crate) parameters: Vec<Rc<str>>,
    pub(crate) implicit: bool,
    pub(crate) code: Vec<(Op, Span)>,
}

type Code = Vec<(Op, Span)>;

pub(crate) fn compile(lambda: &Lambda) -> Rc<Proto> {
    let mut code = Vec::new();
    for (index, statement) in lambda.body.iter().enumerate() {
        if index > 0 {
            code.push((Op::Pop, lambda.span));
        }
        expression(statement, &mut code);
    }
    if lambda.body.is_empty() {
        code.push((Op::Push(Value::Null), lambda.span));
    }
    Rc::new(Proto { parameters: lambda.parameters.clone(), implicit: lambda.implicit, code })
}

fn expression(node: &Expr, code: &mut Code) {
    match node {
        Expr::Literal(literal, span) => code.push((Op::Push(constant(literal)), *span)),
        Expr::Variable(name, span) => code.push((Op::Load(name.clone()), *span)),
        Expr::Declare { name, mutable, value, span } => {
            expression(value, code);
            code.push((Op::Declare(name.clone(), *mutable), *span));
        }
        Expr::Assign(name, value, span) => {
            expression(value, code);
            code.push((Op::Assign(name.clone()), *span));
        }
        Expr::Return(value, span) => {
            expression(value, code);
            code.push((Op::Return, *span));
        }
        Expr::Chain(head, steps) => {
            expression(head, code);
            for step in steps {
                chained(step, code);
            }
        }
        Expr::Call(message) => {
            for argument in &message.arguments {
                expression(argument, code);
            }
            let op = Op::Call(message.selector.clone(), message.arguments.len());
            code.push((op, message.span));
        }
        Expr::Lambda(lambda) => code.push((Op::Lambda(compile(lambda)), lambda.span)),
        Expr::List(items, span) => {
            for item in items {
                expression(item, code);
            }
            code.push((Op::List(items.len()), *span));
        }
        Expr::Map(entries, span) => {
            for (key, value) in entries {
                expression(key, code);
                expression(value, code);
            }
            code.push((Op::Map(entries.len()), *span));
        }
    }
}

fn chained(step: &Step, code: &mut Code) {
    match step {
        Step::Send(message) | Step::Index(message) => send(message, code),
        Step::SafeSend(message) => {
            let jump = code.len();
            code.push((Op::Pop, message.span));
            send(message, code);
            patch(code, jump, Op::JumpIfNull(code.len()));
        }
        Step::OrElse(fallback, span) => {
            let jump = code.len();
            code.push((Op::Pop, *span));
            code.push((Op::Pop, *span));
            expression(fallback, code);
            patch(code, jump, Op::JumpIfPresent(code.len()));
        }
    }
}

fn patch(code: &mut Code, at: usize, op: Op) {
    if let Some(slot) = code.get_mut(at) {
        slot.0 = op;
    }
}

fn send(message: &Message, code: &mut Code) {
    for argument in &message.arguments {
        expression(argument, code);
    }
    let op = Op::Send(message.selector.clone(), message.arguments.len());
    code.push((op, message.span));
}

fn constant(literal: &Literal) -> Value {
    match literal {
        Literal::Null => Value::Null,
        Literal::Bool(value) => Value::Bool(*value),
        Literal::Int(value) => Value::Int(*value),
        Literal::Str(text) => Value::Str(text.clone()),
    }
}

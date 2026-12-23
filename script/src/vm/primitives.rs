use crate::error::ErrorKind;
use crate::value::{Closure, List, Value};
use alloc::format;
use alloc::rc::Rc;
use alloc::vec;
use alloc::vec::Vec;

pub(super) enum Reply {
    Value(Value),
    Print(Value),
    Call(Rc<Closure>, Vec<Value>),
    Loop(Native),
}

#[derive(Clone, Copy)]
pub(super) enum Collect {
    Each,
    Map,
    Select,
}

pub(super) enum Native {
    While { condition: Rc<Closure>, body: Rc<Closure>, testing: bool },
    Count { next: i64, last: i64, body: Rc<Closure>, pass_index: bool, result: Value },
    Items { list: Rc<List>, index: usize, block: Rc<Closure>, collect: Collect, output: Vec<Value> },
    Boolean { block: Rc<Closure>, called: bool },
}

pub(super) enum Step {
    Done(Value),
    Call(Native, Rc<Closure>, Vec<Value>),
}

fn boolean(value: &Value) -> Result<bool, ErrorKind> {
    match value {
        Value::Bool(value) => Ok(*value),
        other => Err(ErrorKind::Type { expected: "Bool", found: other.type_name() }),
    }
}

fn integer(value: &Value) -> Result<i64, ErrorKind> {
    match value {
        Value::Int(value) => Ok(*value),
        other => Err(ErrorKind::Type { expected: "Int", found: other.type_name() }),
    }
}

fn string(value: &Value) -> Result<&Rc<str>, ErrorKind> {
    match value {
        Value::Str(text) => Ok(text),
        other => Err(ErrorKind::Type { expected: "String", found: other.type_name() }),
    }
}

fn block(value: &Value) -> Result<Rc<Closure>, ErrorKind> {
    match value {
        Value::Block(closure) => Ok(closure.clone()),
        other => Err(ErrorKind::Type { expected: "Block", found: other.type_name() }),
    }
}

fn index(value: &Value) -> Result<usize, ErrorKind> {
    usize::try_from(integer(value)?).map_err(|_| ErrorKind::OutOfRange)
}

fn key(value: &Value) -> Result<&Rc<str>, ErrorKind> {
    match value {
        Value::Str(text) | Value::Symbol(text) => Ok(text),
        other => Err(ErrorKind::Type { expected: "Symbol", found: other.type_name() }),
    }
}

impl Native {
    pub(super) fn advance(self, input: Option<Value>) -> Result<Step, ErrorKind> {
        match self {
            Native::While { condition, body, testing } => match input {
                Some(value) if testing => {
                    if !boolean(&value)? {
                        return Ok(Step::Done(Value::Nil));
                    }
                    let again = Native::While { condition, body: body.clone(), testing: false };
                    Ok(Step::Call(again, body, Vec::new()))
                }
                _ => {
                    let next = condition.clone();
                    let again = Native::While { condition, body, testing: true };
                    Ok(Step::Call(again, next, Vec::new()))
                }
            },
            Native::Count { next, last, body, pass_index, result } => {
                if next > last {
                    return Ok(Step::Done(result));
                }
                let arguments = if pass_index { vec![Value::Int(next)] } else { Vec::new() };
                let call = body.clone();
                let again = match next.checked_add(1) {
                    Some(following) => {
                        Native::Count { next: following, last, body, pass_index, result }
                    }
                    None => Native::Count { next: 1, last: 0, body, pass_index, result },
                };
                Ok(Step::Call(again, call, arguments))
            }
            Native::Items { list, index, block, collect, mut output } => {
                if let (Some(value), Some(previous)) = (input, index.checked_sub(1)) {
                    match collect {
                        Collect::Each => {}
                        Collect::Map => output.push(value),
                        Collect::Select => {
                            if boolean(&value)?
                                && let Some(item) = list.items.borrow().get(previous)
                            {
                                output.push(item.clone());
                            }
                        }
                    }
                }
                let item = list.items.borrow().get(index).cloned();
                let Some(item) = item else {
                    return Ok(Step::Done(match collect {
                        Collect::Each => Value::Array(list),
                        Collect::Map | Collect::Select => Value::Array(List::new(output)),
                    }));
                };
                let call = block.clone();
                let again = Native::Items { list, index: index + 1, block, collect, output };
                Ok(Step::Call(again, call, vec![item]))
            }
            Native::Boolean { block, called } => match input {
                Some(value) if called => Ok(Step::Done(Value::Bool(boolean(&value)?))),
                _ => {
                    let call = block.clone();
                    Ok(Step::Call(Native::Boolean { block, called: true }, call, Vec::new()))
                }
            },
        }
    }
}

fn arithmetic(left: i64, selector: &str, right: i64) -> Result<Option<Value>, ErrorKind> {
    if matches!(selector, "/" | "%") && right == 0 {
        return Err(ErrorKind::DivisionByZero);
    }
    let checked = |result: Option<i64>| result.map(Value::Int).ok_or(ErrorKind::Overflow);
    Ok(Some(match selector {
        "+" => checked(left.checked_add(right))?,
        "-" => checked(left.checked_sub(right))?,
        "*" => checked(left.checked_mul(right))?,
        "/" => checked(left.checked_div(right))?,
        "%" => checked(left.checked_rem(right))?,
        "<" => Value::Bool(left < right),
        "<=" => Value::Bool(left <= right),
        ">" => Value::Bool(left > right),
        ">=" => Value::Bool(left >= right),
        _ => return Ok(None),
    }))
}

pub(super) fn send(
    receiver: Value,
    selector: &str,
    arguments: Vec<Value>,
) -> Result<Reply, ErrorKind> {
    let not_understood = || ErrorKind::NotUnderstood {
        receiver: receiver.type_name(),
        selector: selector.into(),
    };
    let value = |value| Ok(Reply::Value(value));
    match (selector, arguments.as_slice()) {
        ("==", [other]) => return value(Value::Bool(receiver == *other)),
        ("!=", [other]) => return value(Value::Bool(receiver != *other)),
        ("class", []) => return value(Value::Symbol(receiver.type_name().into())),
        ("asString", []) => return value(Value::Str(format!("{receiver}").into())),
        ("print", []) => return Ok(Reply::Print(receiver)),
        ("ifTrue:", [then]) => {
            return Ok(match boolean(&receiver)? {
                true => Reply::Call(block(then)?, Vec::new()),
                false => Reply::Value(Value::Nil),
            });
        }
        ("ifFalse:", [then]) => {
            return Ok(match boolean(&receiver)? {
                false => Reply::Call(block(then)?, Vec::new()),
                true => Reply::Value(Value::Nil),
            });
        }
        ("ifTrue:ifFalse:", [then, otherwise]) => {
            let chosen = if boolean(&receiver)? { then } else { otherwise };
            return Ok(Reply::Call(block(chosen)?, Vec::new()));
        }
        _ => {}
    }
    match (&receiver, selector, arguments.as_slice()) {
        (Value::Int(left), _, [right]) if !selector.ends_with(':') => {
            match arithmetic(*left, selector, integer(right)?)? {
                Some(result) => value(result),
                None => Err(not_understood()),
            }
        }
        (Value::Int(times), "timesRepeat:", [body]) => Ok(Reply::Loop(Native::Count {
            next: 1,
            last: *times,
            body: block(body)?,
            pass_index: false,
            result: Value::Nil,
        })),
        (Value::Int(from), "to:do:", [last, body]) => Ok(Reply::Loop(Native::Count {
            next: *from,
            last: integer(last)?,
            body: block(body)?,
            pass_index: true,
            result: Value::Nil,
        })),
        (Value::Bool(left), "not", []) => value(Value::Bool(!left)),
        (Value::Bool(left), "and:", [right]) => Ok(match left {
            true => Reply::Loop(Native::Boolean { block: block(right)?, called: false }),
            false => Reply::Value(Value::Bool(false)),
        }),
        (Value::Bool(left), "or:", [right]) => Ok(match left {
            false => Reply::Loop(Native::Boolean { block: block(right)?, called: false }),
            true => Reply::Value(Value::Bool(true)),
        }),
        (Value::Block(closure), "value" | "value:" | "value:value:", _) => {
            Ok(Reply::Call(closure.clone(), arguments))
        }
        (Value::Block(condition), "whileTrue:", [body]) => Ok(Reply::Loop(Native::While {
            condition: condition.clone(),
            body: block(body)?,
            testing: false,
        })),
        (Value::Str(left), "+", [right]) => {
            value(Value::Str(format!("{left}{}", string(right)?).into()))
        }
        (Value::Str(text), "size", []) => value(Value::Int(text.chars().count() as i64)),
        (Value::Str(text), "at:", [at]) => {
            let found = text.chars().nth(index(at)?).ok_or(ErrorKind::OutOfRange)?;
            value(Value::Str(format!("{found}").into()))
        }
        (Value::Str(text), "split:", [separator]) => {
            let parts = text
                .split(string(separator)?.as_ref())
                .map(|part| Value::Str(part.into()))
                .collect();
            value(Value::Array(List::new(parts)))
        }
        (Value::Str(text), "asNumber", []) => {
            value(text.trim().parse().map_or(Value::Nil, Value::Int))
        }
        (Value::Str(text), "asSymbol", []) => value(Value::Symbol(text.clone())),
        (Value::Array(list), "size", []) => value(Value::Int(list.items.borrow().len() as i64)),
        (Value::Array(list), "at:", [at]) => {
            let found = list.items.borrow().get(index(at)?).cloned();
            value(found.ok_or(ErrorKind::OutOfRange)?)
        }
        (Value::Array(list), "at:put:", [at, item]) => {
            let at = index(at)?;
            let previous = {
                let mut items = list.items.borrow_mut();
                let slot = items.get_mut(at).ok_or(ErrorKind::OutOfRange)?;
                core::mem::replace(slot, item.clone())
            };
            drop(previous);
            value(item.clone())
        }
        (Value::Array(list), "push:", [item]) => {
            list.items.borrow_mut().push(item.clone());
            value(receiver.clone())
        }
        (Value::Array(list), "each:" | "map:" | "select:", [body]) => {
            let collect = match selector {
                "each:" => Collect::Each,
                "map:" => Collect::Map,
                _ => Collect::Select,
            };
            Ok(Reply::Loop(Native::Items {
                list: list.clone(),
                index: 0,
                block: block(body)?,
                collect,
                output: Vec::new(),
            }))
        }
        (Value::Map(table), "size", []) => value(Value::Int(table.keys.borrow().len() as i64)),
        (Value::Map(table), "keys", []) => {
            let keys = table.keys.borrow().iter().cloned().map(Value::Symbol).collect();
            value(Value::Array(List::new(keys)))
        }
        (Value::Map(table), "at:", [name]) => {
            let name = key(name)?;
            let position = table.keys.borrow().iter().position(|k| k == name);
            let found = position.and_then(|at| table.values.items.borrow().get(at).cloned());
            value(found.unwrap_or(Value::Nil))
        }
        (Value::Map(table), "at:put:", [name, item]) => {
            let name = key(name)?;
            let position = table.keys.borrow().iter().position(|k| k == name);
            match position {
                Some(at) => {
                    let previous = table
                        .values
                        .items
                        .borrow_mut()
                        .get_mut(at)
                        .map(|slot| core::mem::replace(slot, item.clone()));
                    drop(previous);
                }
                None => {
                    table.keys.borrow_mut().push(name.clone());
                    table.values.items.borrow_mut().push(item.clone());
                }
            }
            value(item.clone())
        }
        _ => Err(not_understood()),
    }
}

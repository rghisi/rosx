use crate::error::ErrorKind;
use crate::value::{Closure, List, Value};
use alloc::format;
use alloc::rc::Rc;
use alloc::vec;
use alloc::vec::Vec;

pub(super) enum Reply {
    Value(Value),
    Call(Rc<Closure>, Vec<Value>),
    Loop(Native),
}

#[derive(Clone, Copy)]
pub(super) enum Collect {
    Each,
    Map,
    Filter,
}

pub(super) enum Source {
    List(Rc<List>),
    Range(i64, i64),
}

impl Source {
    fn item(&self, index: usize) -> Option<Value> {
        match self {
            Source::List(list) => list.items.borrow().get(index).cloned(),
            Source::Range(start, end) => i64::try_from(index)
                .ok()
                .and_then(|index| start.checked_add(index))
                .filter(|item| item < end)
                .map(Value::Int),
        }
    }

    fn value(self) -> Value {
        match self {
            Source::List(list) => Value::List(list),
            Source::Range(start, end) => Value::Range(start, end),
        }
    }
}

pub(super) enum Native {
    While { condition: Rc<Closure>, body: Rc<Closure>, testing: bool },
    Items { source: Source, index: usize, block: Rc<Closure>, collect: Collect, output: Vec<Value> },
    Boolean { block: Rc<Closure>, called: bool },
}

pub(super) enum Step {
    Done(Value),
    Call(Native, Rc<Closure>, Vec<Value>),
}

pub(super) const EXTENSIBLE: [&str; 7] =
    ["Bool", "Int", "String", "List", "Map", "Range", "Block"];

const UNIVERSAL: [&str; 4] = ["==", "!=", "type", "toString"];

pub(super) fn built_in(kind: &str) -> &'static [&'static str] {
    match kind {
        "Bool" => &["not", "and", "or", "ifTrue", "ifFalse"],
        "Int" => &["negate", "times"],
        "String" => &["size", "get", "split", "toInt"],
        "List" => &["size", "get", "set", "add", "each", "map", "filter"],
        "Map" => &["size", "get", "set", "keys"],
        "Range" => &["size", "each", "map", "filter"],
        "Block" => &["call", "whileTrue"],
        _ => &[],
    }
}

pub(super) fn is_built_in(kind: &str, selector: &str) -> bool {
    UNIVERSAL.contains(&selector) || built_in(kind).contains(&selector)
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
    string(value)
}

impl Native {
    pub(super) fn advance(self, input: Option<Value>) -> Result<Step, ErrorKind> {
        match self {
            Native::While { condition, body, testing } => match input {
                Some(value) if testing => {
                    if !boolean(&value)? {
                        return Ok(Step::Done(Value::Null));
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
            Native::Items { source, index, block, collect, mut output } => {
                if let (Some(value), Some(previous)) = (input, index.checked_sub(1)) {
                    match collect {
                        Collect::Each => {}
                        Collect::Map => output.push(value),
                        Collect::Filter => {
                            if boolean(&value)?
                                && let Some(item) = source.item(previous)
                            {
                                output.push(item);
                            }
                        }
                    }
                }
                let Some(item) = source.item(index) else {
                    return Ok(Step::Done(match collect {
                        Collect::Each => source.value(),
                        Collect::Map | Collect::Filter => Value::List(List::new(output)),
                    }));
                };
                let call = block.clone();
                let again = Native::Items { source, index: index + 1, block, collect, output };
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
        ".." => Value::Range(left, right.checked_add(1).ok_or(ErrorKind::Overflow)?),
        "..<" => Value::Range(left, right),
        _ => return Ok(None),
    }))
}

fn iterate(source: Source, selector: &str, body: &Value) -> Result<Reply, ErrorKind> {
    let collect = match selector {
        "map" => Collect::Map,
        "filter" => Collect::Filter,
        _ => Collect::Each,
    };
    let block = block(body)?;
    Ok(Reply::Loop(Native::Items { source, index: 0, block, collect, output: Vec::new() }))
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
        ("type", []) => return value(Value::Str(receiver.type_name().into())),
        ("toString", []) => return value(Value::Str(format!("{receiver}").into())),
        ("ifTrue" | "ifFalse", [then, rest @ ..]) if rest.len() <= 1 => {
            let chosen = match boolean(&receiver)? == (selector == "ifTrue") {
                true => Some(then),
                false => rest.first(),
            };
            return match chosen {
                Some(chosen) => Ok(Reply::Call(block(chosen)?, Vec::new())),
                None => value(Value::Null),
            };
        }
        _ => {}
    }
    match (&receiver, selector, arguments.as_slice()) {
        (Value::Int(times), "times", [body]) => iterate(Source::Range(0, *times), "each", body),
        (Value::Int(left), _, [right]) => match arithmetic(*left, selector, integer(right)?)? {
            Some(result) => value(result),
            None => Err(not_understood()),
        },
        (Value::Int(number), "negate", []) => {
            value(Value::Int(number.checked_neg().ok_or(ErrorKind::Overflow)?))
        }
        (Value::Bool(left), "not", []) => value(Value::Bool(!left)),
        (Value::Bool(left), "and", [right]) => Ok(match left {
            true => Reply::Loop(Native::Boolean { block: block(right)?, called: false }),
            false => Reply::Value(Value::Bool(false)),
        }),
        (Value::Bool(left), "or", [right]) => Ok(match left {
            false => Reply::Loop(Native::Boolean { block: block(right)?, called: false }),
            true => Reply::Value(Value::Bool(true)),
        }),
        (Value::Block(closure), "call", _) => Ok(Reply::Call(closure.clone(), arguments)),
        (Value::Block(condition), "whileTrue", [body]) => Ok(Reply::Loop(Native::While {
            condition: condition.clone(),
            body: block(body)?,
            testing: false,
        })),
        (Value::Str(left), "+", [right]) => {
            value(Value::Str(format!("{left}{}", string(right)?).into()))
        }
        (Value::Str(text), "size", []) => value(Value::Int(text.chars().count() as i64)),
        (Value::Str(text), "get", [at]) => {
            let found = text.chars().nth(index(at)?).ok_or(ErrorKind::OutOfRange)?;
            value(Value::Str(format!("{found}").into()))
        }
        (Value::Str(text), "split", [separator]) => {
            let parts = text
                .split(string(separator)?.as_ref())
                .map(|part| Value::Str(part.into()))
                .collect();
            value(Value::List(List::new(parts)))
        }
        (Value::Str(text), "toInt", []) => {
            value(text.trim().parse().map_or(Value::Null, Value::Int))
        }
        (Value::Range(start, end), "size", []) => {
            let size = end.checked_sub(*start).ok_or(ErrorKind::Overflow)?;
            value(Value::Int(size.max(0)))
        }
        (Value::Range(start, end), "each" | "map" | "filter", [body]) => {
            iterate(Source::Range(*start, *end), selector, body)
        }
        (Value::List(list), "size", []) => value(Value::Int(list.items.borrow().len() as i64)),
        (Value::List(list), "get", [at]) => {
            let found = list.items.borrow().get(index(at)?).cloned();
            value(found.ok_or(ErrorKind::OutOfRange)?)
        }
        (Value::List(list), "set", [at, item]) => {
            let at = index(at)?;
            let previous = {
                let mut items = list.items.borrow_mut();
                let slot = items.get_mut(at).ok_or(ErrorKind::OutOfRange)?;
                core::mem::replace(slot, item.clone())
            };
            drop(previous);
            value(Value::Null)
        }
        (Value::List(list), "add", [item]) => {
            list.items.borrow_mut().push(item.clone());
            value(receiver.clone())
        }
        (Value::List(list), "each" | "map" | "filter", [body]) => {
            iterate(Source::List(list.clone()), selector, body)
        }
        (Value::Map(table), "size", []) => value(Value::Int(table.keys.borrow().len() as i64)),
        (Value::Map(table), "keys", []) => {
            let keys = table.keys.borrow().iter().cloned().map(Value::Str).collect();
            value(Value::List(List::new(keys)))
        }
        (Value::Map(table), "get", [name]) => {
            let name = key(name)?;
            let position = table.keys.borrow().iter().position(|k| k == name);
            let found = position.and_then(|at| table.values.items.borrow().get(at).cloned());
            value(found.unwrap_or(Value::Null))
        }
        (Value::Map(table), "set", [name, item]) => {
            table.insert(key(name)?, item.clone());
            value(Value::Null)
        }
        _ => Err(not_understood()),
    }
}

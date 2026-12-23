use crate::compiler::Proto;
use alloc::rc::Rc;
use alloc::vec::Vec;
use core::cell::{Cell, RefCell};
use core::fmt::{Debug, Display, Formatter};

#[derive(Debug, Clone)]
pub enum Value {
    Nil,
    Bool(bool),
    Int(i64),
    Str(Rc<str>),
    Symbol(Rc<str>),
    Array(Rc<List>),
    Map(Rc<Table>),
    Block(Rc<Closure>),
}

#[derive(Debug)]
pub struct List {
    pub(crate) items: RefCell<Vec<Value>>,
}

#[derive(Debug)]
pub struct Table {
    pub(crate) keys: RefCell<Vec<Rc<str>>>,
    pub(crate) values: Rc<List>,
}

pub struct Closure {
    pub(crate) proto: Rc<Proto>,
    pub(crate) scope: Rc<Scope>,
    pub(crate) home: Option<u64>,
}

impl Debug for Closure {
    fn fmt(&self, f: &mut Formatter<'_>) -> core::fmt::Result {
        f.write_str("Closure")
    }
}

pub(crate) struct Scope {
    pub(crate) variables: RefCell<Vec<(Rc<str>, Value)>>,
    pub(crate) parent: Option<Rc<Scope>>,
    pub(crate) captured: Cell<bool>,
}

impl Scope {
    pub(crate) fn new(parent: Option<Rc<Scope>>) -> Rc<Self> {
        Rc::new(Self { variables: RefCell::new(Vec::new()), parent, captured: Cell::new(false) })
    }

    pub(crate) fn lookup(&self, name: &str) -> Option<Value> {
        let mut scope = self;
        loop {
            let found = scope
                .variables
                .borrow()
                .iter()
                .find(|(key, _)| key.as_ref() == name)
                .map(|(_, value)| value.clone());
            if found.is_some() {
                return found;
            }
            scope = scope.parent.as_deref()?;
        }
    }

    pub(crate) fn assign(&self, name: &Rc<str>, value: Value) {
        let mut scope = Some(self);
        while let Some(current) = scope {
            if current.variables.borrow().iter().any(|(key, _)| key == name) {
                current.define(name, value);
                return;
            }
            scope = current.parent.as_deref();
        }
        self.define(name, value);
    }

    pub(crate) fn define(&self, name: &Rc<str>, value: Value) {
        let previous = {
            let mut variables = self.variables.borrow_mut();
            match variables.iter_mut().find(|(key, _)| key == name) {
                Some(entry) => Some(core::mem::replace(&mut entry.1, value)),
                None => {
                    variables.push((name.clone(), value));
                    None
                }
            }
        };
        drop(previous);
    }
}

impl List {
    pub(crate) fn new(items: Vec<Value>) -> Rc<Self> {
        Rc::new(Self { items: RefCell::new(items) })
    }
}

impl Drop for List {
    fn drop(&mut self) {
        let mut pending = self.items.take();
        while let Some(value) = pending.pop() {
            let list = match value {
                Value::Array(list) => Rc::into_inner(list),
                Value::Map(table) => {
                    Rc::into_inner(table).and_then(|table| Rc::into_inner(table.values))
                }
                _ => None,
            };
            if let Some(list) = list {
                pending.append(&mut list.items.take());
            }
        }
    }
}

const DISPLAY_DEPTH: usize = 8;

impl Value {
    pub(crate) fn type_name(&self) -> &'static str {
        match self {
            Value::Nil => "Nil",
            Value::Bool(_) => "Bool",
            Value::Int(_) => "Int",
            Value::Str(_) => "String",
            Value::Symbol(_) => "Symbol",
            Value::Array(_) => "Array",
            Value::Map(_) => "Map",
            Value::Block(_) => "Block",
        }
    }

    fn write(&self, f: &mut Formatter<'_>, depth: usize) -> core::fmt::Result {
        match self {
            Value::Nil => f.write_str("nil"),
            Value::Bool(value) => write!(f, "{value}"),
            Value::Int(value) => write!(f, "{value}"),
            Value::Str(text) => f.write_str(text),
            Value::Symbol(name) => write!(f, ":{name}"),
            Value::Block(_) => f.write_str("[block]"),
            Value::Array(_) | Value::Map(_) if depth >= DISPLAY_DEPTH => f.write_str("..."),
            Value::Array(list) => {
                f.write_str("#(")?;
                for (index, item) in list.items.borrow().iter().enumerate() {
                    if index > 0 {
                        f.write_str(" ")?;
                    }
                    item.write(f, depth + 1)?;
                }
                f.write_str(")")
            }
            Value::Map(table) => {
                f.write_str("#{")?;
                let keys = table.keys.borrow();
                let values = table.values.items.borrow();
                for (index, (key, value)) in keys.iter().zip(values.iter()).enumerate() {
                    if index > 0 {
                        f.write_str(", ")?;
                    }
                    write!(f, "{key}: ")?;
                    value.write(f, depth + 1)?;
                }
                f.write_str("}")
            }
        }
    }
}

impl Display for Value {
    fn fmt(&self, f: &mut Formatter<'_>) -> core::fmt::Result {
        self.write(f, 0)
    }
}

impl PartialEq for Value {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Value::Nil, Value::Nil) => true,
            (Value::Bool(a), Value::Bool(b)) => a == b,
            (Value::Int(a), Value::Int(b)) => a == b,
            (Value::Str(a), Value::Str(b)) | (Value::Symbol(a), Value::Symbol(b)) => a == b,
            (Value::Array(a), Value::Array(b)) => Rc::ptr_eq(a, b),
            (Value::Map(a), Value::Map(b)) => Rc::ptr_eq(a, b),
            (Value::Block(a), Value::Block(b)) => Rc::ptr_eq(a, b),
            _ => false,
        }
    }
}

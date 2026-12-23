use crate::compiler::Proto;
use alloc::rc::Rc;
use alloc::vec::Vec;
use core::cell::{Cell, RefCell};
use core::fmt::{Debug, Display, Formatter};

#[derive(Debug, Clone)]
pub enum Value {
    Null,
    Bool(bool),
    Int(i64),
    Str(Rc<str>),
    Range(i64, i64),
    List(Rc<List>),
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

pub(crate) struct Variable {
    name: Rc<str>,
    value: Value,
    mutable: bool,
}

pub(crate) enum Refusal {
    Undefined,
    Immutable,
}

pub(crate) struct Scope {
    pub(crate) variables: RefCell<Vec<Variable>>,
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
                .find(|variable| variable.name.as_ref() == name)
                .map(|variable| variable.value.clone());
            if found.is_some() {
                return found;
            }
            scope = scope.parent.as_deref()?;
        }
    }

    pub(crate) fn assign(&self, name: &str, value: Value) -> Result<(), Refusal> {
        let mut scope = Some(self);
        while let Some(current) = scope {
            let mut variables = current.variables.borrow_mut();
            if let Some(variable) = variables.iter_mut().find(|v| v.name.as_ref() == name) {
                if !variable.mutable {
                    return Err(Refusal::Immutable);
                }
                let previous = core::mem::replace(&mut variable.value, value);
                drop(variables);
                drop(previous);
                return Ok(());
            }
            scope = current.parent.as_deref();
        }
        Err(Refusal::Undefined)
    }

    pub(crate) fn declare(&self, name: &Rc<str>, value: Value, mutable: bool) {
        let declared = Variable { name: name.clone(), value, mutable };
        let previous = {
            let mut variables = self.variables.borrow_mut();
            match variables.iter_mut().find(|variable| variable.name == *name) {
                Some(variable) => Some(core::mem::replace(variable, declared)),
                None => {
                    variables.push(declared);
                    None
                }
            }
        };
        drop(previous);
    }
}

impl Table {
    pub(crate) fn insert(&self, name: &Rc<str>, item: Value) {
        let position = self.keys.borrow().iter().position(|key| key == name);
        match position {
            Some(at) => {
                let previous = self
                    .values
                    .items
                    .borrow_mut()
                    .get_mut(at)
                    .map(|slot| core::mem::replace(slot, item));
                drop(previous);
            }
            None => {
                self.keys.borrow_mut().push(name.clone());
                self.values.items.borrow_mut().push(item);
            }
        }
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
                Value::List(list) => Rc::into_inner(list),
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
            Value::Null => "Null",
            Value::Bool(_) => "Bool",
            Value::Int(_) => "Int",
            Value::Str(_) => "String",
            Value::Range(..) => "Range",
            Value::List(_) => "List",
            Value::Map(_) => "Map",
            Value::Block(_) => "Block",
        }
    }

    fn write(&self, f: &mut Formatter<'_>, depth: usize) -> core::fmt::Result {
        match self {
            Value::Null => f.write_str("null"),
            Value::Bool(value) => write!(f, "{value}"),
            Value::Int(value) => write!(f, "{value}"),
            Value::Str(text) => f.write_str(text),
            Value::Range(start, end) => write!(f, "{start}..<{end}"),
            Value::Block(_) => f.write_str("{block}"),
            Value::List(_) | Value::Map(_) if depth >= DISPLAY_DEPTH => f.write_str("..."),
            Value::List(list) => {
                f.write_str("[")?;
                for (index, item) in list.items.borrow().iter().enumerate() {
                    if index > 0 {
                        f.write_str(", ")?;
                    }
                    item.write(f, depth + 1)?;
                }
                f.write_str("]")
            }
            Value::Map(table) => {
                f.write_str("[")?;
                let keys = table.keys.borrow();
                let values = table.values.items.borrow();
                for (index, (key, value)) in keys.iter().zip(values.iter()).enumerate() {
                    if index > 0 {
                        f.write_str(", ")?;
                    }
                    write!(f, "{key}: ")?;
                    value.write(f, depth + 1)?;
                }
                if keys.is_empty() {
                    f.write_str(":")?;
                }
                f.write_str("]")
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
            (Value::Null, Value::Null) => true,
            (Value::Bool(a), Value::Bool(b)) => a == b,
            (Value::Int(a), Value::Int(b)) => a == b,
            (Value::Str(a), Value::Str(b)) => a == b,
            (Value::Range(a, b), Value::Range(c, d)) => a == c && b == d,
            (Value::List(a), Value::List(b)) => Rc::ptr_eq(a, b),
            (Value::Map(a), Value::Map(b)) => Rc::ptr_eq(a, b),
            (Value::Block(a), Value::Block(b)) => Rc::ptr_eq(a, b),
            _ => false,
        }
    }
}

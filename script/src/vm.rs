mod primitives;

use crate::compiler::{Op, Proto, compile};
use crate::error::{Error, ErrorKind, Span};
use crate::parser::parse;
use crate::value::{Closure, List, Scope, Table, Value};
use alloc::collections::BTreeMap;
use alloc::rc::{Rc, Weak};
use alloc::string::String;
use alloc::vec::Vec;
use core::cell::RefCell;
use primitives::{Native, Reply};

pub trait Host {
    fn print(&mut self, text: &str);
}

#[derive(Debug, Clone, Copy)]
pub struct Limits {
    pub frames: usize,
    pub nesting: usize,
    pub steps: Option<u64>,
}

impl Default for Limits {
    fn default() -> Self {
        Self { frames: 1024, nesting: 16, steps: None }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Outcome {
    Value(Value),
    Exit(u32),
}

struct Code {
    proto: Rc<Proto>,
    next: usize,
    scope: Rc<Scope>,
    home: Option<u64>,
    method: Option<u64>,
    base: usize,
}

enum Frame {
    Code(Code),
    Native(Native, Span),
}

pub struct Interpreter<H: Host> {
    host: H,
    limits: Limits,
    globals: Rc<Scope>,
    words: BTreeMap<Rc<str>, Rc<Proto>>,
    captured: Vec<Weak<Scope>>,
    prune_at: usize,
    stack: Vec<Value>,
    frames: Vec<Frame>,
    steps: u64,
    methods: u64,
    finished: Option<Outcome>,
}

const PRUNE_FLOOR: usize = 64;

impl<H: Host> Interpreter<H> {
    pub fn new(host: H, limits: Limits) -> Self {
        Self {
            host,
            limits,
            globals: Scope::new(None),
            words: BTreeMap::new(),
            captured: Vec::new(),
            prune_at: PRUNE_FLOOR,
            stack: Vec::new(),
            frames: Vec::new(),
            steps: 0,
            methods: 0,
            finished: None,
        }
    }

    pub fn set_arguments(&mut self, arguments: impl IntoIterator<Item = String>) {
        let items = arguments.into_iter().map(|a| Value::Str(a.into())).collect();
        self.globals.define(&Rc::from("args"), Value::Array(List::new(items)));
    }

    pub fn run(&mut self, source: &str) -> Result<Outcome, Error> {
        let program = parse(source, self.limits.nesting)?;
        for definition in &program.definitions {
            self.words.insert(definition.selector.clone(), compile(&definition.body));
        }
        self.stack.clear();
        self.frames.clear();
        self.steps = 0;
        self.finished = None;
        self.frames.push(Frame::Code(Code {
            proto: compile(&program.body),
            next: 0,
            scope: self.globals.clone(),
            home: None,
            method: None,
            base: 0,
        }));
        let result = self.execute();
        self.stack.clear();
        self.frames.clear();
        result
    }

    fn execute(&mut self) -> Result<Outcome, Error> {
        loop {
            if let Some(outcome) = self.finished.take() {
                return Ok(outcome);
            }
            let Some(Frame::Code(frame)) = self.frames.last_mut() else {
                return Ok(Outcome::Value(Value::Nil));
            };
            let proto = frame.proto.clone();
            let Some((op, span)) = proto.code.get(frame.next) else {
                let base = frame.base;
                let value = self.pop();
                self.stack.truncate(base);
                self.frames.pop();
                self.deliver(value)?;
                continue;
            };
            frame.next += 1;
            self.step(*span)?;
            self.apply(op, *span)?;
        }
    }

    fn step(&mut self, span: Span) -> Result<(), Error> {
        self.steps = self.steps.saturating_add(1);
        match self.limits.steps {
            Some(limit) if self.steps > limit => Err(Error::new(ErrorKind::Limit("steps"), span)),
            _ => Ok(()),
        }
    }

    fn pop(&mut self) -> Value {
        self.stack.pop().unwrap_or(Value::Nil)
    }

    fn pop_many(&mut self, count: usize) -> Vec<Value> {
        let from = self.stack.len().saturating_sub(count);
        self.stack.split_off(from)
    }

    fn scope(&self) -> Rc<Scope> {
        match self.frames.last() {
            Some(Frame::Code(frame)) => frame.scope.clone(),
            _ => self.globals.clone(),
        }
    }

    fn home(&self) -> Option<u64> {
        match self.frames.last() {
            Some(Frame::Code(frame)) => frame.home,
            _ => None,
        }
    }

    fn apply(&mut self, op: &Op, span: Span) -> Result<(), Error> {
        match op {
            Op::Push(value) => self.stack.push(value.clone()),
            Op::Load(name) => match self.scope().lookup(name) {
                Some(value) => self.stack.push(value),
                None => self.call_word(name, Vec::new(), span)?,
            },
            Op::Store(name) => {
                let value = self.stack.last().cloned().unwrap_or(Value::Nil);
                self.scope().assign(name, value);
            }
            Op::Block(proto) => {
                let scope = self.scope();
                self.remember(&scope);
                let closure = Closure { proto: proto.clone(), scope, home: self.home() };
                self.stack.push(Value::Block(Rc::new(closure)));
            }
            Op::Array(count) => {
                let items = self.pop_many(*count);
                self.stack.push(Value::Array(List::new(items)));
            }
            Op::Map(keys) => {
                let values = List::new(self.pop_many(keys.len()));
                let table = Table { keys: RefCell::new(keys.clone()), values };
                self.stack.push(Value::Map(Rc::new(table)));
            }
            Op::Send(selector, count) => {
                let arguments = self.pop_many(*count);
                let receiver = self.pop();
                let reply = primitives::send(receiver, selector, arguments)
                    .map_err(|kind| Error::new(kind, span))?;
                self.answer(reply, span)?;
            }
            Op::Word(selector, count) => {
                let arguments = self.pop_many(*count);
                self.call_word(selector, arguments, span)?;
            }
            Op::Duplicate => {
                let value = self.stack.last().cloned().unwrap_or(Value::Nil);
                self.stack.push(value);
            }
            Op::Pop => {
                self.pop();
            }
            Op::Return => self.return_home(span)?,
        }
        Ok(())
    }

    fn answer(&mut self, reply: Reply, span: Span) -> Result<(), Error> {
        match reply {
            Reply::Value(value) => self.stack.push(value),
            Reply::Print(value) => {
                self.print(&value);
                self.stack.push(value);
            }
            Reply::Call(closure, arguments) => self.call_block(&closure, arguments, span)?,
            Reply::Loop(native) => self.resume(native, None, span)?,
        }
        Ok(())
    }

    fn print(&mut self, value: &Value) {
        let mut text = alloc::format!("{value}");
        text.push('\n');
        self.host.print(&text);
    }

    fn call_word(&mut self, selector: &str, mut arguments: Vec<Value>, span: Span) -> Result<(), Error> {
        if let Some(proto) = self.words.get(selector).cloned() {
            self.methods = self.methods.saturating_add(1);
            let id = Some(self.methods);
            let globals = self.globals.clone();
            return self.enter(proto, globals, arguments, (id, id), span);
        }
        match (selector, arguments.pop()) {
            ("print:", Some(value)) => {
                self.print(&value);
                self.stack.push(value);
            }
            ("exit:", Some(Value::Int(code))) => {
                let code = u32::try_from(code)
                    .ok()
                    .filter(|code| *code <= 0x00FF_FFFF)
                    .ok_or_else(|| Error::new(ErrorKind::OutOfRange, span))?;
                self.finished = Some(Outcome::Exit(code));
            }
            ("exit:", Some(other)) => {
                let kind = ErrorKind::Type { expected: "Int", found: other.type_name() };
                return Err(Error::new(kind, span));
            }
            _ => return Err(Error::new(ErrorKind::Undefined(selector.into()), span)),
        }
        Ok(())
    }

    fn call_block(&mut self, closure: &Closure, arguments: Vec<Value>, span: Span) -> Result<(), Error> {
        let marks = (closure.home, None);
        self.enter(closure.proto.clone(), closure.scope.clone(), arguments, marks, span)
    }

    fn enter(
        &mut self,
        proto: Rc<Proto>,
        parent: Rc<Scope>,
        arguments: Vec<Value>,
        (home, method): (Option<u64>, Option<u64>),
        span: Span,
    ) -> Result<(), Error> {
        if proto.parameters.len() != arguments.len() {
            let kind = ErrorKind::Arity { expected: proto.parameters.len(), found: arguments.len() };
            return Err(Error::new(kind, span));
        }
        if self.frames.len() >= self.limits.frames {
            return Err(Error::new(ErrorKind::Limit("call_depth"), span));
        }
        let scope = Scope::new(Some(parent));
        for (name, value) in proto.parameters.iter().zip(arguments) {
            scope.define(name, value);
        }
        let base = self.stack.len();
        self.frames.push(Frame::Code(Code { proto, next: 0, scope, home, method, base }));
        Ok(())
    }

    fn deliver(&mut self, value: Value) -> Result<(), Error> {
        match self.frames.pop() {
            None => self.finished = Some(Outcome::Value(value)),
            Some(Frame::Code(frame)) => {
                self.frames.push(Frame::Code(frame));
                self.stack.push(value);
            }
            Some(Frame::Native(native, span)) => self.resume(native, Some(value), span)?,
        }
        Ok(())
    }

    fn resume(&mut self, native: Native, input: Option<Value>, span: Span) -> Result<(), Error> {
        self.step(span)?;
        match native.advance(input).map_err(|kind| Error::new(kind, span))? {
            primitives::Step::Done(value) => self.stack.push(value),
            primitives::Step::Call(native, closure, arguments) => {
                self.frames.push(Frame::Native(native, span));
                self.call_block(&closure, arguments, span)?;
            }
        }
        Ok(())
    }

    fn return_home(&mut self, span: Span) -> Result<(), Error> {
        let value = self.pop();
        let Some(home) = self.home() else {
            self.finished = Some(Outcome::Value(value));
            return Ok(());
        };
        while let Some(frame) = self.frames.pop() {
            if let Frame::Code(code) = frame
                && code.method == Some(home)
            {
                self.stack.truncate(code.base);
                return self.deliver(value);
            }
        }
        Err(Error::new(ErrorKind::DeadReturn, span))
    }

    fn remember(&mut self, scope: &Rc<Scope>) {
        if scope.captured.replace(true) {
            return;
        }
        if self.captured.len() >= self.prune_at {
            self.captured.retain(|weak| weak.strong_count() > 0);
            self.prune_at = PRUNE_FLOOR.max(self.captured.len().saturating_mul(2));
        }
        self.captured.push(Rc::downgrade(scope));
    }
}

impl<H: Host> Drop for Interpreter<H> {
    fn drop(&mut self) {
        for scope in self.captured.drain(..).filter_map(|weak| weak.upgrade()) {
            drop(scope.variables.take());
        }
        drop(self.globals.variables.take());
    }
}

use crate::ast::{Expr, Function, Lambda, Literal, Message, Program, Step};
use crate::error::{Error, ErrorKind, Span};
use crate::lexer::{Kind, Token, tokenize};
use alloc::boxed::Box;
use alloc::rc::Rc;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;

struct Parser {
    tokens: Vec<Token>,
    position: usize,
    depth: usize,
    max_depth: usize,
}

const OR_ELSE: u8 = 5;

fn precedence(symbol: &str) -> Option<u8> {
    Some(match symbol {
        "||" => 1,
        "&&" => 2,
        "==" | "!=" => 3,
        "<" | "<=" | ">" | ">=" => 4,
        "?:" => OR_ELSE,
        ".." | "..<" => 6,
        "+" | "-" => 7,
        "*" | "/" | "%" => 8,
        _ => return None,
    })
}

fn message(selector: &str, arguments: Vec<Expr>, span: Span) -> Message {
    Message { selector: selector.into(), arguments, span }
}

fn extend(receiver: Expr, step: Step) -> Expr {
    match receiver {
        Expr::Chain(head, mut steps) => {
            steps.push(step);
            Expr::Chain(head, steps)
        }
        head => Expr::Chain(Box::new(head), vec![step]),
    }
}

fn deferred(expression: Expr, span: Span) -> Expr {
    let body = vec![expression];
    Expr::Lambda(Box::new(Lambda { parameters: Vec::new(), implicit: false, body, span }))
}

fn text(value: String, span: Span) -> Expr {
    Expr::Literal(Literal::Str(value.into()), span)
}

impl Parser {
    fn kind_at(&self, offset: usize) -> &Kind {
        self.tokens
            .get(self.position.saturating_add(offset))
            .map_or(&Kind::Eof, |token| &token.kind)
    }

    fn kind(&self) -> &Kind {
        self.kind_at(0)
    }

    fn span(&self) -> Span {
        self.tokens
            .get(self.position)
            .or_else(|| self.tokens.last())
            .map_or(Span { line: 1, col: 1 }, |token| token.span)
    }

    fn advance(&mut self) -> Kind {
        let kind = self.kind().clone();
        self.position = self.position.saturating_add(1);
        kind
    }

    fn fail<T>(&self, message: &str) -> Result<T, Error> {
        Err(Error::new(ErrorKind::Parse(message.into()), self.span()))
    }

    fn at(&self, symbol: &str) -> bool {
        matches!(self.kind(), Kind::Symbol(found) if *found == symbol)
    }

    fn eat(&mut self, symbol: &str) -> bool {
        let found = self.at(symbol);
        if found {
            self.advance();
        }
        found
    }

    fn expect(&mut self, symbol: &str, message: &str) -> Result<(), Error> {
        if self.eat(symbol) { Ok(()) } else { self.fail(message) }
    }

    fn name(&mut self) -> Result<Rc<str>, Error> {
        let Kind::Name(name) = self.kind().clone() else {
            return self.fail("expected a name");
        };
        self.advance();
        Ok(name.into())
    }

    fn skip_newlines(&mut self) {
        while *self.kind() == Kind::Newline {
            self.advance();
        }
    }

    fn end_statement(&mut self) -> Result<(), Error> {
        if !matches!(self.kind(), Kind::Newline | Kind::Eof) && !self.at("}") {
            return self.fail("expected end of statement");
        }
        self.skip_newlines();
        Ok(())
    }

    fn program(&mut self) -> Result<Program, Error> {
        let span = self.span();
        let mut functions = Vec::new();
        let mut body = Vec::new();
        self.skip_newlines();
        while *self.kind() != Kind::Eof {
            if *self.kind() == Kind::Fun {
                functions.push(self.function()?);
            } else {
                body.push(self.statement()?);
            }
            if self.at("}") {
                return self.fail("unmatched '}'");
            }
            self.end_statement()?;
        }
        let body = Lambda { parameters: Vec::new(), implicit: false, body, span };
        Ok(Program { functions, body })
    }

    fn function(&mut self) -> Result<Function, Error> {
        let span = self.span();
        self.advance();
        let mut name = self.name()?;
        let mut receiver = None;
        if self.eat(".") {
            receiver = Some(name);
            name = self.name()?;
        }
        self.expect("(", "expected '('")?;
        let mut parameters = Vec::new();
        while !self.eat(")") {
            parameters.push(self.name()?);
            if !self.eat(",") {
                self.expect(")", "expected ',' or ')'")?;
                break;
            }
        }
        self.skip_newlines();
        let body_span = self.span();
        self.expect("{", "expected '{' to open the function body")?;
        let body = self.statements()?;
        let body = Lambda { parameters, implicit: false, body, span: body_span };
        Ok(Function { receiver, name, body, span })
    }

    fn statements(&mut self) -> Result<Vec<Expr>, Error> {
        let mut body = Vec::new();
        self.skip_newlines();
        while !self.eat("}") {
            if *self.kind() == Kind::Eof {
                return self.fail("expected '}'");
            }
            body.push(self.statement()?);
            self.end_statement()?;
        }
        Ok(body)
    }

    fn statement(&mut self) -> Result<Expr, Error> {
        let span = self.span();
        if matches!(self.kind(), Kind::Val | Kind::Var) {
            let mutable = self.advance() == Kind::Var;
            let name = self.name()?;
            self.expect("=", "expected '=' and an initial value")?;
            let value = Box::new(self.expression()?);
            return Ok(Expr::Declare { name, mutable, value, span });
        }
        let target = self.expression()?;
        let span = self.span();
        let operator = match self.kind() {
            Kind::Symbol(found @ ("=" | "+=" | "-=")) => *found,
            _ => return Ok(target),
        };
        self.advance();
        let value = self.expression()?;
        match target {
            Expr::Variable(name, at) => {
                let value = match operator.strip_suffix('=') {
                    Some("") | None => value,
                    Some(arithmetic) => {
                        let current = Expr::Variable(name.clone(), at);
                        extend(current, Step::Send(message(arithmetic, vec![value], span)))
                    }
                };
                Ok(Expr::Assign(name, Box::new(value), span))
            }
            Expr::Chain(head, mut steps) if operator == "=" => match steps.pop() {
                Some(Step::Index(mut index)) => {
                    index.selector = "set".into();
                    index.arguments.push(value);
                    steps.push(Step::Send(index));
                    Ok(Expr::Chain(head, steps))
                }
                _ => self.fail("only a name or an index can be assigned"),
            },
            _ => self.fail("only a name or an index can be assigned"),
        }
    }

    fn expression(&mut self) -> Result<Expr, Error> {
        self.depth = self.depth.saturating_add(1);
        if self.depth > self.max_depth {
            return Err(Error::new(ErrorKind::Limit("nesting"), self.span()));
        }
        let expression = match self.kind() {
            Kind::Return => self.returned(),
            _ => self.binary(1),
        };
        self.depth = self.depth.saturating_sub(1);
        expression
    }

    fn returned(&mut self) -> Result<Expr, Error> {
        let span = self.span();
        self.advance();
        let bare = matches!(self.kind(), Kind::Newline | Kind::Eof) || self.at("}") || self.at(")");
        let value = match bare {
            true => Expr::Literal(Literal::Null, span),
            false => self.expression()?,
        };
        Ok(Expr::Return(Box::new(value), span))
    }

    fn binary(&mut self, minimum: u8) -> Result<Expr, Error> {
        let mut left = self.prefixed()?;
        loop {
            let Kind::Symbol(symbol) = *self.kind() else {
                return Ok(left);
            };
            let Some(level) = precedence(symbol).filter(|level| *level >= minimum) else {
                return Ok(left);
            };
            let span = self.span();
            self.advance();
            let right = match self.kind() {
                Kind::Return => self.expression()?,
                _ => self.binary(level + 1)?,
            };
            let step = match symbol {
                "?:" => Step::OrElse(Box::new(right), span),
                "&&" => Step::Send(message("and", vec![deferred(right, span)], span)),
                "||" => Step::Send(message("or", vec![deferred(right, span)], span)),
                operator => Step::Send(message(operator, vec![right], span)),
            };
            left = extend(left, step);
        }
    }

    fn prefixed(&mut self) -> Result<Expr, Error> {
        let mut prefixes = Vec::new();
        while self.at("!") || self.at("-") {
            let span = self.span();
            if self.eat("-") {
                if let Kind::Int(magnitude) = *self.kind() {
                    let value = 0i64.checked_sub_unsigned(magnitude);
                    let value = value.ok_or_else(|| Error::new(ErrorKind::Overflow, span))?;
                    self.advance();
                    let literal = Expr::Literal(Literal::Int(value), span);
                    let operand = self.postfix(literal)?;
                    return Ok(apply_prefixes(operand, prefixes));
                }
                prefixes.push(("negate", span));
            } else {
                self.advance();
                prefixes.push(("not", span));
            }
        }
        let primary = self.primary()?;
        let operand = self.postfix(primary)?;
        Ok(apply_prefixes(operand, prefixes))
    }

    fn postfix(&mut self, mut receiver: Expr) -> Result<Expr, Error> {
        loop {
            let span = self.span();
            if self.eat("[") {
                let index = self.expression()?;
                self.expect("]", "expected ']'")?;
                receiver = extend(receiver, Step::Index(message("get", vec![index], span)));
                continue;
            }
            let safe = self.at("?.");
            if !safe && !self.at(".") {
                return Ok(receiver);
            }
            self.advance();
            let span = self.span();
            let selector = self.name()?;
            let arguments = self.arguments()?;
            let sent = Message { selector, arguments, span };
            let step = if safe { Step::SafeSend(sent) } else { Step::Send(sent) };
            receiver = extend(receiver, step);
        }
    }

    fn arguments(&mut self) -> Result<Vec<Expr>, Error> {
        let mut arguments = Vec::new();
        if self.eat("(") {
            while !self.eat(")") {
                arguments.push(self.expression()?);
                if !self.eat(",") {
                    self.expect(")", "expected ',' or ')'")?;
                    break;
                }
            }
        }
        if !self.at("{") {
            return Ok(arguments);
        }
        arguments.push(self.lambda()?);
        if *self.kind() == Kind::Else {
            self.advance();
            self.skip_newlines();
            let span = self.span();
            let otherwise = match self.at("{") {
                true => self.lambda()?,
                false => deferred(self.expression()?, span),
            };
            arguments.push(otherwise);
        }
        Ok(arguments)
    }

    fn lambda(&mut self) -> Result<Expr, Error> {
        let span = self.span();
        self.advance();
        self.skip_newlines();
        let parameters = self.lambda_parameters();
        let implicit = parameters.is_empty();
        let body = self.statements()?;
        Ok(Expr::Lambda(Box::new(Lambda { parameters, implicit, body, span })))
    }

    fn lambda_parameters(&mut self) -> Vec<Rc<str>> {
        let mut parameters: Vec<Rc<str>> = Vec::new();
        let mut offset = 0;
        while let Kind::Name(name) = self.kind_at(offset) {
            parameters.push(Rc::from(name.as_str()));
            match self.kind_at(offset + 1) {
                Kind::Symbol(",") => offset += 2,
                Kind::Symbol("->") => {
                    self.position = self.position.saturating_add(offset + 2);
                    return parameters;
                }
                _ => break,
            }
        }
        Vec::new()
    }

    fn primary(&mut self) -> Result<Expr, Error> {
        let span = self.span();
        let literal = |value| Ok(Expr::Literal(value, span));
        if self.at("{") {
            return self.lambda();
        }
        match self.advance() {
            Kind::Int(value) => match i64::try_from(value) {
                Ok(value) => literal(Literal::Int(value)),
                Err(_) => Err(Error::new(ErrorKind::Overflow, span)),
            },
            Kind::Str(value) => Ok(text(value, span)),
            Kind::TemplateStart(value) => self.template(value, span),
            Kind::True => literal(Literal::Bool(true)),
            Kind::False => literal(Literal::Bool(false)),
            Kind::Null => literal(Literal::Null),
            Kind::Name(name) => {
                if !self.at("(") && !self.at("{") {
                    return Ok(Expr::Variable(name.into(), span));
                }
                let arguments = self.arguments()?;
                Ok(Expr::Call(Box::new(Message { selector: name.into(), arguments, span })))
            }
            Kind::Symbol("(") => {
                let inner = self.expression()?;
                self.expect(")", "expected ')'")?;
                Ok(inner)
            }
            Kind::Symbol("[") => self.collection(span),
            _ => Err(Error::new(ErrorKind::Parse("expected a value".into()), span)),
        }
    }

    fn template(&mut self, start: String, span: Span) -> Result<Expr, Error> {
        let mut result = text(start, span);
        loop {
            let inner = self.expression()?;
            let shown = extend(inner, Step::Send(message("toString", Vec::new(), span)));
            result = extend(result, Step::Send(message("+", vec![shown], span)));
            let (part, last) = match self.advance() {
                Kind::TemplateMiddle(part) => (part, false),
                Kind::TemplateEnd(part) => (part, true),
                _ => return self.fail("expected '}' to close the interpolation"),
            };
            let tail = message("+", vec![text(part, span)], span);
            result = extend(result, Step::Send(tail));
            if last {
                return Ok(result);
            }
        }
    }

    fn collection(&mut self, span: Span) -> Result<Expr, Error> {
        if self.eat(":") {
            self.expect("]", "expected ']' after '[:'")?;
            return Ok(Expr::Map(Vec::new(), span));
        }
        let mut items = Vec::new();
        let mut entries = Vec::new();
        while !self.eat("]") {
            let item = self.expression()?;
            if self.eat(":") {
                entries.push((item, self.expression()?));
            } else {
                items.push(item);
            }
            if !items.is_empty() && !entries.is_empty() {
                return self.fail("a collection is either a list or a map");
            }
            if !self.eat(",") {
                self.expect("]", "expected ',' or ']'")?;
                break;
            }
        }
        match entries.is_empty() {
            true => Ok(Expr::List(items, span)),
            false => Ok(Expr::Map(entries, span)),
        }
    }
}

fn apply_prefixes(mut operand: Expr, mut prefixes: Vec<(&str, Span)>) -> Expr {
    while let Some((selector, span)) = prefixes.pop() {
        operand = extend(operand, Step::Send(message(selector, Vec::new(), span)));
    }
    operand
}

pub(crate) fn parse(source: &str, max_depth: usize) -> Result<Program, Error> {
    let tokens = tokenize(source)?;
    Parser { tokens, position: 0, depth: 0, max_depth }.program()
}

use crate::ast::{Block, Definition, Expr, Literal, Message, Program};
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

    fn expect(&mut self, kind: Kind, message: &str) -> Result<(), Error> {
        if *self.kind() != kind {
            return self.fail(message);
        }
        self.advance();
        Ok(())
    }

    fn skip_ends(&mut self) {
        while *self.kind() == Kind::End {
            self.advance();
        }
    }

    fn program(&mut self) -> Result<Program, Error> {
        let span = self.span();
        let mut definitions = Vec::new();
        let mut body = Vec::new();
        self.skip_ends();
        while *self.kind() != Kind::Eof {
            if self.starts_definition() {
                definitions.push(self.definition()?);
            } else {
                body.push(self.expression()?);
            }
            if !matches!(self.kind(), Kind::End | Kind::Eof) {
                return self.fail("expected end of statement");
            }
            self.skip_ends();
        }
        let body = Block { parameters: Vec::new(), body, span };
        Ok(Program { definitions, body })
    }

    fn starts_definition(&self) -> bool {
        matches!(self.kind(), Kind::Ident(name) if name == "def")
            && matches!(self.kind_at(1), Kind::Ident(_) | Kind::Keyword(_))
    }

    fn definition(&mut self) -> Result<Definition, Error> {
        self.advance();
        let mut selector = String::new();
        let mut parameters = Vec::new();
        if let Kind::Ident(name) = self.kind().clone() {
            self.advance();
            selector = name;
        }
        while let Kind::Keyword(part) = self.kind().clone() {
            self.advance();
            selector.push_str(&part);
            let Kind::Ident(name) = self.advance() else {
                return self.fail("expected a parameter name");
            };
            parameters.push(Rc::from(name));
        }
        if *self.kind() != Kind::OpenBlock {
            return self.fail("expected '[' to open the definition body");
        }
        let mut body = self.block()?;
        if !body.parameters.is_empty() {
            return self.fail("a definition body takes no block parameters");
        }
        body.parameters = parameters;
        Ok(Definition { selector: selector.into(), body })
    }

    fn expression(&mut self) -> Result<Expr, Error> {
        self.depth = self.depth.saturating_add(1);
        if self.depth > self.max_depth {
            return Err(Error::new(ErrorKind::Limit("nesting"), self.span()));
        }
        let expression = self.unnested_expression();
        self.depth = self.depth.saturating_sub(1);
        expression
    }

    fn unnested_expression(&mut self) -> Result<Expr, Error> {
        let span = self.span();
        if let Kind::Ident(name) = self.kind().clone()
            && *self.kind_at(1) == Kind::Assign
        {
            self.advance();
            self.advance();
            let value = self.expression()?;
            return Ok(Expr::Assign(name.into(), Box::new(value), span));
        }
        if *self.kind() == Kind::Caret {
            self.advance();
            let value = self.expression()?;
            return Ok(Expr::Return(Box::new(value), span));
        }
        if matches!(self.kind(), Kind::Keyword(_)) {
            return Ok(Expr::Word(self.keyword_message()?));
        }
        self.cascade()
    }

    fn cascade(&mut self) -> Result<Expr, Error> {
        let receiver = self.primary()?;
        let mut messages = Vec::new();
        self.unary_messages(&mut messages);
        self.binary_messages(&mut messages)?;
        if matches!(self.kind(), Kind::Keyword(_)) {
            messages.push(self.keyword_message()?);
        }
        if *self.kind() != Kind::Semicolon {
            return Ok(chain(receiver, messages));
        }
        let Some(last) = messages.pop() else {
            return self.fail("';' needs a message before it");
        };
        let mut cascaded = vec![last];
        while *self.kind() == Kind::Semicolon {
            self.advance();
            cascaded.push(self.cascaded_message()?);
        }
        Ok(Expr::Cascade(Box::new(chain(receiver, messages)), cascaded))
    }

    fn cascaded_message(&mut self) -> Result<Message, Error> {
        let span = self.span();
        match self.kind().clone() {
            Kind::Ident(name) => {
                self.advance();
                Ok(Message { selector: name.into(), arguments: Vec::new(), span })
            }
            Kind::Operator(operator) => {
                self.advance();
                let argument = self.unary_operand()?;
                Ok(Message { selector: operator.into(), arguments: vec![argument], span })
            }
            Kind::Keyword(_) => self.keyword_message(),
            _ => self.fail("expected a message after ';'"),
        }
    }

    fn keyword_message(&mut self) -> Result<Message, Error> {
        let span = self.span();
        let mut selector = String::new();
        let mut arguments = Vec::new();
        while let Kind::Keyword(part) = self.kind().clone() {
            self.advance();
            selector.push_str(&part);
            arguments.push(self.binary_operand()?);
        }
        Ok(Message { selector: selector.into(), arguments, span })
    }

    fn binary_operand(&mut self) -> Result<Expr, Error> {
        let receiver = self.primary()?;
        let mut messages = Vec::new();
        self.unary_messages(&mut messages);
        self.binary_messages(&mut messages)?;
        Ok(chain(receiver, messages))
    }

    fn unary_operand(&mut self) -> Result<Expr, Error> {
        let receiver = self.primary()?;
        let mut messages = Vec::new();
        self.unary_messages(&mut messages);
        Ok(chain(receiver, messages))
    }

    fn unary_messages(&mut self, messages: &mut Vec<Message>) {
        loop {
            let span = self.span();
            let Kind::Ident(name) = self.kind().clone() else {
                return;
            };
            self.advance();
            messages.push(Message { selector: name.into(), arguments: Vec::new(), span });
        }
    }

    fn binary_messages(&mut self, messages: &mut Vec<Message>) -> Result<(), Error> {
        loop {
            let span = self.span();
            let Kind::Operator(operator) = self.kind().clone() else {
                return Ok(());
            };
            self.advance();
            let argument = self.unary_operand()?;
            messages.push(Message { selector: operator.into(), arguments: vec![argument], span });
        }
    }

    fn primary(&mut self) -> Result<Expr, Error> {
        let span = self.span();
        let literal = |value| Ok(Expr::Literal(value, span));
        if *self.kind() == Kind::OpenBlock {
            return Ok(Expr::Block(self.block()?));
        }
        match self.advance() {
            Kind::Int(value) => literal(Literal::Int(value)),
            Kind::Str(text) => literal(Literal::Str(text.into())),
            Kind::Symbol(name) => literal(Literal::Symbol(name.into())),
            Kind::Ident(name) => match name.as_str() {
                "nil" => literal(Literal::Nil),
                "true" => literal(Literal::Bool(true)),
                "false" => literal(Literal::Bool(false)),
                _ => Ok(Expr::Variable(name.into(), span)),
            },
            Kind::OpenParen => {
                let inner = self.expression()?;
                self.expect(Kind::CloseParen, "expected ')'")?;
                Ok(inner)
            }
            Kind::OpenArray => self.array(span),
            Kind::OpenMap => self.map(span),
            _ => Err(Error::new(ErrorKind::Parse("expected a value".into()), span)),
        }
    }

    fn array(&mut self, span: Span) -> Result<Expr, Error> {
        let mut items = Vec::new();
        while *self.kind() != Kind::CloseParen {
            if !matches!(
                self.kind(),
                Kind::Int(_)
                    | Kind::Str(_)
                    | Kind::Symbol(_)
                    | Kind::Ident(_)
                    | Kind::OpenArray
                    | Kind::OpenMap
                    | Kind::OpenParen
            ) {
                return self.fail("expected an array item or ')'");
            }
            self.depth = self.depth.saturating_add(1);
            if self.depth > self.max_depth {
                return Err(Error::new(ErrorKind::Limit("nesting"), self.span()));
            }
            items.push(self.primary()?);
            self.depth = self.depth.saturating_sub(1);
        }
        self.advance();
        Ok(Expr::Array(items, span))
    }

    fn map(&mut self, span: Span) -> Result<Expr, Error> {
        let mut entries = Vec::new();
        while *self.kind() != Kind::CloseBrace {
            let key: Rc<str> = match self.advance() {
                Kind::Keyword(mut name) => {
                    name.pop();
                    name.into()
                }
                _ => return self.fail("expected 'key:' or '}'"),
            };
            entries.push((key, self.expression()?));
            if *self.kind() != Kind::Comma {
                break;
            }
            self.advance();
        }
        self.expect(Kind::CloseBrace, "expected ',' or '}'")?;
        Ok(Expr::Map(entries, span))
    }

    fn block(&mut self) -> Result<Block, Error> {
        let span = self.span();
        self.advance();
        let parameters = self.block_parameters();
        let mut body = Vec::new();
        self.skip_ends();
        while *self.kind() != Kind::CloseBlock {
            body.push(self.expression()?);
            if !matches!(self.kind(), Kind::End | Kind::CloseBlock) {
                return self.fail("expected end of statement or ']'");
            }
            self.skip_ends();
        }
        self.advance();
        Ok(Block { parameters, body, span })
    }

    fn block_parameters(&mut self) -> Vec<Rc<str>> {
        let mut parameters: Vec<Rc<str>> = Vec::new();
        while let Kind::Symbol(name) = self.kind_at(parameters.len()) {
            parameters.push(Rc::from(name.as_str()));
        }
        let separated = matches!(self.kind_at(parameters.len()), Kind::Operator(o) if o == "|");
        if parameters.is_empty() || !separated {
            return Vec::new();
        }
        self.position = self.position.saturating_add(parameters.len() + 1);
        parameters
    }
}

fn chain(receiver: Expr, messages: Vec<Message>) -> Expr {
    if messages.is_empty() {
        receiver
    } else {
        Expr::Chain(Box::new(receiver), messages)
    }
}

pub(crate) fn parse(source: &str, max_depth: usize) -> Result<Program, Error> {
    let tokens = tokenize(source)?;
    Parser { tokens, position: 0, depth: 0, max_depth }.program()
}

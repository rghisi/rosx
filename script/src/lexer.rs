use crate::error::{Error, ErrorKind, Span};
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Kind {
    Int(u64),
    Str(String),
    TemplateStart(String),
    TemplateMiddle(String),
    TemplateEnd(String),
    Name(String),
    Val,
    Var,
    Fun,
    Return,
    Else,
    True,
    False,
    Null,
    Symbol(&'static str),
    Newline,
    Eof,
}

#[derive(Debug, Clone)]
pub(crate) struct Token {
    pub(crate) kind: Kind,
    pub(crate) span: Span,
}

#[derive(Clone, Copy, PartialEq)]
enum Group {
    Paren,
    Bracket,
    Brace,
    Template,
}

const SYMBOLS: [&str; 34] = [
    "..<", "==", "!=", "<=", ">=", "&&", "||", "?:", "?.", "..", "->", "+=", "-=", "+", "-", "*",
    "/", "%", "<", ">", "!", "=", ".", ",", ":", ";", "(", ")", "[", "]", "{", "}", "?", "&",
];

struct Lexer<'a> {
    rest: &'a str,
    span: Span,
    groups: Vec<Group>,
    tokens: Vec<Token>,
}

fn is_name_start(c: char) -> bool {
    c.is_ascii_alphabetic() || c == '_'
}

fn is_name_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn word(name: &str) -> Kind {
    match name {
        "val" => Kind::Val,
        "var" => Kind::Var,
        "fun" => Kind::Fun,
        "return" => Kind::Return,
        "else" => Kind::Else,
        "true" => Kind::True,
        "false" => Kind::False,
        "null" => Kind::Null,
        _ => Kind::Name(name.into()),
    }
}

impl<'a> Lexer<'a> {
    fn peek(&self) -> Option<char> {
        self.rest.chars().next()
    }

    fn bump(&mut self) -> Option<char> {
        let mut chars = self.rest.chars();
        let c = chars.next()?;
        self.rest = chars.as_str();
        if c == '\n' {
            self.span.line = self.span.line.saturating_add(1);
            self.span.col = 1;
        } else {
            self.span.col = self.span.col.saturating_add(1);
        }
        Some(c)
    }

    fn take_while(&mut self, accept: impl Fn(char) -> bool) -> &'a str {
        let start = self.rest;
        while self.peek().is_some_and(&accept) {
            self.bump();
        }
        start.get(..start.len() - self.rest.len()).unwrap_or_default()
    }

    fn eat(&mut self, text: &str) -> bool {
        if !self.rest.starts_with(text) {
            return false;
        }
        for _ in text.chars() {
            self.bump();
        }
        true
    }

    fn fail<T>(&self, message: &str, span: Span) -> Result<T, Error> {
        Err(Error::new(ErrorKind::Lex(message.into()), span))
    }

    fn push(&mut self, kind: Kind, span: Span) {
        let continues = matches!(
            kind,
            Kind::Else | Kind::Symbol("." | "?." | "?:" | "&&" | "||")
        );
        if continues && self.last() == Some(&Kind::Newline) {
            self.tokens.pop();
        }
        self.tokens.push(Token { kind, span });
    }

    fn last(&self) -> Option<&Kind> {
        self.tokens.last().map(|token| &token.kind)
    }

    fn line_break(&mut self, span: Span) {
        let ignored = matches!(
            self.groups.last(),
            Some(Group::Paren | Group::Bracket | Group::Template)
        );
        let unfinished = match self.last() {
            None | Some(Kind::Newline) => true,
            Some(Kind::Symbol(symbol)) => !matches!(*symbol, ")" | "]" | "}"),
            _ => false,
        };
        if !ignored && !unfinished {
            self.push(Kind::Newline, span);
        }
    }

    fn string(&mut self, mut interpolated: bool, span: Span) -> Result<(), Error> {
        let mut text = String::new();
        loop {
            let Some(c) = self.bump() else {
                return self.fail("unterminated string", span);
            };
            match c {
                '"' => {
                    let kind = match interpolated {
                        true => Kind::TemplateEnd(text),
                        false => Kind::Str(text),
                    };
                    self.push(kind, span);
                    return Ok(());
                }
                '\\' => match self.bump() {
                    Some('n') => text.push('\n'),
                    Some('t') => text.push('\t'),
                    Some(other) => text.push(other),
                    None => return self.fail("unterminated string", span),
                },
                '$' if self.peek() == Some('{') || self.peek().is_some_and(is_name_start) => {
                    let part = core::mem::take(&mut text);
                    let kind = match interpolated {
                        true => Kind::TemplateMiddle(part),
                        false => Kind::TemplateStart(part),
                    };
                    interpolated = true;
                    self.push(kind, span);
                    if self.eat("{") {
                        self.groups.push(Group::Template);
                        return Ok(());
                    }
                    let start = self.span;
                    let name = self.take_while(is_name_char);
                    self.push(word(name), start);
                }
                other => text.push(other),
            }
        }
    }

    fn comment(&mut self, span: Span) -> Result<bool, Error> {
        if self.rest.starts_with("//") || (self.tokens.is_empty() && self.rest.starts_with("#!")) {
            self.take_while(|c| c != '\n');
            return Ok(true);
        }
        if !self.eat("/*") {
            return Ok(false);
        }
        while !self.eat("*/") {
            if self.bump().is_none() {
                return self.fail("unterminated comment", span);
            }
        }
        Ok(true)
    }

    fn symbol(&mut self, symbol: &'static str, span: Span) -> Result<(), Error> {
        match symbol {
            "(" => self.groups.push(Group::Paren),
            "[" => self.groups.push(Group::Bracket),
            "{" => self.groups.push(Group::Brace),
            "}" if self.groups.last() == Some(&Group::Template) => {
                self.groups.pop();
                return self.string(true, span);
            }
            ")" | "]" | "}" => {
                self.groups.pop();
            }
            _ => {}
        }
        let kind = match symbol {
            ";" => Kind::Newline,
            "?" | "&" => return self.fail("unexpected character", span),
            _ => Kind::Symbol(symbol),
        };
        self.push(kind, span);
        Ok(())
    }

    fn next_token(&mut self, c: char, span: Span) -> Result<(), Error> {
        if matches!(c, ' ' | '\t' | '\r') {
            self.bump();
        } else if c == '\n' {
            self.bump();
            self.line_break(span);
        } else if self.comment(span)? {
        } else if c == '"' {
            self.bump();
            self.string(false, span)?;
        } else if c.is_ascii_digit() {
            let digits = self.take_while(|c| c.is_ascii_digit() || c == '_');
            let mut after = self.rest.chars();
            if after.next() == Some('.') && after.next().is_some_and(|c| c.is_ascii_digit()) {
                return self.fail("floating point numbers are not supported", span);
            }
            let value = digits
                .replace('_', "")
                .parse()
                .map_err(|_| Error::new(ErrorKind::Overflow, span))?;
            self.push(Kind::Int(value), span);
        } else if is_name_start(c) {
            let name = self.take_while(is_name_char);
            self.push(word(name), span);
        } else if let Some(symbol) = SYMBOLS.iter().find(|symbol| self.eat(symbol)) {
            self.symbol(symbol, span)?;
        } else {
            return self.fail(&format!("unexpected character '{c}'"), span);
        }
        Ok(())
    }
}

pub(crate) fn tokenize(source: &str) -> Result<Vec<Token>, Error> {
    let mut lexer = Lexer {
        rest: source,
        span: Span { line: 1, col: 1 },
        groups: Vec::new(),
        tokens: Vec::new(),
    };
    while let Some(c) = lexer.peek() {
        lexer.next_token(c, lexer.span)?;
    }
    lexer.push(Kind::Eof, lexer.span);
    Ok(lexer.tokens)
}

use crate::error::{Error, ErrorKind, Span};
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Kind {
    Int(i64),
    Str(String),
    Ident(String),
    Keyword(String),
    Symbol(String),
    Operator(String),
    Assign,
    Caret,
    Semicolon,
    Comma,
    OpenParen,
    CloseParen,
    OpenBlock,
    CloseBlock,
    OpenArray,
    OpenMap,
    CloseBrace,
    End,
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
    Block,
    Array,
    Map,
}

struct Lexer<'a> {
    rest: core::str::Chars<'a>,
    span: Span,
    groups: Vec<Group>,
    tokens: Vec<Token>,
}

const OPERATOR_CHARS: &str = "+-*/<>=~&|%!?";

fn is_name_start(c: char) -> bool {
    c.is_ascii_alphabetic() || c == '_'
}

fn is_name_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

impl Lexer<'_> {
    fn peek(&self) -> Option<char> {
        self.rest.clone().next()
    }

    fn peek_second(&self) -> Option<char> {
        self.rest.clone().nth(1)
    }

    fn bump(&mut self) -> Option<char> {
        let c = self.rest.next()?;
        if c == '\n' {
            self.span.line = self.span.line.saturating_add(1);
            self.span.col = 1;
        } else {
            self.span.col = self.span.col.saturating_add(1);
        }
        Some(c)
    }

    fn take_while(&mut self, first: char, accept: impl Fn(char) -> bool) -> String {
        let mut text = String::from(first);
        while let Some(c) = self.peek().filter(|c| accept(*c)) {
            text.push(c);
            self.bump();
        }
        text
    }

    fn push(&mut self, kind: Kind, span: Span) {
        self.tokens.push(Token { kind, span });
    }

    fn after_value(&self) -> bool {
        matches!(
            self.tokens.last().map(|token| &token.kind),
            Some(
                Kind::Int(_)
                    | Kind::Str(_)
                    | Kind::Ident(_)
                    | Kind::Symbol(_)
                    | Kind::CloseParen
                    | Kind::CloseBlock
                    | Kind::CloseBrace
            )
        )
    }

    fn line_break(&mut self, span: Span) {
        let inside_brackets = matches!(
            self.groups.last(),
            Some(Group::Paren | Group::Array | Group::Map)
        );
        let unfinished = matches!(
            self.tokens.last().map(|token| &token.kind),
            None | Some(
                Kind::End
                    | Kind::Operator(_)
                    | Kind::Keyword(_)
                    | Kind::Assign
                    | Kind::Comma
                    | Kind::Semicolon
                    | Kind::OpenBlock
            )
        );
        if !inside_brackets && !unfinished {
            self.push(Kind::End, span);
        }
    }

    fn open(&mut self, group: Group, kind: Kind, span: Span) {
        self.groups.push(group);
        self.push(kind, span);
    }

    fn close(&mut self, kind: Kind, span: Span) {
        self.groups.pop();
        self.push(kind, span);
    }

    fn string(&mut self, quote: char, span: Span) -> Result<(), Error> {
        let mut text = String::new();
        loop {
            let unterminated = || Error::new(ErrorKind::Lex("unterminated string".into()), span);
            let c = self.bump().ok_or_else(unterminated)?;
            if c == quote {
                break;
            }
            if c != '\\' {
                text.push(c);
                continue;
            }
            text.push(match self.bump().ok_or_else(unterminated)? {
                'n' => '\n',
                't' => '\t',
                other => other,
            });
        }
        self.push(Kind::Str(text), span);
        Ok(())
    }

    fn number(&mut self, first: char, span: Span) -> Result<(), Error> {
        let text = self.take_while(first, |c| c.is_ascii_digit());
        if self.peek() == Some('.') && self.peek_second().is_some_and(|c| c.is_ascii_digit()) {
            let message = "floating point numbers are not supported";
            return Err(Error::new(ErrorKind::Lex(message.into()), span));
        }
        let value = text
            .parse()
            .map_err(|_| Error::new(ErrorKind::Overflow, span))?;
        self.push(Kind::Int(value), span);
        Ok(())
    }

    fn next_token(&mut self, c: char, span: Span) -> Result<(), Error> {
        match c {
            ' ' | '\t' | '\r' => {}
            '\n' => self.line_break(span),
            '.' => self.push(Kind::End, span),
            '#' if self.peek() == Some('(') => {
                self.bump();
                self.open(Group::Array, Kind::OpenArray, span);
            }
            '#' if self.peek() == Some('{') => {
                self.bump();
                self.open(Group::Map, Kind::OpenMap, span);
            }
            '#' => while self.peek().is_some_and(|c| c != '\n') {
                self.bump();
            },
            '(' => self.open(Group::Paren, Kind::OpenParen, span),
            ')' => self.close(Kind::CloseParen, span),
            '[' => self.open(Group::Block, Kind::OpenBlock, span),
            ']' => self.close(Kind::CloseBlock, span),
            '}' => self.close(Kind::CloseBrace, span),
            ';' => {
                if matches!(self.tokens.last(), Some(Token { kind: Kind::End, .. })) {
                    self.tokens.pop();
                }
                self.push(Kind::Semicolon, span);
            }
            ',' => self.push(Kind::Comma, span),
            '^' => self.push(Kind::Caret, span),
            '\'' | '"' => self.string(c, span)?,
            ':' => match self.peek() {
                Some(next) if is_name_start(next) => {
                    self.bump();
                    let name = self.take_while(next, is_name_char);
                    self.push(Kind::Symbol(name), span);
                }
                _ => return Err(Error::new(ErrorKind::Lex("stray ':'".into()), span)),
            },
            '-' if self.peek().is_some_and(|c| c.is_ascii_digit())
                && (!self.after_value() || self.groups.last() == Some(&Group::Array)) =>
            {
                self.number(c, span)?;
            }
            c if c.is_ascii_digit() => self.number(c, span)?,
            c if is_name_start(c) => {
                let mut name = self.take_while(c, is_name_char);
                if self.peek() == Some(':') {
                    self.bump();
                    name.push(':');
                    self.push(Kind::Keyword(name), span);
                } else {
                    self.push(Kind::Ident(name), span);
                }
            }
            c if OPERATOR_CHARS.contains(c) => {
                let operator = self.take_while(c, |c| OPERATOR_CHARS.contains(c));
                let kind = match operator.as_str() {
                    "=" => Kind::Assign,
                    _ => Kind::Operator(operator),
                };
                self.push(kind, span);
            }
            other => {
                let message = format!("unexpected character '{other}'");
                return Err(Error::new(ErrorKind::Lex(message), span));
            }
        }
        Ok(())
    }
}

pub(crate) fn tokenize(source: &str) -> Result<Vec<Token>, Error> {
    let mut lexer = Lexer {
        rest: source.chars(),
        span: Span { line: 1, col: 1 },
        groups: Vec::new(),
        tokens: Vec::new(),
    };
    loop {
        let span = lexer.span;
        let Some(c) = lexer.bump() else {
            lexer.push(Kind::Eof, span);
            return Ok(lexer.tokens);
        };
        lexer.next_token(c, span)?;
    }
}

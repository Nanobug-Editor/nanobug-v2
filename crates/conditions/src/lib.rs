//! A bounded condition grammar shared by commands and key bindings.
use std::{fmt, str::FromStr};

pub trait Lookup {
    fn fact(&self, path: &str) -> Option<Fact<'_>>;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Bool,
    Text,
}

/// The names the host publishes to both key bindings and compositions.
pub fn context_kind(path: &str) -> Option<Kind> {
    match path {
        "focus" | "mode" | "modal" | "profile" | "vim.position" | "vim.operator" => {
            Some(Kind::Text)
        }
        "text" | "results.active" | "vim.enabled" | "vim.pending" | "vim.has_count" => {
            Some(Kind::Bool)
        }
        _ if path.starts_with("host.") || path.starts_with("plugin.") => Some(Kind::Bool),
        _ => None,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fact<'a> {
    Bool(bool),
    Text(&'a str),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct When {
    source: String,
    expr: Expr,
}

impl When {
    pub fn source(&self) -> &str {
        &self.source
    }

    /// Visit every operand at load time, including branches that may be skipped.
    pub fn validate<E>(&self, mut check: impl FnMut(&str, Kind) -> Result<(), E>) -> Result<(), E> {
        self.expr.validate(&mut check)
    }

    /// Unknown (including wrong-typed) operands propagate through negation.
    pub fn evaluate(&self, cx: &impl Lookup) -> Option<bool> {
        self.evaluate_with(|key| cx.fact(key))
    }

    /// Composition callers can enrich the same condition language with prior named results.
    pub fn evaluate_with<'a>(&self, lookup: impl Fn(&str) -> Option<Fact<'a>>) -> Option<bool> {
        self.expr.evaluate(&lookup)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Expr {
    Literal(bool),
    Test(String, Expected),
    Not(Box<Expr>),
    All(Vec<Expr>),
    Any(Vec<Expr>),
}
#[derive(Clone, Debug, PartialEq, Eq)]
enum Expected {
    Bool(bool),
    Text(String),
}

impl Expr {
    fn validate<E>(&self, check: &mut impl FnMut(&str, Kind) -> Result<(), E>) -> Result<(), E> {
        match self {
            Self::Literal(_) => Ok(()),
            Self::Test(key, expected) => check(
                key,
                match expected {
                    Expected::Bool(_) => Kind::Bool,
                    Expected::Text(_) => Kind::Text,
                },
            ),
            Self::Not(expr) => expr.validate(check),
            Self::All(terms) | Self::Any(terms) => {
                terms.iter().try_for_each(|term| term.validate(check))
            }
        }
    }

    fn evaluate<'a>(&self, lookup: &impl Fn(&str) -> Option<Fact<'a>>) -> Option<bool> {
        Some(match self {
            Self::Literal(b) => *b,
            Self::Test(key, expected) => match (lookup(key)?, expected) {
                (Fact::Bool(b), Expected::Bool(value)) => b == *value,
                (Fact::Text(text), Expected::Text(value)) => text == value,
                _ => return None,
            },
            Self::Not(e) => !e.evaluate(lookup)?,
            Self::All(terms) => terms
                .iter()
                .try_fold(true, |b, term| Some(b & term.evaluate(lookup)?))?,
            Self::Any(terms) => terms
                .iter()
                .try_fold(false, |b, term| Some(b | term.evaluate(lookup)?))?,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WhenError {
    /// UTF-8 byte offset in the original condition.
    pub offset: usize,
    pub reason: &'static str,
}

impl fmt::Display for WhenError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} at byte {}", self.reason, self.offset)
    }
}
impl std::error::Error for WhenError {}

impl FromStr for When {
    type Err = WhenError;
    fn from_str(source: &str) -> Result<Self, Self::Err> {
        let mut parser = Parser {
            source,
            rest: source,
        };
        let expr = parser.or(0)?;
        if !parser.rest.trim().is_empty() {
            return Err(parser.error("unexpected_token"));
        }
        Ok(Self {
            source: source.into(),
            expr,
        })
    }
}

pub fn valid_segment(segment: &str) -> bool {
    !segment.is_empty()
        && segment
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

pub fn valid_path(name: &str) -> bool {
    name.split('.').all(valid_segment)
}

struct Parser<'a> {
    source: &'a str,
    rest: &'a str,
}

impl Parser<'_> {
    fn error(&self, reason: &'static str) -> WhenError {
        WhenError {
            offset: self.source.len() - self.rest.trim_start().len(),
            reason,
        }
    }

    fn take(&mut self, token: &str) -> bool {
        self.rest = self.rest.trim_start();
        if let Some(rest) = self.rest.strip_prefix(token) {
            self.rest = rest;
            true
        } else {
            false
        }
    }

    fn or(&mut self, depth: u8) -> Result<Expr, WhenError> {
        let first = self.and(depth)?;
        if !self.take("||") {
            return Ok(first);
        }
        let mut terms = vec![first];
        loop {
            terms.push(self.and(depth)?);
            if !self.take("||") {
                return Ok(Expr::Any(terms));
            }
        }
    }

    fn and(&mut self, depth: u8) -> Result<Expr, WhenError> {
        let first = self.atom(depth)?;
        if !self.take("&&") {
            return Ok(first);
        }
        let mut terms = vec![first];
        loop {
            terms.push(self.atom(depth)?);
            if !self.take("&&") {
                return Ok(Expr::All(terms));
            }
        }
    }

    fn atom(&mut self, depth: u8) -> Result<Expr, WhenError> {
        if depth > 48 {
            return Err(self.error("nesting_limit"));
        }
        if self.take("!") {
            return Ok(Expr::Not(Box::new(self.atom(depth + 1)?)));
        }
        if self.take("(") {
            let value = self.or(depth + 1)?;
            if !self.take(")") {
                return Err(self.error("expected_closing_parenthesis"));
            }
            return Ok(value);
        }
        let len = self
            .rest
            .bytes()
            .take_while(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.'))
            .count();
        let (name, rest) = self.rest.split_at(len);
        if !valid_path(name) || name.as_bytes()[0].is_ascii_digit() {
            return Err(self.error("expected_variable"));
        }
        self.rest = rest;
        if matches!(name, "true" | "false") {
            return Ok(Expr::Literal(name == "true"));
        }
        let negate = self.take("!=");
        let expected = if negate || self.take("==") {
            if self.take("true") {
                Expected::Bool(true)
            } else if self.take("false") {
                Expected::Bool(false)
            } else if self.take("\"") {
                let Some((value, rest)) = self.rest.split_once('"') else {
                    return Err(self.error("unterminated_string"));
                };
                self.rest = rest;
                Expected::Text(value.into())
            } else {
                return Err(self.error("expected_literal"));
            }
        } else {
            Expected::Bool(true)
        };
        let test = Expr::Test(name.into(), expected);
        Ok(if negate {
            Expr::Not(Box::new(test))
        } else {
            test
        })
    }
}

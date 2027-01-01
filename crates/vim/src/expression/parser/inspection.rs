//! Bounded, editor-free projections of command drafts for :execute and @=.
use super::{Context, Parser, Token, VALUE_LIMIT, Value, tokenize};

const MAX_PATHS: usize = 32;

/// Visit one possible selection at a time. A different branch or key can
/// change the number of later choices, so keep a stack of decisions.
pub(super) struct Inspection {
    choices: Vec<(usize, usize)>,
    cursor: usize,
    pub(super) dynamic_inputs: usize,
    replacement: &'static str,
    arguments: Vec<Value>,
    remaining: usize,
}

impl Inspection {
    pub(super) fn exhausted(&mut self) -> String {
        self.remaining = 0;
        "Inspection budget exhausted".into()
    }

    /// Mark exhaustion before building a value. Unlike a syntax error, this
    /// must stop inspection even if a shorter draft prefix would parse.
    pub(super) fn ensure_available(&mut self, bytes: usize) -> Result<(), String> {
        if bytes >= self.remaining {
            Err(self.exhausted())
        } else {
            Ok(())
        }
    }

    pub(super) fn charge(&mut self, bytes: usize) -> Result<(), String> {
        self.ensure_available(bytes)?;
        self.remaining -= bytes;
        Ok(())
    }

    pub(super) fn pick(&mut self, count: usize) -> Result<usize, String> {
        if count == 0 {
            return Err("Empty collection".into());
        }
        if self.choices.len() == self.cursor {
            self.choices.push((0, count));
        }
        let choice = self.choices[self.cursor].0;
        self.cursor += 1;
        Ok(choice)
    }

    fn advance(&mut self) -> bool {
        self.cursor = 0;
        self.dynamic_inputs = 0;
        self.arguments.clear();
        while let Some((index, count)) = self.choices.last_mut() {
            *index += 1;
            if *index < *count {
                return true;
            }
            self.choices.pop();
        }
        false
    }

    /// Keep unknown inputs in their original quoting and pipeline context.
    /// An unknown command name may consume a visible terminal argument or
    /// pbuffer +command. The names alone carry no protected operand.
    pub(super) fn placeholder(&mut self) -> Result<Value, String> {
        const OPTIONS: [&str; 4] = ["", "_", "te", "pb"];
        if self.dynamic_inputs == 0 {
            self.replacement = OPTIONS[self.pick(OPTIONS.len())?];
        }
        self.dynamic_inputs += 1;
        Ok(Value::String(self.replacement.into()))
    }

    /// A collection at the caret can still receive a subscript. Preserve the
    /// prefix of the command when trying each possible final operand.
    pub(super) fn pending_item(&mut self, value: Value) -> Result<Value, String> {
        let item = match &value {
            Value::List(items) => items.get(self.pick(items.len() + 1)?),
            Value::Dictionary(items) => items.values().nth(self.pick(items.len() + 1)?),
            _ => return Ok(value),
        };
        match item {
            Some(item) => self.pending_item(item.clone()),
            None => Ok(value),
        }
    }

    /// Account for the item allocation before expanding a string into a list.
    pub(super) fn pieces<'a>(
        &mut self,
        parts: impl Iterator<Item = &'a str>,
    ) -> Result<Value, String> {
        let mut items = Vec::new();
        for part in parts.filter(|s| !s.is_empty()) {
            self.charge(size_of::<Value>() + part.len())?;
            items.push(Value::String(part.to_owned()));
        }
        Ok(Value::List(items))
    }

    /// Project common Vim separators without compiling a draft regex. Repeating
    /// one separator with \+ gives the same nonempty pieces as splitting on each.
    pub(super) fn split(&mut self, text: String, pattern: Option<&str>) -> Result<Value, String> {
        if let Some(pattern) = pattern {
            if crate::pattern::literal_pattern(pattern) {
                return self.pieces(text.split(pattern));
            }
            if let Some(literal) = pattern.strip_prefix(r"\V")
                && !literal.contains('\\')
            {
                return self.pieces(text.split(literal));
            }
            let atom = pattern.strip_suffix(r"\+").unwrap_or(pattern);
            match atom {
                r"\s" => return self.pieces(text.split_whitespace()),
                "[0-9]" => return self.pieces(text.split(|c: char| c.is_ascii_digit())),
                r"\d" if text.is_ascii() => {
                    return self.pieces(text.split(|c: char| c.is_ascii_digit()));
                }
                r"\n" => return self.pieces(text.split('\n')),
                r"\r" => return self.pieces(text.split('\r')),
                r"\t" => return self.pieces(text.split('\t')),
                r"\." | r"\*" | r"\[" | r"\^" | r"\$" | r"\\" => {
                    return self.pieces(text.split(&atom[1..]));
                }
                _ => {}
            }
            if crate::pattern::literal_pattern(atom) && atom.chars().count() == 1 {
                return self.pieces(text.split(atom));
            }
            // Bound the work per character and leave ranges, negation, escapes
            // and compound character classes to the live pattern engine.
            if let Some(set) = atom.strip_prefix('[').and_then(|s| s.strip_suffix(']'))
                && (1..=32).contains(&set.len())
                && !set.contains(['^', '-', '\\', '[', ']', '&', '~'])
            {
                return self.pieces(text.split(|ch| set.contains(ch)));
            }
        }
        // Keep both former projections for dynamic or unsupported patterns.
        if self.pick(2)? == 0 {
            Ok(Value::List(vec![Value::String(text)]))
        } else {
            self.pieces(text.split_whitespace())
        }
    }

    /// An unresolved get() can return an item or the default, not the lookup key.
    pub(super) fn lookup(
        &mut self,
        collection: &Value,
        default: Option<&Value>,
    ) -> Result<Value, String> {
        if !matches!(
            collection,
            Value::String(_) | Value::List(_) | Value::Dictionary(_)
        ) || super::is_empty(collection)
            || self.pick(2)? == 0
        {
            return Ok(default.cloned().unwrap_or(Value::Integer(0)));
        }
        let key = self.key(collection, false, false)?;
        super::index(collection.clone(), key)
    }

    /// Never invoke a function to learn which input it might return. Consider
    /// literal items and adjacent words, while keeping a separator inside a
    /// scalar argument out of the enclosing command's own pipeline.
    pub(super) fn call_inputs(&mut self, args: Vec<Value>) -> Result<Value, String> {
        let unknown = self.placeholder()?;
        let mut items = Vec::new();
        for value in args {
            match value {
                Value::List(list) => {
                    if list.len() > 1 {
                        for separator in ["", " "] {
                            let text = Context::Inspect(self).join(&list, separator)?;
                            self.charge(Value::string_size_hint(text.len()))?;
                            items.push(Value::String(text));
                        }
                    }
                    items.extend(list);
                }
                Value::Dictionary(dict) => items.extend(dict.into_values()),
                Value::String(ref text) if text.contains(['|', '\r', '\n']) => {
                    self.arguments.push(value)
                }
                Value::String(_) => items.push(value),
                _ => {}
            }
        }
        if items.is_empty() {
            return Ok(unknown);
        }
        items.push(unknown);
        let at = self.pick(items.len())?;
        Ok(items.swap_remove(at))
    }

    pub(super) fn key(&mut self, value: &Value, start: bool, end: bool) -> Result<Value, String> {
        let count = match value {
            Value::Dictionary(items) => {
                let key = items
                    .keys()
                    .nth(self.pick(items.len())?)
                    .expect("valid key");
                return Ok(Value::String(key.clone()));
            }
            Value::String(text) => text.len(),
            Value::List(items) => items.len(),
            _ => return Err("Not an indexable value".into()),
        };
        let allow_empty = start || end || matches!(value, Value::String(_));
        let at = self.pick(count + usize::from(allow_empty))? as i64;
        Ok(Value::Integer(if end && at == count as i64 {
            -at - 1
        } else {
            at
        }))
    }
}

/// Inspect a bounded set of possible results without running functions or
/// reading variables. Exceeding a limit must stop recording, even for a draft.
pub(crate) fn protected_literal(source: &str, mut check: impl FnMut(&str) -> bool) -> bool {
    let Ok(mut tokens) = tokenize(source, true) else {
        return true;
    };
    // One parse may yield a whole collection, and each item could trigger
    // another Ex expansion or insertion into a long outer command.
    let mut candidates = 0;
    let mut check = |text: &str| {
        candidates += 1;
        candidates > MAX_PATHS || check(text)
    };
    let mut probe = Inspection {
        choices: Vec::new(),
        cursor: 0,
        dynamic_inputs: 0,
        replacement: "",
        arguments: Vec::new(),
        remaining: VALUE_LIMIT,
    };
    let mut parsed = false;
    let mut checked_fragments = false;
    for _ in 0..MAX_PATHS {
        if probe
            .charge(source.len() + size_of_val(tokens.as_slice()))
            .is_err()
        {
            return true;
        }
        let mut parser = Parser {
            tokens: tokens.clone().into_iter().peekable(),
            context: Context::Inspect(&mut probe),
        };
        let result = parser.parse(0, true, 0);
        let incomplete = result.is_err() || parser.tokens.peek().is_some();
        if probe.remaining == 0 {
            return true;
        }
        if incomplete && !checked_fragments {
            if inspect_fragments(&mut probe, &tokens, &mut check) {
                return true;
            }
            checked_fragments = true;
        }
        if let Ok(value) = result {
            parsed = true;
            if inspect_value(&value, &mut check)
                || matches!(&value, Value::String(text) if text.trim().is_empty())
                    && probe
                        .arguments
                        .iter()
                        .any(|item| inspect_value(item, &mut check))
            {
                return true;
            }
        }
        // Retry the longest complete prefix of a malformed expression within
        // the same budget. A trailing typo can follow an index or a slice.
        if !probe.advance() && (parsed || tokens.pop().is_none()) {
            return false;
        }
    }
    true
}

/// When the expression cannot be parsed, check each remaining literal run.
/// A missing operand or closer must not discard a previously typed command.
fn inspect_fragments(
    probe: &mut Inspection,
    tokens: &[Token<'_>],
    check: &mut impl FnMut(&str) -> bool,
) -> bool {
    let mut text = String::new();
    for token in tokens {
        match token {
            Token::Value(value) => {
                if probe.charge(value.size_hint(true)).is_err() {
                    return true;
                }
                text.push_str(&value.display());
            }
            Token::Symbol("." | ".." | "(" | ")") => {}
            _ => {
                if !text.is_empty() && check(&text) {
                    return true;
                }
                text.clear();
            }
        }
    }
    !text.is_empty() && check(&text)
}

/// Until an index is available any item of the draft can still be selected.
fn inspect_value(value: &Value, check: &mut impl FnMut(&str) -> bool) -> bool {
    match value {
        Value::List(items) => items.iter().any(|value| inspect_value(value, check)),
        Value::Dictionary(items) => items.values().any(|value| inspect_value(value, check)),
        Value::String(text) => check(text),
        _ => false,
    }
}

//! Dependency-free JSON reader shared by RIP jobs and evidence.

use std::collections::BTreeMap;
use std::fmt::Write;

pub(crate) type Object = BTreeMap<String, Value>;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Value {
    Object(Object),
    Array(Vec<Value>),
    Text(String),
    Number(String),
    Null,
    Bool(bool),
}

impl Value {
    pub(crate) fn object(&self) -> Option<&Object> {
        match self {
            Self::Object(object) => Some(object),
            _ => None,
        }
    }

    pub(crate) fn text(&self) -> Option<&str> {
        match self {
            Self::Text(text) => Some(text),
            _ => None,
        }
    }

    pub(crate) fn array(&self) -> Option<&[Self]> {
        match self {
            Self::Array(array) => Some(array),
            _ => None,
        }
    }

    pub(crate) fn boolean(&self) -> Option<bool> {
        match self {
            Self::Bool(value) => Some(*value),
            _ => None,
        }
    }

    pub(crate) fn integer<T: std::str::FromStr>(&self) -> Option<T> {
        match self {
            Self::Number(number) => number.parse().ok(),
            _ => None,
        }
    }
}

pub(crate) fn parse(input: &[u8]) -> Option<Value> {
    std::str::from_utf8(input).ok()?;
    let mut parser = Parser { remaining: input };
    let value = parser.value(0)?;
    parser.ws();
    parser.remaining.is_empty().then_some(value)
}

struct Parser<'a> {
    remaining: &'a [u8],
}

impl Parser<'_> {
    fn ws(&mut self) {
        let n = self
            .remaining
            .iter()
            .take_while(|b| matches!(b, b' ' | b'\t' | b'\n' | b'\r'))
            .count();
        self.remaining = &self.remaining[n..];
    }

    fn take(&mut self, expected: &[u8]) -> bool {
        let Some(rest) = self.remaining.strip_prefix(expected) else {
            return false;
        };
        self.remaining = rest;
        true
    }

    fn value(&mut self, depth: usize) -> Option<Value> {
        if depth >= 64 {
            return None;
        }
        self.ws();
        Some(match *self.remaining.first()? {
            b'{' => Value::Object(self.object(depth + 1)?),
            b'[' => Value::Array(self.array(depth + 1)?),
            b'"' => Value::Text(self.string()?),
            b'n' if self.take(b"null") => Value::Null,
            b't' if self.take(b"true") => Value::Bool(true),
            b'f' if self.take(b"false") => Value::Bool(false),
            b'-' | b'0'..=b'9' => Value::Number(self.number()?),
            _ => return None,
        })
    }

    fn object(&mut self, depth: usize) -> Option<Object> {
        self.take(b"{");
        self.ws();
        let mut object = BTreeMap::new();
        if self.take(b"}") {
            return Some(object);
        }
        loop {
            self.ws();
            let key = self.string()?;
            self.ws();
            if !self.take(b":") || object.insert(key, self.value(depth)?).is_some() {
                return None;
            }
            self.ws();
            if self.take(b"}") {
                return Some(object);
            }
            if !self.take(b",") {
                return None;
            }
        }
    }

    fn array(&mut self, depth: usize) -> Option<Vec<Value>> {
        self.take(b"[");
        self.ws();
        let mut array = Vec::new();
        if self.take(b"]") {
            return Some(array);
        }
        loop {
            array.push(self.value(depth)?);
            self.ws();
            if self.take(b"]") {
                return Some(array);
            }
            if !self.take(b",") {
                return None;
            }
        }
    }

    fn string(&mut self) -> Option<String> {
        if !self.take(b"\"") {
            return None;
        }
        let mut string = String::new();
        loop {
            let i = self
                .remaining
                .iter()
                .position(|b| matches!(b, b'"' | b'\\' | 0..=31))?;
            string.push_str(std::str::from_utf8(&self.remaining[..i]).ok()?);
            self.remaining = &self.remaining[i..];
            if self.take(b"\"") {
                return Some(string);
            }
            if !self.take(b"\\") {
                return None;
            }
            let (&escape, rest) = self.remaining.split_first()?;
            self.remaining = rest;
            string.push(match escape {
                b'"' => '"',
                b'\\' => '\\',
                b'/' => '/',
                b'b' => '\u{8}',
                b'f' => '\u{c}',
                b'n' => '\n',
                b'r' => '\r',
                b't' => '\t',
                b'u' => self.unicode()?,
                _ => return None,
            });
        }
    }

    fn unicode(&mut self) -> Option<char> {
        fn word(p: &mut Parser<'_>) -> Option<u16> {
            let (digits, rest) = p.remaining.split_at_checked(4)?;
            if !digits.iter().all(u8::is_ascii_hexdigit) {
                return None;
            }
            p.remaining = rest;
            u16::from_str_radix(std::str::from_utf8(digits).ok()?, 16).ok()
        }
        let first = word(self)?;
        if let Some(c) = char::from_u32(u32::from(first)) {
            return Some(c);
        }
        if !(0xd800..=0xdbff).contains(&first) || !self.take(b"\\u") {
            return None;
        }
        let second = word(self)?;
        char::decode_utf16([first, second]).next()?.ok()
    }

    fn number(&mut self) -> Option<String> {
        let start = self.remaining;
        self.take(b"-");
        if !self.take(b"0") && !self.digits() {
            return None;
        }
        if self.take(b".") && !self.digits() {
            return None;
        }
        if self.take(b"e") || self.take(b"E") {
            let _ = self.take(b"+") || self.take(b"-");
            if !self.digits() {
                return None;
            }
        }
        Some(
            std::str::from_utf8(&start[..start.len() - self.remaining.len()])
                .ok()?
                .to_owned(),
        )
    }

    fn digits(&mut self) -> bool {
        let n = self
            .remaining
            .iter()
            .take_while(|b| b.is_ascii_digit())
            .count();
        self.remaining = &self.remaining[n..];
        n != 0
    }
}

/// Reads an object with exactly the stated members.
pub(crate) fn fields<'a>(value: &'a Value, keys: &[&str]) -> Option<&'a Object> {
    let obj = value.object()?;
    (obj.len() == keys.len() && keys.iter().all(|key| obj.contains_key(*key))).then_some(obj)
}

pub(crate) fn hex_bytes(text: &str) -> Option<Vec<u8>> {
    let nibble = |b| match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        _ => None,
    };
    let (pairs, rest) = text.as_bytes().as_chunks::<2>();
    if !rest.is_empty() {
        return None;
    }
    pairs
        .iter()
        .map(|&[a, b]| Some(nibble(a)? << 4 | nibble(b)?))
        .collect()
}

pub(crate) fn quote(out: &mut String, text: &str) {
    out.push('"');
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            c if c <= '\u{1f}' => write!(out, "\\u{:04x}", u32::from(c)).unwrap(),
            _ => out.push(c),
        }
    }
    out.push('"');
}

pub(crate) fn write(out: &mut String, value: &Value) {
    match value {
        Value::Object(object) => {
            out.push('{');
            for (index, (name, value)) in object.iter().enumerate() {
                if index != 0 {
                    out.push(',');
                }
                quote(out, name);
                out.push(':');
                write(out, value);
            }
            out.push('}');
        }
        Value::Array(values) => {
            out.push('[');
            for (index, value) in values.iter().enumerate() {
                if index != 0 {
                    out.push(',');
                }
                write(out, value);
            }
            out.push(']');
        }
        Value::Text(text) => quote(out, text),
        Value::Number(text) => out.push_str(text),
        Value::Null => out.push_str("null"),
        Value::Bool(value) => out.push_str(if *value { "true" } else { "false" }),
    }
}

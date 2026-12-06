use crate::error::{Error, Result};
use crate::fixed::Fixed;

pub(super) fn malformed(what: &str) -> Error {
    Error::new(format!("malformed Type 1 program: {what}"))
}

#[derive(Clone)]
pub(super) struct Tokens<'a> {
    data: &'a [u8],
    position: usize,
}

fn space(byte: u8) -> bool {
    matches!(byte, b'\0' | b'\t' | b'\n' | b'\x0c' | b'\r' | b' ')
}

fn delimiter(byte: u8) -> bool {
    b"()<>[]{}/%".contains(&byte)
}

impl<'a> Tokens<'a> {
    pub(super) fn new(data: &'a [u8]) -> Self {
        Self { data, position: 0 }
    }

    fn skip_trivia(&mut self) {
        while let Some(&byte) = self.data.get(self.position) {
            if space(byte) {
                self.position += 1;
            } else if byte == b'%' {
                let comment = &self.data[self.position..];
                self.position += comment
                    .iter()
                    .position(|&c| matches!(c, b'\r' | b'\n'))
                    .unwrap_or(comment.len());
            } else {
                break;
            }
        }
    }

    fn end_string(&mut self) -> Result<()> {
        let mut depth = 1;
        while let Some(&byte) = self.data.get(self.position) {
            self.position += 1;
            match byte {
                b'\\' if self.position < self.data.len() => self.position += 1,
                b'(' => depth += 1,
                b')' => {
                    depth -= 1;
                    if depth == 0 {
                        return Ok(());
                    }
                }
                _ => {}
            }
        }
        Err(malformed("unterminated string"))
    }

    fn end_hex(&mut self) -> Result<()> {
        for &byte in &self.data[self.position..] {
            self.position += 1;
            if byte == b'>' {
                return Ok(());
            }
            if !byte.is_ascii_hexdigit() && !space(byte) {
                break;
            }
        }
        Err(malformed("invalid hexadecimal string"))
    }

    pub(super) fn next(&mut self) -> Result<Option<&'a [u8]>> {
        self.skip_trivia();
        let start = self.position;
        let Some(&first) = self.data.get(start) else {
            return Ok(None);
        };
        self.position += 1;
        match first {
            b'(' => self.end_string()?,
            b'<' if self.data.get(self.position) == Some(&b'<') => self.position += 1,
            b'>' if self.data.get(self.position) == Some(&b'>') => self.position += 1,
            b'<' => self.end_hex()?,
            b if delimiter(b) && b != b'/' => {}
            _ => {
                let rest = &self.data[self.position..];
                self.position += rest
                    .iter()
                    .position(|&byte| space(byte) || delimiter(byte))
                    .unwrap_or(rest.len());
            }
        }
        Ok(Some(&self.data[start..self.position]))
    }

    pub(super) fn peek(&self) -> Result<Option<&'a [u8]>> {
        self.clone().next()
    }

    pub(super) fn read(&mut self) -> Result<&'a [u8]> {
        self.next()?
            .ok_or_else(|| malformed("unexpected end of program"))
    }

    pub(super) fn expect(&mut self, words: &[&[u8]]) -> Result<()> {
        for &word in words {
            let token = self.read()?;
            if token != word {
                return Err(malformed(&format!(
                    "expected {}, found {}",
                    String::from_utf8_lossy(word),
                    String::from_utf8_lossy(token)
                )));
            }
        }
        Ok(())
    }

    pub(super) fn consume(&mut self, token: &[u8]) -> Result<bool> {
        if self.peek()? != Some(token) {
            return Ok(false);
        }
        self.read()?;
        Ok(true)
    }

    pub(super) fn integer(&mut self) -> Result<usize> {
        let token = self.read()?;
        let n = std::str::from_utf8(token)
            .ok()
            .and_then(|s| s.parse::<i64>().ok())
            .and_then(|n| usize::try_from(n).ok());
        n.ok_or_else(|| malformed("expected nonnegative integer"))
    }

    pub(super) fn name(&mut self) -> Result<&'a [u8]> {
        self.read()?
            .strip_prefix(b"/")
            .filter(|name| !name.is_empty())
            .ok_or_else(|| malformed("expected a literal name"))
    }

    pub(super) fn value(&mut self) -> Result<()> {
        let first = self.read()?;
        if let Some(end) = closing(first) {
            let mut ends = vec![end];
            while let Some(&expected) = ends.last() {
                let token = self.read()?;
                if token == expected {
                    ends.pop();
                } else if let Some(end) = closing(token) {
                    ends.push(end);
                } else if matches!(token, b"]" | b"}" | b">>" | b")") {
                    return Err(malformed("unmatched delimiter"));
                }
            }
        } else if !first.starts_with(b"/")
            && !first.starts_with(b"(")
            && !(first.starts_with(b"<") && first.len() >= 2)
            && !matches!(first, b"true" | b"false" | b"null")
            && Fixed::parse(first).is_err()
        {
            return Err(malformed("expected a literal value"));
        }
        Ok(())
    }

    pub(super) fn binary(&mut self) -> Result<&'a [u8]> {
        let len = self.integer()?;
        if !matches!(self.read()?, b"RD" | b"-|") {
            return Err(malformed("expected RD or -|"));
        }
        if !self.data.get(self.position).copied().is_some_and(space) {
            return Err(malformed("missing binary delimiter"));
        }
        let start = self.position + 1;
        let end = start
            .checked_add(len)
            .filter(|&end| end <= self.data.len())
            .ok_or_else(|| malformed("truncated binary data"))?;
        self.position = end;
        Ok(&self.data[start..end])
    }

    pub(super) fn finish(&mut self) -> Result<()> {
        if self.next()?.is_some() {
            return Err(malformed("unexpected tokens after end of section"));
        }
        Ok(())
    }
}

fn closing(token: &[u8]) -> Option<&'static [u8]> {
    match token {
        b"[" => Some(b"]"),
        b"{" => Some(b"}"),
        b"<<" => Some(b">>"),
        _ => None,
    }
}

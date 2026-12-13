//! Golem root ADR 0660 plate-file input.

use std::collections::BTreeMap;

use crate::error::{Error, Result};
use crate::rip_input::Digest;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlateRole {
    Spot,
    White,
    Varnish,
    OpVarnish,
    HighUv,
    Emboss,
    PseudoEmboss,
    Foil,
    Height,
}

impl PlateRole {
    fn parse(value: &str) -> Result<Self> {
        match value {
            "spot" => Ok(Self::Spot),
            "white" => Ok(Self::White),
            "varnish" => Ok(Self::Varnish),
            "op-varnish" => Ok(Self::OpVarnish),
            "high-uv" => Ok(Self::HighUv),
            "emboss" => Ok(Self::Emboss),
            "pseudo-emboss" => Ok(Self::PseudoEmboss),
            "foil" => Ok(Self::Foil),
            "height" => Ok(Self::Height),
            _ => Err(bad("unknown role")),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlateInstruction {
    pub role: PlateRole,
    pub cmyk: [u16; 4],
    pub max_um: Option<u64>,
}

/// The plate instructions and the bound PDF digest from plates.json v1.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlateFile {
    pub pdf_sha256: Digest,
    pub plates: BTreeMap<Vec<u8>, PlateInstruction>,
}

impl PlateFile {
    pub fn parse(bytes: &[u8]) -> Result<Self> {
        std::str::from_utf8(bytes).map_err(|_| bad("expected UTF-8"))?;
        let mut json = Parser { input: bytes };
        let mut version = None;
        let mut pdf_sha256 = None;
        let mut plates = None;
        json.object(|json, key| match key.as_str() {
            "version" => once(&mut version, json.uint()?),
            "pdfSha256" => once(&mut pdf_sha256, parse_digest(&json.string()?)?),
            "plates" => {
                let mut entries = BTreeMap::new();
                json.array(|json| {
                    let (name, plate) = plate(json)?;
                    if entries.insert(name, plate).is_some() {
                        return Err(bad("duplicate plate name"));
                    }
                    Ok(())
                })?;
                once(&mut plates, entries)
            }
            _ => Err(bad("unknown top-level field")),
        })?;
        if json.peek().is_some() {
            return Err(bad("trailing bytes"));
        }
        if version != Some(1) {
            return Err(bad("version must be 1"));
        }
        Ok(Self {
            pdf_sha256: pdf_sha256.ok_or_else(|| bad("pdfSha256 is required"))?,
            plates: plates.ok_or_else(|| bad("plates is required"))?,
        })
    }
}

fn plate(json: &mut Parser<'_>) -> Result<(Vec<u8>, PlateInstruction)> {
    let (mut name, mut role, mut cmyk, mut max_um) = (None, None, None, None);
    json.object(|json, key| match key.as_str() {
        "name" => once(&mut name, json.string()?.into_bytes()),
        "role" => once(&mut role, PlateRole::parse(&json.string()?)?),
        "cmyk" => {
            let mut channels = Vec::with_capacity(4);
            json.array(|json| {
                if channels.len() == 4 {
                    return Err(bad("cmyk needs four components"));
                }
                let value =
                    u16::try_from(json.uint()?).map_err(|_| bad("cmyk is outside 0–65535"))?;
                channels.push(value);
                Ok(())
            })?;
            once(
                &mut cmyk,
                channels
                    .try_into()
                    .map_err(|_| bad("cmyk needs four components"))?,
            )
        }
        "maxUm" => {
            let value = if json.literal(b"null") {
                None
            } else {
                Some(json.uint()?)
            };
            once(&mut max_um, value)
        }
        _ => Err(bad("unknown plate field")),
    })?;
    let name = name.ok_or_else(|| bad("name is required"))?;
    if name.is_empty()
        || matches!(
            name.as_slice(),
            b"C" | b"M"
                | b"Y"
                | b"K"
                | b"Cyan"
                | b"Magenta"
                | b"Yellow"
                | b"Black"
                | b"All"
                | b"None"
        )
    {
        return Err(bad("empty or reserved plate name"));
    }
    let role = role.ok_or_else(|| bad("role is required"))?;
    let max_um = max_um.ok_or_else(|| bad("maxUm is required"))?;
    if (role == PlateRole::Height && max_um.is_none_or(|value| value == 0))
        || (role != PlateRole::Height && max_um.is_some())
    {
        return Err(bad(
            "maxUm must be positive for height and null for other roles",
        ));
    }
    Ok((
        name,
        PlateInstruction {
            role,
            cmyk: cmyk.ok_or_else(|| bad("cmyk is required"))?,
            max_um,
        },
    ))
}

fn once<T>(slot: &mut Option<T>, value: T) -> Result<()> {
    if slot.replace(value).is_some() {
        return Err(bad("duplicate field"));
    }
    Ok(())
}

fn parse_digest(text: &str) -> Result<Digest> {
    let invalid = || bad("pdfSha256 must have 64 lowercase hexadecimal digits");
    let mut result = [0; 32];
    let (pairs, extra) = text.as_bytes().as_chunks::<2>();
    if pairs.len() != result.len() || !extra.is_empty() {
        return Err(invalid());
    }
    for (byte, pair) in result.iter_mut().zip(pairs) {
        let [hi, lo] = pair.map(|ch| {
            if ch.is_ascii_uppercase() {
                None
            } else {
                hex(ch)
            }
        });
        *byte = hi.ok_or_else(invalid)? * 16 + lo.ok_or_else(invalid)?;
    }
    Ok(result)
}

fn hex(ch: u8) -> Option<u8> {
    match ch {
        b'0'..=b'9' => Some(ch - b'0'),
        b'a'..=b'f' => Some(ch - b'a' + 10),
        b'A'..=b'F' => Some(ch - b'A' + 10),
        _ => None,
    }
}

fn bad(what: &str) -> Error {
    Error::new(format!("invalid plates.json: {what}"))
}

struct Parser<'a> {
    input: &'a [u8],
}

impl Parser<'_> {
    fn peek(&mut self) -> Option<u8> {
        let count = self
            .input
            .iter()
            .take_while(|&&byte| matches!(byte, b' ' | b'\r' | b'\n' | b'\t'))
            .count();
        self.input = &self.input[count..];
        self.input.first().copied()
    }

    fn eat(&mut self, byte: u8) -> bool {
        if self.peek() == Some(byte) {
            self.input = &self.input[1..];
            true
        } else {
            false
        }
    }

    fn expect(&mut self, byte: u8) -> Result<()> {
        if self.eat(byte) {
            Ok(())
        } else {
            Err(bad("unexpected token"))
        }
    }

    fn literal(&mut self, token: &[u8]) -> bool {
        self.peek();
        if let Some(rest) = self.input.strip_prefix(token) {
            self.input = rest;
            true
        } else {
            false
        }
    }

    fn list(
        &mut self,
        open: u8,
        close: u8,
        mut item: impl FnMut(&mut Self) -> Result<()>,
    ) -> Result<()> {
        self.expect(open)?;
        if self.eat(close) {
            return Ok(());
        }
        loop {
            item(self)?;
            if self.eat(close) {
                return Ok(());
            }
            self.expect(b',')?;
        }
    }

    fn object(&mut self, mut field: impl FnMut(&mut Self, String) -> Result<()>) -> Result<()> {
        self.list(b'{', b'}', |p| {
            let key = p.string()?;
            p.expect(b':')?;
            field(p, key)
        })
    }

    fn array(&mut self, item: impl FnMut(&mut Self) -> Result<()>) -> Result<()> {
        self.list(b'[', b']', item)
    }

    fn uint(&mut self) -> Result<u64> {
        self.peek();
        let n = self.input.iter().take_while(|b| b.is_ascii_digit()).count();
        let (digits, rest) = self.input.split_at(n);
        if n == 0 || (n > 1 && digits[0] == b'0') {
            return Err(bad("expected an unsigned integer"));
        }
        let value = std::str::from_utf8(digits)
            .expect("ASCII digits")
            .parse()
            .map_err(|_| bad("integer is too large"))?;
        self.input = rest;
        Ok(value)
    }

    fn next_byte(&mut self) -> Result<u8> {
        let Some((&byte, rest)) = self.input.split_first() else {
            return Err(bad("unterminated string"));
        };
        self.input = rest;
        Ok(byte)
    }

    fn string(&mut self) -> Result<String> {
        self.expect(b'"')?;
        let mut utf8 = Vec::new();
        loop {
            match self.next_byte()? {
                b'"' => break,
                b'\\' => match self.next_byte()? {
                    b'u' => {
                        let unicode = self.scalar()?;
                        utf8.extend(unicode.encode_utf8(&mut [0; 4]).as_bytes());
                    }
                    escape => utf8.push(match escape {
                        b'"' | b'\\' | b'/' => escape,
                        b'b' => 8,
                        b'f' => 12,
                        b'n' => b'\n',
                        b'r' => b'\r',
                        b't' => b'\t',
                        _ => return Err(bad("unknown string escape")),
                    }),
                },
                0..=31 => return Err(bad("unescaped control in string")),
                byte => utf8.push(byte),
            }
        }
        String::from_utf8(utf8).map_err(|_| bad("invalid string"))
    }

    fn unicode(&mut self) -> Result<u16> {
        (0..4).try_fold(0u16, |code, _| {
            let digit = hex(self.next_byte()?).ok_or_else(|| bad("invalid Unicode escape"))?;
            Ok(code * 16 + u16::from(digit))
        })
    }

    fn scalar(&mut self) -> Result<char> {
        let first = self.unicode()?;
        let invalid = || bad("invalid Unicode surrogate pair");
        let mut value = u32::from(first);
        if (0xd800..=0xdbff).contains(&first) {
            if self.next_byte()? != b'\\' || self.next_byte()? != b'u' {
                return Err(invalid());
            }
            let second = self.unicode()?;
            if !(0xdc00..=0xdfff).contains(&second) {
                return Err(invalid());
            }
            value = 0x10000 + (u32::from(first - 0xd800) << 10) + u32::from(second - 0xdc00);
        }
        char::from_u32(value).ok_or_else(invalid)
    }
}

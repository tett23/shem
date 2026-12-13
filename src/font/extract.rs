//! Character codes, text mappings and PDF metrics for ADR 0089.

use super::*;

enum Codes {
    Simple(Box<[Option<String>; 256]>),
    Identity,
    Map(CMap),
}

pub(crate) struct TextFont {
    codes: Codes,
    unicode: Option<ToUnicode>,
    vertical: bool,
    first_char: u8,
    simple_widths: Vec<Fixed>,
    widths: Metrics,
    default_width: Fixed,
    vertical_metrics: Metrics,
    default_vertical: (Fixed, Fixed),
}

pub(crate) struct Character {
    pub cid: u16,
    pub word_space: bool,
    pub text: Option<(String, &'static str)>,
}

impl TextFont {
    pub(crate) fn load(doc: &Document, object: &Object) -> Result<Self> {
        let font = dict_of(doc, object, "the font")?;
        let unicode = match doc.get(&font, "ToUnicode")? {
            Some(Object::Stream(stream)) => Some(ToUnicode::parse(&doc.stream_data(&stream)?)),
            Some(other) => return Err(unsupported("ToUnicode", &other)),
            None => None,
        };
        let mut this = Self {
            codes: Codes::Identity,
            unicode,
            vertical: false,
            first_char: 0,
            simple_widths: Vec::new(),
            widths: Metrics::new(Vec::new()),
            default_width: Fixed::ZERO,
            vertical_metrics: Metrics::new(Vec::new()),
            default_vertical: (Fixed::from_int(880)?, Fixed::from_int(-1000)?),
        };
        match doc
            .get(&font, "Subtype")?
            .as_ref()
            .and_then(Object::as_name)
        {
            Some(b"Type0") => this.load_composite(doc, &font)?,
            Some(b"TrueType" | b"Type1" | b"MMType1" | b"Type3") => {
                this.load_simple(doc, &font, object)?
            }
            _ => return Err(Error::new("unsupported or missing font Subtype")),
        }
        Ok(this)
    }

    fn load_composite(&mut self, doc: &Document, font: &Dict) -> Result<()> {
        let descendant = match doc.get(font, "DescendantFonts")? {
            Some(Object::Array(a)) if a.len() == 1 => dict_of(doc, &a[0], "the CIDFont")?,
            _ => return Err(Error::new("DescendantFonts is not an array of one CIDFont")),
        };
        let encoding = font
            .get(b"Encoding".as_slice())
            .ok_or_else(|| Error::new("a Type 0 font without an Encoding"))?;
        let (encoding, reference) = doc.resolve_with_ref(encoding)?;
        let map = match encoding {
            Object::Name(name) if name == b"Identity-H" => None,
            Object::Name(name) if name == b"Identity-V" => {
                self.vertical = true;
                None
            }
            Object::Name(name) => Some(CMap::load_predefined(doc, &name, &descendant)?),
            Object::Stream(stream) => Some(CMap::load(doc, &stream, &descendant, reference)?),
            other => return Err(unsupported("Encoding", &other)),
        };
        if let Some(map) = map {
            self.vertical = map.is_vertical();
            self.codes = Codes::Map(map);
        }
        self.widths = Metrics::load(doc, doc.get(&descendant, "W")?, 1)?;
        self.vertical_metrics = Metrics::load(doc, doc.get(&descendant, "W2")?, 3)?;
        self.default_width = match doc.get(&descendant, "DW")? {
            Some(value) => doc.number(&value)?,
            None => Fixed::from_int(1000)?,
        };
        match doc.get(&descendant, "DW2")? {
            Some(Object::Array(a)) if a.len() == 2 => {
                self.default_vertical = (doc.number(&a[0])?, doc.number(&a[1])?);
            }
            Some(other) => return Err(unsupported("DW2", &other)),
            None => {}
        }
        Ok(())
    }

    fn load_simple(&mut self, doc: &Document, font: &Dict, object: &Object) -> Result<()> {
        let base = doc.get(font, "BaseFont")?;
        let standard = base.as_ref().and_then(Object::as_name).is_some_and(|name| {
            substitute::is_standard(name)
                && !matches!(substitute::family(name), b"Symbol" | b"ZapfDingbats")
        });
        let names = match PdfSimpleEncoding::load(doc, font)? {
            Some(PdfSimpleEncoding::Named(base)) => Self::map_names(base.glyph_names().map(Some)),
            Some(PdfSimpleEncoding::Dictionary(dict)) => Self::map_names(dict.type3_glyph_names()),
            None if standard => Self::map_names(SimpleEncoding::Standard.glyph_names().map(Some)),
            None => Box::new(std::array::from_fn(|_| None)),
        };
        self.codes = Codes::Simple(names);
        let descriptor = doc.get_dict(font, "FontDescriptor")?;
        self.default_width = Font::missing_width(doc, descriptor.as_ref())?;
        if doc.get(font, "Widths")?.is_some() {
            (self.first_char, self.simple_widths) = Font::simple_widths(doc, font)?;
        } else if standard {
            // Reuse the bundled standard font metrics when the PDF omits Widths.
            let metrics = Font::load(doc, object)?;
            self.simple_widths = (0..=255).map(|code| metrics.width(code)).collect();
        }
        Ok(())
    }

    fn map_names(names: [Option<&[u8]>; 256]) -> Box<[Option<String>; 256]> {
        Box::new(names.map(|name| name.and_then(glyph_name::unicode_of_name).and_then(string)))
    }

    pub(crate) fn vertical(&self) -> bool {
        self.vertical
    }

    pub(crate) fn width(&self, cid: u16) -> Fixed {
        if matches!(self.codes, Codes::Simple(_)) {
            return cid
                .checked_sub(u16::from(self.first_char))
                .and_then(|offset| self.simple_widths.get(usize::from(offset)).copied())
                .unwrap_or(self.default_width);
        }
        self.widths
            .get(u32::from(cid))
            .map_or(self.default_width, |v| v[0])
    }

    pub(crate) fn vertical_metrics(&self, cid: u16) -> Result<(Fixed, Fixed, Fixed)> {
        match self.vertical_metrics.get(u32::from(cid)) {
            Some(v) => Ok((v[0], v[1], v[2])),
            None => Ok((
                self.default_vertical.1,
                self.width(cid).checked_div(Fixed::from_int(2)?)?,
                self.default_vertical.0,
            )),
        }
    }

    pub(crate) fn next(&self, bytes: &mut impl Iterator<Item = u8>) -> Result<Option<Character>> {
        let (cid, word_space, (len, raw), fallback) = match &self.codes {
            Codes::Simple(names) => {
                let Some(code) = bytes.next() else {
                    return Ok(None);
                };
                (
                    u16::from(code),
                    code == 32,
                    (1, u32::from(code)),
                    names[usize::from(code)].as_deref(),
                )
            }
            Codes::Identity => {
                let Some(high) = bytes.next() else {
                    return Ok(None);
                };
                let low = bytes
                    .next()
                    .ok_or_else(|| Error::new("incomplete two-byte code"))?;
                let cid = u16::from_be_bytes([high, low]);
                (cid, false, (2, u32::from(cid)), None)
            }
            Codes::Map(map) => {
                let Some(code) = map.decode_next(bytes)? else {
                    return Ok(None);
                };
                (
                    code.cid.or(code.notdef).unwrap_or(0),
                    code.word_space,
                    code.raw,
                    None,
                )
            }
        };
        let text = self
            .unicode
            .as_ref()
            .and_then(|map| map.get(len, raw))
            .and_then(string)
            .map(|text| (text, "ToUnicode"))
            .or_else(|| fallback.map(|text| (text.to_owned(), "Encoding")));
        Ok(Some(Character {
            cid,
            word_space,
            text,
        }))
    }
}

fn string(scalars: Vec<u32>) -> Option<String> {
    scalars.into_iter().map(char::from_u32).collect()
}

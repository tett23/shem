//! The bounded XML reader used only for document XMP. No DTD or entity resolver.

use std::collections::BTreeMap;

use super::Problem;

const MAX_DEPTH: usize = 32;
const MAX_NODES: usize = 32_768;
const MAX_ATTRIBUTES: usize = 128;
const MAX_NAMESPACES: usize = 64;
pub(super) const XML: &str = "http://www.w3.org/XML/1998/namespace";
const XMLNS: &str = "http://www.w3.org/2000/xmlns/";

type Result<T> = std::result::Result<T, Problem>;
const MALFORMED: Problem = Problem::Invalid("malformed XMP XML");

#[derive(PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct Name {
    pub(super) uri: String,
    pub(super) local: String,
    pub(super) prefix: String,
}

pub(super) struct Element {
    pub(super) name: Name,
    pub(super) attributes: Vec<(Name, String)>,
    pub(super) children: Vec<Element>,
    pub(super) text: String,
}

impl Element {
    pub(super) fn attribute(&self, uri: &str, local: &str) -> Option<&str> {
        self.attributes.iter().find_map(|(name, value)| {
            (name.uri == uri && name.local == local).then_some(value.as_str())
        })
    }
}

pub(super) fn parse(bytes: &[u8]) -> Result<(Element, bool)> {
    let text = if bytes.starts_with(&[0, 0, 0xfe, 0xff]) || bytes.starts_with(&[0xff, 0xfe, 0, 0]) {
        return Err(Problem::Unsupported("unsupported XMP XML encoding"));
    } else if bytes.starts_with(&[0xfe, 0xff]) || bytes.starts_with(&[0xff, 0xfe]) {
        let (words, remaining) = bytes[2..].as_chunks::<2>();
        if !remaining.is_empty() {
            return Err(MALFORMED);
        }
        let little_endian = bytes[0] == 0xff;
        let units: Vec<_> = words
            .iter()
            .copied()
            .map(|word| {
                if little_endian {
                    u16::from_le_bytes(word)
                } else {
                    u16::from_be_bytes(word)
                }
            })
            .collect();
        String::from_utf16(&units).map_err(|_| MALFORMED)?
    } else {
        let bytes = bytes.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(bytes);
        std::str::from_utf8(bytes)
            .map_err(|_| MALFORMED)?
            .to_owned()
    };
    if !text.chars().all(xml_char) {
        return Err(MALFORMED);
    }
    let text = text.replace("\r\n", "\n").replace('\r', "\n");
    let mut parser = Parser {
        rest: &text,
        nodes: 0,
        obsolete_packet_header: false,
    };
    parser.misc()?;
    let root = parser.element(&BTreeMap::from([("xml".into(), XML.into())]), 0)?;
    parser.misc()?;
    if !parser.rest.is_empty() {
        return if parser.rest.starts_with('<') && !parser.rest.starts_with("</") {
            Err(Problem::Unsupported(
                "multiple XMP packet roots have not been checked",
            ))
        } else {
            Err(MALFORMED)
        };
    }
    Ok((root, parser.obsolete_packet_header))
}

struct Parser<'a> {
    rest: &'a str,
    nodes: usize,
    obsolete_packet_header: bool,
}

impl<'a> Parser<'a> {
    fn space(&mut self) -> bool {
        let previous = self.rest.len();
        self.rest = self.rest.trim_start_matches(is_space);
        self.rest.len() != previous
    }

    fn take(&mut self, prefix: &str) -> bool {
        match self.rest.strip_prefix(prefix) {
            Some(rest) => {
                self.rest = rest;
                true
            }
            None => false,
        }
    }

    fn expect(&mut self, prefix: &str) -> Result<()> {
        if self.take(prefix) {
            Ok(())
        } else {
            Err(MALFORMED)
        }
    }

    fn through(&mut self, suffix: &str) -> Result<&'a str> {
        let (text, rest) = self.rest.split_once(suffix).ok_or(MALFORMED)?;
        self.rest = rest;
        Ok(text)
    }

    fn name(&mut self) -> Result<&'a str> {
        let length = self
            .rest
            .char_indices()
            .find_map(|(offset, value)| (!name_char(value)).then_some(offset))
            .unwrap_or(self.rest.len());
        let (name, rest) = self.rest.split_at(length);
        if name.split(':').count() > 2
            || !name
                .split(':')
                .all(|part| part.chars().next().is_some_and(name_start))
        {
            return Err(MALFORMED);
        }
        self.rest = rest;
        Ok(name)
    }

    fn attributes(&mut self) -> Result<BTreeMap<&'a str, String>> {
        let mut attrs = BTreeMap::new();
        loop {
            let whitespace = self.space();
            if self.rest.starts_with(['>', '/']) || self.rest.is_empty() {
                return Ok(attrs);
            }
            if !whitespace {
                return Err(MALFORMED);
            }
            if attrs.len() == MAX_ATTRIBUTES {
                return Err(Problem::Unsupported("XMP XML attribute limit exceeded"));
            }
            let attr = self.name()?;
            self.space();
            self.expect("=")?;
            self.space();
            let quote = match self.rest.as_bytes().first() {
                Some(b'"') => "\"",
                Some(b'\'') => "'",
                _ => return Err(MALFORMED),
            };
            self.expect(quote)?;
            let text = self.through(quote)?;
            if text.contains('<') || attrs.insert(attr, entities(text, true)?).is_some() {
                return Err(MALFORMED);
            }
        }
    }

    fn comment(&mut self) -> Result<()> {
        let comment = self.through("-->")?;
        if comment.contains("--") || comment.ends_with('-') {
            return Err(MALFORMED);
        }
        Ok(())
    }

    fn instruction(&mut self) -> Result<()> {
        let target = self.name()?;
        let content = self.through("?>")?;
        if !content.is_empty() && !content.starts_with(is_space) {
            return Err(MALFORMED);
        }
        if target == "xpacket" {
            let mut attrs = Parser {
                rest: content,
                nodes: 0,
                obsolete_packet_header: false,
            };
            let attrs = attrs.attributes()?;
            self.obsolete_packet_header |=
                attrs.contains_key("bytes") || attrs.contains_key("encoding");
        }
        Ok(())
    }

    fn misc(&mut self) -> Result<()> {
        loop {
            self.space();
            if self.take("<!--") {
                self.comment()?;
            } else if self.take("<?") {
                self.instruction()?;
            } else if self.rest.starts_with("<!DOCTYPE") {
                return Err(Problem::Unsupported(
                    "XMP XML document types are unsupported",
                ));
            } else {
                return Ok(());
            }
        }
    }

    fn element(&mut self, inherited: &BTreeMap<String, String>, depth: usize) -> Result<Element> {
        self.nodes += 1;
        if depth >= MAX_DEPTH || self.nodes > MAX_NODES {
            return Err(Problem::Unsupported(
                "XMP XML nesting or node limit exceeded",
            ));
        }
        self.expect("<")?;
        let name = self.name()?;
        let attrs = self.attributes()?;
        let mut namespaces = inherited.clone();
        for (&key, uri) in &attrs {
            let prefix = if key == "xmlns" {
                Some("")
            } else {
                key.strip_prefix("xmlns:")
            };
            if let Some(prefix) = prefix {
                if prefix == "xmlns"
                    || uri == XMLNS
                    || (prefix == "xml") != (uri == XML)
                    || (!prefix.is_empty() && uri.is_empty())
                {
                    return Err(MALFORMED);
                }
                namespaces.insert(prefix.to_owned(), uri.clone());
            }
        }
        if namespaces.len() > MAX_NAMESPACES {
            return Err(Problem::Unsupported("XMP XML namespace limit exceeded"));
        }
        let mut element = Element {
            name: qualify(name, &namespaces, true)?,
            attributes: Vec::new(),
            text: String::new(),
            children: Vec::new(),
        };
        for (key, value) in attrs {
            if key == "xmlns" || key.starts_with("xmlns:") {
                continue;
            }
            let attr = qualify(key, &namespaces, false)?;
            if element.attribute(&attr.uri, &attr.local).is_some() {
                return Err(MALFORMED);
            }
            element.attributes.push((attr, value));
        }
        if self.take("/>") {
            return Ok(element);
        }
        self.expect(">")?;
        loop {
            if self.take("</") {
                if self.name()? != name {
                    return Err(MALFORMED);
                }
                self.space();
                self.expect(">")?;
                return Ok(element);
            }
            if self.take("<!--") {
                self.comment()?;
            } else if self.take("<![CDATA[") {
                element.text.push_str(self.through("]]>")?);
            } else if self.take("<?") {
                self.instruction()?;
            } else if self.rest.starts_with('<') {
                element.children.push(self.element(&namespaces, depth + 1)?);
            } else {
                let next_tag = self.rest.find('<').ok_or(MALFORMED)?;
                let (text, rest) = self.rest.split_at(next_tag);
                if text.contains("]]>") {
                    return Err(MALFORMED);
                }
                element.text.push_str(&entities(text, false)?);
                self.rest = rest;
            }
        }
    }
}

fn qualify(raw: &str, namespaces: &BTreeMap<String, String>, default: bool) -> Result<Name> {
    let (prefix, local) = raw.split_once(':').unwrap_or(("", raw));
    let uri = if prefix.is_empty() {
        if default {
            namespaces.get("").cloned().unwrap_or_default()
        } else {
            String::new()
        }
    } else {
        namespaces.get(prefix).ok_or(MALFORMED)?.clone()
    };
    Ok(Name {
        uri,
        local: local.to_owned(),
        prefix: prefix.to_owned(),
    })
}

fn is_space(value: char) -> bool {
    matches!(value, ' ' | '\n' | '\r' | '\t')
}

fn name_start(value: char) -> bool {
    matches!(value, '_' | 'A'..='Z' | 'a'..='z' | '\u{c0}'..='\u{d6}' | '\u{d8}'..='\u{f6}'
        | '\u{f8}'..='\u{2ff}' | '\u{370}'..='\u{37d}' | '\u{37f}'..='\u{1fff}'
        | '\u{200c}'..='\u{200d}' | '\u{2070}'..='\u{218f}' | '\u{2c00}'..='\u{2fef}'
        | '\u{3001}'..='\u{d7ff}' | '\u{f900}'..='\u{fdcf}' | '\u{fdf0}'..='\u{fffd}'
        | '\u{10000}'..='\u{effff}')
}

fn name_char(value: char) -> bool {
    name_start(value)
        || matches!(value, ':' | '-' | '.' | '0'..='9' | '\u{b7}'
        | '\u{300}'..='\u{36f}' | '\u{203f}'..='\u{2040}')
}

fn xml_char(value: char) -> bool {
    matches!(value, '\t' | '\n' | '\r' | '\u{20}'..='\u{d7ff}' | '\u{e000}'..='\u{fffd}' | '\u{10000}'..='\u{10ffff}')
}

fn entities(mut data: &str, attribute: bool) -> Result<String> {
    let mut decoded = String::new();
    let plain = |text: &str, output: &mut String| {
        if attribute {
            output.extend(text.chars().map(|c| if is_space(c) { ' ' } else { c }));
        } else {
            output.push_str(text);
        }
    };
    while let Some((before, after)) = data.split_once('&') {
        plain(before, &mut decoded);
        let (entity, rest) = after.split_once(';').ok_or(MALFORMED)?;
        let value = match entity {
            "amp" => '&',
            "lt" => '<',
            "gt" => '>',
            "quot" => '"',
            "apos" => '\'',
            _ => {
                let (digits, radix) = if let Some(digits) = entity.strip_prefix("#x") {
                    (digits, 16)
                } else if let Some(digits) = entity.strip_prefix('#') {
                    (digits, 10)
                } else {
                    return Err(MALFORMED);
                };
                if !digits.chars().all(|ch| ch.is_ascii_hexdigit()) {
                    return Err(MALFORMED);
                }
                u32::from_str_radix(digits, radix)
                    .ok()
                    .and_then(char::from_u32)
                    .filter(|&value| xml_char(value))
                    .ok_or(MALFORMED)?
            }
        };
        decoded.push(value);
        data = rest;
    }
    plain(data, &mut decoded);
    Ok(decoded)
}

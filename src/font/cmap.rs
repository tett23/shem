//! Embedded and predefined CID CMaps (docs/adr/0044, 0045 and 0046).

mod predefined;

use std::collections::BTreeMap;

use crate::error::{Error, Result};
use crate::flate;
use crate::pdf::filter::Filters;
use crate::pdf::lexer::{Lexer, Token, hex_bytes, object_from};
use crate::pdf::{Dict, Document, MAX_STREAM_BYTES, Object, Ref, Stream};

const MAX_CHAIN_DEPTH: usize = 5;

#[derive(Debug, Default)]
pub(super) struct CMap {
    vertical: bool,
    spaces: CodeSpaces,
    // Least specific first, so the outermost layer can shadow the bases.
    layers: Vec<Mappings>,
    identity_base: bool,
}

#[derive(Debug, Default)]
struct Mappings {
    normal: Table,
    notdef: Table,
}

#[derive(Debug, PartialEq, Eq)]
pub(super) struct Code {
    pub cid: Option<u16>,
    pub notdef: Option<u16>,
    pub word_space: bool,
    /// The length in bytes and the value of the code, for ToUnicode
    /// (docs/adr/0077).
    pub raw: (usize, u32),
}

impl CMap {
    pub(super) fn load(
        doc: &Document,
        stream: &Stream,
        cidfont: &Dict,
        reference: Option<Ref>,
    ) -> Result<Self> {
        Chain::new(doc, cidfont)?
            .load(stream, reference, 1)
            .map(|(_, cmap)| cmap)
    }

    /// The bytes of a predefined CMap, for the CJK substitutes
    /// (docs/adr/0067).
    pub(super) fn predefined_data(name: &[u8]) -> Option<&'static [u8]> {
        predefined::data(name)
    }

    pub(super) fn load_predefined(doc: &Document, name: &[u8], cidfont: &Dict) -> Result<Self> {
        let data = predefined::data(name).ok_or_else(|| {
            Error::new(format!(
                "unsupported Encoding {}",
                String::from_utf8_lossy(name)
            ))
        })?;
        Chain::new(doc, cidfont)?.load_predefined(name, data, 1)
    }

    pub(super) fn is_vertical(&self) -> bool {
        self.vertical
    }

    pub(super) fn decode_next(&self, bytes: &mut impl Iterator<Item = u8>) -> Result<Option<Code>> {
        let Some(first) = bytes.next() else {
            return Ok(None);
        };
        let mut code = [first, 0, 0, 0];
        for len in 1..=4 {
            let prefix = &code[..len];
            let mut can_extend = false;
            for range in self.spaces.candidates(prefix) {
                if range.contains_prefix(prefix) {
                    if len == range.len {
                        let cid = self
                            .layers
                            .iter()
                            .rev()
                            .find_map(|layer| layer.normal.get(prefix))
                            .or_else(|| {
                                self.identity_base
                                    .then(|| u16::from_be_bytes([code[0], code[1]]))
                            });
                        return Ok(Some(Code {
                            cid,
                            notdef: self
                                .layers
                                .iter()
                                .rev()
                                .find_map(|layer| layer.notdef.get(prefix)),
                            word_space: len == 1 && first == 32,
                            raw: (len, prefix.iter().fold(0u32, |v, &b| v << 8 | u32::from(b))),
                        }));
                    }
                    can_extend = true;
                    break;
                }
            }
            if !can_extend {
                break;
            }
            code[len] = bytes
                .next()
                .ok_or_else(|| Error::new("incomplete CMap code"))?;
        }
        Err(Error::new("code is outside the CMap codespace"))
    }
}

struct Chain<'d> {
    doc: &'d Document,
    descendant: SystemInfo,
    references: Vec<Ref>,
    remaining: usize,
}

impl<'d> Chain<'d> {
    fn new(doc: &'d Document, cidfont: &Dict) -> Result<Self> {
        Ok(Self {
            doc,
            descendant: SystemInfo::in_dictionary(doc, cidfont)?,
            references: Vec::new(),
            remaining: MAX_STREAM_BYTES,
        })
    }

    fn check_collection(&self, system: &SystemInfo) -> Result<()> {
        if system.registry != self.descendant.registry
            || system.ordering != self.descendant.ordering
        {
            return Err(Error::new(
                "CMap and CIDFont use different character collections",
            ));
        }
        Ok(())
    }

    fn load(
        &mut self,
        stream: &Stream,
        reference: Option<Ref>,
        depth: usize,
    ) -> Result<(Vec<u8>, CMap)> {
        if let Some(reference) = reference {
            if self.references.contains(&reference) {
                return Err(Error::new("cycle in CMap UseCMap chain").at_object(reference.num));
            }
            self.references.push(reference);
        }
        if depth > MAX_CHAIN_DEPTH {
            return Err(Error::new("CMap UseCMap chain exceeds maximum depth"));
        }
        let doc = self.doc;
        if !matches!(doc.get(&stream.dict, "Type")?, Some(Object::Name(n)) if n == b"CMap") {
            return Err(Error::new("expected a CMap stream of Type /CMap"));
        }
        let Some(Object::Name(name)) = doc.get(&stream.dict, "CMapName")? else {
            return Err(Error::new("CMap dictionary is missing a CMapName name"));
        };
        let system = SystemInfo::in_dictionary(doc, &stream.dict)?;
        self.check_collection(&system)?;
        let mode = match doc.get(&stream.dict, "WMode")? {
            None => 0,
            Some(Object::Int(mode @ (0 | 1))) => mode,
            _ => return Err(Error::new("invalid CMap dictionary WMode")),
        };
        let filters = Filters::from_dict(&stream.dict, |object| doc.resolve(object), false)?;
        let data = filters.bytes(stream, self.remaining, MAX_STREAM_BYTES)?;
        self.remaining = self
            .remaining
            .checked_sub(data.len())
            .ok_or_else(|| flate::too_large(self.remaining))?;
        let (base_name, base) = self.load_base(stream.dict.get(b"UseCMap".as_slice()), depth)?;
        let (cmap, _) =
            Parser::new(doc, &data, base).parse(&name, Some((&system, mode)), |body| {
                if base_name.as_deref() != Some(body) {
                    return Err(Error::new("CMap: invalid usecmap declaration"));
                }
                Ok(None)
            })?;
        Ok((name, cmap))
    }

    fn load_predefined(&self, name: &[u8], data: &[u8], depth: usize) -> Result<CMap> {
        if depth > MAX_CHAIN_DEPTH {
            return Err(Error::new("CMap UseCMap chain exceeds maximum depth"));
        }
        let (cmap, system) =
            Parser::new(self.doc, data, CMap::default()).parse(name, None, |base| {
                let data = predefined::data(base)
                    .ok_or_else(|| Error::new("invalid or unsupported CMap UseCMap"))?;
                self.load_predefined(base, data, depth + 1).map(Some)
            })?;
        self.check_collection(&system)?;
        Ok(cmap)
    }

    fn load_base(
        &mut self,
        value: Option<&Object>,
        depth: usize,
    ) -> Result<(Option<Vec<u8>>, CMap)> {
        let Some(value) = value else {
            return Ok((None, CMap::default()));
        };
        match self.doc.resolve_with_ref(value)? {
            (Object::Null, reference) if reference.is_some() || matches!(value, Object::Null) => {
                Ok((None, CMap::default()))
            }
            (Object::Stream(stream), reference) => {
                let (name, base) = self.load(&stream, reference, depth + 1)?;
                Ok((Some(name), base))
            }
            (Object::Name(name), _) if matches!(name.as_slice(), b"Identity-H" | b"Identity-V") => {
                if depth == MAX_CHAIN_DEPTH {
                    return Err(Error::new("CMap UseCMap chain exceeds maximum depth"));
                }
                let mut spaces = CodeSpaces::default();
                spaces.ranges.push(CodeRange {
                    low: [0; 4],
                    high: [u8::MAX, u8::MAX, 0, 0],
                    len: 2,
                });
                spaces.finish()?;
                Ok((
                    Some(name),
                    CMap {
                        spaces,
                        identity_base: true,
                        ..CMap::default()
                    },
                ))
            }
            (Object::Name(name), _) => {
                let data = predefined::data(&name)
                    .ok_or_else(|| Error::new("invalid or unsupported CMap UseCMap"))?;
                let base = self.load_predefined(&name, data, depth + 1)?;
                Ok((Some(name), base))
            }
            _ => Err(Error::new("invalid or unsupported CMap UseCMap")),
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
struct SystemInfo {
    registry: Vec<u8>,
    ordering: Vec<u8>,
    supplement: i64,
}

impl SystemInfo {
    fn in_dictionary(doc: &Document, dictionary: &Dict) -> Result<Self> {
        let info = doc
            .get_dict(dictionary, "CIDSystemInfo")?
            .ok_or_else(|| Error::new("missing CMap or CIDFont CIDSystemInfo"))?;
        Self::read(doc, &info)
    }

    fn read(doc: &Document, info: &Dict) -> Result<Self> {
        let string = |key| match doc.get(info, key)? {
            Some(Object::String(bytes)) => Ok(bytes),
            _ => Err(Error::new(format!("invalid CIDSystemInfo {key}"))),
        };
        let registry = string("Registry")?;
        let ordering = string("Ordering")?;
        let Some(Object::Int(supplement @ 0..)) = doc.get(info, "Supplement")? else {
            return Err(Error::new("invalid CIDSystemInfo Supplement"));
        };
        Ok(Self {
            registry,
            ordering,
            supplement,
        })
    }
}

#[derive(Debug)]
struct CodeRange {
    low: [u8; 4],
    high: [u8; 4],
    len: usize,
}

/// Each byte is an axis of the range. Ordering the numeric envelope of each
/// range cuts down the candidates; actual membership still compares bytes.
#[derive(Debug, Default)]
struct CodeSpaces {
    ranges: Vec<CodeRange>,
    max_through: Vec<u32>,
}

fn prefix_bounds(prefix: &[u8]) -> (u32, u32) {
    let mut low = [0; 4];
    let mut high = [u8::MAX; 4];
    low[..prefix.len()].copy_from_slice(prefix);
    high[..prefix.len()].copy_from_slice(prefix);
    (u32::from_be_bytes(low), u32::from_be_bytes(high))
}

impl CodeSpaces {
    fn finish(&mut self) -> Result<()> {
        if self.ranges.is_empty() {
            return Err(Error::new("CMap: missing codespace"));
        }
        self.ranges.sort_unstable_by_key(|range| range.low);
        let mut max = 0;
        for (i, current) in self.ranges.iter().enumerate() {
            let start = self
                .max_through
                .partition_point(|&value| value < u32::from_be_bytes(current.low));
            if self.ranges[start..i]
                .iter()
                .any(|space| space.overlaps(current))
            {
                return Err(Error::new("CMap: overlapping codespace ranges"));
            }
            max = max.max(prefix_bounds(&current.high[..current.len]).1);
            self.max_through.push(max);
        }
        Ok(())
    }

    fn candidates(&self, prefix: &[u8]) -> &[CodeRange] {
        let (low, high) = prefix_bounds(prefix);
        let start = self.max_through.partition_point(|&value| value < low);
        let end = self
            .ranges
            .partition_point(|range| u32::from_be_bytes(range.low) <= high);
        &self.ranges[start..end]
    }
}

impl CodeRange {
    fn contains_prefix(&self, prefix: &[u8]) -> bool {
        prefix.len() <= self.len
            && prefix
                .iter()
                .zip(self.low.iter().zip(&self.high))
                .all(|(byte, (low, high))| low <= byte && byte <= high)
    }

    /// Includes overlap between a short code and the prefix of a longer code.
    fn overlaps(&self, other: &Self) -> bool {
        (0..self.len.min(other.len))
            .all(|i| self.low[i] <= other.high[i] && other.low[i] <= self.high[i])
    }

    fn covered_by(&self, spaces: &CodeSpaces) -> bool {
        let prefix = &self.low[..self.len - 1];
        let (start, end) = self.last_byte_range();
        // Codespaces are disjoint. Coverage can straddle adjacent codespaces.
        let covered: usize = spaces
            .candidates(prefix)
            .iter()
            .filter(|space| space.len == self.len && space.contains_prefix(prefix))
            .map(|space| {
                let (lo, hi) = space.last_byte_range();
                let start = usize::from(lo.max(start));
                let end = usize::from(hi.min(end)) + 1;
                end.saturating_sub(start)
            })
            .sum();
        covered == usize::from(end) - usize::from(start) + 1
    }

    fn last_byte_range(&self) -> (u8, u8) {
        (self.low[self.len - 1], self.high[self.len - 1])
    }
}

#[derive(Clone, Copy, Debug)]
struct Mapping {
    low: u8,
    high: u8,
    cid: u16,
    increment: bool,
}

impl Mapping {
    fn at(self, byte: u8) -> u16 {
        if self.increment {
            self.cid + u16::from(byte - self.low)
        } else {
            self.cid
        }
    }

    fn from(self, low: u8) -> Self {
        Self {
            low,
            cid: self.at(low),
            ..self
        }
    }
}

#[derive(Debug, Default)]
struct Table(BTreeMap<(usize, [u8; 3]), Vec<Mapping>>);

impl Table {
    fn key(code: &[u8]) -> (usize, [u8; 3]) {
        let mut prefix = [0; 3];
        let len = code.len();
        prefix[..len - 1].copy_from_slice(&code[..len - 1]);
        (len, prefix)
    }

    fn insert(&mut self, range: &CodeRange, mapping: Mapping) {
        let entries = self
            .0
            .entry(Self::key(&range.low[..range.len]))
            .or_default();
        // Leave only the parts of earlier entries not covered by this one.
        // At most one earlier entry can have both a head and a tail.
        let mut tail = None;
        entries.retain_mut(|item| {
            if item.high < mapping.low || item.low > mapping.high {
                return true;
            }
            if item.low < mapping.low {
                if item.high > mapping.high {
                    tail = Some(item.from(mapping.high + 1));
                }
                item.high = mapping.low - 1;
                true
            } else if item.high > mapping.high {
                *item = item.from(mapping.high + 1);
                true
            } else {
                false
            }
        });
        entries.extend(tail);
        entries.push(mapping);
    }

    fn sort(&mut self) {
        for entries in self.0.values_mut() {
            entries.sort_unstable_by_key(|m| m.low);
        }
    }

    fn get(&self, code: &[u8]) -> Option<u16> {
        let byte = code[code.len() - 1];
        let entries = self.0.get(&Self::key(code))?;
        let index = entries.partition_point(|m| m.low <= byte).checked_sub(1)?;
        let mapping = entries[index];
        (byte <= mapping.high).then(|| mapping.at(byte))
    }
}

#[derive(Clone, Copy)]
enum Block {
    Spaces,
    CidChar,
    CidRange,
    NotdefChar,
    NotdefRange,
}

impl Block {
    fn end(self) -> &'static [u8] {
        match self {
            Self::Spaces => b"endcodespacerange",
            Self::CidChar => b"endcidchar",
            Self::CidRange => b"endcidrange",
            Self::NotdefChar => b"endnotdefchar",
            Self::NotdefRange => b"endnotdefrange",
        }
    }
}

struct Parser<'a, 'd> {
    lexer: Lexer<'a>,
    doc: &'d Document,
    cmap: CMap,
    mappings: Mappings,
    seen_usecmap: bool,
    started_codespaces: bool,
    started_mappings: bool,
    name: Option<Vec<u8>>,
    system: Option<SystemInfo>,
    mode: i64,
}

impl<'a, 'd> Parser<'a, 'd> {
    fn new(doc: &'d Document, data: &'a [u8], cmap: CMap) -> Self {
        Self {
            lexer: Lexer::new(data, 0),
            doc,
            cmap,
            mappings: Mappings::default(),
            seen_usecmap: false,
            started_codespaces: false,
            started_mappings: false,
            name: None,
            system: None,
            mode: 0,
        }
    }

    fn error(&self, message: &str) -> Error {
        Error::new(format!("CMap: {message}")).at_offset(self.lexer.position())
    }

    fn next(&mut self) -> Result<Token<'a>> {
        self.lexer
            .next_token()?
            .map(|(_, t)| t)
            .ok_or_else(|| self.error("unexpected end of stream"))
    }

    fn keyword(&mut self, word: &[u8]) -> Result<()> {
        match self.next()? {
            Token::Keyword(actual) if actual == word => Ok(()),
            _ => Err(self.error(&format!("expected {}", String::from_utf8_lossy(word)))),
        }
    }

    fn name(&mut self, name: &[u8]) -> Result<()> {
        match self.next()? {
            Token::Name(actual) if actual.as_ref() == name => Ok(()),
            _ => Err(self.error(&format!("expected /{}", String::from_utf8_lossy(name)))),
        }
    }

    fn object(&mut self, token: Token<'a>) -> Result<Object> {
        let offset = self.lexer.position();
        object_from(&mut self.lexer, offset, token, false)
    }

    fn start(&mut self) -> Result<bool> {
        match self.next()? {
            Token::Keyword(b"begincmap") => Ok(false),
            Token::Name(name) if name.as_ref() == b"CIDInit" => {
                self.name(b"ProcSet")?;
                self.keyword(b"findresource")?;
                self.keyword(b"begin")?;
                if !matches!(self.next()?, Token::Int(0..)) {
                    return Err(self.error("expected a dictionary size"));
                }
                self.keyword(b"dict")?;
                self.keyword(b"begin")?;
                self.keyword(b"begincmap")?;
                Ok(true)
            }
            _ => Err(self.error("expected begincmap")),
        }
    }

    fn parse(
        mut self,
        name: &[u8],
        dictionary: Option<(&SystemInfo, i64)>,
        mut load_base: impl FnMut(&[u8]) -> Result<Option<CMap>>,
    ) -> Result<(CMap, SystemInfo)> {
        let wrapped = self.start()?;
        loop {
            match self.next()? {
                Token::Keyword(b"endcmap") => break,
                Token::Name(name) => self.declaration(&name, &mut load_base)?,
                Token::Int(value) => self.numbered_block(value)?,
                _ => return Err(self.error("unsupported declaration or block")),
            }
        }
        if wrapped {
            self.keyword(b"CMapName")?;
            self.keyword(b"currentdict")?;
            self.name(b"CMap")?;
            self.keyword(b"defineresource")?;
            self.keyword(b"pop")?;
            self.keyword(b"end")?;
            self.keyword(b"end")?;
        }
        if self.lexer.next_token()?.is_some() {
            return Err(self.error("unexpected data after endcmap"));
        }
        if self.name.as_deref() != Some(name) {
            return Err(self.error("CMapName does not match the expected name"));
        }
        let Some(system) = self.system.take() else {
            return Err(self.error("missing CIDSystemInfo"));
        };
        if let Some((expected_system, expected_mode)) = dictionary {
            if &system != expected_system {
                return Err(self.error("CIDSystemInfo does not match the dictionary"));
            }
            if self.mode != expected_mode {
                return Err(self.error("WMode does not match the dictionary"));
            }
        }
        if self.cmap.spaces.max_through.is_empty() {
            self.cmap.spaces.finish()?;
        }
        self.mappings.normal.sort();
        self.mappings.notdef.sort();
        self.cmap.layers.push(self.mappings);
        self.cmap.vertical = self.mode == 1;
        Ok((self.cmap, system))
    }

    fn declaration(
        &mut self,
        name: &[u8],
        load_base: impl FnOnce(&[u8]) -> Result<Option<CMap>>,
    ) -> Result<()> {
        let value = self.next()?;
        if matches!(value, Token::Keyword(b"usecmap")) {
            if self.seen_usecmap || self.started_codespaces || self.started_mappings {
                return Err(self.error("invalid usecmap declaration"));
            }
            if let Some(base) = load_base(name).map_err(|e| e.at_offset(self.lexer.position()))? {
                self.cmap = base;
            }
            self.seen_usecmap = true;
            return Ok(());
        }
        match (name, value) {
            (b"CMapName", Token::Name(n)) => self.name = Some(n.into_owned()),
            (b"CIDSystemInfo", token) => self.system = Some(self.system_info(token)?),
            (b"WMode", Token::Int(v @ (0 | 1))) => self.mode = v,
            (b"CMapVersion", Token::Int(_) | Token::Real(_))
            | (b"CMapType" | b"UIDOffset", Token::Int(_)) => {}
            (b"XUID", Token::ArrayOpen) => {
                let Object::Array(values) = self.object(Token::ArrayOpen)? else {
                    unreachable!("an array starts with ArrayOpen");
                };
                if !values.iter().all(|v| matches!(v, Object::Int(0..))) {
                    return Err(self.error("invalid XUID"));
                }
            }
            _ => {
                return Err(self.error(&format!(
                    "unsupported or invalid /{}",
                    String::from_utf8_lossy(name)
                )));
            }
        }
        self.keyword(b"def")
    }

    fn system_info(&mut self, token: Token<'a>) -> Result<SystemInfo> {
        let dict = match token {
            Token::DictOpen => match self.object(token)? {
                Object::Dict(dict) => dict,
                _ => unreachable!("a dictionary starts with DictOpen"),
            },
            Token::Int(0..) => {
                self.keyword(b"dict")?;
                self.keyword(b"dup")?;
                self.keyword(b"begin")?;
                let mut dict = Dict::new();
                loop {
                    let key = match self.next()? {
                        Token::Keyword(b"end") => break,
                        Token::Name(name)
                            if matches!(
                                name.as_ref(),
                                b"Registry" | b"Ordering" | b"Supplement"
                            ) =>
                        {
                            name
                        }
                        _ => return Err(self.error("invalid CIDSystemInfo entry")),
                    };
                    let value = self.next()?;
                    dict.insert(key.into_owned(), self.object(value)?);
                    self.keyword(b"def")?;
                }
                dict
            }
            _ => return Err(self.error("expected CIDSystemInfo dictionary")),
        };
        SystemInfo::read(self.doc, &dict)
    }

    fn numbered_block(&mut self, count: i64) -> Result<()> {
        let block = match self.next()? {
            Token::Keyword(b"usefont") if count == 0 => return Ok(()),
            Token::Keyword(b"begincodespacerange") => Block::Spaces,
            Token::Keyword(b"begincidchar") => Block::CidChar,
            Token::Keyword(b"begincidrange") => Block::CidRange,
            Token::Keyword(b"beginnotdefchar") => Block::NotdefChar,
            Token::Keyword(b"beginnotdefrange") => Block::NotdefRange,
            _ => return Err(self.error("unsupported numbered operator")),
        };
        if !(0..=100).contains(&count) {
            return Err(self.error("invalid block entry count"));
        }
        if matches!(block, Block::Spaces) {
            if self.started_mappings {
                return Err(self.error("codespace must precede mappings"));
            }
            if !self.cmap.spaces.max_through.is_empty() {
                return Err(self.error("cannot redeclare an inherited codespace"));
            }
            self.started_codespaces = true;
            for _ in 0..count {
                let range = self.code_range(false)?;
                self.cmap.spaces.ranges.push(range);
            }
        } else {
            if self.cmap.spaces.max_through.is_empty() {
                self.cmap.spaces.finish()?;
            }
            self.started_mappings = true;
            for _ in 0..count {
                self.mapping(block)?;
            }
        }
        self.keyword(block.end())
    }

    fn code(&mut self) -> Result<([u8; 4], usize)> {
        let raw = match self.next()? {
            Token::HexString(raw) => raw,
            Token::Keyword(word) => {
                return Err(self.error(&format!(
                    "expected hexadecimal character code, found {}",
                    String::from_utf8_lossy(word)
                )));
            }
            _ => return Err(self.error("expected hexadecimal character code")),
        };
        let mut code = [0; 4];
        let mut bytes = hex_bytes(raw);
        let mut len = 0;
        for (target, source) in code.iter_mut().zip(bytes.by_ref()) {
            *target = source;
            len += 1;
        }
        if len == 0 || bytes.next().is_some() {
            return Err(self.error("character code must contain one to four bytes"));
        }
        Ok((code, len))
    }

    fn code_range(&mut self, single: bool) -> Result<CodeRange> {
        let (low, len) = self.code()?;
        let (high, other_len) = if single { (low, len) } else { self.code()? };
        if len != other_len || low.iter().zip(high).any(|(lo, hi)| *lo > hi) {
            return Err(self.error("invalid character code bounds"));
        }
        Ok(CodeRange { low, high, len })
    }

    fn mapping(&mut self, block: Block) -> Result<()> {
        let range = self.code_range(matches!(block, Block::CidChar | Block::NotdefChar))?;
        let prefix_len = range.len - 1;
        if range.low[..prefix_len] != range.high[..prefix_len] {
            return Err(self.error("mapping bounds differ before the last byte"));
        }
        if !range.covered_by(&self.cmap.spaces) {
            return Err(self.error("mapping is outside the codespace"));
        }
        let cid = match self.next()? {
            Token::Int(value) => {
                u16::try_from(value).map_err(|_| self.error("CID out of range"))?
            }
            _ => return Err(self.error("expected integer CID")),
        };
        let (low, high) = range.last_byte_range();
        let increment = matches!(block, Block::CidRange);
        if increment && cid.checked_add(u16::from(high - low)).is_none() {
            return Err(self.error("CID out of range"));
        }
        let table = if matches!(block, Block::NotdefChar | Block::NotdefRange) {
            &mut self.mappings.notdef
        } else {
            &mut self.mappings.normal
        };
        table.insert(
            &range,
            Mapping {
                low,
                high,
                cid,
                increment,
            },
        );
        Ok(())
    }
}

#[cfg(test)]
mod tests;

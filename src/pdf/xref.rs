//! Cross-reference sections and object streams (docs/adr/0036).

use super::{Dict, MAX_STREAM_BYTES, Object, Ref, Stream, filter, unsupported};
use crate::error::{Error, Result};
use crate::pdf::lexer::{Lexer, Token, parse_object};
use std::collections::{BTreeMap, BTreeSet};

pub(super) type Xref = BTreeMap<u32, Entry>;

#[derive(Clone, Copy)]
pub(super) enum Entry {
    Free,
    Direct { offset: usize, generation: u16 },
    Compressed { stream: u32, index: usize },
}

impl Entry {
    pub(super) fn generation(self) -> Option<u16> {
        match self {
            Self::Free => None,
            Self::Direct { generation, .. } => Some(generation),
            Self::Compressed { .. } => Some(0),
        }
    }
}

/// The most entries of the xref sections of one document, all the
/// sections together (docs/adr/0057), and of a rebuilt table
/// (docs/adr/0062).
const MAX_XREF_ENTRIES: usize = 1 << 22;

/// Counts `more` entries before they are put in a table: `read` is the
/// number of the entries of all the sections of the document so far.
pub(super) fn count_entries(read: &mut usize, more: usize) -> Result<()> {
    *read = read
        .checked_add(more)
        .filter(|&entries| entries <= MAX_XREF_ENTRIES)
        .ok_or_else(|| Error::new(format!("more than {MAX_XREF_ENTRIES} xref entries")))?;
    Ok(())
}

/// Why the cross-reference sections cannot be used.
pub(super) enum Failure {
    /// An error that docs/adr/0062 rebuilds the table for.
    Broken,
    /// Any other error.
    Fatal(Error),
}

impl From<Error> for Failure {
    fn from(error: Error) -> Self {
        Self::Fatal(error)
    }
}

/// Read the latest revision and the earlier revisions it refers to. A
/// `startxref` or a `Prev` that points at neither a table nor an xref
/// stream is [`Failure::Broken`] (docs/adr/0062).
pub(super) fn read(data: &[u8], at: usize) -> std::result::Result<(Xref, Dict), Failure> {
    let mut visited = BTreeSet::new();
    // The entries of the tables, of the streams, of their XRefStm
    // supplements and of the sections that Prev leads to.
    let mut read = 0;
    let (mut entries, trailer) = section(data, at, &mut visited, &mut read)?;
    let mut previous = position(&trailer, "Prev")?;
    while let Some(at) = previous {
        let (older, older_trailer) = section(data, at, &mut visited, &mut read)?;
        for (num, entry) in older {
            entries.entry(num).or_insert(entry);
        }
        previous = position(&older_trailer, "Prev").map_err(|e| e.at_offset(at))?;
    }
    Ok((entries, trailer))
}

/// The revision at `at`, if `at` points at a table or an xref stream.
fn section(
    data: &[u8],
    at: usize,
    visited: &mut BTreeSet<usize>,
    read: &mut usize,
) -> std::result::Result<(Xref, Dict), Failure> {
    if !points_at_section(data, at) {
        return Err(Failure::Broken);
    }
    Ok(revision(data, at, visited, read)?)
}

/// Whether the tokens at `at` begin a table (`xref`) or an xref stream
/// (`<number> <generation> obj << /Type /XRef ... >> stream`).
fn points_at_section(data: &[u8], at: usize) -> bool {
    let mut lx = Lexer::new(data, at);
    match lx.next_token() {
        Ok(Some((_, Token::Keyword(b"xref")))) => true,
        Ok(Some((_, Token::Int(_)))) => {
            lx.set_position(at);
            header(&mut lx).is_some()
                && matches!(
                    parse_object(&mut lx, true),
                    Ok(Object::Dict(dict))
                        if dict.get(b"Type".as_slice()).and_then(Object::as_name) == Some(b"XRef")
                )
                && matches!(lx.next_token(), Ok(Some((_, Token::Keyword(b"stream")))))
        }
        _ => false,
    }
}

/// Whether every entry of type 1 points at the tokens
/// `<number> <generation> obj` of its object (docs/adr/0062). Only the
/// three tokens are read.
pub(super) fn entries_point_at_objects(data: &[u8], xref: &Xref) -> bool {
    xref.iter().all(|(&num, &entry)| match entry {
        Entry::Direct { offset, generation } => {
            header(&mut Lexer::new(data, offset)) == Some(Ref { num, generation })
        }
        Entry::Free | Entry::Compressed { .. } => true,
    })
}

/// The tokens `<number> <generation> obj` of a file object.
pub(super) fn header(lx: &mut Lexer<'_>) -> Option<Ref> {
    match (
        lx.next_token().ok()??,
        lx.next_token().ok()??,
        lx.next_token().ok()??,
    ) {
        ((_, Token::Int(num)), (_, Token::Int(generation)), (_, Token::Keyword(b"obj"))) => {
            Some(Ref {
                num: u32::try_from(num).ok()?,
                generation: u16::try_from(generation).ok()?,
            })
        }
        _ => None,
    }
}

fn revision(
    data: &[u8],
    at: usize,
    visited: &mut BTreeSet<usize>,
    read: &mut usize,
) -> Result<(Xref, Dict)> {
    visit(data, at, visited)?;
    let mut lx = Lexer::new(data, at);
    let (mut entries, trailer) = match lx.next_token()? {
        Some((_, Token::Keyword(b"xref"))) => table(&mut lx, read),
        Some((_, Token::Int(_))) => stream(data, at, read),
        _ => Err(Error::new("no xref section at the given offset")),
    }
    .map_err(|e| e.at_offset(at))?;
    unencrypted(&trailer).map_err(|e| e.at_offset(at))?;
    if let Some(supplement) = position(&trailer, "XRefStm").map_err(|e| e.at_offset(at))? {
        visit(data, supplement, visited)?;
        let (extra, extra_trailer) =
            stream(data, supplement, read).map_err(|e| e.at_offset(supplement))?;
        unencrypted(&extra_trailer).map_err(|e| e.at_offset(supplement))?;
        for (num, entry) in extra {
            entries.entry(num).or_insert(entry);
        }
    }
    Ok((entries, trailer))
}

fn visit(data: &[u8], at: usize, visited: &mut BTreeSet<usize>) -> Result<()> {
    if at >= data.len() {
        return Err(Error::new("xref offset outside the file").at_offset(at));
    }
    if !visited.insert(at) {
        return Err(Error::new("cycle in the xref sections").at_offset(at));
    }
    Ok(())
}

fn position(dict: &Dict, key: &str) -> Result<Option<usize>> {
    dict.get(key.as_bytes())
        .map(|value| natural(value, key))
        .transpose()
}

fn unencrypted(dict: &Dict) -> Result<()> {
    match dict.get(b"Encrypt".as_slice()) {
        Some(value) => Err(unsupported("Encrypt", value)),
        None => Ok(()),
    }
}

fn natural(value: &Object, key: &str) -> Result<usize> {
    value
        .as_int()
        .and_then(|n| usize::try_from(n).ok())
        .ok_or_else(|| Error::new(format!("{key} is not a non-negative integer")))
}

fn integer(lx: &mut Lexer<'_>, what: &str) -> Result<i64> {
    match lx.next_token()? {
        Some((_, Token::Int(n))) => Ok(n),
        _ => Err(Error::new(format!("expected an integer for {what}")).at_offset(lx.position())),
    }
}

fn table(lx: &mut Lexer<'_>, read: &mut usize) -> Result<(Xref, Dict)> {
    let mut entries = BTreeMap::new();
    loop {
        let at = lx.position();
        match lx.next_token()? {
            Some((_, Token::Keyword(b"trailer"))) => break,
            Some((_, Token::Int(start))) => {
                let start = u64::from(
                    u32::try_from(start)
                        .map_err(|_| Error::new("object number out of range").at_offset(at))?,
                );
                let count = u64::try_from(integer(lx, "xref subsection length")?)
                    .map_err(|_| Error::new("malformed xref subsection").at_offset(at))?;
                let end = start.checked_add(count).ok_or_else(Error::overflow)?;
                if end > u64::from(u32::MAX) + 1 {
                    return Err(Error::new("object number out of range").at_offset(at));
                }
                for num in start..end {
                    count_entries(read, 1).map_err(|e| e.at_offset(at))?;
                    let offset = integer(lx, "xref offset")?;
                    let generation = u16::try_from(integer(lx, "xref generation")?)
                        .map_err(|_| Error::new("generation out of range"))?;
                    let entry = match lx.next_token()? {
                        Some((_, Token::Keyword(b"n"))) => direct(
                            u64::try_from(offset).map_err(|_| Error::new("negative offset"))?,
                            generation,
                        )?,
                        Some((_, Token::Keyword(b"f"))) => {
                            u32::try_from(offset)
                                .map_err(|_| Error::new("xref free object number out of range"))?;
                            Entry::Free
                        }
                        _ => return Err(Error::new("malformed xref entry").at_offset(at)),
                    };
                    if entries.insert(num as u32, entry).is_some() {
                        return Err(
                            Error::new("duplicate object number in the xref table").at_offset(at)
                        );
                    }
                }
            }
            _ => return Err(Error::new("malformed xref table").at_offset(at)),
        }
    }
    match parse_object(lx, true)? {
        Object::Dict(dict) => Ok((entries, dict)),
        _ => Err(Error::new("trailer is not a dictionary")),
    }
}

/// An entry of type 1. An offset outside the file does not point at its
/// object, and the table is rebuilt (docs/adr/0062).
fn direct(offset: u64, generation: u16) -> Result<Entry> {
    let offset = usize::try_from(offset).map_err(|_| Error::overflow())?;
    Ok(Entry::Direct { offset, generation })
}

fn required_position(dict: &Dict, key: &str) -> Result<usize> {
    position(dict, key)?.ok_or_else(|| Error::new(format!("stream without {key}")))
}

fn stream(data: &[u8], at: usize, read: &mut usize) -> Result<(Xref, Dict)> {
    let (owner, obj) = read_indirect(data, at, None, |dict| required_position(dict, "Length"))?;
    let Object::Stream(Stream {
        dict,
        data: encoded,
    }) = obj
    else {
        return Err(Error::new("xref section is not a stream").at_object(owner.num));
    };
    if dict.get(b"Type".as_slice()).and_then(Object::as_name) != Some(b"XRef") {
        return Err(Error::new("xref stream without Type XRef").at_object(owner.num));
    }
    if dict.contains_key(b"F".as_slice()) || dict.contains_key(b"XRefStm".as_slice()) {
        return Err(Error::new("unsupported external or nested xref stream").at_object(owner.num));
    }
    position(&dict, "Prev")?;
    let rows = filter::decode_direct(&dict, &encoded, MAX_STREAM_BYTES)
        .map_err(|e| e.at_object(owner.num))?;
    let entries = stream_entries(&dict, &rows, read).map_err(|e| e.at_object(owner.num))?;
    Ok((entries, dict))
}

fn stream_entries(dict: &Dict, rows: &[u8], read: &mut usize) -> Result<Xref> {
    let Some([kind, first, second]) = dict.get(b"W".as_slice()).and_then(Object::as_array) else {
        return Err(Error::new("malformed xref stream W"));
    };
    let widths = [
        natural(kind, "W")?,
        natural(first, "W")?,
        natural(second, "W")?,
    ];
    let stride = widths.iter().try_fold(0usize, |sum, width| {
        sum.checked_add(*width).ok_or_else(Error::overflow)
    })?;
    let size = required_position(dict, "Size")? as u64;
    if size == 0 || size > u64::from(u32::MAX) + 1 {
        return Err(Error::new("xref stream Size out of range"));
    }
    let defaults = [Object::Int(0), Object::Int(size as i64)];
    let index = match dict.get(b"Index".as_slice()) {
        Some(Object::Array(index)) if index.len() % 2 == 0 => index.as_slice(),
        None => &defaults,
        _ => return Err(Error::new("malformed xref stream Index")),
    };
    let mut last = 0u64;
    let mut cursor = 0usize;
    let mut entries = BTreeMap::new();
    for [start, count] in index.as_chunks::<2>().0 {
        let start = natural(start, "Index")? as u64;
        let count = natural(count, "Index")?;
        let end = start
            .checked_add(count as u64)
            .ok_or_else(Error::overflow)?;
        if start < last || end > size {
            return Err(Error::new("overlapping or out-of-range xref Index"));
        }
        last = end;
        if count == 0 {
            continue;
        }
        if stride == 0 {
            return Err(Error::new("xref records have zero width"));
        }
        let bytes = count.checked_mul(stride).ok_or_else(Error::overflow)?;
        let next = cursor.checked_add(bytes).ok_or_else(Error::overflow)?;
        let section = rows
            .get(cursor..next)
            .ok_or_else(|| Error::new("truncated xref stream"))?;
        count_entries(read, count)?;
        for (num, row) in (start..end).zip(section.chunks_exact(stride)) {
            entries.insert(num as u32, stream_entry(row, widths)?);
        }
        cursor = next;
    }
    if cursor != rows.len() {
        return Err(Error::new("extra data after xref records"));
    }
    Ok(entries)
}

fn stream_entry(row: &[u8], [kind, first, second]: [usize; 3]) -> Result<Entry> {
    let field = |bytes: &[u8]| {
        bytes.iter().try_fold(0u64, |value, byte| {
            value
                .checked_mul(256)
                .and_then(|v| v.checked_add(u64::from(*byte)))
                .ok_or_else(Error::overflow)
        })
    };
    let kind_value = if kind == 0 { 1 } else { field(&row[..kind])? };
    if kind_value > 2 {
        return Ok(Entry::Free);
    }
    if first == 0 || (kind_value != 1 && second == 0) {
        return Err(Error::new("missing required xref stream field"));
    }
    let first_value = field(&row[kind..kind + first])?;
    let second_value = field(&row[kind + first..])?;
    match kind_value {
        0 => {
            u32::try_from(first_value).map_err(|_| Error::overflow())?;
            u16::try_from(second_value).map_err(|_| Error::new("generation out of range"))?;
            Ok(Entry::Free)
        }
        1 => direct(
            first_value,
            u16::try_from(second_value).map_err(|_| Error::new("generation out of range"))?,
        ),
        _ => Ok(Entry::Compressed {
            stream: u32::try_from(first_value).map_err(|_| Error::overflow())?,
            index: usize::try_from(second_value).map_err(|_| Error::overflow())?,
        }),
    }
}

/// Read a file object. The caller supplies the policy for resolving stream lengths.
pub(super) fn read_indirect(
    data: &[u8],
    offset: usize,
    expected: Option<Ref>,
    length: impl FnOnce(&Dict) -> Result<usize>,
) -> Result<(Ref, Object)> {
    let mut lx = Lexer::new(data, offset);
    let bad_header = || Error::new("the xref table does not point at the object").at_offset(offset);
    let owner = header(&mut lx).ok_or_else(bad_header)?;
    if expected.is_some_and(|value| value != owner) {
        return Err(bad_header());
    }
    let body = parse_object(&mut lx, true)?;
    let body = if matches!(lx.peek_token()?, Some((_, Token::Keyword(b"stream")))) {
        lx.next_token()?;
        let Object::Dict(dict) = body else {
            return Err(Error::new("stream without a dictionary").at_object(owner.num));
        };
        let length = length(&dict)?;
        let stream = read_data(data, &mut lx, length)?;
        Object::Stream(Stream { dict, data: stream })
    } else {
        body
    };
    if !matches!(lx.next_token()?, Some((_, Token::Keyword(b"endobj")))) {
        return Err(Error::new("object without endobj")
            .at_offset(lx.position())
            .at_object(owner.num));
    }
    Ok((owner, body))
}

fn read_data(data: &[u8], lx: &mut Lexer<'_>, length: usize) -> Result<Vec<u8>> {
    let pos = lx.position();
    let start = match data.get(pos..) {
        Some([b'\r', b'\n', ..]) => pos + 2,
        Some([b'\n', ..]) => pos + 1,
        _ => {
            return Err(Error::new("stream keyword not followed by an end of line").at_offset(pos));
        }
    };
    let end = start.checked_add(length).ok_or_else(Error::overflow)?;
    let bytes = data
        .get(start..end)
        .ok_or_else(|| Error::new("stream runs past the end of the file").at_offset(start))?;
    lx.set_position(end);
    if !matches!(lx.next_token()?, Some((_, Token::Keyword(b"endstream")))) {
        return Err(Error::new("no endstream after Length bytes").at_offset(end));
    }
    Ok(bytes.to_vec())
}

pub(super) struct ObjectStream {
    data: Vec<u8>,
    entries: Vec<(u32, usize)>,
}

impl ObjectStream {
    pub(super) fn parse(dict: &Dict, data: Vec<u8>) -> Result<Self> {
        let count = required_position(dict, "N")?;
        let first = required_position(dict, "First")?;
        let header = data
            .get(..first)
            .ok_or_else(|| Error::new("object stream First outside its data"))?;
        let mut lx = Lexer::new(header, 0);
        let mut entries = Vec::new();
        let mut numbers = BTreeSet::new();
        for _ in 0..count {
            let num = u32::try_from(integer(&mut lx, "object stream number")?)
                .map_err(|_| Error::new("object stream number out of range"))?;
            let relative = usize::try_from(integer(&mut lx, "object stream offset")?)
                .map_err(|_| Error::new("negative object stream offset"))?;
            let at = first.checked_add(relative).ok_or_else(Error::overflow)?;
            if at >= data.len()
                || entries
                    .last()
                    .map_or(at != first, |&(_, previous)| previous >= at)
            {
                return Err(Error::new(
                    "object stream offsets are invalid or out of order",
                ));
            }
            if num == 0 || !numbers.insert(num) {
                return Err(Error::new("invalid or duplicate object stream number"));
            }
            entries.push((num, at));
        }
        if lx.next_token()?.is_some() {
            return Err(Error::new(
                "extra data before the first object in an object stream",
            ));
        }
        Ok(Self { data, entries })
    }

    /// The numbers of the objects, in the order of their indexes.
    pub(super) fn numbers(&self) -> impl Iterator<Item = u32> + '_ {
        self.entries.iter().map(|&(num, _)| num)
    }

    pub(super) fn load(&self, num: u32, index: usize) -> Result<Object> {
        let &(expected, start) = self
            .entries
            .get(index)
            .ok_or_else(|| Error::new("object stream index out of range"))?;
        if expected != num {
            return Err(Error::new("object stream number does not match the xref"));
        }
        let end = self
            .entries
            .get(index + 1)
            .map_or(self.data.len(), |&(_, end)| end);
        let mut lx = Lexer::new(&self.data[..end], start);
        let object = parse_object(&mut lx, true)?;
        if matches!(object, Object::Ref(_)) || lx.next_token()?.is_some() {
            return Err(Error::new("invalid object body in the object stream").at_offset(start));
        }
        Ok(object)
    }
}

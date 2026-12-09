//! The reconstruction of a broken cross-reference table (docs/adr/0062).
//!
//! The file is scanned once from the start to the end for the tokens
//! `<number> <generation> obj`, skipping strings and the data of streams.
//! The members of the object streams become entries of type 2. Of two
//! definitions of a number, the one later in the file wins; a member of an
//! object stream is at the position of its stream.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Mutex;

use super::lexer::{Lexer, Token, parse_object};
use super::xref::{Entry, Xref, count_entries};
use super::{Dict, Document, Object, Ref};
use crate::error::{Error, Result};

/// The warning of a rebuilt table (docs/adr/0062).
pub(super) const REBUILT: &str = "rebuilt the cross-reference table";

#[cfg(test)]
thread_local! {
    static SCANS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// The number of scans of a file on this thread.
#[cfg(test)]
pub(super) fn scans() -> usize {
    SCANS.with(std::cell::Cell::get)
}

/// What one scan of the file finds.
#[derive(Default)]
struct Scan {
    /// The latest file object of each number, with its position.
    objects: BTreeMap<u32, (usize, u16)>,
    /// The numbers of the object streams.
    object_streams: BTreeSet<u32>,
    /// The dictionaries of `trailer` and of xref streams, in file order.
    trailers: Vec<Dict>,
    /// The entries counted so far.
    entries: usize,
}

/// The document with a table rebuilt from its bytes, with the warning of
/// the rebuild, and with the security handler of an encrypted PDF opened
/// with `password` (docs/adr/0062, docs/adr/0079).
///
/// If the scan finds a trailer with `Root`, its `Encrypt` is opened with
/// the table of the file objects alone, and the object streams are
/// decrypted before they are read. Otherwise the latest catalog is the
/// root, found after the object streams are read without decryption, and
/// the document is read as not encrypted.
pub(super) fn rebuild(document: Document, password: &str) -> Result<Document> {
    let scan = scan(&document.data)?;
    let direct: BTreeMap<u32, (usize, Entry)> = scan
        .objects
        .iter()
        .map(|(&num, &(offset, generation))| (num, (offset, Entry::Direct { offset, generation })))
        .collect();
    let trailer = scan
        .trailers
        .into_iter()
        .rev()
        .find(|trailer| trailer.contains_key(b"Root".as_slice()));
    let unopened = Document {
        xref: entries_of(&direct),
        trailer: trailer.clone().unwrap_or_default(),
        ..document
    };
    let provisional = Document {
        security: unopened.security(password)?,
        object_streams: Mutex::new(BTreeMap::new()),
        ..unopened
    };
    let mut entries = scan.entries;
    let positioned = scan
        .object_streams
        .iter()
        .filter_map(|&stream| {
            let &(at, _) = scan.objects.get(&stream)?;
            let members = provisional.object_stream(stream, &mut Vec::new()).ok()?;
            Some((stream, at, members.numbers().collect::<Vec<_>>()))
        })
        .try_fold(direct, |mut table, (stream, at, members)| {
            count_entries(&mut entries, members.len())?;
            members.iter().enumerate().for_each(|(index, &num)| {
                if table.get(&num).is_none_or(|&(earlier, _)| earlier < at) {
                    table.insert(num, (at, Entry::Compressed { stream, index }));
                }
            });
            Ok::<_, Error>(table)
        })?;
    let document = Document {
        xref: entries_of(&positioned),
        object_streams: Mutex::new(BTreeMap::new()),
        ..provisional
    };
    let trailer = match trailer {
        Some(trailer) => trailer,
        None => {
            let root = last_catalog(&document, &positioned)
                .ok_or_else(|| Error::new("no catalog in a rebuilt cross-reference table"))?;
            Dict::from([(b"Root".to_vec(), Object::Ref(root))])
        }
    };
    Ok(Document {
        trailer,
        warnings: vec![REBUILT.to_string()],
        ..document
    })
}

fn entries_of(table: &BTreeMap<u32, (usize, Entry)>) -> Xref {
    table
        .iter()
        .map(|(&num, &(_, entry))| (num, entry))
        .collect()
}

/// The object `/Type /Catalog` at the latest position.
fn last_catalog(document: &Document, table: &BTreeMap<u32, (usize, Entry)>) -> Option<Ref> {
    table
        .iter()
        .filter(|&(&num, _)| {
            document.load(num).is_ok_and(|object| {
                object
                    .as_dict()
                    .and_then(|dict| dict.get(b"Type".as_slice()))
                    .and_then(Object::as_name)
                    == Some(b"Catalog")
            })
        })
        .max_by_key(|&(_, &(at, entry))| match entry {
            Entry::Compressed { index, .. } => (at, index),
            Entry::Direct { .. } | Entry::Free => (at, 0),
        })
        .map(|(&num, &(_, entry))| Ref {
            num,
            generation: entry.generation().unwrap_or(0),
        })
}

/// Scans the file once (docs/adr/0062).
fn scan(data: &[u8]) -> Result<Scan> {
    #[cfg(test)]
    SCANS.with(|scans| scans.set(scans.get() + 1));
    let mut lx = Lexer::new(data, 0);
    let mut found = Scan::default();
    // The last two tokens, if they were integers, with their positions.
    let mut integers: [Option<(usize, i64)>; 2] = [None, None];
    loop {
        let token = match lx.next_token() {
            Ok(Some(token)) => token,
            Ok(None) => return Ok(found),
            Err(error) => {
                resume_after(&mut lx, &error);
                integers = [None, None];
                continue;
            }
        };
        match token {
            (at, Token::Int(value)) => integers = [integers[1], Some((at, value))],
            (_, Token::Keyword(b"obj")) => {
                if let [Some((at, num)), Some((_, generation))] = integers
                    && let (Ok(num), Ok(generation)) =
                        (u32::try_from(num), u16::try_from(generation))
                {
                    count_entries(&mut found.entries, 1).map_err(|e| e.at_offset(at))?;
                    found.objects.insert(num, (at, generation));
                    object_body(data, &mut lx, num, &mut found);
                }
                integers = [None, None];
            }
            (_, Token::Keyword(b"trailer")) => {
                match parse_object(&mut lx, true) {
                    Ok(Object::Dict(dict)) => found.trailers.push(dict),
                    Ok(_) => {}
                    Err(error) => resume_after(&mut lx, &error),
                }
                integers = [None, None];
            }
            (_, Token::Keyword(b"stream")) => {
                skip_stream(data, &mut lx, None);
                integers = [None, None];
            }
            _ => integers = [None, None],
        }
    }
}

/// Reads the body of the object `num` after `obj`, and skips the data of
/// its stream.
fn object_body(data: &[u8], lx: &mut Lexer<'_>, num: u32, found: &mut Scan) {
    let dict = match parse_object(lx, true) {
        Ok(Object::Dict(dict)) => dict,
        Ok(_) => return,
        Err(error) => return resume_after(lx, &error),
    };
    if !matches!(lx.peek_token(), Ok(Some((_, Token::Keyword(b"stream"))))) {
        return;
    }
    let _ = lx.next_token();
    let length = match dict.get(b"Length".as_slice()) {
        Some(&Object::Int(length)) => usize::try_from(length).ok(),
        _ => None,
    };
    skip_stream(data, lx, length);
    match dict.get(b"Type".as_slice()).and_then(Object::as_name) {
        Some(b"ObjStm") => {
            found.object_streams.insert(num);
        }
        Some(b"XRef") => found.trailers.push(dict),
        _ => {}
    }
}

/// Moves past the data of a stream after the keyword `stream`: `length`
/// bytes from the end of line if the length is a direct integer that
/// stays in the file, or else up to the next `endstream`.
fn skip_stream(data: &[u8], lx: &mut Lexer<'_>, length: Option<usize>) {
    let pos = lx.position();
    let start = match data.get(pos..) {
        Some([b'\r', b'\n', ..]) => pos + 2,
        Some([b'\n', ..]) => pos + 1,
        _ => pos,
    };
    let end = length
        .and_then(|length| start.checked_add(length))
        .filter(|&end| end <= data.len())
        .unwrap_or_else(|| {
            data[start.min(data.len())..]
                .windows(9)
                .position(|w| w == b"endstream")
                .map_or(data.len(), |at| start + at)
        });
    lx.set_position(end);
}

/// Moves the lexer past a token it cannot read. A hexadecimal string that
/// fails is skipped up to its `>`, so that the scan stays linear.
fn resume_after(lx: &mut Lexer<'_>, error: &Error) {
    let data = lx.data();
    let at = error.offset().unwrap_or(lx.position());
    let next = if data.get(at) == Some(&b'<') && data.get(at + 1) != Some(&b'<') {
        data[at + 1..]
            .iter()
            .position(|&c| c == b'>')
            .map_or(data.len(), |end| at + end + 2)
    } else {
        at + 1
    };
    lx.set_position(next.max(lx.position()));
}

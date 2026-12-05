//! The file structure and the objects of PDF (docs/adr/0002).
//!
//! An xref maps the latest revision's objects to file offsets or to members
//! of object streams (docs/adr/0036).

pub(crate) mod filter;
pub mod lexer;
mod xref;

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex};

use crate::error::{Error, Result};
use crate::fixed::Fixed;
use lexer::{Lexer, Token, parse_object};
use xref::{Entry, ObjectStream, Xref};

pub type Dict = BTreeMap<Vec<u8>, Object>;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Ref {
    pub num: u32,
    pub generation: u16,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stream {
    pub dict: Dict,
    pub data: Vec<u8>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Object {
    Null,
    Bool(bool),
    Int(i64),
    Real(Fixed),
    String(Vec<u8>),
    Name(Vec<u8>),
    Array(Vec<Object>),
    Dict(Dict),
    Stream(Stream),
    Ref(Ref),
}

impl Object {
    pub fn as_dict(&self) -> Option<&Dict> {
        match self {
            Object::Dict(d) => Some(d),
            Object::Stream(s) => Some(&s.dict),
            _ => None,
        }
    }

    pub fn as_name(&self) -> Option<&[u8]> {
        match self {
            Object::Name(n) => Some(n),
            _ => None,
        }
    }

    pub fn as_int(&self) -> Option<i64> {
        match self {
            Object::Int(i) => Some(*i),
            _ => None,
        }
    }

    pub fn as_array(&self) -> Option<&[Object]> {
        match self {
            Object::Array(a) => Some(a),
            _ => None,
        }
    }

    /// A number, integer or real, as Q32.32.
    pub fn as_number(&self) -> Option<Result<Fixed>> {
        match self {
            Object::Int(i) => Some(Fixed::from_int(*i)),
            Object::Real(v) => Some(Ok(*v)),
            _ => None,
        }
    }

    /// A short description for error messages, such as `90` or `LZWDecode`.
    pub fn describe(&self) -> String {
        match self {
            Object::Null => "null".into(),
            Object::Bool(b) => b.to_string(),
            Object::Int(i) => i.to_string(),
            Object::Real(v) => v.to_string(),
            Object::String(_) => "(string)".into(),
            Object::Name(n) => String::from_utf8_lossy(n).into_owned(),
            Object::Array(a) => format!(
                "[{}]",
                a.iter().map(Object::describe).collect::<Vec<_>>().join(" ")
            ),
            Object::Dict(_) => "<<...>>".into(),
            Object::Stream(_) => "stream".into(),
            Object::Ref(r) => format!("{} {} R", r.num, r.generation),
        }
    }
}

/// Parses one object from bytes (for tests and small inputs).
pub fn parse_object_bytes(s: &[u8]) -> Result<Object> {
    parse_object(&mut Lexer::new(s, 0), true)
}

/// A stream inflates to at most this many bytes (docs/adr/0021).
const MAX_STREAM_BYTES: usize = 1 << 26;

/// The page tree has at most this many levels, the root being the first
/// (docs/adr/0021).
const MAX_PAGE_TREE_DEPTH: usize = 64;

/// A page, with the inherited attributes applied.
#[derive(Clone, Debug)]
pub struct Page {
    /// The index from 0.
    pub index: usize,
    pub object: u32,
    /// `[llx lly urx ury]`, normalized so that `llx <= urx` and `lly <= ury`.
    pub media_box: [Fixed; 4],
    pub resources: Dict,
    /// The decoded content, the streams of an array joined with a space.
    pub contents: Vec<u8>,
}

pub struct Document {
    data: Vec<u8>,
    xref: Xref,
    trailer: Dict,
    object_streams: Mutex<BTreeMap<u32, Arc<ObjectStream>>>,
}

fn unsupported(key: &str, value: &Object) -> Error {
    Error::new(format!("unsupported {key} {}", value.describe()))
}

impl Document {
    pub fn parse(data: &[u8]) -> Result<Document> {
        if !data.starts_with(b"%PDF-") {
            return Err(Error::new("not a PDF: no %PDF- header"));
        }
        let tail_start = data.len().saturating_sub(1024);
        let at = data[tail_start..]
            .windows(9)
            .rposition(|w| w == b"startxref")
            .map(|p| tail_start + p)
            .ok_or_else(|| Error::new("no startxref"))?;
        let mut lx = Lexer::new(data, at + 9);
        let xref_at = match lx.next_token()? {
            Some((_, Token::Int(i))) => {
                usize::try_from(i).map_err(|_| Error::new("malformed startxref"))?
            }
            _ => return Err(Error::new("malformed startxref").at_offset(at)),
        };
        let (xref, trailer) = xref::read(data, xref_at)?;
        if !trailer.contains_key(b"Root".as_slice()) {
            return Err(Error::new("trailer has no Root"));
        }
        Ok(Document {
            data: data.to_vec(),
            xref,
            trailer,
            object_streams: Mutex::new(BTreeMap::new()),
        })
    }

    /// The current object `num`, without following the reference it may contain.
    pub fn load(&self, num: u32) -> Result<Object> {
        self.load_nested(num, &mut Vec::new(), false, false)
    }

    fn load_nested(
        &self,
        num: u32,
        chain: &mut Vec<u32>,
        follow: bool,
        uncompressed: bool,
    ) -> Result<Object> {
        if chain.contains(&num) {
            return Err(Error::new("cycle in indirect references").at_object(num));
        }
        if chain.len() == 32 {
            return Err(Error::new("too many indirect references").at_object(num));
        }
        chain.push(num);
        let result = self.read_object(num, chain).and_then(|obj| match obj {
            Object::Ref(reference) if follow => self.resolve_ref(reference, chain, uncompressed),
            other => Ok(other),
        });
        chain.pop();
        result.map_err(|e| e.at_object(num))
    }

    fn read_object(&self, num: u32, chain: &mut Vec<u32>) -> Result<Object> {
        match self.xref.get(&num).copied() {
            Some(Entry::Direct { offset, generation }) => {
                let (_, value) = xref::read_indirect(
                    &self.data,
                    offset,
                    Some(Ref { num, generation }),
                    |dict| self.stream_length(dict, chain),
                )?;
                Ok(value)
            }
            Some(Entry::Compressed { stream, index }) => {
                self.object_stream(stream, chain)?.load(num, index)
            }
            _ => Err(Error::new(format!("object {num} not in the xref table"))),
        }
    }

    fn stream_length(&self, dict: &Dict, chain: &mut Vec<u32>) -> Result<usize> {
        let value = match dict.get(b"Length".as_slice()) {
            Some(Object::Int(n)) => *n,
            Some(Object::Ref(r)) => {
                let object_stream =
                    dict.get(b"Type".as_slice()).and_then(Object::as_name) == Some(b"ObjStm");
                self.resolve_ref(*r, chain, object_stream)?
                    .as_int()
                    .ok_or_else(|| Error::new("Length is not an integer"))?
            }
            _ => return Err(Error::new("stream without an integer Length")),
        };
        usize::try_from(value).map_err(|_| Error::new("stream Length is out of range"))
    }

    fn object_stream(&self, num: u32, chain: &mut Vec<u32>) -> Result<Arc<ObjectStream>> {
        let cache = || {
            self.object_streams
                .lock()
                .unwrap_or_else(|e| e.into_inner())
        };
        if let Some(stream) = cache().get(&num).cloned() {
            return Ok(stream);
        }
        if !matches!(
            self.xref.get(&num),
            Some(Entry::Direct { generation: 0, .. })
        ) {
            return Err(Error::new(
                "object stream does not have an uncompressed generation 0 entry",
            )
            .at_object(num));
        }
        if chain.contains(&num) {
            return Err(Error::new("cycle in indirect references").at_object(num));
        }
        if chain.len() == 32 {
            return Err(Error::new("too many indirect references").at_object(num));
        }
        chain.push(num);
        let parsed = (|| {
            let Object::Stream(stream) = self.read_object(num, chain)? else {
                return Err(Error::new(
                    "compressed object does not refer to an object stream",
                ));
            };
            if stream
                .dict
                .get(b"Type".as_slice())
                .and_then(Object::as_name)
                != Some(b"ObjStm")
            {
                return Err(Error::new("object stream without Type ObjStm"));
            }
            let data =
                filter::decode_with(&stream.dict, &stream.data, MAX_STREAM_BYTES, |object| {
                    self.resolve_nested(object, chain)
                })?;
            ObjectStream::parse(&stream.dict, data)
        })();
        chain.pop();
        let parsed = Arc::new(parsed.map_err(|e| e.at_object(num))?);
        // Do not hold the lock during reference resolution and decoding.
        Ok(Arc::clone(cache().entry(num).or_insert(parsed)))
    }

    fn resolve_ref(&self, r: Ref, chain: &mut Vec<u32>, uncompressed: bool) -> Result<Object> {
        match self.xref.get(&r.num).copied() {
            Some(entry) if entry.generation() == Some(r.generation) => {
                if uncompressed && matches!(entry, Entry::Compressed { .. }) {
                    return Err(
                        Error::new("object stream Length refers to a compressed object")
                            .at_object(r.num),
                    );
                }
                self.load_nested(r.num, chain, true, uncompressed)
            }
            _ => Ok(Object::Null),
        }
    }

    /// Whether the given reference identifies a live object in this document.
    pub(crate) fn has_reference(&self, reference: Ref) -> bool {
        self.xref
            .get(&reference.num)
            .and_then(|entry| entry.generation())
            == Some(reference.generation)
    }

    fn resolve_nested(&self, obj: &Object, chain: &mut Vec<u32>) -> Result<Object> {
        match obj {
            Object::Ref(r) => self.resolve_ref(*r, chain, false),
            value => Ok(value.clone()),
        }
    }

    /// The object, following active indirect references. An undefined
    /// reference is a PDF null object.
    pub fn resolve(&self, obj: &Object) -> Result<Object> {
        self.resolve_nested(obj, &mut Vec::new())
    }

    /// The entry `key` of a dictionary, resolved; `None` if it is absent or null.
    pub fn get(&self, dict: &Dict, key: &str) -> Result<Option<Object>> {
        match dict.get(key.as_bytes()) {
            None => Ok(None),
            Some(o) => self
                .resolve(o)
                .map(|o| if o == Object::Null { None } else { Some(o) }),
        }
    }

    /// The entry `key` of a dictionary as a dictionary, resolved.
    pub fn get_dict(&self, dict: &Dict, key: &str) -> Result<Option<Dict>> {
        match self.get(dict, key)? {
            None => Ok(None),
            Some(Object::Dict(d)) => Ok(Some(d)),
            Some(other) => Err(Error::new(format!(
                "{key} is not a dictionary: {}",
                other.describe()
            ))),
        }
    }

    /// The numbers of the objects in use, in order.
    pub fn object_numbers(&self) -> impl Iterator<Item = u32> + '_ {
        self.xref
            .iter()
            .filter_map(|(&num, entry)| entry.generation().map(|_| num))
    }

    pub fn trailer(&self) -> &Dict {
        &self.trailer
    }

    /// The decoded bytes of a PDF stream.
    pub fn stream_data(&self, stream: &Stream) -> Result<Vec<u8>> {
        filter::decode_with(&stream.dict, &stream.data, MAX_STREAM_BYTES, |o| {
            self.resolve(o)
        })
    }

    /// The pages in order (ISO 32000-1 7.7.3).
    pub fn pages(&self) -> Result<Vec<Page>> {
        self.pages_with(std::num::NonZeroUsize::MIN)
    }

    /// [`Document::pages`], with the contents of the pages decoded on at
    /// most `jobs` threads. The page tree is read first; the error of a page
    /// is the one of the first page that fails, as [`crate::parallel::run`]
    /// returns it, the same as on one thread (docs/adr/0015).
    pub fn pages_with(&self, jobs: std::num::NonZeroUsize) -> Result<Vec<Page>> {
        let catalog = self
            .get(&self.trailer, "Root")?
            .and_then(|o| o.as_dict().cloned())
            .ok_or_else(|| Error::new("Root is not a dictionary"))?;
        let root = catalog
            .get(b"Pages".as_slice())
            .ok_or_else(|| Error::new("the catalog has no Pages"))?;
        let mut leaves = Vec::new();
        self.walk(
            root,
            1,
            Inherited::default(),
            &mut BTreeSet::new(),
            &mut leaves,
        )?;
        let pages: Vec<std::sync::Mutex<Option<Page>>> =
            leaves.iter().map(|_| std::sync::Mutex::new(None)).collect();
        crate::parallel::run(leaves.len(), jobs, |index| {
            let (object, dict, inherited) = &leaves[index];
            let page = self
                .page(index, *object, dict, inherited.clone())
                .map_err(|e| e.at_page(index + 1))?;
            *pages[index].lock().unwrap_or_else(|p| p.into_inner()) = Some(page);
            Ok(())
        })
        .map_err(|(_, e)| e)?;
        Ok(pages
            .into_iter()
            .filter_map(|p| p.into_inner().unwrap_or_else(|p| p.into_inner()))
            .collect())
    }

    /// Collects the pages under `node`, a node at level `depth` of the tree.
    fn walk(
        &self,
        node: &Object,
        depth: usize,
        inherited: Inherited,
        visited: &mut BTreeSet<u32>,
        leaves: &mut Vec<(u32, Dict, Inherited)>,
    ) -> Result<()> {
        let Object::Ref(r) = node else {
            return Err(Error::new("a page tree node is not an indirect reference"));
        };
        if depth > MAX_PAGE_TREE_DEPTH {
            return Err(Error::new(format!(
                "page tree nested deeper than {MAX_PAGE_TREE_DEPTH}"
            ))
            .at_object(r.num));
        }
        if !visited.insert(r.num) {
            return Err(Error::new("cycle in the page tree").at_object(r.num));
        }
        let dict =
            self.resolve(node)?.as_dict().cloned().ok_or_else(|| {
                Error::new("a page tree node is not a dictionary").at_object(r.num)
            })?;
        let inherited = inherited.update(&dict);
        match dict.get(b"Type".as_slice()).and_then(Object::as_name) {
            Some(b"Pages") => {
                let kids = self
                    .get(&dict, "Kids")?
                    .and_then(|k| k.as_array().map(<[Object]>::to_vec))
                    .ok_or_else(|| Error::new("Pages without Kids").at_object(r.num))?;
                kids.iter().try_for_each(|kid| {
                    self.walk(kid, depth + 1, inherited.clone(), visited, leaves)
                })
            }
            Some(b"Page") => {
                leaves.push((r.num, dict, inherited));
                Ok(())
            }
            _ => Err(Error::new("a page tree node is neither Pages nor Page").at_object(r.num)),
        }
    }

    fn page(&self, index: usize, object: u32, dict: &Dict, inherited: Inherited) -> Result<Page> {
        let rotate = inherited
            .rotate
            .as_ref()
            .map(|o| self.resolve(o))
            .transpose()?;
        if let Some(rotate) = rotate.filter(|r| *r != Object::Int(0)) {
            return Err(unsupported("Rotate", &rotate));
        }
        if let Some(unit) = self.get(dict, "UserUnit")? {
            return Err(unsupported("UserUnit", &unit));
        }
        let media_box = inherited
            .media_box
            .as_ref()
            .ok_or_else(|| Error::new("page without a MediaBox"))
            .and_then(|o| self.rectangle(o))?;
        let resources = match inherited
            .resources
            .as_ref()
            .map(|o| self.resolve(o))
            .transpose()?
        {
            None => Dict::new(),
            Some(Object::Dict(d)) => d,
            Some(other) => {
                return Err(Error::new(format!(
                    "Resources is not a dictionary: {}",
                    other.describe()
                )));
            }
        };
        let contents = self.contents(dict)?;
        Ok(Page {
            index,
            object,
            media_box,
            resources,
            contents,
        })
    }

    /// A rectangle `[llx lly urx ury]`, normalized (7.9.5).
    pub fn rectangle(&self, obj: &Object) -> Result<[Fixed; 4]> {
        let values = self
            .resolve(obj)?
            .as_array()
            .map(|a| a.iter().map(|v| self.number(v)).collect::<Result<Vec<_>>>())
            .transpose()?
            .filter(|v| v.len() == 4)
            .ok_or_else(|| Error::new("a rectangle is not an array of four numbers"))?;
        Ok([
            values[0].min(values[2]),
            values[1].min(values[3]),
            values[0].max(values[2]),
            values[1].max(values[3]),
        ])
    }

    /// A number, resolved.
    pub fn number(&self, obj: &Object) -> Result<Fixed> {
        self.resolve(obj)?
            .as_number()
            .unwrap_or_else(|| Err(Error::new(format!("not a number: {}", obj.describe()))))
    }

    fn contents(&self, dict: &Dict) -> Result<Vec<u8>> {
        let streams = match dict.get(b"Contents".as_slice()) {
            None => vec![],
            Some(Object::Array(a)) => a.clone(),
            Some(other) => vec![other.clone()],
        };
        let decoded = streams
            .iter()
            .map(|s| match self.resolve(s)? {
                Object::Stream(st) => self.stream_data(&st).map_err(|e| match s {
                    Object::Ref(r) => e.at_object(r.num),
                    _ => e,
                }),
                other => Err(Error::new(format!(
                    "Contents is not a stream: {}",
                    other.describe()
                ))),
            })
            .collect::<Result<Vec<_>>>()?;
        Ok(decoded.join(&b' '))
    }
}

/// The inheritable attributes of the page tree (7.7.3.4).
#[derive(Clone, Default)]
struct Inherited {
    resources: Option<Object>,
    media_box: Option<Object>,
    rotate: Option<Object>,
}

impl Inherited {
    fn update(self, dict: &Dict) -> Inherited {
        let pick = |key: &str, old: Option<Object>| dict.get(key.as_bytes()).cloned().or(old);
        Inherited {
            resources: pick("Resources", self.resources),
            media_box: pick("MediaBox", self.media_box),
            rotate: pick("Rotate", self.rotate),
        }
    }
}

#[cfg(test)]
pub(crate) mod tests;

#[cfg(test)]
mod xref_tests;

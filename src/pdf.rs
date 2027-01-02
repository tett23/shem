//! The file structure and the objects of PDF (docs/adr/0002).
//!
//! An xref maps the latest revision's objects to file offsets or to members
//! of object streams (docs/adr/0036). A broken xref is rebuilt by scanning
//! the file (docs/adr/0062).

mod encrypt;
pub(crate) mod filter;
pub mod lexer;
/// The checks of the content that the tests mark (docs/adr/0053, 0072).
#[cfg(test)]
pub(crate) mod mark;
mod rebuild;
mod text_encoding;
pub(crate) use text_encoding::pdf_doc_char;
mod xref;

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex, OnceLock};

use crate::error::{Error, Result};
use crate::fixed::Fixed;
use crate::optional::OptionalContent;
use lexer::{Lexer, Token, parse_object};
use xref::{Entry, Failure, ObjectStream, Xref};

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
pub(crate) const MAX_STREAM_BYTES: usize = 1 << 26;

/// The page tree has at most this many levels, the root being the first
/// (docs/adr/0021).
const MAX_PAGE_TREE_DEPTH: usize = 64;

/// The PDF page box to use for rendering.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PageBox {
    #[default]
    Media,
    Crop,
    Bleed,
    Trim,
    Art,
}

/// A page, with the inherited attributes applied.
#[derive(Clone, Debug)]
pub struct Page {
    /// The index from 0.
    pub index: usize,
    pub object: u32,
    /// `[llx lly urx ury]`, normalized so that `llx <= urx` and `lly <= ury`.
    pub media_box: [Fixed; 4],
    /// The selected box, clipped to the media box, in page coordinates.
    pub rendering_box: [Fixed; 4],
    /// The clockwise rotation in degrees (0, 90, 180, or 270).
    pub rotate: u16,
    /// The size of a page coordinate unit in points.
    pub user_unit: Fixed,
    pub resources: Dict,
    /// The annotations to draw over the content, in `Annots` order
    /// (docs/adr/0042, docs/adr/0076).
    pub annotations: Vec<Annotation>,
    /// The decoded content, the streams of an array joined with a space.
    pub contents: Vec<u8>,
}

/// The attributes needed to size a page without reading its content.
pub(crate) struct PageGeometryAttributes {
    pub(crate) rendering_box: [Fixed; 4],
    pub(crate) rotate: u16,
    pub(crate) user_unit: Fixed,
}

/// An annotation that a page draws over its content.
#[derive(Clone, Debug, PartialEq)]
pub enum Annotation {
    /// A visible dynamic annotation, drawn as a placeholder in its `Rect`,
    /// in page coordinates (docs/adr/0042).
    Dynamic([Fixed; 4]),
    /// An annotation with an `AP`, drawn from its normal appearance in its
    /// `Rect` (docs/adr/0076). Its `OC` and its appearance are read when the
    /// page is drawn, so that their errors are errors of the page.
    Appearance { rect: [Fixed; 4], dict: Dict },
}

impl Page {
    /// The rectangles of the visible dynamic annotations, in `Annots` order
    /// (docs/adr/0042).
    pub fn dynamic_annotations(&self) -> Vec<[Fixed; 4]> {
        self.annotations
            .iter()
            .filter_map(|a| match a {
                Annotation::Dynamic(rect) => Some(*rect),
                Annotation::Appearance { .. } => None,
            })
            .collect()
    }
}

/// The subtypes of annotations of ISO 32000-2 (table 171); an annotation of
/// any other subtype is not drawn if its `Invisible` flag is set.
const KNOWN_SUBTYPES: [&[u8]; 28] = [
    b"Text",
    b"Link",
    b"FreeText",
    b"Line",
    b"Square",
    b"Circle",
    b"Polygon",
    b"PolyLine",
    b"Highlight",
    b"Underline",
    b"Squiggly",
    b"StrikeOut",
    b"Caret",
    b"Stamp",
    b"Ink",
    b"Popup",
    b"FileAttachment",
    b"Sound",
    b"Movie",
    b"Screen",
    b"Widget",
    b"PrinterMark",
    b"TrapNet",
    b"Watermark",
    b"3D",
    b"Redact",
    b"Projection",
    b"RichMedia",
];

pub struct Document {
    data: Vec<u8>,
    sha256: OnceLock<[u8; 32]>,
    xref: Xref,
    trailer: Dict,
    version: (u16, u16),
    object_streams: Mutex<BTreeMap<u32, Arc<ObjectStream>>>,
    /// The decryption of an encrypted PDF (docs/adr/0063).
    security: Option<encrypt::Security>,
    /// The warnings of reading the document (docs/adr/0062).
    warnings: Vec<String>,
    /// The ICC profiles by the numbers of their streams, read once each;
    /// none for a profile that cannot be read (docs/adr/0066).
    icc_profiles: Mutex<BTreeMap<u32, Option<Arc<crate::color::Icc>>>>,
    /// The states of the optional content groups, read at their first use
    /// (docs/adr/0074).
    optional: OnceLock<Result<OptionalContent>>,
}

fn parse_version(version: &[u8]) -> Option<(u16, u16)> {
    let (major, minor) = std::str::from_utf8(version).ok()?.split_once('.')?;
    if !major
        .bytes()
        .chain(minor.bytes())
        .all(|b| b.is_ascii_digit())
    {
        return None;
    }
    Some((major.parse().ok()?, minor.parse().ok()?))
}

/// The offset in the value of the last `startxref` in the last 1024 bytes.
fn startxref(data: &[u8]) -> Option<usize> {
    let tail_start = data.len().saturating_sub(1024);
    let at = data[tail_start..]
        .windows(9)
        .rposition(|w| w == b"startxref")
        .map(|p| tail_start + p)?;
    match Lexer::new(data, at + 9).next_token() {
        Ok(Some((_, Token::Int(i)))) => usize::try_from(i).ok(),
        _ => None,
    }
}

/// The cross-reference sections and the trailer. A missing or unreadable
/// `startxref`, a trailer without `Root` and an entry of type 1 that does
/// not point at its object are [`Failure::Broken`] (docs/adr/0062).
fn cross_references(data: &[u8]) -> std::result::Result<(Xref, Dict), Failure> {
    let (xref, trailer) = xref::read(data, startxref(data).ok_or(Failure::Broken)?)?;
    if !trailer.contains_key(b"Root".as_slice()) || !xref::entries_point_at_objects(data, &xref) {
        return Err(Failure::Broken);
    }
    Ok((xref, trailer))
}

impl Document {
    /// Reads a PDF; an encrypted one opens with the empty user password
    /// (docs/adr/0063).
    pub fn parse(data: &[u8]) -> Result<Document> {
        Document::parse_with_password(data, "")
    }

    /// Reads a PDF, opening an encrypted one with `password` as the user
    /// password and then as the owner password. The empty password is no
    /// password: only the empty user password is tried. A PDF that is not
    /// encrypted ignores the password (docs/adr/0063).
    pub fn parse_with_password(data: &[u8], password: &str) -> Result<Document> {
        let header = data
            .strip_prefix(b"%PDF-")
            .ok_or_else(|| Error::new("not a PDF: no %PDF- header"))?;
        let version = header
            .split(|&byte| lexer::is_whitespace(byte))
            .next()
            .and_then(parse_version)
            .ok_or_else(|| Error::new("malformed PDF header version"))?;
        let unread = Document {
            data: data.to_vec(),
            sha256: OnceLock::new(),
            xref: Xref::new(),
            trailer: Dict::new(),
            version,
            object_streams: Mutex::new(BTreeMap::new()),
            security: None,
            warnings: Vec::new(),
            icc_profiles: Mutex::new(BTreeMap::new()),
            optional: OnceLock::new(),
        };
        // A rebuilt table opens the encryption while it is rebuilt
        // (docs/adr/0079).
        let mut document = match cross_references(data) {
            Ok((xref, trailer)) => {
                let read = Document {
                    xref,
                    trailer,
                    ..unread
                };
                Document {
                    security: read.security(password)?,
                    ..read
                }
            }
            Err(Failure::Broken) => rebuild::rebuild(unread, password)?,
            Err(Failure::Fatal(error)) => return Err(error),
        };
        // Object streams read while opening the encryption are not decrypted.
        document
            .object_streams
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clear();
        if let Some(value) = document.get(&document.catalog()?, "Version")? {
            let catalog_version = value
                .as_name()
                .and_then(parse_version)
                .ok_or_else(|| Error::new("malformed PDF catalog version"))?;
            document.version = version.max(catalog_version);
        }
        Ok(document)
    }

    /// The standard security handler of the trailer's `Encrypt`, opened
    /// with the password, if the PDF is encrypted (docs/adr/0063).
    fn security(&self, password: &str) -> Result<Option<encrypt::Security>> {
        let Some(value) = self.trailer.get(b"Encrypt".as_slice()) else {
            return Ok(None);
        };
        let dictionary = match value {
            Object::Ref(r) => Some(r.num),
            _ => None,
        };
        let Object::Dict(encrypt) = self.resolve(value)? else {
            return Err(Error::new("Encrypt is not a dictionary"));
        };
        let id = match self.get(&self.trailer, "ID")? {
            Some(Object::Array(ids)) => match ids.first().map(|o| self.resolve(o)).transpose()? {
                Some(Object::String(s)) => s,
                _ => Vec::new(),
            },
            _ => Vec::new(),
        };
        let password = (!password.is_empty()).then_some(password);
        encrypt::Security::open(&encrypt, &id, dictionary, password, &|o| self.resolve(o)).map(Some)
    }

    /// The SHA-256 of the original PDF bytes. Computed on first request.
    pub(crate) fn sha256(&self) -> Result<&[u8; 32]> {
        if let Some(digest) = self.sha256.get() {
            return Ok(digest);
        }
        let digest = crate::crypto::sha256_or_stop(&self.data)?;
        Ok(self.sha256.get_or_init(|| digest))
    }

    /// The normal appearance of an annotation (`N` of its `AP`), with the
    /// number of its object: the stream of `N`, or the one that `AS` names
    /// in the state dictionary of `N`; none if there is no such stream
    /// (docs/adr/0076).
    pub(crate) fn normal_appearance(
        &self,
        annotation: &Dict,
    ) -> Result<Option<(Stream, Option<u32>)>> {
        let Some(Object::Dict(ap)) = self.get(annotation, "AP")? else {
            return Ok(None);
        };
        let Some(normal) = ap.get(b"N".as_slice()) else {
            return Ok(None);
        };
        let entry = match self.resolve(normal)? {
            Object::Stream(_) => normal.clone(),
            Object::Dict(states) => {
                let state = self.get(annotation, "AS")?;
                match state
                    .as_ref()
                    .and_then(Object::as_name)
                    .and_then(|name| states.get(name))
                {
                    Some(entry) => entry.clone(),
                    None => return Ok(None),
                }
            }
            _ => return Ok(None),
        };
        let number = match &entry {
            Object::Ref(r) => Some(r.num),
            _ => None,
        };
        Ok(match self.resolve(&entry)? {
            Object::Stream(stream) => Some((stream, number)),
            _ => None,
        })
    }

    /// The effective PDF version (major, minor) from the header and catalog.
    pub fn version(&self) -> (u16, u16) {
        self.version
    }

    /// The warnings of reading the document (docs/adr/0062).
    pub fn warnings(&self) -> &[String] {
        &self.warnings
    }

    /// The ICC profile of the stream of object `num`, read by `load` at
    /// its first use; the profile of a direct stream is read each time
    /// (docs/adr/0066).
    pub(crate) fn icc_profile(
        &self,
        num: Option<u32>,
        load: impl FnOnce() -> Option<crate::color::Icc>,
    ) -> Option<Arc<crate::color::Icc>> {
        let Some(num) = num else {
            return load().map(Arc::new);
        };
        self.icc_profiles
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .entry(num)
            .or_insert_with(|| crate::stop::finish(load).map(Arc::new))
            .clone()
    }

    /// The warnings of the ICC profiles read so far that cannot be read,
    /// by the numbers of their objects (docs/adr/0066). Only the CLI
    /// writes them.
    pub(crate) fn icc_warnings(&self) -> Vec<String> {
        self.icc_profiles
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .filter(|(_, profile)| profile.is_none())
            .map(|(num, _)| format!("unreadable ICC profile in object {num}"))
            .collect()
    }

    /// The current object `num`, without following the reference it may contain.
    pub fn load(&self, num: u32) -> Result<Object> {
        self.load_nested(num, &mut Vec::new(), None, false)
            .map(|(object, _)| object)
    }

    fn load_nested(
        &self,
        num: u32,
        chain: &mut Vec<u32>,
        reference: Option<Ref>,
        uncompressed: bool,
    ) -> Result<(Object, Option<Ref>)> {
        if chain.contains(&num) {
            return Err(Error::new("cycle in indirect references").at_object(num));
        }
        if chain.len() == 32 {
            return Err(Error::new("too many indirect references").at_object(num));
        }
        chain.push(num);
        let result = self.read_object(num, chain).and_then(|obj| match obj {
            Object::Ref(next) if reference.is_some() => {
                self.resolve_referenced(next, chain, uncompressed)
            }
            other => Ok((other, reference)),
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
                match &self.security {
                    Some(security) => security.decrypt(value, Ref { num, generation }),
                    None => Ok(value),
                }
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
        self.resolve_referenced(r, chain, uncompressed)
            .map(|(object, _)| object)
    }

    fn resolve_referenced(
        &self,
        r: Ref,
        chain: &mut Vec<u32>,
        uncompressed: bool,
    ) -> Result<(Object, Option<Ref>)> {
        match self.xref.get(&r.num).copied() {
            Some(entry) if entry.generation() == Some(r.generation) => {
                if uncompressed && matches!(entry, Entry::Compressed { .. }) {
                    return Err(
                        Error::new("object stream Length refers to a compressed object")
                            .at_object(r.num),
                    );
                }
                self.load_nested(r.num, chain, Some(r), uncompressed)
            }
            _ => Ok((Object::Null, None)),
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

    /// As in `resolve`, with the final live reference when following aliases.
    pub(crate) fn resolve_with_ref(&self, obj: &Object) -> Result<(Object, Option<Ref>)> {
        match obj {
            Object::Ref(r) => self.resolve_referenced(*r, &mut Vec::new(), false),
            value => Ok((value.clone(), None)),
        }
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

    /// The states of the optional content groups under the default
    /// configuration of the catalog's `OCProperties` (docs/adr/0074).
    pub fn optional_content(&self) -> Result<&OptionalContent> {
        self.optional
            .get_or_init(|| {
                crate::stop::finish(|| {
                    self.catalog()
                        .and_then(|catalog| OptionalContent::read(self, &catalog))
                })
            })
            .as_ref()
            .map_err(Clone::clone)
    }

    pub(crate) fn catalog(&self) -> Result<Dict> {
        self.get_dict(&self.trailer, "Root")?
            .ok_or_else(|| Error::new("Root is not a dictionary"))
    }

    pub(crate) fn page_dictionary(&self, page: &Page) -> Result<Dict> {
        match self.read_object(page.object, &mut Vec::new())? {
            Object::Dict(dict) => Ok(dict),
            _ => Err(Error::new("the page object is not a dictionary")),
        }
    }

    /// The decoded bytes of a PDF stream.
    pub fn stream_data(&self, stream: &Stream) -> Result<Vec<u8>> {
        self.stream_data_with_limit(stream, MAX_STREAM_BYTES)
    }

    /// Decodes a stream with a bound on the last filter's output.
    pub(crate) fn stream_data_with_limit(&self, stream: &Stream, limit: usize) -> Result<Vec<u8>> {
        filter::decode_with(&stream.dict, &stream.data, limit, |o| self.resolve(o))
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
        self.pages_with_box(jobs, PageBox::Media)
    }

    /// [`Document::pages_with`], using the selected box for rendering.
    pub fn pages_with_box(
        &self,
        jobs: std::num::NonZeroUsize,
        page_box: PageBox,
    ) -> Result<Vec<Page>> {
        self.pages_with_box_mapped(jobs, page_box, |page, _| page)
    }

    /// The geometry of every page, without resolving resources or decoding contents.
    pub(crate) fn page_geometries_with_box(
        &self,
        page_box: PageBox,
    ) -> Result<Vec<PageGeometryAttributes>> {
        let leaves = self.page_leaves()?;
        leaves
            .iter()
            .enumerate()
            .map(|(index, (_, dict, inherited))| {
                self.page_geometry(dict, inherited, page_box)
                    .map(|(geometry, _, _)| geometry)
                    .map_err(|error| error.at_page(index + 1))
            })
            .collect()
    }

    /// The CropBox of every page, which a page can inherit.
    pub(crate) fn crop_boxes(&self) -> Result<Vec<Result<Option<[Fixed; 4]>>>> {
        let leaves = self.page_leaves()?;
        Ok(leaves
            .iter()
            .map(|(_, _, inherited)| {
                self.inherited_value(&inherited.crop_box)?
                    .map(|value| self.rectangle(&value))
                    .transpose()
            })
            .collect())
    }

    pub(crate) fn pages_with_box_sources(
        &self,
        jobs: std::num::NonZeroUsize,
        page_box: PageBox,
    ) -> Result<Vec<(Page, PageBox)>> {
        self.pages_with_box_mapped(jobs, page_box, |page, source| (page, source))
    }

    fn pages_with_box_mapped<T: Send>(
        &self,
        jobs: std::num::NonZeroUsize,
        page_box: PageBox,
        value: impl Fn(Page, PageBox) -> T + Sync,
    ) -> Result<Vec<T>> {
        let leaves = self.page_leaves()?;
        let pages: Vec<_> = leaves.iter().map(|_| std::sync::Mutex::new(None)).collect();
        crate::parallel::run(leaves.len(), jobs, |index| {
            let (object, dict, inherited) = &leaves[index];
            let (page, source) = self
                .page(index, *object, dict, inherited, page_box)
                .map_err(|e| e.at_page(index + 1))?;
            *pages[index].lock().unwrap_or_else(|p| p.into_inner()) = Some(value(page, source));
            Ok(())
        })
        .map_err(|(_, e)| e)?;
        Ok(pages
            .into_iter()
            .filter_map(|p| p.into_inner().unwrap_or_else(|p| p.into_inner()))
            .collect())
    }

    fn page_leaves(&self) -> Result<Vec<(u32, Dict, Inherited)>> {
        let catalog = self.catalog()?;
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
        Ok(leaves)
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

    fn page(
        &self,
        index: usize,
        object: u32,
        dict: &Dict,
        inherited: &Inherited,
        page_box: PageBox,
    ) -> Result<(Page, PageBox)> {
        let (geometry, media_box, box_source) = self.page_geometry(dict, inherited, page_box)?;
        let PageGeometryAttributes {
            rendering_box,
            rotate,
            user_unit,
        } = geometry;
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
        Ok((
            Page {
                index,
                object,
                media_box,
                rendering_box,
                rotate,
                user_unit,
                resources,
                annotations: self.annotations(dict),
                contents,
            },
            box_source,
        ))
    }

    fn page_geometry(
        &self,
        dict: &Dict,
        inherited: &Inherited,
        page_box: PageBox,
    ) -> Result<(PageGeometryAttributes, [Fixed; 4], PageBox)> {
        let rotate = match self.inherited_value(&inherited.rotate)? {
            None => 0,
            Some(Object::Int(angle)) if angle % 90 == 0 => angle.rem_euclid(360) as u16,
            Some(_) => return Err(Error::new("Rotate is not an integer multiple of 90")),
        };
        let user_unit = match self.get(dict, "UserUnit")? {
            None => Fixed::ONE,
            Some(unit) => unit
                .as_number()
                .ok_or_else(|| Error::new("UserUnit is not a number"))??,
        };
        if user_unit <= Fixed::ZERO {
            return Err(Error::new("UserUnit is not positive"));
        }
        let media_box = self
            .inherited_value(&inherited.media_box)?
            .ok_or_else(|| Error::new("page without a MediaBox"))
            .and_then(|o| self.rectangle(&o))?;
        let (rendering_box, box_source) =
            self.rendering_box(dict, inherited, page_box, media_box)?;
        Ok((
            PageGeometryAttributes {
                rendering_box,
                rotate,
                user_unit,
            },
            media_box,
            box_source,
        ))
    }

    /// The annotations of a page to draw, in `Annots` order. An `Annots`
    /// that is not an array, and an entry that is not a dictionary or whose
    /// `Rect` cannot be read, are skipped (docs/adr/0042, docs/adr/0076).
    fn annotations(&self, page: &Dict) -> Vec<Annotation> {
        let Ok(Some(Object::Array(entries))) = self.get(page, "Annots") else {
            return Vec::new();
        };
        entries
            .iter()
            .filter_map(|entry| self.annotation(entry))
            .collect()
    }

    fn annotation(&self, entry: &Object) -> Option<Annotation> {
        let Object::Dict(annotation) = self.resolve(entry).ok()? else {
            return None;
        };
        let subtype = self.get(&annotation, "Subtype").ok().flatten();
        let subtype = subtype.as_ref().and_then(Object::as_name);
        let flags = match self.get(&annotation, "F") {
            Ok(Some(Object::Int(flags))) => flags,
            _ => 0,
        };
        // Hidden and NoView suppress an annotation in a screen rendering.
        const INVISIBLE: i64 = 1;
        const HIDDEN_OR_NO_VIEW: i64 = 2 | 32;
        if flags & HIDDEN_OR_NO_VIEW != 0 {
            return None;
        }
        let rect = self.rectangle(annotation.get(b"Rect".as_slice())?).ok()?;
        match subtype {
            Some(b"RichMedia" | b"3D" | b"Screen" | b"Movie" | b"Sound") => {
                (rect[0] < rect[2] && rect[1] < rect[3]).then_some(Annotation::Dynamic(rect))
            }
            Some(b"Popup") => None,
            subtype
                if flags & INVISIBLE != 0
                    && !subtype.is_some_and(|s| KNOWN_SUBTYPES.contains(&s)) =>
            {
                None
            }
            _ => annotation
                .contains_key(b"AP".as_slice())
                .then_some(Annotation::Appearance {
                    rect,
                    dict: annotation,
                }),
        }
    }

    fn inherited_value(&self, values: &[Object]) -> Result<Option<Object>> {
        for value in values.iter().rev() {
            let value = self.resolve(value)?;
            if value != Object::Null {
                return Ok(Some(value));
            }
        }
        Ok(None)
    }

    fn rendering_box(
        &self,
        dict: &Dict,
        inherited: &Inherited,
        selected: PageBox,
        media: [Fixed; 4],
    ) -> Result<([Fixed; 4], PageBox)> {
        let local = match selected {
            PageBox::Bleed => self.get(dict, "BleedBox")?,
            PageBox::Trim => self.get(dict, "TrimBox")?,
            PageBox::Art => self.get(dict, "ArtBox")?,
            PageBox::Media | PageBox::Crop => None,
        };
        let (bounds, source) = match local {
            Some(value) => (self.rectangle(&value)?, selected),
            None if selected != PageBox::Media => {
                match self.inherited_value(&inherited.crop_box)? {
                    Some(value) => (self.rectangle(&value)?, PageBox::Crop),
                    None => (media, PageBox::Media),
                }
            }
            None => (media, PageBox::Media),
        };
        let intersection = [
            bounds[0].max(media[0]),
            bounds[1].max(media[1]),
            bounds[2].min(media[2]),
            bounds[3].min(media[3]),
        ];
        if intersection[0] >= intersection[2] || intersection[1] >= intersection[3] {
            return Err(Error::new(
                "page box has an empty intersection with MediaBox",
            ));
        }
        Ok((intersection, source))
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
        let Some(contents) = dict.get(b"Contents".as_slice()) else {
            return Ok(Vec::new());
        };
        let decode = |object: Object, source: &Object| match object {
            Object::Stream(stream) => self.stream_data(&stream).map_err(|error| match source {
                Object::Ref(reference) => error.at_object(reference.num),
                _ => error,
            }),
            other => Err(Error::new(format!(
                "Contents is not a stream: {}",
                other.describe()
            ))),
        };
        match self.resolve(contents)? {
            Object::Array(streams) => {
                let decoded = streams
                    .iter()
                    .map(|stream| decode(self.resolve(stream)?, stream))
                    .collect::<Result<Vec<_>>>()?;
                Ok(decoded.join(&b' '))
            }
            stream => decode(stream, contents),
        }
    }
}

/// The inheritable attributes of the page tree (7.7.3.4).
#[derive(Clone, Default)]
struct Inherited {
    resources: Option<Object>,
    media_box: Vec<Object>,
    crop_box: Vec<Object>,
    rotate: Vec<Object>,
}

impl Inherited {
    fn update(mut self, dict: &Dict) -> Inherited {
        if let Some(resources) = dict.get(b"Resources".as_slice()) {
            self.resources = Some(resources.clone());
        }
        for (key, values) in [
            (b"MediaBox".as_slice(), &mut self.media_box),
            (b"CropBox".as_slice(), &mut self.crop_box),
            (b"Rotate".as_slice(), &mut self.rotate),
        ] {
            values.extend(dict.get(key).cloned());
        }
        self
    }
}

#[cfg(test)]
pub(crate) mod tests;

#[cfg(test)]
mod xref_tests;

#[cfg(test)]
mod rebuild_tests;

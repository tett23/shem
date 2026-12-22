//! Type 0, simple TrueType and Type 1 fonts, and their glyph outlines;
//! Type3 fonts and their glyph procedures (docs/adr/0075); the bundled
//! substitutes of the fonts that are not embedded (docs/adr/0067).

mod by_unicode;
pub mod cff;
mod cmap;
mod encoding;
pub(crate) mod extract;
mod glyph_name;
pub(crate) mod shape;
pub(crate) mod substitute;
mod system;
mod to_unicode;
pub mod truetype;
mod type1;
pub mod type3;

use std::cell::OnceCell;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock, Weak};

use crate::error::{Error, Result};
use crate::fixed::{Fixed, Matrix};
use crate::pdf::{Dict, Document, Object, Ref, Stream};
use by_unicode::{ByUnicode, Mode as UnicodeMode};
pub(crate) use by_unicode::{Piece, Plan};
use cff::{Cff, Type1cEncoding};
use cmap::{CMap, Code};
use encoding::{EncodingDictionary, named_gids};
pub(crate) use substitute::{is_blank_text, missing_glyph_warning};
use system::SystemFont;
pub(crate) use system::{DEPENDS as SYSTEM_FONT_DEPENDENCE, is_system_warning};
pub use system::{default_dirs as default_system_font_dirs, system_font_dirs};
use to_unicode::ToUnicode;
use truetype::{
    FontBytes, SimpleEncoding, TrueType, collection_directory, has_cff_outlines, is_collection,
    mac_gids, opentype_cff, opentype_truetype, post_gids, sfnt_cff, sfnt_simple_gids,
};
use type1::Type1;
use type3::Type3;

/// A segment of a glyph's outline, in glyph units.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Segment {
    Move(Fixed, Fixed),
    Line(Fixed, Fixed),
    Curve([Fixed; 6]),
    Close,
}

/// The font program of a font. The fonts of one embedded stream share the
/// program that was read from it (docs/adr/0057).
enum Program {
    Cff(Arc<Cff>),
    Type1(Arc<Type1>),
    TrueType {
        font: Arc<TrueType>,
        /// Pairs of big-endian GIDs indexed by CID. None is the identity map.
        cid_to_gid: Option<Vec<u8>>,
    },
    /// The procedures of a Type3 font, which has no outlines
    /// (docs/adr/0075).
    Type3(Box<Type3>),
    /// The CFF outlines of a `FontFile2` with CFF outlines, looked up by
    /// glyph ID as those of TrueType (docs/adr/0067).
    SfntCff {
        font: Arc<Cff>,
        /// As in [`Program::TrueType`].
        cid_to_gid: Option<Vec<u8>>,
    },
    /// A CJK substitute (docs/adr/0067): its outlines, looked up by glyph
    /// ID, and the glyph ID of each CID, 0 for a CID without a glyph.
    Substitute {
        font: Arc<Cff>,
        gids: Arc<[u16]>,
    },
    /// A CIDFont of no Adobe character collection that is not embedded
    /// and has a ToUnicode: every code is drawn by Unicode
    /// (docs/adr/0077).
    Unicode,
}

impl Program {
    fn glyph_count(&self) -> usize {
        match self {
            Self::Cff(font) | Self::SfntCff { font, .. } | Self::Substitute { font, .. } => {
                font.glyph_count()
            }
            Self::Type1(font) => font.glyph_count(),
            Self::TrueType { font, .. } => font.glyph_count(),
            Self::Type3(_) | Self::Unicode => 0,
        }
    }
}

/// The outlines of a font program by glyph ID, interpreted at their first
/// use.
type Outlines = Arc<[OnceLock<Result<OutlineAndExtent>>]>;

fn new_outlines(glyphs: usize) -> Outlines {
    (0..glyphs).map(|_| OnceLock::new()).collect()
}

/// Two bytes per CID, for the full range of 16-bit CIDs (docs/adr/0043).
const MAX_CID_MAP_BYTES: usize = 2 * (u16::MAX as usize + 1);

/// A range of CIDs of W or W2: the first CID, the last, and their values.
type MetricRange = (u32, u32, Vec<Fixed>);

/// Metrics of CIDs: ranges of CIDs and their values (W or W2, ISO 32000-1 9.7.4.3).
struct Metrics {
    ranges: Vec<MetricRange>,
    /// The CIDs that the ranges hold, as intervals in increasing order
    /// that do not overlap: the first CID, the last, and the index of the
    /// first range that holds them. A CID is searched by bisection
    /// whatever the order of the ranges (docs/adr/0057).
    intervals: Vec<(u32, u32, usize)>,
}

/// The intervals of [`Metrics`] for the ranges of an array: where ranges
/// overlap, the one written first wins, and a range whose first CID is
/// past its last holds no CID.
fn first_ranges(ranges: &[MetricRange]) -> Vec<(u32, u32, usize)> {
    // The CIDs that the ranges so far hold, as intervals that do not
    // overlap: the first CID of each and its last. A range takes out the
    // intervals it overlaps and puts one in, so the work of all the ranges
    // is their number times its logarithm.
    let mut held: BTreeMap<u32, u32> = BTreeMap::new();
    let mut intervals = Vec::new();
    ranges
        .iter()
        .enumerate()
        .filter(|(_, (first, last, _))| first <= last)
        .for_each(|(index, &(first, last, _))| {
            // From the highest: the intervals do not overlap, so their
            // ends decrease with their starts.
            let overlapped: Vec<(u32, u32)> = held
                .range(..=last)
                .rev()
                .take_while(|&(_, &end)| end >= first)
                .map(|(&start, &end)| (start, end))
                .collect();
            // The CIDs of the range between the intervals are new. `next`
            // is the first CID not seen yet, or None past the last CID,
            // which only the last interval reaches.
            let next = overlapped
                .iter()
                .rev()
                .try_fold(first, |next, &(start, end)| {
                    if next < start {
                        intervals.push((next, start - 1, index));
                    }
                    end.checked_add(1)
                });
            if let Some(next) = next.filter(|&next| next <= last) {
                intervals.push((next, last, index));
            }
            overlapped.iter().for_each(|(start, _)| {
                held.remove(start);
            });
            let start = overlapped
                .last()
                .map_or(first, |&(start, _)| start.min(first));
            let end = overlapped.first().map_or(last, |&(_, end)| end.max(last));
            held.insert(start, end);
        });
    intervals.sort_unstable_by_key(|&(first, _, _)| first);
    intervals
}

impl Metrics {
    fn new(ranges: Vec<MetricRange>) -> Metrics {
        let intervals = first_ranges(&ranges);
        Metrics { ranges, intervals }
    }

    /// Reads W (`per` = 1) or W2 (`per` = 3).
    fn load(doc: &Document, obj: Option<Object>, per: usize) -> Result<Metrics> {
        let Some(obj) = obj else {
            return Ok(Metrics::new(Vec::new()));
        };
        let items = match doc.resolve(&obj)? {
            Object::Array(a) => a,
            other => {
                return Err(Error::new(format!(
                    "W or W2 is not an array: {}",
                    other.describe()
                )));
            }
        };
        let cid = |o: &Object| -> Result<u32> {
            o.as_int()
                .and_then(|v| u32::try_from(v).ok())
                .ok_or_else(|| Error::new("malformed W or W2: a CID is not a non-negative integer"))
        };
        let mut ranges = Vec::new();
        let mut i = 0;
        while i < items.len() {
            let first = cid(&items[i])?;
            match doc.resolve(
                items
                    .get(i + 1)
                    .ok_or_else(|| Error::new("malformed W or W2"))?,
            )? {
                Object::Array(values) => {
                    if values.len() % per != 0 {
                        return Err(Error::new(
                            "malformed W or W2: the values are not in groups",
                        ));
                    }
                    values.chunks(per).enumerate().try_for_each(|(k, group)| {
                        let c = first + k as u32;
                        let v = group
                            .iter()
                            .map(|o| doc.number(o))
                            .collect::<Result<Vec<_>>>()?;
                        ranges.push((c, c, v));
                        Ok::<_, Error>(())
                    })?;
                    i += 2;
                }
                last => {
                    let last = cid(&last)?;
                    let v = items
                        .get(i + 2..i + 2 + per)
                        .ok_or_else(|| Error::new("malformed W or W2"))?
                        .iter()
                        .map(|o| doc.number(o))
                        .collect::<Result<Vec<_>>>()?;
                    ranges.push((first, last, v));
                    i += 2 + per;
                }
            }
        }
        Ok(Metrics::new(ranges))
    }

    /// The values of the first range that holds `cid`.
    fn get(&self, cid: u32) -> Option<&[Fixed]> {
        let at = self.intervals.partition_point(|&(_, last, _)| {
            count_metric_probe();
            last < cid
        });
        self.intervals
            .get(at)
            .filter(|&&(first, _, _)| first <= cid)
            .map(|&(_, _, index)| self.ranges[index].2.as_slice())
    }
}

#[cfg(test)]
thread_local! {
    /// How many ranges of W and W2 this thread compared with a CID
    /// (docs/adr/0057).
    pub(crate) static METRIC_PROBES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    /// How many embedded font programs this thread decoded (docs/adr/0057).
    pub(crate) static PROGRAM_DECODES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Counts, for the tests, a range compared with a CID.
fn count_metric_probe() {
    #[cfg(test)]
    METRIC_PROBES.with(|count| count.set(count.get() + 1));
}

/// Counts, for the tests, the decoding of an embedded font program.
fn count_program_decode() {
    #[cfg(test)]
    PROGRAM_DECODES.with(|count| count.set(count.get() + 1));
}

/// An outline in the cache, and its [`extent`].
type OutlineAndExtent = (Arc<[Segment]>, (u64, u64));

enum Encoding {
    Identity,
    CMap(CMap),
    Simple(Box<SimpleFont>),
}

enum PdfSimpleEncoding {
    Named(SimpleEncoding),
    Dictionary(EncodingDictionary),
}

impl PdfSimpleEncoding {
    fn load(doc: &Document, font: &Dict) -> Result<Option<Self>> {
        let Some(value) = doc.get(font, "Encoding")? else {
            return Ok(None);
        };
        match &value {
            Object::Name(name) => SimpleEncoding::from_name(name)
                .map(Self::Named)
                .ok_or_else(|| unsupported("Encoding", &value)),
            Object::Dict(dict) => Ok(Self::Dictionary(EncodingDictionary::load(doc, dict)?)),
            _ => Err(unsupported("Encoding", &value)),
        }
        .map(Some)
    }

    /// The glyph name of each code.
    fn glyph_names(&self) -> [&[u8]; 256] {
        match self {
            Self::Named(encoding) => encoding.glyph_names(),
            Self::Dictionary(dictionary) => dictionary.glyph_names(),
        }
    }

    fn named_glyphs(
        encoding: Option<Self>,
        builtin: &[u16; 256],
        gid_by_name: impl Fn(&[u8]) -> u16,
    ) -> [u16; 256] {
        match encoding {
            Some(Self::Named(base)) => named_gids(base, gid_by_name),
            Some(Self::Dictionary(dictionary)) => dictionary.named_gids(builtin, gid_by_name),
            None => *builtin,
        }
    }
}

enum SimpleFontKind {
    TrueType,
    Type1,
}

enum FontFile3Kind {
    Cff,
    OpenType,
}

struct SimpleFont {
    gids: [u16; 256],
    first_char: u8,
    widths: Vec<Fixed>,
}

/// An embedded Type 0, simple TrueType or Type 1 font.
pub struct Font {
    program: Program,
    /// The outline of each glyph ID, interpreted at its first use (docs/adr/0011).
    /// With the largest absolute values of its coordinates (docs/adr/0015).
    /// The fonts of a document that use one substitute share them
    /// (docs/adr/0067).
    outlines: Outlines,
    /// The warning that the font is drawn with a substitute, which draws
    /// nothing for glyph 0 (docs/adr/0067).
    substitution: Option<String>,
    /// The `BaseFont`, as messages write it.
    base_font: String,
    /// Whether the PDF has the program of the font.
    embedded: bool,
    /// How many outlines were interpreted, for the tests of the cache.
    interpretations: AtomicUsize,
    vertical: bool,
    encoding: Encoding,
    glyph_matrix: Result<Matrix>,
    widths: Metrics,
    default_width: Fixed,
    vertical_metrics: Metrics,
    /// DW2: the vertical component of the position vector and of the displacement.
    default_vertical: (Fixed, Fixed),
    /// How the codes without a glyph are drawn by Unicode (docs/adr/0077).
    by_unicode: Option<Box<ByUnicode>>,
}

fn unsupported(key: &str, value: &Object) -> Error {
    Error::new(format!("unsupported {key} {}", value.describe()))
}

fn opentype_error(error: Error) -> Error {
    Error::new(format!("FontFile3 Subtype OpenType: {error}"))
}

/// What was read from one embedded font stream, for the fonts that refer
/// to it (docs/adr/0057): the tables of each kind of program that a font
/// read from it, and the check of an OpenType font read as TrueType, for
/// a simple font and for a CIDFont. Each is read at its first use; an
/// error is kept too.
///
/// The decoded bytes are kept only while something else holds them, as
/// the TrueType table does: the CFF and Type 1 tables copy what they
/// need, and their bytes are dropped once read (docs/adr/0060).
#[derive(Default)]
struct SharedProgram {
    data: Mutex<Weak<Vec<u8>>>,
    /// The table directory of the font that a name chooses of a
    /// collection; 0 for a font that is not a collection (docs/adr/0067).
    directories: Mutex<BTreeMap<Vec<u8>, usize>>,
    /// The font at each table directory.
    sfnt: Mutex<BTreeMap<usize, Arc<OnceLock<Result<Sfnt>>>>>,
    /// [`opentype_truetype`] for a CIDFont and for a simple font.
    opentype_truetype: OnceLock<[Result<()>; 2]>,
    cff: OnceLock<Result<Arc<Cff>>>,
    type1c: OnceLock<Result<(Arc<Cff>, Arc<Type1cEncoding>)>>,
    type1: OnceLock<Result<Arc<Type1>>>,
}

impl SharedProgram {
    /// The decoded bytes of the stream: those still held, or decoded
    /// again.
    fn data(&self, doc: &Document, file: &Stream) -> Result<Arc<Vec<u8>>> {
        let mut held = self.data.lock().unwrap_or_else(|p| p.into_inner());
        if let Some(data) = held.upgrade() {
            return Ok(data);
        }
        count_program_decode();
        let data = Arc::new(doc.stream_data(file)?);
        *held = Arc::downgrade(&data);
        Ok(data)
    }
}

/// The font of a `FontFile2`: TrueType outlines, or CFF outlines
/// (docs/adr/0067).
#[derive(Clone)]
enum Sfnt {
    TrueType(Arc<TrueType>),
    Cff(Arc<Cff>),
}

/// The font of a `FontFile2`, the table directory of the font, and, for
/// CFF outlines, the decoded bytes.
type SfntFile = (Sfnt, usize, Option<Arc<Vec<u8>>>);

/// The embedded font programs of one document, keyed by the reference to
/// the stream in the font descriptor (docs/adr/0057); and the outlines of
/// the substitutes, keyed by the file of the substitute (docs/adr/0067).
#[derive(Default)]
struct Programs {
    table: Mutex<BTreeMap<Ref, Arc<SharedProgram>>>,
    substitutes: Mutex<BTreeMap<&'static str, Outlines>>,
    /// The directories of the system fonts; none for no system fonts
    /// (docs/adr/0078).
    system_dirs: Vec<PathBuf>,
}

impl Programs {
    /// The index of the system fonts, made when it is first needed; none
    /// without directories (docs/adr/0078).
    fn system_fonts(&self) -> Option<Arc<system::Index>> {
        (!self.system_dirs.is_empty()).then(|| system::index(&self.system_dirs))
    }

    /// The outlines of a substitute, shared by the fonts of the document
    /// that use it.
    fn substitute_outlines(&self, file: &'static str, glyphs: usize) -> Outlines {
        self.substitutes
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .entry(file)
            .or_insert_with(|| new_outlines(glyphs))
            .clone()
    }

    /// The program of a stream. Without a reference, it is not kept.
    fn of(&self, reference: Option<Ref>) -> Arc<SharedProgram> {
        reference.map_or_else(Arc::default, |reference| {
            self.table
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .entry(reference)
                .or_default()
                .clone()
        })
    }
}

/// An embedded font stream: the stream and what is shared of its program.
type FontFile = (Stream, Arc<SharedProgram>);

/// The entry `key` of a font descriptor, resolved, and the program of its
/// stream; `None` if the entry is absent or null.
fn font_file(
    doc: &Document,
    descriptor: &Dict,
    key: &str,
    programs: &Programs,
) -> Result<Option<(Object, Arc<SharedProgram>)>> {
    let Some(entry) = descriptor.get(key.as_bytes()) else {
        return Ok(None);
    };
    let (object, reference) = doc.resolve_with_ref(entry)?;
    Ok((object != Object::Null).then(|| (object, programs.of(reference))))
}

fn dict_of(doc: &Document, obj: &Object, what: &str) -> Result<Dict> {
    doc.resolve(obj)?
        .as_dict()
        .cloned()
        .ok_or_else(|| Error::new(format!("{what} is not a dictionary")))
}

/// `BaseFont` of a font dictionary, or nothing.
fn base_font(doc: &Document, font: &Dict) -> Result<Vec<u8>> {
    Ok(doc
        .get(font, "BaseFont")?
        .and_then(|name| name.as_name().map(<[u8]>::to_vec))
        .unwrap_or_default())
}

/// Whether a font descriptor has a font program (docs/adr/0067).
fn has_program(doc: &Document, descriptor: &Dict) -> Result<bool> {
    ["FontFile", "FontFile2", "FontFile3"]
        .into_iter()
        .try_fold(false, |found, key| {
            Ok(found || doc.get(descriptor, key)?.is_some())
        })
}

/// What chooses the substitute in a font descriptor (docs/adr/0067).
fn substitute_descriptor(
    doc: &Document,
    descriptor: Option<&Dict>,
) -> Result<substitute::Descriptor> {
    let get = |key| -> Result<Option<Object>> {
        descriptor.map_or(Ok(None), |descriptor| doc.get(descriptor, key))
    };
    let number =
        |key| -> Result<Option<Fixed>> { Ok(get(key)?.and_then(|value| doc.number(&value).ok())) };
    Ok(substitute::Descriptor {
        flags: get("Flags")?
            .and_then(|flags| flags.as_int())
            .and_then(|flags| u32::try_from(flags).ok())
            .unwrap_or(0),
        weight: number("FontWeight")?,
        italic_angle: number("ItalicAngle")?.unwrap_or(Fixed::ZERO),
    })
}

/// The ToUnicode CMap of a font dictionary; none if it is absent or
/// cannot be read (docs/adr/0077).
fn to_unicode(doc: &Document, font: &Dict) -> Option<ToUnicode> {
    match doc.get(font, "ToUnicode").ok()?? {
        Object::Stream(stream) => doc
            .stream_data(&stream)
            .ok()
            .map(|data| ToUnicode::parse(&data)),
        _ => None,
    }
}

/// The region of Noto CJK by `Lang` of a font descriptor, else of the
/// catalog (docs/adr/0077).
fn lang_region(doc: &Document, descriptor: Option<&Dict>) -> usize {
    let lang = |dict: &Dict| match doc.get(dict, "Lang") {
        Ok(Some(Object::String(lang))) => Some(lang),
        _ => None,
    };
    let lang = descriptor
        .and_then(lang)
        .or_else(|| doc.catalog().ok().as_ref().and_then(lang));
    substitute::region_of_lang(lang.as_deref())
}

impl Font {
    pub fn load(doc: &Document, obj: &Object) -> Result<Font> {
        Self::load_with(doc, obj, &Arc::default())
    }

    /// [`Font::load`], with the font programs that the fonts of a
    /// document share (docs/adr/0057).
    fn load_with(doc: &Document, obj: &Object, programs: &Arc<Programs>) -> Result<Font> {
        let font = dict_of(doc, obj, "the font")?;
        match doc.get(&font, "Subtype")? {
            Some(Object::Name(n)) if n == b"Type0" => {}
            Some(Object::Name(n)) if n == b"TrueType" => {
                return Self::load_simple(doc, &font, SimpleFontKind::TrueType, programs);
            }
            // An MMType1 is read as Type1 (docs/adr/0067).
            Some(Object::Name(n)) if n == b"Type1" || n == b"MMType1" => {
                return Self::load_simple(doc, &font, SimpleFontKind::Type1, programs);
            }
            Some(Object::Name(n)) if n == b"Type3" => return Self::load_type3(doc, &font),
            Some(other) => return Err(unsupported("font Subtype", &other)),
            None => return Err(Error::new("a font without a Subtype")),
        }
        let encoding = font
            .get(b"Encoding".as_slice())
            .map(|object| doc.resolve_with_ref(object))
            .transpose()?;
        let (vertical, cmap_source) = match encoding {
            Some((Object::Name(n), _)) if n == b"Identity-H" => (false, None),
            Some((Object::Name(n), _)) if n == b"Identity-V" => (true, None),
            Some(source @ (Object::Name(_) | Object::Stream(_), _)) => (false, Some(source)),
            None | Some((Object::Null, _)) => {
                return Err(Error::new("a Type 0 font without an Encoding"));
            }
            Some((other, _)) => return Err(unsupported("Encoding", &other)),
        };
        let descendant = match doc.get(&font, "DescendantFonts")? {
            Some(Object::Array(a)) if a.len() == 1 => dict_of(doc, &a[0], "the CIDFont")?,
            _ => return Err(Error::new("DescendantFonts is not an array of one CIDFont")),
        };
        let cmap = cmap_source
            .as_ref()
            .map(|(object, reference)| match object {
                Object::Name(name) => CMap::load_predefined(doc, name, &descendant),
                Object::Stream(stream) => CMap::load(doc, stream, &descendant, *reference),
                _ => unreachable!("Encoding was checked above"),
            })
            .transpose()?;
        let descriptor = doc
            .get_dict(&descendant, "FontDescriptor")?
            .ok_or_else(|| Error::new("a CIDFont without a FontDescriptor"))?;
        let base = base_font(doc, &descendant)?;
        let vertical = cmap.as_ref().map_or(vertical, CMap::is_vertical);
        let mut by_unicode = None;
        let embedded = has_program(doc, &descriptor)?;
        let substitute = if embedded {
            None
        } else {
            let ordering = doc
                .get_dict(&descendant, "CIDSystemInfo")?
                .map(|info| doc.get(&info, "Ordering"))
                .transpose()?
                .flatten();
            let cmap_name = cmap_source
                .as_ref()
                .and_then(|(object, _)| object.as_name());
            let ordering = match ordering {
                Some(Object::String(ordering)) => ordering,
                _ => Vec::new(),
            };
            let choice = substitute::choose_cjk(
                &ordering,
                cmap_name,
                &base,
                &substitute_descriptor(doc, Some(&descriptor))?,
            );
            // The codes without a glyph, or all codes of another
            // collection, are drawn by ToUnicode (docs/adr/0077).
            if let Some(map) = to_unicode(doc, &font) {
                let region = substitute::region_of_ordering(&ordering, cmap_name);
                by_unicode = Some(Box::new(ByUnicode {
                    mode: if choice.is_some() {
                        UnicodeMode::Adobe
                    } else {
                        UnicodeMode::Other
                    },
                    to_unicode: Some(map),
                    base: base.clone(),
                    descriptor: substitute_descriptor(doc, Some(&descriptor))?,
                    region: region.unwrap_or_else(|| lang_region(doc, Some(&descriptor))),
                    vertical,
                    programs: programs.clone(),
                }));
            }
            choice
        };
        let program = match (
            substitute,
            doc.get(&descendant, "Subtype")?
                .as_ref()
                .and_then(Object::as_name),
        ) {
            (Some(choice), _) => Program::Substitute {
                font: choice.cff()?,
                gids: choice.gids(vertical)?,
            },
            (None, _) if by_unicode.is_some() => Program::Unicode,
            (None, Some(b"CIDFontType0")) => Program::Cff(Self::load_cff(
                doc,
                &descriptor,
                b"CIDFontType0C",
                programs,
                |program| &program.cff,
                |data, cff2| {
                    if cff2 {
                        Cff::parse_cff2(data)
                    } else {
                        Cff::parse_named(data, Some(substitute::without_subset(&base)))
                    }
                    .map(Arc::new)
                },
            )?),
            (None, Some(b"CIDFontType2")) => {
                let cid_to_gid = match doc.get(&descendant, "CIDToGIDMap")? {
                    None => None,
                    Some(Object::Name(n)) if n == b"Identity" => None,
                    Some(Object::Stream(stream)) => {
                        let bytes = doc
                            .stream_data_with_limit(&stream, MAX_CID_MAP_BYTES)
                            .map_err(|e| Error::new(format!("CIDToGIDMap: {e}")))?;
                        if bytes.is_empty()
                            || bytes.len() > MAX_CID_MAP_BYTES
                            || !bytes.len().is_multiple_of(2)
                        {
                            return Err(Error::new(format!(
                                "CIDToGIDMap has invalid length {}: expected a nonzero even length of at most {MAX_CID_MAP_BYTES} bytes",
                                bytes.len()
                            )));
                        }
                        Some(bytes)
                    }
                    Some(other) => return Err(unsupported("CIDToGIDMap", &other)),
                };
                match Self::sfnt(doc, &descriptor, false, &base, programs)?.0 {
                    Sfnt::TrueType(font) => Program::TrueType { font, cid_to_gid },
                    Sfnt::Cff(font) => Program::SfntCff { font, cid_to_gid },
                }
            }
            _ => return Err(Error::new("unsupported CIDFont Subtype")),
        };
        let substitution = substitute.map(|choice| {
            (
                choice.file_name(),
                substitute::warning(&choice.postscript_name(), &base),
            )
        });
        let default_width = match doc.get(&descendant, "DW")? {
            Some(o) => doc.number(&o)?,
            None => Fixed::from_int(1000)?,
        };
        let default_vertical = match doc.get(&descendant, "DW2")? {
            Some(Object::Array(a)) if a.len() == 2 => (doc.number(&a[0])?, doc.number(&a[1])?),
            Some(other) => return Err(unsupported("DW2", &other)),
            None => (Fixed::from_int(880)?, Fixed::from_int(-1000)?),
        };
        let glyphs = program.glyph_count();
        let (outlines, substitution) = match substitution {
            Some((file, warning)) => (programs.substitute_outlines(file, glyphs), Some(warning)),
            None => (new_outlines(glyphs), None),
        };
        Ok(Font {
            glyph_matrix: Font::compute_glyph_matrix(&program),
            program,
            outlines,
            substitution,
            base_font: substitute::printable(&base),
            embedded,
            interpretations: AtomicUsize::new(0),
            vertical,
            encoding: cmap.map_or(Encoding::Identity, Encoding::CMap),
            widths: Metrics::load(doc, doc.get(&descendant, "W")?, 1)?,
            default_width,
            vertical_metrics: Metrics::load(doc, doc.get(&descendant, "W2")?, 3)?,
            default_vertical,
            by_unicode,
        })
    }

    /// The program of a font descriptor with TrueType outlines, shared by
    /// the fonts of its stream: its font, the table directory of the
    /// font, and, for CFF outlines, the decoded bytes (docs/adr/0067).
    /// A collection gives the font whose PostScript name is `base_font`,
    /// or its first font.
    fn sfnt(
        doc: &Document,
        descriptor: &Dict,
        simple: bool,
        base_font: &[u8],
        programs: &Programs,
    ) -> Result<SfntFile> {
        let ((file, program), opentype) = match font_file(doc, descriptor, "FontFile2", programs)? {
            Some((Object::Stream(file), program)) => ((file, program), false),
            Some(_) => return Err(Error::new("font program not embedded: no FontFile2")),
            None => (Self::fontfile3(doc, descriptor, None, programs)?.0, true),
        };
        // The bytes are decoded at most once in this call, and only for a
        // cell not yet filled (docs/adr/0060).
        let held = OnceCell::new();
        let data = || held.get_or_init(|| program.data(doc, &file)).clone();
        let directory = if opentype {
            program.opentype_truetype.get_or_init(|| match data() {
                Ok(data) => [false, true]
                    .map(|simple| opentype_truetype(&data, simple).map_err(opentype_error)),
                Err(error) => [Err(error.clone()), Err(error)],
            })[usize::from(simple)]
            .clone()?;
            0
        } else {
            let name = substitute::without_subset(base_font);
            let known = program
                .directories
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .get(name)
                .copied();
            match known {
                Some(directory) => directory,
                None => {
                    let data = data()?;
                    let directory = if is_collection(&data) {
                        collection_directory(&data, name)?
                    } else {
                        0
                    };
                    program
                        .directories
                        .lock()
                        .unwrap_or_else(|p| p.into_inner())
                        .insert(name.to_vec(), directory);
                    directory
                }
            }
        };
        let cell = program
            .sfnt
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .entry(directory)
            .or_default()
            .clone();
        let sfnt = cell
            .get_or_init(|| {
                let data = data()?;
                if !opentype && has_cff_outlines(&data, directory) {
                    let (table, cff2) = sfnt_cff(&data, directory)?;
                    let name = substitute::without_subset(base_font);
                    Cff::parse_table(table, cff2, Some(name)).map(|cff| Sfnt::Cff(Arc::new(cff)))
                } else {
                    TrueType::parse_at(FontBytes::Shared(data), directory)
                        .map(|font| Sfnt::TrueType(Arc::new(font)))
                }
            })
            .clone()?;
        let data = match sfnt {
            Sfnt::Cff(_) => Some(data()?),
            Sfnt::TrueType(_) => None,
        };
        Ok((sfnt, directory, data))
    }

    /// The FontFile3 stream of a font descriptor and the kind of its
    /// program.
    fn fontfile3(
        doc: &Document,
        descriptor: &Dict,
        legacy_cff_subtype: Option<&[u8]>,
        programs: &Programs,
    ) -> Result<(FontFile, FontFile3Kind)> {
        let missing = || {
            Error::new(if legacy_cff_subtype.is_some() {
                "font program not embedded: no FontFile3"
            } else {
                "font program not embedded: no FontFile2"
            })
        };
        let Some((Object::Stream(file), program)) =
            font_file(doc, descriptor, "FontFile3", programs)?
        else {
            return Err(missing());
        };
        let kind = match doc.get(&file.dict, "Subtype")? {
            Some(Object::Name(name)) if name == b"OpenType" => {
                if doc.version() < (1, 6) {
                    return Err(opentype_error(Error::new("requires PDF 1.6 or later")));
                }
                FontFile3Kind::OpenType
            }
            Some(Object::Name(name)) if Some(name.as_slice()) == legacy_cff_subtype => {
                FontFile3Kind::Cff
            }
            _ if legacy_cff_subtype.is_none() => return Err(missing()),
            Some(other) => return Err(unsupported("FontFile3 Subtype", &other)),
            None => return Err(Error::new("unsupported FontFile3 without a Subtype")),
        };
        Ok(((file, program), kind))
    }

    /// The CFF program of a font descriptor, read by `parse` once for the
    /// fonts of its stream and kept in the cell that `shared` chooses. The
    /// Subtype of the stream fixes the kind of the program, so what a cell
    /// keeps does not depend on the font that reads it first.
    fn load_cff<T: Clone>(
        doc: &Document,
        descriptor: &Dict,
        legacy_subtype: &[u8],
        programs: &Programs,
        shared: impl FnOnce(&SharedProgram) -> &OnceLock<Result<T>>,
        parse: impl FnOnce(&[u8], bool) -> Result<T>,
    ) -> Result<T> {
        let ((file, program), kind) =
            Self::fontfile3(doc, descriptor, Some(legacy_subtype), programs)?;
        // The bytes are decoded only to fill the cell, and dropped after
        // (docs/adr/0060). `parse` is told whether the table is CFF2
        // (docs/adr/0067).
        shared(&program)
            .get_or_init(|| {
                let data = program.data(doc, &file)?;
                match kind {
                    FontFile3Kind::Cff => parse(&data, false),
                    FontFile3Kind::OpenType => opentype_cff(&data)
                        .and_then(|(cff, cff2)| {
                            if !cff2 {
                                Cff::check_opentype_header(cff)?;
                            }
                            parse(cff, cff2)
                        })
                        .map_err(opentype_error),
                }
            })
            .clone()
    }

    fn load_type1(
        doc: &Document,
        descriptor: &Dict,
        encoding: Option<PdfSimpleEncoding>,
        base_font: &[u8],
        programs: &Programs,
    ) -> Result<(Program, [u16; 256])> {
        if let Some((file, program)) = font_file(doc, descriptor, "FontFile", programs)? {
            let Object::Stream(file) = file else {
                return Err(unsupported("FontFile", &file));
            };
            let length = |key| {
                doc.get(&file.dict, key)?
                    .and_then(|value| value.as_int())
                    .and_then(|value| usize::try_from(value).ok())
                    .ok_or_else(|| {
                        Error::new(format!("FontFile {key} must be a non-negative integer"))
                    })
            };
            let lengths = [length("Length1")?, length("Length2")?, length("Length3")?];
            // The bytes are decoded only to fill the cell, and dropped
            // after (docs/adr/0060).
            let font = program
                .type1
                .get_or_init(|| {
                    program
                        .data(doc, &file)
                        .and_then(|data| Type1::parse(&data, lengths))
                        .map(Arc::new)
                })
                .clone()?;
            let gids = PdfSimpleEncoding::named_glyphs(encoding, font.builtin_gids(), |name| {
                font.gid_by_name(name)
            });
            Ok((Program::Type1(font), gids))
        } else {
            let (font, names) = Self::load_cff(
                doc,
                descriptor,
                b"Type1C",
                programs,
                |program| &program.type1c,
                |data, cff2| {
                    if cff2 {
                        return Err(Error::new(
                            "unsupported CFF2 in a simple font: it has no glyph names",
                        ));
                    }
                    Cff::parse_type1c_named(data, Some(substitute::without_subset(base_font)))
                        .map(|(font, names)| (Arc::new(font), Arc::new(names)))
                },
            )?;
            let gids = PdfSimpleEncoding::named_glyphs(encoding, names.builtin_gids(), |name| {
                names.gid_by_name(name)
            });
            Ok((Program::Cff(font), gids))
        }
    }

    fn truetype_encoding(
        doc: &Document,
        font: &Dict,
        descriptor: &Dict,
    ) -> Result<Option<PdfSimpleEncoding>> {
        let flags = doc
            .get(descriptor, "Flags")?
            .as_ref()
            .and_then(Object::as_int)
            .and_then(|flags| u32::try_from(flags).ok());
        let Some(flags) = flags else {
            return Err(Error::new("invalid Flags in a TrueType FontDescriptor"));
        };
        const SYMBOLIC: u32 = 1 << 2;
        const NONSYMBOLIC: u32 = 1 << 5;
        match flags & (SYMBOLIC | NONSYMBOLIC) {
            SYMBOLIC => Ok(None),
            NONSYMBOLIC => PdfSimpleEncoding::load(doc, font),
            _ => Err(Error::new(
                "Flags must specify exactly one of Symbolic and Nonsymbolic",
            )),
        }
    }

    fn load_simple(
        doc: &Document,
        font: &Dict,
        kind: SimpleFontKind,
        programs: &Arc<Programs>,
    ) -> Result<Self> {
        let base = base_font(doc, font)?;
        if let Some(substitute) = Self::simple_substitute(doc, font, &base, programs)? {
            return Ok(substitute);
        }
        let descriptor = doc.get_dict(font, "FontDescriptor")?.ok_or_else(|| {
            Error::new(match kind {
                SimpleFontKind::TrueType => "a simple TrueType font without a FontDescriptor",
                SimpleFontKind::Type1 => "a simple Type 1 font without a FontDescriptor",
            })
        })?;
        let encoding = match kind {
            SimpleFontKind::TrueType => Self::truetype_encoding(doc, font, &descriptor)?,
            SimpleFontKind::Type1 => PdfSimpleEncoding::load(doc, font)?,
        };
        let (first_char, widths) = Self::simple_widths(doc, font)?;
        let default_width = Self::missing_width(doc, Some(&descriptor))?;
        let (program, gids) = match kind {
            SimpleFontKind::TrueType => {
                match Self::sfnt(doc, &descriptor, true, &base, programs)? {
                    (Sfnt::TrueType(font), _, _) => {
                        let gids = match encoding {
                            Some(PdfSimpleEncoding::Named(encoding)) => {
                                font.simple_gids(encoding)?
                            }
                            Some(PdfSimpleEncoding::Dictionary(encoding)) => {
                                font.simple_gids_with_names(&encoding.glyph_names())?
                            }
                            None => font.direct_gids()?,
                        };
                        (
                            Program::TrueType {
                                font,
                                cid_to_gid: None,
                            },
                            gids,
                        )
                    }
                    // CFF outlines in FontFile2 (docs/adr/0067).
                    (Sfnt::Cff(font), directory, data) => {
                        let data = data.ok_or_else(|| Error::new("FontFile2 without its bytes"))?;
                        let names = encoding.as_ref().map(PdfSimpleEncoding::glyph_names);
                        let gids =
                            sfnt_simple_gids(&data, directory, font.glyph_count(), names.as_ref())?;
                        (
                            Program::SfntCff {
                                font,
                                cid_to_gid: None,
                            },
                            gids,
                        )
                    }
                }
            }
            SimpleFontKind::Type1 => Self::load_type1(doc, &descriptor, encoding, &base, programs)?,
        };
        Self::simple(&base, program, gids, first_char, widths, default_width)
    }

    /// The Liberation substitute of a simple font that is not embedded, or
    /// `None` for a font that is not substituted: an embedded font, a
    /// font without a font descriptor that is not of the standard 14,
    /// `Symbol`, `ZapfDingbats`, and a symbolic font without an
    /// `Encoding` (docs/adr/0067).
    fn simple_substitute(
        doc: &Document,
        font: &Dict,
        base: &[u8],
        programs: &Arc<Programs>,
    ) -> Result<Option<Self>> {
        let descriptor = doc.get_dict(font, "FontDescriptor")?;
        let embedded = match &descriptor {
            Some(descriptor) => has_program(doc, descriptor)?,
            None => !substitute::is_standard(base),
        };
        if embedded {
            return Ok(None);
        }
        if matches!(substitute::family(base), b"Symbol" | b"ZapfDingbats") {
            return Self::system_symbol(doc, font, base, descriptor.as_ref(), programs);
        }
        let encoding = PdfSimpleEncoding::load(doc, font)?;
        let d = substitute_descriptor(doc, descriptor.as_ref())?;
        const SYMBOLIC: u32 = 1 << 2;
        if d.flags & SYMBOLIC != 0 && encoding.is_none() {
            return Self::system_symbol(doc, font, base, descriptor.as_ref(), programs);
        }
        let names = encoding.as_ref().map_or_else(
            || SimpleEncoding::Standard.glyph_names(),
            PdfSimpleEncoding::glyph_names,
        );
        let choice = substitute::choose_simple(base, &d);
        let substitute = choice.font()?;
        let gids = substitute.substitute_gids(&names)?;
        let default_width = Self::missing_width(doc, descriptor.as_ref())?;
        let (first_char, widths) =
            if doc.get(font, "Widths")?.is_none() && substitute::is_standard(base) {
                // The widths of the substitute, in 1/1000 em.
                let em = Fixed::from_int(i64::from(substitute.units_per_em()))?;
                let widths = gids
                    .iter()
                    .map(|&gid| match gid {
                        0 => Ok(default_width),
                        gid => Fixed::from_int(i64::from(substitute.advance(gid)?) * 1000)?
                            .checked_div(em),
                    })
                    .collect::<Result<Vec<_>>>()?;
                (0, widths)
            } else {
                Self::simple_widths(doc, font)?
            };
        let glyphs = substitute.glyph_count();
        // The codes without a glyph are drawn by the Unicode of their
        // names, else by ToUnicode (docs/adr/0077).
        let by_unicode = ByUnicode {
            mode: UnicodeMode::Simple(Box::new(std::array::from_fn(|code| {
                (gids[code] == 0)
                    .then(|| glyph_name::unicode_of_name(names[code]))
                    .flatten()
            }))),
            to_unicode: to_unicode(doc, font),
            base: base.to_vec(),
            descriptor: substitute_descriptor(doc, descriptor.as_ref())?,
            region: lang_region(doc, descriptor.as_ref()),
            vertical: false,
            programs: programs.clone(),
        };
        let font = Self::simple(
            base,
            Program::TrueType {
                font: substitute,
                cid_to_gid: None,
            },
            gids,
            first_char,
            widths,
            default_width,
        )?;
        Ok(Some(Self {
            outlines: programs.substitute_outlines(choice.file_name(), glyphs),
            substitution: Some(substitute::warning(choice.file_name(), base)),
            embedded: false,
            by_unicode: Some(Box::new(by_unicode)),
            ..font
        }))
    }

    /// The system font of `Symbol`, `ZapfDingbats` or a symbolic font that
    /// is not embedded, chosen by its name only; `None` for none, as
    /// without system fonts (docs/adr/0078). The codes take their glyphs
    /// by the `(1, 0)` cmap without `Encoding`, else by the names of the
    /// encoding in `post`.
    fn system_symbol(
        doc: &Document,
        font: &Dict,
        base: &[u8],
        descriptor: Option<&Dict>,
        programs: &Arc<Programs>,
    ) -> Result<Option<Self>> {
        let Some(index) = programs.system_fonts() else {
            return Ok(None);
        };
        let d = substitute_descriptor(doc, descriptor)?;
        let Some(system) = index
            .choose(base, substitute::simple_wish(base, &d), None)
            .and_then(|entry| SystemFont::load(entry).ok())
        else {
            return Ok(None);
        };
        let encoding = PdfSimpleEncoding::load(doc, font)?;
        let (program, glyphs) = match system.outlines() {
            shape::Outlines::TrueType(font) => (
                Program::TrueType {
                    font: font.clone(),
                    cid_to_gid: None,
                },
                font.glyph_count(),
            ),
            shape::Outlines::Cff(font) => (
                Program::SfntCff {
                    font: font.clone(),
                    cid_to_gid: None,
                },
                font.glyph_count(),
            ),
        };
        // A font whose tables cannot be read draws nothing, as without it.
        let read = || -> Result<([u16; 256], u16, Vec<u16>)> {
            let tables = system.tables()?;
            let gids = match &encoding {
                None => mac_gids(&tables)?,
                Some(encoding) => post_gids(&tables, glyphs, &encoding.glyph_names())?,
            };
            let units = truetype::units_per_em(&tables)?;
            let advances = gids
                .iter()
                .map(|&gid| truetype::advance(&tables, gid))
                .collect::<Result<_>>()?;
            Ok((gids, units, advances))
        };
        let Ok((gids, units, advances)) = read() else {
            return Ok(None);
        };
        let default_width = Self::missing_width(doc, descriptor)?;
        let (first_char, widths) =
            if doc.get(font, "Widths")?.is_none() && substitute::is_standard(base) {
                // The widths of the system font, in 1/1000 em.
                let em = Fixed::from_int(i64::from(units))?;
                let widths = gids
                    .iter()
                    .zip(&advances)
                    .map(|(&gid, &advance)| match gid {
                        0 => Ok(default_width),
                        _ => Fixed::from_int(i64::from(advance) * 1000)?.checked_div(em),
                    })
                    .collect::<Result<Vec<_>>>()?;
                (0, widths)
            } else {
                Self::simple_widths(doc, font)?
            };
        let font = Self::simple(base, program, gids, first_char, widths, default_width)?;
        Ok(Some(Self {
            outlines: programs.substitute_outlines(system.key, glyphs),
            substitution: Some(system.warning(base)),
            embedded: false,
            ..font
        }))
    }

    /// A Type3 font: a simple font whose glyphs are procedures
    /// (docs/adr/0075).
    fn load_type3(doc: &Document, font: &Dict) -> Result<Self> {
        let type3 = Type3::load(doc, font)?;
        let (first_char, widths) = Self::simple_widths(doc, font)?;
        let descriptor = doc.get_dict(font, "FontDescriptor")?;
        let default_width = Self::missing_width(doc, descriptor.as_ref())?;
        Self::simple(
            // A Type3 font has no BaseFont.
            b"",
            Program::Type3(Box::new(type3)),
            [0; 256],
            first_char,
            widths,
            default_width,
        )
    }

    /// `MissingWidth` of a font descriptor, or 0.
    fn missing_width(doc: &Document, descriptor: Option<&Dict>) -> Result<Fixed> {
        match descriptor.map(|d| doc.get(d, "MissingWidth")).transpose()? {
            Some(Some(value)) => doc.number(&value),
            _ => Ok(Fixed::ZERO),
        }
    }

    /// A simple font of an embedded program, the glyph IDs of its codes and
    /// its widths.
    fn simple(
        base: &[u8],
        program: Program,
        gids: [u16; 256],
        first_char: u8,
        widths: Vec<Fixed>,
        default_width: Fixed,
    ) -> Result<Self> {
        let glyphs = program.glyph_count();
        Ok(Self {
            glyph_matrix: Self::compute_glyph_matrix(&program),
            program,
            outlines: new_outlines(glyphs),
            substitution: None,
            base_font: substitute::printable(base),
            embedded: true,
            interpretations: AtomicUsize::new(0),
            vertical: false,
            encoding: Encoding::Simple(Box::new(SimpleFont {
                gids,
                first_char,
                widths,
            })),
            widths: Metrics::new(Vec::new()),
            default_width,
            vertical_metrics: Metrics::new(Vec::new()),
            default_vertical: (Fixed::from_int(880)?, Fixed::from_int(-1000)?),
            by_unicode: None,
        })
    }

    /// `FirstChar` and `Widths` of a simple font, checked against
    /// `LastChar`.
    fn simple_widths(doc: &Document, font: &Dict) -> Result<(u8, Vec<Fixed>)> {
        let code = |key: &str| match doc.get(font, key)? {
            Some(Object::Int(n)) => {
                u8::try_from(n).map_err(|_| Error::new(format!("{key} is not a byte code")))
            }
            _ => Err(Error::new(format!("{key} is not a byte code"))),
        };
        let first_char = code("FirstChar")?;
        let last_char = code("LastChar")?;
        if first_char > last_char {
            return Err(Error::new("FirstChar is greater than LastChar"));
        }
        let expected = usize::from(last_char - first_char) + 1;
        let widths = match doc.get(font, "Widths")? {
            Some(Object::Array(values)) if values.len() == expected => values
                .iter()
                .map(|value| doc.number(value))
                .collect::<Result<Vec<_>>>()?,
            _ => {
                return Err(Error::new(format!(
                    "Widths must contain {expected} numbers"
                )));
            }
        };
        Ok((first_char, widths))
    }

    pub fn is_vertical(&self) -> bool {
        self.vertical
    }

    /// The warning that the font is drawn with a bundled substitute
    /// (docs/adr/0067).
    pub(crate) fn substitution(&self) -> Option<&str> {
        self.substitution.as_deref()
    }

    /// The `BaseFont` of a font that is not embedded, as messages write it;
    /// `None` for an embedded font (docs/adr/0138, 0139).
    pub(crate) fn unembedded(&self) -> Option<&str> {
        (!self.embedded).then_some(self.base_font.as_str())
    }

    /// The `BaseFont`, as messages write it, if the code selects the
    /// `.notdef` glyph of an embedded font, which is glyph 0 of every
    /// program but Type3 (docs/adr/0140).
    pub(crate) fn notdef(&self, cid: u16) -> Result<Option<&str>> {
        Ok(
            (self.embedded && self.type3().is_none() && self.gid(cid)? == 0)
                .then_some(self.base_font.as_str()),
        )
    }

    /// Whether a code that is not drawn by Unicode has no glyph in the
    /// substitute of the font, and so draws nothing (docs/adr/0067).
    pub(crate) fn lacks_glyph(&self, cid: u16) -> Result<bool> {
        Ok(self.substitution.is_some() && self.gid(cid)? == 0)
    }

    /// The procedures of a Type3 font (docs/adr/0075).
    pub fn type3(&self) -> Option<&Type3> {
        match &self.program {
            Program::Type3(font) => Some(font),
            _ => None,
        }
    }

    /// Shows each complete character code from one PDF string.
    pub(crate) fn for_each_character(
        &self,
        mut bytes: impl Iterator<Item = u8> + Clone,
        mut show: impl FnMut(u16, bool, (usize, u32)) -> Result<()>,
    ) -> Result<()> {
        match &self.encoding {
            Encoding::CMap(cmap) => {
                while let Some(code) = cmap.decode_next(&mut bytes)? {
                    show(self.embedded_cid(&code)?, code.word_space, code.raw)?;
                }
                return Ok(());
            }
            Encoding::Simple(_) => {
                return bytes
                    .try_for_each(|code| show(u16::from(code), code == 32, (1, u32::from(code))));
            }
            Encoding::Identity => {}
        }
        if !bytes.clone().count().is_multiple_of(2) {
            return Err(Error::new("a string of odd length for a two-byte encoding"));
        }
        std::iter::from_fn(|| Some(u16::from_be_bytes([bytes.next()?, bytes.next()?])))
            .try_for_each(|cid| show(cid, false, (2, u32::from(cid))))
    }

    /// Whether the font draws some codes by Unicode (docs/adr/0077).
    pub(crate) fn draws_by_unicode(&self) -> bool {
        self.by_unicode.is_some()
    }

    /// The Unicode string of a code that is drawn by Unicode, or `None`
    /// for a code drawn by the glyph of its font (docs/adr/0077).
    pub(crate) fn unicode_text(&self, cid: u16, raw: (usize, u32)) -> Result<Option<Vec<u32>>> {
        match &self.by_unicode {
            Some(by) => Ok(by.text(self.gid(cid)?, raw)),
            None => Ok(None),
        }
    }

    /// The glyphs of a code drawn by Unicode, and the warning of the
    /// substitute that draws them (docs/adr/0077).
    pub(crate) fn unicode_pieces(&self, plan: &Plan) -> Result<(Vec<Piece>, Option<String>)> {
        let Some(by) = &self.by_unicode else {
            return Ok((Vec::new(), None));
        };
        let (pieces, warning) = by.pieces(plan)?;
        let warning = warning.filter(|_| !pieces.is_empty());
        Ok((pieces, warning))
    }

    fn embedded_cid(&self, code: &Code) -> Result<u16> {
        for cid in [code.cid, code.notdef, Some(0)].into_iter().flatten() {
            if self.has_glyph_for_embedded_cid(cid)? {
                return Ok(cid);
            }
        }
        Err(Error::new("embedded CMap has no glyph for CID 0"))
    }

    fn has_glyph_for_embedded_cid(&self, cid: u16) -> Result<bool> {
        match &self.program {
            Program::Cff(cff) => Ok(cff
                .mapped_gid(cid)
                .is_some_and(|gid| usize::from(gid) < cff.glyph_count())),
            Program::Type1(_) => Err(Error::new("a simple Type 1 font cannot use a CID")),
            Program::Type3(_) => Err(Error::new("a Type3 font cannot use a CID")),
            // Every CID of the CMap has a glyph of a substitute, which may
            // draw nothing (docs/adr/0067, 0077).
            Program::Substitute { .. } | Program::Unicode => Ok(true),
            Program::TrueType {
                cid_to_gid: None, ..
            }
            | Program::SfntCff {
                cid_to_gid: None, ..
            } => Ok(usize::from(cid) < self.program.glyph_count()),
            Program::TrueType {
                cid_to_gid: Some(map),
                ..
            }
            | Program::SfntCff {
                cid_to_gid: Some(map),
                ..
            } => match Self::mapped_gid(map, cid) {
                Some(gid) if usize::from(gid) >= self.program.glyph_count() => {
                    Err(Error::new(format!("glyph {gid} is not in the font")))
                }
                Some(_) => Ok(true),
                None => Ok(false),
            },
        }
    }

    fn mapped_gid(map: &[u8], cid: u16) -> Option<u16> {
        let offset = 2 * usize::from(cid);
        let pair = map.get(offset..offset + 2)?;
        Some(u16::from_be_bytes([pair[0], pair[1]]))
    }

    /// The matrix from glyph space to text space: 1/1000 for CFF and Type 1,
    /// 1/unitsPerEm for TrueType.
    pub fn glyph_matrix(&self) -> Result<Matrix> {
        self.glyph_matrix.clone()
    }

    /// [`Font::glyph_matrix`], computed once when the font is read
    /// (docs/adr/0015).
    fn compute_glyph_matrix(program: &Program) -> Result<Matrix> {
        let s = match program {
            Program::Cff(_)
            | Program::Type1(_)
            | Program::SfntCff { .. }
            | Program::Substitute { .. }
            | Program::Unicode => Fixed::parse(b"0.001")?,
            Program::TrueType { font, .. } => {
                Fixed::ONE.checked_div(Fixed::from_int(i64::from(font.units_per_em()))?)?
            }
            Program::Type3(font) => return Ok(font.matrix()),
        };
        Ok(Matrix::new([
            s,
            Fixed::ZERO,
            Fixed::ZERO,
            s,
            Fixed::ZERO,
            Fixed::ZERO,
        ]))
    }

    /// The glyph ID of a CID or of a simple-font character code.
    fn gid(&self, cid: u16) -> Result<u16> {
        if let Encoding::Simple(simple) = &self.encoding {
            return simple
                .gids
                .get(usize::from(cid))
                .copied()
                .ok_or_else(|| Error::new("simple font character code is not a byte"));
        }
        match &self.program {
            Program::Cff(c) => c.gid(cid),
            Program::Type1(_) => Err(Error::new("a simple Type 1 font cannot use a CID")),
            Program::Type3(_) => Err(Error::new("a Type3 font cannot use a CID")),
            Program::Substitute { gids, .. } => {
                Ok(gids.get(usize::from(cid)).copied().unwrap_or(0))
            }
            Program::Unicode => Ok(0),
            Program::TrueType {
                cid_to_gid: None, ..
            }
            | Program::SfntCff {
                cid_to_gid: None, ..
            } => Ok(cid),
            Program::TrueType {
                cid_to_gid: Some(map),
                ..
            }
            | Program::SfntCff {
                cid_to_gid: Some(map),
                ..
            } => Self::mapped_gid(map, cid)
                .ok_or_else(|| Error::new(format!("CIDToGIDMap has no entry for CID {cid}"))),
        }
    }

    /// The outline of the glyph of a CID, in glyph units, interpreted once
    /// per glyph and then reused (docs/adr/0011).
    pub fn outline(&self, cid: u16) -> Result<Arc<[Segment]>> {
        self.outline_with(cid, &mut Vec::new())
    }

    /// [`Font::outline`], interpreted in `buffer` if it is not in the cache:
    /// the buffer of a thread is reused by the glyphs, and the outline is
    /// copied once into the cache (docs/adr/0014).
    pub fn outline_with(&self, cid: u16, buffer: &mut Vec<Segment>) -> Result<Arc<[Segment]>> {
        self.outline_and_extent(cid, buffer).map(|(o, _)| o)
    }

    /// [`Font::outline_with`] and the largest absolute values of the x and
    /// y coordinates of the outline, as raw Q32.32 values ([`extent`]).
    pub fn outline_and_extent(
        &self,
        cid: u16,
        buffer: &mut Vec<Segment>,
    ) -> Result<OutlineAndExtent> {
        if self.lacks_glyph(cid)? {
            return Ok((Arc::from(&[][..]), (0, 0)));
        }
        let gid = self.gid(cid)?;
        match self.outlines.get(usize::from(gid)) {
            Some(cell) => cell
                .get_or_init(|| {
                    self.interpret_glyph_into(gid, buffer)
                        .map(|()| (Arc::from(buffer.as_slice()), extent(buffer)))
                })
                .clone(),
            None => Err(Error::new(format!("glyph {gid} is not in the font"))),
        }
    }

    /// The outline of the glyph of a CID, interpreted now, without the cache.
    pub fn interpret_outline(&self, cid: u16) -> Result<Vec<Segment>> {
        let mut out = Vec::new();
        self.interpret_glyph_into(self.gid(cid)?, &mut out)?;
        Ok(out)
    }

    /// Interprets a glyph by GID into `out`, which is cleared first.
    fn interpret_glyph_into(&self, gid: u16, out: &mut Vec<Segment>) -> Result<()> {
        self.interpretations.fetch_add(1, Ordering::Relaxed);
        out.clear();
        let segments = match &self.program {
            Program::Cff(font)
            | Program::SfntCff { font, .. }
            | Program::Substitute { font, .. } => {
                return font.outline_into(gid, out);
            }
            Program::Type1(font) => font.outline(gid)?,
            Program::TrueType { font, .. } => font.outline(gid)?,
            Program::Type3(_) => return Err(Error::new("a Type3 glyph has no outline")),
            Program::Unicode => return Err(Error::new("a glyph drawn by Unicode has no outline")),
        };
        out.extend(segments);
        Ok(())
    }

    /// How many outlines were interpreted.
    pub fn interpretations(&self) -> usize {
        self.interpretations.load(Ordering::Relaxed)
    }

    /// The horizontal displacement of a CID or character code, in 1/1000 em.
    pub fn width(&self, cid: u16) -> Fixed {
        if let Encoding::Simple(simple) = &self.encoding {
            return cid
                .checked_sub(u16::from(simple.first_char))
                .and_then(|offset| simple.widths.get(usize::from(offset)))
                .copied()
                .unwrap_or(self.default_width);
        }
        self.widths
            .get(u32::from(cid))
            .map_or(self.default_width, |v| v[0])
    }

    /// The vertical displacement w1 and the position vector (vx, vy) of a
    /// CID, in 1/1000 em. Without W2, vx is half of w0 (9.7.4.3).
    pub fn vertical_metrics(&self, cid: u16) -> Result<(Fixed, Fixed, Fixed)> {
        match self.vertical_metrics.get(u32::from(cid)) {
            Some(v) => Ok((v[0], v[1], v[2])),
            None => {
                let vx = self.width(cid).checked_div(Fixed::from_int(2)?)?;
                Ok((self.default_vertical.1, vx, self.default_vertical.0))
            }
        }
    }
}

/// The largest absolute values of the x and of the y coordinates of the
/// points of an outline, as raw Q32.32 values.
pub fn extent(segments: &[Segment]) -> (u64, u64) {
    let wider = |(x, y): (u64, u64), px: Fixed, py: Fixed| {
        (
            x.max(px.raw().unsigned_abs()),
            y.max(py.raw().unsigned_abs()),
        )
    };
    segments.iter().fold((0, 0), |acc, s| match *s {
        Segment::Move(x, y) | Segment::Line(x, y) => wider(acc, x, y),
        Segment::Curve([x1, y1, x2, y2, x3, y3]) => {
            wider(wider(wider(acc, x1, y1), x2, y2), x3, y3)
        }
        Segment::Close => acc,
    })
}

/// The font of one object, read at its first use; an error is kept too.
type FontCell = Arc<OnceLock<Result<Arc<Font>>>>;

/// The fonts of one document, read once each and shared by the pages, the
/// check and the rendering, and the threads (docs/adr/0011). A font is keyed
/// by the reference to its Type 0 font dictionary; a font given directly
/// in a resource dictionary is not kept. The embedded font programs are
/// kept apart, keyed by the reference to their stream, so the fonts of one
/// stream, kept or not, read it once (docs/adr/0057).
#[derive(Default)]
pub struct FontCache {
    table: Mutex<BTreeMap<Ref, FontCell>>,
    programs: Arc<Programs>,
    loads: AtomicUsize,
}

impl FontCache {
    pub fn new() -> FontCache {
        FontCache::default()
    }

    /// A cache whose fonts that are neither embedded nor bundled are drawn
    /// with the system fonts of `dirs` (docs/adr/0078).
    pub fn with_system_font_dirs(dirs: Vec<PathBuf>) -> FontCache {
        FontCache {
            programs: Arc::new(Programs {
                system_dirs: dirs,
                ..Programs::default()
            }),
            ..FontCache::default()
        }
    }

    /// The font of a resource: from the cache if it is an indirect reference.
    pub fn get(&self, doc: &Document, obj: &Object) -> Result<Arc<Font>> {
        let Object::Ref(r) = obj else {
            return Font::load_with(doc, obj, &self.programs).map(Arc::new);
        };
        // The lock is held only to take the cell; the font is read outside it.
        let cell = self
            .table
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .entry(*r)
            .or_default()
            .clone();
        cell.get_or_init(|| {
            self.loads.fetch_add(1, Ordering::Relaxed);
            Font::load_with(doc, obj, &self.programs).map(Arc::new)
        })
        .clone()
    }

    /// How many fonts were read into the cache.
    pub fn loads(&self) -> usize {
        self.loads.load(Ordering::Relaxed)
    }

    /// Whether the decoded bytes of the font program in the stream
    /// `stream` are still allocated, for the tests (docs/adr/0060).
    #[cfg(test)]
    pub(crate) fn decoded_bytes_live(&self, stream: Ref) -> bool {
        self.programs
            .table
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .get(&stream)
            .is_some_and(|program| {
                program
                    .data
                    .lock()
                    .unwrap_or_else(|p| p.into_inner())
                    .strong_count()
                    > 0
            })
    }
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod cache_tests;

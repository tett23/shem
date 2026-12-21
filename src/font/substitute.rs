//! The bundled substitutes of the fonts that a PDF does not embed
//! (docs/adr/0067): Liberation for simple fonts, Noto CJK for the CIDFonts
//! of the Adobe character collections.
//!
//! The fonts are in the binary. What is read of them is read once per
//! process and shared by the documents.

use std::collections::BTreeMap;
use std::sync::{Arc, OnceLock};

use super::cff::Cff;
use super::cmap::CMap;
use super::shape::Face;
use super::system::Wish;
use super::truetype::{
    FontBytes, Tables, TrueType, UnicodeMap, collection_directory, sfnt_cff, vertical_substitutes,
};
use crate::error::{Error, Result};
use crate::fixed::Fixed;

/// What the font descriptor tells of a font that is not embedded.
pub(crate) struct Descriptor {
    pub flags: u32,
    pub weight: Option<Fixed>,
    pub italic_angle: Fixed,
}

const FIXED_PITCH: u32 = 1;
const SERIF: u32 = 2;
const ITALIC: u32 = 64;

/// The twelve Liberation files.
pub(crate) const SIMPLE_FILES: [&str; 12] = [
    "LiberationSerif-Regular.ttf",
    "LiberationSerif-Bold.ttf",
    "LiberationSerif-Italic.ttf",
    "LiberationSerif-BoldItalic.ttf",
    "LiberationSans-Regular.ttf",
    "LiberationSans-Bold.ttf",
    "LiberationSans-Italic.ttf",
    "LiberationSans-BoldItalic.ttf",
    "LiberationMono-Regular.ttf",
    "LiberationMono-Bold.ttf",
    "LiberationMono-Italic.ttf",
    "LiberationMono-BoldItalic.ttf",
];

/// The bytes of the Liberation files, in the order of [`SIMPLE_FILES`].
static SIMPLE_BYTES: [&[u8]; 12] = [
    include_bytes!("../../fonts/liberation/LiberationSerif-Regular.ttf"),
    include_bytes!("../../fonts/liberation/LiberationSerif-Bold.ttf"),
    include_bytes!("../../fonts/liberation/LiberationSerif-Italic.ttf"),
    include_bytes!("../../fonts/liberation/LiberationSerif-BoldItalic.ttf"),
    include_bytes!("../../fonts/liberation/LiberationSans-Regular.ttf"),
    include_bytes!("../../fonts/liberation/LiberationSans-Bold.ttf"),
    include_bytes!("../../fonts/liberation/LiberationSans-Italic.ttf"),
    include_bytes!("../../fonts/liberation/LiberationSans-BoldItalic.ttf"),
    include_bytes!("../../fonts/liberation/LiberationMono-Regular.ttf"),
    include_bytes!("../../fonts/liberation/LiberationMono-Bold.ttf"),
    include_bytes!("../../fonts/liberation/LiberationMono-Italic.ttf"),
    include_bytes!("../../fonts/liberation/LiberationMono-BoldItalic.ttf"),
];

/// The Noto CJK collections: Sans (with Sans Mono) and Serif, Regular and
/// Bold.
const CJK_FILES: [&str; 4] = [
    "NotoSansCJK-Regular.ttc",
    "NotoSansCJK-Bold.ttc",
    "NotoSerifCJK-Regular.ttc",
    "NotoSerifCJK-Bold.ttc",
];

static CJK_BYTES: [&[u8]; 4] = [
    include_bytes!("../../fonts/noto-cjk/NotoSansCJK-Regular.ttc"),
    include_bytes!("../../fonts/noto-cjk/NotoSansCJK-Bold.ttc"),
    include_bytes!("../../fonts/noto-cjk/NotoSerifCJK-Regular.ttc"),
    include_bytes!("../../fonts/noto-cjk/NotoSerifCJK-Bold.ttc"),
];

/// The Noto files of the scripts that are shaped (docs/adr/0077):
/// Devanagari, Bengali and Naskh Arabic, Regular and Bold.
pub(crate) const SHAPED_FILES: [&str; 6] = [
    "NotoSansDevanagari-Regular.ttf",
    "NotoSansDevanagari-Bold.ttf",
    "NotoSansBengali-Regular.ttf",
    "NotoSansBengali-Bold.ttf",
    "NotoNaskhArabic-Regular.ttf",
    "NotoNaskhArabic-Bold.ttf",
];

static SHAPED_BYTES: [&[u8]; 6] = [
    include_bytes!("../../fonts/noto/NotoSansDevanagari-Regular.ttf"),
    include_bytes!("../../fonts/noto/NotoSansDevanagari-Bold.ttf"),
    include_bytes!("../../fonts/noto/NotoSansBengali-Regular.ttf"),
    include_bytes!("../../fonts/noto/NotoSansBengali-Bold.ttf"),
    include_bytes!("../../fonts/noto/NotoNaskhArabic-Regular.ttf"),
    include_bytes!("../../fonts/noto/NotoNaskhArabic-Bold.ttf"),
];

/// A TrueType substitute that docs/adr/0077 looks glyphs up in by
/// Unicode: a Liberation file, or a Noto file of a shaped script.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum FaceChoice {
    Simple(SimpleChoice),
    /// The index into [`SHAPED_FILES`].
    Shaped(usize),
}

impl FaceChoice {
    pub(crate) fn file_name(self) -> &'static str {
        match self {
            Self::Simple(choice) => choice.file_name(),
            Self::Shaped(index) => SHAPED_FILES[index],
        }
    }

    /// The face of the file, read once per process.
    pub(crate) fn face(self) -> Result<&'static Face> {
        static FACES: [OnceLock<Result<Face>>; 18] = [const { OnceLock::new() }; 18];
        let (slot, data) = match self {
            Self::Simple(SimpleChoice(index)) => (index, SIMPLE_BYTES[index]),
            Self::Shaped(index) => (12 + index, SHAPED_BYTES[index]),
        };
        FACES[slot]
            .get_or_init(|| Face::new(data))
            .as_ref()
            .map_err(Clone::clone)
    }
}

/// The Noto file of a shaped script: bold as the CJK substitutes are
/// (docs/adr/0077).
pub(crate) fn choose_shaped(script: usize, base_font: &[u8], d: &Descriptor) -> FaceChoice {
    FaceChoice::Shaped(2 * script + usize::from(is_heavy_cjk(without_subset(base_font), d)))
}

/// The region of Noto CJK of a `Lang` (docs/adr/0077): the index into
/// the regions jp, kr, sc, tc, hk.
pub(crate) fn region_of_lang(lang: Option<&[u8]>) -> usize {
    let lower: Vec<u8> = lang.unwrap_or_default().to_ascii_lowercase();
    let mut parts = lower.split(|&b| b == b'-');
    let first = parts.next().unwrap_or_default();
    let rest: Vec<&[u8]> = parts.collect();
    let has = |word: &[u8]| rest.contains(&word);
    match first {
        b"ja" => 0,
        b"ko" => 1,
        b"zh" if has(b"hk") || has(b"mo") => 4,
        b"zh" if has(b"hant") || has(b"tw") => 3,
        b"zh" => 2,
        _ => 0,
    }
}

/// The region of an ordering of the Adobe character collections, by the
/// rule of docs/adr/0067.
pub(crate) fn region_of_ordering(ordering: &[u8], cmap: Option<&[u8]>) -> Option<usize> {
    match ORDERINGS.iter().position(|&o| o == ordering)? {
        3 if cmap.is_some_and(|name| name.starts_with(b"HKscs")) => Some(4),
        region => Some(region),
    }
}

/// The prefix of a subset, `ABCDEF+`, taken off a name.
pub(crate) fn without_subset(name: &[u8]) -> &[u8] {
    match name.split_at_checked(7) {
        Some((prefix, rest))
            if prefix[6] == b'+' && prefix[..6].iter().all(u8::is_ascii_uppercase) =>
        {
            rest
        }
        _ => name,
    }
}

fn contains(name: &[u8], word: &[u8]) -> bool {
    !word.is_empty() && name.windows(word.len()).any(|w| w == word)
}

/// The standard 14 fonts (ISO 32000-1 9.6.2.2).
pub(crate) fn is_standard(base_font: &[u8]) -> bool {
    matches!(
        base_font,
        b"Times-Roman"
            | b"Times-Bold"
            | b"Times-Italic"
            | b"Times-BoldItalic"
            | b"Helvetica"
            | b"Helvetica-Bold"
            | b"Helvetica-Oblique"
            | b"Helvetica-BoldOblique"
            | b"Courier"
            | b"Courier-Bold"
            | b"Courier-Oblique"
            | b"Courier-BoldOblique"
            | b"Symbol"
            | b"ZapfDingbats"
    )
}

/// The name of a font without the subset prefix and without the style
/// from `,` or `-` on.
pub(crate) fn family(base_font: &[u8]) -> &[u8] {
    let name = without_subset(base_font);
    let end = name
        .iter()
        .position(|&b| b == b',' || b == b'-')
        .unwrap_or(name.len());
    &name[..end]
}

/// The Liberation substitute of a simple font.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct SimpleChoice(usize);

impl SimpleChoice {
    pub(crate) fn file_name(self) -> &'static str {
        SIMPLE_FILES[self.0]
    }

    /// The substitute, read once per process.
    pub(crate) fn font(self) -> Result<Arc<TrueType>> {
        static FONTS: [OnceLock<Result<Arc<TrueType>>>; 12] = [const { OnceLock::new() }; 12];
        FONTS[self.0]
            .get_or_init(|| {
                TrueType::parse_at(FontBytes::Static(SIMPLE_BYTES[self.0]), 0).map(Arc::new)
            })
            .clone()
    }
}

/// Whether `FontWeight` is 600 or more.
fn heavy(d: &Descriptor) -> bool {
    Fixed::from_int(600).is_ok_and(|bold| d.weight.is_some_and(|w| w >= bold))
}

fn is_bold(name: &[u8], d: &Descriptor) -> bool {
    contains(name, b"Bold") || heavy(d)
}

/// Whether a name or a font descriptor asks for the bold substitute, by
/// the rule of the CJK substitutes.
fn is_heavy_cjk(name: &[u8], d: &Descriptor) -> bool {
    holds(name, ("Bold", b"")) || heavy_w(name) || heavy(d)
}

/// The substitute of a simple font: by the name in the table, else by the
/// flags; bold and italic by the name and the font descriptor.
pub(crate) fn choose_simple(base_font: &[u8], d: &Descriptor) -> SimpleChoice {
    let name = without_subset(base_font);
    let family = match family(base_font) {
        b"Times" | b"TimesNewRoman" | b"TimesNewRomanPS" | b"TimesNewRomanPSMT" => 0,
        b"Helvetica" | b"Arial" | b"ArialMT" => 1,
        b"Courier" | b"CourierNew" | b"CourierNewPS" | b"CourierNewPSMT" => 2,
        _ if d.flags & FIXED_PITCH != 0 => 2,
        _ if d.flags & SERIF != 0 => 0,
        _ => 1,
    };
    SimpleChoice(4 * family + usize::from(is_bold(name, d)) + 2 * usize::from(is_italic(name, d)))
}

fn is_italic(name: &[u8], d: &Descriptor) -> bool {
    contains(name, b"Italic")
        || contains(name, b"Oblique")
        || d.italic_angle != Fixed::ZERO
        || d.flags & ITALIC != 0
}

/// The style that a simple font asks of a system font: bold and italic
/// as the Liberation substitutes, fixed pitch by `FixedPitch`
/// (docs/adr/0078).
pub(crate) fn simple_wish(base_font: &[u8], d: &Descriptor) -> Wish {
    let name = without_subset(base_font);
    Wish {
        bold: is_bold(name, d),
        italic: is_italic(name, d),
        fixed: d.flags & FIXED_PITCH != 0,
    }
}

/// The style that a CIDFont asks of a system font: bold as the CJK
/// substitutes, italic by `ItalicAngle` or `Italic`, fixed pitch by
/// `FixedPitch` (docs/adr/0078).
pub(crate) fn cid_wish(base_font: &[u8], d: &Descriptor) -> Wish {
    Wish {
        bold: is_heavy_cjk(without_subset(base_font), d),
        italic: d.italic_angle != Fixed::ZERO || d.flags & ITALIC != 0,
        fixed: d.flags & FIXED_PITCH != 0,
    }
}

/// The Liberation file of an index into [`SIMPLE_FILES`].
#[cfg(test)]
pub(crate) fn choose_simple_index(index: usize) -> SimpleChoice {
    SimpleChoice(index)
}

/// The regions of Noto CJK.
const REGIONS: [&str; 5] = ["jp", "kr", "sc", "tc", "hk"];

/// The styles of Noto CJK: the start of their PostScript names.
const STYLES: [&str; 3] = ["NotoSerifCJK", "NotoSansCJK", "NotoSansMonoCJK"];

/// A word of the table of styles: its text, and its bytes in the encoding
/// of the region, if it is not ASCII.
type Word = (&'static str, &'static [u8]);

/// The Serif words and the Sans words of each region.
fn words(region: usize) -> (&'static [Word], &'static [Word]) {
    const JP: (&[Word], &[Word]) = (
        &[
            ("Mincho", b""),
            ("Ryumin", b""),
            ("明朝", b"\x96\xbe\x92\xa9"),
        ],
        &[
            ("Gothic", b""),
            ("Maru", b""),
            ("ゴシック", b"\x83\x53\x83\x56\x83\x62\x83\x4e"),
        ],
    );
    const KR: (&[Word], &[Word]) = (
        &[
            ("Batang", b""),
            ("Myeongjo", b""),
            ("바탕", b"\xb9\xd9\xc5\xc1"),
            ("명조", b"\xb8\xed\xc1\xb6"),
        ],
        &[
            ("Dotum", b""),
            ("Gulim", b""),
            ("Gothic", b""),
            ("돋움", b"\xb5\xb8\xbf\xf2"),
            ("굴림", b"\xb1\xbc\xb8\xb2"),
            ("고딕", b"\xb0\xed\xb5\xf1"),
        ],
    );
    const SC: (&[Word], &[Word]) = (
        &[
            ("Song", b""),
            ("Sun", b""),
            ("Kai", b""),
            ("宋", b"\xcb\xce"),
            ("楷", b"\xbf\xac"),
        ],
        &[("Hei", b""), ("黑", b"\xba\xda")],
    );
    const TC: (&[Word], &[Word]) = (
        &[
            ("Ming", b""),
            ("Sung", b""),
            ("Kai", b""),
            ("明", b"\xa9\xfa"),
            ("宋", b"\xa7\xba"),
            ("楷", b"\xb7\xa2"),
        ],
        &[("Hei", b""), ("黑", b"\xb6\xc2")],
    );
    [JP, KR, SC, TC, TC][region]
}

/// Whether a name holds a word: its ASCII or UTF-8 bytes, its UTF-16BE
/// bytes, or its bytes in the encoding of the region.
fn holds(name: &[u8], (text, legacy): Word) -> bool {
    let utf16: Vec<u8> = text.encode_utf16().flat_map(u16::to_be_bytes).collect();
    contains(name, text.as_bytes()) || contains(name, &utf16) || contains(name, legacy)
}

/// Whether a name has `W` followed by decimal digits whose value is 6 or
/// more.
fn heavy_w(name: &[u8]) -> bool {
    name.iter().enumerate().any(|(at, &b)| {
        b == b'W' && {
            let digits = &name[at + 1..];
            let n = digits.iter().take_while(|d| d.is_ascii_digit()).count();
            n > 0
                && digits[..n]
                    .iter()
                    .try_fold(0u32, |v, d| {
                        v.checked_mul(10)?.checked_add(u32::from(d - b'0'))
                    })
                    .is_none_or(|v| v >= 6)
        }
    })
}

/// The Noto CJK substitute of a CIDFont.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct CjkChoice {
    region: usize,
    style: usize,
    bold: bool,
}

impl CjkChoice {
    pub(crate) fn postscript_name(self) -> String {
        let weight = if self.bold { "Bold" } else { "Regular" };
        format!("{}{}-{weight}", STYLES[self.style], REGIONS[self.region])
    }

    /// The collection that holds the font.
    fn file(self) -> usize {
        usize::from(self.style == 0) * 2 + usize::from(self.bold)
    }

    /// The name of the collection, which keys the outlines of its fonts:
    /// they share one `CFF` table.
    pub(crate) fn file_name(self) -> &'static str {
        CJK_FILES[self.file()]
    }

    fn index(self) -> usize {
        (self.region * 3 + self.style) * 2 + usize::from(self.bold)
    }

    #[cfg(test)]
    fn all() -> impl Iterator<Item = CjkChoice> {
        (0..REGIONS.len()).flat_map(|region| {
            (0..STYLES.len()).flat_map(move |style| {
                [false, true].map(|bold| CjkChoice {
                    region,
                    style,
                    bold,
                })
            })
        })
    }

    /// The table directory of the font in its collection.
    fn directory(self) -> Result<usize> {
        collection_directory(CJK_BYTES[self.file()], self.postscript_name().as_bytes())
    }

    /// The outlines of the collection, read once per process.
    pub(crate) fn cff(self) -> Result<Arc<Cff>> {
        static CFFS: [OnceLock<Result<Arc<Cff>>>; 4] = [const { OnceLock::new() }; 4];
        CFFS[self.file()]
            .get_or_init(|| {
                let (table, cff2) = sfnt_cff(CJK_BYTES[self.file()], self.directory()?)?;
                if cff2 {
                    return Err(Error::new("a CFF2 substitute"));
                }
                Cff::parse_static(table).map(Arc::new)
            })
            .clone()
    }

    /// The glyph of a Unicode value, `vert` applied in vertical writing,
    /// 0 for none (docs/adr/0077). The map is read once per process.
    pub(crate) fn unicode_glyph(self, unicode: u32, vertical: bool) -> Result<u16> {
        type Maps = (UnicodeMap<'static>, BTreeMap<u16, u16>);
        static MAPS: [OnceLock<Result<Maps>>; 30] = [const { OnceLock::new() }; 30];
        let (map, vert) = MAPS[self.index()]
            .get_or_init(|| {
                let tables = Tables::read_any(CJK_BYTES[self.file()], self.directory()?)?;
                let vert = match tables.get(b"GSUB")? {
                    Some(gsub) => vertical_substitutes(gsub)?.into_iter().collect(),
                    None => BTreeMap::new(),
                };
                Ok((UnicodeMap::read(&tables)?, vert))
            })
            .as_ref()
            .map_err(Clone::clone)?;
        let gid = map.gid(unicode);
        Ok(if vertical {
            vert.get(&gid).copied().unwrap_or(gid)
        } else {
            gid
        })
    }

    /// The glyph ID of each CID of the ordering, 0 for a CID without a
    /// glyph, in vertical writing if `vertical`; computed once per
    /// process.
    pub(crate) fn gids(self, vertical: bool) -> Result<Arc<[u16]>> {
        type Gids = OnceLock<Result<Arc<[u16]>>>;
        static GIDS: [[Gids; 2]; 30] = [const { [const { OnceLock::new() }; 2] }; 30];
        GIDS[self.index()][usize::from(vertical)]
            .get_or_init(|| {
                let data = CJK_BYTES[self.file()];
                let tables = Tables::read_any(data, self.directory()?)?;
                let unicode = UnicodeMap::read(&tables)?;
                let vert: BTreeMap<u16, u16> = match (vertical, tables.get(b"GSUB")?) {
                    (true, Some(gsub)) => vertical_substitutes(gsub)?.into_iter().collect(),
                    _ => BTreeMap::new(),
                };
                // hk is of CNS1, as tc.
                let ordering = ORDERINGS[self.region.min(3)];
                let reverse = reverse_map(ordering);
                let last = reverse.keys().next_back().copied().unwrap_or(0);
                Ok((0..=last)
                    .map(|cid| {
                        reverse
                            .get(&cid)
                            .into_iter()
                            .flatten()
                            .map(|&u| unicode.gid(u))
                            .find(|&gid| gid != 0)
                            .map_or(0, |gid| vert.get(&gid).copied().unwrap_or(gid))
                    })
                    .collect())
            })
            .clone()
    }
}

/// The orderings of the Adobe character collections, in the order of
/// [`REGIONS`] (jp, kr, sc, tc), and the Unicode CMaps of each.
const ORDERINGS: [&[u8]; 4] = [b"Japan1", b"Korea1", b"GB1", b"CNS1"];
const UNICODE_CMAPS: [&[u8]; 4] = [
    b"UniJIS-UTF16-H",
    b"UniKS-UTF16-H",
    b"UniGB-UTF16-H",
    b"UniCNS-UTF16-H",
];

/// The substitute of a CIDFont of an Adobe character collection: the
/// region by the ordering and the CMap, the style by the name and the
/// font descriptor.
pub(crate) fn choose_cjk(
    ordering: &[u8],
    cmap: Option<&[u8]>,
    base_font: &[u8],
    d: &Descriptor,
) -> Option<CjkChoice> {
    Some(cjk_of_region(
        region_of_ordering(ordering, cmap)?,
        base_font,
        d,
    ))
}

/// The Noto CJK substitute of a region, the style by the name and the
/// font descriptor (docs/adr/0067).
pub(crate) fn cjk_of_region(region: usize, base_font: &[u8], d: &Descriptor) -> CjkChoice {
    let name = without_subset(base_font);
    let (serif_words, sans_words) = words(region);
    let any = |words: &[Word]| words.iter().any(|&word| holds(name, word));
    let style = if any(serif_words) {
        0
    } else if d.flags & FIXED_PITCH != 0 || holds(name, ("Mono", b"")) {
        2
    } else if any(sans_words) {
        1
    } else if d.flags & SERIF != 0 {
        0
    } else {
        1
    };
    CjkChoice {
        region,
        style,
        bold: is_heavy_cjk(name, d),
    }
}

/// Whether a Unicode value is a CJK radical (U+2E80 to U+2FDF).
fn is_radical(u: u32) -> bool {
    (0x2e80..=0x2fdf).contains(&u)
}

/// The Unicode values of a UTF-16 code of a CMap, given as a number.
fn utf16_value(code: u64, bytes: usize) -> Option<u32> {
    match bytes {
        2 => Some(code as u32),
        4 => {
            let (high, low) = ((code >> 16) as u16, code as u16);
            char::decode_utf16([high, low]).next()?.ok().map(u32::from)
        }
        _ => None,
    }
}

/// The candidates of each CID of an ordering: the Unicode values that its
/// Unicode CMap maps to the CID, radicals last, each part in increasing
/// order. Read once per process.
fn reverse_map(ordering: &[u8]) -> &'static BTreeMap<u16, Vec<u32>> {
    static MAPS: [OnceLock<BTreeMap<u16, Vec<u32>>>; 4] = [const { OnceLock::new() }; 4];
    let index = ORDERINGS.iter().position(|&o| o == ordering).unwrap_or(0);
    MAPS[index].get_or_init(|| {
        let data = CMap::predefined_data(UNICODE_CMAPS[index]).unwrap_or_default();
        let mut map: BTreeMap<u16, Vec<u32>> = BTreeMap::new();
        let hex = |token: &[u8]| {
            let digits = token.strip_prefix(b"<")?.strip_suffix(b">")?;
            let value = u64::from_str_radix(std::str::from_utf8(digits).ok()?, 16).ok()?;
            Some((value, digits.len() / 2))
        };
        let number = |token: &[u8]| std::str::from_utf8(token).ok()?.parse::<u16>().ok();
        for line in data.split(|&b| b == b'\n') {
            let tokens: Vec<&[u8]> = line
                .split(|b| b.is_ascii_whitespace())
                .filter(|t| !t.is_empty())
                .collect();
            let (first, last, cid) = match tokens.as_slice() {
                [low, high, cid] => match (hex(low), hex(high), number(cid)) {
                    (Some(low), Some(high), Some(cid)) if low.1 == high.1 => (low, high.0, cid),
                    _ => continue,
                },
                [code, cid] => match (hex(code), number(cid)) {
                    (Some(code), Some(cid)) => (code, code.0, cid),
                    _ => continue,
                },
                _ => continue,
            };
            let (low, bytes) = first;
            for (k, code) in (low..=last).enumerate() {
                let (Some(u), Some(cid)) = (
                    utf16_value(code, bytes),
                    u16::try_from(k).ok().and_then(|k| cid.checked_add(k)),
                ) else {
                    continue;
                };
                map.entry(cid).or_default().push(u);
            }
        }
        map.values_mut().for_each(|candidates| {
            candidates.sort_unstable_by_key(|&u| (is_radical(u), u));
            candidates.dedup();
        });
        map
    })
}

/// The Unicode values of a CID of an ordering, in the order they are
/// tried.
#[cfg(test)]
pub(crate) fn cid_unicodes(ordering: &[u8], cid: u16) -> Vec<u32> {
    if !ORDERINGS.contains(&ordering) {
        return Vec::new();
    }
    reverse_map(ordering).get(&cid).cloned().unwrap_or_default()
}

/// The warning that a font is drawn with a substitute: `substituted
/// <substitute> for <BaseFont>`, the bytes of the name that are not
/// printable ASCII written as `#xx`.
pub(crate) fn warning(substitute: &str, base_font: &[u8]) -> String {
    format!("substituted {substitute} for {}", printable(base_font))
}

/// The warning that some characters of a font that is not embedded are not
/// drawn, for the substitutes have no glyph for them (docs/adr/0138).
/// `base_font` is already [`printable`].
pub(crate) fn missing_glyph_warning(base_font: &str) -> String {
    format!("no glyph for some characters of {base_font}")
}

/// A `BaseFont` in a message: the bytes that are not printable ASCII are
/// written as `#xx`.
pub(crate) fn printable(base_font: &[u8]) -> String {
    base_font
        .iter()
        .map(|&b| {
            if (0x21..=0x7e).contains(&b) {
                char::from(b).to_string()
            } else {
                format!("#{b:02X}")
            }
        })
        .collect()
}

/// Whether a character draws nothing in any font: a control, a space, or
/// a format character (docs/adr/0138).
fn is_blank(c: u32) -> bool {
    matches!(
        c,
        0x0000..=0x0020
            | 0x007f..=0x00a0
            | 0x00ad
            | 0x061c
            | 0x1680
            | 0x180e
            | 0x2000..=0x200f
            | 0x2028..=0x202f
            | 0x205f..=0x206f
            | 0x3000
            | 0xfe00..=0xfe0f
            | 0xfeff
            | 0xe0000..=0xe0fff
    )
}

/// Whether the text of a code is known, and draws nothing in any font.
pub(crate) fn is_blank_text(text: &[u32]) -> bool {
    !text.is_empty() && text.iter().all(|&c| is_blank(c))
}

/// The choice of a font of a bundled collection by its PostScript name.
#[cfg(test)]
fn by_name(postscript_name: &str) -> CjkChoice {
    CjkChoice::all()
        .find(|choice| choice.postscript_name() == postscript_name)
        .unwrap()
}

/// The bytes of the bundled collection that holds a font.
#[cfg(test)]
pub(crate) fn collection_of(postscript_name: &str) -> &'static [u8] {
    CJK_BYTES[by_name(postscript_name).file()]
}

/// The glyph of a Unicode value in a font of a bundled collection.
#[cfg(test)]
pub(crate) fn glyph_of(postscript_name: &str, unicode: u32) -> Option<u16> {
    let choice = by_name(postscript_name);
    let tables = Tables::read_any(CJK_BYTES[choice.file()], choice.directory().unwrap()).unwrap();
    Some(UnicodeMap::read(&tables).unwrap().gid(unicode)).filter(|&gid| gid != 0)
}

/// The `vert` substitute of a glyph in a font of a bundled collection.
#[cfg(test)]
pub(crate) fn vert_of(postscript_name: &str, gid: u16) -> u16 {
    let choice = by_name(postscript_name);
    let tables = Tables::read_any(CJK_BYTES[choice.file()], choice.directory().unwrap()).unwrap();
    vertical_substitutes(tables.get(b"GSUB").unwrap().unwrap())
        .unwrap()
        .into_iter()
        .find(|&(g, _)| g == gid)
        .map_or(gid, |(_, s)| s)
}

#[cfg(test)]
mod tests;

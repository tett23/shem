//! The operators of a page's content stream (docs/adr/0002).
//!
//! [`parse`] reads the operators that v0.1 interprets, checks their
//! operands, and checks where they may appear: the stack of graphics
//! states, text objects, path objects and marked content. Any other
//! operator is an error.

use crate::color::Device;
use crate::error::{Error, Result};
use crate::fixed::{Fixed, Matrix};
use crate::pdf::lexer::{Lexer, Token, hex_bytes, is_regular, is_whitespace, object_from};
use crate::pdf::{Dict, Document, Object};
use std::borrow::Cow;

/// An operator. The names of `cs`, `Tf`, `Do` and `sh` are slices of the content
/// when they have no `#` escapes, so that reading them allocates nothing
/// (docs/adr/0013).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Operator<'a> {
    Save,
    Restore,
    Concat(Matrix),
    LineWidth(Fixed),
    Flatness(Fixed),
    MoveTo(Fixed, Fixed),
    LineTo(Fixed, Fixed),
    CurveTo([Fixed; 6]),
    CurveFromCurrent([Fixed; 4]),
    CurveToRepeatedEnd([Fixed; 4]),
    ClosePath,
    Rect([Fixed; 4]),
    Fill,
    Stroke,
    CloseStroke,
    CloseFillStroke,
    CloseFillStrokeEvenOdd,
    /// `J`: 0 for butt caps, 1 for round caps (docs/adr/0025), 2 for
    /// square caps (docs/adr/0027).
    LineCap(i64),
    /// `d`: the dash array and the phase, in user space (docs/adr/0025).
    Dash(std::sync::Arc<[Fixed]>, Fixed),
    /// `j`: 0 for miter joins, 1 for round joins, 2 for bevel joins
    /// (docs/adr/0027).
    LineJoin(i64),
    /// `M`: the miter limit, 1 or more (docs/adr/0027).
    MiterLimit(Fixed),
    /// `f*`, `B`, `B*` and `n` (docs/adr/0027).
    FillEvenOdd,
    FillStroke,
    FillStrokeEvenOdd,
    EndPath,
    /// `W` and `W*`: the path that the next painting operator ends
    /// becomes the clip (docs/adr/0027).
    Clip,
    ClipEvenOdd,
    FillCmyk([Fixed; 4]),
    StrokeCmyk([Fixed; 4]),
    FillGray(Fixed),
    StrokeGray(Fixed),
    FillRgb([Fixed; 3]),
    StrokeRgb([Fixed; 3]),
    FillSpace(Cow<'a, [u8]>),
    /// `CS` (docs/adr/0027).
    StrokeSpace(Cow<'a, [u8]>),
    /// `sc` and `SC`: the components of a color in the fill or the
    /// stroke color space (docs/adr/0027).
    FillComponents(Components),
    StrokeComponents(Components),
    /// `scn` and `SCN`: the components of a color in any space but
    /// Pattern (docs/adr/0065).
    FillColor(Components),
    StrokeColor(Components),
    /// `scn` and `SCN` whose last operand is the name of a pattern of the
    /// resources, after the components of the base color of an uncolored
    /// pattern (docs/adr/0072).
    FillPattern(Cow<'a, [u8]>, Option<Components>),
    StrokePattern(Cow<'a, [u8]>, Option<Components>),
    BeginText,
    EndText,
    Font(Cow<'a, [u8]>, Fixed),
    HScale(Fixed),
    CharacterSpacing(Fixed),
    WordSpacing(Fixed),
    Leading(Fixed),
    Rise(Fixed),
    TextMatrix(Matrix),
    MoveText(Fixed, Fixed),
    MoveTextSetLeading(Fixed, Fixed),
    NextTextLine,
    RenderMode(i64),
    ShowText(Text<'a>),
    ShowTextArray(Vec<TextItem<'a>>),
    ShowTextNextLine(Text<'a>),
    ShowTextWithSpacing(Fixed, Fixed, Text<'a>),
    Do(Cow<'a, [u8]>),
    Shade(Cow<'a, [u8]>),
    BeginMarked,
    /// `BDC` with the tag `OC` and the name of an entry of the resources'
    /// `Properties`: a section of optional content (docs/adr/0074).
    BeginOptional(Cow<'a, [u8]>),
    EndMarked,
    MarkPoint,
    BeginCompat,
    EndCompat,
    /// `gs`: the name of a graphics state dictionary of the resources
    /// (docs/adr/0064).
    ExtGState(Cow<'a, [u8]>),
    /// `ri` (docs/adr/0064).
    RenderingIntent(RenderingIntent),
    /// `BI` … `ID` … `EI` (docs/adr/0068).
    InlineImage(Box<InlineImage<'a>>),
}

/// An inline image (`BI` … `ID` … `EI`): its dictionary, with the full
/// names of its keys and of the names of its color space and filters,
/// and its data (docs/adr/0068).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InlineImage<'a> {
    pub dict: Dict,
    pub data: Cow<'a, [u8]>,
}

impl InlineImage<'_> {
    fn into_owned(self) -> InlineImage<'static> {
        InlineImage {
            dict: self.dict,
            data: Cow::Owned(self.data.into_owned()),
        }
    }
}

/// The most bytes of the data of an inline image (docs/adr/0068).
pub const MAX_INLINE_IMAGE: usize = 1 << 20;

/// The number of components of the color space of an inline image.
pub type Spaces<'s> = &'s dyn Fn(&Object) -> Result<usize>;

/// The full name of an abbreviated key of an inline image (ISO 32000-2
/// Table 91).
fn full_key(k: &[u8]) -> &[u8] {
    match k {
        b"BPC" => b"BitsPerComponent",
        b"CS" => b"ColorSpace",
        b"D" => b"Decode",
        b"DP" => b"DecodeParms",
        b"F" => b"Filter",
        b"H" => b"Height",
        b"IM" => b"ImageMask",
        b"I" => b"Interpolate",
        b"W" => b"Width",
        b"L" => b"Length",
        other => other,
    }
}

/// The full name of an abbreviated color space or filter name (ISO
/// 32000-2 Table 92).
fn full_value(key: &[u8], name: &[u8]) -> Vec<u8> {
    let full: &[u8] = match (key, name) {
        (b"ColorSpace", b"G") => b"DeviceGray",
        (b"ColorSpace", b"RGB") => b"DeviceRGB",
        (b"ColorSpace", b"CMYK") => b"DeviceCMYK",
        (b"ColorSpace", b"I") => b"Indexed",
        (b"Filter", b"AHx") => b"ASCIIHexDecode",
        (b"Filter", b"A85") => b"ASCII85Decode",
        (b"Filter", b"LZW") => b"LZWDecode",
        (b"Filter", b"Fl") => b"FlateDecode",
        (b"Filter", b"RL") => b"RunLengthDecode",
        (b"Filter", b"CCF") => b"CCITTFaxDecode",
        (b"Filter", b"DCT") => b"DCTDecode",
        (_, name) => name,
    };
    full.to_vec()
}

/// A value of an inline image with the full names of its color space and
/// filters, in an array as well (the base of an Indexed space).
fn full_object(key: &[u8], value: Object) -> Object {
    match value {
        Object::Name(n) => Object::Name(full_value(key, &n)),
        Object::Array(items) if key == b"ColorSpace" || key == b"Filter" => {
            Object::Array(items.into_iter().map(|o| full_object(key, o)).collect())
        }
        other => other,
    }
}

/// The components of the color space of an inline image without the
/// resources: a device space, or an Indexed one (docs/adr/0068).
pub fn inline_components(space: &Object) -> Result<usize> {
    match space {
        Object::Name(n) => Device::from_name(n).map(|d| d.components()).ok_or_else(|| {
            Error::new(format!(
                "no color space {} in the resources",
                keyword_name(n)
            ))
        }),
        Object::Array(a) if a.first().and_then(Object::as_name) == Some(b"Indexed") => Ok(1),
        other => Err(Error::new(format!(
            "unsupported ColorSpace {} of an inline image",
            other.describe()
        ))),
    }
}

/// The components of the color space of an inline image, whose name is
/// looked up in the `ColorSpace` of `resources` (docs/adr/0068).
pub(crate) fn space_components<'d>(
    doc: &'d Document,
    resources: Option<&'d Dict>,
) -> impl Fn(&Object) -> Result<usize> + 'd {
    move |space| match space {
        Object::Name(n) if Device::from_name(n).is_none() => {
            let spaces = match resources {
                Some(r) => doc.get_dict(r, "ColorSpace")?.unwrap_or_default(),
                None => Dict::new(),
            };
            let obj = spaces.get(n.as_slice()).ok_or_else(|| {
                Error::new(format!(
                    "no color space {} in the resources",
                    keyword_name(n)
                ))
            })?;
            Ok(crate::color::ColorSpace::load(doc, obj)?.components())
        }
        Object::Array(a) if a.first().and_then(Object::as_name) != Some(b"Indexed") => {
            Ok(crate::color::ColorSpace::load(doc, space)?.components())
        }
        other => inline_components(other),
    }
}

fn malformed_inline_image() -> Error {
    Error::new("malformed inline image")
}

fn inline_too_large() -> Error {
    Error::new(format!(
        "inline image too large (over {MAX_INLINE_IMAGE} bytes)"
    ))
}

/// The length of the data of an inline image at the start of `data`
/// (docs/adr/0068): its `Length`; or the data of its first filter to the
/// end of that filter's data; or, without a filter, the bytes of its
/// samples.
fn inline_length(dict: &Dict, data: &[u8], spaces: Spaces) -> Result<usize> {
    if let Some(l) = dict.get(b"Length".as_slice()) {
        let n = l
            .as_int()
            .and_then(|n| usize::try_from(n).ok())
            .ok_or_else(|| {
                Error::new(format!(
                    "malformed Length {} of an inline image",
                    l.describe()
                ))
            })?;
        if n > MAX_INLINE_IMAGE {
            return Err(inline_too_large());
        }
        return Ok(n);
    }
    let filters = crate::pdf::filter::Filters::from_dict(dict, |o| Ok(o.clone()), true)?;
    if !filters.is_empty() {
        let limit = 2 * crate::jpeg::MAX_SAMPLES as usize;
        return filters.encoded_length(data, limit);
    }
    let int = |key: &[u8]| {
        dict.get(key)
            .and_then(Object::as_int)
            .and_then(|n| usize::try_from(n).ok())
            .filter(|&n| n > 0)
            .ok_or_else(|| {
                Error::new(format!(
                    "an inline image without a positive {}",
                    String::from_utf8_lossy(key)
                ))
            })
    };
    let (width, height) = (int(b"Width")?, int(b"Height")?);
    let (components, bits) = if dict.get(b"ImageMask".as_slice()) == Some(&Object::Bool(true)) {
        (1, 1)
    } else {
        let space = dict
            .get(b"ColorSpace".as_slice())
            .ok_or_else(|| Error::new("an inline image without ColorSpace"))?;
        (spaces(space)?, int(b"BitsPerComponent")?)
    };
    width
        .checked_mul(components)
        .and_then(|n| n.checked_mul(bits))
        .map(|n| n.div_ceil(8))
        .and_then(|row| row.checked_mul(height))
        .filter(|&n| n <= MAX_INLINE_IMAGE)
        .ok_or_else(inline_too_large)
}

/// Reads an inline image after its `BI`: the pairs of its dictionary to
/// `ID`, a white-space character, its data, and `EI` after optional
/// white space, followed by white space, a delimiter or the end
/// (docs/adr/0068).
fn inline_image<'a>(lx: &mut Lexer<'a>, at: usize, spaces: Spaces) -> Result<InlineImage<'a>> {
    let mut dict = Dict::new();
    loop {
        let Some((pos, token)) = lx.next_token()? else {
            return Err(malformed_inline_image().at_offset(at));
        };
        match token {
            Token::Keyword(b"ID") => break,
            Token::Name(key) => {
                let Some((value_at, value)) = lx.next_token()? else {
                    return Err(malformed_inline_image().at_offset(pos));
                };
                let key = full_key(&key).to_vec();
                let value = object_from(lx, value_at, value, false)?;
                let value = full_object(&key, value);
                dict.insert(key, value);
            }
            _ => return Err(malformed_inline_image().at_offset(pos)),
        }
    }
    let data = lx.data();
    let id_end = lx.position();
    if !data.get(id_end).is_some_and(|&c| is_whitespace(c)) {
        return Err(malformed_inline_image().at_offset(id_end));
    }
    let start = id_end + 1;
    let length = inline_length(&dict, &data[start..], spaces).map_err(|e| e.at_offset(start))?;
    if length > MAX_INLINE_IMAGE {
        return Err(inline_too_large().at_offset(start));
    }
    let end = start + length;
    if end > data.len() {
        return Err(malformed_inline_image().at_offset(start));
    }
    let ei = end
        + data[end..]
            .iter()
            .take_while(|&&c| is_whitespace(c))
            .count();
    let after = data.get(ei + 2).copied();
    if data.get(ei..ei + 2) != Some(b"EI") || after.is_some_and(is_regular) {
        return Err(malformed_inline_image().at_offset(ei));
    }
    lx.set_position(ei + 2);
    Ok(InlineImage {
        dict,
        data: Cow::Borrowed(&data[start..end]),
    })
}

/// A rendering intent (ISO 32000-2 8.6.5.8). Its effect is that of
/// docs/adr/0066; an unknown name is `RelativeColorimetric`
/// (docs/adr/0064).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum RenderingIntent {
    AbsoluteColorimetric,
    RelativeColorimetric,
    Saturation,
    Perceptual,
}

impl RenderingIntent {
    pub fn from_name(name: &[u8]) -> RenderingIntent {
        match name {
            b"AbsoluteColorimetric" => RenderingIntent::AbsoluteColorimetric,
            b"Saturation" => RenderingIntent::Saturation,
            b"Perceptual" => RenderingIntent::Perceptual,
            _ => RenderingIntent::RelativeColorimetric,
        }
    }
}

/// The components of `sc`, `SC`, `scn` and `SCN`: one to four numbers
/// held without an allocation (docs/adr/0013), or up to
/// [`MAX_COMPONENTS`] numbers of a DeviceN in an allocation
/// (docs/adr/0065).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Components {
    Few { count: u8, values: [Fixed; 4] },
    Many(std::sync::Arc<[Fixed]>),
}

/// The most components of a color: those of a DeviceN space of 32
/// colorants (ISO 32000-2 8.6.6.5).
pub const MAX_COMPONENTS: usize = 32;

impl Components {
    /// The components of one to [`MAX_COMPONENTS`] values.
    pub fn new(values: &[Fixed]) -> Option<Components> {
        match values.len() {
            0 => None,
            1..=4 => {
                let mut all = [Fixed::ZERO; 4];
                all[..values.len()].copy_from_slice(values);
                Some(Components::Few {
                    count: values.len() as u8,
                    values: all,
                })
            }
            5..=MAX_COMPONENTS => Some(Components::Many(values.into())),
            _ => None,
        }
    }

    pub fn as_slice(&self) -> &[Fixed] {
        match self {
            Components::Few { count, values } => &values[..usize::from(*count)],
            Components::Many(values) => values,
        }
    }
}

/// A text-showing operand. A hexadecimal string can borrow the content and
/// decode on demand (docs/adr/0014). Equality and Debug use the decoded bytes.
#[derive(Clone)]
pub enum Text<'a> {
    Hex(&'a [u8]),
    Bytes(Vec<u8>),
}

impl Text<'_> {
    pub fn bytes(&self) -> impl Iterator<Item = u8> + Clone + '_ {
        let (hex, bytes) = match self {
            Text::Hex(raw) => (Some(hex_bytes(raw)), None),
            Text::Bytes(b) => (None, Some(b.iter().copied())),
        };
        hex.into_iter().flatten().chain(bytes.into_iter().flatten())
    }
}

impl PartialEq for Text<'_> {
    fn eq(&self, other: &Self) -> bool {
        self.bytes().eq(other.bytes())
    }
}

impl Eq for Text<'_> {}

impl std::fmt::Debug for Text<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_list().entries(self.bytes()).finish()
    }
}

/// An element of the `TJ` array, in its original order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TextItem<'a> {
    Text(Text<'a>),
    Adjustment(Fixed),
}

/// An operator and the offset of its keyword in the content.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Op<'a> {
    pub offset: usize,
    pub operator: Operator<'a>,
}

fn owned_name(name: Cow<'_, [u8]>) -> Cow<'static, [u8]> {
    Cow::Owned(name.into_owned())
}

impl Text<'_> {
    fn into_owned(self) -> Text<'static> {
        match self {
            Text::Hex(raw) => Text::Bytes(hex_bytes(raw).collect()),
            Text::Bytes(bytes) => Text::Bytes(bytes),
        }
    }
}

impl Operator<'_> {
    /// The operator without borrowing the content, to be kept apart from
    /// it (docs/adr/0075).
    pub fn into_owned(self) -> Operator<'static> {
        use Operator::*;
        match self {
            Save => Save,
            Restore => Restore,
            Concat(m) => Concat(m),
            LineWidth(v) => LineWidth(v),
            Flatness(v) => Flatness(v),
            MoveTo(x, y) => MoveTo(x, y),
            LineTo(x, y) => LineTo(x, y),
            CurveTo(v) => CurveTo(v),
            CurveFromCurrent(v) => CurveFromCurrent(v),
            CurveToRepeatedEnd(v) => CurveToRepeatedEnd(v),
            ClosePath => ClosePath,
            Rect(v) => Rect(v),
            Fill => Fill,
            Stroke => Stroke,
            CloseStroke => CloseStroke,
            CloseFillStroke => CloseFillStroke,
            CloseFillStrokeEvenOdd => CloseFillStrokeEvenOdd,
            LineCap(v) => LineCap(v),
            Dash(array, phase) => Dash(array, phase),
            LineJoin(v) => LineJoin(v),
            MiterLimit(v) => MiterLimit(v),
            FillEvenOdd => FillEvenOdd,
            FillStroke => FillStroke,
            FillStrokeEvenOdd => FillStrokeEvenOdd,
            EndPath => EndPath,
            Clip => Clip,
            ClipEvenOdd => ClipEvenOdd,
            FillCmyk(v) => FillCmyk(v),
            StrokeCmyk(v) => StrokeCmyk(v),
            FillGray(v) => FillGray(v),
            StrokeGray(v) => StrokeGray(v),
            FillRgb(v) => FillRgb(v),
            StrokeRgb(v) => StrokeRgb(v),
            FillSpace(name) => FillSpace(owned_name(name)),
            StrokeSpace(name) => StrokeSpace(owned_name(name)),
            FillComponents(c) => FillComponents(c),
            StrokeComponents(c) => StrokeComponents(c),
            FillColor(v) => FillColor(v),
            StrokeColor(v) => StrokeColor(v),
            FillPattern(name, c) => FillPattern(owned_name(name), c),
            StrokePattern(name, c) => StrokePattern(owned_name(name), c),
            BeginText => BeginText,
            EndText => EndText,
            Font(name, size) => Font(owned_name(name), size),
            HScale(v) => HScale(v),
            CharacterSpacing(v) => CharacterSpacing(v),
            WordSpacing(v) => WordSpacing(v),
            Leading(v) => Leading(v),
            Rise(v) => Rise(v),
            TextMatrix(m) => TextMatrix(m),
            MoveText(x, y) => MoveText(x, y),
            MoveTextSetLeading(x, y) => MoveTextSetLeading(x, y),
            NextTextLine => NextTextLine,
            RenderMode(v) => RenderMode(v),
            ShowText(text) => ShowText(text.into_owned()),
            ShowTextArray(items) => ShowTextArray(
                items
                    .into_iter()
                    .map(|item| match item {
                        TextItem::Text(text) => TextItem::Text(text.into_owned()),
                        TextItem::Adjustment(v) => TextItem::Adjustment(v),
                    })
                    .collect(),
            ),
            ShowTextNextLine(text) => ShowTextNextLine(text.into_owned()),
            ShowTextWithSpacing(word, character, text) => {
                ShowTextWithSpacing(word, character, text.into_owned())
            }
            Do(name) => Do(owned_name(name)),
            Shade(name) => Shade(owned_name(name)),
            ExtGState(name) => ExtGState(owned_name(name)),
            RenderingIntent(intent) => RenderingIntent(intent),
            BeginMarked => BeginMarked,
            BeginOptional(name) => BeginOptional(owned_name(name)),
            EndMarked => EndMarked,
            MarkPoint => MarkPoint,
            BeginCompat => BeginCompat,
            EndCompat => EndCompat,
            InlineImage(image) => InlineImage(Box::new(image.into_owned())),
        }
    }
}

impl Op<'_> {
    /// [`Operator::into_owned`] with the offset.
    pub fn into_owned(self) -> Op<'static> {
        Op {
            offset: self.offset,
            operator: self.operator.into_owned(),
        }
    }
}

/// An operand: a number, a name or a hexadecimal string as its token, or
/// another object. Numbers are kept as their tokens, so that the operands
/// of most operators are made and dropped without an [`Object`].
#[derive(Debug)]
enum Operand<'a> {
    Int(i64),
    Real(Fixed),
    Name(Cow<'a, [u8]>),
    Hex(&'a [u8]),
    Object(Object),
}

impl<'a> Operand<'a> {
    fn number(&self) -> Option<Fixed> {
        match self {
            Operand::Int(i) => Fixed::from_int(*i).ok(),
            Operand::Real(v) => Some(*v),
            Operand::Object(o) => o.as_number().and_then(|r| r.ok()),
            Operand::Name(_) | Operand::Hex(_) => None,
        }
    }

    fn take_text(&mut self) -> Option<Text<'a>> {
        match self {
            Operand::Hex(raw) => Some(Text::Hex(raw)),
            Operand::Object(Object::String(bytes)) => Some(Text::Bytes(std::mem::take(bytes))),
            _ => None,
        }
    }
}

fn text_items(operand: &mut Operand<'_>) -> Option<Vec<TextItem<'static>>> {
    let Operand::Object(Object::Array(items)) = operand else {
        return None;
    };
    std::mem::take(items)
        .into_iter()
        .map(|item| match item {
            Object::String(bytes) => Some(TextItem::Text(Text::Bytes(bytes))),
            other => other.as_number()?.ok().map(TextItem::Adjustment),
        })
        .collect()
}

/// Where an operator is allowed (ISO 32000-1, Annex L, Figure 9).
#[derive(Clone, Copy, PartialEq, Eq)]
enum Place {
    /// The page level: cm Do BT and the start of a path.
    /// PDF 2.0 also lets q and Q appear in text objects.
    Page,
    /// The page level and text objects: the graphics and text state, colors, marked content.
    Anywhere,
    /// Text objects only: text positioning, showing, and ET.
    Text,
    /// The construction of a path: l c h, which need a current point.
    Path,
    /// The painting of a path: f S.
    Paint,
}

fn numbers<const N: usize>(operands: &[Operand]) -> Option<[Fixed; N]> {
    if operands.len() != N {
        return None;
    }
    let values: [Option<Fixed>; N] = std::array::from_fn(|i| operands[i].number());
    values
        .iter()
        .all(Option::is_some)
        .then(|| values.map(Option::unwrap))
}

/// The operator of keyword `k` with its operands, which it may take, or
/// `None` if the operands are wrong. An unknown keyword is `Err`.
fn operator<'a>(
    k: &[u8],
    operands: &mut [Operand<'a>],
) -> std::result::Result<Option<(Operator<'a>, Place)>, ()> {
    use Operator::*;
    let empty = operands.is_empty();
    let none = |op: Operator<'a>, place| Ok(empty.then_some((op, place)));
    let name = |o: &mut Operand<'a>| match o {
        Operand::Name(n) => Some(std::mem::take(n)),
        Operand::Int(_) | Operand::Real(_) | Operand::Object(_) | Operand::Hex(_) => None,
    };
    Ok(match k {
        b"q" => return none(Save, Place::Page),
        b"Q" => return none(Restore, Place::Page),
        b"cm" => numbers::<6>(operands).map(|v| (Concat(Matrix::new(v)), Place::Page)),
        b"w" => numbers::<1>(operands)
            .filter(|[v]| *v >= Fixed::ZERO)
            .map(|[v]| (LineWidth(v), Place::Anywhere)),
        b"i" => numbers::<1>(operands)
            .filter(|[v]| *v >= Fixed::ZERO && *v <= Fixed::from_raw(100i64 << 32))
            .map(|[v]| (Flatness(v), Place::Anywhere)),
        b"m" => numbers::<2>(operands).map(|[x, y]| (MoveTo(x, y), Place::Page)),
        b"l" => numbers::<2>(operands).map(|[x, y]| (LineTo(x, y), Place::Path)),
        b"c" => numbers::<6>(operands).map(|v| (CurveTo(v), Place::Path)),
        b"v" => numbers::<4>(operands).map(|v| (CurveFromCurrent(v), Place::Path)),
        b"y" => numbers::<4>(operands).map(|v| (CurveToRepeatedEnd(v), Place::Path)),
        b"h" => return none(ClosePath, Place::Path),
        b"re" => numbers::<4>(operands).map(|v| (Rect(v), Place::Page)),
        b"f" | b"F" => return none(Fill, Place::Paint),
        b"S" => return none(Stroke, Place::Paint),
        b"s" => return none(CloseStroke, Place::Paint),
        b"f*" => return none(FillEvenOdd, Place::Paint),
        b"B" => return none(FillStroke, Place::Paint),
        b"B*" => return none(FillStrokeEvenOdd, Place::Paint),
        b"b" => return none(CloseFillStroke, Place::Paint),
        b"b*" => return none(CloseFillStrokeEvenOdd, Place::Paint),
        b"n" => return none(EndPath, Place::Paint),
        b"W" => return none(Clip, Place::Path),
        b"W*" => return none(ClipEvenOdd, Place::Path),
        b"J" => match operands {
            [Operand::Int(cap)] => Some((LineCap(*cap), Place::Anywhere)),
            _ => None,
        },
        b"j" => match operands {
            [Operand::Int(join)] => Some((LineJoin(*join), Place::Anywhere)),
            _ => None,
        },
        b"M" => numbers::<1>(operands).map(|[v]| (MiterLimit(v), Place::Anywhere)),
        b"sc" => components(operands, 4).map(|c| (FillComponents(c), Place::Anywhere)),
        b"SC" => components(operands, 4).map(|c| (StrokeComponents(c), Place::Anywhere)),
        b"CS" => match operands {
            [n] => name(n).map(|n| (StrokeSpace(n), Place::Anywhere)),
            _ => None,
        },
        b"d" => match operands {
            [Operand::Object(Object::Array(array)), phase] => dash_array(array)
                .zip(phase.number())
                .and_then(|(array, phase)| {
                    (phase >= Fixed::ZERO).then_some((Dash(array, phase), Place::Anywhere))
                }),
            _ => None,
        },
        b"k" => numbers::<4>(operands).map(|v| (FillCmyk(v), Place::Anywhere)),
        b"K" => numbers::<4>(operands).map(|v| (StrokeCmyk(v), Place::Anywhere)),
        b"g" => numbers::<1>(operands).map(|[v]| (FillGray(v), Place::Anywhere)),
        b"G" => numbers::<1>(operands).map(|[v]| (StrokeGray(v), Place::Anywhere)),
        b"rg" => numbers::<3>(operands).map(|v| (FillRgb(v), Place::Anywhere)),
        b"RG" => numbers::<3>(operands).map(|v| (StrokeRgb(v), Place::Anywhere)),
        b"cs" => match operands {
            [n] => name(n).map(|n| (FillSpace(n), Place::Anywhere)),
            _ => None,
        },
        b"scn" => match operands {
            [values @ .., n @ Operand::Name(_)] => pattern_components(values)
                .and_then(|c| name(n).map(|n| (FillPattern(n, c), Place::Anywhere))),
            _ => components(operands, MAX_COMPONENTS).map(|c| (FillColor(c), Place::Anywhere)),
        },
        b"SCN" => match operands {
            [values @ .., n @ Operand::Name(_)] => pattern_components(values)
                .and_then(|c| name(n).map(|n| (StrokePattern(n, c), Place::Anywhere))),
            _ => components(operands, MAX_COMPONENTS).map(|c| (StrokeColor(c), Place::Anywhere)),
        },
        b"BT" => return none(BeginText, Place::Page),
        b"ET" => return none(EndText, Place::Text),
        b"Tf" => match operands {
            [n, size] => size
                .number()
                .and_then(|s| name(n).map(|n| (Font(n, s), Place::Anywhere))),
            _ => None,
        },
        b"Tz" => numbers::<1>(operands).map(|[v]| (HScale(v), Place::Anywhere)),
        b"Tc" => numbers::<1>(operands).map(|[v]| (CharacterSpacing(v), Place::Anywhere)),
        b"Tw" => numbers::<1>(operands).map(|[v]| (WordSpacing(v), Place::Anywhere)),
        b"TL" => numbers::<1>(operands).map(|[v]| (Leading(v), Place::Anywhere)),
        b"Ts" => numbers::<1>(operands).map(|[v]| (Rise(v), Place::Anywhere)),
        b"Tm" => numbers::<6>(operands).map(|v| (TextMatrix(Matrix::new(v)), Place::Text)),
        b"Td" => numbers::<2>(operands).map(|[x, y]| (MoveText(x, y), Place::Text)),
        b"TD" => numbers::<2>(operands).map(|[x, y]| (MoveTextSetLeading(x, y), Place::Text)),
        b"T*" => return none(NextTextLine, Place::Text),
        b"Tr" => match operands {
            [Operand::Int(mode)] => Some((RenderMode(*mode), Place::Anywhere)),
            _ => None,
        },
        b"Tj" => match operands {
            [text] => text.take_text().map(|text| (ShowText(text), Place::Text)),
            _ => None,
        },
        b"TJ" => match operands {
            [array] => text_items(array).map(|items| (ShowTextArray(items), Place::Text)),
            _ => None,
        },
        b"'" => match operands {
            [text] => text
                .take_text()
                .map(|text| (ShowTextNextLine(text), Place::Text)),
            _ => None,
        },
        b"\"" => match operands {
            [word, character, text] => {
                word.number()
                    .zip(character.number())
                    .and_then(|(word, character)| {
                        text.take_text()
                            .map(|text| (ShowTextWithSpacing(word, character, text), Place::Text))
                    })
            }
            _ => None,
        },
        b"Do" => match operands {
            [n] => name(n).map(|n| (Do(n), Place::Page)),
            _ => None,
        },
        b"sh" => match operands {
            [n] => name(n).map(|n| (Shade(n), Place::Page)),
            _ => None,
        },
        b"BDC" => match operands {
            [Operand::Name(tag), properties @ Operand::Name(_)] if tag.as_ref() == b"OC" => {
                name(properties).map(|n| (BeginOptional(n), Place::Anywhere))
            }
            [
                Operand::Name(_),
                Operand::Name(_) | Operand::Object(Object::Dict(_)),
            ] => Some((BeginMarked, Place::Anywhere)),
            _ => None,
        },
        b"BMC" => match operands {
            [Operand::Name(_)] => Some((BeginMarked, Place::Anywhere)),
            _ => None,
        },
        b"MP" => match operands {
            [Operand::Name(_)] => Some((MarkPoint, Place::Anywhere)),
            _ => None,
        },
        b"DP" => match operands {
            [
                Operand::Name(_),
                Operand::Name(_) | Operand::Object(Object::Dict(_)),
            ] => Some((MarkPoint, Place::Anywhere)),
            _ => None,
        },
        b"gs" => match operands {
            [n] => name(n).map(|n| (ExtGState(n), Place::Anywhere)),
            _ => None,
        },
        b"ri" => match operands {
            [Operand::Name(n)] => Some((
                RenderingIntent(self::RenderingIntent::from_name(n)),
                Place::Anywhere,
            )),
            _ => None,
        },
        b"EMC" => return none(EndMarked, Place::Anywhere),
        b"BX" => return none(BeginCompat, Place::Anywhere),
        b"EX" => return none(EndCompat, Place::Anywhere),
        _ => return Err(()),
    })
}

/// The components of `sc` and `SC` (docs/adr/0027) or `scn` and `SCN`
/// (docs/adr/0065): one to `most` numbers.
fn components(operands: &[Operand], most: usize) -> Option<Components> {
    if operands.is_empty() || operands.len() > most {
        return None;
    }
    let mut values = [Fixed::ZERO; MAX_COMPONENTS];
    operands
        .iter()
        .zip(values.iter_mut())
        .try_for_each(|(o, v)| o.number().map(|n| *v = n))?;
    Components::new(&values[..operands.len()])
}

/// The components before the pattern name of `scn` and `SCN`
/// (docs/adr/0072): none, or up to [`MAX_COMPONENTS`] numbers.
fn pattern_components(values: &[Operand]) -> Option<Option<Components>> {
    if values.is_empty() {
        Some(None)
    } else {
        components(values, MAX_COMPONENTS).map(Some)
    }
}

/// The dash array of `d`: numbers, none negative (docs/adr/0025).
fn dash_array(array: &[Object]) -> Option<std::sync::Arc<[Fixed]>> {
    array
        .iter()
        .map(|o| o.as_number()?.ok().filter(|v| *v >= Fixed::ZERO))
        .collect()
}

pub(crate) fn keyword_name(k: &[u8]) -> String {
    String::from_utf8_lossy(k).into_owned()
}

/// Standard content stream operators, including ones not yet implemented.
fn known_operator(k: &[u8]) -> bool {
    matches!(
        k,
        b"b" | b"B"
            | b"b*"
            | b"B*"
            | b"BDC"
            | b"BI"
            | b"BMC"
            | b"BT"
            | b"BX"
            | b"c"
            | b"cm"
            | b"CS"
            | b"cs"
            | b"d"
            | b"d0"
            | b"d1"
            | b"Do"
            | b"DP"
            | b"EI"
            | b"EMC"
            | b"ET"
            | b"EX"
            | b"f"
            | b"F"
            | b"f*"
            | b"G"
            | b"g"
            | b"gs"
            | b"h"
            | b"i"
            | b"ID"
            | b"j"
            | b"J"
            | b"K"
            | b"k"
            | b"l"
            | b"m"
            | b"M"
            | b"MP"
            | b"n"
            | b"q"
            | b"Q"
            | b"re"
            | b"RG"
            | b"rg"
            | b"ri"
            | b"s"
            | b"S"
            | b"SC"
            | b"sc"
            | b"SCN"
            | b"scn"
            | b"sh"
            | b"T*"
            | b"Tc"
            | b"Td"
            | b"TD"
            | b"Tf"
            | b"Tj"
            | b"TJ"
            | b"TL"
            | b"Tm"
            | b"Tr"
            | b"Ts"
            | b"Tw"
            | b"Tz"
            | b"v"
            | b"w"
            | b"W"
            | b"W*"
            | b"y"
            | b"'"
            | b"\""
    )
}

fn reserved_or_malformed_keyword(k: &[u8]) -> bool {
    k.first()
        .is_some_and(|b| b.is_ascii_digit() || matches!(b, b'+' | b'-' | b'.'))
        || matches!(
            k,
            b"R" | b"obj"
                | b"endobj"
                | b"stream"
                | b"endstream"
                | b"xref"
                | b"trailer"
                | b"startxref"
                | b"%%EOF"
        )
}

/// Checks the values of an operator's operands beyond their types.
fn check_values(op: &Operator) -> std::result::Result<(), String> {
    match op {
        Operator::RenderMode(m) if !(0..=7).contains(m) => Err(format!("unsupported Tr {m}")),
        Operator::LineCap(c) if !(0..=2).contains(c) => Err(format!("malformed J {c}")),
        Operator::LineJoin(j) if !(0..=2).contains(j) => Err(format!("malformed j {j}")),
        // The miter limit is 1 or more (ISO 32000-1 8.4.3.5).
        Operator::MiterLimit(m) if *m < Fixed::ONE => Err("malformed M".into()),
        // A dash array of zeros only is malformed (ISO 32000-1 8.4.3.6).
        Operator::Dash(array, _)
            if !array.is_empty() && array.iter().all(|v| *v == Fixed::ZERO) =>
        {
            Err("malformed d".into())
        }
        _ => Ok(()),
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Scope {
    Graphics,
    Text,
    Marked,
    Compatibility,
}

struct ScopeRun {
    kind: Scope,
    count: usize,
}

/// Where the interpreter is: the checks of Annex L of ISO 32000-1.
#[derive(Default)]
struct State {
    saved: usize,
    marked: usize,
    compat: usize,
    scopes: Vec<ScopeRun>,
    legacy_marked_crossing: bool,
    text_stack_allowed: bool,
    in_text: bool,
    /// A path is being built, with a current point.
    in_path: bool,
    /// The keyword of a `W` or `W*` that the next operator must end the
    /// path of (docs/adr/0027).
    clipping: Option<&'static str>,
    /// The content is the procedure of a Type3 glyph (docs/adr/0075).
    glyph: bool,
}

/// The error of a `q` without its `Q`, or a `Q` without its `q`, in the
/// procedure of a Type3 glyph (docs/adr/0075).
const UNBALANCED_GLYPH_Q: &str = "unbalanced q in a Type3 glyph";

/// Whether an operator ends a path: `f`, `f*`, `S`, `B`, `B*` or `n`.
fn ends_path(op: &Operator) -> bool {
    matches!(
        op,
        Operator::Fill
            | Operator::FillEvenOdd
            | Operator::Stroke
            | Operator::CloseStroke
            | Operator::FillStroke
            | Operator::FillStrokeEvenOdd
            | Operator::CloseFillStroke
            | Operator::CloseFillStrokeEvenOdd
            | Operator::EndPath
    )
}

impl State {
    fn open_scope(&mut self, kind: Scope) {
        if let Some(run) = self.scopes.last_mut().filter(|run| run.kind == kind) {
            run.count += 1;
        } else {
            self.scopes.push(ScopeRun { kind, count: 1 });
        }
    }

    fn close_scope(
        &mut self,
        kind: Scope,
        message: &'static str,
    ) -> std::result::Result<(), &'static str> {
        use Scope::{Graphics, Marked};
        // Grouping identical adjacent scopes lets a legacy close skip an
        // entire run of the other kind without scanning or shifting it.
        let index = match self.scopes.as_slice() {
            [.., top] if top.kind == kind => self.scopes.len() - 1,
            [.., below, top]
                if self.legacy_marked_crossing
                    && below.kind == kind
                    && matches!((kind, top.kind), (Graphics, Marked) | (Marked, Graphics)) =>
            {
                self.scopes.len() - 2
            }
            _ => return Err(message),
        };
        self.scopes[index].count -= 1;
        if self.scopes[index].count == 0 {
            self.scopes.remove(index);
            // Removing the run below the top may join two runs of the
            // same kind. Preserve the one-run representation.
            if index > 0
                && index < self.scopes.len()
                && self.scopes[index - 1].kind == self.scopes[index].kind
            {
                let top = self.scopes.remove(index);
                self.scopes[index - 1].count += top.count;
            }
        }
        Ok(())
    }

    /// Checks an operator; the name of its keyword `k` is made only for an error.
    fn check(&mut self, k: &[u8], op: &Operator, place: Place) -> std::result::Result<(), String> {
        let k = || keyword_name(k);
        if let Some(clip) = self.clipping {
            // W and W* go right before the operator that ends the path.
            if !ends_path(op) {
                return Err(format!("{} after {clip}", k()));
            }
            self.clipping = None;
        }
        if self.in_path
            && !matches!(
                op,
                Operator::MoveTo(..)
                    | Operator::LineTo(..)
                    | Operator::CurveTo(_)
                    | Operator::CurveFromCurrent(_)
                    | Operator::CurveToRepeatedEnd(_)
                    | Operator::ClosePath
                    | Operator::Rect(_)
                    | Operator::Clip
                    | Operator::ClipEvenOdd
            )
            && !ends_path(op)
        {
            return Err(format!("{} inside a path", k()));
        }
        match place {
            Place::Page
                if self.in_text
                    && !(self.text_stack_allowed
                        && matches!(op, Operator::Save | Operator::Restore)) =>
            {
                return Err(format!("{} inside a text object", k()));
            }
            Place::Text if !self.in_text => return Err(format!("{} outside a text object", k())),
            Place::Path if !self.in_path => return Err(format!("{} without a current point", k())),
            Place::Paint if self.in_text => return Err(format!("{} inside a text object", k())),
            _ => {}
        }
        match op {
            Operator::Save => {
                self.saved += 1;
                self.open_scope(Scope::Graphics);
            }
            Operator::Restore => {
                self.saved = self.saved.checked_sub(1).ok_or(if self.glyph {
                    UNBALANCED_GLYPH_Q
                } else {
                    "Q without q"
                })?;
                self.close_scope(Scope::Graphics, "Q crosses another section")?;
            }
            Operator::BeginText => {
                self.in_text = true;
                self.open_scope(Scope::Text);
            }
            Operator::EndText => {
                self.in_text = false;
                self.close_scope(Scope::Text, "ET crosses another section")?;
            }
            Operator::MoveTo(..) | Operator::Rect(_) => self.in_path = true,
            Operator::Clip => self.clipping = Some("W"),
            Operator::ClipEvenOdd => self.clipping = Some("W*"),
            op if ends_path(op) => self.in_path = false,
            Operator::BeginMarked | Operator::BeginOptional(_) => {
                self.marked += 1;
                self.open_scope(Scope::Marked);
            }
            Operator::EndMarked => {
                self.marked = self.marked.checked_sub(1).ok_or("EMC without BDC")?;
                self.close_scope(Scope::Marked, "EMC crosses another section")?;
            }
            Operator::BeginCompat => {
                self.compat += 1;
                self.open_scope(Scope::Compatibility);
            }
            Operator::EndCompat => {
                self.compat = self.compat.checked_sub(1).ok_or("EX without BX")?;
                self.close_scope(Scope::Compatibility, "EX crosses another section")?;
            }
            op => check_values(op)?,
        }
        Ok(())
    }

    fn finish(&self) -> std::result::Result<(), &'static str> {
        if self.in_path {
            Err("path not painted at the end of the content")
        } else if self.in_text {
            Err("BT not closed at the end of the content")
        } else if self.saved > 0 && self.glyph {
            Err(UNBALANCED_GLYPH_Q)
        } else if self.saved > 0 {
            Err("q not closed at the end of the content")
        } else if self.marked > 0 {
            Err("BDC not closed at the end of the content")
        } else if self.compat > 0 {
            Err("BX not closed at the end of the content")
        } else {
            Ok(())
        }
    }
}

/// Reusable scratch buffers for [`parse_into_with_scratch`] (docs/adr/0121).
#[derive(Default)]
pub(crate) struct ParseScratch {
    operands: Vec<Operand<'static>>,
    scopes: Vec<ScopeRun>,
}

fn recycle_operands<'b>(mut operands: Vec<Operand<'_>>) -> Vec<Operand<'b>> {
    operands.clear();
    operands.into_iter().map(|_| unreachable!()).collect()
}

/// Estimates the initial operator capacity for a content stream of `len` bytes.
pub(crate) fn estimated_ops(len: usize) -> usize {
    if len == 0 { 0 } else { (len / 12).max(8) }
}

/// Reads and checks the operators of a content stream.
pub fn parse(content: &[u8]) -> Result<Vec<Op<'_>>> {
    let mut ops = Vec::new();
    parse_into(content, &mut ops)?;
    Ok(ops)
}

/// [`parse`] into `ops`, which is cleared first.
pub fn parse_into<'a>(content: &'a [u8], ops: &mut Vec<Op<'a>>) -> Result<()> {
    let mut scratch = ParseScratch::default();
    parse_with(
        content,
        ops,
        None,
        None,
        &inline_components,
        None,
        &mut scratch,
    )
}

/// Reads content with the grammar for the document's effective PDF version
/// and the inline image color spaces from `spaces` (docs/adr/0068).
pub(crate) fn parse_into_with_spaces<'a>(
    content: &'a [u8],
    ops: &mut Vec<Op<'a>>,
    version: (u16, u16),
    spaces: Spaces,
) -> Result<()> {
    let mut scratch = ParseScratch::default();
    parse_into_with_scratch(content, ops, version, spaces, &mut scratch)
}

/// [`parse_into_with_spaces`] reusing `scratch` across calls (docs/adr/0121).
pub(crate) fn parse_into_with_scratch<'a>(
    content: &'a [u8],
    ops: &mut Vec<Op<'a>>,
    version: (u16, u16),
    spaces: Spaces,
    scratch: &mut ParseScratch,
) -> Result<()> {
    parse_with(content, ops, Some(version), None, spaces, None, scratch)
}

/// Reads the same operators as the drawing parser and keeps the property
/// lists of BDC keyed by the operator offsets for text extraction.
pub(crate) fn parse_text_into<'a>(
    content: &'a [u8],
    ops: &mut Vec<Op<'a>>,
    version: (u16, u16),
    spaces: Spaces,
) -> Result<std::collections::BTreeMap<usize, Object>> {
    let mut properties = std::collections::BTreeMap::new();
    let mut scratch = ParseScratch::default();
    parse_with(
        content,
        ops,
        Some(version),
        None,
        spaces,
        Some(&mut properties),
        &mut scratch,
    )?;
    Ok(properties)
}

/// The kind of a Type3 glyph: `d0` for a glyph with its own colors, `d1`
/// for a glyph painted in the fill color (docs/adr/0075).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GlyphKind {
    Colored,
    Uncolored,
}

/// Reads and checks the procedure of a Type3 glyph: `d0` or `d1` first,
/// then the operators of content outside a text object, with `q` and `Q`
/// in balance (docs/adr/0075).
pub(crate) fn parse_glyph_procedure<'a>(
    content: &'a [u8],
    version: (u16, u16),
    spaces: Spaces,
) -> Result<(GlyphKind, Vec<Op<'a>>)> {
    let mut ops = Vec::new();
    let mut kind = None;
    let mut scratch = ParseScratch::default();
    parse_with(
        content,
        &mut ops,
        Some(version),
        Some(&mut kind),
        spaces,
        None,
        &mut scratch,
    )?;
    let kind = kind.ok_or_else(|| Error::new(GLYPH_WITHOUT_D0_OR_D1).at_offset(content.len()))?;
    Ok((kind, ops))
}

const GLYPH_WITHOUT_D0_OR_D1: &str = "Type3 glyph without d0 or d1";

/// The kind of a glyph from its first operator `k`, `d0 wx wy` or `d1
/// wx wy llx lly urx ury`.
fn glyph_kind(k: &[u8], operands: &[Operand]) -> std::result::Result<GlyphKind, String> {
    match k {
        b"d0" => numbers::<2>(operands).map(|_| GlyphKind::Colored),
        b"d1" => numbers::<6>(operands).map(|_| GlyphKind::Uncolored),
        _ => return Err(GLYPH_WITHOUT_D0_OR_D1.into()),
    }
    .ok_or_else(|| format!("wrong operands of {}", keyword_name(k)))
}

/// Parses standalone or versioned content, optionally collecting the
/// Type3 glyph kind and marked-content properties.
fn parse_with<'a>(
    content: &'a [u8],
    ops: &mut Vec<Op<'a>>,
    version: Option<(u16, u16)>,
    mut glyph: Option<&mut Option<GlyphKind>>,
    spaces: Spaces,
    mut properties: Option<&mut std::collections::BTreeMap<usize, Object>>,
    scratch: &mut ParseScratch,
) -> Result<()> {
    ops.clear();
    let est = estimated_ops(content.len());
    if ops.capacity() < est {
        ops.reserve(est);
    }
    let mut lx = Lexer::new(content, 0);
    let mut operands: Vec<Operand<'a>> = recycle_operands(std::mem::take(&mut scratch.operands));
    let mut scopes = std::mem::take(&mut scratch.scopes);
    scopes.clear();
    let mut state = State {
        legacy_marked_crossing: matches!(version, Some((1, 6 | 7))),
        text_stack_allowed: version.is_some_and(|version| version >= (2, 0)),
        glyph: glyph.is_some(),
        scopes,
        ..State::default()
    };
    let result = (|| -> Result<()> {
        while let Some((at, token)) = lx.next_token()? {
            match token {
                Token::Keyword(k) if !matches!(k, b"true" | b"false" | b"null") => {
                    if let Some(kind @ None) = glyph.as_deref_mut() {
                        *kind = Some(
                            glyph_kind(k, &operands).map_err(|m| Error::new(m).at_offset(at))?,
                        );
                        operands.clear();
                        continue;
                    }
                    if k == b"BI" {
                        if !operands.is_empty() {
                            return Err(Error::new("wrong operands of BI").at_offset(at));
                        }
                        let op =
                            Operator::InlineImage(Box::new(inline_image(&mut lx, at, spaces)?));
                        state
                            .check(k, &op, Place::Page)
                            .map_err(|m| Error::new(m).at_offset(at))?;
                        ops.push(Op {
                            offset: at,
                            operator: op,
                        });
                        continue;
                    }
                    let (op, place) = match operator(k, &mut operands) {
                        Err(()) => {
                            if state.compat > 0
                                && !known_operator(k)
                                && !reserved_or_malformed_keyword(k)
                            {
                                operands.clear();
                                continue;
                            }
                            return Err(Error::new(format!(
                                "unsupported operator {}",
                                keyword_name(k)
                            ))
                            .at_offset(at));
                        }
                        Ok(None) => {
                            return Err(Error::new(format!(
                                "wrong operands of {}",
                                keyword_name(k)
                            ))
                            .at_offset(at));
                        }
                        Ok(Some(p)) => p,
                    };
                    state
                        .check(k, &op, place)
                        .map_err(|m| Error::new(m).at_offset(at))?;
                    if k == b"BDC"
                        && let Some(properties) = properties.as_deref_mut()
                    {
                        let property = match &mut operands[1] {
                            Operand::Name(name) => Object::Name(name.to_vec()),
                            Operand::Object(Object::Dict(dict)) => {
                                Object::Dict(std::mem::take(dict))
                            }
                            _ => unreachable!("the parser checked BDC"),
                        };
                        properties.insert(at, property);
                    }
                    ops.push(Op {
                        offset: at,
                        operator: op,
                    });
                    operands.clear();
                }
                Token::Int(i) => operands.push(Operand::Int(i)),
                Token::Real(v) => operands.push(Operand::Real(v)),
                Token::Name(n) => operands.push(Operand::Name(n)),
                Token::HexString(raw) => operands.push(Operand::Hex(raw)),
                token => operands.push(Operand::Object(object_from(&mut lx, at, token, false)?)),
            }
        }
        if !operands.is_empty() {
            return Err(
                Error::new("operands without an operator at the end of the content")
                    .at_offset(content.len()),
            );
        }
        state
            .finish()
            .map_err(|m| Error::new(m).at_offset(content.len()))
    })();
    scratch.operands = recycle_operands(operands);
    scratch.scopes = state.scopes;
    result
}

/// Checks that the names of `Tf`, `Do` and non-device color spaces used by
/// `cs` and `CS` are in the page's resources.
pub fn check_resources(doc: &Document, resources: &Dict, ops: &[Op]) -> Result<()> {
    let category = |key: &str| doc.get_dict(resources, key).map(Option::unwrap_or_default);
    let fonts = category("Font")?;
    let spaces = category("ColorSpace")?;
    let xobjects = category("XObject")?;
    ops.iter().try_for_each(|op| {
        let (kind, dict, name) = match &op.operator {
            Operator::Font(n, _) => ("font", &fonts, n),
            Operator::FillSpace(n) | Operator::StrokeSpace(n)
                if Device::from_name(n).is_some() || n.as_ref() == b"Pattern" =>
            {
                return Ok(());
            }
            Operator::FillSpace(n) | Operator::StrokeSpace(n) => ("color space", &spaces, n),
            Operator::Do(n) => ("XObject", &xobjects, n),
            _ => return Ok(()),
        };
        if dict.contains_key(name.as_ref()) {
            Ok(())
        } else {
            Err(
                Error::new(format!("no {kind} {} in the resources", keyword_name(name)))
                    .at_offset(op.offset),
            )
        }
    })
}

pub(crate) mod ext_gstate;

#[cfg(test)]
mod tests;

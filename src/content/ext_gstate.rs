//! The entries of a graphics state dictionary, which `gs` sets
//! (docs/adr/0064).
//!
//! The entries that an operator also sets are read as that operator's
//! operands, with its checks and its errors. The entries that only a
//! printing device uses have their types checked and change no pixel. The
//! transparency entries are read for the compositing of docs/adr/0073.
//! Other entries are skipped.

use super::{Operand, Operator, check_values, operator};
use crate::error::{Error, Result};
use crate::fixed::Fixed;
use crate::pdf::{Dict, Document, Object, Ref};
use crate::transparency::BlendMode;
use std::borrow::Cow;

/// What a graphics state dictionary sets: the operators of its entries, and
/// the font and its size of its `Font` entry.
pub struct Settings {
    pub ops: Vec<Operator<'static>>,
    pub font: Option<(Ref, Fixed)>,
    /// The black point compensation of `UseBlackPtComp`: on for `/ON`, off
    /// for `/OFF` and `/Default` (docs/adr/0066).
    pub black_point: Option<bool>,
    /// The transparency entries (docs/adr/0073).
    pub transparency: Transparency,
}

/// The transparency entries of a graphics state dictionary
/// (docs/adr/0073); none for an entry that is absent.
#[derive(Default)]
pub struct Transparency {
    /// `CA` and `ca`, clamped to 0 to 1.
    pub stroke_alpha: Option<Fixed>,
    pub fill_alpha: Option<Fixed>,
    /// `BM`: the first name of a mode that is known, else `Normal`.
    pub blend: Option<BlendMode>,
    /// `SMask`: none for `/None`, else its dictionary.
    pub soft_mask: Option<Option<Dict>>,
    /// `AIS` and `TK`.
    pub alpha_is_shape: Option<bool>,
    pub knockout_text: Option<bool>,
}

/// The entries that set what an operator sets, with its keyword.
const OPERATOR_ENTRIES: [(&str, &[u8]); 7] = [
    ("LW", b"w"),
    ("LC", b"J"),
    ("LJ", b"j"),
    ("ML", b"M"),
    ("D", b"d"),
    ("RI", b"ri"),
    ("FL", b"i"),
];

type Check = fn(&Document, &Object) -> Result<bool>;

/// The entries that only a printing device uses, with the check of their
/// types (ISO 32000-2 8.4.5, Table 57).
const DEVICE_ENTRIES: [(&str, Check); 14] = [
    ("SM", |_, o| Ok(o.as_number().is_some())),
    ("SA", |_, o| Ok(matches!(o, Object::Bool(_)))),
    ("OP", |_, o| Ok(matches!(o, Object::Bool(_)))),
    ("op", |_, o| Ok(matches!(o, Object::Bool(_)))),
    ("OPM", |_, o| Ok(matches!(o, Object::Int(_)))),
    ("BG", |doc, o| is_function(doc, o)),
    ("BG2", |doc, o| {
        Ok(is_name(o, &[b"Default"]) || is_function(doc, o)?)
    }),
    ("UCR", |doc, o| is_function(doc, o)),
    ("UCR2", |doc, o| {
        Ok(is_name(o, &[b"Default"]) || is_function(doc, o)?)
    }),
    ("TR", |doc, o| is_transfer(doc, o, &[b"Identity"])),
    ("TR2", |doc, o| {
        is_transfer(doc, o, &[b"Identity", b"Default"])
    }),
    // A halftone is a dictionary or a stream too.
    ("HT", |doc, o| {
        Ok(is_name(o, &[b"Default"]) || is_function(doc, o)?)
    }),
    ("HTO", |doc, o| match o.as_array() {
        Some(point) if point.len() == 2 => {
            all(point, |v| Ok(doc.resolve(v)?.as_number().is_some()))
        }
        _ => Ok(false),
    }),
    ("UseBlackPtComp", |_, o| {
        Ok(is_name(o, &[b"ON", b"OFF", b"Default"]))
    }),
];

fn is_name(o: &Object, names: &[&[u8]]) -> bool {
    o.as_name().is_some_and(|n| names.contains(&n))
}

/// A function is a dictionary or a stream (ISO 32000-2 7.10).
fn is_function(doc: &Document, o: &Object) -> Result<bool> {
    Ok(matches!(
        doc.resolve(o)?,
        Object::Dict(_) | Object::Stream(_)
    ))
}

/// A transfer function: a function, an array of four functions, or one of
/// the names.
fn is_transfer(doc: &Document, o: &Object, names: &[&[u8]]) -> Result<bool> {
    match o.as_array() {
        Some(array) if array.len() == 4 => all(array, |f| is_function(doc, f)),
        Some(_) => Ok(false),
        None => Ok(is_name(o, names) || is_function(doc, o)?),
    }
}

/// Whether every element passes a check that may fail.
fn all(elements: &[Object], check: impl Fn(&Object) -> Result<bool>) -> Result<bool> {
    elements
        .iter()
        .try_fold(true, |passed, e| Ok(passed && check(e)?))
}

/// The operand of a content stream that an object would be.
fn operand(o: Object) -> Operand<'static> {
    match o {
        Object::Int(i) => Operand::Int(i),
        Object::Real(v) => Operand::Real(v),
        Object::Name(n) => Operand::Name(Cow::Owned(n)),
        other => Operand::Object(other),
    }
}

fn wrong_operands(keyword: &[u8]) -> Error {
    Error::new(format!(
        "wrong operands of {}",
        String::from_utf8_lossy(keyword)
    ))
}

/// The operator that an entry sets, as if its value were the operands of
/// the operator of `keyword`: the operands of `d` are the two elements of
/// the array of `D`.
fn entry_operator(doc: &Document, keyword: &[u8], value: Object) -> Result<Operator<'static>> {
    let mut operands: Vec<Operand<'static>> = match (keyword, value) {
        (b"d", Object::Array(elements)) => elements
            .iter()
            .map(|e| doc.resolve(e).map(operand))
            .collect::<Result<_>>()?,
        (b"d", _) => return Err(wrong_operands(keyword)),
        (_, value) => vec![operand(value)],
    };
    let (op, _) = operator(keyword, &mut operands)
        .ok()
        .flatten()
        .ok_or_else(|| wrong_operands(keyword))?;
    check_values(&op).map_err(Error::new)?;
    Ok(op)
}

/// The font of `Font`: an indirect reference to a font dictionary and a size.
fn font(doc: &Document, value: &Object) -> Result<(Ref, Fixed)> {
    match value.as_array() {
        Some([Object::Ref(r), size]) => match doc.resolve(size)?.as_number() {
            Some(Ok(size)) => Ok((*r, size)),
            _ => Err(wrong_operands(b"Tf")),
        },
        _ => Err(wrong_operands(b"Tf")),
    }
}

/// Reads the entries of a graphics state dictionary (docs/adr/0064).
pub fn settings(doc: &Document, dict: &Dict) -> Result<Settings> {
    let ops = OPERATOR_ENTRIES
        .iter()
        .map(|(key, keyword)| {
            doc.get(dict, key)?
                .map(|value| entry_operator(doc, keyword, value))
                .transpose()
        })
        .filter_map(Result::transpose)
        .collect::<Result<Vec<_>>>()?;
    let font = doc
        .get(dict, "Font")?
        .map(|value| font(doc, &value))
        .transpose()?;
    DEVICE_ENTRIES
        .iter()
        .try_for_each(|(key, check)| match doc.get(dict, key)? {
            Some(value) if !check(doc, &value)? => {
                Err(Error::new(format!("malformed ExtGState {key}")))
            }
            _ => Ok(()),
        })?;
    let transparency = transparency(doc, dict)?;
    let black_point = doc
        .get(dict, "UseBlackPtComp")?
        .map(|value| value.as_name() == Some(b"ON"));
    Ok(Settings {
        ops,
        font,
        black_point,
        transparency,
    })
}

fn malformed(key: &str) -> Error {
    Error::new(format!("malformed ExtGState {key}"))
}

/// Reads the transparency entries (docs/adr/0073).
fn transparency(doc: &Document, dict: &Dict) -> Result<Transparency> {
    let alpha = |key: &str| -> Result<Option<Fixed>> {
        doc.get(dict, key)?
            .map(|value| match value.as_number() {
                Some(Ok(v)) => Ok(v.clamp(Fixed::ZERO, Fixed::ONE)),
                _ => Err(malformed(key)),
            })
            .transpose()
    };
    let flag = |key: &str| -> Result<Option<bool>> {
        doc.get(dict, key)?
            .map(|value| match value {
                Object::Bool(b) => Ok(b),
                _ => Err(malformed(key)),
            })
            .transpose()
    };
    let blend = doc
        .get(dict, "BM")?
        .map(|value| blend_mode(doc, &value))
        .transpose()?;
    let soft_mask = doc
        .get(dict, "SMask")?
        .map(|value| match doc.resolve(&value)? {
            Object::Name(n) if n == b"None" => Ok(None),
            Object::Dict(d) => Ok(Some(d)),
            _ => Err(malformed("SMask")),
        })
        .transpose()?;
    Ok(Transparency {
        stroke_alpha: alpha("CA")?,
        fill_alpha: alpha("ca")?,
        blend,
        soft_mask,
        alpha_is_shape: flag("AIS")?,
        knockout_text: flag("TK")?,
    })
}

/// The blend mode of `BM`: a name, or an array whose first known name is
/// used; an unknown name, or an array without a known one, is `Normal`
/// (ISO 32000-2 11.3.5).
fn blend_mode(doc: &Document, value: &Object) -> Result<BlendMode> {
    match value {
        Object::Name(n) => Ok(BlendMode::from_name(n).unwrap_or(BlendMode::Normal)),
        Object::Array(names) => Ok(names
            .iter()
            .find_map(|name| match doc.resolve(name).ok()? {
                Object::Name(n) => BlendMode::from_name(&n),
                _ => None,
            })
            .unwrap_or(BlendMode::Normal)),
        _ => Err(malformed("BM")),
    }
}

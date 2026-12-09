//! The scripts of Unicode text and the shaping of Devanagari, Bengali and
//! Arabic with the bundled substitutes (docs/adr/0077).
//!
//! The shaping follows the OpenType specification and the Microsoft
//! documents of the scripts, in the way that HarfBuzz reads them: the
//! table of `I10` compares the glyphs with those of `hb-shape`.

mod arabic;
mod indic;
mod layout;
mod normalize;
mod ucd;

pub(crate) use layout::{Face, Outlines, outlines_of};

use crate::error::{Error, Result};

/// The scripts that choose a substitute (docs/adr/0077).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Script {
    Devanagari,
    Bengali,
    Arabic,
    Han,
    Hiragana,
    Katakana,
    Hangul,
    Bopomofo,
    Common,
    Inherited,
    Other,
}

/// The scripts of the bits of `Script_Extensions` in [`ucd`], which are
/// also the order of preference of a character of several scripts.
const PREFERRED: [Script; 8] = [
    Script::Devanagari,
    Script::Bengali,
    Script::Arabic,
    Script::Han,
    Script::Hiragana,
    Script::Katakana,
    Script::Hangul,
    Script::Bopomofo,
];

/// The joining type of a character (`ArabicShaping.txt`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Joining {
    U,
    R,
    L,
    D,
    C,
    T,
}

/// A class of general categories: marks (`Mn`, `Mc`, `Me`); letters and
/// `Cf`, `Cn`, `Co`, `Cs`; and the rest.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Gc {
    Mark,
    Letter,
    Other,
}

/// `Indic_Syllabic_Category`, of the values of U+0900 to U+09FF.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Isc {
    Other,
    Avagraha,
    Bindu,
    CantillationMark,
    Consonant,
    ConsonantDead,
    ConsonantPlaceholder,
    Nukta,
    Number,
    SyllableModifier,
    Virama,
    Visarga,
    VowelDependent,
    VowelIndependent,
}

/// `Indic_Positional_Category`, of the values of U+0900 to U+09FF.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Ipc {
    NA,
    Bottom,
    Left,
    LeftAndRight,
    Right,
    Top,
}

/// The value of the first range of a sorted table that holds `c`.
fn find<T: Copy>(table: &[(u32, u32, T)], c: u32) -> Option<T> {
    let at = table.partition_point(|&(_, end, _)| end < c);
    table
        .get(at)
        .filter(|&&(start, _, _)| start <= c)
        .map(|&(_, _, v)| v)
}

/// `Script` of a character.
pub(crate) fn script(c: u32) -> Script {
    find(ucd::SCRIPTS, c).unwrap_or(Script::Other)
}

/// `Script_Extensions` of a character: the bits of [`PREFERRED`], bit 8
/// for another script, bit 15 for two or more values.
fn script_extensions(c: u32) -> u16 {
    find(ucd::SCRIPT_EXTENSIONS, c).unwrap_or_else(|| {
        match PREFERRED.iter().position(|&s| s == script(c)) {
            Some(k) => 1 << k,
            None => 1 << 8,
        }
    })
}

pub(crate) fn joining(c: u32) -> Joining {
    find(ucd::JOINING, c).unwrap_or(Joining::U)
}

pub(crate) fn general(c: u32) -> Gc {
    find(ucd::GENERAL, c).unwrap_or(Gc::Letter)
}

/// The canonical combining class of a character.
pub(crate) fn combining_class(c: u32) -> u8 {
    find(ucd::COMBINING, c).unwrap_or(0)
}

/// `Indic_Syllabic_Category` and `Indic_Positional_Category` of a
/// character of U+0900 to U+09FF.
pub(crate) fn indic(c: u32) -> Option<(Isc, Ipc)> {
    let k = usize::try_from(c.checked_sub(0x900)?).ok()?;
    Some((*ucd::INDIC_SYLLABIC.get(k)?, ucd::INDIC_POSITIONAL[k]))
}

/// The character that decides the script of a text (docs/adr/0077):
/// its first that is not `Common` or `Inherited`, else its first.
pub(crate) fn script_character(text: &[u32]) -> Option<u32> {
    text.iter()
        .copied()
        .find(|&c| !is_common(c))
        .or_else(|| text.first().copied())
}

/// Whether a character is `Script` `Common` or `Inherited`.
fn is_common(c: u32) -> bool {
    matches!(script(c), Script::Common | Script::Inherited)
}

/// The script of the text of a glyph (docs/adr/0077): that of its first
/// character that is not `Common` or `Inherited`; else, by
/// `Script_Extensions` of its first character, the one value, or the
/// script of the glyph before it if it is one of the values, or the first
/// of [`PREFERRED`] among the values; else `Other`.
pub(crate) fn text_script(text: &[u32], before: Option<Script>) -> Script {
    if let Some(&c) = text.iter().find(|&&c| !is_common(c)) {
        return script(c);
    }
    let Some(&first) = text.first() else {
        return Script::Other;
    };
    let bits = script_extensions(first);
    let of = |k: usize| bits & (1 << k) != 0;
    if bits & (1 << 15) == 0 {
        return (0..PREFERRED.len())
            .find(|&k| of(k))
            .map_or(Script::Other, |k| PREFERRED[k]);
    }
    let preferred = (0..PREFERRED.len()).filter(|&k| of(k));
    before
        .and_then(|b| PREFERRED.iter().position(|&s| s == b))
        .filter(|&k| of(k))
        .into_iter()
        .chain(preferred)
        .next()
        .map_or(Script::Other, |k| PREFERRED[k])
}

/// Whether the script of the text may depend on the glyph before it.
pub(crate) fn needs_context(text: &[u32]) -> bool {
    text.iter().all(|&c| is_common(c))
        && text
            .first()
            .is_some_and(|&c| script_extensions(c) & (1 << 15) != 0)
}

/// Whether a script is shaped (docs/adr/0077).
pub(crate) fn is_shaped(script: Script) -> bool {
    matches!(
        script,
        Script::Devanagari | Script::Bengali | Script::Arabic
    )
}

/// Whether text might be shaped, whatever the glyph before it.
pub(crate) fn may_be_shaped(text: &[u32]) -> bool {
    is_shaped(text_script(text, None)) || needs_context(text)
}

/// Whether a character is of the Arabic presentation forms.
pub(crate) fn is_presentation_form(c: u32) -> bool {
    (0xFB50..=0xFDFF).contains(&c) || (0xFE70..=0xFEFF).contains(&c)
}

/// The limits of the shaping of the text of one glyph (docs/adr/0077).
pub(crate) const MAX_LOOKUPS: usize = 4096;
pub(crate) const MAX_GLYPHS: usize = 64;

/// The most glyphs in the buffer while shaping, which bounds the memory
/// before the result is checked against [`MAX_GLYPHS`].
const MAX_BUFFER: usize = 4 * MAX_GLYPHS;

pub(crate) fn too_much() -> Error {
    Error::new("too much shaping for a glyph")
}

/// What the neighbours of a glyph tell its shaping.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Context {
    /// Arabic: whether the glyph joins the one before it, and the one
    /// after it, in logical order.
    pub join_before: bool,
    pub join_after: bool,
    /// Indic: whether a glyph of the script comes before it, which
    /// keeps `init` off.
    pub after_same_script: bool,
    /// Indic: whether `Ra` and `Virama` become a reph.
    pub reph: bool,
}

/// A shaped glyph: its glyph ID, where it is from the origin in font
/// units, and whether it comes from a character of the text, not only
/// from one that was added to it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Shaped {
    pub gid: u16,
    pub x: i32,
    pub y: i32,
    pub original: bool,
}

/// The text of an Indic glyph with what its neighbours add to it, and
/// how many characters were added before it (docs/adr/0077): ZWJ after a
/// half form, U+25CC before a dependent sign; and whether it is a reph.
pub(crate) fn complete_indic(
    text: &[u32],
    before: Option<&[u32]>,
    after: Option<&[u32]>,
) -> (Vec<u32>, usize, bool) {
    indic::complete(text, before, after)
}

/// Shapes the text of one glyph of a shaped script with a face, and
/// places its glyphs from the origin, the left end of the line of them
/// (docs/adr/0077). `added` characters were added before the text, and
/// any after a final Virama is a ZWJ that was added.
pub(crate) fn shape(
    face: &Face,
    text: &[u32],
    added: (usize, usize),
    script: Script,
    context: Context,
) -> Result<Vec<Shaped>> {
    shape_with_limit(face, text, added, script, context, MAX_LOOKUPS)
}

/// [`shape`] with at most `lookups` applications of lookups.
pub(crate) fn shape_with_limit(
    face: &Face,
    text: &[u32],
    added: (usize, usize),
    script: Script,
    context: Context,
    lookups: usize,
) -> Result<Vec<Shaped>> {
    if text.len() > MAX_BUFFER {
        return Err(too_much());
    }
    let mut budget = lookups;
    let glyphs = match script {
        Script::Arabic if text.iter().all(|&c| is_presentation_form(c)) => {
            arabic::presentation(face, text)
        }
        Script::Arabic => arabic::shape(face, text, added, context, &mut budget)?,
        Script::Devanagari | Script::Bengali => {
            indic::shape(face, text, added, script, context, &mut budget)?
        }
        _ => return Err(Error::new("a script that is not shaped")),
    };
    if glyphs.len() > MAX_GLYPHS {
        return Err(too_much());
    }
    Ok(glyphs)
}

#[cfg(test)]
mod tests;

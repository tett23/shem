//! `GSUB`, `GPOS` and `GDEF` (OpenType 1.9) of the bundled substitutes
//! that are shaped (docs/adr/0077): `GSUB` lookup types 1 to 6 and
//! `GPOS` types 1, 2, 4, 5, 6 and 8, with the lookup flags, applied to a
//! buffer of glyphs as HarfBuzz applies them.

use std::sync::Arc;

use super::{Gc, general, too_much};
use crate::error::{Error, Result};
use crate::font::Segment;
use crate::font::cff::Cff;
use crate::font::truetype::{FontBytes, Tables, TrueType, UnicodeMap, has_cff_outlines, sfnt_cff};

fn u16_at(d: &[u8], i: usize) -> Option<u16> {
    Some(u16::from_be_bytes([*d.get(i)?, *d.get(i + 1)?]))
}

fn i16_at(d: &[u8], i: usize) -> Option<i16> {
    u16_at(d, i).map(|v| v as i16)
}

fn u32_at(d: &[u8], i: usize) -> Option<u32> {
    Some(u32::from_be_bytes([
        *d.get(i)?,
        *d.get(i + 1)?,
        *d.get(i + 2)?,
        *d.get(i + 3)?,
    ]))
}

/// The table at the 16-bit offset at `at` of `d`, from the start of `d`.
fn sub(d: &[u8], at: usize) -> Option<&[u8]> {
    let offset = usize::from(u16_at(d, at)?);
    (offset != 0).then(|| d.get(offset..)).flatten()
}

/// The coverage index of a glyph.
fn coverage(table: &[u8], gid: u16) -> Option<u16> {
    match u16_at(table, 0)? {
        1 => {
            let count = usize::from(u16_at(table, 2)?);
            let (mut low, mut high) = (0, count);
            while low < high {
                let mid = (low + high) / 2;
                match u16_at(table, 4 + 2 * mid)?.cmp(&gid) {
                    std::cmp::Ordering::Less => low = mid + 1,
                    std::cmp::Ordering::Greater => high = mid,
                    std::cmp::Ordering::Equal => return u16::try_from(mid).ok(),
                }
            }
            None
        }
        2 => {
            let count = usize::from(u16_at(table, 2)?);
            let (mut low, mut high) = (0, count);
            while low < high {
                let mid = (low + high) / 2;
                let record = 4 + 6 * mid;
                let (start, end) = (u16_at(table, record)?, u16_at(table, record + 2)?);
                if end < gid {
                    low = mid + 1;
                } else if start > gid {
                    high = mid;
                } else {
                    return u16_at(table, record + 4)?.checked_add(gid - start);
                }
            }
            None
        }
        _ => None,
    }
}

/// The class of a glyph in a class definition table; 0 without one.
fn class(table: Option<&[u8]>, gid: u16) -> u16 {
    let Some(table) = table else { return 0 };
    let found = || -> Option<u16> {
        match u16_at(table, 0)? {
            1 => {
                let start = u16_at(table, 2)?;
                let count = u16_at(table, 4)?;
                let k = gid.checked_sub(start).filter(|&k| k < count)?;
                u16_at(table, 6 + 2 * usize::from(k))
            }
            2 => {
                let count = usize::from(u16_at(table, 2)?);
                let (mut low, mut high) = (0, count);
                while low < high {
                    let mid = (low + high) / 2;
                    let record = 4 + 6 * mid;
                    let (start, end) = (u16_at(table, record)?, u16_at(table, record + 2)?);
                    if end < gid {
                        low = mid + 1;
                    } else if start > gid {
                        high = mid;
                    } else {
                        return u16_at(table, record + 4);
                    }
                }
                None
            }
            _ => None,
        }
    };
    found().unwrap_or(0)
}

/// The glyph properties of GDEF: the class bits and the mark attachment
/// class above them.
pub(super) const BASE: u16 = 0x02;
pub(super) const LIGATURE: u16 = 0x04;
pub(super) const MARK: u16 = 0x08;

/// The lookup flags.
const IGNORE_FLAGS: u32 = 0x0E;
const USE_MARK_FILTERING_SET: u32 = 0x10;
const MARK_ATTACHMENT_TYPE: u32 = 0xFF00;
const IGNORE_MARKS: u32 = 0x08;

/// What substitutions did to a glyph.
pub(super) const SUBSTITUTED: u8 = 1;
pub(super) const LIGATED: u8 = 2;
pub(super) const MULTIPLIED: u8 = 4;

/// A face of a bundled font that is shaped: its outlines and the tables
/// of its layout.
pub(crate) struct Face {
    outlines: Outlines,
    cmap: UnicodeMap<'static>,
    gsub: Option<&'static [u8]>,
    gpos: Option<&'static [u8]>,
    gdef: Option<&'static [u8]>,
    units_per_em: u16,
    /// `hmtx`, and how many of its metrics are long.
    metrics: (&'static [u8], usize),
}

/// The outlines of a face: TrueType, or CFF in the units of 1/1000 em
/// (docs/adr/0078).
#[derive(Clone)]
pub(crate) enum Outlines {
    TrueType(Arc<TrueType>),
    Cff(Arc<Cff>),
}

/// A table of layout: `GSUB` or `GPOS`.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Table {
    Gsub,
    Gpos,
}

/// A lookup of a stage: its index, the mask of the glyphs it applies to,
/// and how it skips ZWJ and ZWNJ and holds to the syllable.
#[derive(Clone, Copy, Debug)]
pub(super) struct Lookup {
    pub index: u16,
    pub mask: u32,
    pub auto_zwj: bool,
    pub auto_zwnj: bool,
    pub per_syllable: bool,
}

/// A feature of a stage: its tag, the mask of its bit, and its flags.
#[derive(Clone, Copy, Debug)]
pub(super) struct Feature {
    pub tag: [u8; 4],
    pub mask: u32,
    pub auto_zwj: bool,
    pub auto_zwnj: bool,
    pub per_syllable: bool,
}

impl Feature {
    pub(super) const fn new(tag: &[u8; 4], bit: u32) -> Feature {
        Feature {
            tag: *tag,
            mask: 1 << bit,
            auto_zwj: true,
            auto_zwnj: true,
            per_syllable: false,
        }
    }

    /// With ZWJ not skipped (`F_MANUAL_ZWJ`).
    pub(super) const fn manual_zwj(self) -> Feature {
        Feature {
            auto_zwj: false,
            ..self
        }
    }

    /// Within the syllable (`F_PER_SYLLABLE`).
    pub(super) const fn per_syllable(self) -> Feature {
        Feature {
            per_syllable: true,
            ..self
        }
    }

    /// With ZWJ and ZWNJ not skipped (`F_MANUAL_JOINERS`), within the
    /// syllable.
    pub(super) const fn manual_joiners(self) -> Feature {
        Feature {
            auto_zwj: false,
            auto_zwnj: false,
            per_syllable: true,
            ..self
        }
    }
}

/// A glyph of the buffer.
#[derive(Clone, Debug)]
pub(super) struct Info {
    pub gid: u16,
    /// The character it is from, or the first of a ligature.
    pub c: u32,
    pub gc: Gc,
    pub mask: u32,
    pub props: u16,
    pub flags: u8,
    pub lig_id: u8,
    /// The component of a mark of a ligature, or of a glyph of a
    /// multiple substitution.
    pub lig_comp: u8,
    /// How many components a ligature has.
    pub lig_comps: u8,
    pub syllable: u8,
    /// The Indic category and position (`hb-ot-shaper-indic`).
    pub cat: u8,
    pub pos: u8,
    /// Whether it comes from a character of the text.
    pub original: bool,
    /// The combining class, as HarfBuzz modifies it.
    pub ccc: u8,
}

impl Info {
    pub(super) fn new(c: u32, original: bool) -> Info {
        Info {
            gid: 0,
            c,
            gc: general(c),
            mask: 0,
            props: 0,
            flags: 0,
            lig_id: 0,
            lig_comp: 0,
            lig_comps: 1,
            syllable: 0,
            cat: 0,
            pos: 0,
            original,
            ccc: 0,
        }
    }

    pub(super) fn is_mark(&self) -> bool {
        self.props & MARK != 0
    }

    fn is_base(&self) -> bool {
        self.props & BASE != 0
    }

    pub(super) fn ligated(&self) -> bool {
        self.flags & LIGATED != 0
    }

    pub(super) fn multiplied(&self) -> bool {
        self.flags & MULTIPLIED != 0
    }

    pub(super) fn substituted(&self) -> bool {
        self.flags & SUBSTITUTED != 0
    }

    /// Whether it is a default ignorable character that no lookup
    /// substituted.
    pub(super) fn is_ignorable(&self) -> bool {
        is_default_ignorable(self.c) && !self.substituted()
    }

    fn is_hidden(&self) -> bool {
        matches!(self.c, 0x034F | 0x180B..=0x180F | 0xE0020..=0xE007F)
    }

    fn num_comps(&self) -> u8 {
        if self.lig_id != 0 && self.lig_comp == 0 {
            self.lig_comps
        } else {
            1
        }
    }
}

/// The default ignorable characters, as HarfBuzz lists them.
pub(super) fn is_default_ignorable(c: u32) -> bool {
    matches!(
        c,
        0x00AD
            | 0x034F
            | 0x061C
            | 0x115F..=0x1160
            | 0x17B4..=0x17B5
            | 0x180B..=0x180F
            | 0x200B..=0x200F
            | 0x202A..=0x202E
            | 0x2060..=0x206F
            | 0x3164
            | 0xFE00..=0xFE0F
            | 0xFEFF
            | 0xFFA0
            | 0xFFF0..=0xFFF8
            | 0x1BCA0..=0x1BCA3
            | 0x1D173..=0x1D17A
            | 0xE0000..=0xE0FFF
    )
}

/// A position of a glyph: its advance and offset, in font units, and the
/// glyph it is attached to.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Pos {
    pub x_advance: i32,
    pub x_offset: i32,
    pub y_offset: i32,
    pub attach: Option<usize>,
}

/// The outlines of the font at `directory`: TrueType, or CFF for an
/// `OTTO` font.
pub(crate) fn outlines_of(data: &'static [u8], directory: usize) -> Result<Outlines> {
    Ok(if has_cff_outlines(data, directory) {
        let (table, cff2) = sfnt_cff(data, directory)?;
        Outlines::Cff(Arc::new(if cff2 {
            Cff::parse_cff2(table)?
        } else {
            Cff::parse_static(table)?
        }))
    } else {
        Outlines::TrueType(Arc::new(TrueType::parse_at(
            FontBytes::Static(data),
            directory,
        )?))
    })
}

impl Face {
    /// The face of a bundled TrueType font.
    pub(crate) fn new(data: &'static [u8]) -> Result<Face> {
        let tables = Tables::read_any(data, 0)?;
        let cmap = UnicodeMap::read(&tables)?;
        Self::with_cmap(&tables, cmap, outlines_of(data, 0)?)
    }

    /// The face of the font at `directory` of a system font, with its
    /// outlines and its Unicode `cmap` of docs/adr/0078.
    pub(crate) fn system(
        data: &'static [u8],
        directory: usize,
        outlines: Outlines,
    ) -> Result<Face> {
        let tables = Tables::read_any(data, directory)?;
        let cmap = UnicodeMap::read_system(tables.required(b"cmap")?)
            .ok_or_else(|| Error::new("a font without a Unicode cmap"))?;
        Self::with_cmap(&tables, cmap, outlines)
    }

    fn with_cmap(
        tables: &Tables<'static>,
        cmap: UnicodeMap<'static>,
        outlines: Outlines,
    ) -> Result<Face> {
        let (gsub, gpos, gdef) = (
            tables.get(b"GSUB")?,
            tables.get(b"GPOS")?,
            tables.get(b"GDEF")?,
        );
        let units_per_em = u16_at(tables.required(b"head")?, 18)
            .filter(|&units| units != 0)
            .ok_or_else(|| Error::new("malformed TrueType font: unitsPerEm"))?;
        let long_metrics = usize::from(u16_at(tables.required(b"hhea")?, 34).unwrap_or(0));
        let metrics = (tables.required(b"hmtx")?, long_metrics);
        Ok(Face {
            outlines,
            cmap,
            gsub,
            gpos,
            gdef,
            units_per_em,
            metrics,
        })
    }

    /// The TrueType outlines of the face, if it has them.
    #[cfg(test)]
    pub(crate) fn font(&self) -> Option<&Arc<TrueType>> {
        match &self.outlines {
            Outlines::TrueType(font) => Some(font),
            Outlines::Cff(_) => None,
        }
    }

    pub(crate) fn glyph_count(&self) -> usize {
        match &self.outlines {
            Outlines::TrueType(font) => font.glyph_count(),
            Outlines::Cff(font) => font.glyph_count(),
        }
    }

    /// The outline of a glyph, in [`Face::outline_units`], into `out`.
    pub(crate) fn outline_into(&self, gid: u16, out: &mut Vec<Segment>) -> Result<()> {
        match &self.outlines {
            Outlines::TrueType(font) => {
                out.extend(font.outline(gid)?);
                Ok(())
            }
            Outlines::Cff(font) => font.outline_into(gid, out),
        }
    }

    /// The units per em of the outlines: unitsPerEm for TrueType, 1000
    /// for CFF.
    pub(crate) fn outline_units(&self) -> u16 {
        match &self.outlines {
            Outlines::TrueType(_) => self.units_per_em,
            Outlines::Cff(_) => 1000,
        }
    }

    pub(crate) fn units_per_em(&self) -> u16 {
        self.units_per_em
    }

    /// The glyph of a character, 0 if it has none.
    pub(crate) fn glyph(&self, c: u32) -> u16 {
        self.cmap.gid(c)
    }

    pub(super) fn has_glyph(&self, c: u32) -> bool {
        self.glyph(c) != 0
    }

    /// The advance width of a glyph in `hmtx`, in font units.
    pub(super) fn advance(&self, gid: u16) -> i32 {
        let (hmtx, long_metrics) = self.metrics;
        long_metrics
            .checked_sub(1)
            .and_then(|last| u16_at(hmtx, 4 * usize::from(gid).min(last)))
            .map_or(0, i32::from)
    }

    /// The GDEF properties of a glyph.
    pub(super) fn glyph_props(&self, gid: u16) -> u16 {
        let Some(gdef) = self.gdef else { return 0 };
        match class(sub(gdef, 4), gid) {
            1 => BASE,
            2 => LIGATURE,
            3 => MARK | class(sub(gdef, 10), gid) << 8,
            _ => 0,
        }
    }

    fn mark_set_covers(&self, set: u32, gid: u16) -> bool {
        let found = || -> Option<bool> {
            let gdef = self.gdef?;
            if u16_at(gdef, 2)? < 2 {
                return Some(false);
            }
            let sets = sub(gdef, 12)?;
            let count = u32::from(u16_at(sets, 2)?);
            if set >= count {
                return Some(false);
            }
            let offset = u32_at(sets, 4 + 4 * set as usize)? as usize;
            Some(coverage(sets.get(offset..)?, gid).is_some())
        };
        found().unwrap_or(false)
    }

    fn table(&self, table: Table) -> Option<&'static [u8]> {
        match table {
            Table::Gsub => self.gsub,
            Table::Gpos => self.gpos,
        }
    }

    /// The default language system of the first script of `scripts` that
    /// the table has.
    fn language_system(&self, table: Table, scripts: &[&[u8; 4]]) -> Option<&'static [u8]> {
        let data = self.table(table)?;
        let list = sub(data, 4)?;
        let count = usize::from(u16_at(list, 0)?);
        scripts.iter().find_map(|tag| {
            (0..count).find_map(|k| {
                let record = list.get(2 + 6 * k..8 + 6 * k)?;
                if &record[..4] != tag.as_slice() {
                    return None;
                }
                let script = list.get(usize::from(u16_at(record, 4)?)..)?;
                sub(script, 0)
            })
        })
    }

    /// The lookups of a feature in the default language system of the
    /// first of `scripts`.
    pub(super) fn feature_lookups(
        &self,
        table: Table,
        scripts: &[&[u8; 4]],
        tag: &[u8; 4],
    ) -> Vec<u16> {
        let found = || -> Option<Vec<u16>> {
            let data = self.table(table)?;
            let language = self.language_system(table, scripts)?;
            let features = sub(data, 6)?;
            let count = usize::from(u16_at(language, 4)?);
            let indices = (0..count).filter_map(|k| u16_at(language, 6 + 2 * k));
            let mut lookups: Vec<u16> = indices
                .filter_map(|index| {
                    let record =
                        features.get(2 + 6 * usize::from(index)..8 + 6 * usize::from(index))?;
                    if &record[..4] != tag.as_slice() {
                        return None;
                    }
                    let feature = features.get(usize::from(u16_at(record, 4)?)..)?;
                    let n = usize::from(u16_at(feature, 2)?);
                    Some(
                        (0..n)
                            .filter_map(|k| u16_at(feature, 4 + 2 * k))
                            .collect::<Vec<_>>(),
                    )
                })
                .flatten()
                .collect();
            lookups.sort_unstable();
            lookups.dedup();
            Some(lookups)
        };
        found().unwrap_or_default()
    }

    /// The lookups of the features of a stage, in the order of the lookup
    /// list; a lookup of two features takes both of their masks.
    pub(super) fn stage(
        &self,
        table: Table,
        scripts: &[&[u8; 4]],
        features: &[Feature],
    ) -> Vec<Lookup> {
        let mut lookups: Vec<Lookup> = features
            .iter()
            .flat_map(|f| {
                self.feature_lookups(table, scripts, &f.tag)
                    .into_iter()
                    .map(|index| Lookup {
                        index,
                        mask: f.mask,
                        auto_zwj: f.auto_zwj,
                        auto_zwnj: f.auto_zwnj,
                        per_syllable: f.per_syllable,
                    })
            })
            .collect();
        lookups.sort_by_key(|l| l.index);
        lookups.dedup_by(|later, kept| {
            if later.index != kept.index {
                return false;
            }
            kept.mask |= later.mask;
            kept.auto_zwj &= later.auto_zwj;
            kept.auto_zwnj &= later.auto_zwnj;
            kept.per_syllable |= later.per_syllable;
            true
        });
        lookups
    }

    /// Whether the feature has the lookups that `features` names.
    pub(super) fn has_feature(&self, table: Table, scripts: &[&[u8; 4]], tag: &[u8; 4]) -> bool {
        !self.feature_lookups(table, scripts, tag).is_empty()
    }

    /// The lookup at an index of a table: its type, flags with the mark
    /// filtering set above them, and its subtables, an extension resolved.
    fn lookup(&self, table: Table, index: u16) -> Option<(u16, u32, Vec<&'static [u8]>)> {
        let data = self.table(table)?;
        let list = sub(data, 8)?;
        if index >= u16_at(list, 0)? {
            return None;
        }
        let lookup = list.get(usize::from(u16_at(list, 2 + 2 * usize::from(index))?)..)?;
        let kind = u16_at(lookup, 0)?;
        let flag = u16_at(lookup, 2)?;
        let count = usize::from(u16_at(lookup, 4)?);
        let set = if u32::from(flag) & USE_MARK_FILTERING_SET != 0 {
            u16_at(lookup, 6 + 2 * count)?
        } else {
            0
        };
        let extension = match table {
            Table::Gsub => 7,
            Table::Gpos => 9,
        };
        let mut real = kind;
        let subtables = (0..count)
            .filter_map(|k| {
                let subtable = lookup.get(usize::from(u16_at(lookup, 6 + 2 * k)?)..)?;
                if kind == extension {
                    real = u16_at(subtable, 2)?;
                    subtable.get(u32_at(subtable, 4)? as usize..)
                } else {
                    Some(subtable)
                }
            })
            .collect();
        Some((real, u32::from(flag) | u32::from(set) << 16, subtables))
    }

    /// Whether a lookup substitutes exactly the sequence `glyphs`, with no
    /// context (HarfBuzz's `would_substitute`).
    pub(super) fn would_substitute(&self, lookups: &[u16], glyphs: &[u16]) -> bool {
        lookups.iter().any(|&index| {
            self.lookup(Table::Gsub, index)
                .is_some_and(|(kind, _, subtables)| {
                    subtables
                        .iter()
                        .any(|s| would_apply(kind, s, glyphs).unwrap_or(false))
                })
        })
    }
}

fn would_apply(kind: u16, s: &[u8], glyphs: &[u16]) -> Option<bool> {
    let first = *glyphs.first()?;
    match kind {
        1..=3 => Some(glyphs.len() == 1 && coverage(sub(s, 2)?, first).is_some()),
        4 => {
            let index = coverage(sub(s, 2)?, first)?;
            let set = s.get(usize::from(u16_at(s, 6 + 2 * usize::from(index))?)..)?;
            let count = usize::from(u16_at(set, 0)?);
            Some((0..count).any(|k| {
                let ligature = || -> Option<bool> {
                    let lig = set.get(usize::from(u16_at(set, 2 + 2 * k)?)..)?;
                    let n = usize::from(u16_at(lig, 2)?);
                    Some(
                        n == glyphs.len()
                            && (1..n).all(|j| u16_at(lig, 2 + 2 * j) == Some(glyphs[j])),
                    )
                };
                ligature().unwrap_or(false)
            }))
        }
        5 | 6 => context_would_apply(kind == 6, s, glyphs),
        _ => Some(false),
    }
}

fn context_would_apply(chain: bool, s: &[u8], glyphs: &[u16]) -> Option<bool> {
    let first = glyphs[0];
    let format = u16_at(s, 0)?;
    match format {
        1 | 2 => {
            let index = coverage(sub(s, 2)?, first)?;
            let (input_classes, sets_at) = match (chain, format) {
                (false, 1) => (None, 4),
                (false, _) => (Some(sub(s, 4)?), 6),
                (true, 1) => (None, 4),
                (true, _) => (Some(sub(s, 6)?), 10),
            };
            let set_index = match input_classes {
                Some(classes) => class(Some(classes), first),
                None => index,
            };
            let set = sub(s, sets_at + 2 + 2 * usize::from(set_index))?;
            let count = usize::from(u16_at(set, 0)?);
            let matches = |value: u16, gid: u16| match input_classes {
                Some(classes) => class(Some(classes), gid) == value,
                None => value == gid,
            };
            Some((0..count).any(|k| {
                let rule = || -> Option<bool> {
                    let rule = sub(set, 2 + 2 * k)?;
                    let (backtrack, input_at) = if chain {
                        (u16_at(rule, 0)?, 2 + 2 * usize::from(u16_at(rule, 0)?))
                    } else {
                        (0, 0)
                    };
                    let n = usize::from(u16_at(rule, input_at)?);
                    let lookahead = if chain {
                        u16_at(rule, input_at + 2 * n)?
                    } else {
                        0
                    };
                    Some(
                        backtrack == 0
                            && lookahead == 0
                            && n == glyphs.len()
                            && (1..n).all(|j| {
                                u16_at(rule, input_at + 2 * j)
                                    .is_some_and(|v| matches(v, glyphs[j]))
                            }),
                    )
                };
                rule().unwrap_or(false)
            }))
        }
        3 => {
            let (backtrack, input_at) = if chain {
                (u16_at(s, 2)?, 4 + 2 * usize::from(u16_at(s, 2)?))
            } else {
                (0, 2)
            };
            let n = usize::from(u16_at(s, input_at)?);
            let coverages_at = if chain { input_at + 2 } else { 6 };
            let lookahead = if chain {
                u16_at(s, input_at + 2 + 2 * n)?
            } else {
                0
            };
            Some(
                backtrack == 0
                    && lookahead == 0
                    && n == glyphs.len()
                    && (0..n).all(|j| {
                        sub(s, coverages_at + 2 * j)
                            .and_then(|c| coverage(c, glyphs[j]))
                            .is_some()
                    }),
            )
        }
        _ => Some(false),
    }
}

/// How a glyph of the buffer meets a step of matching.
#[derive(PartialEq, Eq)]
enum Step {
    Match,
    NotMatch,
    Skip,
}

/// The positions of the input of a matched rule, and its lookup records:
/// the sequence index and the lookup index.
type Rule = (Vec<usize>, Vec<(u16, u16)>);

/// What a value of a rule is compared with: the glyph, its class, or a
/// coverage table.
#[derive(Clone, Copy)]
enum Matcher<'a> {
    Glyph,
    Class(Option<&'a [u8]>),
    Coverage,
}

impl Matcher<'_> {
    fn matches(self, value: u16, gid: u16, base: &[u8]) -> bool {
        match self {
            Matcher::Glyph => value == gid,
            Matcher::Class(classes) => class(classes, gid) == value,
            Matcher::Coverage => base
                .get(usize::from(value)..)
                .and_then(|table| coverage(table, gid))
                .is_some(),
        }
    }
}

/// The application of the lookups of one table to a buffer.
pub(super) struct Apply<'f, 'b> {
    face: &'f Face,
    table: Table,
    pub buffer: &'b mut Vec<Info>,
    pub positions: Vec<Pos>,
    budget: &'b mut usize,
    max_glyphs: usize,
    next_lig_id: u8,
    // The lookup being applied.
    mask: u32,
    props: u32,
    auto_zwj: bool,
    auto_zwnj: bool,
    per_syllable: bool,
    depth: usize,
}

impl<'f, 'b> Apply<'f, 'b> {
    pub(super) fn new(
        face: &'f Face,
        table: Table,
        buffer: &'b mut Vec<Info>,
        budget: &'b mut usize,
        max_glyphs: usize,
    ) -> Self {
        let positions = match table {
            Table::Gsub => Vec::new(),
            Table::Gpos => buffer
                .iter()
                .map(|info| Pos {
                    x_advance: face.advance(info.gid),
                    ..Pos::default()
                })
                .collect(),
        };
        Apply {
            face,
            table,
            buffer,
            positions,
            budget,
            max_glyphs,
            next_lig_id: 1,
            mask: 0,
            props: 0,
            auto_zwj: true,
            auto_zwnj: true,
            per_syllable: false,
            depth: 0,
        }
    }

    /// Counts one application of a lookup against the budget.
    fn spend(&mut self) -> Result<()> {
        *self.budget = self.budget.checked_sub(1).ok_or_else(too_much)?;
        Ok(())
    }

    fn check_length(&self) -> Result<()> {
        if self.buffer.len() > self.max_glyphs {
            return Err(too_much());
        }
        Ok(())
    }

    /// Whether a glyph is not skipped by lookup flags `props`.
    fn check_property(&self, info: &Info, props: u32) -> bool {
        let glyph = u32::from(info.props);
        if glyph & props & IGNORE_FLAGS != 0 {
            return false;
        }
        if glyph & u32::from(MARK) != 0 {
            if props & USE_MARK_FILTERING_SET != 0 {
                return self.face.mark_set_covers(props >> 16, info.gid);
            }
            if props & MARK_ATTACHMENT_TYPE != 0 {
                return props & MARK_ATTACHMENT_TYPE == glyph & MARK_ATTACHMENT_TYPE;
            }
        }
        true
    }

    /// How the glyph at `i` meets a step of matching: `matcher` is None
    /// for any glyph; `context` for backtrack and lookahead.
    fn step(
        &self,
        i: usize,
        props: u32,
        context: bool,
        syllable: u8,
        matcher: Option<&dyn Fn(u16) -> bool>,
    ) -> Step {
        let info = &self.buffer[i];
        let gpos = self.table == Table::Gpos;
        if !self.check_property(info, props) {
            return Step::Skip;
        }
        let ignore_zwnj = gpos || (context && self.auto_zwnj);
        let ignore_zwj = gpos || self.auto_zwj;
        let maybe_skip = info.is_ignorable()
            && (ignore_zwnj || info.c != 0x200C)
            && (ignore_zwj || info.c != 0x200D)
            && (gpos || !info.is_hidden());
        let mask = if context { u32::MAX } else { self.mask };
        let may_match = if info.mask & mask == 0
            || (self.per_syllable && syllable != 0 && syllable != info.syllable)
        {
            Some(false)
        } else {
            matcher.map(|m| m(info.gid))
        };
        match may_match {
            Some(true) => Step::Match,
            None if !maybe_skip => Step::Match,
            _ if !maybe_skip => Step::NotMatch,
            _ => Step::Skip,
        }
    }

    /// The next glyph after `from` that matches, forward or backward.
    fn next(
        &self,
        from: usize,
        forward: bool,
        props: u32,
        context: bool,
        syllable: u8,
        matcher: Option<&dyn Fn(u16) -> bool>,
    ) -> Option<usize> {
        let mut i = from;
        loop {
            i = if forward {
                Some(i + 1).filter(|&i| i < self.buffer.len())?
            } else {
                i.checked_sub(1)?
            };
            match self.step(i, props, context, syllable, matcher) {
                Step::Match => return Some(i),
                Step::NotMatch => return None,
                Step::Skip => {}
            }
        }
    }

    /// Applies the lookups of a stage, each to the whole buffer.
    pub(super) fn apply_stage(&mut self, lookups: &[Lookup]) -> Result<()> {
        lookups.iter().try_for_each(|l| self.apply_lookup(l))
    }

    fn apply_lookup(&mut self, l: &Lookup) -> Result<()> {
        let Some((kind, props, subtables)) = self.face.lookup(self.table, l.index) else {
            return Ok(());
        };
        self.mask = l.mask;
        self.auto_zwj = l.auto_zwj;
        self.auto_zwnj = l.auto_zwnj;
        self.per_syllable = l.per_syllable;
        let mut i = 0;
        while i < self.buffer.len() {
            let info = &self.buffer[i];
            let applied = if info.mask & l.mask != 0 && self.check_property(info, props) {
                self.props = props;
                self.apply_at(kind, &subtables, i)?
            } else {
                None
            };
            i = applied.unwrap_or(i + 1);
        }
        Ok(())
    }

    /// Applies the subtables of a lookup at `i`: the first that applies.
    /// Gives where the next glyph to look at is.
    fn apply_at(&mut self, kind: u16, subtables: &[&[u8]], i: usize) -> Result<Option<usize>> {
        for s in subtables {
            let applied = match (self.table, kind) {
                (Table::Gsub, 1) => self.single(s, i),
                (Table::Gsub, 2) => self.multiple(s, i)?,
                (Table::Gsub, 3) => self.alternate(s, i),
                (Table::Gsub, 4) => self.ligature(s, i)?,
                (Table::Gsub, 5) => self.context(s, i, false)?,
                (Table::Gsub, 6) | (Table::Gpos, 8) => self.context(s, i, true)?,
                (Table::Gpos, 1) => self.single_pos(s, i),
                (Table::Gpos, 2) => self.pair_pos(s, i),
                (Table::Gpos, 4) => self.mark_base(s, i),
                (Table::Gpos, 5) => self.mark_ligature(s, i),
                (Table::Gpos, 6) => self.mark_mark(s, i),
                _ => None,
            };
            if applied.is_some() {
                self.spend()?;
                return Ok(applied);
            }
        }
        Ok(None)
    }

    fn set_glyph(&mut self, i: usize, gid: u16, flags: u8) {
        let props = self.face.glyph_props(gid);
        let info = &mut self.buffer[i];
        info.gid = gid;
        info.props = props;
        info.flags = (info.flags | SUBSTITUTED | flags)
            & !(if flags & LIGATED != 0 { MULTIPLIED } else { 0 });
    }

    fn single(&mut self, s: &[u8], i: usize) -> Option<usize> {
        let gid = self.buffer[i].gid;
        let index = coverage(sub(s, 2)?, gid)?;
        let to = match u16_at(s, 0)? {
            1 => gid.wrapping_add(u16_at(s, 4)?),
            2 => u16_at(s, 6 + 2 * usize::from(index))?,
            _ => return None,
        };
        self.set_glyph(i, to, 0);
        Some(i + 1)
    }

    fn alternate(&mut self, s: &[u8], i: usize) -> Option<usize> {
        let index = coverage(sub(s, 2)?, self.buffer[i].gid)?;
        let set = sub(s, 6 + 2 * usize::from(index))?;
        if u16_at(set, 0)? == 0 {
            return None;
        }
        let to = u16_at(set, 2)?;
        self.set_glyph(i, to, 0);
        Some(i + 1)
    }

    fn multiple(&mut self, s: &[u8], i: usize) -> Result<Option<usize>> {
        let found = || -> Option<Vec<u16>> {
            let index = coverage(sub(s, 2)?, self.buffer[i].gid)?;
            let sequence = sub(s, 6 + 2 * usize::from(index))?;
            let n = usize::from(u16_at(sequence, 0)?);
            (0..n).map(|k| u16_at(sequence, 2 + 2 * k)).collect()
        };
        let Some(glyphs) = found() else {
            return Ok(None);
        };
        match glyphs.as_slice() {
            [one] => {
                self.set_glyph(i, *one, 0);
                return Ok(Some(i + 1));
            }
            [] => {
                self.buffer.remove(i);
                return Ok(Some(i));
            }
            _ => {}
        }
        let template = self.buffer[i].clone();
        let lig_id = template.lig_id;
        let n = glyphs.len();
        let new: Vec<Info> = glyphs
            .into_iter()
            .enumerate()
            .map(|(k, gid)| {
                let mut info = template.clone();
                info.gid = gid;
                info.props = self.face.glyph_props(gid);
                info.flags |= SUBSTITUTED | MULTIPLIED;
                if lig_id == 0 {
                    info.lig_comp = k as u8;
                }
                info
            })
            .collect();
        self.buffer.splice(i..=i, new);
        self.check_length()?;
        Ok(Some(i + n))
    }

    /// Matches the rest of an input sequence after `i`: `values` are the
    /// values of the glyphs after the first. Gives their positions.
    fn match_input(
        &self,
        i: usize,
        values: &[u16],
        matcher: Matcher,
        base: &[u8],
    ) -> Option<Vec<usize>> {
        let syllable = self.buffer[i].syllable;
        let (first_id, first_comp) = (self.buffer[i].lig_id, self.buffer[i].lig_comp);
        let mut positions = vec![i];
        for &value in values {
            let m = |gid: u16| matcher.matches(value, gid, base);
            let at = self.next(
                *positions.last()?,
                true,
                self.props,
                false,
                syllable,
                Some(&m),
            )?;
            let (id, comp) = (self.buffer[at].lig_id, self.buffer[at].lig_comp);
            if first_id != 0 && first_comp != 0 {
                if first_id != id || first_comp != comp {
                    return None;
                }
            } else if id != 0 && comp != 0 && id != first_id {
                return None;
            }
            positions.push(at);
        }
        Some(positions)
    }

    fn ligature(&mut self, s: &[u8], i: usize) -> Result<Option<usize>> {
        let found = || -> Option<(u16, Vec<usize>)> {
            let index = coverage(sub(s, 2)?, self.buffer[i].gid)?;
            let set = sub(s, 6 + 2 * usize::from(index))?;
            let count = usize::from(u16_at(set, 0)?);
            (0..count).find_map(|k| {
                let lig = sub(set, 2 + 2 * k)?;
                let n = usize::from(u16_at(lig, 2)?);
                let values: Vec<u16> = (1..n)
                    .map(|j| u16_at(lig, 2 + 2 * j))
                    .collect::<Option<_>>()?;
                let positions = self.match_input(i, &values, Matcher::Glyph, s)?;
                Some((u16_at(lig, 0)?, positions))
            })
        };
        let Some((gid, positions)) = found() else {
            return Ok(None);
        };
        Ok(Some(self.ligate(gid, &positions)))
    }

    /// Replaces the glyphs at `positions` with a ligature at the first,
    /// and gives the place after the last.
    fn ligate(&mut self, gid: u16, positions: &[usize]) -> usize {
        let first = positions[0];
        let rest = &positions[1..];
        let is_base_ligature = self.buffer[first].is_base();
        let is_mark_ligature = self.buffer[first].is_mark();
        let all_marks = rest.iter().all(|&p| self.buffer[p].is_mark());
        let is_ligature = !(all_marks && (is_base_ligature || is_mark_ligature));
        let is_mark_ligature = all_marks && is_mark_ligature;
        let total: u8 = positions
            .iter()
            .map(|&p| self.buffer[p].num_comps())
            .fold(0u8, u8::saturating_add);
        let lig_id = if is_ligature {
            let id = self.next_lig_id;
            self.next_lig_id = self.next_lig_id % 7 + 1;
            id
        } else {
            0
        };
        let mut last_lig_id = self.buffer[first].lig_id;
        let mut last_num = self.buffer[first].num_comps();
        let mut so_far = last_num;
        let original = positions.iter().any(|&p| self.buffer[p].original);
        {
            let info = &mut self.buffer[first];
            if is_ligature {
                info.lig_id = lig_id;
                info.lig_comp = 0;
                info.lig_comps = total;
                if info.gc == Gc::Mark {
                    info.gc = Gc::Letter;
                }
            }
            info.original = original;
        }
        self.set_glyph(first, gid, LIGATED);
        // The glyphs between the components stay, after the ligature; a
        // mark among them takes the component it follows.
        let mut prev = first;
        for &p in rest {
            for between in prev + 1..p {
                if is_ligature {
                    let info = &mut self.buffer[between];
                    let this = match info.lig_comp {
                        0 => last_num,
                        comp => comp,
                    };
                    info.lig_id = lig_id;
                    info.lig_comp = so_far - last_num + this.min(last_num);
                }
            }
            last_lig_id = self.buffer[p].lig_id;
            last_num = self.buffer[p].num_comps();
            so_far = so_far.saturating_add(last_num);
            prev = p;
        }
        let last = prev;
        if !is_mark_ligature && last_lig_id != 0 {
            for k in last + 1..self.buffer.len() {
                let info = &mut self.buffer[k];
                if info.lig_id != last_lig_id || info.lig_comp == 0 {
                    break;
                }
                info.lig_id = lig_id;
                info.lig_comp = so_far - last_num + info.lig_comp.min(last_num);
            }
        }
        let removed = rest.len();
        rest.iter().rev().for_each(|&p| {
            self.buffer.remove(p);
        });
        last + 1 - removed
    }

    /// A context or chaining context subtable.
    fn context(&mut self, s: &[u8], i: usize, chain: bool) -> Result<Option<usize>> {
        let Some((positions, records)) = self.match_context(s, i, chain) else {
            return Ok(None);
        };
        self.apply_records(positions, &records).map(Some)
    }

    /// The positions of the input of the first rule of a context subtable
    /// that matches at `i`, and its lookup records.
    fn match_context(&self, s: &[u8], i: usize, chain: bool) -> Option<Rule> {
        let gid = self.buffer[i].gid;
        let format = u16_at(s, 0)?;
        let records = |at: usize, n: usize| -> Option<Vec<(u16, u16)>> {
            (0..n)
                .map(|k| Some((u16_at(s, at + 4 * k)?, u16_at(s, at + 2 + 4 * k)?)))
                .collect()
        };
        match format {
            1 | 2 => {
                let index = coverage(sub(s, 2)?, gid)?;
                let (classes, sets_at) = match (chain, format) {
                    (_, 1) => ([None, None, None], 4),
                    (false, _) => {
                        let c = sub(s, 4);
                        ([c, c, c], 6)
                    }
                    (true, _) => ([sub(s, 4), sub(s, 6), sub(s, 8)], 10),
                };
                let set_index = if format == 1 {
                    index
                } else {
                    class(classes[1], gid)
                };
                if set_index >= u16_at(s, sets_at)? {
                    return None;
                }
                let set = sub(s, sets_at + 2 + 2 * usize::from(set_index))?;
                let count = usize::from(u16_at(set, 0)?);
                let matcher = |k: usize| {
                    if format == 1 {
                        Matcher::Glyph
                    } else {
                        Matcher::Class(classes[k])
                    }
                };
                (0..count).find_map(|k| {
                    let rule = sub(set, 2 + 2 * k)?;
                    let read = |at: usize, n: usize| -> Option<Vec<u16>> {
                        (0..n).map(|j| u16_at(rule, at + 2 * j)).collect()
                    };
                    let (backtrack, input_at) = if chain {
                        let n = usize::from(u16_at(rule, 0)?);
                        (read(2, n)?, 2 + 2 * n)
                    } else {
                        (Vec::new(), 0)
                    };
                    let n = usize::from(u16_at(rule, input_at)?);
                    let (input, lookahead, records_at) = if chain {
                        let input = read(input_at + 2, n.checked_sub(1)?)?;
                        let la_at = input_at + 2 * n;
                        let m = usize::from(u16_at(rule, la_at)?);
                        (input, read(la_at + 2, m)?, la_at + 2 + 2 * m)
                    } else {
                        let count = usize::from(u16_at(rule, 2)?);
                        let _ = count;
                        (read(4, n.checked_sub(1)?)?, Vec::new(), 4 + 2 * (n - 1))
                    };
                    let record_count = if chain {
                        usize::from(u16_at(rule, records_at)?)
                    } else {
                        usize::from(u16_at(rule, 2)?)
                    };
                    let records_start = if chain { records_at + 2 } else { records_at };
                    let positions = self.match_input(i, &input, matcher(1), s)?;
                    self.match_around(
                        i,
                        *positions.last()?,
                        &backtrack,
                        &lookahead,
                        matcher(0),
                        matcher(2),
                        s,
                    )?;
                    let records: Vec<(u16, u16)> = (0..record_count)
                        .map(|k| {
                            Some((
                                u16_at(rule, records_start + 4 * k)?,
                                u16_at(rule, records_start + 2 + 4 * k)?,
                            ))
                        })
                        .collect::<Option<_>>()?;
                    Some((positions, records))
                })
            }
            3 => {
                if chain {
                    let nb = usize::from(u16_at(s, 2)?);
                    let backtrack: Vec<u16> = (0..nb)
                        .map(|k| u16_at(s, 4 + 2 * k))
                        .collect::<Option<_>>()?;
                    let input_at = 4 + 2 * nb;
                    let ni = usize::from(u16_at(s, input_at)?);
                    let input: Vec<u16> = (0..ni)
                        .map(|k| u16_at(s, input_at + 2 + 2 * k))
                        .collect::<Option<_>>()?;
                    let la_at = input_at + 2 + 2 * ni;
                    let nl = usize::from(u16_at(s, la_at)?);
                    let lookahead: Vec<u16> = (0..nl)
                        .map(|k| u16_at(s, la_at + 2 + 2 * k))
                        .collect::<Option<_>>()?;
                    let records_at = la_at + 2 + 2 * nl;
                    let first = s.get(usize::from(*input.first()?)..)?;
                    coverage(first, gid)?;
                    let positions = self.match_input(i, &input[1..], Matcher::Coverage, s)?;
                    self.match_around(
                        i,
                        *positions.last()?,
                        &backtrack,
                        &lookahead,
                        Matcher::Coverage,
                        Matcher::Coverage,
                        s,
                    )?;
                    let n = usize::from(u16_at(s, records_at)?);
                    Some((positions, records(records_at + 2, n)?))
                } else {
                    let n = usize::from(u16_at(s, 2)?);
                    let m = usize::from(u16_at(s, 4)?);
                    let input: Vec<u16> = (0..n)
                        .map(|k| u16_at(s, 6 + 2 * k))
                        .collect::<Option<_>>()?;
                    let first = s.get(usize::from(*input.first()?)..)?;
                    coverage(first, gid)?;
                    let positions = self.match_input(i, &input[1..], Matcher::Coverage, s)?;
                    Some((positions, records(6 + 2 * n, m)?))
                }
            }
            _ => None,
        }
    }

    /// Matches the backtrack before `first` and the lookahead after
    /// `last`.
    #[allow(clippy::too_many_arguments)]
    fn match_around(
        &self,
        first: usize,
        last: usize,
        backtrack: &[u16],
        lookahead: &[u16],
        back: Matcher,
        ahead: Matcher,
        base: &[u8],
    ) -> Option<()> {
        let syllable = self.buffer[first].syllable;
        let mut at = first;
        for &value in backtrack {
            let m = |gid: u16| back.matches(value, gid, base);
            at = self.next(at, false, self.props, true, syllable, Some(&m))?;
        }
        let mut at = last;
        for &value in lookahead {
            let m = |gid: u16| ahead.matches(value, gid, base);
            at = self.next(at, true, self.props, true, 0, Some(&m))?;
        }
        Some(())
    }

    /// Applies the lookups of the records of a matched context, and gives
    /// the place after the match (HarfBuzz's `apply_lookup`).
    fn apply_records(
        &mut self,
        mut positions: Vec<usize>,
        records: &[(u16, u16)],
    ) -> Result<usize> {
        let mut end = *positions.last().expect("a match has a glyph") as isize + 1;
        if self.depth >= 64 {
            return Ok(end as usize);
        }
        for &(sequence, lookup) in records {
            let idx = usize::from(sequence);
            let count = positions.len();
            if idx >= count {
                continue;
            }
            let at = positions[idx];
            if at >= self.buffer.len() {
                continue;
            }
            let before = self.buffer.len() as isize;
            if !self.recurse(lookup, at)? {
                continue;
            }
            let mut delta = self.buffer.len() as isize - before;
            if delta == 0 {
                continue;
            }
            end += delta;
            if end < at as isize {
                delta += at as isize - end;
                end = at as isize;
            }
            let mut next = idx + 1;
            if delta < 0 {
                delta = delta.max(next as isize - count as isize);
                next = (next as isize - delta) as usize;
            }
            let tail: Vec<usize> = positions[next..].to_vec();
            let new_next = (next as isize + delta) as usize;
            positions.truncate(next.min(new_next));
            while positions.len() < new_next {
                let last = *positions.last().expect("the recursed glyph");
                positions.push(last + 1);
            }
            positions.extend(tail.into_iter().map(|p| (p as isize + delta) as usize));
        }
        Ok(end.max(0) as usize)
    }

    /// Applies a lookup at one glyph, in a context.
    fn recurse(&mut self, index: u16, at: usize) -> Result<bool> {
        let Some((kind, props, subtables)) = self.face.lookup(self.table, index) else {
            return Ok(false);
        };
        let saved = self.props;
        self.props = props;
        self.depth += 1;
        let applied = self.apply_at(kind, &subtables, at);
        self.depth -= 1;
        self.props = saved;
        Ok(applied?.is_some())
    }

    /// Adds a value record to the position of a glyph.
    fn value(&mut self, base: &[u8], at: usize, format: u16, i: usize) {
        let mut offset = at;
        let mut field = |bit: u16| -> Option<i32> {
            if format & bit == 0 {
                return None;
            }
            let v = i16_at(base, offset);
            offset += 2;
            v.map(i32::from)
        };
        let x_placement = field(1);
        let y_placement = field(2);
        let x_advance = field(4);
        let pos = &mut self.positions[i];
        pos.x_offset += x_placement.unwrap_or(0);
        pos.y_offset += y_placement.unwrap_or(0);
        pos.x_advance += x_advance.unwrap_or(0);
    }

    fn single_pos(&mut self, s: &[u8], i: usize) -> Option<usize> {
        let index = coverage(sub(s, 2)?, self.buffer[i].gid)?;
        let format = u16_at(s, 4)?;
        let at = match u16_at(s, 0)? {
            1 => 6,
            2 => 8 + usize::from(index) * value_size(format),
            _ => return None,
        };
        self.value(s, at, format, i);
        Some(i + 1)
    }

    fn pair_pos(&mut self, s: &[u8], i: usize) -> Option<usize> {
        let index = coverage(sub(s, 2)?, self.buffer[i].gid)?;
        let (f1, f2) = (u16_at(s, 4)?, u16_at(s, 6)?);
        let (size1, size2) = (value_size(f1), value_size(f2));
        let second = self.next(i, true, self.props, false, 0, None)?;
        let gid2 = self.buffer[second].gid;
        let (table, at) = match u16_at(s, 0)? {
            1 => {
                let set = sub(s, 10 + 2 * usize::from(index))?;
                let count = usize::from(u16_at(set, 0)?);
                let record = 2 + 2 + size1 + size2;
                let (mut low, mut high) = (0, count);
                let mut found = None;
                while low < high {
                    let mid = (low + high) / 2;
                    let g = u16_at(set, 2 + mid * record)?;
                    match g.cmp(&gid2) {
                        std::cmp::Ordering::Less => low = mid + 1,
                        std::cmp::Ordering::Greater => high = mid,
                        std::cmp::Ordering::Equal => {
                            found = Some(2 + mid * record + 2);
                            break;
                        }
                    }
                }
                (set, found?)
            }
            2 => {
                let c1 = class(sub(s, 8), self.buffer[i].gid);
                let c2 = class(sub(s, 10), gid2);
                let (n1, n2) = (u16_at(s, 12)?, u16_at(s, 14)?);
                if c1 >= n1 || c2 >= n2 {
                    return None;
                }
                let record = size1 + size2;
                (
                    s,
                    16 + (usize::from(c1) * usize::from(n2) + usize::from(c2)) * record,
                )
            }
            _ => return None,
        };
        self.value(table, at, f1, i);
        self.value(table, at + size1, f2, second);
        Some(if f2 != 0 { second + 1 } else { second })
    }

    /// The anchor of a table: its x and y in font units.
    fn anchor(table: &[u8]) -> Option<(i32, i32)> {
        Some((i32::from(i16_at(table, 2)?), i32::from(i16_at(table, 4)?)))
    }

    /// Attaches the mark at `i` to the glyph at `base` by the anchors of
    /// the mark array and of the base.
    fn attach(
        &mut self,
        mark_array: &[u8],
        mark_index: u16,
        base_anchor: &dyn Fn(u16) -> Option<(i32, i32)>,
        i: usize,
        base: usize,
    ) -> Option<usize> {
        let record = 2 + 4 * usize::from(mark_index);
        let mark_class = u16_at(mark_array, record)?;
        let mark = Self::anchor(sub(mark_array, record + 2)?)?;
        let (bx, by) = base_anchor(mark_class)?;
        let pos = &mut self.positions[i];
        pos.x_offset = bx - mark.0;
        pos.y_offset = by - mark.1;
        pos.attach = Some(base);
        Some(i + 1)
    }

    /// The glyph before `i` that is not a mark.
    fn base_before(&self, i: usize) -> Option<usize> {
        self.next(i, false, IGNORE_MARKS, false, 0, None)
    }

    fn mark_base(&mut self, s: &[u8], i: usize) -> Option<usize> {
        let mark_index = coverage(sub(s, 2)?, self.buffer[i].gid)?;
        let base = self.base_before(i)?;
        let base_index = coverage(sub(s, 4)?, self.buffer[base].gid)?;
        let classes = usize::from(u16_at(s, 6)?);
        let base_array = sub(s, 10)?;
        let row = 2 + 2 * classes * usize::from(base_index);
        let anchor = |mark_class: u16| -> Option<(i32, i32)> {
            if usize::from(mark_class) >= classes {
                return None;
            }
            Self::anchor(sub(base_array, row + 2 * usize::from(mark_class))?)
        };
        self.attach(sub(s, 8)?, mark_index, &anchor, i, base)
    }

    fn mark_ligature(&mut self, s: &[u8], i: usize) -> Option<usize> {
        let mark_index = coverage(sub(s, 2)?, self.buffer[i].gid)?;
        let base = self.base_before(i)?;
        let lig_index = coverage(sub(s, 4)?, self.buffer[base].gid)?;
        let classes = usize::from(u16_at(s, 6)?);
        let attach = sub(sub(s, 10)?, 2 + 2 * usize::from(lig_index))?;
        let components = usize::from(u16_at(attach, 0)?);
        if components == 0 {
            return None;
        }
        let (mark_id, mark_comp) = (self.buffer[i].lig_id, usize::from(self.buffer[i].lig_comp));
        let lig_id = self.buffer[base].lig_id;
        let component = if lig_id != 0 && lig_id == mark_id && mark_comp > 0 {
            components.min(mark_comp) - 1
        } else {
            components - 1
        };
        let row = 2 + 2 * classes * component;
        let anchor = |mark_class: u16| -> Option<(i32, i32)> {
            if usize::from(mark_class) >= classes {
                return None;
            }
            Self::anchor(sub(attach, row + 2 * usize::from(mark_class))?)
        };
        self.attach(sub(s, 8)?, mark_index, &anchor, i, base)
    }

    fn mark_mark(&mut self, s: &[u8], i: usize) -> Option<usize> {
        let mark_index = coverage(sub(s, 2)?, self.buffer[i].gid)?;
        let props = self.props & !IGNORE_FLAGS;
        let j = self.next(i, false, props, false, 0, None)?;
        if !self.buffer[j].is_mark() {
            return None;
        }
        let (id1, id2) = (self.buffer[i].lig_id, self.buffer[j].lig_id);
        let (comp1, comp2) = (self.buffer[i].lig_comp, self.buffer[j].lig_comp);
        let good = if id1 == id2 {
            id1 == 0 || comp1 == comp2
        } else {
            (id1 > 0 && comp1 == 0) || (id2 > 0 && comp2 == 0)
        };
        if !good {
            return None;
        }
        let base_index = coverage(sub(s, 4)?, self.buffer[j].gid)?;
        let classes = usize::from(u16_at(s, 6)?);
        let mark2 = sub(s, 10)?;
        let row = 2 + 2 * classes * usize::from(base_index);
        let anchor = |mark_class: u16| -> Option<(i32, i32)> {
            if usize::from(mark_class) >= classes {
                return None;
            }
            Self::anchor(sub(mark2, row + 2 * usize::from(mark_class))?)
        };
        self.attach(sub(s, 8)?, mark_index, &anchor, i, j)
    }
}

/// The size of a value record of a format.
fn value_size(format: u16) -> usize {
    2 * (format & 0xFF).count_ones() as usize
}

/// Places the shaped glyphs from the left end of their line, in logical
/// order: left to right, or right to left. A default ignorable character
/// is the space glyph with no advance. With `zero_marks`, a mark has no advance (Arabic).
pub(super) fn place(
    face: &Face,
    buffer: Vec<Info>,
    positions: Vec<Pos>,
    rtl: bool,
    zero_marks: bool,
) -> Vec<super::Shaped> {
    let space = face.glyph(0x20);
    let glyphs: Vec<(Info, Pos)> = buffer
        .into_iter()
        .zip(positions)
        .map(|(mut info, mut pos)| {
            if zero_marks && info.is_mark() {
                pos.x_advance = 0;
            }
            if info.is_ignorable() {
                info.gid = space;
                pos = Pos::default();
            }
            (info, pos)
        })
        .collect();
    let total: i32 = glyphs.iter().map(|(_, p)| p.x_advance).sum();
    let mut pen = 0;
    let mut absolute: Vec<(i32, i32)> = Vec::with_capacity(glyphs.len());
    let mut out = Vec::with_capacity(glyphs.len());
    for (k, (info, pos)) in glyphs.iter().enumerate() {
        let origin = if rtl {
            total - pen - pos.x_advance
        } else {
            pen
        };
        pen += pos.x_advance;
        let (x, y) = match pos.attach.filter(|&j| j < k) {
            Some(j) => (absolute[j].0 + pos.x_offset, absolute[j].1 + pos.y_offset),
            None => (origin + pos.x_offset, pos.y_offset),
        };
        absolute.push((x, y));
        out.push((
            super::Shaped {
                gid: info.gid,
                x,
                y,
                original: info.original,
            },
            origin,
        ));
    }
    let kept: Vec<(super::Shaped, i32)> = out.into_iter().filter(|(g, _)| g.original).collect();
    let left = kept.iter().map(|&(_, origin)| origin).min().unwrap_or(0);
    kept.into_iter()
        .map(|(g, _)| super::Shaped { x: g.x - left, ..g })
        .collect()
}

//! The `vert` feature of `GSUB`: its single substitutions (lookup type 1)
//! only (docs/adr/0067).

use std::collections::BTreeMap;

use super::{bad, u16_at};
use crate::error::Result;

/// The scripts whose default language system is searched for `vert`, in
/// this order.
const SCRIPTS: [&[u8; 4]; 4] = [b"kana", b"hani", b"hang", b"DFLT"];

/// The table at `offset` from `base` in `table`.
fn at(table: &[u8], base: usize, offset: u16) -> Result<&[u8]> {
    table
        .get(base + usize::from(offset)..)
        .ok_or_else(|| bad("GSUB offset"))
}

/// The tagged records of a list: their tags and the tables they point to.
fn records(list: &[u8]) -> Result<Vec<(&[u8], &[u8])>> {
    let count = usize::from(u16_at(list, 0)?);
    (0..count)
        .map(|k| {
            let record = list
                .get(2 + 6 * k..8 + 6 * k)
                .ok_or_else(|| bad("GSUB record"))?;
            Ok((&record[..4], at(list, 0, u16_at(record, 4)?)?))
        })
        .collect()
}

/// The `n` 16-bit values from `start` of a table.
fn values(table: &[u8], start: usize, n: usize) -> Result<Vec<u16>> {
    (0..n).map(|k| u16_at(table, start + 2 * k)).collect()
}

/// The glyphs of a coverage table, in the order of their coverage index.
fn coverage(table: &[u8]) -> Result<Vec<u16>> {
    match u16_at(table, 0)? {
        1 => values(table, 4, usize::from(u16_at(table, 2)?)),
        2 => {
            let ranges = usize::from(u16_at(table, 2)?);
            let mut glyphs = Vec::new();
            for k in 0..ranges {
                let (start, end, index) = (
                    u16_at(table, 4 + 6 * k)?,
                    u16_at(table, 6 + 6 * k)?,
                    usize::from(u16_at(table, 8 + 6 * k)?),
                );
                if start > end || index != glyphs.len() {
                    return Err(bad("GSUB coverage range"));
                }
                glyphs.extend(start..=end);
            }
            Ok(glyphs)
        }
        _ => Err(bad("GSUB coverage format")),
    }
}

/// The substitutions of a single substitution subtable.
fn single(subtable: &[u8]) -> Result<Vec<(u16, u16)>> {
    let glyphs = coverage(at(subtable, 0, u16_at(subtable, 2)?)?)?;
    match u16_at(subtable, 0)? {
        1 => {
            let delta = u16_at(subtable, 4)?;
            Ok(glyphs
                .into_iter()
                .map(|glyph| (glyph, glyph.wrapping_add(delta)))
                .collect())
        }
        2 => {
            let substitutes = values(subtable, 6, usize::from(u16_at(subtable, 4)?))?;
            if substitutes.len() != glyphs.len() {
                return Err(bad("GSUB single substitution count"));
            }
            Ok(glyphs.into_iter().zip(substitutes).collect())
        }
        _ => Err(bad("GSUB single substitution format")),
    }
}

/// The substitutions of a lookup of type 1; another type substitutes
/// nothing.
fn lookup(table: &[u8]) -> Result<BTreeMap<u16, u16>> {
    if u16_at(table, 0)? != 1 {
        return Ok(BTreeMap::new());
    }
    let count = usize::from(u16_at(table, 4)?);
    let mut map = BTreeMap::new();
    for offset in values(table, 6, count)? {
        // The first subtable that covers a glyph substitutes it.
        single(at(table, 0, offset)?)?
            .into_iter()
            .for_each(|(glyph, substitute)| {
                map.entry(glyph).or_insert(substitute);
            });
    }
    Ok(map)
}

/// The `vert` substitutions of a `GSUB` table, as pairs of glyphs in
/// increasing order: the lookups of the feature, in the order of the
/// lookup list, applied one after the other.
pub(crate) fn vertical_substitutes(gsub: &[u8]) -> Result<Vec<(u16, u16)>> {
    let scripts = records(at(gsub, 0, u16_at(gsub, 4)?)?)?;
    let features = records(at(gsub, 0, u16_at(gsub, 6)?)?)?;
    let lookups = at(gsub, 0, u16_at(gsub, 8)?)?;
    let Some(language) = SCRIPTS.iter().find_map(|tag| {
        let (_, script) = scripts.iter().find(|(t, _)| t == tag)?;
        let offset = u16_at(script, 0).ok().filter(|&offset| offset != 0)?;
        Some(at(script, 0, offset))
    }) else {
        return Ok(Vec::new());
    };
    let language = language?;
    let required = u16_at(language, 2)?;
    let indices = values(language, 6, usize::from(u16_at(language, 4)?))?;
    let mut lookup_indices: Vec<u16> = std::iter::once(required)
        .filter(|&index| index != 0xffff)
        .chain(indices)
        .map(|index| {
            features
                .get(usize::from(index))
                .copied()
                .ok_or_else(|| bad("GSUB feature index"))
        })
        .collect::<Result<Vec<_>>>()?
        .into_iter()
        .filter(|(tag, _)| *tag == b"vert")
        .map(|(_, feature)| values(feature, 4, usize::from(u16_at(feature, 2)?)))
        .collect::<Result<Vec<_>>>()?
        .concat();
    lookup_indices.sort_unstable();
    lookup_indices.dedup();
    let lookup_count = usize::from(u16_at(lookups, 0)?);
    let maps = lookup_indices
        .into_iter()
        .map(|index| {
            if usize::from(index) >= lookup_count {
                return Err(bad("GSUB lookup index"));
            }
            lookup(at(
                lookups,
                0,
                u16_at(lookups, 2 + 2 * usize::from(index))?,
            )?)
        })
        .collect::<Result<Vec<_>>>()?;
    let mut glyphs: Vec<u16> = maps.iter().flat_map(|map| map.keys().copied()).collect();
    glyphs.sort_unstable();
    glyphs.dedup();
    Ok(glyphs
        .into_iter()
        .map(|glyph| {
            let substitute = maps
                .iter()
                .fold(glyph, |g, map| map.get(&g).copied().unwrap_or(g));
            (glyph, substitute)
        })
        .filter(|(glyph, substitute)| glyph != substitute)
        .collect())
}

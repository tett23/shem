//! TrueType and OpenType collections (`ttcf`): the font that a name
//! chooses (docs/adr/0067).

use super::{Tables, bad, u16_at, u32_at};
use crate::error::Result;

/// Whether a font program is a collection.
pub(crate) fn is_collection(data: &[u8]) -> bool {
    data.get(..4) == Some(b"ttcf".as_slice())
}

/// Where the table directories of the fonts of a collection are.
fn directories(data: &[u8]) -> Result<Vec<usize>> {
    let count = u32_at(data, 8)? as usize;
    if count == 0 || count > data.len().saturating_sub(12) / 4 {
        return Err(bad("collection font count"));
    }
    (0..count)
        .map(|k| u32_at(data, 12 + 4 * k).map(|offset| offset as usize))
        .collect()
}

/// The PostScript name (name ID 6) of the font at `directory`: from a
/// Windows record in UTF-16BE whose characters are ASCII, or from a
/// Macintosh record in bytes.
fn postscript_name(data: &[u8], directory: usize) -> Option<Vec<u8>> {
    let name = Tables::read_any(data, directory)
        .ok()?
        .get(b"name")
        .ok()??;
    let count = usize::from(u16_at(name, 2).ok()?);
    let strings = usize::from(u16_at(name, 4).ok()?);
    (0..count).find_map(|k| {
        let record = name.get(6 + 12 * k..6 + 12 * (k + 1))?;
        let field = |at: usize| u16_at(record, at).ok();
        if field(6)? != 6 {
            return None;
        }
        let (length, offset) = (usize::from(field(8)?), usize::from(field(10)?));
        let bytes = name.get(strings + offset..)?.get(..length)?;
        match (field(0)?, field(2)?) {
            (3, 0 | 1) => bytes
                .as_chunks::<2>()
                .0
                .iter()
                .map(|&[high, low]| (high == 0 && low.is_ascii()).then_some(low))
                .collect(),
            (1, 0) => Some(bytes.to_vec()),
            _ => None,
        }
    })
}

/// The table directory of the font of a collection whose PostScript name
/// is `name`, or of its first font.
pub(crate) fn collection_directory(data: &[u8], name: &[u8]) -> Result<usize> {
    let directories = directories(data)?;
    Ok(directories
        .iter()
        .copied()
        .find(|&directory| postscript_name(data, directory).as_deref() == Some(name))
        .unwrap_or(directories[0]))
}

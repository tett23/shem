//! PDF encodings for simple TrueType and Type 1 fonts.

use std::collections::{BTreeMap, btree_map::Entry};

use super::{SimpleEncoding, unsupported};
use crate::error::{Error, Result};
use crate::pdf::{Dict, Document, Object};

pub(super) struct EncodingDictionary {
    base: Option<SimpleEncoding>,
    differences: BTreeMap<u8, Vec<u8>>,
}

impl EncodingDictionary {
    pub(super) fn load(doc: &Document, dict: &Dict) -> Result<Self> {
        if let Some(kind) = doc.get(dict, "Type")?
            && kind.as_name() != Some(b"Encoding")
        {
            return Err(Error::new("encoding dictionary Type must be /Encoding"));
        }
        let base = doc
            .get(dict, "BaseEncoding")?
            .map(|base| {
                base.as_name()
                    .and_then(SimpleEncoding::from_name)
                    .ok_or_else(|| unsupported("BaseEncoding", &base))
            })
            .transpose()?;
        Ok(Self {
            base,
            differences: Self::load_differences(doc, dict)?,
        })
    }

    fn load_differences(doc: &Document, dict: &Dict) -> Result<BTreeMap<u8, Vec<u8>>> {
        let mut differences = BTreeMap::new();
        let Some(differences_value) = doc.get(dict, "Differences")? else {
            return Ok(differences);
        };
        let Object::Array(entries) = differences_value else {
            return Err(Error::new("Differences must be an array"));
        };

        // Store the next code as u16 so a name after code 255 can be rejected.
        let mut sequence = None;
        for entry in &entries {
            match doc.resolve(entry)? {
                Object::Int(code) => {
                    if matches!(sequence, Some((_, false))) {
                        return Err(Error::new("Differences starting code needs a name"));
                    }
                    let code = u8::try_from(code)
                        .map_err(|_| Error::new("Differences code is outside 0–255"))?;
                    sequence = Some((u16::from(code), false));
                }
                Object::Name(name) => {
                    let Some((next, has_name)) = &mut sequence else {
                        return Err(Error::new("Differences name needs a starting code"));
                    };
                    let code = u8::try_from(*next)
                        .map_err(|_| Error::new("Differences code is outside 0–255"))?;
                    let Entry::Vacant(slot) = differences.entry(code) else {
                        return Err(Error::new(format!("Differences overlap at code {code}")));
                    };
                    slot.insert(name);
                    *next += 1;
                    *has_name = true;
                }
                _ => return Err(Error::new("Differences entries must be integers or names")),
            }
        }
        if matches!(sequence, Some((_, false))) {
            return Err(Error::new("Differences starting code needs a name"));
        }
        Ok(differences)
    }

    pub(super) fn glyph_names(&self) -> [&[u8]; 256] {
        std::array::from_fn(|code| {
            let code = code as u8;
            if let Some(name) = self.differences.get(&code) {
                return name.as_slice();
            }
            let base_name = self.base.map_or("", |base| base.glyph_name(code));
            if base_name.is_empty() {
                SimpleEncoding::Standard.glyph_name(code).as_bytes()
            } else {
                base_name.as_bytes()
            }
        })
    }

    /// The glyph name of each code of a Type3 font: from `Differences`,
    /// else from `BaseEncoding`; a Type3 font has no encoding of its own
    /// to fall back on (docs/adr/0075).
    pub(super) fn type3_glyph_names(&self) -> [Option<&[u8]>; 256] {
        std::array::from_fn(|code| {
            let code = code as u8;
            self.differences.get(&code).map(Vec::as_slice).or_else(|| {
                self.base
                    .map(|base| base.glyph_name(code).as_bytes())
                    .filter(|name| !name.is_empty())
            })
        })
    }

    pub(super) fn named_gids(
        &self,
        builtin: &[u16; 256],
        gid_by_name: impl Fn(&[u8]) -> u16,
    ) -> [u16; 256] {
        let mut gids = match self.base {
            Some(base) => named_gids(base, &gid_by_name),
            None => *builtin,
        };
        for (&code, name) in &self.differences {
            gids[usize::from(code)] = gid_by_name(name);
        }
        gids
    }
}

pub(super) fn named_gids(
    encoding: SimpleEncoding,
    gid_by_name: impl Fn(&[u8]) -> u16,
) -> [u16; 256] {
    std::array::from_fn(|code| gid_by_name(encoding.glyph_name(code as u8).as_bytes()))
}

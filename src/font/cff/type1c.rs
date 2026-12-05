//! Name-keyed CFF charsets and encodings (Adobe TN 5176 §§10, 12, 13).

use std::collections::BTreeMap;

use super::{Fixed, Result, bad, dict_offset, parse_charset_inner, u8_at, u16_at};

mod tables;
use tables::{
    EXPERT_CHARSET, EXPERT_ENCODING, EXPERT_SUBSET_CHARSET, STANDARD_ENCODING, STANDARD_STRINGS,
};

pub(crate) struct Type1cEncoding {
    names: BTreeMap<Vec<u8>, u16>,
    builtin_gids: [u16; 256],
}

impl Type1cEncoding {
    pub(super) fn parse(
        data: &[u8],
        top: &BTreeMap<u16, Vec<Fixed>>,
        strings: &[&[u8]],
        glyphs: usize,
    ) -> Result<Self> {
        if glyphs == 0 {
            return Err(bad("Type1C is missing its .notdef glyph"));
        }
        let sids = charset_sids(data, offset(top, 15)?, glyphs)?;
        let mut names = BTreeMap::new();
        for (gid, &sid) in sids.iter().enumerate() {
            let name = sid_name(sid, strings)?;
            if names.contains_key(name) {
                return Err(bad("duplicate charset glyph name"));
            }
            names.insert(name.to_vec(), gid as u16);
        }
        let builtin_gids = match offset(top, 16)? {
            0 => predefined_encoding(&names, &STANDARD_ENCODING),
            1 => predefined_encoding(&names, &EXPERT_ENCODING),
            at => custom_encoding(data, at, &sids)?,
        };
        Ok(Self {
            names,
            builtin_gids,
        })
    }

    pub(crate) fn gid_by_name(&self, name: &[u8]) -> u16 {
        self.names.get(name).copied().unwrap_or(0)
    }

    pub(crate) fn builtin_gids(&self) -> &[u16; 256] {
        &self.builtin_gids
    }
}

fn offset(top: &BTreeMap<u16, Vec<Fixed>>, op: u16) -> Result<usize> {
    if top.get(&op).is_some_and(|operands| operands.len() != 1) {
        return Err(bad("charset or Encoding needs exactly one operand"));
    }
    Ok(dict_offset(top, op, 0)?.unwrap_or(0))
}

fn charset_sids(data: &[u8], at: usize, glyphs: usize) -> Result<Vec<u16>> {
    // ISOAdobe has consecutive SIDs from 0 (.notdef) through 228.
    let predefined: &[u16] = match at {
        0 if glyphs <= 229 => return Ok((0..glyphs as u16).collect()),
        0 => return Err(bad("too many glyphs for ISOAdobe charset")),
        1 => &EXPERT_CHARSET,
        2 => &EXPERT_SUBSET_CHARSET,
        _ => return parse_charset_inner(data, at, glyphs, true),
    };
    predefined
        .get(..glyphs)
        .map(<[u16]>::to_vec)
        .ok_or_else(|| bad("too many glyphs for predefined charset"))
}

fn sid_name<'a>(sid: u16, strings: &[&'a [u8]]) -> Result<&'a [u8]> {
    let index = usize::from(sid);
    match sid {
        65000.. => Err(bad("charset SID exceeds 64999")),
        _ if index < STANDARD_STRINGS.len() => Ok(STANDARD_STRINGS[index]),
        _ => strings
            .get(index - STANDARD_STRINGS.len())
            .copied()
            .filter(|name| !name.is_empty())
            .ok_or_else(|| bad("charset SID does not name a string")),
    }
}

fn predefined_encoding(names: &BTreeMap<Vec<u8>, u16>, sids: &[u16; 256]) -> [u16; 256] {
    sids.map(|sid| {
        names
            .get(STANDARD_STRINGS[usize::from(sid)])
            .copied()
            .unwrap_or(0)
    })
}

fn assign(gids: &mut [u16; 256], code: u8, gid: u16) -> Result<()> {
    let entry = &mut gids[usize::from(code)];
    if *entry != 0 {
        return Err(bad("duplicate Encoding code"));
    }
    *entry = gid;
    Ok(())
}

fn custom_encoding(data: &[u8], mut at: usize, sids: &[u16]) -> Result<[u16; 256]> {
    let format = u8_at(data, at)?;
    let count = usize::from(u8_at(data, at + 1)?);
    at += 2;
    let mut gids = [0; 256];
    let mut next_gid = 1;
    match format & 0x7f {
        0 => {
            if count >= sids.len() {
                return Err(bad("Encoding contains more codes than named glyphs"));
            }
            for _ in 0..count {
                assign(&mut gids, u8_at(data, at)?, next_gid as u16)?;
                at += 1;
                next_gid += 1;
            }
        }
        1 => {
            for _ in 0..count {
                let first = u8_at(data, at)?;
                let n_left = u8_at(data, at + 1)?;
                at += 2;
                let last = first
                    .checked_add(n_left)
                    .ok_or_else(|| bad("Encoding code range exceeds 255"))?;
                if next_gid + usize::from(n_left) >= sids.len() {
                    return Err(bad("Encoding contains more codes than named glyphs"));
                }
                for code in first..=last {
                    assign(&mut gids, code, next_gid as u16)?;
                    next_gid += 1;
                }
            }
        }
        _ => return Err(bad("Encoding format")),
    }
    if format & 0x80 != 0 {
        let supplements = u8_at(data, at)?;
        at += 1;
        for _ in 0..supplements {
            let code = u8_at(data, at)?;
            let sid = u16_at(data, at + 1)?;
            at += 3;
            let gid = sids[1..next_gid]
                .iter()
                .position(|&encoded_sid| encoded_sid == sid)
                .ok_or_else(|| bad("supplemental Encoding SID is not in the main Encoding"))?
                + 1;
            assign(&mut gids, code, gid as u16)?;
        }
    }
    Ok(gids)
}

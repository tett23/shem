use std::collections::{BTreeMap, btree_map::Entry};

use super::super::truetype::SimpleEncoding;
use super::tokens::{Tokens, malformed};
use crate::error::{Error, Result};
use crate::fixed::Fixed;

pub(super) struct Program {
    pub(super) encoding: [u16; 256],
    pub(super) names: BTreeMap<Vec<u8>, u16>,
    pub(super) glyphs: Vec<Vec<u8>>,
    pub(super) subrs: BTreeMap<usize, Vec<u8>>,
}

pub(super) fn parse(data: &[u8], lengths: [usize; 3]) -> Result<Program> {
    let [clear, private, trailer] = lengths;
    let end = clear
        .checked_add(private)
        .filter(|end| end.checked_add(trailer) == Some(data.len()))
        .ok_or_else(|| malformed("Length1 + Length2 + Length3 must match the decoded stream"))?;
    let encoding = cleartext(&data[..clear])?;
    let decrypted = decrypt(&data[clear..end], 55665, 4)?;
    let mut font = private_program(&decrypted)?;
    font.encoding = encoding.map(|name| font.names.get(name).copied().unwrap_or(0));
    Ok(font)
}

fn decrypt(data: &[u8], mut key: u16, prefix: usize) -> Result<Vec<u8>> {
    if data.len() < prefix {
        return Err(malformed("encrypted segment is shorter than its prefix"));
    }
    Ok(data
        .iter()
        .map(|&cipher| {
            let plain = cipher ^ (key >> 8) as u8;
            key = key
                .wrapping_add(u16::from(cipher))
                .wrapping_mul(52845)
                .wrapping_add(22719);
            plain
        })
        .skip(prefix)
        .collect())
}

fn modifiers(tokens: &mut Tokens<'_>) -> Result<()> {
    while matches!(
        tokens.peek()?,
        Some(b"readonly" | b"noaccess" | b"executeonly" | b"bind")
    ) {
        tokens.read()?;
    }
    Ok(())
}

fn define(tokens: &mut Tokens<'_>) -> Result<()> {
    modifiers(tokens)?;
    if !matches!(tokens.read()?, b"def" | b"ND" | b"|-") {
        return Err(malformed("expected def, ND or |-"));
    }
    Ok(())
}

fn put(tokens: &mut Tokens<'_>) -> Result<()> {
    modifiers(tokens)?;
    if !matches!(tokens.read()?, b"put" | b"NP" | b"|") {
        return Err(malformed("expected put, NP or |"));
    }
    Ok(())
}

fn cleartext(data: &[u8]) -> Result<[&[u8]; 256]> {
    let mut tokens = Tokens::new(data);
    tokens.integer()?;
    tokens.expect(&[b"dict"])?;
    let dup = tokens.consume(b"dup")?;
    tokens.expect(&[b"begin"])?;
    let mut font_type = false;
    let mut font_matrix = false;
    let mut encoding = None;
    while tokens.peek()?.is_some_and(|token| token.starts_with(b"/")) {
        match tokens.name()? {
            b"FontType" if !font_type => {
                if tokens.integer()? != 1 {
                    return Err(Error::new("unsupported Type 1 FontType"));
                }
                font_type = true;
            }
            b"FontMatrix" if !font_matrix => {
                read_font_matrix(&mut tokens)?;
                font_matrix = true;
            }
            b"Encoding" if encoding.is_none() => encoding = Some(read_encoding(&mut tokens)?),
            b"FontInfo" => skip_font_info(&mut tokens)?,
            b"FontName" | b"FontBBox" | b"PaintType" | b"StrokeWidth" | b"UniqueID" | b"XUID"
            | b"FSType" => tokens.value()?,
            key => return Err(unsupported_key(key)),
        }
        define(&mut tokens)?;
    }
    if !font_type || !font_matrix {
        return Err(malformed("missing FontType or FontMatrix"));
    }
    if !dup {
        tokens.expect(&[b"currentdict"])?;
    }
    tokens.expect(&[b"end", b"currentfile", b"eexec"])?;
    tokens.finish()?;
    encoding.ok_or_else(|| malformed("missing Encoding"))
}

fn read_font_matrix(tokens: &mut Tokens<'_>) -> Result<()> {
    let close: &[u8] = match tokens.read()? {
        b"[" => b"]",
        b"{" => b"}",
        _ => return Err(malformed("FontMatrix must be an array")),
    };
    let scale = Fixed::parse(b"0.001")?;
    for expected in [
        scale,
        Fixed::ZERO,
        Fixed::ZERO,
        scale,
        Fixed::ZERO,
        Fixed::ZERO,
    ] {
        if Fixed::parse(tokens.read()?)? != expected {
            return Err(Error::new("unsupported Type 1 FontMatrix"));
        }
    }
    tokens.expect(&[close])
}

fn read_encoding<'a>(tokens: &mut Tokens<'a>) -> Result<[&'a [u8]; 256]> {
    if tokens.consume(b"StandardEncoding")? {
        return Ok(std::array::from_fn(|code| {
            SimpleEncoding::Standard.glyph_name(code as u8).as_bytes()
        }));
    }
    tokens.expect(&[
        b"256",
        b"array",
        b"0",
        b"1",
        b"255",
        b"{",
        b"1",
        b"index",
        b"exch",
        b"/.notdef",
        b"put",
        b"}",
        b"for",
    ])?;
    let mut entries: [&[u8]; 256] = [b".notdef"; 256];
    while tokens.consume(b"dup")? {
        let code = tokens.integer()?;
        let slot = entries
            .get_mut(code)
            .ok_or_else(|| malformed("Encoding index is outside 0–255"))?;
        *slot = tokens.name()?;
        tokens.expect(&[b"put"])?;
    }
    Ok(entries)
}

fn skip_font_info(tokens: &mut Tokens<'_>) -> Result<()> {
    tokens.integer()?;
    tokens.expect(&[b"dict", b"dup", b"begin"])?;
    while !tokens.consume(b"end")? {
        tokens.name()?;
        tokens.value()?;
        define(tokens)?;
    }
    Ok(())
}

fn private_program(data: &[u8]) -> Result<Program> {
    let mut tokens = Tokens::new(data);
    tokens.expect(&[b"dup", b"/Private"])?;
    tokens.integer()?;
    tokens.expect(&[b"dict", b"dup", b"begin"])?;
    let mut len_iv = None;
    let mut subrs = None;
    while tokens
        .peek()?
        .is_some_and(|token| token.starts_with(b"/") && token != b"/CharStrings")
    {
        match tokens.name()? {
            b"lenIV" if len_iv.is_none() => len_iv = Some(tokens.integer()?),
            b"Subrs" if subrs.is_none() => subrs = Some(read_subrs(&mut tokens)?),
            b"RD" | b"-|" => tokens.expect(&[
                b"{",
                b"string",
                b"currentfile",
                b"exch",
                b"readstring",
                b"pop",
                b"}",
            ])?,
            b"ND" | b"|-" => short_procedure(&mut tokens, b"def")?,
            b"NP" | b"|" => short_procedure(&mut tokens, b"put")?,
            b"BlueValues"
            | b"OtherBlues"
            | b"FamilyBlues"
            | b"FamilyOtherBlues"
            | b"BlueScale"
            | b"BlueShift"
            | b"BlueFuzz"
            | b"StdHW"
            | b"StdVW"
            | b"StemSnapH"
            | b"StemSnapV"
            | b"ForceBold"
            | b"ForceBoldThreshold"
            | b"LanguageGroup"
            | b"password"
            | b"MinFeature"
            | b"UniqueID"
            | b"ExpansionFactor"
            | b"RndStemUp"
            | b"OtherSubrs" => tokens.value()?,
            key => return Err(unsupported_key(key)),
        }
        define(&mut tokens)?;
    }
    if tokens.consume(b"2")? {
        tokens.expect(&[b"index"])?;
    }
    tokens.expect(&[b"/CharStrings"])?;
    let len_iv = len_iv.unwrap_or(4);
    let (names, glyphs) = read_glyphs(&mut tokens, len_iv)?;
    tokens.expect(&[b"end"])?;
    put(&mut tokens)?;
    put(&mut tokens)?;
    tokens.expect(&[
        b"dup",
        b"/FontName",
        b"get",
        b"exch",
        b"definefont",
        b"pop",
        b"mark",
        b"currentfile",
        b"closefile",
    ])?;
    tokens.finish()?;
    let subrs = subrs
        .unwrap_or_default()
        .into_iter()
        .map(|(index, code)| Ok((index, decrypt(code, 4330, len_iv)?)))
        .collect::<Result<_>>()?;
    Ok(Program {
        encoding: [0; 256],
        names,
        glyphs,
        subrs,
    })
}

fn unsupported_key(key: &[u8]) -> Error {
    Error::new(format!(
        "unsupported Type 1 dictionary key /{}",
        String::from_utf8_lossy(key)
    ))
}

fn short_procedure(tokens: &mut Tokens<'_>, op: &[u8]) -> Result<()> {
    tokens.expect(&[b"{"])?;
    tokens.consume(b"noaccess")?;
    tokens.expect(&[op, b"}"])
}

fn read_subrs<'a>(tokens: &mut Tokens<'a>) -> Result<BTreeMap<usize, &'a [u8]>> {
    let capacity = tokens.integer()?;
    tokens.expect(&[b"array"])?;
    let mut subrs = BTreeMap::new();
    while tokens.consume(b"dup")? {
        let index = tokens.integer()?;
        if index >= capacity {
            return Err(malformed("Subrs index is outside the declared array"));
        }
        let Entry::Vacant(slot) = subrs.entry(index) else {
            return Err(malformed("duplicate Subrs index"));
        };
        slot.insert(tokens.binary()?);
        put(tokens)?;
    }
    Ok(subrs)
}

type Glyphs = (BTreeMap<Vec<u8>, u16>, Vec<Vec<u8>>);

fn read_glyphs(tokens: &mut Tokens<'_>, len_iv: usize) -> Result<Glyphs> {
    let capacity = tokens.integer()?;
    tokens.expect(&[b"dict", b"dup", b"begin"])?;
    let mut glyphs = vec![Vec::new()];
    let mut names = BTreeMap::new();
    while !tokens.consume(b"end")? {
        if names.len() == capacity {
            return Err(malformed("CharStrings exceeds declared capacity"));
        }
        let name = tokens.name()?;
        let Entry::Vacant(slot) = names.entry(name.to_vec()) else {
            return Err(malformed("duplicate CharStrings name"));
        };
        let code = decrypt(tokens.binary()?, 4330, len_iv)?;
        define(tokens)?;
        if name == b".notdef" {
            slot.insert(0);
            glyphs[0] = code;
        } else {
            let gid = u16::try_from(glyphs.len()).map_err(|_| malformed("too many glyphs"))?;
            slot.insert(gid);
            glyphs.push(code);
        }
    }
    if !names.contains_key(b".notdef".as_slice()) {
        return Err(malformed("CharStrings is missing .notdef"));
    }
    Ok((names, glyphs))
}

#[cfg(test)]
#[path = "program_tests.rs"]
mod tests;

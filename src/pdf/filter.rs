//! Byte filters shared by PDF streams, image data and the xref reader.

use super::lexer::is_whitespace;
use super::{Dict, MAX_STREAM_BYTES, Object, Stream};
use crate::ccitt;
use crate::error::{Error, Result};
use crate::flate;
use crate::png::paeth;
use std::borrow::Cow;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Hex,
    Ascii85,
    RunLength,
    Lzw,
    Flate,
    Ccitt,
    Dct,
    Jpx,
    Jbig2,
}

impl Kind {
    fn name(self) -> &'static str {
        match self {
            Self::Hex => "ASCIIHexDecode",
            Self::Ascii85 => "ASCII85Decode",
            Self::RunLength => "RunLengthDecode",
            Self::Lzw => "LZWDecode",
            Self::Flate => "FlateDecode",
            Self::Ccitt => "CCITTFaxDecode",
            Self::Dct => "DCTDecode",
            Self::Jpx => "JPXDecode",
            Self::Jbig2 => "JBIG2Decode",
        }
    }
}

struct Filter {
    kind: Kind,
    predictor: Predictor,
    early: usize,
    /// The parameters of `CCITTFaxDecode` and the `Height` of the image.
    fax: Option<(ccitt::Params, Option<usize>)>,
    /// The decoded `JBIG2Globals` of `JBIG2Decode` (docs/adr/0070).
    globals: Vec<u8>,
}

pub(crate) struct Filters(Vec<Filter>);

impl Filters {
    /// Resolve filter metadata before decoding. The xref reader passes an
    /// identity resolver and rejects indirect metadata during bootstrapping.
    pub(crate) fn from_dict(
        dict: &Dict,
        mut resolve: impl FnMut(&Object) -> Result<Object>,
        image: bool,
    ) -> Result<Self> {
        let mut fetch = |key: &[u8]| {
            dict.get(key)
                .map(&mut resolve)
                .transpose()
                .map(|o| o.unwrap_or(Object::Null))
        };
        let external = fetch(b"F")?;
        if external != Object::Null {
            return Err(unsupported("F", &external));
        }
        let filter = fetch(b"Filter")?;
        let names: &[Object] = match &filter {
            Object::Null => &[],
            Object::Name(_) => std::slice::from_ref(&filter),
            Object::Array(a) => a,
            _ => return Err(unsupported("Filter", &filter)),
        };
        let params = fetch(b"DecodeParms")?;
        let dictionaries: &[Object] = match &params {
            Object::Null => &[],
            Object::Dict(_) if names.len() == 1 => std::slice::from_ref(&params),
            Object::Array(a) if names.len() == a.len() => a,
            _ => return Err(unsupported("DecodeParms", &params)),
        };
        // A Crypt filter, first in the filters, was applied when the stream
        // was read (docs/adr/0063).
        let crypt = names
            .first()
            .map(&mut resolve)
            .transpose()?
            .is_some_and(|name| name.as_name() == Some(b"Crypt"));
        let stages = names
            .iter()
            .enumerate()
            .skip(usize::from(crypt))
            .map(|(i, name)| {
                let name = resolve(name)?;
                let kind = match name.as_name() {
                    Some(b"ASCIIHexDecode") => Kind::Hex,
                    Some(b"ASCII85Decode") => Kind::Ascii85,
                    Some(b"RunLengthDecode") => Kind::RunLength,
                    Some(b"LZWDecode") => Kind::Lzw,
                    Some(b"FlateDecode") => Kind::Flate,
                    Some(b"CCITTFaxDecode") => Kind::Ccitt,
                    Some(b"DCTDecode") if image && i + 1 == names.len() => Kind::Dct,
                    Some(b"JPXDecode") if image && i + 1 == names.len() => Kind::Jpx,
                    Some(b"JBIG2Decode") if image && i + 1 == names.len() => Kind::Jbig2,
                    _ => return Err(unsupported("Filter", &name)),
                };
                let param = dictionaries.get(i).map(&mut resolve).transpose()?;
                let empty = Dict::new();
                let params = match param.as_ref() {
                    None | Some(Object::Null) => &empty,
                    Some(Object::Dict(d)) => d,
                    Some(o) => return Err(unsupported("DecodeParms", o)),
                };

                let invalid = || Error::new(format!("unsupported DecodeParms of {}", kind.name()));
                if kind == Kind::Ccitt {
                    // The rows follow the Height of an image (docs/adr/0069).
                    let height = dict
                        .get(b"Height".as_slice())
                        .map(&mut resolve)
                        .transpose()?
                        .and_then(|h| h.as_int())
                        .and_then(|h| usize::try_from(h).ok());
                    return Ok(Filter {
                        kind,
                        predictor: Predictor::None,
                        early: 1,
                        fax: Some((fax_params(params, &mut resolve)?, height)),
                        globals: Vec::new(),
                    });
                }
                if kind == Kind::Jbig2 {
                    return Ok(Filter {
                        kind,
                        predictor: Predictor::None,
                        early: 1,
                        fax: None,
                        globals: jbig2_globals(params, &mut resolve)?,
                    });
                }
                let mut get = |key: &[u8], default| {
                    params
                        .get(key)
                        .map_or(Ok(default), |v| resolve(v)?.as_int().ok_or_else(invalid))
                };
                let predicts = matches!(kind, Kind::Flate | Kind::Lzw);
                let code = get(b"Predictor", 1)?;
                if params.keys().any(|k| match k.as_slice() {
                    b"EarlyChange" => kind != Kind::Lzw,
                    b"Predictor" => !predicts,
                    b"BitsPerComponent" | b"Colors" | b"Columns" => !predicts || code == 1,
                    _ => true,
                }) {
                    return Err(invalid());
                }
                let early = match get(b"EarlyChange", 1)? {
                    n @ 0..=1 => n as usize,
                    _ => return Err(invalid()),
                };
                let predictor = match code {
                    1 => Predictor::None,
                    2 | 10..=15 => {
                        let colors = positive(get(b"Colors", 1)?).ok_or_else(invalid)?;
                        let columns = positive(get(b"Columns", 1)?).ok_or_else(invalid)?;
                        let bits = match get(b"BitsPerComponent", 8)? {
                            b @ (1 | 2 | 4 | 8 | 16) => b as usize,
                            _ => return Err(invalid()),
                        };
                        let pixel = colors.checked_mul(bits).ok_or_else(invalid)?;
                        let row = columns.checked_mul(pixel).ok_or_else(invalid)?.div_ceil(8);
                        if code == 2 {
                            Predictor::Tiff {
                                row,
                                samples: columns * colors,
                                colors,
                                bits,
                            }
                        } else {
                            Predictor::Png {
                                row,
                                left: pixel.div_ceil(8),
                            }
                        }
                    }
                    _ => return Err(invalid()),
                };
                Ok(Filter {
                    kind,
                    predictor,
                    early,
                    fax: None,
                    globals: Vec::new(),
                })
            })
            .collect::<Result<Vec<_>>>()?;
        Ok(Self(stages))
    }

    pub(crate) fn is_jpeg(&self) -> bool {
        self.0.last().is_some_and(|stage| stage.kind == Kind::Dct)
    }

    /// Whether the last filter is `JPXDecode` (docs/adr/0071).
    pub(crate) fn is_jpx(&self) -> bool {
        self.0.last().is_some_and(|stage| stage.kind == Kind::Jpx)
    }

    /// Whether there is no filter.
    pub(crate) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// The length of the data of the first filter at the start of `data`:
    /// up to its end-of-data marker, the end of its zlib stream or of its
    /// JPEG, or the rows of CCITT data, for the data of an inline image
    /// (docs/adr/0068). An error if the data ends first.
    pub(crate) fn encoded_length(&self, data: &[u8], limit: usize) -> Result<usize> {
        let Some(first) = self.0.first() else {
            return Ok(0);
        };
        let ends = || Error::new(format!("{} data without its end", first.kind.name()));
        match first.kind {
            Kind::Hex => data
                .iter()
                .position(|&b| b == b'>')
                .map(|i| i + 1)
                .ok_or_else(ends),
            Kind::Ascii85 => data
                .windows(2)
                .position(|w| w == b"~>")
                .map(|i| i + 2)
                .ok_or_else(ends),
            Kind::RunLength => {
                let mut i = 0usize;
                loop {
                    match data.get(i) {
                        None => return Err(ends()),
                        Some(128) => return Ok(i + 1),
                        Some(&n @ 0..=127) => i += usize::from(n) + 2,
                        Some(_) => i += 2,
                    }
                }
            }
            Kind::Lzw => lzw_with_end(data, limit, first.early).map(|(_, end)| end),
            Kind::Flate => flate::zlib_length(data, limit),
            Kind::Ccitt => {
                let (params, height) = first.fax.unwrap_or_default();
                ccitt::decoded_length(data, &params, height, limit)
            }
            Kind::Dct => crate::jpeg::length(data),
            Kind::Jpx | Kind::Jbig2 => Err(Error::new(format!(
                "unsupported Filter {} of an inline image",
                first.kind.name()
            ))),
        }
    }

    pub(crate) fn bytes<'a>(
        &self,
        stream: &'a Stream,
        final_limit: usize,
        intermediate_limit: usize,
    ) -> Result<Cow<'a, [u8]>> {
        self.decode_bytes(&stream.data, final_limit, intermediate_limit)
    }
}

pub(super) fn decode_direct(dict: &Dict, data: &[u8], limit: usize) -> Result<Vec<u8>> {
    decode_with(dict, data, limit, |o| Ok(o.clone()))
}

pub(super) fn decode_with(
    dict: &Dict,
    data: &[u8],
    limit: usize,
    resolve: impl FnMut(&Object) -> Result<Object>,
) -> Result<Vec<u8>> {
    Filters::from_dict(dict, resolve, false)?
        .decode_bytes(data, limit, MAX_STREAM_BYTES)
        .map(Cow::into_owned)
}

impl Filters {
    fn decode_bytes<'a>(
        &self,
        data: &'a [u8],
        final_limit: usize,
        intermediate_limit: usize,
    ) -> Result<Cow<'a, [u8]>> {
        let mut data = Cow::Borrowed(data);
        for (i, stage) in self.0.iter().enumerate() {
            if matches!(stage.kind, Kind::Dct | Kind::Jpx) {
                break;
            }
            let limit = if i + 1 == self.0.len() {
                final_limit
            } else {
                intermediate_limit
            };
            let decoded = stage.decode(&data, limit).map_err(|e| {
                if self.0.len() == 1
                    && stage.kind == Kind::Flate
                    && matches!(stage.predictor, Predictor::None)
                {
                    e
                } else {
                    Error::new(format!("{}: {}", stage.kind.name(), e.message()))
                }
            })?;
            data = Cow::Owned(decoded);
        }
        Ok(data)
    }
}

fn unsupported(key: &str, value: &Object) -> Error {
    Error::new(format!("unsupported {key} {}", value.describe()))
}

fn positive(value: i64) -> Option<usize> {
    usize::try_from(value).ok().filter(|&n| n != 0)
}

/// The `JBIG2Globals` of the `DecodeParms` of `JBIG2Decode`, decoded
/// through its own filters (docs/adr/0070); empty without it.
fn jbig2_globals(
    params: &Dict,
    resolve: &mut impl FnMut(&Object) -> Result<Object>,
) -> Result<Vec<u8>> {
    let resolve: &mut dyn FnMut(&Object) -> Result<Object> = resolve;
    params.iter().try_fold(Vec::new(), |out, (key, value)| {
        match (key.as_slice(), resolve(value)?) {
            (_, Object::Null) => Ok(out),
            (b"JBIG2Globals", Object::Stream(globals)) => decode_with(
                &globals.dict,
                &globals.data,
                MAX_STREAM_BYTES,
                &mut *resolve,
            ),
            _ => Err(Error::new(format!(
                "unsupported DecodeParms {} of JBIG2Decode",
                String::from_utf8_lossy(key)
            ))),
        }
    })
}

/// The `DecodeParms` of `CCITTFaxDecode` (docs/adr/0069): integers in
/// their ranges and booleans, a null as the default.
fn fax_params(
    params: &Dict,
    resolve: &mut impl FnMut(&Object) -> Result<Object>,
) -> Result<ccitt::Params> {
    let invalid = |key: &[u8]| {
        Error::new(format!(
            "unsupported DecodeParms {} of CCITTFaxDecode",
            String::from_utf8_lossy(key)
        ))
    };
    params
        .iter()
        .try_fold(ccitt::Params::default(), |mut p, (key, value)| {
            let value = resolve(value)?;
            if value == Object::Null {
                return Ok(p);
            }
            let int = |range: std::ops::RangeInclusive<i64>| {
                value
                    .as_int()
                    .filter(|v| range.contains(v))
                    .ok_or_else(|| invalid(key))
            };
            let flag = || match value {
                Object::Bool(b) => Ok(b),
                _ => Err(invalid(key)),
            };
            match key.as_slice() {
                b"K" => p.k = int(i64::MIN..=i64::MAX)?,
                b"Columns" => p.columns = int(1..=ccitt::MAX_COLUMNS as i64)? as usize,
                b"Rows" => p.rows = int(0..=i64::from(i32::MAX))? as usize,
                b"DamagedRowsBeforeError" => {
                    p.damaged_rows_before_error = int(0..=i64::from(i32::MAX))? as usize
                }
                b"EndOfLine" => p.end_of_line = flag()?,
                b"EncodedByteAlign" => p.encoded_byte_align = flag()?,
                b"EndOfBlock" => p.end_of_block = flag()?,
                b"BlackIs1" => p.black_is_1 = flag()?,
                _ => return Err(invalid(key)),
            }
            Ok(p)
        })
}

fn corrupt(what: &str) -> Error {
    Error::new(format!("corrupt PDF filter data: {what}"))
}

fn append(out: &mut Vec<u8>, bytes: &[u8], limit: usize) -> Result<()> {
    if bytes.len() > limit - out.len() {
        return Err(flate::too_large(limit));
    }
    out.extend_from_slice(bytes);
    Ok(())
}

fn ascii_hex(data: &[u8], limit: usize) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    let mut hi = None;
    for b in data.iter().copied().filter(|&b| !is_whitespace(b)) {
        if b == b'>' {
            if let Some(h) = hi {
                append(&mut out, &[h << 4], limit)?;
            }
            return Ok(out);
        }
        let digit = (b as char)
            .to_digit(16)
            .ok_or_else(|| corrupt("invalid hex digit"))? as u8;
        match hi.take() {
            Some(h) => append(&mut out, &[(h << 4) | digit], limit)?,
            None => hi = Some(digit),
        }
    }
    Err(corrupt("missing ASCIIHex end marker"))
}

fn ascii85(data: &[u8], limit: usize) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    let mut value = 0u64;
    let mut digits = 0;
    for (i, &b) in data.iter().enumerate() {
        match b {
            b if is_whitespace(b) => {}
            b'~' if data.get(i + 1) == Some(&b'>') => {
                if digits == 1 {
                    return Err(corrupt("incomplete ASCII85 group"));
                }
                if digits > 1 {
                    for _ in digits..5 {
                        value = value * 85 + 84;
                    }
                    let bytes = u32::try_from(value)
                        .map_err(|_| corrupt("ASCII85 group out of range"))?
                        .to_be_bytes();
                    append(&mut out, &bytes[..digits - 1], limit)?;
                }
                return Ok(out);
            }
            b'z' if digits == 0 => append(&mut out, &[0; 4], limit)?,
            b'!'..=b'u' => {
                value = value * 85 + u64::from(b - b'!');
                digits += 1;
                if digits == 5 {
                    let bytes = u32::try_from(value)
                        .map_err(|_| corrupt("ASCII85 group out of range"))?
                        .to_be_bytes();
                    append(&mut out, &bytes, limit)?;
                    value = 0;
                    digits = 0;
                }
            }
            _ => return Err(corrupt("invalid ASCII85 character")),
        }
    }
    Err(corrupt("missing ASCII85 end marker"))
}

fn run_length(mut data: &[u8], limit: usize) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    while let Some((&head, tail)) = data.split_first() {
        match head {
            128 => return Ok(out),
            0..=127 => {
                let (run, rest) = tail
                    .split_at_checked(usize::from(head) + 1)
                    .ok_or_else(|| corrupt("short RunLength literal"))?;
                append(&mut out, run, limit)?;
                data = rest;
            }
            _ => {
                let (&value, rest) = tail
                    .split_first()
                    .ok_or_else(|| corrupt("missing RunLength sample"))?;
                let n = 257 - usize::from(head);
                if n > limit - out.len() {
                    return Err(flate::too_large(limit));
                }
                out.resize(out.len() + n, value);
                data = rest;
            }
        }
    }
    Err(corrupt("missing RunLength end marker"))
}

fn lzw(data: &[u8], limit: usize, early: usize) -> Result<Vec<u8>> {
    lzw_with_end(data, limit, early).map(|(out, _)| out)
}

/// LZW data decoded to its end-of-data code, and the bytes it took, the
/// last one whole.
fn lzw_with_end(data: &[u8], limit: usize, early: usize) -> Result<(Vec<u8>, usize)> {
    let mut out = Vec::new();
    let mut prefixes = [0u16; 4096];
    let mut suffixes = [0; 4096];
    let mut next = 258;
    let mut width = 9;
    let mut position = 0usize;
    let mut previous = None;
    let mut reverse = [0u8; 4096];
    loop {
        let mut code = 0;
        for _ in 0..width {
            let byte = data
                .get(position / 8)
                .ok_or_else(|| corrupt("truncated LZW code"))?;
            code = (code << 1) | usize::from((byte >> (7 - position % 8)) & 1);
            position = position.checked_add(1).ok_or_else(Error::overflow)?;
        }
        match code {
            256 => {
                next = 258;
                width = 9;
                previous = None;
                continue;
            }
            257 => return Ok((out, position.div_ceil(8))),
            _ => {}
        }
        let special = code == next && previous.is_some() && next < 4096;
        if code >= next && !special {
            return Err(corrupt("invalid LZW code"));
        }
        let mut current = if special { previous.unwrap_or(0) } else { code };
        let mut len = 0;
        while current >= 258 {
            reverse[len] = suffixes[current];
            len += 1;
            current = usize::from(prefixes[current]);
        }
        let first = current as u8;
        let extra = usize::from(special);
        if len + 1 + extra > limit - out.len() {
            return Err(flate::too_large(limit));
        }
        out.push(first);
        out.extend(reverse[..len].iter().rev());
        if special {
            out.push(first);
        }
        if let Some(prev) = previous
            && next < 4096
        {
            prefixes[next] = prev as u16;
            suffixes[next] = first;
            next += 1;
            if width < 12 && next + early == 1 << width {
                width += 1;
            }
        }
        previous = Some(code);
    }
}

enum Predictor {
    None,
    Tiff {
        row: usize,
        samples: usize,
        colors: usize,
        bits: usize,
    },
    Png {
        row: usize,
        left: usize,
    },
}

impl Filter {
    fn decode(&self, data: &[u8], limit: usize) -> Result<Vec<u8>> {
        let encoded_limit = match self.predictor {
            Predictor::Png { row, .. } => {
                limit.checked_add(limit / row).ok_or_else(Error::overflow)?
            }
            _ => limit,
        };
        let decoded = match self.kind {
            Kind::Hex => ascii_hex(data, encoded_limit),
            Kind::Ascii85 => ascii85(data, encoded_limit),
            Kind::RunLength => run_length(data, encoded_limit),
            Kind::Lzw => lzw(data, encoded_limit, self.early),
            Kind::Flate => flate::inflate_zlib(data, encoded_limit),
            Kind::Ccitt => {
                let (params, height) = self.fax.unwrap_or_default();
                ccitt::decode(data, &params, height, encoded_limit)
            }
            Kind::Jbig2 => crate::jbig2::decode(data, &self.globals, encoded_limit),
            Kind::Dct | Kind::Jpx => {
                unreachable!("JPEG and JPEG 2000 are decoded by the image reader")
            }
        }?;
        self.predictor.invert(decoded, limit)
    }
}

impl Predictor {
    fn invert(&self, mut data: Vec<u8>, limit: usize) -> Result<Vec<u8>> {
        match *self {
            Self::None => Ok(data),
            Self::Tiff {
                row,
                samples,
                colors,
                bits,
            } => {
                if !data.len().is_multiple_of(row) {
                    return Err(corrupt("incomplete TIFF predictor row"));
                }
                for bytes in data.chunks_exact_mut(row) {
                    tiff_row(bytes, samples, colors, bits);
                }
                Ok(data)
            }
            Self::Png { row, left } => png_rows(data, row, left, limit),
        }
    }
}

fn tiff_row(bytes: &mut [u8], samples: usize, colors: usize, bits: usize) {
    if bits == 16 {
        for i in (colors * 2..samples * 2).step_by(2) {
            let prev = i - colors * 2;
            let delta = u16::from_be_bytes([bytes[i], bytes[i + 1]]);
            let base = u16::from_be_bytes([bytes[prev], bytes[prev + 1]]);
            bytes[i..i + 2].copy_from_slice(&delta.wrapping_add(base).to_be_bytes());
        }
        return;
    }
    let mask = ((1u16 << bits) - 1) as u8;
    let locate = |i| (i * bits / 8, 8 - bits - (i * bits % 8));
    for i in colors..samples {
        let (byte, shift) = locate(i);
        let (prev, prev_shift) = locate(i - colors);
        let delta = (bytes[byte] >> shift) & mask;
        let base = (bytes[prev] >> prev_shift) & mask;
        let value = (delta.wrapping_add(base) & mask) << shift;
        bytes[byte] = (bytes[byte] & !(mask << shift)) | value;
    }
}

fn png_rows(data: Vec<u8>, row: usize, stride: usize, limit: usize) -> Result<Vec<u8>> {
    let tagged_row = row.checked_add(1).ok_or_else(Error::overflow)?;
    if !data.len().is_multiple_of(tagged_row) {
        return Err(corrupt("incomplete PNG predictor row"));
    }
    let len = data.len() / tagged_row * row;
    if len > limit {
        return Err(flate::too_large(limit));
    }
    let mut out = Vec::with_capacity(len);
    for bytes in data.chunks_exact(tagged_row) {
        let start = out.len();
        let tag = bytes[0];
        if tag > 4 {
            return Err(corrupt("invalid PNG predictor tag"));
        }
        for (x, &byte) in bytes[1..].iter().enumerate() {
            let i = start + x;
            let left = if x >= stride { out[i - stride] } else { 0 };
            let up = if start > 0 { out[i - row] } else { 0 };
            let up_left = if start > 0 && x >= stride {
                out[i - row - stride]
            } else {
                0
            };
            let base = match tag {
                0 => 0,
                1 => left,
                2 => up,
                3 => ((u16::from(left) + u16::from(up)) / 2) as u8,
                _ => paeth(left, up, up_left),
            };
            out.push(byte.wrapping_add(base));
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adr0035_i3_every_decoding_stage_checks_its_limit() {
        let data = b"fe7880>";
        let Object::Dict(dict) =
            super::super::parse_object_bytes(b"<< /Filter [/ASCIIHexDecode /RunLengthDecode] >>")
                .unwrap()
        else {
            panic!("expected dictionary")
        };
        let filters = Filters::from_dict(&dict, |value| Ok(value.clone()), false).unwrap();
        assert_eq!(filters.decode_bytes(data, 3, 3).unwrap().as_ref(), b"xxx");
        assert!(filters.decode_bytes(data, 3, 2).is_err());
        assert!(filters.decode_bytes(data, 2, 3).is_err());
    }
}

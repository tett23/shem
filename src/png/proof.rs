//! The deterministic RGBA PNG of a soft proof (docs/adr/0086).

use super::{adler32, chunk};
use crate::color::{DisplaySpace, display_p3_profile_data};
use crate::error::{Error, Result};
use crate::fixed::Fixed;
use crate::render::ProofImage;

impl ProofImage {
    /// Encodes the opaque pixels with their display color space.
    pub fn png(&self) -> Result<Vec<u8>> {
        let width = u32::try_from(self.width).map_err(|_| Error::overflow())?;
        let height = u32::try_from(self.height).map_err(|_| Error::overflow())?;
        let stride = self.width.checked_mul(4).ok_or_else(Error::overflow)?;
        let raw_len = (stride + 1)
            .checked_mul(self.height)
            .ok_or_else(Error::overflow)?;
        if width == 0 || height == 0 || self.rgba.len() != stride * self.height {
            return Err(Error::new("invalid soft-proof dimensions or pixel buffer"));
        }
        let mut raw = reserve(raw_len)?;
        for row in self.rgba.chunks_exact(stride) {
            raw.push(0);
            raw.extend(row);
        }
        let pixels = stored_zlib(&raw)?;
        if pixels.len() > 0x7fff_ffff {
            return Err(Error::new("the proof PNG IDAT exceeds the chunk limit"));
        }
        let mut out = reserve(pixels.len().checked_add(4096).ok_or_else(Error::overflow)?)?;
        out.extend(b"\x89PNG\r\n\x1a\n");
        let mut ihdr = Vec::with_capacity(13);
        ihdr.extend(width.to_be_bytes());
        ihdr.extend(height.to_be_bytes());
        ihdr.extend([8, 6, 0, 0, 0]);
        chunk(&mut out, b"IHDR", &ihdr);
        match self.space {
            DisplaySpace::Srgb => chunk(&mut out, b"sRGB", &[1]),
            DisplaySpace::DisplayP3 => {
                let mut color = b"Display P3\0\0".to_vec();
                color.extend(stored_zlib(&display_p3_profile()?)?);
                chunk(&mut out, b"iCCP", &color);
            }
        }
        chunk(&mut out, b"IDAT", &pixels);
        chunk(&mut out, b"IEND", &[]);
        Ok(out)
    }
}

fn reserve(bytes: usize) -> Result<Vec<u8>> {
    let mut buffer = Vec::new();
    buffer
        .try_reserve_exact(bytes)
        .map_err(|_| Error::new("the proof PNG is too large"))?;
    Ok(buffer)
}

fn stored_zlib(data: &[u8]) -> Result<Vec<u8>> {
    let mut points = data.chunks(65535).peekable();
    let overhead = 6 + points.len().max(1) * 5;
    let mut out = reserve(data.len() + overhead)?;
    out.extend([0x78, 0x01]);
    if data.is_empty() {
        out.extend([1, 0, 0, 255, 255]);
    }
    while let Some(payload) = points.next() {
        let len = payload.len() as u16;
        out.push(u8::from(points.peek().is_none()));
        out.extend(len.to_le_bytes());
        out.extend((!len).to_le_bytes());
        out.extend(payload);
    }
    out.extend(adler32(data).to_be_bytes());
    Ok(out)
}

// The fixed ICC v4 Display P3 profile, from the CSS Color 4 primaries,
// D65 and the sRGB transfer. All primaries are Bradford-adapted to D50.
fn display_p3_profile() -> Result<Vec<u8>> {
    let (matrix, adaptation, white) = display_p3_profile_data()?;
    let xyz = |values: [Fixed; 3]| {
        let mut data = b"XYZ \0\0\0\0".to_vec();
        fixed_values(&mut data, values);
        data
    };
    let mluc = |text: &str| {
        let mut data = b"mluc\0\0\0\0\0\0\0\x01\0\0\0\x0cenUS".to_vec();
        data.extend((text.encode_utf16().count() as u32 * 2).to_be_bytes());
        data.extend(28u32.to_be_bytes());
        for ch in text.encode_utf16() {
            data.extend(ch.to_be_bytes());
        }
        data
    };
    let mut chad = b"sf32\0\0\0\0".to_vec();
    fixed_values(&mut chad, adaptation);
    // ParametricCurveType 4: (aX+b)^g+e above d, cX+f below d.
    let mut trc = b"para\0\0\0\0\0\x04\0\0".to_vec();
    let ratio = |n, d| Fixed::from_int(n).and_then(|n| n.checked_div(Fixed::from_int(d)?));
    fixed_values(
        &mut trc,
        [
            ratio(12, 5)?,
            ratio(1000, 1055)?,
            ratio(55, 1055)?,
            ratio(100, 1292)?,
            ratio(4045, 100_000)?,
            Fixed::ZERO,
            Fixed::ZERO,
        ],
    );
    let tags = [
        (b"desc", mluc("Display P3")),
        (b"cprt", mluc("Public domain")),
        (b"wtpt", xyz(white)),
        (b"chad", chad),
        (b"rXYZ", xyz([matrix[0], matrix[3], matrix[6]])),
        (b"gXYZ", xyz([matrix[1], matrix[4], matrix[7]])),
        (b"bXYZ", xyz([matrix[2], matrix[5], matrix[8]])),
        (b"rTRC", trc.clone()),
        (b"gTRC", trc.clone()),
        (b"bTRC", trc),
    ];
    let mut p = vec![0; 132 + tags.len() * 12];
    p[8..12].copy_from_slice(&[4, 0x40, 0, 0]);
    p[12..24].copy_from_slice(b"mntrRGB XYZ ");
    p[24..36].copy_from_slice(&[7, 208, 0, 1, 0, 1, 0, 0, 0, 0, 0, 0]);
    p[36..40].copy_from_slice(b"acsp");
    p[64..68].copy_from_slice(&1u32.to_be_bytes());
    p[68..80].copy_from_slice(&xyz(white)[8..]);
    p[128..132].copy_from_slice(&(tags.len() as u32).to_be_bytes());
    for (index, (tag, data)) in tags.into_iter().enumerate() {
        let base = 132 + index * 12;
        let offset = p.len() as u32;
        p[base..base + 4].copy_from_slice(tag);
        p[base + 4..base + 8].copy_from_slice(&offset.to_be_bytes());
        p[base + 8..base + 12].copy_from_slice(&(data.len() as u32).to_be_bytes());
        p.extend(data);
        p.resize(p.len().next_multiple_of(4), 0);
    }
    let size = p.len() as u32;
    p[..4].copy_from_slice(&size.to_be_bytes());
    Ok(p)
}

fn fixed_values(buffer: &mut Vec<u8>, values: impl IntoIterator<Item = Fixed>) {
    for value in values {
        buffer.extend((value.to_units(16) as i32).to_be_bytes());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adr0086_i5_png_contains_the_exact_rgba_and_color_encoding() {
        for space in [DisplaySpace::Srgb, DisplaySpace::DisplayP3] {
            let image = ProofImage {
                width: 1,
                height: 2,
                space,
                rgba: vec![255, 0, 10, 255, 0, 30, 255, 255],
                approximates_spots: false,
            };
            let first = image.png().unwrap();
            assert_eq!(first, image.png().unwrap());
            let mut chunks = &first[8..];
            let mut names: Vec<[u8; 4]> = Vec::new();
            while !chunks.is_empty() {
                let len = u32::from_be_bytes(chunks[..4].try_into().unwrap()) as usize;
                let name: [u8; 4] = chunks[4..8].try_into().unwrap();
                let data = &chunks[8..8 + len];
                match &name {
                    b"IHDR" => assert_eq!(data, &[0, 0, 0, 1, 0, 0, 0, 2, 8, 6, 0, 0, 0]),
                    b"IDAT" => {
                        let decoded = crate::flate::inflate_zlib(data, 10).unwrap();
                        assert_eq!(decoded, [0, 255, 0, 10, 255, 0, 0, 30, 255, 255]);
                        assert_eq!(data[2], 1); // A final stored DEFLATE block.
                    }
                    b"sRGB" => assert_eq!(data, [1]),
                    b"iCCP" => {
                        assert!(data.starts_with(b"Display P3\0\0"));
                        let profile = crate::flate::inflate_zlib(&data[12..], 4096).unwrap();
                        assert!(crate::color::Icc::parse(&profile, 3).is_some());
                    }
                    _ => {}
                }
                names.push(name);
                chunks = &chunks[12 + len..];
            }
            let tag = if space == DisplaySpace::Srgb {
                *b"sRGB"
            } else {
                *b"iCCP"
            };
            assert_eq!(names, [*b"IHDR", tag, *b"IDAT", *b"IEND"]);
        }
    }
}

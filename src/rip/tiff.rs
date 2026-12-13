use crate::error::{Error, Result};

use super::{GrayDepth, Output, Tile};

const TAGS: u16 = 15;
const RESOLUTION: u32 = 8 + 2 + 12 * TAGS as u32 + 4;
const STRIP: u32 = RESOLUTION + 16;

pub(super) fn encode(
    width: u32,
    height: u32,
    dpi: u32,
    output: Output,
    tiles: &[Tile<'_>],
) -> Result<Vec<u8>> {
    let bits = output.bits();
    let row = (u64::from(width) * u64::from(bits)).div_ceil(8);
    let strip_bytes = row
        .checked_mul(u64::from(height))
        .ok_or_else(Error::overflow)?;
    let strip_bytes = u32::try_from(strip_bytes).map_err(|_| Error::overflow())?;
    let bytes = STRIP.checked_add(strip_bytes).ok_or_else(Error::overflow)?;
    let bytes = bytes.checked_add(bytes % 2).ok_or_else(Error::overflow)?;
    let pixel_count = u64::from(width) * u64::from(height);
    let covered_bytes = pixel_count.div_ceil(8);
    check_tiles(width, height, pixel_count, tiles)?;
    let mut data = zeroes(bytes as usize)?;
    let mut covered = zeroes(usize::try_from(covered_bytes).map_err(|_| Error::overflow())?)?;
    let screen = match output {
        Output::Screen(screen) => Some(screen.compile()?),
        Output::Gray(_) => None,
    };
    for tile in tiles {
        let Tile {
            x,
            y,
            width: w,
            height: h,
            samples,
        } = *tile;
        let positions = (y..y + h).flat_map(|y| (x..x + w).map(move |x| (x, y)));
        for ((x, y), &sample) in positions.zip(samples) {
            let i = u64::from(y) * u64::from(width) + u64::from(x);
            let coverage = &mut covered[(i / 8) as usize];
            let bit = 1 << (i % 8);
            if *coverage & bit != 0 {
                return Err(Error::new("plate tiles overlap"));
            }
            *coverage |= bit;
            let start = STRIP as usize + y as usize * row as usize;
            let x_offset = x as usize;
            match (output, &screen) {
                (Output::Screen(_), Some(cell)) => {
                    if cell.ink(i64::from(x), i64::from(y), sample) {
                        data[start + x_offset / 8] |= 0x80 >> (x_offset % 8);
                    }
                }
                (Output::Gray(GrayDepth::Eight), _) => {
                    data[start + x_offset] = ((u32::from(sample) + 128) / 257) as u8
                }
                (Output::Gray(GrayDepth::Sixteen), _) => {
                    let at = start + x_offset * 2;
                    data[at..at + 2].copy_from_slice(&sample.to_le_bytes());
                }
                (Output::Screen(_), None) => unreachable!("screen compiled above"),
            }
        }
    }

    data[..8].copy_from_slice(b"II*\x00\x08\x00\x00\x00");
    data[8..10].copy_from_slice(&TAGS.to_le_bytes());
    let photometric = u32::from(matches!(output, Output::Gray(_)));
    let tags = [
        (256u16, 4u16, width),
        (257, 4, height),
        (258, 3, u32::from(bits)),
        (259, 3, 1),
        (262, 3, photometric),
        (266, 3, 1),
        (273, 4, STRIP),
        (274, 3, 1),
        (277, 3, 1),
        (278, 4, height),
        (279, 4, strip_bytes),
        (282, 5, RESOLUTION),
        (283, 5, RESOLUTION + 8),
        (296, 3, 2),
        (339, 3, 1),
    ];
    for (entry, (tag, kind, value)) in data[10..RESOLUTION as usize - 4]
        .as_chunks_mut::<12>()
        .0
        .iter_mut()
        .zip(tags)
    {
        entry[0..2].copy_from_slice(&tag.to_le_bytes());
        entry[2..4].copy_from_slice(&kind.to_le_bytes());
        entry[4..8].copy_from_slice(&1u32.to_le_bytes());
        entry[8..12].copy_from_slice(&value.to_le_bytes());
    }
    for value in data[RESOLUTION as usize..STRIP as usize]
        .as_chunks_mut::<8>()
        .0
    {
        value[..4].copy_from_slice(&dpi.to_le_bytes());
        value[4..].copy_from_slice(&1u32.to_le_bytes());
    }
    Ok(data)
}

fn check_tiles(width: u32, height: u32, expected: u64, tiles: &[Tile<'_>]) -> Result<()> {
    let count = tiles.iter().try_fold(0u64, |count, tile| {
        let Tile {
            x,
            y,
            width: w,
            height: h,
            samples,
        } = *tile;
        if x.checked_add(w).is_none_or(|end| end > width)
            || y.checked_add(h).is_none_or(|end| end > height)
        {
            return Err(Error::new("plate tile is outside the page"));
        }
        let len = u64::from(w) * u64::from(h);
        if len == 0 || len != samples.len() as u64 {
            return Err(Error::new(
                "plate tile sample count does not match its dimensions",
            ));
        }
        count.checked_add(len).ok_or_else(Error::overflow)
    })?;
    if count != expected {
        return Err(Error::new("plate tiles do not cover the page"));
    }
    Ok(())
}

fn zeroes(size: usize) -> Result<Vec<u8>> {
    let mut data = Vec::new();
    data.try_reserve_exact(size)
        .map_err(|_| Error::new("TIFF page is too large"))?;
    data.resize(size, 0);
    Ok(data)
}

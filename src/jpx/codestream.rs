//! The markers of a JPEG 2000 codestream (ITU-T T.800 Annex A): the main
//! header, the tile-part headers and the tile data (docs/adr/0071).

use super::{MAX_SIDE, MAX_TILES, corrupt, extension, too_large};
use crate::error::{Error, Result};

/// A component of the image (SIZ).
#[derive(Clone, Copy, Debug)]
pub(super) struct ComponentSize {
    pub precision: u8,
    pub dx: u64,
    pub dy: u64,
}

/// The image and tile size (SIZ, T.800 A.5.1).
#[derive(Clone, Debug)]
pub(super) struct Size {
    pub x1: u64,
    pub y1: u64,
    pub x0: u64,
    pub y0: u64,
    pub tw: u64,
    pub th: u64,
    pub tx0: u64,
    pub ty0: u64,
    pub components: Vec<ComponentSize>,
}

impl Size {
    pub fn tiles_x(&self) -> u64 {
        (self.x1 - self.tx0).div_ceil(self.tw)
    }

    pub fn tiles_y(&self) -> u64 {
        (self.y1 - self.ty0).div_ceil(self.th)
    }
}

/// The coding style of a component (SPcod and SPcoc, T.800 A.6.1).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Style {
    pub levels: u8,
    pub xcb: u8,
    pub ycb: u8,
    pub block_style: u8,
    pub reversible: bool,
    /// `(PPx, PPy)` of each resolution, from the lowest.
    pub precincts: Vec<(u8, u8)>,
}

/// The coding style of the whole tile (Scod and SGcod).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Global {
    pub progression: u8,
    pub layers: u16,
    pub mct: bool,
    pub sop: bool,
    pub eph: bool,
}

/// The quantization of a component (QCD and QCC, T.800 A.6.4).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Quantization {
    pub guard: u8,
    pub style: u8,
    /// The exponents and mantissas `(ε, μ)` as written.
    pub steps: Vec<(u8, u16)>,
}

impl Quantization {
    /// `(ε_b, μ_b)` of the band `index` (0 the LL band, then HL, LH, HH
    /// of each level from the lowest) at decomposition level `level` of
    /// `levels`.
    pub fn step(&self, index: usize, level: u8, levels: u8) -> Result<(u8, u16)> {
        if self.style == 1 {
            let (e0, m0) = *self.steps.first().ok_or_else(|| corrupt("empty QCD"))?;
            let e = i32::from(e0) - i32::from(levels) + i32::from(level);
            let e = u8::try_from(e).map_err(|_| corrupt("quantization exponent"))?;
            return Ok((e, m0));
        }
        self.steps
            .get(index)
            .copied()
            .ok_or_else(|| corrupt("too few quantization steps"))
    }
}

/// A progression order change (POC, T.800 A.6.6).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Progression {
    pub rs: u8,
    pub cs: u16,
    pub lye: u16,
    pub re: u8,
    pub ce: u16,
    pub order: u8,
}

/// The markers that set the coding of a header: in the main header for
/// the whole image, in a tile-part header for its tile.
#[derive(Clone, Debug, Default)]
pub(super) struct Header {
    pub global: Option<Global>,
    pub style: Option<Style>,
    pub component_styles: Vec<Option<Style>>,
    pub quantization: Option<Quantization>,
    pub component_quantizations: Vec<Option<Quantization>>,
    pub roi: Vec<Option<u8>>,
    pub progressions: Vec<Progression>,
}

/// A tile: its header, the packet headers of PPT and PPM, and its data.
#[derive(Clone, Debug, Default)]
pub(super) struct Tile {
    pub header: Header,
    pub has_header: bool,
    pub packed: Option<Vec<u8>>,
    ppt: Vec<(u8, Vec<u8>)>,
    pub data: Vec<u8>,
}

/// A parsed codestream.
pub(super) struct Codestream {
    pub size: Size,
    pub main: Header,
    pub tiles: Vec<Tile>,
}

struct Reader<'a> {
    data: &'a [u8],
    pos: usize,
}

impl Reader<'_> {
    fn bytes(&mut self, n: usize) -> Result<&[u8]> {
        let end = self
            .pos
            .checked_add(n)
            .filter(|&e| e <= self.data.len())
            .ok_or_else(|| corrupt("unexpected end of data"))?;
        let bytes = &self.data[self.pos..end];
        self.pos = end;
        Ok(bytes)
    }

    fn u8(&mut self) -> Result<u8> {
        Ok(self.bytes(1)?[0])
    }

    fn u16(&mut self) -> Result<u16> {
        let b = self.bytes(2)?;
        Ok(u16::from_be_bytes([b[0], b[1]]))
    }

    fn u32(&mut self) -> Result<u32> {
        let b = self.bytes(4)?;
        Ok(u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
    }
}

const SOC: u16 = 0xFF4F;
const SIZ: u16 = 0xFF51;
const COD: u16 = 0xFF52;
const COC: u16 = 0xFF53;
const QCD: u16 = 0xFF5C;
const QCC: u16 = 0xFF5D;
const RGN: u16 = 0xFF5E;
const POC: u16 = 0xFF5F;
const PPM: u16 = 0xFF60;
const PPT: u16 = 0xFF61;
const SOT: u16 = 0xFF90;
const SOD: u16 = 0xFF93;
const EOC: u16 = 0xFFD9;

/// The markers of the other parts of JPEG 2000: CAP and CPF (Part 15
/// and the capabilities of Part 2), and the markers of Part 2 (DCO, VMS,
/// DFS, ADS, MCT, MCC, NLT, MCO, CBD, ATK and the rest of FF70–FF7F).
/// The markers FF30 to FF3F, which have no segment: a decoder skips them
/// (T.800 A.1.3).
fn is_bare(marker: u16) -> bool {
    matches!(marker, 0xFF30..=0xFF3F)
}

fn is_extension(marker: u16) -> bool {
    matches!(marker, 0xFF50 | 0xFF59 | 0xFF70..=0xFF7F)
}

fn size(r: &mut Reader) -> Result<Size> {
    let length = usize::from(r.u16()?);
    let _rsiz = r.u16()?;
    let [x1, y1, x0, y0, tw, th, tx0, ty0] = [(); 8].map(|_| r.u32().map(u64::from));
    let [x1, y1, x0, y0, tw, th, tx0, ty0] = [x1?, y1?, x0?, y0?, tw?, th?, tx0?, ty0?];
    let count = usize::from(r.u16()?);
    if count == 0 || length != 38 + 3 * count {
        return Err(corrupt("SIZ"));
    }
    if x1 <= x0 || y1 <= y0 || tw == 0 || th == 0 || tx0 > x0 || ty0 > y0 {
        return Err(corrupt("SIZ"));
    }
    if tx0 + tw <= x0 || ty0 + th <= y0 {
        return Err(corrupt("SIZ"));
    }
    if x1 - x0 > MAX_SIDE || y1 - y0 > MAX_SIDE {
        return Err(too_large());
    }
    let components = (0..count)
        .map(|_| {
            let s = r.u8()?;
            let (dx, dy) = (r.u8()?, r.u8()?);
            if dx == 0 || dy == 0 {
                return Err(corrupt("SIZ"));
            }
            let precision = (s & 0x7F) + 1;
            if precision > 16 {
                return Err(Error::new(format!(
                    "unsupported JPEG 2000 precision {precision}"
                )));
            }
            Ok(ComponentSize {
                precision,
                dx: u64::from(dx),
                dy: u64::from(dy),
            })
        })
        .collect::<Result<Vec<_>>>()?;
    let size = Size {
        x1,
        y1,
        x0,
        y0,
        tw,
        th,
        tx0,
        ty0,
        components,
    };
    if size.tiles_x().saturating_mul(size.tiles_y()) > MAX_TILES {
        return Err(too_large());
    }
    Ok(size)
}

fn style_parameters(r: &mut Reader, precincts: bool) -> Result<Style> {
    let levels = r.u8()?;
    // The exponents are stored less 2; a byte of 254 or 255 would overflow
    // a `u8` with the 2 added (docs/adr/0081), so the sum is taken in `u16`.
    let xcb = u16::from(r.u8()?) + 2;
    let ycb = u16::from(r.u8()?) + 2;
    let block_style = r.u8()?;
    let transform = r.u8()?;
    if levels > 32 || xcb > 10 || ycb > 10 || xcb + ycb > 12 {
        return Err(corrupt("coding style"));
    }
    let (xcb, ycb) = (xcb as u8, ycb as u8);
    if block_style & 0xC0 != 0 || transform > 1 {
        return Err(extension());
    }
    let precincts = (0..=levels)
        .map(|r_| {
            if !precincts {
                return Ok((15, 15));
            }
            let b = r.u8()?;
            let (x, y) = (b & 0xF, b >> 4);
            if r_ > 0 && (x == 0 || y == 0) {
                return Err(corrupt("precinct size"));
            }
            Ok((x, y))
        })
        .collect::<Result<Vec<_>>>()?;
    Ok(Style {
        levels,
        xcb,
        ycb,
        block_style,
        reversible: transform == 1,
        precincts,
    })
}

fn quantization(r: &mut Reader, end: usize) -> Result<Quantization> {
    let s = r.u8()?;
    let style = s & 0x1F;
    let guard = s >> 5;
    let steps = match style {
        0 => (r.pos..end)
            .map(|_| r.u8().map(|b| (b >> 3, 0)))
            .collect::<Result<Vec<_>>>()?,
        1 | 2 => {
            if !(end - r.pos).is_multiple_of(2) {
                return Err(corrupt("QCD"));
            }
            (0..(end - r.pos) / 2)
                .map(|_| r.u16().map(|v| ((v >> 11) as u8, v & 0x7FF)))
                .collect::<Result<Vec<_>>>()?
        }
        _ => return Err(extension()),
    };
    if steps.is_empty() {
        return Err(corrupt("QCD"));
    }
    Ok(Quantization {
        guard,
        style,
        steps,
    })
}

/// Reads one marker segment of a header into `header`. `count` is the
/// number of components.
fn segment(
    r: &mut Reader,
    marker: u16,
    header: &mut Header,
    count: usize,
    ppm: &mut Vec<(u8, Vec<u8>)>,
    ppt: &mut Vec<(u8, Vec<u8>)>,
) -> Result<()> {
    let start = r.pos;
    let length = usize::from(r.u16()?);
    if length < 2 {
        return Err(corrupt("marker segment length"));
    }
    let end = start + length;
    if end > r.data.len() {
        return Err(corrupt("unexpected end of data"));
    }
    let component = |r: &mut Reader| -> Result<usize> {
        let c = if count < 257 {
            usize::from(r.u8()?)
        } else {
            usize::from(r.u16()?)
        };
        if c >= count {
            return Err(corrupt("component index"));
        }
        Ok(c)
    };
    match marker {
        COD => {
            let s = r.u8()?;
            if s & !0x07 != 0 {
                return Err(extension());
            }
            let progression = r.u8()?;
            let layers = r.u16()?;
            let mct = r.u8()?;
            if progression > 4 || layers == 0 {
                return Err(corrupt("COD"));
            }
            if mct > 1 {
                return Err(extension());
            }
            header.global = Some(Global {
                progression,
                layers,
                mct: mct == 1,
                sop: s & 2 != 0,
                eph: s & 4 != 0,
            });
            header.style = Some(style_parameters(r, s & 1 != 0)?);
        }
        COC => {
            let c = component(r)?;
            let s = r.u8()?;
            if s & !0x01 != 0 {
                return Err(extension());
            }
            header.component_styles[c] = Some(style_parameters(r, s & 1 != 0)?);
        }
        QCD => header.quantization = Some(quantization(r, end)?),
        QCC => {
            let c = component(r)?;
            header.component_quantizations[c] = Some(quantization(r, end)?);
        }
        RGN => {
            let c = component(r)?;
            if r.u8()? != 0 {
                return Err(extension());
            }
            header.roi[c] = Some(r.u8()?);
        }
        POC => {
            let entry = if count < 257 { 7 } else { 9 };
            let n = (end - r.pos) / entry;
            if n == 0 || !(end - r.pos).is_multiple_of(entry) {
                return Err(corrupt("POC"));
            }
            let wide = count >= 257;
            let index = |r: &mut Reader| -> Result<u16> {
                if wide { r.u16() } else { r.u8().map(u16::from) }
            };
            (0..n).try_for_each(|_| {
                let rs = r.u8()?;
                let cs = index(r)?;
                let lye = r.u16()?;
                let re = r.u8()?;
                let ce = match index(r)? {
                    0 if !wide => 256,
                    v => v,
                };
                let order = r.u8()?;
                if order > 4 {
                    return Err(corrupt("POC"));
                }
                header.progressions.push(Progression {
                    rs,
                    cs,
                    lye,
                    re,
                    ce,
                    order,
                });
                Ok(())
            })?;
        }
        PPM => {
            let z = r.u8()?;
            ppm.push((z, r.bytes(end - r.pos)?.to_vec()));
        }
        PPT => {
            let z = r.u8()?;
            ppt.push((z, r.bytes(end - r.pos)?.to_vec()));
        }
        m if is_extension(m) => return Err(extension()),
        _ => {}
    }
    r.pos = end;
    Ok(())
}

fn empty_header(count: usize) -> Header {
    Header {
        component_styles: vec![None; count],
        component_quantizations: vec![None; count],
        roi: vec![None; count],
        ..Header::default()
    }
}

/// Parses a codestream: the main header and every tile-part.
pub(super) fn parse(data: &[u8]) -> Result<Codestream> {
    let mut r = Reader { data, pos: 0 };
    if r.u16()? != SOC || r.u16()? != SIZ {
        return Err(corrupt("no SOC and SIZ"));
    }
    let size = size(&mut r)?;
    let count = size.components.len();
    let mut main = empty_header(count);
    let mut ppm = Vec::new();
    let mut unused = Vec::new();
    loop {
        let marker = r.u16()?;
        if marker == SOT {
            break;
        }
        if marker == PPT || marker == SOD {
            return Err(corrupt("marker in the main header"));
        }
        if marker == EOC {
            break;
        }
        if is_bare(marker) {
            continue;
        }
        if marker >> 8 != 0xFF {
            return Err(corrupt("no marker"));
        }
        segment(&mut r, marker, &mut main, count, &mut ppm, &mut unused)?;
    }
    if main.global.is_none() || main.style.is_none() || main.quantization.is_none() {
        return Err(corrupt("no COD or QCD in the main header"));
    }
    let tile_count = (size.tiles_x() * size.tiles_y()) as usize;
    let mut tiles = vec![
        Tile {
            header: empty_header(count),
            ..Tile::default()
        };
        tile_count
    ];
    // The tile-parts in the order of the codestream, for the packet
    // headers of PPM.
    let mut order = Vec::new();
    // `r.pos` is just after an SOT marker, or at the end.
    let mut at_sot = r.pos >= 2 && data[r.pos - 2..r.pos] == SOT.to_be_bytes();
    while at_sot {
        let sot = r.pos - 2;
        if r.u16()? != 10 {
            return Err(corrupt("SOT"));
        }
        let index = usize::from(r.u16()?);
        let psot = r.u32()? as usize;
        let _part = r.u8()?;
        let _parts = r.u8()?;
        if index >= tile_count {
            return Err(corrupt("tile index"));
        }
        let end = if psot == 0 {
            data.len()
        } else {
            sot.checked_add(psot)
                .ok_or_else(|| corrupt("Psot"))?
                .min(data.len())
        };
        let tile = &mut tiles[index];
        let first = !tile.has_header;
        tile.has_header = true;
        loop {
            let marker = r.u16()?;
            if marker == SOD {
                break;
            }
            if is_bare(marker) {
                continue;
            }
            if marker >> 8 != 0xFF {
                return Err(corrupt("no marker"));
            }
            if marker == PPM {
                return Err(corrupt("PPM in a tile-part header"));
            }
            let mut header = std::mem::take(&mut tile.header);
            if !first && matches!(marker, COD | COC | QCD | QCC | RGN) {
                return Err(corrupt("COD in a later tile-part"));
            }
            segment(
                &mut r,
                marker,
                &mut header,
                count,
                &mut unused,
                &mut tile.ppt,
            )?;
            tile.header = header;
        }
        if r.pos > end {
            return Err(corrupt("Psot"));
        }
        let mut body = &data[r.pos..end];
        if psot == 0 && body.ends_with(&EOC.to_be_bytes()) {
            body = &body[..body.len() - 2];
        }
        tile.data.extend_from_slice(body);
        order.push(index);
        r.pos = end;
        at_sot = r.pos + 2 <= data.len() && data[r.pos..r.pos + 2] == SOT.to_be_bytes();
        if at_sot {
            r.pos += 2;
        }
    }
    if !ppm.is_empty() {
        ppm.sort_by_key(|(z, _)| *z);
        let packed: Vec<u8> = ppm.into_iter().flat_map(|(_, d)| d).collect();
        let mut p = Reader {
            data: &packed,
            pos: 0,
        };
        for &index in &order {
            if p.pos >= packed.len() {
                break;
            }
            let n = p.u32()? as usize;
            let bytes = p.bytes(n)?.to_vec();
            tiles[index]
                .packed
                .get_or_insert_with(Vec::new)
                .extend(bytes);
        }
    }
    tiles.iter_mut().for_each(|tile| {
        if !tile.ppt.is_empty() {
            if tile.packed.is_some() {
                return;
            }
            tile.ppt.sort_by_key(|(z, _)| *z);
            tile.packed = Some(
                std::mem::take(&mut tile.ppt)
                    .into_iter()
                    .flat_map(|(_, d)| d)
                    .collect(),
            );
        }
    });
    Ok(Codestream { size, main, tiles })
}

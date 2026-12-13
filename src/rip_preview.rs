//! CPU input for the RIP preview (docs/adr/0090). The input contone planes
//! remain borrowed and the output describes display geometry only.

use crate::error::{Error, Result};
use crate::render::Planar;

/// A nonnegative exact length in micrometres, stored as a reduced fraction.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Micrometres {
    numerator: u64,
    denominator: u64,
}

impl Micrometres {
    pub fn new(numerator: u64, denominator: u64) -> Result<Self> {
        if denominator == 0 {
            return Err(Error::new("a micrometre denominator must be positive"));
        }
        Self::from_wide(u128::from(numerator), u128::from(denominator))
    }

    pub fn components(self) -> [u64; 2] {
        [self.numerator, self.denominator]
    }

    fn from_wide(numerator: u128, denominator: u128) -> Result<Self> {
        let (mut a, mut b) = (numerator, denominator);
        while b != 0 {
            (a, b) = (b, a % b);
        }
        Ok(Self {
            numerator: u64::try_from(numerator / a).map_err(|_| Error::overflow())?,
            denominator: u64::try_from(denominator / a).map_err(|_| Error::overflow())?,
        })
    }

    fn at_sample(self, sample: u16) -> Result<Self> {
        Self::from_wide(
            u128::from(self.numerator) * u128::from(sample),
            u128::from(self.denominator) * 65535,
        )
    }
}

/// The plate and maximum height explicitly supplied for the page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HeightMap<'a> {
    pub plate: &'a [u8],
    pub max_um: Micrometres,
}

/// A rectangle in page pixels, with a top-left origin.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Region {
    pub x: usize,
    pub y: usize,
    pub width: usize,
    pub height: usize,
}

impl Region {
    fn points(self) -> impl Iterator<Item = (usize, usize)> {
        (self.y..self.y + self.height)
            .flat_map(move |y| (self.x..self.x + self.width).map(move |x| (x, y)))
    }

    fn within(self, width: usize, height: usize) -> bool {
        self.width > 0
            && self.height > 0
            && self.x.checked_add(self.width).is_some_and(|x| x <= width)
            && self.y.checked_add(self.height).is_some_and(|y| y <= height)
    }

    fn halo(self, width: usize, height: usize) -> Self {
        let (x, y) = (self.x.saturating_sub(1), self.y.saturating_sub(1));
        let right = (self.x + self.width).saturating_add(1).min(width);
        let bottom = (self.y + self.height).saturating_add(1).min(height);
        Self {
            x,
            y,
            width: right - x,
            height: bottom - y,
        }
    }
}

/// One total-ink decision, distinct from a broken or missing process sample.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InkPixel {
    WithinLimit,
    AboveLimit,
    Invalid,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Vertex {
    pub x_um: Micrometres,
    pub y_um: Micrometres,
    pub height_um: Micrometres,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Surface {
    /// The global rectangle of the vertices, including one neighboring row
    /// or column on each side that has one.
    pub region: Region,
    /// One vertex per pixel center within `region`, in row order.
    pub vertices: Vec<Vertex>,
    /// Indices into `vertices`, for cells whose top-left vertex is in the tile.
    pub triangles: Vec<[u32; 3]>,
}

#[derive(Debug, PartialEq, Eq)]
pub struct PreviewTile {
    pub region: Region,
    /// One decision per core pixel, in row order.
    pub ink: Vec<InkPixel>,
    pub relief: Option<Surface>,
}

pub struct PreviewSource<'a> {
    width: usize,
    height: usize,
    dpi: u32,
    ink_limit: u32,
    process: [Option<&'a [u16]>; 4],
    invalid_ink: bool,
    relief: Option<Relief<'a>>,
}

struct Relief<'a> {
    samples: &'a [u16],
    max_um: Micrometres,
}

impl<'a> PreviewSource<'a> {
    /// Borrows the page's full separations. Use the dpi of its rendering
    /// geometry. Pass a height map only when the job specifies one.
    pub fn new(
        page: &'a Planar,
        dpi: u32,
        tac_percent: u16,
        height_map: Option<HeightMap<'_>>,
    ) -> Result<Self> {
        let (width, height) = (page.width, page.height);
        if width == 0 || height == 0 || dpi == 0 || tac_percent > 400 {
            return Err(Error::new(
                "invalid preview dimensions, dpi or TAC percentage",
            ));
        }
        let pixels = width.checked_mul(height).ok_or_else(Error::overflow)?;
        // The Planar contract places the four process planes before spots.
        // A missing or truncated process plane remains visible as invalid.
        let process: [Option<&[u16]>; 4] = std::array::from_fn(|index| {
            page.planes
                .get(index)
                .filter(|plane| plane.name == [b"CMYK"[index]] && plane.samples.len() <= pixels)
                .map(|plane| plane.samples.as_slice())
        });
        let invalid_ink = process
            .iter()
            .any(|plane| plane.is_none_or(|plane| plane.len() != pixels));
        let relief = height_map
            .map(|height_map| {
                let mut planes = page
                    .planes
                    .iter()
                    .skip(4)
                    .filter(|plane| plane.name == height_map.plate);
                let Some(plane) = planes.next() else {
                    return Err(Error::new("height map plate is missing"));
                };
                if planes.next().is_some() || plane.samples.len() != pixels {
                    return Err(Error::new(
                        "height map plate is repeated or has the wrong size",
                    ));
                }
                Ok(Relief {
                    samples: &plane.samples,
                    max_um: height_map.max_um,
                })
            })
            .transpose()?;
        Ok(Self {
            width,
            height,
            dpi,
            ink_limit: u32::from(tac_percent) * 65535,
            process,
            invalid_ink,
            relief,
        })
    }

    /// True if some process samples are missing or structurally invalid.
    pub fn has_invalid_ink(&self) -> bool {
        self.invalid_ink
    }

    /// Partitions the page so each tile's data fits the given side limit,
    /// including the neighboring pixels when relief is present.
    pub fn regions(&self, max_side: usize) -> Result<impl Iterator<Item = Region>> {
        let (width, height) = (self.width, self.height);
        let halo = self.relief.is_some() && (width > max_side || height > max_side);
        let step = if halo {
            max_side.saturating_sub(2)
        } else {
            max_side
        };
        if step == 0 {
            return Err(Error::new(
                "preview tile limit is too small for the requested view",
            ));
        }
        Ok((0..height).step_by(step).flat_map(move |y| {
            (0..width).step_by(step).map(move |x| Region {
                x,
                y,
                width: step.min(width - x),
                height: step.min(height - y),
            })
        }))
    }

    pub fn tile(&self, region: Region) -> Result<PreviewTile> {
        if !region.within(self.width, self.height) {
            return Err(Error::new("preview tile is outside the page"));
        }
        let mut ink = buffer(region.width * region.height)?;
        ink.extend(
            region
                .points()
                .map(|(x, y)| self.ink_at(y * self.width + x)),
        );
        let relief = self
            .relief
            .as_ref()
            .map(|relief| self.surface(region, relief))
            .transpose()?;
        Ok(PreviewTile {
            region,
            ink,
            relief,
        })
    }

    fn ink_at(&self, at: usize) -> InkPixel {
        let sum = self.process.iter().try_fold(0u32, |sum, plane| {
            Some(sum + u32::from(*plane.and_then(|samples| samples.get(at))?))
        });
        match sum {
            Some(sum) if 100 * sum > self.ink_limit => InkPixel::AboveLimit,
            Some(_) => InkPixel::WithinLimit,
            None => InkPixel::Invalid,
        }
    }

    fn surface(&self, core: Region, relief: &Relief<'_>) -> Result<Surface> {
        let region = core.halo(self.width, self.height);
        let size = region.width * region.height;
        u32::try_from(size - 1).map_err(|_| Error::overflow())?;
        let mut vertices = buffer(size)?;
        let axis = |i: usize| {
            let numerator = (2 * i as u128 + 1) * 12700;
            Micrometres::from_wide(numerator, u128::from(self.dpi))
        };
        for (x, y) in region.points() {
            vertices.push(Vertex {
                x_um: axis(x)?,
                y_um: axis(y)?,
                height_um: relief
                    .max_um
                    .at_sample(relief.samples[y * self.width + x])?,
            });
        }
        let (right, bottom) = (
            (core.x + core.width).min(self.width - 1),
            (core.y + core.height).min(self.height - 1),
        );
        let cells = (right - core.x) * (bottom - core.y);
        let mut triangles = buffer(cells.checked_mul(2).ok_or_else(Error::overflow)?)?;
        for y in core.y..bottom {
            for x in core.x..right {
                let tl = (y - region.y) * region.width + (x - region.x);
                let bl = tl + region.width;
                triangles.push([tl as u32, (tl + 1) as u32, (bl + 1) as u32]);
                triangles.push([tl as u32, (bl + 1) as u32, bl as u32]);
            }
        }
        Ok(Surface {
            region,
            vertices,
            triangles,
        })
    }
}

fn buffer<T>(len: usize) -> Result<Vec<T>> {
    let mut values = Vec::new();
    values
        .try_reserve_exact(len)
        .map_err(|_| Error::new("preview tile is too large"))?;
    Ok(values)
}

#[cfg(test)]
mod tests;

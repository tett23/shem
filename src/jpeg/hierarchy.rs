//! Single-component sequential DCT hierarchies (ITU-T T.81 B.3 and Annex J).

use super::{Frame, Image, corrupt, parse_frame, plane, unsupported};
use crate::error::Result;

pub(super) struct Hierarchy {
    width: u32,
    height: u32,
    component: u8,
    sampling: (usize, usize),
    reference: Option<Reference>,
    expansion: Option<Expansion>,
}

struct Reference {
    width: usize,
    height: usize,
    sampling: (usize, usize),
    samples: Vec<u16>,
}

#[derive(Default)]
struct Expansion {
    horizontal: bool,
    vertical: bool,
}

impl Hierarchy {
    pub(super) fn new(body: &[u8]) -> Result<Self> {
        // B.3.2: a DHP header has the SOF layout, but selects no
        // quantization table and describes the completed image.
        let header = parse_frame(0xC0, body)?;
        let ([component], 8) = (header.components.as_slice(), header.precision) else {
            return Err(unsupported("hierarchy without one 8-bit component"));
        };
        if component.tq != 0 {
            return Err(corrupt("DHP quantization table selector"));
        }
        Ok(Self {
            width: header.width,
            height: header.height,
            component: component.id,
            sampling: (component.h, component.v),
            reference: None,
            expansion: None,
        })
    }

    pub(super) fn expand_next(&mut self, body: &[u8]) -> Result<()> {
        self.expansion = Some(match body {
            [0x10] => Expansion {
                horizontal: true,
                vertical: false,
            },
            [0x01] => Expansion {
                horizontal: false,
                vertical: true,
            },
            [0x11] => Expansion {
                horizontal: true,
                vertical: true,
            },
            _ => return Err(corrupt("EXP segment parameters")),
        });
        Ok(())
    }

    pub(super) fn check_frame(&self, frame: &Frame, height: u32) -> Result<()> {
        if frame.lossless || frame.progressive || frame.coding != super::Coding::Huffman {
            return Err(unsupported("non-sequential Huffman frame in a hierarchy"));
        }
        let ([component], 8) = (frame.components.as_slice(), frame.precision) else {
            return Err(unsupported(
                "hierarchical frame without one 8-bit component",
            ));
        };
        if component.id != self.component {
            return Err(corrupt("frame component does not match DHP"));
        }
        if frame.width > self.width || (self.height != 0 && height > self.height) {
            return Err(corrupt("frame dimensions exceed DHP"));
        }
        match (&self.reference, frame.differential) {
            (None, false) => Ok(()),
            (Some(reference), true) => {
                let (horizontal, vertical) = self.expansion.as_ref().map_or((1, 1), |exp| {
                    (
                        1 + usize::from(exp.horizontal),
                        1 + usize::from(exp.vertical),
                    )
                });
                // The full expansion doubles each selected axis. A frame
                // with an odd size omits the last replicated sample.
                let (width, height) = (frame.width as usize, height as usize);
                if width.div_ceil(horizontal) != reference.width
                    || (horizontal == 2 && width == reference.width)
                    || (height != 0
                        && (height.div_ceil(vertical) != reference.height
                            || (vertical == 2 && height == reference.height)))
                {
                    return Err(corrupt("differential dimensions do not match EXP"));
                }
                Ok(())
            }
            (None, true) => Err(corrupt("differential frame before its reference")),
            (Some(_), false) => Err(corrupt("a second reference frame for the same component")),
        }
    }

    pub(super) fn complete(&mut self, mut frame: Frame) -> Result<()> {
        let component = &mut frame.components[0];
        let (width, height) = (component.width, component.height);
        let sampling = (component.h, component.v);
        let decoded = plane(component, frame.precision, frame.differential)?;
        let mut samples: Vec<u16> = decoded
            .samples
            .chunks_exact(decoded.stride)
            .take(height)
            .flat_map(|row| row[..width].iter().copied())
            .collect();
        if let Some(reference) = self.reference.take() {
            let expansion = self.expansion.take().unwrap_or_default();
            for (y, row) in samples.chunks_exact_mut(width).enumerate() {
                for (x, sample) in row.iter_mut().enumerate() {
                    let base = reference.sample(x, y, &expansion);
                    // The IDCT outputs a signed difference encoded as a
                    // two's complement word. Reconstruction is modulo 2^16.
                    *sample = base.wrapping_add(*sample);
                }
            }
        }
        self.reference = Some(Reference {
            width,
            height,
            sampling,
            samples,
        });
        Ok(())
    }

    pub(super) fn finish(self, adobe: Option<u8>) -> Result<Image> {
        let Some(reference) = self.reference else {
            return Err(corrupt("no hierarchical frame"));
        };
        if self.expansion.is_some() {
            return Err(corrupt("EXP without a differential frame"));
        }
        if reference.width != self.width as usize
            || (self.height != 0 && reference.height != self.height as usize)
            || reference.sampling != self.sampling
        {
            return Err(corrupt("final hierarchical frame does not match DHP"));
        }
        super::transform(1, adobe)?;
        Ok(Image {
            width: self.width,
            height: reference.height as u32,
            components: 1,
            precision: 8,
            samples: reference
                .samples
                .into_iter()
                .map(|sample| (sample as i16).clamp(0, 255) as u8)
                .collect(),
        })
    }
}

impl Reference {
    /// J.1.1.2 expands horizontally first, then vertically. Each axis
    /// truncates before the next, with the right/bottom samples replicated.
    fn sample(&self, x: usize, y: usize, expansion: &Expansion) -> u16 {
        fn average(a: u16, b: u16) -> u16 {
            ((i32::from(a as i16) + i32::from(b as i16)) / 2) as u16
        }
        let horizontal = |row: usize| {
            let row = &self.samples[row * self.width..(row + 1) * self.width];
            if !expansion.horizontal {
                return row[x];
            }
            let i = x / 2;
            if x.is_multiple_of(2) {
                row[i]
            } else {
                average(row[i], row[(i + 1).min(self.width - 1)])
            }
        };
        if !expansion.vertical {
            return horizontal(y);
        }
        let i = y / 2;
        if y.is_multiple_of(2) {
            horizontal(i)
        } else {
            average(horizontal(i), horizontal((i + 1).min(self.height - 1)))
        }
    }
}

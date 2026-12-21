//! Hierarchical JPEG decoding (ITU-T T.81 B.3 and Annex J).

use super::{Frame, Image, corrupt, parse_frame, plane, restore_point_transform, unsupported};
use crate::error::Result;

struct ComponentHierarchy {
    id: u8,
    sampling: (usize, usize),
    reference: Option<Reference>,
}

pub(super) struct Hierarchy {
    width: u32,
    height: u32,
    components: Vec<ComponentHierarchy>,
    expansion: Option<Expansion>,
}

struct Reference {
    width: usize,
    height: usize,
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
        if header.precision != 8 {
            return Err(unsupported("hierarchy without 8-bit precision"));
        }
        if header.components.iter().any(|c| c.tq != 0) {
            return Err(corrupt("DHP quantization table selector"));
        }
        let components = header
            .components
            .into_iter()
            .map(|c| ComponentHierarchy {
                id: c.id,
                sampling: (c.h, c.v),
                reference: None,
            })
            .collect();
        Ok(Self {
            width: header.width,
            height: header.height,
            components,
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
        if frame.precision != 8 {
            return Err(unsupported("hierarchical frame without 8-bit precision"));
        }
        if frame.components.len() != self.components.len() {
            return Err(corrupt("frame components do not match DHP"));
        }
        if frame.width > self.width || (self.height != 0 && height > self.height) {
            return Err(corrupt("frame dimensions exceed DHP"));
        }
        let (horizontal, vertical) = self.expansion.as_ref().map_or((1, 1), |exp| {
            (
                1 + usize::from(exp.horizontal),
                1 + usize::from(exp.vertical),
            )
        });
        for (fc, hc) in frame.components.iter().zip(&self.components) {
            if fc.id != hc.id || (fc.h, fc.v) != hc.sampling {
                return Err(corrupt("frame component does not match DHP"));
            }
            match (&hc.reference, frame.differential) {
                (None, false) => {}
                (Some(reference), true) => {
                    // The full expansion doubles each selected axis. A frame
                    // with an odd size omits the last replicated sample.
                    let comp_w = (frame.width as usize * fc.h).div_ceil(frame.hmax);
                    let comp_h = (height as usize * fc.v).div_ceil(frame.vmax);
                    if comp_w.div_ceil(horizontal) != reference.width
                        || (horizontal == 2 && comp_w == reference.width)
                        || (height != 0
                            && (comp_h.div_ceil(vertical) != reference.height
                                || (vertical == 2 && comp_h == reference.height)))
                    {
                        return Err(corrupt("differential dimensions do not match EXP"));
                    }
                }
                (None, true) => return Err(corrupt("differential frame before its reference")),
                (Some(_), false) => {
                    return Err(corrupt("a second reference frame for the same component"));
                }
            }
        }
        Ok(())
    }

    pub(super) fn complete(&mut self, mut frame: Frame) -> Result<()> {
        let expansion = self.expansion.take().unwrap_or_default();
        for (fc, hc) in frame.components.iter_mut().zip(&mut self.components) {
            let (width, height) = (fc.width, fc.height);
            let mut samples: Vec<u16> = if frame.lossless {
                if !fc.scanned {
                    return Err(corrupt(format!("component {} has no scan", fc.id)));
                }
                let shift = fc.point_transform;
                std::mem::take(&mut fc.plane)
                    .into_iter()
                    .map(|v| {
                        if frame.differential {
                            v.wrapping_shl(shift)
                        } else {
                            restore_point_transform(v, shift, 255)
                        }
                    })
                    .collect()
            } else {
                let decoded = plane(fc, frame.precision, frame.differential)?;
                decoded
                    .samples
                    .chunks_exact(decoded.stride)
                    .take(height)
                    .flat_map(|row| row[..width].iter().copied())
                    .collect()
            };
            if let Some(reference) = hc.reference.take() {
                for (y, row) in samples.chunks_exact_mut(width).enumerate() {
                    for (x, sample) in row.iter_mut().enumerate() {
                        let base = reference.sample(x, y, &expansion);
                        // The IDCT outputs a signed difference encoded as a
                        // two's complement word. Reconstruction is modulo 2^16.
                        *sample = base.wrapping_add(*sample);
                    }
                }
            }
            hc.reference = Some(Reference {
                width,
                height,
                samples,
            });
        }
        Ok(())
    }

    pub(super) fn finish(self, adobe: Option<u8>) -> Result<Image> {
        if self.expansion.is_some() {
            return Err(corrupt("EXP without a differential frame"));
        }
        let hmax = self
            .components
            .iter()
            .map(|c| c.sampling.0)
            .max()
            .unwrap_or(1);
        let vmax = self
            .components
            .iter()
            .map(|c| c.sampling.1)
            .max()
            .unwrap_or(1);
        let references: Vec<(Reference, (usize, usize))> = self
            .components
            .into_iter()
            .map(|c| {
                let reference = c
                    .reference
                    .ok_or_else(|| corrupt("no hierarchical frame"))?;
                Ok((reference, c.sampling))
            })
            .collect::<Result<_>>()?;
        let image_height = if self.height != 0 {
            self.height as usize
        } else {
            references
                .iter()
                .find(|(_, (_, v))| *v == vmax)
                .map(|(r, _)| r.height)
                .ok_or_else(|| corrupt("no hierarchical frame"))?
        };
        for (reference, (h, v)) in &references {
            let expected_w = (self.width as usize * h).div_ceil(hmax);
            let expected_h = (image_height * v).div_ceil(vmax);
            if reference.width != expected_w || reference.height != expected_h {
                return Err(corrupt("final hierarchical frame does not match DHP"));
            }
        }
        let transform = super::transform(references.len(), adobe)?;
        let planes: Vec<(super::Plane, (usize, usize))> = references
            .into_iter()
            .map(|(reference, sampling)| {
                let clamped = reference
                    .samples
                    .into_iter()
                    .map(|sample| u16::from((sample as i16).clamp(0, 255) as u8))
                    .collect();
                (
                    super::Plane {
                        width: reference.width,
                        height: reference.height,
                        stride: reference.width,
                        samples: clamped,
                    },
                    sampling,
                )
            })
            .collect();
        Ok(super::assemble_image(
            self.width,
            image_height as u32,
            8,
            transform,
            hmax,
            vmax,
            &planes,
        ))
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

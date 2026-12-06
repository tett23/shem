//! Embedded Type 1 font programs and charstrings (ADRs 0051 and 0052).

mod charstring;
mod program;
mod tokens;

use super::Segment;
use super::truetype::SimpleEncoding;
use crate::error::{Error, Result};
use crate::fixed::Fixed;

#[cfg(test)]
mod seac_tests;

pub(super) struct Type1(program::Program);

impl Type1 {
    pub(super) fn parse(data: &[u8], lengths: [usize; 3]) -> Result<Self> {
        program::parse(data, lengths).map(Self)
    }

    pub(super) fn glyph_count(&self) -> usize {
        self.0.glyphs.len()
    }

    pub(super) fn gid_by_name(&self, name: &[u8]) -> u16 {
        self.0.names.get(name).copied().unwrap_or(0)
    }

    pub(super) fn builtin_gids(&self) -> &[u16; 256] {
        &self.0.encoding
    }

    pub(super) fn outline(&self, gid: u16) -> Result<Vec<Segment>> {
        let mut steps = 0;
        let glyph = self.glyph(gid, &mut steps)?;
        let Some(seac) = glyph.seac else {
            return Ok(glyph.segments);
        };
        let base = self.seac_component(seac.base, &mut steps)?;
        let accent = self.seac_component(seac.accent, &mut steps)?;
        if glyph.metrics != base.metrics {
            return Err(Error::new(
                "Type 1 seac base metrics do not match composite",
            ));
        }
        let [accent_x, accent_y] = accent.metrics.sidebearing;
        if seac.accent_x != accent_x {
            return Err(Error::new(
                "Type 1 seac accent sidebearing does not match asb",
            ));
        }

        let [base_x, base_y] = base.metrics.sidebearing;
        let [offset_x, offset_y] = seac.offset;
        let dx = base_x.checked_add(offset_x)?.checked_sub(accent_x)?;
        let dy = base_y.checked_add(offset_y)?.checked_sub(accent_y)?;
        let mut segments = base.segments;
        for segment in accent.segments {
            segments.push(translate(segment, dx, dy)?);
        }
        Ok(segments)
    }

    fn glyph(&self, gid: u16, steps: &mut usize) -> Result<charstring::Glyph> {
        let code = self
            .0
            .glyphs
            .get(usize::from(gid))
            .ok_or_else(|| Error::new("Type 1 glyph ID out of range"))?;
        charstring::decode(code, &self.0.subrs, steps)
    }

    fn seac_component(&self, code: u8, steps: &mut usize) -> Result<charstring::Glyph> {
        let name = SimpleEncoding::Standard.glyph_name(code);
        if name.is_empty() {
            return Err(Error::new(format!(
                "Type 1 seac code {code} is undefined in StandardEncoding"
            )));
        }
        let gid = self.gid_by_name(name.as_bytes());
        if gid == 0 {
            return Err(Error::new(format!(
                "Type 1 seac component {name} is missing"
            )));
        }
        let glyph = self.glyph(gid, steps)?;
        if glyph.seac.is_some() {
            return Err(Error::new("Type 1 nested seac component"));
        }
        Ok(glyph)
    }
}

fn translate(segment: Segment, dx: Fixed, dy: Fixed) -> Result<Segment> {
    Ok(match segment {
        Segment::Move(x, y) => Segment::Move(x.checked_add(dx)?, y.checked_add(dy)?),
        Segment::Line(x, y) => Segment::Line(x.checked_add(dx)?, y.checked_add(dy)?),
        Segment::Curve(mut points) => {
            for [x, y] in points.as_chunks_mut::<2>().0 {
                *x = x.checked_add(dx)?;
                *y = y.checked_add(dy)?;
            }
            Segment::Curve(points)
        }
        Segment::Close => Segment::Close,
    })
}

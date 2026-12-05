//! Embedded Type 1 font programs and charstrings (ADR 0051).

mod charstring;
mod program;
mod tokens;

use super::Segment;
use crate::error::{Error, Result};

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
        let code = self
            .0
            .glyphs
            .get(usize::from(gid))
            .ok_or_else(|| Error::new("Type 1 glyph ID out of range"))?;
        charstring::outline(code, &self.0.subrs)
    }
}

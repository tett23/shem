//! The substitutes chosen by the Unicode string of a character code
//! (docs/adr/0077): the string from the glyph name or ToUnicode, the font
//! by the script of the string, and the glyphs, shaped for Devanagari,
//! Bengali and Arabic. A string that the bundled substitutes have no
//! glyph of is drawn with a system font (docs/adr/0078).

use std::sync::Arc;

use super::shape::{self, Context, Face, Script};
use super::substitute::{self, Descriptor, FaceChoice};
use super::system::SystemFont;
use super::to_unicode::ToUnicode;
use super::{OutlineAndExtent, Programs, Segment, extent};
use crate::error::Result;
use crate::fixed::{Fixed, Matrix};

/// Which codes take their string from where (docs/adr/0077).
pub(super) enum Mode {
    /// A simple font: the glyph name of each code, else ToUnicode; for
    /// the codes without a glyph of docs/adr/0067.
    Simple(Box<[Option<Vec<u32>>; 256]>),
    /// A CIDFont of an Adobe character collection: ToUnicode, for the
    /// codes without a glyph of docs/adr/0067.
    Adobe,
    /// Another CIDFont: ToUnicode for every code.
    Other,
}

/// What a font that is not embedded needs to draw by Unicode.
pub(super) struct ByUnicode {
    pub mode: Mode,
    pub to_unicode: Option<ToUnicode>,
    pub base: Vec<u8>,
    pub descriptor: Descriptor,
    /// The region of Noto CJK: by the ordering for an Adobe collection,
    /// else by `Lang`.
    pub region: usize,
    pub vertical: bool,
    pub programs: Arc<Programs>,
}

/// A glyph drawn for a character code: its outline, and the matrix from
/// its glyph space to text space, its offset included.
pub(crate) struct Piece {
    /// The glyph ID, which the tests record.
    #[cfg_attr(not(test), allow(dead_code))]
    pub gid: u16,
    pub outline: OutlineAndExtent,
    pub matrix: Matrix,
}

/// What the renderer decides for the glyph of a code from its
/// neighbours (docs/adr/0077).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Plan {
    pub script: Script,
    /// The text with the characters that were added, and how many were
    /// added before and after it.
    pub text: Vec<u32>,
    pub added: (usize, usize),
    pub context: Context,
}

impl Plan {
    /// The plan of a text without neighbours.
    pub(crate) fn alone(text: &[u32]) -> Plan {
        Plan {
            script: shape::text_script(text, None),
            text: text.to_vec(),
            added: (0, 0),
            context: Context::default(),
        }
    }
}

fn scale(units: u16) -> Result<Fixed> {
    Fixed::ONE.checked_div(Fixed::from_int(i64::from(units))?)
}

/// The matrix from the glyph space of a face to text space, moved by an
/// offset in font units.
fn offset_matrix(units: u16, x: i32, y: i32) -> Result<Matrix> {
    face_matrix(units, units, x, y)
}

/// The matrix from glyph space, in `outline_units` per em, to text space,
/// moved by an offset in `units` per em.
fn face_matrix(outline_units: u16, units: u16, x: i32, y: i32) -> Result<Matrix> {
    let s = scale(outline_units)?;
    let em = Fixed::from_int(i64::from(units))?;
    Ok(Matrix::new([
        s,
        Fixed::ZERO,
        Fixed::ZERO,
        s,
        Fixed::from_int(i64::from(x))?.checked_div(em)?,
        Fixed::from_int(i64::from(y))?.checked_div(em)?,
    ]))
}

impl ByUnicode {
    /// The string of a code, if the code is drawn by Unicode: `gid` is the
    /// glyph of docs/adr/0067, and `raw` the code.
    pub(super) fn text(&self, gid: u16, raw: (usize, u32)) -> Option<Vec<u32>> {
        let from_map = || {
            self.to_unicode
                .as_ref()
                .and_then(|map| map.get(raw.0, raw.1))
        };
        match &self.mode {
            Mode::Simple(_) | Mode::Adobe if gid != 0 => None,
            Mode::Simple(names) => Some(
                usize::try_from(raw.1)
                    .ok()
                    .and_then(|code| names.get(code).cloned().flatten())
                    .or_else(from_map)
                    .unwrap_or_default(),
            ),
            Mode::Adobe => self
                .to_unicode
                .as_ref()?
                .get(raw.0, raw.1)
                .or(Some(Vec::new())),
            Mode::Other => Some(from_map().unwrap_or_default()),
        }
    }

    /// The outline of a glyph of a substitute, shared by the fonts of the
    /// document.
    fn outline(
        &self,
        key: &'static str,
        glyphs: usize,
        gid: u16,
        interpret: impl FnOnce(&mut Vec<Segment>) -> Result<()>,
    ) -> Result<OutlineAndExtent> {
        let outlines = self.programs.substitute_outlines(key, glyphs);
        match outlines.get(usize::from(gid)) {
            Some(cell) => cell
                .get_or_init(|| {
                    let mut out = Vec::new();
                    interpret(&mut out).map(|()| (Arc::from(out.as_slice()), extent(&out)))
                })
                .clone(),
            None => Err(crate::error::Error::new(format!(
                "glyph {gid} is not in the substitute"
            ))),
        }
    }

    /// The pieces of the glyphs of a face, whose outlines are kept under
    /// `key`.
    fn face_pieces(
        &self,
        face: &Face,
        key: &'static str,
        glyphs: &[shape::Shaped],
    ) -> Result<Vec<Piece>> {
        glyphs
            .iter()
            .filter(|g| g.gid != 0)
            .map(|g| {
                Ok(Piece {
                    gid: g.gid,
                    outline: self.outline(key, face.glyph_count(), g.gid, |out| {
                        face.outline_into(g.gid, out)
                    })?,
                    matrix: face_matrix(face.outline_units(), face.units_per_em(), g.x, g.y)?,
                })
            })
            .collect()
    }

    /// The glyphs of a plan, and the warning of the substitute that draws
    /// them: a bundled one, else a system font (docs/adr/0078); nothing
    /// for an empty string.
    pub(super) fn pieces(&self, plan: &Plan) -> Result<(Vec<Piece>, Option<String>)> {
        let (pieces, name) = self.bundled_pieces(plan)?;
        if !pieces.is_empty() {
            return Ok((
                pieces,
                name.map(|name| substitute::warning(&name, &self.base)),
            ));
        }
        self.system_pieces(plan)
    }

    /// The glyphs of a plan in a system font, and its warning; nothing
    /// without a system font that has the glyph of the character that
    /// decides the script (docs/adr/0078).
    fn system_pieces(&self, plan: &Plan) -> Result<(Vec<Piece>, Option<String>)> {
        let own = plan
            .text
            .get(plan.added.0..plan.text.len() - plan.added.1)
            .unwrap_or_default();
        let (Some(index), Some(c), Some(&first)) = (
            self.programs.system_fonts(),
            shape::script_character(own),
            own.first(),
        ) else {
            return Ok((Vec::new(), None));
        };
        let wish = match self.mode {
            Mode::Simple(_) => substitute::simple_wish(&self.base, &self.descriptor),
            Mode::Adobe | Mode::Other => substitute::cid_wish(&self.base, &self.descriptor),
        };
        let Some(system) = index
            .choose(&self.base, wish, Some(c))
            .and_then(|entry| SystemFont::load(entry).ok())
        else {
            return Ok((Vec::new(), None));
        };
        let Some(face) = system.face() else {
            return Ok((Vec::new(), None));
        };
        let glyphs = if shape::is_shaped(plan.script) {
            shape::shape(face, &plan.text, plan.added, plan.script, plan.context)?
        } else {
            vec![shape::Shaped {
                gid: face.glyph(first),
                x: 0,
                y: 0,
                original: true,
            }]
        };
        Ok((
            self.face_pieces(face, system.key, &glyphs)?,
            Some(system.warning(&self.base)),
        ))
    }

    /// The glyphs of a plan in the bundled substitutes, and the name of
    /// the substitute for the warning.
    fn bundled_pieces(&self, plan: &Plan) -> Result<(Vec<Piece>, Option<String>)> {
        let Some(&first) = plan.text.get(plan.added.0) else {
            return Ok((Vec::new(), None));
        };
        let d = &self.descriptor;
        match plan.script {
            Script::Devanagari | Script::Bengali | Script::Arabic => {
                let index = match plan.script {
                    Script::Devanagari => 0,
                    Script::Bengali => 1,
                    _ => 2,
                };
                let choice = substitute::choose_shaped(index, &self.base, d);
                let glyphs = shape::shape(
                    choice.face()?,
                    &plan.text,
                    plan.added,
                    plan.script,
                    plan.context,
                )?;
                Ok((
                    self.face_pieces(choice.face()?, choice.file_name(), &glyphs)?,
                    Some(choice.file_name().to_string()),
                ))
            }
            Script::Han
            | Script::Hiragana
            | Script::Katakana
            | Script::Hangul
            | Script::Bopomofo => {
                let choice = substitute::cjk_of_region(self.region, &self.base, d);
                let gid = choice.unicode_glyph(first, self.vertical)?;
                let pieces = if gid == 0 {
                    Vec::new()
                } else {
                    let cff = choice.cff()?;
                    vec![Piece {
                        gid,
                        outline: self.outline(
                            choice.file_name(),
                            cff.glyph_count(),
                            gid,
                            |out| cff.outline_into(gid, out),
                        )?,
                        matrix: offset_matrix(1000, 0, 0)?,
                    }]
                };
                Ok((pieces, Some(choice.postscript_name())))
            }
            _ => {
                let choice = FaceChoice::Simple(substitute::choose_simple(&self.base, d));
                let gid = choice.face()?.glyph(first);
                let glyph = shape::Shaped {
                    gid,
                    x: 0,
                    y: 0,
                    original: true,
                };
                Ok((
                    self.face_pieces(choice.face()?, choice.file_name(), &[glyph])?,
                    Some(choice.file_name().to_string()),
                ))
            }
        }
    }
}

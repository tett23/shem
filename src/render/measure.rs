//! The reading of a text object before it is drawn, which finds the
//! positions and the Unicode strings of its glyphs for the neighbours of
//! the glyphs that are shaped (docs/adr/0077).

use std::sync::Arc;

use super::text_context::{self, Glyph, MAX_CHARACTERS};
use super::{Measure, Renderer, TextMatrices};
use crate::content::{Op, Operator, ext_gstate};
use crate::error::Result;
use crate::fixed::{Fixed, Matrix};
use crate::font::Font;
use crate::font::shape;
use crate::pdf::Object;

impl Renderer<'_> {
    /// Draws the operators of a content stream; before a text object,
    /// reads it once without drawing if a font of it draws by Unicode.
    pub(super) fn run_ops(&mut self, ops: &[Op<'_>]) -> Result<()> {
        let outer = (self.glyph_serial, std::mem::take(&mut self.glyph_plans));
        let result = ops.iter().enumerate().try_for_each(|(k, op)| {
            crate::stop::check()?;
            if matches!(op.operator, Operator::BeginText) {
                self.prepare_text(&ops[k + 1..])
                    .map_err(|e| e.at_offset(op.offset))?;
            }
            self.dispatch(op)
        });
        (self.glyph_serial, self.glyph_plans) = outer;
        result
    }

    /// A font of the resources, without keeping it or its warning.
    fn peek_font(&self, name: &[u8]) -> Option<Arc<Font>> {
        if let Some(font) = self.fonts.get(name) {
            return Some(font.clone());
        }
        let fonts = self.doc.get_dict(&self.resources, "Font").ok()??;
        self.cache.get(self.doc, fonts.get(name)?).ok()
    }

    /// The font and its size of a graphics state dictionary of the
    /// resources.
    fn ext_gstate_font(&self, name: &[u8]) -> Option<(Arc<Font>, Fixed)> {
        let states = self.doc.get_dict(&self.resources, "ExtGState").ok()??;
        let Object::Dict(dict) = self.doc.resolve(states.get(name)?).ok()? else {
            return None;
        };
        let (font, size) = ext_gstate::settings(self.doc, &dict).ok()?.font?;
        Some((self.cache.get(self.doc, &Object::Ref(font)).ok()?, size))
    }

    /// Whether a font of a text object, `body` the operators after `BT`,
    /// may draw by Unicode.
    fn may_draw_by_unicode(&self, body: &[Op<'_>]) -> bool {
        self.state
            .font
            .as_ref()
            .is_some_and(|f| f.draws_by_unicode())
            || body.iter().any(|op| match &op.operator {
                Operator::Font(name, _) => {
                    self.peek_font(name).is_some_and(|f| f.draws_by_unicode())
                }
                Operator::ExtGState(name) => self
                    .ext_gstate_font(name)
                    .is_some_and(|(f, _)| f.draws_by_unicode()),
                _ => false,
            })
    }

    /// Reads the text object after `BT` without drawing, and keeps the
    /// plans of its glyphs if one of them may be shaped (docs/adr/0077).
    fn prepare_text(&mut self, rest: &[Op<'_>]) -> Result<()> {
        self.glyph_serial = 0;
        self.glyph_plans = Vec::new();
        let end = rest
            .iter()
            .position(|op| matches!(op.operator, Operator::EndText))
            .unwrap_or(rest.len());
        let body = &rest[..end];
        if !self.may_draw_by_unicode(body) {
            return Ok(());
        }
        let state = self.state.clone();
        let text = self.text;
        let fonts = self.fonts.clone();
        let substitutions = self.substitutions.len();
        self.text = Some(TextMatrices::new(Matrix::IDENTITY));
        self.measure = Some(Measure::default());
        let mut saved = Vec::new();
        let mut result = Ok(());
        for op in body {
            let done = match &op.operator {
                Operator::Save => {
                    saved.push((self.state.clone(), self.text));
                    Ok(())
                }
                Operator::Restore => {
                    if let Some((state, text)) = saved.pop() {
                        self.state = state;
                        self.text = text;
                    }
                    Ok(())
                }
                Operator::RenderMode(mode) => {
                    self.state.render_mode = *mode;
                    Ok(())
                }
                Operator::ExtGState(name) => {
                    if let Some((font, size)) = self.ext_gstate_font(name) {
                        self.state.font = Some(font);
                        self.state.font_size = size;
                    }
                    Ok(())
                }
                Operator::Concat(_)
                | Operator::Font(..)
                | Operator::HScale(_)
                | Operator::CharacterSpacing(_)
                | Operator::WordSpacing(_)
                | Operator::Leading(_)
                | Operator::Rise(_)
                | Operator::TextMatrix(_)
                | Operator::MoveText(..)
                | Operator::MoveTextSetLeading(..)
                | Operator::NextTextLine
                | Operator::ShowText(_)
                | Operator::ShowTextArray(_)
                | Operator::ShowTextNextLine(_)
                | Operator::ShowTextWithSpacing(..) => self.op(&op.operator),
                _ => Ok(()),
            };
            // What cannot be read here fails when it is drawn.
            if let Err(e) = done
                && e.message() == text_context::too_many().message()
            {
                result = Err(e.at_offset(op.offset));
                break;
            }
        }
        let measure = self.measure.take().unwrap_or_default();
        self.state = state;
        self.text = text;
        self.fonts = fonts;
        self.substitutions.truncate(substitutions);
        self.glyph_serial = 0;
        result?;
        if measure.shaped {
            self.glyph_plans = text_context::plans(&measure.glyphs);
        }
        Ok(())
    }

    /// Keeps a glyph measured before its text object is drawn.
    pub(super) fn record_glyph(&mut self, glyph: Glyph) -> Result<()> {
        let measure = self
            .measure
            .as_mut()
            .expect("glyphs are recorded while a text object is measured");
        measure.count += 1;
        measure.shaped |= glyph.text.as_deref().is_some_and(shape::may_be_shaped);
        if measure.count > MAX_CHARACTERS {
            if measure.shaped {
                return Err(text_context::too_many());
            }
            return Ok(());
        }
        measure.glyphs.push(glyph);
        Ok(())
    }
}

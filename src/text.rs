//! Local extraction of PDF text in content order (ADR 0089).

mod cli;
pub(crate) use cli::run;

use std::collections::BTreeMap;
use std::ops::RangeInclusive;
use std::sync::Arc;

use crate::content::{self, Operator, Text, TextItem};
use crate::error::{Error, Result};
use crate::fixed::{Fixed, Matrix};
use crate::font::extract::TextFont;
use crate::pdf::{Dict, Document, Object, Ref};
use crate::render::{MAX_FORM_BYTES_IN_PAGE, MAX_FORM_DEPTH, MAX_FORMS_IN_PAGE, MAX_Q_DEPTH};

/// One text run, in content order. Its rectangle is in PDF page user
/// coordinates as lower-left x/y, upper-right x/y.
#[derive(Debug, PartialEq, Eq)]
pub struct Run {
    pub order: usize,
    pub text: String,
    pub rect: [Fixed; 4],
    pub source: &'static str,
    pub starts_line: bool,
}

/// A diagnostic of a page, or of a text-showing operator within it.
#[derive(Debug, PartialEq, Eq)]
pub struct Issue {
    pub page: usize,
    pub object: Option<u32>,
    pub offset: Option<usize>,
    pub reason: &'static str,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Page {
    pub page: usize,
    pub runs: Vec<Run>,
    pub diagnostics: Vec<Issue>,
}

impl Page {
    /// Lines in content order, with no spaces inferred from glyph positions.
    pub fn lines(&self) -> Vec<String> {
        self.line_runs()
            .into_iter()
            .map(|line| line.into_iter().map(|(_, text)| text).collect())
            .collect()
    }

    fn line_runs(&self) -> Vec<Vec<(&Run, &str)>> {
        let mut lines = Vec::new();
        for run in &self.runs {
            for (index, text) in run.text.split('\n').enumerate() {
                if index != 0 || run.starts_line || lines.is_empty() {
                    lines.push(Vec::new());
                }
                lines.last_mut().unwrap().push((run, text));
            }
        }
        lines
    }
}

/// Extracts the selected 1-based inclusive page range, or all pages.
pub fn extract(doc: &Document, pages: Option<RangeInclusive<usize>>) -> Result<Vec<Page>> {
    let pages_in_file = doc.pages()?;
    if pages_in_file.is_empty() && pages.is_none() {
        return Ok(Vec::new());
    }
    let range = pages.unwrap_or(1..=pages_in_file.len());
    if *range.start() == 0 || range.is_empty() || *range.end() > pages_in_file.len() {
        return Err(Error::new("page range is outside the PDF"));
    }
    let mut fonts = BTreeMap::new();
    range
        .map(|page| {
            let pdf = &pages_in_file[page - 1];
            let mut extract = Extractor {
                doc,
                fonts: &mut fonts,
                page_resources: &pdf.resources,
                marks: Vec::new(),
                active_actual: None,
                previous: None,
                new_line: false,
                forms: 0,
                form_bytes: 0,
                page: Page {
                    page,
                    runs: Vec::new(),
                    diagnostics: Vec::new(),
                },
            };
            extract
                .stream(
                    &pdf.contents,
                    &pdf.resources,
                    Some(pdf.object),
                    State::default(),
                    0,
                )
                .map_err(|e| e.at_object(pdf.object).at_page(page))?;
            if extract.page.runs.is_empty() {
                extract.page.diagnostics.push(Issue {
                    page,
                    object: None,
                    offset: None,
                    reason: "no_text",
                });
            }
            Ok(extract.page)
        })
        .collect()
}

#[derive(Clone)]
struct State {
    ctm: Matrix,
    font: Option<Arc<TextFont>>,
    size: Fixed,
    horizontal: Fixed,
    character: Fixed,
    word: Fixed,
    rise: Fixed,
    leading: Fixed,
}

impl Default for State {
    fn default() -> Self {
        Self {
            ctm: Matrix::IDENTITY,
            font: None,
            size: Fixed::ZERO,
            horizontal: Fixed::ONE,
            character: Fixed::ZERO,
            word: Fixed::ZERO,
            rise: Fixed::ZERO,
            leading: Fixed::ZERO,
        }
    }
}

struct Mark {
    actual: Option<String>,
    run: Option<usize>,
}

#[derive(Clone, Copy)]
struct Baseline {
    matrix: Matrix,
    size: Fixed,
    vertical: bool,
}

impl Baseline {
    fn breaks_at(self, next: Self) -> Result<bool> {
        let (dx, dy) = (
            next.matrix.e.checked_sub(self.matrix.e)?,
            next.matrix.f.checked_sub(self.matrix.f)?,
        );
        // Compare in the previous glyph's text units, across its writing axis.
        let det = self.matrix.det()?;
        if det == Fixed::ZERO || self.size == Fixed::ZERO {
            return Ok(false);
        }
        let cross = if self.vertical {
            dx.checked_mul(self.matrix.d)?
                .checked_sub(dy.checked_mul(self.matrix.c)?)?
        } else {
            dy.checked_mul(self.matrix.a)?
                .checked_sub(dx.checked_mul(self.matrix.b)?)?
        };
        let delta = cross.checked_div(det)?.raw().unsigned_abs();
        Ok(u128::from(delta) * 2 >= u128::from(self.size.raw().unsigned_abs()))
    }
}

struct Extractor<'d, 'f> {
    doc: &'d Document,
    fonts: &'f mut BTreeMap<Ref, Arc<TextFont>>,
    page_resources: &'d Dict,
    marks: Vec<Mark>,
    active_actual: Option<usize>,
    previous: Option<Baseline>,
    new_line: bool,
    forms: usize,
    form_bytes: usize,
    page: Page,
}

fn fraction(value: Fixed, divisor: i64) -> Result<Fixed> {
    value.checked_div(Fixed::from_int(divisor)?)
}

impl Extractor<'_, '_> {
    fn font(&mut self, object: &Object) -> Result<Arc<TextFont>> {
        let Object::Ref(reference) = object else {
            return TextFont::load(self.doc, object).map(Arc::new);
        };
        match self.fonts.entry(*reference) {
            std::collections::btree_map::Entry::Occupied(entry) => Ok(Arc::clone(entry.get())),
            std::collections::btree_map::Entry::Vacant(entry) => Ok(Arc::clone(
                entry.insert(Arc::new(TextFont::load(self.doc, object)?)),
            )),
        }
    }

    fn stream(
        &mut self,
        bytes: &[u8],
        resources: &Dict,
        object: Option<u32>,
        mut state: State,
        depth: usize,
    ) -> Result<()> {
        let mut ops = Vec::new();
        let spaces = content::space_components(self.doc, Some(resources));
        content::parse_into_with_spaces(bytes, &mut ops, self.doc.version(), &spaces)?;
        content::check_resources(self.doc, resources, &ops)?;
        let fonts = self.doc.get_dict(resources, "Font")?.unwrap_or_default();
        let objects = self.doc.get_dict(resources, "XObject")?.unwrap_or_default();
        let properties = self
            .doc
            .get_dict(resources, "Properties")?
            .unwrap_or_default();
        let graphics = self
            .doc
            .get_dict(resources, "ExtGState")?
            .unwrap_or_default();
        let mut stack = Vec::new();
        let mut position = Matrix::IDENTITY;
        let mut line = Matrix::IDENTITY;
        for op in ops {
            let result = (|| {
                use Operator::*;
                match op.operator {
                    Save => {
                        if stack.len() >= MAX_Q_DEPTH {
                            return Err(Error::new("graphics states nested too deeply"));
                        }
                        stack.push(state.clone());
                    }
                    Restore => state = stack.pop().expect("the parser checked q/Q"),
                    Concat(m) => state.ctm = m.concat(&state.ctm)?,
                    BeginText => {
                        position = Matrix::IDENTITY;
                        line = position;
                    }
                    Font(name, size) => {
                        state.font = Some(self.font(&fonts[name.as_ref()])?);
                        state.size = size;
                    }
                    ExtGState(name) => {
                        let dict = graphics
                            .get(name.as_ref())
                            .ok_or_else(|| Error::new("no ExtGState in the resources"))?;
                        let dict = self.doc.resolve(dict)?;
                        let dict = dict
                            .as_dict()
                            .ok_or_else(|| Error::new("malformed ExtGState"))?;
                        if let Some(font) = content::ext_gstate::settings(self.doc, dict)?.font {
                            state.font = Some(self.font(&Object::Ref(font.0))?);
                            state.size = font.1;
                        }
                    }
                    HScale(scale) => state.horizontal = fraction(scale, 100)?,
                    CharacterSpacing(spacing) => state.character = spacing,
                    WordSpacing(spacing) => state.word = spacing,
                    Leading(leading) => state.leading = leading,
                    Rise(rise) => state.rise = rise,
                    TextMatrix(matrix) => {
                        position = matrix;
                        line = matrix;
                    }
                    MoveText(x, y) | MoveTextSetLeading(x, y) => {
                        if matches!(op.operator, MoveTextSetLeading(..)) {
                            state.leading = y.checked_neg()?;
                        }
                        self.move_line(&mut position, &mut line, x, y)?;
                    }
                    NextTextLine => self.move_line(
                        &mut position,
                        &mut line,
                        Fixed::ZERO,
                        state.leading.checked_neg()?,
                    )?,
                    ShowText(text) => self.show(&text, &state, &mut position, object, op.offset)?,
                    ShowTextArray(items) => {
                        for item in items {
                            match item {
                                TextItem::Text(text) => {
                                    self.show(&text, &state, &mut position, object, op.offset)?
                                }
                                TextItem::Adjustment(value) => {
                                    let font = state
                                        .font
                                        .as_ref()
                                        .ok_or_else(|| Error::new("TJ without a font"))?;
                                    let step = fraction(value, 1000)?
                                        .checked_mul(state.size)?
                                        .checked_neg()?;
                                    advance(
                                        &mut position,
                                        state.horizontal,
                                        font.vertical(),
                                        step,
                                    )?;
                                }
                            }
                        }
                    }
                    ShowTextNextLine(text) => {
                        self.move_line(
                            &mut position,
                            &mut line,
                            Fixed::ZERO,
                            state.leading.checked_neg()?,
                        )?;
                        self.show(&text, &state, &mut position, object, op.offset)?;
                    }
                    ShowTextWithSpacing(word, character, text) => {
                        state.word = word;
                        state.character = character;
                        self.move_line(
                            &mut position,
                            &mut line,
                            Fixed::ZERO,
                            state.leading.checked_neg()?,
                        )?;
                        self.show(&text, &state, &mut position, object, op.offset)?;
                    }
                    Do(name) => self.form(&objects[name.as_ref()], &state, depth)?,
                    InlineImage(_) => self.actual_image(state.ctm)?,
                    BeginMarked | BeginOptional(_) => self.marks.push(Mark {
                        actual: None,
                        run: None,
                    }),
                    BeginMarkedWithProperties(property) => {
                        let dict = match *property {
                            Object::Dict(d) => Some(d),
                            Object::Name(name) => properties
                                .get(&name)
                                .map(|o| self.doc.resolve(o))
                                .transpose()?
                                .and_then(|o| {
                                    if let Object::Dict(d) = o {
                                        Some(d)
                                    } else {
                                        None
                                    }
                                }),
                            _ => unreachable!("the parser checked BDC"),
                        };
                        let actual = dict
                            .as_ref()
                            .map(|d| self.doc.get(d, "ActualText"))
                            .transpose()?
                            .flatten()
                            .and_then(|o| {
                                if let Object::String(bytes) = o {
                                    actual_text(bytes)
                                } else {
                                    None
                                }
                            });
                        if actual.is_some() && self.active_actual.is_none() {
                            self.active_actual = Some(self.marks.len());
                        }
                        self.marks.push(Mark { actual, run: None });
                    }
                    EndMarked => self.end_mark(state.ctm),
                    _ => {}
                }
                Ok::<(), Error>(())
            })();
            result.map_err(|e| e.at_offset(op.offset))?;
        }
        Ok(())
    }

    fn form(&mut self, reference: &Object, state: &State, depth: usize) -> Result<()> {
        let (Object::Stream(form), resolved) = self.doc.resolve_with_ref(reference)? else {
            return Err(Error::new("XObject is not a stream"));
        };
        match self
            .doc
            .get(&form.dict, "Subtype")?
            .as_ref()
            .and_then(Object::as_name)
        {
            Some(b"Image") => return self.actual_image(state.ctm),
            Some(b"Form") => {}
            _ => return Err(Error::new("unsupported or missing XObject Subtype")),
        }
        if self.doc.get(&form.dict, "Ref")?.is_some()
            || self
                .doc
                .get(&form.dict, "FormType")?
                .is_some_and(|kind| kind != Object::Int(1))
        {
            return Err(Error::new("unsupported Form XObject"));
        }
        let bbox = self
            .doc
            .get(&form.dict, "BBox")?
            .ok_or_else(|| Error::new("a Form without BBox"))?;
        self.doc.rectangle(&bbox)?;
        if depth >= MAX_FORM_DEPTH || self.forms >= MAX_FORMS_IN_PAGE {
            return Err(Error::new("Form XObject interpretation limit exceeded"));
        }
        self.forms += 1;
        let content = self
            .doc
            .stream_data_with_limit(&form, MAX_FORM_BYTES_IN_PAGE - self.form_bytes)?;
        self.form_bytes += content.len();
        let mut state = state.clone();
        if let Some(value) = self.doc.get(&form.dict, "Matrix")? {
            let Object::Array(values) = value else {
                return Err(Error::new("malformed Form Matrix"));
            };
            let [a, b, c, d, e, f] = values.as_slice() else {
                return Err(Error::new("malformed Form Matrix"));
            };
            let n = |object| self.doc.number(object);
            state.ctm =
                Matrix::new([n(a)?, n(b)?, n(c)?, n(d)?, n(e)?, n(f)?]).concat(&state.ctm)?;
        }
        let resources = self.doc.get_dict(&form.dict, "Resources")?;
        let empty = Dict::new();
        let fallback = if self.doc.version() < (2, 0) {
            self.page_resources
        } else {
            &empty
        };
        self.stream(
            &content,
            resources.as_ref().unwrap_or(fallback),
            resolved.map(|r| r.num),
            state,
            depth + 1,
        )
        .map_err(|e| match resolved {
            Some(reference) => e.at_object(reference.num),
            None => e,
        })
    }

    fn move_line(
        &mut self,
        position: &mut Matrix,
        line: &mut Matrix,
        x: Fixed,
        y: Fixed,
    ) -> Result<()> {
        *line = Matrix::translation(x, y).concat(line)?;
        *position = *line;
        self.new_line = true;
        Ok(())
    }

    fn show(
        &mut self,
        text: &Text,
        state: &State,
        position: &mut Matrix,
        object: Option<u32>,
        offset: usize,
    ) -> Result<()> {
        let font = state
            .font
            .as_ref()
            .ok_or_else(|| Error::new("text-showing operator without a font"))?;
        let mut bytes = text.bytes();
        let mut previous_run = None;
        let actual = self.active_actual;
        while let Some(character) = font.next(&mut bytes)? {
            let width = fraction(font.width(character.cid), 1000)?;
            let (advance_em, shift_x, shift_y) = if font.vertical() {
                let (height, vx, vy) = font.vertical_metrics(character.cid)?;
                (
                    fraction(height, 1000)?,
                    fraction(vx, 1000)?.checked_neg()?,
                    fraction(vy, 1000)?.checked_neg()?,
                )
            } else {
                (width, Fixed::ZERO, Fixed::ZERO)
            };
            let matrix = position.concat(&state.ctm)?;
            let baseline = Baseline {
                matrix,
                size: state.size,
                vertical: font.vertical(),
            };
            let starts_line = self.new_line
                || self
                    .previous
                    .map(|prev| prev.breaks_at(baseline))
                    .transpose()?
                    .unwrap_or(false);
            self.new_line = false;
            self.previous = Some(baseline);
            let scale = Matrix::new([
                state.size.checked_mul(state.horizontal)?,
                Fixed::ZERO,
                Fixed::ZERO,
                state.size,
                Fixed::ZERO,
                state.rise,
            ]);
            let glyph = Matrix::translation(shift_x, shift_y)
                .concat(&scale)?
                .concat(&matrix)?;
            let rect = rectangle(glyph, width)?;
            if let Some(index) = actual {
                self.actual_run(index, rect, starts_line);
            } else {
                let (text, source) = character.text.unwrap_or_else(|| {
                    self.page.diagnostics.push(Issue {
                        page: self.page.page,
                        object,
                        offset: Some(offset),
                        reason: "unmapped_code",
                    });
                    ("\u{fffd}".into(), "replacement")
                });
                if previous_run == Some(source) && !starts_line {
                    let run = self.page.runs.last_mut().unwrap();
                    run.text.push_str(&text);
                    merge(&mut run.rect, rect);
                } else {
                    self.push(text, rect, source, starts_line);
                    previous_run = Some(source);
                }
            }
            let mut step = advance_em
                .checked_mul(state.size)?
                .checked_add(state.character)?;
            if character.word_space {
                step = step.checked_add(state.word)?;
            }
            advance(position, state.horizontal, font.vertical(), step)?;
        }
        Ok(())
    }

    fn actual_run(&mut self, index: usize, rect: [Fixed; 4], starts_line: bool) {
        let mark = &mut self.marks[index];
        if let Some(run) = mark.run {
            merge(&mut self.page.runs[run].rect, rect);
        } else {
            mark.run = Some(self.page.runs.len());
            let text = mark.actual.as_ref().unwrap().clone();
            self.push(text, rect, "ActualText", starts_line);
        }
    }

    fn actual_image(&mut self, ctm: Matrix) -> Result<()> {
        if let Some(index) = self.active_actual {
            let rect = rectangle(ctm, Fixed::ONE)?;
            self.actual_run(index, rect, self.new_line);
            self.new_line = false;
        }
        Ok(())
    }

    fn end_mark(&mut self, ctm: Matrix) {
        let mark = self.marks.pop().expect("the parser checked BMC/BDC/EMC");
        if self.active_actual == Some(self.marks.len()) {
            self.active_actual = None;
            if mark.run.is_none()
                && let Some(text) = mark.actual
            {
                let rect = [ctm.e, ctm.f, ctm.e, ctm.f];
                self.push(text, rect, "ActualText", self.new_line);
                self.new_line = false;
            }
        }
    }

    fn push(&mut self, text: String, rect: [Fixed; 4], source: &'static str, starts_line: bool) {
        let order = self.page.runs.len() + 1;
        self.page.runs.push(Run {
            order,
            text,
            rect,
            source,
            starts_line: order == 1 || starts_line,
        });
    }
}

fn advance(position: &mut Matrix, horizontal: Fixed, vertical: bool, step: Fixed) -> Result<()> {
    let shift = if vertical {
        Matrix::translation(Fixed::ZERO, step)
    } else {
        Matrix::translation(step.checked_mul(horizontal)?, Fixed::ZERO)
    };
    *position = shift.concat(position)?;
    Ok(())
}

fn rectangle(glyph: Matrix, width: Fixed) -> Result<[Fixed; 4]> {
    let mut rect = [glyph.e, glyph.f, glyph.e, glyph.f];
    for (x, y) in [
        (width, Fixed::ZERO),
        (Fixed::ZERO, Fixed::ONE),
        (width, Fixed::ONE),
    ] {
        let (x, y) = glyph.apply(x, y)?;
        merge(&mut rect, [x, y, x, y]);
    }
    Ok(rect)
}

fn merge(a: &mut [Fixed; 4], b: [Fixed; 4]) {
    a[0] = a[0].min(b[0]);
    a[1] = a[1].min(b[1]);
    a[2] = a[2].max(b[2]);
    a[3] = a[3].max(b[3]);
}

fn actual_text(bytes: Vec<u8>) -> Option<String> {
    if let Some(utf16) = bytes.strip_prefix(&[0xfe, 0xff]) {
        if !utf16.len().is_multiple_of(2) {
            return None;
        }
        return char::decode_utf16(
            utf16
                .chunks_exact(2)
                .map(|w| u16::from_be_bytes([w[0], w[1]])),
        )
        .collect::<std::result::Result<String, _>>()
        .ok();
    }
    if let Some(utf8) = bytes.strip_prefix(&[0xef, 0xbb, 0xbf]) {
        return std::str::from_utf8(utf8).ok().map(str::to_owned);
    }
    bytes.into_iter().map(crate::pdf::pdf_doc_char).collect()
}

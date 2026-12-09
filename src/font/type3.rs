//! Type3 fonts: glyphs drawn by procedures of content (docs/adr/0075).

use std::sync::{Arc, OnceLock};

use super::encoding::EncodingDictionary;
use crate::content::{GlyphKind, Op, parse_glyph_procedure};
use crate::error::{Error, Result};
use crate::fixed::Matrix;
use crate::pdf::{Dict, Document, Object};

/// The parsed procedure of a glyph.
pub struct GlyphProcedure {
    pub kind: GlyphKind,
    /// The operators after `d0` or `d1`.
    pub ops: Vec<Op<'static>>,
}

/// A procedure of the `CharProcs`, parsed at its first use; an error is
/// kept too.
struct Procedure {
    object: Object,
    parsed: OnceLock<Result<Arc<GlyphProcedure>>>,
}

/// What a Type3 font adds to a simple font: its `FontMatrix`, its
/// `Resources`, and the procedures of its glyphs.
pub struct Type3 {
    matrix: Matrix,
    resources: Option<Dict>,
    procedures: Vec<Procedure>,
    /// The index in `procedures` of the procedure of each code, if the
    /// code has a name in the `Encoding` and the name is in `CharProcs`.
    codes: Box<[Option<u16>; 256]>,
}

fn matrix(doc: &Document, font: &Dict) -> Result<Matrix> {
    let malformed = || Error::new("a Type3 FontMatrix is not an array of six numbers");
    let Some(Object::Array(values)) = doc.get(font, "FontMatrix")? else {
        return Err(malformed());
    };
    if values.len() != 6 {
        return Err(malformed());
    }
    let v = values
        .iter()
        .map(|value| doc.number(value))
        .collect::<Result<Vec<_>>>()?;
    Ok(Matrix::new([v[0], v[1], v[2], v[3], v[4], v[5]]))
}

impl Type3 {
    /// Reads `FontMatrix`, `FontBBox`, `CharProcs`, `Encoding` (with
    /// `Differences`) and `Resources`.
    pub(super) fn load(doc: &Document, font: &Dict) -> Result<Type3> {
        let matrix = matrix(doc, font)?;
        let bbox = doc
            .get(font, "FontBBox")?
            .ok_or_else(|| Error::new("a Type3 font without a FontBBox"))?;
        doc.rectangle(&bbox)?;
        let procs = doc
            .get_dict(font, "CharProcs")?
            .ok_or_else(|| Error::new("a Type3 font without CharProcs"))?;
        let encoding = match doc.get(font, "Encoding")? {
            Some(Object::Dict(dict)) if doc.get(&dict, "Differences")?.is_some() => {
                EncodingDictionary::load(doc, &dict)?
            }
            _ => {
                return Err(Error::new(
                    "a Type3 font without an Encoding with Differences",
                ));
            }
        };
        let names = encoding.type3_glyph_names();
        let mut procedures: Vec<(&[u8], Procedure)> = Vec::new();
        let codes = names.map(|name| {
            let name = name?;
            let object = procs.get(name)?;
            let index = procedures
                .iter()
                .position(|(known, _)| *known == name)
                .unwrap_or_else(|| {
                    procedures.push((
                        name,
                        Procedure {
                            object: object.clone(),
                            parsed: OnceLock::new(),
                        },
                    ));
                    procedures.len() - 1
                });
            Some(index as u16)
        });
        let procedures = procedures.into_iter().map(|(_, p)| p).collect();
        Ok(Type3 {
            matrix,
            resources: doc.get_dict(font, "Resources")?,
            procedures,
            codes: Box::new(codes),
        })
    }

    /// The `FontMatrix`.
    pub fn matrix(&self) -> Matrix {
        self.matrix
    }

    /// The `Resources` of the font, if it has them.
    pub fn resources(&self) -> Option<&Dict> {
        self.resources.as_ref()
    }

    /// The procedure of a code, parsed once and kept (docs/adr/0011), or
    /// `None` if the code has none.
    pub fn procedure(&self, doc: &Document, code: u16) -> Result<Option<Arc<GlyphProcedure>>> {
        let Some(index) = self.codes.get(usize::from(code)).copied().flatten() else {
            return Ok(None);
        };
        let procedure = &self.procedures[usize::from(index)];
        procedure
            .parsed
            .get_or_init(|| {
                let Object::Stream(stream) = doc.resolve(&procedure.object)? else {
                    return Err(Error::new("a Type3 glyph procedure is not a stream"));
                };
                let content = doc.stream_data(&stream)?;
                let spaces = crate::content::space_components(doc, self.resources.as_ref());
                let (kind, ops) = parse_glyph_procedure(&content, doc.version(), &spaces)?;
                Ok(Arc::new(GlyphProcedure {
                    kind,
                    ops: ops.into_iter().map(Op::into_owned).collect(),
                }))
            })
            .clone()
            .map(Some)
    }
}

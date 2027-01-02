//! The rectangles of annotations of ISO 15930-7:2010 clause 6.17
//! (docs/adr/0150).

use std::collections::BTreeSet;

use crate::error::Result;
use crate::fixed::Fixed;
use crate::pdf::{Dict, Document, Object, Page};

use super::{PdfRuleResult, Verdict};

const CLAUSE: &str = "6.17";
const ANNOTATION: &str = "annotation-rect";
const PRINTER_MARK: &str = "printer-mark-rect";

type Rect = [Fixed; 4];

/// A box of the page by its name; an error is the reason why the box
/// cannot be read.
type Frame = std::result::Result<Option<(&'static str, Rect)>, String>;

pub(super) fn inspect(doc: &Document, pages: &[Page]) -> Vec<PdfRuleResult> {
    let mut checker = Checker {
        doc,
        crop_boxes: None,
        outside: BTreeSet::new(),
        findings: Vec::new(),
    };
    for page in pages {
        checker.page(page);
    }
    for id in [ANNOTATION, PRINTER_MARK] {
        if !checker.findings.iter().any(|finding| finding.id == id) {
            let verdict = if checker.outside.contains(id) {
                Verdict::Satisfied
            } else {
                Verdict::NotApplicable
            };
            checker.findings.push(PdfRuleResult::normative(
                id, CLAUSE, None, None, verdict, None,
            ));
        }
    }
    checker.findings
}

struct Checker<'a> {
    doc: &'a Document,
    /// The CropBox of every page, read for the first page that needs it.
    crop_boxes: Option<Result<Vec<Result<Option<Rect>>>>>,
    /// The rules that an annotation satisfies.
    outside: BTreeSet<&'static str>,
    findings: Vec<PdfRuleResult>,
}

impl Checker<'_> {
    fn page(&mut self, page: &Page) {
        const BOTH: &[&str] = &[ANNOTATION, PRINTER_MARK];
        let Ok(dict) = self.doc.page_dictionary(page) else {
            self.unreadable(BOTH, page, page.object, "cannot read the page".into());
            return;
        };
        let items = match self.doc.get(&dict, "Annots") {
            Ok(None) => return,
            Ok(Some(Object::Array(items))) if items.is_empty() => return,
            Ok(Some(Object::Array(items))) => items,
            _ => {
                self.unreadable(BOTH, page, page.object, "cannot read Annots".into());
                return;
            }
        };
        let trimmed = self.first_box(&dict, &["TrimBox", "ArtBox"]);
        let sheet = self.sheet(&dict, page);
        for item in items {
            let Ok((Object::Dict(annotation), reference)) = self.doc.resolve_with_ref(&item) else {
                self.unreadable(
                    BOTH,
                    page,
                    page.object,
                    "cannot read an entry of Annots".into(),
                );
                continue;
            };
            let object = reference.map_or(page.object, |reference| reference.num);
            let Ok(Some(Object::Name(subtype))) = self.doc.get(&annotation, "Subtype") else {
                let reason = "cannot read the Subtype of an annotation";
                self.unreadable(BOTH, page, object, reason.into());
                continue;
            };
            let (id, frame) = match subtype.as_slice() {
                b"TrapNet" => continue,
                b"PrinterMark" => (PRINTER_MARK, &trimmed),
                _ => (ANNOTATION, &sheet),
            };
            let subtype = String::from_utf8_lossy(&subtype);
            let rect = annotation
                .get(b"Rect".as_slice())
                .and_then(|rect| self.doc.rectangle(rect).ok());
            let Some(rect) = rect else {
                let reason = format!("cannot read the Rect of a {subtype} annotation");
                self.unreadable(&[id], page, object, reason);
                continue;
            };
            match frame {
                Err(reason) => self.unreadable(&[id], page, object, reason.clone()),
                Ok(Some((name, frame))) if overlap(&rect, frame) => self.record(
                    id,
                    page,
                    object,
                    Verdict::Violation,
                    format!("a {subtype} annotation overlaps the {name}"),
                ),
                Ok(_) => {
                    self.outside.insert(id);
                }
            }
        }
    }

    fn record(
        &mut self,
        id: &'static str,
        page: &Page,
        object: u32,
        verdict: Verdict,
        reason: String,
    ) {
        self.findings.push(PdfRuleResult::normative(
            id,
            CLAUSE,
            Some(page.index + 1),
            Some(object),
            verdict,
            Some(reason),
        ));
    }

    fn unreadable(&mut self, ids: &[&'static str], page: &Page, object: u32, reason: String) {
        for id in ids {
            self.record(id, page, object, Verdict::Indeterminate, reason.clone());
        }
    }

    /// The first of these boxes that the page has.
    fn first_box(&self, dict: &Dict, names: &[&'static str]) -> Frame {
        for &name in names {
            match self.doc.get(dict, name) {
                Ok(None) => {}
                Ok(Some(value)) => {
                    return self
                        .doc
                        .rectangle(&value)
                        .map(|rect| Some((name, rect)))
                        .map_err(|_| format!("cannot read the {name}"));
                }
                Err(_) => return Err(format!("cannot read the {name}")),
            }
        }
        Ok(None)
    }

    /// The BleedBox, or the box that stands for it.
    fn sheet(&mut self, dict: &Dict, page: &Page) -> Frame {
        if let Some(found) = self
            .first_box(dict, &["BleedBox", "TrimBox", "ArtBox"])
            .transpose()
        {
            return found.map(Some);
        }
        let doc = self.doc;
        let crop = self
            .crop_boxes
            .get_or_insert_with(|| doc.crop_boxes())
            .as_ref()
            .ok()
            .and_then(|boxes| boxes.get(page.index));
        match crop {
            Some(Ok(Some(rect))) => Ok(Some(("CropBox", *rect))),
            Some(Ok(None)) => Ok(Some(("MediaBox", page.media_box))),
            _ => Err("cannot read the CropBox".into()),
        }
    }
}

/// Whether two rectangles share a positive area.
fn overlap(a: &Rect, b: &Rect) -> bool {
    a[0].max(b[0]) < a[2].min(b[2]) && a[1].max(b[1]) < a[3].min(b[3])
}

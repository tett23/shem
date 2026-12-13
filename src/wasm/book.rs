//! Trim-box selection and geometry for the browser book preview (ADR 0111).

use super::Module;
use crate::error::{Error, Result};
use crate::pdf::PageBox;
use crate::render::{PageGeometry, PageLayout};

pub(super) struct Opened {
    sources: Vec<PageBox>,
    geometry: String,
}

impl Opened {
    pub(super) fn new(sources: Vec<PageBox>) -> Self {
        Self {
            sources,
            geometry: String::new(),
        }
    }
}

impl Module {
    /// Opens a preview document whose pages use the same box as native trim.
    /// Rendering and proofs of this handle therefore share the trim geometry.
    pub fn open_book(&mut self, ptr: usize, len: usize, dpi: u32) -> u32 {
        self.open_page_boxes(ptr, len, dpi, "", true)
    }

    /// Prepares geometry-v1 for a zero-based page without rendering it.
    pub fn book_page_geometry(&mut self, doc: u32, index: u32) -> u32 {
        let Some(opened) = self.docs.get_mut(&doc) else {
            return self.fail(format!("no such document: {doc}"));
        };
        let Some(book) = &mut opened.book else {
            return self.fail("the document was not opened for book preview");
        };
        let Some(page) = opened.pages.get(index as usize) else {
            return self.fail(format!("page {} does not exist", u64::from(index) + 1));
        };
        let geometry = PageLayout::new(page, opened.dpi)
            .and_then(|layout| PageGeometry::new(&opened.doc, page, opened.dpi, layout))
            .and_then(|geometry| geometry_json(geometry, book.sources[index as usize]));
        match geometry {
            Ok(json) => {
                book.geometry = json;
                1
            }
            Err(error) => self.fail(error.at_page(index as usize + 1).to_string()),
        }
    }

    /// The geometry of the last successfully prepared page for this handle.
    pub fn book_geometry(&self, doc: u32) -> Option<&str> {
        let book = self.docs.get(&doc)?.book.as_ref()?;
        (!book.geometry.is_empty()).then_some(book.geometry.as_str())
    }
}

fn geometry_json(geometry: PageGeometry, source: PageBox) -> Result<String> {
    let name = match source {
        PageBox::Trim => "TrimBox",
        PageBox::Crop => "CropBox",
        PageBox::Media => "MediaBox",
        PageBox::Bleed | PageBox::Art => return Err(Error::new("invalid book preview page box")),
    };
    let [left, bottom, right, top] = geometry.bounds.map(|value| value.raw());
    let [a, b, c, d, e, f] = geometry.matrix();
    Ok(format!(
        concat!(
            "{{\"pdfSha256\":\"{}\",\"page\":{},\"width\":{},\"height\":{},",
            "\"box\":[\"{}\",\"{}\",\"{}\",\"{}\"],\"boxSource\":\"{}\",",
            "\"userUnit\":\"{}\",\"dpi\":{},\"rotate\":{},",
            "\"matrix\":[\"{}\",\"{}\",\"{}\",\"{}\",\"{}\",\"{}\"]}}",
        ),
        geometry.pdf_sha256,
        geometry.page,
        geometry.width,
        geometry.height,
        left,
        bottom,
        right,
        top,
        name,
        geometry.user_unit.raw(),
        geometry.dpi,
        geometry.rotate,
        a,
        b,
        c,
        d,
        e,
        f,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pdf::Document;
    use crate::render::Session;

    #[test]
    fn adr0111_a1_book_abi_uses_native_trim_geometry_and_pixels() {
        let pdf = crate::pdf::tests::build_pdf(
            &[
                "<< /Type /Catalog /Pages 2 0 R >>",
                "<< /Type /Pages /Kids [3 0 R 4 0 R 5 0 R] /Count 3 /MediaBox [-5 0 35 40] >>",
                "<< /Type /Page /Parent 2 0 R /TrimBox [2 3 15.5 24] /Rotate 90 /UserUnit 1.5 >>",
                "<< /Type /Page /Parent 2 0 R /CropBox [1 2 28 32] >>",
                "<< /Type /Page /Parent 2 0 R >>",
            ],
            "",
        );
        let mut module = Module::new();
        let input = module.alloc(pdf.len());
        module.input_mut(input).unwrap().copy_from_slice(&pdf);
        let doc = module.open_book(input, pdf.len(), 113);
        assert_ne!(doc, 0, "{}", module.error());
        let native = Document::parse(&pdf).unwrap();
        let pages = native
            .pages_with_box(std::num::NonZeroUsize::MIN, PageBox::Trim)
            .unwrap();
        let session = Session::from_pages(&native, &pages, 113);
        for (index, name) in ["TrimBox", "CropBox", "MediaBox"].into_iter().enumerate() {
            let (canvas, geometry) = session.render_geometry_v1(index).unwrap();
            assert_eq!(module.book_page_geometry(doc, index as u32), 1);
            let serialized = module.book_geometry(doc).unwrap();
            assert!(serialized.contains(&format!("\"boxSource\":\"{name}\"")));
            assert!(serialized.contains(&format!("\"pdfSha256\":\"{}\"", geometry.pdf_sha256)));
            assert!(serialized.contains(&format!("\"matrix\":[\"{}\"", geometry.matrix()[0])));
            assert_eq!(module.render(doc, index as u32), 1);
            let (rgba, width, height) = module.image(doc).unwrap();
            assert_eq!(
                (width as usize, height as usize),
                (geometry.width, geometry.height)
            );
            assert!(
                rgba.as_chunks::<4>()
                    .0
                    .iter()
                    .zip(canvas.pixels.as_chunks::<3>().0)
                    .all(|(rendered, expected)| rendered[..3] == *expected && rendered[3] == 255)
            );
        }
        assert_eq!(module.book_page_geometry(doc, 3), 0);
        let regular = module.open(input, pdf.len(), 113);
        assert_eq!(module.book_page_geometry(regular, 0), 0);
        assert_eq!(module.render(regular, 0), 1);
        assert_ne!(
            module.image(regular).unwrap().1,
            module.image(doc).unwrap().1
        );
    }
}

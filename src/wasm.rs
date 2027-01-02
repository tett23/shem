//! The module for the browser: functions with the C ABI over integers, for
//! `wasm32-unknown-unknown` (docs/adr/0018).
//!
//! The state is a [`Module`]: the inputs that the page writes the PDF to,
//! the open documents with the last image of each, and the last error. The
//! functions are plain Rust, tested natively; on wasm32, `extern "C"`
//! functions named `shem_*` call them on one module of the thread. Inputs
//! are found by their pointer among the buffers of the module, so no raw
//! pointer is read.

use crate::font::FontCache;
use crate::pdf::{Document, Page};
use crate::render::render_page_with;
use std::collections::BTreeMap;

mod book;
mod proof;

/// The resolution, as `shem render --dpi` takes it (docs/adr/0007).
const DPI: std::ops::RangeInclusive<u32> = 1..=1200;

/// An open document: its pages read once, the cache of its fonts, and the
/// RGBA of its last rendered page.
struct Opened {
    doc: Document,
    pages: Vec<Page>,
    dpi: u32,
    fonts: FontCache,
    image: Vec<u8>,
    book: Option<book::Opened>,
    width: u32,
    height: u32,
    proof: Option<proof::Prepared>,
    generation: u32,
}

/// The state of the module: the inputs, the open documents and the last
/// error.
pub struct Module {
    /// Whether the host asks to stop the soft proof (docs/adr/0152).
    stop: fn() -> bool,
    inputs: BTreeMap<usize, Vec<u8>>,
    docs: BTreeMap<u32, Opened>,
    last: u32,
    error: String,
}

impl Default for Module {
    fn default() -> Module {
        Module::new()
    }
}

impl Module {
    pub fn new() -> Module {
        Module::stopping(|| false)
    }

    /// A module whose soft proof ends at the first check where `stop`
    /// returns true (docs/adr/0152).
    pub fn stopping(stop: fn() -> bool) -> Module {
        Module {
            stop,
            inputs: BTreeMap::new(),
            docs: BTreeMap::new(),
            last: 0,
            error: String::new(),
        }
    }

    /// Returns 0 after keeping the message of an error.
    fn fail(&mut self, message: impl Into<String>) -> u32 {
        self.error = message.into();
        0
    }

    /// A new input of `len` bytes of 0, and its pointer; 0 if the bytes
    /// cannot be allocated (docs/adr/0021). The pointer of an input is
    /// never 0.
    pub fn alloc(&mut self, len: usize) -> usize {
        let mut buffer = Vec::new();
        if buffer.try_reserve_exact(len).is_err() {
            return self.fail(format!("cannot allocate {len} bytes")) as usize;
        }
        buffer.resize(len, 0);
        let mut ptr = buffer.as_mut_ptr() as usize;
        // Inputs of no bytes share the dangling pointer of an empty Vec;
        // they get one byte each, so that every input has its own pointer.
        if self.inputs.contains_key(&ptr) {
            buffer = Vec::with_capacity(1);
            ptr = buffer.as_mut_ptr() as usize;
        }
        self.inputs.insert(ptr, buffer);
        ptr
    }

    /// The bytes of the input at `ptr`, for the native tests to write.
    pub fn input_mut(&mut self, ptr: usize) -> Option<&mut [u8]> {
        self.inputs.get_mut(&ptr).map(Vec::as_mut_slice)
    }

    pub fn free(&mut self, ptr: usize) {
        self.inputs.remove(&ptr);
    }

    /// Opens the first `len` bytes of the input at `ptr` as a PDF to render
    /// at `dpi`: the number of the document, from 1, or 0.
    /// An encrypted PDF opens with the empty password (docs/adr/0063).
    pub fn open(&mut self, ptr: usize, len: usize, dpi: u32) -> u32 {
        self.open_password(ptr, len, dpi, "")
    }

    /// The first `len` bytes of the input at `ptr`, or the message of the
    /// error.
    fn bytes(&self, ptr: usize, len: usize) -> Result<&[u8], String> {
        let input = self
            .inputs
            .get(&ptr)
            .ok_or_else(|| format!("no such input: {ptr}"))?;
        input.get(..len).ok_or_else(|| {
            format!(
                "length {len} is more than the input of {} bytes",
                input.len()
            )
        })
    }

    fn open_password(&mut self, ptr: usize, len: usize, dpi: u32, password: &str) -> u32 {
        self.open_page_boxes(ptr, len, dpi, password, false)
    }

    fn open_page_boxes(
        &mut self,
        ptr: usize,
        len: usize,
        dpi: u32,
        password: &str,
        for_book: bool,
    ) -> u32 {
        if !DPI.contains(&dpi) {
            return self.fail(format!("dpi must be an integer from 1 to 1200: {dpi}"));
        }
        let data = match self.bytes(ptr, len) {
            Ok(data) => data,
            Err(message) => return self.fail(message),
        };
        let opened = Document::parse_with_password(data, password).and_then(|doc| {
            let (pages, book) = if for_book {
                let (pages, sources) = doc
                    .pages_with_box_sources(std::num::NonZeroUsize::MIN, crate::pdf::PageBox::Trim)?
                    .into_iter()
                    .unzip();
                (pages, Some(book::Opened::new(sources)))
            } else {
                (doc.pages()?, None)
            };
            Ok(Opened {
                doc,
                pages,
                dpi,
                fonts: FontCache::new(),
                image: Vec::new(),
                book,
                width: 0,
                height: 0,
                proof: None,
                generation: 0,
            })
        });
        match opened {
            Ok(opened) => {
                self.last += 1;
                self.docs.insert(self.last, opened);
                self.last
            }
            Err(e) => self.fail(e.to_string()),
        }
    }

    /// [`Module::open`] of an encrypted PDF with the password in the first
    /// `password_len` bytes of the input at `password_ptr`, in UTF-8
    /// (docs/adr/0063).
    pub fn open_with_password(
        &mut self,
        ptr: usize,
        len: usize,
        dpi: u32,
        password_ptr: usize,
        password_len: usize,
    ) -> u32 {
        let password = match self.bytes(password_ptr, password_len) {
            Ok(bytes) => match std::str::from_utf8(bytes) {
                Ok(password) => password.to_string(),
                Err(_) => return self.fail("the password is not UTF-8"),
            },
            Err(message) => return self.fail(message),
        };
        self.open_password(ptr, len, dpi, &password)
    }

    /// The number of pages of a document, or 0 if there is no such document.
    pub fn page_count(&self, doc: u32) -> u32 {
        self.docs.get(&doc).map_or(0, |d| d.pages.len() as u32)
    }

    /// Renders page `page` (from 0) of a document into its image: 1, or 0.
    /// Only that page is checked.
    pub fn render(&mut self, doc: u32, page: u32) -> u32 {
        let Some(d) = self.docs.get_mut(&doc) else {
            return self.fail(format!("no such document: {doc}"));
        };
        let Some(p) = d.pages.get(page as usize) else {
            let count = d.pages.len();
            return self.fail(format!(
                "page {} does not exist: the document has {count} pages",
                u64::from(page) + 1
            ));
        };
        match render_page_with(&d.doc, p, d.dpi, &d.fonts) {
            Ok(canvas) => {
                d.image.clear();
                d.image.extend(
                    canvas
                        .pixels
                        .as_chunks::<3>()
                        .0
                        .iter()
                        .flat_map(|&[r, g, b]| [r, g, b, 255]),
                );
                d.width = canvas.width as u32;
                d.height = canvas.height as u32;
                1
            }
            Err(e) => self.fail(e.to_string()),
        }
    }

    /// The RGBA of the last rendered page of a document, its width and its
    /// height.
    pub fn image(&self, doc: u32) -> Option<(&[u8], u32, u32)> {
        self.docs
            .get(&doc)
            .map(|d| (d.image.as_slice(), d.width, d.height))
    }

    pub fn close(&mut self, doc: u32) {
        self.docs.remove(&doc);
    }

    /// The message of the last error.
    pub fn error(&self) -> &str {
        &self.error
    }
}

/// The exports of `shem.wasm`, on one module of the thread.
#[cfg(target_arch = "wasm32")]
mod exports {
    use super::Module;
    use std::cell::RefCell;

    #[link(wasm_import_module = "shem")]
    unsafe extern "C" {
        /// Not 0 to stop the soft proof that runs (docs/adr/0152).
        safe fn stop() -> u32;
    }

    thread_local! {
        static MODULE: RefCell<Module> = RefCell::new(Module::stopping(|| stop() != 0));
    }

    fn with<T>(f: impl FnOnce(&mut Module) -> T) -> T {
        MODULE.with(|m| f(&mut m.borrow_mut()))
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn shem_alloc(len: u32) -> u32 {
        with(|m| m.alloc(len as usize) as u32)
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn shem_free(ptr: u32) {
        with(|m| m.free(ptr as usize))
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn shem_open(ptr: u32, len: u32, dpi: u32) -> u32 {
        with(|m| m.open(ptr as usize, len as usize, dpi))
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn shem_open_with_password(
        ptr: u32,
        len: u32,
        dpi: u32,
        password_ptr: u32,
        password_len: u32,
    ) -> u32 {
        with(|m| {
            m.open_with_password(
                ptr as usize,
                len as usize,
                dpi,
                password_ptr as usize,
                password_len as usize,
            )
        })
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn shem_open_book(ptr: u32, len: u32, dpi: u32) -> u32 {
        with(|module| module.open_book(ptr as usize, len as usize, dpi))
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn shem_book_page_geometry(doc: u32, page: u32) -> u32 {
        with(|module| module.book_page_geometry(doc, page))
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn shem_book_geometry_ptr(doc: u32) -> u32 {
        with(|module| {
            module
                .book_geometry(doc)
                .map_or(0, |json| json.as_ptr() as u32)
        })
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn shem_book_geometry_len(doc: u32) -> u32 {
        with(|module| {
            module
                .book_geometry(doc)
                .map_or(0, |json| json.len() as u32)
        })
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn shem_page_count(doc: u32) -> u32 {
        with(|m| m.page_count(doc))
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn shem_render(doc: u32, page: u32) -> u32 {
        with(|m| m.render(doc, page))
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn shem_image_ptr(doc: u32) -> u32 {
        with(|m| m.image(doc).map_or(0, |(rgba, _, _)| rgba.as_ptr() as u32))
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn shem_image_width(doc: u32) -> u32 {
        with(|m| m.image(doc).map_or(0, |(_, w, _)| w))
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn shem_image_height(doc: u32) -> u32 {
        with(|m| m.image(doc).map_or(0, |(_, _, h)| h))
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn shem_proof_approx_prepare(doc: u32) -> u32 {
        with(|m| m.proof_approx_prepare(doc))
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn shem_proof_approx_ptr(doc: u32) -> u32 {
        with(|m| {
            m.proof_approx_bytes(doc)
                .map_or(0, |bytes| bytes.as_ptr() as u32)
        })
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn shem_proof_approx_len(doc: u32) -> u32 {
        with(|m| {
            m.proof_approx_bytes(doc)
                .map_or(0, |bytes| bytes.len() as u32)
        })
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn shem_proof_plane_ptr(doc: u32, plane: u32) -> u32 {
        with(|m| {
            m.proof_plane(doc, plane as usize)
                .map_or(0, |plane| plane.as_ptr() as u32)
        })
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn shem_proof_prepare(doc: u32, page: u32, profile_ptr: u32, len: u32) -> u32 {
        with(|m| m.proof_prepare(doc, page, profile_ptr as usize, len as usize))
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn shem_proof_manifest_ptr(doc: u32) -> u32 {
        with(|m| m.proof_manifest(doc).map_or(0, |text| text.as_ptr() as u32))
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn shem_proof_manifest_len(doc: u32) -> u32 {
        with(|m| m.proof_manifest(doc).map_or(0, |text| text.len() as u32))
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn shem_proof_render(
        doc: u32,
        ptr: u32,
        len: u32,
        flags: u32,
        space: u32,
    ) -> u32 {
        with(|m| m.proof_render(doc, ptr as usize, len as usize, flags, space))
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn shem_proof_has_media_white(doc: u32) -> u32 {
        with(|m| u32::from(m.proof_has_media_white(doc)))
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn shem_proof_render_paper_xyz(
        doc: u32,
        ptr: u32,
        len: u32,
        flags: u32,
        space: u32,
        xyz_ptr: u32,
    ) -> u32 {
        with(|m| {
            m.proof_render_paper_xyz(
                doc,
                ptr as usize,
                len as usize,
                flags,
                space,
                xyz_ptr as usize,
            )
        })
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn shem_proof_bytes_ptr(doc: u32, generation: u32, png: u32) -> u32 {
        with(|m| {
            m.proof_bytes(doc, generation, png != 0)
                .map_or(0, |bytes| bytes.as_ptr() as u32)
        })
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn shem_proof_bytes_len(doc: u32, generation: u32, png: u32) -> u32 {
        with(|m| {
            m.proof_bytes(doc, generation, png != 0)
                .map_or(0, |bytes| bytes.len() as u32)
        })
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn shem_proof_encode(doc: u32, generation: u32) -> u32 {
        with(|m| m.proof_encode(doc, generation))
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn shem_close(doc: u32) {
        with(|m| m.close(doc))
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn shem_error_ptr() -> u32 {
        with(|m| m.error().as_ptr() as u32)
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn shem_error_len() -> u32 {
        with(|m| m.error().len() as u32)
    }
}

#[cfg(test)]
pub(crate) mod tests;

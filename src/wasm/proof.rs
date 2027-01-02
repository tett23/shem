//! The browser ABI for a selected soft-proof page (docs/adr/0086).

use super::Module;
use crate::color::{DisplaySpace, Simulation};
use crate::fixed::Fixed;
use crate::render::{PageGeometry, ProofImage, ProofPage, Session};
use crate::stop;
use std::fmt::Write;

pub(super) struct Prepared {
    page: ProofPage,
    manifest: String,
    frame: Option<Frame>,
    approximate: Option<Vec<u8>>,
}

struct Frame {
    generation: u32,
    image: ProofImage,
    png: Option<Vec<u8>>,
}

impl Prepared {
    fn new(page: ProofPage, geometry: PageGeometry) -> Self {
        let mut manifest = format!(
            "{{\"width\":{},\"height\":{},\"page\":{},\"dpi\":{},\"pdfSha256\":\"{}\",\"profileSha256\":\"",
            geometry.width, geometry.height, geometry.page, geometry.dpi, geometry.pdf_sha256
        );
        for byte in page.profile_sha256() {
            let _ = write!(&mut manifest, "{byte:02x}");
        }
        manifest.push_str("\",\"plates\":[");
        for (index, plane) in page.planar().planes.iter().enumerate() {
            if index != 0 {
                manifest.push(',');
            }
            manifest.push('"');
            for byte in &plane.name {
                let _ = write!(&mut manifest, "{byte:02x}");
            }
            manifest.push('"');
        }
        manifest.push_str("]}");
        Self {
            page,
            manifest,
            frame: None,
            approximate: None,
        }
    }
}

impl Module {
    /// Stores the separations of a page. Returns 1 on success.
    pub fn proof_prepare(&mut self, doc: u32, page: u32, profile_ptr: usize, len: usize) -> u32 {
        let profile = if profile_ptr == 0 && len == 0 {
            None
        } else {
            match self.bytes(profile_ptr, len) {
                Ok(bytes) => Some(bytes),
                Err(message) => return self.fail(message),
            }
        };
        let Some(opened) = self.docs.get(&doc) else {
            return self.fail(format!("no such document: {doc}"));
        };
        let session = Session::from_pages(&opened.doc, &opened.pages, opened.dpi);
        match stop::listen(self.stop, || {
            session.render_proof_page(page as usize, profile)
        }) {
            Ok((proof, geometry)) => {
                let opened = self.docs.get_mut(&doc).expect("the opened document");
                opened.proof = Some(Prepared::new(proof, geometry));
                1
            }
            Err(error) => self.fail(error.to_string()),
        }
    }

    pub fn proof_approx_prepare(&mut self, doc: u32) -> u32 {
        let Some(prepared) = self.docs.get_mut(&doc).and_then(|d| d.proof.as_mut()) else {
            return self.fail("there is no separated page to preview");
        };
        if prepared.approximate.is_none() {
            match stop::listen(self.stop, || prepared.page.preview_data()) {
                Ok(data) => prepared.approximate = Some(data),
                Err(error) => return self.fail(error.to_string()),
            }
        }
        1
    }

    pub fn proof_approx_bytes(&self, doc: u32) -> Option<&[u8]> {
        self.docs.get(&doc)?.proof.as_ref()?.approximate.as_deref()
    }

    pub fn proof_plane(&self, doc: u32, plane: usize) -> Option<&[u16]> {
        let prepared = self.docs.get(&doc)?.proof.as_ref()?;
        Some(&prepared.page.planar().planes.get(plane)?.samples)
    }

    pub fn proof_manifest(&self, doc: u32) -> Option<&str> {
        Some(&self.docs.get(&doc)?.proof.as_ref()?.manifest)
    }

    pub fn proof_has_media_white(&self, doc: u32) -> bool {
        self.docs
            .get(&doc)
            .and_then(|opened| opened.proof.as_ref())
            .is_some_and(|prepared| prepared.page.has_media_white())
    }

    /// The three normalized XYZ components are little-endian signed Q32.32 words.
    pub fn proof_render_paper_xyz(
        &mut self,
        doc: u32,
        visible_ptr: usize,
        len: usize,
        flags: u32,
        space: u32,
        xyz_ptr: usize,
    ) -> u32 {
        let bytes = match self.bytes(xyz_ptr, 24) {
            Ok(bytes) => bytes,
            Err(message) => return self.fail(message),
        };
        let (words, _) = bytes.as_chunks::<8>();
        let mut xyz = [Fixed::ZERO; 3];
        for (point, word) in xyz.iter_mut().zip(words) {
            *point = Fixed::from_raw(i64::from_le_bytes(*word));
        }
        self.proof_render_calibrated(doc, visible_ptr, len, flags, space, Some(xyz))
    }

    /// Composes on the CPU. The flags are paper (1) and black (2). The
    /// returned generation pins the corresponding RGBA or PNG until next render.
    pub fn proof_render(
        &mut self,
        doc: u32,
        visible_ptr: usize,
        len: usize,
        flags: u32,
        space: u32,
    ) -> u32 {
        self.proof_render_calibrated(doc, visible_ptr, len, flags, space, None)
    }

    fn proof_render_calibrated(
        &mut self,
        doc: u32,
        visible_ptr: usize,
        len: usize,
        flags: u32,
        space: u32,
        paper: Option<[Fixed; 3]>,
    ) -> u32 {
        let visible = match self.bytes(visible_ptr, len) {
            Ok(bytes) if bytes.iter().all(|&byte| byte <= 1) => {
                bytes.iter().map(|&byte| byte != 0).collect::<Vec<_>>()
            }
            Ok(_) => return self.fail("each plate visibility value must be 0 or 1"),
            Err(message) => return self.fail(message),
        };
        let Some(opened) = self.docs.get_mut(&doc) else {
            return self.fail(format!("no such document: {doc}"));
        };
        let Some(proof) = &mut opened.proof else {
            return self.fail("there is no separated page to proof");
        };
        let space = match space {
            0 => DisplaySpace::Srgb,
            1 => DisplaySpace::DisplayP3,
            _ => return self.fail("invalid soft-proof display color space"),
        };
        if flags > 3 {
            return self.fail("invalid soft-proof simulation flags");
        }
        let simulation = Simulation {
            paper_white: flags & 1 != 0,
            black_ink: flags & 2 != 0,
        };
        let Some(generation) = opened.generation.checked_add(1) else {
            return self.fail("soft-proof generation limit reached");
        };
        let image = stop::listen(self.stop, || match paper {
            Some(paper) => proof.page.image_with_paper_white(&visible, paper, space),
            None => proof.page.image(&visible, simulation, space),
        });
        match image {
            Ok(image) => {
                opened.generation = generation;
                proof.frame = Some(Frame {
                    generation,
                    image,
                    png: None,
                });
                generation
            }
            Err(error) => self.fail(error.to_string()),
        }
    }

    pub fn proof_bytes(&self, doc: u32, generation: u32, png: bool) -> Option<&[u8]> {
        let frame = self.docs.get(&doc)?.proof.as_ref()?.frame.as_ref()?;
        if frame.generation != generation {
            return None;
        }
        if png {
            frame.png.as_deref()
        } else {
            Some(&frame.image.rgba)
        }
    }

    pub fn proof_encode(&mut self, doc: u32, generation: u32) -> u32 {
        let frame = self
            .docs
            .get_mut(&doc)
            .and_then(|opened| opened.proof.as_mut())
            .and_then(|proof| proof.frame.as_mut())
            .filter(|frame| generation == frame.generation);
        let Some(frame) = frame else {
            return self.fail("the requested soft-proof generation is unavailable");
        };
        if frame.png.is_some() {
            return 1;
        }
        match frame.image.png() {
            Ok(png) => {
                frame.png = Some(png);
                1
            }
            Err(error) => self.fail(error.to_string()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adr0086_i5_the_browser_abi_pins_one_confirmed_generation() {
        let mut profile = crate::color::fixture_proof_profile();
        let tag = u32::from_be_bytes(profile[148..152].try_into().unwrap()) as usize;
        profile[tag + 64..tag + 72].copy_from_slice(&[32, 0, 32, 0, 32, 0, 32, 0]);
        let pdf = crate::render::tests::page_pdf(
            "0 0 2 1",
            "",
            ".125 .125 .125 .125 k 0 0 1 1 re f",
            &[],
        );
        let mut module = Module::new();
        let pdf_input = module.alloc(pdf.len());
        module.input_mut(pdf_input).unwrap().copy_from_slice(&pdf);
        let doc = module.open(pdf_input, pdf.len(), 72);
        assert_ne!(doc, 0, "{}", module.error());
        let profile_input = module.alloc(profile.len());
        module
            .input_mut(profile_input)
            .unwrap()
            .copy_from_slice(&profile);
        assert_eq!(
            module.proof_prepare(doc, 0, profile_input, profile.len()),
            1,
            "{}",
            module.error()
        );
        assert!(
            module
                .proof_manifest(doc)
                .unwrap()
                .contains("\"plates\":[\"43\",\"4d\",\"59\",\"4b\"]")
        );

        let mask = module.alloc(4);
        module.input_mut(mask).unwrap().fill(1);
        let first = module.proof_render(doc, mask, 4, 0, 0);
        assert_ne!(first, 0, "{}", module.error());
        assert_eq!(
            module.proof_bytes(doc, first, false).unwrap(),
            [0, 0, 0, 255, 255, 255, 255, 255]
        );
        assert_eq!(module.proof_encode(doc, first), 1);
        assert_eq!(
            &module.proof_bytes(doc, first, true).unwrap()[..8],
            b"\x89PNG\r\n\x1a\n"
        );

        let second = module.proof_render(doc, mask, 4, 2, 1);
        assert!(second > first, "{}", module.error());
        assert_eq!(module.proof_encode(doc, first), 0);
        assert!(module.proof_bytes(doc, first, false).is_none());
        assert_eq!(module.proof_encode(doc, second), 1);
    }

    thread_local! {
        /// The checks left before a stop is asked for.
        static LEFT: std::cell::Cell<usize> = const { std::cell::Cell::new(usize::MAX) };
    }

    fn after_the_checks_left() -> bool {
        LEFT.set(LEFT.get().saturating_sub(1));
        LEFT.get() == 0
    }

    fn separated(module: &Module, doc: u32) -> (String, Vec<Vec<u16>>) {
        let planes = (0..).map_while(|i| module.proof_plane(doc, i).map(<[u16]>::to_vec));
        (
            module.proof_manifest(doc).unwrap().to_owned(),
            planes.collect(),
        )
    }

    /// A page of images, ICC profiles, paths and text, stopped at checks all
    /// over its separation and then separated on the same document.
    #[test]
    fn adr0152_i2_i3_a_stopped_separation_leaves_the_document_and_the_last_page() {
        let pdf = include_bytes!("../../tests/fixtures/golem/figures.pdf");
        let profile = include_bytes!("../../tests/fixtures/separation/cmyk-lab.icc");
        let open = || {
            let mut module = Module::stopping(after_the_checks_left);
            let input = module.alloc(pdf.len());
            module.input_mut(input).unwrap().copy_from_slice(pdf);
            let doc = module.open(input, pdf.len(), 36);
            let condition = module.alloc(profile.len());
            module
                .input_mut(condition)
                .unwrap()
                .copy_from_slice(profile);
            (module, doc, condition)
        };
        let prepare = |module: &mut Module, doc, page, condition, left| {
            LEFT.set(left);
            let done = module.proof_prepare(doc, page, condition, profile.len());
            (done, usize::MAX - LEFT.get())
        };
        let (mut module, doc, condition) = open();
        let (done, checks) = prepare(&mut module, doc, 0, condition, usize::MAX);
        assert_eq!(done, 1, "{}", module.error());
        let expected = separated(&module, doc);
        assert!(checks > 100, "{checks}");

        // Another page is held while the first one is stopped.
        let (mut module, doc, condition) = open();
        assert_eq!(
            prepare(&mut module, doc, 1, condition, usize::MAX).0,
            1,
            "{}",
            module.error()
        );
        let held = separated(&module, doc);
        for left in (1..8).chain((8..checks).step_by(checks / 16)) {
            // A new document: nothing is kept yet when it is stopped.
            let (mut fresh, doc2, condition2) = open();
            for (module, doc, condition) in [
                (&mut module, doc, condition),
                (&mut fresh, doc2, condition2),
            ] {
                assert_eq!(prepare(module, doc, 0, condition, left).0, 0, "{left}");
                assert_eq!(module.error(), "stopped by the host");
            }
            assert_eq!(separated(&module, doc), held);
            assert!(fresh.proof_manifest(doc2).is_none());
            assert_eq!(prepare(&mut fresh, doc2, 0, condition2, usize::MAX).0, 1);
            assert_eq!(separated(&fresh, doc2), expected, "{left}");
        }
        let (mut fresh, doc2, condition2) = open();
        assert_eq!(prepare(&mut fresh, doc2, 0, condition2, checks).0, 0);
        assert_eq!(fresh.error(), "stopped by the host", "at the last check");

        assert_eq!(prepare(&mut module, doc, 0, condition, usize::MAX).0, 1);
        assert_eq!(separated(&module, doc), expected);

        // A stopped image leaves the confirmed one.
        let visible = module.alloc(4);
        module.input_mut(visible).unwrap().fill(1);
        let first = module.proof_render(doc, visible, 4, 0, 0);
        assert!(first > 0, "{}", module.error());
        let confirmed = module.proof_bytes(doc, first, false).unwrap().to_vec();
        LEFT.set(1);
        assert_eq!(module.proof_render(doc, visible, 4, 3, 0), 0);
        assert_eq!(module.error(), "stopped by the host");
        assert_eq!(module.proof_bytes(doc, first, false), Some(&confirmed[..]));
    }
}

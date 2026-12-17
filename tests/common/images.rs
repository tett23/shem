//! The images of Golem's PDFs compared with the goldens and the lists of
//! SHA-256 (docs/adr/0001, 0013, 0025, 0027). With SHEM_UPDATE_GOLDEN, each
//! function writes its goldens or its list again instead (docs/adr/0058).

use super::{golem_fixture, sha256_hex, update};
use shem::image::decode;
use shem::pdf::{Document, Page};
use shem::png::{encode_png, encode_ppm};
use shem::raster::Canvas;
use shem::render::Session;
use std::num::NonZeroUsize;
use std::sync::Mutex;

fn root() -> &'static str {
    env!("CARGO_MANIFEST_DIR")
}

fn document(name: &str) -> Document {
    Document::parse(&std::fs::read(golem_fixture(name)).unwrap()).unwrap()
}

/// Compares a PNG with its golden, or writes it with SHEM_UPDATE_GOLDEN.
/// Gives the path of the golden when they differ.
pub fn check(name: &str, png: &[u8]) -> Option<String> {
    let path = format!("{}/tests/golden/{name}.png", root());
    if update() {
        std::fs::write(&path, png).unwrap();
        return None;
    }
    let golden = std::fs::read(&path).unwrap_or_default();
    (golden != png).then_some(path)
}

/// Renders every page of a fixture at a resolution, and compares the PNGs
/// with the goldens named by `golden` from the number of the page.
fn mismatches_of_pages(
    doc: &Document,
    pages: &[Page],
    dpi: u32,
    golden: impl Fn(usize) -> String + Sync,
) -> Vec<String> {
    let jobs = std::thread::available_parallelism().unwrap_or(NonZeroUsize::MIN);
    let session = Session::from_pages(doc, pages, dpi);
    let indices: Vec<usize> = (0..pages.len()).collect();
    let mismatches: Vec<Mutex<Option<String>>> =
        (0..pages.len()).map(|_| Mutex::new(None)).collect();
    session
        .render_pages(&indices, jobs, |idx, canvas| {
            let png = encode_png(canvas);
            // shem reads back the PNG that it wrote (docs/adr/0010)
            assert_eq!(decode(&png).unwrap(), *canvas);
            *mismatches[idx].lock().unwrap() = check(&golden(pages[idx].index + 1), &png);
            Ok::<(), ()>(())
        })
        .unwrap();
    mismatches
        .into_iter()
        .filter_map(|m| m.into_inner().unwrap())
        .collect()
}

fn assert_no_mismatches(mismatches: Vec<String>) {
    assert!(
        mismatches.is_empty(),
        "differ from the goldens: {mismatches:?}"
    );
}

/// The four first fixtures at 100 dpi.
pub fn goldens() {
    assert_no_mismatches(
        ["sample", "sample-marks", "figures", "truetype"]
            .iter()
            .flat_map(|name| {
                let doc = document(name);
                let pages = doc.pages().unwrap();
                mismatches_of_pages(&doc, &pages, 100, |n| format!("{name}-{n}"))
            })
            .collect(),
    );
}

/// The paragraph boxes with round corners, whose borders are strokes with
/// round caps and dashes (docs/adr/0025), at 72, 150 and 300 dpi.
pub fn goldens_of_the_strokes() {
    assert_no_mismatches(
        ["boxes", "boxes-vertical"]
            .iter()
            .flat_map(|name| {
                let doc = document(name);
                let pages = doc.pages().unwrap();
                [72u32, 150, 300]
                    .iter()
                    .flat_map(|&dpi| {
                        mismatches_of_pages(&doc, &pages, dpi, |n| format!("{name}-{dpi}-{n}"))
                    })
                    .collect::<Vec<_>>()
            })
            .collect(),
    );
}

/// The figures fixture, whose images and figures are drawn (docs/adr/0027),
/// at 72, 150 and 300 dpi.
pub fn goldens_of_the_figures() {
    let doc = document("figures");
    let pages = doc.pages().unwrap();
    assert_no_mismatches(
        [72u32, 150, 300]
            .iter()
            .flat_map(|&dpi| {
                mismatches_of_pages(&doc, &pages, dpi, |n| format!("figures-{dpi}-{n}"))
            })
            .collect(),
    );
}

/// The lines of `shasum */*` of `shem render --dpi <dpi> --format <png|ppm>`
/// of every page, for each resolution and whether it has PNG.
fn sha256_lines(doc: &Document, resolutions: &[(u32, bool)]) -> String {
    let jobs = std::thread::available_parallelism().unwrap_or(NonZeroUsize::MIN);
    let doc_pages = doc.pages_with(jobs).unwrap();
    let page_indices: Vec<usize> = (0..doc_pages.len()).collect();
    let lines = Mutex::new(Vec::new());
    resolutions.iter().for_each(|&(dpi, with_png)| {
        let session = Session::from_pages(doc, &doc_pages, dpi);
        session
            .render_pages(&page_indices, jobs, |page, canvas: &Canvas| {
                let n = page + 1;
                let png_line = with_png.then(|| {
                    let png = sha256_hex(&encode_png(canvas));
                    format!("{png}  {dpi}-png/page-{n:04}.png")
                });
                let ppm = sha256_hex(&encode_ppm(canvas));
                let ppm_line = format!("{ppm}  {dpi}-ppm/page-{n:04}.ppm");
                let mut lines = lines.lock().unwrap();
                if let Some(line) = png_line {
                    lines.push(line);
                }
                lines.push(ppm_line);
                Ok::<(), ()>(())
            })
            .unwrap();
    });
    let mut lines = lines.into_inner().unwrap();
    // The order of `shasum */*`: by the name of the file.
    lines.sort_by(|a, b| a[66..].cmp(&b[66..]));
    lines.join("\n") + "\n"
}

/// Compares the lines with the list at `path`, or writes the list with
/// SHEM_UPDATE_GOLDEN.
fn check_list(name: &str, path: &str, actual: &str) {
    if update() {
        std::fs::write(path, actual).unwrap();
        return;
    }
    let expected = std::fs::read_to_string(path).unwrap_or_default();
    let differ: Vec<&str> = actual
        .lines()
        .zip(expected.lines())
        .filter(|(a, e)| a != e)
        .map(|(a, _)| &a[66..])
        .collect();
    assert!(differ.is_empty(), "{name}: the images differ: {differ:?}");
    assert_eq!(actual.lines().count(), expected.lines().count(), "{name}");
}

/// The two books that combine the features, with a JPEG and SVG figures
/// (docs/adr/0027): the SHA-256 of every image at 72, 150 and 300 dpi is
/// in tests/fixtures/golem/<name>.sha256, as for kanikosen.
pub fn complex_fixtures_are_the_same_bytes() {
    ["complex-horizontal", "complex-vertical"]
        .iter()
        .for_each(|name| {
            let actual = sha256_lines(&document(name), &[(72, true), (150, true), (300, true)]);
            let path = format!("{}/tests/fixtures/golem/{name}.sha256", root());
            check_list(name, &path, &actual);
        });
}

/// The images of the kanikosen fixture are the bytes that shem made before
/// the changes of docs/adr/0013, which must not change them. The SHA-256 of
/// every file is in tests/fixtures/golem/kanikosen.sha256, made with
/// `shem render --dpi <72|150> --format <png|ppm>` of v0.1.0-rc2.
pub fn every_kanikosen_image_is_the_same_bytes_as_before() {
    let doc = document("kanikosen");
    assert_eq!(doc.pages().unwrap().len(), 129);
    // 97 dpi is in the list as PPM only: its lines were made with the shem
    // of main before docs/adr/0025 (6f0e183), `shem render --dpi 97 --format
    // ppm`, so they are the bytes that docs/adr/0025 and 0027 must not
    // change (the list has no 97-png).
    let actual = sha256_lines(&doc, &[(72, true), (150, true), (97, false)]);
    let path = format!("{}/tests/fixtures/golem/kanikosen.sha256", root());
    check_list("kanikosen", &path, &actual);
}

//! The PDFs that Golem writes are in the subset of v0.1 (docs/adr/0002).

use crate::common;

use shem::content;
use shem::pdf::{Document, Object};
use shem::render::{PageError, Session};
use std::num::NonZeroUsize;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

fn jobs() -> NonZeroUsize {
    std::thread::available_parallelism().unwrap_or(NonZeroUsize::MIN)
}

fn fixture(name: &str) -> Vec<u8> {
    std::fs::read(format!(
        "{}/tests/fixtures/golem/{name}.pdf",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap()
}

const FIXTURES: [(&str, usize); 9] = [
    ("sample", 3),
    ("sample-marks", 3),
    ("figures", 9),
    ("truetype", 2),
    ("kanikosen", 129),
    ("boxes", 2),
    ("boxes-vertical", 2),
    ("complex-horizontal", 18),
    ("complex-vertical", 26),
];

/// The two books that combine the features leave versos blank before a
/// chapter that opens on a recto (docs/adr/0027); every other fixture has
/// ink on every page.
fn may_have_blank_pages(name: &str) -> bool {
    name.starts_with("complex-")
}

#[test]
fn every_page_parses_and_its_resources_exist() {
    FIXTURES.iter().for_each(|&(name, count)| {
        let doc = Document::parse(&fixture(name)).unwrap();
        let pages = doc.pages().unwrap();
        assert_eq!(pages.len(), count, "{name}");
        pages.iter().for_each(|page| {
            let ops = content::parse(&page.contents)
                .unwrap_or_else(|e| panic!("{name}: page {}: {e}", page.index + 1));
            assert!(!ops.is_empty() || may_have_blank_pages(name));
            content::check_resources(&doc, &page.resources, &ops).unwrap();
        });
    });
}

/// The operators of every page are those that shem read before the changes
/// of docs/adr/0013: the SHA-256 of their `Debug` form is in
/// tests/fixtures/golem/operators.sha256. To write the list again after an
/// intended change, run this test with SHEM_UPDATE_GOLDEN=1.
#[test]
fn every_page_has_the_same_operators_as_before() {
    let path = format!(
        "{}/tests/fixtures/golem/operators.sha256",
        env!("CARGO_MANIFEST_DIR")
    );
    let actual: String = FIXTURES
        .iter()
        .flat_map(|&(name, _)| {
            let doc = Document::parse(&fixture(name)).unwrap();
            doc.pages()
                .unwrap()
                .iter()
                .map(|page| {
                    let ops = content::parse(&page.contents).unwrap();
                    let digest = common::sha256_hex(format!("{ops:?}").as_bytes());
                    format!("{digest}  {name} page {}\n", page.index + 1)
                })
                .collect::<Vec<_>>()
        })
        .collect();
    if common::update() {
        std::fs::write(&path, &actual).unwrap();
        return;
    }
    assert_eq!(actual, std::fs::read_to_string(&path).unwrap());
}

#[test]
fn every_flate_stream_inflates() {
    FIXTURES.iter().for_each(|&(name, _)| {
        let doc = Document::parse(&fixture(name)).unwrap();
        let streams: Vec<_> = doc
            .object_numbers()
            .filter_map(|num| match doc.load(num).unwrap() {
                Object::Stream(s) => Some(s),
                _ => None,
            })
            .collect();
        assert!(!streams.is_empty());
        streams
            .iter()
            .filter(|s| {
                s.dict.get(b"Filter".as_slice()).and_then(Object::as_name) == Some(b"FlateDecode")
            })
            .for_each(|s| {
                doc.stream_data(s).unwrap_or_else(|e| panic!("{name}: {e}"));
            });
    });
}

#[test]
fn every_page_renders() {
    let jobs = jobs();
    FIXTURES.iter().for_each(|&(name, _)| {
        let doc = Document::parse(&fixture(name)).unwrap();
        let session = Session::with_jobs(&doc, 72, jobs).unwrap();
        let pages: Vec<usize> = (0..session.page_count()).collect();
        let inked = AtomicUsize::new(0);
        session
            .render_pages(&pages, jobs, |page, canvas| {
                let is_inked = canvas.pixels.iter().any(|&v| v != 255);
                assert!(
                    is_inked || may_have_blank_pages(name),
                    "{name}: page {} is blank",
                    page + 1
                );
                if is_inked {
                    inked.fetch_add(1, Ordering::Relaxed);
                }
                Ok::<(), ()>(())
            })
            .unwrap_or_else(|e| match e {
                PageError::Render(err) => panic!("{name}: {err}"),
                PageError::Consume(_, ()) => unreachable!(),
            });
        assert!(
            inked.load(Ordering::Relaxed) > 0,
            "{name}: every page is blank"
        );
    });
}

#[test]
fn a_cid_of_noto_serif_jp_is_mapped_by_the_charset() {
    // golem-pdf ADR 0011: in Noto Serif JP, the glyph 466 has the CID 722
    let doc = Document::parse(&fixture("sample")).unwrap();
    let page = &doc.pages().unwrap()[0];
    let font = doc.get_dict(&page.resources, "Font").unwrap().unwrap();
    let type0 = doc.resolve(&font[b"F1".as_slice()]).unwrap();
    let cidfont = match doc
        .get(type0.as_dict().unwrap(), "DescendantFonts")
        .unwrap()
        .unwrap()
    {
        Object::Array(a) => doc.resolve(&a[0]).unwrap(),
        other => panic!("{other:?}"),
    };
    let descriptor = doc
        .get_dict(cidfont.as_dict().unwrap(), "FontDescriptor")
        .unwrap()
        .unwrap();
    let Some(Object::Stream(file)) = doc.get(&descriptor, "FontFile3").unwrap() else {
        panic!()
    };
    let cff = shem::font::cff::Cff::parse(&doc.stream_data(&file).unwrap()).unwrap();
    assert!(cff.is_cid_keyed());
    assert_eq!(cff.gid(722).unwrap(), 466);
}

/// docs/adr/0061 A1: figure 9 on page 6 of figures.pdf is the 4 × 1 gray
/// image of tRNS (0, 85, 170, 255 with the opacities 255, 255, 0, 255),
/// placed by `300 0 0 75 62.8346 304.252 cm`. At 100 dpi a sample is
/// 300 / 4 × 100 / 72 = 104.17 pixels wide from x = 87.27, so the center of
/// the third column is at x = 347.69 and that of the fourth at x = 451.85;
/// the image spans y = 300.03 to 404.21. Between the two centers, the gray
/// 170 of the transparent sample must not tint the white 255.
#[test]
fn adr0061_a1_the_transparent_gray_does_not_tint_the_white_of_figure_9() {
    let doc = Document::parse(&fixture("figures")).unwrap();
    let page = &doc.pages().unwrap()[5];
    let canvas = shem::render::render_page(&doc, page, 100).unwrap();
    let tinted: Vec<(usize, usize, [u8; 3])> = (302..=402)
        .flat_map(|y| (348..=451).map(move |x| (x, y)))
        .map(|(x, y)| (x, y, canvas.pixel(x, y)))
        .filter(|(_, _, p)| *p != [255; 3])
        .collect();
    assert!(
        tinted.is_empty(),
        "{} pixels are not white, the first {:?}",
        tinted.len(),
        tinted.first()
    );
}

/// The fixture with the value of its last `startxref` moved by 10 bytes.
fn with_a_broken_startxref(data: &[u8]) -> Vec<u8> {
    let start = data.windows(9).rposition(|w| w == b"startxref").unwrap() + 9;
    let digits = start + data[start..].iter().position(u8::is_ascii_digit).unwrap();
    let end = digits
        + data[digits..]
            .iter()
            .position(|b| !b.is_ascii_digit())
            .unwrap();
    let value: usize = std::str::from_utf8(&data[digits..end])
        .unwrap()
        .parse()
        .unwrap();
    [
        &data[..digits],
        (value + 10).to_string().as_bytes(),
        &data[end..],
    ]
    .concat()
}

fn pixels_of_every_page(doc: &Document) -> Vec<Vec<u8>> {
    let jobs = jobs();
    let session = Session::with_jobs(doc, 36, jobs).unwrap();
    let count = session.page_count();
    let pages: Vec<usize> = (0..count).collect();
    let pixels: Vec<Mutex<Vec<u8>>> = (0..count).map(|_| Mutex::new(Vec::new())).collect();
    session
        .render_pages(&pages, jobs, |page, canvas| {
            *pixels[page].lock().unwrap() = canvas.pixels.clone();
            Ok::<(), ()>(())
        })
        .unwrap();
    pixels
        .into_iter()
        .map(|m| m.into_inner().unwrap())
        .collect()
}

/// docs/adr/0062 A1: every fixture with a broken `startxref` is rebuilt
/// and renders as before.
#[test]
fn adr0062_a1_a_broken_startxref_renders_as_before() {
    FIXTURES.iter().for_each(|&(name, _)| {
        let data = fixture(name);
        let original = Document::parse(&data).unwrap();
        assert!(original.warnings().is_empty(), "{name}");
        let broken = Document::parse(&with_a_broken_startxref(&data)).unwrap();
        assert_eq!(
            broken.warnings(),
            ["rebuilt the cross-reference table"],
            "{name}"
        );
        assert!(
            pixels_of_every_page(&original) == pixels_of_every_page(&broken),
            "{name}"
        );
    });
}

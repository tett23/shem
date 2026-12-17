//! The functions of the wasm module, called natively (docs/adr/0018).

use super::*;
use crate::pdf::Document;
use crate::render::Session;

fn fixture(name: &str) -> Vec<u8> {
    std::fs::read(format!(
        "{}/tests/fixtures/golem/{name}.pdf",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap()
}

/// Copies `data` into a new input of the module, and returns its pointer.
fn put(m: &mut Module, data: &[u8]) -> usize {
    let ptr = m.alloc(data.len());
    m.input_mut(ptr).unwrap().copy_from_slice(data);
    ptr
}

#[test]
fn documents_render_as_a_session_does() {
    ["sample", "kanikosen"].iter().for_each(|name| {
        let data = fixture(name);
        let mut m = Module::new();
        let ptr = put(&mut m, &data);
        let doc = m.open(ptr, data.len(), 36);
        assert!(doc >= 1, "{}", m.error());
        // The input may be freed once the document is open.
        m.free(ptr);
        let reference = Document::parse(&data).unwrap();
        let session = Session::new(&reference, 36).unwrap();
        assert_eq!(m.page_count(doc) as usize, session.page_count());
        let pages: Vec<u32> = (0..m.page_count(doc)).take(12).collect();
        pages.iter().chain(pages.iter().rev()).for_each(|&p| {
            assert_eq!(m.render(doc, p), 1, "{name} page {p}: {}", m.error());
            let canvas = session.render(p as usize).unwrap();
            let (rgba, width, height) = m.image(doc).unwrap();
            assert_eq!(
                (width as usize, height as usize),
                (canvas.width, canvas.height)
            );
            assert_eq!(rgba.len(), canvas.pixels.len() / 3 * 4);
            assert!(
                rgba.chunks(4)
                    .zip(canvas.pixels.chunks(3))
                    .all(|(a, b)| a[..3] == *b && a[3] == 255),
                "{name} page {p}"
            );
        });
        m.close(doc);
        assert_eq!(m.page_count(doc), 0);
    });
}

#[test]
fn wrong_arguments_fail_with_a_message() {
    let data = fixture("sample");
    let mut m = Module::new();
    let ptr = put(&mut m, &data);
    let doc = m.open(ptr, data.len(), 36);
    assert!(doc >= 1);
    let fails = |m: &mut Module, result: u32, message: &str| {
        assert_eq!(result, 0, "{message}");
        assert_eq!(m.error(), message);
    };
    let r = m.render(doc + 1, 0);
    fails(&mut m, r, &format!("no such document: {}", doc + 1));
    let r = m.render(doc, 3);
    fails(&mut m, r, "page 4 does not exist: the document has 3 pages");
    let r = m.open(ptr, data.len(), 0);
    fails(&mut m, r, "dpi must be an integer from 1 to 1200: 0");
    let r = m.open(ptr, data.len(), 1201);
    fails(&mut m, r, "dpi must be an integer from 1 to 1200: 1201");
    let r = m.open(ptr + 1, 10, 36);
    fails(&mut m, r, &format!("no such input: {}", ptr + 1));
    let r = m.open(ptr, data.len() + 1, 36);
    fails(
        &mut m,
        r,
        &format!(
            "length {} is more than the input of {} bytes",
            data.len() + 1,
            data.len()
        ),
    );
    let r = m.open(ptr, 5, 36);
    assert_eq!(r, 0);
    assert!(!m.error().is_empty());
    // The document opened before still renders.
    assert_eq!(m.render(doc, 0), 1, "{}", m.error());
    assert!(m.image(doc).is_some());
    m.close(doc);
    let r = m.render(doc, 0);
    fails(&mut m, r, &format!("no such document: {doc}"));
    assert_eq!(m.page_count(doc), 0);
    assert!(m.image(doc).is_none());
    m.free(ptr);
    let r = m.open(ptr, 1, 36);
    fails(&mut m, r, &format!("no such input: {ptr}"));
}

#[test]
fn the_errors_are_those_of_the_command() {
    // A content with an operator out of the subset: the message is the one
    // that `shem render` writes after the path.
    let data = fixture("sample");
    let doc = Document::parse(&data).unwrap();
    let expected = crate::render::render_page(&doc, &doc.pages().unwrap()[0], 36)
        .err()
        .map(|e| e.to_string());
    assert!(expected.is_none());
    let mut m = Module::new();
    let ptr = put(&mut m, b"%PDF-1.6\nnot a PDF");
    assert_eq!(m.open(ptr, 18, 36), 0);
    assert_eq!(
        m.error(),
        Document::parse(b"%PDF-1.6\nnot a PDF")
            .err()
            .unwrap()
            .to_string()
    );
}

/// A PDF of one page with the given content and no resources.
fn one_page(content: &str) -> Vec<u8> {
    let objects = [
        "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_string(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 10 10] /Resources << >> /Contents 4 0 R >>"
            .to_string(),
        format!(
            "<< /Length {} >>\nstream\n{content}\nendstream",
            content.len()
        ),
    ];
    let mut out = b"%PDF-1.6\n".to_vec();
    let offsets: Vec<usize> = objects
        .iter()
        .enumerate()
        .map(|(i, o)| {
            let at = out.len();
            out.extend(format!("{} 0 obj\n{o}\nendobj\n", i + 1).into_bytes());
            at
        })
        .collect();
    let xref = out.len();
    out.extend(format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).into_bytes());
    offsets
        .iter()
        .for_each(|o| out.extend(format!("{o:010} 00000 n \n").into_bytes()));
    out.extend(
        format!(
            "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n",
            objects.len() + 1
        )
        .into_bytes(),
    );
    out
}

#[test]
fn the_errors_of_a_content_are_those_of_the_command() {
    // docs/adr/0019: the message of a broken content is the one that
    // `shem render` writes after the path, with the page and the offset.
    [
        ("q /A w Q", "page 1: offset 5: wrong operands of w"),
        (
            "q 2147483648 0 m f Q",
            "page 1: offset 15: wrong operands of m",
        ),
        (
            "q 9223372036854775808 w Q",
            "page 1: offset 2: integer out of range: 9223372036854775808",
        ),
        ("BT 2.0 Tr ET", "page 1: offset 7: wrong operands of Tr"),
        ("BT 8 Tr ET", "page 1: offset 5: unsupported Tr 8"),
        ("q (x) TJ Q", "page 1: offset 6: wrong operands of TJ"),
        (
            "q /F1 1 Tf Q",
            "page 1: offset 8: no font F1 in the resources",
        ),
    ]
    .iter()
    .for_each(|&(content, message)| {
        let data = one_page(content);
        let mut m = Module::new();
        let ptr = put(&mut m, &data);
        let doc = m.open(ptr, data.len(), 36);
        assert!(doc >= 1, "{content}: {}", m.error());
        assert_eq!(m.render(doc, 0), 0, "{content}");
        assert_eq!(m.error(), message, "{content}");
        assert!(m.image(doc).is_some_and(|(rgba, _, _)| rgba.is_empty()));
    });
    // A content that is well formed renders.
    let data = one_page("q 0 0 5 5 re f Q");
    let mut m = Module::new();
    let ptr = put(&mut m, &data);
    let doc = m.open(ptr, data.len(), 36);
    assert_eq!(m.render(doc, 0), 1, "{}", m.error());
}

#[test]
fn an_input_that_cannot_be_allocated_is_an_error() {
    // docs/adr/0021: the failure is a message, not a trap.
    let mut m = Module::new();
    assert_eq!(m.alloc(usize::MAX), 0);
    assert_eq!(m.error(), format!("cannot allocate {} bytes", usize::MAX));
    // The module still takes inputs.
    let ptr = put(&mut m, b"%PDF-1.6\n");
    assert_ne!(ptr, 0);
    assert_eq!(m.open(ptr, 9, 36), 0);
}

#[test]
fn deep_nesting_fails_with_a_message() {
    // docs/adr/0021: 100,000 [ in the trailer, and in a content stream.
    let brackets = "[".repeat(100_000);
    let trailer = crate::pdf::tests::build_pdf(
        &[
            "<< /Type /Catalog /Pages 2 0 R >>",
            "<< /Type /Pages /Kids [] /Count 0 >>",
        ],
        &format!("/Deep {brackets}"),
    );
    let content = one_page(&brackets);
    [trailer, content].iter().for_each(|data| {
        let mut m = Module::new();
        let ptr = put(&mut m, data);
        let doc = m.open(ptr, data.len(), 36);
        let message = if doc == 0 {
            m.error().to_string()
        } else {
            assert_eq!(m.render(doc, 0), 0);
            m.error().to_string()
        };
        assert!(
            message.contains("arrays and dictionaries nested deeper than 64"),
            "{message}"
        );
    });
}

const BROKEN_PDF_SEED: u64 = 0x0018_0001;
// The RNG state at the start of each fixture in the original serial test.
const BROKEN_PDF_GROUPS: [(&str, u64); 5] = [
    ("sample", BROKEN_PDF_SEED),
    ("figures", 0xaaa8_b9b9_a267_8441),
    ("truetype", 0x7fe5_f1be_18b1_5b23),
    ("sample-marks", 0xd67a_1d76_2226_9033),
    ("kanikosen", 0xef2d_7ea6_71ee_7d57),
];

fn broken_pdf_input(data: &[u8], state: &mut u64, index: usize) -> Vec<u8> {
    let mut next = |n: u64| {
        *state ^= *state >> 12;
        *state ^= *state << 25;
        *state ^= *state >> 27;
        state.wrapping_mul(0x2545_f491_4f6c_dd1d) % n.max(1)
    };
    let mut bytes = data.to_vec();
    match index % 3 {
        0 => bytes.truncate(next(bytes.len() as u64) as usize),
        1 => {
            let i = next(bytes.len() as u64) as usize;
            bytes[i] ^= 1 << next(8);
        }
        _ => (0..1 + next(8)).for_each(|_| {
            let i = next(bytes.len() as u64) as usize;
            bytes[i] = next(256) as u8;
        }),
    }
    bytes
}

fn broken_pdf_inputs_range(
    data: &[u8],
    start: usize,
    end: usize,
    mut state: u64,
) -> impl Iterator<Item = (usize, Vec<u8>)> + '_ {
    (start..end).map(move |index| (index, broken_pdf_input(data, &mut state, index)))
}

fn broken_pdf_inputs(data: &[u8], state: u64) -> impl Iterator<Item = (usize, Vec<u8>)> + '_ {
    broken_pdf_inputs_range(data, 0, 1_000, state)
}

const KANIKOSEN_SEED: u64 = BROKEN_PDF_GROUPS[4].1;
// The RNG state at the start of each 250-case slice of kanikosen.
const KANIKOSEN_SPLITS: [(usize, usize, u64); 4] = [
    (0, 250, KANIKOSEN_SEED),
    (250, 500, 0xfbb3_6d95_b008_ccc4),
    (500, 750, 0xe234_dadf_7355_c927),
    (750, 1_000, 0x7cd0_27e7_93ae_2a66),
];

pub(crate) fn verify_kanikosen_split_boundaries(mismatches: &mut Vec<String>) {
    let data = fixture("kanikosen");
    let mut serial = KANIKOSEN_SEED;
    let mut split_index = 0;
    (0..1_000).for_each(|index| {
        if split_index < KANIKOSEN_SPLITS.len() && index == KANIKOSEN_SPLITS[split_index].0 {
            let expected = KANIKOSEN_SPLITS[split_index].2;
            if expected != serial {
                mismatches.push(format!(
                    "kanikosen split {split_index} at {index}: expected {serial:#018x}, got {expected:#018x}"
                ));
            }
            split_index += 1;
        }
        let _ = broken_pdf_input(&data, &mut serial, index);
    });
    assert_eq!(split_index, KANIKOSEN_SPLITS.len());
}

#[test]
fn adr0109_i2_same_wasm_inputs() {
    let mut serial = BROKEN_PDF_SEED;
    let fixtures = ["sample", "figures", "truetype", "sample-marks", "kanikosen"];
    fixtures
        .into_iter()
        .zip(BROKEN_PDF_GROUPS)
        .for_each(|(fixture_name, (name, seed))| {
            assert_eq!(name, fixture_name);
            let data = fixture(fixture_name);
            let mut inputs = broken_pdf_inputs(&data, seed);
            (0..1_000).for_each(|index| {
                let expected = broken_pdf_input(&data, &mut serial, index);
                let (actual_index, actual) = inputs.next().expect("missing case");
                assert_eq!(actual_index, index, "{name}");
                assert!(actual == expected, "{name} case {index}");
            });
            assert!(inputs.next().is_none(), "{name}: extra case");
        });
}

fn assert_broken_pdfs_fail_without_a_panic((name, seed): (&str, u64)) {
    assert_broken_pdfs_fail_without_a_panic_range(name, 0, 1_000, seed);
}

fn assert_broken_pdfs_fail_without_a_panic_range(name: &str, start: usize, end: usize, seed: u64) {
    // docs/adr/0018: in wasm a panic is a trap, so every input must give a
    // result or an error.
    let data = fixture(name);
    let mut panics = Vec::new();
    broken_pdf_inputs_range(&data, start, end, seed).for_each(|(index, bytes)| {
        let result = std::panic::catch_unwind(|| {
            let mut m = Module::new();
            let ptr = put(&mut m, &bytes);
            let doc = m.open(ptr, bytes.len(), 18);
            if doc == 0 {
                assert!(!m.error().is_empty());
                return;
            }
            let n = m.page_count(doc).min(5);
            (0..n).for_each(|p| {
                if m.render(doc, p) == 0 {
                    assert!(!m.error().is_empty());
                }
            });
        });
        if result.is_err() {
            panics.push(index);
        }
    });
    assert!(panics.is_empty(), "{name} cases {panics:?}");
}

#[test]
fn broken_pdfs_fail_without_a_panic_sample() {
    assert_broken_pdfs_fail_without_a_panic(BROKEN_PDF_GROUPS[0]);
}

#[test]
fn broken_pdfs_fail_without_a_panic_figures() {
    assert_broken_pdfs_fail_without_a_panic(BROKEN_PDF_GROUPS[1]);
}

#[test]
fn broken_pdfs_fail_without_a_panic_truetype() {
    assert_broken_pdfs_fail_without_a_panic(BROKEN_PDF_GROUPS[2]);
}

#[test]
fn broken_pdfs_fail_without_a_panic_sample_marks() {
    assert_broken_pdfs_fail_without_a_panic(BROKEN_PDF_GROUPS[3]);
}

#[test]
fn broken_pdfs_fail_without_a_panic_kanikosen_1() {
    let (start, end, seed) = KANIKOSEN_SPLITS[0];
    assert_broken_pdfs_fail_without_a_panic_range("kanikosen", start, end, seed);
}

#[test]
fn broken_pdfs_fail_without_a_panic_kanikosen_2() {
    let (start, end, seed) = KANIKOSEN_SPLITS[1];
    assert_broken_pdfs_fail_without_a_panic_range("kanikosen", start, end, seed);
}

#[test]
fn broken_pdfs_fail_without_a_panic_kanikosen_3() {
    let (start, end, seed) = KANIKOSEN_SPLITS[2];
    assert_broken_pdfs_fail_without_a_panic_range("kanikosen", start, end, seed);
}

#[test]
fn broken_pdfs_fail_without_a_panic_kanikosen_4() {
    let (start, end, seed) = KANIKOSEN_SPLITS[3];
    assert_broken_pdfs_fail_without_a_panic_range("kanikosen", start, end, seed);
}

use crate::pdfcrypt;

/// `shem_open_with_password` opens an encrypted PDF with the password in
/// an input; `shem_open` is the same as the empty password
/// (docs/adr/0063).
#[test]
fn adr0063_open_with_a_password() {
    let objects = pdfcrypt::sample_objects();
    let encryption = pdfcrypt::Encryption::new(6, b"user", b"owner");
    let data = pdfcrypt::write(&objects, Some(&encryption));
    let plain = pdfcrypt::write(&objects, None);
    let mut m = Module::new();
    let ptr = put(&mut m, &data);
    let password = put(&mut m, b"owner");
    let doc = m.open_with_password(ptr, data.len(), 72, password, 5);
    assert!(doc >= 1, "{}", m.error());
    assert_eq!(m.render(doc, 0), 1, "{}", m.error());
    let rendered = m.image(doc).unwrap().0.to_vec();
    let plain_ptr = put(&mut m, &plain);
    let plain_doc = m.open(plain_ptr, plain.len(), 72);
    assert_eq!(m.render(plain_doc, 0), 1, "{}", m.error());
    assert_eq!(m.image(plain_doc).unwrap().0, rendered.as_slice());
    let wrong = put(&mut m, b"other");
    assert_eq!(m.open_with_password(ptr, data.len(), 72, wrong, 5), 0);
    assert_eq!(m.error(), "wrong password");
    assert_eq!(m.open(ptr, data.len(), 72), 0);
    assert_eq!(m.error(), "a password is required");
    assert_eq!(m.open_with_password(ptr, data.len(), 72, password, 6), 0);
    assert_eq!(m.error(), "length 6 is more than the input of 5 bytes");
    let invalid = put(&mut m, b"\xff");
    assert_eq!(m.open_with_password(ptr, data.len(), 72, invalid, 1), 0);
    assert_eq!(m.error(), "the password is not UTF-8");
}

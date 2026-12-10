//! The bodies of the fuzz targets (docs/adr/0081). The wrappers of
//! `fuzz/fuzz_targets/` and the regression tests of
//! `tests/fuzz_regressions.rs` both include this file, so that an input
//! goes through the same function in the fuzzer and in the tests.

use shem::error::Result;
use shem::font::FontCache;
use shem::pdf::Document;
use shem::raster::Canvas;
use shem::render::render_page_with;
use shem::{ccitt, content, flate, image, jbig2, jpeg, jpx};

/// The most bytes that a decoder of a target writes.
const LIMIT: usize = 1 << 26;

/// The most bytes of the page of `jbig2`, so that its work is at most
/// 2^22 + 2^20 units (docs/adr/0083). `render` tries larger pages.
const JBIG2_LIMIT: usize = 1 << 16;

/// The pages of a document that `render` draws.
const PAGES: usize = 3;

/// The resolution of `render`.
const DPI: u32 = 18;

/// A target: its name, which is the name of its directory under
/// `tests/fixtures/fuzz/` and of its wrapper, and its function.
pub type Target = (&'static str, fn(&[u8]) -> Result<()>);

/// The eight targets.
pub const TARGETS: [Target; 8] = [
    ("render", render),
    ("inflate", inflate),
    ("ccitt", ccitt),
    ("jbig2", jbig2),
    ("jpeg", jpeg),
    ("jpx", jpx),
    ("content", content),
    ("image", image),
];

/// The first `N` bytes of `data` and the rest; the bytes past the end of
/// a short input are 0.
fn header<const N: usize>(data: &[u8]) -> ([u8; N], &[u8]) {
    let n = data.len().min(N);
    let mut head = [0; N];
    head[..n].copy_from_slice(&data[..n]);
    (head, &data[n..])
}

/// Whether two renderings of a page are the same: errors of the same text,
/// or images of the same size and pixels.
fn same(a: &Result<Canvas>, b: &Result<Canvas>) -> bool {
    match (a, b) {
        (Err(a), Err(b)) => a.to_string() == b.to_string(),
        (Ok(a), Ok(b)) => a.width == b.width && a.height == b.height && a.pixels == b.pixels,
        _ => false,
    }
}

/// Opens a PDF and draws its first three pages twice, with two font
/// caches, and asserts that both give the same result (I4).
pub fn render(data: &[u8]) -> Result<()> {
    let doc = Document::parse(data)?;
    let pages = doc.pages()?;
    let draw = |cache: &FontCache| -> Vec<Result<Canvas>> {
        pages
            .iter()
            .take(PAGES)
            .map(|page| render_page_with(&doc, page, DPI, cache))
            .collect()
    };
    let first = draw(&FontCache::new());
    let second = draw(&FontCache::new());
    first
        .iter()
        .zip(&second)
        .enumerate()
        .for_each(|(i, (a, b))| {
            assert!(
                same(a, b),
                "page {} differs between two font caches: {:?} and {:?}",
                i + 1,
                a.as_ref().map(|c| (c.width, c.height)),
                b.as_ref().map(|c| (c.width, c.height)),
            );
        });
    first.into_iter().try_for_each(|r| r.map(drop))
}

pub fn inflate(data: &[u8]) -> Result<()> {
    flate::inflate_zlib(data, LIMIT).map(drop)
}

/// Four bytes of parameters, then the data. Bytes 0 and 1 are
/// `columns - 1`, big-endian; byte 2 is `k` as a signed byte; bits 0 to 3
/// of byte 3 are `end_of_line`, `encoded_byte_align`, `end_of_block` and
/// `black_is_1`, and bits 4 to 7 are `damaged_rows_before_error`.
pub fn ccitt(data: &[u8]) -> Result<()> {
    let ([c0, c1, k, flags], rest) = header::<4>(data);
    let params = ccitt::Params {
        k: i64::from(k as i8),
        columns: usize::from(u16::from_be_bytes([c0, c1])) + 1,
        rows: 0,
        end_of_line: flags & 1 != 0,
        encoded_byte_align: flags & 2 != 0,
        end_of_block: flags & 4 != 0,
        black_is_1: flags & 8 != 0,
        damaged_rows_before_error: usize::from(flags >> 4),
    };
    ccitt::decode(rest, &params, None, LIMIT).map(drop)
}

/// Two bytes of the length `n` of the globals, big-endian, then `n` bytes
/// of globals (or as many as there are), then the data. The page has at
/// most [`JBIG2_LIMIT`] bytes.
pub fn jbig2(data: &[u8]) -> Result<()> {
    let ([n0, n1], rest) = header::<2>(data);
    let (globals, data) = rest.split_at(usize::from(u16::from_be_bytes([n0, n1])).min(rest.len()));
    jbig2::decode(data, globals, JBIG2_LIMIT).map(drop)
}

pub fn jpeg(data: &[u8]) -> Result<()> {
    jpeg::decode(data).map(drop)
}

pub fn jpx(data: &[u8]) -> Result<()> {
    jpx::decode(data).map(drop)
}

pub fn content(data: &[u8]) -> Result<()> {
    content::parse(data).map(drop)
}

/// The PNG and PPM that `shem diff` reads.
pub fn image(data: &[u8]) -> Result<()> {
    image::decode(data).map(drop)
}

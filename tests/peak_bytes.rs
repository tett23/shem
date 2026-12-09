//! The Flate decoder stops where a byte would go past the limit of a
//! stream, so the memory of a hostile stream is bounded by the limit, not
//! by the data it would inflate to (docs/adr/0021).
//!
//! The allocator of this test counts the bytes allocated at each moment and
//! the largest such count. This file is a test binary of its own, so the
//! allocator counts nothing of the other tests; its tests run one at a
//! time, so that the peak is the one of the test that reads it.

use shem::font::{Font, FontCache};
use shem::image::decode;
use shem::pdf::{Document, Object, Ref};
use shem::png::{crc32, zlib};
use shem::render::check_page_with;
use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

#[path = "common/type1.rs"]
mod type1;

struct Peak;

static CURRENT: AtomicUsize = AtomicUsize::new(0);
static PEAK: AtomicUsize = AtomicUsize::new(0);

fn add(bytes: usize) {
    let now = CURRENT.fetch_add(bytes, Ordering::SeqCst) + bytes;
    PEAK.fetch_max(now, Ordering::SeqCst);
}

fn remove(bytes: usize) {
    CURRENT.fetch_sub(bytes, Ordering::SeqCst);
}

unsafe impl GlobalAlloc for Peak {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        add(layout.size());
        unsafe { System.alloc(layout) }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        add(layout.size());
        unsafe { System.alloc_zeroed(layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        // The old block lives until the new one is made.
        add(new_size);
        let out = unsafe { System.realloc(ptr, layout, new_size) };
        remove(layout.size());
        out
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        remove(layout.size());
        unsafe { System.dealloc(ptr, layout) }
    }
}

#[global_allocator]
static ALLOCATOR: Peak = Peak;

static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

/// Held for the whole of a test, from before it makes its input: the
/// allocator counts the process, so the input of one test (tens of
/// megabytes) would otherwise add to the peak of the other.
fn one_at_a_time() -> std::sync::MutexGuard<'static, ()> {
    ONE_AT_A_TIME.lock().unwrap_or_else(|p| p.into_inner())
}

/// The largest number of bytes allocated beyond those at the start, while
/// `f` runs. The caller holds [`one_at_a_time`].
fn peak_of<T>(f: impl FnOnce() -> T) -> (T, usize) {
    let base = CURRENT.load(Ordering::SeqCst);
    PEAK.store(base, Ordering::SeqCst);
    let out = f();
    (out, PEAK.load(Ordering::SeqCst) - base)
}

/// The number of bytes still allocated, beyond those at the start, while
/// the value that `f` gives is held. The caller holds [`one_at_a_time`].
fn held_by<T>(f: impl FnOnce() -> T) -> usize {
    let base = CURRENT.load(Ordering::SeqCst);
    let out = f();
    let held = CURRENT.load(Ordering::SeqCst).saturating_sub(base);
    drop(out);
    held
}

/// A PDF of the objects, numbered from 1.
fn pdf_of(objects: &[Vec<u8>]) -> Vec<u8> {
    let mut out = b"%PDF-1.6\n".to_vec();
    let offsets: Vec<usize> = objects
        .iter()
        .enumerate()
        .map(|(i, body)| {
            let at = out.len();
            out.extend(format!("{} 0 obj\n", i + 1).into_bytes());
            out.extend(body);
            out.extend(b"\nendobj\n");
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

/// A stream object of the given entries and data.
fn stream_object(entries: &str, data: &[u8]) -> Vec<u8> {
    let mut out = format!("<< /Length {} {entries} >>\nstream\n", data.len()).into_bytes();
    out.extend(data);
    out.extend(b"\nendstream");
    out
}

/// A PDF of one page whose content is `z`, Flate-compressed.
fn flate_page_pdf(z: &[u8]) -> Vec<u8> {
    let mut stream =
        format!("<< /Length {} /Filter /FlateDecode >>\nstream\n", z.len()).into_bytes();
    stream.extend_from_slice(z);
    stream.extend(b"\nendstream");
    let objects: [Vec<u8>; 4] = [
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 1 1] /Resources << >> /Contents 4 0 R >>"
            .to_vec(),
        stream,
    ];
    pdf_of(&objects)
}

fn chunk(kind: &[u8; 4], data: &[u8]) -> Vec<u8> {
    let mut out = (data.len() as u32).to_be_bytes().to_vec();
    out.extend(kind);
    out.extend(data);
    out.extend(crc32(&[&kind[..], data].concat()).to_be_bytes());
    out
}

/// A PNG of 8-bit RGB whose IDAT is `z`.
fn png(width: u32, height: u32, z: &[u8]) -> Vec<u8> {
    let mut ihdr = width.to_be_bytes().to_vec();
    ihdr.extend(height.to_be_bytes());
    ihdr.extend([8, 2, 0, 0, 0]);
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    out.extend(chunk(b"IHDR", &ihdr));
    out.extend(chunk(b"IDAT", z));
    out.extend(chunk(b"IEND", &[]));
    out
}

/// A JBIG2 segment (T.88 7.2) of page 1 with no referred-to segments.
fn jbig2_segment(number: u32, kind: u8, data: &[u8]) -> Vec<u8> {
    let mut out = number.to_be_bytes().to_vec();
    out.extend([kind, 0, 1]);
    out.extend((data.len() as u32).to_be_bytes());
    out.extend(data);
    out
}

fn jbig2_page(width: u32, height: u32) -> Vec<u8> {
    let mut data = width.to_be_bytes().to_vec();
    data.extend(height.to_be_bytes());
    data.extend([0; 8]);
    data.extend([0, 0, 0]);
    jbig2_segment(0, 48, &data)
}

/// The flags of template 0 and its adaptive pixels.
const TEMPLATE_0: [u8; 9] = [0, 3, 0xff, 0xfd, 0xff, 0x02, 0xfe, 0xfe, 0xfe];

#[test]
fn adr0070_i3_jbig2_past_the_limits_stops_before_it_allocates() {
    let _serial = one_at_a_time();
    // An immediate generic region of 2^30 pixels on a page of one pixel.
    let mut region = jbig2_page(1, 1);
    let mut data = (1u32 << 16).to_be_bytes().to_vec();
    data.extend((1u32 << 14).to_be_bytes());
    data.extend([0; 9]);
    data.extend(TEMPLATE_0);
    data.extend([0xff, 0xac]);
    region.extend(jbig2_segment(1, 38, &data));
    // A symbol dictionary of 2^20 + 1 new symbols.
    let mut symbols = jbig2_page(1, 1);
    let mut data = vec![0];
    data.extend(TEMPLATE_0);
    data.extend(0u32.to_be_bytes());
    data.extend((1u32 << 20 | 1).to_be_bytes());
    symbols.extend(jbig2_segment(1, 0, &data));
    // A page of 2^27 bytes.
    let page = jbig2_page(1 << 16, 1 << 14);
    for stream in [region, symbols, page] {
        let (error, peak) = peak_of(|| shem::jbig2::decode(&stream, &[], 1 << 26).unwrap_err());
        assert_eq!(error.to_string(), "JBIG2 data too large");
        assert!(peak < 1 << 20, "peak {peak}");
    }
}

#[test]
fn a_stream_past_the_limit_allocates_at_most_twice_the_limit() {
    let _serial = one_at_a_time();
    let limit: usize = 1 << 26;
    let data = flate_page_pdf(&zlib(&vec![0u8; limit + 1]));
    let (error, peak) = peak_of(|| {
        Document::parse(&data)
            .unwrap()
            .pages()
            .unwrap_err()
            .to_string()
    });
    assert!(
        error.contains("decoded data larger than 67108864 bytes"),
        "{error}"
    );
    assert!(peak <= 2 * limit, "{peak} bytes");
}

#[test]
fn adr0069_i4_ccitt_rows_past_the_limit_allocate_at_most_twice_the_limit() {
    let _serial = one_at_a_time();
    let limit: usize = 1 << 26;
    // Each 1 bit is a white row of 8192 bytes in T.6 (V0): 9600 rows,
    // past the limit of 8192 rows. Without Rows, the count is not known
    // before the data ends.
    let data = vec![0xffu8; 1200];
    let pdf = |parms: &str| {
        let mut stream = format!(
            "<< /Length {} /Filter /CCITTFaxDecode /DecodeParms << /K -1 /Columns 65536 {parms} >> >>\nstream\n",
            data.len()
        )
        .into_bytes();
        stream.extend(&data);
        stream.extend(b"\nendstream");
        let objects: [Vec<u8>; 4] = [
            b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
            b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
            b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 1 1] /Resources << >> /Contents 4 0 R >>"
                .to_vec(),
            stream,
        ];
        pdf_of(&objects)
    };
    let without_rows = pdf("");
    let (error, peak) = peak_of(|| {
        Document::parse(&without_rows)
            .unwrap()
            .pages()
            .unwrap_err()
            .to_string()
    });
    assert!(
        error.contains("decoded data larger than 67108864 bytes"),
        "{error}"
    );
    assert!(peak <= 2 * limit, "{peak} bytes");
    // With Rows, the rows past the limit are refused before they are
    // allocated.
    let with_rows = pdf("/Rows 9600");
    let (error, peak) = peak_of(|| {
        Document::parse(&with_rows)
            .unwrap()
            .pages()
            .unwrap_err()
            .to_string()
    });
    assert!(error.contains("decoded data larger than"), "{error}");
    assert!(peak < limit / 64, "{peak} bytes");
}

#[test]
fn a_png_past_its_size_allocates_at_most_twice_its_size() {
    let _serial = one_at_a_time();
    let (width, height) = (200u32, 200u32);
    let size = height as usize * (width as usize * 3 + 1);
    let data = png(width, height, &zlib(&vec![0u8; 1_000_000]));
    let (error, peak) = peak_of(|| decode(&data).unwrap_err().to_string());
    assert_eq!(
        error,
        "malformed image: the image data does not have the size of the image"
    );
    assert!(peak <= 2 * size, "{peak} bytes for {size}");
}

/// A TrueType font of `size` bytes: one empty glyph, and a `glyf` table
/// that fills the rest.
fn truetype(size: usize) -> Vec<u8> {
    let mut head = vec![0u8; 54];
    head[18..20].copy_from_slice(&1000u16.to_be_bytes());
    let directory = 12 + 4 * 16;
    let glyf = vec![0u8; size - directory - head.len() - 6 - 4];
    let tables: [(&[u8; 4], Vec<u8>); 4] = [
        (b"head", head),
        (b"maxp", vec![0, 0, 0x50, 0, 0, 1]),
        (b"loca", vec![0; 4]),
        (b"glyf", glyf),
    ];
    let mut out = vec![0, 1, 0, 0, 0, 4, 0, 0, 0, 0, 0, 0];
    let mut bodies: Vec<u8> = Vec::new();
    tables.iter().for_each(|(tag, body)| {
        out.extend(*tag);
        out.extend([0; 4]);
        out.extend(((directory + bodies.len()) as u32).to_be_bytes());
        out.extend((body.len() as u32).to_be_bytes());
        bodies.extend(body);
    });
    out.extend(bodies);
    out
}

/// A PDF of one page that selects each of `fonts` Type 0 fonts, which all
/// refer to the one FontFile2 stream of `program`.
fn fonts_of_one_program_pdf(fonts: usize, program: &[u8]) -> Vec<u8> {
    let names: String = (0..fonts)
        .map(|i| format!("/F{i} {} 0 R ", 6 + 3 * i))
        .collect();
    let content: String = (0..fonts).map(|i| format!("/F{i} 1 Tf ")).collect();
    let content = format!("BT {content}ET");
    let mut file = format!("<< /Length {} >>\nstream\n", program.len()).into_bytes();
    file.extend(program);
    file.extend(b"\nendstream");
    let mut objects: Vec<Vec<u8>> = vec![
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 1 1] /Resources << /Font << {names}>> >> /Contents 4 0 R >>"
        )
        .into_bytes(),
        format!("<< /Length {} >>\nstream\n{content}\nendstream", content.len()).into_bytes(),
        file,
    ];
    (0..fonts).for_each(|i| {
        let font = 6 + 3 * i;
        objects.push(
            format!(
                "<< /Type /Font /Subtype /Type0 /BaseFont /X /Encoding /Identity-H /DescendantFonts [{} 0 R] >>",
                font + 1
            )
            .into_bytes(),
        );
        objects.push(
            format!(
                "<< /Type /Font /Subtype /CIDFontType2 /BaseFont /X /FontDescriptor {} 0 R >>",
                font + 2
            )
            .into_bytes(),
        );
        objects.push(
            b"<< /Type /FontDescriptor /FontName /X /Flags 4 /FontFile2 5 0 R >>".to_vec(),
        );
    });
    pdf_of(&objects)
}

#[test]
fn adr0057_i5_forty_fonts_of_one_program_allocate_about_as_much_as_one() {
    let _serial = one_at_a_time();
    let size: usize = 1 << 20;
    let program = truetype(size);
    // The peak of the check of the page, and the fonts it read.
    let peak = |fonts: usize| {
        let data = fonts_of_one_program_pdf(fonts, &program);
        let doc = Document::parse(&data).unwrap();
        let pages = doc.pages().unwrap();
        let cache = FontCache::new();
        let ((), peak) = peak_of(|| check_page_with(&doc, &pages[0], 72, &cache).unwrap());
        assert_eq!(cache.loads(), fonts);
        peak
    };
    let (one, forty) = (peak(1), peak(40));
    assert!(one >= size, "{one} bytes for one font");
    assert!(
        forty < one + size,
        "{forty} bytes for forty fonts, {one} bytes for one"
    );
}

/// A CFF INDEX of short entries.
fn cff_index(entries: &[&[u8]]) -> Vec<u8> {
    let mut out = (entries.len() as u16).to_be_bytes().to_vec();
    out.push(1);
    out.extend(entries.iter().scan(1u8, |offset, entry| {
        let at = *offset;
        *offset += entry.len() as u8;
        Some(at)
    }));
    out.push(1 + entries.iter().map(|entry| entry.len() as u8).sum::<u8>());
    entries.iter().for_each(|entry| out.extend(*entry));
    out
}

/// A Type1C program of two empty glyphs, `.notdef` and `space`, followed
/// by `padding` bytes that no table refers to.
fn type1c(padding: usize) -> Vec<u8> {
    let mut out = vec![1, 0, 4, 1];
    out.extend(cff_index(&[b"X"]));
    // The Top DICT INDEX has a five-byte header and two two-byte entries.
    let charset_at = out.len() + 5 + 4 + 2 + 2;
    let charset = [0, 0, 1]; // format 0: space
    let chars_at = charset_at + charset.len();
    out.extend(cff_index(&[&[
        139 + charset_at as u8,
        15,
        139 + chars_at as u8,
        17,
    ]]));
    out.extend([0, 0]); // empty String INDEX
    out.extend([0, 0]); // empty Global Subr INDEX
    out.extend(charset);
    out.extend(cff_index(&[&[139, 14], &[139, 14]])); // 0 endchar
    out.extend(vec![0; padding]);
    out
}

/// The objects of a PDF whose object 5 is a simple Type 1 font of the
/// font program in object 7, referred to by `key`.
fn simple_font_objects(key: &str, program: Vec<u8>) -> Vec<Vec<u8>> {
    vec![
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 1 1] /Resources << /Font << /F1 5 0 R >> >> /Contents 4 0 R >>".to_vec(),
        stream_object("", b"BT /F1 1 Tf (A) Tj ET"),
        b"<< /Type /Font /Subtype /Type1 /BaseFont /X /FontDescriptor 6 0 R /FirstChar 32 /LastChar 32 /Widths [500] >>".to_vec(),
        format!("<< /Type /FontDescriptor /FontName /X /Flags 4 {key} 7 0 R >>").into_bytes(),
        program,
    ]
}

#[test]
fn adr0060_i3_a1_a_cache_holds_no_decoded_cff_or_type1_program() {
    let _serial = one_at_a_time();
    let size: usize = 1 << 20;
    let (type1, [clear, cipher, trailer]) = type1::program(false, false);
    let type1_padded = [type1, vec![b'0'; size]].concat();
    let cases = [
        (
            "Type1C",
            simple_font_objects(
                "/FontFile3",
                stream_object("/Subtype /Type1C", &type1c(size)),
            ),
        ),
        (
            "Type 1",
            simple_font_objects(
                "/FontFile",
                stream_object(
                    &format!(
                        "/Length1 {clear} /Length2 {cipher} /Length3 {}",
                        trailer + size
                    ),
                    &type1_padded,
                ),
            ),
        ),
    ];
    let font = Object::Ref(Ref {
        num: 5,
        generation: 0,
    });
    let held: Vec<(&str, usize, usize)> = cases
        .into_iter()
        .map(|(name, objects)| {
            let data = pdf_of(&objects);
            let cached = held_by(|| {
                let doc = Document::parse(&data).unwrap();
                let cache = FontCache::new();
                cache.get(&doc, &font).unwrap();
                cache
            });
            let alone = held_by(|| {
                let doc = Document::parse(&data).unwrap();
                Font::load(&doc, &font).unwrap()
            });
            (name, cached, alone)
        })
        .collect();
    assert!(
        held.iter().all(|&(_, cached, alone)| cached < alone + size),
        "bytes held by the cache and by the font alone: {held:?}"
    );
}

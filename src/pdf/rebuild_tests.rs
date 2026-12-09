//! The reconstruction of broken cross-reference tables (docs/adr/0062).

use super::rebuild::scans;
use super::{Document, Object, Ref};
use crate::pdf::tests::build_pdf;
use std::fmt::Write;

const REBUILT: &str = "rebuilt the cross-reference table";

fn page_objects() -> Vec<String> {
    let content = "0 0 0 1 k 0 0 2 3 re f 1 0 0 rg 2 1 2 1 re f";
    vec![
        "<< /Type /Catalog /Pages 2 0 R >>".into(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".into(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 4 3] /Contents 4 0 R >>".into(),
        format!(
            "<< /Length {} >>\nstream\n{content}\nendstream",
            content.len()
        ),
    ]
}

fn one_page() -> Vec<u8> {
    let objects = page_objects();
    let refs: Vec<&str> = objects.iter().map(String::as_str).collect();
    build_pdf(&refs, "")
}

fn render(data: &[u8]) -> Vec<u8> {
    let doc = Document::parse(data).unwrap();
    let pages = doc.pages().unwrap();
    crate::render::render_page(&doc, &pages[0], 72)
        .unwrap()
        .pixels
        .clone()
}

fn startxref_value_at(data: &[u8]) -> (usize, usize) {
    let start = data.windows(9).rposition(|w| w == b"startxref").unwrap() + 9;
    let digits_at = start + data[start..].iter().position(u8::is_ascii_digit).unwrap();
    let len = data[digits_at..]
        .iter()
        .position(|b| !b.is_ascii_digit())
        .unwrap();
    (digits_at, len)
}

fn with_startxref(data: &[u8], value: usize) -> Vec<u8> {
    let (at, len) = startxref_value_at(data);
    [&data[..at], value.to_string().as_bytes(), &data[at + len..]].concat()
}

fn startxref(data: &[u8]) -> usize {
    let (at, len) = startxref_value_at(data);
    std::str::from_utf8(&data[at..at + len])
        .unwrap()
        .parse()
        .unwrap()
}

fn replace_once(data: &[u8], from: &[u8], to: &[u8]) -> Vec<u8> {
    let at = data.windows(from.len()).position(|w| w == from).unwrap();
    [&data[..at], to, &data[at + from.len()..]].concat()
}

fn without_startxref(data: &[u8]) -> Vec<u8> {
    let at = data.windows(9).rposition(|w| w == b"startxref").unwrap();
    data[..at].to_vec()
}

fn append_object(data: &mut Vec<u8>, number: u32, generation: u16, body: &[u8]) -> usize {
    let offset = data.len();
    data.extend(format!("{number} {generation} obj\n").bytes());
    data.extend(body);
    data.extend(b"\nendobj\n");
    offset
}

fn append_stream(data: &mut Vec<u8>, number: u32, entries: &str, body: &[u8]) -> usize {
    let mut bytes = format!("<< {entries} /Length {} >>\nstream\n", body.len()).into_bytes();
    bytes.extend(body);
    bytes.extend(b"\nendstream");
    append_object(data, number, 0, &bytes)
}

fn row(kind: u8, number: usize, generation_or_index: u16) -> [u8; 5] {
    let [a, b] = u16::try_from(number).unwrap().to_be_bytes();
    let [c, d] = generation_or_index.to_be_bytes();
    [kind, a, b, c, d]
}

/// The page of `one_page`, with the page dictionary in an object stream
/// and an xref stream.
fn compressed_page() -> Vec<u8> {
    let objects = page_objects();
    let mut data = b"%PDF-1.7\n".to_vec();
    let a = append_object(&mut data, 1, 0, objects[0].as_bytes());
    let b = append_object(&mut data, 2, 0, objects[1].as_bytes());
    let d = append_object(&mut data, 4, 0, objects[3].as_bytes());
    let members = format!("3 0 {}", objects[2]);
    let e = append_stream(
        &mut data,
        5,
        "/Type /ObjStm /N 1 /First 4 /Filter /FlateDecode",
        &crate::png::zlib(members.as_bytes()),
    );
    let at = data.len();
    let rows = [
        row(0, 0, 65535),
        row(1, a, 0),
        row(1, b, 0),
        row(2, 5, 0),
        row(1, d, 0),
        row(1, e, 0),
        row(1, at, 0),
    ]
    .concat();
    let mut encoded = String::new();
    for byte in crate::png::zlib(&rows) {
        write!(encoded, "{byte:02X}").unwrap();
    }
    encoded.push('>');
    append_stream(
        &mut data,
        6,
        "/Type /XRef /W [1 2 2] /Size 7 /Root 1 0 R /Filter [/ASCIIHexDecode /FlateDecode]",
        encoded.as_bytes(),
    );
    data.extend(format!("startxref\n{at}\n%%EOF\n").bytes());
    data
}

fn resolve(doc: &Document, num: u32, generation: u16) -> Object {
    doc.resolve(&Object::Ref(Ref { num, generation })).unwrap()
}

#[test]
fn adr0062_i1_a_correct_pdf_is_not_scanned() {
    for data in [one_page(), compressed_page()] {
        let before = scans();
        let doc = Document::parse(&data).unwrap();
        assert_eq!(scans(), before);
        assert!(doc.warnings().is_empty());
    }
}

#[test]
fn adr0062_i2_a_rebuild_scans_the_file_once() {
    let data = without_startxref(&one_page());
    let before = scans();
    let doc = Document::parse(&data).unwrap();
    assert_eq!(scans(), before + 1);
    assert_eq!(doc.warnings(), [REBUILT]);
}

#[test]
fn adr0062_i2_more_objects_than_the_entry_limit_is_an_error() {
    let object = b"1 0 obj null endobj\n";
    let count = (1usize << 22) + 1;
    let mut data = Vec::with_capacity(16 + object.len() * count);
    data.extend(b"%PDF-1.7\n");
    (0..count).for_each(|_| data.extend(object));
    let error = Document::parse(&data).err().unwrap().to_string();
    assert!(error.contains("more than 4194304 xref entries"), "{error}");
}

#[test]
fn adr0062_i2_exactly_the_entry_limit_is_read() {
    let object = b"2 0 obj null endobj\n";
    let mut data = b"%PDF-1.7\n1 0 obj << /Type /Catalog >> endobj\n".to_vec();
    (0..(1usize << 22) - 1).for_each(|_| data.extend(object));
    let doc = Document::parse(&data).unwrap();
    assert!(matches!(resolve(&doc, 1, 0), Object::Dict(_)));
}

#[test]
fn adr0062_i3_the_later_of_two_definitions_wins() {
    let mut data = build_pdf(&["<< /Type /Catalog >>", "21"], "");
    let previous = startxref(&data);
    let object = append_object(&mut data, 2, 0, b"22");
    let at = data.len();
    data.extend(
        format!("xref\n2 1\n{object:010} 00000 n \ntrailer\n<< /Size 3 /Root 1 0 R /Prev {previous} >>\nstartxref\n{at}\n%%EOF\n").bytes(),
    );
    assert_eq!(
        resolve(&Document::parse(&data).unwrap(), 2, 0),
        Object::Int(22)
    );
    let broken = with_startxref(&data, at + 10);
    let doc = Document::parse(&broken).unwrap();
    assert_eq!(doc.warnings(), [REBUILT]);
    assert_eq!(resolve(&doc, 2, 0), Object::Int(22));
}

#[test]
fn adr0062_i3_a_later_object_stream_member_wins_over_an_earlier_object() {
    let mut data = b"%PDF-1.7\n".to_vec();
    append_object(&mut data, 1, 0, b"<< /Type /Catalog >>");
    append_object(&mut data, 2, 0, b"21");
    append_stream(&mut data, 3, "/Type /ObjStm /N 1 /First 4", b"2 0 22");
    let doc = Document::parse(&data).unwrap();
    assert_eq!(resolve(&doc, 2, 0), Object::Int(22));
    let mut data = b"%PDF-1.7\n".to_vec();
    append_object(&mut data, 1, 0, b"<< /Type /Catalog >>");
    append_stream(&mut data, 3, "/Type /ObjStm /N 1 /First 4", b"2 0 22");
    append_object(&mut data, 2, 0, b"21");
    let doc = Document::parse(&data).unwrap();
    assert_eq!(resolve(&doc, 2, 0), Object::Int(21));
}

#[test]
fn adr0062_i4_obj_in_a_stream_or_a_string_is_not_collected() {
    let content = b"0 0 0 1 k 0 0 1 1 re f\n9 0 obj (x) endobj\n".as_slice();
    let mut data = b"%PDF-1.7\n".to_vec();
    append_object(&mut data, 1, 0, b"<< /Type /Catalog /Pages 2 0 R >>");
    append_object(
        &mut data,
        2,
        0,
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 /Note (8 0 obj 1 endobj) >>",
    );
    append_object(
        &mut data,
        3,
        0,
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 2 2] /Contents 4 0 R >>",
    );
    let mut stream = b"<< /Length 5 0 R >>\nstream\n".to_vec();
    stream.extend(content);
    stream.extend(b"endstream");
    append_object(&mut data, 4, 0, &stream);
    append_object(&mut data, 5, 0, content.len().to_string().as_bytes());
    let doc = Document::parse(&data).unwrap();
    assert_eq!(doc.warnings(), [REBUILT]);
    assert_eq!(doc.object_numbers().collect::<Vec<_>>(), [1, 2, 3, 4, 5]);
    assert_eq!(resolve(&doc, 9, 0), Object::Null);
    assert_eq!(resolve(&doc, 8, 0), Object::Null);
    let pages = doc.pages().unwrap();
    assert_eq!(pages[0].contents, content);
}

#[test]
fn adr0062_i4_a_stream_without_length_ends_at_endstream() {
    let mut data = b"%PDF-1.7\n".to_vec();
    append_object(&mut data, 1, 0, b"<< /Type /Catalog >>");
    append_object(
        &mut data,
        2,
        0,
        b"<< >>\nstream\n9 0 obj 1 endobj\nendstream",
    );
    let doc = Document::parse(&data).unwrap();
    assert_eq!(doc.object_numbers().collect::<Vec<_>>(), [1, 2]);
}

#[test]
fn adr0062_i5_no_root_and_no_catalog_is_an_error() {
    let data = without_startxref(&build_pdf(&["<< /Type /Pages /Kids [] >>", "1"], ""));
    let data = replace_once(&data, b"/Root 1 0 R", b"");
    let error = Document::parse(&data).err().unwrap();
    assert_eq!(
        error.message(),
        "no catalog in a rebuilt cross-reference table"
    );
}

#[test]
fn adr0062_i5_without_a_trailer_the_last_catalog_is_the_root() {
    let mut data = b"%PDF-1.7\n".to_vec();
    append_object(&mut data, 1, 0, b"<< /Type /Catalog /Version /1.4 >>");
    append_object(&mut data, 2, 0, b"<< /Type /Catalog /Version /1.9 >>");
    append_object(&mut data, 3, 0, b"<< /Type /Pages >>");
    let doc = Document::parse(&data).unwrap();
    assert_eq!(doc.version(), (1, 9));
    assert_eq!(
        doc.trailer().get(b"Root".as_slice()),
        Some(&Object::Ref(Ref {
            num: 2,
            generation: 0
        }))
    );
}

#[test]
fn adr0062_i5_the_last_trailer_with_root_is_used() {
    let mut data = b"%PDF-1.7\n".to_vec();
    append_object(&mut data, 1, 0, b"<< /Type /Catalog /Version /1.4 >>");
    append_object(&mut data, 2, 0, b"<< /Type /Catalog /Version /1.9 >>");
    data.extend(
        b"trailer\n<< /Root 2 0 R >>\ntrailer\n<< /Root 1 0 R >>\ntrailer\n<< /Size 3 >>\n",
    );
    let doc = Document::parse(&data).unwrap();
    assert_eq!(doc.version(), (1, 7));
}

#[test]
fn adr0062_i6_broken_cross_references_render_as_the_original() {
    let original = one_page();
    let expected = render(&original);
    let at = startxref(&original);
    let first = original.windows(7).position(|w| w == b"1 0 obj").unwrap();
    let shifted_entry = replace_once(
        &original,
        format!("{first:010} 00000 n").as_bytes(),
        format!("{:010} 00000 n", first + 1).as_bytes(),
    );
    assert_ne!(shifted_entry, original);
    for broken in [
        with_startxref(&original, at + 10),
        without_startxref(&original),
        shifted_entry,
    ] {
        let doc = Document::parse(&broken).unwrap();
        assert_eq!(doc.warnings(), [REBUILT]);
        assert_eq!(render(&broken), expected);
    }
}

#[test]
fn adr0062_i6_a_broken_xref_stream_with_an_object_stream_renders_as_the_original() {
    let original = compressed_page();
    let expected = render(&one_page());
    assert_eq!(render(&original), expected);
    let at = startxref(&original);
    for broken in [
        with_startxref(&original, at + 10),
        without_startxref(&original),
    ] {
        let doc = Document::parse(&broken).unwrap();
        assert_eq!(doc.warnings(), [REBUILT]);
        assert_eq!(render(&broken), expected);
    }
}

#[test]
fn adr0062_i6_a_trailer_without_root_is_rebuilt() {
    let original = one_page();
    let broken = replace_once(&original, b"/Root 1 0 R", b"           ");
    let doc = Document::parse(&broken).unwrap();
    assert_eq!(doc.warnings(), [REBUILT]);
    assert_eq!(render(&broken), render(&original));
}

#[test]
fn adr0062_i6_a_prev_that_points_nowhere_is_rebuilt() {
    let original = build_pdf(
        &[
            "<< /Type /Catalog /Pages 2 0 R >>",
            "<< /Type /Pages /Kids [] /Count 0 >>",
        ],
        "/Prev 100",
    );
    let doc = Document::parse(&original).unwrap();
    assert_eq!(doc.warnings(), [REBUILT]);
}

#[path = "../../tests/common/pdfcrypt.rs"]
mod pdfcrypt;

/// The table of an encrypted PDF with object streams is rebuilt with one
/// scan of the file (docs/adr/0079).
#[test]
fn adr0079_i2_an_encrypted_rebuild_scans_the_file_once() {
    [2, 4, 6].iter().for_each(|&revision| {
        let mut encryption = pdfcrypt::Encryption::new(revision, b"user", b"owner");
        encryption.object_stream = true;
        let data = without_startxref(&pdfcrypt::write(
            &pdfcrypt::sample_objects(),
            Some(&encryption),
        ));
        let before = scans();
        let doc = Document::parse_with_password(&data, "user")
            .unwrap_or_else(|error| panic!("R {revision}: {error}"));
        assert_eq!(scans(), before + 1, "R {revision}");
        assert_eq!(doc.warnings(), [REBUILT], "R {revision}");
        assert_eq!(doc.pages().unwrap().len(), 1, "R {revision}");
    });
}

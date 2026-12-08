use super::{Document, Object, Ref};
use crate::pdf::tests::build_pdf;
use std::fmt::Write;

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

fn finish(data: &mut Vec<u8>, offset: usize) {
    data.extend(format!("startxref\n{offset}\n%%EOF\n").bytes());
}

fn xref_offset(data: &[u8]) -> usize {
    let start = data.windows(9).rposition(|w| w == b"startxref").unwrap() + 9;
    std::str::from_utf8(&data[start..])
        .unwrap()
        .split_whitespace()
        .next()
        .unwrap()
        .parse()
        .unwrap()
}

fn resolve(doc: &Document, num: u32, generation: u16) -> Object {
    doc.resolve(&Object::Ref(Ref { num, generation })).unwrap()
}

fn row(kind: u8, number: usize, generation_or_index: u16) -> [u8; 5] {
    let [a, b] = u16::try_from(number).unwrap().to_be_bytes();
    let [c, d] = generation_or_index.to_be_bytes();
    [kind, a, b, c, d]
}

#[test]
fn adr0036_a1_compressed_page_dictionary_has_the_same_pixels() {
    let catalog = "<< /Type /Catalog /Pages 2 0 R >>";
    let pages = "<< /Type /Pages /Kids [3 0 R] /Count 1 >>";
    let page = "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 4 3] /Contents 4 0 R >>";
    let content = "0 0 0 1 k 0 0 2 3 re f";
    let ordinary = build_pdf(
        &[
            catalog,
            pages,
            page,
            &format!(
                "<< /Length {} >>\nstream\n{content}\nendstream",
                content.len()
            ),
        ],
        "",
    );
    let mut compressed = b"%PDF-1.7\n".to_vec();
    let a = append_object(&mut compressed, 1, 0, catalog.as_bytes());
    let b = append_object(&mut compressed, 2, 0, pages.as_bytes());
    let d = append_stream(&mut compressed, 4, "", content.as_bytes());
    let object_stream = format!("3 0 {page}");
    let e = append_stream(
        &mut compressed,
        5,
        "/Type /ObjStm /N 1 /First 4 /Filter /FlateDecode",
        &crate::png::zlib(object_stream.as_bytes()),
    );
    let at = compressed.len();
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
        &mut compressed,
        6,
        "/Type /XRef /W [1 2 2] /Size 7 /Root 1 0 R /Filter [/ASCIIHexDecode /FlateDecode]",
        encoded.as_bytes(),
    );
    finish(&mut compressed, at);
    let render = |bytes: &[u8]| {
        let doc = Document::parse(bytes).unwrap();
        let pages = doc.pages().unwrap();
        crate::render::render_page(&doc, &pages[0], 72).unwrap()
    };
    assert_eq!(render(&ordinary), render(&compressed));
}

#[test]
fn adr0036_i1_latest_free_entry_and_generation_win() {
    let mut data = build_pdf(&["<< /Type /Catalog >>", "21", "31"], "");
    let old = xref_offset(&data);
    let object = append_object(&mut data, 2, 1, b"22");
    let at = data.len();
    data.extend(
        format!("xref\n2 2\n{object:010} 00001 n \n0000000000 00001 f \ntrailer\n<< /Size 4 /Root 1 0 R /Prev {old} >>\n").bytes(),
    );
    finish(&mut data, at);
    let doc = Document::parse(&data).unwrap();
    assert_eq!(resolve(&doc, 2, 1), Object::Int(22));
    assert_eq!(resolve(&doc, 2, 0), Object::Null);
    assert_eq!(resolve(&doc, 3, 0), Object::Null);
    assert_eq!(doc.object_numbers().collect::<Vec<_>>(), [1, 2]);
}

#[test]
fn adr0036_i1_hybrid_supplements_a_table_and_respects_a_later_deletion() {
    let mut data = build_pdf(&["<< /Type /Catalog >>", "21"], "");
    let old = xref_offset(&data);
    let object = append_object(&mut data, 2, 0, b"22");
    append_stream(&mut data, 3, "/Type /ObjStm /N 1 /First 4", b"4 0 44");
    let stream_offset = data.windows(8).rposition(|w| w == b"3 0 obj\n").unwrap();
    let hybrid = append_stream(
        &mut data,
        5,
        "/Type /XRef /Size 6 /Index [2 1 4 1] /W [1 2 2]",
        &[row(0, 0, 0), row(2, 3, 0)].concat(),
    );
    let at = data.len();
    data.extend(
        format!("xref\n2 2\n{object:010} 00000 n \n{stream_offset:010} 00000 n \n5 1\n{hybrid:010} 00000 n \ntrailer\n<< /Size 6 /Root 1 0 R /Prev {old} /XRefStm {hybrid} >>\n").bytes(),
    );
    finish(&mut data, at);
    let doc = Document::parse(&data).unwrap();
    assert_eq!(resolve(&doc, 2, 0), Object::Int(22));
    assert_eq!(resolve(&doc, 4, 0), Object::Int(44));
    let final_at = data.len();
    data.extend(
        format!("xref\n4 1\n0000000000 00001 f \ntrailer\n<< /Size 6 /Root 1 0 R /Prev {at} >>\n")
            .bytes(),
    );
    finish(&mut data, final_at);
    let updated = Document::parse(&data).unwrap();
    assert_eq!(resolve(&updated, 4, 0), Object::Null);
}

#[test]
fn adr0036_i3_rejects_cyclic_xref_or_stream_lengths() {
    let mut data = b"%PDF-1.7\n".to_vec();
    let at = data.len();
    data.extend(
        format!("xref\n0 1\n0000000000 65535 f \ntrailer\n<< /Size 1 /Root 1 0 R /Prev {at} >>\n")
            .bytes(),
    );
    finish(&mut data, at);
    assert!(
        Document::parse(&data)
            .err()
            .unwrap()
            .to_string()
            .contains("cycle")
    );

    let data = build_pdf(
        &[
            "<< /Type /Catalog >>",
            "<< /Length 2 0 R >>\nstream\n\nendstream",
        ],
        "",
    );
    let doc = Document::parse(&data).unwrap();
    assert!(doc.load(2).unwrap_err().to_string().contains("cycle"));
}

#[test]
fn adr0036_i2_uses_the_declared_index_and_rejects_a_standalone_reference() {
    let make = |body: &[u8], index| {
        let mut data = b"%PDF-1.7\n".to_vec();
        let root = append_object(&mut data, 1, 0, b"<< /Type /Catalog >>");
        let stream = append_stream(&mut data, 4, "/Type /ObjStm /N 2 /First 8", body);
        let at = data.len();
        let rows = [
            row(0, 0, 65535),
            row(1, root, 0),
            row(2, 4, 0),
            row(2, 4, index),
            row(1, stream, 0),
            row(1, at, 0),
        ]
        .concat();
        append_stream(
            &mut data,
            5,
            "/Type /XRef /W [1 2 2] /Size 6 /Root 1 0 R",
            &rows,
        );
        finish(&mut data, at);
        data
    };
    let data = make(b"2 0 3 3 12 13", 1);
    let doc = Document::parse(&data).unwrap();
    assert_eq!(doc.load(2).unwrap(), Object::Int(12));
    assert_eq!(doc.load(3).unwrap(), Object::Int(13));

    for (body, index, message) in [
        (b"2 0 3 3 12 13".as_slice(), 0, "does not match"),
        (b"2 0 3 3 12 13".as_slice(), 2, "index out of range"),
        (b"2 0 3 3 12 2 0 R".as_slice(), 1, "invalid object body"),
    ] {
        let data = make(body, index);
        assert!(
            Document::parse(&data)
                .unwrap()
                .load(3)
                .unwrap_err()
                .message()
                .contains(message)
        );
    }
}

#[test]
fn adr0036_i3_zero_width_only_supplies_a_defined_default() {
    let mut data = b"%PDF-1.7\n".to_vec();
    let offset = append_object(&mut data, 1, 0, b"<< /Type /Catalog >>");
    let at = data.len();
    append_stream(
        &mut data,
        2,
        "/Type /XRef /W [0 2 0] /Index [1 2] /Size 3 /Root 1 0 R",
        &[
            u16::try_from(offset).unwrap().to_be_bytes(),
            u16::try_from(at).unwrap().to_be_bytes(),
        ]
        .concat(),
    );
    finish(&mut data, at);
    assert!(
        Document::parse(&data)
            .unwrap()
            .load(1)
            .unwrap()
            .as_dict()
            .is_some()
    );

    let mut data = b"%PDF-1.7\n".to_vec();
    let at = data.len();
    append_stream(
        &mut data,
        2,
        "/Type /XRef /W [1 2 0] /Index [1 1] /Size 3 /Root 1 0 R",
        &[2, 0, 3],
    );
    finish(&mut data, at);
    assert!(
        Document::parse(&data)
            .err()
            .unwrap()
            .message()
            .contains("required xref stream field")
    );
}

#[test]
fn adr0036_i1_cached_image_does_not_resolve_a_different_generation() {
    let page = |generation| {
        format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 2 2] \
             /Resources << /XObject << /Im 6 {generation} R >> >> /Contents 5 0 R >>"
        )
    };
    let mut data = build_pdf(
        &[
            "<< /Type /Catalog /Pages 2 0 R >>",
            "<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 >>",
            &page(1),
            &page(0),
            "<< /Length 6 >>\nstream\n/Im Do\nendstream",
            "null",
        ],
        "",
    );
    let previous = xref_offset(&data);
    let image = append_object(
        &mut data,
        6,
        1,
        b"<< /Type /XObject /Subtype /Image /Width 1 /Height 1 /ColorSpace /DeviceGray \
        /BitsPerComponent 8 /Length 1 >>\nstream\n\x00\nendstream",
    );
    let at = data.len();
    data.extend(
        format!(
            "xref\n6 1\n{image:010} 00001 n \ntrailer\n<< /Size 7 /Root 1 0 R /Prev {previous} >>\n"
        )
        .bytes(),
    );
    finish(&mut data, at);
    let doc = Document::parse(&data).unwrap();
    let session = crate::render::Session::new(&doc, 72).unwrap();
    assert_eq!(session.render(0).unwrap().pixel(0, 1), [0, 0, 0]);
    assert_eq!(
        session.render(1).unwrap_err().to_string(),
        "page 2: object 6: offset 4: an XObject is not a stream"
    );
}

/// The most xref entries read for one document (docs/adr/0057).
const MAX_XREF_ENTRIES: usize = 1 << 22;
const TOO_MANY_XREF_ENTRIES: &str = "more than 4194304 xref entries";

/// The start of a file whose catalog is object 1, at an offset that fits
/// the one byte of a row of `W [0 1 0]`.
fn catalog_at_a_small_offset() -> (Vec<u8>, u8) {
    let mut data = b"%PDF-1.5\n".to_vec();
    let offset = append_object(&mut data, 1, 0, b"<< /Type /Catalog >>");
    (data, u8::try_from(offset).unwrap())
}

/// `count` rows of `W [0 1 0]`: objects in use at the offset 0, but for
/// the object 1 of a section that starts at the object 0.
fn small_rows(count: usize, catalog: Option<u8>) -> Vec<u8> {
    let mut rows = vec![0u8; count];
    if let Some(offset) = catalog {
        rows[1] = offset;
    }
    rows
}

/// A file of one xref stream of `count` rows.
fn one_xref_stream(count: usize) -> Vec<u8> {
    let (mut data, catalog) = catalog_at_a_small_offset();
    let at = append_stream(
        &mut data,
        2,
        &format!("/Type /XRef /W [0 1 0] /Size {count} /Root 1 0 R"),
        &small_rows(count, Some(catalog)),
    );
    finish(&mut data, at);
    data
}

/// A file of an xref stream of `older` rows and of an update of one row
/// for the object 1.
fn two_xref_streams(older: usize) -> Vec<u8> {
    let (mut data, catalog) = catalog_at_a_small_offset();
    let previous = append_stream(
        &mut data,
        2,
        &format!("/Type /XRef /W [0 1 0] /Size {older} /Root 1 0 R"),
        &small_rows(older, None),
    );
    let at = append_stream(
        &mut data,
        3,
        &format!("/Type /XRef /W [0 1 0] /Size {older} /Index [1 1] /Root 1 0 R /Prev {previous}"),
        &[catalog],
    );
    finish(&mut data, at);
    data
}

/// A hybrid file: a table of the one free entry of the object 0, and an
/// `XRefStm` of `supplement` rows.
fn table_and_xref_stream(supplement: usize) -> Vec<u8> {
    let (mut data, catalog) = catalog_at_a_small_offset();
    let stream = append_stream(
        &mut data,
        2,
        &format!("/Type /XRef /W [0 1 0] /Size {supplement}"),
        &small_rows(supplement, Some(catalog)),
    );
    let at = data.len();
    data.extend(
        format!(
            "xref\n0 1\n0000000000 65535 f \ntrailer\n<< /Size {supplement} /Root 1 0 R /XRefStm {stream} >>\n"
        )
        .bytes(),
    );
    finish(&mut data, at);
    data
}

/// A file of a table of 1,000 entries, and of the xref stream of an
/// older revision of `older` rows.
fn table_after_an_xref_stream(older: usize) -> Vec<u8> {
    let (mut data, catalog) = catalog_at_a_small_offset();
    let previous = append_stream(
        &mut data,
        2,
        &format!("/Type /XRef /W [0 1 0] /Size {older}"),
        &small_rows(older, None),
    );
    let at = data.len();
    data.extend(format!("xref\n0 1000\n0000000000 65535 f \n{catalog:010} 00000 n \n").bytes());
    (2..1_000).for_each(|_| data.extend(b"0000000000 00000 f \n"));
    data.extend(format!("trailer\n<< /Size {older} /Root 1 0 R /Prev {previous} >>\n").bytes());
    finish(&mut data, at);
    data
}

fn reads_its_catalog(data: &[u8]) {
    let doc = Document::parse(data).unwrap();
    assert!(matches!(resolve(&doc, 1, 0), Object::Dict(_)));
}

fn parse_error(data: &[u8]) -> String {
    Document::parse(data).err().unwrap().to_string()
}

#[test]
fn adr0057_i3_reads_exactly_the_limit_of_xref_entries() {
    reads_its_catalog(&one_xref_stream(MAX_XREF_ENTRIES));
}

#[test]
fn adr0057_i3_rejects_one_xref_entry_past_the_limit() {
    let error = parse_error(&one_xref_stream(MAX_XREF_ENTRIES + 1));
    assert!(error.contains(TOO_MANY_XREF_ENTRIES), "{error}");
}

#[test]
fn adr0057_i3_counts_the_entries_of_the_previous_sections() {
    reads_its_catalog(&two_xref_streams(MAX_XREF_ENTRIES - 1));
    let error = parse_error(&two_xref_streams(MAX_XREF_ENTRIES));
    assert!(error.contains(TOO_MANY_XREF_ENTRIES), "{error}");
}

#[test]
fn adr0057_i3_counts_the_entries_of_a_table_and_of_its_xref_stream() {
    reads_its_catalog(&table_and_xref_stream(MAX_XREF_ENTRIES - 1));
    let error = parse_error(&table_and_xref_stream(MAX_XREF_ENTRIES));
    assert!(error.contains(TOO_MANY_XREF_ENTRIES), "{error}");
}

#[test]
fn adr0057_i3_counts_the_entries_of_a_table() {
    reads_its_catalog(&table_after_an_xref_stream(MAX_XREF_ENTRIES - 1_000));
    let error = parse_error(&table_after_an_xref_stream(MAX_XREF_ENTRIES - 999));
    assert!(error.contains(TOO_MANY_XREF_ENTRIES), "{error}");
}

#[test]
fn adr0057_a1_an_xref_stream_of_rows_inflated_twice_stops_at_the_limit() {
    // The shape of the audit: 2^26 rows of one byte behind two Flate
    // filters.
    let rows = crate::png::zlib(&crate::png::zlib(&vec![0u8; 1 << 26]));
    let mut data = b"%PDF-1.5\n".to_vec();
    let at = append_stream(
        &mut data,
        1,
        "/Type /XRef /W [0 1 0] /Size 67108864 /Root 1 0 R /Filter [/FlateDecode /FlateDecode]",
        &rows,
    );
    finish(&mut data, at);
    assert!(data.len() < 1 << 20, "{} bytes", data.len());
    let error = parse_error(&data);
    assert!(error.contains(TOO_MANY_XREF_ENTRIES), "{error}");
}

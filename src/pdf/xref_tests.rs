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

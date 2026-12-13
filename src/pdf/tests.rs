use super::*;
use crate::fixed::Fixed;

/// A PDF from object bodies (numbered from 1) and extra trailer entries,
/// with a correct classic xref table.
pub(crate) fn build_pdf(objects: &[&str], trailer_extra: &str) -> Vec<u8> {
    let bytes: Vec<Vec<u8>> = objects.iter().map(|s| s.as_bytes().to_vec()).collect();
    build_pdf_bytes(&bytes, trailer_extra)
}

/// A PDF from object bodies given as bytes.
pub(crate) fn build_pdf_bytes(objects: &[Vec<u8>], trailer_extra: &str) -> Vec<u8> {
    let mut out = b"%PDF-1.6\n%\xE2\xE3\xCF\xD3\n".to_vec();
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
            "trailer\n<< /Size {} /Root 1 0 R {} >>\nstartxref\n{}\n%%EOF\n",
            objects.len() + 1,
            trailer_extra,
            xref
        )
        .into_bytes(),
    );
    out
}

fn stream(content: &str) -> String {
    format!(
        "<< /Length {} >>\nstream\n{}\nendstream",
        content.len(),
        content
    )
}

fn one_page(page_extra: &str, content: &str) -> Vec<u8> {
    build_pdf(
        &[
            "<< /Type /Catalog /Pages 2 0 R >>",
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
            &format!(
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100] /Resources << >> /Contents 4 0 R {page_extra} >>"
            ),
            &stream(content),
        ],
        "",
    )
}

fn n(s: &str) -> Fixed {
    Fixed::parse(s.as_bytes()).unwrap()
}

fn err_of(data: &[u8]) -> String {
    match Document::parse(data).and_then(|d| d.pages()) {
        Ok(_) => panic!("no error"),
        Err(e) => e.to_string(),
    }
}

// --- the lexer and the objects

#[test]
fn parses_the_kinds_of_objects() {
    let obj = parse_object_bytes(
        b"<< /A 1 /B -2.5 /C (str\\)ing) /D <48656C6C6F> /E [true false null] /F#20G 3 0 R >>",
    )
    .unwrap();
    let d = obj.as_dict().unwrap();
    assert_eq!(d.get(b"A".as_slice()), Some(&Object::Int(1)));
    assert_eq!(d.get(b"B".as_slice()), Some(&Object::Real(n("-2.5"))));
    assert_eq!(
        d.get(b"C".as_slice()),
        Some(&Object::String(b"str)ing".to_vec()))
    );
    assert_eq!(
        d.get(b"D".as_slice()),
        Some(&Object::String(b"Hello".to_vec()))
    );
    assert_eq!(
        d.get(b"E".as_slice()),
        Some(&Object::Array(vec![
            Object::Bool(true),
            Object::Bool(false),
            Object::Null
        ]))
    );
    assert_eq!(
        d.get(b"F G".as_slice()),
        Some(&Object::Ref(Ref {
            num: 3,
            generation: 0
        }))
    );
}

#[test]
fn literal_string_escapes() {
    let cases: [(&[u8], &[u8]); 7] = [
        (b"(a\\nb)", b"a\nb"),
        (b"(\\101\\60\\0)", b"A0\0"),
        (b"(a(b)c)", b"a(b)c"),
        (b"(a\\\nb)", b"ab"),
        (b"(a\r\nb)", b"a\nb"),
        (b"(a\rb)", b"a\nb"),
        (b"(\\q)", b"q"),
    ];
    cases.iter().for_each(|(src, want)| {
        assert_eq!(
            parse_object_bytes(src).unwrap(),
            Object::String(want.to_vec())
        )
    });
}

#[test]
fn hex_strings_ignore_whitespace_and_pad_odd_digits() {
    assert_eq!(
        parse_object_bytes(b"<48 65 6>").unwrap(),
        Object::String(vec![0x48, 0x65, 0x60])
    );
    assert_eq!(parse_object_bytes(b"<>").unwrap(), Object::String(vec![]));
    assert!(parse_object_bytes(b"<4G>").is_err());
}

#[test]
fn comments_are_whitespace() {
    assert_eq!(
        parse_object_bytes(b"% comment\n 42").unwrap(),
        Object::Int(42)
    );
}

#[test]
fn malformed_objects_are_errors() {
    for src in [&b"<< /A >>"[..], b"[1 2", b"(abc", b"<< 1 2 >>", b"]", b"{"] {
        assert!(
            parse_object_bytes(src).is_err(),
            "{}",
            String::from_utf8_lossy(src)
        );
    }
}

// --- the file structure

#[test]
fn reads_a_minimal_page() {
    let doc = Document::parse(&one_page("", "")).unwrap();
    let pages = doc.pages().unwrap();
    assert_eq!(pages.len(), 1);
    assert_eq!(pages[0].media_box, [n("0"), n("0"), n("200"), n("100")]);
    assert_eq!(pages[0].object, 3);
}

#[test]
fn rejects_invalid_references_and_encryption() {
    let cases: Vec<(Vec<u8>, &str)> = vec![
        (
            build_pdf(
                &[
                    "<< /Type /Catalog /Pages 2 0 R >>",
                    "<< /Type /Pages /Kids [] /Count 0 >>",
                ],
                "/Encrypt 2 0 R",
            ),
            "unsupported Encrypt",
        ),
        (
            build_pdf(
                &[
                    "<< /Type /Catalog /Pages 2 0 R >>",
                    "<< /Type /Pages /Kids [] /Count 0 >>",
                ],
                "/XRefStm 100",
            ),
            "does not point at the object",
        ),
        (
            build_pdf(
                &[
                    "<< /Type /Catalog /Pages 2 1 R >>",
                    "<< /Type /Pages /Kids [] /Count 0 >>",
                ],
                "",
            ),
            "page tree node is not a dictionary",
        ),
        (
            build_pdf(
                &[
                    "<< /Type /Catalog /Pages 2 0 R >>",
                    "<< /Type /ObjStm /N 0 /First 0 /Length 0 >>\nstream\n\nendstream",
                ],
                "",
            ),
            "a page tree node is neither Pages nor Page",
        ),
    ];
    cases.iter().for_each(|(data, want)| {
        let e = err_of(data);
        assert!(e.contains(want), "{e} does not contain {want}");
    });
}

#[test]
fn rejects_a_truncated_xref_stream() {
    let mut data = b"%PDF-1.6\n".to_vec();
    let at = data.len();
    data.extend(
        b"1 0 obj\n<< /Type /XRef /Size 2 /W [1 1 1] /Length 0 >>\nstream\n\nendstream\nendobj\n",
    );
    data.extend(format!("startxref\n{at}\n%%EOF\n").into_bytes());
    assert!(err_of(&data).contains("truncated xref stream"));
}

#[test]
fn rejects_a_broken_xref() {
    let mut data = one_page("", "");
    // removing a byte of the comment after the header moves every object
    // before its offset in the table: the table is rebuilt (docs/adr/0062)
    data.remove(10);
    let doc = Document::parse(&data).unwrap();
    assert_eq!(doc.warnings(), ["rebuilt the cross-reference table"]);
    assert_eq!(doc.pages().unwrap().len(), 1);
    let data = b"%PDF-1.6\nno startxref here\n".to_vec();
    assert!(err_of(&data).contains("no catalog in a rebuilt cross-reference table"));
    let data = b"not a pdf".to_vec();
    assert!(err_of(&data).contains("%PDF-"));
}

#[test]
fn page_tree_nodes_are_inherited() {
    let data = build_pdf(
        &[
            "<< /Type /Catalog /Pages 2 0 R >>",
            "<< /Type /Pages /Kids [3 0 R] /Count 2 /MediaBox [0 0 50 60] /Resources << /Font << /F1 7 0 R >> >> >>",
            "<< /Type /Pages /Parent 2 0 R /Kids [4 0 R 5 0 R] /Count 2 >>",
            "<< /Type /Page /Parent 3 0 R /Contents 6 0 R >>",
            "<< /Type /Page /Parent 3 0 R /Contents 6 0 R /MediaBox [0 0 10 20] /Resources << >> >>",
            &stream(""),
            "<< /Type /Font >>",
        ],
        "",
    );
    let pages = Document::parse(&data).unwrap().pages().unwrap();
    assert_eq!(pages.len(), 2);
    assert_eq!(pages[0].media_box[2], n("50"));
    assert!(pages[0].resources.contains_key(b"Font".as_slice()));
    assert_eq!(pages[1].media_box[2], n("10"));
    assert!(!pages[1].resources.contains_key(b"Font".as_slice()));
}

#[test]
fn a_cycle_in_the_page_tree_is_an_error() {
    let data = build_pdf(
        &[
            "<< /Type /Catalog /Pages 2 0 R >>",
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
            "<< /Type /Pages /Kids [2 0 R] /Count 1 >>",
        ],
        "",
    );
    assert!(err_of(&data).contains("cycle"));
}

#[test]
fn rotate_and_user_unit() {
    assert!(
        Document::parse(&one_page("/Rotate -90 /UserUnit 2.5", ""))
            .and_then(|document| document.pages())
            .is_ok()
    );
    assert!(err_of(&one_page("/Rotate 45", "")).contains("Rotate"));
    assert!(err_of(&one_page("/Rotate 90.0", "")).contains("Rotate"));
    assert!(err_of(&one_page("/UserUnit 0", "")).contains("UserUnit"));
    assert!(err_of(&one_page("/UserUnit -1", "")).contains("UserUnit"));
}

#[test]
fn adr0039_i1_reads_only_the_selected_page_box_and_its_fallbacks() {
    let data = build_pdf(
        &[
            "<< /Type /Catalog /Pages 2 0 R >>",
            "<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 /MediaBox [0 0 200 100] /CropBox [150 90 -10 10] /TrimBox /Invalid /Rotate -90 /UserUnit 9 >>",
            "<< /Type /Page /Parent 2 0 R /BleedBox [10 20 40 80] /ArtBox /Invalid /UserUnit 2.5 >>",
            "<< /Type /Page /Parent 2 0 R /CropBox 5 0 R /ArtBox [10 20 40 80] /Rotate 450 >>",
            "null",
        ],
        "",
    );
    let document = Document::parse(&data).unwrap();
    let media = [n("0"), n("0"), n("200"), n("100")];
    let crop = [n("0"), n("10"), n("150"), n("90")];
    let bleed = [n("10"), n("20"), n("40"), n("80")];
    let pages = document.pages().unwrap();
    assert_eq!(pages[0].media_box, media);
    assert_eq!(pages[0].rendering_box, media);
    assert_eq!(pages[0].rotate, 270);
    assert_eq!(pages[0].user_unit, n("2.5"));
    assert_eq!(pages[1].rotate, 90);
    assert_eq!(pages[1].user_unit, Fixed::ONE);

    let jobs = std::num::NonZeroUsize::MIN;
    for selected in [PageBox::Crop, PageBox::Trim] {
        let pages = document.pages_with_box(jobs, selected).unwrap();
        assert!(pages.iter().all(|page| page.rendering_box == crop));
        assert!(pages.iter().all(|page| page.media_box == media));
    }
    let pages = document.pages_with_box(jobs, PageBox::Bleed).unwrap();
    assert_eq!(pages[0].rendering_box, bleed);
    assert_eq!(pages[1].rendering_box, crop);
    assert!(document.pages_with_box(jobs, PageBox::Art).is_err());

    let data = one_page("/CropBox /Invalid /ArtBox [10 20 40 80]", "");
    let document = Document::parse(&data).unwrap();
    let pages = document.pages_with_box(jobs, PageBox::Art).unwrap();
    assert_eq!(pages[0].rendering_box, bleed);
    assert!(document.pages_with_box(jobs, PageBox::Trim).is_err());
}

#[test]
fn adr0039_i1_rejects_an_empty_page_box_intersection() {
    let data = one_page("/CropBox [200 10 201 20]", "");
    let document = Document::parse(&data).unwrap();
    let error = document
        .pages_with_box(std::num::NonZeroUsize::MIN, PageBox::Crop)
        .unwrap_err();
    assert!(error.to_string().contains("page 1"));
    assert!(error.to_string().contains("empty intersection"));
}

#[test]
fn adr0042_i1_selects_dynamic_annotation_rectangles_without_loading_payloads() {
    let data = build_pdf(
        &[
            "<< /Type /Catalog /Pages 2 0 R >>",
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
            "<< /Type /Page /MediaBox [0 0 20 20] /Annots 4 0 R >>",
            concat!(
                "[ << /Subtype /RichMedia /Rect [8 9 1 2] /RichMediaContent 9 0 R /AP 9 0 R /A 9 0 R >>",
                " 5 0 R << /Subtype /Screen /Rect 6 0 R >>",
                " << /Subtype /Movie /Rect [5 6 11 12] /F (Invalid) >>",
                " << /Subtype /Sound /Rect [6 7 12 13] /F 2.0 /Sound 9 0 R >>",
                " << /Subtype /Text /Rect [0 0 10 10] >> 9 0 R 99 0 R null 2 [1 2] ]",
            ),
            "<< /Subtype 7 0 R /Rect [13 4 19 10] >>",
            "[8 0 R 5 10 11]",
            "/3D",
            "4",
            "<< /Broken ] >>",
        ],
        "",
    );
    let document = Document::parse(&data).unwrap();
    assert!(document.load(9).is_err());
    let page = document.pages().unwrap().remove(0);
    assert_eq!(
        page.dynamic_annotations(),
        [
            ["1", "2", "8", "9"].map(n),
            ["13", "4", "19", "10"].map(n),
            ["4", "5", "10", "11"].map(n),
            ["5", "6", "11", "12"].map(n),
            ["6", "7", "12", "13"].map(n),
        ]
    );
}

#[test]
fn adr0042_i1_ignores_hidden_and_malformed_dynamic_annotations() {
    let data = build_pdf(
        &[
            "<< /Type /Catalog /Pages 2 0 R >>",
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
            concat!(
                "<< /Type /Page /MediaBox [0 0 20 20] /Annots [",
                " << /Subtype /Movie /Rect [1 1 5 5] /F 4 0 R >>",
                " << /Subtype /Sound /Rect [2 2 6 6] /F 5 0 R >>",
                " << /Subtype /Screen /Rect [1 2 1 5] >>",
                " << /Subtype /Screen /Rect [1 2 5] >>",
                " << /Subtype /RichMedia /Rect [1 /Invalid 5 6] >>",
                " << /Subtype /Screen /Rect [1 2 5 6 7] >>",
                " << /Subtype /3D >> << /Subtype /Movie /Rect [3 3 7 7] /F 4 >> ] >>",
            ),
            "2",
            "32",
        ],
        "",
    );
    let document = Document::parse(&data).unwrap();
    let page = document.pages().unwrap().remove(0);
    assert_eq!(page.dynamic_annotations(), [["3", "3", "7", "7"].map(n)]);
}

#[test]
fn adr0042_i4_treats_missing_or_nonarray_annots_as_empty() {
    for extra in ["", "/Annots null", "/Annots /Malformed", "/Annots 99 0 R"] {
        let doc = Document::parse(&one_page(extra, "")).unwrap();
        assert!(doc.pages().unwrap()[0].dynamic_annotations().is_empty());
    }
}

#[test]
fn adr0039_i2_reads_the_effective_pdf_version() {
    let build = |header, catalog| {
        let data = build_pdf(&[&format!("<< /Type /Catalog {catalog} >>")], "");
        replace_bytes(&data, "%PDF-1.6", header)
    };
    for (header, catalog, expected) in [
        ("%PDF-1.1", "", (1, 1)),
        ("%PDF-1.7", "/Version /2.0", (2, 0)),
        ("%PDF-2.0", "/Version /1.7", (2, 0)),
    ] {
        assert_eq!(
            Document::parse(&build(header, catalog)).unwrap().version(),
            expected
        );
    }
    for (header, catalog) in [
        ("%PDF-1.a", ""),
        ("%PDF-1.1", "/Version (1.2)"),
        ("%PDF-1.1", "/Version /1.a"),
    ] {
        let error = Document::parse(&build(header, catalog)).err().unwrap();
        assert!(error.message().contains("version"));
    }
}

fn pdf_with_contents_array(contents: &str, second: &str) -> Vec<u8> {
    build_pdf(
        &[
            "<< /Type /Catalog /Pages 2 0 R >>",
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
            &format!(
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 1 1] /Resources << >> /Contents {contents} >>"
            ),
            "<< /Length 1 >>\nstream\nq\nendstream",
            second,
            "[4 0 R 5 0 R]",
        ],
        "",
    )
}

#[test]
fn contents_arrays_are_joined_with_a_space() {
    for contents in ["[4 0 R 5 0 R]", "6 0 R"] {
        let data = pdf_with_contents_array(contents, "<< /Length 1 >>\nstream\nQ\nendstream");
        let pages = Document::parse(&data).unwrap().pages().unwrap();
        assert_eq!(pages[0].contents, b"q Q");
    }
}

#[test]
fn contents_arrays_report_the_number_of_a_broken_stream() {
    for contents in ["[4 0 R 5 0 R]", "6 0 R"] {
        let data = pdf_with_contents_array(
            contents,
            "<< /Length 1 /Filter /FlateDecode >>\nstream\nx\nendstream",
        );
        let error = Document::parse(&data).unwrap().pages().unwrap_err();
        assert_eq!(error.page(), Some(1));
        assert_eq!(error.object(), Some(5));
        assert!(error.message().contains("corrupt Flate data"));
    }
}

#[test]
fn flate_contents_and_unsupported_filters() {
    let z = include_bytes!("../../tests/fixtures/flate/fixed.zz");
    let mut data = build_pdf(
        &[
            "<< /Type /Catalog /Pages 2 0 R >>",
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 1 1] /Resources << >> /Contents 4 0 R >>",
            "PLACEHOLDER",
        ],
        "",
    );
    let at = data.windows(11).position(|w| w == b"PLACEHOLDER").unwrap();
    let mut stream_bytes =
        format!("<< /Length {} /Filter /FlateDecode >>\nstream\n", z.len()).into_bytes();
    stream_bytes.extend_from_slice(z);
    stream_bytes.extend(b"\nendstream");
    data.splice(at..at + 11, stream_bytes);
    // the splice moves no object before it, but the xref table after it
    let fixed_xref = rebuild_xref(&data);
    let pages = Document::parse(&fixed_xref).unwrap().pages().unwrap();
    assert_eq!(
        pages[0].contents,
        include_bytes!("../../tests/fixtures/flate/fixed.raw")
    );

    let lzw = replace_bytes(
        &one_page("", ""),
        "<< /Length 0 >>",
        "<< /Length 0 /Filter /LZWDecode >>",
    );
    assert!(err_of(&rebuild_xref(&lzw)).contains("LZWDecode: corrupt PDF filter data"));
    let parms = replace_bytes(
        &one_page("", ""),
        "<< /Length 0 >>",
        "<< /Length 0 /Filter /FlateDecode /DecodeParms << /Predictor 12 >> >>",
    );
    assert!(err_of(&rebuild_xref(&parms)).contains("FlateDecode: corrupt Flate data"));
}

/// The file with its xref table rebuilt from the "n 0 obj" lines and the
/// startxref pointing at it.
fn rebuild_xref(data: &[u8]) -> Vec<u8> {
    let xref_at = data.windows(5).rposition(|w| w == b"xref\n").unwrap();
    let body = &data[..xref_at];
    let offsets: Vec<usize> = (1..)
        .map_while(|i| {
            let tag = format!("\n{i} 0 obj\n").into_bytes();
            body.windows(tag.len())
                .position(|w| w == tag.as_slice())
                .map(|p| p + 1)
        })
        .collect();
    let mut out = body.to_vec();
    out.extend(format!("xref\n0 {}\n0000000000 65535 f \n", offsets.len() + 1).into_bytes());
    offsets
        .iter()
        .for_each(|o| out.extend(format!("{o:010} 00000 n \n").into_bytes()));
    out.extend(
        format!(
            "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{}\n%%EOF\n",
            offsets.len() + 1,
            xref_at
        )
        .into_bytes(),
    );
    out
}

#[test]
fn length_may_be_an_indirect_integer() {
    let data = build_pdf(
        &[
            "<< /Type /Catalog /Pages 2 0 R >>",
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 1 1] /Resources << >> /Contents 4 0 R >>",
            "<< /Length 5 0 R >>\nstream\nq Q\nendstream",
            "3",
        ],
        "",
    );
    assert_eq!(
        Document::parse(&data).unwrap().pages().unwrap()[0].contents,
        b"q Q"
    );
}

fn replace_bytes(data: &[u8], from: &str, to: &str) -> Vec<u8> {
    let at = data
        .windows(from.len())
        .position(|w| w == from.as_bytes())
        .unwrap();
    [&data[..at], to.as_bytes(), &data[at + from.len()..]].concat()
}

#[test]
fn keywords_and_plain_names_are_slices_of_the_data() {
    use lexer::{Lexer, Token};
    use std::borrow::Cow;
    let data = b"/F1 /F#20G BT Tj";
    let mut lx = Lexer::new(data, 0);
    let mut next = || lx.next_token().unwrap().unwrap().1;
    assert!(matches!(next(), Token::Name(Cow::Borrowed(b"F1"))));
    // A name with an escape is decoded into a Vec (7.3.5).
    assert!(matches!(next(), Token::Name(Cow::Owned(n)) if n == b"F G"));
    assert!(matches!(next(), Token::Keyword(k) if std::ptr::eq(k.as_ptr(), data[11..].as_ptr())));
    assert_eq!(next(), Token::Keyword(b"Tj"));
}

#[test]
fn pages_on_threads_are_the_pages_on_one_thread() {
    // docs/adr/0015: the contents are decoded on threads, and the error is
    // the one of the first page that fails, whatever the threads do.
    let jobs = |n| std::num::NonZeroUsize::new(n).unwrap();
    let page = |contents: &str| {
        format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 10 10] /Contents {contents} >>")
    };
    // Pages 2 and 4 have contents that are not streams; page 3 a stream.
    let doc_bytes = build_pdf(
        &[
            "<< /Type /Catalog /Pages 2 0 R >>",
            "<< /Type /Pages /Kids [3 0 R 4 0 R 5 0 R 6 0 R] /Count 4 >>",
            &page("7 0 R"),
            &page("1"),
            &page("7 0 R"),
            &page("(x)"),
            "<< /Length 3 >>\nstream\nq Q\nendstream",
        ],
        "/Root 1 0 R",
    );
    let doc = Document::parse(&doc_bytes).unwrap();
    let one = doc.pages().map_err(|e| e.to_string());
    assert!(one.is_err());
    [2, 3, 8].iter().for_each(|&n| {
        (0..20).for_each(|_| {
            assert_eq!(
                doc.pages_with(jobs(n)).map_err(|e| e.to_string()).err(),
                one.clone().err()
            );
        });
    });
    // The fixtures of Golem give the same pages.
    ["sample", "kanikosen"].iter().for_each(|name| {
        let data = std::fs::read(format!(
            "{}/tests/fixtures/golem/{name}.pdf",
            env!("CARGO_MANIFEST_DIR")
        ))
        .unwrap();
        let doc = Document::parse(&data).unwrap();
        let summary = |pages: Vec<Page>| {
            pages
                .iter()
                .map(|p| {
                    (
                        p.index,
                        p.object,
                        p.media_box,
                        p.contents.clone(),
                        format!("{:?}", p.resources),
                    )
                })
                .collect::<Vec<_>>()
        };
        assert_eq!(
            summary(doc.pages_with(jobs(4)).unwrap()),
            summary(doc.pages().unwrap())
        );
    });
}

// --- the limits on hostile input (docs/adr/0021)

/// `n` arrays nested around `1`, such as `[[1]]`.
fn nested(n: usize) -> String {
    format!("{}1{}", "[".repeat(n), "]".repeat(n))
}

/// The offset of the `n`th `[` after `key` in `data`.
fn nth_bracket_after(data: &[u8], key: &str, n: usize) -> usize {
    let at = data
        .windows(key.len())
        .position(|w| w == key.as_bytes())
        .unwrap();
    data[at..]
        .iter()
        .enumerate()
        .filter(|&(_, &c)| c == b'[')
        .nth(n - 1)
        .map(|(i, _)| at + i)
        .unwrap()
}

#[test]
fn arrays_and_dictionaries_nest_to_64_in_the_trailer() {
    let pdf = |n: usize| {
        build_pdf(
            &[
                "<< /Type /Catalog /Pages 2 0 R >>",
                "<< /Type /Pages /Kids [] /Count 0 >>",
            ],
            &format!("/Deep {}", nested(n)),
        )
    };
    // The trailer dictionary is the first level.
    assert!(Document::parse(&pdf(63)).unwrap().pages().is_ok());
    let data = pdf(64);
    let e = Document::parse(&data).err().unwrap();
    assert_eq!(e.message(), "arrays and dictionaries nested deeper than 64");
    // The 64th [ is the 65th opening.
    assert_eq!(e.offset(), Some(nth_bracket_after(&data, "/Deep", 64)));
    assert_eq!(e.page(), None);
}

#[test]
fn arrays_and_dictionaries_nest_to_64_in_an_object() {
    let pdf = |n: usize| {
        build_pdf(
            &[
                "<< /Type /Catalog /Pages 2 0 R >>",
                &format!(
                    "<< /Type /Pages /Kids [3 0 R] /Count 1 /Deep {} >>",
                    nested(n)
                ),
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 10 10] >>",
            ],
            "",
        )
    };
    assert_eq!(Document::parse(&pdf(63)).unwrap().pages().unwrap().len(), 1);
    let data = pdf(64);
    let e = Document::parse(&data).unwrap().pages().unwrap_err();
    assert_eq!(e.message(), "arrays and dictionaries nested deeper than 64");
    assert_eq!(e.object(), Some(2));
    assert_eq!(e.offset(), Some(nth_bracket_after(&data, "/Deep", 64)));
    // A dictionary nests as an array does.
    let dicts = |n: usize| format!("{}1{}", "<< /K ".repeat(n), " >>".repeat(n));
    let objects = |n: usize| {
        build_pdf(
            &[
                "<< /Type /Catalog /Pages 2 0 R >>",
                &format!(
                    "<< /Type /Pages /Kids [3 0 R] /Count 1 /Deep {} >>",
                    dicts(n)
                ),
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 10 10] >>",
            ],
            "",
        )
    };
    assert!(Document::parse(&objects(63)).unwrap().pages().is_ok());
    let e = Document::parse(&objects(64)).unwrap().pages().unwrap_err();
    assert_eq!(e.message(), "arrays and dictionaries nested deeper than 64");
}

/// A page tree of `depth` levels: `depth - 1` Pages in a chain, then a Page.
pub(crate) fn chain_pdf(depth: usize) -> Vec<u8> {
    let objects: Vec<String> = std::iter::once("<< /Type /Catalog /Pages 2 0 R >>".to_string())
        .chain((0..depth - 1).map(|k| {
            let media_box = if k == 0 { " /MediaBox [0 0 10 10]" } else { "" };
            format!(
                "<< /Type /Pages /Kids [{} 0 R] /Count 1{media_box} >>",
                k + 3
            )
        }))
        .chain(std::iter::once("<< /Type /Page >>".to_string()))
        .collect();
    let bodies: Vec<&str> = objects.iter().map(String::as_str).collect();
    build_pdf(&bodies, "")
}

#[test]
fn the_page_tree_nests_to_64() {
    let pages = Document::parse(&chain_pdf(64)).unwrap().pages().unwrap();
    assert_eq!(pages.len(), 1);
    assert_eq!(pages[0].object, 65);
    let e = Document::parse(&chain_pdf(65))
        .unwrap()
        .pages()
        .unwrap_err();
    assert_eq!(e.message(), "page tree nested deeper than 64");
    // The root is the first level; the 65th node is object 66.
    assert_eq!(e.object(), Some(66));
}

/// A PDF of one page whose content is `z`, Flate-compressed.
pub(crate) fn flate_page_pdf(z: &[u8]) -> Vec<u8> {
    let mut stream =
        format!("<< /Length {} /Filter /FlateDecode >>\nstream\n", z.len()).into_bytes();
    stream.extend_from_slice(z);
    stream.extend(b"\nendstream");
    build_pdf_bytes(
        &[
            b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
            b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
            b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 1 1] /Resources << >> /Contents 4 0 R >>"
                .to_vec(),
            stream,
        ],
        "",
    )
}

#[test]
fn a_stream_that_inflates_past_64_mib_is_an_error() {
    let data = flate_page_pdf(&crate::png::zlib(&vec![0u8; (1 << 26) + 1]));
    let e = Document::parse(&data).unwrap().pages().unwrap_err();
    assert_eq!(e.message(), "decoded data larger than 67108864 bytes");
    assert_eq!(e.page(), Some(1));
}

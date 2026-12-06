//! Rendering of named CFF outlines embedded as simple Type 1 fonts.

use super::{Text, draw_objects, render, stream};

pub(super) fn index(entries: &[&[u8]]) -> Vec<u8> {
    let mut bytes = Vec::from((entries.len() as u16).to_be_bytes());
    let mut offset = 1;
    bytes.extend([1, offset]);
    for entry in entries {
        offset += u8::try_from(entry.len()).unwrap();
        bytes.push(offset);
    }
    for entry in entries {
        bytes.extend_from_slice(entry);
    }
    bytes
}

pub(super) fn rectangle(width: i16) -> Vec<u8> {
    let mut program = vec![139, 139, 21]; // 0 0 rmoveto
    for distance in [width, 0, 0, 1000, -width, 0] {
        program.push(28);
        program.extend(distance.to_be_bytes());
    }
    program.extend([5, 14]); // rlineto; endchar closes the fourth side
    program
}

pub(super) fn font() -> Vec<u8> {
    let mut bytes = vec![1, 0, 4, 1];
    bytes.extend(index(&[b"X"]));
    let strings = index(&[b"Special"]);
    // The Top DICT INDEX has a five-byte header and three two-byte entries.
    let encoding_at = bytes.len() + 5 + 6 + strings.len() + 2;
    let encoding = [0x81, 2, 32, 0, 34, 0, 1, 33, 1, 135]; // 33 supplements SID 391
    let charset_at = encoding_at + encoding.len();
    let charset = [0, 1, 135, 0, 34, 0, 207, 1, 18]; // Special, A, eacute, Asmall
    let chars_at = charset_at + charset.len();
    bytes.extend(index(&[&[
        139 + encoding_at as u8,
        16,
        139 + charset_at as u8,
        15,
        139 + chars_at as u8,
        17,
    ]]));
    bytes.extend(strings);
    bytes.extend([0, 0]); // empty Global Subr INDEX
    bytes.extend(encoding);
    bytes.extend(charset);
    bytes.extend(index(&[
        &rectangle(100),
        &rectangle(400),
        &rectangle(200),
        &rectangle(300),
        &rectangle(500),
    ]));
    bytes
}

pub(super) fn objects(encoding: &str, missing_width: &str, content: &str) -> Vec<Vec<u8>> {
    vec![
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 40 40] /Resources << /Font << /F1 5 0 R >> >> /Contents 4 0 R >>".to_vec(),
        stream("", content.as_bytes()),
        format!(
            "<< /Type /Font /Subtype /Type1 /BaseFont /X /FontDescriptor 6 0 R \
             /FirstChar 32 /LastChar 34 /Widths [400 900 0] {encoding} >>"
        )
        .into_bytes(),
        format!(
            "<< /Type /FontDescriptor /FontName /X /Flags 4 /FontFile3 7 0 R {missing_width} >>"
        )
        .into_bytes(),
        stream("/Subtype /Type1C", &font()),
    ]
}

#[test]
fn adr0050_i2_uses_the_builtin_or_pdf_encoding_and_no_standard_fill() {
    for (encoding, bytes, paths) in [
        ("", "2041", "3 2 4 10 re f 7 2 1 10 re f"),
        ("/Encoding /WinAnsiEncoding", "E9", "3 2 3 10 re f"),
        ("/Encoding /MacRomanEncoding", "8E", "3 2 3 10 re f"),
        (
            "/Encoding /MacExpertEncoding",
            "6141",
            "3 2 5 10 re f 15 2 1 10 re f",
        ),
        (
            "/Encoding << /BaseEncoding /MacExpertEncoding /Differences [] >>",
            "6141",
            "3 2 5 10 re f 15 2 1 10 re f",
        ),
        (
            "/Encoding << /BaseEncoding /WinAnsiEncoding /Differences [66 /Special] >>",
            "4142",
            "3 2 2 10 re f 15 2 4 10 re f",
        ),
        (
            "/Encoding << /BaseEncoding /WinAnsiEncoding /Differences [65 /.notdef /NoGlyph] >>",
            "4142",
            "3 2 1 10 re f 15 2 1 10 re f",
        ),
    ] {
        let pdf = objects(
            encoding,
            "/MissingWidth 1200",
            &format!("BT /F1 10 Tf 3 2 Td <{bytes}> Tj ET"),
        );
        assert_eq!(
            draw_objects(&pdf).unwrap(),
            render(&Text::default(), paths).unwrap(),
            "{encoding} <{bytes}>"
        );
    }
}

#[test]
fn adr0050_i3_a1_draws_original_widths_and_tw_in_a_page_and_a_form() {
    let content = "BT /F1 10 Tf 2 Tw 3 2 Td <202122> Tj ET";
    let builtin = objects("", "", content);
    assert_eq!(
        draw_objects(&builtin).unwrap(),
        render(
            &Text::default(),
            "3 2 4 10 re f 9 2 4 10 re f 18 2 2 10 re f"
        )
        .unwrap()
    );

    let mut pdf = objects("/Encoding 8 0 R", "", content);
    pdf.push(b"<< /Type /Encoding /Differences [34 /Special 32 /A] >>".to_vec());
    let expected = render(
        &Text::default(),
        "3 2 2 10 re f 9 2 4 10 re f 18 2 4 10 re f",
    )
    .unwrap();
    assert_eq!(draw_objects(&pdf).unwrap(), expected);

    pdf[2] = b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 40 40] /Resources << /XObject << /Fm 9 0 R >> >> /Contents 4 0 R >>".to_vec();
    pdf[3] = stream("", b"/Fm Do");
    pdf.push(stream(
        "/Type /XObject /Subtype /Form /BBox [0 0 40 40] /Resources << /Font << /F1 5 0 R >> >>",
        content.as_bytes(),
    ));
    assert_eq!(draw_objects(&pdf).unwrap(), expected);
}

#[test]
fn adr0050_i3_missing_width_defaults_to_zero_and_glyphs_share_the_cache() {
    use crate::font::Font;
    use crate::pdf::{Document, tests::build_pdf_bytes};
    use std::sync::Arc;

    let objects = objects("", "", "");
    let bytes = build_pdf_bytes(&objects, "");
    let doc = Document::parse(&bytes).unwrap();
    let font = Font::load(&doc, &doc.load(5).unwrap()).unwrap();
    assert_eq!(font.width(31), crate::fixed::Fixed::ZERO);
    assert_eq!(font.width(35), crate::fixed::Fixed::ZERO);
    assert!(Arc::ptr_eq(
        &font.outline(32).unwrap(),
        &font.outline(33).unwrap()
    ));
    assert_eq!(font.interpretations(), 1);
}

#[test]
fn adr0050_i4_rejects_wrong_font_stream_and_encoding_dictionary() {
    let content = "BT /F1 10 Tf 3 2 Td <20> Tj ET";
    for (options, diagnostic) in [
        ("", "FontFile3"),
        ("/Subtype /Unknown", "FontFile3 Subtype"),
        ("/Subtype /CIDFontType0C", "FontFile3 Subtype"),
    ] {
        let mut pdf = objects("", "", content);
        pdf[6] = stream(options, &font());
        let error = draw_objects(&pdf).unwrap_err();
        assert!(error.message().contains(diagnostic), "{options}: {error}");
    }
    for (encoding, diagnostic) in [
        ("/Encoding << /Type /Font >>", "encoding dictionary Type"),
        (
            "/Encoding << /Differences [65 /A 65 /Special] >>",
            "Differences overlap",
        ),
        (
            "/Encoding << /BaseEncoding /StandardEncoding >>",
            "BaseEncoding",
        ),
    ] {
        let pdf = objects(encoding, "", content);
        let error = draw_objects(&pdf).unwrap_err();
        assert!(error.message().contains(diagnostic), "{encoding}: {error}");
    }
    let mut pdf = objects("", "", content);
    pdf[5] = b"<< /Type /FontDescriptor /FontName /X /Flags 4 >>".to_vec();
    let error = draw_objects(&pdf).unwrap_err();
    assert!(error.message().contains("no FontFile3"), "{error}");
}

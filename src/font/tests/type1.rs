//! Type 1 FontFile selection, encoding, positioning, and preflight in PDF.

use super::{Text, draw_objects, render, stream};

#[path = "../../../tests/common/type1.rs"]
mod fixture;

use fixture::FlexFixture;

fn options([clear, cipher, trailer]: [usize; 3]) -> String {
    format!("/Length1 {clear} /Length2 {cipher} /Length3 {trailer}")
}

pub(super) fn objects(encoding: &str, content: &str, standard: bool) -> Vec<Vec<u8>> {
    let (font, lengths) = fixture::program(standard, false);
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
        b"<< /Type /FontDescriptor /FontName /X /Flags 4 /FontFile 7 0 R /MissingWidth 1200 >>".to_vec(),
        stream(&options(lengths), &font),
    ]
}

#[test]
fn adr0051_i3_uses_standard_and_custom_font_encodings_and_pdf_overrides() {
    for (standard, encoding, bytes, paths) in [
        (true, "", "4141", "3 2 2 10 re f 15 2 2 10 re f"),
        (false, "", "2041", "3 2 4 10 re f 7 2 1 10 re f"),
        (false, "/Encoding /WinAnsiEncoding", "E9", "3 2 3 10 re f"),
        (false, "/Encoding /MacRomanEncoding", "8E", "3 2 3 10 re f"),
        (false, "/Encoding /MacExpertEncoding", "61", "3 2 5 10 re f"),
        (
            false,
            "/Encoding << /BaseEncoding /WinAnsiEncoding /Differences [65 /Special /NoGlyph] >>",
            "4142",
            "3 2 4 10 re f 15 2 1 10 re f",
        ),
    ] {
        let pdf = objects(
            encoding,
            &format!("BT /F1 10 Tf 3 2 Td <{bytes}> Tj ET"),
            standard,
        );
        assert_eq!(
            draw_objects(&pdf).unwrap(),
            render(&Text::default(), paths).unwrap(),
            "{encoding} <{bytes}>"
        );
    }
}

#[test]
fn adr0051_i3_a1_draws_original_widths_tw_and_tr_in_a_page_and_a_form() {
    let encoding = "/Encoding << /Differences [34 /Special 32 /A] >>";
    let expected = |draw| {
        let content = format!("BT /F1 10 Tf {draw} Tr 2 Tw 3 2 Td <202122> Tj ET");
        let mut pdf = objects(encoding, &content, false);
        let op = if draw == 0 { "f" } else { "S" };
        let paths = format!("3 2 2 10 re {op} 9 2 4 10 re {op} 18 2 4 10 re {op}");
        let expected = render(&Text::default(), &paths).unwrap();
        assert_eq!(draw_objects(&pdf).unwrap(), expected);

        pdf[2] = b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 40 40] /Resources << /XObject << /Fm 8 0 R >> >> /Contents 4 0 R >>".to_vec();
        pdf[3] = stream("", b"/Fm Do");
        pdf.push(stream(
            "/Type /XObject /Subtype /Form /BBox [0 0 40 40] /Resources << /Font << /F1 5 0 R >> >>",
            content.as_bytes(),
        ));
        assert_eq!(draw_objects(&pdf).unwrap(), expected);
    };
    // The fixture's PaintType is 2. PDF Tr alone determines fill and stroke.
    expected(0);
    expected(1);
}

#[test]
fn adr0051_i1_fontfile_lengths_measure_decoded_data_and_allow_no_trailer() {
    let (mut font, mut lengths) = fixture::program(false, false);
    font.truncate(lengths[0] + lengths[1]);
    lengths[2] = 0;
    let compressed = crate::png::zlib(&font);
    let mut pdf = objects("", "BT /F1 10 Tf 3 2 Td <20> Tj ET", false);
    pdf[6] = stream(
        &format!("/Filter /FlateDecode {}", options(lengths)),
        &compressed,
    );
    assert_eq!(
        draw_objects(&pdf).unwrap(),
        render(&Text::default(), "3 2 4 10 re f").unwrap()
    );
}

#[test]
fn adr0051_i4_rejects_missing_wrong_type_negative_and_inconsistent_fontfile_lengths() {
    let (font, [clear, cipher, trailer]) = fixture::program(false, false);
    let mut pdf = objects("", "BT /F1 10 Tf 3 2 Td <20> Tj ET", false);
    for (options, key) in [
        (format!("/Length2 {cipher} /Length3 {trailer}"), "Length1"),
        (
            format!("/Length1 {clear} /Length2 {cipher}.0 /Length3 {trailer}"),
            "Length2",
        ),
        (
            format!("/Length1 {clear} /Length2 {cipher} /Length3 -1"),
            "Length3",
        ),
        (
            format!(
                "/Length1 {clear} /Length2 {cipher} /Length3 {}",
                trailer + 1
            ),
            "must match the decoded stream",
        ),
    ] {
        pdf[6] = stream(&options, &font);
        let error = draw_objects(&pdf).unwrap_err();
        assert!(error.message().contains(key), "{options}: {error}");
    }
}

#[test]
fn adr0052_i1_i2_i3_a1_draws_seac_in_a_page_and_form_with_pdf_advances() {
    let (font, lengths) = fixture::seac_program(None);
    let expected = render(
        &Text::default(),
        "6 3 2 4 re 5 13 1 2 re 12 3 2 4 re 11 13 1 2 re 21 3 2 4 re 20 13 1 2 re f",
    )
    .unwrap();
    for encoding in [
        "",
        "/Encoding << /Differences [32 /Aacute /Aacute /Aacute 65 /acute 194 /A] >>",
    ] {
        let content = "BT /F1 10 Tf 2 Tw 3 2 Td <202122> Tj ET";
        let mut pdf = objects(encoding, content, false);
        pdf[6] = stream(&options(lengths), &font);
        assert_eq!(draw_objects(&pdf).unwrap(), expected);

        pdf[2] = b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 40 40] /Resources << /XObject << /Fm 8 0 R >> >> /Contents 4 0 R >>".to_vec();
        pdf[3] = stream("", b"/Fm Do");
        pdf.push(stream(
            "/Type /XObject /Subtype /Form /BBox [0 0 40 40] /Resources << /Font << /F1 5 0 R >> >>",
            content.as_bytes(),
        ));
        assert_eq!(draw_objects(&pdf).unwrap(), expected);
    }
}

fn flex_objects(kind: FlexFixture, content: &str) -> Vec<Vec<u8>> {
    let (font, lengths) = fixture::flex_program(kind);
    let mut pdf = objects("", content, false);
    pdf[6] = stream(&options(lengths), &font);
    pdf
}

#[test]
fn adr0054_i1_i2_a1_horizontal_and_vertical_flex_match_explicit_curves_in_page_and_form() {
    let content = "BT /F1 20 Tf 2 Tw 3 2 Td <2021> Tj ET";
    let expected = draw_objects(&flex_objects(FlexFixture::ExplicitCurves, content)).unwrap();
    assert!(expected.pixels.iter().any(|&sample| sample != 255));
    let mut pdf = flex_objects(FlexFixture::Flex, content);
    assert_eq!(draw_objects(&pdf).unwrap(), expected);

    pdf[2] = b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 40 40] /Resources << /XObject << /Fm 8 0 R >> >> /Contents 4 0 R >>".to_vec();
    pdf[3] = stream("", b"/Fm Do");
    pdf.push(stream(
        "/Type /XObject /Subtype /Form /BBox [0 0 40 40] /Resources << /Font << /F1 5 0 R >> >>",
        content.as_bytes(),
    ));
    assert_eq!(draw_objects(&pdf).unwrap(), expected);
}

#[test]
fn adr0054_i3_hint_replacement_keeps_outlines_pdf_widths_and_word_spacing() {
    let content = "BT /F1 20 Tf 2 Tw 3 2 Td <202122> Tj ET";
    let explicit = "BT /F1 20 Tf 3 2 Td <20> Tj 10 0 Td <21> Tj 18 0 Td <22> Tj ET";
    // The first code advances by 8 points plus Tw. The second advances by 18.
    let expected = draw_objects(&flex_objects(FlexFixture::ExplicitCurves, explicit)).unwrap();
    let flex = draw_objects(&flex_objects(FlexFixture::Flex, content)).unwrap();
    let hint = draw_objects(&flex_objects(FlexFixture::HintReplacement, content)).unwrap();
    assert_eq!(flex, expected);
    assert_eq!(hint, expected);
}

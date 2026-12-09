//! Form XObjects: the BBox, the Matrix, the graphics state, the nesting
//! and the errors (docs/adr/0027).

use super::image_tests::pdf_with_streams;
use super::tests::{page_pdf, render_pdf};
use crate::raster::Canvas;

/// A Form XObject with the given dictionary entries and content.
fn form(dict: &str, content: &str) -> (String, Vec<u8>) {
    (
        format!("/Type /XObject /Subtype /Form {dict}"),
        content.as_bytes().to_vec(),
    )
}

const NO_RESOURCES: &str = "/Resources << >>";

fn draw(media_box: &str, content: &str, streams: &[(String, Vec<u8>)]) -> Canvas {
    render_pdf(&pdf_with_streams(media_box, content, streams), 72).unwrap()
}

fn error(media_box: &str, content: &str, streams: &[(String, Vec<u8>)]) -> String {
    render_pdf(&pdf_with_streams(media_box, content, streams), 72)
        .unwrap_err()
        .to_string()
}

fn plain(media_box: &str, content: &str) -> Canvas {
    render_pdf(&page_pdf(media_box, "", content, &[]), 72).unwrap()
}

#[test]
fn the_bbox_clips_the_contents() {
    // The form fills the whole page, but its BBox is 10 × 10 at (5, 5).
    let c = draw(
        "0 0 20 20",
        "/X1 Do",
        &[form(
            &format!("/BBox [5 5 15 15] {NO_RESOURCES}"),
            "0 0 100 100 re f",
        )],
    );
    assert_eq!(c, plain("0 0 20 20", "5 5 10 10 re f"));
    // The BBox is mapped by the CTM, and its edges are antialiased as a
    // clip is: the fill reaches beyond the BBox on every side.
    let c = draw(
        "0 0 20 20",
        "q 1 0 0 1 0.5 0.5 cm /X1 Do Q",
        &[form(
            &format!("/BBox [0 0 9.3 9.3] {NO_RESOURCES}"),
            "-10 -10 100 100 re f",
        )],
    );
    assert_eq!(c, plain("0 0 20 20", "0.5 0.5 9.3 9.3 re f"));
}

#[test]
fn the_matrix_multiplies_the_ctm() {
    let c = draw(
        "0 0 20 20",
        "q 1 0 0 1 2 2 cm /X1 Do Q",
        &[form(
            &format!("/BBox [0 0 100 100] /Matrix [2 0 0 2 1 1] {NO_RESOURCES}"),
            "0 0 5 5 re f",
        )],
    );
    // (0, 0) to (5, 5), by the Matrix to (1, 1) to (11, 11), by the CTM
    // to (3, 3) to (13, 13).
    assert_eq!(c, plain("0 0 20 20", "3 3 10 10 re f"));
    // Golem's form: the BBox mapped to the unit square, placed by cm.
    let c = draw(
        "0 0 200 100",
        "q 100 0 0 50 10 20 cm /X1 Do Q",
        &[form(
            &format!("/BBox [0 0 200 100] /Matrix [0.005 0 0 0.01 0 0] {NO_RESOURCES}"),
            "0 0 100 50 re f",
        )],
    );
    assert_eq!(c, plain("0 0 200 100", "10 20 50 25 re f"));
}

#[test]
fn the_graphics_state_is_restored_after_do() {
    // The form changes the fill color, the line width and the CTM; the
    // rectangle after it is black and 1 point wide, where it was.
    let c = draw(
        "0 0 40 40",
        "/X1 Do 0 0 10 10 re f 5 w 20 20 m 40 20 l S",
        &[form(
            &format!("/BBox [0 0 100 100] {NO_RESOURCES}"),
            "0 0 1 0 k 1 0 0 0 K 20 w 2 0 0 2 10 10 cm 0 0 5 5 re f",
        )],
    );
    assert_eq!(
        c,
        plain(
            "0 0 40 40",
            "0 0 1 0 k 10 10 10 10 re f 0 0 0 1 k 0 0 10 10 re f 5 w 20 20 m 40 20 l S"
        )
    );
    // The clip of the BBox is gone after Do.
    let c = draw(
        "0 0 20 20",
        "/X1 Do 0 0 20 20 re f",
        &[form(&format!("/BBox [0 0 5 5] {NO_RESOURCES}"), "")],
    );
    assert!(c.pixels.iter().all(|&v| v == 0));
    // A form does not change the clip of the page.
    let c = draw(
        "0 0 20 20",
        "0 0 10 10 re W n /X1 Do",
        &[form(
            &format!("/BBox [0 0 100 100] {NO_RESOURCES}"),
            "0 0 100 100 re f",
        )],
    );
    assert_eq!(c, plain("0 0 20 20", "0 0 10 10 re f"));
}

#[test]
fn the_names_of_a_form_come_from_its_resources() {
    // The form's color space /C1 is an ICCBased RGB space of its own
    // resources, which the page does not have.
    let c = draw(
        "0 0 20 20",
        "/X1 Do",
        &[
            form(
                "/BBox [0 0 100 100] /Resources << /ColorSpace << /C1 [/ICCBased 6 0 R] >> >>",
                "/C1 cs 1 0 0 sc 0 0 10 10 re f",
            ),
            ("/N 3".into(), vec![]),
        ],
    );
    assert_eq!(c.pixel(5, 15), [255, 0, 0]);
    let e = error(
        "0 0 20 20",
        "/X1 Do",
        &[form(
            &format!("/BBox [0 0 100 100] {NO_RESOURCES}"),
            "/C1 cs 1 0 0 sc 0 0 10 10 re f",
        )],
    );
    assert!(e.contains("no color space C1"), "{e}");
}

#[test]
fn adr0039_i2_modern_form_without_resources_can_draw_a_path() {
    let mut pdf = pdf_with_streams(
        "0 0 20 20",
        "/X1 Do",
        &[form("/BBox [0 0 100 100]", "0 0 10 10 re f")],
    );
    pdf[5..8].copy_from_slice(b"2.0");
    let c = render_pdf(&pdf, 72).unwrap();
    assert_eq!(c, plain("0 0 20 20", "0 0 10 10 re f"));
}

#[test]
fn adr0039_a2_missing_form_resources_use_the_page_in_pdf_1_x() {
    fn stream(dict: &str, data: &str) -> String {
        format!(
            "<< /Type /XObject /Subtype /Form {dict} /Length {} >>\nstream\n{data}\nendstream",
            data.len()
        )
    }

    let make = |header: &[u8; 3], catalog_version: &str, inner_resources: &str| {
        let page_content = "/Outer Do 1 0 0 1 6 0 cm /Swatch Do";
        let objects = [
            format!("<< /Type /Catalog /Pages 2 0 R {catalog_version} >>"),
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".into(),
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 20 20] /Resources << /XObject << /Outer 5 0 R /Swatch 7 0 R >> >> /Contents 4 0 R >>".into(),
            format!("<< /Length {} >>\nstream\n{page_content}\nendstream", page_content.len()),
            stream(
                "/BBox [0 0 20 20] /Resources << /XObject << /Inner 6 0 R /Swatch 8 0 R >> >>",
                "/Inner Do 1 0 0 1 3 0 cm /Swatch Do",
            ),
            stream(&format!("/BBox [0 0 20 20] {inner_resources}"), "/Swatch Do"),
            stream("/BBox [0 0 20 20] /Resources << >>", "0 0 1 rg 0 0 2 2 re f"),
            stream("/BBox [0 0 20 20] /Resources << >>", "1 0 0 rg 0 0 2 2 re f"),
        ];
        let refs: Vec<_> = objects.iter().map(String::as_str).collect();
        let mut pdf = crate::pdf::tests::build_pdf(&refs, "");
        pdf[5..8].copy_from_slice(header);
        pdf
    };

    for header in [b"1.1", b"1.7"] {
        let legacy = render_pdf(&make(header, "", ""), 72).unwrap();
        assert_eq!(legacy.pixel(0, 19), [0, 0, 255]);
        assert_eq!(legacy.pixel(3, 19), [255, 0, 0]);
        assert_eq!(legacy.pixel(6, 19), [0, 0, 255]);
    }

    for pdf in [
        make(b"1.7", "/Version /2.0", ""),
        make(b"2.0", "/Version /1.7", ""),
        make(b"1.1", "", "/Resources << >>"),
    ] {
        let message = render_pdf(&pdf, 72).unwrap_err().to_string();
        assert!(
            message.contains("no XObject Swatch in the resources"),
            "{message}"
        );
    }
}

#[test]
fn adr0039_i3_postscript_xobjects_do_not_decode_or_draw() {
    let c = draw(
        "0 0 20 20",
        "1 0 0 rg 0 0 3 3 re f /X1 Do 4 0 3 3 re f",
        &[(
            "/Type /XObject /Subtype /PS /Filter /Unsupported".into(),
            b"not valid PostScript".to_vec(),
        )],
    );
    assert_eq!(c, plain("0 0 20 20", "1 0 0 rg 0 0 3 3 re f 4 0 3 3 re f"));
}

#[test]
fn a_form_may_do_images_and_forms() {
    // The form places an image, and another form places that form.
    let image = (
        "/Type /XObject /Subtype /Image /Width 1 /Height 1 /ColorSpace /DeviceGray /BitsPerComponent 8".to_string(),
        vec![0u8],
    );
    let c = draw(
        "0 0 20 20",
        "/X1 Do",
        &[
            form(
                "/BBox [0 0 100 100] /Resources << /XObject << /F 6 0 R >> >>",
                "q 1 0 0 1 2 2 cm /F Do Q",
            ),
            form(
                "/BBox [0 0 100 100] /Resources << /XObject << /I 7 0 R >> >>",
                "q 10 0 0 10 0 0 cm /I Do Q",
            ),
            image,
        ],
    );
    assert_eq!(c, plain("0 0 20 20", "2 2 10 10 re f"));
}

/// The streams of `n` forms, each placing the next, the last filling.
fn nested(n: usize) -> Vec<(String, Vec<u8>)> {
    (0..n)
        .map(|i| {
            let content = if i + 1 == n {
                "0 0 10 10 re f".to_string()
            } else {
                "/F Do".to_string()
            };
            form(
                &format!(
                    "/BBox [0 0 100 100] /Resources << /XObject << /F {} 0 R >> >>",
                    i + 6
                ),
                &content,
            )
        })
        .collect()
}

#[test]
fn forms_nest_eight_deep_and_not_nine() {
    let c = draw("0 0 20 20", "/X1 Do", &nested(8));
    assert_eq!(c, plain("0 0 20 20", "0 0 10 10 re f"));
    let e = error("0 0 20 20", "/X1 Do", &nested(9));
    assert!(e.contains("forms nested deeper than 8"), "{e}");
    // A form that places itself stops with the same error.
    let e = error(
        "0 0 20 20",
        "/X1 Do",
        &[form(
            "/BBox [0 0 100 100] /Resources << /XObject << /F 5 0 R >> >>",
            "0 0 1 1 re f /F Do",
        )],
    );
    assert!(e.contains("forms nested deeper than 8"), "{e}");
    // The check finds the error without drawing.
    use crate::pdf::Document;
    let data = pdf_with_streams("0 0 20 20", "/X1 Do", &nested(9));
    let doc = Document::parse(&data).unwrap();
    let pages = doc.pages().unwrap();
    let e = super::check_page(&doc, &pages[0], 72)
        .unwrap_err()
        .to_string();
    assert!(e.contains("forms nested deeper than 8"), "{e}");
}

#[test]
fn unsupported_form_properties_are_errors() {
    // A transparency group is drawn since docs/adr/0073.
    let c = draw(
        "0 0 20 20",
        "/X1 Do",
        &[form(
            &format!("/BBox [0 0 100 100] /Group << /S /Transparency >> {NO_RESOURCES}"),
            "0 0 1 rg 0 0 10 10 re f",
        )],
    );
    assert_eq!(c.pixel(5, 15), [0, 0, 255]);
    let e = error(
        "0 0 20 20",
        "/X1 Do",
        &[form(
            &format!("/BBox [0 0 100 100] /Ref << /F (a.pdf) >> {NO_RESOURCES}"),
            "",
        )],
    );
    assert!(e.contains("unsupported Ref"), "{e}");
    // OC follows the optional content of the document (docs/adr/0074): a
    // reference to no object is null, which is visible.
    let c = draw(
        "0 0 20 20",
        "/X1 Do",
        &[form(
            &format!("/BBox [0 0 100 100] /OC 6 0 R {NO_RESOURCES}"),
            "0 0 10 10 re f",
        )],
    );
    assert_eq!(c, plain("0 0 20 20", "0 0 10 10 re f"));
    let e = error(
        "0 0 20 20",
        "/X1 Do",
        &[form(
            &format!("/BBox [0 0 100 100] /FormType 2 {NO_RESOURCES}"),
            "",
        )],
    );
    assert!(e.contains("unsupported FormType 2"), "{e}");
    let c = draw(
        "0 0 20 20",
        "/X1 Do",
        &[form(
            &format!("/BBox [0 0 100 100] /FormType 1 {NO_RESOURCES}"),
            "0 0 10 10 re f",
        )],
    );
    assert_eq!(c, plain("0 0 20 20", "0 0 10 10 re f"));
}

#[test]
fn a_font_selection_outside_bt_is_allowed_in_a_form() {
    // Tz and Tr outside a text object work as they do on a page.
    let content = "100 Tz 0 Tr 0 0 10 10 re f";
    let c = draw(
        "0 0 20 20",
        "/X1 Do",
        &[form(
            &format!("/BBox [0 0 100 100] {NO_RESOURCES}"),
            content,
        )],
    );
    assert_eq!(c, plain("0 0 20 20", content));
    assert_eq!(c.pixel(0, 19), [0, 0, 0]);
    assert_eq!(c.pixel(15, 0), [255, 255, 255]);
    // Tf reports the missing font in the form's resources.
    let e = error(
        "0 0 20 20",
        "/X1 Do",
        &[form(
            &format!("/BBox [0 0 100 100] {NO_RESOURCES}"),
            "/F1 12 Tf",
        )],
    );
    assert!(e.ends_with("offset 7: no font F1 in the resources"), "{e}");
}

#[test]
fn the_errors_of_a_form_name_its_object_and_offset() {
    let e = error(
        "0 0 20 20",
        "/X1 Do",
        &[form(
            &format!("/BBox [0 0 100 100] {NO_RESOURCES}"),
            "0 0 10 10 re f /G000 BI",
        )],
    );
    assert!(
        e.contains("page 1: object 5: offset 21: unsupported operator BI"),
        "{e}"
    );
    let e = error(
        "0 0 20 20",
        "/X1 Do",
        &[form(&format!("/BBox [0 0 100 100] {NO_RESOURCES}"), "q")],
    );
    assert!(e.contains("q not closed"), "{e}");
}

#[test]
fn a_form_whose_content_is_corrupt_is_an_error() {
    let e = error(
        "0 0 20 20",
        "/X1 Do",
        &[(
            format!(
                "/Type /XObject /Subtype /Form /Filter /FlateDecode /BBox [0 0 100 100] {NO_RESOURCES}"
            ),
            b"xyz".to_vec(),
        )],
    );
    assert!(!e.is_empty());
    let e = error(
        "0 0 20 20",
        "/X1 Do",
        &[form(&format!("/BBox [0 0 100] {NO_RESOURCES}"), "")],
    );
    assert!(e.contains("rectangle"), "{e}");
    let e = error(
        "0 0 20 20",
        "/X1 Do",
        &[form(
            &format!("/BBox [0 0 100 100] /Matrix [1 0 0] {NO_RESOURCES}"),
            "",
        )],
    );
    assert!(e.contains("malformed Matrix"), "{e}");
    let e = error("0 0 20 20", "/X1 Do", &[form(NO_RESOURCES, "")]);
    assert!(e.contains("BBox"), "{e}");
    let e = error(
        "0 0 20 20",
        "/X1 Do",
        &[("/Type /XObject /Subtype /Unknown".into(), vec![])],
    );
    assert!(e.contains("unsupported XObject Subtype Unknown"), "{e}");
    let e = render_pdf(&page_pdf("0 0 20 20", "", "/X1 Do", &[]), 72)
        .unwrap_err()
        .to_string();
    assert!(e.contains("no XObject X1"), "{e}");
}

#[test]
fn corrupted_forms_never_panic() {
    // Every byte of the content of a form (with a clip, a stroke, a
    // nested form and an image) overwritten in turn, and every
    // truncation: an image or an error, never a panic.
    let content = b"q 0 0 50 50 re W n 1 0 0 1 2 2 cm 0.5 w 0 0 m 40 40 l S /F Do /I Do Q 0 0 1 0 k 5 5 10 10 re f";
    let mut state = 0x0027_4321u32;
    let mut next = || {
        state = state.wrapping_mul(1_103_515_245).wrapping_add(12345);
        (state >> 16) as u8
    };
    let render = |content: &[u8]| {
        let pdf = pdf_with_streams(
            "0 0 20 20",
            "/X1 Do",
            &[
                (
                    "/Type /XObject /Subtype /Form /BBox [0 0 100 100] /Resources << /XObject << /F 6 0 R /I 7 0 R >> >>".into(),
                    content.to_vec(),
                ),
                form(
                    "/BBox [0 0 100 100] /Resources << /XObject << /I 7 0 R >> >>",
                    "q 10 0 0 10 0 0 cm /I Do Q",
                ),
                (
                    "/Type /XObject /Subtype /Image /Width 1 /Height 1 /ColorSpace /DeviceGray /BitsPerComponent 8".into(),
                    vec![0u8],
                ),
            ],
        );
        let _ = render_pdf(&pdf, 72);
    };
    render(content);
    (0..content.len()).for_each(|i| {
        let mut bad = content.to_vec();
        bad[i] = next();
        render(&bad);
        bad[i] = b' ';
        render(&bad);
        render(&content[..i]);
    });
}

#[test]
fn a_degenerate_bbox_draws_nothing() {
    let c = draw(
        "0 0 20 20",
        "/X1 Do",
        &[form(
            &format!("/BBox [5 5 5 15] {NO_RESOURCES}"),
            "0 0 100 100 re f",
        )],
    );
    assert!(c.pixels.iter().all(|&v| v == 255));
}

#[test]
fn adr0038_a1_form_inherits_flatness_and_draws_short_forms_and_device_colors() {
    let content = "0 0 1 rg 1 0 0 RG 0 w 1 1 m 1 7 6 9 v 9 9 12 1 y b*";
    let in_form = draw(
        "0 0 20 20",
        ".01 i /X1 Do",
        &[form(
            &format!("/BBox [0 0 20 20] /Matrix [1 0 0 1 2 2] {NO_RESOURCES}"),
            content,
        )],
    );
    let in_page = plain("0 0 20 20", &format!(".01 i 1 0 0 1 2 2 cm {content}"));
    assert_eq!(in_form, in_page);
}

#[test]
fn adr0037_a1_marks_and_compatibility_sections_keep_the_pixels() {
    let forms = |content| [form(&format!("/BBox [0 0 20 20] {NO_RESOURCES}"), content)];
    let page = "1 0 0 rg 2 2 6 6 re f /X1 Do BT ET";
    let shape = "0 0 1 rg 10 10 5 5 re f";
    let marked_page = "/P BMC 1 0 0 rg EMC /P << /MCID 0 >> BDC 2 2 6 6 re f EMC \
                       /P MP BX /X1 Do 1 /X Unknown EX BT /P BMC /P MP EMC ET";
    let marked_shape = "/Q << >> DP /P BMC 0 0 1 rg BX 1 /X Unknown EX 10 10 5 5 re f EMC";
    let expected = draw("0 0 20 20", page, &forms(shape));
    assert_eq!(
        draw("0 0 20 20", marked_page, &forms(marked_shape)),
        expected
    );
    assert_eq!(expected.pixel(4, 14), [255, 0, 0]);
    assert_eq!(expected.pixel(12, 7), [0, 0, 255]);
}

/// Builds one page with two distinct fonts and two Forms. Page /F draws
/// a square; Form-local /F can select the narrower /N font instead.
fn form_text_pdf(
    page: &str,
    page_options: &str,
    outer: (&str, &str),
    inner: (&str, &str),
    version: &[u8; 3],
) -> Vec<u8> {
    use crate::font::truetype::tests::{font, simple};

    let font_program = |width| {
        font(
            &[
                vec![],
                simple(&[&[
                    (0, 0, true),
                    (width, 0, true),
                    (width, 1000, true),
                    (0, 1000, true),
                ]]),
            ],
            false,
            1000,
        )
    };
    let stream = |dict: &str, data: &[u8]| {
        let mut stream = format!("<< {dict} /Length {} >>\nstream\n", data.len()).into_bytes();
        stream.extend(data);
        stream.extend(b"\nendstream");
        stream
    };
    let form_stream = |(dict, content): (&str, &str)| {
        let (dict, content) = form(dict, content);
        stream(&dict, &content)
    };
    let objects = [
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 60 50] {page_options} /Resources << /Font << /F 7 0 R /N 10 0 R >> /XObject << /Outer 5 0 R /Inner 6 0 R >> >> /Contents 4 0 R >>").into_bytes(),
        stream("", page.as_bytes()),
        form_stream(outer),
        form_stream(inner),
        b"<< /Type /Font /Subtype /Type0 /Encoding /Identity-H /DescendantFonts [8 0 R] >>".to_vec(),
        b"<< /Type /Font /Subtype /CIDFontType2 /FontDescriptor 9 0 R /DW 1000 >>".to_vec(),
        b"<< /Type /FontDescriptor /FontFile2 13 0 R >>".to_vec(),
        b"<< /Type /Font /Subtype /Type0 /Encoding /Identity-H /DescendantFonts [11 0 R] >>".to_vec(),
        b"<< /Type /Font /Subtype /CIDFontType2 /FontDescriptor 12 0 R /DW 500 >>".to_vec(),
        b"<< /Type /FontDescriptor /FontFile2 14 0 R >>".to_vec(),
        stream("", &font_program(1000)),
        stream("", &font_program(500)),
    ];
    let mut pdf = crate::pdf::tests::build_pdf_bytes(&objects, "");
    pdf[5..8].copy_from_slice(version);
    pdf
}

const EMPTY_TEXT_FORM: (&str, &str) = ("/BBox [0 0 60 50] /Resources << >>", "");

#[test]
fn adr0041_i1_a1_text_uses_the_form_matrix_and_bbox_on_a_rotated_page() {
    let nested = form_text_pdf(
        "/Outer Do",
        "/Rotate 90",
        (
            "/BBox [0 0 7 6] /Matrix [2 0 0 1 8 10] /Resources << /Font << /F 10 0 R >> >>",
            "BT /F 8 Tf 1 0 0 1 1 0 Tm [<0001> -125 <0001>] TJ ET",
        ),
        EMPTY_TEXT_FORM,
        b"2.0",
    );
    let flat = form_text_pdf(
        "q 2 0 0 1 8 10 cm 0 0 7 6 re W n BT /N 8 Tf 1 0 0 1 1 0 Tm [<0001> -125 <0001>] TJ ET Q",
        "/Rotate 90",
        EMPTY_TEXT_FORM,
        EMPTY_TEXT_FORM,
        b"2.0",
    );
    let canvas = render_pdf(&nested, 72).unwrap();
    assert!(canvas == render_pdf(&flat, 72).unwrap());
    assert_eq!((canvas.width, canvas.height), (50, 60));
    assert_eq!(canvas.pixel(12, 12), [0; 3]);
    assert_eq!(canvas.pixel(16, 12), [255; 3]);
    assert_eq!(canvas.pixel(12, 18), [255; 3]);
    assert_eq!(canvas.pixel(12, 21), [0; 3]);
    assert_eq!(canvas.pixel(12, 22), [255; 3]);
}

#[test]
fn adr0041_i2_nested_forms_scope_their_font_names_by_version() {
    let outer = (
        "/BBox [0 0 60 50] /Resources << /Font << /F 10 0 R >> /XObject << /Inner 6 0 R >> >>",
        "BT /F 8 Tf 1 0 0 1 4 4 Tm <0001> Tj ET /Inner Do BT /F 8 Tf 1 0 0 1 36 4 Tm <0001> Tj ET",
    );
    let inner = "BT /F 8 Tf 1 0 0 1 20 4 Tm <0001> Tj ET";
    let page = "BT /F 8 Tf 1 0 0 1 4 20 Tm <0001> Tj ET /Outer Do BT /F 8 Tf 1 0 0 1 36 20 Tm <0001> Tj ET";
    for (version, resources, expected_font) in [
        (b"1.7", "/BBox [0 0 60 50]", "F"),
        (
            b"2.0",
            "/BBox [0 0 60 50] /Resources << /Font << /F 10 0 R >> >>",
            "N",
        ),
    ] {
        let data = form_text_pdf(page, "", outer, (resources, inner), version);
        let expected = form_text_pdf(
            &format!(
                "BT /F 8 Tf 1 0 0 1 4 20 Tm <0001> Tj 1 0 0 1 36 20 Tm <0001> Tj /N 8 Tf 1 0 0 1 4 4 Tm <0001> Tj /{expected_font} 8 Tf 1 0 0 1 20 4 Tm <0001> Tj /N 8 Tf 1 0 0 1 36 4 Tm <0001> Tj ET"
            ),
            "",
            EMPTY_TEXT_FORM,
            EMPTY_TEXT_FORM,
            version,
        );
        let actual = render_pdf(&data, 72).unwrap();
        assert!(actual == render_pdf(&expected, 72).unwrap());
        assert_eq!(
            actual.pixel(26, 41),
            if expected_font == "F" {
                [0; 3]
            } else {
                [255; 3]
            }
        );
    }
    for (version, dict) in [
        (b"1.7", "/BBox [0 0 60 50] /Resources << >>"),
        (b"2.0", "/BBox [0 0 60 50]"),
    ] {
        let data = form_text_pdf(page, "", outer, (dict, inner), version);
        let error = render_pdf(&data, 72).unwrap_err();
        assert_eq!(error.object(), Some(6));
        assert_eq!(error.offset(), Some(8));
        assert_eq!(error.message(), "no font F in the resources");
    }
}

#[test]
fn adr0041_i3_inherited_font_and_local_text_clip_preserve_caller_state() {
    let outer_content = "BT 1 0 0 1 2 4 Tm <0001> Tj ET /F 6 Tf 3 Tc 7 Tr BT 1 0 0 1 20 4 Tm <0001> Tj ET 0 1 0 rg 0 0 50 30 re f";
    let prefix = "/F 8 Tf 2 Tc";
    let suffix = "BT 1 0 0 1 2 18 Tm <00010001> Tj ET 1 0 0 rg 35 16 4 4 re f";
    let data = form_text_pdf(
        &format!("{prefix} /Outer Do {suffix}"),
        "",
        (
            "/BBox [0 0 60 50] /Resources << /Font << /F 10 0 R >> >>",
            outer_content,
        ),
        EMPTY_TEXT_FORM,
        b"1.7",
    );
    let flat = form_text_pdf(
        &format!(
            "{prefix} q 0 0 60 50 re W n {} Q {suffix}",
            outer_content.replace("/F 6 Tf", "/N 6 Tf")
        ),
        "",
        EMPTY_TEXT_FORM,
        EMPTY_TEXT_FORM,
        b"1.7",
    );
    let actual = render_pdf(&data, 72).unwrap();
    assert!(actual == render_pdf(&flat, 72).unwrap());
    assert_eq!(actual.pixel(8, 42), [0; 3]);
    assert_eq!(actual.pixel(21, 42), [0, 255, 0]);
    assert_eq!(actual.pixel(18, 29), [0; 3]);
    assert_eq!(actual.pixel(36, 32), [255, 0, 0]);
}

#[test]
fn adr0041_i4_preflight_reports_malformed_text_in_the_inner_form() {
    let data = form_text_pdf(
        "/F 8 Tf /Outer Do",
        "",
        (
            "/BBox [0 0 60 50] /Resources << /XObject << /Inner 6 0 R >> >>",
            "/Inner Do",
        ),
        ("/BBox [0 0 60 50]", "BT <01> Tj ET"),
        b"1.7",
    );
    let doc = crate::pdf::Document::parse(&data).unwrap();
    let page = doc.pages().unwrap().remove(0);
    let error = super::check_page(&doc, &page, 72).unwrap_err();
    assert_eq!(error.page(), Some(1));
    assert_eq!(error.object(), Some(6));
    assert_eq!(error.offset(), Some(8));
    assert_eq!(
        error.message(),
        "a string of odd length for a two-byte encoding"
    );
}

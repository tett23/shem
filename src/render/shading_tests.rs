use super::tests::{page_pdf, render_pdf};
use super::*;

#[test]
fn adr0053_i4_mesh_fallback_checks_required_fields_function_and_stream_filters() {
    use super::shading::mesh_fallback;
    use crate::error::UnsupportedFeature;
    let fields = "/ColorSpace /DeviceRGB /BitsPerCoordinate 8 /BitsPerComponent 8";
    let check = |metadata: &str, bytes: &str, extras: &[&str]| {
        let mesh = format!(
            "<< {fields} {metadata} /Length {} >>\nstream\n{bytes}\nendstream",
            bytes.len()
        );
        let objects = [&[mesh.as_str()][..], extras].concat();
        let data = page_pdf(
            "0 0 10 10",
            "/Shading << /Mesh 5 0 R >>",
            "/Mesh sh",
            &objects,
        );
        let doc = Document::parse(&data).unwrap();
        let resources = doc.pages().unwrap().remove(0).resources;
        mesh_fallback(&doc, &resources, b"Mesh")
    };
    let triangle = "/Decode [0 10 0 10 0 1 0 1 0 1]";
    for (kind, setup) in [
        (4, "/BitsPerFlag 2"),
        (5, "/VerticesPerRow 2"),
        (6, "/BitsPerFlag 4"),
        (7, "/BitsPerFlag 8"),
    ] {
        let metadata = format!("/ShadingType {kind} {setup} {triangle} /BBox [1 2 3 4]");
        let fallback = check(&metadata, "x", &[]).unwrap().unwrap();
        assert_eq!(fallback.feature, UnsupportedFeature::Mesh(kind));
        assert_eq!(fallback.object, Some(5));
        assert_eq!(
            fallback.bounds,
            Some([1, 2, 3, 4].map(|i| Fixed::from_int(i).unwrap()))
        );
    }
    let empty = check(
        &format!("/ShadingType 4 /BitsPerFlag 2 {triangle}"),
        "",
        &[],
    )
    .unwrap()
    .unwrap();
    assert_eq!(empty.bounds, Some([Fixed::ZERO; 4]));
    let huge = check(
        &format!("/ShadingType 5 /VerticesPerRow 999999999 {triangle}"),
        "x",
        &[],
    )
    .unwrap_err();
    assert!(huge.message().contains("decoded data larger than"));
    for (extra, body) in [
        ("/BitsPerFlag 2", "x"),
        ("/BitsPerFlag 3 /Decode [0 10 0 10 0 1 0 1 0 1]", "x"),
        (
            "/BitsPerFlag 2 /Decode [0 10 0 10 0 1] /Function 99 0 R",
            "x",
        ),
        (
            "/BitsPerFlag 2 /Decode [0 10 0 10 0 1 0 1 0 1] /BBox 99 0 R",
            "x",
        ),
        (
            "/BitsPerFlag 2 /Decode [0 10 0 10 0 1 0 1 0 1] /Filter /ASCIIHexDecode",
            "g>",
        ),
    ] {
        assert!(
            check(&format!("/ShadingType 4 {extra}"), body, &[]).is_err(),
            "{extra}"
        );
    }
}

const CMYK_RAMP: &str = "<< /FunctionType 2 /Domain [0 1] /C0 [0 0 0 1] /C1 [0 0 0 0] /N 1 >>";

fn axial(function: &str) -> String {
    format!(
        "<< /ShadingType 2 /ColorSpace /DeviceCMYK /Coords [1.5 0 5.5 0] \
         /Extend [true true] /Function {function} >>"
    )
}

fn page(shading: &str, content: &str) -> Vec<u8> {
    page_pdf(
        "0 0 10 10",
        "/Shading << /Ramp 5 0 R >>",
        content,
        &[shading],
    )
}

#[test]
fn adr0033_i1_axial_gradient_extends_its_end_colors() {
    let canvas = render_pdf(&page(&axial(CMYK_RAMP), "/Ramp sh"), 72).unwrap();
    for (x, expected) in [(0, 0), (1, 0), (3, 127), (5, 255), (9, 255)] {
        assert_eq!(canvas.pixel(x, 5), [expected; 3], "pixel {x}");
    }
}

#[test]
fn adr0033_i1_axial_projection_can_exceed_the_width_of_a_scaled_numerator() {
    let shading = axial(CMYK_RAMP).replace("[1.5 0 5.5 0]", "[8388608 0 142606336 0]");
    let canvas = render_pdf(
        &page(&shading, ".000000059604644775390625 0 0 1 0 0 cm /Ramp sh"),
        72,
    )
    .unwrap();
    // The axis is 2^27 user units long. After scaling it spans eight pixels.
    assert_eq!(canvas.pixel(0, 5), [0; 3]);
    assert_eq!(canvas.pixel(4, 5), [127; 3]);
    assert_eq!(canvas.pixel(8, 5), [255; 3]);
}

#[test]
fn adr0033_i1_radial_rgb_gradient_uses_the_form_matrix_and_content_cm() {
    let segment =
        |from, to| format!("<< /FunctionType 2 /Domain [0 1] /N 1 /C0 {from} /C1 {to} >>");
    let black_red = segment("[0 0 0]", "[1 0 0]");
    let blue_white = segment("[0 0 1]", "[1 1 1]");
    let body = "1 0 0 1 .5 .5 cm /Ramp sh";
    let form = format!(
        "<< /Type /XObject /Subtype /Form /BBox [0 0 4 4] /Matrix [2 0 0 1 0 0] \
         /Resources << /Shading << /Ramp << /ShadingType 3 /ColorSpace [/ICCBased 6 0 R] \
         /Coords [0 0 0 0 0 2] /Extend [true true] \
         /Function << /FunctionType 3 /Domain [0 1] /Bounds [.5] /Encode [0 1 0 1] \
         /Functions [{black_red} {blue_white}] >> >> >> >> /Length {} >>\nstream\n{body}\nendstream",
        body.len()
    );
    let icc = "<< /N 3 /Length 0 >>\nstream\n\nendstream";
    let pdf = page_pdf(
        "0 0 10 10",
        "/XObject << /Form 5 0 R >>",
        "1 0 0 1 .5 0 cm /Form Do",
        &[&form, icc],
    );
    let canvas = render_pdf(&pdf, 72).unwrap();
    for (x, expected) in [
        (1, [0, 0, 0]),
        (2, [128, 0, 0]),
        (3, [0, 0, 255]),
        (4, [128, 128, 255]),
        (5, [255, 255, 255]),
    ] {
        assert_eq!(canvas.pixel(x, 9), expected, "pixel {x}");
    }
}

#[test]
fn adr0033_i2_shading_respects_partial_even_odd_and_restored_clips() {
    let black = CMYK_RAMP.replace("/C1 [0 0 0 0]", "/C1 [0 0 0 1]");
    let clip = "0 .5 5 4 re 2 1 1 2 re";
    let clipped = render_pdf(&page(&axial(&black), &format!("{clip} W* n /Ramp sh")), 72).unwrap();
    let solid = render_pdf(&page_pdf("0 0 10 10", "", &format!("{clip} f*"), &[]), 72).unwrap();
    assert_eq!(clipped, solid);
    assert_eq!(clipped.pixel(0, 9), [127; 3]);
    assert_eq!(clipped.pixel(2, 8), [255; 3]);
    let restored = render_pdf(
        &page(&axial(&black), "q 0 0 0 0 re W n /Ramp sh Q /Ramp sh"),
        72,
    )
    .unwrap();
    assert_eq!(restored.pixel(9, 9), [0; 3]);
    assert_eq!(restored.pixel(0, 0), [0; 3]);
}

#[test]
fn adr0033_i2_the_form_bbox_limits_shading_and_a_singular_transform_paints_nothing() {
    let form_body = "/Ramp sh";
    let shading = axial(&CMYK_RAMP.replace("/C1 [0 0 0 0]", "/C1 [0 0 0 1]"));
    let form = format!(
        "<< /Type /XObject /Subtype /Form /BBox [0 0 2 2] \
         /Resources << /Shading << /Ramp {shading} >> >> /Length {} >>\nstream\n{form_body}\nendstream",
        form_body.len()
    );
    let pdf = page_pdf(
        "0 0 10 10",
        "/XObject << /Form 5 0 R >> /Shading << /Ramp 6 0 R >>",
        "/Form Do 0 0 0 1 0 0 cm /Ramp sh",
        &[&form, &shading],
    );
    let canvas = render_pdf(&pdf, 72).unwrap();
    assert_eq!(canvas.pixel(1, 8), [0; 3]);
    assert_eq!(canvas.pixel(2, 8), [255; 3]);
    assert_eq!(canvas.pixel(1, 7), [255; 3]);
}

#[test]
fn adr0033_i3_rejects_bad_shadings_in_the_preflight() {
    let valid = axial(CMYK_RAMP);
    for (content, shading, error) in [
        ("/Missing sh", valid.clone(), "no shading Missing"),
        ("sh", valid.clone(), "wrong operands of sh"),
        ("1 sh", valid.clone(), "wrong operands of sh"),
        ("/Ramp /Ramp sh", valid.clone(), "wrong operands of sh"),
        ("BT /Ramp sh ET", valid.clone(), "sh inside a text object"),
        ("0 0 m /Ramp sh n", valid.clone(), "sh inside a path"),
        ("/Ramp sh", valid.replace("ShadingType 2", "ShadingType 4"), "unsupported ShadingType 4"),
        ("/Ramp sh", valid.replace("5.5", "1.5"), "degenerate axial shading"),
        ("/Ramp sh", valid.replace("/N 1", "/N 2"), "unsupported N 2"),
        ("/Ramp sh", valid.replace("/N 1", "/N 1 /Range [0 1]"), "unsupported shading key Range"),
        ("/Ramp sh", valid.replace(CMYK_RAMP, "<< /FunctionType 3 /Domain [0 1] /Bounds [0] /Encode [0 1 0 1] /Functions [5 0 R 5 0 R] >>"), "invalid shading Bounds"),
    ] {
        let pdf = page(&shading, content);
        let doc = Document::parse(&pdf).unwrap();
        let error_found = check_page(&doc, &doc.pages().unwrap()[0], 72)
            .unwrap_err()
            .to_string();
        assert!(error_found.contains("offset"), "{error_found}");
        assert!(error_found.contains(error), "{error_found}");
    }
}

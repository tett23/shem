use super::*;
use crate::pdf::tests::build_pdf;

fn stream(dict: &str, data: &str) -> String {
    format!(
        "<< /Length {} {dict} >>\nstream\n{data}\nendstream",
        data.len()
    )
}

fn fixture(content: &str, image: &str, shading: &str, form: &str) -> Vec<u8> {
    build_pdf(
        &[
            "<< /Type /Catalog /Pages 2 0 R >>",
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 20 20] /Contents 4 0 R /Resources << /XObject << /Im 5 0 R /Fm 7 0 R >> /Shading << /Mesh 6 0 R >> >> >>",
            &stream("", content),
            &stream(image, "test"),
            &stream(shading, "data"),
            &stream(
                "/Type /XObject /Subtype /Form /BBox [0 0 8 8] /Matrix [1 0 0 1 4 4] /Resources << /Shading << /Mesh 6 0 R >> >>",
                form,
            ),
        ],
        "",
    )
}

const IMAGE: &str =
    "/Type /XObject /Subtype /Image /Width 1 /Height 1 /ColorSpace /DeviceGray /BitsPerComponent 1";
const MESH: &str = "/ShadingType 4 /ColorSpace /DeviceRGB /BitsPerCoordinate 8 /BitsPerComponent 8 /BitsPerFlag 2 /Decode [0 20 0 20 0 1 0 1 0 1]";

/// Marks the meshes of a PDF, which stand for content without a drawing
/// (docs/adr/0072), and draws the page.
fn mark(pdf: &[u8]) -> Result<(Canvas, Vec<String>)> {
    super::shading::MARK_MESHES.with(|m| m.set(true));
    let doc = Document::parse(pdf)?;
    let pages = doc.pages()?;
    let session = Session::from_pages(&doc, &pages, 72);
    let notices = session.check_pages_mark(&[0], NonZeroUsize::MIN)?;
    let mut ws = Workspace::default();
    let canvas = session.render_with(&mut ws, 0)?.clone();
    Ok((canvas, notices.iter().map(ToString::to_string).collect()))
}

#[test]
fn adr0053_i2_a1_box_mark_uses_transformed_corners_and_the_current_clip() {
    // JBIG2Decode is decoded (docs/adr/0070); a mesh box under the same
    // transformation stands for the marked area.
    let pdf = fixture(
        "1 0 0 rg 0 0 20 20 re f q 4 4 6 12 re W n 0 8 -10 0 14 6 cm /Mesh sh Q 0 0 1 rg 0 0 2 2 re f",
        IMAGE,
        &format!("{MESH} /BBox [0 0 1 1]"),
        "",
    );
    let (canvas, notices) = mark(&pdf).unwrap();
    assert_eq!(notices.len(), 1);
    assert_eq!(canvas.pixel(5, 10), [224; 3]);
    assert!(canvas.pixel(9, 9)[0] < 224);
    for y in 0..20 {
        for x in 0..20 {
            if x < 2 && y >= 18 {
                assert_eq!(canvas.pixel(x, y), [0, 0, 255]);
            } else if !(4..10).contains(&x) || !(6..14).contains(&y) {
                assert_eq!(canvas.pixel(x, y), [255, 0, 0]);
            }
        }
    }
}

#[test]
fn adr0053_i2_uses_form_bounds_and_skips_empty_meshes() {
    let pdf = fixture(
        "1 0 0 rg 0 0 20 20 re f q 0 0 0 0 re W n /Mesh sh Q /Fm Do",
        IMAGE,
        MESH,
        "1 0 0 1 2 2 cm /Mesh sh",
    );
    let (canvas, notices) = mark(&pdf).unwrap();
    assert_eq!(notices.len(), 1);
    assert!(notices[0].contains("region substituted"));
    assert_eq!(canvas.pixel(5, 12), [224; 3]);
    assert_eq!(canvas.pixel(3, 10), [255, 0, 0]);
    assert_eq!(canvas.pixel(12, 10), [255, 0, 0]);

    let mesh = format!("{MESH} /BBox [4 4 4 12]");
    let (_, notices) = mark(&fixture("/Mesh sh", IMAGE, &mesh, "")).unwrap();
    assert!(notices.is_empty());
}

#[test]
fn adr0053_i3_i4_a1_full_page_mark_does_not_hide_later_errors() {
    let (canvas, notices) = mark(&fixture(
        "1 0 0 rg 0 0 20 20 re f /Mesh sh",
        IMAGE,
        MESH,
        "",
    ))
    .unwrap();
    assert_eq!(canvas.pixel(0, 10), [224; 3]);
    assert!(canvas.pixel(10, 10)[0] < 224);
    assert!(notices[0].contains("page substituted"));
    let err = mark(&fixture("/Mesh sh /Missing Do", IMAGE, MESH, "")).unwrap_err();
    assert!(err.message().contains("resource"), "{err}");
}

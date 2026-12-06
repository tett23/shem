use super::tests::render_pdf;
use super::*;
use crate::pdf::PageBox;

fn annotated_pdf(media: &str, page: &str, contents: &str, annots: &str) -> Vec<u8> {
    crate::pdf::tests::build_pdf(
        &[
            "<< /Type /Catalog /Pages 2 0 R >>",
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
            &format!(
                "<< /Type /Page /Parent 2 0 R /MediaBox [{media}] /Contents 4 0 R /Annots 5 0 R {page} >>"
            ),
            &format!(
                "<< /Length {} >>\nstream\n{contents}\nendstream",
                contents.len()
            ),
            annots,
        ],
        "",
    )
}

#[test]
fn adr0042_a1_gray_box_and_thin_cross_cover_only_the_annotation() {
    let pdf = annotated_pdf(
        "0 0 20 20",
        "",
        "1 0 0 rg 0 0 20 20 re f",
        "[<< /Subtype /RichMedia /Rect [4 4 16 16] /AP 503 0 R /RichMediaContent 504 0 R >>]",
    );
    let canvas = render_pdf(&pdf, 72).unwrap();
    assert_eq!(canvas.pixel(7, 10), [224; 3]);
    assert_eq!(canvas.pixel(10, 10), [96; 3]);
    assert!(canvas.pixel(7, 7)[0] < 224);
    assert!(canvas.pixel(7, 12)[0] < 224);
    assert_eq!(canvas.pixel(7, 9), [224; 3]);
    for y in 0..20 {
        for x in 0..20 {
            if !(4..16).contains(&x) || !(4..16).contains(&y) {
                assert_eq!(canvas.pixel(x, y), [255, 0, 0]);
            }
        }
    }
}

#[test]
fn adr0042_i2_i3_initial_page_geometry_also_places_the_annotation() {
    let draw = |suffix| {
        let pdf = annotated_pdf(
            "-4 -4 12 12",
            "/CropBox [0 0 8 8.25] /Rotate 90 /UserUnit 2",
            suffix,
            "[<< /Subtype /3D /Rect [-2 2 6 10] >>]",
        );
        let doc = Document::parse(&pdf).unwrap();
        let pages = doc
            .pages_with_box(NonZeroUsize::MIN, PageBox::Crop)
            .unwrap();
        render_page(&doc, &pages[0], 72).unwrap()
    };
    let canvas = draw("");
    assert_eq!(canvas, draw("0 0 1 1 re W n 3 0 0 4 100 200 cm"));
    assert_eq!((canvas.width, canvas.height), (17, 16));
    // The original diagonals are y = x - 8 and y = 16 - x after rotation
    // and scaling. Clipping the rectangle before tracing would move them.
    assert!(canvas.pixel(7, 8)[0] < 224);
    assert_eq!(canvas.pixel(7, 6), [224; 3]);
    assert_eq!(canvas.pixel(3, 7), [255; 3]);
    assert_eq!(canvas.pixel(7, 12), [255; 3]);
    assert_eq!(canvas.pixel(16, 4), [239; 3]);
}

#[test]
fn adr0042_i1_overlapping_annotations_paint_in_array_order() {
    let pdf = annotated_pdf(
        "0 0 32 32",
        "",
        "",
        "[<< /Subtype /Movie /Rect [4 4 24 24] >> << /Subtype /Screen /Rect [7 7 25 17] >>]",
    );
    let canvas = render_pdf(&pdf, 72).unwrap();
    assert_eq!(canvas.pixel(15, 16), [224; 3]);
    assert!(canvas.pixel(8, 12)[0] < 224);
}

#[test]
fn adr0042_i4_pages_without_target_annotations_have_the_same_pixels() {
    let make = |annots| annotated_pdf("0 0 20 20", "", "1 0 0 rg 0 0 20 20 re f", annots);
    let without = render_pdf(&make("[]"), 72).unwrap();
    let with = render_pdf(
        &make(
            "[<< /Subtype /Text /Rect [0 0 20 20] >> << /Subtype /Sound /F 2 /Rect [0 0 20 20] >>]",
        ),
        72,
    )
    .unwrap();
    assert_eq!(without, with);
}

#[test]
fn adr0042_i2_preflight_checks_the_range_of_annotation_coordinates() {
    let pdf = annotated_pdf(
        "0 0 20 20",
        "",
        "",
        "[<< /Subtype /Sound /Rect [10 10 9000000 15] >>]",
    );
    let doc = Document::parse(&pdf).unwrap();
    let pages = doc.pages().unwrap();
    assert!(check_page(&doc, &pages[0], 72).is_err());
    assert!(render_page(&doc, &pages[0], 72).is_err());
}

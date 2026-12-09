//! The stored appearances of annotations (docs/adr/0076).
//!
//! An annotation's appearance is compared with the same content drawn at
//! the end of the page's content, under the matrix that places it and the
//! clip of its `BBox`.

use super::tests::render_pdf;
use super::*;

/// The page's own content, painted under every annotation.
const BACKGROUND: &str = "0.9 g 0 0 32 32 re f";

/// A PDF of one 32 × 32 page: `catalog` entries in the catalog, `page`
/// entries in the page, the content, the `Annots` array as object 5 and
/// `objects` from object 6 on.
fn annotated(
    catalog: &str,
    page: &str,
    contents: &str,
    annots: &str,
    objects: &[String],
) -> Vec<u8> {
    let head = [
        format!("<< /Type /Catalog /Pages 2 0 R {catalog} >>"),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_string(),
        format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 32 32] /Contents 4 0 R /Annots 5 0 R {page} >>"
        ),
        format!(
            "<< /Length {} >>\nstream\n{contents}\nendstream",
            contents.len()
        ),
        annots.to_string(),
    ];
    let all: Vec<&str> = head
        .iter()
        .chain(objects.iter())
        .map(String::as_str)
        .collect();
    crate::pdf::tests::build_pdf(&all, "")
}

/// A form XObject with the entries `dict` and the content `content`.
fn form(dict: &str, content: &str) -> String {
    format!(
        "<< /Type /XObject /Subtype /Form {dict} /Length {} >>\nstream\n{content}\nendstream",
        content.len()
    )
}

fn draw(page: &str, contents: &str, annots: &str, objects: &[String]) -> Canvas {
    render_pdf(&annotated("", page, contents, annots, objects), 72).unwrap()
}

/// The page with no annotation drawn.
fn plain(page: &str) -> Canvas {
    draw(page, BACKGROUND, "[]", &[])
}

/// The page with `content` drawn after the background, under the matrix
/// `cm` and clipped to `bbox`.
fn expected(page: &str, cm: &str, bbox: &str, content: &str) -> Canvas {
    let contents = format!("{BACKGROUND} q {cm} cm {bbox} re W n {content} Q");
    draw(page, &contents, "[]", &[])
}

#[test]
fn adr0076_i2_appearance_of_the_size_of_its_rect_is_the_translated_content() {
    // A linear congruential generator, so that the cases are the same on
    // every run.
    let mut seed: u64 = 0x0076;
    let mut next = |bound: u64| {
        seed = seed
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        ((seed >> 33) % bound) as i64
    };
    for _ in 0..24 {
        let (w, h) = (1 + next(20), 1 + next(20));
        let (rx, ry) = (next(32 - w as u64), next(32 - h as u64));
        let (bx, by) = (next(40) - 20, next(40) - 20);
        let (r, g, b) = (next(10), next(10), next(10));
        let (cx, cy) = (bx + next(w as u64 + 4) - 2, by + next(h as u64 + 4) - 2);
        let content = format!(
            "0.{r} 0.{g} 0.{b} rg {cx} {cy} {} {} re f 0 0 1 RG 0.5 w {bx} {by} m {} {} l S",
            1 + next(12),
            1 + next(12),
            bx + w,
            by + h
        );
        let bbox = format!("{bx} {by} {w} {h}");
        let annots = format!(
            "[<< /Subtype /Stamp /Rect [{rx} {ry} {} {}] /AP << /N 6 0 R >> >>]",
            rx + w,
            ry + h
        );
        let objects = [form(
            &format!("/BBox [{bx} {by} {} {}]", bx + w, by + h),
            &content,
        )];
        // The page's content changes the graphics state, which the
        // appearance does not inherit.
        let contents = format!("{BACKGROUND} 2 w 1 0 0 RG 0 1 0 rg 3 0 0 3 0 0 cm 0 0 1 1 re W n");
        assert_eq!(
            draw("", &contents, &annots, &objects),
            expected(
                "",
                &format!("1 0 0 1 {} {}", rx - bx, ry - by),
                &bbox,
                &content
            ),
            "{annots} {content}"
        );
    }
}

#[test]
fn adr0076_i5_rect_twice_the_bbox_stretches_the_appearance() {
    let content = "0 0 1 rg 0 0 5 5 re f 1 0 0 rg 5 5 5 5 re f";
    let objects = [form("/BBox [0 0 10 10]", content)];
    let annots = "[<< /Subtype /Square /Rect [4 4 24 24] /AP << /N 6 0 R >> >>]";
    let canvas = draw("", BACKGROUND, annots, &objects);
    assert_eq!(canvas, expected("", "2 0 0 2 4 4", "0 0 10 10", content));
    assert_eq!(canvas.pixel(5, 26), [0, 0, 255]);
    assert_eq!(canvas.pixel(22, 9), [255, 0, 0]);
}

#[test]
fn adr0076_i5_rotated_matrix_fits_the_rotated_box_to_the_rect() {
    // The Matrix turns the 20 × 10 BBox a quarter turn, to the box
    // [-10 0 0 20], which a translation by (15, 5) puts on the Rect.
    let content = "0 0 1 rg 0 0 10 10 re f";
    let objects = [form("/BBox [0 0 20 10] /Matrix [0 1 -1 0 0 0]", content)];
    let annots = "[<< /Subtype /Stamp /Rect [5 5 15 25] /AP << /N 6 0 R >> >>]";
    let canvas = draw("", BACKGROUND, annots, &objects);
    assert_eq!(canvas, expected("", "0 1 -1 0 15 5", "0 0 20 10", content));
    // The blue half is the lower half of the Rect.
    assert_eq!(canvas.pixel(10, 20), [0, 0, 255]);
    assert_ne!(canvas.pixel(10, 10), [0, 0, 255]);
}

#[test]
fn adr0076_i6_state_dictionary_draws_the_appearance_that_as_names() {
    let on = "0 0 1 rg 0 0 10 10 re f";
    let objects = [
        form("/BBox [0 0 10 10]", on),
        form("/BBox [0 0 10 10]", "1 0 0 rg 0 0 10 10 re f"),
    ];
    let annots = "[<< /Subtype /Widget /FT /Btn /Rect [4 4 14 14] /AS /On \
                  /AP << /N << /On 6 0 R /Off 7 0 R >> >> >>]";
    assert_eq!(
        draw("", BACKGROUND, annots, &objects),
        expected("", "1 0 0 1 4 4", "0 0 10 10", on)
    );
}

/// Each annotation of `annots` leaves the page as it is without it.
fn assert_not_drawn(catalog: &str, annots: &[&str]) {
    let objects = [
        form("/BBox [0 0 10 10]", "0 0 1 rg 0 0 10 10 re f"),
        form("/BBox [0 0 10 10]", "1 0 0 rg 0 0 10 10 re f"),
        "<< /Type /OCG /Name (Off) >>".to_string(),
    ];
    let without = render_pdf(&annotated(catalog, "", BACKGROUND, "[]", &objects), 72).unwrap();
    for annot in annots {
        let with = render_pdf(
            &annotated(catalog, "", BACKGROUND, &format!("[{annot}]"), &objects),
            72,
        )
        .unwrap();
        assert_eq!(with, without, "{annot}");
    }
}

#[test]
fn adr0076_i3_hidden_popup_and_annotations_without_appearances_draw_nothing() {
    assert_not_drawn(
        "/OCProperties << /OCGs [8 0 R] /D << /OFF [8 0 R] >> >>",
        &[
            // F 2 (Hidden) and F 32 (NoView).
            "<< /Subtype /Stamp /F 2 /Rect [4 4 14 14] /AP << /N 6 0 R >> >>",
            "<< /Subtype /Stamp /F 34 /Rect [4 4 14 14] /AP << /N 6 0 R >> >>",
            "<< /Subtype /Square /F 32 /Rect [4 4 14 14] /AP << /N 6 0 R >> >>",
            "<< /Subtype /Popup /Rect [4 4 14 14] /AP << /N 6 0 R >> >>",
            "<< /Subtype /Link /Rect [4 4 14 14] /Border [0 0 1] >>",
            "<< /Subtype /Highlight /Rect [4 4 14 14] /C [1 1 0] >>",
            // A state dictionary without AS, or with an AS that it lacks.
            "<< /Subtype /Widget /Rect [4 4 14 14] /AP << /N << /On 6 0 R /Off 7 0 R >> >> >>",
            "<< /Subtype /Widget /Rect [4 4 14 14] /AS /Yes /AP << /N << /On 6 0 R >> >> >>",
            // An AP without N.
            "<< /Subtype /Widget /Rect [4 4 14 14] /AP << /D 6 0 R /R 6 0 R >> >>",
            // An unknown subtype with the Invisible flag.
            "<< /Subtype /Unknown /F 1 /Rect [4 4 14 14] /AP << /N 6 0 R >> >>",
            // An OC that is not visible.
            "<< /Subtype /Stamp /OC 8 0 R /Rect [4 4 14 14] /AP << /N 6 0 R >> >>",
        ],
    );
}

#[test]
fn adr0076_i3_known_subtype_with_invisible_flag_and_unknown_subtype_are_drawn() {
    let content = "0 0 1 rg 0 0 10 10 re f";
    let objects = [form("/BBox [0 0 10 10]", content)];
    for annot in [
        "<< /Subtype /Stamp /F 1 /Rect [4 4 14 14] /AP << /N 6 0 R >> >>",
        "<< /Subtype /Unknown /Rect [4 4 14 14] /AP << /N 6 0 R >> >>",
    ] {
        assert_eq!(
            draw("", BACKGROUND, &format!("[{annot}]"), &objects),
            expected("", "1 0 0 1 4 4", "0 0 10 10", content),
            "{annot}"
        );
    }
}

#[test]
fn adr0076_i4_appearances_and_dynamic_placeholders_overlap_in_array_order() {
    let objects = [
        form("/BBox [0 0 12 12]", "0 0 1 rg 0 0 12 12 re f"),
        form("/BBox [0 0 12 12]", "0 1 0 rg 0 0 12 12 re f"),
    ];
    let annots = "[<< /Subtype /Stamp /Rect [4 4 16 16] /AP << /N 6 0 R >> >> \
                  << /Subtype /RichMedia /Rect [8 8 20 20] >> \
                  << /Subtype /Stamp /Rect [12 12 24 24] /AP << /N 7 0 R >> >>]";
    let canvas = draw("", BACKGROUND, annots, &objects);
    // Only the first appearance covers (5.5, 5.5).
    assert_eq!(canvas.pixel(5, 26), [0, 0, 255]);
    // The placeholder covers the first appearance at (9.5, 12.5).
    assert_eq!(canvas.pixel(9, 19), [224; 3]);
    // The second appearance covers both at (14.5, 14.5).
    assert_eq!(canvas.pixel(14, 17), [0, 255, 0]);
    // The placeholder alone, away from its cross, at (8.5, 17.5).
    assert_eq!(canvas.pixel(8, 14), [224; 3]);
}

#[test]
fn adr0076_i5_rect_without_width_draws_nothing() {
    let objects = [form("/BBox [0 0 10 10]", "0 0 1 rg 0 0 10 10 re f")];
    let annots = "[<< /Subtype /Stamp /Rect [4 4 4 14] /AP << /N 6 0 R >> >>]";
    assert_eq!(draw("", BACKGROUND, annots, &objects), plain(""));
}

#[test]
fn adr0076_i7_appearance_whose_box_has_no_width_draws_nothing() {
    let objects = [
        form("/BBox [3 0 3 10]", "0 0 1 rg 0 0 10 10 re f"),
        form(
            "/BBox [0 0 10 10] /Matrix [1 0 0 0 0 0]",
            "0 0 1 rg 0 0 10 10 re f",
        ),
    ];
    let without = plain("");
    for annot in [
        "<< /Subtype /Stamp /Rect [4 4 14 14] /AP << /N 6 0 R >> >>",
        "<< /Subtype /Stamp /Rect [4 4 14 14] /AP << /N 7 0 R >> >>",
    ] {
        assert_eq!(
            draw("", BACKGROUND, &format!("[{annot}]"), &objects),
            without,
            "{annot}"
        );
    }
}

#[test]
fn adr0076_i5_no_rotate_annotation_turns_with_the_page() {
    let content = "0 0 1 rg 0 0 5 10 re f";
    let objects = [form("/BBox [0 0 10 10]", content)];
    let annots = "[<< /Subtype /Text /F 24 /Rect [4 6 14 16] /AP << /N 6 0 R >> >>]";
    assert_eq!(
        draw("/Rotate 90", BACKGROUND, annots, &objects),
        expected("/Rotate 90", "1 0 0 1 4 6", "0 0 10 10", content)
    );
}

#[test]
fn adr0076_a1_errors_of_an_appearance_are_errors_of_the_page() {
    let objects = [form("/BBox [0 0 10 10]", "/Missing Do")];
    let annots = "[<< /Subtype /Stamp /Rect [4 4 14 14] /AP << /N 6 0 R >> >>]";
    let pdf = annotated("", "", BACKGROUND, annots, &objects);
    let doc = Document::parse(&pdf).unwrap();
    let pages = doc.pages().unwrap();
    assert!(check_page(&doc, &pages[0], 72).is_err());
    assert!(render_page(&doc, &pages[0], 72).is_err());
}

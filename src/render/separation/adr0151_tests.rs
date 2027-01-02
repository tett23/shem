//! The edges of what the plates of a RIP job paint, beside those of the
//! page separations (docs/adr/0151).

use super::{Planar, alpha};
use crate::color::fixture_proof_profile;
use crate::fixed::div_round;
use crate::pdf::Document;
use crate::render::{Session, tests::page_pdf};
use std::collections::BTreeSet;

pub(super) const FULL: u16 = u16::MAX;

/// A page of 20 × 20 pixels on the plates of a RIP job.
pub(super) fn plates(resources: &str, content: &str, extra: &[&str]) -> Planar {
    pages(resources, content, extra).0
}

/// The page on the plates of a RIP job, and on the page separations.
fn pages(resources: &str, content: &str, extra: &[&str]) -> (Planar, Planar) {
    let data = page_pdf("0 0 20 20", resources, content, extra);
    let doc = Document::parse(&data).unwrap();
    let session = Session::new(&doc, 72).unwrap();
    let profile = fixture_proof_profile();
    let none = BTreeSet::new();
    let (plates, _, _) = session
        .render_rip_page(0, Some(&profile), &Default::default(), false, &none)
        .unwrap();
    let (separations, _) = session.render_separations(0, Some(&profile)).unwrap();
    (plates, separations)
}

/// The pixels of a plane that are not blank, as (row, column), with the
/// rows counted from the top; their values are all `value`.
pub(super) fn painted(page: &Planar, plane: usize, value: u16) -> BTreeSet<(usize, usize)> {
    page.planes[plane]
        .samples
        .iter()
        .enumerate()
        .filter(|&(_, &sample)| sample > 0)
        .map(|(i, &sample)| {
            assert_eq!(sample, value, "at {i}");
            (i / page.width, i % page.width)
        })
        .collect()
}

pub(super) fn block(
    rows: std::ops::Range<usize>,
    columns: std::ops::Range<usize>,
) -> BTreeSet<(usize, usize)> {
    rows.flat_map(|y| columns.clone().map(move |x| (y, x)))
        .collect()
}

pub(super) fn stream(entries: &str, data: &str) -> String {
    format!(
        "<< {entries} /Length {} >>\nstream\n{data}\nendstream",
        data.len()
    )
}

#[test]
fn adr0151_i1_a_fill_within_a_clip_of_no_area() {
    for (clip, expected) in [
        ("5.25 3 0 6 re", block(11..17, 5..6)),
        ("3 5.25 6 0 re", block(14..15, 3..9)),
        ("5.25 5.25 0 0 re", block(14..15, 5..6)),
        ("5.25 3 m 5.25 9 l", block(11..17, 5..6)),
        ("5.25 5.25 m h", block(14..15, 5..6)),
        ("5.25 5.25 m", block(0..0, 0..0)),
    ] {
        let page = plates("", &format!("{clip} W n 0 0 0 1 k 0 0 20 20 re f"), &[]);
        assert_eq!(painted(&page, 3, FULL), expected, "{clip}");
    }
}

#[test]
fn adr0151_i1_a_form_with_a_box_of_no_width() {
    let form = stream(
        "/Type /XObject /Subtype /Form /BBox [5.25 3 5.25 9]",
        "0 0 0 1 k 0 0 20 20 re f",
    );
    let page = plates("/XObject << /F 5 0 R >>", "/F Do", &[&form]);
    assert_eq!(painted(&page, 3, FULL), block(11..17, 5..6));
}

#[test]
fn adr0151_i1_strokes_of_every_width() {
    // Under a CTM that keeps angles, and one that does not, whose scale
    // across the line is 3.
    let even = |width| ("", width, "3.3 2 m 3.3 17 l");
    let uneven = |width| ("3 0 0 1 0 0 cm", width, "1.1 2 m 1.1 17 l");
    for ((ctm, width, line), count) in [
        (even("0"), 1),
        (even(".001"), 1),
        (even(".05"), 1),
        (even(".33"), 1),
        (even("1"), 1),
        (even("2"), 2),
        (uneven("0"), 1),
        (uneven(".001"), 1),
        (uneven(".11"), 1),
        (uneven(".3333"), 1),
        (uneven(".6667"), 2),
    ] {
        let page = plates("", &format!("{ctm} 0 0 0 1 K {width} w {line} S"), &[]);
        let pixels = painted(&page, 3, FULL);
        for row in 0..20 {
            let columns = pixels.iter().filter(|p| p.0 == row).count();
            let expected = if (3..18).contains(&row) { count } else { 0 };
            assert_eq!(columns, expected, "{ctm} {width}: {row}");
        }
    }
}

#[test]
fn adr0151_i1_a_narrow_image_and_stencil() {
    const IMAGE: &str = "/Type /XObject /Subtype /Image /Width 1 /Height 1";
    let image = stream(
        &format!("{IMAGE} /BitsPerComponent 8 /ColorSpace /DeviceCMYK /Filter /ASCIIHexDecode"),
        "000000FF>",
    );
    let stencil = stream(
        &format!("{IMAGE} /BitsPerComponent 1 /ImageMask true /Filter /ASCIIHexDecode"),
        "00>",
    );
    for name in ["Image", "Stencil"] {
        let draw = |matrix: &str| {
            let page = plates(
                "/XObject << /Image 5 0 R /Stencil 6 0 R >>",
                &format!("0 0 0 1 k {matrix} cm /{name} Do"),
                &[&image, &stencil],
            );
            painted(&page, 3, FULL)
        };
        assert_eq!(draw(".1 0 0 10 5.7 4"), block(6..16, 5..6), "{name}");
        assert_eq!(draw("10 0 0 .1 4 5.7"), block(14..15, 4..14), "{name}");
        // A wide one covers the pixels whose centers it holds.
        assert_eq!(draw("10 0 0 10 4.25 4.25"), block(6..16, 4..14), "{name}");
        // No area draws nothing, as before.
        assert_eq!(draw("0 0 0 10 5.7 4"), block(0..0, 0..0), "{name}");
    }
}

#[test]
fn adr0151_i1_a_shading_within_a_narrow_clip() {
    let resources = "/Shading << /S << /ShadingType 2 /ColorSpace /DeviceCMYK /Extend [true true] \
         /Coords [0 0 20 0] /Function << /FunctionType 2 /Domain [0 1] \
         /C0 [0 0 0 1] /C1 [0 0 0 1] /N 1 >> >> >>";
    let page = plates(resources, "5.7 4 .1 10 re W n /S sh", &[]);
    assert_eq!(painted(&page, 3, FULL), block(6..16, 5..6));
}

#[test]
fn adr0151_i5_edges_have_the_composited_ink_or_the_old() {
    let resources = "/ExtGState << /Half << /ca .5 >> >> /XObject << /G 5 0 R >>";
    // In the group, the ink is opaque, and the group is half transparent.
    let group = stream(
        "/Type /XObject /Subtype /Form /BBox [0 0 20 20] \
         /Group << /S /Transparency /CS /DeviceCMYK /I true /K false >>",
        "1 0 0 0 k 2.3 3.4 8.5 7.1 re f 12.2 1 m 19 9.7 l 13.1 17 l f",
    );
    let half = alpha::from_fixed(crate::fixed::Fixed::parse(b".5").unwrap());
    let old = alpha::from_fixed(crate::fixed::Fixed::parse(b".2").unwrap());
    let one = i128::from(FULL);
    let new = div_round(
        i128::from(half) * one + (one - i128::from(half)) * i128::from(old),
        one,
    ) as u16;
    let shapes = "1 0 0 0 k 2.3 3.4 8.5 7.1 re f 12.2 1 m 19 9.7 l 13.1 17 l f";
    for paint in [shapes, "/G Do"] {
        let content = format!(".2 0 0 0 k 0 0 20 20 re f /Half gs {paint}");
        let (plates, separations) = pages(resources, &content, &[&group]);
        let values =
            |page: &Planar| -> BTreeSet<u16> { page.planes[0].samples.iter().copied().collect() };
        assert_eq!(values(&plates), BTreeSet::from([old, new]), "{paint}");
        assert!(values(&separations).len() > 2, "{paint}");
    }
}

#[test]
fn adr0151_i6_the_page_separations_keep_the_coverage() {
    let content = "0 0 0 1 k 2.5 2 3 4 re f 10 2 .25 4 re f";
    let (plates, separations) = pages("", content, &[]);
    let row = |page: &Planar| page.planes[3].samples[15 * 20..][..12].to_vec();
    // 128/255 and 64/255 of the ink.
    let (half, quarter) = (32896, 16448);
    assert_eq!(
        row(&separations),
        [0, 0, half, FULL, FULL, half, 0, 0, 0, 0, quarter, 0]
    );
    assert_eq!(
        row(&plates),
        [0, 0, FULL, FULL, FULL, 0, 0, 0, 0, 0, FULL, 0]
    );
}

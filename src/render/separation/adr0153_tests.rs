//! The contours of no area of the glyphs on the plates of a RIP job
//! (docs/adr/0153).

use super::adr0151_tests::{FULL, block, painted, plates, stream};
use crate::font::truetype::tests::{font, simple};
use std::collections::BTreeSet;

type Contour<'a> = &'a [(i32, i32, bool)];

const BAR: Contour = &[
    (100, 0, true),
    (400, 0, true),
    (400, 700, true),
    (100, 700, true),
];
const POINT: Contour = &[(800, 850, true)];
const LINE: Contour = &[(630, 0, true), (630, 700, true)];
/// A curve whose control is on the line through its ends.
const CURVE: Contour = &[(630, 0, true), (630, 300, false), (630, 700, true)];
/// A triangle far smaller than a pixel.
const SPECK: Contour = &[(800, 850, true), (801, 850, true), (800, 851, true)];

/// The pixels of a glyph of these contours, drawn at 10 pixels to the em
/// from (2, 3) by this content.
fn draw(contours: &[Contour], before: &str, after: &str) -> BTreeSet<(usize, usize)> {
    let program = font(&[Vec::new(), simple(contours)], false, 1000);
    let hex: String = program.iter().map(|byte| format!("{byte:02X}")).collect();
    let program = stream("/Filter /ASCIIHexDecode", &format!("{hex}>"));
    let content = format!("0 0 0 1 k 0 0 0 1 K BT /F 10 Tf 2 3 Td {before} <0001> Tj ET {after}");
    let page = plates(
        "/Font << /F 5 0 R >>",
        &content,
        &[
            "<< /Type /Font /Subtype /Type0 /Encoding /Identity-H /DescendantFonts [6 0 R] >>",
            "<< /Type /Font /Subtype /CIDFontType2 /FontDescriptor 7 0 R /DW 1000 >>",
            "<< /Type /FontDescriptor /FontFile2 8 0 R >>",
            &program,
        ],
    );
    painted(&page, 3, FULL)
}

const FILL: (&str, &str) = ("0 Tr", "");
const CLIP: (&str, &str) = ("7 Tr", "0 0 20 20 re f");

#[test]
fn adr0153_i1_contours_of_no_area_are_not_filled() {
    let bar = block(10..17, 3..6);
    for (before, after) in [FILL, CLIP] {
        assert_eq!(draw(&[BAR], before, after), bar, "{before}");
        for flat in [POINT, LINE, CURVE] {
            assert_eq!(draw(&[BAR, flat], before, after), bar, "{before} {flat:?}");
            assert_eq!(draw(&[flat, BAR], before, after), bar, "{before} {flat:?}");
            assert_eq!(draw(&[flat], before, after), block(0..0, 0..0), "{flat:?}");
        }
    }
}

#[test]
fn adr0153_i2_small_contours_with_an_area_stay() {
    for (before, after) in [FILL, CLIP] {
        let pixels = draw(&[BAR, SPECK], before, after);
        assert_eq!(pixels.len(), 7 * 3 + 1, "{before}");
        assert!(pixels.contains(&(8, 10)), "{before}");
    }
}

#[test]
fn adr0153_i3_strokes_draw_every_contour() {
    // The line of 630 units is at x = 8.3, and a round cap shows the point.
    for mode in ["1 Tr", "2 Tr"] {
        let line = draw(&[BAR, LINE], &format!("{mode} 1 w"), "");
        assert!(line.contains(&(12, 8)), "{mode}");
        let point = draw(&[BAR, POINT], &format!("{mode} 1 J 1 j 2 w"), "");
        assert!(point.contains(&(8, 10)), "{mode}");
    }
    // The clip of a stroked glyph is that of its fill.
    let stroked = draw(&[LINE], "5 Tr 1 w", "");
    assert!(!stroked.is_empty());
    assert_eq!(draw(&[LINE], "5 Tr 1 w", "0 0 20 20 re f"), stroked);
}

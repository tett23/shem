use super::*;

fn sample(version: &[u8; 3]) -> Document {
    let mut pdf = include_bytes!("../../tests/fixtures/golem/sample.pdf").to_vec();
    pdf[5..8].copy_from_slice(version);
    Document::parse(&pdf).unwrap()
}

fn draw(doc: &Document, text: &str) -> Result<Canvas> {
    let page = Page {
        contents: text.as_bytes().to_vec(),
        ..doc.pages().unwrap().remove(0)
    };
    render_page(doc, &page, 72)
}

#[test]
fn adr0040_i1_a1_positioning_uses_separate_line_and_glyph_positions() {
    let doc = sample(b"1.7");
    let initial = "BT /F1 20 Tf 1 0 0 1 20 70 Tm ";
    let placed = "1 0 0 1 20 70 Tm <73ed> Tj 1 0 0 1 25 50 Tm <73ed> Tj \
                  1 0 0 1 25 35 Tm <73ed> Tj ET";
    let position = "5 Ts 1 0 0 1 20 65 Tm <73ed> Tj 0 Ts \
                    5 -15 TD <73ed> Tj 88 0 <73ed> \" ET";
    assert!(
        draw(&doc, &format!("{initial}{position}")).unwrap()
            == draw(&doc, &format!("{initial}{placed}")).unwrap()
    );

    // F2's CID 5 is 615 units wide. At half scale with 20 Tf its
    // advance is 6.15 points, and 6 Tc adds 3 more points.
    let adjusted = "BT /F2 20 Tf 50 Tz 6 Tc 88 Tw 1 0 0 1 60 90 Tm \
                    [500 <0005> <0005>] TJ ET";
    let explicit = "BT /F2 20 Tf 50 Tz 1 0 0 1 55 90 Tm <0005> Tj \
                    1 0 0 1 64.15 90 Tm <0005> Tj ET";
    assert!(draw(&doc, adjusted).unwrap() == draw(&doc, explicit).unwrap());

    // The vertical font's signed advance is -20 points for this CID.
    // Character spacing adds 7, and the TJ number subtracts a further 4.
    let vertical = "BT /F1 20 Tf 50 Tz 7 Tc 1 0 0 1 60 80 Tm [<73ed> 200 <73ed>] TJ ET";
    let explicit = "BT /F1 20 Tf 50 Tz 1 0 0 1 60 80 Tm <73ed> Tj \
                    1 0 0 1 60 63 Tm <73ed> Tj ET";
    assert!(draw(&doc, vertical).unwrap() == draw(&doc, explicit).unwrap());
}

#[test]
fn adr0040_i4_pdf2_restores_both_text_matrices_and_state() {
    let contents = "BT /F1 20 Tf 1 0 0 1 20 70 Tm 3 Ts \
        q 100 0 Td 0 Ts 3 Tr <73ed> Tj Q <73ed> Tj 0 -20 Td <73ed> Tj ET";
    let explicit = "BT /F1 20 Tf 1 0 0 1 20 70 Tm 3 Ts \
        <73ed> Tj 1 0 0 1 20 50 Tm <73ed> Tj ET";
    let doc = sample(b"2.0");
    assert!(draw(&doc, contents).unwrap() == draw(&doc, explicit).unwrap());
    assert!(draw(&sample(b"1.7"), contents).is_err());
}

#[test]
fn adr0040_i3_text_clip_is_applied_together_at_et_and_restored_by_q() {
    let doc = sample(b"1.7");
    let glyphs = "BT /F1 20 Tf 1 0 0 1 20 30 Tm <73ed> Tj \
                  1 0 0 1 60 30 Tm <73ed> Tj ET";
    let contents = format!("q 7 Tr {glyphs} 0 0 100 100 re f Q 1 0 0 rg 100 0 5 5 re f");
    let explicit = format!("{glyphs} 1 0 0 rg 100 0 5 5 re f");
    let clipped = draw(&doc, &contents).unwrap();
    let painted = draw(&doc, &explicit).unwrap();
    // A solid fill through a glyph mask gives the same coverage as painting
    // the glyph black on white.
    assert!(clipped == painted);
    assert!(clipped.pixels.contains(&0));
}

#[test]
fn adr0040_i2_invisible_text_advances_by_its_normal_width() {
    let doc = sample(b"1.7");
    let contents = "BT /F1 20 Tf 1 0 0 1 20 50 Tm 3 Tr <73ed> Tj 0 Tr <73ed> Tj ET";
    let explicit = "BT /F1 20 Tf 1 0 0 1 20 50 Tm 1 g <73ed> Tj 0 g <73ed> Tj ET";
    assert!(draw(&doc, contents).unwrap() == draw(&doc, explicit).unwrap());
}

#[test]
fn adr0040_i3_cannot_leave_a_clipping_mode_inside_text() {
    let doc = sample(b"2.0");
    for contents in ["BT 7 Tr 3 Tr ET", "BT q 7 Tr Q ET"] {
        let error = draw(&doc, contents).unwrap_err();
        assert!(error.message().contains("clipping text rendering mode"));
    }
}

#[test]
fn adr0040_i3_an_empty_text_clip_leaves_the_prior_clip_intact() {
    let doc = sample(b"1.7");
    let contents = "0 0 10 10 re W n BT /F1 20 Tf 7 Tr <> Tj ET 0 0 30 30 re f";
    let explicit = "0 0 10 10 re W n 0 0 30 30 re f";
    assert!(draw(&doc, contents).unwrap() == draw(&doc, explicit).unwrap());
}

#[test]
fn adr0040_i3_text_clip_point_limit_fails_during_preflight() {
    let doc = sample(b"1.7");
    let content = format!(
        "BT /F1 20 Tf 20 Tc 7 Tr 1 0 0 1 20 70 Tm <{}> Tj ET",
        "73ed".repeat(100_000)
    );
    let page = Page {
        contents: content.into_bytes(),
        ..doc.pages().unwrap().remove(0)
    };
    let error = check_page(&doc, &page, 72).unwrap_err();
    assert_eq!(error.message(), "text clip exceeds the outline point limit");
}

#[test]
fn adr0040_i2_stroking_text_honors_an_affine_ctm_and_hairlines() {
    let doc = sample(b"1.7");
    let regular = "1 0 0.5 1 0 0 cm 0 w BT /F1 20 Tf 1 0 0 1 20 50 Tm 1 Tr <73ed> Tj ET";
    let dashed = format!("[1 2] 0 d {regular}");
    let dashed = draw(&doc, &dashed).unwrap();
    assert!(dashed != draw(&doc, regular).unwrap());
    assert!(dashed.pixels.iter().any(|&channel| channel < 255));
}

#[test]
fn adr0040_i1_an_empty_tj_array_only_needs_a_text_object() {
    let doc = sample(b"1.7");
    assert!(draw(&doc, "BT [] TJ ET").unwrap() == draw(&doc, "").unwrap());
    assert_eq!(
        draw(&doc, "BT [30] TJ ET").unwrap_err().message(),
        "TJ without a font"
    );
}

#[test]
fn adr0040_i3_clipping_modes_paint_before_applying_the_clip() {
    let doc = sample(b"1.7");
    let glyphs = "BT /F2 30 Tf 1 0 0 1 25 40 Tm <0005> Tj ET";
    for (mode, clipping_mode) in [(0, 4), (1, 5), (2, 6)] {
        let regular = draw(&doc, &format!("2 w 1 0 0 RG {mode} Tr {glyphs}")).unwrap();
        let clipping = draw(&doc, &format!("2 w 1 0 0 RG {clipping_mode} Tr {glyphs}")).unwrap();
        assert!(
            regular == clipping,
            "different output for {mode} and {clipping_mode}"
        );
    }
}

#[test]
fn adr0040_i2_affine_glyphs_do_not_become_part_of_the_page_path() {
    let doc = sample(b"1.7");
    let contents = "1 0 0.5 1 0 0 cm 2 w BT /F2 20 Tf 1 0 0 1 20 50 Tm 1 Tr <0005> Tj ET";
    let glyph = draw(&doc, contents).unwrap();
    let with_path = format!("{contents} 1 0 0 RG 150 60 m 170 60 l S");
    let with_path = draw(&doc, &with_path).unwrap();
    for y in 0..glyph.height {
        for x in 0..100 {
            assert_eq!(glyph.pixel(x, y), with_path.pixel(x, y), "at ({x}, {y})");
        }
    }
}

#[test]
fn adr0058_i2_a_wide_text_stroke_under_a_skew_is_drawn() {
    let doc = sample(b"1.7");
    let glyph = "1 0 0.5 1 0 0 cm 1 w 1 0 0 RG BT /F2 20 Tf 1 0 0 1 20 50 Tm";
    let stroked = draw(&doc, &format!("{glyph} 2 Tr <0005> Tj ET")).unwrap();
    let filled = draw(&doc, &format!("{glyph} 0 Tr <0005> Tj ET")).unwrap();
    let white = [255, 255, 255];
    let outside = (0..stroked.height)
        .flat_map(|y| (0..stroked.width).map(move |x| (x, y)))
        .filter(|&(x, y)| filled.pixel(x, y) == white && stroked.pixel(x, y) != white)
        .count();
    assert!(outside > 0, "no stroke pixels outside the glyph");
}

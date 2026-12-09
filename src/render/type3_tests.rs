//! Type3 fonts: the glyph procedures, their colors, the advance, the
//! rendering modes, the resources and the errors (docs/adr/0075).

use super::tests::render_pdf;
use crate::raster::Canvas;

/// A stream object with the given dictionary entries and data.
fn stream(dict: &str, data: &str) -> String {
    format!(
        "<< {dict} /Length {} >>\nstream\n{data}\nendstream",
        data.len()
    )
}

/// A one-page PDF whose page has the resources `resources` and the
/// content `content`; `objects` are the objects 5, 6, ….
fn pdf(resources: &str, content: &str, objects: &[String]) -> Vec<u8> {
    let mut all = vec![
        "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_string(),
        format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] /Resources << {resources} >> /Contents 4 0 R >>"
        ),
        stream("", content),
    ];
    all.extend(objects.iter().cloned());
    let refs: Vec<&str> = all.iter().map(String::as_str).collect();
    crate::pdf::tests::build_pdf(&refs, "")
}

/// A Type3 font with the glyphs /a, /b and /c at the codes 97, 98 and
/// 99, of the widths 1000, 500 and 700; `procs` is the CharProcs
/// dictionary and `extra` more entries.
fn type3_font(matrix: &str, procs: &str, extra: &str) -> String {
    format!(
        "<< /Type /Font /Subtype /Type3 /FontBBox [0 0 1000 1000] /FontMatrix [{matrix}] \
         /CharProcs << {procs} >> /Encoding << /Type /Encoding /Differences [97 /a /b /c] >> \
         /FirstChar 97 /LastChar 99 /Widths [1000 500 700] {extra} >>"
    )
}

/// A page with the Type3 font /T (object 5) whose glyph /a is the
/// procedure `proc` (object 6).
fn one_glyph(matrix: &str, proc: &str, content: &str) -> crate::error::Result<Canvas> {
    render_pdf(
        &pdf(
            "/Font << /T 5 0 R >>",
            content,
            &[type3_font(matrix, "/a 6 0 R", ""), stream("", proc)],
        ),
        72,
    )
}

fn plain(content: &str) -> Canvas {
    render_pdf(&pdf("", content, &[]), 72).unwrap()
}

/// A small generator of the test values, without floating point.
struct Lcg(u64);

impl Lcg {
    fn next(&mut self) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        self.0 >> 33
    }

    /// A decimal of hundredths in `[lo, hi]`, as text.
    fn decimal(&mut self, lo: i64, hi: i64) -> String {
        let span = (hi - lo) as u64 + 1;
        let v = lo + (self.next() % span) as i64;
        let sign = if v < 0 { "-" } else { "" };
        format!("{sign}{}.{:02}", v.abs() / 100, v.abs() % 100)
    }
}

#[test]
fn adr0075_i2_a_d0_square_matches_the_square_drawn_directly() {
    let mut rng = Lcg(75);
    for _ in 0..24 {
        let fm = format!(
            "{} {} {} {} {} {}",
            rng.decimal(800, 3000),
            rng.decimal(-400, 400),
            rng.decimal(-400, 400),
            rng.decimal(800, 3000),
            rng.decimal(-300, 300),
            rng.decimal(-300, 300)
        );
        let ctm = format!(
            "{} {} {} {} {} {}",
            rng.decimal(50, 150),
            rng.decimal(-30, 30),
            rng.decimal(-30, 30),
            rng.decimal(50, 150),
            rng.decimal(0, 1000),
            rng.decimal(0, 1000)
        );
        let tm = format!(
            "1 0 0 1 {} {}",
            rng.decimal(1000, 4000),
            rng.decimal(1000, 4000)
        );
        let glyph = one_glyph(
            &fm,
            "0 0 d0 0 0 1 1 re f",
            &format!("{ctm} cm BT /T 1 Tf {tm} Tm (a) Tj ET"),
        )
        .unwrap();
        let direct = plain(&format!("q {ctm} cm {tm} cm {fm} cm 0 0 1 1 re f Q"));
        assert!(glyph == direct, "FontMatrix {fm}, CTM {ctm}, Tm {tm}");
        assert!(glyph.pixels.iter().any(|&c| c < 255));
    }
}

#[test]
fn adr0075_i2_the_boundary_square_of_a_thousandth_font_matrix() {
    let glyph = one_glyph(
        "0.001 0 0 0.001 0 0",
        "1000 0 d0 0 0 1 1 re f",
        "BT /T 1000 Tf 1 0 0 1 20 30 Tm (a) Tj ET",
    )
    .unwrap();
    let direct =
        plain("q 1 0 0 1 20 30 cm 1000 0 0 1000 0 0 cm 0.001 0 0 0.001 0 0 cm 0 0 1 1 re f Q");
    assert!(glyph == direct);
    assert_eq!(glyph.pixel(20, 69), [0; 3]);
    assert_eq!(glyph.pixel(21, 69), [255; 3]);
}

#[test]
fn adr0075_i3_a_d1_glyph_ignores_its_colors_and_uses_the_fill_color() {
    let glyph = one_glyph(
        "1 0 0 1 0 0",
        "10 0 0 0 10 10 d1 1 0 0 rg 0.5 G 0 0 10 10 re f",
        "0 0 1 rg BT /T 1 Tf 1 0 0 1 20 30 Tm (a) Tj ET",
    )
    .unwrap();
    let direct = plain("0 0 1 rg 20 30 10 10 re f");
    assert!(glyph == direct);
    assert_eq!(glyph.pixel(25, 65), [0, 0, 255]);
    // A d0 glyph keeps its own colors.
    let colored = one_glyph(
        "1 0 0 1 0 0",
        "10 0 d0 1 0 0 rg 0 0 10 10 re f",
        "0 0 1 rg BT /T 1 Tf 1 0 0 1 20 30 Tm (a) Tj ET",
    )
    .unwrap();
    assert_eq!(colored.pixel(25, 65), [255, 0, 0]);
}

#[test]
#[ignore = "stencil masks are drawn from ADR 0068"]
fn adr0075_i3_a_d1_glyph_paints_a_stencil_mask_in_the_fill_color() {
    let data = pdf(
        "/Font << /T 5 0 R >>",
        "0 0 1 rg BT /T 1 Tf 1 0 0 1 20 30 Tm (a) Tj ET",
        &[
            type3_font("1 0 0 1 0 0", "/a 6 0 R", "/Resources << /XObject << /M 7 0 R >> >>"),
            stream("", "10 0 0 0 10 10 d1 q 10 0 0 10 0 0 cm /M Do Q"),
            "<< /Type /XObject /Subtype /Image /Width 1 /Height 1 /ImageMask true /Decode [1 0] /Length 1 >>\nstream\n\u{0}\nendstream"
                .to_string(),
        ],
    );
    let glyph = render_pdf(&data, 72).unwrap();
    assert_eq!(glyph.pixel(25, 65), [0, 0, 255]);
}

#[test]
fn adr0075_i3_a_d1_glyph_skips_an_image_that_is_not_a_stencil_mask() {
    let data = pdf(
        "/Font << /T 5 0 R >>",
        "BT /T 1 Tf 1 0 0 1 20 30 Tm (a) Tj ET",
        &[
            type3_font("1 0 0 1 0 0", "/a 6 0 R", "/Resources << /XObject << /M 7 0 R >> >>"),
            stream("", "10 0 0 0 10 10 d1 q 10 0 0 10 0 0 cm /M Do Q"),
            "<< /Type /XObject /Subtype /Image /Width 1 /Height 1 /ColorSpace /DeviceGray /BitsPerComponent 8 /Length 1 >>\nstream\n\u{0}\nendstream"
                .to_string(),
        ],
    );
    assert!(render_pdf(&data, 72).unwrap() == plain(""));
}

#[test]
fn adr0075_i4_the_advance_comes_from_widths_and_the_font_matrix() {
    // The glyph /c has no procedure: it only advances, by 700 × 0.001 ×
    // 10 = 7, whatever the d0 of the drawn glyph says.
    let proc = "9999 0 d0 0 0 1000 1000 re f";
    let shown = one_glyph(
        "0.001 0 0 0.001 0 0",
        proc,
        "BT /T 10 Tf 1 0 0 1 20 30 Tm (ca) Tj ET",
    )
    .unwrap();
    let placed = one_glyph(
        "0.001 0 0 0.001 0 0",
        proc,
        "BT /T 10 Tf 1 0 0 1 27 30 Tm (a) Tj ET",
    )
    .unwrap();
    assert!(shown == placed);
    assert_eq!(shown.pixel(30, 65), [0; 3]);
    // With a FontMatrix of 0.002, the 1000 of /a advances by 2 × 10,
    // with the character spacing and the horizontal scaling.
    let shown = one_glyph(
        "0.002 0 0 0.002 0 0",
        proc,
        "BT /T 10 Tf 2 Tc 50 Tz 1 0 0 1 20 30 Tm (aa) Tj ET",
    )
    .unwrap();
    let placed = one_glyph(
        "0.002 0 0 0.002 0 0",
        proc,
        "BT /T 10 Tf 50 Tz 1 0 0 1 20 30 Tm (a) Tj 1 0 0 1 31 30 Tm (a) Tj ET",
    )
    .unwrap();
    assert!(shown == placed);
}

#[test]
fn adr0075_i5_tr_3_draws_nothing_and_tr_7_adds_no_clip() {
    let proc = "10 0 d0 0 0 10 10 re f";
    let content = |mode| format!("BT {mode} Tr /T 1 Tf 1 0 0 1 20 30 Tm (a) Tj ET");
    assert!(one_glyph("1 0 0 1 0 0", proc, &content(3)).unwrap() == plain(""));
    let clipped = one_glyph(
        "1 0 0 1 0 0",
        proc,
        &format!("{} 1 0 0 rg 0 0 100 100 re f", content(7)),
    )
    .unwrap();
    assert!(clipped == plain("1 0 0 rg 0 0 100 100 re f"));
    // Tr 4 draws the glyph and adds nothing to the clip either.
    let filled = one_glyph(
        "1 0 0 1 0 0",
        proc,
        &format!("{} 1 0 0 rg 50 0 50 100 re f", content(4)),
    )
    .unwrap();
    assert!(filled == plain("20 30 10 10 re f 1 0 0 rg 50 0 50 100 re f"));
}

/// A page with the Type0 TrueType font /F (objects 7 to 9) and the Type3
/// font /T (objects 5 and 6).
fn mixed_pdf(content: &str) -> Vec<u8> {
    use crate::font::truetype::tests::{font, simple};

    let program = font(
        &[
            vec![],
            simple(&[&[
                (0, 0, true),
                (1000, 0, true),
                (1000, 1000, true),
                (0, 1000, true),
            ]]),
        ],
        false,
        1000,
    );
    let program_stream = {
        let mut s = format!("<< /Length {} >>\nstream\n", program.len()).into_bytes();
        s.extend(&program);
        s.extend(b"\nendstream");
        s
    };
    let objects = [
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] /Resources << /Font << /T 5 0 R /F 7 0 R >> >> /Contents 4 0 R >>".to_vec(),
        stream("", content).into_bytes(),
        type3_font("1 0 0 1 0 0", "/a 6 0 R", "").into_bytes(),
        stream("", "10 0 d0 0 0 10 10 re f").into_bytes(),
        b"<< /Type /Font /Subtype /Type0 /Encoding /Identity-H /DescendantFonts [8 0 R] >>".to_vec(),
        b"<< /Type /Font /Subtype /CIDFontType2 /FontDescriptor 9 0 R /DW 1000 >>".to_vec(),
        b"<< /Type /FontDescriptor /FontFile2 10 0 R >>".to_vec(),
        program_stream,
    ];
    crate::pdf::tests::build_pdf_bytes(&objects, "")
}

#[test]
fn adr0075_i5_a_clip_of_mixed_fonts_holds_only_the_truetype_glyphs() {
    let fill = "1 0 0 rg 0 0 100 100 re f";
    let mixed = format!(
        "BT 7 Tr /F 10 Tf 1 0 0 1 10 10 Tm <0001> Tj /T 1 Tf 1 0 0 1 50 50 Tm (a) Tj ET {fill}"
    );
    let truetype = format!("BT 7 Tr /F 10 Tf 1 0 0 1 10 10 Tm <0001> Tj ET {fill}");
    let mixed = render_pdf(&mixed_pdf(&mixed), 72).unwrap();
    assert!(mixed == render_pdf(&mixed_pdf(&truetype), 72).unwrap());
    assert_eq!(mixed.pixel(15, 85), [255, 0, 0]);
    assert_eq!(mixed.pixel(55, 45), [255; 3]);
}

#[test]
fn adr0075_i6_a_glyph_without_d0_or_d1_is_an_error() {
    for proc in ["0 0 10 10 re f", "", "q 10 0 d0 Q"] {
        let error = one_glyph("1 0 0 1 0 0", proc, "BT /T 1 Tf (a) Tj ET").unwrap_err();
        assert_eq!(error.message(), "Type3 glyph without d0 or d1", "{proc}");
    }
    // d0 and d1 stay outside the page content.
    let error = render_pdf(&pdf("", "10 0 d0", &[]), 72).unwrap_err();
    assert_eq!(error.message(), "unsupported operator d0");
}

#[test]
fn adr0075_i6_q_and_q_balance_within_a_glyph() {
    for proc in ["10 0 d0 q 0 0 1 1 re f", "10 0 d0 Q", "10 0 d0 q Q Q"] {
        let error = one_glyph("1 0 0 1 0 0", proc, "BT /T 1 Tf (a) Tj ET").unwrap_err();
        assert_eq!(error.message(), "unbalanced q in a Type3 glyph", "{proc}");
    }
}

/// A chain of `depth` Type3 fonts: the glyph of each font shows the glyph
/// of the next, and the last fills a square.
fn nested(depth: usize) -> crate::error::Result<Canvas> {
    let objects: Vec<String> = (0..depth)
        .flat_map(|i| {
            let font = 5 + 2 * i;
            let proc = if i + 1 == depth {
                "10 0 d0 0 0 10 10 re f".to_string()
            } else {
                "10 0 d0 BT /N 1 Tf (a) Tj ET".to_string()
            };
            let resources = if i + 1 == depth {
                String::new()
            } else {
                format!("/Resources << /Font << /N {} 0 R >> >>", font + 2)
            };
            [
                type3_font("1 0 0 1 0 0", &format!("/a {} 0 R", font + 1), &resources),
                stream("", &proc),
            ]
        })
        .collect();
    render_pdf(
        &pdf(
            "/Font << /T 5 0 R >>",
            "BT /T 1 Tf 1 0 0 1 20 30 Tm (a) Tj ET",
            &objects,
        ),
        72,
    )
}

#[test]
fn adr0075_i6_type3_fonts_nest_up_to_eight() {
    assert!(nested(8).unwrap() == plain("20 30 10 10 re f"));
    assert_eq!(
        nested(9).unwrap_err().message(),
        "Type3 fonts nested too deeply"
    );
}

#[test]
fn adr0075_i7_a_font_without_resources_uses_those_of_the_content() {
    let form = stream(
        "/Type /XObject /Subtype /Form /BBox [0 0 100 100] /Resources << >>",
        "0 0 10 10 re f",
    );
    let other = stream(
        "/Type /XObject /Subtype /Form /BBox [0 0 100 100] /Resources << >>",
        "0 0 5 5 re f",
    );
    let content = "BT /T 1 Tf 1 0 0 1 20 30 Tm (a) Tj ET";
    let data = pdf(
        "/Font << /T 5 0 R >> /XObject << /S 7 0 R >>",
        content,
        &[
            type3_font("1 0 0 1 0 0", "/a 6 0 R", ""),
            stream("", "10 0 d0 /S Do"),
            form.clone(),
        ],
    );
    assert!(render_pdf(&data, 72).unwrap() == plain("20 30 10 10 re f"));
    // With its own Resources, the font draws its own /S.
    let data = pdf(
        "/Font << /T 5 0 R >> /XObject << /S 7 0 R >>",
        content,
        &[
            type3_font(
                "1 0 0 1 0 0",
                "/a 6 0 R",
                "/Resources << /XObject << /S 8 0 R >> >>",
            ),
            stream("", "10 0 d0 /S Do"),
            form,
            other,
        ],
    );
    assert!(render_pdf(&data, 72).unwrap() == plain("20 30 5 5 re f"));
}

#[test]
fn a_type3_procedure_is_parsed_once_per_glyph() {
    // The codes 97 and 98 both name /a.
    let data = pdf(
        "/Font << /T 5 0 R >>",
        "",
        &[
            type3_font("1 0 0 1 0 0", "/a 6 0 R", "").replace("[97 /a /b /c]", "[97 /a /a /c]"),
            stream("", "10 0 d0 0 0 10 10 re f"),
        ],
    );
    let doc = crate::pdf::Document::parse(&data).unwrap();
    let cache = crate::font::FontCache::new();
    let reference = crate::pdf::Ref {
        num: 5,
        generation: 0,
    };
    let font = cache
        .get(&doc, &crate::pdf::Object::Ref(reference))
        .unwrap();
    let type3 = font.type3().unwrap();
    let first = type3.procedure(&doc, 97).unwrap().unwrap();
    let again = type3.procedure(&doc, 97).unwrap().unwrap();
    let same_name = type3.procedure(&doc, 98).unwrap().unwrap();
    assert!(std::sync::Arc::ptr_eq(&first, &again));
    assert!(std::sync::Arc::ptr_eq(&first, &same_name));
    assert!(type3.procedure(&doc, 99).unwrap().is_none());
    assert!(type3.procedure(&doc, 32).unwrap().is_none());
}

//! The tests of transparency: the constant opacities, the blend modes, the
//! transparency groups and the soft masks (docs/adr/0073).

use super::tests::{page_pdf, render_pdf};
use super::*;
use crate::fixed::Fixed;

/// A deterministic sequence of numbers for the tests.
struct Lcg(u64);

impl Lcg {
    fn next(&mut self, n: u64) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (self.0 >> 33) % n
    }
}

fn stream(dict: &str, data: &str) -> String {
    format!(
        "<< {dict} /Length {} >>\nstream\n{data}\nendstream",
        data.len()
    )
}

/// A form of a transparency group: object 5 of the pages below.
fn group(attributes: &str, bbox: &str, content: &str) -> String {
    stream(
        &format!(
            "/Type /XObject /Subtype /Form /BBox [{bbox}] \
             /Group << /S /Transparency {attributes} >> /Resources << {RESOURCES} >>"
        ),
        content,
    )
}

/// The graphics states that the pages and the groups use.
const RESOURCES: &str = "/ExtGState << /Half << /ca 0.5 >> /Zero << /ca 0 /CA 0 >> \
     /Multiply << /BM /Multiply >> /Difference << /BM /Difference >> \
     /HalfMultiply << /ca 0.5 /BM /Multiply >> >>";

/// A page of 40 × 40 points with the resources above, the XObject `/X`
/// (object 5) and `extra` resources.
fn page(content: &str, extra_resources: &str, objects: &[&str]) -> crate::error::Result<Canvas> {
    let xobject = if objects.is_empty() {
        String::new()
    } else {
        "/XObject << /X 5 0 R >>".to_string()
    };
    render_pdf(
        &page_pdf(
            "0 0 40 40",
            &format!("{RESOURCES} {xobject} {extra_resources}"),
            content,
            objects,
        ),
        72,
    )
}

fn draw(content: &str) -> Canvas {
    page(content, "", &[]).unwrap()
}

/// The pixel of device column `x` and row `y`.
fn at(c: &Canvas, x: usize, y: usize) -> [u8; 3] {
    c.pixel(x, y)
}

/// A number of tenths as a decimal.
fn tenths(v: u64) -> String {
    format!("{}.{}", v / 10, v % 10)
}

/// A random color in tenths.
fn color(rng: &mut Lcg) -> String {
    [0; 3].map(|_| tenths(rng.next(11))).join(" ")
}

/// Random rectangles of whole points, each in a random color.
fn rectangles(rng: &mut Lcg, count: usize) -> String {
    (0..count)
        .map(|_| {
            let (x, y) = (rng.next(36), rng.next(36));
            let (w, h) = (1 + rng.next(40 - x), 1 + rng.next(40 - y));
            format!("{} rg {x} {y} {w} {h} re f ", color(rng))
        })
        .collect()
}

/// Random shapes of curves in quarters of a point, each in a random color,
/// so that their edges are partly covered.
fn curves(rng: &mut Lcg, count: usize) -> String {
    let q = |rng: &mut Lcg| format!("{}.{:02}", rng.next(40), rng.next(4) * 25);
    (0..count)
        .map(|_| {
            let points: Vec<String> = (0..8).map(|_| q(rng)).collect();
            format!(
                "{} rg {} {} m {} {} {} {} {} {} c h f ",
                color(rng),
                points[0],
                points[1],
                points[2],
                points[3],
                points[4],
                points[5],
                points[6],
                points[7],
            )
        })
        .collect()
}

/// A number of ten-thousandths as a decimal.
fn decimal(v: i64) -> String {
    let sign = if v < 0 { "-" } else { "" };
    let v = v.unsigned_abs();
    format!("{sign}{}.{:04}", v / 10000, v % 10000)
}

/// A circle of center `(x, y)` and radius `r`, in whole points, in four
/// Bézier curves.
fn circle(x: i64, y: i64, r: i64) -> String {
    let (x, y, r) = (x * 10000, y * 10000, r * 10000);
    let k = r * 5523 / 10000;
    let p = |px: i64, py: i64| format!("{} {}", decimal(px), decimal(py));
    format!(
        "{} m {} {} {} c {} {} {} c {} {} {} c {} {} {} c h ",
        p(x + r, y),
        p(x + r, y + k),
        p(x + k, y + r),
        p(x, y + r),
        p(x - k, y + r),
        p(x - r, y + k),
        p(x - r, y),
        p(x - r, y - k),
        p(x - k, y - r),
        p(x, y - r),
        p(x + k, y - r),
        p(x + r, y - k),
        p(x + r, y),
    )
}

#[test]
fn adr0073_i6_half_opaque_red_over_white() {
    // αs is 32768; green and blue are 32767, which is 127 in 8 bits.
    let c = draw("/Half gs 1 0 0 rg 0 0 40 40 re f");
    assert!(c.pixels.chunks(3).all(|p| p == [255, 127, 127]));
}

#[test]
fn adr0073_i3_zero_opacity_changes_no_pixel() {
    let mut rng = Lcg(3);
    for _ in 0..6 {
        let below = curves(&mut rng, 4);
        let above = curves(&mut rng, 3);
        let stroke = format!("{} RG 3 w 2 2 m 30 35 l 38 3 l S", color(&mut rng));
        let painted = draw(&format!("{below} /Zero gs {above} {stroke}"));
        assert_eq!(painted, draw(&below));
    }
}

#[test]
fn adr0073_i4_multiply_of_gray_128_over_gray_128() {
    let c = draw("0.502 g 0 0 40 40 re f /Multiply gs 0.502 g 0 0 40 40 re f");
    assert!(c.pixels.iter().all(|&v| v == 64), "{:?}", &c.pixels[..3]);
}

#[test]
fn adr0073_i12_difference_under_the_page_blends_with_white() {
    let c = draw("/Difference gs 1 0 0 rg 0 0 40 40 re f");
    assert!(c.pixels.chunks(3).all(|p| p == [0, 255, 255]));
}

#[test]
fn adr0073_i12_an_array_of_blend_modes_takes_the_first_known_name() {
    let mode = |bm: &str| {
        page(
            "/B gs 1 0 0 rg 0 0 40 40 re f",
            &format!("/ExtGState << /B << /BM {bm} >> >>"),
            &[],
        )
        .unwrap()
        .pixel(0, 0)
    };
    assert_eq!(mode("[/Unknown /Difference /Multiply]"), [0, 255, 255]);
    assert_eq!(mode("/Unknown"), [255, 0, 0]);
    assert_eq!(mode("[/Unknown]"), [255, 0, 0]);
    assert_eq!(mode("/Compatible"), [255, 0, 0]);
}

#[test]
fn adr0073_i2_an_opaque_normal_group_draws_as_its_content() {
    let mut rng = Lcg(2);
    for isolated in ["/I true", "/I false", ""] {
        for _ in 0..4 {
            let below = rectangles(&mut rng, 3);
            let inside = rectangles(&mut rng, 5);
            let grouped = page(
                &format!("{below} /X Do"),
                "",
                &[&group(isolated, "0 0 40 40", &inside)],
            )
            .unwrap();
            assert_eq!(grouped, draw(&format!("{below} {inside}")), "{isolated}");
        }
    }
}

#[test]
fn adr0073_i4_a_non_isolated_group_multiplies_with_its_backdrop() {
    let background = "0.502 g 0 0 40 40 re f";
    let inside = "/Multiply gs 0.502 g 0 0 40 40 re f";
    let non_isolated = page(
        &format!("{background} /X Do"),
        "",
        &[&group("", "0 0 40 40", inside)],
    )
    .unwrap();
    assert!(non_isolated.pixels.iter().all(|&v| v == 64));
    // An isolated group multiplies with a transparent backdrop: the color.
    let isolated = page(
        &format!("{background} /X Do"),
        "",
        &[&group("/I true", "0 0 40 40", inside)],
    )
    .unwrap();
    assert!(isolated.pixels.iter().all(|&v| v == 128));
    // Half opaque, the non-isolated group without its backdrop is the
    // product, composited at half over the backdrop.
    let half = page(
        &format!("{background} /Half gs /X Do"),
        "",
        &[&group("", "0 0 40 40", inside)],
    )
    .unwrap();
    let gray = crate::transparency::from_u8(128);
    let product = crate::transparency::mul(gray, gray);
    let expected = crate::transparency::to_u8(
        crate::transparency::composite_over_page(
            [gray; 3],
            [product; 3],
            crate::transparency::from_fixed(Fixed::parse(b"0.5").unwrap()),
            crate::transparency::BlendMode::Normal,
        )[0],
    );
    assert!(
        half.pixels.iter().all(|&v| v == expected),
        "{}",
        half.pixels[0]
    );
}

#[test]
fn adr0073_i9_a_knockout_group_composites_each_object_with_the_initial_backdrop() {
    let content = format!(
        "/Half gs 1 0 0 rg {} f 0 0 1 rg {} f",
        circle(15, 20, 10),
        circle(25, 20, 10)
    );
    let knockout = page(
        "/X Do",
        "",
        &[&group("/I true /K true", "0 0 40 40", &content)],
    )
    .unwrap();
    // The overlap at (20, 20) is the later circle alone.
    let alone = draw(&format!("/Half gs 0 0 1 rg {} f", circle(25, 20, 10)));
    assert_eq!(at(&knockout, 20, 20), at(&alone, 20, 20));
    assert_eq!(at(&knockout, 20, 20), [127, 127, 255]);
    // The left of the first circle is the first circle alone.
    assert_eq!(at(&knockout, 8, 20), [255, 127, 127]);
    // Without knockout, the overlap composites the two circles.
    let plain = page("/X Do", "", &[&group("/I true", "0 0 40 40", &content)]).unwrap();
    assert_ne!(at(&plain, 20, 20), at(&knockout, 20, 20));
}

/// A soft mask of the page: the form object 6 as `G`.
fn masked(smask: &str, g_content: &str, content: &str, objects: &[&str]) -> Canvas {
    let g = stream(
        "/Type /XObject /Subtype /Form /BBox [0 0 40 40] \
         /Group << /S /Transparency /CS /DeviceRGB >> /Resources << >>",
        g_content,
    );
    let all = [&["<< >>", &g][..], objects].concat();
    page(
        content,
        &format!("/ExtGState << /M << /SMask << {smask} /G 6 0 R >> >> >>"),
        &all,
    )
    .unwrap()
}

#[test]
fn adr0073_i5_an_opaque_alpha_mask_masks_nothing() {
    let mut rng = Lcg(5);
    for _ in 0..4 {
        let shapes = curves(&mut rng, 5);
        let c = masked(
            "/S /Alpha",
            "0 0 0 rg 0 0 40 40 re f",
            &format!("/M gs {shapes}"),
            &[],
        );
        assert_eq!(c, draw(&shapes));
    }
}

#[test]
fn adr0073_i7_a_white_luminosity_mask_masks_nothing() {
    let mut rng = Lcg(7);
    for _ in 0..4 {
        let shapes = curves(&mut rng, 5);
        let c = masked(
            "/S /Luminosity /BC [0 0 0]",
            "1 g 0 0 40 40 re f",
            &format!("/M gs {shapes}"),
            &[],
        );
        assert_eq!(c, draw(&shapes));
    }
}

#[test]
fn adr0073_i10_an_inverting_transfer_function_inverts_the_mask() {
    let mut rng = Lcg(10);
    for _ in 0..4 {
        // Grays of fifths are whole in 8 bits, and so are their inverses.
        let squares: Vec<(u64, u64, u64)> = (0..6)
            .map(|_| (rng.next(36), rng.next(36), rng.next(6)))
            .collect();
        let gray = |inverse: bool| -> String {
            squares
                .iter()
                .map(|&(x, y, k)| {
                    let k = if inverse { 5 - k } else { k };
                    format!("0.{} g {x} {y} 4 4 re f ", k * 2).replace("0.10 g", "1 g")
                })
                .collect()
        };
        let content = "/M gs 1 0 0 rg 0 0 40 40 re f";
        let inverted = masked(
            "/S /Luminosity /BC [0 0 0] /TR 7 0 R",
            &gray(false),
            content,
            &["<< /FunctionType 2 /Domain [0 1] /C0 [1] /C1 [0] /N 1 >>"],
        );
        let mirrored = masked(
            "/S /Luminosity /BC [0 0 0]",
            &format!("1 g 0 0 40 40 re f {}", gray(true)),
            content,
            &[],
        );
        assert_eq!(inverted, mirrored);
        let plain = masked("/S /Luminosity /BC [0 0 0]", &gray(false), content, &[]);
        assert_ne!(inverted, plain);
    }
}

/// Golem's sample, whose page has the font `F2` (14 0 R), with the
/// ExtGState `/GS1` of `ca` and `TK` added to its resources.
fn sample_with_gs(ca: Option<&str>, knockout: bool, content: &str) -> Canvas {
    let doc = Document::parse(include_bytes!("../../tests/fixtures/golem/sample.pdf")).unwrap();
    let mut page = doc.pages().unwrap().remove(0);
    let mut entries = Dict::from([(b"TK".to_vec(), Object::Bool(knockout))]);
    if let Some(ca) = ca {
        entries.insert(
            b"ca".to_vec(),
            Object::Real(Fixed::parse(ca.as_bytes()).unwrap()),
        );
    }
    let gs = Dict::from([(b"GS1".to_vec(), Object::Dict(entries))]);
    page.resources
        .insert(b"ExtGState".to_vec(), Object::Dict(gs));
    page.contents = content.as_bytes().to_vec();
    render_page(&doc, &page, 72).unwrap()
}

#[test]
fn adr0073_i9_text_knockout_off_composites_overlapping_glyphs_twice() {
    let text = |ca: Option<&str>, knockout: bool, glyphs: &str| {
        sample_with_gs(
            ca,
            knockout,
            &format!("/GS1 gs BT /F2 60 Tf -30 Tc 1 0 0 1 20 300 Tm {glyphs} Tj ET"),
        )
    };
    let first = text(None, true, "<0005>");
    // The advance of the second glyph: 615 / 1000 of 60 points less 30,
    // 6.9 points, whose pixels are found by drawing the glyph moved.
    let moved = sample_with_gs(
        None,
        true,
        "/GS1 gs BT /F2 60 Tf 1 0 0 1 26.9 300 Tm <0005> Tj ET",
    );
    let overlap = (0..first.height)
        .flat_map(|y| (0..first.width).map(move |x| (x, y)))
        .find(|&(x, y)| first.pixel(x, y) == [0; 3] && moved.pixel(x, y) == [0; 3])
        .expect("a pixel covered by both glyphs");
    let (x, y) = overlap;
    let on = text(Some("0.5"), true, "<00050005>");
    let off = text(Some("0.5"), false, "<00050005>");
    assert_eq!(on.pixel(x, y), [127; 3]);
    let half = crate::transparency::from_fixed(Fixed::parse(b"0.5").unwrap());
    let twice = crate::transparency::to_u8(
        crate::transparency::composite_over_page(
            [crate::transparency::from_u8(127); 3],
            [0; 3],
            half,
            crate::transparency::BlendMode::Normal,
        )[0],
    );
    assert_eq!(off.pixel(x, y), [twice; 3]);
}

#[test]
fn adr0073_i11_the_pixels_of_groups_are_limited() {
    // A page of 4 × 4 pixels allows 16 × 16 pixels of groups.
    let render = |content: &str| {
        render_pdf(
            &page_pdf(
                "0 0 4 4",
                "/XObject << /X 5 0 R /Y 6 0 R >>",
                content,
                &[
                    &group("/I true", "0 0 4 4", "0 g 0 0 4 4 re f"),
                    &group("/I true", "0 0 1 1", "0 g 0 0 1 1 re f"),
                ],
            ),
            72,
        )
    };
    let sixteen = "/X Do ".repeat(16);
    assert!(render(&sixteen).is_ok());
    let e = render(&format!("{sixteen} /Y Do")).unwrap_err();
    assert_eq!(e.message(), "transparency groups too large");
}

#[test]
fn adr0073_i11_groups_nest_up_to_sixteen() {
    assert!(super::group::check_nesting(16).is_ok());
    assert_eq!(
        super::group::check_nesting(17).unwrap_err().message(),
        "transparency groups nested too deeply"
    );
}

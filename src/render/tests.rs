use super::*;
use crate::fixed::{Fixed, Matrix};
use crate::pdf::{Document, PageBox};

fn n(s: &str) -> Fixed {
    Fixed::parse(s.as_bytes()).unwrap()
}

/// A one-page PDF with the given MediaBox, resources and content.
pub(crate) fn page_pdf(media_box: &str, resources: &str, content: &str, extra: &[&str]) -> Vec<u8> {
    let page = format!(
        "<< /Type /Page /Parent 2 0 R /MediaBox [{media_box}] /Resources << {resources} >> /Contents 4 0 R >>"
    );
    let content = format!(
        "<< /Length {} >>\nstream\n{}\nendstream",
        content.len(),
        content
    );
    let mut objects = vec![
        "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_string(),
        page,
        content,
    ];
    objects.extend(extra.iter().map(|s| s.to_string()));
    let refs: Vec<&str> = objects.iter().map(String::as_str).collect();
    crate::pdf::tests::build_pdf(&refs, "")
}

pub(crate) fn render_pdf(data: &[u8], dpi: u32) -> crate::error::Result<Canvas> {
    let doc = Document::parse(data)?;
    let pages = doc.pages()?;
    render_page(&doc, &pages[0], dpi)
}

#[test]
fn page_sizes_round_up() {
    let size = |w: &str, h: &str, dpi| page_size(&[n("0"), n("0"), n(w), n(h)], dpi);
    assert_eq!(size("362.8346", "515.9055", 150).unwrap(), (756, 1075));
    assert_eq!(size("72", "72", 72).unwrap(), (72, 72));
    assert_eq!(size("72", "36", 144).unwrap(), (144, 72));
    assert!(size("0", "72", 72).is_err());
    assert!(size("100000", "100000", 1200).is_err());
}

#[test]
fn the_page_is_white() {
    let canvas = render_pdf(&page_pdf("0 0 10 10", "", "", &[]), 72).unwrap();
    assert!(canvas.pixels.iter().all(|&v| v == 255));
}

#[test]
fn y_goes_up_in_user_space() {
    let canvas = render_pdf(&page_pdf("0 0 72 72", "", "0 0 36 36 re f", &[]), 72).unwrap();
    assert_eq!(canvas.pixel(0, 71), [0, 0, 0]);
    assert_eq!(canvas.pixel(35, 36), [0, 0, 0]);
    assert_eq!(canvas.pixel(36, 36), [255, 255, 255]);
    assert_eq!(canvas.pixel(0, 35), [255, 255, 255]);
}

#[test]
fn the_media_box_origin_is_the_corner() {
    let canvas = render_pdf(
        &page_pdf("100 200 172 272", "", "100 200 10 10 re f", &[]),
        72,
    )
    .unwrap();
    assert_eq!(canvas.pixel(0, 71), [0, 0, 0]);
    assert_eq!(canvas.pixel(10, 71), [255, 255, 255]);
}

/// A page with its own boxes and unit and inherited rotation.
fn page_geometry(parent: &str, page: &str, content: &str) -> Vec<u8> {
    page_geometry_with_media("10 20 28 30", parent, page, content)
}

fn page_geometry_with_media(media: &str, parent: &str, page: &str, content: &str) -> Vec<u8> {
    crate::pdf::tests::build_pdf(
        &[
            "<< /Type /Catalog /Pages 2 0 R >>",
            &format!("<< /Type /Pages /Kids [3 0 R] /Count 1 {parent} >>"),
            &format!("<< /Type /Page /Parent 2 0 R /MediaBox [{media}] /Contents 4 0 R {page} >>"),
            &format!(
                "<< /Length {} >>\nstream\n{content}\nendstream",
                content.len()
            ),
        ],
        "",
    )
}

#[test]
fn adr0039_a1_selected_box_is_rotated_and_scaled_about_its_own_origin() {
    for (rotation, size, marked) in [
        (0, (16, 8), (0, 6)),
        (90, (8, 16), (0, 0)),
        (180, (16, 8), (14, 0)),
        (270, (8, 16), (6, 14)),
        (-90, (8, 16), (6, 14)),
    ] {
        let pdf = page_geometry(
            &format!("/Rotate {rotation}"),
            "/CropBox [14 23 22 27] /UserUnit 2",
            "14 23 1 1 re f",
        );
        let doc = Document::parse(&pdf).unwrap();
        let pages = doc
            .pages_with_box(NonZeroUsize::MIN, PageBox::Crop)
            .unwrap();
        let canvas = render_page(&doc, &pages[0], 72).unwrap();
        assert_eq!((canvas.width, canvas.height), size);
        for y in 0..canvas.height {
            for x in 0..canvas.width {
                let expected = if (marked.0..marked.0 + 2).contains(&x)
                    && (marked.1..marked.1 + 2).contains(&y)
                {
                    [0; 3]
                } else {
                    [255; 3]
                };
                assert_eq!(canvas.pixel(x, y), expected, "{rotation}° at ({x}, {y})");
            }
        }
    }
}

#[test]
fn adr0039_i1_clipping_uses_the_intersection_and_survives_q_and_q() {
    let pdf = page_geometry(
        "",
        "/CropBox [-5 20 14.5 26]",
        "q 11 20 1 1 re W n Q 0 0 100 100 re f",
    );
    let doc = Document::parse(&pdf).unwrap();
    let pages = doc
        .pages_with_box(NonZeroUsize::MIN, PageBox::Trim)
        .unwrap();
    let canvas = render_page(&doc, &pages[0], 72).unwrap();
    let expected = render_pdf(&page_pdf("10 20 15 26", "", "10 20 4.5 6 re f", &[]), 72).unwrap();
    assert_eq!(canvas, expected);
    assert_eq!(canvas.pixel(3, 2), [0; 3]);
    assert_eq!(canvas.pixel(4, 2), [127; 3]);
}

#[test]
fn cm_and_the_graphics_state_stack() {
    let content = "q 1 0 0 1 10 10 cm 0 0 2 2 re f Q 0 0 2 2 re f";
    let canvas = render_pdf(&page_pdf("0 0 20 20", "", content, &[]), 72).unwrap();
    assert_eq!(canvas.pixel(10, 9), [0, 0, 0]);
    assert_eq!(canvas.pixel(0, 19), [0, 0, 0]);
    assert_eq!(canvas.pixel(5, 9), [255, 255, 255]);
}

#[test]
fn curves_and_close_path() {
    // A disc of radius 5 at (10, 10), as Golem writes it (control points at 0.5523)
    let content = "15 10 m 15 12.7615 12.7615 15 10 15 c 7.2385 15 5 12.7615 5 10 c \
                   5 7.2385 7.2385 5 10 5 c 12.7615 5 15 7.2385 15 10 c h f";
    let canvas = render_pdf(&page_pdf("0 0 20 20", "", content, &[]), 72).unwrap();
    assert_eq!(canvas.pixel(10, 10), [0, 0, 0]);
    assert_eq!(canvas.pixel(1, 1), [255, 255, 255]);
    // a corner of the bounding square is outside the disc
    assert_eq!(canvas.pixel(5, 5), [255, 255, 255]);
}

#[test]
fn stroke_widths() {
    let d = Matrix::new(["2", "0", "0", "-2", "0", "100"].map(n));
    // 1 point at 144 dpi is 2 pixels: half is 256 units
    assert_eq!(stroke_half_width(&d, n("1")).unwrap(), 256);
    // a line width of 0 is 1 pixel
    assert_eq!(stroke_half_width(&d, n("0")).unwrap(), 128);
    let rotated = Matrix::new(["0", "-2", "2", "0", "0", "0"].map(n));
    assert_eq!(stroke_half_width(&rotated, n("1")).unwrap(), 256);
    let stretched = Matrix::new(["4", "0", "0", "-2", "0", "0"].map(n));
    assert!(
        stroke_half_width(&stretched, n("1"))
            .unwrap_err()
            .to_string()
            .contains("unsupported stroke")
    );
}

#[test]
fn the_bounds_of_a_glyph_imply_that_its_points_fit() {
    // docs/adr/0015: when `fits_in_device` says yes, every point maps
    // without an error; near the limit, it may say no while they fit.
    use crate::font::Segment;
    let mut state = 0x0015_0005u64;
    let mut next = || {
        state ^= state >> 12;
        state ^= state << 25;
        state ^= state >> 27;
        state.wrapping_mul(0x2545_f491_4f6c_dd1d)
    };
    let mut yes = 0;
    let mut no = 0;
    (0..20000).for_each(|k| {
        // Scales from tiny to huge, so that some glyphs overflow.
        let shift = (next() % 60) as u32;
        let mut value = || Fixed::from_raw(((next() as i64) >> 1) >> shift);
        let m = Matrix::new(std::array::from_fn(|_| value()));
        let segments: Vec<Segment> = (0..1 + k % 6)
            .map(|i| match i % 3 {
                0 => Segment::Move(value(), value()),
                1 => Segment::Line(value(), value()),
                _ => Segment::Curve(std::array::from_fn(|_| value())),
            })
            .collect();
        let all_fit = segments.iter().all(|s| match *s {
            Segment::Move(x, y) | Segment::Line(x, y) => to_device(&m, x, y).is_ok(),
            Segment::Curve(c) => c.chunks(2).all(|p| to_device(&m, p[0], p[1]).is_ok()),
            Segment::Close => true,
        });
        if fits_in_device(&m, &segments) {
            yes += 1;
            assert!(all_fit, "{m:?} {segments:?}");
            // The mapping without the checks gives the same points.
            segments.iter().for_each(|s| {
                let points: Vec<(Fixed, Fixed)> = match *s {
                    Segment::Move(x, y) | Segment::Line(x, y) => vec![(x, y)],
                    Segment::Curve(c) => c.chunks(2).map(|p| (p[0], p[1])).collect(),
                    Segment::Close => vec![],
                };
                points.iter().for_each(|&(x, y)| {
                    assert_eq!(
                        Ok(to_device_fitting(&m, x, y)),
                        to_device(&m, x, y).map_err(|_| ())
                    );
                });
            });
        } else {
            no += 1;
        }
    });
    assert!(yes > 1000 && no > 1000, "{yes} {no}");
}

#[test]
fn the_bounds_hold_at_the_limit_of_the_device() {
    // Points around 2^23 pixels, the largest that 1/256 pixel in i32 holds.
    use crate::font::Segment;
    let one = Fixed::ONE;
    let m = Matrix::new([one, Fixed::ZERO, Fixed::ZERO, one, Fixed::ZERO, Fixed::ZERO]);
    let edge = (1i64 << 23) << 32;
    (-(1i64 << 26)..(1 << 26)).step_by(1 << 18).for_each(|d| {
        [edge + d, -(edge + d)].iter().for_each(|&raw| {
            let x = Fixed::from_raw(raw);
            let segments = [Segment::Move(x, Fixed::ZERO)];
            if fits_in_device(&m, &segments) {
                assert!(to_device(&m, x, Fixed::ZERO).is_ok(), "{raw}");
            }
        });
    });
    // Well inside, the bounds show it.
    let x = Fixed::from_raw((1i64 << 22) << 32);
    assert!(fits_in_device(&m, &[Segment::Move(x, x)]));
}

#[test]
fn adr0088_i1_corners() {
    let corners = [(-2, -3), (2, -3), (2, 0), (-2, 0)];
    // Rotated coordinates in PDF units, before scaling.
    let rotated = [
        [(0, 3), (4, 3), (4, 0), (0, 0)],
        [(0, 0), (0, 4), (3, 4), (3, 0)],
        [(4, 0), (0, 0), (0, 3), (4, 3)],
        [(3, 4), (3, 0), (0, 0), (0, 4)],
    ];
    for (index, expected) in rotated.into_iter().enumerate() {
        let rotation = index * 90;
        for (unit, scale_numer) in [("1", 1), ("1.5", 3), ("2.5", 5)] {
            let scale_denom = if unit == "1" { 72 } else { 144 };
            let pdf = page_geometry_with_media(
                "-5 -6 8 9",
                &format!("/Rotate {rotation}"),
                &format!("/CropBox [-2 -3 2 0] /UserUnit {unit}"),
                "-8 -8 16 16 re f",
            );
            let doc = Document::parse(&pdf).unwrap();
            let pages = doc
                .pages_with_box(NonZeroUsize::MIN, PageBox::Crop)
                .unwrap();
            let session = Session::from_pages(&doc, &pages, 113);
            session.check_with(&mut Workspace::default(), 0).unwrap();
            let (canvas, geometry) = session.render_geometry_v1(0).unwrap();
            assert_eq!(canvas, session.render(0).unwrap());
            assert_eq!(
                (geometry.width, geometry.height),
                (canvas.width, canvas.height)
            );
            assert_eq!(geometry.bounds, ["-2", "-3", "2", "0"].map(n));
            assert_eq!(geometry.user_unit, n(unit));
            assert_eq!(geometry.rotate, rotation as u16);
            assert_eq!(geometry.dpi, 113);
            assert_eq!(geometry.page, 1);
            assert_eq!(
                geometry.pdf_sha256,
                crate::crypto::sha256(&pdf)
                    .iter()
                    .map(|byte| format!("{byte:02x}"))
                    .collect::<String>()
            );

            let [a, b, c, d, e, f] = geometry.matrix().map(|v| v.parse::<i128>().unwrap());
            for ((x, y), (u, v)) in corners.into_iter().zip(expected) {
                let actual = [a * x + c * y + e, b * x + d * y + f];
                for (raw, points) in actual.into_iter().zip([u, v]) {
                    let error = (raw * scale_denom - ((points * 113 * scale_numer) << 32)).abs();
                    assert!(
                        error * 256 <= scale_denom << 32,
                        "{rotation}°, UserUnit {unit}"
                    );
                }
            }
        }
    }
}

#[test]
fn adr0088_i2_padding() {
    let pdf = page_geometry("", "/CropBox [14 23 16.25 25.25] /Rotate 90", "");
    let doc = Document::parse(&pdf).unwrap();
    let pages = doc
        .pages_with_box(NonZeroUsize::MIN, PageBox::Crop)
        .unwrap();
    let (canvas, geometry) = Session::from_pages(&doc, &pages, 72)
        .render_geometry_v1(0)
        .unwrap();
    assert_eq!((canvas.width, canvas.height), (3, 3));
    for (x, y, expected) in [
        ("0", "0", Some(("14", "23"))),
        ("0.5", "1.5", Some(("15.5", "23.5"))),
        ("2.25", "2.25", Some(("16.25", "25.25"))),
        ("2.250000001", "2", None),
        ("2", "2.5", None),
        ("-0.000000001", "0", None),
    ] {
        assert_eq!(
            geometry.pixel_to_pdf(n(x), n(y)).unwrap(),
            expected.map(|(x, y)| (n(x), n(y)))
        );
    }
}

#[test]
fn adr0088_i2_inverse_rounds_ties_to_even() {
    let pdf = page_geometry("", "/UserUnit 2", "");
    let doc = Document::parse(&pdf).unwrap();
    let (_, geometry) = Session::new(&doc, 72)
        .unwrap()
        .render_geometry_v1(0)
        .unwrap();
    assert_eq!(
        geometry
            .pixel_to_pdf(Fixed::from_raw(1), Fixed::ZERO)
            .unwrap(),
        Some((n("10"), n("30")))
    );
    assert_eq!(
        geometry
            .pixel_to_pdf(Fixed::from_raw(3), Fixed::ZERO)
            .unwrap(),
        Some((Fixed::from_raw(n("10").raw() + 2), n("30")))
    );
}

#[test]
fn adr0088_i2_singular_page_matrix_is_an_error() {
    // The page still has a 1 × 1 canvas after rounding up, but the scale
    // at 1 dpi is smaller than half a unit of Q32.32.
    let pdf = page_geometry("", "/UserUnit 0.00000000023283064365386962890625", "");
    let doc = Document::parse(&pdf).unwrap();
    let session = Session::new(&doc, 1).unwrap();
    let canvas = session.render(0).unwrap();
    assert_eq!((canvas.width, canvas.height), (1, 1));
    let error = session.render_geometry_v1(0).unwrap_err();
    assert_eq!(error.message(), "singular page transformation");
}

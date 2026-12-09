//! The tests of shadings and patterns (docs/adr/0072).

use super::tests::{page_pdf, render_pdf};
use super::*;
use crate::fixed::{isqrt, round_shift};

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

fn hex(bytes: &[u8]) -> String {
    let mut s: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
    s.push('>');
    s
}

fn check(data: &[u8]) -> crate::error::Result<()> {
    let doc = Document::parse(data)?;
    let pages = doc.pages()?;
    check_page(&doc, &pages[0], 72)
}

/// A page of 40 × 40 points that draws shading object 5 with `sh`.
fn shading_page(shading: &str, extra: &[&str]) -> Vec<u8> {
    let objects = [&[shading][..], extra].concat();
    page_pdf("0 0 40 40", "/Shading << /S 5 0 R >>", "/S sh", &objects)
}

/// A number of quarters as a decimal.
fn quarters(v: i64) -> String {
    let sign = if v < 0 { "-" } else { "" };
    let v = v.unsigned_abs();
    format!("{sign}{}.{:02}", v / 4, (v % 4) * 25)
}

/// A number of tenths as a decimal.
fn tenths(v: u64) -> String {
    format!("{}.{}", v / 10, v % 10)
}

fn white(p: [u8; 3]) -> bool {
    p == [255; 3]
}

fn close(a: [u8; 3], b: [u8; 3]) -> bool {
    a.iter().zip(&b).all(|(&a, &b)| a.abs_diff(b) <= 1)
}

#[test]
fn adr0072_i2_a_type_1_function_of_the_axis_draws_a_type_2_without_extend() {
    let mut rng = Lcg(72);
    for trial in 0..6 {
        // The ends in quarters of a point, at least four points apart.
        let (x0, y0, x1, y1) = loop {
            let p = [0; 4].map(|_| 20 + rng.next(120) as i64);
            let (dx, dy) = (p[2] - p[0], p[3] - p[1]);
            if dx * dx + dy * dy >= 16 * 16 * 2 {
                break (p[0], p[1], p[2], p[3]);
            }
        };
        let c0 = [0; 3].map(|_| rng.next(10));
        let c1 = [0; 3].map(|_| rng.next(10));
        let list = |c: [u64; 3]| c.map(tenths).join(" ");
        let axial = format!(
            "<< /ShadingType 2 /ColorSpace /DeviceRGB /Coords [{} {} {} {}] \
             /Extend [false false] /Function << /FunctionType 2 /Domain [0 1] \
             /C0 [{}] /C1 [{}] /N 1 >> >>",
            quarters(x0),
            quarters(y0),
            quarters(x1),
            quarters(y1),
            list(c0),
            list(c1),
        );
        // u runs along the axis and v across it, over the whole page.
        let (dx, dy) = (x1 - x0, y1 - y0);
        let (nx, ny) = (-dy * 32, dx * 32);
        let matrix = [dx, dy, nx, ny, x0 - nx / 2, y0 - ny / 2]
            .map(quarters)
            .join(" ");
        let functions: Vec<String> = (0..3)
            .map(|i| {
                let difference = c1[i] as i64 - c0[i] as i64;
                let sign = if difference < 0 { "-" } else { "" };
                let program = format!(
                    "{{pop {sign}{} mul {} add}}",
                    tenths(difference.unsigned_abs()),
                    tenths(c0[i])
                );
                stream("/FunctionType 4 /Domain [0 1 0 1] /Range [0 1]", &program)
            })
            .collect();
        let function = format!(
            "<< /ShadingType 1 /ColorSpace /DeviceRGB /Domain [0 1 0 1] /Matrix [{matrix}] \
             /Function [6 0 R 7 0 R 8 0 R] >>"
        );
        let refs: Vec<&str> = functions.iter().map(String::as_str).collect();
        let by_axis = render_pdf(&shading_page(&axial, &[]), 72).unwrap();
        let by_function = render_pdf(&shading_page(&function, &refs), 72).unwrap();
        let mut drawn = 0;
        for y in 0..40 {
            for x in 0..40 {
                // The pixel center in quarters, relative to the start.
                let (px, py) = (4 * x + 2 - x0, 4 * (40 - y) - 2 - y0);
                let s_num = px * dx + py * dy;
                let s_den = dx * dx + dy * dy;
                let margin = s_den / 100;
                let (a, b) = (
                    by_axis.pixel(x as usize, y as usize),
                    by_function.pixel(x as usize, y as usize),
                );
                if s_num > margin && s_num < s_den - margin {
                    assert!(close(a, b), "trial {trial} pixel {x} {y}: {a:?} {b:?}");
                    drawn += 1;
                } else if s_num < -margin || s_num > s_den + margin {
                    assert!(white(a) && white(b), "trial {trial} pixel {x} {y}");
                }
            }
        }
        assert!(drawn > 0, "trial {trial}");
    }
}

fn type4(flags: u8, vertices: &[(u8, u8, [u8; 3])]) -> String {
    let data: Vec<u8> = vertices
        .iter()
        .flat_map(|&(x, y, c)| [flags, x, y, c[0], c[1], c[2]])
        .collect();
    stream(
        "/ShadingType 4 /ColorSpace /DeviceRGB /BitsPerCoordinate 8 /BitsPerComponent 8 \
         /BitsPerFlag 8 /Decode [0 255 0 255 0 1 0 1 0 1] /Filter /ASCIIHexDecode",
        &hex(&data),
    )
}

#[test]
fn adr0072_i3_a_triangle_of_one_color_is_that_color() {
    let color = [200, 100, 50];
    let shading = type4(0, &[(3, 4, color), (36, 10, color), (12, 37, color)]);
    let canvas = render_pdf(&shading_page(&shading, &[]), 72).unwrap();
    let painted: Vec<[u8; 3]> = canvas
        .pixels
        .as_chunks::<3>()
        .0
        .iter()
        .copied()
        .filter(|&p| !white(p))
        .collect();
    assert!(painted.len() > 400, "{}", painted.len());
    assert!(painted.iter().all(|&p| p == color));

    // Through a function of the parameter.
    let data: Vec<u8> = [(3u8, 4u8), (36, 10), (12, 37)]
        .iter()
        .flat_map(|&(x, y)| [0, x, y, 128])
        .collect();
    let shading = stream(
        "/ShadingType 4 /ColorSpace /DeviceRGB /BitsPerCoordinate 8 /BitsPerComponent 8 \
         /BitsPerFlag 8 /Decode [0 255 0 255 0 1] /Function << /FunctionType 2 /Domain [0 1] \
         /C0 [0 0 0] /C1 [1 .5 .25] /N 1 >> /Filter /ASCIIHexDecode",
        &hex(&data),
    );
    let canvas = render_pdf(&shading_page(&shading, &[]), 72).unwrap();
    let painted: Vec<[u8; 3]> = canvas
        .pixels
        .as_chunks::<3>()
        .0
        .iter()
        .copied()
        .filter(|&p| !white(p))
        .collect();
    assert!(painted.len() > 400);
    let first = painted[0];
    assert!(painted.iter().all(|&p| p == first), "{first:?}");
    assert!(close(first, [128, 64, 32]), "{first:?}");
}

/// The 12 points of a flat patch from `(lo, lo)` to `(hi, hi)` in the
/// order of a type 6 patch of flag 0, whose control points trisect the
/// edges.
fn flat_patch(lo: u8, hi: u8) -> [(u8, u8); 12] {
    let third = (hi - lo) / 3;
    let at = |i: u8, j: u8| (lo + i * third, lo + j * third);
    [
        at(0, 0),
        at(0, 1),
        at(0, 2),
        at(0, 3),
        at(1, 3),
        at(2, 3),
        at(3, 3),
        at(3, 2),
        at(3, 1),
        at(3, 0),
        at(2, 0),
        at(1, 0),
    ]
}

fn patch_mesh(kind: u8, points: &[(u8, u8)], colors: &[[u8; 3]; 4]) -> String {
    let data: Vec<u8> = std::iter::once(0)
        .chain(points.iter().flat_map(|&(x, y)| [x, y]))
        .chain(colors.iter().flatten().copied())
        .collect();
    stream(
        &format!(
            "/ShadingType {kind} /ColorSpace /DeviceRGB /BitsPerCoordinate 8 \
             /BitsPerComponent 8 /BitsPerFlag 8 /Decode [0 255 0 255 0 1 0 1 0 1] \
             /Filter /ASCIIHexDecode"
        ),
        &hex(&data),
    )
}

#[test]
fn adr0072_i4_a_flat_patch_covers_what_two_triangles_of_its_corners_cover() {
    let color = [40, 80, 120];
    let patch = patch_mesh(6, &flat_patch(4, 34), &[color; 4]);
    let triangles = type4(
        0,
        &[
            (4, 4, color),
            (34, 4, color),
            (34, 34, color),
            (4, 4, color),
            (34, 34, color),
            (4, 34, color),
        ],
    );
    let by_patch = render_pdf(&shading_page(&patch, &[]), 72).unwrap();
    let by_triangles = render_pdf(&shading_page(&triangles, &[]), 72).unwrap();
    assert!(!white(by_patch.pixel(20, 20)));
    assert_eq!(by_patch, by_triangles);

    // With four colors, the same pixels are painted.
    let colors = [[10, 20, 30], [200, 20, 30], [10, 200, 30], [10, 20, 200]];
    let painted = |canvas: &Canvas| -> Vec<bool> {
        canvas
            .pixels
            .as_chunks::<3>()
            .0
            .iter()
            .map(|&p| !white(p))
            .collect()
    };
    let by_patch = render_pdf(
        &shading_page(&patch_mesh(6, &flat_patch(4, 34), &colors), &[]),
        72,
    )
    .unwrap();
    assert_eq!(painted(&by_patch), painted(&by_triangles));
}

#[test]
fn adr0072_i8_a_lattice_and_a_tensor_patch_draw_as_free_triangles_and_coons_patches() {
    let v = [
        (5u8, 6u8, [10u8, 20u8, 200u8]),
        (33, 4, [200, 30, 40]),
        (7, 35, [20, 220, 60]),
        (36, 31, [120, 120, 10]),
    ];
    let data: Vec<u8> = v
        .iter()
        .flat_map(|&(x, y, c)| [x, y, c[0], c[1], c[2]])
        .collect();
    let lattice = stream(
        "/ShadingType 5 /ColorSpace /DeviceRGB /BitsPerCoordinate 8 /BitsPerComponent 8 \
         /VerticesPerRow 2 /Decode [0 255 0 255 0 1 0 1 0 1] /Filter /ASCIIHexDecode",
        &hex(&data),
    );
    // The lattice splits its cell into (V00 V01 V10) and (V01 V11 V10).
    let triangles = type4(0, &[v[0], v[1], v[2], v[1], v[3], v[2]]);
    let by_lattice = render_pdf(&shading_page(&lattice, &[]), 72).unwrap();
    let by_triangles = render_pdf(&shading_page(&triangles, &[]), 72).unwrap();
    assert!(!white(by_lattice.pixel(20, 20)));
    assert_eq!(by_lattice, by_triangles);

    // The interior points of a flat patch, as a type 6 patch implies them.
    let colors = [[10, 20, 30], [200, 20, 30], [10, 200, 30], [10, 20, 200]];
    let boundary = flat_patch(3, 36);
    let interior = [(14, 14), (14, 25), (25, 25), (25, 14)];
    let tensor: Vec<(u8, u8)> = boundary.iter().chain(&interior).copied().collect();
    let coons = render_pdf(&shading_page(&patch_mesh(6, &boundary, &colors), &[]), 72).unwrap();
    let by_tensor = render_pdf(&shading_page(&patch_mesh(7, &tensor, &colors), &[]), 72).unwrap();
    assert!(!white(coons.pixel(20, 20)));
    assert_eq!(coons, by_tensor);
}

#[test]
fn adr0072_i7_two_circles_take_the_larger_s_as_rationals_give_it() {
    // Circles in quarters: (48, 80) of radius 12 and (104, 88) of radius 40.
    let (cx0, cy0, r0, cx1, cy1, r1) = (48i128, 80i128, 12i128, 104i128, 88i128, 40i128);
    let shading = format!(
        "<< /ShadingType 3 /ColorSpace /DeviceRGB /Coords [{} {} {} {} {} {}] \
         /Extend [true false] /Function << /FunctionType 2 /Domain [0 1] \
         /C0 [.1 .2 .8] /C1 [.9 .6 .2] /N 1 >> >>",
        quarters(cx0 as i64),
        quarters(cy0 as i64),
        quarters(r0 as i64),
        quarters(cx1 as i64),
        quarters(cy1 as i64),
        quarters(r1 as i64),
    );
    let canvas = render_pdf(&shading_page(&shading, &[]), 72).unwrap();
    let (cdx, cdy, dr) = (cx1 - cx0, cy1 - cy0, r1 - r0);
    let a = cdx * cdx + cdy * cdy - dr * dr;
    let (mut drawn, mut empty) = (0, 0);
    for y in 0..40 {
        for x in 0..40 {
            let (px, py) = (4 * x as i128 + 2 - cx0, 4 * (40 - y as i128) - 2 - cy0);
            let b = px * cdx + py * cdy + r0 * dr;
            let c = px * px + py * py - r0 * r0;
            let disc = b * b - a * c;
            let pixel = canvas.pixel(x, y);
            if disc < 0 {
                assert!(white(pixel), "pixel {x} {y}");
                empty += 1;
                continue;
            }
            // The roots in units of 2^-20, the larger first.
            let root = isqrt((disc as u128) << 40) as i128;
            let roots = if a > 0 {
                [(b << 20) + root, (b << 20) - root]
            } else {
                [(b << 20) - root, (b << 20) + root]
            }
            .map(|n| n / a);
            let one = 1i128 << 20;
            let valid = |s: i128| s <= one && (r0 << 20) + s * dr >= 0;
            let near =
                |s: i128| (s - one).abs() < one / 50 || ((r0 << 20) + s * dr).abs() < one / 4;
            if roots.iter().any(|&s| near(s)) || disc < a * 4 {
                continue;
            }
            match roots.into_iter().find(|&s| valid(s)) {
                Some(s) => {
                    let s = s.clamp(0, one);
                    let expected = [(1, 9), (2, 6), (8, 2)].map(|(lo, hi): (i128, i128)| {
                        // (lo + s (hi − lo)) / 10 × 255
                        round_shift((lo * one + s * (hi - lo)) * 255 / 10, 20) as u8
                    });
                    assert!(
                        close(pixel, expected),
                        "pixel {x} {y}: {pixel:?} {expected:?}"
                    );
                    drawn += 1;
                }
                None => {
                    assert!(white(pixel), "pixel {x} {y}");
                    empty += 1;
                }
            }
        }
    }
    assert!(drawn > 100 && empty > 10, "{drawn} {empty}");
}

#[test]
fn adr0072_i9_too_many_vertices_are_too_complex() {
    // 2^20 + 1 vertices of three bits: two coordinates and a parameter.
    let vertices = (1usize << 20) + 1;
    let bytes = (vertices * 3).div_ceil(8);
    let shading = stream(
        "/ShadingType 5 /ColorSpace /DeviceGray /BitsPerCoordinate 1 /BitsPerComponent 1 \
         /VerticesPerRow 2 /Decode [0 1 0 1 0 1] /Function << /FunctionType 2 /Domain [0 1] \
         /C0 [0] /C1 [1] /N 1 >> /Filter /ASCIIHexDecode",
        &hex(&vec![0; bytes]),
    );
    let error = check(&shading_page(&shading, &[])).unwrap_err();
    assert!(error.message().contains("shading too complex"), "{error}");

    let fewer = stream(
        "/ShadingType 5 /ColorSpace /DeviceGray /BitsPerCoordinate 1 /BitsPerComponent 1 \
         /VerticesPerRow 2 /Decode [0 1 0 1 0 1] /Function << /FunctionType 2 /Domain [0 1] \
         /C0 [0] /C1 [1] /N 1 >> /Filter /ASCIIHexDecode",
        &hex(&vec![0; 4096]),
    );
    check(&shading_page(&fewer, &[])).unwrap();
}

/// A page of 60 × 60 points whose resources have the patterns from object
/// 5 on, `P1`, `P2` and so on, and the color space `CS0`, `[/Pattern
/// /DeviceRGB]`.
fn pattern_page(content: &str, patterns: &[String]) -> Vec<u8> {
    let names: String = (0..patterns.len())
        .map(|i| format!("/P{} {} 0 R ", i + 1, i + 5))
        .collect();
    let refs: Vec<&str> = patterns.iter().map(String::as_str).collect();
    page_pdf(
        "0 0 60 60",
        &format!("/Pattern << {names}>> /ColorSpace << /CS0 [/Pattern /DeviceRGB] >>"),
        content,
        &refs,
    )
}

fn tiling(paint: u8, bbox: &str, steps: (&str, &str), matrix: &str, content: &str) -> String {
    stream(
        &format!(
            "/PatternType 1 /PaintType {paint} /TilingType 1 /BBox [{bbox}] /XStep {} \
             /YStep {} /Matrix [{matrix}] /Resources << >>",
            steps.0, steps.1
        ),
        content,
    )
}

fn set_limits(pixels: usize, cells: usize) {
    super::pattern::LIMITS.with(|l| l.set((pixels, cells)));
}

fn reset_limits() {
    set_limits(super::pattern::MAX_CELL_PIXELS, super::pattern::MAX_CELLS);
}

#[test]
fn adr0072_i5_cells_are_the_first_cell_moved_by_rounded_device_offsets() {
    let mut rng = Lcg(5);
    for trial in 0..6 {
        let scale = |rng: &mut Lcg| quarters(4 + rng.next(4) as i64);
        let shear = |rng: &mut Lcg| quarters(rng.next(2) as i64 - 1).replace("-0.25", "-.2");
        let (a, d) = (scale(&mut rng), scale(&mut rng));
        let (b, c) = (shear(&mut rng), shear(&mut rng));
        let (e, f) = (quarters(rng.next(40) as i64), quarters(rng.next(40) as i64));
        let matrix = format!("{a} {b} {c} {d} {e} {f}");
        // A box of 3 × 2 units with a fractional rectangle inside, and
        // steps that leave gaps of more than two pixels between the cells.
        let x_step = if trial == 0 {
            "6".to_string()
        } else {
            quarters(22 + rng.next(8) as i64)
        };
        let y_step = quarters(18 + rng.next(8) as i64);
        let cell = "0 0 1 rg .3 .2 2.45 1.55 re f";
        let pattern = tiling(1, "0 0 3 2", (&x_step, &y_step), &matrix, cell);
        let fill = "/Pattern cs /P1 scn 0 0 60 60 re f";

        // The device offset of each cell, rounded to the nearest pixel
        // with ties to even, from the matrix of the pattern on the page.
        let number = |s: &str| Fixed::parse(s.as_bytes()).unwrap();
        let m = Matrix::new([&a, &b, &c, &d, &e, &f].map(|s| number(s)))
            .concat(&Matrix::new(
                [1, 0, 0, -1, 0, 60].map(|v| Fixed::from_int(v).unwrap()),
            ))
            .unwrap();
        let (xs, ys) = (
            i128::from(number(&x_step).raw()),
            i128::from(number(&y_step).raw()),
        );
        let mut expected = String::new();
        for l in -12i128..12 {
            for k in -12i128..12 {
                let raw = |p: Fixed, q: Fixed| {
                    round_shift(
                        k * xs * i128::from(p.raw()) + l * ys * i128::from(q.raw()),
                        64,
                    )
                };
                let (ox, oy) = (raw(m.a, m.c), raw(m.b, m.d));
                expected += &format!(
                    "q 1 0 0 1 {ox} {} cm {matrix} cm 0 0 3 2 re W n {cell} Q ",
                    -oy
                );
            }
        }
        let wanted = render_pdf(&page_pdf("0 0 60 60", "", &expected, &[]), 72).unwrap();
        let page = pattern_page(fill, std::slice::from_ref(&pattern));
        let tiled = render_pdf(&page, 72).unwrap();
        assert_eq!(tiled, wanted, "trial {trial}");
        // Without laying the cells, and without the image of the cell.
        set_limits(super::pattern::MAX_CELL_PIXELS, 1);
        let by_pixel = render_pdf(&page, 72);
        set_limits(16, super::pattern::MAX_CELLS);
        let by_window = render_pdf(&page, 72);
        reset_limits();
        assert_eq!(by_pixel.unwrap(), wanted, "trial {trial}");
        assert_eq!(by_window.unwrap(), wanted, "trial {trial}");
    }
}

#[test]
fn adr0072_i5_an_integral_step_gives_every_cell_the_same_pixels() {
    let pattern = tiling(
        1,
        "0 0 4 4",
        ("5", "5"),
        "1 0 0 1 .3 .6",
        "1 0 0 rg .5 .5 2.2 2.7 re f",
    );
    let canvas = render_pdf(
        &pattern_page("/Pattern cs /P1 scn 0 0 60 60 re f", &[pattern]),
        72,
    )
    .unwrap();
    let block = |x0: usize, y0: usize| -> Vec<[u8; 3]> {
        (0..5)
            .flat_map(|y| (0..5).map(move |x| (x, y)))
            .map(|(x, y)| canvas.pixel(x0 + x, y0 + y))
            .collect()
    };
    let first = block(10, 10);
    assert!(first.iter().any(|&p| p != [255; 3]));
    for (x, y) in [(15, 10), (10, 15), (35, 40), (50, 5)] {
        assert_eq!(block(x, y), first, "cell at {x} {y}");
    }
}

#[test]
fn adr0072_i6_an_uncolored_pattern_takes_only_its_base_color() {
    let cell = "0 1 0 rg q .7 .2 -.2 .7 1.3 .4 cm 0 0 3 3 re f Q 2.5 2.5 m 3.6 3 l 2.8 3.9 l f";
    let pattern = tiling(2, "0 0 4 4", ("4.5", "4.25"), "1.5 .25 0 1.25 .3 .7", cell);
    let draw = |color: &str| {
        render_pdf(
            &pattern_page(
                &format!("/CS0 cs {color} /P1 scn 0 0 60 60 re f"),
                std::slice::from_ref(&pattern),
            ),
            72,
        )
        .unwrap()
    };
    let (red, blue) = (draw("1 0 0"), draw("0 0 1"));
    let mut partial = 0;
    for y in 0..60 {
        for x in 0..60 {
            let ([r0, g0, b0], [r1, g1, b1]) = (red.pixel(x, y), blue.pixel(x, y));
            assert_eq!((r0, b1), (255, 255), "pixel {x} {y}");
            assert_eq!((g0, b0), (r1, g1), "pixel {x} {y}");
            partial += usize::from(g0 != 0 && g0 != 255);
        }
    }
    assert!(partial > 0);
    assert!((0..60 * 60).any(|i| red.pixel(i % 60, i / 60) == [255, 0, 0]));
}

#[test]
fn adr0072_i9_patterns_nested_nine_deep_are_an_error() {
    let nested = |depth: usize| -> Vec<String> {
        (1..=depth)
            .map(|i| {
                let content = if i < depth {
                    format!("/Pattern cs /P{} scn 0 0 1 1 re f", i + 1)
                } else {
                    "0 0 1 1 re f".to_string()
                };
                let next = if i < depth {
                    format!("/Pattern << /P{} {} 0 R >>", i + 1, i + 5)
                } else {
                    String::new()
                };
                stream(
                    &format!(
                        "/PatternType 1 /PaintType 1 /TilingType 1 /BBox [0 0 1 1] /XStep 1 \
                         /YStep 1 /Resources << {next} >>"
                    ),
                    &content,
                )
            })
            .collect()
    };
    let page = |depth| pattern_page("/Pattern cs /P1 scn 0 0 10 10 re f", &nested(depth));
    let error = check(&page(9)).unwrap_err();
    assert!(
        error.message().contains("patterns nested too deeply"),
        "{error}"
    );
    check(&page(8)).unwrap();
    render_pdf(&page(8), 72).unwrap();
}

#[test]
fn adr0072_a1_a_shading_pattern_paints_its_background_and_the_shading_in_the_fill() {
    let pattern = "<< /PatternType 2 /Matrix [1 0 0 1 10 0] /Shading << /ShadingType 2 \
                   /ColorSpace /DeviceRGB /Coords [0 0 20 0] /Extend [false false] \
                   /Background [0 0 1] /Function << /FunctionType 2 /Domain [0 1] \
                   /C0 [1 0 0] /C1 [0 1 0] /N 1 >> >> >>";
    let canvas = render_pdf(
        &pattern_page("/Pattern cs /P1 scn 5 5 40 40 re f", &[pattern.to_string()]),
        72,
    )
    .unwrap();
    assert_eq!(canvas.pixel(2, 30), [255; 3]);
    assert_eq!(canvas.pixel(7, 30), [0, 0, 255]);
    assert_eq!(canvas.pixel(40, 30), [0, 0, 255]);
    let [r, g, b] = canvas.pixel(20, 30);
    assert!(r > 100 && g > 100 && b == 0, "{r} {g} {b}");
    assert_eq!(canvas.pixel(20, 20), canvas.pixel(20, 40));
    assert_eq!(canvas.pixel(50, 30), [255; 3]);
}

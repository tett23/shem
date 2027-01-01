//! The colors of an image weighted by the opacity of its samples
//! (docs/adr/0061).

use super::super::*;
use crate::fixed::Fixed;
use crate::raster::{Canvas, Scratch};

/// A xorshift generator for the random inputs.
pub(super) fn generator(seed: u64) -> impl FnMut() -> u64 {
    let mut state = seed;
    move || {
        state ^= state >> 12;
        state ^= state << 25;
        state ^= state >> 27;
        state.wrapping_mul(0x2545_f491_4f6c_dd1d)
    }
}

/// `n / d` rounded to the nearest, ties to even.
fn round_even(n: u128, d: u128) -> u128 {
    let (q, r) = (n / d, n % d);
    q + u128::from(2 * r > d || (2 * r == d && q % 2 == 1))
}

/// The bilinear weights of docs/adr/0027 at `(fx, fy)`: `w00`, `w10`,
/// `w01`, `w11`, whose sum is 2^32.
fn weights(fx: i128, fy: i128) -> [u128; 4] {
    let (fx, fy) = (fx as u128, fy as u128);
    let (gx, gy) = ((1 << 16) - fx, (1 << 16) - fy);
    [gx * gy, fx * gy, gx * fy, fx * fy]
}

/// The four samples around `(u, v)`, clamped to the edges, in the order
/// of [`weights`], and the fractions `(fx, fy)`.
fn four(u: i128, v: i128, width: usize, height: usize) -> ([(usize, usize); 4], i128, i128) {
    let floor = |c: i128| (c - (1 << 15)).div_euclid(1 << 16);
    let fraction = |c: i128| (c - (1 << 15)).rem_euclid(1 << 16);
    let clamp = |i: i128, n: usize| i.clamp(0, n as i128 - 1) as usize;
    let (i, j) = (floor(u), floor(v));
    let (i0, i1, j0, j1) = (
        clamp(i, width),
        clamp(i + 1, width),
        clamp(j, height),
        clamp(j + 1, height),
    );
    (
        [(i0, j0), (i1, j0), (i0, j1), (i1, j1)],
        fraction(u),
        fraction(v),
    )
}

/// The interpolation of docs/adr/0027 of one value per sample.
fn reference_bilinear(values: [u8; 4], fx: i128, fy: i128) -> u8 {
    let sum: u128 = weights(fx, fy)
        .iter()
        .zip(values)
        .map(|(w, s)| w * u128::from(s))
        .sum();
    round_even(sum, 1 << 32) as u8
}

/// The RGB of docs/adr/0027 at `(u, v)`: every component interpolated
/// alone, the opacity not looked at (the `sample` before docs/adr/0061).
fn reference_color(picture: &Picture, u: i128, v: i128) -> [u8; 3] {
    let (corners, fx, fy) = four(u, v, picture.width, picture.height);
    std::array::from_fn(|k| {
        reference_bilinear(
            corners.map(|(i, j)| picture.rgb[(j * picture.width + i) * 3 + k]),
            fx,
            fy,
        )
    })
}

/// `N` and `D` of docs/adr/0061 at `(u, v)` with the opacities `alpha`.
fn sums(picture: &Picture, alpha: &[u8], u: i128, v: i128) -> ([u128; 3], u128) {
    let (corners, fx, fy) = four(u, v, picture.width, picture.height);
    let w = weights(fx, fy);
    let a = corners.map(|(i, j)| u128::from(alpha[j * picture.width + i]));
    let d = (0..4).map(|n| w[n] * a[n]).sum();
    let numerators = std::array::from_fn(|k| {
        (0..4)
            .map(|n| {
                let (i, j) = corners[n];
                w[n] * a[n] * u128::from(picture.rgb[(j * picture.width + i) * 3 + k])
            })
            .sum()
    });
    (numerators, d)
}

/// The value of the mask at the center of the sample `(i, j)` of a
/// `width × height` image (`I7`): the point
/// `((2i + 1) MW / (2W), (2j + 1) MH / (2H))` truncated to 2^−16 sample,
/// interpolated as in docs/adr/0027.
fn reference_opacity(mask: &Mask, width: usize, height: usize, i: usize, j: usize) -> u8 {
    let point = |k: usize, m: usize, n: usize| (((2 * k + 1) * m) << 16) as i128 / (2 * n) as i128;
    let (u, v) = (point(i, mask.width, width), point(j, mask.height, height));
    let (corners, fx, fy) = four(u, v, mask.width, mask.height);
    reference_bilinear(corners.map(|(i, j)| mask.alpha[j * mask.width + i]), fx, fy)
}

/// The opacities of every sample by [`reference_opacity`], or the mask
/// itself when it has the size of the image.
fn reference_opacities(picture: &Picture) -> Vec<u8> {
    let Some(mask) = &picture.mask else {
        return vec![255; picture.width * picture.height];
    };
    (0..picture.height)
        .flat_map(|j| (0..picture.width).map(move |i| (i, j)))
        .map(|(i, j)| {
            if (mask.width, mask.height) == (picture.width, picture.height) {
                mask.alpha[j * mask.width + i]
            } else {
                reference_opacity(mask, picture.width, picture.height, i, j)
            }
        })
        .collect()
}

fn mask(width: usize, height: usize, alpha: Vec<u8>) -> Mask {
    Mask {
        width,
        height,
        alpha,
    }
}

fn matrix(raw: [i64; 6]) -> Matrix {
    Matrix::new(raw.map(Fixed::from_raw))
}

fn pixels(v: i64) -> i64 {
    v << 32
}

/// The unit square of image space under `ctm`, and its mapping, or `None`
/// when nothing is drawn.
fn placed(picture: &Picture, ctm: &Matrix) -> Option<(Path, Mapping)> {
    let mask = picture.mask.as_ref().map(|m| (m.width, m.height));
    let mapping = Mapping::new(ctm, picture.width, picture.height, mask).ok()??;
    let corners = [(0, 0), (1, 0), (1, 1), (0, 1)]
        .iter()
        .map(|&(x, y)| {
            let at = |v| Fixed::from_int(v).unwrap();
            crate::render::to_device(ctm, at(x), at(y))
        })
        .collect::<Result<Vec<_>>>()
        .ok()?;
    let mut path = Path::new();
    path.move_to(corners[0]);
    corners[1..].iter().for_each(|&c| path.line_to(c));
    path.close();
    Some((path, mapping))
}

/// `picture` drawn under `ctm` on a white `width × height` canvas.
fn render(picture: &Picture, ctm: &Matrix, width: usize, height: usize) -> Canvas {
    let mut canvas = Canvas::new(width, height);
    if let Some((path, mapping)) = placed(picture, ctm) {
        draw(
            &mut canvas,
            None,
            &path,
            &mapping,
            picture,
            None,
            &mut Scratch::default(),
        );
    }
    canvas
}

/// The pixels of docs/adr/0027: the opacity `coverage × mask`, and the
/// color of [`reference_color`], composited.
fn reference_render(picture: &Picture, ctm: &Matrix, width: usize, height: usize) -> Canvas {
    let mut canvas = Canvas::new(width, height);
    let Some((path, mapping)) = placed(picture, ctm) else {
        return canvas;
    };
    let pixels = &mut canvas.pixels;
    visit_rows(
        &path,
        FillRule::NonZero,
        width,
        height,
        &mut Scratch::default(),
        |y, x0, alphas| {
            alphas.iter().enumerate().for_each(|(n, &coverage)| {
                let x = x0 + n;
                let opacity = match (&picture.mask, mapping.mask) {
                    (Some(m), Some((mu, mv))) => {
                        let (corners, fx, fy) =
                            four(mu.at(x, y).units(), mv.at(x, y).units(), m.width, m.height);
                        let value = reference_bilinear(
                            corners.map(|(i, j)| m.alpha[j * m.width + i]),
                            fx,
                            fy,
                        );
                        mul_alpha(coverage, value)
                    }
                    _ => coverage,
                };
                if opacity > 0 {
                    let rgb = reference_color(
                        picture,
                        mapping.u.at(x, y).units(),
                        mapping.v.at(x, y).units(),
                    );
                    let p = &mut pixels[(y * width + x) * 3..][..3];
                    (0..3).for_each(|k| {
                        p[k] = if opacity == 255 {
                            rgb[k]
                        } else {
                            composite(rgb[k], opacity, p[k])
                        }
                    });
                }
            });
        },
    );
    canvas
}

/// A random CTM that puts the unit square, magnified, minified or turned,
/// around the center of a 64 × 64 canvas.
fn random_ctm(next: &mut impl FnMut() -> u64) -> Matrix {
    let reach = [1i64, 4, 16, 48][(next() % 4) as usize];
    let mut entry = || (next() % (2 * pixels(reach) as u64)) as i64 - pixels(reach);
    let [a, b, c, d] = [entry(), entry(), entry(), entry()];
    matrix([
        a,
        b,
        c,
        d,
        pixels(32) - (a + c) / 2,
        pixels(32) - (b + d) / 2,
    ])
}

/// A random image of 1 × 1 to 8 × 8 samples.
fn random_picture(next: &mut impl FnMut() -> u64) -> (usize, usize, Vec<u8>) {
    let width = 1 + (next() % 8) as usize;
    let height = 1 + (next() % 8) as usize;
    let rgb = (0..width * height * 3).map(|_| next() as u8).collect();
    (width, height, rgb)
}

/// Random opacities, with many 0 and 255.
fn random_alpha(next: &mut impl FnMut() -> u64, n: usize) -> Vec<u8> {
    (0..n)
        .map(|_| match next() % 4 {
            0 | 1 => 0,
            2 => 255,
            _ => next() as u8,
        })
        .collect()
}

/// A random size of a mask other than `width × height`: twice, three
/// times, half, or any.
fn random_mask_size(next: &mut impl FnMut() -> u64, width: usize, height: usize) -> (usize, usize) {
    loop {
        let size = match next() % 4 {
            0 => (2 * width, 2 * height),
            1 => (3 * width, 3 * height),
            2 => (width.div_ceil(2), height.div_ceil(2)),
            _ => (1 + (next() % 16) as usize, 1 + (next() % 16) as usize),
        };
        if size != (width, height) {
            return size;
        }
    }
}

/// A random point in 2^−16 sample units, within and beyond the edges.
fn random_point(next: &mut impl FnMut() -> u64, n: usize) -> i128 {
    (next() % (((n as u64) + 2) << 16)) as i128 - (1 << 16)
}

/// Random images with masks of their size and of other sizes, for `I1`
/// and `I4`.
fn random_pictures(seed: u64, count: usize) -> Vec<Picture> {
    let mut next = generator(seed);
    (0..count)
        .map(|n| {
            let (width, height, rgb) = random_picture(&mut next);
            let (mw, mh) = if n % 2 == 0 {
                (width, height)
            } else {
                random_mask_size(&mut next, width, height)
            };
            let alpha = random_alpha(&mut next, mw * mh);
            Picture::new(width, height, rgb, Some(mask(mw, mh, alpha)))
        })
        .collect()
}

/// `picture` with the RGB of the samples whose opacity is 0 replaced.
fn recolored(picture: &Picture, alpha: &[u8], next: &mut impl FnMut() -> u64) -> Picture {
    let mut other = picture.clone();
    alpha
        .iter()
        .enumerate()
        .filter(|(_, a)| **a == 0)
        .for_each(|(n, _)| {
            (0..3).for_each(|k| other.rgb[n * 3 + k] = next() as u8);
        });
    other
}

#[test]
fn adr0061_i1_the_rgb_of_transparent_samples_changes_no_pixel() {
    let mut next = generator(0x0061_0001);
    random_pictures(0x0061_0101, 400)
        .iter()
        .for_each(|picture| {
            let alpha = reference_opacities(picture);
            let other = recolored(picture, &alpha, &mut next);
            let m = picture.mask.as_ref().unwrap();
            if (m.width, m.height) == (picture.width, picture.height) {
                (0..4).for_each(|_| {
                    let ctm = random_ctm(&mut next);
                    assert_eq!(
                        render(picture, &ctm, 64, 64),
                        render(&other, &ctm, 64, 64),
                        "{picture:?} {ctm:?}"
                    );
                });
            } else {
                (0..200).for_each(|_| {
                    let u = random_point(&mut next, picture.width);
                    let v = random_point(&mut next, picture.height);
                    if sums(picture, &alpha, u, v).1 > 0 {
                        assert_eq!(
                            sample(picture, picture.opacities(), u, v),
                            sample(&other, other.opacities(), u, v),
                            "{picture:?} ({u}, {v})"
                        );
                    }
                });
            }
        });
    // A 2 × 2 image with a transparent sample, minified to one pixel and
    // magnified a hundred times.
    let picture = Picture::new(
        2,
        2,
        vec![200, 0, 0, 0, 200, 0, 0, 0, 200, 9, 9, 9],
        Some(mask(2, 2, vec![255, 255, 255, 0])),
    );
    let other = recolored(&picture, &[255, 255, 255, 0], &mut next);
    [
        (matrix([pixels(1), 0, 0, -pixels(1), 0, pixels(1)]), 1),
        (
            matrix([pixels(200), 0, 0, -pixels(200), 0, pixels(200)]),
            200,
        ),
    ]
    .iter()
    .for_each(|(ctm, n)| {
        assert_eq!(render(&picture, ctm, *n, *n), render(&other, ctm, *n, *n));
    });
}

#[test]
fn adr0061_i2_without_transparency_the_pixels_are_those_of_adr0027() {
    let mut next = generator(0x0061_0002);
    (0..300).for_each(|n| {
        let (width, height, rgb) = random_picture(&mut next);
        let mask = match n % 3 {
            0 => None,
            1 => Some(mask(width, height, vec![255; width * height])),
            _ => {
                let (mw, mh) = random_mask_size(&mut next, width, height);
                Some(mask(mw, mh, vec![255; mw * mh]))
            }
        };
        let picture = Picture::new(width, height, rgb, mask);
        (0..3).for_each(|_| {
            let ctm = random_ctm(&mut next);
            assert_eq!(
                render(&picture, &ctm, 64, 64),
                reference_render(&picture, &ctm, 64, 64),
                "{picture:?} {ctm:?}"
            );
        });
    });
}

#[test]
fn adr0061_i3_an_image_of_one_color_is_drawn_as_in_adr0027() {
    let mut next = generator(0x0061_0003);
    (0..300).for_each(|_| {
        let (width, height, _) = random_picture(&mut next);
        let color = [next() as u8, next() as u8, next() as u8];
        let rgb = color.repeat(width * height);
        let alpha = random_alpha(&mut next, width * height);
        let picture = Picture::new(width, height, rgb, Some(mask(width, height, alpha)));
        (0..3).for_each(|_| {
            let ctm = random_ctm(&mut next);
            assert_eq!(
                render(&picture, &ctm, 64, 64),
                reference_render(&picture, &ctm, 64, 64),
                "{picture:?} {ctm:?}"
            );
        });
    });
    // A 1 × 1 image with a mask of 128 or 255: the color of the sample,
    // with the opacity of the mask.
    [128u8, 255].iter().for_each(|&a| {
        let picture = Picture::new(1, 1, vec![10, 100, 200], Some(mask(1, 1, vec![a])));
        let ctm = matrix([pixels(2), 0, 0, -pixels(2), 0, pixels(2)]);
        let expected = [10u8, 100, 200].map(|c| composite(c, a, 255)).repeat(4);
        assert_eq!(render(&picture, &ctm, 2, 2).pixels, expected, "{a}");
    });
}

#[test]
fn adr0061_i4_the_color_is_within_the_visible_samples() {
    let mut next = generator(0x0061_0004);
    random_pictures(0x0061_0104, 400)
        .iter()
        .for_each(|picture| {
            let alpha = reference_opacities(picture);
            (0..200).for_each(|_| {
                let u = random_point(&mut next, picture.width);
                let v = random_point(&mut next, picture.height);
                if sums(picture, &alpha, u, v).1 == 0 {
                    return;
                }
                let (corners, fx, fy) = four(u, v, picture.width, picture.height);
                let w = weights(fx, fy);
                let color = sample(picture, picture.opacities(), u, v);
                (0..3).for_each(|k| {
                    let visible: Vec<u8> = (0..4)
                        .filter(|&n| {
                            let (i, j) = corners[n];
                            w[n] > 0 && alpha[j * picture.width + i] > 0
                        })
                        .map(|n| {
                            let (i, j) = corners[n];
                            picture.rgb[(j * picture.width + i) * 3 + k]
                        })
                        .collect();
                    let (lo, hi) = (visible.iter().min().unwrap(), visible.iter().max().unwrap());
                    assert!(
                        (lo..=hi).contains(&&color[k]),
                        "{picture:?} ({u}, {v}) {k}: {} not in {lo}..={hi}",
                        color[k]
                    );
                });
            });
        });
}

#[test]
fn adr0061_i5_the_color_is_n_over_d_rounded_ties_to_even() {
    // At the middle of two samples of 0 and 1, both opaque: N / D = 1/2,
    // rounded to the even 0.
    let one_row = |rgb: Vec<u8>, alpha: Vec<u8>| Picture::new(2, 1, rgb, Some(mask(2, 1, alpha)));
    let tie = one_row(vec![0, 0, 0, 1, 1, 1], vec![255, 255]);
    assert_eq!(sample(&tie, tie.opacities(), 1 << 16, 1 << 15), [0, 0, 0]);
    // A sample of opacity 128 weighs 128/255 of an opaque one: 128 × 255 /
    // 383 = 85.2 → 85.
    let half = one_row(vec![0, 0, 0, 255, 255, 255], vec![255, 128]);
    assert_eq!(sample(&half, half.opacities(), 1 << 16, 1 << 15), [85; 3]);
    // fx = fy = 0 on a transparent sample, its opaque neighbour weighing 0:
    // D = 0, the color of docs/adr/0027, and nothing drawn with a mask of
    // the size of the image.
    let edge = one_row(vec![10, 20, 30, 200, 100, 50], vec![0, 255]);
    assert_eq!(
        sample(&edge, edge.opacities(), 1 << 15, 1 << 15),
        [10, 20, 30]
    );
    let ctm = matrix([pixels(2), 0, 0, -pixels(1), 0, pixels(1)]);
    assert_eq!(
        render(&edge, &ctm, 2, 1).pixels,
        [255, 255, 255, 200, 100, 50]
    );
    // A mask of zeros, and a 1 × 1 image with a mask of 0: nothing drawn;
    // the color at D = 0 is that of docs/adr/0027.
    let zeros = one_row(vec![10, 20, 30, 50, 60, 70], vec![0, 0]);
    assert_eq!(
        sample(&zeros, zeros.opacities(), 1 << 16, 1 << 15),
        [30, 40, 50]
    );
    assert_eq!(render(&zeros, &ctm, 2, 1).pixels, [255; 6]);
    let single = Picture::new(1, 1, vec![10, 20, 30], Some(mask(1, 1, vec![0])));
    assert_eq!(render(&single, &ctm, 2, 1).pixels, [255; 6]);
    // A 2 × 1 image with the 6 × 1 mask `0 0 255 255 0 0`: both opacities
    // are 0, and the pixel between the two samples, of opacity 255, has
    // D = 0 and the color of docs/adr/0027.
    let wide = Picture::new(
        2,
        1,
        vec![10, 20, 30, 50, 60, 70],
        Some(mask(6, 1, vec![0, 0, 255, 255, 0, 0])),
    );
    assert_eq!(wide.opacities(), Some([0u8, 0].as_slice()));
    let ctm = matrix([pixels(3), 0, 0, -pixels(1), 0, pixels(1)]);
    assert_eq!(
        render(&wide, &ctm, 3, 1).pixels,
        [255, 255, 255, 30, 40, 50, 255, 255, 255]
    );
    // Random inputs: N / D rounded ties to even where D > 0, the color of
    // docs/adr/0027 where D = 0.
    let mut next = generator(0x0061_0005);
    random_pictures(0x0061_0105, 400)
        .iter()
        .for_each(|picture| {
            let alpha = reference_opacities(picture);
            (0..200).for_each(|_| {
                let u = random_point(&mut next, picture.width);
                let v = random_point(&mut next, picture.height);
                let (n, d) = sums(picture, &alpha, u, v);
                let expected = if d == 0 {
                    reference_color(picture, u, v)
                } else {
                    n.map(|n| round_even(n, d) as u8)
                };
                assert_eq!(
                    sample(picture, picture.opacities(), u, v),
                    expected,
                    "{picture:?} ({u}, {v})"
                );
            });
        });
}

#[test]
fn adr0061_i6_equal_opacities_give_the_color_of_adr0027() {
    let mut next = generator(0x0061_0006);
    (0..400).for_each(|n| {
        let (width, height, rgb) = random_picture(&mut next);
        let a = if n == 0 { 1 } else { 1 + (next() % 255) as u8 };
        let picture = Picture::new(
            width,
            height,
            rgb,
            Some(mask(width, height, vec![a; width * height])),
        );
        (0..100).for_each(|_| {
            let u = random_point(&mut next, width);
            let v = random_point(&mut next, height);
            assert_eq!(
                sample(&picture, picture.opacities(), u, v),
                reference_color(&picture, u, v),
                "{picture:?} ({u}, {v})"
            );
        });
    });
}

#[test]
fn adr0061_i7_the_opacity_of_a_sample_is_the_mask_at_its_center() {
    let mut next = generator(0x0061_0007);
    (0..400).for_each(|_| {
        let (width, height, rgb) = random_picture(&mut next);
        let (mw, mh) = random_mask_size(&mut next, width, height);
        let alpha = random_alpha(&mut next, mw * mh);
        let picture = Picture::new(width, height, rgb, Some(mask(mw, mh, alpha)));
        let expected = reference_opacities(&picture);
        assert_eq!(
            picture.opacities(),
            Some(expected.as_slice()),
            "{picture:?}"
        );
        // The table is counted in the bytes of the cache.
        assert_eq!(picture.bytes(), width * height * 4 + mw * mh);
    });
    // A mask twice the size: the centers of the samples are at the
    // corners of four samples of the mask, which weigh a quarter each.
    let picture = Picture::new(
        1,
        1,
        vec![0, 0, 0],
        Some(mask(2, 2, vec![0, 100, 200, 255])),
    );
    assert_eq!(picture.opacities(), Some([139u8].as_slice()));
}

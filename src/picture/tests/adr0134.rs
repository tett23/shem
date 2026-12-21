//! Exactness tests for image decoding and sampling optimizations
//! (docs/adr/0134).

use super::super::*;
use crate::clip::{Clip, mul_alpha};
use crate::color::{Device, Rendering};
use crate::fixed::{Fixed, Matrix};
use crate::pdf::{Dict, Document, Object, Stream};
use crate::raster::{Canvas, FillRule, Path, Scratch, composite, visit_rows};

fn fixed(num: i64, den: i64) -> Fixed {
    Fixed::from_raw((num << 32) / den)
}

fn unit_quad(ctm: &Matrix) -> Path {
    let mut path = Path::new();
    let corners = [
        (Fixed::ZERO, Fixed::ZERO),
        (Fixed::ONE, Fixed::ZERO),
        (Fixed::ONE, Fixed::ONE),
        (Fixed::ZERO, Fixed::ONE),
    ];
    let p0 = crate::render::to_device(ctm, corners[0].0, corners[0].1).unwrap();
    path.move_to(p0);
    for &(x, y) in &corners[1..] {
        let p = crate::render::to_device(ctm, x, y).unwrap();
        path.line_to(p);
    }
    path.close();
    path
}

fn ref_split(c: i128) -> (i128, i128) {
    let c = c - (1 << 15);
    (c.div_euclid(1 << 16), c.rem_euclid(1 << 16))
}

fn ref_bilinear(s00: u8, s10: u8, s01: u8, s11: u8, fx: i128, fy: i128) -> u8 {
    let (fx, fy) = (fx as u64, fy as u64);
    let weigh = |a: u8, b: u8| u64::from(a) * ((1 << 16) - fx) + u64::from(b) * fx;
    let sum = weigh(s00, s10) * ((1 << 16) - fy) + weigh(s01, s11) * fy;
    let (q, r) = (sum >> 32, sum & ((1 << 32) - 1));
    let up = r > 1 << 31 || (r == 1 << 31 && q & 1 == 1);
    (q + u64::from(up)) as u8
}

fn ref_corners(
    u: i128,
    v: i128,
    width: usize,
    height: usize,
) -> (usize, usize, usize, usize, i128, i128) {
    let (i0, fx) = ref_split(u);
    let (j0, fy) = ref_split(v);
    let clamp = |i: i128, n: usize| i.clamp(0, n as i128 - 1) as usize;
    (
        clamp(i0, width),
        clamp(i0 + 1, width),
        clamp(j0, height),
        clamp(j0 + 1, height),
        fx,
        fy,
    )
}

fn ref_sample_mask(mask: &Mask, u: i128, v: i128) -> u8 {
    let (i0, i1, j0, j1, fx, fy) = ref_corners(u, v, mask.width, mask.height);
    let at = |i: usize, j: usize| mask.alpha[j * mask.width + i];
    ref_bilinear(at(i0, j0), at(i1, j0), at(i0, j1), at(i1, j1), fx, fy)
}

fn ref_sample(picture: &Picture, alpha: Option<&[u8]>, u: i128, v: i128) -> [u8; 3] {
    let (i0, i1, j0, j1, fx, fy) = ref_corners(u, v, picture.width, picture.height);
    let samples = [(i0, j0), (i1, j0), (i0, j1), (i1, j1)].map(|(i, j)| j * picture.width + i);
    let rgb = &picture.rgb;
    let plain = || {
        std::array::from_fn(|k| {
            let [p00, p10, p01, p11] = samples.map(|n| rgb[n * 3 + k]);
            ref_bilinear(p00, p10, p01, p11, fx, fy)
        })
    };
    let Some(alpha) = alpha.map(|a| samples.map(|n| u64::from(a[n]))) else {
        return plain();
    };
    if alpha == [255; 4] {
        return plain();
    }
    let (fx, fy) = (fx as u64, fy as u64);
    let (gx, gy) = ((1 << 16) - fx, (1 << 16) - fy);
    let weights = [gx * gy, fx * gy, gx * fy, fx * fy];
    let weighted: [u64; 4] = std::array::from_fn(|n| weights[n] * alpha[n]);
    let d: u64 = weighted.iter().sum();
    if d == 0 {
        return plain();
    }
    std::array::from_fn(|k| {
        let n: u64 = (0..4)
            .map(|m| weighted[m] * u64::from(rgb[samples[m] * 3 + k]))
            .sum();
        let (q, r) = (n / d, n % d);
        let up = 2 * r > d || (2 * r == d && q & 1 == 1);
        (q + u64::from(up)) as u8
    })
}

fn reference_draw(
    canvas: &mut Canvas,
    path: &Path,
    mapping: &Mapping,
    picture: &Picture,
    clip: Option<&Clip>,
    scratch: &mut Scratch,
) {
    if clip.is_some_and(Clip::is_empty) {
        return;
    }
    let (width, height) = (canvas.width, canvas.height);
    let alpha = picture.opacities();
    visit_rows(
        path,
        FillRule::NonZero,
        width,
        height,
        scratch,
        |y, x0, alphas| {
            let (range, clips) = match clip {
                None => (x0..x0 + alphas.len(), None),
                Some(c) => match c.span(y, x0, x0 + alphas.len()) {
                    Some((range, clips)) => (range, Some(clips)),
                    None => return,
                },
            };
            let alphas = &alphas[range.start - x0..range.end - x0];
            alphas.iter().enumerate().for_each(|(i, &a)| {
                let x = range.start + i;
                let mut opacity = a;
                if let (Some(mask), Some((mu, mv))) = (&picture.mask, mapping.mask) {
                    opacity = mul_alpha(
                        opacity,
                        ref_sample_mask(mask, mu.at(x, y).units(), mv.at(x, y).units()),
                    );
                }
                if let Some(clips) = clips {
                    opacity = mul_alpha(opacity, clips[i]);
                }
                if opacity > 0 {
                    let rgb = ref_sample(
                        picture,
                        alpha,
                        mapping.u.at(x, y).units(),
                        mapping.v.at(x, y).units(),
                    );
                    let p = &mut canvas.pixels[(y * width + x) * 3..][..3];
                    match opacity {
                        255 => p.copy_from_slice(&rgb),
                        a => (0..3).for_each(|k| p[k] = composite(rgb[k], a, p[k])),
                    }
                }
            });
        },
    );
}

fn make_picture(w: usize, h: usize, mask: Option<Mask>) -> Picture {
    let mut rgb = Vec::with_capacity(w * h * 3);
    for j in 0..h {
        for i in 0..w {
            rgb.push(((i * 53 + j * 97 + 11) % 256) as u8);
            rgb.push(((i * 37 + j * 71 + 43) % 256) as u8);
            rgb.push(((i * 19 + j * 113 + 79) % 256) as u8);
        }
    }
    Picture::new(w, h, rgb, mask)
}

fn make_clip(width: usize, height: usize) -> Clip {
    let mut path = Path::new();
    let pt = |x: usize, y: usize| {
        crate::render::to_device(
            &Matrix::IDENTITY,
            Fixed::from_int(x as i64).unwrap(),
            Fixed::from_int(y as i64).unwrap(),
        )
        .unwrap()
    };
    path.move_to(pt(2, 1));
    path.line_to(pt(width - 1, 3));
    path.line_to(pt(width - 2, height - 1));
    path.line_to(pt(1, height - 2));
    path.close();
    let mut clip = Clip::default();
    let mut scratch = Scratch::default();
    clip.intersect_into(None, &path, FillRule::NonZero, width, height, &mut scratch);
    clip
}

fn assert_draw_matches_reference(picture: &Picture, ctm: Matrix, clip: Option<&Clip>, label: &str) {
    let (cw, ch) = (24, 20);
    let path = unit_quad(&ctm);
    let mask_dims = picture.mask.as_ref().map(|m| (m.width, m.height));
    let Some(mapping) = Mapping::new(&ctm, picture.width, picture.height, mask_dims).unwrap()
    else {
        return;
    };
    let mut expected = Canvas::new(cw, ch);
    for (i, chunk) in expected
        .pixels
        .as_chunks_mut::<3>()
        .0
        .iter_mut()
        .enumerate()
    {
        chunk.copy_from_slice(&[
            ((i * 17) % 256) as u8,
            ((i * 31) % 256) as u8,
            ((i * 47) % 256) as u8,
        ]);
    }
    let mut actual = expected.clone();
    let mut scratch = Scratch::default();
    reference_draw(&mut expected, &path, &mapping, picture, clip, &mut scratch);
    draw(
        &mut actual,
        None,
        &path,
        &mapping,
        picture,
        clip,
        &mut scratch,
    );
    assert_eq!(actual.pixels, expected.pixels, "{label}");
}

#[test]
fn adr0134_i1_direct_copy_and_axis_aligned_exact() {
    let pic_1x1 = make_picture(1, 1, None);
    let pic_4x3 = make_picture(4, 3, None);
    let same_mask = Mask {
        width: 4,
        height: 3,
        alpha: vec![0, 64, 128, 255, 200, 100, 50, 0, 255, 180, 90, 10],
    };
    let diff_mask = Mask {
        width: 2,
        height: 5,
        alpha: vec![0, 255, 128, 64, 32, 220, 190, 15, 255, 0],
    };
    let pic_same_mask = make_picture(4, 3, Some(same_mask));
    let pic_diff_mask = make_picture(4, 3, Some(diff_mask));
    let clip = make_clip(24, 20);

    // 1x1 image (1:1 and scaled).
    assert_draw_matches_reference(
        &pic_1x1,
        Matrix::new([
            fixed(1, 1),
            Fixed::ZERO,
            Fixed::ZERO,
            fixed(-1, 1),
            fixed(5, 1),
            fixed(6, 1),
        ]),
        None,
        "1x1 1:1",
    );
    assert_draw_matches_reference(
        &pic_1x1,
        Matrix::new([
            fixed(5, 1),
            Fixed::ZERO,
            Fixed::ZERO,
            fixed(-7, 1),
            fixed(2, 1),
            fixed(10, 1),
        ]),
        None,
        "1x1 scaled",
    );

    // Direct copy: upright, X-flipped, Y-flipped, XY-flipped, and clipped outside canvas.
    let direct_cases = [
        ("upright", 4, -3, 3, 7),
        ("x_flipped", -4, -3, 7, 7),
        ("y_flipped", 4, 3, 3, 4),
        ("xy_flipped", -4, 3, 7, 4),
        ("outside_top_left", 4, -3, -2, 1),
        ("outside_bottom_right", 4, -3, 22, 21),
        ("outside_all_sides", 4, -3, -10, -10),
    ];
    for (name, a, d, e, f) in direct_cases {
        let ctm = Matrix::new([
            fixed(a, 1),
            Fixed::ZERO,
            Fixed::ZERO,
            fixed(d, 1),
            fixed(e, 1),
            fixed(f, 1),
        ]);
        assert_draw_matches_reference(&pic_4x3, ctm, None, &format!("{name} no_clip"));
        assert_draw_matches_reference(&pic_4x3, ctm, Some(&clip), &format!("{name} with_clip"));
    }

    // Fractional translation & scaling, with and without masks and clips.
    let frac_ctms = [
        (
            "frac_translate",
            Matrix::new([
                fixed(4, 1),
                Fixed::ZERO,
                Fixed::ZERO,
                fixed(-3, 1),
                fixed(5, 4),
                fixed(23, 4),
            ]),
        ),
        (
            "frac_scale",
            Matrix::new([
                fixed(17, 3),
                Fixed::ZERO,
                Fixed::ZERO,
                fixed(-13, 4),
                fixed(2, 1),
                fixed(12, 1),
            ]),
        ),
        (
            "frac_flipped",
            Matrix::new([
                fixed(-15, 2),
                Fixed::ZERO,
                Fixed::ZERO,
                fixed(11, 3),
                fixed(18, 1),
                fixed(3, 1),
            ]),
        ),
    ];
    for (name, ctm) in frac_ctms {
        assert_draw_matches_reference(&pic_4x3, ctm, None, &format!("{name} opaque"));
        assert_draw_matches_reference(&pic_same_mask, ctm, None, &format!("{name} same_mask"));
        assert_draw_matches_reference(
            &pic_diff_mask,
            ctm,
            Some(&clip),
            &format!("{name} diff_mask_clip"),
        );
    }
}

fn image_stream(entries: Vec<(&[u8], Object)>, data: Vec<u8>) -> Stream {
    let mut dict = Dict::new();
    dict.insert(b"Type".to_vec(), Object::Name(b"XObject".to_vec()));
    dict.insert(b"Subtype".to_vec(), Object::Name(b"Image".to_vec()));
    for (k, v) in entries {
        dict.insert(k.to_vec(), v);
    }
    Stream { dict, data }
}

fn empty_doc() -> Document {
    let pdf = b"%PDF-1.4\n1 0 obj << /Type /Catalog /Pages 2 0 R >> endobj\n2 0 obj << /Type /Pages /Kids [] /Count 0 >> endobj\nxref\n0 3\n0000000000 65535 f \n0000000009 00000 n \n0000000058 00000 n \ntrailer << /Size 3 /Root 1 0 R >>\nstartxref\n115\n%%EOF\n";
    Document::parse(pdf).unwrap()
}

#[test]
fn adr0134_i1_rotated_and_decode_variants_exact() {
    // Rotated and sheared CTMs.
    let pic = make_picture(
        4,
        3,
        Some(Mask {
            width: 4,
            height: 3,
            alpha: vec![0, 255, 128, 64, 255, 0, 200, 100, 50, 25, 255, 180],
        }),
    );
    let clip = make_clip(24, 20);
    let rotated = Matrix::new([
        fixed(5, 1),
        fixed(2, 1),
        fixed(-3, 1),
        fixed(6, 1),
        fixed(10, 1),
        fixed(4, 1),
    ]);
    assert_draw_matches_reference(&pic, rotated, None, "rotated");
    assert_draw_matches_reference(&pic, rotated, Some(&clip), "rotated_clip");

    // Decode variants: 1, 2, 4, 8, 16-bit DeviceGray/RGB/CMYK, Indexed, CalRGB, Decode.
    let doc = empty_doc();

    // 8-bit DeviceRGB with Decode [1 0 0 1 0.25 0.75]
    let rgb_stream = image_stream(
        vec![
            (b"Width", Object::Int(2)),
            (b"Height", Object::Int(1)),
            (b"ColorSpace", Object::Name(b"DeviceRGB".to_vec())),
            (b"BitsPerComponent", Object::Int(8)),
            (
                b"Decode",
                Object::Array(vec![
                    Object::Int(1),
                    Object::Int(0),
                    Object::Int(0),
                    Object::Int(1),
                    Object::Real(fixed(1, 4)),
                    Object::Real(fixed(3, 4)),
                ]),
            ),
        ],
        vec![0, 128, 255, 255, 64, 0],
    );
    let p_rgb = load_with(&doc, &rgb_stream, Rendering::DEFAULT).unwrap();
    assert_eq!(p_rgb.rgb, vec![255, 128, 191, 0, 64, 64]);

    // 8-bit DeviceCMYK
    let cmyk_stream = image_stream(
        vec![
            (b"Width", Object::Int(2)),
            (b"Height", Object::Int(1)),
            (b"ColorSpace", Object::Name(b"DeviceCMYK".to_vec())),
            (b"BitsPerComponent", Object::Int(8)),
        ],
        vec![0, 0, 0, 0, 50, 100, 150, 20],
    );
    let p_cmyk = load_with(&doc, &cmyk_stream, Rendering::DEFAULT).unwrap();
    assert_eq!(
        p_cmyk.rgb,
        [
            Device::Cmyk.rgb8(&[0, 0, 0, 0]),
            Device::Cmyk.rgb8(&[50, 100, 150, 20]),
        ]
        .concat()
    );

    // 1, 2, 4, 16-bit DeviceGray
    for (bits, data, expected_gray) in [
        (1i64, vec![0b1010_0000], vec![255u8, 0, 255]),
        (2, vec![0b00_01_10_11], vec![0, 85, 170]),
        (4, vec![0x05, 0xF0], vec![0, 85, 255]),
        (
            16,
            vec![0x00, 0x00, 0x80, 0x00, 0xFF, 0xFF],
            vec![0, 128, 255],
        ),
    ] {
        let s = image_stream(
            vec![
                (b"Width", Object::Int(3)),
                (b"Height", Object::Int(1)),
                (b"ColorSpace", Object::Name(b"DeviceGray".to_vec())),
                (b"BitsPerComponent", Object::Int(bits)),
            ],
            data,
        );
        let p = load_with(&doc, &s, Rendering::DEFAULT).unwrap();
        let expected: Vec<u8> = expected_gray.into_iter().flat_map(|g| [g, g, g]).collect();
        assert_eq!(p.rgb, expected, "gray bits={bits}");
    }

    // Indexed 4-bit
    let idx_stream = image_stream(
        vec![
            (b"Width", Object::Int(2)),
            (b"Height", Object::Int(1)),
            (
                b"ColorSpace",
                Object::Array(vec![
                    Object::Name(b"Indexed".to_vec()),
                    Object::Name(b"DeviceRGB".to_vec()),
                    Object::Int(2),
                    Object::String(vec![10, 20, 30, 40, 50, 60, 70, 80, 90]),
                ]),
            ),
            (b"BitsPerComponent", Object::Int(4)),
        ],
        vec![0x21],
    );
    let p_idx = load_with(&doc, &idx_stream, Rendering::DEFAULT).unwrap();
    assert_eq!(p_idx.rgb, vec![70, 80, 90, 40, 50, 60]);

    // CalRGB (Space::Other -> Colors::get)
    let cal_rgb = image_stream(
        vec![
            (b"Width", Object::Int(2)),
            (b"Height", Object::Int(1)),
            (
                b"ColorSpace",
                Object::Array(vec![
                    Object::Name(b"CalRGB".to_vec()),
                    Object::Dict({
                        let mut d = Dict::new();
                        d.insert(
                            b"WhitePoint".to_vec(),
                            Object::Array(vec![Object::Int(1), Object::Int(1), Object::Int(1)]),
                        );
                        d
                    }),
                ]),
            ),
            (b"BitsPerComponent", Object::Int(8)),
        ],
        vec![0, 128, 255, 0, 128, 255],
    );
    let p_cal = load_with(&doc, &cal_rgb, Rendering::DEFAULT).unwrap();
    assert_eq!(p_cal.rgb[0..3], p_cal.rgb[3..6]);

    // JPEG assemble_image: None, YCbCr, Ycck, 8-bit and 12-bit
    for precision in [8u8, 12u8] {
        for transform in [
            jpeg::Transform::None,
            jpeg::Transform::YCbCr,
            jpeg::Transform::Ycck,
        ] {
            let count = if transform == jpeg::Transform::Ycck {
                4
            } else {
                3
            };
            let max = (1u16 << precision) - 1;
            let planes: Vec<(jpeg::Plane, (usize, usize))> = (0..count)
                .map(|k| {
                    let mut samples = Vec::new();
                    for y in 0..2 {
                        for x in 0..3 {
                            samples.push(
                                (((x * 37 + y * 53 + k * 71) as u32 * u32::from(max)) / 255) as u16,
                            );
                        }
                    }
                    (
                        jpeg::Plane {
                            width: 3,
                            height: 2,
                            stride: 3,
                            samples,
                        },
                        (1, 1),
                    )
                })
                .collect();
            let img = jpeg::assemble_image(3, 2, precision, transform, 1, 1, &planes);
            assert_eq!(img.samples.len(), 3 * 2 * count);
        }
    }
}

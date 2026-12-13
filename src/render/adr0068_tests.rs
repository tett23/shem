//! Inline images, stencil masks, `Mask`, `Matte` and the other entries of
//! an image (docs/adr/0068).

use super::image_tests::pdf_with_streams;
use super::tests::render_pdf;
use crate::pdf::{Document, Object};
use crate::png::zlib;
use crate::raster::{Canvas, composite};

/// A generator of bytes from a seed (the linear congruential generator of
/// the fixtures).
fn lcg(seed: u32) -> impl FnMut() -> u8 {
    let mut s = seed;
    move || {
        s = s.wrapping_mul(1_103_515_245).wrapping_add(12345) & 0x7fff_ffff;
        (s >> 16) as u8
    }
}

fn bytes(seed: u32, n: usize) -> Vec<u8> {
    let mut next = lcg(seed);
    (0..n).map(|_| next()).collect()
}

/// A one-page PDF of `size × size` points with `content` as bytes, the
/// resources `resources`, and more objects from 5 on.
fn page_pdf(size: u32, resources: &str, content: &[u8], objects: &[Vec<u8>]) -> Vec<u8> {
    let page = format!(
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {size} {size}] /Resources << {resources} >> /Contents 4 0 R >>"
    );
    let mut stream = format!("<< /Length {} >>\nstream\n", content.len()).into_bytes();
    stream.extend(content);
    stream.extend(b"\nendstream");
    let mut all = vec![
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        page.into_bytes(),
        stream,
    ];
    all.extend(objects.iter().cloned());
    crate::pdf::tests::build_pdf_bytes(&all, "")
}

/// A stream object of `dict` and `data`.
fn stream(dict: &str, data: &[u8]) -> Vec<u8> {
    let mut body = format!("<< {dict} /Length {} >>\nstream\n", data.len()).into_bytes();
    body.extend(data);
    body.extend(b"\nendstream");
    body
}

/// The content that draws an inline image of `dict` and `data` over the
/// page of `size` points, after `before`.
fn inline(before: &str, size: u32, dict: &str, data: &[u8], after_data: &str) -> Vec<u8> {
    let mut content = format!("{before} q {size} 0 0 {size} 0 0 cm BI {dict} ID ").into_bytes();
    content.extend(data);
    content.extend(after_data.as_bytes());
    content.extend(b" Q");
    content
}

/// Draws the image XObject of `dict` and `data` over the page of `size`
/// points, after `before`.
fn xobject(before: &str, size: u32, dict: &str, data: &[u8]) -> Canvas {
    let content = format!("{before} q {size} 0 0 {size} 0 0 cm /X1 Do Q");
    render_pdf(
        &page_pdf(
            size,
            "/XObject << /X1 5 0 R >>",
            content.as_bytes(),
            &[stream(
                &format!("/Type /XObject /Subtype /Image {dict}"),
                data,
            )],
        ),
        72,
    )
    .unwrap()
}

fn render(size: u32, resources: &str, content: &[u8], objects: &[Vec<u8>]) -> Canvas {
    render_pdf(&page_pdf(size, resources, content, objects), 72).unwrap()
}

fn render_error(size: u32, content: &[u8]) -> String {
    render_pdf(&page_pdf(size, "", content, &[]), 72)
        .unwrap_err()
        .to_string()
}

fn hex(data: &[u8]) -> String {
    data.iter().map(|b| format!("{b:02x}")).collect()
}

/// RunLength data of `data` as literal runs of up to 128 bytes.
fn run_length(data: &[u8]) -> Vec<u8> {
    let mut out: Vec<u8> = data
        .chunks(128)
        .flat_map(|c| std::iter::once((c.len() - 1) as u8).chain(c.iter().copied()))
        .collect();
    out.push(128);
    out
}

#[test]
fn adr0068_i2_an_inline_image_is_drawn_as_its_image_xobject() {
    (1..=8u32).for_each(|seed| {
        let samples = bytes(seed, 2 * 2 * 3);
        let want = xobject(
            "",
            8,
            "/Width 2 /Height 2 /ColorSpace /DeviceRGB /BitsPerComponent 8",
            &samples,
        );
        let draw = |dict: &str, data: &[u8], after: &str| {
            render(8, "", &inline("", 8, dict, data, after), &[])
        };
        // Raw samples, whose end is the number of samples.
        let raw = draw("/W 2 /H 2 /CS /RGB /BPC 8", &samples, " EI");
        assert!(raw == want, "raw {seed}");
        // The full names work as well.
        let full = draw(
            "/Width 2 /Height 2 /ColorSpace /DeviceRGB /BitsPerComponent 8",
            &samples,
            "\nEI",
        );
        assert!(full == want, "full names {seed}");
        // AHx, with EI right after the `>`.
        let ahx = draw(
            "/W 2 /H 2 /CS /RGB /BPC 8 /F /AHx",
            format!("{}>", hex(&samples)).as_bytes(),
            "EI",
        );
        assert!(ahx == want, "AHx {seed}");
        // Fl, and an array of filters with A85 abbreviated.
        let fl = draw("/W 2 /H 2 /CS /RGB /BPC 8 /F /Fl", &zlib(&samples), " EI");
        assert!(fl == want, "Fl {seed}");
        let hex_fl = draw(
            "/W 2 /H 2 /CS /RGB /BPC 8 /F [/AHx /Fl]",
            format!("{}>", hex(&zlib(&samples))).as_bytes(),
            " EI",
        );
        assert!(hex_fl == want, "[AHx Fl] {seed}");
        let rl = draw(
            "/W 2 /H 2 /CS /RGB /BPC 8 /F /RL",
            &run_length(&samples),
            " EI",
        );
        assert!(rl == want, "RL {seed}");
    });
}

#[test]
fn adr0068_i2_an_inline_image_with_l_ends_after_l_bytes() {
    // The samples hold ` EI ` twice, which do not end the data.
    let samples = b" EI  EI ".to_vec();
    let want = xobject(
        "",
        8,
        "/Width 4 /Height 2 /ColorSpace /DeviceGray /BitsPerComponent 8",
        &samples,
    );
    let with_l = render(
        8,
        "",
        &inline("", 8, "/W 4 /H 2 /CS /G /BPC 8 /L 8", &samples, " EI"),
        &[],
    );
    assert!(with_l == want);
    // With a filter, L ends the data too.
    let data = format!("{} >", hex(&samples));
    let with_l = render(
        8,
        "",
        &inline(
            "",
            8,
            &format!("/W 4 /H 2 /CS /G /BPC 8 /F /AHx /L {}", data.len()),
            data.as_bytes(),
            " EI",
        ),
        &[],
    );
    assert!(with_l == want);
}

#[test]
fn adr0068_i2_inline_images_of_other_forms_draw_as_their_xobjects() {
    // Gray of 4 bits, Decode inverted, and abbreviated names.
    let samples = bytes(9, 2 * 4);
    let want = xobject(
        "",
        6,
        "/Width 3 /Height 4 /ColorSpace /DeviceGray /BitsPerComponent 4 /Decode [1 0]",
        &samples,
    );
    let got = render(
        6,
        "",
        &inline("", 6, "/W 3 /H 4 /CS /G /BPC 4 /D [1 0]", &samples, " EI"),
        &[],
    );
    assert!(got == want);
    // An Indexed space with an abbreviated base.
    let indices = [0u8, 1, 1, 0];
    let want = xobject(
        "",
        4,
        "/Width 2 /Height 2 /ColorSpace [/Indexed /DeviceRGB 1 <ff0000 0000ff>] /BitsPerComponent 8",
        &indices,
    );
    let got = render(
        4,
        "",
        &inline(
            "",
            4,
            "/W 2 /H 2 /CS [/I /RGB 1 <ff0000 0000ff>] /BPC 8",
            &indices,
            " EI",
        ),
        &[],
    );
    assert!(got == want);
    // A color space of the resources by its name.
    let got = render(
        4,
        "/ColorSpace << /P [/Indexed /DeviceRGB 1 <ff0000 0000ff>] >>",
        &inline("", 4, "/W 2 /H 2 /CS /P /BPC 8", &indices, " EI"),
        &[],
    );
    assert!(got == want);
    // A JPEG.
    let jpeg = std::fs::read(format!(
        "{}/tests/fixtures/jpeg/baseline-444.jpg",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap();
    let want = xobject(
        "",
        19,
        "/Width 19 /Height 13 /ColorSpace /DeviceRGB /BitsPerComponent 8 /Filter /DCTDecode",
        &jpeg,
    );
    let got = render(
        19,
        "",
        &inline(
            "",
            19,
            "/W 19 /H 13 /CS /RGB /BPC 8 /F /DCT",
            &jpeg,
            "\r\nEI",
        ),
        &[],
    );
    assert!(got == want);
}

#[test]
fn adr0068_i2_an_inline_image_needs_ei_after_its_data() {
    let e = render_error(2, &inline("", 2, "/W 1 /H 1 /CS /G /BPC 8", &[7], "XEI"));
    assert!(e.contains("malformed inline image"), "{e}");
    let e = render_error(2, &inline("", 2, "/W 1 /H 1 /CS /G /BPC 8", &[7], " EIX"));
    assert!(e.contains("malformed inline image"), "{e}");
    let e = render_error(2, &inline("", 2, "/W 2 /H 1 /CS /G /BPC 8", &[7], ""));
    assert!(e.contains("malformed inline image"), "{e}");
}

#[test]
fn adr0068_i11_an_inline_image_over_2_20_bytes_is_too_large() {
    let n = (1 << 20) + 1;
    let e = render_error(
        2,
        &inline(
            "",
            2,
            &format!("/W {n} /H 1 /CS /G /BPC 8"),
            &vec![0; n],
            " EI",
        ),
    );
    assert!(e.contains("inline image too large"), "{e}");
    let e = render_error(
        2,
        &inline(
            "",
            2,
            &format!("/W 1 /H 1 /CS /G /BPC 8 /L {n}"),
            &vec![0; n],
            " EI",
        ),
    );
    assert!(e.contains("inline image too large"), "{e}");
    // 2^20 bytes are read.
    let n = 1 << 20;
    render(
        2,
        "",
        &inline(
            "",
            2,
            &format!("/W {n} /H 1 /CS /G /BPC 8"),
            &vec![0; n],
            " EI",
        ),
        &[],
    );
}

#[test]
fn adr0068_i9_a_stencil_mask_paints_its_samples_in_the_fill_color() {
    // 1 0 / 0 1, each row in a byte.
    let mask = [0x80u8, 0x40];
    let red = [255, 0, 0];
    let check = |c: &Canvas, painted: [bool; 4]| {
        [(0, 0), (1, 0), (0, 1), (1, 1)]
            .iter()
            .zip(painted)
            .for_each(|(&(x, y), p)| {
                assert_eq!(c.pixel(x, y), if p { red } else { [255; 3] }, "{x} {y}");
            });
    };
    // Decode [0 1] paints the samples 0, [1 0] the samples 1.
    let c = xobject(
        "1 0 0 rg",
        2,
        "/Width 2 /Height 2 /ImageMask true /BitsPerComponent 1",
        &mask,
    );
    check(&c, [false, true, true, false]);
    let c = xobject(
        "1 0 0 rg",
        2,
        "/Width 2 /Height 2 /ImageMask true /Decode [1 0]",
        &mask,
    );
    check(&c, [true, false, false, true]);
    // Inline, abbreviated.
    let c = render(
        2,
        "",
        &inline("1 0 0 rg", 2, "/W 2 /H 2 /IM true /D [1 0]", &mask, " EI"),
        &[],
    );
    check(&c, [true, false, false, true]);
    // The fill color of any space: a gray of the stencil.
    let c = xobject(
        "0.5 g",
        2,
        "/Width 2 /Height 2 /ImageMask true /Decode [1 0]",
        &mask,
    );
    let gray = render(2, "", b"0.5 g 0 0 2 2 re f", &[]).pixel(0, 0);
    assert_eq!(c.pixel(0, 0), gray);
    assert_eq!(c.pixel(1, 0), [255; 3]);
    // Scaled, the mask is interpolated as an SMask of 0 and 255.
    let stencil = xobject(
        "1 0 0 rg",
        8,
        "/Width 2 /Height 2 /ImageMask true /Decode [1 0]",
        &mask,
    );
    let smask = render(
        8,
        "/XObject << /X1 5 0 R >>",
        b"q 8 0 0 8 0 0 cm /X1 Do Q",
        &[
            stream(
                "/Type /XObject /Subtype /Image /Width 1 /Height 1 /ColorSpace /DeviceRGB /BitsPerComponent 8 /SMask 6 0 R",
                &[255, 0, 0],
            ),
            stream(
                "/Type /XObject /Subtype /Image /Width 2 /Height 2 /ColorSpace /DeviceGray /BitsPerComponent 8",
                &[255, 0, 0, 255],
            ),
        ],
    );
    assert!(stencil == smask);
}

#[test]
fn adr0068_i8_a_color_key_mask_makes_the_samples_within_its_ranges_transparent() {
    let blue = "0 0 1 rg 0 0 2 2 re f";
    // Gray 10 20 / 30 40 with the range [20 30], both ends included.
    let c = xobject(
        blue,
        2,
        "/Width 2 /Height 2 /ColorSpace /DeviceGray /BitsPerComponent 8 /Mask [20 30]",
        &[10, 20, 30, 40],
    );
    assert_eq!(c.pixel(0, 0), [10; 3]);
    assert_eq!(c.pixel(1, 0), [0, 0, 255]);
    assert_eq!(c.pixel(0, 1), [0, 0, 255]);
    assert_eq!(c.pixel(1, 1), [40; 3]);
    // The ranges compare the samples before Decode.
    let c = xobject(
        blue,
        2,
        "/Width 2 /Height 2 /ColorSpace /DeviceGray /BitsPerComponent 8 /Decode [1 0] /Mask [20 20]",
        &[10, 20, 30, 40],
    );
    assert_eq!(c.pixel(0, 0), [245; 3]);
    assert_eq!(c.pixel(1, 0), [0, 0, 255]);
    assert_eq!(c.pixel(0, 1), [225; 3]);
    // RGB: every component within its range; 4-bit samples by their values.
    let c = xobject(
        blue,
        2,
        "/Width 2 /Height 1 /ColorSpace /DeviceRGB /BitsPerComponent 4 /Mask [1 1 2 3 4 4]",
        &[0x12, 0x40, 0x34],
    );
    assert_eq!(c.pixel(0, 0), [0, 0, 255]);
    assert_eq!(c.pixel(1, 0), [0, 51, 68]);
    // Indexed: the index.
    let c = xobject(
        blue,
        2,
        "/Width 2 /Height 1 /ColorSpace [/Indexed /DeviceGray 1 <40c0>] /BitsPerComponent 8 /Mask [1 1]",
        &[0, 1],
    );
    assert_eq!(c.pixel(0, 0), [0x40; 3]);
    assert_eq!(c.pixel(1, 0), [0, 0, 255]);
}

#[test]
fn adr0068_i10_an_smask_wins_over_a_mask() {
    let samples = bytes(10, 2 * 2 * 3);
    let alpha = bytes(11, 4);
    let draw = |mask: &str, objects: Vec<Vec<u8>>| {
        let mut all = vec![stream(
            &format!(
                "/Type /XObject /Subtype /Image /Width 2 /Height 2 /ColorSpace /DeviceRGB /BitsPerComponent 8 /SMask 6 0 R {mask}"
            ),
            &samples,
        )];
        all.extend(objects);
        render(
            8,
            "/XObject << /X1 5 0 R >>",
            b"0 1 0 rg 0 0 8 8 re f q 8 0 0 8 0 0 cm /X1 Do Q",
            &all,
        )
    };
    let smask = || {
        stream(
            "/Type /XObject /Subtype /Image /Width 2 /Height 2 /ColorSpace /DeviceGray /BitsPerComponent 8",
            &alpha,
        )
    };
    let only = draw("", vec![smask()]);
    let key = draw("/Mask [0 255 0 255 0 255]", vec![smask()]);
    assert!(key == only);
    let explicit = draw(
        "/Mask 7 0 R",
        vec![
            smask(),
            stream(
                "/Type /XObject /Subtype /Image /Width 2 /Height 2 /ImageMask true",
                &[0xC0, 0xC0],
            ),
        ],
    );
    assert!(explicit == only);
}

/// An image of `colors` (RGB, `w × h`) with an SMask of `alpha` and the
/// `Matte` (or none), drawn at 1:1 over white.
fn with_smask(w: u32, h: u32, colors: &[u8], alpha: &[u8], matte: &str) -> Canvas {
    render(
        w.max(h),
        "/XObject << /X1 5 0 R >>",
        format!("q {w} 0 0 {h} 0 0 cm /X1 Do Q").as_bytes(),
        &[
            stream(
                &format!(
                    "/Type /XObject /Subtype /Image /Width {w} /Height {h} /ColorSpace /DeviceRGB /BitsPerComponent 8 /SMask 6 0 R"
                ),
                colors,
            ),
            stream(
                &format!(
                    "/Type /XObject /Subtype /Image /Width {w} /Height {h} /ColorSpace /DeviceGray /BitsPerComponent 8 {matte}"
                ),
                alpha,
            ),
        ],
    )
}

#[test]
fn adr0068_i5_matte_colors_are_brought_back_within_one() {
    let (w, h) = (8u32, 8u32);
    let n = (w * h) as usize;
    let mut next = lcg(5);
    let colors: Vec<u8> = (0..n * 3).map(|_| next()).collect();
    let alpha: Vec<u8> = (0..n).map(|_| next().max(1)).collect();
    let matte: [u8; 3] = [next(), next(), next()];
    // The colors premultiplied by the opacity over the matte, rounded:
    // c' = m + α (c − m).
    let premultiplied: Vec<u8> = colors
        .iter()
        .enumerate()
        .map(|(i, &c)| {
            let (m, a) = (i64::from(matte[i % 3]), i64::from(alpha[i / 3]));
            let v = m * 255 + a * (i64::from(c) - m);
            crate::fixed::div_round_i64(v, 255) as u8
        })
        .collect();
    // m / 255 to ten decimals.
    let ratio = |m: u8| format!("0.{:010}", (u128::from(m) * 10_000_000_000 + 127) / 255);
    let matte_entry = format!("/Matte [{}]", matte.map(ratio).join(" "));
    let got = with_smask(w, h, &premultiplied, &alpha, &matte_entry);
    let want = with_smask(w, h, &colors, &alpha, "");
    (0..h as usize).for_each(|y| {
        (0..w as usize).for_each(|x| {
            let (a, b) = (got.pixel(x, y), want.pixel(x, y));
            (0..3).for_each(|k| assert!(a[k].abs_diff(b[k]) <= 1, "{x} {y}: {a:?} {b:?}"));
        });
    });
}

#[test]
fn adr0068_i5_a_matte_sample_of_opacity_0_is_the_matte() {
    let data = pdf_with_streams(
        "0 0 1 1",
        "/X1 Do",
        &[
            (
                "/Type /XObject /Subtype /Image /Width 1 /Height 1 /ColorSpace /DeviceRGB /BitsPerComponent 8 /SMask 6 0 R".into(),
                vec![10, 20, 30],
            ),
            (
                "/Type /XObject /Subtype /Image /Width 1 /Height 1 /ColorSpace /DeviceGray /BitsPerComponent 8 /Matte [1 1 1]".into(),
                vec![0],
            ),
        ],
    );
    let doc = Document::parse(&data).unwrap();
    let Object::Stream(image) = doc.load(5).unwrap() else {
        panic!("not a stream");
    };
    let picture = crate::picture::load(&doc, &image).unwrap();
    assert_eq!(picture.rgb, vec![255, 255, 255]);
    assert_eq!(render_pdf(&data, 72).unwrap().pixel(0, 0), [255; 3]);
}

#[test]
fn adr0068_i3_interpolate_true_draws_as_false() {
    (1..=4u32).for_each(|seed| {
        let samples = bytes(seed + 30, 3 * 2 * 3);
        let dict = "/Width 3 /Height 2 /ColorSpace /DeviceRGB /BitsPerComponent 8";
        let plain = xobject("", 13, dict, &samples);
        let on = xobject("", 13, &format!("{dict} /Interpolate true"), &samples);
        let off = xobject("", 13, &format!("{dict} /Interpolate false"), &samples);
        assert!(on == plain && off == plain, "{seed}");
    });
}

#[test]
fn adr0068_i4_an_explicit_mask_draws_as_a_one_bit_smask() {
    (1..=6u32).for_each(|seed| {
        let colors = bytes(seed + 40, 2 * 2 * 3);
        // A 3 × 3 mask, of another size than the image: rows of a byte.
        let bits: Vec<u8> = bytes(seed + 50, 3).iter().map(|b| b & 0xE0).collect();
        let inverted: Vec<u8> = bits.iter().map(|b| !b & 0xE0).collect();
        let image = |mask: &str| {
            stream(
                &format!(
                    "/Type /XObject /Subtype /Image /Width 2 /Height 2 /ColorSpace /DeviceRGB /BitsPerComponent 8 {mask}"
                ),
                &colors,
            )
        };
        let draw = |objects: &[Vec<u8>]| {
            render(
                12,
                "/XObject << /X1 5 0 R >>",
                b"0 0 1 rg 0 0 12 12 re f q 12 0 0 12 0 0 cm /X1 Do Q",
                objects,
            )
        };
        let gray1 = "/Type /XObject /Subtype /Image /Width 3 /Height 3 /ColorSpace /DeviceGray /BitsPerComponent 1";
        let stencil = "/Type /XObject /Subtype /Image /Width 3 /Height 3 /ImageMask true";
        // The sample 0 of an explicit mask paints the image: the SMask of
        // the inverted bits.
        let want = draw(&[image("/SMask 6 0 R"), stream(gray1, &inverted)]);
        let got = draw(&[image("/Mask 6 0 R"), stream(stencil, &bits)]);
        assert!(got == want, "{seed}");
        // Decode [1 0] paints the samples 1.
        let want = draw(&[image("/SMask 6 0 R"), stream(gray1, &bits)]);
        let got = draw(&[
            image("/Mask 6 0 R"),
            stream(&format!("{stencil} /Decode [1 0]"), &bits),
        ]);
        assert!(got == want, "Decode [1 0] {seed}");
    });
}

#[test]
fn adr0068_a1_the_other_entries_of_an_image() {
    // Entries that are skipped.
    let samples = bytes(60, 2 * 2 * 3);
    let dict = "/Width 2 /Height 2 /ColorSpace /DeviceRGB /BitsPerComponent 8";
    let plain = xobject("", 2, dict, &samples);
    let skipped = xobject(
        "",
        2,
        &format!(
            "{dict} /Alternates [] /Name /Im1 /StructParent 3 /ID <00> /OPI << >> /Metadata 9 0 R /Measure << >> /PtData << >> /AF [] /SMaskInData 1"
        ),
        &samples,
    );
    assert!(skipped == plain);
    // A general Decode: gray [0.2 0.6] of 255 and 0.
    let c = xobject(
        "",
        2,
        "/Width 2 /Height 1 /ColorSpace /DeviceGray /BitsPerComponent 8 /Decode [0.2 0.6]",
        &[255, 0],
    );
    assert_eq!(c.pixel(0, 0), [153; 3]);
    assert_eq!(c.pixel(1, 0), [51; 3]);
    // A 16-bit Indexed image.
    let c = xobject(
        "",
        2,
        "/Width 2 /Height 1 /ColorSpace [/Indexed /DeviceGray 1 <40c0>] /BitsPerComponent 16",
        &[0, 1, 0, 0],
    );
    assert_eq!(c.pixel(0, 0), [0xC0; 3]);
    assert_eq!(c.pixel(1, 0), [0x40; 3]);
    // SMasks of 1, 2, 4 and 16 bits.
    [(1u32, vec![0x80u8]), (2, vec![0x40]), (4, vec![0x50]), (16, vec![0x80, 0x00])]
        .iter()
        .for_each(|(bits, data)| {
            let c = render(
                1,
                "/XObject << /X1 5 0 R >>",
                b"q 1 0 0 1 0 0 cm /X1 Do Q",
                &[
                    stream(
                        "/Type /XObject /Subtype /Image /Width 1 /Height 1 /ColorSpace /DeviceGray /BitsPerComponent 8 /SMask 6 0 R",
                        &[0],
                    ),
                    stream(
                        &format!(
                            "/Type /XObject /Subtype /Image /Width 1 /Height 1 /ColorSpace /DeviceGray /BitsPerComponent {bits}"
                        ),
                        data,
                    ),
                ],
            );
            let v = match bits {
                16 => 0x8000,
                _ => u32::from(data[0] >> (8 - bits)),
            };
            let alpha = crate::fixed::div_round(i128::from(v) * 255, (1i128 << bits) - 1) as u8;
            assert_eq!(c.pixel(0, 0), [composite(0, alpha, 255); 3], "{bits}");
        });
}

fn jpeg_fixture(name: &str) -> Vec<u8> {
    let directory = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/jpeg");
    std::fs::read(format!("{directory}/{name}")).unwrap_or_else(|error| panic!("{name}: {error}"))
}

/// Draws one PDF image XObject at 1:1 on a 19 × 13 page.
fn render_jpeg(data: Vec<u8>, color_space: &str, bits: u8) -> crate::error::Result<Canvas> {
    let pdf = pdf_with_streams(
        "0 0 19 13",
        "q 19 0 0 13 0 0 cm /X1 Do Q",
        &[(
            format!(
                "/Type /XObject /Subtype /Image /Width 19 /Height 13 /ColorSpace /{color_space} /BitsPerComponent {bits} /Filter /DCTDecode"
            ),
            data,
        )],
    );
    render_pdf(&pdf, 72)
}

#[test]
fn adr0068_a1_a2_arithmetic_jpeg_renders_like_the_huffman_copy() {
    let expected = render_jpeg(jpeg_fixture("arithmetic-huffman.jpg"), "DeviceRGB", 8).unwrap();
    for name in [
        "arithmetic.jpg",
        "arithmetic-progressive.jpg",
        "arithmetic-restart.jpg",
    ] {
        let rendered = render_jpeg(jpeg_fixture(name), "DeviceRGB", 8).unwrap();
        assert_eq!(rendered, expected, "{name}");
    }
}

#[test]
fn adr0068_a1_a2_lossless_jpeg_renders_the_source_samples() {
    let rgb8 = jpeg_fixture("baseline-444.pnm");
    let expected = rgb8.strip_prefix(b"P6\n19 13\n255\n").unwrap();
    let rendered = render_jpeg(jpeg_fixture("lossless.jpg"), "DeviceRGB", 8).unwrap();
    assert_eq!(rendered.pixels, expected);

    let reduced = |source: &str, header: &[u8]| {
        let file = jpeg_fixture(source);
        let (samples, remainder) = file.strip_prefix(header).unwrap().as_chunks::<2>();
        assert!(remainder.is_empty());
        // v × 255 / 65535 is v / 257. There can be no ties.
        samples
            .iter()
            .map(|&sample| ((u32::from(u16::from_be_bytes(sample)) + 128) / 257) as u8)
            .collect::<Vec<_>>()
    };
    let gray16 = reduced("gray16.pgm", b"P5\n19 13\n65535\n");
    let gray_rgb: Vec<_> = gray16.into_iter().flat_map(|sample| [sample; 3]).collect();
    for predictor in 1..=7 {
        let name = format!("lossless-16bit-gray-p{predictor}.jpg");
        let rendered = render_jpeg(jpeg_fixture(&name), "DeviceGray", 16).unwrap();
        assert_eq!(rendered.pixels, gray_rgb, "{name}");
    }
    let rgb16 = reduced("rgb16.ppm", b"P6\n19 13\n65535\n");
    let rendered = render_jpeg(jpeg_fixture("lossless-16bit-rgb-p6.jpg"), "DeviceRGB", 16).unwrap();
    assert_eq!(rendered.pixels, rgb16);
}

#[test]
fn adr0068_a1_i11_pdf_with_sof5_reports_the_unsupported_frame() {
    let mut data = jpeg_fixture("baseline-444.jpg");
    let sof = data
        .windows(2)
        .position(|marker| marker == [0xFF, 0xC0])
        .unwrap();
    data[sof + 1] = 0xC5;
    let error = render_jpeg(data, "DeviceRGB", 8).unwrap_err();
    assert_eq!(error.message(), "unsupported JPEG SOF5");
}

//! Color spaces of docs/adr/0065: CalGray, CalRGB, Lab, Indexed,
//! Separation, DeviceN and the default color spaces.

use super::*;
use crate::fixed::Fixed;
use crate::render::tests::{page_pdf, render_pdf};

fn n(s: &str) -> Fixed {
    Fixed::parse(s.as_bytes()).unwrap()
}

/// The pixel at (1, 1) of a 4 × 4 page filled by `content` after `space`
/// is set.
fn pixel(resources: &str, content: &str, extra: &[&str]) -> [u8; 3] {
    render_pdf(&page_pdf("0 0 4 4", resources, content, extra), 72)
        .unwrap()
        .pixel(1, 1)
}

fn error(resources: &str, content: &str, extra: &[&str]) -> String {
    render_pdf(&page_pdf("0 0 4 4", resources, content, extra), 72)
        .unwrap_err()
        .message()
        .to_string()
}

fn fill(space: &str, components: &str) -> [u8; 3] {
    pixel(
        &format!("/ColorSpace << /C {space} >>"),
        &format!("/C cs {components} scn 0 0 4 4 re f"),
        &[],
    )
}

fn close(a: [u8; 3], b: [u8; 3], by: u8) -> bool {
    a.iter().zip(b).all(|(&x, y)| x.abs_diff(y) <= by)
}

struct Random(u64);

impl Random {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    /// A number of [0, 1] in steps of 1/1000.
    fn unit(&mut self) -> Fixed {
        Fixed::from_int((self.next() % 1001) as i64)
            .unwrap()
            .checked_div(Fixed::from_int(1000).unwrap())
            .unwrap()
    }
}

// --- I2: a Separation with a type 2 function of N 1 is as before

#[test]
fn adr0065_i2_a_separation_of_exponent_1_is_the_linear_color() {
    let space = "[/Separation /Spot /DeviceCMYK << /FunctionType 2 /Domain [0 1] /C0 [0 0.1 0 0] /C1 [0.2 0.6 0.9 0.4] /N 1 >>]";
    for tint in ["0", "0.25", "0.3", "0.5", "0.77", "1", "2", "-1"] {
        let t = n(tint).clamp(Fixed::ZERO, Fixed::ONE);
        let c0 = ["0", "0.1", "0", "0"].map(n);
        let c1 = ["0.2", "0.6", "0.9", "0.4"].map(n);
        let expected: [Fixed; 4] = std::array::from_fn(|i| {
            c0[i]
                .checked_add(t.checked_mul(c1[i].checked_sub(c0[i]).unwrap()).unwrap())
                .unwrap()
        });
        assert_eq!(fill(space, tint), cmyk(expected), "{tint}");
    }
}

// --- I3: CalRGB of the sRGB primaries and white is sRGB

#[test]
fn adr0065_i3_calrgb_of_srgb_is_srgb() {
    let space = "[/CalRGB << /WhitePoint [0.9505 1 1.089] /Gamma [1 1 1] /Matrix [0.4124 0.2126 0.0193 0.3576 0.7152 0.1192 0.1805 0.0722 0.9505] >>]";
    let doc_space = ColorSpace::load(
        &crate::pdf::Document::parse(&page_pdf("0 0 4 4", "", "", &[])).unwrap(),
        &crate::pdf::parse_object_bytes(space.as_bytes()).unwrap(),
    )
    .unwrap();
    let mut random = Random(0x2545_f491_4f6c_dd1d);
    for _ in 0..500 {
        let v = [random.unit(), random.unit(), random.unit()];
        let expected = v.map(|c| component(srgb_encode(c).unwrap()));
        let got = doc_space.rgb(&v).unwrap();
        assert!(close(got, expected, 1), "{v:?}: {got:?} {expected:?}");
    }
    // Through the content too.
    assert!(close(fill(space, "1 0.5 0"), [255, 188, 0], 1));
}

#[test]
fn adr0065_i3_calgray_scales_the_white_point() {
    // Gamma 1 and the D65 white: Y = A, which sRGB encodes.
    let space = "[/CalGray << /WhitePoint [0.9505 1 1.089] /BlackPoint [0 0 0] >>]";
    let expected = component(srgb_encode(n("0.5")).unwrap());
    assert!(close(fill(space, "0.5"), [expected; 3], 1));
    assert_eq!(fill(space, "0"), [0, 0, 0]);
    assert!(close(fill(space, "1"), [255; 3], 1));
    // Gamma 2: 0.5 is 0.25 of the white.
    let squared = "[/CalGray << /WhitePoint [0.9505 1 1.089] /Gamma 2 >>]";
    let expected = component(srgb_encode(n("0.25")).unwrap());
    assert!(close(fill(squared, "0.5"), [expected; 3], 1));
}

// --- Lab

#[test]
fn adr0065_i6_lab_50_0_0_of_d50_is_middle_gray() {
    let space = "[/Lab << /WhitePoint [0.9642 1 0.8249] >>]";
    assert!(close(fill(space, "50 0 0"), [119, 119, 119], 1));
    assert!(close(fill(space, "100 0 0"), [255, 255, 255], 1));
    // a and b are clamped to the Range.
    let narrow = "[/Lab << /WhitePoint [0.9642 1 0.8249] /Range [-10 10 -10 10] >>]";
    assert_eq!(fill(narrow, "50 100 0"), fill(narrow, "50 10 0"));
    // A positive a is red, a positive b yellow.
    let [r, g, _] = fill(space, "50 60 0");
    assert!(r > g, "{r} {g}");
    let [r, g, b] = fill(space, "70 0 60");
    assert!(r > b && g > b, "{r} {g} {b}");
    // The initial color is [0 0 0], clamped: black.
    assert_eq!(
        pixel(
            &format!("/ColorSpace << /C {space} >>"),
            "/C cs 0 0 4 4 re f",
            &[]
        ),
        [0, 0, 0]
    );
}

// --- I5: Indexed

#[test]
fn adr0065_i5_an_indexed_color_is_its_entry_in_the_base() {
    let rgb_space = "[/Indexed /DeviceRGB 2 <ff000000ff000000ff>]";
    assert_eq!(fill(rgb_space, "0"), [255, 0, 0]);
    assert_eq!(fill(rgb_space, "1"), [0, 255, 0]);
    assert_eq!(fill(rgb_space, "2"), [0, 0, 255]);
    // Beyond hival is hival; below 0 is 0.
    assert_eq!(fill(rgb_space, "7"), [0, 0, 255]);
    assert_eq!(fill(rgb_space, "-3"), [255, 0, 0]);
    // The initial index is 0.
    assert_eq!(
        pixel(
            &format!("/ColorSpace << /C {rgb_space} >>"),
            "/C cs 0 0 4 4 re f",
            &[]
        ),
        [255, 0, 0]
    );
    // A base of Lab: each byte is mapped to the range of its component.
    let lab = "[/Lab << /WhitePoint [0.9642 1 0.8249] >>]";
    let indexed = format!("[/Indexed {lab} 0 <7f8080>]");
    let entry = fill(lab, "49.803921568627 0.392156862745 0.392156862745");
    assert!(close(fill(&indexed, "0"), entry, 1));
    // A lookup table in a stream.
    let resources = "/ColorSpace << /C [/Indexed /DeviceGray 1 5 0 R] >>";
    let table = "<< /Length 2 >>\nstream\n\x00\x40\nendstream";
    assert_eq!(
        pixel(resources, "/C cs 1 sc 0 0 4 4 re f", &[table]),
        [64, 64, 64]
    );
}

// --- I8: the colorants All and None

#[test]
fn adr0065_i8_all_is_gray_and_none_paints_nothing() {
    let all = "[/Separation /All /DeviceCMYK << /FunctionType 2 /Domain [0 1] /C0 [0 0 0 0] /C1 [1 1 1 1] /N 1 >>]";
    assert_eq!(fill(all, "0.25"), [191, 191, 191]);
    assert_eq!(fill(all, "1"), [0, 0, 0]);
    let none =
        "[/Separation /None /DeviceGray << /FunctionType 2 /Domain [0 1] /C0 [1] /C1 [0] /N 1 >>]";
    assert_eq!(fill(none, "1"), [255, 255, 255]);
    let none_n = "[/DeviceN [/None /None] /DeviceGray 5 0 R]";
    let pop = "<< /FunctionType 4 /Domain [0 1 0 1] /Range [0 1] /Length 7 >>\nstream\n{ pop }\nendstream";
    let resources = format!("/ColorSpace << /C {none_n} >>");
    // A stroke and a fill over black paint nothing.
    let page = |content: &str| pixel(&resources, content, &[pop]);
    assert_eq!(
        page("0 g 0 0 4 4 re f /C cs 1 1 scn 0 0 4 4 re f"),
        [0, 0, 0]
    );
    assert_eq!(page("/C CS 1 1 SCN 8 w 0 2 m 4 2 l S"), [255, 255, 255]);
    // A DeviceN with one colorant that is not None paints.
    let some = "[/DeviceN [/None /Cyan] /DeviceCMYK 5 0 R]";
    let function = "<< /FunctionType 4 /Domain [0 1 0 1] /Range [0 1 0 1 0 1 0 1] /Length 18 >>\nstream\n{ exch pop 0 0 0 }\nendstream";
    assert_eq!(
        pixel(
            &format!("/ColorSpace << /C {some} >>"),
            "/C cs 0 1 scn 0 0 4 4 re f",
            &[function]
        ),
        [0, 255, 255]
    );
}

// --- Separation and DeviceN of other alternates and functions (A1)

#[test]
fn adr0065_i4_a_separation_of_rgb_and_a_calculator() {
    // The tint t becomes (t, 1 − t, 0.5).
    let function = "<< /FunctionType 4 /Domain [0 1] /Range [0 1 0 1 0 1] /Length 22 >>\nstream\n{ dup 1 exch sub 0.5 }\nendstream";
    let resources = "/ColorSpace << /C [/Separation /Spot /DeviceRGB 5 0 R] >>";
    assert_eq!(
        pixel(resources, "/C cs 0.25 scn 0 0 4 4 re f", &[function]),
        [64, 191, 128]
    );
    // The initial tint is 1.
    assert_eq!(
        pixel(resources, "/C cs 0 0 4 4 re f", &[function]),
        [255, 0, 128]
    );
}

#[test]
fn adr0065_i6_a_device_n_of_four_colorants_and_a_sampled_function() {
    // Four inputs of two samples each map to CMYK: the identity, as a
    // table of 2^4 samples of four 8-bit outputs.
    let samples: Vec<u8> = (0..16u8)
        .flat_map(|i| (0..4).map(move |k| if i >> k & 1 == 1 { 255 } else { 0 }))
        .collect();
    let mut objects: Vec<Vec<u8>> = vec![
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 4 4] /Resources << /ColorSpace << /C [/DeviceN [/Cyan /Magenta /Yellow /Black] /DeviceCMYK 5 0 R] >> >> /Contents 4 0 R >>".to_vec(),
    ];
    let content = b"/C cs 1 0 0.5 0 scn 0 0 4 4 re f";
    let mut body = format!("<< /Length {} >>\nstream\n", content.len()).into_bytes();
    body.extend(content);
    body.extend(b"\nendstream");
    objects.push(body);
    let mut function = format!(
        "<< /FunctionType 0 /Domain [0 1 0 1 0 1 0 1] /Range [0 1 0 1 0 1 0 1] /Size [2 2 2 2] /BitsPerSample 8 /Length {} >>\nstream\n",
        samples.len()
    )
    .into_bytes();
    function.extend(&samples);
    function.extend(b"\nendstream");
    objects.push(function);
    let canvas = render_pdf(&crate::pdf::tests::build_pdf_bytes(&objects, ""), 72).unwrap();
    assert_eq!(canvas.pixel(1, 1), cmyk([n("1"), n("0"), n("0.5"), n("0")]));
}

#[test]
fn adr0065_scn_takes_the_components_of_every_space() {
    let cmyk_space = "[/ICCBased 5 0 R]";
    let profile = "<< /N 4 /Length 0 >>\nstream\n\nendstream";
    assert_eq!(
        pixel(
            &format!("/ColorSpace << /C {cmyk_space} >>"),
            "/C cs 0 0 1 0 scn 0 0 4 4 re f",
            &[profile]
        ),
        [255, 255, 0]
    );
    assert_eq!(
        pixel("", "/DeviceRGB cs 1 0 0 scn 0 0 4 4 re f", &[]),
        [255, 0, 0]
    );
    assert_eq!(
        pixel("", "/DeviceRGB CS 0 0 1 SCN 8 w 0 2 m 4 2 l S", &[]),
        [0, 0, 255]
    );
    assert!(
        error("", "/DeviceRGB cs 1 0 scn", &[])
            .contains("scn with 2 components for a color space of 3")
    );
    // sc and SC take no Separation and no DeviceN.
    let one_n = "[/DeviceN [/A] /DeviceGray << /FunctionType 2 /Domain [0 1] /N 1 >>]";
    assert!(
        error(&format!("/ColorSpace << /C {one_n} >>"), "/C cs 1 sc", &[])
            .contains("unsupported sc with a DeviceN")
    );
}

// --- I7: the errors of the functions in the content

#[test]
fn adr0065_i7_the_errors_of_functions_reach_the_page() {
    let function = "<< /FunctionType 4 /Domain [0 1] /Range [0 1] /Length 11 >>\nstream\n{ 1 0 div }\nendstream";
    let resources = "/ColorSpace << /C [/Separation /Spot /DeviceGray 5 0 R] >>";
    assert_eq!(
        error(resources, "/C cs 0.5 scn", &[function]),
        "undefined result in a PostScript function"
    );
    let nested: Vec<String> = (0..9)
        .map(|i| {
            format!(
                "<< /FunctionType 3 /Domain [0 1] /Functions [{} 0 R] /Bounds [] /Encode [0 1] >>",
                i + 6
            )
        })
        .chain(std::iter::once(
            "<< /FunctionType 2 /Domain [0 1] /N 1 >>".to_string(),
        ))
        .collect();
    let mut extra: Vec<&str> = vec!["<< >>"];
    extra.extend(nested.iter().map(String::as_str));
    let resources = "/ColorSpace << /C [/Separation /Spot /DeviceGray 6 0 R] >>";
    assert_eq!(error(resources, "/C cs", &extra), "function too complex");
}

// --- I9: the default color spaces

#[test]
fn adr0065_i9_a_default_space_takes_the_place_of_the_device_space() {
    let cal = "[/CalRGB << /WhitePoint [0.9642 1 0.8249] /Gamma [2.2 2.2 2.2] >>]";
    let via_default = pixel(
        &format!("/ColorSpace << /DefaultRGB {cal} >>"),
        "0.2 0.5 0.8 rg 0 0 4 4 re f",
        &[],
    );
    let via_space = pixel(
        &format!("/ColorSpace << /X {cal} >>"),
        "/X cs 0.2 0.5 0.8 sc 0 0 4 4 re f",
        &[],
    );
    assert_eq!(via_default, via_space);
    assert_ne!(via_default, rgb(["0.2", "0.5", "0.8"].map(n)));
    // cs with the device name selects the default too.
    assert_eq!(
        pixel(
            &format!("/ColorSpace << /DefaultRGB {cal} >>"),
            "/DeviceRGB cs 0.2 0.5 0.8 sc 0 0 4 4 re f",
            &[],
        ),
        via_space
    );
    // DefaultGray and DefaultCMYK.
    let gray = "[/CalGray << /WhitePoint [0.9505 1 1.089] >>]";
    assert_eq!(
        pixel(
            &format!("/ColorSpace << /DefaultGray {gray} >>"),
            "0.5 g 0 0 4 4 re f",
            &[]
        ),
        pixel(
            &format!("/ColorSpace << /X {gray} >>"),
            "/X cs 0.5 sc 0 0 4 4 re f",
            &[]
        )
    );
    assert_eq!(
        pixel(
            "/ColorSpace << /DefaultCMYK /DeviceCMYK >>",
            "0 0 0 1 k 0 0 4 4 re f",
            &[]
        )
        .len(),
        3
    );
}

// --- Images in the color spaces

/// A page that draws a 2 × 1 image of the space and the samples.
fn image(
    space: &str,
    bits: u8,
    samples: &[u8],
    extra: &[&str],
) -> crate::error::Result<[[u8; 3]; 2]> {
    let mut objects: Vec<Vec<u8>> = vec![
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 2 1] /Resources << /XObject << /I 5 0 R >> >> /Contents 4 0 R >>".to_vec(),
    ];
    let content = b"q 2 0 0 1 0 0 cm /I Do Q";
    let mut body = format!("<< /Length {} >>\nstream\n", content.len()).into_bytes();
    body.extend(content);
    body.extend(b"\nendstream");
    objects.push(body);
    let mut img = format!(
        "<< /Type /XObject /Subtype /Image /Width 2 /Height 1 /ColorSpace {space} /BitsPerComponent {bits} /Length {} >>\nstream\n",
        samples.len()
    )
    .into_bytes();
    img.extend(samples);
    img.extend(b"\nendstream");
    objects.push(img);
    objects.extend(extra.iter().map(|s| s.as_bytes().to_vec()));
    let canvas = render_pdf(&crate::pdf::tests::build_pdf_bytes(&objects, ""), 72)?;
    Ok([canvas.pixel(0, 0), canvas.pixel(1, 0)])
}

#[test]
fn adr0065_images_read_the_color_spaces() {
    assert_eq!(
        image("/DeviceRGB", 8, &[255, 0, 0, 0, 0, 255], &[]).unwrap(),
        [[255, 0, 0], [0, 0, 255]]
    );
    let sep = "[/Separation /Spot /DeviceRGB << /FunctionType 2 /Domain [0 1] /C0 [1 1 1] /C1 [1 0 0] /N 1 >>]";
    assert_eq!(
        image(sep, 8, &[0, 255], &[]).unwrap(),
        [[255, 255, 255], [255, 0, 0]]
    );
    let indexed = "[/Indexed /DeviceRGB 1 <00ff00ff00ff>]";
    assert_eq!(
        image(indexed, 8, &[1, 0], &[]).unwrap(),
        [[255, 0, 255], [0, 255, 0]]
    );
    let lab = "[/Lab << /WhitePoint [0.9642 1 0.8249] >>]";
    let [a, b] = image(lab, 8, &[0, 128, 128, 255, 128, 128], &[]).unwrap();
    assert!(close(a, [0, 0, 0], 1), "{a:?}");
    assert!(close(b, [255, 255, 255], 2), "{b:?}");
    // A None separation paints nothing.
    let none =
        "[/Separation /None /DeviceGray << /FunctionType 2 /Domain [0 1] /C0 [1] /C1 [0] /N 1 >>]";
    assert_eq!(
        image(none, 8, &[255, 255], &[]).unwrap(),
        [[255, 255, 255], [255, 255, 255]]
    );
}

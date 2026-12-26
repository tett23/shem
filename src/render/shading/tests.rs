//! The colors by the table of a shading against the color of each pixel.

use super::super::tests::{page_pdf, render_pdf};
use super::*;
use crate::color::adr0066_tests::{gray_profile, para, srgb_v4};
use crate::fixed::Fixed;

fn hex_stream(dict: &str, bytes: &[u8]) -> String {
    let hex: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
    format!(
        "<< {dict} /Filter /ASCIIHexDecode /Length {} >>\nstream\n{hex}>\nendstream",
        hex.len() + 1
    )
}

/// Paints the shading of object 5 on a canvas of `size` pixels: by
/// [`Shading::paint`], and by the color of the components of each pixel.
fn both(shading: &str, extra: &[&str], matrix: [&str; 6], size: (usize, usize)) -> usize {
    let objects = [&[shading][..], extra].concat();
    let data = page_pdf("0 0 10 10", "/Shading << /S 5 0 R >>", "", &objects);
    let doc = Document::parse(&data).unwrap();
    let object = crate::pdf::parse_object_bytes(b"5 0 R").unwrap();
    let shading = Shading::load(&doc, &object, &mut function::Cache::default()).unwrap();
    let matrix = Matrix::new(matrix.map(|v| Fixed::parse(v.as_bytes()).unwrap()));
    let bounds = (0, 0, size.0, size.1);
    let blank = vec![None; size.0 * size.1];
    let (mut painted, mut expected) = (blank.clone(), blank);
    let all = |_: usize, _: usize| true;
    shading
        .paint(
            matrix,
            size,
            bounds,
            Rendering::DEFAULT,
            &all,
            &mut |x, y, rgb| painted[y * size.0 + x] = Some(rgb),
        )
        .unwrap();
    shading
        .visit(matrix, size, bounds, &all, &mut |x, y, components| {
            expected[y * size.0 + x] = shading.space.paint(components, Rendering::DEFAULT)?;
            Ok(())
        })
        .unwrap();
    assert!(painted == expected, "the colors differ");
    painted.iter().flatten().count()
}

const TURNED: [&str; 6] = ["19", "7", "-6", "21", "60", "3"];

fn spaces() -> [(String, usize); 6] {
    let tint = "<< /FunctionType 2 /Domain [0 1] /C0 [0 0 0 0] /C1 [.2 .9 .4 0] /N 1 >>";
    [
        ("/DeviceGray".into(), 1),
        ("/DeviceRGB".into(), 3),
        ("/DeviceCMYK".into(), 4),
        ("[/ICCBased 6 0 R]".into(), 3),
        ("[/ICCBased 7 0 R]".into(), 1),
        (format!("[/Separation /Spot /DeviceCMYK {tint}]"), 1),
    ]
}

fn profiles() -> [String; 2] {
    [
        hex_stream("/N 3", &srgb_v4()),
        hex_stream("/N 1", &gray_profile(para(0, &[0x23333]))),
    ]
}

/// Functions of `n` outputs: linear, of a power, stitched, which turns back
/// within a few pixels, and out of the segments of Golem.
fn functions_of(n: usize) -> [String; 4] {
    let color = |k: usize| {
        (0..n)
            .map(|i| format!(".{} ", (k * 37 + i * 53) % 100))
            .collect::<String>()
    };
    let ramp = |a: usize, b: usize, power: &str| {
        format!(
            "<< /FunctionType 2 /Domain [0 1] /C0 [{}] /C1 [{}] /N {power} >>",
            color(a),
            color(b)
        )
    };
    let (up, down) = (ramp(1, 2, "1"), ramp(2, 1, "1"));
    let stitched = |encode: &str| {
        format!(
            "<< /FunctionType 3 /Domain [0 1] /Bounds [.4 .40001 .40002] /Encode [{encode}] \
             /Functions [{up} {down} {up} {down}] >>"
        )
    };
    [
        ramp(0, 3, "1"),
        ramp(4, 2, "2.2"),
        stitched("0 1 0 1 0 1 0 1"),
        stitched("1 0 0 1 1 0 0 .5"),
    ]
}

#[test]
fn adr0143_i3_shadings_paint_the_color_of_each_pixel() {
    let profiles = profiles();
    let extra = [profiles[0].as_str(), profiles[1].as_str()];
    for (space, n) in spaces() {
        for function in functions_of(n) {
            for (geometry, domain) in [
                ("/ShadingType 2 /Coords [1 0 9 2]", ""),
                ("/ShadingType 2 /Coords [9 0 1 2]", "/Domain [.9 .1]"),
                ("/ShadingType 3 /Coords [5 5 0 5 5 4]", ""),
                ("/ShadingType 3 /Coords [2 5 1 6 5 4]", "/Domain [-1 3]"),
            ] {
                let shading = format!(
                    "<< {geometry} {domain} /ColorSpace {space} /Extend [true false] /Function {function} >>"
                );
                assert!(both(&shading, &extra, TURNED, (190, 170)) > 3000);
            }
        }
    }
}

#[test]
fn adr0143_i3_meshes_paint_the_color_of_each_pixel() {
    let profiles = profiles();
    let extra = [profiles[0].as_str(), profiles[1].as_str()];
    // Two triangles: a flag, a point and the values of 8 bits.
    let mesh = |space: &str, values: usize, function: &str| {
        let vertices = [
            (0, 0),
            (255, 10),
            (20, 250),
            (255, 255),
            (255, 10),
            (20, 250),
        ];
        let data: Vec<u8> = vertices
            .iter()
            .enumerate()
            .flat_map(|(k, &(x, y))| {
                [0, x, y]
                    .into_iter()
                    .chain((0..values).map(move |i| (k * 71 + i * 29) as u8))
            })
            .collect();
        hex_stream(
            &format!(
                "/ShadingType 4 /ColorSpace {space} /BitsPerCoordinate 8 /BitsPerComponent 8 \
                 /BitsPerFlag 8 /Decode [0 10 0 10 {}] {function}",
                "0 1 ".repeat(values)
            ),
            &data,
        )
    };
    for (space, n) in spaces() {
        assert!(both(&mesh(&space, n, ""), &extra, TURNED, (190, 170)) > 3000);
        for function in functions_of(n) {
            let shading = mesh(&space, 1, &format!("/Function {function}"));
            assert!(both(&shading, &extra, TURNED, (190, 170)) > 3000);
        }
    }
}

#[test]
fn adr0143_i6_a_pixel_out_of_the_clip_still_shows_its_error() {
    // 0 / x is an error where the position is 0: at the upper left of the
    // page, which the box of the first clip holds and the clip does not.
    let program = "{ 0 exch div }";
    let function = format!(
        "<< /FunctionType 4 /Domain [0 1] /Range [0 1] /Length {} >>\nstream\n{program}\nendstream",
        program.len()
    );
    let shading = "<< /ShadingType 2 /ColorSpace /DeviceGray /Coords [3 7 10 0] \
                   /Extend [true true] /Function 6 0 R >>";
    let page = |clip: &str| {
        page_pdf(
            "0 0 10 10",
            "/Shading << /S 5 0 R >>",
            &format!("{clip} W n /S sh"),
            &[shading, &function],
        )
    };
    let (triangle, corner) = ("0 0 m 10 0 l 10 10 l h", "5 0 5 5 re");
    let error = render_pdf(&page(triangle), 72).err().unwrap();
    let reference = render_pdf(&page("0 0 10 10 re"), 72).err().unwrap();
    assert_eq!(error.to_string(), reference.to_string());
    assert!(render_pdf(&page(corner), 72).is_ok());
}

#[test]
fn adr0143_i7_a_color_out_of_the_clip_is_not_computed() {
    let data = page_pdf(
        "0 0 10 10",
        "/Shading << /S 5 0 R >>",
        "",
        &[
            "<< /ShadingType 2 /ColorSpace /DeviceGray /Coords [0 0 9 0] \
         /Function << /FunctionType 2 /Domain [0 1] /N 1 >> >>",
        ],
    );
    let doc = Document::parse(&data).unwrap();
    let object = crate::pdf::parse_object_bytes(b"5 0 R").unwrap();
    let shading = Shading::load(&doc, &object, &mut function::Cache::default()).unwrap();
    let mut painted = Vec::new();
    shading
        .paint(
            Matrix::IDENTITY,
            (10, 10),
            (0, 0, 9, 10),
            Rendering::DEFAULT,
            &|x, y| x == 3 && y == 4,
            &mut |x, y, _| painted.push((x, y)),
        )
        .unwrap();
    assert_eq!(painted, [(3, 4)]);
    shading
        .paint(
            Matrix::IDENTITY,
            (10, 10),
            (0, 0, 9, 10),
            Rendering::DEFAULT,
            &|_, _| false,
            &mut |_, _, _| panic!("a color was computed for an empty clip"),
        )
        .unwrap();
}

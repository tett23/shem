//! The axial and radial shadings on the plates (docs/adr/0142).

use super::Planar;
use crate::color::fixture_proof_profile;
use crate::error::Result;
use crate::fixed::div_round;
use crate::pdf::Document;
use crate::render::{Session, tests::page_pdf};

/// Tint transforms that are far from linear, so that a plate that came
/// through the alternate space would miss the values of the tints.
const SPACES: &str = "/A [/Separation /SpotA /DeviceCMYK << /FunctionType 2 /Domain [0 1] \
     /C0 [0 0 0 0] /C1 [.3 1 0 0] /N 3 >>] \
     /All [/Separation /All /DeviceCMYK << /FunctionType 2 /Domain [0 1] \
     /C0 [0 0 0 0] /C1 [1 1 1 1] /N 1 >>] \
     /None [/Separation /None /DeviceCMYK << /FunctionType 2 /Domain [0 1] \
     /C0 [0 0 0 0] /C1 [1 1 1 1] /N 1 >>]";
const SEPARATION: &str = "[/Separation /SpotA /DeviceCMYK << /FunctionType 2 /Domain [0 1] \
     /C0 [0 0 0 0] /C1 [.3 1 0 0] /N 3 >>]";
const TWO_SPOTS: &str = "[/DeviceN [/SpotA /SpotB] /DeviceCMYK 5 0 R]";
const MIXED: &str = "[/DeviceN [/Black /SpotA /None /Cyan /SpotB] /DeviceCMYK 6 0 R]";

/// The tint transforms of `TWO_SPOTS` and `MIXED`: constants.
fn transforms() -> [String; 2] {
    [2, 5].map(|n: usize| {
        let program = format!("{{ {} .5 .5 .5 .5 }}", "pop ".repeat(n));
        format!(
            "<< /FunctionType 4 /Domain [{}] /Range [0 1 0 1 0 1 0 1] /Length {} >>\nstream\n{program}\nendstream",
            "0 1 ".repeat(n),
            program.len()
        )
    })
}

fn try_planes(media_box: &str, resources: &str, content: &str) -> Result<Planar> {
    let transforms = transforms();
    let data = page_pdf(
        media_box,
        resources,
        content,
        &[&transforms[0], &transforms[1]],
    );
    let doc = Document::parse(&data)?;
    let session = Session::new(&doc, 72)?;
    Ok(session
        .render_separations(0, Some(&fixture_proof_profile()))?
        .0)
}

fn planes(media_box: &str, resources: &str, content: &str) -> Planar {
    try_planes(media_box, resources, content).unwrap()
}

fn plane<'a>(page: &'a Planar, name: &str) -> &'a [u16] {
    let plane = page.planes.iter().find(|p| p.name == name.as_bytes());
    &plane.unwrap_or_else(|| panic!("no plate {name}")).samples
}

/// Tenths as the operands of a PDF array.
fn array(tenths: &[i128]) -> String {
    let values: Vec<_> = tenths
        .iter()
        .map(|v| format!("{}.{}", v / 10, v % 10))
        .collect();
    format!("[{}]", values.join(" "))
}

fn linear(from: &[i128], to: &[i128]) -> String {
    format!(
        "<< /FunctionType 2 /Domain [0 1] /C0 {} /C1 {} /N 1 >>",
        array(from),
        array(to)
    )
}

/// The color spaces with the plates of their components.
type Case = (
    &'static str,
    &'static [Option<&'static str>],
    [i128; 5],
    [i128; 5],
);
const CASES: [Case; 4] = [
    (
        "/DeviceCMYK",
        &[Some("C"), Some("M"), Some("Y"), Some("K")],
        [10, 0, 2, 1, 0],
        [0, 6, 2, 10, 0],
    ),
    (
        SEPARATION,
        &[Some("SpotA")],
        [1, 0, 0, 0, 0],
        [9, 0, 0, 0, 0],
    ),
    (
        TWO_SPOTS,
        &[Some("SpotA"), Some("SpotB")],
        [0, 10, 0, 0, 0],
        [10, 3, 0, 0, 0],
    ),
    (
        MIXED,
        &[Some("K"), Some("SpotA"), None, Some("C"), Some("SpotB")],
        [0, 10, 10, 2, 5],
        [7, 0, 0, 8, 5],
    ),
];

/// The largest distance of the plates from the values that `amount` gives
/// for each pixel and component, in 16-bit steps and, rounded as the PNG
/// plates are, in 8-bit steps.
fn distance(
    page: &Planar,
    case: &Case,
    position: impl Fn(usize, usize) -> (i128, i128),
) -> [u16; 2] {
    let (_, plates, from, to) = case;
    let mut largest = [0, 0];
    for (i, name) in plates.iter().enumerate() {
        let Some(name) = name else { continue };
        for (index, &sample) in plane(page, name).iter().enumerate() {
            let (n, d) = position(index % page.width, index / page.width);
            let numerator = from[i] * d + (to[i] - from[i]) * n;
            let expected = div_round(numerator * 65535, 10 * d) as u16;
            let expected8 = div_round(numerator * 255, 10 * d) as u8;
            let sample8 = crate::transparency::to_u8(sample);
            largest[0] = largest[0].max(sample.abs_diff(expected));
            largest[1] = largest[1].max(u16::from(sample8.abs_diff(expected8)));
        }
    }
    largest
}

fn gradient(kind: u8, space: &str, coords: &str, extend: &str, function: &str) -> String {
    format!(
        "/Shading << /S << /ShadingType {kind} /ColorSpace {space} /Coords [{coords}] \
         /Extend [{extend}] /Function {function} >> >>"
    )
}

#[test]
fn adr0142_i1_axial_plates_are_the_interpolated_components() {
    for case in &CASES {
        let (space, plates, from, to) = case;
        let n = plates.len();
        let resources = gradient(
            2,
            space,
            "0 0 200 0",
            "false false",
            &linear(&from[..n], &to[..n]),
        );
        let page = planes("0 0 200 2", &resources, "/S sh");
        let largest = distance(&page, case, |x, _| (2 * x as i128 + 1, 400));
        println!("axial {} components: {largest:?}", n);
        assert!(largest[0] <= 1 && largest[1] <= 1, "{space}: {largest:?}");
    }
}

#[test]
fn adr0142_i1_concentric_plates_are_the_interpolated_components() {
    for case in &CASES {
        let (space, plates, from, to) = case;
        let n = plates.len();
        let resources = gradient(
            3,
            space,
            "50 50 0 50 50 80",
            "true true",
            &linear(&from[..n], &to[..n]),
        );
        let page = planes("0 0 100 100", &resources, "/S sh");
        // The distance of a center over the radius, in 2^-40.
        let largest = distance(&page, case, |x, y| {
            let half = |v: usize| (2 * v as i128 + 1 - 100).pow(2) as u128;
            let doubled = ((half(x) + half(y)) << 80).isqrt() as i128;
            (doubled, 160 << 40)
        });
        println!("concentric {} components: {largest:?}", n);
        assert!(largest[0] <= 1 && largest[1] <= 1, "{space}: {largest:?}");
    }
}

#[test]
fn adr0142_i1_two_circles_plates_are_the_interpolated_components() {
    // Circles of centers (20 + 40 s, 50) and radii 100 s: the point of
    // (px, py) from the first center has 8400 s² + 80 px s − (px² + py²) = 0.
    for case in &CASES {
        let (space, plates, from, to) = case;
        let n = plates.len();
        let resources = gradient(
            3,
            space,
            "20 50 0 60 50 100",
            "true true",
            &linear(&from[..n], &to[..n]),
        );
        let page = planes("0 0 100 100", &resources, "/S sh");
        let largest = distance(&page, case, |x, y| {
            // Twice the coordinates keep the centers whole.
            let (px, py) = (2 * x as i128 + 1 - 40, 2 * y as i128 + 1 - 100);
            let half_b = 40 * px;
            let disc = half_b * half_b + 8400 * (px * px + py * py);
            let root = ((disc as u128) << 60).isqrt() as i128;
            (root - (half_b << 30), (2 * 8400) << 30)
        });
        println!("two circles {} components: {largest:?}", n);
        assert!(largest[0] <= 1 && largest[1] <= 1, "{space}: {largest:?}");
    }
}

#[test]
fn adr0142_i1_stitched_stops_and_a_domain() {
    let function = "<< /FunctionType 3 /Domain [0 1] /Bounds [.25] /Encode [0 1 0 1] /Functions [ \
         << /FunctionType 2 /Domain [0 1] /C0 [0 0] /C1 [1 .5] /N 1 >> \
         << /FunctionType 2 /Domain [0 1] /C0 [1 .5] /C1 [0 .5] /N 1 >> ] >>";
    let resources = gradient(2, TWO_SPOTS, "0 0 8 0", "false false", function);
    let page = planes("0 0 8 1", &resources, "/S sh");
    let sixteenths = |v: [u32; 8]| v.map(|n| (n * 65535 / 48) as u16);
    for (name, expected) in [
        ("SpotA", sixteenths([12, 36, 44, 36, 28, 20, 12, 4])),
        ("SpotB", sixteenths([6, 18, 24, 24, 24, 24, 24, 24])),
    ] {
        for (got, want) in plane(&page, name).iter().zip(expected) {
            assert!(got.abs_diff(want) <= 1, "{name}: {got} {want}");
        }
    }
    // A domain of [1 3] of a function of [0 4].
    let resources = format!(
        "/Shading << /S << /ShadingType 2 /ColorSpace {SEPARATION} /Coords [0 0 2 0] /Domain [1 3] \
         /Function << /FunctionType 2 /Domain [0 4] /C0 [0] /C1 [.25] /N 1 >> >> >>"
    );
    let page = planes("0 0 2 1", &resources, "/S sh");
    for (got, want) in plane(&page, "SpotA").iter().zip([24576u16, 40959]) {
        assert!(got.abs_diff(want) <= 1, "{got} {want}");
    }
}

/// `sh` of one color over a clip.
fn flat(space: &str, tenths: &[i128], setup: &str) -> Planar {
    let shading = gradient(2, space, "0 0 6 0", "true true", &linear(tenths, tenths));
    planes(
        "0 0 6 3",
        &format!("/ColorSpace << {SPACES} >> {GSTATES} {shading}"),
        &format!("{BACKDROP} q {setup} 1.5 .25 3 1.5 re W n /S sh Q"),
    )
}

const GSTATES: &str = "/ExtGState << /Over0 << /OP true /OPM 0 /ca .4 >> /Over1 << /op true /OPM 1 >> \
     /Stroke << /OP true /op false /OPM 1 >> >>";
const BACKDROP: &str = "1 .5 .25 .75 k 0 0 6 3 re f /Over1 gs /A cs .6 scn 0 0 4 3 re f \
     /Stroke gs";

/// The same color as a fill of the clip.
fn filled(space: &str, tenths: &[i128], setup: &str) -> Planar {
    let values = array(tenths);
    planes(
        "0 0 6 3",
        &format!("/ColorSpace << {SPACES} /X {space} >> {GSTATES}"),
        &format!(
            "{BACKDROP} q {setup} /X cs {} scn 1.5 .25 3 1.5 re f Q",
            values.trim_matches(['[', ']'])
        ),
    )
}

#[test]
fn adr0142_i2_a_flat_shading_is_the_fill_of_its_clip() {
    for (space, plates, from, _) in &CASES {
        let tenths = &from[..plates.len()];
        // Under OPM 1, DeviceCMYK differs: adr0142_i3.
        let setups: &[&str] = if *space == "/DeviceCMYK" {
            &["", "/Over0 gs", "/Stroke gs"]
        } else {
            &["", "/Over0 gs", "/Over1 gs", "/Stroke gs"]
        };
        for setup in setups {
            assert_eq!(
                flat(space, tenths, setup),
                filled(space, tenths, setup),
                "{space} {setup}"
            );
        }
    }
}

#[test]
fn adr0142_i3_opm1_paints_the_zero_components_of_a_shading() {
    let resources = format!(
        "/ColorSpace << {SPACES} >> /ExtGState << /Over << /op true /OPM 1 >> >> {}",
        gradient(
            2,
            "/DeviceCMYK",
            "0 0 2 0",
            "false false",
            &linear(&[0, 0, 0, 10], &[0, 0, 0, 10])
        )
    );
    let page = planes(
        "0 0 2 1",
        &resources,
        "1 0 0 0 k 0 0 2 1 re f /Over gs /A cs 1 scn 0 0 2 1 re f 0 0 1 1 re W n /S sh",
    );
    assert_eq!(plane(&page, "C"), [0, 65535]);
    assert_eq!(plane(&page, "K"), [65535, 0]);
    assert_eq!(plane(&page, "SpotA"), [65535, 65535]);
}

#[test]
fn adr0142_i3_knockout_and_overprint_of_the_other_plates() {
    let run = |state: &str| {
        planes(
            "0 0 1 1",
            &format!(
                "/ColorSpace << {SPACES} >> /ExtGState << /Over << /op true >> /Line << /OP true /op false >> >> {}",
                gradient(
                    2,
                    "[/Separation /SpotC /DeviceCMYK << /FunctionType 2 /Domain [0 1] /C0 [0 0 0 0] /C1 [1 0 1 0] /N 1 >>]",
                    "0 0 1 0",
                    "false false",
                    &linear(&[0], &[10])
                )
            ),
            &format!(
                "1 0 0 0 k 0 0 1 1 re f /Over gs /A cs 1 scn 0 0 1 1 re f /Line gs {state} /S sh"
            ),
        )
    };
    for (state, others) in [("", 0), ("/Over gs", 65535)] {
        let page = run(state);
        assert_eq!(plane(&page, "C"), [others]);
        assert_eq!(plane(&page, "SpotA"), [others]);
        assert_eq!(plane(&page, "SpotC"), [32768]);
    }
}

#[test]
fn adr0142_i4_pixels_that_the_shading_does_not_paint_keep_their_plates() {
    let run = |extend: &str, bbox: &str| {
        let resources = format!(
            "/Shading << /S << /ShadingType 2 /ColorSpace {SEPARATION} /Coords [1 0 3 0] \
             /Extend [{extend}] {bbox} /Function {} >> >>",
            linear(&[2], &[8])
        );
        planes("0 0 5 1", &resources, "1 0 0 0 k 0 0 5 1 re f /S sh")
    };
    let full = 65535;
    // .2, .35, .65 and .8 of 65535.
    let [lo, a, b, hi] = [13107, 22937, 42598, 52428];
    for (extend, bbox, cyan, spot) in [
        ("false false", "", [full, 0, 0, full, full], [0, a, b, 0, 0]),
        ("true false", "", [0, 0, 0, full, full], [lo, a, b, 0, 0]),
        ("false true", "", [full, 0, 0, 0, 0], [0, a, b, hi, hi]),
        ("true true", "", [0, 0, 0, 0, 0], [lo, a, b, hi, hi]),
        (
            "true true",
            "/BBox [2 0 4 1]",
            [full, full, 0, 0, full],
            [0, 0, b, hi, 0],
        ),
    ] {
        let page = run(extend, bbox);
        assert_eq!(plane(&page, "C"), cyan, "{extend} {bbox}");
        for (got, want) in plane(&page, "SpotA").iter().zip(spot) {
            assert!(got.abs_diff(want) <= 1, "{extend} {bbox}: {got} {want}");
        }
    }
    // A ring between the circles of radii 1 and 2 around (.5, .5): the
    // centers are 0, 1, 2 and 3 away from its center.
    for (extend, cyan, spot) in [
        ("false false", [full, 0, 0, full], [0, lo, hi, 0]),
        ("true false", [0, 0, 0, full], [lo, lo, hi, 0]),
        ("false true", [full, 0, 0, 0], [0, lo, hi, hi]),
        ("true true", [0, 0, 0, 0], [lo, lo, hi, hi]),
    ] {
        let resources = gradient(
            3,
            SEPARATION,
            ".5 .5 1 .5 .5 2",
            extend,
            &linear(&[2], &[8]),
        );
        let page = planes("0 0 4 1", &resources, "1 0 0 0 k 0 0 4 1 re f /S sh");
        assert_eq!(plane(&page, "C"), cyan, "radial {extend}");
        for (got, want) in plane(&page, "SpotA").iter().zip(spot) {
            assert!(got.abs_diff(want) <= 1, "radial {extend}: {got} {want}");
        }
    }
    // Outside the clip.
    let resources = gradient(2, SEPARATION, "0 0 3 0", "true true", &linear(&[2], &[8]));
    let page = planes(
        "0 0 3 1",
        &resources,
        "1 0 0 0 k 0 0 3 1 re f 1 0 1 1 re W n /S sh",
    );
    assert_eq!(plane(&page, "C"), [full, 0, full]);
    assert_eq!(plane(&page, "SpotA"), [0, 32768, 0]);
}

#[test]
fn adr0142_i5_all_reaches_every_plate_and_none_no_plate() {
    let run = |name: &str| {
        let space = format!(
            "[/Separation /{name} /DeviceCMYK << /FunctionType 2 /Domain [0 1] /C0 [0 0 0 0] /C1 [1 1 1 1] /N 1 >>]"
        );
        let shading = gradient(2, &space, "0 0 1 0", "true true", &linear(&[5], &[5]));
        // The plate of the spot appears only after the shading.
        planes(
            "0 0 2 1",
            &format!("/ColorSpace << {SPACES} >> {shading}"),
            "1 0 0 0 k 0 0 2 1 re f /S sh /A cs 1 scn 1 0 1 1 re f",
        )
    };
    let all = run("All");
    for name in ["C", "M", "Y", "K"] {
        assert_eq!(plane(&all, name), [32768, 0], "{name}");
    }
    assert_eq!(plane(&all, "SpotA"), [32768, 65535]);
    let none = run("None");
    assert_eq!(plane(&none, "C"), [65535, 0]);
    assert_eq!(plane(&none, "K"), [0, 0]);
    assert_eq!(plane(&none, "SpotA"), [0, 65535]);
}

#[test]
fn adr0142_i6_an_isolated_cmyk_group_takes_a_cmyk_shading() {
    let run = |paint: &str, space: &str, n: usize| {
        let content = format!("/Half gs 0 0 1 1 re W n {paint}");
        let form = format!(
            "<< /Type /XObject /Subtype /Form /BBox [0 0 2 1] \
             /Group << /S /Transparency /CS /DeviceCMYK /I true >> /Length {} >>\nstream\n{content}\nendstream",
            content.len()
        );
        let tenths = [0, 10, 0, 5];
        let resources = format!(
            "/XObject << /G 5 0 R >> /ExtGState << /Half << /ca .5 >> >> {}",
            gradient(
                2,
                space,
                "0 0 2 0",
                "true true",
                &linear(&tenths[..n], &tenths[..n])
            )
        );
        let data = page_pdf(
            "0 0 2 1",
            &resources,
            "1 0 0 0 k 0 0 2 1 re f /G Do",
            &[&form],
        );
        let doc = Document::parse(&data)?;
        let session = Session::new(&doc, 72)?;
        session
            .render_separations(0, Some(&fixture_proof_profile()))
            .map(|(page, _)| page)
    };
    let fill = run("0 1 0 .5 k 0 0 1 1 re f", "/DeviceCMYK", 4).unwrap();
    let shading = run("/S sh", "/DeviceCMYK", 4).unwrap();
    assert_eq!(shading, fill);
    assert_eq!(plane(&shading, "M"), [32768, 0]);
    let error = run("/S sh", SEPARATION, 1).unwrap_err();
    assert!(error.message().contains("non-process plates"), "{error}");
}

#[test]
fn adr0142_i7_other_shadings_stop_the_page() {
    let unit = linear(&[0, 0, 0], &[10, 10, 10]);
    let gray = linear(&[0], &[10]);
    let cmyk = linear(&[0, 0, 0, 0], &[10, 10, 10, 10]);
    let lab = "[/Lab << /WhitePoint [.9642 1 .8249] >>]";
    for (resources, expected) in [
        (
            gradient(2, "/DeviceRGB", "0 0 1 0", "true true", &unit),
            "a shading color space other than DeviceCMYK, Separation and DeviceN",
        ),
        (
            gradient(3, lab, "0 0 0 0 0 1", "true true", &unit),
            "a shading color space other than DeviceCMYK, Separation and DeviceN",
        ),
        (
            gradient(2, "/DeviceGray", "0 0 1 0", "true true", &gray),
            "a shading color space other than DeviceCMYK, Separation and DeviceN",
        ),
        (
            format!(
                "/ColorSpace << /DefaultCMYK {MIXED_CMYK} >> {}",
                gradient(2, "/DeviceCMYK", "0 0 1 0", "true true", &cmyk)
            ),
            "a DeviceCMYK shading with DefaultCMYK",
        ),
        (
            "/Shading << /S << /ShadingType 1 /ColorSpace [/DeviceN [/SpotA /SpotB] /DeviceCMYK 5 0 R] \
             /Function 7 0 R >> >>"
                .to_string(),
            "a shading of type 1",
        ),
        (
            "/Shading << /S 9 0 R >>".to_string(),
            "a shading of type 4",
        ),
    ] {
        let transforms = transforms();
        let identity = |n: usize| {
            let unit = "0 1 ".repeat(n);
            format!("<< /FunctionType 4 /Domain [{unit}] /Range [{unit}] /Length 4 >>\nstream\n{{  }}\nendstream")
        };
        let mesh = "<< /ShadingType 4 /ColorSpace /DeviceCMYK /BitsPerCoordinate 8 \
             /BitsPerComponent 8 /BitsPerFlag 8 /Decode [0 1 0 1 0 1 0 1 0 1 0 1] \
             /Length 0 >>\nstream\n\nendstream";
        let data = page_pdf(
            "0 0 1 1",
            &resources,
            "/S sh",
            &[
                &transforms[0],
                &transforms[1],
                &identity(2),
                &identity(4),
                mesh,
            ],
        );
        let doc = Document::parse(&data).unwrap();
        let session = Session::new(&doc, 72).unwrap();
        let error = session
            .render_separations(0, Some(&fixture_proof_profile()))
            .unwrap_err();
        assert!(
            error
                .message()
                .contains(&format!("unsupported in page separations: {expected}")),
            "{error}"
        );
    }
}

/// A space of four components that is not DeviceCMYK.
const MIXED_CMYK: &str = "[/DeviceN [/Cyan /Magenta /Yellow /Black] /DeviceCMYK \
     8 0 R]";

#[test]
fn adr0142_i7_production_stops_on_undeclared_spots_and_finishing_all() {
    let run = |space: &str, clip: &str, finishes: bool| {
        let transforms = transforms();
        let data = page_pdf(
            "0 0 2 1",
            &gradient(2, space, "0 0 2 0", "true true", &linear(&[5], &[5])),
            &format!("{clip} /S sh"),
            &[&transforms[0]],
        );
        let doc = Document::parse(&data).unwrap();
        let session = Session::new(&doc, 72).unwrap();
        session
            .render_rip_page(
                0,
                Some(&fixture_proof_profile()),
                &Default::default(),
                finishes,
                &Default::default(),
            )
            .map(|_| ())
    };
    let error = run(SEPARATION, "", false).unwrap_err();
    assert!(
        error
            .message()
            .contains("undeclared production plate SpotA"),
        "{error}"
    );
    let all = "[/Separation /All /DeviceCMYK << /FunctionType 2 /Domain [0 1] \
         /C0 [0 0 0 0] /C1 [1 1 1 1] /N 1 >>]";
    assert!(run(all, "", false).is_ok());
    let error = run(all, "", true).unwrap_err();
    assert!(error.message().contains("Separation All"), "{error}");
    assert!(run(all, "5 0 1 1 re W n", true).is_ok());
}

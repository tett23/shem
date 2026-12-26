//! ICC profiles and rendering intents of docs/adr/0066.
//!
//! The profiles are built here: the tags that the conversions read, with
//! values in the encodings of ICC.1.

use super::*;
use crate::fixed::{Fixed, math};
use crate::pdf::tests::build_pdf_bytes;

fn n(s: &str) -> Fixed {
    Fixed::parse(s.as_bytes()).unwrap()
}

// --- Profiles

/// A tag of type `kind` with its body after the reserved bytes.
pub(crate) fn tag(kind: &[u8; 4], body: &[u8]) -> Vec<u8> {
    let mut out = kind.to_vec();
    out.extend([0; 4]);
    out.extend(body);
    out
}

fn s15(v: i32) -> [u8; 4] {
    v.to_be_bytes()
}

/// An `XYZType` of values in units of 2^−16.
pub(crate) fn xyz(v: [i32; 3]) -> Vec<u8> {
    tag(b"XYZ ", &v.iter().flat_map(|&x| s15(x)).collect::<Vec<_>>())
}

/// A `curveType` of a table.
pub(crate) fn curv(entries: &[u16]) -> Vec<u8> {
    let mut body = (entries.len() as u32).to_be_bytes().to_vec();
    body.extend(entries.iter().flat_map(|e| e.to_be_bytes()));
    tag(b"curv", &body)
}

/// A `curveType` of a power `gamma / 256`.
pub(crate) fn curv_gamma(gamma: u16) -> Vec<u8> {
    let mut body = 1u32.to_be_bytes().to_vec();
    body.extend(gamma.to_be_bytes());
    tag(b"curv", &body)
}

/// A `parametricCurveType` of a kind and its parameters in units of 2^−16.
pub(crate) fn para(kind: u16, params: &[i32]) -> Vec<u8> {
    let mut body = kind.to_be_bytes().to_vec();
    body.extend([0; 2]);
    body.extend(params.iter().flat_map(|&p| s15(p)));
    tag(b"para", &body)
}

/// Pads a tag to four bytes.
fn padded(mut v: Vec<u8>) -> Vec<u8> {
    v.resize(v.len().div_ceil(4) * 4, 0);
    v
}

/// A `lut16Type` of `inputs` channels to three, with identity tables of two
/// entries and a CLUT of `grid` points on each side.
pub(crate) fn lut16(inputs: u8, grid: u8, clut: &[u16]) -> Vec<u8> {
    assert_eq!(clut.len(), usize::from(grid).pow(u32::from(inputs)) * 3);
    let mut body = vec![inputs, 3, grid, 0];
    // The identity matrix.
    for i in 0..9 {
        body.extend(s15(if i % 4 == 0 { 0x10000 } else { 0 }));
    }
    body.extend(2u16.to_be_bytes());
    body.extend(2u16.to_be_bytes());
    let identity = |count: u8| (0..count).flat_map(|_| [0u8, 0, 0xff, 0xff]);
    body.extend(identity(inputs));
    body.extend(clut.iter().flat_map(|v| v.to_be_bytes()));
    body.extend(identity(3));
    tag(b"mft2", &body)
}

/// A `lutAtoBType` of `inputs` channels to three: identity A and B curves
/// around a CLUT of `grid` points on each side, of 16-bit values.
pub(crate) fn lut_atob(inputs: u8, grid: u8, clut: &[u16]) -> Vec<u8> {
    assert_eq!(clut.len(), usize::from(grid).pow(u32::from(inputs)) * 3);
    let identity = curv(&[]);
    let curves =
        |count: u8| -> Vec<u8> { (0..count).flat_map(|_| padded(identity.clone())).collect() };
    let b_curves = curves(3);
    let mut clut_bytes = vec![0u8; 16];
    clut_bytes[..usize::from(inputs)].fill(grid);
    clut_bytes.extend([2, 0, 0, 0]);
    clut_bytes.extend(clut.iter().flat_map(|v| v.to_be_bytes()));
    let clut_bytes = padded(clut_bytes);
    let a_curves = curves(inputs);
    let header = 32u32;
    let b = header;
    let clut_at = b + b_curves.len() as u32;
    let a = clut_at + clut_bytes.len() as u32;
    let mut body = vec![inputs, 3, 0, 0];
    for offset in [b, 0, 0, clut_at, a] {
        body.extend(offset.to_be_bytes());
    }
    body.extend(b_curves);
    body.extend(clut_bytes);
    body.extend(a_curves);
    tag(b"mAB ", &body)
}

/// A profile of a class, a color space, a PCS and a major version, with
/// its tags.
pub(crate) fn profile(
    class: &[u8; 4],
    space: &[u8; 4],
    pcs: &[u8; 4],
    version: u8,
    tags: &[(&[u8; 4], Vec<u8>)],
) -> Vec<u8> {
    let table = 4 + 12 * tags.len();
    let mut data = Vec::new();
    let mut entries = Vec::new();
    for (signature, body) in tags {
        let at = 128 + table + data.len();
        entries.push((**signature, at as u32, body.len() as u32));
        data.extend(padded(body.clone()));
    }
    let size = 128 + table + data.len();
    let mut out = vec![0u8; 128];
    out[0..4].copy_from_slice(&(size as u32).to_be_bytes());
    out[8] = version;
    out[12..16].copy_from_slice(class);
    out[16..20].copy_from_slice(space);
    out[20..24].copy_from_slice(pcs);
    out[36..40].copy_from_slice(b"acsp");
    // The illuminant of the PCS, D50.
    out[68..80].copy_from_slice(&[0, 0, 0xf6, 0xd6, 0, 1, 0, 0, 0, 0, 0xd3, 0x2d]);
    out.extend((tags.len() as u32).to_be_bytes());
    for (signature, at, len) in entries {
        out.extend(signature);
        out.extend(at.to_be_bytes());
        out.extend(len.to_be_bytes());
    }
    out.extend(data);
    out
}

/// The D50 white in units of 2^−16.
pub(crate) const D50: [i32; 3] = [0xf6d6, 0x10000, 0xd32d];

/// The colorants of sRGB adapted to D50, in units of 2^−16.
const SRGB_COLORANTS: [[i32; 3]; 3] = [
    [0x6fa2, 0x38f5, 0x0390],
    [0x6299, 0xb785, 0x18da],
    [0x24a0, 0x0f84, 0xb6cf],
];

/// The linear value of an sRGB-encoded value.
fn srgb_decode(v: Fixed) -> Fixed {
    if v <= n("0.04045") {
        return v.checked_div(n("12.92")).unwrap();
    }
    let base = v
        .checked_add(n("0.055"))
        .unwrap()
        .checked_div(n("1.055"))
        .unwrap();
    math::pow(base, n("2.4")).unwrap()
}

/// An RGB profile of the sRGB colorants and a curve for every channel.
pub(crate) fn rgb_profile(version: u8, curve: Vec<u8>) -> Vec<u8> {
    profile(
        b"mntr",
        b"RGB ",
        b"XYZ ",
        version,
        &[
            (b"wtpt", xyz(D50)),
            (b"rXYZ", xyz(SRGB_COLORANTS[0])),
            (b"gXYZ", xyz(SRGB_COLORANTS[1])),
            (b"bXYZ", xyz(SRGB_COLORANTS[2])),
            (b"rTRC", curve.clone()),
            (b"gTRC", curve.clone()),
            (b"bTRC", curve),
        ],
    )
}

/// The sRGB profile of version 2: a table of 1024 entries.
pub(crate) fn srgb_v2() -> Vec<u8> {
    let table: Vec<u16> = (0..1024)
        .map(|i| {
            let v = Fixed::from_int(i).unwrap().checked_div(n("1023")).unwrap();
            let linear = srgb_decode(v);
            crate::fixed::round_shift(i128::from(linear.raw()) * 65535, 32) as u16
        })
        .collect();
    rgb_profile(2, curv(&table))
}

/// The sRGB profile of version 4: a parametric curve of type 3.
pub(crate) fn srgb_v4() -> Vec<u8> {
    rgb_profile(4, para(3, &[0x26666, 0xf2a7, 0x0d59, 0x13d0, 0x0a5b]))
}

/// A gray profile of a curve.
pub(crate) fn gray_profile(curve: Vec<u8>) -> Vec<u8> {
    profile(
        b"mntr",
        b"GRAY",
        b"XYZ ",
        4,
        &[(b"wtpt", xyz(D50)), (b"kTRC", curve)],
    )
}

/// The 16-bit PCS XYZ (lut16Type, lutAtoBType) of `y` times the D50 white.
fn pcs_gray(y: (u32, u32)) -> [u16; 3] {
    D50.map(|w| (u64::from(w as u32) * u64::from(y.0) * 0x8000 / (0x10000 * u64::from(y.1))) as u16)
}

/// A CLUT of `grid^inputs` points that all have the same output.
fn constant_clut(inputs: u32, grid: usize, value: [u16; 3]) -> Vec<u16> {
    (0..grid.pow(inputs)).flat_map(|_| value).collect()
}

/// A CMYK printer profile whose intents give gray 0.5 (`A2B0`), 0.2
/// (`A2B1`) and 0.05 (`A2B2`, if `saturation`) of the white.
fn cmyk_lut16(saturation: bool) -> Vec<u8> {
    let mut tags = vec![
        (b"wtpt", xyz(D50)),
        (b"A2B0", lut16(4, 2, &constant_clut(4, 2, pcs_gray((1, 2))))),
        (b"A2B1", lut16(4, 2, &constant_clut(4, 2, pcs_gray((1, 5))))),
    ];
    if saturation {
        tags.push((
            b"A2B2",
            lut16(4, 2, &constant_clut(4, 2, pcs_gray((1, 20)))),
        ));
    }
    profile(b"prtr", b"CMYK", b"XYZ ", 2, &tags)
}

/// A CMYK printer profile of `lutAtoBType` tags, as [`cmyk_lut16`].
fn cmyk_atob() -> Vec<u8> {
    profile(
        b"prtr",
        b"CMYK",
        b"XYZ ",
        4,
        &[
            (b"wtpt", xyz(D50)),
            (
                b"A2B0",
                lut_atob(4, 2, &constant_clut(4, 2, pcs_gray((1, 2)))),
            ),
            (
                b"A2B1",
                lut_atob(4, 2, &constant_clut(4, 2, pcs_gray((1, 5)))),
            ),
        ],
    )
}

// --- Documents

/// A 4 × 4 page with `content`, the color space `/C` of `[/ICCBased 5 0 R]`
/// whose stream has `dict` and the compressed `profile`, and `extra`
/// objects from 6.
fn icc_pdf(profile: &[u8], dict: &str, resources: &str, content: &str, extra: &[&str]) -> Vec<u8> {
    let z = crate::png::zlib(profile);
    let mut stream = format!(
        "<< {dict} /Length {} /Filter /FlateDecode >>\nstream\n",
        z.len()
    )
    .into_bytes();
    stream.extend(z);
    stream.extend(b"\nendstream");
    let mut objects = vec![
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 4 4] /Resources << /ColorSpace << /C [/ICCBased 5 0 R] >> {resources} >> /Contents 4 0 R >>"
        )
        .into_bytes(),
        format!("<< /Length {} >>\nstream\n{content}\nendstream", content.len()).into_bytes(),
        stream,
    ];
    objects.extend(extra.iter().map(|o| o.as_bytes().to_vec()));
    build_pdf_bytes(&objects, "")
}

/// The pixel at (1, 1) of an [`icc_pdf`].
fn pixel_of(profile: &[u8], dict: &str, resources: &str, content: &str) -> [u8; 3] {
    crate::render::tests::render_pdf(&icc_pdf(profile, dict, resources, content, &[]), 72)
        .unwrap()
        .pixel(1, 1)
}

/// The color of `components` of `/C` through a fill.
fn fill(profile: &[u8], dict: &str, components: &str) -> [u8; 3] {
    pixel_of(
        profile,
        dict,
        "",
        &format!("/C cs {components} scn 0 0 4 4 re f"),
    )
}

/// The space `[/ICCBased 5 0 R]` of a document of the profile.
pub(crate) fn space_of(profile: &[u8], dict: &str) -> (crate::pdf::Document, ColorSpace) {
    let doc = crate::pdf::Document::parse(&icc_pdf(profile, dict, "", "", &[])).unwrap();
    let space = ColorSpace::load(
        &doc,
        &crate::pdf::parse_object_bytes(b"[/ICCBased 5 0 R]").unwrap(),
    )
    .unwrap();
    (doc, space)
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

/// The 8-bit sRGB of a linear gray.
fn srgb_gray(v: Fixed) -> [u8; 3] {
    [component(srgb_encode(v).unwrap()); 3]
}

// --- I1: an sRGB profile is the device RGB

fn assert_srgb_profile(profile: &[u8]) {
    let (_doc, space) = space_of(profile, "/N 3");
    let mut random = Random(0x9e37_79b9_7f4a_7c15);
    for _ in 0..500 {
        let v = [random.unit(), random.unit(), random.unit()];
        let got = space.rgb(&v).unwrap();
        assert!(close(got, rgb(v), 1), "{v:?}: {got:?} {:?}", rgb(v));
    }
    for v in [[Fixed::ZERO; 3], [Fixed::ONE; 3]] {
        assert_eq!(space.rgb(&v).unwrap(), rgb(v));
    }
}

#[test]
fn adr0066_i1_an_srgb_profile_of_version_2_is_the_device_rgb() {
    assert_srgb_profile(&srgb_v2());
}

#[test]
fn adr0066_i1_an_srgb_profile_of_version_4_is_the_device_rgb() {
    assert_srgb_profile(&srgb_v4());
    assert!(close(
        fill(&srgb_v4(), "/N 3", "0.2 0.4 0.6"),
        [51, 102, 153],
        1
    ));
}

#[test]
fn adr0066_i1_the_profile_is_read() {
    // A linear curve is not sRGB: the middle gray is lighter.
    let linear = rgb_profile(4, curv(&[]));
    let (_doc, space) = space_of(&linear, "/N 3");
    let half = [n("0.5"); 3];
    assert!(close(space.rgb(&half).unwrap(), srgb_gray(n("0.5")), 1));
}

// --- I2: a gray profile of gamma 1 is the sRGB transfer

#[test]
fn adr0066_i2_a_gray_profile_of_gamma_1_is_the_srgb_transfer() {
    for curve in [curv(&[]), curv_gamma(0x100)] {
        let (_doc, space) = space_of(&gray_profile(curve), "/N 1");
        let mut random = Random(0x2545_f491_4f6c_dd1d);
        for _ in 0..500 {
            let g = random.unit();
            let got = space.rgb(&[g]).unwrap();
            assert!(close(got, srgb_gray(g), 1), "{g:?}: {got:?}");
        }
    }
}

#[test]
fn adr0066_i2_a_gray_profile_of_gamma_2_2_keeps_its_transfer() {
    // The gray of Golem: the curve 0x0233 / 256 differs from the reading by
    // N by at most 9 (docs/adr/0066).
    let (_doc, space) = space_of(&gray_profile(curv_gamma(0x0233)), "/N 1");
    let differences: Vec<i32> = (0..=255)
        .map(|v| {
            let g = Fixed::from_int(v).unwrap().checked_div(n("255")).unwrap();
            let rgb = space.rgb(&[g]).unwrap();
            // A gray, up to the rounding of the adaptation to D65.
            assert!(close(rgb, [rgb[1]; 3], 1), "{v}: {rgb:?}");
            rgb.iter()
                .map(|&c| i32::from(c) - v as i32)
                .max_by_key(|d| d.abs())
                .unwrap()
        })
        .collect();
    assert_eq!(differences[0], 0);
    assert_eq!(differences[255], 0);
    assert!(differences.iter().all(|d| d.abs() <= 9), "{differences:?}");
    assert!(differences.iter().any(|&d| d != 0), "{differences:?}");
}

// --- I4: the intents select the tags, the same on every machine

/// The color of `0.1 0.2 0.3 0.4` of a CMYK profile under an intent.
fn under(profile: &[u8], intent: &str) -> [u8; 3] {
    pixel_of(
        profile,
        "/N 4",
        "",
        &format!("/{intent} ri /C cs 0.1 0.2 0.3 0.4 scn 0 0 4 4 re f"),
    )
}

#[test]
fn adr0066_i4_perceptual_takes_a2b0_of_a_lut16_profile() {
    let profile = cmyk_lut16(true);
    let perceptual = under(&profile, "Perceptual");
    assert_eq!(perceptual, under(&profile, "Perceptual"));
    assert_eq!(perceptual, [188, 188, 188]);
    assert!(close(perceptual, srgb_gray(n("0.5")), 1));
    assert_eq!(under(&profile, "Saturation"), [63, 63, 63]);
    assert!(close(
        under(&profile, "Saturation"),
        srgb_gray(n("0.05")),
        1
    ));
}

#[test]
fn adr0066_i4_relative_colorimetric_takes_a2b1_of_a_lut_atob_profile() {
    let profile = cmyk_atob();
    let relative = under(&profile, "RelativeColorimetric");
    assert_eq!(relative, under(&profile, "RelativeColorimetric"));
    assert_eq!(relative, [124, 124, 124]);
    assert!(close(relative, srgb_gray(n("0.2")), 1));
    assert_eq!(under(&profile, "Perceptual"), [188, 188, 188]);
    // The default intent is RelativeColorimetric.
    assert_eq!(
        pixel_of(
            &profile,
            "/N 4",
            "",
            "/C cs 0.1 0.2 0.3 0.4 scn 0 0 4 4 re f"
        ),
        relative
    );
}

#[test]
fn adr0066_i4_saturation_without_a2b2_takes_a2b0() {
    let profile = cmyk_lut16(false);
    assert_eq!(under(&profile, "Saturation"), under(&profile, "Perceptual"));
    assert_eq!(under(&profile, "Saturation"), [188, 188, 188]);
}

#[test]
fn adr0066_i4_an_intent_set_after_the_color_changes_the_color() {
    let profile = cmyk_lut16(true);
    let content = "/C cs 0 0 0 0 scn /Perceptual ri 0 0 4 4 re f";
    assert_eq!(pixel_of(&profile, "/N 4", "", content), [188, 188, 188]);
    // ExtGState RI is ri.
    assert_eq!(
        pixel_of(
            &profile,
            "/N 4",
            "/ExtGState << /G << /RI /Saturation >> >>",
            "/G gs /C cs 0 0 0 0 scn 0 0 4 4 re f"
        ),
        [63, 63, 63]
    );
}

#[test]
fn adr0066_i4_absolute_colorimetric_scales_by_the_media_white() {
    // A media white of 0.8 of D50: the colors are 0.8 of the relative ones.
    let tags = vec![
        (b"wtpt", xyz(D50.map(|w| w * 4 / 5))),
        (b"A2B0", lut16(4, 2, &constant_clut(4, 2, pcs_gray((1, 2))))),
        (b"A2B1", lut16(4, 2, &constant_clut(4, 2, pcs_gray((1, 2))))),
    ];
    let profile_data = profile(b"prtr", b"CMYK", b"XYZ ", 2, &tags);
    let absolute = under(&profile_data, "AbsoluteColorimetric");
    assert!(close(absolute, srgb_gray(n("0.4")), 1), "{absolute:?}");
    assert!(close(
        under(&profile_data, "RelativeColorimetric"),
        srgb_gray(n("0.5")),
        1
    ));
}

#[test]
fn adr0066_i4_black_point_compensation_maps_the_profile_black_to_black() {
    // The black of the profile is 0.1 of the white: with UseBlackPtComp ON
    // it is the black of sRGB, and 0.55 becomes 0.5.
    let clut: Vec<u16> = [(1, 10), (1, 1)]
        .iter()
        .flat_map(|&y| pcs_gray(y))
        .collect();
    let gray = profile(
        b"prtr",
        b"GRAY",
        b"XYZ ",
        2,
        &[(b"wtpt", xyz(D50)), (b"A2B0", lut16(1, 2, &clut))],
    );
    let on = "/ExtGState << /On << /UseBlackPtComp /ON >> /Off << /UseBlackPtComp /OFF >> >>";
    let draw = |state: &str, g: &str| {
        pixel_of(
            &gray,
            "/N 1",
            on,
            &format!("/{state} gs /C cs {g} scn 0 0 4 4 re f"),
        )
    };
    assert!(
        close(draw("On", "0"), [0, 0, 0], 1),
        "{:?}",
        draw("On", "0")
    );
    assert!(close(draw("On", "1"), [255; 3], 1));
    assert!(close(draw("On", "0.5"), srgb_gray(n("0.5")), 1));
    assert!(close(draw("Off", "0"), srgb_gray(n("0.1")), 1));
    assert!(close(draw("Off", "0.5"), srgb_gray(n("0.55")), 1));
}

#[test]
fn adr0066_i4_an_image_takes_its_own_intent() {
    let profile = cmyk_lut16(true);
    let image = "<< /Type /XObject /Subtype /Image /Width 1 /Height 1 /ColorSpace [/ICCBased 5 0 R] /BitsPerComponent 8 /Intent /Perceptual /Length 4 >>\nstream\n\0\0\0\0\nendstream";
    let data = icc_pdf(
        &profile,
        "/N 4",
        "/XObject << /I 6 0 R >>",
        "/Saturation ri 4 0 0 4 0 0 cm /I Do",
        &[image],
    );
    let canvas = crate::render::tests::render_pdf(&data, 72).unwrap();
    assert_eq!(canvas.pixel(1, 1), [188, 188, 188]);
    // Without its own intent, the image takes the intent of the state.
    let plain = image.replace("/Intent /Perceptual ", "");
    let data = icc_pdf(
        &profile,
        "/N 4",
        "/XObject << /I 6 0 R >>",
        "/Saturation ri 4 0 0 4 0 0 cm /I Do",
        &[&plain],
    );
    let canvas = crate::render::tests::render_pdf(&data, 72).unwrap();
    assert_eq!(canvas.pixel(1, 1), [63, 63, 63]);
}

// --- I3: an unreadable profile is drawn by Alternate or by N

#[test]
fn adr0066_i3_a_broken_profile_takes_its_alternate() {
    let alternate = "/N 1 /Alternate [/CalGray << /WhitePoint [0.9505 1 1.089] >>]";
    let broken = b"not a profile".to_vec();
    assert!(close(
        fill(&broken, alternate, "0.5"),
        srgb_gray(n("0.5")),
        1
    ));
    // A profile of another color space than N is unreadable too.
    let rgb_as_gray = fill(&srgb_v4(), alternate, "0.5");
    assert!(close(rgb_as_gray, srgb_gray(n("0.5")), 1));
}

#[test]
fn adr0066_i3_a_broken_profile_without_alternate_is_read_by_n() {
    let broken = b"not a profile".to_vec();
    assert_eq!(
        fill(&broken, "/N 4", "0.1 0.2 0.3 0.4"),
        cmyk(["0.1", "0.2", "0.3", "0.4"].map(n))
    );
    assert_eq!(fill(&broken, "/N 1", "0.5"), [128; 3]);
}

#[test]
fn adr0066_i3_a_profile_over_2_24_bytes_is_unreadable() {
    let mut largest = gray_profile(curv(&[]));
    largest.resize(1 << 24, 0);
    assert!(close(fill(&largest, "/N 1", "0.5"), srgb_gray(n("0.5")), 1));
    let mut over = largest;
    over.push(0);
    assert_eq!(fill(&over, "/N 1", "0.5"), [128; 3]);
}

// --- I5: without ICCBased, nothing changes

#[test]
fn adr0066_i5_device_cmyk_is_as_before() {
    let data = crate::render::tests::page_pdf("0 0 4 4", "", "0.1 0.2 0.3 0.4 k 0 0 4 4 re f", &[]);
    let canvas = crate::render::tests::render_pdf(&data, 72).unwrap();
    assert_eq!(
        canvas.pixel(1, 1),
        cmyk(["0.1", "0.2", "0.3", "0.4"].map(n))
    );
}

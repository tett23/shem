//! The plates of a fixed image, whose hash was made before docs/adr/0141
//! changed the conversion of the colors. `wasm/test.ts` reads the same files.

use super::super::{D50, Pcs, ProofProfile};
use crate::color::ColorSpace;
use crate::pdf::{Document, tests::build_pdf_bytes};
use crate::png::zlib;
use crate::render::{Planar, Session};
use std::collections::BTreeSet;

const WIDTH: usize = 256;
const HEIGHT: usize = 304;
/// The colors that the table of the converted colors held before docs/adr/0141.
const OLD_LIMIT: usize = 65536;

fn path(name: &str) -> String {
    format!(
        "{}/tests/fixtures/separation/{name}",
        env!("CARGO_MANIFEST_DIR")
    )
}

fn read(name: &str) -> Vec<u8> {
    std::fs::read(path(name)).unwrap()
}

/// Rows 0 to 255 have 65,536 colors, rows 256 to 271 have 4,096 others,
/// rows 272 to 287 repeat those, and rows 288 to 303 repeat rows 0 to 15.
fn pixel(x: usize, y: usize) -> [u8; 3] {
    let (green, shift) = match y {
        0..256 => (y, 0),
        256..288 => (y % 16, 128),
        _ => (y - 288, 0),
    };
    [x, green, x + 2 * green + shift].map(|v| v as u8)
}

fn pixels() -> Vec<[u8; 3]> {
    (0..WIDTH * HEIGHT)
        .map(|i| pixel(i % WIDTH, i / WIDTH))
        .collect()
}

/// The rows with the PNG predictor Up, which leaves a constant difference.
fn predicted_rows() -> Vec<u8> {
    let rows: Vec<Vec<u8>> = pixels().chunks(WIDTH).map(|row| row.concat()).collect();
    (0..HEIGHT)
        .flat_map(|y| {
            let above = |i: usize| if y == 0 { 0 } else { rows[y - 1][i] };
            let row = rows[y].iter().enumerate();
            let differences: Vec<u8> = row.map(|(i, v)| v.wrapping_sub(above(i))).collect();
            [vec![2], differences].concat()
        })
        .collect()
}

/// An ICC profile from its version, its class, color space and PCS, and its tags.
fn icc(version: u8, kind: &[u8; 12], tags: &[(&[u8; 4], Vec<u8>)]) -> Vec<u8> {
    let mut profile = vec![0; 132 + tags.len() * 12];
    profile[8] = version;
    profile[12..24].copy_from_slice(kind);
    profile[36..40].copy_from_slice(b"acsp");
    profile[128..132].copy_from_slice(&(tags.len() as u32).to_be_bytes());
    for (i, (name, data)) in tags.iter().enumerate() {
        let entry = [
            name.as_slice(),
            &(profile.len() as u32).to_be_bytes(),
            &(data.len() as u32).to_be_bytes(),
        ]
        .concat();
        profile[132 + i * 12..144 + i * 12].copy_from_slice(&entry);
        profile.extend(data);
        profile.resize(profile.len().next_multiple_of(4), 0);
    }
    let size = profile.len() as u32;
    profile[..4].copy_from_slice(&size.to_be_bytes());
    profile
}

fn words(values: &[u32]) -> Vec<u8> {
    values.iter().flat_map(|v| v.to_be_bytes()).collect()
}

fn xyz(values: [u32; 3]) -> Vec<u8> {
    [b"XYZ \0\0\0\0".as_slice(), &words(&values)].concat()
}

/// The primaries and the transfer of sRGB as ICC profiles usually encode
/// them. The exponent, 2.4 as s15Fixed16, is 78643/32768.
fn input_profile() -> Vec<u8> {
    let curve = [
        b"para\0\0\0\0\0\x03\0\0".as_slice(),
        &words(&[0x26666, 0xf2a7, 0x0d59, 0x13d0, 0x0a5b]),
    ]
    .concat();
    icc(
        4,
        b"mntrRGB XYZ ",
        &[
            (b"wtpt", xyz([0xf6d6, 0x10000, 0xd32d])),
            (b"rXYZ", xyz([0x6fa2, 0x38f5, 0x0390])),
            (b"gXYZ", xyz([0x6299, 0xb785, 0x18da])),
            (b"bXYZ", xyz([0x24a0, 0x0f84, 0xb6cf])),
            (b"rTRC", curve.clone()),
            (b"gTRC", curve.clone()),
            (b"bTRC", curve),
        ],
    )
}

/// A `lut16Type` with bent input curves and straight output curves.
fn lut(
    inputs: usize,
    outputs: usize,
    grid: usize,
    sample: impl Fn(usize, usize) -> u16,
) -> Vec<u8> {
    let before = [0, 0x7000, 0xffff].repeat(inputs);
    let clut = (0..grid.pow(inputs as u32))
        .flat_map(|vertex| (0..outputs).map(move |channel| (vertex, channel)))
        .map(|(vertex, channel)| sample(vertex, channel));
    let after = [0, 0xffff].repeat(outputs);
    [
        b"mft2\0\0\0\0".to_vec(),
        vec![inputs as u8, outputs as u8, grid as u8, 0],
        words(&[65536, 0, 0, 0, 65536, 0, 0, 0, 65536]),
        vec![0, 3, 0, 2],
        before
            .into_iter()
            .chain(clut)
            .chain(after)
            .flat_map(u16::to_be_bytes)
            .collect(),
    ]
    .concat()
}

/// A CMYK profile whose PCS is Lab. Its inks have no physical meaning: they
/// differ much between neighboring vertices, so that a small difference of
/// the Lab color changes a sample of a plate.
fn output_profile() -> Vec<u8> {
    let forward = lut(4, 3, 3, |vertex, channel| {
        let inks = vertex / 27 + vertex / 9 % 3 + vertex / 3 % 3 + vertex % 3;
        if channel == 0 {
            (65280 * (8 - inks) / 8) as u16
        } else {
            0x8000
        }
    });
    let reverse = lut(3, 4, 9, |vertex, ink| {
        if vertex < 81 {
            0xffff // L* = 0
        } else {
            ((vertex * 4 + ink) * 40503) as u16
        }
    });
    icc(
        2,
        b"prtrCMYKLab ",
        &[
            (b"A2B1", forward),
            (b"B2A1", reverse),
            (b"wtpt", xyz([0xf6d6, 0x10000, 0xd32d])),
        ],
    )
}

fn pdf() -> Vec<u8> {
    let stream = |entries: &str, data: &[u8]| {
        let head = format!("<< {entries} /Length {} >>\nstream\n", data.len());
        [head.as_bytes(), data, b"\nendstream"].concat()
    };
    let page = format!(
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {WIDTH} {HEIGHT}] /Contents 4 0 R \
         /Resources << /XObject << /I 5 0 R >> >> >>"
    );
    let image = format!(
        "/Type /XObject /Subtype /Image /Width {WIDTH} /Height {HEIGHT} \
         /BitsPerComponent 8 /ColorSpace [/ICCBased 6 0 R] /Filter /FlateDecode \
         /DecodeParms << /Predictor 15 /Colors 3 /Columns {WIDTH} >>"
    );
    build_pdf_bytes(
        &[
            b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
            b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
            page.into_bytes(),
            stream("", format!("{WIDTH} 0 0 {HEIGHT} 0 0 cm /I Do").as_bytes()),
            stream(&image, &zlib(&predicted_rows())),
            stream("/N 3", &input_profile()),
        ],
        "",
    )
}

/// The plates of the files at 72 dpi, one pixel for one pixel of the image.
fn plates() -> Planar {
    let (pdf, profile) = (read("rgb-ramps.pdf"), read("cmyk-lab.icc"));
    let doc = Document::parse(&pdf).unwrap();
    let session = Session::new(&doc, 72).unwrap();
    let (planar, geometry) = session.render_separations(0, Some(&profile)).unwrap();
    assert_eq!((geometry.width, geometry.height), (WIDTH, HEIGHT));
    planar
}

#[test]
fn adr0141_i1_a2_plates_match_the_hash_from_before_the_change() {
    let planar = plates();
    let names: Vec<_> = planar.planes.iter().map(|p| p.name.as_slice()).collect();
    assert_eq!(names, [b"C", b"M", b"Y", b"K"]);
    let bytes: Vec<u8> = planar
        .planes
        .iter()
        .flat_map(|plane| &plane.samples)
        .flat_map(|sample| sample.to_le_bytes())
        .collect();
    assert_eq!(bytes.len(), WIDTH * HEIGHT * 4 * 2);
    let hash: String = crate::crypto::sha256(&bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    let expected = String::from_utf8(read("rgb-ramps-plates.sha256")).unwrap();
    assert_eq!(hash, expected.trim_end());
}

/// With SHEM_UPDATE_GOLDEN, the test writes the PDF and the profile again,
/// but never the hash of the plates.
#[test]
fn the_separation_fixtures_are_the_bytes_of_their_builders() {
    for (name, bytes) in [("rgb-ramps.pdf", pdf()), ("cmyk-lab.icc", output_profile())] {
        if std::env::var_os("SHEM_UPDATE_GOLDEN").is_some() {
            std::fs::write(path(name), &bytes).unwrap();
        } else {
            assert!(read(name) == bytes, "{name} differs");
        }
    }
}

#[test]
fn the_separation_fixture_repeats_colors_that_did_not_fit_the_table() {
    let pixels = pixels();
    let (first, rest) = pixels.split_at(OLD_LIMIT);
    let first: BTreeSet<_> = first.iter().collect();
    assert_eq!(first.len(), OLD_LIMIT, "the first colors fill the table");
    let (new, repeated) = rest.split_at(4096);
    let distinct: BTreeSet<_> = new.iter().collect();
    assert_eq!(distinct.len(), 4096);
    assert!(first.is_disjoint(&distinct));
    let (not_kept, kept) = repeated.split_at(4096);
    assert_eq!(not_kept, new);
    assert!(kept.iter().all(|color| first.contains(color)));
}

/// Compares some pixels with the conversion of their own color, and checks
/// that the conversion takes both branches of the encoding of Lab.
#[test]
fn the_separation_fixture_takes_cube_roots_and_shows_each_pixel() {
    let planar = plates();
    let profile = ProofProfile::parse(&read("cmyk-lab.icc")).unwrap();
    assert!(matches!(profile.reverse.pcs, Pcs::LegacyLab));
    let input = crate::color::Icc::parse(&input_profile(), 3).unwrap();
    let space = ColorSpace::Icc(std::sync::Arc::new(input));
    let (mut cube_roots, mut linear) = (0, 0);
    // 61 and the width are coprime, so the steps reach every column.
    for (i, color) in pixels().into_iter().enumerate().step_by(61) {
        let values = color.map(|v| {
            super::Fixed::from_raw(crate::fixed::div_round(i128::from(v) << 32, 255) as i64)
        });
        let xyz = space.proof_xyz(&values, &profile).unwrap();
        for (v, white) in xyz.into_iter().zip(D50) {
            if i128::from(v.raw()) * 24389 > i128::from(white.raw()) * 216 {
                cube_roots += 1;
            } else {
                linear += 1;
            }
        }
        let inks = [0, 1, 2, 3].map(|plate| planar.planes[plate].samples[i]);
        assert_eq!(inks, profile.xyz_to_cmyk(xyz).unwrap(), "pixel {i}");
    }
    assert!(cube_roots > 3000, "{cube_roots} cube roots");
    assert!(linear > 0, "no color is near black");
}

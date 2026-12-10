//! The tests of the JPEG 2000 decoder (docs/adr/0071). The fixtures of
//! `tests/fixtures/jpx/` were made by OpenJPEG's `opj_compress`, the
//! references of the lossy ones by `opj_decompress` (tests/fixtures/README.md).

use super::*;

pub(crate) fn fixture(name: &str) -> Vec<u8> {
    let path = format!("{}/tests/fixtures/jpx/{name}", env!("CARGO_MANIFEST_DIR"));
    std::fs::read(&path).unwrap_or_else(|e| panic!("{path}: {e}"))
}

/// The width, height and samples of a binary PPM of 8 bits.
pub(crate) fn ppm(name: &str) -> (usize, usize, Vec<u8>) {
    let data = fixture(name);
    let text: String = data.iter().take(64).map(|&b| char::from(b)).collect();
    let fields: Vec<&str> = text
        .lines()
        .filter(|line| !line.starts_with('#'))
        .flat_map(str::split_ascii_whitespace)
        .take(4)
        .collect();
    assert_eq!(fields[0], "P6", "{name}");
    let (w, h): (usize, usize) = (fields[1].parse().unwrap(), fields[2].parse().unwrap());
    let samples = data[data.len() - w * h * 3..].to_vec();
    (w, h, samples)
}

/// The samples of the planes of an image interleaved, 8 bits each.
fn interleaved(image: &Image) -> Vec<u8> {
    let n = image.planes.len();
    (0..image.planes[0].samples.len())
        .flat_map(|i| (0..n).map(move |c| (i, c)))
        .map(|(i, c)| image.planes[c].samples[i] as u8)
        .collect()
}

#[test]
fn adr0071_i1_one_gray_sample_decodes_to_the_original() {
    let image = decode(&fixture("gray-1x1.j2k")).unwrap();
    assert_eq!((image.width, image.height), (1, 1));
    assert_eq!(image.planes.len(), 1);
    assert_eq!(image.planes[0].samples, [77]);
}

#[test]
fn adr0071_i1_a_marker_without_a_segment_is_skipped() {
    // FF30 to FF3F have no length (T.800 A.1.3); ISO/IEC 15444-4's
    // p0_02 puts FF30 in its main header.
    let data = fixture("gray-1x1.j2k");
    let siz_end = 4 + usize::from(u16::from_be_bytes([data[4], data[5]]));
    let with = [&data[..siz_end], &[0xFF, 0x30][..], &data[siz_end..]].concat();
    assert_eq!(decode(&with).unwrap().planes[0].samples, [77]);
}

#[test]
fn adr0071_i1_i3_every_progression_order_decodes_to_the_original() {
    let (w, h, original) = ppm("rgb.ppm");
    for order in ["lrcp", "rlcp", "rpcl", "pcrl", "cprl"] {
        let image = decode(&fixture(&format!("rgb-{order}.j2k"))).unwrap();
        assert_eq!((image.width, image.height), (w, h), "{order}");
        assert_eq!(interleaved(&image), original, "{order}");
    }
}

#[test]
fn adr0071_i3_tiles_decode_to_the_original() {
    let (_, _, original) = ppm("rgb.ppm");
    let image = decode(&fixture("rgb-tiles.j2k")).unwrap();
    assert_eq!(interleaved(&image), original);
}

#[test]
fn adr0071_i1_code_block_styles_and_markers_decode_to_the_original() {
    let (_, _, original) = ppm("rgb.ppm");
    // BYPASS, RESET, VSC, PTERM and SEGMARK with SOP and EPH and three
    // layers; TERMALL with BYPASS, RESET, VSC and PTERM; a region of
    // interest by max-shift; a JP2 file.
    for name in [
        "rgb-styles.j2k",
        "rgb-termall.j2k",
        "rgb-roi.j2k",
        "rgb.jp2",
    ] {
        let image = decode(&fixture(name)).unwrap();
        assert_eq!(interleaved(&image), original, "{name}");
    }
}

/// The 9/7 samples of `small-97.j2k`, an 8 × 8 RGB image with the ICT,
/// as this decoder writes them on every machine.
const SMALL_97: [u8; 192] = [
    0, 0, 0, 32, 3, 35, 65, 6, 72, 95, 9, 108, 129, 13, 145, 160, 16, 180, 192, 18, 216, 224, 21,
    251, 8, 30, 36, 40, 32, 0, 72, 36, 107, 103, 40, 71, 136, 42, 180, 168, 45, 143, 200, 48, 251,
    232, 51, 216, 16, 60, 72, 48, 62, 108, 80, 66, 0, 112, 69, 36, 145, 73, 217, 175, 75, 252, 209,
    78, 144, 241, 81, 180, 23, 90, 108, 55, 94, 72, 88, 96, 36, 121, 99, 0, 152, 102, 252, 184,
    104, 215, 215, 109, 180, 248, 111, 143, 32, 120, 145, 63, 123, 180, 95, 126, 216, 127, 129,
    252, 160, 132, 0, 192, 135, 37, 224, 137, 72, 1, 141, 108, 40, 149, 180, 72, 154, 145, 105,
    156, 253, 137, 160, 217, 167, 162, 37, 200, 165, 0, 232, 168, 107, 6, 171, 72, 48, 180, 216,
    80, 183, 253, 112, 186, 144, 144, 189, 180, 175, 192, 71, 208, 195, 108, 240, 198, 0, 16, 201,
    36, 56, 210, 251, 89, 213, 216, 120, 215, 180, 152, 220, 145, 183, 222, 108, 216, 225, 71, 248,
    228, 35, 24, 230, 0,
];

#[test]
fn adr0071_i2_the_97_decodes_to_the_table() {
    let image = decode(&fixture("small-97.j2k")).unwrap();
    assert_eq!(interleaved(&image), SMALL_97);
}

#[test]
fn adr0071_a2_the_97_is_within_2_of_openjpeg() {
    for name in ["small-97", "rgb-97"] {
        let image = decode(&fixture(&format!("{name}.j2k"))).unwrap();
        let (_, _, reference) = ppm(&format!("{name}.ppm"));
        let decoded = interleaved(&image);
        let worst = decoded
            .iter()
            .zip(&reference)
            .map(|(&a, &b)| a.abs_diff(b))
            .max()
            .unwrap();
        assert!(worst <= 2, "{name}: {worst}");
    }
}

#[test]
fn adr0071_i6_subsampled_components_widen_to_the_nearest_sample() {
    let raw = fixture("yuv.raw");
    let image = decode(&fixture("yuv420.j2k")).unwrap();
    assert_eq!((image.width, image.height), (6, 4));
    let sizes: Vec<_> = image.planes.iter().map(|p| (p.width, p.height)).collect();
    assert_eq!(sizes, [(6, 4), (3, 2), (3, 2)]);
    assert_eq!(
        image.planes[0].samples,
        raw[..24].iter().map(|&v| u16::from(v)).collect::<Vec<_>>()
    );
    assert_eq!(
        image.planes[1].samples,
        raw[24..30]
            .iter()
            .map(|&v| u16::from(v))
            .collect::<Vec<_>>()
    );
    let channels = image.channels(false, true).unwrap();
    let widened = |plane: &[u8]| -> Vec<u16> {
        (0..4)
            .flat_map(|y| (0..6).map(move |x| (x, y)))
            .map(|(x, y)| u16::from(plane[(y / 2) * 3 + x / 2]))
            .collect()
    };
    assert_eq!(channels.colours[1].samples, widened(&raw[24..30]));
    assert_eq!(channels.colours[2].samples, widened(&raw[30..36]));
}

#[test]
fn adr0071_i7_a_16_bit_sample_keeps_its_precision() {
    let image = decode(&fixture("gray16.j2k")).unwrap();
    assert_eq!(image.planes[0].precision, 16);
    assert_eq!(image.planes[0].samples, [511]);
}

/// A codestream of SOC and SIZ of one 8-bit component, then `rest`.
fn siz(width: u32, height: u32, rest: &[u8]) -> Vec<u8> {
    let mut out = vec![0xFF, 0x4F, 0xFF, 0x51, 0, 41, 0, 0];
    [width, height, 0, 0, width, height, 0, 0]
        .iter()
        .for_each(|v| out.extend(v.to_be_bytes()));
    out.extend([0, 1, 7, 1, 1]);
    out.extend(rest);
    out
}

#[test]
fn adr0071_i9_an_image_wider_than_2_16_is_too_large() {
    let error = decode(&siz((1 << 16) + 1, 1, &[])).unwrap_err();
    assert_eq!(error.to_string(), "JPEG 2000 image too large");
    assert!(decode(&siz(1 << 16, 1, &[])).unwrap_err().to_string() != "JPEG 2000 image too large");
}

#[test]
fn adr0071_i9_a_part_2_marker_is_an_extension() {
    let data = fixture("gray-1x1.j2k");
    // An MCT marker segment of Part 2 after SIZ (whose length is 41).
    let at = 4 + 41;
    let mut with_mct = data[..at].to_vec();
    with_mct.extend([0xFF, 0x74, 0, 5, 0, 0, 0]);
    with_mct.extend(&data[at..]);
    assert_eq!(
        decode(&with_mct).unwrap_err().to_string(),
        "unsupported JPEG 2000 extension"
    );
}

/// `gray-1x1.j2k` with the exponents of the width and height of its code
/// blocks (SPcod, T.800 A.6.1) set to `x` and `y`. The image is one pixel,
/// so the size of a code block does not change its samples.
fn with_code_block_exponents(x: u8, y: u8) -> Vec<u8> {
    let mut data = fixture("gray-1x1.j2k");
    // COD is at 45: the marker, its length, Scod, SGcod (4 bytes) and the
    // decomposition levels come before the two exponents.
    assert_eq!(data[45..47], [0xFF, 0x52]);
    data[55] = x;
    data[56] = y;
    data
}

#[test]
fn adr0081_i1_jpx_code_block_exponents() {
    let original = decode(&fixture("gray-1x1.j2k")).unwrap();
    [(8, 0), (0, 8)].into_iter().for_each(|(x, y)| {
        let image = decode(&with_code_block_exponents(x, y)).unwrap();
        assert_eq!(
            image.planes[0].samples, original.planes[0].samples,
            "{x} {y}"
        );
    });
    [
        (5, 5),
        (253, 0),
        (254, 0),
        (255, 0),
        (0, 253),
        (0, 254),
        (0, 255),
    ]
    .into_iter()
    .for_each(|(x, y)| {
        assert_eq!(
            decode(&with_code_block_exponents(x, y))
                .map(drop)
                .unwrap_err()
                .to_string(),
            "corrupt JPEG 2000 data: coding style",
            "{x} {y}"
        );
    });
}

//! The conversion of the colors against one without a table (docs/adr/0141).

use super::*;
use crate::pdf::{Object, Ref};
use crate::png::zlib;
use crate::render::image_tests::pdf_with_streams;
use std::collections::BTreeSet;

fn fixture(name: &str) -> Vec<u8> {
    let root = env!("CARGO_MANIFEST_DIR");
    std::fs::read(format!("{root}/tests/fixtures/{name}")).unwrap()
}

/// The inks of before docs/adr/0141, with every pixel converted on its own.
fn uncached(
    doc: &Document,
    stream: &Stream,
    space: &ColorSpace,
    profile: &ProofProfile,
) -> Result<Vec<[u16; 4]>> {
    let dict = &stream.dict;
    let n = space.components();
    let (width, height) = dimensions(doc, dict, n)?;
    let filters = crate::pdf::filter::Filters::from_dict(dict, |o| doc.resolve(o), true)?;
    let bits = bits_per_component(doc, dict, &[1, 2, 4, 8, 16])?;
    let samples = samples(&filters, stream, width, height, n, bits)?;
    let raw_bits = match &samples {
        Samples::Packed { bits, .. } => *bits,
        Samples::Jpeg(_) => 8,
    };
    let raw_max = (1i128 << raw_bits) - 1;
    let row_bytes = (width * n * raw_bits as usize).div_ceil(8);
    let raw = |i: usize, k: usize| match &samples {
        Samples::Packed { data, bits } => {
            let (y, x) = (i / width, i % width);
            packed(&data[y * row_bytes..], x * n + k, *bits)
        }
        Samples::Jpeg(data) => u32::from(data[i * n + k]),
    };
    let ranges = decode_pairs(doc, dict, n)?.unwrap_or_else(|| {
        if matches!(space, ColorSpace::Indexed(_)) {
            vec![[Fixed::ZERO, Fixed::from_raw((raw_max as i64) << 32)]]
        } else {
            space.ranges()
        }
    });
    (0..width * height)
        .map(|i| {
            let mut components = [Fixed::ZERO; 4];
            for (k, &[lo, hi]) in ranges.iter().enumerate() {
                let l = i128::from(lo.raw());
                let h = i128::from(hi.raw());
                components[k] = Fixed::from_wide(div_round(
                    l * raw_max + i128::from(raw(i, k)) * (h - l),
                    raw_max,
                ))?;
            }
            separation_sample(space, &components[..n], profile)
        })
        .collect()
}

/// The inks of the first stream by `load` and by the reference.
fn both(streams: &[(String, Vec<u8>)]) -> [Result<Vec<[u16; 4]>>; 2] {
    let pdf = pdf_with_streams("0 0 1 1", "", streams);
    let doc = Document::parse(&pdf).unwrap();
    let image = Object::Ref(Ref {
        num: 5,
        generation: 0,
    });
    let Object::Stream(stream) = doc.resolve(&image).unwrap() else {
        panic!("the image is not a stream");
    };
    let space = doc.get(&stream.dict, "ColorSpace").unwrap().unwrap();
    let space = ColorSpace::load_for_proof(&doc, &space, &mut Default::default()).unwrap();
    let profile = ProofProfile::parse(&fixture("separation/cmyk-lab.icc")).unwrap();
    let reference = uncached(&doc, &stream, &space, &profile);
    let loaded = ContoneImage::load(&doc, &stream, space, &profile);
    [loaded.map(|image| image.inks), reference]
}

fn image(width: usize, height: usize, bits: usize, space: &str, entries: &str) -> String {
    format!(
        "/Type /XObject /Subtype /Image /Width {width} /Height {height} \
         /BitsPerComponent {bits} /ColorSpace {space} {entries}"
    )
}

#[test]
fn adr0141_i1_image_colors_match_the_uncached_conversion() {
    let mut state = 0x0141_0001u64;
    let mut noise = |count: usize| -> Vec<u8> {
        (0..count)
            .map(|_| {
                state ^= state >> 12;
                state ^= state << 25;
                state ^= state >> 27;
                (state.wrapping_mul(0x2545_f491_4f6c_dd1d) >> 56) as u8
            })
            .collect()
    };
    let check = |name: &str, colors: usize, streams: &[(String, Vec<u8>)]| {
        let [loaded, reference] = both(streams);
        let loaded = loaded.unwrap_or_else(|error| panic!("{name}: {error}"));
        let distinct = loaded.iter().collect::<BTreeSet<_>>().len();
        assert!(distinct >= colors, "{name}: {distinct} inks");
        assert!(loaded == reference.unwrap(), "{name}");
    };

    let lab = "[/Lab << /WhitePoint [0.9642 1 0.8249] >>]";
    let (width, height) = (13, 11);
    for bits in [1usize, 2, 4, 8, 16] {
        for (space, components, reversed) in [
            ("/DeviceGray", 1, "/Decode [1 0]"),
            ("/DeviceRGB", 3, "/Decode [1 0 1 0 1 0]"),
            ("/DeviceCMYK", 4, "/Decode [1 0 1 0 1 0 1 0]"),
            (lab, 3, "/Decode [100 0 100 -100 100 -100]"),
        ] {
            let data = noise((width * components * bits).div_ceil(8) * height);
            for decode in ["", reversed] {
                let dict = image(width, height, bits, space, decode);
                let name = format!("{space} {bits} {decode}");
                check(&name, 2, &[(dict, data.clone())]);
            }
        }
        if bits <= 8 {
            let table: String = noise(3 << bits)
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect();
            let last = (1 << bits) - 1;
            let space = format!("[/Indexed /DeviceRGB {last} <{table}>]");
            let data = noise((width * bits).div_ceil(8) * height);
            for decode in [String::new(), format!("/Decode [{last} 0]")] {
                let dict = image(width, height, bits, &space, &decode);
                check(&dict, 2, &[(dict.clone(), data.clone())]);
            }
        }
    }

    for (file, space) in [
        ("gray", "/DeviceGray"),
        ("baseline-444", "/DeviceRGB"),
        ("cmyk", "/DeviceCMYK"),
    ] {
        let dict = image(19, 13, 8, space, "/Filter /DCTDecode");
        check(file, 2, &[(dict, fixture(&format!("jpeg/{file}.jpg")))]);
    }

    let data = noise(width * height * 3);
    let key = image(width, height, 8, "/DeviceRGB", "/Mask [0 127 0 255 0 255]");
    check("a color key", 2, &[(key, data.clone())]);
    let soft = image(width, height, 8, "/DeviceRGB", "/SMask 6 0 R");
    let mask = image(width, height, 8, "/DeviceGray", "");
    let mask_data = noise(width * height);
    check("an SMask", 2, &[(soft, data), (mask, mask_data)]);

    // The 69,632 colors of docs/adr/0141, past the limit of before it.
    let rows: Vec<u8> = (0..288usize)
        .flat_map(|y| (0..256).map(move |x| (x, y)))
        .flat_map(|(x, y)| [x, y, x + 2 * y + 128 * (y / 256)].map(|v| v as u8))
        .collect();
    let many = image(256, 288, 8, "/DeviceRGB", "/Filter /FlateDecode");
    check("many colors", 60000, &[(many, zlib(&rows))]);
}

/// The inks of `pixels` through the table, and the number of conversions.
fn count<const N: usize>(
    pixels: &[[u16; N]],
    range: [Fixed; 2],
    converted: Converted,
) -> (Vec<[u16; 4]>, usize) {
    let mut conversions = 0;
    let inks = convert_pixels(
        pixels.len(),
        |i, k| u32::from(pixels[i][k]),
        65535,
        &[range; N],
        converted,
        |components| {
            conversions += 1;
            assert_eq!(components.len(), N);
            Ok(expected(components))
        },
    );
    (inks.unwrap(), conversions)
}

/// The components themselves as inks, so that two colors never look the same.
fn expected(components: &[Fixed]) -> [u16; 4] {
    let mut ink = [0; 4];
    for (ink, &component) in ink.iter_mut().zip(components) {
        *ink = from_fixed(component);
    }
    ink
}

fn padded<const N: usize>(pixels: &[[u16; N]]) -> Vec<[u16; 4]> {
    pixels
        .iter()
        .map(|pixel| std::array::from_fn(|k| pixel.get(k).copied().unwrap_or(0)))
        .collect()
}

const UNIT: [Fixed; 2] = [Fixed::ZERO, Fixed::ONE];

#[test]
fn adr0141_i3_each_color_is_converted_once() {
    fn check<const N: usize>(pixels: &[[u16; N]], colors: usize) {
        let distinct = pixels.iter().collect::<BTreeSet<_>>().len();
        assert_eq!(distinct, colors);
        let (inks, conversions) = count(pixels, UNIT, Converted::new(MAX_CONVERTED));
        assert_eq!(conversions, colors);
        assert_eq!(inks, padded(pixels));
    }
    check(&[[7, 8, 9]], 1);
    check(&[[7, 8, 9]; 50], 1);
    // 16-bit samples of 0 and 65535 only, each combination three times.
    let corners: Vec<[u16; 4]> = (0..48)
        .map(|i| [0, 1, 2, 3].map(|k| if i >> k & 1 == 1 { 65535 } else { 0 }))
        .collect();
    check(&corners, 16);
    // 70,000 colors, twice.
    let many: Vec<[u16; 3]> = (0..140_000u32)
        .map(|i| [((i % 70_000) >> 8) as u16, ((i % 70_000) & 255) as u16, 3])
        .collect();
    check(&many, 70_000);
    // The samples are the key, even where Decode maps them to one color.
    let (inks, conversions) = count(
        &[[1], [2], [1], [2]],
        [Fixed::ONE; 2],
        Converted::new(MAX_CONVERTED),
    );
    assert_eq!((inks, conversions), (vec![[65535, 0, 0, 0]; 4], 2));
}

#[test]
fn adr0141_i4_colors_past_the_limit_are_converted_again() {
    let pixels: Vec<[u16; 2]> = [1, 2, 3, 4, 1, 4, 2, 4, 3].map(|v| [v, 9 - v]).to_vec();
    // The conversions of 1, 2, 3 and 4, and of each color without room.
    for (limit, conversions) in [(0, 9), (3, 6), (4, 4), (5, 4)] {
        let (inks, actual) = count(&pixels, UNIT, Converted::new(limit));
        assert_eq!(actual, conversions, "limit {limit}");
        assert_eq!(inks, padded(&pixels), "limit {limit}");
    }
}

#[test]
fn adr0141_i6_errors_keep_their_pixel_and_message() {
    let space = "[/Indexed /DeviceRGB 2 <000000 804020 ffffff>]";
    let dict = image(7, 1, 8, space, "");
    let [loaded, reference] = both(&[(dict, vec![0, 1, 2, 1, 5, 4, 5])]);
    assert_eq!(loaded, reference);
    assert_eq!(
        loaded.unwrap_err().to_string(),
        "index 5 out of range of an Indexed color space of hival 2"
    );

    // The conversion stops at the first pixel that fails.
    let mut converted = Vec::new();
    let result = convert_pixels(
        6,
        |i, _| [0, 1, 0, 8, 2, 9][i],
        255,
        &[[Fixed::ZERO, Fixed::from_int(255).unwrap()]],
        Converted::new(MAX_CONVERTED),
        |components| {
            let index = components[0].round();
            converted.push(index);
            if index > 7 {
                return Err(Error::new(format!("index {index}")));
            }
            Ok([0; 4])
        },
    );
    assert_eq!(result, Err(Error::new("index 8")));
    assert_eq!(converted, [0, 1, 8]);
}

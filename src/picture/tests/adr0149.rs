//! The table of the converted colors of an image (docs/adr/0149): the
//! colors and the errors are those of a conversion of each pixel without a
//! table, and the conversions are counted.

use super::super::*;
use super::adr0061::generator;
use crate::color::adr0066_tests::srgb_v2;
use crate::function::interpolate;
use crate::jpx::tests::{fixture, ppm};
use crate::render::image_tests::pdf_with_streams;
use std::collections::HashSet;

/// The object of the image of [`document`].
const IMAGE_OBJECT: u32 = 5;
const CAL_RGB: &str = "[/CalRGB << /WhitePoint [0.9505 1 1.089] /Gamma [2.2 1.8 2.2] >>]";
const ICC_RGB: &str = "[/ICCBased 8 0 R]";

/// An image of raw samples, `components` of them for each pixel.
#[derive(Clone)]
struct Image {
    width: usize,
    height: usize,
    components: usize,
    bits: u32,
    space: String,
    /// The program of the function of `space`, if it takes one.
    program: String,
    /// The pairs of `Decode`, as integers.
    decode: Option<Vec<[i64; 2]>>,
    /// The `Matte`, in 255ths, and the samples of the `SMask`.
    matte: Option<(Vec<u8>, Vec<u8>)>,
    samples: Vec<u32>,
}

impl Image {
    fn new(width: usize, components: usize, bits: u32, samples: Vec<u32>) -> Image {
        Image {
            width,
            height: samples.len() / components / width,
            components,
            bits,
            space: tints(components),
            program: program(components),
            decode: None,
            matte: None,
            samples,
        }
    }

    /// The rows of the samples, each padded to a byte.
    fn packed(&self) -> Vec<u8> {
        self.samples
            .chunks(self.width * self.components)
            .flat_map(|row| match self.bits {
                16 => row.iter().flat_map(|&v| (v as u16).to_be_bytes()).collect(),
                8 => row.iter().map(|&v| v as u8).collect(),
                4 => row
                    .chunks(2)
                    .map(|p| (p[0] << 4 | p.get(1).unwrap_or(&0)) as u8)
                    .collect::<Vec<u8>>(),
                bits => panic!("{bits} bits"),
            })
            .collect()
    }

    fn document(&self) -> Document {
        let decode = self.decode.as_ref().map_or(String::new(), |pairs| {
            let pairs: Vec<String> = pairs.iter().map(|[a, b]| format!("{a} {b}")).collect();
            format!("/Decode [{}]", pairs.join(" "))
        });
        let soft = match self.matte {
            Some(_) => "/SMask 6 0 R",
            None => "",
        };
        document(
            self.width,
            self.height,
            &format!(
                "/BitsPerComponent {} /ColorSpace {} {decode} {soft}",
                self.bits, self.space
            ),
            self.packed(),
            self.matte.as_ref(),
            (self.components, &self.program),
        )
    }

    /// The RGB of the picture that `load` reads.
    fn loaded(&self) -> Result<Vec<u8>> {
        load_image(&self.document())
    }

    /// The RGB of a conversion of each pixel without a table.
    fn reference(&self) -> Result<Vec<u8>> {
        let doc = self.document();
        let space = color_space(&doc);
        let ranges: Vec<[Fixed; 2]> = match &self.decode {
            Some(pairs) => pairs
                .iter()
                .map(|p| p.map(|v| Fixed::from_int(v).unwrap()))
                .collect(),
            None => space.ranges(),
        };
        let pixels = self.samples.chunks(self.components).enumerate();
        let comps = pixels.map(|(i, pixel)| {
            pixel
                .iter()
                .enumerate()
                .map(|(k, &v)| {
                    let c = eight_bits(v, self.bits);
                    match &self.matte {
                        Some((matte, alpha)) => {
                            unmatte(c, alpha[i], matte_component(&doc, matte, k), ranges[k])
                        }
                        None => c,
                    }
                })
                .collect::<Vec<u8>>()
        });
        uncached(&space, &ranges, comps)
    }
}

/// The component `k` of the `Matte` of the document, as it reads it.
fn matte_component(doc: &Document, matte: &[u8], k: usize) -> Fixed {
    let object = crate::pdf::parse_object_bytes(decimal(matte[k]).as_bytes()).unwrap();
    doc.number(&object).unwrap()
}

/// `v / 255` to four places.
fn decimal(v: u8) -> String {
    format!("0.{:04}", (u32::from(v) * 10000 / 255).min(9999))
}

/// A document whose object 5 is an image, 6 its `SMask`, 7 the function of
/// its space and 8 a profile of sRGB.
fn document(
    width: usize,
    height: usize,
    dict: &str,
    data: Vec<u8>,
    matte: Option<&(Vec<u8>, Vec<u8>)>,
    (inputs, program): (usize, &str),
) -> Document {
    let size = format!("/Type /XObject /Subtype /Image /Width {width} /Height {height}");
    let (matte, alpha) = match matte {
        Some((matte, alpha)) => (
            matte.iter().map(|&m| decimal(m) + " ").collect::<String>(),
            alpha.clone(),
        ),
        None => (String::new(), Vec::new()),
    };
    let streams = [
        (format!("{size} {dict}"), data),
        (
            format!("{size} /BitsPerComponent 8 /ColorSpace /DeviceGray /Matte [{matte}]"),
            alpha,
        ),
        (
            format!(
                "/FunctionType 4 /Domain [{}] /Range [0 1 0 1 0 1]",
                "0 1 ".repeat(inputs)
            ),
            program.as_bytes().to_vec(),
        ),
        ("/N 3".to_string(), srgb_v2()),
    ];
    Document::parse(&pdf_with_streams("0 0 1 1", "", &streams)).unwrap()
}

fn image_stream(doc: &Document) -> Stream {
    match doc.load(IMAGE_OBJECT).unwrap() {
        Object::Stream(stream) => stream,
        other => panic!("{}", other.describe()),
    }
}

fn load_image(doc: &Document) -> Result<Vec<u8>> {
    load(doc, &image_stream(doc)).map(|picture| picture.rgb)
}

fn color_space(doc: &Document) -> ColorSpace {
    let space = doc.get(&image_stream(doc).dict, "ColorSpace").unwrap();
    ColorSpace::load(doc, &space.unwrap()).unwrap()
}

/// Converts each pixel of 8-bit components by itself, without a table.
fn uncached(
    space: &ColorSpace,
    ranges: &[[Fixed; 2]],
    pixels: impl Iterator<Item = Vec<u8>>,
) -> Result<Vec<u8>> {
    let last = Fixed::from_int(255)?;
    let colors: Vec<[u8; 3]> = pixels
        .map(|comps| {
            let values = comps
                .iter()
                .zip(ranges)
                .map(|(&c, &[lo, hi])| {
                    interpolate(Fixed::from_int(i64::from(c))?, Fixed::ZERO, last, lo, hi)
                })
                .collect::<Result<Vec<_>>>()?;
            space.rgb_with(&values, Rendering::DEFAULT)
        })
        .collect::<Result<_>>()?;
    Ok(colors.concat())
}

/// A space of `n` colorants whose function is the object 7.
fn tints(n: usize) -> String {
    match n {
        1 => "[/Separation /Spot /DeviceRGB 7 0 R]".to_string(),
        n => {
            let names: String = (0..n).map(|k| format!("/Spot{k} ")).collect();
            format!("[/DeviceN [{names}] /DeviceRGB 7 0 R]")
        }
    }
}

/// A function of `n` tints to three components, each tint of which changes
/// the color.
fn program(n: usize) -> String {
    match n {
        1 => "{ dup dup 0.5 mul exch 1 exch sub }".to_string(),
        n => format!("{{ {} }}", "add 0.5 mul ".repeat(n - 3)),
    }
}

/// Samples of `pixels` pixels: some of a few colors, some of their own, and
/// some of the color of the pixel before.
fn mixed(seed: u64, pixels: usize, components: usize, bits: u32) -> Vec<u32> {
    let mut next = generator(seed);
    let mut color = |_| -> Vec<u32> {
        (0..components)
            .map(|_| (next() >> (64 - bits)) as u32)
            .collect()
    };
    let pool: Vec<Vec<u32>> = (0..40).map(&mut color).collect();
    let own: Vec<Vec<u32>> = (0..pixels).map(&mut color).collect();
    (0..pixels)
        .flat_map(|i| match i % 7 {
            0 | 1 => &own[i],
            2 | 3 => &own[i - i % 7],
            _ => &pool[i * i % pool.len()],
        })
        .copied()
        .collect()
}

/// A color for the table to keep, computed from all the components.
fn paint(comps: &[u8]) -> [u8; 3] {
    let v = comps
        .iter()
        .fold(7u32, |h, &c| h.wrapping_mul(16_777_619) ^ u32::from(c));
    [v as u8, (v >> 8) as u8, (v >> 16) as u8]
}

/// The colors of the pixels by `table`, and the pixels that it converted.
fn run(table: &mut ColorTable, pixels: &[Vec<u8>]) -> (Vec<[u8; 3]>, Vec<usize>) {
    let mut converted = Vec::new();
    let colors = pixels
        .iter()
        .enumerate()
        .map(|(i, comps)| {
            table
                .color(comps, || {
                    converted.push(i);
                    Ok(paint(comps))
                })
                .unwrap()
        })
        .collect();
    (colors, converted)
}

fn painted(pixels: &[Vec<u8>]) -> Vec<[u8; 3]> {
    pixels.iter().map(|comps| paint(comps)).collect()
}

fn slots(table: &ColorTable) -> usize {
    match table {
        ColorTable::Direct { slots, .. } => slots.len(),
        ColorTable::Keyed(_) => panic!("a keyed table"),
    }
}

/// The slot of a color in a table of `2^bits` slots, by the text of the ADR.
fn slot(comps: &[u8], bits: u32) -> u64 {
    let key = comps.iter().fold(1u64, |key, &c| key * 256 + u64::from(c));
    key.wrapping_mul(0x9E37_79B9_7F4A_7C15) >> (64 - bits)
}

#[test]
fn adr0149_i1_image_colors_match_the_uncached_conversion() {
    let check = |image: &Image, what: &str| {
        let (got, expected) = (image.loaded().unwrap(), image.reference().unwrap());
        assert!(got == expected, "{what}");
    };
    for n in [1, 3, 4, 7, 8] {
        for bits in [4, 8, 16] {
            let what = format!("{n} components of {bits} bits");
            let image = Image::new(61, n, bits, mixed(n as u64, 61 * 47, n, bits));
            check(&image, &what);
            let reversed = Image {
                decode: Some(vec![[1, 0]; n]),
                ..image.clone()
            };
            check(&reversed, &format!("{what}, reversed"));
            assert_ne!(reversed.loaded().unwrap(), image.loaded().unwrap());
            let mut next = generator(bits.into());
            let alpha = (0..61 * 47).map(|_| (next() >> 56) as u8).collect();
            let matte = Image {
                matte: Some(((0..n).map(|k| 30 * k as u8).collect(), alpha)),
                ..image.clone()
            };
            check(&matte, &format!("{what}, Matte"));
            assert_ne!(matte.loaded().unwrap(), image.loaded().unwrap());
        }
    }
    for space in [CAL_RGB, ICC_RGB] {
        let image = Image {
            space: space.to_string(),
            ..Image::new(61, 3, 8, mixed(9, 61 * 47, 3, 8))
        };
        check(&image, space);
    }
    check(&Image::new(1, 3, 8, vec![1, 2, 3]), "a pixel");

    // More colors than slots: 1,049,625 colors, the first thousand again.
    let colors = 1025 * 1025 - 1000;
    let samples = (0..1025 * 1025u32)
        .map(|i| (i % colors).wrapping_mul(0x9E_3779) & 0xff_ffff)
        .flat_map(|v| [v >> 16, v >> 8 & 255, v & 255])
        .collect();
    check(&Image::new(1025, 3, 8, samples), "more colors than slots");

    // JPEG 2000 images of one, three and four components.
    let planes = fixture("rgba.raw");
    let four = (0..16)
        .flat_map(|i| (0..4).map(move |k| 16 * k + i))
        .map(|at| planes[at])
        .collect();
    let (width, height, rgb) = ppm("rgb.ppm");
    let images = [
        (1, 1, tints(1), 1, "gray16.j2k", vec![2]),
        (4, 4, tints(4), 4, "rgba.j2k", four),
        (
            width,
            height,
            CAL_RGB.to_string(),
            3,
            "rgb-lrcp.j2k",
            rgb.clone(),
        ),
        (width, height, ICC_RGB.to_string(), 3, "rgb.jp2", rgb),
    ];
    for (width, height, space, n, name, samples) in images {
        let doc = document(
            width,
            height,
            &format!("/Filter /JPXDecode /ColorSpace {space}"),
            fixture(name),
            None,
            (n, &program(n)),
        );
        let space = color_space(&doc);
        let pixels = samples.chunks(n).map(<[u8]>::to_vec);
        let expected = uncached(&space, &space.ranges(), pixels).unwrap();
        assert!(load_image(&doc).unwrap() == expected, "{name}");
    }
}

#[test]
fn adr0149_i1_i4_black_is_not_an_empty_slot() {
    for n in 1..=7 {
        let pixels = vec![vec![0; n]; 12];
        let mut table = ColorTable::new(n, pixels.len());
        let (colors, converted) = run(&mut table, &pixels);
        assert_eq!(colors, painted(&pixels), "{n}");
        assert_eq!(converted, [0], "{n}");
    }
    // The tint 0 is (0, 0, 1) by the function of the space.
    let image = Image::new(4, 1, 8, vec![0; 12]);
    assert_eq!(image.loaded().unwrap(), [0, 0, 255].repeat(12));
}

#[test]
fn adr0149_i1_i4_colliding_colors_replace_each_other() {
    // A table of 64 slots, for 64 pixels.
    let first = vec![10, 20, 30];
    let other = (0..=255)
        .map(|c| vec![200, 100, c])
        .find(|c| slot(c, 6) == slot(&first, 6))
        .unwrap();
    let pixels: Vec<Vec<u8>> = (0..64).map(|i| [&first, &other][i % 2].clone()).collect();
    let mut table = ColorTable::new(3, pixels.len());
    assert_eq!(slots(&table), 64);
    let (colors, converted) = run(&mut table, &pixels);
    assert_eq!(colors, painted(&pixels));
    assert_eq!(converted, (0..64).collect::<Vec<_>>());

    let samples = pixels.concat().into_iter().map(u32::from).collect();
    let image = Image::new(8, 3, 8, samples);
    assert_eq!(image.loaded().unwrap(), image.reference().unwrap());
    assert_eq!(image.loaded().unwrap(), pixels.concat());
}

#[test]
fn adr0149_i2_a_failing_color_stops_at_its_first_pixel() {
    // The tint 1 divides by 0, and the tint 0 overflows.
    let failing = "{ dup 1 eq { 0 div } { dup 0 eq { pop 99999 99999 mul } if } ifelse dup dup }";
    let error = |samples: &[u32]| {
        let image = Image {
            program: failing.to_string(),
            ..Image::new(samples.len(), 1, 8, samples.to_vec())
        };
        let error = image.loaded().err().unwrap().to_string();
        assert_eq!(error, image.reference().err().unwrap().to_string());
        error
    };
    let (divides, overflows) = (error(&[9, 7, 255, 0]), error(&[9, 7, 0, 255]));
    assert_eq!(divides, "undefined result in a PostScript function");
    assert_ne!(divides, overflows);
    // A color that shares the slot of the tint 1, before it: 4 slots.
    let shares = (1..255)
        .find(|&c| slot(&[c], 2) == slot(&[255], 2))
        .unwrap();
    assert_eq!(error(&[shares.into(), 255, 0, 0]), divides);

    let mut table = ColorTable::new(1, 4);
    let mut converted = Vec::new();
    let pixels = [shares, 255, shares, 255, shares];
    let results: Vec<Option<[u8; 3]>> = pixels
        .iter()
        .enumerate()
        .map(|(i, &c)| {
            table
                .color(&[c], || {
                    converted.push(i);
                    match c {
                        255 => Err(Error::new("no color")),
                        c => Ok(paint(&[c])),
                    }
                })
                .ok()
        })
        .collect();
    let color = Some(paint(&[shares]));
    assert_eq!(results, [color, None, color, None, color]);
    // The failures left the first color in its slot.
    assert_eq!(converted, [0, 1, 3]);
}

#[test]
fn adr0149_i3_slots_follow_the_pixels() {
    let expected = [
        (1, 2),
        (2, 2),
        (3, 4),
        ((1 << 20) - 1, 1 << 20),
        (1 << 20, 1 << 20),
        ((1 << 20) + 1, 1 << 20),
        (1 << 26, 1 << 20),
    ];
    for (pixels, count) in expected {
        for n in [1, 7] {
            assert_eq!(slots(&ColorTable::new(n, pixels)), count, "{pixels}");
        }
        assert!(matches!(ColorTable::new(8, pixels), ColorTable::Keyed(_)));
    }
}

#[test]
fn adr0149_i4_conversions_are_bounded() {
    for n in 1..=7 {
        for count in [1, 2, 100, 5000] {
            let pixels: Vec<Vec<u8>> = mixed(count as u64, count, n, 8)
                .chunks(n)
                .map(|comps| comps.iter().map(|&c| c as u8).collect())
                .collect();
            let (colors, converted) = run(&mut ColorTable::new(n, count), &pixels);
            assert_eq!(colors, painted(&pixels), "{n} {count}");
            let kinds = pixels.iter().collect::<HashSet<_>>().len();
            assert!(
                (kinds..=count).contains(&converted.len()),
                "{n} {count}: {kinds} colors, {} conversions",
                converted.len()
            );
            assert!(
                converted
                    .iter()
                    .all(|&i| i == 0 || pixels[i] != pixels[i - 1]),
                "{n} {count}"
            );
        }
    }
}

#[test]
fn adr0149_i5_eight_components_convert_each_color_once() {
    // 65,536 colors, twice, in another order the second time.
    let color = |i: u32| {
        let [_, _, a, b] = i.to_be_bytes();
        vec![a, b, 0, 1, 2, b, a, 3]
    };
    let pixels: Vec<Vec<u8>> = (0..1 << 16)
        .chain((0..1 << 16).map(|i| (i * 40503) & 0xffff))
        .map(color)
        .collect();
    let (colors, converted) = run(&mut ColorTable::new(8, pixels.len()), &pixels);
    assert!(colors == painted(&pixels));
    assert!(converted == (0..1 << 16).collect::<Vec<_>>());
}

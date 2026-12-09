//! JPXDecode images on the page (docs/adr/0071): the colour space of the
//! dictionary and of the JP2 header, the palette, the opacity of
//! `SMaskInData`, `Decode`, and the errors.

use crate::jpx::tests::{fixture, ppm};
use crate::png::zlib;
use crate::raster::Canvas;
use crate::render::image_tests::pdf_with_streams;
use crate::render::tests::render_pdf;

/// A box of JP2.
fn jp2_box(kind: &[u8; 4], contents: &[u8]) -> Vec<u8> {
    let mut out = ((contents.len() + 8) as u32).to_be_bytes().to_vec();
    out.extend(kind);
    out.extend(contents);
    out
}

/// A JP2 file of `codestream` whose `jp2h` holds `ihdr` and `boxes`.
fn jp2(codestream: &[u8], boxes: &[Vec<u8>]) -> Vec<u8> {
    let mut header = jp2_box(b"ihdr", &[0, 0, 0, 1, 0, 0, 0, 1, 0, 1, 7, 7, 0, 0]);
    boxes.iter().for_each(|b| header.extend(b));
    let mut out = jp2_box(b"jP  ", b"\r\n\x87\n");
    out.extend(jp2_box(b"ftyp", b"jp2 \0\0\0\0jp2 "));
    out.extend(jp2_box(b"jp2h", &header));
    out.extend(jp2_box(b"jp2c", codestream));
    out
}

fn colr(enumerated: u32) -> Vec<u8> {
    let mut contents = vec![1, 0, 0];
    contents.extend(enumerated.to_be_bytes());
    jp2_box(b"colr", &contents)
}

/// A `cdef` box of `(channel, type, association)`.
fn cdef(entries: &[(u16, u16, u16)]) -> Vec<u8> {
    let mut contents = (entries.len() as u16).to_be_bytes().to_vec();
    entries.iter().for_each(|&(c, t, a)| {
        [c, t, a]
            .iter()
            .for_each(|v| contents.extend(v.to_be_bytes()));
    });
    jp2_box(b"cdef", &contents)
}

/// Draws images of `width × height` samples on a page of as many points
/// at 72 dpi, one pixel per sample.
/// RGB for an image: an ICCBased space of three components, the object 9
/// that [`draw`] adds.
const RGB: &str = "[/ICCBased 9 0 R]";

fn draw(width: usize, height: usize, streams: &[(String, Vec<u8>)]) -> Result<Canvas, String> {
    let content = format!("q {width} 0 0 {height} 0 0 cm /X1 Do Q");
    let mut streams = streams.to_vec();
    streams.resize(4, ("/Type /XObject /Subtype /PS".to_string(), Vec::new()));
    streams.push(("/N 3".to_string(), b"profile".to_vec()));
    let pdf = pdf_with_streams(&format!("0 0 {width} {height}"), &content, &streams);
    render_pdf(&pdf, 72).map_err(|e| e.to_string())
}

fn jpx(width: usize, height: usize, dict: &str, data: Vec<u8>) -> Result<Canvas, String> {
    draw(
        width,
        height,
        &[(
            format!(
                "/Type /XObject /Subtype /Image /Width {width} /Height {height} /Filter /JPXDecode {dict}"
            ),
            data,
        )],
    )
}

/// An image of 8-bit Flate samples, with an SMask of `alpha` if any.
fn flate(width: usize, height: usize, space: &str, samples: &[u8], alpha: Option<&[u8]>) -> Canvas {
    let image = format!(
        "/Type /XObject /Subtype /Image /Width {width} /Height {height} /ColorSpace {space} /BitsPerComponent 8 /Filter /FlateDecode"
    );
    let mut streams = vec![(
        match alpha {
            Some(_) => format!("{image} /SMask 6 0 R"),
            None => image,
        },
        zlib(samples),
    )];
    if let Some(alpha) = alpha {
        streams.push((
            format!(
                "/Type /XObject /Subtype /Image /Width {width} /Height {height} /ColorSpace /DeviceGray /BitsPerComponent 8 /Filter /FlateDecode"
            ),
            zlib(alpha),
        ));
    }
    draw(width, height, &streams).unwrap()
}

#[test]
fn adr0071_i1_a_jpx_image_draws_its_samples() {
    let (w, h, original) = ppm("rgb.ppm");
    let canvas = jpx(w, h, "", fixture("rgb-lrcp.j2k")).unwrap();
    assert_eq!(canvas.pixels, original);
    let with_space = jpx(w, h, &format!("/ColorSpace {RGB}"), fixture("rgb.jp2")).unwrap();
    assert_eq!(with_space.pixels, original);
}

#[test]
fn adr0071_i4_the_color_space_of_the_dictionary_wins_over_colr() {
    let (w, h, original) = ppm("rgb.ppm");
    let codestream = fixture("rgb-lrcp.j2k");
    let sycc = jp2(&codestream, &[colr(18)]);
    let gray = jp2(&codestream, &[colr(17)]);
    for data in [sycc.clone(), gray] {
        let canvas = jpx(w, h, &format!("/ColorSpace {RGB}"), data).unwrap();
        assert_eq!(canvas.pixels, original);
    }
    // Without ColorSpace, the colr box of sYCC turns the samples to RGB.
    assert_ne!(jpx(w, h, "", sycc).unwrap().pixels, original);
}

#[test]
fn adr0071_i7_a_16_bit_sample_511_is_2() {
    let canvas = jpx(1, 1, "/ColorSpace /DeviceGray", fixture("gray16.j2k")).unwrap();
    assert_eq!(canvas.pixels, [2, 2, 2]);
}

#[test]
fn adr0071_i8_a_palette_maps_the_indices_to_its_colors() {
    // index.j2k: 4 × 2 samples of the indices 0 1 2 3 0 1 2 3.
    let colors: [[u8; 3]; 4] = [[255, 0, 0], [0, 128, 0], [0, 0, 255], [17, 34, 51]];
    let mut pclr = vec![0, 4, 3, 7, 7, 7];
    colors.iter().for_each(|c| pclr.extend(c));
    let cmap = [0u8, 0, 1, 0, 0, 0, 1, 1, 0, 0, 1, 2];
    let data = jp2(
        &fixture("index.j2k"),
        &[colr(16), jp2_box(b"pclr", &pclr), jp2_box(b"cmap", &cmap)],
    );
    let canvas = jpx(4, 2, "", data).unwrap();
    let expected: Vec<u8> = (0..8).flat_map(|i| colors[i % 4]).collect();
    assert_eq!(canvas.pixels, expected);
}

/// The planes of rgba.raw: 4 × 4 samples of R, G, B and the opacity.
fn rgba() -> (Vec<u8>, Vec<u8>) {
    let raw = fixture("rgba.raw");
    let rgb = (0..16)
        .flat_map(|i| [raw[i], raw[16 + i], raw[32 + i]])
        .collect();
    (rgb, raw[48..].to_vec())
}

#[test]
fn adr0071_i8_smaskindata_1_draws_the_opacity_channel() {
    let (rgb, alpha) = rgba();
    let definitions = cdef(&[(0, 0, 1), (1, 0, 2), (2, 0, 3), (3, 1, 0)]);
    let data = jp2(&fixture("rgba.j2k"), &[colr(16), definitions]);
    let canvas = jpx(4, 4, "/SMaskInData 1", data).unwrap();
    assert_eq!(canvas, flate(4, 4, RGB, &rgb, Some(&alpha)));
}

#[test]
fn adr0071_i8_smaskindata_1_without_cdef_draws_opaque() {
    let (rgb, _) = rgba();
    let data = fixture("rgba.j2k");
    let with = jpx(
        4,
        4,
        &format!("/ColorSpace {RGB} /SMaskInData 1"),
        data.clone(),
    )
    .unwrap();
    let without = jpx(4, 4, &format!("/ColorSpace {RGB} /SMaskInData 0"), data).unwrap();
    assert_eq!(with, without);
    assert_eq!(with, flate(4, 4, RGB, &rgb, None));
}

#[test]
fn adr0071_i11_smaskindata_2_undoes_the_premultiplied_opacity() {
    let (rgb, alpha) = rgba();
    let definitions = cdef(&[(0, 0, 1), (1, 0, 2), (2, 0, 3), (3, 2, 0)]);
    let data = jp2(&fixture("rgba.j2k"), &[colr(16), definitions]);
    let canvas = jpx(4, 4, "/SMaskInData 2", data).unwrap();
    let undone: Vec<u8> = rgb
        .iter()
        .enumerate()
        .map(|(i, &c)| match u32::from(alpha[i / 3]) {
            0 => 0,
            a => ((u32::from(c) * 255 + a / 2) / a).min(255) as u8,
        })
        .collect();
    assert_eq!(canvas, flate(4, 4, RGB, &undone, Some(&alpha)));
}

#[test]
fn adr0071_i9_the_errors_of_the_dictionary() {
    let data = fixture("rgba.j2k");
    let mask = (
        "/Type /XObject /Subtype /Image /Width 4 /Height 4 /ColorSpace /DeviceGray /BitsPerComponent 8".to_string(),
        vec![0; 16],
    );
    let image = |dict: &str| {
        (
            format!("/Type /XObject /Subtype /Image /Width 4 /Height 4 /Filter /JPXDecode {dict}"),
            data.clone(),
        )
    };
    let error = draw(4, 4, &[image("/SMask 6 0 R /SMaskInData 1"), mask]).unwrap_err();
    assert!(error.contains("SMask with SMaskInData"), "{error}");
    let error = draw(4, 4, &[image("/ImageMask true")]).unwrap_err();
    assert!(
        error.contains("unsupported ImageMask with JPXDecode"),
        "{error}"
    );
}

#[test]
fn adr0071_i10_decode_changes_nothing() {
    let (w, h, original) = ppm("rgb.ppm");
    let canvas = jpx(w, h, "/Decode [1 0 1 0 1 0]", fixture("rgb-lrcp.j2k")).unwrap();
    assert_eq!(canvas.pixels, original);
}

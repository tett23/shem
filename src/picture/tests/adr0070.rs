//! JBIG2Decode images on the page (docs/adr/0070): the segments of
//! `JBIG2Globals` and of the stream draw the same image.

use crate::jbig2::tests::globals_and_page;
use crate::raster::Canvas;
use crate::render::image_tests::pdf_with_streams;
use crate::render::tests::render_pdf;

const IMAGE: &str = "/Type /XObject /Subtype /Image /Width 40 /Height 30 /ColorSpace /DeviceGray /BitsPerComponent 1";

/// Draws the image `/X1` of `streams` on a page of 40 × 30 points at
/// 72 dpi, one pixel per sample.
fn draw(streams: &[(String, Vec<u8>)]) -> crate::error::Result<Canvas> {
    let pdf = pdf_with_streams("0 0 40 30", "q 40 0 0 30 0 0 cm /X1 Do Q", streams);
    render_pdf(&pdf, 72)
}

#[test]
fn adr0070_i2_jbig2globals_and_the_stream_draw_the_same_image() {
    let (globals, stream, samples) = globals_and_page();
    let mut whole = globals.clone();
    whole.extend(&stream);
    let hex: String = stream.iter().map(|b| format!("{b:02x}")).collect();
    let plain = draw(&[(IMAGE.to_string(), samples)]).unwrap();
    // The globals are the second stream, the object 6.
    let apart = draw(&[
        (
            format!("{IMAGE} /Filter /JBIG2Decode /DecodeParms << /JBIG2Globals 6 0 R >>"),
            stream,
        ),
        (String::new(), globals.clone()),
    ])
    .unwrap();
    let inline = draw(&[(format!("{IMAGE} /Filter /JBIG2Decode"), whole.clone())]).unwrap();
    let chained = draw(&[
        (
            format!(
                "{IMAGE} /Filter [/ASCIIHexDecode /JBIG2Decode] /DecodeParms [null << /JBIG2Globals 6 0 R >>]"
            ),
            format!("{hex}>").into_bytes(),
        ),
        (String::new(), globals),
    ])
    .unwrap();
    assert!(plain.pixels.contains(&0));
    assert!(plain.pixels.contains(&255));
    assert_eq!(apart.pixels, plain.pixels);
    assert_eq!(inline.pixels, plain.pixels);
    assert_eq!(chained.pixels, plain.pixels);
    // JBIG2Decode is only the last filter of an image.
    let error = draw(&[(
        format!("{IMAGE} /Filter [/JBIG2Decode /ASCIIHexDecode]"),
        whole,
    )])
    .unwrap_err()
    .to_string();
    assert!(error.contains("JBIG2Decode"), "{error}");
}

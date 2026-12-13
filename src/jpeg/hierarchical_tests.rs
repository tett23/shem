use super::{decode, length};

fn segment(data: &mut Vec<u8>, marker: u8, body: &[u8]) {
    data.extend_from_slice(&[0xFF, marker]);
    data.extend_from_slice(&(body.len() as u16 + 2).to_be_bytes());
    data.extend_from_slice(body);
}

fn header(width: u16, height: u16) -> [u8; 9] {
    let [x1, x0] = width.to_be_bytes();
    let [y1, y0] = height.to_be_bytes();
    [8, y1, y0, x1, x0, 1, 1, 0x11, 0]
}

fn tables(data: &mut Vec<u8>) {
    let mut quant = [1; 65];
    quant[0] = 0;
    segment(data, 0xDB, &quant);
    // Canonical length-four DC codes 0 through 11 select categories 0 through
    // 11. The only AC code is the one-bit zero, which signals an end of block.
    let mut huffman = vec![0; 17];
    huffman[4] = 12;
    huffman.extend(0..12);
    huffman.extend([0x10, 1]);
    huffman.extend([0; 16]);
    segment(data, 0xC4, &huffman);
}

fn frame(data: &mut Vec<u8>, marker: u8, dims: (u16, u16), dc_codes: &[i16]) {
    segment(data, marker, &header(dims.0, dims.1));
    segment(data, 0xDA, &[1, 1, 0, 0, 63, 0]);
    let mut bits = Vec::new();
    let mut write = |value: u16, count| {
        bits.extend((0..count).rev().map(|bit| ((value >> bit) & 1) as u8));
    };
    for &dc in dc_codes {
        let width = 16 - dc.unsigned_abs().leading_zeros();
        write(width as u16, 4);
        if width != 0 {
            let value = if dc < 0 {
                ((1i32 << width) - 1 + i32::from(dc)) as u16
            } else {
                dc as u16
            };
            write(value, width);
        }
        write(0, 1);
    }
    bits.resize(bits.len().div_ceil(8) * 8, 1);
    for octet in bits.as_chunks::<8>().0 {
        let byte = octet.iter().fold(0, |value, &bit| (value << 1) | bit);
        data.push(byte);
        if byte == 0xFF {
            data.push(0);
        }
    }
}

fn hierarchical_header(width: u16, height: u16) -> Vec<u8> {
    let mut data = vec![0xFF, 0xD8];
    tables(&mut data);
    segment(&mut data, 0xDE, &header(width, height));
    data
}

#[test]
fn adr0106_i1_i2_a1_hierarchical_jpeg_frames() {
    // DC / 8 + 128 makes the two base blocks 9 and 12. J.1.1.2 puts
    // the source at even positions and truncates each average at odd ones.
    // Differential DC values 24, -16, 8 add 3, -2, 1 independently.
    let mut horizontal = hierarchical_header(17, 1);
    frame(&mut horizontal, 0xC0, (9, 1), &[-952, 24]);
    segment(&mut horizontal, 0xDF, &[0x10]);
    frame(&mut horizontal, 0xC5, (17, 1), &[24, -16, 8]);
    horizontal.extend([0xFF, 0xD9]);
    let horizontal_image = decode(&horizontal).unwrap();
    assert_eq!((horizontal_image.width, horizontal_image.height), (17, 1));
    assert_eq!(
        horizontal_image.samples,
        [12, 12, 12, 12, 12, 12, 12, 12, 7, 7, 7, 7, 7, 7, 7, 8, 13]
    );

    let mut vertical = hierarchical_header(1, 17);
    frame(&mut vertical, 0xC1, (1, 9), &[-952, 24]);
    segment(&mut vertical, 0xDF, &[0x01]);
    frame(&mut vertical, 0xC5, (1, 17), &[24, -16, 8]);
    vertical.extend([0xFF, 0xD9]);
    let vertical_image = decode(&vertical).unwrap();
    assert_eq!((vertical_image.width, vertical_image.height), (1, 17));
    assert_eq!(vertical_image.samples, horizontal_image.samples);

    let both = {
        let mut data = hierarchical_header(3, 3);
        frame(&mut data, 0xC0, (1, 1), &[0]);
        segment(&mut data, 0xDF, &[0x11]);
        frame(&mut data, 0xC5, (2, 2), &[56]);
        segment(&mut data, 0xDF, &[0x11]);
        frame(&mut data, 0xC5, (3, 3), &[-16]);
        data.extend([0xFF, 0xD9]);
        data
    };
    assert_eq!(decode(&both).unwrap().samples, [133; 9]);
    assert_eq!(length(&both).unwrap(), both.len());
    for end in [0, both.len() - 3, both.len() - 2, both.len() - 1] {
        assert!(decode(&both[..end]).is_err(), "prefix {end}");
    }

    let mut inconsistent = hierarchical_header(3, 1);
    frame(&mut inconsistent, 0xC0, (1, 1), &[0]);
    segment(&mut inconsistent, 0xDF, &[0x10]);
    frame(&mut inconsistent, 0xC5, (3, 1), &[0]);
    inconsistent.extend([0xFF, 0xD9]);
    assert!(decode(&inconsistent).is_err());

    let mut over_limit = hierarchical_header(65535, 65535);
    over_limit.extend([0xFF, 0xD9]);
    assert_eq!(
        decode(&over_limit).unwrap_err().message(),
        super::too_large().message()
    );
}

#[test]
fn adr0106_i3_non_hierarchical_regression() {
    let mut data = vec![0xFF, 0xD8];
    tables(&mut data);
    frame(&mut data, 0xC0, (9, 1), &[-952, 24]);
    data.extend([0xFF, 0xD9]);
    assert_eq!(decode(&data).unwrap().samples, [9, 9, 9, 9, 9, 9, 9, 9, 12]);
}

#[test]
fn adr0106_i1_i2_a1_hierarchical_jpeg_pdf_rendering() {
    use crate::pdf::tests::build_pdf_bytes;
    use crate::render::tests::render_pdf;
    let mut jpeg = hierarchical_header(2, 2);
    frame(&mut jpeg, 0xC0, (1, 1), &[0]);
    segment(&mut jpeg, 0xDF, &[0x11]);
    frame(&mut jpeg, 0xC5, (2, 2), &[56]);
    jpeg.extend([0xFF, 0xD9]);

    let pdf = |width: u32, colorspace: &str, data: &[u8]| {
        let drawing = b"q 2 0 0 2 0 0 cm /X1 Do Q";
        let mut objects = [
            b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
            b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
            b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 2 2] /Contents 4 0 R
                /Resources << /XObject << /X1 5 0 R >> >> >>"
                .to_vec(),
            format!("<< /Length {} >>\nstream\n", drawing.len()).into_bytes(),
            format!(
                "<< /Type /XObject /Subtype /Image /Width {width} /Height 2
                      /ColorSpace /{colorspace} /BitsPerComponent 8 /Filter /DCTDecode
                      /Length {} >>\nstream\n",
                data.len()
            )
            .into_bytes(),
        ];
        objects[3].extend_from_slice(drawing);
        objects[3].extend_from_slice(b"\nendstream");
        objects[4].extend_from_slice(data);
        objects[4].extend_from_slice(b"\nendstream");
        build_pdf_bytes(&objects, "")
    };
    let canvas = render_pdf(&pdf(2, "DeviceGray", &jpeg), 72).unwrap();
    assert_eq!((canvas.width, canvas.height), (2, 2));
    assert_eq!(canvas.pixels, [135; 12]);
    assert!(
        render_pdf(&pdf(1, "DeviceGray", &jpeg), 72)
            .unwrap_err()
            .message()
            .contains("Width")
    );
    assert!(
        render_pdf(&pdf(2, "DeviceRGB", &jpeg), 72)
            .unwrap_err()
            .message()
            .contains("components")
    );
    assert!(render_pdf(&pdf(2, "DeviceGray", &jpeg[..jpeg.len() - 2]), 72).is_err());
}

#[test]
fn adr0106_i1_a1_hierarchy_expands_horizontally_before_vertically() {
    let mut data = hierarchical_header(17, 17);
    // Four reference blocks: top row 9, 10 and bottom row 9, 12.
    frame(&mut data, 0xC0, (9, 9), &[-952, 8, -8, 24]);
    segment(&mut data, 0xDF, &[0x11]);
    frame(&mut data, 0xC5, (17, 17), &[0; 9]);
    data.extend([0xFF, 0xD9]);
    let image = decode(&data).unwrap();
    let at = |x: usize, y: usize| image.samples[y * 17 + x];
    assert_eq!(at(15, 15), 9); // Vertical-first truncation would give 10.
    assert_eq!(at(16, 16), 12);
}

#[test]
fn adr0106_i1_hierarchy_keeps_reference_word_until_the_final_frame() {
    let mut data = hierarchical_header(1, 1);
    frame(&mut data, 0xC0, (1, 1), &[0]);
    frame(&mut data, 0xC5, (1, 1), &[-1600]); // 128 - 200, modulo 2^16.
    frame(&mut data, 0xC5, (1, 1), &[1600]); // The positive difference restores 128.
    data.extend([0xFF, 0xD9]);
    assert_eq!(decode(&data).unwrap().samples, [128]);
}

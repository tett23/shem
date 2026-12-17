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

fn header_multi(width: u16, height: u16, components: &[(u8, u8, u8)]) -> Vec<u8> {
    let [x1, x0] = width.to_be_bytes();
    let [y1, y0] = height.to_be_bytes();
    let mut out = vec![8, y1, y0, x1, x0, components.len() as u8];
    for &(id, h, v) in components {
        out.push(id);
        out.push((h << 4) | v);
        out.push(0);
    }
    out
}

fn hierarchical_header_multi(width: u16, height: u16, components: &[(u8, u8, u8)]) -> Vec<u8> {
    let mut data = vec![0xFF, 0xD8];
    tables(&mut data);
    segment(&mut data, 0xDE, &header_multi(width, height, components));
    data
}

fn encode_scan_bits(data: &mut Vec<u8>, dc_codes: &[i16]) {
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

fn frame_multi(
    data: &mut Vec<u8>,
    marker: u8,
    dims: (u16, u16),
    components: &[(u8, u8, u8)],
    dc_codes: &[i16],
) {
    segment(data, marker, &header_multi(dims.0, dims.1, components));
    let mut sos = vec![components.len() as u8];
    for &(id, _, _) in components {
        sos.push(id);
        sos.push(0);
    }
    sos.extend_from_slice(&[0, 63, 0]);
    segment(data, 0xDA, &sos);
    encode_scan_bits(data, dc_codes);
}

fn app14(data: &mut Vec<u8>, transform: u8) {
    let mut body = b"Adobe".to_vec();
    body.extend_from_slice(&[0, 100, 0, 0, 0, 0, transform]);
    segment(data, 0xEE, &body);
}

#[test]
fn adr0115_i1_a1_multicomponent_hierarchical_jpeg() {
    // 1. 3-component 4:4:4 (9x1): SOF0 (5x1) -> EXP(0x10) -> SOF5 (9x1).
    let comps_444 = [(1, 1, 1), (2, 1, 1), (3, 1, 1)];
    let mut ycc_444 = hierarchical_header_multi(9, 1, &comps_444);
    // Base 5x1 (1 MCU): Y=128+10 (dc=80), Cb=128-20 (dc=-160), Cr=128+30 (dc=240).
    frame_multi(&mut ycc_444, 0xC0, (5, 1), &comps_444, &[80, -160, 240]);
    segment(&mut ycc_444, 0xDF, &[0x10]);
    // Diff 9x1 (2 MCUs): MCU0=(+4, +8, -10), MCU1=(-2, +12, +6).
    frame_multi(
        &mut ycc_444,
        0xC5,
        (9, 1),
        &comps_444,
        &[32, 64, -80, -16, 96, 48],
    );
    ycc_444.extend([0xFF, 0xD9]);
    let img_444 = decode(&ycc_444).unwrap();
    assert_eq!(
        (img_444.width, img_444.height, img_444.components),
        (9, 1, 3)
    );
    let mut expected_444 = Vec::with_capacity(9 * 3);
    for x in 0..9usize {
        let (dy, dcb, dcr) = if x < 8 { (4, 8, -10) } else { (-2, 12, 6) };
        let y = (138 + dy).clamp(0, 255) as u16;
        let cb = (108 + dcb).clamp(0, 255) as u16;
        let cr = (158 + dcr).clamp(0, 255) as u16;
        let rgb = super::ycbcr_to_rgb([y, cb, cr], 8);
        expected_444.extend(rgb.map(|v| v as u8));
    }
    assert_eq!(img_444.samples, expected_444);

    // 2. 3-component 4:2:0 (17x17): SOF0 (9x9) -> EXP(0x11) -> SOF5 (17x17).
    // Base 9x9 has 1 MCU: 4 Y blocks (all 128), 1 Cb block (128+16=144), 1 Cr block (128-16=112).
    // Diff 17x17 has 4 MCUs (each 4 Y, 1 Cb, 1 Cr).
    // Set MCU (0,0) Y0=+8, Cb=+16, Cr=-8; MCU (1,0) Cb=-32; others 0.
    let comps_420 = [(1, 2, 2), (2, 1, 1), (3, 1, 1)];
    let mut ycc_420 = hierarchical_header_multi(17, 17, &comps_420);
    frame_multi(
        &mut ycc_420,
        0xC0,
        (9, 9),
        &comps_420,
        &[0, 0, 0, 0, 128, -128],
    );
    segment(&mut ycc_420, 0xDF, &[0x11]);
    #[rustfmt::skip]
    let diff_420 = [
        // MCU (0, 0): Y0, Y1, Y2, Y3, Cb, Cr
        64, 0, 0, 0, 128, -64,
        // MCU (1, 0): Y0..Y3, Cb, Cr
        0, 0, 0, 0, -256, 0,
        // MCU (0, 1)
        0, 0, 0, 0, 0, 0,
        // MCU (1, 1)
        0, 0, 0, 0, 0, 0,
    ];
    frame_multi(&mut ycc_420, 0xC5, (17, 17), &comps_420, &diff_420);
    ycc_420.extend([0xFF, 0xD9]);
    let img_420 = decode(&ycc_420).unwrap();
    assert_eq!(
        (img_420.width, img_420.height, img_420.components),
        (17, 17, 3)
    );
    // Independent calculation of 17x17 planes:
    // Y: base 9x9 is 128 everywhere -> expanded 17x17 is 128 everywhere.
    // Diff adds +8 for x < 8 && y < 8.
    let y_plane: Vec<u16> = (0..17 * 17)
        .map(|i| {
            let (x, y) = (i % 17, i / 17);
            if x < 8 && y < 8 { 136 } else { 128 }
        })
        .collect();
    // Cb: base 5x5 is 144 -> expanded 9x9 is 144. Diff adds +16 for x < 8 && y < 8, -32 for x == 8 && y < 8.
    let cb_sub: Vec<u16> = (0..9 * 9)
        .map(|i| {
            let (x, y) = (i % 9, i / 9);
            if y < 8 {
                if x < 8 { 160 } else { 112 }
            } else {
                144
            }
        })
        .collect();
    // Cr: base 5x5 is 112 -> expanded 9x9 is 112. Diff adds -8 for x < 8 && y < 8.
    let cr_sub: Vec<u16> = (0..9 * 9)
        .map(|i| {
            let (x, y) = (i % 9, i / 9);
            if x < 8 && y < 8 { 104 } else { 112 }
        })
        .collect();
    // Fancy h2v2 upsampling on 9x9 -> 17x17.
    let fancy_h2v2 = |sub: &[u16], x: usize, y: usize| -> u16 {
        let r = y / 2;
        let far = if y.is_multiple_of(2) {
            r.saturating_sub(1)
        } else {
            (r + 1).min(8)
        };
        let row_near = &sub[r * 9..(r + 1) * 9];
        let row_far = &sub[far * 9..(far + 1) * 9];
        let mut h = [0u16; 18];
        let v = |i: usize| (row_near[i] as u32 * 3 + row_far[i] as u32) as u16;
        let mut last = v(0);
        h[0] = ((last as u32 * 4 + 8) >> 4) as u16;
        let mut this = v(1);
        h[1] = ((last as u32 * 3 + this as u32 + 7) >> 4) as u16;
        last = v(0);
        this = v(1);
        for i in 1..8 {
            let next = v(i + 1);
            h[2 * i] = ((this as u32 * 3 + last as u32 + 8) >> 4) as u16;
            h[2 * i + 1] = ((this as u32 * 3 + next as u32 + 7) >> 4) as u16;
            last = this;
            this = next;
        }
        h[16] = ((this as u32 * 3 + last as u32 + 8) >> 4) as u16;
        h[17] = ((this as u32 * 4 + 7) >> 4) as u16;
        h[x]
    };
    let mut expected_420 = Vec::with_capacity(17 * 17 * 3);
    for y in 0..17 {
        for x in 0..17 {
            let rgb = super::ycbcr_to_rgb(
                [
                    y_plane[y * 17 + x],
                    fancy_h2v2(&cb_sub, x, y),
                    fancy_h2v2(&cr_sub, x, y),
                ],
                8,
            );
            expected_420.extend(rgb.map(|v| v as u8));
        }
    }
    assert_eq!(img_420.samples, expected_420);

    // 3. 4-component (9x1): without APP14 (Transform::None) and with APP14 transform=2 (YCCK).
    let comps_4 = [(1, 1, 1), (2, 1, 1), (3, 1, 1), (4, 1, 1)];
    let build_4comp = |with_app14: bool| {
        let mut data = hierarchical_header_multi(9, 1, &comps_4);
        if with_app14 {
            app14(&mut data, 2);
        }
        // Base 5x1: (138, 108, 158, 200) -> dc = (80, -160, 240, 576).
        frame_multi(&mut data, 0xC0, (5, 1), &comps_4, &[80, -160, 240, 576]);
        segment(&mut data, 0xDF, &[0x10]);
        // Diff 9x1 (2 MCUs): MCU0=(+4, +8, -10, -20), MCU1=(-2, +12, +6, +10).
        frame_multi(
            &mut data,
            0xC5,
            (9, 1),
            &comps_4,
            &[32, 64, -80, -160, -16, 96, 48, 80],
        );
        data.extend([0xFF, 0xD9]);
        data
    };
    let img_cmyk = decode(&build_4comp(false)).unwrap();
    assert_eq!(
        (img_cmyk.width, img_cmyk.height, img_cmyk.components),
        (9, 1, 4)
    );
    let mut expected_cmyk = Vec::with_capacity(9 * 4);
    let mut expected_ycck = Vec::with_capacity(9 * 4);
    for x in 0..9usize {
        let (d0, d1, d2, d3) = if x < 8 {
            (4, 8, -10, -20)
        } else {
            (-2, 12, 6, 10)
        };
        let c0 = (138 + d0).clamp(0, 255) as u16;
        let c1 = (108 + d1).clamp(0, 255) as u16;
        let c2 = (158 + d2).clamp(0, 255) as u16;
        let c3 = (200 + d3).clamp(0, 255) as u16;
        expected_cmyk.extend([c0 as u8, c1 as u8, c2 as u8, c3 as u8]);
        let rgb = super::ycbcr_to_rgb([c0, c1, c2], 8);
        expected_ycck.extend([
            (255 - rgb[0]) as u8,
            (255 - rgb[1]) as u8,
            (255 - rgb[2]) as u8,
            c3 as u8,
        ]);
    }
    assert_eq!(img_cmyk.samples, expected_cmyk);
    let img_ycck = decode(&build_4comp(true)).unwrap();
    assert_eq!(img_ycck.samples, expected_ycck);
}

#[test]
fn adr0115_i2_multicomponent_hierarchy_errors() {
    let comps_3 = [(1, 1, 1), (2, 1, 1), (3, 1, 1)];
    // Component count mismatch: DHP 3 vs SOF0 1.
    let mut count_mismatch = hierarchical_header_multi(8, 8, &comps_3);
    frame(&mut count_mismatch, 0xC0, (8, 8), &[0]);
    count_mismatch.extend([0xFF, 0xD9]);
    assert!(decode(&count_mismatch).is_err());

    // Component ID mismatch: DHP [1,2,3] vs SOF0 [1,2,4].
    let mut id_mismatch = hierarchical_header_multi(8, 8, &comps_3);
    frame_multi(
        &mut id_mismatch,
        0xC0,
        (8, 8),
        &[(1, 1, 1), (2, 1, 1), (4, 1, 1)],
        &[0, 0, 0],
    );
    id_mismatch.extend([0xFF, 0xD9]);
    assert!(decode(&id_mismatch).is_err());

    // Component order mismatch: DHP [1,2,3] vs SOF0 [1,3,2].
    let mut order_mismatch = hierarchical_header_multi(8, 8, &comps_3);
    frame_multi(
        &mut order_mismatch,
        0xC0,
        (8, 8),
        &[(1, 1, 1), (3, 1, 1), (2, 1, 1)],
        &[0, 0, 0],
    );
    order_mismatch.extend([0xFF, 0xD9]);
    assert!(decode(&order_mismatch).is_err());

    // Sampling factor mismatch: DHP 4:2:0 vs SOF0 4:4:4.
    let comps_420 = [(1, 2, 2), (2, 1, 1), (3, 1, 1)];
    let mut sampling_mismatch = hierarchical_header_multi(8, 8, &comps_420);
    frame_multi(&mut sampling_mismatch, 0xC0, (8, 8), &comps_3, &[0, 0, 0]);
    sampling_mismatch.extend([0xFF, 0xD9]);
    assert!(decode(&sampling_mismatch).is_err());

    // EXP dimension mismatch in 4:2:0: DHP 9x9, base 3x3, EXP(0x11), diff 9x9.
    let mut exp_mismatch = hierarchical_header_multi(9, 9, &comps_420);
    frame_multi(&mut exp_mismatch, 0xC0, (3, 3), &comps_420, &[0; 6]);
    segment(&mut exp_mismatch, 0xDF, &[0x11]);
    frame_multi(&mut exp_mismatch, 0xC5, (9, 9), &comps_420, &[0; 6]);
    exp_mismatch.extend([0xFF, 0xD9]);
    assert!(decode(&exp_mismatch).is_err());
}

#[test]
fn adr0115_i3_single_and_non_hierarchical_regression() {
    // 1-component hierarchical regression.
    let mut single = hierarchical_header(3, 3);
    frame(&mut single, 0xC0, (1, 1), &[0]);
    segment(&mut single, 0xDF, &[0x11]);
    frame(&mut single, 0xC5, (2, 2), &[56]);
    segment(&mut single, 0xDF, &[0x11]);
    frame(&mut single, 0xC5, (3, 3), &[-16]);
    single.extend([0xFF, 0xD9]);
    assert_eq!(decode(&single).unwrap().samples, [133; 9]);

    // Non-hierarchical 3-component regression.
    let comps_3 = [(1, 1, 1), (2, 1, 1), (3, 1, 1)];
    let mut non_hier = vec![0xFF, 0xD8];
    tables(&mut non_hier);
    frame_multi(&mut non_hier, 0xC0, (8, 1), &comps_3, &[0, 0, 0]);
    non_hier.extend([0xFF, 0xD9]);
    let img = decode(&non_hier).unwrap();
    let expected_rgb = super::ycbcr_to_rgb([128, 128, 128], 8).map(|v| v as u8);
    assert_eq!(img.samples, expected_rgb.repeat(8));
}

fn progressive_ac_table(data: &mut Vec<u8>) {
    // AC table 0:
    //   len 1: 0     -> 0x00 (EOB)
    //   len 2: 10    -> 0x01 (run 0, size 1)
    //   len 3: 110   -> 0x11 (run 1, size 1), 111 -> 0xF0 (ZRL)
    let mut huffman = vec![0x10, 1, 1, 2];
    huffman.extend([0; 13]);
    huffman.extend([0x00, 0x01, 0x11, 0xF0]);
    segment(data, 0xC4, &huffman);
}

fn push_bits_stuffed(data: &mut Vec<u8>, bits: &mut Vec<u8>) {
    bits.resize(bits.len().div_ceil(8) * 8, 1);
    for octet in bits.as_chunks::<8>().0 {
        let byte = octet.iter().fold(0, |value, &bit| (value << 1) | bit);
        data.push(byte);
        if byte == 0xFF {
            data.push(0);
        }
    }
}

fn encode_huffman_dc_values(data: &mut Vec<u8>, values: &[i16]) {
    let mut bits = Vec::new();
    let mut write = |value: u16, count| {
        bits.extend((0..count).rev().map(|bit| ((value >> bit) & 1) as u8));
    };
    for &v in values {
        let width = 16 - v.unsigned_abs().leading_zeros();
        write(width as u16, 4);
        if width != 0 {
            let enc = if v < 0 {
                ((1i32 << width) - 1 + i32::from(v)) as u16
            } else {
                v as u16
            };
            write(enc, width);
        }
    }
    push_bits_stuffed(data, &mut bits);
}

fn encode_huffman_dc_refine(data: &mut Vec<u8>, refine_bits: &[u8]) {
    let mut bits = refine_bits.to_vec();
    push_bits_stuffed(data, &mut bits);
}

fn sos_multi(data: &mut Vec<u8>, comp_ids: &[u8], ss: u8, se: u8, ah: u8, al: u8) {
    let mut sos = vec![comp_ids.len() as u8];
    for &id in comp_ids {
        sos.push(id);
        sos.push(0);
    }
    sos.extend_from_slice(&[ss, se, (ah << 4) | al]);
    segment(data, 0xDA, &sos);
}

fn encode_lossless_huffman_scan(
    data: &mut Vec<u8>,
    comp_ids: &[u8],
    psv: u8,
    pt: u8,
    diffs: &[i16],
) {
    sos_multi(data, comp_ids, psv, 0, 0, pt);
    encode_huffman_dc_values(data, diffs);
}

struct QmEncoder {
    low: u32,
    width: u32,
    shifts_left: u32,
    bytes: Vec<u8>,
}

impl QmEncoder {
    fn new() -> Self {
        Self {
            low: 0,
            width: 0x10000,
            shifts_left: 11,
            bytes: Vec::new(),
        }
    }

    fn bit(&mut self, bin: &mut u8, value: bool) {
        let entry = super::arith::TABLE[usize::from(*bin & 127)];
        let qe = entry >> 16;
        let mps = *bin & 128;
        let likely = value == (mps != 0);
        self.width -= qe;
        if likely && self.width >= 0x8000 {
            return;
        }
        if likely == (self.width < qe) {
            self.low += self.width;
            self.width = qe;
        }
        let transition = if likely { entry >> 8 } else { entry };
        *bin = mps ^ transition as u8;
        while self.width < 0x8000 {
            self.width <<= 1;
            self.low <<= 1;
            self.shifts_left -= 1;
            if self.shifts_left == 0 {
                self.take_byte();
                self.shifts_left = 8;
            }
        }
    }

    fn take_byte(&mut self) {
        let next = self.low >> 19;
        if next > 255 {
            for byte in self.bytes.iter_mut().rev() {
                *byte = byte.wrapping_add(1);
                if *byte != 0 {
                    break;
                }
            }
        }
        self.bytes.push(next as u8);
        self.low &= 0x7FFFF;
    }

    fn finish(mut self, out: &mut Vec<u8>) {
        let aligned = (self.low + self.width - 1) & !0xFFFF;
        self.low = if aligned < self.low {
            aligned + 0x8000
        } else {
            aligned
        };
        self.low <<= self.shifts_left;
        for _ in 0..3 {
            self.take_byte();
            self.low <<= 8;
        }
        while self.bytes.last() == Some(&0) {
            self.bytes.pop();
        }
        for byte in self.bytes {
            out.push(byte);
            if byte == 0xFF {
                out.push(0);
            }
        }
    }
}

fn arith_dc_diff(
    qm: &mut QmEncoder,
    bins: &mut [u8; 64],
    ctx: &mut usize,
    diff: i32,
    (l, u): (u8, u8),
) {
    let st = *ctx;
    qm.bit(&mut bins[st], diff != 0);
    if diff == 0 {
        *ctx = 0;
        return;
    }
    let sign = usize::from(diff < 0);
    qm.bit(&mut bins[st + 1], sign == 1);
    let mag = diff.unsigned_abs() as i32 - 1;
    let st_mag = st + 2 + sign;
    qm.bit(&mut bins[st_mag], mag != 0);
    let (m, st_bits) = if mag == 0 {
        (0, st_mag)
    } else {
        let size = (31 - mag.leading_zeros()) as usize;
        let m = 1i32 << size;
        for i in 0..size {
            qm.bit(&mut bins[20 + i], true);
        }
        qm.bit(&mut bins[20 + size], false);
        (m, 20 + size)
    };
    *ctx = if m < (1 << l) >> 1 {
        0
    } else if m > (1 << u) >> 1 {
        12 + sign * 4
    } else {
        4 + sign * 4
    };
    let mut bit = m >> 1;
    while bit != 0 {
        qm.bit(&mut bins[st_bits + 14], (mag & bit) != 0);
        bit >>= 1;
    }
}

fn arith_ac_k1(
    qm: &mut QmEncoder,
    bins: &mut [u8; 256],
    fixed: &mut u8,
    kx: u8,
    val_at_k1: Option<i32>,
) {
    let Some(v) = val_at_k1 else {
        qm.bit(&mut bins[0], true); // EOB at k=1
        return;
    };
    qm.bit(&mut bins[0], false); // not EOB
    qm.bit(&mut bins[1], true); // k=1 is non-zero
    let sign = v < 0;
    qm.bit(fixed, sign);
    let mag = v.unsigned_abs() as i32 - 1;
    let (m, st_bits) = if mag == 0 {
        qm.bit(&mut bins[2], false);
        (0, 2)
    } else {
        qm.bit(&mut bins[2], true);
        if mag == 1 {
            qm.bit(&mut bins[2], false);
            (1, 2)
        } else {
            qm.bit(&mut bins[2], true);
            let size = (31 - mag.leading_zeros()) as usize;
            let m = 1i32 << size;
            let base = if 1 <= usize::from(kx) { 189 } else { 217 };
            for i in 1..size {
                qm.bit(&mut bins[base + i - 1], true);
            }
            qm.bit(&mut bins[base + size - 1], false);
            (m, base + size - 1)
        }
    };
    let mut bit = m >> 1;
    while bit != 0 {
        qm.bit(&mut bins[st_bits + 14], (mag & bit) != 0);
        bit >>= 1;
    }
    // EOB at k=2 (st = 3)
    qm.bit(&mut bins[3], true);
}

fn arith_lossless_diff(
    qm: &mut QmEncoder,
    sign_zero: &mut [[u8; 4]; 25],
    magnitude: &mut [[u8; 30]; 2],
    diff: i32,
    left: i32,
    above: i32,
    (l, u): (u8, u8),
) {
    let class = |v: i32| {
        let m = v.abs();
        let cat = i32::from(m > (1 << l) >> 1) + i32::from(m > (1 << u));
        (2 + v.signum() * cat) as usize
    };
    let bins = &mut sign_zero[class(left) * 5 + class(above)];
    qm.bit(&mut bins[0], diff != 0);
    if diff == 0 {
        return;
    }
    qm.bit(&mut bins[1], diff < 0);
    let mag = diff.unsigned_abs() - 1;
    qm.bit(&mut bins[2 + usize::from(diff < 0)], mag != 0);
    if mag == 0 {
        return;
    }
    let m_bins = &mut magnitude[usize::from(above.abs() > (1 << u))];
    let size = mag.ilog2() as usize;
    for (i, b) in m_bins[..=size].iter_mut().enumerate() {
        qm.bit(b, i < size);
    }
    for bit in (0..size).rev() {
        qm.bit(&mut m_bins[15 + size], (mag & (1 << bit)) != 0);
    }
}

#[test]
fn adr0129_i1_a1_huffman_hierarchical_progressive_and_lossless() {
    // 1. Minimal 1x1 SOF2 -> SOF6 (DC first + DC refine + AC first + AC refine, negative DC).
    {
        let mut data = hierarchical_header(1, 1);
        progressive_ac_table(&mut data);
        // Reference SOF2: DC = 16 -> 16/8 + 128 = 130.
        // Encode DC with al=1: shifted = 8, refine bit = 0.
        segment(&mut data, 0xC2, &header(1, 1));
        sos_multi(&mut data, &[1], 0, 0, 0, 1);
        encode_huffman_dc_values(&mut data, &[8]);
        sos_multi(&mut data, &[1], 0, 0, 1, 0);
        encode_huffman_dc_refine(&mut data, &[0]);
        sos_multi(&mut data, &[1], 1, 63, 0, 0);
        // EOB (1-bit 0)
        push_bits_stuffed(&mut data, &mut vec![0]);

        // Differential SOF6: DC = -25 -> (-25/8) = -3.125? No, quant=1, so -24 -> -3!
        // Use -24 = (-12 << 1) | 0, refine bit 0 -> -24, or (-13 << 1) | 1 = -25!
        // Let's use -25: shifted = -13, refine bit = 1 -> (-13 << 1) | 1 = -25.
        // Wait: IDCT of DC=-25 with quant=1 is -25/8 = -3 (rounded: (-25 * 1) -> -3.125 -> -3).
        // Let's use -24: shifted = -12, refine bit = 0 -> -24 -> -24/8 = -3.
        // Also test AC first (al=1) + AC refine (al=0) at k=1: 0 on 1x1 still affects block[1],
        // wait: 1x1 crops to (0,0) only; let's verify DC=-24 gives 130 - 3 = 127.
        segment(&mut data, 0xC6, &header(1, 1));
        sos_multi(&mut data, &[1], 0, 0, 0, 1);
        encode_huffman_dc_values(&mut data, &[-12]);
        sos_multi(&mut data, &[1], 0, 0, 1, 0);
        encode_huffman_dc_refine(&mut data, &[0]);
        sos_multi(&mut data, &[1], 1, 63, 0, 1);
        push_bits_stuffed(&mut data, &mut vec![0]);
        sos_multi(&mut data, &[1], 1, 63, 1, 0);
        push_bits_stuffed(&mut data, &mut vec![0]);
        data.extend([0xFF, 0xD9]);
        assert_eq!(decode(&data).unwrap().samples, [127]);
    }

    // 2. Odd expansion 1x1 -> 2x2 -> 3x3 (EXP 0x11) with SOF2 -> SOF6 -> SOF6.
    {
        let mut data = hierarchical_header(3, 3);
        segment(&mut data, 0xC2, &header(1, 1));
        sos_multi(&mut data, &[1], 0, 0, 0, 0);
        encode_huffman_dc_values(&mut data, &[0]); // 128
        sos_multi(&mut data, &[1], 1, 63, 0, 0);
        push_bits_stuffed(&mut data, &mut vec![0]);

        segment(&mut data, 0xDF, &[0x11]);
        segment(&mut data, 0xC6, &header(2, 2));
        sos_multi(&mut data, &[1], 0, 0, 0, 0);
        encode_huffman_dc_values(&mut data, &[56]); // +7 -> 135
        sos_multi(&mut data, &[1], 1, 63, 0, 0);
        push_bits_stuffed(&mut data, &mut vec![0]);

        segment(&mut data, 0xDF, &[0x11]);
        segment(&mut data, 0xC6, &header(3, 3));
        sos_multi(&mut data, &[1], 0, 0, 0, 0);
        encode_huffman_dc_values(&mut data, &[-16]); // -2 -> 133
        sos_multi(&mut data, &[1], 1, 63, 0, 0);
        push_bits_stuffed(&mut data, &mut vec![0]);
        data.extend([0xFF, 0xD9]);
        assert_eq!(decode(&data).unwrap().samples, [133; 9]);
    }

    // 3. 3-component 4:2:0 SOF2 -> SOF6 with negative DC (no DC prediction in SOF6).
    {
        let comps = [(1, 2, 2), (2, 1, 1), (3, 1, 1)];
        let mut data = hierarchical_header_multi(16, 16, &comps);
        segment(&mut data, 0xC2, &header_multi(8, 8, &comps));
        sos_multi(&mut data, &[1, 2, 3], 0, 0, 0, 0);
        // MCU: 4 Y blocks (16 -> 130), 1 Cb (-8 -> 127), 1 Cr (24 -> 131)
        encode_huffman_dc_values(&mut data, &[16, 16, 16, 16, -8, 24]);
        for id in [1, 2, 3] {
            sos_multi(&mut data, &[id], 1, 63, 0, 0);
            push_bits_stuffed(&mut data, &mut vec![0]);
        }

        segment(&mut data, 0xDF, &[0x11]);
        segment(&mut data, 0xC6, &header_multi(16, 16, &comps));
        sos_multi(&mut data, &[1, 2, 3], 0, 0, 0, 0);
        // Differential MCU: 4 Y blocks (+8, -16, +8, -16 -> +1, -2, +1, -2), Cb=-16 (-2), Cr=8 (+1).
        // Because SOF6 has no DC prediction, each block's DC is independent!
        encode_huffman_dc_values(&mut data, &[8, -16, 8, -16, -16, 8]);
        for (id, blocks) in [(1u8, 4usize), (2, 1), (3, 1)] {
            sos_multi(&mut data, &[id], 1, 63, 0, 0);
            push_bits_stuffed(&mut data, &mut vec![0; blocks]);
        }
        data.extend([0xFF, 0xD9]);
        let img = decode(&data).unwrap();
        assert_eq!((img.width, img.height, img.components), (16, 16, 3));
        // Top-left 8x8 quadrant has Y=131, Cb=125, Cr=132; top-right 8x8 has Y=128.
        let tl = super::ycbcr_to_rgb([131, 125, 132], 8).map(|v| v as u8);
        let tr = super::ycbcr_to_rgb([128, 125, 132], 8).map(|v| v as u8);
        assert_eq!(&img.samples[0..3], &tl);
        assert_eq!(&img.samples[8 * 3..8 * 3 + 3], &tr);
    }

    // 4. Minimal 1x1 SOF3 -> SOF7, plus EXP (0x10, 0x01, 0x11) and Pt > 0.
    {
        // 1x1 SOF3 (psv=1, pt=0, sample=100 -> diff = 100 - 128 = -28) -> SOF7 (psv=0, pt=0, diff=-10 -> 90).
        let mut s1 = hierarchical_header(1, 1);
        segment(&mut s1, 0xC3, &header(1, 1));
        encode_lossless_huffman_scan(&mut s1, &[1], 1, 0, &[-28]);
        segment(&mut s1, 0xC7, &header(1, 1));
        encode_lossless_huffman_scan(&mut s1, &[1], 0, 0, &[-10]);
        s1.extend([0xFF, 0xD9]);
        assert_eq!(decode(&s1).unwrap().samples, [90]);

        // Horizontal 0x10: 2x1 SOF3 ([100, 110], pt=1 -> 50, 55; initial=64 -> diffs -14, +5)
        // -> EXP(0x10) -> 3x1 (100, 105, 110) -> SOF7 (pt=2, diffs [1, -2, 3] => +4, -8, +12 => [104, 97, 122]).
        let mut sh = hierarchical_header(3, 1);
        segment(&mut sh, 0xC3, &header(2, 1));
        encode_lossless_huffman_scan(&mut sh, &[1], 1, 1, &[-14, 5]);
        segment(&mut sh, 0xDF, &[0x10]);
        segment(&mut sh, 0xC7, &header(3, 1));
        encode_lossless_huffman_scan(&mut sh, &[1], 0, 2, &[1, -2, 3]);
        sh.extend([0xFF, 0xD9]);
        assert_eq!(decode(&sh).unwrap().samples, [104, 97, 122]);

        // Vertical 0x01: 1x2 SOF3 ([100, 111]) -> EXP(0x01) -> 1x3 (100, 105, 111) -> SOF7 ([2, -5, 1]).
        let mut sv = hierarchical_header(1, 3);
        segment(&mut sv, 0xC3, &header(1, 2));
        encode_lossless_huffman_scan(&mut sv, &[1], 1, 0, &[-28, 11]);
        segment(&mut sv, 0xDF, &[0x01]);
        segment(&mut sv, 0xC7, &header(1, 3));
        encode_lossless_huffman_scan(&mut sv, &[1], 0, 0, &[2, -5, 1]);
        sv.extend([0xFF, 0xD9]);
        assert_eq!(decode(&sv).unwrap().samples, [102, 100, 112]);
    }

    // 5. 4-component APP14 YCCK SOF3 -> SOF7 (2x1).
    {
        let comps = [(1, 1, 1), (2, 1, 1), (3, 1, 1), (4, 1, 1)];
        let mut data = hierarchical_header_multi(2, 1, &comps);
        app14(&mut data, 2);
        segment(&mut data, 0xC3, &header_multi(2, 1, &comps));
        // Initial = 128; samples = (130, 120, 140, 200) at x=0, same at x=1.
        encode_lossless_huffman_scan(&mut data, &[1, 2, 3, 4], 1, 0, &[2, -8, 12, 72, 0, 0, 0, 0]);
        segment(&mut data, 0xC7, &header_multi(2, 1, &comps));
        encode_lossless_huffman_scan(
            &mut data,
            &[1, 2, 3, 4],
            0,
            0,
            &[-2, 8, -12, -50, 0, 0, 0, 0],
        );
        data.extend([0xFF, 0xD9]);
        let img = decode(&data).unwrap();
        let rgb0 = super::ycbcr_to_rgb([128, 128, 128], 8);
        let rgb1 = super::ycbcr_to_rgb([130, 120, 140], 8);
        let expected = [
            (255 - rgb0[0]) as u8,
            (255 - rgb0[1]) as u8,
            (255 - rgb0[2]) as u8,
            150,
            (255 - rgb1[0]) as u8,
            (255 - rgb1[1]) as u8,
            (255 - rgb1[2]) as u8,
            200,
        ];
        assert_eq!(img.samples, expected);
    }
}

#[test]
fn adr0129_i2_a1_arithmetic_hierarchical_frames() {
    // 1. SOF9 -> SOF13 (1x1, EXP 0x10/0x01/0x11, 3-comp 4:2:0, 4-comp YCCK, DAC change).
    {
        let comps = [(1, 2, 2), (2, 1, 1), (3, 1, 1)];
        let mut data = vec![0xFF, 0xD8];
        let mut quant = [1; 65];
        quant[0] = 0;
        segment(&mut data, 0xDB, &quant);
        // DAC conditioning: DC table 0 -> (1, 3) => 0x31.
        segment(&mut data, 0xCC, &[0x00, 0x31]);
        segment(&mut data, 0xDE, &header_multi(16, 16, &comps));

        // Base SOF9 (8x8): 4 Y blocks (16 -> 130), Cb=-8 (127), Cr=24 (131)
        segment(&mut data, 0xC9, &header_multi(8, 8, &comps));
        sos_multi(&mut data, &[1, 2, 3], 0, 63, 0, 0);
        let mut qm = QmEncoder::new();
        let mut dc_bins = [0u8; 64];
        let mut ac_bins = [0u8; 256];
        let mut fixed = 0u8;
        let mut ctx = [0usize; 3];
        for (c, diff) in [(0, 16), (0, 16), (0, 16), (0, 16), (1, -8), (2, 24)] {
            arith_dc_diff(&mut qm, &mut dc_bins, &mut ctx[c], diff, (1, 3));
            arith_ac_k1(&mut qm, &mut ac_bins, &mut fixed, 5, None);
        }
        qm.finish(&mut data);

        // EXP 0x11 -> SOF13 (16x16): Y blocks [+8, -16, +8, -16], Cb=-16, Cr=8.
        segment(&mut data, 0xDF, &[0x11]);
        segment(&mut data, 0xCD, &header_multi(16, 16, &comps));
        sos_multi(&mut data, &[1, 2, 3], 0, 63, 0, 0);
        let mut qm = QmEncoder::new();
        let mut dc_bins = [0u8; 64];
        let mut ac_bins = [0u8; 256];
        let mut fixed = 0u8;
        let mut ctx = [0usize; 3];
        for (c, diff) in [(0, 8), (0, -16), (0, 8), (0, -16), (1, -16), (2, 8)] {
            arith_dc_diff(&mut qm, &mut dc_bins, &mut ctx[c], diff, (1, 3));
            arith_ac_k1(&mut qm, &mut ac_bins, &mut fixed, 5, None);
        }
        qm.finish(&mut data);
        data.extend([0xFF, 0xD9]);
        let img = decode(&data).unwrap();
        let tl = super::ycbcr_to_rgb([131, 125, 132], 8).map(|v| v as u8);
        let tr = super::ycbcr_to_rgb([128, 125, 132], 8).map(|v| v as u8);
        assert_eq!(&img.samples[0..3], &tl);
        assert_eq!(&img.samples[8 * 3..8 * 3 + 3], &tr);
    }

    // 2. SOF10 -> SOF14 (1x1 and 3-comp 4:2:0, DC first + DC refine + AC first + negative DC).
    {
        let mut data = vec![0xFF, 0xD8];
        let mut quant = [1; 65];
        quant[0] = 0;
        segment(&mut data, 0xDB, &quant);
        segment(&mut data, 0xDE, &header(1, 1));

        // Base SOF10: DC = 16 (130) via DcFirst(al=1, diff=8) + DcRefine(al=0, bit=0) + AcFirst
        segment(&mut data, 0xCA, &header(1, 1));
        sos_multi(&mut data, &[1], 0, 0, 0, 1);
        let mut qm = QmEncoder::new();
        let mut dc_bins = [0u8; 64];
        let mut ctx = 0usize;
        arith_dc_diff(&mut qm, &mut dc_bins, &mut ctx, 8, (0, 1));
        qm.finish(&mut data);
        sos_multi(&mut data, &[1], 0, 0, 1, 0);
        let mut qm = QmEncoder::new();
        let mut fixed = 0u8;
        qm.bit(&mut fixed, false);
        qm.finish(&mut data);
        sos_multi(&mut data, &[1], 1, 63, 0, 0);
        let mut qm = QmEncoder::new();
        let mut ac_bins = [0u8; 256];
        let mut fixed = 0u8;
        arith_ac_k1(&mut qm, &mut ac_bins, &mut fixed, 5, None);
        qm.finish(&mut data);

        // Differential SOF14: DC = -24 (-3) via DcFirst(al=1, diff=-12) + DcRefine(al=0, bit=0) + AcFirst
        segment(&mut data, 0xCE, &header(1, 1));
        sos_multi(&mut data, &[1], 0, 0, 0, 1);
        let mut qm = QmEncoder::new();
        let mut dc_bins = [0u8; 64];
        let mut ctx = 0usize;
        arith_dc_diff(&mut qm, &mut dc_bins, &mut ctx, -12, (0, 1));
        qm.finish(&mut data);
        sos_multi(&mut data, &[1], 0, 0, 1, 0);
        let mut qm = QmEncoder::new();
        let mut fixed = 0u8;
        qm.bit(&mut fixed, false);
        qm.finish(&mut data);
        sos_multi(&mut data, &[1], 1, 63, 0, 0);
        let mut qm = QmEncoder::new();
        let mut ac_bins = [0u8; 256];
        let mut fixed = 0u8;
        arith_ac_k1(&mut qm, &mut ac_bins, &mut fixed, 5, None);
        qm.finish(&mut data);
        data.extend([0xFF, 0xD9]);
        assert_eq!(decode(&data).unwrap().samples, [127]);
    }

    // 3. SOF11 -> SOF15 (EXP 0x10, 4-comp APP14 YCCK, Pt > 0, DAC change).
    {
        let comps = [(1, 1, 1), (2, 1, 1), (3, 1, 1), (4, 1, 1)];
        let mut data = vec![0xFF, 0xD8];
        app14(&mut data, 2);
        segment(&mut data, 0xCC, &[0x00, 0x20]);
        segment(&mut data, 0xDE, &header_multi(3, 1, &comps));

        // Base SOF11 (2x1): x=0 -> [130, 120, 140, 200], x=1 -> [134, 124, 144, 204]
        segment(&mut data, 0xCB, &header_multi(2, 1, &comps));
        sos_multi(&mut data, &[1, 2, 3, 4], 1, 0, 0, 0);
        let mut qm = QmEncoder::new();
        let mut sz = [[0u8; 4]; 25];
        let mut mag = [[0u8; 30]; 2];
        let diffs_base = [
            (2, 0),
            (-8, 0),
            (12, 0),
            (72, 0),
            (4, 2),
            (4, -8),
            (4, 12),
            (4, 72),
        ];
        for (diff, left) in diffs_base {
            arith_lossless_diff(&mut qm, &mut sz, &mut mag, diff, left, 0, (0, 2));
        }
        qm.finish(&mut data);

        // EXP(0x10) -> 3x1:
        //   c0: [130, 132, 134], c1: [120, 122, 124], c2: [140, 142, 144], c3: [200, 202, 204]
        // Differential SOF15 (3x1, psv=0, pt=1):
        //   diffs at x=0: [-1, 4, -6, -25] => << 1 => [-2, 8, -12, -50]
        //   so x=0 becomes [128, 128, 128, 150]; x=1 and x=2 have 0 diffs.
        segment(&mut data, 0xDF, &[0x10]);
        segment(&mut data, 0xCF, &header_multi(3, 1, &comps));
        sos_multi(&mut data, &[1, 2, 3, 4], 0, 0, 0, 1);
        let mut qm = QmEncoder::new();
        let mut sz = [[0u8; 4]; 25];
        let mut mag = [[0u8; 30]; 2];
        let mut left = [0i32; 4];
        let diffs_seq = [-1, 4, -6, -25, 0, 0, 0, 0, 0, 0, 0, 0];
        for (idx, diff) in diffs_seq.into_iter().enumerate() {
            let c = idx % 4;
            arith_lossless_diff(&mut qm, &mut sz, &mut mag, diff, left[c], 0, (0, 2));
            left[c] = diff;
        }
        qm.finish(&mut data);
        data.extend([0xFF, 0xD9]);
        let img = decode(&data).unwrap();
        let mut expected = Vec::new();
        for [y, cb, cr, k] in [
            [128, 128, 128, 150],
            [132, 122, 142, 202],
            [134, 124, 144, 204],
        ] {
            let rgb = super::ycbcr_to_rgb([y, cb, cr], 8);
            expected.extend([
                (255 - rgb[0]) as u8,
                (255 - rgb[1]) as u8,
                (255 - rgb[2]) as u8,
                k as u8,
            ]);
        }
        assert_eq!(img.samples, expected);
    }
}

#[test]
fn adr0129_i3_limits_errors_and_regressions() {
    // 1. Unsupported precision (12-bit and 2-bit).
    for marker in [0xDE, 0xC6, 0xC7, 0xCD, 0xCE, 0xCF] {
        for prec in [2u8, 12u8] {
            let mut data = vec![0xFF, 0xD8];
            tables(&mut data);
            if marker != 0xDE {
                segment(&mut data, 0xDE, &header(1, 1));
                frame(&mut data, 0xC0, (1, 1), &[0]);
            }
            let mut h = header(1, 1);
            h[0] = prec;
            segment(&mut data, marker, &h);
            data.extend([0xFF, 0xD9]);
            assert!(decode(&data).is_err(), "marker {marker:02X} prec {prec}");
        }
    }

    // 2. Differential SOF6/7/13..15 outside DHP -> unsupported.
    for marker in [0xC6u8, 0xC7, 0xCD, 0xCE, 0xCF] {
        let mut data = vec![0xFF, 0xD8];
        tables(&mut data);
        segment(&mut data, marker, &header(1, 1));
        data.extend([0xFF, 0xD9]);
        assert!(decode(&data).is_err(), "non-DHP SOF{:02}", marker - 0xC0);
    }

    // 3. Differential frame before its reference -> corrupt.
    for marker in [0xC6u8, 0xC7, 0xCD, 0xCE, 0xCF] {
        let mut data = hierarchical_header(1, 1);
        segment(&mut data, marker, &header(1, 1));
        data.extend([0xFF, 0xD9]);
        assert!(decode(&data).is_err(), "before ref SOF{:02}", marker - 0xC0);
    }

    // 4. Ss != 0 in SOF7/15 and Ss == 0 in SOF3/11 -> corrupt.
    {
        let mut sof7_bad_ss = hierarchical_header(1, 1);
        segment(&mut sof7_bad_ss, 0xC3, &header(1, 1));
        encode_lossless_huffman_scan(&mut sof7_bad_ss, &[1], 1, 0, &[0]);
        segment(&mut sof7_bad_ss, 0xC7, &header(1, 1));
        encode_lossless_huffman_scan(&mut sof7_bad_ss, &[1], 1, 0, &[0]);
        sof7_bad_ss.extend([0xFF, 0xD9]);
        assert!(decode(&sof7_bad_ss).is_err());

        let mut sof3_bad_ss = hierarchical_header(1, 1);
        segment(&mut sof3_bad_ss, 0xC3, &header(1, 1));
        encode_lossless_huffman_scan(&mut sof3_bad_ss, &[1], 0, 0, &[0]);
        sof3_bad_ss.extend([0xFF, 0xD9]);
        assert!(decode(&sof3_bad_ss).is_err());
    }

    // 5. Lossless with sampling > 1 -> unsupported.
    {
        let comps = [(1, 2, 1), (2, 1, 1), (3, 1, 1)];
        let mut data = hierarchical_header_multi(2, 1, &comps);
        segment(&mut data, 0xC3, &header_multi(2, 1, &comps));
        data.extend([0xFF, 0xD9]);
        assert!(decode(&data).is_err());
    }

    // 6. Lossless frame without a scan -> corrupt.
    {
        let mut data = hierarchical_header(1, 1);
        segment(&mut data, 0xC3, &header(1, 1));
        data.extend([0xFF, 0xD9]);
        assert!(decode(&data).is_err());
    }

    // 7. Duplicate scan in sequential / lossless hierarchical frame -> corrupt.
    {
        let mut data = hierarchical_header(1, 1);
        segment(&mut data, 0xC3, &header(1, 1));
        encode_lossless_huffman_scan(&mut data, &[1], 1, 0, &[0]);
        encode_lossless_huffman_scan(&mut data, &[1], 1, 0, &[0]);
        data.extend([0xFF, 0xD9]);
        assert!(decode(&data).is_err());
    }

    // 8. EXP dimension mismatch -> corrupt.
    {
        let mut data = hierarchical_header(3, 1);
        segment(&mut data, 0xC3, &header(1, 1));
        encode_lossless_huffman_scan(&mut data, &[1], 1, 0, &[0]);
        segment(&mut data, 0xDF, &[0x10]);
        segment(&mut data, 0xC7, &header(3, 1));
        encode_lossless_huffman_scan(&mut data, &[1], 0, 0, &[0, 0, 0]);
        data.extend([0xFF, 0xD9]);
        assert!(decode(&data).is_err());
    }

    // 9. Truncation safety for SOF6 and SOF7.
    {
        let mut data = hierarchical_header(1, 1);
        segment(&mut data, 0xC3, &header(1, 1));
        encode_lossless_huffman_scan(&mut data, &[1], 1, 0, &[0]);
        segment(&mut data, 0xC7, &header(1, 1));
        encode_lossless_huffman_scan(&mut data, &[1], 0, 0, &[5]);
        data.extend([0xFF, 0xD9]);
        assert_eq!(decode(&data).unwrap().samples, [133]);
        for end in [data.len() - 4, data.len() - 2, data.len() - 1] {
            assert!(decode(&data[..end]).is_err(), "truncated at {end}");
        }
    }

    // 10. MAX_SCANS exceeded in progressive hierarchy.
    {
        let mut data = hierarchical_header(1, 1);
        segment(&mut data, 0xC2, &header(1, 1));
        sos_multi(&mut data, &[1], 0, 0, 0, 0);
        encode_huffman_dc_values(&mut data, &[0]);
        for _ in 0..super::MAX_SCANS {
            sos_multi(&mut data, &[1], 1, 63, 0, 0);
            push_bits_stuffed(&mut data, &mut vec![0]);
        }
        data.extend([0xFF, 0xD9]);
        assert!(decode(&data).is_err());
    }
}

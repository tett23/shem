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

use shem::pdf::{Document, Object, Stream, parse_object_bytes};

fn pdf(objects: &[Vec<u8>]) -> Vec<u8> {
    let mut bytes = b"%PDF-1.7\n".to_vec();
    let mut offsets = Vec::new();
    for (i, object) in objects.iter().enumerate() {
        offsets.push(bytes.len());
        bytes.extend(format!("{} 0 obj\n", i + 1).bytes());
        bytes.extend(object);
        bytes.extend(b"\nendobj\n");
    }
    let at = bytes.len();
    bytes.extend(format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).bytes());
    for offset in offsets {
        bytes.extend(format!("{offset:010} 00000 n \n").bytes());
    }
    bytes.extend(
        format!(
            "trailer\n<< /Root 1 0 R /Size {} >>\nstartxref\n{at}\n%%EOF\n",
            objects.len() + 1
        )
        .bytes(),
    );
    bytes
}

fn decode(dict: &[u8], data: &[u8]) -> shem::error::Result<Vec<u8>> {
    let doc = Document::parse(&pdf(&[b"<< /Type /Catalog >>".to_vec()])).unwrap();
    let Object::Dict(dict) = parse_object_bytes(dict).unwrap() else {
        panic!("expected dictionary")
    };
    doc.stream_data(&Stream {
        dict,
        data: data.to_vec(),
    })
}

#[test]
fn adr0035_i1_byte_filters_follow_the_declared_order() {
    assert_eq!(
        decode(
            b"<< /Filter [/ASCIIHexDecode /RunLengthDecode] /DecodeParms [null null] >>",
            b"02 41 42 43 80 >"
        )
        .unwrap(),
        b"ABC"
    );
    assert_eq!(
        decode(b"<< /Filter /ASCIIHexDecode >>", b"a 1 f >").unwrap(),
        [0xa1, 0xf0]
    );
    assert_eq!(
        decode(b"<< /Filter /ASCII85Decode >>", b"z 87cURD_*#TDfTZ)+T~>").unwrap(),
        b"\0\0\0\0Hello, world!"
    );
    assert_eq!(
        decode(b"<< /Filter /RunLengthDecode >>", &[254, b'x', 128]).unwrap(),
        b"xxx"
    );
}

#[test]
fn adr0035_i2_rejects_incomplete_filter_input() {
    for (filter, data) in [
        ("ASCIIHexDecode", &b"aa"[..]),
        ("ASCII85Decode", &b"!~>"[..]),
        ("RunLengthDecode", &[2, 16][..]),
        ("LZWDecode", &[128][..]),
    ] {
        let dict = format!("<< /Filter /{filter} >>");
        let error = decode(dict.as_bytes(), data).unwrap_err().to_string();
        assert!(error.contains("corrupt PDF filter data"), "{error}");
    }
}

#[test]
fn adr0035_i2_rejects_external_stream_data() {
    let error = decode(b"<< /F (external.pdf) >>", b"embedded bytes").unwrap_err();
    assert!(error.message().starts_with("unsupported F"));
}

#[test]
fn adr0035_i1_lzw_expands_the_next_code_and_can_reset() {
    let codes = [256u16, 65, 258, 256, 66, 257];
    let mut bytes = vec![0; (9 * codes.len()).div_ceil(8)];
    for (i, code) in codes.into_iter().enumerate() {
        for bit in 0..9 {
            let offset = 9 * i + bit;
            bytes[offset / 8] |= (((code >> (8 - bit)) & 1) as u8) << (7 - offset % 8);
        }
    }
    for early in [0, 1] {
        let dict = format!("<< /Filter /LZWDecode /DecodeParms << /EarlyChange {early} >> >>");
        assert_eq!(decode(dict.as_bytes(), &bytes).unwrap(), b"AAAB");
    }
}

#[test]
fn adr0035_i2_png_predictor_reconstructs_every_row_kind() {
    let data = shem::png::zlib(&[
        0, 1, 2, 3, // None -> 1,2,3.
        1, 4, 1, 1, // Sub -> 4,5,6.
        2, 3, 3, 3, // Up -> 7,8,9.
        3, 7, 2, 2, // Average -> 10,11,12.
        4, 3, 1, 1, // Paeth -> 13,14,15.
    ]);
    let dict = b"<< /Filter /FlateDecode /DecodeParms << /Predictor 15 /Columns 3 >> >>";
    assert_eq!(decode(dict, &data).unwrap(), (1..=15).collect::<Vec<_>>());
    assert!(
        decode(dict, &shem::png::zlib(&[0, 1]))
            .unwrap_err()
            .message()
            .contains("incomplete PNG predictor row")
    );
}

#[test]
fn adr0035_i2_tiff_predictor_restores_packed_and_wide_samples() {
    for (bits, deltas, pixels) in [
        (1, &b"\xe0"[..], &b"\xa0"[..]),
        (2, &b"\x55"[..], &b"\x6d"[..]),
        (4, &b"\xa7\xb0"[..], &b"\xa1\xc0"[..]),
        (8, &b"\xfa\x09\x06"[..], &b"\xfa\x03\x09"[..]),
        (
            16,
            &b"\xff\xfa\x00\x09\x00\x06"[..],
            &b"\xff\xfa\x00\x03\x00\x09"[..],
        ),
    ] {
        let dict = format!(
            "<< /Filter /FlateDecode /DecodeParms << /Predictor 2 /BitsPerComponent {bits} /Columns 3 >> >>"
        );
        assert_eq!(
            decode(dict.as_bytes(), &shem::png::zlib(deltas)).unwrap(),
            pixels,
            "{bits} bits"
        );
    }
}

#[test]
fn adr0035_a2_predictor_image_has_the_same_pixels_as_raw() {
    let doc = Document::parse(&pdf(&[b"<< /Type /Catalog >>".to_vec()])).unwrap();
    let load = |extra, data: &[u8]| {
        let attrs =
            format!("<< /Width 2 /Height 2 /ColorSpace /DeviceGray /BitsPerComponent 8 {extra} >>");
        let Object::Dict(dict) = parse_object_bytes(attrs.as_bytes()).unwrap() else {
            panic!("expected dictionary")
        };
        shem::picture::load(
            &doc,
            &Stream {
                dict,
                data: data.to_vec(),
            },
        )
        .unwrap()
    };
    let predicted = shem::png::zlib(&[1, 5, 1, 2, 2, 2]);
    assert_eq!(
        load(
            "/Filter /FlateDecode /DecodeParms << /Predictor 15 /Columns 2 >>",
            &predicted
        ),
        load("", &[5, 6, 7, 8])
    );
}

#[test]
fn adr0035_i1_lzw_crosses_each_code_width_in_both_modes() {
    for early in [0, 1] {
        let mut bytes = Vec::new();
        let mut padding = 0;
        let mut write = |code: usize, width| {
            for bit in (0..width).rev() {
                if padding == 0 {
                    bytes.push(0);
                }
                *bytes.last_mut().unwrap() |= (((code >> bit) & 1) as u8) << (7 - padding);
                padding = (padding + 1) % 8;
            }
        };
        write(256, 9);
        for i in 0..2000 {
            let width = match i + early {
                0..=254 => 9,
                255..=766 => 10,
                767..=1790 => 11,
                _ => 12,
            };
            write(65, width);
        }
        write(257, 12);
        let dict = format!("<< /Filter /LZWDecode /DecodeParms << /EarlyChange {early} >> >>");
        assert_eq!(decode(dict.as_bytes(), &bytes).unwrap(), vec![b'A'; 2000]);
    }
}

#[test]
fn adr0035_a1_filter_chain_keeps_page_pixels() {
    let contents = b"0 0 0 1 k 1 1 3 3 re f";
    let compressed = shem::png::zlib(contents);
    let mut hex = String::new();
    for b in &compressed {
        use std::fmt::Write;
        write!(&mut hex, "{b:02x}").unwrap();
    }
    hex.push('>');
    let render = |filter: &str, bytes: &[u8]| {
        let mut stream = format!("<< /Length {} {filter} >>\nstream\n", bytes.len()).into_bytes();
        stream.extend(bytes);
        stream.extend(b"\nendstream");
        let data = pdf(&[
            b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
            b"<< /Type /Pages /Count 1 /Kids [3 0 R] >>".to_vec(),
            b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 5 5] /Contents 4 0 R >>".to_vec(),
            stream,
        ]);
        let doc = Document::parse(&data).unwrap();
        let page = &doc.pages().unwrap()[0];
        shem::png::encode_png(&shem::render::render_page(&doc, page, 72).unwrap())
    };
    assert_eq!(
        render("/Filter [/ASCIIHexDecode /FlateDecode]", hex.as_bytes()),
        render("/Filter /FlateDecode", &compressed),
    );
}

#[test]
fn adr0035_a2_image_allows_byte_filters_before_jpeg() {
    let bytes = include_bytes!("../fixtures/jpeg/gray.jpg");
    let frame = shem::jpeg::decode(bytes).unwrap();
    assert_eq!(frame.components, 1);
    let mut hex = String::new();
    for b in bytes {
        use std::fmt::Write;
        write!(&mut hex, "{b:02x}").unwrap();
    }
    hex.push('>');
    let doc = Document::parse(&pdf(&[b"<< /Type /Catalog >>".to_vec()])).unwrap();
    let decode_image = |filters, encoded: &[u8]| {
        let attrs = format!(
            "<< /Width {} /Height {} /BitsPerComponent {} /ColorSpace /DeviceGray /Filter {filters} >>",
            frame.width, frame.height, frame.precision
        );
        let Object::Dict(dict) = parse_object_bytes(attrs.as_bytes()).unwrap() else {
            panic!("expected dictionary")
        };
        shem::picture::load(
            &doc,
            &Stream {
                dict,
                data: encoded.to_vec(),
            },
        )
        .unwrap()
    };
    assert_eq!(
        decode_image("[/ASCIIHexDecode /DCTDecode]", hex.as_bytes()),
        decode_image("/DCTDecode", bytes)
    );
}

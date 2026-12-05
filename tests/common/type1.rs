fn encrypt(seed: u16, bytes: &[u8]) -> Vec<u8> {
    let mut state = seed;
    bytes
        .iter()
        .map(|&byte| {
            let cipher = byte ^ (state >> 8) as u8;
            state = state
                .wrapping_add(u16::from(cipher))
                .wrapping_mul(52845)
                .wrapping_add(22719);
            cipher
        })
        .collect()
}

fn number(value: i16, out: &mut Vec<u8>) {
    if (-107..=107).contains(&value) {
        out.push((value + 139) as u8);
    } else {
        let base = if value > 0 { 247 } else { 251 };
        let distance = value.unsigned_abs() - 108;
        out.extend([base + (distance >> 8) as u8, distance as u8]);
    }
}

fn rectangle(width: i16) -> Vec<u8> {
    let mut out = vec![139];
    number(800, &mut out);
    out.extend([13, 139, 139, 21]); // hsbw; 0 0 rmoveto
    for (x, y) in [(width, 0), (0, 1000), (-width, 0)] {
        number(x, &mut out);
        number(y, &mut out);
        out.push(5); // rlineto
    }
    out.extend([9, 14]); // closepath; endchar
    out
}

/// A Type 1 program with five rectangular glyphs, or a seac composite for A.
pub fn program(standard: bool, composite_a: bool) -> (Vec<u8>, [usize; 3]) {
    let mut clear = b"%!FontType1-1.0: X 1.0\n8 dict begin\n/FontName /X def\n/FontType 1 def\n/PaintType 2 def\n/FontMatrix [0.001 0 0 0.001 0 0] readonly def\n/FontBBox {0 0 500 1000} readonly def\n".to_vec();
    clear.extend_from_slice(if standard {
        b"/Encoding StandardEncoding def\n"
    } else {
        b"/Encoding 256 array\n0 1 255 {1 index exch /.notdef put} for\ndup 32 /Special put\ndup 33 /Special put\ndup 34 /A put\nreadonly def\n"
    });
    clear.extend(b"currentdict end\ncurrentfile eexec\n");

    let mut private = b"ABCDdup /Private 8 dict dup begin\n/RD {string currentfile exch readstring pop} executeonly def\n/ND {noaccess def} executeonly def\n/NP {noaccess put} executeonly def\n/Subrs 0 array ND\n2 index /CharStrings 5 dict dup begin\n".to_vec();
    for (name, width) in [
        (".notdef", 100),
        ("Special", 400),
        ("A", 200),
        ("eacute", 300),
        ("Asmall", 500),
    ] {
        let mut glyph = b"WXYZ".to_vec();
        if name == "A" && composite_a {
            // 0 500 hsbw; 0 0 0 65 194 seac (A, acute).
            glyph.extend([139, 248, 136, 13, 139, 139, 139, 204, 247, 86, 12, 6]);
        } else {
            glyph.extend(rectangle(width));
        }
        let cipher = encrypt(4330, &glyph);
        private.extend(format!("/{name} {} RD ", cipher.len()).as_bytes());
        private.extend(cipher);
        private.extend(b" ND\n");
    }
    private.extend(b"end\nend\nreadonly put\nnoaccess put\ndup /FontName get exch definefont pop\nmark currentfile closefile\n");
    let cipher = encrypt(55665, &private);
    let mut trailer = vec![b'0'; 512];
    trailer.extend(b"\ncleartomark\n");

    let lengths = [clear.len(), cipher.len(), trailer.len()];
    clear.extend(cipher);
    clear.extend(trailer);
    (clear, lengths)
}

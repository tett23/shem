// Different test crates use different parts of this fixture.
#![allow(dead_code)]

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

fn rectangle_path(width: i16, height: i16) -> Vec<u8> {
    let mut out = vec![139, 139, 21]; // 0 0 rmoveto
    for (x, y) in [(width, 0), (0, height), (-width, 0)] {
        number(x, &mut out);
        number(y, &mut out);
        out.push(5); // rlineto
    }
    out.push(9); // closepath
    out
}

/// A Type 1 program with five rectangular glyphs, or an unsupported glyph for A.
pub fn program(standard: bool, unsupported_a: bool) -> (Vec<u8>, [usize; 3]) {
    let encoding: &[u8] = if standard {
        b"/Encoding StandardEncoding def\n"
    } else {
        b"/Encoding 256 array\n0 1 255 {1 index exch /.notdef put} for\ndup 32 /Special put\ndup 33 /Special put\ndup 34 /A put\nreadonly def\n"
    };
    let glyphs = [
        (".notdef", 100),
        ("Special", 400),
        ("A", 200),
        ("eacute", 300),
        ("Asmall", 500),
    ]
    .map(|(name, width)| {
        let mut glyph = vec![139];
        number(800, &mut glyph);
        glyph.push(13); // hsbw
        if name == "A" && unsupported_a {
            glyph.extend([139, 143, 12, 16, 14]); // 0 4 callothersubr; endchar
        } else {
            glyph.extend(rectangle_path(width, 1000));
            glyph.push(14); // endchar
        }
        (name, glyph)
    });
    font(encoding, &[], &glyphs)
}

/// A with bearing (300, 100), acute with bearing (200, 300), and Aacute.
pub fn seac_program(composite: Option<&[u8]>) -> (Vec<u8>, [usize; 3]) {
    let metrics = |x, y, width| {
        let mut glyph = Vec::new();
        for value in [x, y, width, 0] {
            number(value, &mut glyph);
        }
        glyph.extend([12, 7]); // sbw
        glyph
    };
    let mut base = metrics(300, 100, 800);
    base.extend([139, 10, 14]); // 0 callsubr endchar
    let mut subr = rectangle_path(200, 400);
    subr.push(11); // return
    let mut accent = metrics(200, 300, 600);
    accent.extend(rectangle_path(100, 200));
    accent.push(14);
    let composite = composite.map(<[u8]>::to_vec).unwrap_or_else(|| {
        let mut glyph = metrics(300, 100, 800);
        for value in [200, -100, 1000, 65, 194] {
            number(value, &mut glyph);
        }
        glyph.extend([12, 6]); // seac
        glyph
    });
    font(
        b"/Encoding 256 array\n0 1 255 {1 index exch /.notdef put} for\ndup 32 /Aacute put\ndup 33 /Aacute put\ndup 34 /Aacute put\ndup 65 /acute put\ndup 194 /A put\nreadonly def\n",
        &[subr],
        &[
            (".notdef", vec![139, 139, 13, 14]),
            ("A", base),
            ("acute", accent),
            ("Aacute", composite),
        ],
    )
}

#[derive(Clone, Copy)]
pub enum FlexFixture {
    ExplicitCurves,
    Flex,
    HintReplacement,
    WrongEndpoint,
}

/// Two congruent shapes, with A drawn horizontally and B drawn vertically.
pub fn flex_program(kind: FlexFixture) -> (Vec<u8>, [usize; 3]) {
    let glyph = |vertical| {
        let point = |x, y| if vertical { (y, x) } else { (x, y) };
        let mut glyph = vec![139];
        number(800, &mut glyph);
        glyph.push(13); // hsbw
        flex_command(&mut glyph, &[100, 100], &[21]); // rmoveto
        if matches!(kind, FlexFixture::ExplicitCurves) {
            for curve in [[(20, 0), (40, 60), (40, 0)], [(40, 0), (40, -60), (20, 0)]] {
                for (x, y) in curve {
                    let (x, y) = point(x, y);
                    number(x, &mut glyph);
                    number(y, &mut glyph);
                }
                glyph.push(8); // rrcurveto
            }
        } else {
            flex_command(&mut glyph, &[1], &[10]); // begin Flex
            // The first move reaches the reference point. The next move
            // reaches the first control point, 20 units from the start.
            for (x, y) in [
                (100, 0),
                (-80, 0),
                (40, 60),
                (40, 0),
                (40, 0),
                (40, -60),
                (20, 0),
            ] {
                let (x, y) = point(x, y);
                flex_command(&mut glyph, &[x, y], &[21]);
                flex_command(&mut glyph, &[2], &[10]); // record current point
            }
            let endpoint = if vertical && matches!(kind, FlexFixture::WrongEndpoint) {
                301
            } else {
                300
            };
            let (x, y) = point(endpoint, 100);
            flex_command(&mut glyph, &[50, x, y, 0], &[10]); // end Flex
        }
        if matches!(kind, FlexFixture::HintReplacement) {
            // Change to the hints in Subrs[4] midway through the contour.
            flex_command(&mut glyph, &[4, 1, 3], &[12, 16, 12, 17, 10]);
        }
        for (x, y) in [(0, 250), (-200, 0)] {
            let (x, y) = point(x, y);
            flex_command(&mut glyph, &[x, y], &[5]); // rlineto
        }
        glyph.extend([9, 14]); // closepath; endchar
        glyph
    };
    let subrs = [
        vec![142, 139, 12, 16, 12, 17, 12, 17, 12, 33, 11], // end Flex and set current point
        vec![139, 140, 12, 16, 11],                         // begin Flex
        vec![139, 141, 12, 16, 11],                         // record a Flex point
        vec![11],
        vec![149, 159, 1, 109, 151, 3, 11], // 10 20 hstem; -30 12 vstem
    ];
    font(
        b"/Encoding 256 array\n0 1 255 {1 index exch /.notdef put} for\ndup 32 /A put\ndup 33 /B put\ndup 34 /A put\nreadonly def\n",
        &subrs,
        &[
            (".notdef", vec![139, 139, 13, 14]),
            ("A", glyph(false)),
            ("B", glyph(true)),
        ],
    )
}

fn flex_command(glyph: &mut Vec<u8>, operands: &[i16], operators: &[u8]) {
    for &operand in operands {
        number(operand, glyph);
    }
    glyph.extend_from_slice(operators);
}

fn font(encoding: &[u8], subrs: &[Vec<u8>], glyphs: &[(&str, Vec<u8>)]) -> (Vec<u8>, [usize; 3]) {
    let mut clear = b"%!FontType1-1.0: X 1.0\n8 dict begin\n/FontName /X def\n/FontType 1 def\n/PaintType 2 def\n/FontMatrix [0.001 0 0 0.001 0 0] readonly def\n/FontBBox {0 0 500 1300} readonly def\n".to_vec();
    clear.extend_from_slice(encoding);
    clear.extend(b"currentdict end\ncurrentfile eexec\n");

    let mut private = b"ABCDdup /Private 8 dict dup begin\n/RD {string currentfile exch readstring pop} executeonly def\n/ND {noaccess def} executeonly def\n/NP {noaccess put} executeonly def\n".to_vec();
    private.extend(format!("/Subrs {} array\n", subrs.len()).as_bytes());
    for (index, subr) in subrs.iter().enumerate() {
        let cipher = encrypt(4330, &[b"WXYZ", subr.as_slice()].concat());
        private.extend(format!("dup {index} {} RD ", cipher.len()).as_bytes());
        private.extend(cipher);
        private.extend(b" NP\n");
    }
    private
        .extend(format!("ND\n2 index /CharStrings {} dict dup begin\n", glyphs.len()).as_bytes());
    for (name, glyph) in glyphs {
        let cipher = encrypt(4330, &[b"WXYZ", glyph.as_slice()].concat());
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

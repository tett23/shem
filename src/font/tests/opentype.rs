//! OpenType font streams in PDF font dictionaries.

use super::{
    Text, build_pdf_bytes, cid_map_objects, direct_truetype_objects, draw_objects, render, stream,
    text_objects, truetype_with_encoding, type1, type1c,
};
use crate::pdf::Document;
use crate::render::render_page;

const TRUETYPE: &[u8; 4] = b"\0\x01\0\0";
pub(super) const CFF: &[u8; 4] = b"OTTO";

pub(super) fn sfnt(version: &[u8; 4], tables: &[(&[u8; 4], &[u8])]) -> Vec<u8> {
    let mut bytes = version.to_vec();
    bytes.extend((tables.len() as u16).to_be_bytes());
    bytes.extend([0; 6]);
    let mut offset = 12 + 16 * tables.len();
    let mut body = Vec::new();
    for &(tag, table) in tables {
        bytes.extend(tag);
        bytes.extend([0; 4]);
        bytes.extend((offset as u32).to_be_bytes());
        bytes.extend((table.len() as u32).to_be_bytes());
        offset += table.len();
        body.extend_from_slice(table);
    }
    bytes.extend(body);
    bytes
}

pub(super) fn truetype_tables(program: &[u8]) -> Vec<(&[u8; 4], &[u8])> {
    let count = u16::from_be_bytes(program[4..6].try_into().unwrap()) as usize;
    program[12..12 + 16 * count]
        .as_chunks::<16>()
        .0
        .iter()
        .map(|entry| {
            let offset = u32::from_be_bytes(entry[8..12].try_into().unwrap()) as usize;
            let length = u32::from_be_bytes(entry[12..16].try_into().unwrap()) as usize;
            (
                entry[..4].try_into().unwrap(),
                &program[offset..offset + length],
            )
        })
        .collect()
}

const SYMBOL_TEXT: &str = "BT /F1 10 Tf 3 2 Td <2021> Tj ET";
const SYMBOL_DESCRIPTOR: &[u8] =
    b"<< /Type /FontDescriptor /FontName /X /Flags 4 /FontFile3 8 0 R >>";

fn symbol_objects() -> Vec<Vec<u8>> {
    direct_truetype_objects(4, "", SYMBOL_TEXT, &[(3, 0, 0xf120, &[1, 1])])
}

fn stream_body(object: &[u8]) -> &[u8] {
    let start = object
        .windows(7)
        .position(|bytes| bytes == b"stream\n")
        .unwrap()
        + 7;
    &object[start..object.len() - b"\nendstream".len()]
}

pub(super) fn truetype_opentype(program: &[u8]) -> Vec<u8> {
    let mut tables = truetype_tables(program);
    let mut hhea = [0; 36];
    hhea[..4].copy_from_slice(TRUETYPE);
    hhea[35] = 1; // one long metric
    let maxp = tables.iter().find(|(tag, _)| *tag == b"maxp").unwrap().1;
    let glyphs = usize::from(u16::from_be_bytes(maxp[4..6].try_into().unwrap()));
    let mut hmtx = vec![0; 4 + 2 * (glyphs - 1)];
    hmtx[1] = 222; // advance width of 222 differs from every PDF width used here
    tables.extend([(b"hhea", &hhea[..]), (b"hmtx", &hmtx[..])]);
    sfnt(TRUETYPE, &tables)
}

fn form_objects(objects: &[Vec<u8>]) -> Vec<Vec<u8>> {
    let mut form = objects.to_vec();
    form[2] = format!(
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 40 40] /Resources \
         << /XObject << /Fm {} 0 R >> >> /Contents 4 0 R >>",
        objects.len() + 1
    )
    .into_bytes();
    form[3] = stream("", b"/Fm Do");
    form.push(stream(
        "/Type /XObject /Subtype /Form /BBox [0 0 40 40] /Resources << /Font << /F1 5 0 R >> >>",
        stream_body(&objects[3]),
    ));
    form
}

fn compare_page_and_form(legacy: &[Vec<u8>], open: &[Vec<u8>], expected: &str) {
    let expected = render(&Text::default(), expected).unwrap();
    assert_eq!(draw_objects(legacy).unwrap(), expected, "legacy page");
    assert_eq!(
        draw_objects(&form_objects(legacy)).unwrap(),
        expected,
        "legacy Form"
    );
    assert_eq!(draw_objects(open).unwrap(), expected, "OpenType page");
    assert_eq!(
        draw_objects(&form_objects(open)).unwrap(),
        expected,
        "OpenType Form"
    );
}

fn tt_pair(mut legacy: Vec<Vec<u8>>, open_descriptor: &[u8], expected: &str) {
    let program = truetype_opentype(stream_body(&legacy[7]));
    legacy[7] = stream("", &program);
    let mut open = legacy.clone();
    open[6] = open_descriptor.to_vec();
    open[7] = stream("/Subtype /OpenType", &program);
    compare_page_and_form(&legacy, &open, expected);
}

#[test]
fn adr0055_i1_a1_simple_truetype_draws_the_same_symbol_glyphs_and_spacing() {
    tt_pair(
        symbol_objects(),
        SYMBOL_DESCRIPTOR,
        "3 2 4 10 re f 8 2 4 10 re f",
    );
}

#[test]
fn adr0055_i2_checks_the_end_of_the_last_table_against_the_stream() {
    let mut objects = symbol_objects();
    let mut program = truetype_opentype(stream_body(&objects[7]));
    objects[6] = SYMBOL_DESCRIPTOR.to_vec();
    objects[7] = stream("/Subtype /OpenType", &program);
    draw_objects(&objects).expect("the final table ends at EOF");
    program.pop();
    objects[7] = stream("/Subtype /OpenType", &program);
    assert_font_error(&objects, "table past the end");
}

fn assert_font_error(objects: &[Vec<u8>], expected: &str) {
    let error = draw_objects(objects).unwrap_err();
    assert!(error.message().contains(expected), "{expected}: {error}");
}

#[test]
fn adr0055_i2_checks_directory_entries_and_bounds_cff_to_its_own_table() {
    let mut objects = type1c::objects("", "", SYMBOL_TEXT);
    let cff = type1c::font();
    let tables = cff_tables(&cff);
    let mut cut_directory = sfnt(CFF, &tables);
    cut_directory.truncate(43); // the final byte of the second entry is unavailable
    for (program, expected) in [
        (cut_directory, "table directory past the end"),
        (
            sfnt(CFF, &[tables[0], tables[1], tables[1]]),
            "duplicate \"CFF \"",
        ),
        // The next table contains the CFF's missing byte. Reading beyond the
        // stated CFF length could complete its CharStrings INDEX.
        (
            sfnt(
                CFF,
                &[
                    tables[0],
                    (b"CFF ", &cff[..cff.len() - 1]),
                    (b"COLR", &cff[cff.len() - 1..]),
                ],
            ),
            "INDEX past the end",
        ),
    ] {
        objects[6] = stream("/Subtype /OpenType", &program);
        assert_font_error(&objects, expected);
    }

    let mut objects = symbol_objects();
    let program = truetype_opentype(stream_body(&objects[7]));
    let mut tables = truetype_tables(&program);
    tables.retain(|(tag, _)| *tag != b"cmap");
    objects[6] = SYMBOL_DESCRIPTOR.to_vec();
    objects[7] = stream("/Subtype /OpenType", &sfnt(TRUETYPE, &tables));
    assert_font_error(&objects, "no cmap table");
}

#[test]
fn adr0055_i3_a1_uses_the_effective_pdf_version_and_decodes_the_stream() {
    let mut objects = symbol_objects();
    let expected = draw_objects(&objects).unwrap();
    let program = truetype_opentype(stream_body(&objects[7]));
    objects[6] = SYMBOL_DESCRIPTOR.to_vec();
    objects[7] = stream(
        "/Subtype /OpenType /Filter /FlateDecode",
        &crate::png::zlib(&program),
    );

    let draw_pdf_15 = |objects: &[Vec<u8>]| {
        let mut pdf = build_pdf_bytes(objects, "");
        pdf[b"%PDF-1.".len()] = b'5';
        let doc = Document::parse(&pdf)?;
        render_page(&doc, &doc.pages()?[0], 72)
    };
    let error = draw_pdf_15(&objects).unwrap_err();
    assert!(
        error.message().contains("requires PDF 1.6 or later"),
        "{error}"
    );
    objects[0] = b"<< /Type /Catalog /Pages 2 0 R /Version /1.6 >>".to_vec();
    assert_eq!(draw_pdf_15(&objects).unwrap(), expected);
}

#[test]
fn adr0055_i4_truetype_uses_the_first_non_null_legacy_key() {
    let mut objects = symbol_objects();
    let expected = draw_objects(&objects).unwrap();
    let opentype = truetype_opentype(stream_body(&objects[7]));
    // A selected FontFile2 need not even resolve the broken FontFile3 reference.
    objects[6] =
        b"<< /Type /FontDescriptor /FontName /X /Flags 4 /FontFile2 8 0 R /FontFile3 9 0 R >>"
            .to_vec();
    objects.push(b"9 0 R".to_vec());
    assert_eq!(draw_objects(&objects).unwrap(), expected);
    objects[8] = stream("/Subtype /OpenType", &opentype);
    for (legacy, diagnostic) in [
        (b"/WrongType".to_vec(), "FontFile2"),
        (stream("", b"bad font data"), "TrueType"),
        (b"8 0 R".to_vec(), "cycle"),
    ] {
        objects[7] = legacy;
        assert_font_error(&objects, diagnostic);
    }
    objects[7] = b"null".to_vec();
    assert_eq!(draw_objects(&objects).unwrap(), expected);
}

#[test]
fn adr0055_i4_type1_resolves_fontfile_before_opentype() {
    let encoding = "/Encoding << /Differences [32 /A /Special] >>";
    let mut objects = type1::objects(encoding, SYMBOL_TEXT, false);
    let expected = draw_objects(&objects).unwrap();
    let cff = type1c::font();
    let opentype = sfnt(CFF, &cff_tables(&cff));
    objects[5] =
        b"<< /Type /FontDescriptor /FontName /X /Flags 4 /FontFile 7 0 R /FontFile3 8 0 R >>"
            .to_vec();
    objects.push(stream("/Subtype /OpenType", b"invalid sfnt"));
    assert_eq!(draw_objects(&objects).unwrap(), expected);

    objects[7] = stream("/Subtype /OpenType", &opentype);
    for (legacy, diagnostic) in [
        (b"/WrongType".to_vec(), "FontFile"),
        (stream("", b"bad font data"), "Length1"),
        (b"7 0 R".to_vec(), "cycle"),
    ] {
        objects[6] = legacy;
        assert_font_error(&objects, diagnostic);
    }
    objects[6] = b"null".to_vec();
    let expected = draw_objects(&type1c::objects(encoding, "", SYMBOL_TEXT)).unwrap();
    assert_eq!(draw_objects(&objects).unwrap(), expected);
}

#[test]
fn adr0055_i1_a1_simple_truetype_preserves_differences() {
    let legacy = truetype_with_encoding(
        "<< /BaseEncoding /WinAnsiEncoding /Differences [32 /B /A] >>",
        SYMBOL_TEXT,
    );
    tt_pair(
        legacy,
        b"<< /Type /FontDescriptor /FontName /X /Flags 32 /FontFile3 8 0 R >>",
        "3 2 2 10 re f 7 2 4 10 re f",
    );
}

#[test]
fn adr0055_i1_a1_cid_truetype_preserves_the_gid_map_and_pdf_metrics() {
    let t = Text {
        cidfont_extra: "/CIDToGIDMap 9 0 R /W [7 [1200 1700]] /W2 [7 [-1100 200 400 -1300 600 800]]",
        ..Text::default()
    };
    let mut mapping = [0; 18];
    mapping[15] = 1;
    mapping[17] = 1;
    tt_pair(
        cid_map_objects(&t, "BT /F1 10 Tf 1 1 Td <00070008> Tj ET", "", &mapping),
        SYMBOL_DESCRIPTOR,
        "1 1 10 10 re f 13 1 10 10 re f",
    );
    tt_pair(
        cid_map_objects(
            &Text {
                encoding: "/Identity-V",
                ..t
            },
            "BT /F1 10 Tf 20 34 Td <00070008> Tj ET",
            "",
            &mapping,
        ),
        SYMBOL_DESCRIPTOR,
        "18 30 10 10 re f 14 15 10 10 re f",
    );
}

pub(super) fn cff_tables(cff: &[u8]) -> [(&[u8; 4], &[u8]); 2] {
    [(b"cmap", &[0; 4]), (b"CFF ", cff)]
}

#[test]
fn adr0055_i1_a1_simple_cff_preserves_differences_and_monochrome_outlines() {
    let legacy = type1c::objects(
        "/Encoding << /BaseEncoding /WinAnsiEncoding /Differences [32 /A /Special] >>",
        "",
        SYMBOL_TEXT,
    );
    let cff = stream_body(&legacy[6]);
    let mut open = legacy.clone();
    open[6] = stream("/Subtype /OpenType", &sfnt(CFF, &cff_tables(cff)));
    let expected = "3 2 2 10 re f 7 2 4 10 re f";
    compare_page_and_form(&legacy, &open, expected);
    open[6] = stream(
        "/Subtype /OpenType",
        &sfnt(
            CFF,
            &[
                (b"COLR", &[0; 14]),
                (b"CBDT", &[0; 4]),
                (b"cmap", &[0; 4]),
                (b"CFF ", cff),
            ],
        ),
    );
    compare_page_and_form(&legacy, &open, expected);
}

/// The PDFs of tests/fixtures/opentype, which the Wasm module draws as the
/// native shem does (docs/adr/0055 A2, docs/adr/0058): the simple TrueType
/// and the simple CFF of the tests above, each with the OpenType font in
/// `FontFile3`. With SHEM_UPDATE_GOLDEN, the test writes them again.
#[test]
fn the_opentype_fixtures_are_the_bytes_of_their_builders() {
    let legacy = symbol_objects();
    let mut truetype = legacy.clone();
    truetype[6] = SYMBOL_DESCRIPTOR.to_vec();
    truetype[7] = stream(
        "/Subtype /OpenType",
        &truetype_opentype(stream_body(&legacy[7])),
    );
    let legacy = type1c::objects(
        "/Encoding << /BaseEncoding /WinAnsiEncoding /Differences [32 /A /Special] >>",
        "",
        SYMBOL_TEXT,
    );
    let mut cff = legacy.clone();
    cff[6] = stream(
        "/Subtype /OpenType",
        &sfnt(CFF, &cff_tables(stream_body(&legacy[6]))),
    );
    for (name, objects) in [("truetype", truetype), ("cff", cff)] {
        assert!(
            draw_objects(&objects).unwrap().pixels.contains(&0),
            "{name}"
        );
        let path = format!(
            "{}/tests/fixtures/opentype/{name}.pdf",
            env!("CARGO_MANIFEST_DIR")
        );
        let bytes = build_pdf_bytes(&objects, "");
        if std::env::var_os("SHEM_UPDATE_GOLDEN").is_some() {
            std::fs::write(&path, &bytes).unwrap();
        } else {
            assert!(std::fs::read(&path).unwrap() == bytes, "{path} differs");
        }
    }
}

fn cid_cff() -> Vec<u8> {
    let name = type1c::index(&[b"X"]);
    let strings = type1c::index(&[b"Adobe", b"Identity"]);
    let global = [0, 0];
    let charset = [0, 0, 7, 0, 8]; // GIDs 1 and 2 have CIDs 7 and 8
    let chars = type1c::index(&[&[14], &type1c::rectangle(400), &type1c::rectangle(200)]);
    let fd_array = type1c::index(&[&[]]);
    let fd_select = [0, 0, 0, 0];
    // ROS (7 bytes), four short offsets (3 bytes each), and four operators (6 bytes).
    let charset_at = 4 + name.len() + 5 + 25 + strings.len() + global.len();
    let chars_at = charset_at + charset.len();
    let fd_array_at = chars_at + chars.len();
    let fd_select_at = fd_array_at + fd_array.len();
    let mut dict = vec![248, 27, 248, 28, 139, 12, 30]; // ROS: SIDs 391 and 392, supplement 0
    for (offset, op) in [
        (charset_at, &[15][..]),
        (chars_at, &[17]),
        (fd_array_at, &[12, 36]),
        (fd_select_at, &[12, 37]),
    ] {
        dict.push(28);
        dict.extend(i16::try_from(offset).unwrap().to_be_bytes());
        dict.extend_from_slice(op);
    }
    let top = type1c::index(&[&dict]);
    [
        &[1, 0, 4, 1][..],
        &name,
        &top,
        &strings,
        &global,
        &charset,
        &chars,
        &fd_array,
        &fd_select,
    ]
    .concat()
}

#[test]
fn adr0055_i1_a1_cid_cff_uses_either_the_charset_or_the_original_gids() {
    for (cff, first_cid, second_cid) in [(cid_cff(), 7, 8), (type1c::font(), 1, 2)] {
        let metrics =
            format!("/W [{first_cid} [1200 1700]] /W2 [{first_cid} [-1100 200 400 -1300 600 800]]");
        for (encoding, position, expected) in [
            ("/Identity-H", "1 1", "1 1 4 10 re f 13 1 2 10 re f"),
            ("/Identity-V", "20 34", "18 30 4 10 re f 14 15 2 10 re f"),
        ] {
            let t = Text {
                encoding,
                cidfont_extra: &metrics,
                subtype: "/CIDFontType0",
                ..Text::default()
            };
            let content =
                format!("BT /F1 10 Tf {position} Td <{first_cid:04x}{second_cid:04x}> Tj ET");
            let mut legacy = text_objects(&t, &content);
            legacy[7] = stream("/Subtype /CIDFontType0C", &cff);
            let mut open = legacy.clone();
            open[7] = stream("/Subtype /OpenType", &sfnt(CFF, &cff_tables(&cff)));
            compare_page_and_form(&legacy, &open, expected);
        }
    }
}

//! The fonts that a PDF does not embed, drawn with the bundled substitutes,
//! and the remaining forms of font programs (docs/adr/0067).

use super::{Text, draw_objects, render, stream, type1};
use crate::font::substitute::{self, cid_unicodes};
use crate::font::{Font, FontCache};
use crate::pdf::Document;
use crate::pdf::tests::build_pdf_bytes;
use crate::raster::Canvas;

fn liberation(file: &str) -> Vec<u8> {
    let path = format!("{}/fonts/liberation/{file}", env!("CARGO_MANIFEST_DIR"));
    std::fs::read(path).unwrap()
}

/// A page of a simple font `font` (object 5), its descriptor `descriptor`
/// (object 6) if any, and the streams `extra` (objects 7 and on).
fn simple_objects(
    font: &str,
    descriptor: Option<&str>,
    content: &str,
    extra: Vec<Vec<u8>>,
) -> Vec<Vec<u8>> {
    let mut objects = vec![
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 40 40] /Resources << /Font << /F1 5 0 R >> >> /Contents 4 0 R >>".to_vec(),
        stream("", content.as_bytes()),
        font.as_bytes().to_vec(),
        descriptor.unwrap_or("<< >>").as_bytes().to_vec(),
    ];
    objects.extend(extra);
    objects
}

/// The page of a simple font drawn with the embedded TrueType `file`.
fn embedded(file: &str, widths: &str, content: &str) -> Canvas {
    let font = format!(
        "<< /Type /Font /Subtype /TrueType /BaseFont /{} /FontDescriptor 6 0 R /Encoding /WinAnsiEncoding {widths} >>",
        file.trim_end_matches(".ttf")
    );
    let descriptor = "<< /Type /FontDescriptor /FontName /X /Flags 32 /FontFile2 7 0 R >>";
    draw_objects(&simple_objects(
        &font,
        Some(descriptor),
        content,
        vec![stream("", &liberation(file))],
    ))
    .unwrap()
}

/// The font of the page `objects`, read as the pages read it.
fn font_of(objects: &[Vec<u8>]) -> crate::error::Result<std::sync::Arc<Font>> {
    let data = build_pdf_bytes(objects, "");
    let doc = Document::parse(&data)?;
    let pages = doc.pages()?;
    let fonts = doc
        .get_dict(&pages[0].resources, "Font")?
        .unwrap_or_default();
    FontCache::new().get(&doc, &fonts[b"F1".as_slice()])
}

fn not_white(canvas: &Canvas) -> bool {
    canvas.pixels.iter().any(|&v| v != 255)
}

const TEXT: &str = "BT /F1 20 Tf 2 10 Td (AVa) Tj ET";
const WIDTHS: &str = "/FirstChar 65 /LastChar 97 /Widths [600 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 700 0 0 0 0 0 0 0 0 0 0 500]";

#[test]
fn adr0067_i2_a1_helvetica_without_widths_is_drawn_with_liberation_sans() {
    let font = "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>";
    let content = "BT /F1 20 Tf 2 10 Td (AA) Tj ET";
    let objects = simple_objects(font, None, content, vec![]);
    let got = draw_objects(&objects).unwrap();
    // The advance of A in Liberation Sans is 1366/2048 em.
    let expected = embedded(
        "LiberationSans-Regular.ttf",
        "/FirstChar 65 /LastChar 65 /Widths [666.9921875]",
        content,
    );
    assert!(not_white(&got));
    assert_eq!(got, expected);
    assert_eq!(
        font_of(&objects).unwrap().substitution(),
        Some("substituted LiberationSans-Regular.ttf for Helvetica")
    );
}

#[test]
fn adr0067_i2_a1_the_rows_of_the_simple_substitutes() {
    for (subtype, base_font, flags, file) in [
        (
            "Type1",
            "Times-BoldItalic",
            34,
            "LiberationSerif-BoldItalic.ttf",
        ),
        ("TrueType", "Arial,Bold", 32, "LiberationSans-Bold.ttf"),
        ("Type1", "Unknown", 33, "LiberationMono-Regular.ttf"),
        (
            "MMType1",
            "MinionMM_367_400_12_",
            34,
            "LiberationSerif-Regular.ttf",
        ),
    ] {
        let font = format!(
            "<< /Type /Font /Subtype /{subtype} /BaseFont /{base_font} /FontDescriptor 6 0 R /Encoding /WinAnsiEncoding {WIDTHS} >>"
        );
        let descriptor =
            format!("<< /Type /FontDescriptor /FontName /{base_font} /Flags {flags} >>");
        let objects = simple_objects(&font, Some(&descriptor), TEXT, vec![]);
        let got = draw_objects(&objects).unwrap();
        assert!(not_white(&got), "{base_font}");
        assert_eq!(got, embedded(file, WIDTHS, TEXT), "{base_font}");
        assert_eq!(
            font_of(&objects).unwrap().substitution(),
            Some(format!("substituted {file} for {base_font}").as_str())
        );
    }
}

#[test]
fn adr0067_i3_the_advance_of_a_substitute_is_its_width_in_widths() {
    let draw = |content: &str| {
        let font = "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /FirstChar 73 /LastChar 73 /Widths [1500] >>";
        draw_objects(&simple_objects(font, None, content, vec![])).unwrap()
    };
    let two = draw("BT /F1 10 Tf 2 10 Td (II) Tj ET");
    let apart = draw("BT /F1 10 Tf 2 10 Td (I) Tj 15 0 Td (I) Tj ET");
    assert!(not_white(&two));
    assert_eq!(two, apart);
    // Liberation Sans advances I by 569/2048 em, not by 1.5 em.
    assert_ne!(two, draw("BT /F1 10 Tf 2 10 Td (I) Tj 2.78 0 Td (I) Tj ET"));
}

#[test]
fn adr0067_i3_a_code_without_a_glyph_draws_nothing_and_advances() {
    let font = "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding << /Differences [65 /nosuchglyph] >> /FirstChar 65 /LastChar 66 /Widths [1000 667] >>";
    let draw = |content: &str| draw_objects(&simple_objects(font, None, content, vec![])).unwrap();
    assert!(!not_white(&draw("BT /F1 10 Tf 2 10 Td (A) Tj ET")));
    assert_eq!(
        draw("BT /F1 10 Tf 2 10 Td (AB) Tj ET"),
        draw("BT /F1 10 Tf 12 10 Td (B) Tj ET")
    );
}

#[test]
fn adr0067_i7_symbol_dingbats_and_symbolic_fonts_are_not_substituted() {
    for (subtype, base_font, flags, encoding, expected) in [
        (
            "Type1",
            "Symbol",
            4,
            "",
            "font program not embedded: no FontFile3",
        ),
        (
            "Type1",
            "ZapfDingbats",
            4,
            "",
            "font program not embedded: no FontFile3",
        ),
        (
            "Type1",
            "Symbol",
            32,
            "/Encoding /WinAnsiEncoding",
            "font program not embedded: no FontFile3",
        ),
        (
            "Type1",
            "ABCDEF+Symbol,Bold",
            32,
            "",
            "font program not embedded: no FontFile3",
        ),
        (
            "Type1",
            "Wingdings",
            4,
            "",
            "font program not embedded: no FontFile3",
        ),
        (
            "TrueType",
            "Wingdings",
            4,
            "",
            "font program not embedded: no FontFile2",
        ),
    ] {
        let font = format!(
            "<< /Type /Font /Subtype /{subtype} /BaseFont /{base_font} /FontDescriptor 6 0 R {encoding} {WIDTHS} >>"
        );
        let descriptor = format!("<< /Type /FontDescriptor /FontName /X /Flags {flags} >>");
        let objects = simple_objects(&font, Some(&descriptor), TEXT, vec![]);
        let error = draw_objects(&objects).unwrap_err().to_string();
        assert!(error.contains(expected), "{base_font}: {error}");
    }
    // A symbolic font with an Encoding is substituted.
    let font = format!(
        "<< /Type /Font /Subtype /Type1 /BaseFont /Wingdings /FontDescriptor 6 0 R /Encoding /WinAnsiEncoding {WIDTHS} >>"
    );
    let descriptor = "<< /Type /FontDescriptor /FontName /X /Flags 4 >>";
    assert!(draw_objects(&simple_objects(&font, Some(descriptor), TEXT, vec![])).is_ok());
}

#[test]
fn adr0067_i2_a_font_without_widths_that_is_not_standard_is_an_error() {
    let font = "<< /Type /Font /Subtype /Type1 /BaseFont /Unknown /FontDescriptor 6 0 R >>";
    let descriptor = "<< /Type /FontDescriptor /FontName /X /Flags 32 >>";
    let error = draw_objects(&simple_objects(font, Some(descriptor), TEXT, vec![]))
        .unwrap_err()
        .to_string();
    assert!(error.contains("FirstChar"), "{error}");
}

#[test]
fn adr0067_i8_an_embedded_mmtype1_is_drawn_as_type1() {
    let content = "BT /F1 10 Tf 3 2 Td <2041> Tj ET";
    let type1 = type1::objects("", content, false);
    let mut mm = type1.clone();
    mm[4] = String::from_utf8(mm[4].clone())
        .unwrap()
        .replace("/Type1", "/MMType1")
        .into_bytes();
    let expected = draw_objects(&type1).unwrap();
    assert!(not_white(&expected));
    assert_eq!(draw_objects(&mm).unwrap(), expected);
}

/// The objects of a page of the Type 0 font of `encoding`, whose CIDFont
/// `base_font` of `ordering` is not embedded.
fn cjk_objects(
    encoding: &str,
    ordering: &str,
    base_font: &str,
    flags: u32,
    content: &str,
) -> Vec<Vec<u8>> {
    vec![
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 40 40] /Resources << /Font << /F1 5 0 R >> >> /Contents 4 0 R >>".to_vec(),
        stream("", content.as_bytes()),
        format!("<< /Type /Font /Subtype /Type0 /BaseFont /{base_font} /Encoding {encoding} /DescendantFonts [6 0 R] >>").into_bytes(),
        format!(
            "<< /Type /Font /Subtype /CIDFontType0 /BaseFont /{base_font} /CIDSystemInfo << /Registry (Adobe) /Ordering ({ordering}) /Supplement 2 >> /FontDescriptor 7 0 R >>"
        )
        .into_bytes(),
        format!("<< /Type /FontDescriptor /FontName /{base_font} /Flags {flags} >>").into_bytes(),
    ]
}

/// The page of the glyph `gid` of the font `postscript_name` of a bundled
/// collection, embedded as a TrueType collection, written with `encoding`.
fn embedded_cjk(postscript_name: &str, encoding: &str, gid: u16, position: &str) -> Canvas {
    let content = format!("BT /F1 30 Tf {position} Td <{gid:04x}> Tj ET");
    let mut objects = cjk_objects(encoding, "Identity", postscript_name, 4, &content);
    objects[5] = format!(
        "<< /Type /Font /Subtype /CIDFontType2 /BaseFont /{postscript_name} /CIDSystemInfo << /Registry (Adobe) /Ordering (Identity) /Supplement 0 >> /FontDescriptor 7 0 R /CIDToGIDMap /Identity >>"
    )
    .into_bytes();
    objects[6] = format!(
        "<< /Type /FontDescriptor /FontName /{postscript_name} /Flags 4 /FontFile2 8 0 R >>"
    )
    .into_bytes();
    objects.push(stream("", substitute::collection_of(postscript_name)));
    draw_objects(&objects).unwrap()
}

fn glyph(postscript_name: &str, unicode: u32) -> u16 {
    substitute::glyph_of(postscript_name, unicode).unwrap()
}

#[test]
fn adr0067_i9_i11_ryumin_light_draws_hiragana_a_with_noto_serif_jp() {
    let content = "BT /F1 30 Tf 2 6 Td <82a0> Tj ET";
    let objects = cjk_objects("/90ms-RKSJ-H", "Japan1", "Ryumin-Light", 4, content);
    let got = draw_objects(&objects).unwrap();
    assert!(not_white(&got));
    let a = glyph("NotoSerifCJKjp-Regular", 0x3042);
    assert_eq!(
        got,
        embedded_cjk("NotoSerifCJKjp-Regular", "/Identity-H", a, "2 6")
    );
    assert_eq!(
        font_of(&objects).unwrap().substitution(),
        Some("substituted NotoSerifCJKjp-Regular for Ryumin-Light")
    );
}

#[test]
fn adr0067_i9_i11_stsong_light_draws_with_noto_serif_sc() {
    let content = "BT /F1 30 Tf 2 6 Td <4e2d> Tj ET";
    let objects = cjk_objects("/UniGB-UCS2-H", "GB1", "STSong-Light", 4, content);
    let got = draw_objects(&objects).unwrap();
    assert!(not_white(&got));
    let middle = glyph("NotoSerifCJKsc-Regular", 0x4e2d);
    assert_eq!(
        got,
        embedded_cjk("NotoSerifCJKsc-Regular", "/Identity-H", middle, "2 6")
    );
}

#[test]
fn adr0067_i9_cid_1200_is_drawn_as_u_4e00_and_not_as_the_radical() {
    // The CMap maps CID 1200 to both; the radical, the smaller, is tried last.
    assert_eq!(cid_unicodes(b"Japan1", 1200), [0x4e00, 0x2f00]);
    // Noto Sans CJK JP draws U+4E00 and U+2F00 with one glyph, so the
    // pixels are compared at CID 4658 too, whose U+5C6E and radical U+2F2C
    // have two glyphs.
    assert_eq!(cid_unicodes(b"Japan1", 4658), [0x5c6e, 0x2f2c]);
    let radical = glyph("NotoSansCJKjp-Regular", 0x2f2c);
    for (cid, unicode) in [(1200u16, 0x4e00), (4658, 0x5c6e)] {
        let glyph = glyph("NotoSansCJKjp-Regular", unicode);
        let content = format!("BT /F1 30 Tf 2 6 Td <{cid:04x}> Tj ET");
        let objects = cjk_objects("/Identity-H", "Japan1", "GothicBBB-Medium", 4, &content);
        let got = draw_objects(&objects).unwrap();
        assert!(not_white(&got));
        assert_eq!(
            got,
            embedded_cjk("NotoSansCJKjp-Regular", "/Identity-H", glyph, "2 6")
        );
        if cid == 4658 {
            assert_ne!(glyph, radical);
            assert_ne!(
                got,
                embedded_cjk("NotoSansCJKjp-Regular", "/Identity-H", radical, "2 6")
            );
        }
    }
}

#[test]
fn adr0067_i10_vertical_cids_use_the_vert_substitution() {
    for (cid, unicode) in [(634, 0x3001), (7887, 0xfe11)] {
        let horizontal = glyph("NotoSansCJKjp-Regular", unicode);
        let vertical = substitute::vert_of("NotoSansCJKjp-Regular", horizontal);
        if unicode == 0x3001 {
            assert_ne!(vertical, horizontal);
        }
        let content = format!("BT /F1 30 Tf 20 38 Td <{cid:04x}> Tj ET");
        let objects = cjk_objects("/Identity-V", "Japan1", "GothicBBB-Medium", 4, &content);
        let got = draw_objects(&objects).unwrap();
        assert!(not_white(&got), "{cid}");
        assert_eq!(
            got,
            embedded_cjk("NotoSansCJKjp-Regular", "/Identity-V", vertical, "20 38"),
            "{cid}"
        );
        // Written horizontally, the CID is not substituted by vert.
        let content = format!("BT /F1 30 Tf 2 6 Td <{cid:04x}> Tj ET");
        let objects = cjk_objects("/Identity-H", "Japan1", "GothicBBB-Medium", 4, &content);
        assert_eq!(
            draw_objects(&objects).unwrap(),
            embedded_cjk("NotoSansCJKjp-Regular", "/Identity-H", horizontal, "2 6"),
            "{cid}"
        );
    }
}

#[test]
fn adr0067_i9_a_cid_without_a_unicode_value_advances_only() {
    let cid = (1..20000u16)
        .find(|&cid| cid_unicodes(b"Japan1", cid).is_empty())
        .unwrap();
    let draw = |content: &str| {
        draw_objects(&cjk_objects(
            "/Identity-H",
            "Japan1",
            "Ryumin-Light",
            4,
            content,
        ))
        .unwrap()
    };
    assert!(!not_white(&draw(&format!(
        "BT /F1 10 Tf 2 6 Td <{cid:04x}> Tj ET"
    ))));
    assert_eq!(
        draw(&format!("BT /F1 10 Tf 2 6 Td <{cid:04x}0474> Tj ET")),
        draw("BT /F1 10 Tf 12 6 Td <0474> Tj ET")
    );
}

#[test]
fn adr0067_i11_the_rows_of_the_cjk_substitutes() {
    for (encoding, ordering, base_font, flags, expected) in [
        (
            "/90ms-RKSJ-H",
            "Japan1",
            "Ryumin-Light",
            4,
            "NotoSerifCJKjp-Regular",
        ),
        (
            "/UniJIS-UCS2-H",
            "Japan1",
            "GothicBBB-Medium",
            4,
            "NotoSansCJKjp-Regular",
        ),
        (
            "/90ms-RKSJ-H",
            "Japan1",
            "MS-Gothic,Bold",
            4,
            "NotoSansCJKjp-Bold",
        ),
        (
            "/Identity-H",
            "Japan1",
            "HeiseiKakuGo-W5",
            4,
            "NotoSansCJKjp-Regular",
        ),
        (
            "/Identity-H",
            "Japan1",
            "HeiseiKakuGo-W6",
            4,
            "NotoSansCJKjp-Bold",
        ),
        (
            "/Identity-H",
            "Japan1",
            "#82l#82r#20#96#BE#92#A9",
            4,
            "NotoSerifCJKjp-Regular",
        ),
        (
            "/UniGB-UCS2-H",
            "GB1",
            "STSong-Light",
            4,
            "NotoSerifCJKsc-Regular",
        ),
        (
            "/UniCNS-UCS2-H",
            "CNS1",
            "MSung-Light",
            4,
            "NotoSerifCJKtc-Regular",
        ),
        (
            "/HKscs-B5-H",
            "CNS1",
            "MSung-Light",
            4,
            "NotoSerifCJKhk-Regular",
        ),
        (
            "/UniKS-UCS2-H",
            "Korea1",
            "HYGoThic-Medium",
            4,
            "NotoSansCJKkr-Regular",
        ),
        (
            "/UniKS-UCS2-H",
            "Korea1",
            "HYSMyeongJo-Medium",
            6,
            "NotoSerifCJKkr-Regular",
        ),
        (
            "/Identity-H",
            "Japan1",
            "KozGoPr6N-Regular",
            5,
            "NotoSansMonoCJKjp-Regular",
        ),
        (
            "/Identity-H",
            "Japan1",
            "Ryumin-Light",
            5,
            "NotoSerifCJKjp-Regular",
        ),
        (
            "/Identity-H",
            "Japan1",
            "SourceHanMono-Bold",
            4,
            "NotoSansMonoCJKjp-Bold",
        ),
    ] {
        let objects = cjk_objects(encoding, ordering, base_font, flags, "");
        let font = font_of(&objects).unwrap();
        let warning = font.substitution().unwrap_or_default().to_string();
        assert!(
            warning.starts_with(&format!("substituted {expected} for ")),
            "{base_font}: {warning}"
        );
    }
    let objects = cjk_objects("/Identity-H", "Japan1", "#82l#82r#20#96#BE#92#A9", 4, "");
    assert_eq!(
        font_of(&objects).unwrap().substitution(),
        Some("substituted NotoSerifCJKjp-Regular for #82l#82r#20#96#BE#92#A9")
    );
    // A FontWeight of 600 is bold, and of 599 is not.
    for (weight, expected) in [(599, "NotoSansCJKjp-Regular"), (600, "NotoSansCJKjp-Bold")] {
        let mut objects = cjk_objects("/Identity-H", "Japan1", "Foo", 4, "");
        objects[6] =
            format!("<< /Type /FontDescriptor /FontName /Foo /Flags 4 /FontWeight {weight} >>")
                .into_bytes();
        assert_eq!(
            font_of(&objects).unwrap().substitution(),
            Some(format!("substituted {expected} for Foo").as_str())
        );
    }
}

#[test]
fn adr0067_i1_an_identity_cidfont_without_a_program_is_still_an_error() {
    let objects = cjk_objects(
        "/Identity-H",
        "Identity",
        "Foo",
        4,
        "BT /F1 10 Tf <0001> Tj ET",
    );
    let error = draw_objects(&objects).unwrap_err().to_string();
    assert!(error.contains("not embedded"), "{error}");
}

#[test]
fn adr0067_i1_embedded_fonts_report_no_substitution() {
    let objects = type1::objects("", "BT /F1 10 Tf <41> Tj ET", false);
    assert_eq!(font_of(&objects).unwrap().substitution(), None);
    let c = render(&Text::default(), "BT /F1 10 Tf <0001> Tj ET");
    assert!(c.is_ok());
}

use super::opentype::{CFF, cff_tables, sfnt, truetype_tables};
use super::{square_font, text_objects, type1c};
use crate::font::truetype::tests::{component, composite, font, font_with_tables, simple};

#[test]
fn adr0067_i6_a_scaled_component_offset_is_transformed_with_the_component() {
    const XY: u16 = 0x0002;
    const SCALE: u16 = 0x0008;
    const TWO_BY_TWO: u16 = 0x0080;
    const SCALED_OFFSET: u16 = 0x0800;
    let square = simple(&[&[
        (0, 0, true),
        (100, 0, true),
        (100, 100, true),
        (0, 100, true),
    ]]);
    let draw = |glyphs: Vec<Vec<u8>>, gid: u16| {
        let t = Text {
            program: Some(font(&glyphs, false, 1000)),
            ..Text::default()
        };
        let content = format!("BT /F1 100 Tf 15 10 Td <{gid:04x}> Tj ET");
        draw_objects(&text_objects(&t, &content)).unwrap()
    };
    for (flags, offset, transform, points) in [
        // A scale of 0.5 halves the offset (40, 20).
        (
            SCALE | SCALED_OFFSET,
            [40u8, 20],
            vec![0x20, 0],
            [(20, 10), (70, 10), (70, 60), (20, 60)],
        ),
        // A quarter turn turns the offset (40, 0) to (0, 40).
        (
            TWO_BY_TWO | SCALED_OFFSET,
            [40, 0],
            vec![0, 0, 0x40, 0, 0xc0, 0, 0, 0],
            [(0, 40), (0, 140), (-100, 140), (-100, 40)],
        ),
        // Without the flag, the offset is not transformed.
        (
            SCALE,
            [40, 20],
            vec![0x20, 0],
            [(40, 20), (90, 20), (90, 70), (40, 70)],
        ),
    ] {
        let placed = simple(&[&points.map(|(x, y)| (x, y, true))]);
        let parent = composite(&[component(XY | flags, 1, &offset, &transform)]);
        let got = draw(vec![vec![], square.clone(), parent], 2);
        assert!(not_white(&got));
        assert_eq!(got, draw(vec![vec![], placed], 1), "{flags:#x}");
    }
}

const TRUETYPE: &[u8; 4] = b"\0\x01\0\0";

/// A `name` table of one PostScript name (name ID 6), in UTF-16BE.
fn name_table(postscript_name: &str) -> Vec<u8> {
    let string: Vec<u8> = postscript_name
        .encode_utf16()
        .flat_map(u16::to_be_bytes)
        .collect();
    let mut table = vec![0, 0, 0, 1, 0, 18];
    for v in [3u16, 1, 0x409, 6, string.len() as u16, 0] {
        table.extend(v.to_be_bytes());
    }
    table.extend(string);
    table
}

/// A TrueType collection of the fonts, their tables moved after the
/// directories.
fn collection(fonts: &[Vec<u8>]) -> Vec<u8> {
    let count = |font: &[u8]| usize::from(u16::from_be_bytes([font[4], font[5]]));
    let mut directories = Vec::new();
    let mut at = 12 + 4 * fonts.len();
    let starts: Vec<usize> = fonts
        .iter()
        .map(|font| {
            let start = at;
            at += 12 + 16 * count(font);
            start
        })
        .collect();
    let mut body = Vec::new();
    for font in fonts {
        let mut directory = font[..12].to_vec();
        for (tag, table) in truetype_tables(font) {
            directory.extend(tag);
            directory.extend([0; 4]);
            directory.extend(((at + body.len()) as u32).to_be_bytes());
            directory.extend((table.len() as u32).to_be_bytes());
            body.extend(table);
            while body.len() % 4 != 0 {
                body.push(0);
            }
        }
        directories.extend(directory);
    }
    let mut out = b"ttcf\0\x01\0\0".to_vec();
    out.extend((fonts.len() as u32).to_be_bytes());
    starts
        .iter()
        .for_each(|&start| out.extend((start as u32).to_be_bytes()));
    out.extend(directories);
    out.extend(body);
    out
}

/// A TrueType font named `name` whose glyph 1 is a rectangle `width` wide.
fn named_font(name: &str, width: i32) -> Vec<u8> {
    let glyph = simple(&[&[
        (0, 0, true),
        (width, 0, true),
        (width, 1000, true),
        (0, 1000, true),
    ]]);
    font_with_tables(
        &[vec![], glyph],
        false,
        1000,
        &[(b"name", name_table(name))],
    )
}

fn with_base_font(mut objects: Vec<Vec<u8>>, base_font: &str) -> Vec<Vec<u8>> {
    objects[5] = String::from_utf8(objects[5].clone())
        .unwrap()
        .replace("/BaseFont /X", &format!("/BaseFont /{base_font}"))
        .into_bytes();
    objects
}

#[test]
fn adr0067_i5_a_collection_draws_the_font_that_its_base_font_names() {
    let (a, b) = (named_font("FontA", 1000), named_font("FontB", 400));
    let content = "BT /F1 10 Tf 5 5 Td <0001> Tj ET";
    let draw = |program: Vec<u8>, base_font: &str| {
        let t = Text {
            program: Some(program),
            ..Text::default()
        };
        draw_objects(&with_base_font(text_objects(&t, content), base_font)).unwrap()
    };
    let ttc = collection(&[a.clone(), b.clone()]);
    assert_ne!(draw(a.clone(), "X"), draw(b.clone(), "X"));
    assert_eq!(draw(ttc.clone(), "FontB"), draw(b.clone(), "FontB"));
    assert_eq!(draw(ttc.clone(), "ABCDEF+FontB"), draw(b, "X"));
    assert_eq!(draw(ttc.clone(), "FontC"), draw(a.clone(), "X"));
    assert_eq!(draw(ttc, "X"), draw(a, "X"));
}

#[test]
fn adr0067_i4_a_variable_truetype_is_drawn_at_its_default_instance() {
    let content = "BT /F1 10 Tf 5 5 Td <0001> Tj ET";
    let legacy = text_objects(&Text::default(), content);
    let program = square_font();
    let mut fvar = vec![0, 1, 0, 0, 0, 16, 0, 2, 0, 1, 0, 20, 0, 0, 0, 8];
    fvar.extend(b"wght");
    for v in [100i32 << 16, 400 << 16, 900 << 16] {
        fvar.extend(v.to_be_bytes());
    }
    fvar.extend([0, 0, 1, 0]);
    let gvar = vec![
        0, 1, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 2, 0, 0, 0, 0, 0, 20, 0, 0, 0, 0,
    ];
    let hvar = [0; 20];
    let base: Vec<(&[u8; 4], &[u8])> = truetype_tables(&program)
        .into_iter()
        .chain([(b"hhea", &[0u8; 36][..]), (b"hmtx", &[0u8; 8][..])])
        .collect();
    let variable: Vec<(&[u8; 4], &[u8])> = base
        .iter()
        .copied()
        .chain([
            (b"HVAR", &hvar[..]),
            (b"fvar", &fvar[..]),
            (b"gvar", &gvar[..]),
        ])
        .collect();
    let open = |tables: &[(&[u8; 4], &[u8])]| {
        let mut objects = legacy.clone();
        objects[6] = b"<< /Type /FontDescriptor /FontName /X /Flags 4 /FontFile3 8 0 R >>".to_vec();
        objects[7] = stream("/Subtype /OpenType", &sfnt(TRUETYPE, tables));
        draw_objects(&objects).unwrap()
    };
    let expected = draw_objects(&legacy).unwrap();
    assert!(not_white(&expected));
    assert_eq!(open(&base), expected);
    assert_eq!(open(&variable), expected);
}

/// A number of a Type 2 charstring.
fn num(v: i32) -> Vec<u8> {
    match v {
        -107..=107 => vec![(v + 139) as u8],
        108..=1131 => vec![((v - 108) / 256 + 247) as u8, ((v - 108) % 256) as u8],
        -1131..=-108 => vec![((-v - 108) / 256 + 251) as u8, ((-v - 108) % 256) as u8],
        _ => {
            let b = (v as i16).to_be_bytes();
            vec![28, b[0], b[1]]
        }
    }
}

/// A charstring of numbers and of operators, given as negative values
/// below -2000.
fn charstring(items: &[i32]) -> Vec<u8> {
    items
        .iter()
        .flat_map(|&v| {
            if v <= -2000 {
                vec![(-v - 2000) as u8]
            } else {
                num(v)
            }
        })
        .collect()
}

/// A CFF2 INDEX of one-byte offsets.
fn index2(items: &[&[u8]]) -> Vec<u8> {
    let mut out = (items.len() as u32).to_be_bytes().to_vec();
    if items.is_empty() {
        return out;
    }
    out.push(1);
    let mut offset = 1u8;
    out.push(offset);
    for item in items {
        offset += item.len() as u8;
        out.push(offset);
    }
    items.iter().for_each(|item| out.extend(*item));
    out
}

fn int5(v: usize) -> Vec<u8> {
    let mut out = vec![29];
    out.extend((v as i32).to_be_bytes());
    out
}

const VSINDEX: i32 = -2015;
const BLEND: i32 = -2016;
const RMOVETO: i32 = -2021;
const RLINETO: i32 = -2005;

/// A CFF2 font of two rectangles, 400 and 200 wide, whose numbers are
/// blended in two item variation data of two regions and of one.
fn cff2() -> Vec<u8> {
    let first = charstring(&[
        1, VSINDEX, 0, 0, RMOVETO, 400, 50, 1, BLEND, 0, 0, 1000, -400, 9, 1, BLEND, 0, RLINETO,
    ]);
    let second = charstring(&[
        0, 0, 50, 60, 70, 80, 2, BLEND, RMOVETO, 200, 0, 0, 1000, -200, 3, 4, 1, BLEND, 0, RLINETO,
    ]);
    let charstrings = index2(&[&[], &first, &second]);
    // An item variation store of one axis, two regions, and two item
    // variation data: of the regions 0 and 1, and of the region 0.
    let mut store = vec![0, 1, 0, 0, 0, 16, 0, 2, 0, 0, 0, 32, 0, 0, 0, 42];
    store.extend([0, 1, 0, 2, 0, 0, 0x40, 0, 0x40, 0, 0, 0, 0, 0x40, 0x40, 0]);
    store.extend([0, 0, 0, 0, 0, 2, 0, 0, 0, 1]);
    store.extend([0, 0, 0, 0, 0, 1, 0, 0]);
    let mut vstore = (store.len() as u16).to_be_bytes().to_vec();
    vstore.extend(store);
    let top_length = 3 * 5 + 1 + 2 + 1;
    let global_at = 5 + top_length;
    let vstore_at = global_at + 4;
    let charstrings_at = vstore_at + vstore.len();
    let fd_array_at = charstrings_at + charstrings.len();
    let font_dict = [int5(0), int5(0), vec![18]].concat();
    let fd_array = index2(&[&font_dict]);
    let top = [
        int5(charstrings_at),
        vec![17],
        int5(fd_array_at),
        vec![12, 36],
        int5(vstore_at),
        vec![24],
    ]
    .concat();
    assert_eq!(top.len(), top_length);
    [
        vec![2, 0, 5, 0, top_length as u8],
        top,
        vec![0, 0, 0, 0],
        vstore,
        charstrings,
        fd_array,
    ]
    .concat()
}

/// The page of CIDs 1 and 2 of a CIDFontType0 of the OpenType `program`.
fn cid_cff_page(program: Vec<u8>) -> Canvas {
    let t = Text {
        subtype: "/CIDFontType0",
        cidfont_extra: "/W [1 [1200 1700]]",
        ..Text::default()
    };
    let mut objects = text_objects(&t, "BT /F1 10 Tf 1 1 Td <00010002> Tj ET");
    objects[7] = stream("/Subtype /OpenType", &program);
    draw_objects(&objects).unwrap()
}

#[test]
fn adr0067_i4_cff2_is_drawn_at_its_default_instance() {
    let expected = cid_cff_page(sfnt(CFF, &cff_tables(&type1c::font())));
    assert!(not_white(&expected));
    let cff2 = cff2();
    let got = cid_cff_page(sfnt(CFF, &[(b"cmap", &[0; 4]), (b"CFF2", &cff2)]));
    assert_eq!(got, expected);
}

/// A CFF of name-keyed fonts, each a notdef and a rectangle `width` wide.
fn cff_fonts(fonts: &[(&[u8], i16)]) -> Vec<u8> {
    let names: Vec<&[u8]> = fonts.iter().map(|&(name, _)| name).collect();
    let name_index = type1c::index(&names);
    let charstrings: Vec<Vec<u8>> = fonts
        .iter()
        .map(|&(_, width)| type1c::index(&[&[14], &type1c::rectangle(width)]))
        .collect();
    let top_index_length = 3 + fonts.len() + 1 + 6 * fonts.len();
    let mut at = 4 + name_index.len() + top_index_length + 2 + 2;
    let tops: Vec<Vec<u8>> = charstrings
        .iter()
        .map(|chars| {
            let top = [int5(at), vec![17]].concat();
            at += chars.len();
            top
        })
        .collect();
    let tops: Vec<&[u8]> = tops.iter().map(Vec::as_slice).collect();
    let top_index = type1c::index(&tops);
    assert_eq!(top_index.len(), top_index_length);
    [
        vec![1, 0, 4, 4],
        name_index,
        top_index,
        vec![0, 0, 0, 0],
        charstrings.concat(),
    ]
    .concat()
}

#[test]
fn adr0067_a1_a_cff_of_two_fonts_draws_the_one_its_base_font_names() {
    let draw = |cff: Vec<u8>, base_font: &str| {
        let t = Text {
            subtype: "/CIDFontType0",
            ..Text::default()
        };
        let mut objects = with_base_font(
            text_objects(&t, "BT /F1 10 Tf 5 5 Td <0001> Tj ET"),
            base_font,
        );
        objects[7] = stream("/Subtype /CIDFontType0C", &cff);
        draw_objects(&objects).unwrap()
    };
    let two = cff_fonts(&[(b"A", 1000), (b"B", 300)]);
    let b = draw(cff_fonts(&[(b"B", 300)]), "X");
    let a = draw(cff_fonts(&[(b"A", 1000)]), "X");
    assert_ne!(a, b);
    assert_eq!(draw(two.clone(), "ABCDEF+B"), b);
    assert_eq!(draw(two.clone(), "B"), b);
    assert_eq!(draw(two, "C"), a);
}

/// [`type1c::font`] with PostScript in its Top DICT.
fn type1c_with_postscript() -> Vec<u8> {
    let original = type1c::font();
    // The Top DICT INDEX starts after the header and the Name INDEX of "X".
    let top_at = 4 + 6;
    let top_length = usize::from(original[top_at + 4]) - 1;
    let top = &original[top_at + 5..top_at + 5 + top_length];
    // Every offset of the Top DICT grows by the three bytes of
    // `0 PostScript`.
    let moved: Vec<u8> = top
        .chunks(2)
        .flat_map(|pair| [pair[0] + 3, pair[1]])
        .chain([139, 12, 21])
        .collect();
    [
        &original[..top_at],
        &type1c::index(&[&moved]),
        &original[top_at + 5 + top_length..],
    ]
    .concat()
}

#[test]
fn adr0067_a1_postscript_in_a_top_dict_is_skipped() {
    let content = "BT /F1 10 Tf 3 2 Td <2041> Tj ET";
    let original = type1c::objects("", "", content);
    let mut objects = original.clone();
    objects[6] = stream("/Subtype /Type1C", &type1c_with_postscript());
    let expected = draw_objects(&original).unwrap();
    assert!(not_white(&expected));
    assert_eq!(draw_objects(&objects).unwrap(), expected);
}

#[test]
fn adr0067_a1_fontfile2_with_cff_outlines_is_read_as_opentype() {
    let program = sfnt(CFF, &cff_tables(&type1c::font()));
    let expected = cid_cff_page(program.clone());
    let t = Text {
        program: Some(program),
        cidfont_extra: "/W [1 [1200 1700]]",
        ..Text::default()
    };
    let got = draw_objects(&text_objects(&t, "BT /F1 10 Tf 1 1 Td <00010002> Tj ET")).unwrap();
    assert!(not_white(&got));
    assert_eq!(got, expected);
}

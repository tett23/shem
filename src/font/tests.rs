//! Fonts in PDF and the drawing of text (docs/adr/0004).

use super::Metrics;
use crate::error::Result;
use crate::fixed::Fixed;
use crate::font::truetype::tests::{font, font_with_tables, simple};
use crate::pdf::Document;
use crate::pdf::tests::build_pdf_bytes;
use crate::raster::Canvas;
use crate::render::render_page;

mod metrics;
mod opentype;
mod programs;
mod substitute;
mod type1;
mod type1c;
mod unicode;

/// A TrueType font whose glyph 1 is the square from (0, 0) to (1000, 1000).
fn square_font() -> Vec<u8> {
    font(
        &[
            vec![],
            simple(&[&[
                (0, 0, true),
                (1000, 0, true),
                (1000, 1000, true),
                (0, 1000, true),
            ]]),
        ],
        false,
        1000,
    )
}

struct Text<'a> {
    encoding: &'a str,
    cidfont_extra: &'a str,
    descriptor_extra: &'a str,
    program: Option<Vec<u8>>,
    subtype: &'a str,
}

impl Default for Text<'_> {
    fn default() -> Self {
        Text {
            encoding: "/Identity-H",
            cidfont_extra: "/W [1 [500]]",
            descriptor_extra: "",
            program: Some(square_font()),
            subtype: "/CIDFontType2",
        }
    }
}

fn text_objects(t: &Text, content: &str) -> Vec<Vec<u8>> {
    let program = t.program.clone().unwrap_or_default();
    let mut stream = format!("<< /Length {} >>\nstream\n", program.len()).into_bytes();
    stream.extend(&program);
    stream.extend(b"\nendstream");
    let file_key = if t.subtype == "/CIDFontType2" {
        "/FontFile2"
    } else {
        "/FontFile3"
    };
    let file = if t.program.is_some() {
        format!("{file_key} 8 0 R")
    } else {
        String::new()
    };
    vec![
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 40 40] /Resources << /Font << /F1 5 0 R >> >> /Contents 4 0 R >>".to_vec(),
        format!("<< /Length {} >>\nstream\n{}\nendstream", content.len(), content).into_bytes(),
        format!("<< /Type /Font /Subtype /Type0 /BaseFont /X /Encoding {} /DescendantFonts [6 0 R] >>", t.encoding).into_bytes(),
        format!(
            "<< /Type /Font /Subtype {} /BaseFont /X /CIDSystemInfo << /Registry (Adobe) /Ordering (Identity) /Supplement 0 >> /FontDescriptor 7 0 R {} >>",
            t.subtype, t.cidfont_extra
        )
        .into_bytes(),
        format!("<< /Type /FontDescriptor /FontName /X /Flags 4 {file} {} >>", t.descriptor_extra).into_bytes(),
        stream,
    ]
}

fn text_pdf(t: &Text, content: &str) -> Vec<u8> {
    build_pdf_bytes(&text_objects(t, content), "")
}

fn render(t: &Text, content: &str) -> Result<Canvas> {
    let data = text_pdf(t, content);
    let doc = Document::parse(&data)?;
    let pages = doc.pages()?;
    render_page(&doc, &pages[0], 72)
}

const BLACK: [u8; 3] = [0, 0, 0];
const WHITE: [u8; 3] = [255, 255, 255];

/// The pixel at (x, y) of user space, at 72 dpi on a page 40 points high.
fn at(c: &Canvas, x: usize, y: usize) -> [u8; 3] {
    c.pixel(x, 39 - y)
}

#[test]
fn a_glyph_at_its_text_matrix() {
    let c = render(&Text::default(), "BT /F1 10 Tf 1 0 0 1 5 5 Tm <0001> Tj ET").unwrap();
    assert_eq!(at(&c, 10, 10), BLACK);
    assert_eq!(at(&c, 5, 5), BLACK);
    assert_eq!(at(&c, 14, 14), BLACK);
    assert_eq!(at(&c, 4, 10), WHITE);
    assert_eq!(at(&c, 15, 10), WHITE);
    assert_eq!(at(&c, 10, 15), WHITE);
}

#[test]
fn horizontal_scaling() {
    let c = render(
        &Text::default(),
        "BT /F1 10 Tf 50 Tz 1 0 0 1 5 5 Tm <0001> Tj ET",
    )
    .unwrap();
    assert_eq!(at(&c, 7, 10), BLACK);
    assert_eq!(at(&c, 11, 10), WHITE);
}

#[test]
fn a_slanted_matrix_leans_the_glyph() {
    let c = render(
        &Text::default(),
        "BT /F1 10 Tf 1 0 0.5 1 5 5 Tm <0001> Tj ET",
    )
    .unwrap();
    // at the top, the square is shifted right by about 5
    assert_eq!(at(&c, 18, 13), BLACK);
    assert_eq!(at(&c, 6, 13), WHITE);
    assert_eq!(at(&c, 6, 5), BLACK);
}

#[test]
fn a_rotated_matrix_turns_the_glyph_clockwise() {
    // 0 -1 1 0 x y: the glyph's x goes down the page
    let c = render(
        &Text::default(),
        "BT /F1 10 Tf 0 -1 1 0 5 30 Tm <0001> Tj ET",
    )
    .unwrap();
    assert_eq!(at(&c, 10, 25), BLACK);
    assert_eq!(at(&c, 10, 31), WHITE);
    assert_eq!(at(&c, 10, 19), WHITE);
}

#[test]
fn two_glyphs_in_one_string_advance_by_their_width() {
    let c = render(
        &Text::default(),
        "BT /F1 10 Tf 1 0 0 1 5 5 Tm <00010001> Tj ET",
    )
    .unwrap();
    assert_eq!(at(&c, 17, 10), BLACK);
    assert_eq!(at(&c, 21, 10), WHITE);
    // the default width DW is 1000 when W has no entry
    let wide = Text {
        cidfont_extra: "",
        ..Text::default()
    };
    let c = render(&wide, "BT /F1 10 Tf 1 0 0 1 5 5 Tm <00010001> Tj ET").unwrap();
    assert_eq!(at(&c, 22, 10), BLACK);
}

#[test]
fn vertical_writing_moves_the_glyph_by_its_position_vector() {
    // v = (500, 880) for CID 1: the glyph goes left by 5 and down by 8.8
    let vertical = Text {
        encoding: "/Identity-V",
        cidfont_extra: "/W [1 [1000]] /W2 [1 [-1000 500 880]] /DW2 [880 -1000]",
        ..Text::default()
    };
    let c = render(&vertical, "BT /F1 10 Tf 1 0 0 1 10 20 Tm <0001> Tj ET").unwrap();
    assert_eq!(at(&c, 6, 12), BLACK);
    assert_eq!(at(&c, 14, 12), BLACK);
    assert_eq!(at(&c, 16, 12), WHITE);
    assert_eq!(at(&c, 6, 22), WHITE);
    // the next glyph goes down by w1 = -1000
    let c = render(&vertical, "BT /F1 10 Tf 1 0 0 1 10 30 Tm <00010001> Tj ET").unwrap();
    assert_eq!(at(&c, 6, 13), BLACK);
    // without W2 and DW2: vy is 880 and vx is half the width W
    let defaults = Text {
        encoding: "/Identity-V",
        cidfont_extra: "/W [1 [600]]",
        ..Text::default()
    };
    let c = render(&defaults, "BT /F1 10 Tf 1 0 0 1 10 20 Tm <0001> Tj ET").unwrap();
    assert_eq!(at(&c, 7, 12), BLACK);
    assert_eq!(at(&c, 6, 12), WHITE);
}

#[test]
fn synthetic_bold_strokes_the_outline() {
    let plain = render(
        &Text::default(),
        "BT /F1 10 Tf 2 w 1 0 0 1 5 5 Tm <0001> Tj ET",
    )
    .unwrap();
    assert_eq!(at(&plain, 4, 10), WHITE);
    let bold = render(
        &Text::default(),
        "BT /F1 10 Tf 2 Tr 2 w 1 0 0 1 5 5 Tm <0001> Tj ET",
    )
    .unwrap();
    assert_eq!(at(&bold, 4, 10), BLACK);
    assert_eq!(at(&bold, 3, 10), WHITE);
    assert_eq!(at(&bold, 15, 15), BLACK);
}

#[test]
fn a_stroked_glyph_near_the_end_of_the_device_is_an_error() {
    // docs/adr/0022: a glyph of Tr 2 whose points, with the margin of
    // 16 · half + 16 around them, pass i32 in device space is an error of
    // the check, before anything is drawn; filled only, or with a margin
    // that fits, it is drawn as before. At 72 dpi a point is 256 units:
    // the square of 10 points at x = 8388590 reaches 2147481600, which is
    // 2047 units below i32::MAX.
    let text =
        |tr: &str, w: &str| format!("BT /F1 10 Tf {tr} Tr {w} w 1 0 0 1 8388590 5 Tm <0001> Tj ET");
    let message = "glyph stroke outside the range of coordinates";
    // 2 w: half is 256 and the margin 4112; 0 w: half is 128 and the
    // margin 2064.
    ["2", "0"].iter().for_each(|w| {
        let e = render(&Text::default(), &text("2", w)).unwrap_err();
        assert!(e.to_string().contains(message), "{w} w: {e}");
        let data = text_pdf(&Text::default(), &text("2", w));
        let doc = Document::parse(&data).unwrap();
        let pages = doc.pages().unwrap();
        let e = crate::render::check_page(&doc, &pages[0], 72).unwrap_err();
        assert!(e.to_string().contains(message), "{w} w: {e}");
    });
    // 0.5 w: half is 64 and the margin 1040, which fits.
    let c = render(&Text::default(), &text("2", "0.5")).unwrap();
    assert!(c.pixels.iter().all(|&v| v == 255));
    let c = render(&Text::default(), &text("0", "2")).unwrap();
    assert!(c.pixels.iter().all(|&v| v == 255));
    // Within the canvas, the stroke is drawn as before.
    let c = render(
        &Text::default(),
        "BT /F1 10 Tf 2 Tr 2 w 1 0 0 1 5 5 Tm <0001> Tj ET",
    )
    .unwrap();
    assert_eq!(at(&c, 4, 10), BLACK);
    assert_eq!(at(&c, 3, 10), WHITE);
}

#[test]
fn fill_and_stroke_colors_are_apart() {
    let c = render(
        &Text::default(),
        "BT /F1 10 Tf 2 Tr 2 w 1 0 0 0 K 0 0 1 0 k 1 0 0 1 5 5 Tm <0001> Tj ET",
    )
    .unwrap();
    assert_eq!(at(&c, 10, 10), [255, 255, 0]);
    assert_eq!(at(&c, 4, 10), [0, 255, 255]);
}

#[test]
fn adr0040_a2_a_glyph_stroke_uses_the_ctm_like_a_page_path() {
    let font = Text::default();
    let glyph = render(
        &font,
        "2 0 0 1 0 0 cm 2 w BT /F1 10 Tf 2 Tr 1 0 0 1 5 5 Tm <0001> Tj ET",
    )
    .unwrap();
    let path = render(&font, "2 0 0 1 0 0 cm 2 w 5 5 10 10 re B").unwrap();
    assert_eq!(glyph, path);

    // Scaling just the text matrix stretches the glyph but leaves the line
    // width unchanged in user space.
    let stretched_text =
        render(&font, "2 w BT /F1 10 Tf 2 Tr 2 0 0 1 10 5 Tm <0001> Tj ET").unwrap();
    assert_eq!(at(&glyph, 8, 10), BLACK);
    assert_eq!(at(&stretched_text, 8, 10), WHITE);
}

#[test]
fn what_v0_1_does_not_read() {
    let e = |t: &Text, content: &str| render(t, content).unwrap_err().to_string();
    let draw = "BT /F1 10 Tf 1 0 0 1 5 5 Tm <0001> Tj ET";
    assert!(e(&Text::default(), "BT /F1 10 Tf <000100> Tj ET").contains("odd"));
    assert!(e(&Text::default(), "BT /F1 10 Tf <0005> Tj ET").contains("glyph 5"));
    assert!(e(&Text::default(), "BT <0001> Tj ET").contains("font"));
    assert!(
        e(
            &Text {
                encoding: "/UniJIS-UCS2-HH",
                ..Text::default()
            },
            draw
        )
        .contains("unsupported Encoding UniJIS-UCS2-HH")
    );
    assert!(
        e(
            &Text {
                encoding: "<< /Type /CMap >>",
                ..Text::default()
            },
            draw
        )
        .contains("unsupported Encoding")
    );
    assert!(
        e(
            &Text {
                cidfont_extra: "/CIDToGIDMap [1 2]",
                ..Text::default()
            },
            draw
        )
        .contains("unsupported CIDToGIDMap")
    );
    assert!(
        e(
            &Text {
                program: None,
                ..Text::default()
            },
            draw
        )
        .contains("not embedded")
    );
    let opentype = Text {
        subtype: "/CIDFontType0",
        descriptor_extra: "",
        ..Text::default()
    };
    assert!(e(&opentype, draw).contains("FontFile3"));
}

fn stream(options: &str, data: &[u8]) -> Vec<u8> {
    let mut bytes = format!("<< /Length {} {options} >>\nstream\n", data.len()).into_bytes();
    bytes.extend(data);
    bytes.extend(b"\nendstream");
    bytes
}

fn cid_map_objects(t: &Text, content: &str, options: &str, mapping: &[u8]) -> Vec<Vec<u8>> {
    let mut objects = text_objects(t, content);
    objects.push(stream(options, mapping));
    objects
}

fn draw_objects(objects: &[Vec<u8>]) -> Result<Canvas> {
    let data = build_pdf_bytes(objects, "");
    let doc = Document::parse(&data)?;
    render_page(&doc, &doc.pages()?[0], 72)
}

#[test]
fn adr0043_i1_i2_a1_the_cid_selects_metrics_and_the_gid_selects_an_outline() {
    let mut glyphs = vec![Vec::new(); 259];
    glyphs[258] = simple(&[&[
        (0, 0, true),
        (1000, 0, true),
        (1000, 1000, true),
        (0, 1000, true),
    ]]);
    let program = font(&glyphs, false, 1000);
    let t = Text {
        cidfont_extra: "/CIDToGIDMap 9 0 R /W [1 [1200 1700]] /W2 [1 [-1100 200 400 -1300 600 800]]",
        program: Some(program.clone()),
        ..Text::default()
    };
    let map = [0, 0, 1, 2, 1, 2];
    let horizontal = cid_map_objects(
        &t,
        "BT /F1 10 Tf 1 0 0 1 1 1 Tm <000100020001> Tj ET",
        "",
        &map,
    );
    let expected = render(
        &Text::default(),
        "1 1 10 10 re f 13 1 10 10 re f 30 1 10 10 re f",
    )
    .unwrap();
    assert_eq!(draw_objects(&horizontal).unwrap(), expected);

    let vertical = cid_map_objects(
        &Text {
            encoding: "/Identity-V",
            program: Some(program),
            ..t
        },
        "BT /F1 10 Tf 1 0 0 1 20 34 Tm <000100020001> Tj ET",
        "",
        &map,
    );
    let expected = render(
        &Text::default(),
        "18 30 10 10 re f 14 15 10 10 re f 18 6 10 10 re f",
    )
    .unwrap();
    assert_eq!(draw_objects(&vertical).unwrap(), expected);

    let data = build_pdf_bytes(&horizontal, "");
    let doc = Document::parse(&data).unwrap();
    let font = super::Font::load(&doc, &doc.load(5).unwrap()).unwrap();
    let first = font.outline(1).unwrap();
    let second = font.outline(2).unwrap();
    assert!(std::sync::Arc::ptr_eq(&first, &second));
    assert_eq!(font.interpretations(), 1);
    assert_eq!(font.interpret_outline(2).unwrap(), first.as_ref());
}

#[test]
fn adr0043_i1_i3_map_checks_decoded_length_and_supports_filter_chains() {
    use std::fmt::Write;

    let t = Text {
        cidfont_extra: "/CIDToGIDMap 9 0 R",
        ..Text::default()
    };
    let encoded = |bytes: &[u8]| {
        let mut hex = String::new();
        for byte in crate::png::zlib(bytes) {
            write!(hex, "{byte:02x}").unwrap();
        }
        hex.push('>');
        hex.into_bytes()
    };
    let content = "BT /F1 10 Tf 1 0 0 1 5 5 Tm <FFFF> Tj ET";
    let mut max_map = vec![0; 131_072];
    max_map[131_071] = 1;
    let expected = render(&Text::default(), "5 5 10 10 re f").unwrap();
    for (options, bytes) in [
        ("", max_map.clone()),
        ("/Filter /FlateDecode", crate::png::zlib(&max_map)),
        ("/Filter [/ASCIIHexDecode /FlateDecode]", encoded(&max_map)),
    ] {
        assert_eq!(
            draw_objects(&cid_map_objects(&t, content, options, &bytes)).unwrap(),
            expected
        );
    }

    for invalid in [vec![], vec![0, 0, 0], vec![0; 131_074]] {
        for (options, bytes) in [
            ("", invalid.clone()),
            ("/Filter /FlateDecode", crate::png::zlib(&invalid)),
            ("/Filter [/ASCIIHexDecode /FlateDecode]", encoded(&invalid)),
        ] {
            let error =
                draw_objects(&cid_map_objects(&t, "BT /F1 10 Tf ET", options, &bytes)).unwrap_err();
            assert!(error.message().contains("CIDToGIDMap"), "{error}");
        }
    }
}

#[test]
fn adr0043_i1_i3_explicit_gid_zero_and_unused_out_of_range_entries() {
    let mut glyphs = vec![Vec::new(), Vec::new()];
    glyphs[0] = simple(&[&[
        (0, 0, true),
        (1000, 0, true),
        (1000, 1000, true),
        (0, 1000, true),
    ]]);
    let t = Text {
        cidfont_extra: "/CIDToGIDMap 9 0 R",
        program: Some(font(&glyphs, false, 1000)),
        ..Text::default()
    };
    let map = [0, 0, 0, 0, 0xff, 0xff];
    let content = |cid| format!("BT /F1 10 Tf 1 0 0 1 5 5 Tm <{cid:04x}> Tj ET");
    let actual = draw_objects(&cid_map_objects(&t, &content(1), "", &map)).unwrap();
    assert_eq!(actual, render(&Text::default(), "5 5 10 10 re f").unwrap());
    let invalid_gid = draw_objects(&cid_map_objects(&t, &content(2), "", &map)).unwrap_err();
    assert!(
        invalid_gid.message().contains("glyph 65535"),
        "{invalid_gid}"
    );
    let missing = draw_objects(&cid_map_objects(&t, &content(3), "", &map)).unwrap_err();
    assert!(
        missing
            .message()
            .contains("CIDToGIDMap has no entry for CID 3"),
        "{missing}"
    );
}

#[test]
fn adr0043_i4_identity_map_and_an_omitted_map_give_the_same_image() {
    let content = "BT /F1 10 Tf 1 0 0 1 5 5 Tm <00010001> Tj ET";
    let identity = Text {
        cidfont_extra: "/W [1 [500]] /CIDToGIDMap /Identity",
        ..Text::default()
    };
    assert_eq!(
        render(&identity, content).unwrap(),
        render(&Text::default(), content).unwrap()
    );
}

#[test]
fn adr0043_a2_a_form_uses_its_local_fonts_cid_map() {
    let t = Text {
        cidfont_extra: "/CIDToGIDMap 9 0 R",
        ..Text::default()
    };
    let text = "BT /F1 10 Tf 1 0 0 1 5 5 Tm <0002> Tj ET";
    let map = [0, 0, 0, 0, 0, 1];
    let direct = cid_map_objects(&t, text, "", &map);
    let mut form = cid_map_objects(&t, "/X1 Do", "", &map);
    form[2] = b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 40 40] /Resources << /XObject << /X1 10 0 R >> >> /Contents 4 0 R >>".to_vec();
    form.push(stream(
        "/Type /XObject /Subtype /Form /BBox [0 0 40 40] /Resources << /Font << /F1 5 0 R >> >>",
        text.as_bytes(),
    ));
    assert_eq!(draw_objects(&form).unwrap(), draw_objects(&direct).unwrap());
}

fn embedded_cmap(vertical: bool, mappings: &str) -> Vec<u8> {
    test_cmap(
        "Test",
        vertical,
        "",
        &format!("2 begincodespacerange\n<00> <7F>\n<8100> <81FF>\nendcodespacerange\n{mappings}"),
    )
}

fn test_cmap(name: &str, vertical: bool, dictionary: &str, operators: &str) -> Vec<u8> {
    let mode = u8::from(vertical);
    let system = "/Registry (Adobe) /Ordering (Identity) /Supplement 0";
    let body = format!(
        "/CIDInit /ProcSet findresource begin\n12 dict begin\nbegincmap\n\
         /CIDSystemInfo 3 dict dup begin\n/Registry (Adobe) def\n\
         /Ordering (Identity) def\n/Supplement 0 def\nend def\n\
         /CMapName /{name} def\n/CMapType 1 def\n/WMode {mode} def\n\
         {operators}\nendcmap\nCMapName currentdict /CMap defineresource pop\nend\nend\n",
    );
    stream(
        &format!(
            "/Type /CMap /CMapName /{name} /CIDSystemInfo << {system} >> /WMode {mode} {dictionary}"
        ),
        body.as_bytes(),
    )
}

#[test]
fn adr0044_a1_i3_word_spacing_uses_the_original_code_in_both_writing_modes() {
    let text = Text {
        encoding: "9 0 R",
        cidfont_extra: "/W [1 [1400]] /W2 [1 [-1500 0 0]]",
        ..Text::default()
    };
    for (vertical, content, rectangles) in [
        (
            false,
            "BT /F1 10 Tf 50 Tz 4 Tw 1 0 0 1 2 2 Tm <20812020> Tj ET",
            "2 2 5 10 re f 11 2 5 10 re f 18 2 5 10 re f",
        ),
        (
            true,
            "BT /F1 10 Tf 4 Tw 1 0 0 1 2 26 Tm <20812020> Tj ET",
            "2 26 10 10 re f 2 15 10 10 re f 2 0 10 10 re f",
        ),
    ] {
        let mut objects = text_objects(&text, content);
        objects.push(embedded_cmap(
            vertical,
            "2 begincidchar\n<20> 1\n<8120> 1\nendcidchar",
        ));
        let expected = render(&Text::default(), rectangles).unwrap();
        assert_eq!(draw_objects(&objects).unwrap(), expected);
    }
}

#[test]
fn adr0044_i2_fallback_uses_the_selected_cid_and_rejects_explicit_invalid_gids() {
    let glyphs = [
        simple(&[&[
            (0, 0, true),
            (500, 0, true),
            (500, 1000, true),
            (0, 1000, true),
        ]]),
        simple(&[&[
            (0, 0, true),
            (1000, 0, true),
            (1000, 1000, true),
            (0, 1000, true),
        ]]),
    ];
    let text = Text {
        encoding: "9 0 R",
        cidfont_extra: "/CIDToGIDMap 10 0 R /W [0 [1600 1200 800]]",
        program: Some(font(&glyphs, false, 1000)),
        ..Text::default()
    };
    let test_objects = |codes| {
        let content = format!("BT /F1 10 Tf 1 0 0 1 1 1 Tm <{codes}> Tj ET");
        let mut objects = text_objects(&text, &content);
        objects.push(embedded_cmap(
            false,
            "4 begincidchar\n<21> 1\n<21> 2\n<22> 4\n<24> 3\nendcidchar\n\
             4 beginnotdefchar\n<21> 1\n<22> 0\n<22> 1\n<23> 5\nendnotdefchar",
        ));
        objects.push(stream("", &[0, 0, 0, 1, 0, 0, 0, 10]));
        objects
    };
    let expected = render(
        &Text::default(),
        "1 1 5 10 re f 9 1 10 10 re f 21 1 5 10 re f 37 1 5 10 re f",
    )
    .unwrap();
    assert_eq!(draw_objects(&test_objects("21222325")).unwrap(), expected);
    let error = draw_objects(&test_objects("24")).unwrap_err();
    assert!(error.message().contains("glyph 10"), "{error}");
}

#[test]
fn adr0044_i1_i4_a2_form_text_decodes_each_tj_string_independently() {
    let text = Text {
        encoding: "9 0 R",
        ..Text::default()
    };
    let content = "BT /F1 10 Tf 1 0 0 1 5 5 Tm [<8120> -1000 <20>] TJ ET";
    let mut form = text_objects(&text, "/X1 Do");
    form[2] = b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 40 40] /Resources << /XObject << /X1 10 0 R >> >> /Contents 4 0 R >>".to_vec();
    form.push(embedded_cmap(
        false,
        "2 begincidchar\n<20> 1\n<8120> 1\nendcidchar",
    ));
    let form_dict =
        "/Type /XObject /Subtype /Form /BBox [0 0 40 40] /Resources << /Font << /F1 5 0 R >> >>";
    form.push(stream(form_dict, content.as_bytes()));
    let expected = render(&Text::default(), "5 5 10 10 re f 20 5 10 10 re f").unwrap();
    assert_eq!(draw_objects(&form).unwrap(), expected);
    form[9] = stream(form_dict, content.replace("<8120>", "<81> <20>").as_bytes());
    let error = draw_objects(&form).unwrap_err();
    assert_eq!(error.object(), Some(10), "{error}");
    assert!(error.message().contains("incomplete CMap code"), "{error}");
}

/// Glyphs 1 and 2 differ in width so their placement and identity are visible.
fn cmap_test_font() -> Vec<u8> {
    let glyph = |width| {
        simple(&[&[
            (0, 0, true),
            (width, 0, true),
            (width, 1000, true),
            (0, 1000, true),
        ]])
    };
    font(&[Vec::new(), glyph(400), glyph(700)], false, 1000)
}

#[test]
fn adr0045_a1_i1_i2_inherited_cmaps_match_a_flat_cmap_in_page_and_form_text() {
    let text = Text {
        encoding: "9 0 R",
        cidfont_extra: "/W [1 [500 800]]",
        program: Some(cmap_test_font()),
        ..Text::default()
    };
    let content = "BT /F1 10 Tf 1 0 0 1 2 2 Tm <218120232425> Tj ET";
    let mut inherited = text_objects(&text, content);
    inherited.extend([
        test_cmap(
            "Child",
            false,
            "/UseCMap 10 0 R",
            "/Middle usecmap\n\
             2 begincidchar <21> 2 <23> 8 endcidchar\n\
             2 beginnotdefchar <8120> 2 <24> 2 endnotdefchar",
        ),
        test_cmap(
            "Middle",
            false,
            "/UseCMap 11 0 R",
            "1 begincidchar <25> 1 endcidchar",
        ),
        test_cmap(
            "Base",
            false,
            "",
            "2 begincodespacerange <00> <7f> <8100> <81ff> endcodespacerange\n\
             2 begincidchar <21> 1 <8120> 1 endcidchar\n\
             2 beginnotdefchar <23> 1 <24> 1 endnotdefchar",
        ),
    ]);
    let mut flat = text_objects(&text, content);
    flat.push(embedded_cmap(
        false,
        "4 begincidchar <21> 2 <8120> 1 <23> 8 <25> 1 endcidchar\n\
         3 beginnotdefchar <8120> 2 <23> 1 <24> 2 endnotdefchar",
    ));
    let expected = render(
        &Text::default(),
        "2 2 7 10 re f 10 2 4 10 re f 15 2 4 10 re f 20 2 7 10 re f 28 2 4 10 re f",
    )
    .unwrap();
    assert_eq!(draw_objects(&flat).unwrap(), expected);
    assert_eq!(draw_objects(&inherited).unwrap(), expected);

    for mut objects in [inherited, flat] {
        let form = objects.len() + 1;
        objects[2] = format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 40 40] \
             /Resources << /XObject << /X1 {form} 0 R >> >> /Contents 4 0 R >>"
        )
        .into_bytes();
        objects[3] = stream("", b"/X1 Do");
        objects.push(stream(
            "/Type /XObject /Subtype /Form /BBox [0 0 40 40] /Resources << /Font << /F1 5 0 R >> >>",
            content.as_bytes(),
        ));
        assert_eq!(draw_objects(&objects).unwrap(), expected);
    }
}

#[test]
fn adr0045_a1_i1_i3_an_identity_h_base_keeps_the_childs_vertical_writing_mode() {
    let text = Text {
        encoding: "9 0 R",
        cidfont_extra: "/W2 [1 [-1000 0 0 -1400 0 0]]",
        program: Some(cmap_test_font()),
        ..Text::default()
    };
    let content = "BT /F1 10 Tf 1 0 0 1 2 26 Tm <00030001> Tj ET";
    let mut inherited = text_objects(&text, content);
    inherited.push(test_cmap(
        "Child",
        true,
        "/UseCMap /Identity-H",
        "/Identity-H usecmap\n1 begincidchar <0003> 2 endcidchar",
    ));
    let mut flat = text_objects(&text, content);
    flat.push(test_cmap(
        "Flat",
        true,
        "",
        "1 begincodespacerange <0000> <ffff> endcodespacerange\n\
         2 begincidchar <0001> 1 <0003> 2 endcidchar",
    ));
    let expected = render(&Text::default(), "2 26 7 10 re f 2 12 4 10 re f").unwrap();
    assert_eq!(draw_objects(&flat).unwrap(), expected);
    assert_eq!(draw_objects(&inherited).unwrap(), expected);
}

#[test]
fn adr0046_a1_i1_i2_gbk2k_h_decodes_one_two_and_four_bytes_in_both_pdf_versions() {
    // GBK2K-H maps <20>, <8140> and <81308436> to CIDs 1, 10072 and 22354.
    for &minor in b"34" {
        let mut pdf = PREDEFINED_CMAP_PDF.to_vec();
        pdf[7] = minor;
        assert_cmap_pages(&pdf, 0, "2 2 4 10 re f 7 2 7 10 re f 15 2 2 10 re f");
    }
}

#[test]
fn adr0046_a1_i2_i3_unijis_utf16_v_uses_the_base_and_its_own_vertical_override() {
    // UniJIS-UTF16-V overrides <3001> to 7887 and inherits <0041> as 34.
    assert_cmap_pages(PREDEFINED_CMAP_PDF, 2, "2 26 7 10 re f 2 12 4 10 re f");
}

#[test]
fn adr0046_a1_i2_i3_an_embedded_child_overrides_its_named_vertical_base() {
    // The horizontal child maps <3001> to 634 and inherits <0041> as 34
    // and <3002> as 7888 through the named vertical base.
    assert_cmap_pages(
        PREDEFINED_CMAP_PDF,
        4,
        "2 2 2 10 re f 10 2 4 10 re f 15 2 7 10 re f",
    );
}

const PREDEFINED_CMAP_PDF: &[u8] = include_bytes!("../../tests/fixtures/cmap/predefined.pdf");

/// Each pair shares its font and text. The second page embeds the expected CIDs.
fn assert_cmap_pages(pdf: &[u8], page: usize, rectangles: &str) {
    let doc = Document::parse(pdf).unwrap();
    let pages = doc.pages().unwrap();
    let expected = render(&Text::default(), rectangles).unwrap();
    assert_eq!(render_page(&doc, &pages[page + 1], 72).unwrap(), expected);
    assert_eq!(render_page(&doc, &pages[page], 72).unwrap(), expected);
}

#[test]
fn metrics_find_the_first_range_of_a_cid() {
    // docs/adr/0014: sorted ranges are searched by bisection, others in
    // order; both give the first range that holds the CID, as W and W2 do.
    let v = |n: i64| vec![Fixed::from_int(n).unwrap()];
    let linear = |m: &Metrics, cid: u32| {
        m.ranges
            .iter()
            .find(|(a, b, _)| (*a..=*b).contains(&cid))
            .map(|(_, _, v)| v.clone())
    };
    let mut state = 0x0014_0002u64;
    let mut next = || {
        state ^= state >> 12;
        state ^= state << 25;
        state ^= state >> 27;
        state.wrapping_mul(0x2545_f491_4f6c_dd1d)
    };
    (0..300).for_each(|k| {
        let mut start = 0u32;
        let ranges: Vec<(u32, u32, Vec<Fixed>)> = (0..(next() % 40))
            .map(|i| {
                // Every third set overlaps or goes back.
                let (a, b) = if k % 3 == 0 && i % 7 == 3 {
                    let a = (next() % 300) as u32;
                    (a, a + (next() % 20) as u32)
                } else {
                    let a = start + (next() % 5) as u32;
                    (a, a + (next() % 4) as u32)
                };
                start = b + 1;
                (a, b, v(i as i64))
            })
            .collect();
        let m = Metrics::new(ranges);
        (0..320).for_each(|cid| {
            assert_eq!(
                m.get(cid).map(<[Fixed]>::to_vec),
                linear(&m, cid),
                "{k} {cid}"
            );
        });
    });
}

fn simple_truetype_font(gid: u8) -> Vec<u8> {
    // A (3, 1) cmap in format 0.
    let mut cmap = vec![0; 274];
    for (at, value) in [(2, 1u16), (4, 3), (6, 1), (10, 12), (14, 262)] {
        cmap[at..at + 2].copy_from_slice(&value.to_be_bytes());
    }
    cmap[18 + 0x20] = 2;
    cmap[18 + 0x41] = gid;
    cmap[18 + 0xff] = 1;
    font_with_tables(
        &[
            Vec::new(),
            simple(&[&[
                (0, 0, true),
                (1000, 0, true),
                (1000, 1000, true),
                (0, 1000, true),
            ]]),
            Vec::new(),
        ],
        false,
        1000,
        &[(b"cmap", cmap)],
    )
}

fn simple_truetype_objects(content: &str, metrics: &str, gid: u8) -> Vec<Vec<u8>> {
    let mut objects = text_objects(&Text::default(), content);
    objects[4] = format!(
        "<< /Type /Font /Subtype /TrueType /BaseFont /X /Encoding /WinAnsiEncoding \
         /FontDescriptor 7 0 R {metrics} >>"
    )
    .into_bytes();
    objects[6] =
        b"<< /Type /FontDescriptor /FontName /X /Flags 32 /FontFile2 8 0 R /MissingWidth 1200 >>"
            .to_vec();
    objects[7] = stream("", &simple_truetype_font(gid));
    objects
}

#[test]
fn adr0047_i2_a1_draws_a_simple_font_with_pdf_widths_and_spacing() {
    let widths = (0x20..=0xa0)
        .map(|code| match code {
            0x20 => "400",
            0xa0 => "600",
            _ => "1000",
        })
        .collect::<Vec<_>>()
        .join(" ");
    let metrics = format!("/FirstChar 32 /LastChar 160 /Widths [{widths}]");
    let content = "BT /F1 10 Tf 50 Tz 4 Tw 1 0 0 1 3 2 Tm <4120A0410041> Tj ET";
    let mut objects = simple_truetype_objects(content, &metrics, 1);
    let expected = render(
        &Text::default(),
        "3 2 5 10 re f 15 2 5 10 re f 26 2 5 10 re f",
    )
    .unwrap();
    assert_eq!(draw_objects(&objects).unwrap(), expected);

    objects[2] = b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 40 40] /Resources << /XObject << /Fm 9 0 R >> >> /Contents 4 0 R >>".to_vec();
    objects[3] = stream("", b"/Fm Do");
    objects.push(stream(
        "/Type /XObject /Subtype /Form /BBox [0 0 40 40] /Resources << /Font << /F1 5 0 R >> >>",
        content.as_bytes(),
    ));
    assert_eq!(draw_objects(&objects).unwrap(), expected);
}

#[test]
fn adr0047_i3_rejects_bad_width_arrays_and_out_of_range_gids() {
    let content = "BT /F1 10 Tf <41> Tj ET";
    for (metrics, diagnostic) in [
        ("/FirstChar 255 /LastChar 0 /Widths []", "FirstChar"),
        ("/FirstChar 255 /LastChar 255 /Widths []", "Widths"),
        ("/FirstChar 255 /LastChar 255 /Widths [0 1]", "Widths"),
    ] {
        let bad = simple_truetype_objects(content, metrics, 1);
        let error = draw_objects(&bad).unwrap_err();
        assert!(error.message().contains(diagnostic), "{error}");
    }
    let metrics = "/FirstChar 255 /LastChar 255 /Widths [500]";
    assert!(draw_objects(&simple_truetype_objects(content, metrics, 1)).is_ok());
    let error = draw_objects(&simple_truetype_objects(content, metrics, 3)).unwrap_err();
    assert!(error.message().contains("glyph 3"), "{error}");
}

#[test]
fn adr0047_i2_reads_the_width_at_byte_255_and_defaults_other_widths_to_zero() {
    let mut objects = simple_truetype_objects(
        "BT /F1 10 Tf 1 0 0 1 3 2 Tm <41ff41> Tj ET",
        "/FirstChar 255 /LastChar 255 /Widths [600]",
        1,
    );
    objects[6] = b"<< /Type /FontDescriptor /FontName /X /Flags 32 /FontFile2 8 0 R >>".to_vec();
    let expected = render(&Text::default(), "3 2 10 10 re f 9 2 10 10 re f").unwrap();
    assert_eq!(draw_objects(&objects).unwrap(), expected);
}

#[test]
fn adr0047_i3_requires_valid_flags() {
    for (flags, diagnostic) in [
        (-1, "invalid Flags"),
        (4_294_967_296i64, "invalid Flags"),
        (0, "exactly one of Symbolic and Nonsymbolic"),
        (36, "exactly one of Symbolic and Nonsymbolic"),
    ] {
        let mut objects = simple_truetype_objects(
            "BT /F1 10 Tf <41> Tj ET",
            "/FirstChar 65 /LastChar 65 /Widths [500]",
            1,
        );
        objects[6] =
            format!("<< /Type /FontDescriptor /FontName /X /Flags {flags} /FontFile2 8 0 R >>")
                .into_bytes();
        let error = draw_objects(&objects).unwrap_err();
        assert!(error.message().contains(diagnostic), "{error}");
    }
}

fn direct_truetype_objects(
    flags: u32,
    encoding: &str,
    content: &str,
    subtables: &[(u16, u16, u16, &[u16])],
) -> Vec<Vec<u8>> {
    let mut cmap = vec![0; 4 + 8 * subtables.len()];
    cmap[2..4].copy_from_slice(&(subtables.len() as u16).to_be_bytes());
    for (index, &(platform, encoding, first, gids)) in subtables.iter().enumerate() {
        let at = 4 + 8 * index;
        let offset = cmap.len() as u32;
        cmap[at..at + 2].copy_from_slice(&platform.to_be_bytes());
        cmap[at + 2..at + 4].copy_from_slice(&encoding.to_be_bytes());
        cmap[at + 4..at + 8].copy_from_slice(&offset.to_be_bytes());
        // Format 6 stores a contiguous character range and one glyph ID per code.
        for value in [6, 10 + 2 * gids.len() as u16, 0, first, gids.len() as u16]
            .into_iter()
            .chain(gids.iter().copied())
        {
            cmap.extend_from_slice(&value.to_be_bytes());
        }
    }

    let glyphs = [
        Vec::new(),
        simple(&[&[
            (0, 0, true),
            (400, 0, true),
            (400, 1000, true),
            (0, 1000, true),
        ]]),
        Vec::new(),
    ];
    let mut objects = text_objects(&Text::default(), content);
    objects[4] = format!(
        "<< /Type /Font /Subtype /TrueType /BaseFont /X {encoding} \
         /FontDescriptor 7 0 R /FirstChar 32 /LastChar 34 /Widths [500 700 300] >>"
    )
    .into_bytes();
    objects[6] =
        format!("<< /Type /FontDescriptor /FontName /X /Flags {flags} /FontFile2 8 0 R >>")
            .into_bytes();
    objects[7] = stream(
        "",
        &font_with_tables(&glyphs, false, 1000, &[(b"cmap", cmap)]),
    );
    objects
}

#[test]
fn adr0048_i1_i2_a1_draws_windows_symbols_without_resolving_the_pdf_encoding() {
    let expected = render(
        &Text::default(),
        "3 2 4 10 re f 10 2 4 10 re f 20 2 4 10 re f",
    )
    .unwrap();
    for encoding in ["/Encoding /WinAnsiEncoding", "/Encoding 9 0 R"] {
        let mut objects = direct_truetype_objects(
            4,
            encoding,
            "BT /F1 10 Tf 2 Tw 3 2 Td <20212221> Tj ET",
            &[(1, 0, 0x20, &[2, 2, 2]), (3, 0, 0xf120, &[1, 1, 0])],
        );
        // Resolving this Encoding would fail because the indirect object refers to itself.
        objects.push(b"9 0 R".to_vec());
        assert_eq!(draw_objects(&objects).unwrap(), expected, "{encoding}");
    }
}

#[test]
fn adr0048_i1_a1_draws_macintosh_codes_directly_when_pdf_encoding_is_omitted() {
    let objects = direct_truetype_objects(
        32,
        "",
        "BT /F1 10 Tf 3 2 Td <ff> Tj ET",
        &[(1, 0, 0xff, &[1])],
    );
    let expected = render(&Text::default(), "3 2 4 10 re f").unwrap();
    assert_eq!(draw_objects(&objects).unwrap(), expected);
}

#[test]
fn adr0048_i3_rejects_the_out_of_range_glyph_used_by_a_symbol() {
    let objects = direct_truetype_objects(
        4,
        "/Encoding /WinAnsiEncoding",
        "BT /F1 10 Tf <21> Tj ET",
        &[(3, 0, 0xf121, &[3])],
    );
    let error = draw_objects(&objects).unwrap_err();
    assert!(error.message().contains("glyph 3"), "{error}");
}

fn truetype_with_encoding(encoding: &str, content: &str) -> Vec<Vec<u8>> {
    // The (3, 1) format 4 subtable gives each test code one segment.
    let mappings = [
        (0x27u16, 1u16), // quotesingle
        (0x41, 1),       // A
        (0x42, 2),       // B
        (0xe9, 1),       // eacute
        (0x2019, 2),     // quoteright
        (0xf761, 2),     // Asmall
        (0xffff, 0),     // terminal segment
    ];
    let segments = mappings.len() as u16;
    let mut cmap = vec![0, 0, 0, 1, 0, 3, 0, 1, 0, 0, 0, 12];
    let header = [4, 16 + 8 * segments, 0, 2 * segments, 8, 2, 6];
    for word in header
        .into_iter()
        .chain(mappings.iter().map(|&(code, _)| code))
        .chain([0])
        .chain(mappings.iter().map(|&(code, _)| code))
        .chain(mappings.iter().map(|&(code, gid)| gid.wrapping_sub(code)))
        .chain(std::iter::repeat_n(0, mappings.len()))
    {
        cmap.extend_from_slice(&word.to_be_bytes());
    }
    let rectangle = |width| {
        simple(&[&[
            (0, 0, true),
            (width, 0, true),
            (width, 1000, true),
            (0, 1000, true),
        ]])
    };
    let glyphs = [Vec::new(), rectangle(400), rectangle(200)];
    let mut objects = simple_truetype_objects(content, "", 1);
    objects[4] = format!(
        "<< /Type /Font /Subtype /TrueType /BaseFont /X /Encoding {encoding} \
         /FontDescriptor 7 0 R /FirstChar 32 /LastChar 34 /Widths [400 900 0] >>"
    )
    .into_bytes();
    objects[7] = stream(
        "",
        &font_with_tables(&glyphs, false, 1000, &[(b"cmap", cmap)]),
    );
    objects
}

#[test]
fn adr0049_i1_applies_the_base_then_differences_then_standard_encoding() {
    for (encoding, text, expected) in [
        (
            "<< /BaseEncoding /WinAnsiEncoding >>",
            "E9",
            "3 2 4 10 re f",
        ),
        (
            "<< /BaseEncoding /MacRomanEncoding /Differences [] >>",
            "8E",
            "3 2 4 10 re f",
        ),
        (
            "<< /BaseEncoding /MacExpertEncoding >>",
            "6141",
            "3 2 2 10 re f 15 2 4 10 re f",
        ),
        ("/MacExpertEncoding", "6141", "3 2 2 10 re f"),
        ("<< >>", "27", "3 2 2 10 re f"),
        ("<< /Differences [65 /.notdef] >>", "4142", "15 2 2 10 re f"),
        (
            "<< /BaseEncoding /WinAnsiEncoding /Differences [65 /UnknownGlyph] >>",
            "4142",
            "15 2 2 10 re f",
        ),
        (
            "<< /Differences [255 /A 0 /B] >>",
            "FF00",
            "3 2 4 10 re f 15 2 2 10 re f",
        ),
    ] {
        let objects =
            truetype_with_encoding(encoding, &format!("BT /F1 10 Tf 3 2 Td <{text}> Tj ET"));
        assert_eq!(
            draw_objects(&objects).unwrap(),
            render(&Text::default(), expected).unwrap(),
            "{encoding}"
        );
    }
}

#[test]
fn adr0049_i2_a1_draws_differences_with_original_widths_and_tw_on_a_page_and_in_a_form() {
    let content = "BT /F1 10 Tf 2 Tw 3 2 Td <202122> Tj ET";
    let mut objects = truetype_with_encoding("9 0 R", content);
    objects.push(
        b"<< /Type /Encoding /BaseEncoding /WinAnsiEncoding /Differences [32 /A /A /B] >>".to_vec(),
    );
    let expected = render(
        &Text::default(),
        "3 2 4 10 re f 9 2 4 10 re f 18 2 2 10 re f",
    )
    .unwrap();
    assert_eq!(draw_objects(&objects).unwrap(), expected);

    objects[2] = b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 40 40] /Resources << /XObject << /Fm 10 0 R >> >> /Contents 4 0 R >>".to_vec();
    objects[3] = stream("", b"/Fm Do");
    objects.push(stream(
        "/Type /XObject /Subtype /Form /BBox [0 0 40 40] /Resources << /Font << /F1 5 0 R >> >>",
        content.as_bytes(),
    ));
    assert_eq!(draw_objects(&objects).unwrap(), expected);
}

#[test]
fn adr0049_i3_rejects_invalid_encodings_and_differences() {
    for (entries, diagnostic) in [
        ("/Type /Font", "encoding dictionary Type"),
        ("/BaseEncoding /StandardEncoding", "BaseEncoding"),
        ("/BaseEncoding 42", "BaseEncoding"),
        ("/Differences /A", "Differences"),
        ("/Differences [255 /A /B]", "Differences"),
        ("/Differences [65 /A 65 /B]", "Differences"),
        ("/Differences [-1 /A]", "Differences"),
        ("/Differences [256 /A]", "Differences"),
        ("/Differences [/A]", "Differences"),
        ("/Differences [65]", "Differences"),
        ("/Differences [65 66 /A]", "Differences"),
        ("/Differences [65 (A)]", "Differences"),
    ] {
        let objects = truetype_with_encoding(
            &format!("<< {entries} >>"),
            "BT /F1 10 Tf 3 2 Td <41> Tj ET",
        );
        let error = draw_objects(&objects).unwrap_err();
        assert!(error.message().contains(diagnostic), "{entries}: {error}");
    }
}

#[test]
fn adr0049_i4_ignores_invalid_differences_for_symbolic_fonts() {
    let objects = direct_truetype_objects(
        4,
        "/Encoding << /Differences [255 /A /B] >>",
        "BT /F1 10 Tf 3 2 Td <21> Tj ET",
        &[(3, 0, 0xf121, &[1])],
    );
    let expected = render(&Text::default(), "3 2 4 10 re f").unwrap();
    assert_eq!(draw_objects(&objects).unwrap(), expected);
}

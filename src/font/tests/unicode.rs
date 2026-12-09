//! The fonts that a PDF does not embed, drawn by the Unicode strings of
//! their codes, and the shaping of Devanagari, Bengali and Arabic
//! (docs/adr/0077).

use super::{draw_objects, stream};
use crate::font::shape::{self, Context, Script};
use crate::font::substitute::{self, FaceChoice, glyph_of};
use crate::render::drawn::{self, Drawn};

/// The Noto files of the shaped scripts, in the order of
/// `substitute::SHAPED_FILES`.
const DEVANAGARI: usize = 0;
const BENGALI: usize = 2;
const ARABIC: usize = 4;

/// The glyph of a name in a Noto file of a shaped script.
fn named(file: usize, name: &str) -> u16 {
    let face = FaceChoice::Shaped(file).face().unwrap();
    let mut names = [b".notdef".as_slice(); 256];
    names[1] = name.as_bytes();
    let gid = face.font().unwrap().simple_gids_with_names(&names).unwrap()[1];
    assert_ne!(gid, 0, "{name}");
    gid
}

fn names(file: usize, names: &[&str]) -> Vec<u16> {
    names.iter().map(|&name| named(file, name)).collect()
}

/// The glyph of a character in a Liberation file.
fn liberation_glyph(file: &str, c: u32) -> u16 {
    let index = substitute::SIMPLE_FILES
        .iter()
        .position(|&f| f == file)
        .unwrap();
    let choice = substitute::choose_simple_index(index);
    FaceChoice::Simple(choice).face().unwrap().glyph(c)
}

/// The UTF-16BE hexadecimal digits of a string.
fn utf16(text: &[u32]) -> String {
    text.iter()
        .flat_map(|&c| {
            let mut units = [0u16; 2];
            char::from_u32(c)
                .map(|c| c.encode_utf16(&mut units).to_vec())
                .unwrap_or_else(|| vec![c as u16])
        })
        .map(|u| format!("{u:04X}"))
        .collect()
}

/// A ToUnicode CMap of two-byte codes from CID 1, of the strings.
fn to_unicode(strings: &[&[u32]]) -> Vec<u8> {
    let entries: String = strings
        .iter()
        .enumerate()
        .map(|(k, s)| format!("<{:04X}> <{}>\n", k + 1, utf16(s)))
        .collect();
    let cmap = format!(
        "/CIDInit /ProcSet findresource begin 12 dict begin begincmap\n\
         1 begincodespacerange <0000> <FFFF> endcodespacerange\n\
         {} beginbfchar\n{entries}endbfchar\nendcmap end end",
        strings.len()
    );
    stream("", cmap.as_bytes())
}

/// A page with a Type0 font of `Identity-H` and a CIDFont of the
/// `Identity` ordering that is not embedded, with a ToUnicode of the
/// strings if any; `lang` is `Lang` of the font descriptor.
fn type0(strings: Option<&[&[u32]]>, lang: Option<&str>, content: &str) -> Vec<Vec<u8>> {
    let map = if strings.is_some() {
        " /ToUnicode 8 0 R"
    } else {
        ""
    };
    let lang = lang.map_or(String::new(), |l| format!(" /Lang ({l})"));
    let mut objects = vec![
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 40] /Resources << /Font << /F1 5 0 R >> >> /Contents 4 0 R >>".to_vec(),
        stream("", content.as_bytes()),
        format!("<< /Type /Font /Subtype /Type0 /BaseFont /Foo /Encoding /Identity-H /DescendantFonts [6 0 R]{map} >>").into_bytes(),
        b"<< /Type /Font /Subtype /CIDFontType2 /BaseFont /Foo /CIDSystemInfo << /Registry (Adobe) /Ordering (Identity) /Supplement 0 >> /FontDescriptor 7 0 R /DW 500 >>".to_vec(),
        format!("<< /Type /FontDescriptor /FontName /Foo /Flags 32{lang} >>").into_bytes(),
    ];
    if let Some(strings) = strings {
        objects.push(to_unicode(strings));
    }
    objects
}

/// The glyphs drawn by Unicode on the page.
fn drawn_of(objects: &[Vec<u8>]) -> Vec<Drawn> {
    drawn::take();
    draw_objects(objects).unwrap();
    drawn::take()
}

fn gids(drawn: &[Drawn]) -> Vec<u16> {
    drawn.iter().map(|d| d.gid).collect()
}

fn warnings(drawn: &[Drawn]) -> Vec<String> {
    let mut w: Vec<String> = drawn.iter().map(|d| d.warning.clone()).collect();
    w.dedup();
    w
}

/// The glyphs of a text shaped alone.
fn alone(script: Script, file: usize, text: &[u32]) -> Vec<u16> {
    let face = FaceChoice::Shaped(file).face().unwrap();
    shape::shape(face, text, (0, 0), script, Context::default())
        .unwrap()
        .iter()
        .map(|g| g.gid)
        .collect()
}

const BEH: u32 = 0x628;

#[test]
fn adr0077_i2_i3_identity_h_with_to_unicode_draws_latin_with_liberation_sans() {
    let d = drawn_of(&type0(
        Some(&[&[0x41]]),
        None,
        "BT /F1 20 Tf 2 10 Td <0001> Tj ET",
    ));
    assert_eq!(
        gids(&d),
        [liberation_glyph("LiberationSans-Regular.ttf", 0x41)]
    );
    assert_eq!(
        warnings(&d),
        ["substituted LiberationSans-Regular.ttf for Foo"]
    );
}

#[test]
fn adr0077_i3_han_by_lang() {
    for (lang, font) in [
        (None, "NotoSansCJKjp-Regular"),
        (Some("zh-Hans"), "NotoSansCJKsc-Regular"),
    ] {
        let d = drawn_of(&type0(
            Some(&[&[0x4E00]]),
            lang,
            "BT /F1 20 Tf 2 10 Td <0001> Tj ET",
        ));
        assert_eq!(gids(&d), [glyph_of(font, 0x4E00).unwrap()], "{lang:?}");
        assert_eq!(warnings(&d), [format!("substituted {font} for Foo")]);
    }
}

#[test]
fn adr0077_i3_the_region_of_lang() {
    for (lang, region) in [
        (Some("zh-Hant-HK"), 4),
        (Some("ZH-tw"), 3),
        (Some("en"), 0),
        (Some("zh-Hans"), 2),
        (Some("zh-MO"), 4),
        (Some("zh"), 2),
        (Some("ja-JP"), 0),
        (Some("ko"), 1),
        (Some("zh-hant"), 3),
        (None, 0),
    ] {
        assert_eq!(
            substitute::region_of_lang(lang.map(str::as_bytes)),
            region,
            "{lang:?}"
        );
    }
}

#[test]
fn adr0077_i3_the_catalog_lang_chooses_the_region() {
    let mut objects = type0(
        Some(&[&[0x4E00]]),
        None,
        "BT /F1 20 Tf 2 10 Td <0001> Tj ET",
    );
    objects[0] = b"<< /Type /Catalog /Pages 2 0 R /Lang (ko-KR) >>".to_vec();
    let d = drawn_of(&objects);
    assert_eq!(warnings(&d), ["substituted NotoSansCJKkr-Regular for Foo"]);
}

/// A page of a simple font that is not embedded, `Foo`, with the
/// encoding `encoding` and the descriptor entries `descriptor`, and a
/// ToUnicode of one-byte codes if any.
fn simple(
    encoding: &str,
    descriptor: &str,
    to_unicode: Option<&str>,
    content: &str,
) -> Vec<Vec<u8>> {
    let map = if to_unicode.is_some() {
        " /ToUnicode 7 0 R"
    } else {
        ""
    };
    let mut objects = vec![
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 40] /Resources << /Font << /F1 5 0 R >> >> /Contents 4 0 R >>".to_vec(),
        stream("", content.as_bytes()),
        format!("<< /Type /Font /Subtype /Type1 /BaseFont /Foo /FirstChar 65 /LastChar 65 /Widths [500] /Encoding {encoding} /FontDescriptor 6 0 R{map} >>").into_bytes(),
        format!("<< /Type /FontDescriptor /FontName /Foo /Flags 32 {descriptor} >>").into_bytes(),
    ];
    if let Some(entries) = to_unicode {
        objects.push(stream(
            "",
            format!(
                "1 begincodespacerange <00> <FF> endcodespacerange 1 beginbfchar {entries} endbfchar"
            )
            .as_bytes(),
        ));
    }
    objects
}

#[test]
fn adr0077_i2_i3_a_glyph_name_uni0915_draws_ka_deva() {
    let d = drawn_of(&simple(
        "<< /Differences [65 /uni0915] >>",
        "",
        None,
        "BT /F1 20 Tf 2 10 Td (A) Tj ET",
    ));
    assert_eq!(gids(&d), names(DEVANAGARI, &["ka-deva"]));
    assert_eq!(
        warnings(&d),
        ["substituted NotoSansDevanagari-Regular.ttf for Foo"]
    );
}

#[test]
fn adr0077_i2_a_glyph_name_u1f600_advances_only() {
    let objects = simple(
        "<< /Differences [65 /u1F600] >>",
        "",
        None,
        "BT /F1 20 Tf 2 10 Td (AA) Tj ET",
    );
    assert!(drawn_of(&objects).is_empty());
    let canvas = draw_objects(&objects).unwrap();
    assert!(canvas.pixels.iter().all(|&v| v == 255));
}

#[test]
fn adr0077_i3_a_simple_italic_font_with_to_unicode_draws_liberation_italic() {
    let d = drawn_of(&simple(
        "<< /Differences [65 /foo] >>",
        "/ItalicAngle -12",
        Some("<41> <0041>"),
        "BT /F1 20 Tf 2 10 Td (A) Tj ET",
    ));
    assert_eq!(
        gids(&d),
        [liberation_glyph("LiberationSans-Italic.ttf", 0x41)]
    );
    assert_eq!(
        warnings(&d),
        ["substituted LiberationSans-Italic.ttf for Foo"]
    );
}

#[test]
fn adr0077_i4_three_adjacent_behs_are_init_medi_fina_from_the_right() {
    let d = drawn_of(&type0(
        Some(&[&[BEH]]),
        None,
        "BT /F1 10 Tf 2 10 Td <000100010001> Tj ET",
    ));
    // Drawn left to right: the last in logical order first, each BEH
    // with its dot.
    let expected = names(
        ARABIC,
        &[
            "uni066E.fina",
            "dotbelowar",
            "uni066E.medi",
            "dotbelowar",
            "uni066E.init",
            "dotbelowar",
        ],
    );
    assert_eq!(gids(&d), expected);
    assert_eq!(
        warnings(&d),
        ["substituted NotoNaskhArabic-Regular.ttf for Foo"]
    );
}

#[test]
fn adr0077_i5_two_behs_join_within_a_tenth_of_the_size() {
    let isol = alone(Script::Arabic, ARABIC, &[BEH]);
    let two = |adjustment: &str| {
        gids(&drawn_of(&type0(
            Some(&[&[BEH]]),
            None,
            &format!("BT /F1 10 Tf 2 10 Td [<0001> {adjustment} <0001>] TJ ET"),
        )))
    };
    // 1/10 of the size is 1 pixel at 72 dpi.
    let joined = two("-100");
    assert!(joined.contains(&named(ARABIC, "uni066E.init")));
    assert!(joined.contains(&named(ARABIC, "uni066E.fina")));
    // 1/64 pixel more does not join.
    let apart = two("-101.5625");
    assert_eq!(apart, [isol.clone(), isol].concat());
}

#[test]
fn adr0077_i5_a_space_between_behs_breaks_the_join() {
    let isol = alone(Script::Arabic, ARABIC, &[BEH]);
    let d = drawn_of(&type0(
        Some(&[&[BEH], &[0x20]]),
        None,
        "BT /F1 10 Tf 2 10 Td <000100020001> Tj ET",
    ));
    let space = liberation_glyph("LiberationSans-Regular.ttf", 0x20);
    assert_eq!(gids(&d), [isol.clone(), vec![space], isol].concat());
}

#[test]
fn adr0077_i6_a_presentation_form_is_drawn_by_cmap() {
    let d = drawn_of(&type0(
        Some(&[&[0xFE91]]),
        None,
        "BT /F1 10 Tf 2 10 Td <00010001> Tj ET",
    ));
    let form = named(ARABIC, "uniFE91");
    assert_eq!(gids(&d), [form, form]);
}

#[test]
fn adr0077_i10_lam_alef_of_one_glyph_is_the_rlig_ligature() {
    let d = drawn_of(&type0(
        Some(&[&[0x644, 0x627]]),
        None,
        "BT /F1 10 Tf 2 10 Td <0001> Tj ET",
    ));
    let mut got = gids(&d);
    got.sort_unstable();
    let mut expected = names(ARABIC, &["uni0644.init.rlig", "uni0627.fina.rlig"]);
    expected.sort_unstable();
    assert_eq!(got, expected);
}

/// The glyphs drawn for the second string... of the codes of `content`.
fn indic(strings: &[&[u32]], content: &str) -> Vec<u16> {
    gids(&drawn_of(&type0(
        Some(strings),
        None,
        &format!("BT /F1 10 Tf 2 10 Td <{content}> Tj ET"),
    )))
}

#[test]
fn adr0077_i7_a_virama_before_a_consonant_is_a_half_form() {
    let got = indic(&[&[0x915, 0x94D], &[0x937]], "00010002");
    assert_eq!(got[0], named(DEVANAGARI, "k-deva"));
    assert_eq!(got.len(), 2);
    let got = indic(&[&[0x915, 0x94D], &[0x20]], "00010002");
    assert_eq!(got[..2], names(DEVANAGARI, &["ka-deva", "halant-deva"])[..]);
}

#[test]
fn adr0077_i8_ra_virama_is_a_reph_only_after_a_consonant() {
    let got = indic(&[&[0x915], &[0x930, 0x94D]], "00010002");
    assert_eq!(got, names(DEVANAGARI, &["ka-deva", "reph-deva"]));
    let got = indic(&[&[0x930, 0x94D]], "0001");
    assert_eq!(got, names(DEVANAGARI, &["ra-deva", "halant-deva"]));
    // Not before a consonant.
    let got = indic(&[&[0x915], &[0x930, 0x94D], &[0x915]], "000100020003");
    assert!(!got.contains(&named(DEVANAGARI, "reph-deva")));
}

#[test]
fn adr0077_i9_a_dependent_sign_is_shaped_after_a_dotted_circle() {
    assert_eq!(
        indic(&[&[0x93F]], "0001"),
        names(DEVANAGARI, &["iMatra-deva"])
    );
    assert_eq!(
        indic(&[&[0x94D, 0x930]], "0001"),
        names(DEVANAGARI, &["rakar-deva"])
    );
}

#[test]
fn adr0077_i10_whole_syllables() {
    assert_eq!(
        indic(&[&[0x915, 0x94D, 0x937]], "0001"),
        names(DEVANAGARI, &["k_ssa-deva"])
    );
    assert_eq!(
        indic(&[&[0x995, 0x9CB]], "0001"),
        names(BENGALI, &["eMatra-beng.init", "ka-beng", "aaMatra-beng"])
    );
}

#[test]
fn adr0077_i11_the_glyphs_are_placed_from_the_origin_and_advance_by_the_width() {
    let objects = type0(
        Some(&[&[0x995, 0x9CB], &[0x41]]),
        None,
        "BT /F1 10 Tf 2 10 Td <00010002> Tj ET",
    );
    let d = drawn_of(&objects);
    assert_eq!(d.len(), 4);
    // The origin is 2 points from the left; the width is 500/1000 em.
    let left = d[..3].iter().map(|g| g.x).min().unwrap();
    assert_eq!(left, 2 * 64);
    assert_eq!(d[3].x, (2 * 64) + 5 * 64);
    assert_eq!(
        d[3].warning,
        "substituted LiberationSans-Regular.ttf for Foo"
    );
}

#[test]
fn adr0077_i12_a_type0_without_to_unicode_is_not_drawn() {
    let error = draw_objects(&type0(None, None, "BT /F1 10 Tf 2 10 Td <0001> Tj ET")).unwrap_err();
    assert!(
        error.message().contains("font program not embedded"),
        "{error}"
    );
}

#[test]
fn adr0077_i13_at_most_65536_characters_in_a_text_object() {
    let content = |count: usize| {
        let spaces = "0002".repeat(count - 1);
        format!("BT /F1 1 Tf 0 10 Td <0001{spaces}> Tj ET")
    };
    let objects = |count| type0(Some(&[&[BEH], &[0x20]]), None, &content(count));
    assert!(draw_objects(&objects(65_536)).is_ok());
    let error = draw_objects(&objects(65_537)).unwrap_err();
    assert!(
        error
            .message()
            .contains("too many characters in a text object"),
        "{error}"
    );
}

#[test]
fn adr0077_i13_at_most_64_glyphs_of_a_string() {
    let draw = |count: usize| {
        let text = vec![0x915; count];
        draw_objects(&type0(
            Some(&[&text]),
            None,
            "BT /F1 1 Tf 2 10 Td <0001> Tj ET",
        ))
    };
    assert!(draw(64).is_ok());
    let error = draw(65).unwrap_err();
    assert!(
        error.message().contains("too much shaping for a glyph"),
        "{error}"
    );
}

#[test]
fn adr0077_i13_at_most_4096_lookups_of_a_string() {
    assert_eq!(shape::MAX_LOOKUPS, 4096);
    let face = FaceChoice::Shaped(BENGALI).face().unwrap();
    let text: Vec<u32> = "রবীন্দ্রনাথ কো ক্ষ".chars().map(u32::from).collect();
    let shaped = |limit| {
        shape::shape_with_limit(
            face,
            &text,
            (0, 0),
            Script::Bengali,
            Context::default(),
            limit,
        )
    };
    // The lookups that the string needs: as many draw it, one less
    // does not.
    let needed = (0..4096).find(|&limit| shaped(limit).is_ok()).unwrap();
    assert!(needed > 1);
    let error = shaped(needed - 1).unwrap_err();
    assert_eq!(error.message(), "too much shaping for a glyph");
}

#[test]
fn adr0077_i14_long_and_broken_values_are_dropped() {
    let draw = |value: Vec<u32>| {
        drawn_of(&type0(
            Some(&[&value]),
            None,
            "BT /F1 10 Tf 2 10 Td <0001> Tj ET",
        ))
    };
    // 256 units are 512 bytes.
    assert_eq!(
        gids(&draw(vec![0x41; 256])),
        [liberation_glyph("LiberationSans-Regular.ttf", 0x41)]
    );
    assert!(draw(vec![0x41; 257]).is_empty());
    assert!(draw(vec![0xD800]).is_empty());
}

#[test]
fn adr0077_i3_ideographic_comma_is_drawn_with_noto_cjk() {
    let d = drawn_of(&type0(
        Some(&[&[0x3001]]),
        None,
        "BT /F1 10 Tf 2 10 Td <0001> Tj ET",
    ));
    assert_eq!(
        gids(&d),
        [glyph_of("NotoSansCJKjp-Regular", 0x3001).unwrap()]
    );
}

#[test]
fn adr0077_i3_i4_tatweel_between_behs_joins_them() {
    let d = drawn_of(&type0(
        Some(&[&[BEH], &[0x640]]),
        None,
        "BT /F1 10 Tf 2 10 Td <000100020001> Tj ET",
    ));
    let got = gids(&d);
    assert!(got.contains(&named(ARABIC, "uni066E.fina")));
    assert!(got.contains(&named(ARABIC, "uni066E.init")));
    assert!(got.contains(&alone(Script::Arabic, ARABIC, &[0x640])[0]));
    assert_eq!(
        warnings(&d),
        ["substituted NotoNaskhArabic-Regular.ttf for Foo"]
    );
}

#[test]
fn adr0077_i3_danda_after_bengali_is_bengali() {
    let d = drawn_of(&type0(
        Some(&[&[0x995], &[0x964]]),
        None,
        "BT /F1 10 Tf 2 10 Td <00010002> Tj ET",
    ));
    assert_eq!(
        warnings(&d),
        ["substituted NotoSansBengali-Regular.ttf for Foo"]
    );
    assert_eq!(
        d[1].gid,
        FaceChoice::Shaped(BENGALI).face().unwrap().glyph(0x964)
    );
}

#[test]
fn adr0077_i3_bold_by_the_name() {
    let mut objects = type0(Some(&[&[0x915]]), None, "BT /F1 10 Tf 2 10 Td <0001> Tj ET");
    for k in [4, 5, 6] {
        objects[k] = String::from_utf8(objects[k].clone())
            .unwrap()
            .replace("/Foo", "/Foo-Bold")
            .into_bytes();
    }
    let d = drawn_of(&objects);
    assert_eq!(
        warnings(&d),
        ["substituted NotoSansDevanagari-Bold.ttf for Foo-Bold"]
    );
}

#[test]
fn adr0077_a3_the_licenses_of_the_noto_fonts_are_in_the_repository_and_the_readme() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let read = |path: &str| std::fs::read_to_string(root.join(path)).unwrap();
    let license = read("fonts/noto/LICENSE");
    assert!(license.contains("SIL OPEN FONT LICENSE Version 1.1"));
    for project in ["devanagari", "bengali", "arabic"] {
        assert!(
            license.contains("The Noto Project Authors (https://")
                && license.contains(&format!("/notofonts/{project})")),
            "{project}"
        );
    }
    for readme in ["README.md", "README.ja.md"] {
        let text = read(readme);
        for needle in [
            "fonts/noto/LICENSE",
            "Noto Sans Devanagari",
            "Noto Sans Bengali",
            "Noto Naskh Arabic",
        ] {
            assert!(text.contains(needle), "{readme}: {needle}");
        }
    }
    assert!(read("NOTICE").contains("fonts/noto/LICENSE"));
    for file in substitute::SHAPED_FILES {
        assert!(root.join("fonts/noto").join(file).exists(), "{file}");
    }
}

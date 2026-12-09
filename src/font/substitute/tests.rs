//! The choice of the bundled substitutes (docs/adr/0067).

use super::*;
use crate::fixed::Fixed;

fn descriptor(flags: u32, weight: Option<i64>, italic_angle: i64) -> Descriptor {
    Descriptor {
        flags,
        weight: weight.map(|w| Fixed::from_int(w).unwrap()),
        italic_angle: Fixed::from_int(italic_angle).unwrap(),
    }
}

const FIXED_PITCH: u32 = 1;
const SERIF: u32 = 2;
const NONSYMBOLIC: u32 = 32;
const ITALIC: u32 = 64;

#[test]
fn adr0067_i2_the_name_and_the_flags_choose_the_substitute() {
    for (name, flags, weight, angle, expected) in [
        (&b"Helvetica"[..], 0, None, 0, "LiberationSans-Regular.ttf"),
        (
            b"Times-BoldItalic",
            0,
            None,
            0,
            "LiberationSerif-BoldItalic.ttf",
        ),
        (b"Arial,Bold", 0, None, 0, "LiberationSans-Bold.ttf"),
        (
            b"Unknown",
            FIXED_PITCH,
            None,
            0,
            "LiberationMono-Regular.ttf",
        ),
        (b"Unknown", SERIF, None, 0, "LiberationSerif-Regular.ttf"),
        (
            b"Unknown",
            NONSYMBOLIC,
            None,
            0,
            "LiberationSans-Regular.ttf",
        ),
        (
            b"Unknown",
            FIXED_PITCH | SERIF,
            None,
            0,
            "LiberationMono-Regular.ttf",
        ),
        (
            b"ABCDEF+Times-Roman",
            0,
            None,
            0,
            "LiberationSerif-Regular.ttf",
        ),
        (
            b"ABCDEF+Courier",
            SERIF,
            None,
            0,
            "LiberationMono-Regular.ttf",
        ),
        (
            b"TimesNewRomanPSMT",
            0,
            None,
            0,
            "LiberationSerif-Regular.ttf",
        ),
        (
            b"TimesNewRomanPS-BoldMT",
            0,
            None,
            0,
            "LiberationSerif-Bold.ttf",
        ),
        (
            b"TimesNewRoman,BoldItalic",
            0,
            None,
            0,
            "LiberationSerif-BoldItalic.ttf",
        ),
        (
            b"Times",
            FIXED_PITCH,
            None,
            0,
            "LiberationSerif-Regular.ttf",
        ),
        (b"ArialMT", SERIF, None, 0, "LiberationSans-Regular.ttf"),
        (b"CourierNewPSMT", 0, None, 0, "LiberationMono-Regular.ttf"),
        (
            b"CourierNewPS-ItalicMT",
            0,
            None,
            0,
            "LiberationMono-Italic.ttf",
        ),
        (b"CourierNew", 0, None, 0, "LiberationMono-Regular.ttf"),
        (b"Courier-Oblique", 0, None, 0, "LiberationMono-Italic.ttf"),
        (
            b"Helvetica-BoldOblique",
            0,
            None,
            0,
            "LiberationSans-BoldItalic.ttf",
        ),
        (b"Unknown", 0, Some(599), 0, "LiberationSans-Regular.ttf"),
        (b"Unknown", 0, Some(600), 0, "LiberationSans-Bold.ttf"),
        (b"Unknown", 0, None, -12, "LiberationSans-Italic.ttf"),
        (b"Unknown", ITALIC, None, 0, "LiberationSans-Italic.ttf"),
        (
            b"Unknown",
            SERIF | ITALIC,
            Some(700),
            0,
            "LiberationSerif-BoldItalic.ttf",
        ),
        // The table is matched exactly, and its case is kept.
        (b"helvetica", SERIF, None, 0, "LiberationSerif-Regular.ttf"),
        (b"Times New Roman", 0, None, 0, "LiberationSans-Regular.ttf"),
    ] {
        let chosen = choose_simple(name, &descriptor(flags, weight, angle));
        assert_eq!(
            chosen.file_name(),
            expected,
            "{}",
            String::from_utf8_lossy(name)
        );
    }
}

#[test]
fn adr0067_i2_the_same_input_chooses_the_same_substitute() {
    let d = descriptor(SERIF, Some(700), -10);
    let first = choose_simple(b"Foo-Bar", &d);
    assert!((0..10).all(|_| choose_simple(b"Foo-Bar", &d) == first));
}

/// The CJK substitute of a CIDFont of `ordering` and of the CMap `cmap`.
fn cjk(ordering: &[u8], cmap: &[u8], name: &[u8], flags: u32, weight: Option<i64>) -> String {
    choose_cjk(ordering, Some(cmap), name, &descriptor(flags, weight, 0))
        .map(CjkChoice::postscript_name)
        .unwrap_or_default()
}

#[test]
fn adr0067_i11_the_ordering_the_cmap_the_name_and_the_flags_choose_the_cjk_substitute() {
    let japan = b"Japan1".as_slice();
    for (ordering, cmap, name, flags, weight, expected) in [
        (
            japan,
            &b"90ms-RKSJ-H"[..],
            &b"Ryumin-Light"[..],
            0,
            None,
            "NotoSerifCJKjp-Regular",
        ),
        (
            japan,
            b"UniJIS-UCS2-H",
            b"GothicBBB-Medium",
            0,
            None,
            "NotoSansCJKjp-Regular",
        ),
        (
            japan,
            b"90ms-RKSJ-H",
            b"MS-Gothic,Bold",
            0,
            None,
            "NotoSansCJKjp-Bold",
        ),
        (
            japan,
            b"Identity-H",
            b"HeiseiKakuGo-W5",
            0,
            None,
            "NotoSansCJKjp-Regular",
        ),
        (
            japan,
            b"Identity-H",
            b"HeiseiKakuGo-W6",
            0,
            None,
            "NotoSansCJKjp-Bold",
        ),
        // HeiseiMin holds no word of the table; the flags choose.
        (
            japan,
            b"Identity-H",
            b"HeiseiMin-W3",
            SERIF,
            None,
            "NotoSerifCJKjp-Regular",
        ),
        (
            japan,
            b"Identity-H",
            b"HeiseiMin-W12",
            0,
            None,
            "NotoSansCJKjp-Bold",
        ),
        (
            japan,
            b"Identity-H",
            b"Foo-W",
            0,
            None,
            "NotoSansCJKjp-Regular",
        ),
        (
            japan,
            b"Identity-H",
            b"Foo",
            0,
            Some(599),
            "NotoSansCJKjp-Regular",
        ),
        (
            japan,
            b"Identity-H",
            b"Foo",
            0,
            Some(600),
            "NotoSansCJKjp-Bold",
        ),
        (
            japan,
            b"Identity-H",
            b"\x82\x6c\x82\x72 \x96\xbe\x92\xa9",
            0,
            None,
            "NotoSerifCJKjp-Regular",
        ),
        (
            japan,
            b"Identity-H",
            "ＭＳ 明朝".as_bytes(),
            0,
            None,
            "NotoSerifCJKjp-Regular",
        ),
        (
            japan,
            b"Identity-H",
            b"\xfe\xff\x66\x0e\x67\x1d",
            0,
            None,
            "NotoSerifCJKjp-Regular",
        ),
        (
            japan,
            b"Identity-H",
            "ＭＳ ゴシック".as_bytes(),
            SERIF,
            None,
            "NotoSansCJKjp-Regular",
        ),
        (
            japan,
            b"Identity-H",
            b"Foo",
            SERIF,
            None,
            "NotoSerifCJKjp-Regular",
        ),
        (
            japan,
            b"Identity-H",
            b"Foo",
            0,
            None,
            "NotoSansCJKjp-Regular",
        ),
        (
            japan,
            b"Identity-H",
            b"KozGoPr6N-Regular",
            FIXED_PITCH,
            None,
            "NotoSansMonoCJKjp-Regular",
        ),
        (
            japan,
            b"Identity-H",
            b"Ryumin-Light",
            FIXED_PITCH,
            None,
            "NotoSerifCJKjp-Regular",
        ),
        (
            japan,
            b"Identity-H",
            b"SourceHanMono-Bold",
            0,
            None,
            "NotoSansMonoCJKjp-Bold",
        ),
        (
            japan,
            b"Identity-H",
            b"ABCDEF+Ryumin-Light",
            0,
            None,
            "NotoSerifCJKjp-Regular",
        ),
        (
            b"GB1",
            b"UniGB-UCS2-H",
            b"STSong-Light",
            0,
            None,
            "NotoSerifCJKsc-Regular",
        ),
        (
            b"GB1",
            b"UniGB-UCS2-H",
            b"STHeiti-Regular",
            SERIF,
            None,
            "NotoSansCJKsc-Regular",
        ),
        (
            b"GB1",
            b"GBK-EUC-H",
            b"\xcb\xce\xcc\xe5",
            0,
            None,
            "NotoSerifCJKsc-Regular",
        ),
        (
            b"CNS1",
            b"UniCNS-UCS2-H",
            b"MSung-Light",
            0,
            None,
            "NotoSerifCJKtc-Regular",
        ),
        (
            b"CNS1",
            b"HKscs-B5-H",
            b"MSung-Light",
            0,
            None,
            "NotoSerifCJKhk-Regular",
        ),
        (
            b"CNS1",
            b"ETen-B5-H",
            b"\xb2\xd3\xa9\xfa\xc5\xe9",
            0,
            None,
            "NotoSerifCJKtc-Regular",
        ),
        (
            b"CNS1",
            b"ETen-B5-H",
            b"MHei-Medium",
            SERIF,
            None,
            "NotoSansCJKtc-Regular",
        ),
        (
            b"Korea1",
            b"UniKS-UCS2-H",
            b"HYGoThic-Medium",
            0,
            None,
            "NotoSansCJKkr-Regular",
        ),
        // The words are matched with their case: MyeongJo is not Myeongjo,
        // and the flags of the font descriptor choose.
        (
            b"Korea1",
            b"UniKS-UCS2-H",
            b"HYSMyeongJo-Medium",
            SERIF,
            None,
            "NotoSerifCJKkr-Regular",
        ),
        (
            b"Korea1",
            b"UniKS-UCS2-H",
            b"HYSMyeongJo-Medium",
            0,
            None,
            "NotoSansCJKkr-Regular",
        ),
        (
            b"Korea1",
            b"UniKS-UCS2-H",
            b"Batang",
            0,
            None,
            "NotoSerifCJKkr-Regular",
        ),
        (
            b"Korea1",
            b"KSCms-UHC-H",
            b"\xb5\xb8\xbf\xf2",
            SERIF,
            None,
            "NotoSansCJKkr-Regular",
        ),
        (
            b"Korea1",
            b"KSCms-UHC-H",
            b"\xb9\xd9\xc5\xc1",
            0,
            None,
            "NotoSerifCJKkr-Regular",
        ),
        (
            b"Korea1",
            b"UniKS-UCS2-H",
            "굴림".as_bytes(),
            SERIF,
            None,
            "NotoSansCJKkr-Regular",
        ),
    ] {
        assert_eq!(
            cjk(ordering, cmap, name, flags, weight),
            expected,
            "{} {}",
            String::from_utf8_lossy(ordering),
            String::from_utf8_lossy(name)
        );
    }
}

#[test]
fn adr0067_i11_other_orderings_have_no_cjk_substitute() {
    for ordering in [&b"Identity"[..], b"UCS", b"Japan2", b""] {
        assert!(choose_cjk(ordering, None, b"Ryumin-Light", &descriptor(0, None, 0)).is_none());
    }
}

#[test]
fn adr0067_i11_a_word_of_another_region_does_not_choose_the_style() {
    // 明 in Big5 is not a word of jp; Shift_JIS 明朝 is not a word of tc.
    assert_eq!(
        cjk(b"Japan1", b"H", b"\xa9\xfa", SERIF, None),
        "NotoSerifCJKjp-Regular"
    );
    assert_eq!(
        cjk(b"Japan1", b"H", b"\xa9\xfa", 0, None),
        "NotoSansCJKjp-Regular"
    );
}

#[test]
fn adr0067_a2_the_licenses_of_the_bundled_fonts_are_in_the_repository_and_the_readme() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let read = |path: &str| std::fs::read_to_string(root.join(path)).unwrap();
    for dir in ["fonts/liberation", "fonts/noto-cjk"] {
        let license = read(&format!("{dir}/LICENSE"));
        assert!(
            license.contains("SIL OPEN FONT LICENSE Version 1.1"),
            "{dir}"
        );
        assert!(license.contains("Copyright"), "{dir}");
    }
    assert!(read("fonts/liberation/LICENSE").contains("Red Hat"));
    assert!(read("fonts/noto-cjk/LICENSE").contains("Adobe"));
    for readme in ["README.md", "README.ja.md"] {
        let text = read(readme);
        for needle in [
            "fonts/liberation/LICENSE",
            "fonts/noto-cjk/LICENSE",
            "SIL Open Font License",
        ] {
            assert!(text.contains(needle), "{readme}: {needle}");
        }
    }
    let notice = read("NOTICE");
    assert!(notice.contains("fonts/liberation") && notice.contains("fonts/noto-cjk"));
    for file in SIMPLE_FILES {
        assert!(root.join("fonts/liberation").join(file).exists(), "{file}");
    }
}

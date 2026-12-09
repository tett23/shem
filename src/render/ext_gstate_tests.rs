//! The graphics state dictionaries of `gs` and the rendering intent of
//! `ri` (docs/adr/0064).

use super::tests::{page_pdf, render_pdf};
use super::*;
use crate::pdf::Ref;

/// A 20 × 20 page whose resources have the ExtGState `/GS1` of `entries`.
fn with_gs(entries: &str, content: &str) -> Result<Canvas> {
    render_pdf(
        &page_pdf(
            "0 0 20 20",
            &format!("/ExtGState << /GS1 << {entries} >> >>"),
            content,
            &[],
        ),
        72,
    )
}

/// The same page without an ExtGState.
fn plain(content: &str) -> Canvas {
    render_pdf(&page_pdf("0 0 20 20", "", content, &[]), 72).unwrap()
}

fn same(a: &Canvas, b: &Canvas) -> bool {
    a.pixels == b.pixels
}

const LINE: &str = "2 3 m 18 15 l 4 17 l S";
const CURVE: &str = "0.4 w 2 2 m 2 30 30 30 18 2 c S";

#[test]
fn adr0064_i1_a1_entries_draw_as_their_operators() {
    let cases = [
        ("/LW 3", "3 w", LINE),
        ("/D [[3 2] 1]", "[3 2] 1 d", LINE),
        ("/LC 1 /LW 3", "1 J 3 w", LINE),
        ("/LJ 2 /LW 4", "2 j 4 w", LINE),
        ("/ML 1 /LW 4", "1 M 4 w", LINE),
        ("/FL 0.01", "0.01 i", CURVE),
        ("/RI /Perceptual /LW 2", "/Perceptual ri 2 w", LINE),
        ("/Type /ExtGState /LW 2 /Private 7", "2 w", LINE),
    ];
    for (entries, operators, path) in cases {
        let by_gs = with_gs(entries, &format!("/GS1 gs {path}")).unwrap();
        let by_operators = plain(&format!("{operators} {path}"));
        assert!(same(&by_gs, &by_operators), "{entries} against {operators}");
    }
    // The entries change the pixels, so that the comparisons above test them.
    assert!(!same(&plain(LINE), &plain(&format!("3 w {LINE}"))));
    assert!(!same(&plain(LINE), &plain(&format!("[3 2] 1 d {LINE}"))));
    assert!(!same(&plain(CURVE), &plain(&format!("0.01 i {CURVE}"))));
}

/// Golem's sample, whose page has the fonts `F1` (9 0 R), `F2` and `F3`,
/// with the ExtGState `/GS1` of `entries` added to its resources.
fn sample_with_gs(entries: Dict, content: &str) -> Result<Canvas> {
    let doc = Document::parse(include_bytes!("../../tests/fixtures/golem/sample.pdf")).unwrap();
    let mut page = doc.pages().unwrap().remove(0);
    let gs = Dict::from([(b"GS1".to_vec(), Object::Dict(entries))]);
    page.resources
        .insert(b"ExtGState".to_vec(), Object::Dict(gs));
    page.contents = content.as_bytes().to_vec();
    render_page(&doc, &page, 72)
}

#[test]
fn adr0064_i1_a1_font_entry_draws_as_tf() {
    let font = |size: i64| {
        Dict::from([(
            b"Font".to_vec(),
            Object::Array(vec![
                Object::Ref(Ref {
                    num: 9,
                    generation: 0,
                }),
                Object::Int(size),
            ]),
        )])
    };
    let text = "1 0 0 1 20 70 Tm <73ed> Tj ET";
    let by_gs = sample_with_gs(font(12), &format!("BT /GS1 gs {text}")).unwrap();
    let by_tf = sample_with_gs(Dict::new(), &format!("BT /F1 12 Tf {text}")).unwrap();
    let larger = sample_with_gs(Dict::new(), &format!("BT /F1 20 Tf {text}")).unwrap();
    assert!(by_gs == by_tf);
    assert!(by_gs != larger);
}

/// A tiny generator of pseudo-random numbers, the same on every machine.
fn lcg(seed: u64) -> impl Iterator<Item = u64> {
    std::iter::successors(Some(seed), |s| {
        Some(
            s.wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407),
        )
    })
    .map(|s| s >> 33)
}

const FUNCTION: &str = "<< /FunctionType 2 /Domain [0 1] /C0 [0] /C1 [1] /N 1 >>";

/// The entries that only a printing device uses, each with the values it
/// may take, and the transparency entries at their default values.
fn device_entries() -> Vec<(&'static str, Vec<String>)> {
    let function = FUNCTION.to_string();
    let four = format!("[{FUNCTION} {FUNCTION} {FUNCTION} {FUNCTION}]");
    vec![
        ("SM", vec!["0.02".into(), "1".into()]),
        ("SA", vec!["true".into(), "false".into()]),
        ("OP", vec!["true".into(), "false".into()]),
        ("op", vec!["true".into(), "false".into()]),
        ("OPM", vec!["0".into(), "1".into()]),
        ("BG", vec![function.clone()]),
        ("BG2", vec![function.clone(), "/Default".into()]),
        ("UCR", vec![function.clone()]),
        ("UCR2", vec![function.clone(), "/Default".into()]),
        (
            "TR",
            vec![function.clone(), four.clone(), "/Identity".into()],
        ),
        (
            "TR2",
            vec![
                function.clone(),
                four,
                "/Identity".into(),
                "/Default".into(),
            ],
        ),
        (
            "HT",
            vec![
                "/Default".into(),
                "<< /Type /Halftone /HalftoneType 1 /Frequency 60 /Angle 45 /SpotFunction /Round >>"
                    .into(),
            ],
        ),
        ("HTO", vec!["[0 0]".into(), "[3.5 7]".into()]),
        (
            "UseBlackPtComp",
            vec!["/ON".into(), "/OFF".into(), "/Default".into()],
        ),
        ("CA", vec!["1".into(), "1.0".into()]),
        ("ca", vec!["1".into()]),
        (
            "BM",
            vec![
                "/Normal".into(),
                "/Compatible".into(),
                "[/Normal /Multiply]".into(),
            ],
        ),
        ("SMask", vec!["/None".into()]),
        ("AIS", vec!["false".into()]),
        ("TK", vec!["true".into()]),
    ]
}

#[test]
fn adr0064_i2_device_entries_do_not_change_pixels() {
    let content = "0 0.5 1 RG 0.2 0.8 0 rg 3 w 2 2 12 12 re B /GS1 gs 2 3 m 18 15 l 4 17 l b";
    let expected = plain(&content.replace("/GS1 gs", ""));
    // The rows of the table of the ADR.
    for entries in [
        "/OP true /op true /OPM 1",
        "/TR /Identity /HT /Default",
        "/ca 1",
    ] {
        assert!(
            same(&with_gs(entries, content).unwrap(), &expected),
            "{entries}"
        );
    }
    let table = device_entries();
    lcg(64).take(200).for_each(|r| {
        let entries: String = table
            .iter()
            .enumerate()
            .filter(|(i, _)| (r >> (i % 30)) & 1 == 1)
            .map(|(i, (key, values))| {
                let value = &values[(r as usize / (i + 1)) % values.len()];
                format!("/{key} {value} ")
            })
            .collect();
        let drawn = with_gs(&entries, content).unwrap_or_else(|e| panic!("{entries}: {e}"));
        assert!(same(&drawn, &expected), "{entries}");
    });
}

#[test]
fn adr0064_i3_q_and_capital_q_restore_what_gs_sets() {
    let entries = "/LW 4 /LC 1 /LJ 1 /D [[2 1] 0] /FL 0.5";
    let restored = with_gs(entries, &format!("q /GS1 gs Q {LINE}")).unwrap();
    assert!(same(&restored, &plain(LINE)));
    let set = with_gs(entries, &format!("/GS1 gs {LINE}")).unwrap();
    assert!(!same(&set, &plain(LINE)));
}

fn message(entries: &str, content: &str) -> String {
    with_gs(entries, content).unwrap_err().message().to_string()
}

#[test]
fn adr0064_i5_missing_names_and_malformed_transparency_are_errors() {
    assert_eq!(message("/LW 1", "/GS9 gs"), "no ExtGState GS9");
    assert_eq!(
        render_pdf(&page_pdf("0 0 20 20", "", "/GS1 gs", &[]), 72)
            .unwrap_err()
            .message(),
        "no ExtGState GS1"
    );
    // The transparency entries are read since docs/adr/0073; values of
    // the wrong types are errors.
    let cases = [
        ("/ca /Half", "malformed ExtGState ca"),
        ("/CA (0)", "malformed ExtGState CA"),
        ("/BM 3", "malformed ExtGState BM"),
        ("/SMask /Other", "malformed ExtGState SMask"),
        ("/SMask << /S /Other >>", "unsupported SMask S Other"),
        ("/SMask << /S /Alpha >>", "an SMask without a form G"),
        ("/AIS 1", "malformed ExtGState AIS"),
        ("/TK 0", "malformed ExtGState TK"),
    ];
    for (entries, expected) in cases {
        assert_eq!(message(entries, "/GS1 gs"), expected, "{entries}");
    }
    // The error is at the keyword gs.
    let e = with_gs("/ca /Half", "1 w /GS1 gs").unwrap_err();
    assert_eq!(e.offset(), Some(9));
}

#[test]
fn adr0064_i1_wrong_values_are_the_errors_of_their_operators() {
    let cases = [
        ("/LW -1", "wrong operands of w"),
        ("/LW /Thick", "wrong operands of w"),
        ("/LC 5", "malformed J 5"),
        ("/LJ 1.5", "wrong operands of j"),
        ("/ML 0.5", "malformed M"),
        ("/D [[0 0] 0]", "malformed d"),
        ("/D [[3 2]]", "wrong operands of d"),
        ("/FL 101", "wrong operands of i"),
        ("/RI 1", "wrong operands of ri"),
        ("/Font [/F1 12]", "wrong operands of Tf"),
        ("/Font [9 0 R]", "wrong operands of Tf"),
    ];
    for (entries, expected) in cases {
        assert_eq!(message(entries, "/GS1 gs"), expected, "{entries}");
    }
}

#[test]
fn adr0064_i2_device_entries_of_a_wrong_type_are_errors() {
    let cases = [
        ("/OP 1", "malformed ExtGState OP"),
        ("/SA /Yes", "malformed ExtGState SA"),
        ("/SM /Fine", "malformed ExtGState SM"),
        ("/OPM true", "malformed ExtGState OPM"),
        ("/TR /Default", "malformed ExtGState TR"),
        ("/TR [/Identity]", "malformed ExtGState TR"),
        ("/BG /Default", "malformed ExtGState BG"),
        ("/HT 1", "malformed ExtGState HT"),
        ("/HTO [1]", "malformed ExtGState HTO"),
        ("/UseBlackPtComp true", "malformed ExtGState UseBlackPtComp"),
        (
            "/UseBlackPtComp /Maybe",
            "malformed ExtGState UseBlackPtComp",
        ),
    ];
    for (entries, expected) in cases {
        assert_eq!(message(entries, "/GS1 gs"), expected, "{entries}");
    }
}

#[test]
fn adr0064_i1_gs_works_inside_text_objects_and_forms() {
    // A form's own ExtGState resources are used for its content.
    let form = "<< /Type /XObject /Subtype /Form /BBox [0 0 20 20] \
                /Resources << /ExtGState << /GS1 << /LW 3 >> >> >> /Length 23 >>\n\
                stream\n/GS1 gs 2 3 m 18 15 l S\nendstream";
    let by_form = render_pdf(
        &page_pdf("0 0 20 20", "/XObject << /Fm1 5 0 R >>", "/Fm1 Do", &[form]),
        72,
    )
    .unwrap();
    assert!(same(&by_form, &plain("3 w 2 3 m 18 15 l S")));
    let text = with_gs("/LW 3", "BT /GS1 gs ET 2 3 m 18 15 l S").unwrap();
    assert!(same(&text, &plain("3 w 2 3 m 18 15 l S")));
}

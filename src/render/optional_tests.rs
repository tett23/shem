//! Optional content: the visibility of the OCGs and of the membership
//! dictionaries, and the hidden sections, forms and images
//! (docs/adr/0074).
//!
//! The documents are Golem's sample with an incremental update, which
//! gives its catalog an `OCProperties` and adds the OCGs and the XObjects
//! from object 25 on, so that the text uses the sample's fonts.

use super::*;
use crate::pdf::parse_object_bytes;

const SAMPLE: &[u8] = include_bytes!("../../tests/fixtures/golem/sample.pdf");
const SAMPLE_XREF: usize = 111978;
const FIRST: usize = 25;

/// The sample with `catalog` entries added to its catalog, and `objects`
/// as objects 25, 26, ...
fn updated(catalog: &str, objects: &[Vec<u8>]) -> Vec<u8> {
    let mut out = SAMPLE.to_vec();
    let mut offsets = Vec::new();
    let bodies = std::iter::once((
        1,
        format!("<< /Pages 2 0 R /Type /Catalog {catalog} >>").into_bytes(),
    ))
    .chain(
        objects
            .iter()
            .cloned()
            .enumerate()
            .map(|(i, b)| (FIRST + i, b)),
    );
    bodies.for_each(|(num, body)| {
        offsets.push(out.len());
        out.extend(format!("{num} 0 obj\n").into_bytes());
        out.extend(body);
        out.extend(b"\nendobj\n");
    });
    let xref = out.len();
    out.extend(b"xref\n0 2\n0000000000 65535 f \n");
    out.extend(format!("{:010} 00000 n \n", offsets[0]).into_bytes());
    if !objects.is_empty() {
        out.extend(format!("{FIRST} {}\n", objects.len()).into_bytes());
        offsets[1..]
            .iter()
            .for_each(|o| out.extend(format!("{o:010} 00000 n \n").into_bytes()));
    }
    out.extend(
        format!(
            "trailer\n<< /Size {} /Root 1 0 R /Prev {SAMPLE_XREF} >>\nstartxref\n{xref}\n%%EOF\n",
            FIRST + objects.len()
        )
        .into_bytes(),
    );
    out
}

fn ocg(name: &str) -> Vec<u8> {
    format!("<< /Type /OCG /Name ({name}) >>").into_bytes()
}

/// Two OCGs, 25 and 26, and the objects after them.
fn with_ocgs(more: &[Vec<u8>]) -> Vec<Vec<u8>> {
    [ocg("a"), ocg("b")]
        .into_iter()
        .chain(more.iter().cloned())
        .collect()
}

const OCGS: &str = "/OCGs [25 0 R 26 0 R]";

fn properties(d: &str) -> String {
    format!("/OCProperties << {OCGS} /D << {d} >> >>")
}

/// The first page of `pdf` with `content` and the `resources` entries
/// added to its own, at `dpi`, rendered or only checked.
fn run(pdf: &[u8], resources: &str, content: &str, paint: bool) -> Result<Canvas> {
    let doc = Document::parse(pdf)?;
    let mut page = doc.pages()?.remove(0);
    if let Object::Dict(extra) = parse_object_bytes(format!("<< {resources} >>").as_bytes())? {
        page.resources.extend(extra);
    }
    page.contents = content.as_bytes().to_vec();
    if paint {
        render_page(&doc, &page, 36)
    } else {
        check_page(&doc, &page, 36).map(|()| Canvas::default())
    }
}

fn draw(pdf: &[u8], resources: &str, content: &str) -> Canvas {
    run(pdf, resources, content, true).unwrap()
}

fn error(pdf: &[u8], resources: &str, content: &str) -> String {
    let message = |paint| match run(pdf, resources, content, paint) {
        Ok(_) => panic!("no error: {content}"),
        Err(e) => e.to_string(),
    };
    let (rendered, checked) = (message(true), message(false));
    assert_eq!(rendered, checked);
    rendered
}

const PROPS: &str = "/Properties << /oc1 25 0 R /oc2 26 0 R >>";

/// A random number generator for the shapes (a linear congruential one).
struct Random(u64);

impl Random {
    fn next(&mut self, n: u64) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (self.0 >> 33) % n
    }
}

/// A random piece of content, as drawn and as `I3` rewrites it: its fills
/// and strokes end with `n`, its text is shown in mode 3.
fn piece(r: &mut Random) -> (String, String) {
    let (x, y, w, h) = (r.next(300), r.next(450), 5 + r.next(80), 5 + r.next(80));
    match r.next(6) {
        0 => (
            format!("{x} {y} {w} {h} re f "),
            format!("{x} {y} {w} {h} re n "),
        ),
        1 => {
            let s = format!("{} w {x} {y} {w} {h} re ", 1 + r.next(6));
            (format!("{s}S "), format!("{s}n "))
        }
        2 => {
            let s = format!("{} {} {} rg ", r.next(2), r.next(2), r.next(2));
            (s.clone(), s)
        }
        3 => {
            let s = format!(
                "1 0 0 1 {} {} cm ",
                r.next(21) as i64 - 10,
                r.next(21) as i64 - 10
            );
            (s.clone(), s)
        }
        4 => {
            let s = format!("{x} {y} {} {} re W n ", 150 + w, 200 + h);
            (s.clone(), s)
        }
        _ => {
            let size = 10 + r.next(30);
            (
                format!("q BT /F1 {size} Tf {x} {y} Td <73ed> Tj ET Q "),
                format!("q 3 Tr BT /F1 {size} Tf {x} {y} Td <73ed> Tj ET Q "),
            )
        }
    }
}

/// Random content before, within and after a section: the content with
/// the section opened by `open`, and with it opened by `/OC BMC` and its
/// pieces rewritten if `rewrite`.
fn sections(seed: u64, open: &str, rewrite: bool) -> (String, String) {
    let mut r = Random(seed);
    let pieces = |r: &mut Random, n| (0..n).map(|_| piece(r)).collect::<Vec<_>>();
    let (before, within, after) = (pieces(&mut r, 4), pieces(&mut r, 8), pieces(&mut r, 6));
    let drawn = |v: &[(String, String)]| v.iter().map(|p| p.0.as_str()).collect::<String>();
    let hidden = |v: &[(String, String)]| v.iter().map(|p| p.1.as_str()).collect::<String>();
    let inner = if rewrite {
        hidden(&within)
    } else {
        drawn(&within)
    };
    (
        format!(
            "q {} {open} {} EMC {} Q",
            drawn(&before),
            drawn(&within),
            drawn(&after)
        ),
        format!(
            "q {} /OC BMC {inner} EMC {} Q",
            drawn(&before),
            drawn(&after)
        ),
    )
}

#[test]
fn adr0074_i2_visible_sections_draw_as_bmc() {
    let pdfs = [
        // No OCProperties: the OCGs are not in it, so they are visible.
        updated("", &with_ocgs(&[])),
        updated(&properties("/BaseState /ON"), &with_ocgs(&[])),
        updated(&properties("/BaseState /OFF /ON [25 0 R]"), &with_ocgs(&[])),
        // AS of the Print event is not used.
        updated(
            &properties("/AS [<< /Event /Print /OCGs [27 0 R] /Category [/Print] >>]"),
            &[
                b"<< /Type /OCG /Name (a) /Usage << /Print << /PrintState /OFF >> >> >>".to_vec(),
                ocg("b"),
                b"<< /Type /OCG /Name (p) /Usage << /Print << /PrintState /OFF >> >> >>".to_vec(),
            ],
        ),
    ];
    pdfs.iter().for_each(|pdf| {
        (0..8).for_each(|seed| {
            let (open, bmc) = sections(seed, "/OC /oc1 BDC", false);
            assert!(
                draw(pdf, PROPS, &open) == draw(pdf, PROPS, &bmc),
                "seed {seed}"
            );
        });
    });
}

#[test]
fn adr0074_i3_hidden_sections_draw_as_unpainted() {
    let membership = |ocmd: &str| {
        updated(
            &properties("/OFF [26 0 R]"),
            &with_ocgs(&[ocmd.as_bytes().to_vec()]),
        )
    };
    let pdfs = [
        updated(&properties("/BaseState /ON /OFF [25 0 R]"), &with_ocgs(&[])),
        updated(&properties("/BaseState /OFF /ON [26 0 R]"), &with_ocgs(&[])),
        updated(
            &properties("/AS [<< /Event /View /OCGs [25 0 R] /Category [/View] >>]"),
            &[
                b"<< /Type /OCG /Name (a) /Usage << /View << /ViewState /OFF >> >> >>".to_vec(),
                ocg("b"),
            ],
        ),
        membership("<< /Type /OCMD /OCGs [25 0 R 26 0 R] /P /AllOn >>"),
    ];
    let props = "/Properties << /oc1 25 0 R /oc2 26 0 R /m 27 0 R >>";
    pdfs.iter().enumerate().for_each(|(i, pdf)| {
        let open = if i == 3 { "/OC /m BDC" } else { "/OC /oc1 BDC" };
        (0..12).for_each(|seed| {
            let (hidden, unpainted) = sections(seed, open, true);
            assert!(
                draw(pdf, props, &hidden) == draw(pdf, props, &unpainted),
                "pdf {i} seed {seed}"
            );
        });
    });
    // A section within a hidden one is hidden, though its OCG is visible.
    let pdf = &pdfs[0];
    let nested = "/OC /oc1 BDC /OC /oc2 BDC 0 0 300 300 re f EMC EMC";
    assert!(draw(pdf, props, nested) == draw(pdf, props, ""));
    assert!(draw(pdf, props, "/OC /oc2 BDC 0 0 300 300 re f EMC") != draw(pdf, props, ""));
}

#[test]
fn adr0074_i3_hidden_state_operators_apply() {
    let pdf = updated(&properties("/OFF [25 0 R]"), &with_ocgs(&[]));
    // cm in a hidden section moves what is drawn after it.
    let moved = draw(
        &pdf,
        PROPS,
        "/OC /oc1 BDC 1 0 0 1 50 60 cm 0 0 10 10 re f EMC 0 0 20 20 re f",
    );
    assert!(moved == draw(&pdf, PROPS, "50 60 20 20 re f"));
    // W n in a hidden section clips what is drawn after it.
    let clipped = draw(
        &pdf,
        PROPS,
        "/OC /oc1 BDC 10 10 30 30 re W n EMC 0 0 100 100 re f",
    );
    assert!(clipped == draw(&pdf, PROPS, "10 10 30 30 re f"));
    // A hidden Tj advances the text position of the next one.
    let advanced = draw(
        &pdf,
        PROPS,
        "BT /F1 20 Tf 20 300 Td /OC /oc1 BDC <73ed> Tj EMC <73ed> Tj ET",
    );
    let explicit = draw(
        &pdf,
        PROPS,
        "BT /F1 20 Tf 20 300 Td 3 Tr <73ed> Tj 0 Tr <73ed> Tj ET",
    );
    assert!(advanced == explicit);
    assert!(advanced != draw(&pdf, PROPS, ""));
}

fn form_stream(dict: &str, content: &str) -> Vec<u8> {
    format!(
        "<< /Type /XObject /Subtype /Form /BBox [0 0 100 100] /Resources << >> {dict} /Length {} >>\nstream\n{content}\nendstream",
        content.len()
    )
    .into_bytes()
}

fn image_stream(dict: &str) -> Vec<u8> {
    let mut body = format!(
        "<< /Type /XObject /Subtype /Image /Width 1 /Height 1 /ColorSpace /DeviceGray /BitsPerComponent 8 {dict} /Length 1 >>\nstream\n"
    )
    .into_bytes();
    body.push(0);
    body.extend(b"\nendstream");
    body
}

#[test]
fn adr0074_i3_hidden_forms_and_images_are_not_drawn() {
    let pdf = updated(
        &properties("/OFF [25 0 R]"),
        &with_ocgs(&[
            form_stream("/OC 25 0 R", "0 0 50 50 re f"),
            form_stream("/OC 26 0 R", "0 0 50 50 re f"),
            image_stream("/OC 25 0 R"),
            image_stream("/OC 26 0 R"),
            form_stream("", "0 0 50 50 re f"),
        ]),
    );
    let res = "/XObject << /Hf 27 0 R /Vf 28 0 R /Hi 29 0 R /Vi 30 0 R /F 31 0 R >>";
    let blank = draw(&pdf, res, "");
    let placed = |name: &str| format!("q 1 0 0 1 10 10 cm 40 0 0 40 0 0 cm /{name} Do Q");
    assert!(draw(&pdf, res, &placed("Hf")) == blank);
    assert!(draw(&pdf, res, &placed("Hi")) == blank);
    assert!(draw(&pdf, res, &placed("Vf")) == draw(&pdf, res, &placed("F")));
    assert!(draw(&pdf, res, &placed("Vi")) != blank);
    // Twice: the second Do places the cached image.
    let twice = format!("{} {}", placed("Hi"), placed("Hi"));
    assert!(draw(&pdf, res, &twice) == blank);
    // A visible form in a hidden section is hidden.
    let props = format!("{res} {PROPS}");
    let within = format!("/OC /oc1 BDC {} {} EMC", placed("Vf"), placed("Vi"));
    assert!(draw(&pdf, &props, &within) == blank);
}

#[test]
fn adr0074_i4_broken_operators_fail_alike_when_hidden() {
    let hidden = updated(&properties("/OFF [25 0 R]"), &with_ocgs(&[]));
    let shown = updated(&properties(""), &with_ocgs(&[]));
    let broken = [
        "[0.0001] 0 d 0 0 m 100 100 l S",
        "0.5 0.5 sc",
        "BT 4 Tr /F1 20 Tf <73ed> Tj 0 Tr ET",
        "/X9 Do",
        "/OC /missing BDC EMC",
    ];
    broken.iter().for_each(|b| {
        let content = format!("/OC /oc1 BDC {b} EMC");
        let e = error(&hidden, PROPS, &content);
        assert_eq!(e, error(&shown, PROPS, &content), "{b}");
    });
}

/// Whether a section of `oc` draws, under the default configuration `d`.
fn visible(d: &str, oc: &str) -> bool {
    let pdf = updated(&properties(d), &with_ocgs(&[oc.as_bytes().to_vec()]));
    let props = "/Properties << /m 27 0 R >>";
    let content = "/OC /m BDC 0 0 300 300 re f EMC";
    draw(&pdf, props, content) != draw(&pdf, props, "")
}

#[test]
fn adr0074_i5_membership_follows_the_policy_or_the_expression() {
    // a is 25 and b is 26.
    let b_off = "/OFF [26 0 R]";
    let md = |rest: &str| format!("<< /Type /OCMD {rest} >>");
    let cases = [
        // P, with a on and b off.
        (b_off, md("/OCGs [25 0 R 26 0 R] /P /AllOn"), false),
        (b_off, md("/OCGs [25 0 R 26 0 R] /P /AnyOn"), true),
        (b_off, md("/OCGs [25 0 R 26 0 R]"), true),
        (b_off, md("/OCGs [25 0 R 26 0 R] /P /AnyOff"), true),
        (b_off, md("/OCGs [25 0 R 26 0 R] /P /AllOff"), false),
        (b_off, md("/OCGs 26 0 R /P /AllOff"), true),
        ("", md("/OCGs [25 0 R 26 0 R] /P /AllOn"), true),
        (
            "/BaseState /OFF",
            md("/OCGs [25 0 R 26 0 R] /P /AnyOn"),
            false,
        ),
        (
            "/BaseState /OFF",
            md("/OCGs [25 0 R 26 0 R] /P /AllOff"),
            true,
        ),
        // VE, which P does not change.
        (b_off, md("/VE [/Not 26 0 R]"), true),
        ("", md("/VE [/Not 25 0 R]"), false),
        (
            b_off,
            md("/VE [/And 25 0 R 26 0 R] /OCGs [26 0 R] /P /AllOff"),
            false,
        ),
        (b_off, md("/VE [/Or 25 0 R 26 0 R]"), true),
        (b_off, md("/VE [/Or 26 0 R [/Not 25 0 R]]"), false),
        (
            b_off,
            md("/VE [/And [/Not 26 0 R] [/Or 26 0 R 25 0 R]]"),
            true,
        ),
    ];
    cases.iter().for_each(|(d, oc, expected)| {
        assert_eq!(visible(d, oc), *expected, "{d} {oc}");
    });
}

/// A `VE` of `depth` nested `Not`s around OCG a.
fn nested(depth: usize) -> String {
    let open = "[/Not ".repeat(depth);
    let close = "]".repeat(depth);
    format!("<< /Type /OCMD /VE {open}25 0 R{close} >>")
}

#[test]
fn adr0074_i6_deep_expressions_fail() {
    // 16 Nots of a visible OCG: even, so visible.
    assert!(visible("", &nested(16)));
    let pdf = updated(&properties(""), &with_ocgs(&[nested(17).into_bytes()]));
    let e = error(&pdf, "/Properties << /m 27 0 R >>", "/OC /m BDC EMC");
    assert!(
        e.contains("optional content expression nested too deeply"),
        "{e}"
    );
}

fn legacy_marked_page(header: u8, version: &str, first: &str, second: Option<&str>) -> Vec<u8> {
    let stream = |content: &str| {
        format!(
            "<< /Length {} >>\nstream\n{content}\nendstream",
            content.len()
        )
    };
    let contents = if second.is_some() {
        "[4 0 R 5 0 R]"
    } else {
        "4 0 R"
    };
    let mut pdf = crate::pdf::tests::build_pdf(
        &[
            &format!(
                "<< /Type /Catalog /Pages 2 0 R {version}
                   /OCProperties << /OCGs [6 0 R] /D << /OFF [6 0 R] >> >> >>"
            ),
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
            &format!(
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 5 1]
                   /Resources << /Properties << /Hidden 6 0 R >> >> /Contents {contents} >>"
            ),
            &stream(first),
            &stream(second.unwrap_or_default()),
            "<< /Type /OCG /Name (hidden) >>",
        ],
        "",
    );
    pdf[b"%PDF-1.".len()] = header;
    pdf
}

#[test]
fn adr0095_i1_i2_versioned_crossing() {
    for (open, close, message) in [
        ("/P BMC q", "EMC Q", "EMC crosses another section"),
        ("q /P BMC", "Q EMC", "Q crosses another section"),
    ] {
        let content = format!("{open} {close}");
        for (first, second) in [(content.as_str(), None), (open, Some(close))] {
            for (header, version) in [(b'6', ""), (b'7', ""), (b'5', "/Version /1.6")] {
                let pdf = legacy_marked_page(header, version, first, second);
                super::tests::render_pdf(&pdf, 72).unwrap();
            }
            for (header, version) in [(b'5', ""), (b'7', "/Version /2.0")] {
                let pdf = legacy_marked_page(header, version, first, second);
                let err = super::tests::render_pdf(&pdf, 72).unwrap_err();
                assert_eq!(err.message(), message);
                assert_eq!(err.offset(), Some(open.len() + 1));
            }
        }
        let err = content::parse(content.as_bytes()).unwrap_err();
        assert_eq!(err.message(), message);
        assert_eq!(err.offset(), Some(open.len() + 1));
    }
    for content in [
        "q /P BMC q /P BMC Q Q EMC EMC",
        "/P BMC q /P BMC q EMC EMC Q Q",
    ] {
        let pdf = legacy_marked_page(b'7', "", content, None);
        super::tests::render_pdf(&pdf, 72).unwrap();
    }
    for (content, message) in [
        ("/P BMC BT EMC ET", "EMC crosses another section"),
        ("q BX /P BMC Q EMC EX", "Q crosses another section"),
        ("/P BMC q BX EMC EX Q", "EMC crosses another section"),
    ] {
        let pdf = legacy_marked_page(b'7', "", content, None);
        assert_eq!(
            super::tests::render_pdf(&pdf, 72).unwrap_err().message(),
            message
        );
    }
}

#[test]
fn adr0095_i3_unbalanced() {
    for (content, message, offset) in [
        ("/P BMC q EMC", "q not closed at the end of the content", 12),
        ("q /P BMC Q", "BDC not closed at the end of the content", 10),
        ("/P BMC Q EMC", "Q without q", 7),
        ("q EMC Q", "EMC without BDC", 2),
    ] {
        let pdf = legacy_marked_page(b'7', "", content, None);
        let err = super::tests::render_pdf(&pdf, 72).unwrap_err();
        assert_eq!(err.message(), message);
        assert_eq!(err.offset(), Some(offset));
    }
}

#[test]
fn adr0095_a1_graphics_and_marks() {
    let pdf = legacy_marked_page(
        b'6',
        "",
        "1 0 0 rg /OC /Hidden BDC q 0 1 0 rg 0 0 1 1 re f",
        Some(
            "EMC 1 0 1 1 re f Q 2 0 1 1 re f q 0 0 1 rg /OC /Hidden BDC Q 3 0 1 1 re f EMC 4 0 1 1 re f",
        ),
    );
    let canvas = super::tests::render_pdf(&pdf, 72).unwrap();
    assert_eq!(
        canvas.pixels,
        [
            255, 255, 255, // hidden
            0, 255, 0, // visible before Q
            255, 0, 0, // graphics state restored
            255, 255, 255, // still hidden after Q
            255, 0, 0, // visible with restored graphics state
        ]
    );
}

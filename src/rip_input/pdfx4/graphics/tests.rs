use super::*;
use crate::pdf::tests::build_pdf_bytes;

fn stream(dict: &str, contents: &[u8]) -> Vec<u8> {
    let mut stream = format!("<< {dict} /Length {} >>\nstream\n", contents.len()).into_bytes();
    stream.extend(contents);
    stream.extend(b"\nendstream");
    stream
}

fn profile(model: &[u8; 4]) -> [u8; 132] {
    let mut bytes = [0; 132];
    bytes[..4].copy_from_slice(&132u32.to_be_bytes());
    bytes[8..12].copy_from_slice(&[4, 0x20, 0, 0]);
    bytes[12..16].copy_from_slice(b"prtr");
    bytes[16..20].copy_from_slice(model);
    bytes[20..24].copy_from_slice(b"Lab ");
    bytes[36..40].copy_from_slice(b"acsp");
    bytes
}

const OPM: &str = "icc-overprint-mode";
const GROUP: &str = "transparency-group-color-space";
const BLEND: &str = "transparency-blend-mode";

fn document(
    content: &str,
    group: &str,
    colors: &str,
    model: &[u8; 4],
    extra: Vec<Vec<u8>>,
) -> Vec<u8> {
    let channels = match model {
        b"CMYK" => 4,
        b"RGB " => 3,
        _ => 1,
    };
    let mut objects = vec![
        b"<< /Type /Catalog /Pages 2 0 R /OutputIntents [<< /S /GTS_PDFX /OutputConditionIdentifier (fixture) /DestOutputProfile 5 0 R >>] >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 20 20] /Contents 4 0 R {group} /Resources << /ColorSpace << /I [/ICCBased 6 0 R] {colors} >> /ExtGState << /A << /OP true /op false /OPM 1 >> /B << /OP false /op true /OPM 1 >> /C << /OP true /OPM 0 >> /BMTest << /BM [/Compatible /Screen] >> >> /Font << /F << /Type /Font /Subtype /Type1 /BaseFont /Helvetica >> /FT 8 0 R >> /XObject << /X 7 0 R >> >> >>").into_bytes(),
        stream("", content.as_bytes()),
        stream(&format!("/N {channels}"), &profile(model)),
        stream("/N 4", &profile(b"CMYK")),
    ];
    objects.extend(extra);
    build_pdf_bytes(&objects, "")
}

fn results(doc: &[u8]) -> Vec<PdfRuleResult> {
    let doc = Document::parse(doc).unwrap();
    inspect(&doc, &doc.pages().unwrap())
}

fn has(rows: &[PdfRuleResult], rule: &str, verdict: &str) -> bool {
    rows.iter()
        .any(|row| row.id == rule && row.verdict.name() == verdict)
}

#[test]
fn adr0101_a1_graphics_and_profiles() {
    let fixtures = [
        ("/I CS /A gs 0 0 m 5 5 l S", "violation"),
        ("/I cs /A gs 0 0 5 5 re f", "notApplicable"),
        (
            "/I cs /B gs q /C gs 0 0 5 5 re f Q 9 9 5 5 re f",
            "violation",
        ),
        ("/I cs /C gs 0 0 5 5 re f", "satisfied"),
        ("/I cs /B gs BT /F 12 Tf (ink) Tj ET", "violation"),
        (
            "/I cs /B gs BT /F 12 Tf 3 Tr (hidden) Tj ET",
            "notApplicable",
        ),
        ("/OC /Off BDC /I cs /B gs 0 0 5 5 re f EMC", "violation"),
    ];
    for (content, expected) in fixtures {
        let findings = results(&document(content, "", "", b"CMYK", vec![]));
        assert!(has(&findings, OPM, expected), "{content}: {findings:?}");
    }
    let findings = results(&document(
        "/B gs 0 0 0 1 k 0 0 5 5 re f",
        "",
        "/DefaultCMYK 8 0 R",
        b"CMYK",
        vec![b"null".to_vec(), b"[/ICCBased 6 0 R]".to_vec()],
    ));
    assert!(has(&findings, OPM, "violation"), "{findings:?}");
    let findings = results(&document(
        "/B gs /I cs /X Do",
        "",
        "",
        b"CMYK",
        vec![stream(
            "/Subtype /Image /Width 1 /Height 1 /ImageMask true",
            &[128],
        )],
    ));
    assert!(has(&findings, OPM, "violation"), "{findings:?}");
    let findings = results(&document(
        "/B gs /I cs /X Do",
        "",
        "",
        b"CMYK",
        vec![stream(
            "/Subtype /Form /BBox [0 0 5 5] /Group << /S /Transparency /I true >>",
            b"0 0 5 5 re f",
        )],
    ));
    assert!(has(&findings, OPM, "violation"), "{findings:?}");
    assert!(has(&findings, GROUP, "satisfied"), "{findings:?}");
}

#[test]
fn adr0101_a1_transparency_and_uncertain_graphics() {
    for (group, expected) in [
        ("", "satisfied"),
        ("/Group << /S /Transparency /K true >>", "satisfied"),
        (
            "/Group << /S /Transparency /I true /CS /DeviceCMYK >>",
            "satisfied",
        ),
        ("/Group << /S /Transparency /CS /DeviceRGB >>", "violation"),
        (
            "/Group << /S /Transparency /CS [/Lab << >>] >>",
            "violation",
        ),
    ] {
        let findings = results(&document("", group, "", b"CMYK", vec![]));
        assert!(has(&findings, GROUP, expected), "{group}: {findings:?}");
    }
    let mut bad_mode = document("/BMTest gs", "", "", b"CMYK", vec![]);
    let findings = results(&bad_mode);
    assert!(has(&findings, BLEND, "satisfied"), "{findings:?}");
    assert!(!has(&findings, BLEND, "violation"), "{findings:?}");
    let offset = bad_mode
        .windows(b"/Screen".len())
        .position(|bytes| bytes == b"/Screen")
        .unwrap();
    bad_mode[offset..offset + b"/Screen".len()].copy_from_slice(b"/BogusX");
    let findings = results(&bad_mode);
    assert!(has(&findings, BLEND, "violation"), "{findings:?}");
    let findings = results(&document(
        "/Missing gs /I CS /B gs /A gs 0 0 m 5 5 l S",
        "",
        "",
        b"CMYK",
        vec![],
    ));
    assert!(has(&findings, OPM, "indeterminate"), "{findings:?}");
    assert!(has(&findings, OPM, "violation"), "{findings:?}");
    let findings = results(&document("", "", "", b"RGB ", vec![]));
    assert!(has(&findings, GROUP, "satisfied"), "{findings:?}");
}

#[test]
fn adr0101_a1_type3_text_mode_does_not_hide_glyph_overprint() {
    let f = b"<< /Type /Font /Subtype /Type3 /FontBBox [0 0 1000 1000] /FontMatrix [0.001 0 0 0.001 0 0] /FirstChar 97 /LastChar 97 /Widths [500] /Encoding << /Differences [97 /a] >> /CharProcs << /a 9 0 R >> >>".to_vec();
    let glyph = stream("", b"500 0 d0 /I CS /A gs 0 0 m 5 5 l S");
    let findings = results(&document(
        "BT /FT 12 Tf 3 Tr (a) Tj ET",
        "",
        "",
        b"CMYK",
        vec![b"null".to_vec(), f, glyph],
    ));
    assert!(has(&findings, OPM, "violation"), "{findings:?}");
}

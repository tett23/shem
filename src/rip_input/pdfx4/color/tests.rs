use super::*;
use crate::pdf::tests::build_pdf_bytes;

fn profile(model: &[u8; 4], class: &[u8; 4], minor: u8, id: u8) -> Vec<u8> {
    let mut bytes = vec![0; 132];
    bytes[0..4].copy_from_slice(&132u32.to_be_bytes());
    bytes[8..10].copy_from_slice(&[4, minor]);
    bytes[12..16].copy_from_slice(class);
    bytes[16..20].copy_from_slice(model);
    bytes[20..24].copy_from_slice(b"XYZ ");
    bytes[36..40].copy_from_slice(b"acsp");
    bytes[84..100].fill(id);
    bytes
}

fn stream(bytes: &[u8], n: u8, extra: &str) -> Vec<u8> {
    let mut obj = format!("<< /Length {} /N {n} {extra} >>\nstream\n", bytes.len()).into_bytes();
    obj.extend(bytes);
    obj.extend(b"\nendstream");
    obj
}

fn pdf(intent: &str, output: Vec<u8>, second: Vec<u8>) -> Vec<u8> {
    build_pdf_bytes(
        &[
            format!("<< /Type /Catalog /Pages 2 0 R {intent} >>").into_bytes(),
            b"<< /Type /Pages /Count 0 /Kids [] >>".to_vec(),
            output,
            second,
        ],
        "",
    )
}

const INTENT: &str = "/OutputIntents [<< /S /GTS_PDFX /OutputConditionIdentifier (Test) /DestOutputProfile 3 0 R >>]";

fn catalog_results(intent: &str, output: Vec<u8>) -> Vec<PdfRuleResult> {
    inspect(
        &Document::parse(&pdf(intent, output, b"null".to_vec())).unwrap(),
        &[],
    )
}

fn verdict(findings: &[PdfRuleResult], id: &str) -> Verdict {
    findings
        .iter()
        .find(|finding| finding.id == id)
        .unwrap()
        .verdict
}

#[test]
fn adr0101_a1_catalog_output_intent_and_profile() {
    for (model, n) in [(b"GRAY", 1), (b"RGB ", 3), (b"CMYK", 4)] {
        let original = stream(&profile(model, b"prtr", 0x20, 0), n, "");
        let catalog = INTENT.replace("]", " << /S /GTS_PDFA1 /DestOutputProfile null >>]");
        let findings = catalog_results(&catalog, original.clone());
        assert!(
            findings
                .iter()
                .all(|result| result.verdict == Verdict::Satisfied)
        );
        let bytes = pdf(&catalog, original, b"null".to_vec());
        assert_eq!(
            ProfileAudit::new(&Document::parse(&bytes).unwrap()).model(),
            Some(*model)
        );
    }
    let output = || stream(&profile(b"CMYK", b"prtr", 0x20, 0), 4, "");
    for catalog in ["".into(), INTENT.replace("]", " << /S /GTS_PDFX >>]")] {
        assert_eq!(
            verdict(&catalog_results(&catalog, output()), "output-intents"),
            Verdict::Violation,
        );
    }
    for invalid_identifier in [
        "",
        "/OutputConditionIdentifier /Name",
        "/OutputConditionIdentifier <FEFF00>",
    ] {
        let catalog = INTENT.replace("/OutputConditionIdentifier (Test)", invalid_identifier);
        assert_eq!(
            verdict(
                &catalog_results(&catalog, output()),
                "output-condition-identifier"
            ),
            Verdict::Violation,
        );
    }
    assert_eq!(
        verdict(
            &catalog_results(
                &INTENT.replace("3 0 R", "3 0 R /DestOutputProfileRef null"),
                output()
            ),
            "output-profile-reference"
        ),
        Verdict::Violation,
    );
    for broken in [
        stream(&profile(b"CMYK", b"mntr", 0x20, 0), 4, ""),
        stream(&profile(b"CMYK", b"prtr", 0x30, 0), 4, ""),
        stream(&profile(b"CMYK", b"prtr", 0x20, 0), 3, ""),
        b"<< /N 4 >>".to_vec(),
    ] {
        assert_eq!(
            verdict(&catalog_results(INTENT, broken), "output-profile-icc"),
            Verdict::Violation
        );
    }
    let wrong_class = stream(&profile(b"CMYK", b"mntr", 0x20, 0), 3, "");
    let bytes = pdf(INTENT, wrong_class, b"null".to_vec());
    let doc = Document::parse(&bytes).unwrap();
    assert_eq!(
        verdict(&inspect(&doc, &[]), "output-profile-icc"),
        Verdict::Violation,
    );
    assert_eq!(ProfileAudit::new(&doc).model(), Some(*b"CMYK"));
}

#[test]
fn adr0101_a1_used_iccbased_profiles_are_compared_by_reference_and_id() {
    let profile_verdict = |a: Vec<u8>, b: Vec<u8>, object| {
        let bytes = pdf(INTENT, stream(&a, 4, ""), stream(&b, 4, ""));
        let doc = Document::parse(&bytes).unwrap();
        let mut audit = ProfileAudit::new(&doc);
        assert!(ProfileAudit::new(&doc).finish().is_empty());
        audit.observe(
            &Object::Ref(Ref {
                num: object,
                generation: 0,
            }),
            1,
            9,
        );
        verdict(&audit.finish(), "iccbased-output-profile-identity")
    };
    let anonymous = profile(b"CMYK", b"prtr", 0x20, 0);
    let mut flags_changed = anonymous.clone();
    flags_changed[45] = 0x01;
    flags_changed[67] = 0x02;
    assert_eq!(
        profile_verdict(anonymous.clone(), flags_changed, 4),
        Verdict::Violation
    );
    assert_eq!(
        profile_verdict(anonymous.clone(), anonymous, 3),
        Verdict::Violation
    );
    // Independently calculated MD5 of the zero-ID test profile.
    let anonymous = profile(b"CMYK", b"prtr", 0x20, 0);
    let mut stored = profile(b"CMYK", b"scnr", 0x10, 0);
    stored[84..100].copy_from_slice(&[
        0xcb, 0x90, 0x9b, 0x1b, 0x72, 0x76, 0x07, 0x75, 0x70, 0x0d, 0xfd, 0x9e, 0x1e, 0xae, 0x37,
        0xbc,
    ]);
    assert_eq!(profile_verdict(anonymous, stored, 4), Verdict::Violation);
    let known = profile(b"CMYK", b"prtr", 0x20, 0x55);
    let converted = profile(b"CMYK", b"scnr", 0x10, 0x55);
    assert_eq!(
        profile_verdict(known.clone(), converted, 4),
        Verdict::Violation
    );
    assert_eq!(
        profile_verdict(known, profile(b"CMYK", b"scnr", 0x20, 0x56), 4),
        Verdict::Satisfied,
    );
}

#[test]
fn adr0101_a1_iccbased_does_not_fall_back_to_alternate() {
    let bytes = pdf(
        INTENT,
        stream(&profile(b"CMYK", b"prtr", 0x20, 0), 4, ""),
        stream(b"not an ICC profile", 4, "/Alternate /DeviceCMYK"),
    );
    let doc = Document::parse(&bytes).unwrap();
    let mut audit = ProfileAudit::new(&doc);
    audit.observe(
        &Object::Ref(Ref {
            num: 4,
            generation: 0,
        }),
        1,
        9,
    );
    assert_eq!(
        verdict(&audit.finish(), "iccbased-profile-icc"),
        Verdict::Violation
    );
}

use super::*;

fn two_page_pdf() -> Vec<u8> {
    let profile = crate::color::fixture_proof_profile();
    let mut stream = format!("<< /Length {} /N 4 >>\nstream\n", profile.len()).into_bytes();
    stream.extend(profile);
    stream.extend_from_slice(b"\nendstream");
    let ops = "1 0 0 0 k 0 0 1 1 re f";
    crate::pdf::tests::build_pdf_bytes(
        &[
            b"<< /Type /Catalog /Pages 2 0 R /OutputIntents [5 0 R] >>".to_vec(),
            b"<< /Type /Pages /Kids [3 0 R 7 0 R] /Count 2 >>".to_vec(),
            b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 1 1] /Resources << >> /Contents 4 0 R >>"
                .to_vec(),
            format!("<< /Length {} >>\nstream\n{ops}\nendstream", ops.len()).into_bytes(),
            b"<< /Type /OutputIntent /S /GTS_PDFX /DestOutputProfile 6 0 R >>".to_vec(),
            stream,
            b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 2 1] /Resources << >> /Contents 4 0 R >>"
                .to_vec(),
        ],
        "",
    )
}

fn fixture() -> EvidenceFixture {
    let job = fixture_job()
        .replace(
            r#""C":{"kind":"gray","bits":8}"#,
            r#""C":{"kind":"screen","cell":{"p":2,"q":0,"m":1,"dx":0,"dy":0}}"#,
        )
        .replace(
            r#""M":{"kind":"gray","bits":8}"#,
            r#""M":{"kind":"gray","bits":16}"#,
        )
        .replace(r#""acceptedBits":[8]"#, r#""acceptedBits":[1,8,16]"#);
    EvidenceFixture::with_job("rip-tiff-tags", two_page_pdf(), job)
}

fn plan(checks: &str) -> String {
    format!(
        r#"{{"version":1,"mode":"pdf","plates":["C","M","Y","K"],"tacPercent":100,
              "checks":[{checks}]}}"#
    )
}

fn tag(id: &str, page: u32, plate: &str, key: &str, value: &str) -> String {
    format!(
        r#"{{"id":"{id}","kind":"tag","stage":"tiff","point":{{"page":{page},"plate":"{plate}"}},
             "expected":{{"tag":"{key}","value":{value}}}}}"#
    )
}

#[test]
fn adr0099_i1_i2_i3_a1_tiff_tag() {
    let fixture = fixture();
    let passing = [
        tag("page-one", 1, "C", "width", "1"),
        tag("page-two", 2, "C", "width", "2"),
        tag("height", 2, "C", "height", "1"),
        tag("dpi", 2, "M", "dpi", "72"),
        tag("screen-bits", 2, "C", "bitsPerSample", "1"),
        tag("gray-bits", 2, "M", "bitsPerSample", "16"),
        tag("eight-bits", 2, "K", "bitsPerSample", "8"),
        tag(
            "screen-polarity",
            2,
            "C",
            "photometricInterpretation",
            r#""whiteIsZero""#,
        ),
        tag(
            "gray-polarity",
            2,
            "M",
            "photometricInterpretation",
            r#""blackIsZero""#,
        ),
    ]
    .join(",");
    let (code, _) = fixture.run(&plan(&passing));
    assert_eq!(code, 0);

    let fixed_plan = plan(
        &[
            tag("wrong-page-width", 1, "C", "width", "2"),
            tag(
                "wrong-plate-polarity",
                2,
                "M",
                "photometricInterpretation",
                r#""whiteIsZero""#,
            ),
        ]
        .join(","),
    );
    let output = fixture.root.join("output");
    let file = output.join("2/4d.tiff");
    let hash_plates = || {
        fixture
            .files
            .iter()
            .map(|plate| digest(&std::fs::read(output.join(&plate.path)).unwrap()))
            .collect::<Vec<_>>()
    };
    let before = hash_plates();
    let (code, report) = fixture.run(&fixed_plan);
    assert_eq!(code, 1);
    for (id, actual, target) in [
        (
            "wrong-page-width",
            r#"{"tag":"width","value":1}"#,
            r#"{"page":1,"plate":"C"}"#,
        ),
        (
            "wrong-plate-polarity",
            r#"{"tag":"photometricInterpretation","value":"blackIsZero"}"#,
            r#"{"page":2,"plate":"M"}"#,
        ),
    ] {
        let result = finding(&report, id);
        assert_eq!(result["status"].text(), Some("mismatch"));
        assert_eq!(result["actual"], json::parse(actual.as_bytes()).unwrap());
        assert_eq!(result["point"], json::parse(target.as_bytes()).unwrap());
    }
    assert_eq!(before, hash_plates());
    assert_eq!(
        digest(fixed_plan.as_bytes()),
        digest(&std::fs::read(fixture.root.join("plan.json")).unwrap())
    );

    let alternate_job = fixture.job.replace(r#""dpi":72"#, r#""dpi":144"#);
    let mut larger = Job::parse(alternate_job.as_bytes())
        .unwrap()
        .tiff
        .render_pdf(
            &fixture.pdf,
            Some(fixture.manifest.as_bytes()),
            PdfRipOptions::default(),
        )
        .unwrap();
    let replacement = larger
        .pop()
        .unwrap()
        .plates
        .into_iter()
        .find(|plate| plate.path == "2/4d.tiff")
        .unwrap();
    std::fs::write(&file, &replacement.tiff).unwrap();
    let alternate_attributes = plan(
        &[
            tag("dpi", 2, "M", "dpi", "144"),
            tag("actual-width", 2, "M", "width", "4"),
        ]
        .join(","),
    );
    let (code, report) = fixture.run(&alternate_attributes);
    assert_eq!(code, 1);
    for id in ["dpi", "actual-width"] {
        assert_eq!(finding(&report, id)["status"].text(), Some("pass"));
    }
    assert_eq!(
        finding(&report, "tiff-2-4d")["status"].text(),
        Some("mismatch")
    );

    std::fs::remove_file(&file).unwrap();
    for missing in [true, false] {
        if !missing {
            std::fs::write(&file, b"not a TIFF").unwrap();
        }
        let (code, report) = fixture.run(&alternate_attributes);
        assert_eq!(code, 1);
        assert_eq!(finding(&report, "dpi")["status"].text(), Some("unverified"));
        let diagnostic = finding(&report, "tiff-2-4d");
        assert_eq!(diagnostic["status"].text(), Some("mismatch"));
        assert_eq!(
            diagnostic["reason"].text() == Some("missing TIFF file"),
            missing
        );
    }

    for invalid in [
        tag("invalid", 1, "C", "unknown", "1"),
        tag("invalid", 1, "C", "bitsPerSample", "2"),
        tag("invalid", 1, "C", "width", "0"),
        tag("invalid", 1, "C", "height", r#""1""#),
        tag("invalid", 1, "C", "photometricInterpretation", "1"),
        tag("invalid", 3, "C", "width", "1"),
        tag("invalid", 1, "unknown", "width", "1"),
        tag("invalid", 1, "C", "width", "1")
            .replace(r#""plate":"C""#, r#""plate":"C","x":0,"y":0"#),
        tag("invalid", 1, "C", "width", "1").replace(r#""stage":"tiff""#, r#""stage":"input""#),
    ] {
        let (code, out, err) = fixture.run_raw(&plan(&invalid));
        assert_eq!(code, 2, "{invalid}");
        assert!(out.is_empty());
        assert!(err.contains("invalid RIP check plan"), "{err}");
    }

    let (code, report) = fixture.run(&plan(
        r#"{"id":"legacy","kind":"tag","stage":"tiff","expected":"accepted"}"#,
    ));
    assert_eq!(code, 1);
    assert_eq!(
        finding(&report, "legacy")["status"].text(),
        Some("unsupported")
    );
}

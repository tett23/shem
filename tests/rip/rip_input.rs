//! Tests for input classification and supplied GWG materials, without external PDFs.

use std::io;
use std::num::NonZeroU32;

use shem::error::Error;
use shem::pdf::Document;
use shem::rip_input::{
    Case, Distribution, Expected, Kind, Observed, Phase, Status, Stop, classify_gwg, digest,
    observe, pdfx4,
};

fn pdf(contents: &str, resources: &str) -> Vec<u8> {
    pdf_with(contents, resources, &[])
}

/// A PDF of one page whose resources can refer to `extra`, from object 5.
fn pdf_with(contents: &str, resources: &str, extra: &[&str]) -> Vec<u8> {
    let mut objects = vec![
        "<< /Type /Catalog /Pages 2 0 R >>".to_owned(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_owned(),
        format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 10 10] /Resources << {resources} >> /Contents 4 0 R >>"
        ),
        format!(
            "<< /Length {} >>\nstream\n{contents}\nendstream",
            contents.len()
        ),
    ];
    objects.extend(extra.iter().map(|&object| object.to_owned()));
    let size = objects.len() + 1;
    let mut pdf = String::from("%PDF-1.6\n");
    let mut offsets = Vec::new();
    for (i, object) in objects.iter().enumerate() {
        offsets.push(pdf.len());
        pdf.push_str(&format!("{} 0 obj\n{object}\nendobj\n", i + 1));
    }
    let xref = pdf.len();
    pdf.push_str(&format!("xref\n0 {size}\n0000000000 65535 f \n"));
    for offset in offsets {
        pdf.push_str(&format!("{offset:010} 00000 n \n"));
    }
    pdf.push_str(&format!(
        "trailer\n<< /Size {size} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n"
    ));
    pdf.into_bytes()
}

const DPI: NonZeroU32 = NonZeroU32::MIN;

#[test]
fn adr0092_i1_missing_does_not_pass_if_the_expected_rejection_differs() {
    let invalid = pdf("Q", "");
    let valid = pdf("0 0 10 10 re f", "");
    assert_eq!(observe(&valid, DPI), Observed::Rendered { pages: 1 });
    let Observed::Stopped(stop) = observe(&invalid, DPI) else {
        panic!("the input did not stop");
    };
    assert_eq!(stop.phase, Phase::Preflight);
    assert_eq!((stop.error.page(), stop.error.offset()), (Some(1), Some(0)));
    let wrong = Stop {
        phase: Phase::Preflight,
        error: Error::new("wrong reason").at_page(1).at_offset(0),
    };
    let case = |path, expected| Case {
        path,
        kind: Kind::Individual,
        pdf: digest(&invalid),
        expected,
    };
    let archive = b"offline archive";
    let cases = [
        case("A.pdf", Expected::Reject(stop)),
        case("B.pdf", Expected::Reject(wrong)),
    ];
    let suite = Distribution {
        archive: Some(archive),
        zip: digest(archive),
        guide: "test-1",
        cases: &cases,
    };
    let reports = classify_gwg(&[suite], DPI, |_, _| Ok(invalid.clone())).unwrap();
    assert_eq!(reports[0].status, Status::Pass);
    assert_eq!(reports[1].status, Status::Mismatch);
}

#[test]
fn adr0092_i2_order_keeps_paths_and_distinguishes_missing_material() {
    let pdf = pdf("", "");
    let archive = b"offline archive";
    let case = |path, kind| Case {
        path,
        kind,
        pdf: digest(&pdf),
        expected: Expected::Render,
    };
    let cases = [
        case("SPOT/GWG161.pdf", Kind::Individual),
        case("CMYK/GWG161.pdf", Kind::Individual),
        case("Combined/GWG161.pdf", Kind::Combined),
    ];
    let measure = |cases: &[Case<'_>]| {
        classify_gwg(
            &[Distribution {
                archive: Some(archive),
                zip: digest(archive),
                guide: "test-1",
                cases,
            }],
            DPI,
            |_, path| match path {
                "SPOT/GWG161.pdf" => Err(io::ErrorKind::NotFound.into()),
                "CMYK/GWG161.pdf" => Ok(pdf.clone()),
                _ => Ok(b"changed".to_vec()),
            },
        )
        .unwrap()
    };
    let first = measure(&cases);
    let reversed: Vec<_> = cases.iter().rev().cloned().collect();
    assert_eq!(first, measure(&reversed));
    assert_eq!(
        first.iter().map(|x| x.status).collect::<Vec<_>>(),
        [Status::Pass, Status::Mismatch, Status::Unverified]
    );
    assert_eq!(first[1].kind, Kind::Combined);
    assert!(first[1].observed.is_none());
}

#[test]
fn adr0092_i1_missing_rejects_unfixed_gwg_material() {
    let archive = b"archive";
    let pdf = pdf("", "");
    let case = Case {
        path: "combined/GWG011.pdf",
        kind: Kind::Combined,
        pdf: digest(&pdf),
        expected: Expected::Visual,
    };
    let cases = &[case];
    for (local, expected) in [
        (None, Status::Unverified),
        (Some(b"unrelated".as_slice()), Status::Mismatch),
    ] {
        let reports = classify_gwg(
            &[Distribution {
                archive: local,
                zip: digest(archive),
                guide: "test-1",
                cases,
            }],
            DPI,
            |_, _| panic!("unverified archive must not be used"),
        )
        .unwrap();
        assert_eq!(reports[0].status, expected);
        assert_eq!(reports[0].actual_zip, local.map(digest));
        assert!(reports[0].observed.is_none());
    }
    let reports = classify_gwg(
        &[Distribution {
            archive: Some(archive),
            zip: digest(archive),
            guide: "test-1",
            cases,
        }],
        DPI,
        |_, _| Ok(pdf.clone()),
    )
    .unwrap();
    assert_eq!(reports[0].status, Status::Unverified);
    assert_eq!(reports[0].observed, Some(Observed::Rendered { pages: 1 }));
}

#[test]
fn adr0092_a1_stages_rejects_forbidden_halftone_dictionaries_recursively() {
    let pdf = pdf(
        "/GS gs",
        concat!(
            "/ExtGState << /GS << /TR /Identity /TR2 /Identity /HTP /Default ",
            "/HT << /HalftoneType 5 /Default << /HalftoneType 1 >> ",
            "/Spot << /HalftoneType 6 /HalftoneName (shop) >> >> >> >>"
        ),
    );
    let doc = Document::parse(&pdf).unwrap();
    let issues = pdfx4::halftones(&doc).unwrap();
    assert_eq!(
        issues.iter().map(|x| x.rule).collect::<Vec<_>>(),
        [
            pdfx4::Rule::Transfer,
            pdfx4::Rule::Transfer2,
            pdfx4::Rule::HalftonePhase,
            pdfx4::Rule::HalftoneName,
            pdfx4::Rule::HalftoneType
        ]
    );
}

#[test]
fn adr0092_a1_stages_ends_at_resources_that_contain_themselves() {
    let type3 = |resources: &str| {
        format!(
            "<< /Type /Font /Subtype /Type3 /FontBBox [0 0 1 1] /FontMatrix [1 0 0 1 0 0] \
             /FirstChar 65 /LastChar 65 /Widths [1] /Encoding << /Differences [65 /a] >> \
             /CharProcs << >> /Resources {resources} >>"
        )
    };
    let state = "/ExtGState << /GS << /TR /Identity >> >>";
    let font = type3("5 0 R");
    let cases = [
        // The font is a direct object of the resources that it refers to.
        (
            format!("/Font << /P {font} >>"),
            format!("<< {state} /Font << /P {font} >> >>"),
        ),
        // The font is a direct object of the font dictionary that it reaches.
        (
            "/Font 5 0 R".to_owned(),
            format!("<< /P {} >>", type3(&format!("<< {state} /Font 5 0 R >>"))),
        ),
    ];
    for (resources, object) in cases {
        let doc = Document::parse(&pdf_with("", &resources, &[&object])).unwrap();
        let issues = pdfx4::halftones(&doc).unwrap();
        assert_eq!(
            issues.iter().map(|x| x.rule).collect::<Vec<_>>(),
            [pdfx4::Rule::Transfer],
            "{resources}"
        );
    }
}

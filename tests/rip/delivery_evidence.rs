//! ADR 0094 with synthetic delivery records.

use std::collections::BTreeMap;
use std::num::NonZeroU32;

use shem::delivery_evidence::{
    Bytes, Category, Check, DeliveryReview, EvidenceFiles, Expected, Finding, Plate, Rational,
    evaluate,
};
use shem::rip_input::{Status, digest};

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

const RECEIPT: &[u8] = b"synthetic receipt";

fn delivery() -> DeliveryReview {
    DeliveryReview {
        case_id: "job-a".into(),
        revision: "1".into(),
        instruction: digest(b"instructions"),
        rip_settings: digest(b"settings"),
        reference: digest(b"reference"),
        required: vec!["receipt".into()],
        exclusions: vec![],
        dnp: false,
    }
}

fn plan(review: &DeliveryReview, checks: &[Check]) -> String {
    let required = review
        .required
        .iter()
        .map(|id| format!("{id:?}"))
        .collect::<Vec<_>>()
        .join(",");
    let checks = checks.iter().map(|check| {
        let (kind, expected) = match &check.expected {
            Expected::Accepted | Expected::Unsupported => ("visual", "\"accepted\"".into()),
            Expected::Measurement { unit, conditions, value, tolerance } => ("measure", format!(
                "{{\"unit\":{unit:?},\"conditions\":\"{}\",\"value\":[{},{}],\"tolerance\":[{},{}]}}",
                hex(conditions), value.0, value.1, tolerance.0, tolerance.1
            )),
        };
        format!("{{\"id\":{:?},\"stage\":\"press\",\"kind\":\"{kind}\",\"expected\":{expected}}}", check.id)
    }).collect::<Vec<_>>().join(",");
    format!(
        concat!(
            "{{\"delivery\":{{\"caseId\":{:?},\"revision\":{:?},\"instruction\":\"{}\",",
            "\"ripSettings\":\"{}\",\"reference\":\"{}\",\"required\":[{required}],",
            "\"exclusions\":[]}},\"checks\":[{checks}]}}"
        ),
        review.case_id,
        review.revision,
        hex(&review.instruction),
        hex(&review.rip_settings),
        hex(&review.reference),
        required = required,
        checks = checks,
    )
}

fn receipt() -> Check {
    Check {
        id: "receipt".into(),
        press: true,
        category: Category::Receipt,
        plate: None,
        expected: Expected::Accepted,
    }
}

fn inputs<'a>(files: &'a [Plate<'a>], plan: &'a [u8]) -> Bytes<'a> {
    Bytes {
        pdf: b"pdf",
        plates: b"plates",
        job: b"job",
        profile: b"profile",
        plan,
        instruction: b"instructions",
        rip_settings: b"settings",
        reference: b"reference",
        files,
    }
}

fn plates<'a>() -> [Plate<'a>; 2] {
    [
        Plate {
            page: NonZeroU32::MIN,
            name: b"cyan",
            bytes: b"file c",
        },
        Plate {
            page: NonZeroU32::MIN,
            name: b"cyan-varnish",
            bytes: b"file v",
        },
    ]
}

fn evidence(case_id: &str, b: &Bytes<'_>, decision: &str) -> String {
    let mut files: Vec<_> = b.files.iter().collect();
    files.sort_by_key(|f| (f.page, f.name));
    let files = files
        .iter()
        .map(|f| {
            format!(
                "{{\"page\":{},\"plateHex\":\"{}\",\"sha256\":\"{}\"}}",
                f.page,
                hex(f.name),
                hex(&digest(f.bytes))
            )
        })
        .collect::<Vec<_>>()
        .join(",");
    format!(
        concat!(
            "{{\"caseId\":\"{}\",\"checkId\":\"receipt\",\"plan\":\"{}\",",
            "\"pdf\":\"{}\",\"plates\":\"{}\",\"job\":\"{}\",\"profile\":\"{}\",",
            "\"files\":[{}],\"receipt\":\"{}\",\"decision\":\"{}\",\"judge\":\"reviewer\"}}"
        ),
        case_id,
        hex(&digest(b.plan)),
        hex(&digest(b.pdf)),
        hex(&digest(b.plates)),
        hex(&digest(b.job)),
        hex(&digest(b.profile)),
        files,
        hex(&digest(RECEIPT)),
        decision
    )
}

fn inspect(review: &DeliveryReview, b: &Bytes<'_>, json: &str, raw: Option<&[u8]>) -> Finding {
    evaluate(
        review,
        &[receipt()],
        b,
        &BTreeMap::from([(
            "receipt",
            EvidenceFiles {
                json: json.as_bytes(),
                receipt: raw,
            },
        )]),
    )
    .unwrap()
    .findings
    .remove(0)
}

#[test]
fn adr0094_i1_binding_checks_each_digest_and_plate_key() {
    let files = plates();
    let review = delivery();
    let raw_plan = plan(&review, &[receipt()]);
    let b = inputs(&files, raw_plan.as_bytes());
    let record = evidence("job-a", &b, "accepted");
    assert_eq!(
        inspect(&review, &b, &record, Some(RECEIPT)).status,
        Status::Pass
    );
    let wrong_revision = DeliveryReview {
        revision: "2".into(),
        ..delivery()
    };
    assert!(evaluate(&wrong_revision, &[receipt()], &b, &BTreeMap::new()).is_err());
    let wrong_check = record.replace("\"checkId\":\"receipt\"", "\"checkId\":\"other\"");
    let finding = inspect(&review, &b, &wrong_check, Some(RECEIPT));
    assert_eq!(
        (finding.status, finding.fields),
        (Status::Unverified, vec!["checkId"])
    );
    let wrong_case = evidence("job-b", &b, "accepted");
    let finding = inspect(&review, &b, &wrong_case, Some(RECEIPT));
    assert_eq!(
        (finding.status, finding.fields),
        (Status::Unverified, vec!["caseId"])
    );
    let changed_plan = format!("{raw_plan} ");
    for (field, changed) in [
        (
            "plan",
            Bytes {
                plan: changed_plan.as_bytes(),
                ..b
            },
        ),
        (
            "pdf",
            Bytes {
                pdf: b"new pdf",
                ..b
            },
        ),
        (
            "plates",
            Bytes {
                plates: b"new guide",
                ..b
            },
        ),
        (
            "job",
            Bytes {
                job: b"new paper",
                ..b
            },
        ),
        (
            "profile",
            Bytes {
                profile: b"new profile",
                ..b
            },
        ),
    ] {
        let finding = inspect(&review, &changed, &record, Some(RECEIPT));
        assert_eq!(
            (finding.status, finding.fields),
            (Status::Unverified, vec![field])
        );
    }
    let swapped = [
        Plate {
            bytes: files[1].bytes,
            ..files[0]
        },
        Plate {
            bytes: files[0].bytes,
            ..files[1]
        },
    ];
    let finding = inspect(
        &review,
        &inputs(&swapped, raw_plan.as_bytes()),
        &record,
        Some(RECEIPT),
    );
    assert_eq!(
        (finding.status, finding.fields),
        (Status::Unverified, vec!["files"])
    );
}

#[test]
fn adr0094_i2_required_needs_a_record_and_the_original_receipt() {
    let files = plates();
    let review = delivery();
    let raw_plan = plan(&review, &[receipt()]);
    let b = inputs(&files, raw_plan.as_bytes());
    let accepted = evidence("job-a", &b, "accepted");
    let rejected = evidence("job-a", &b, "rejected");
    let pending = evaluate(&review, &[receipt()], &b, &BTreeMap::new()).unwrap();
    assert!(!pending.verified);
    assert_eq!(pending.findings[0].status, Status::Unverified);
    assert_eq!(
        inspect(&review, &b, &accepted, None).status,
        Status::Unverified
    );
    assert_eq!(
        inspect(&review, &b, &accepted, Some(b"changed")).status,
        Status::Unverified
    );
    assert_eq!(
        inspect(&review, &b, &rejected, Some(RECEIPT)).status,
        Status::Mismatch
    );
    let empty = DeliveryReview {
        required: vec![],
        ..delivery()
    };
    assert!(evaluate(&empty, &[receipt()], &b, &BTreeMap::new()).is_err());
    let missing_dnp_roles = DeliveryReview {
        dnp: true,
        ..delivery()
    };
    let matching_receipt = BTreeMap::from([(
        "receipt",
        EvidenceFiles {
            json: accepted.as_bytes(),
            receipt: Some(RECEIPT),
        },
    )]);
    assert!(
        evaluate(&review, &[receipt()], &b, &matching_receipt)
            .unwrap()
            .verified
    );
    let error = evaluate(&missing_dnp_roles, &[receipt()], &b, &matching_receipt)
        .err()
        .unwrap();
    assert_eq!(
        error.message(),
        "missing required DNP names and count check"
    );
    let unsupported = Check {
        id: "screen".into(),
        expected: Expected::Unsupported,
        category: Category::Screening,
        ..receipt()
    };
    let more = DeliveryReview {
        required: vec!["receipt".into(), "screen".into()],
        ..delivery()
    };
    let checks = [receipt(), unsupported];
    let raw_plan = plan(&more, &checks);
    let b = inputs(&files, raw_plan.as_bytes());
    let wrong = evaluate(&more, &checks, &b, &BTreeMap::new()).unwrap();
    assert!(!wrong.verified);
    assert_eq!(wrong.findings[1].status, Status::Unsupported);
}

#[test]
fn adr0094_i2_required_compares_exact_measurement_and_conditions() {
    let files = plates();
    let review = DeliveryReview {
        required: vec!["receipt".into(), "density".into()],
        ..delivery()
    };
    let conditions = digest(b"approved instrument, stock, calibration and measurement geometry");
    let check = Check {
        id: "density".into(),
        press: true,
        category: Category::Density,
        plate: Some(b"cyan".to_vec()),
        expected: Expected::Measurement {
            unit: "density".into(),
            conditions,
            value: Rational(1, NonZeroU32::MIN),
            tolerance: Rational(1, NonZeroU32::new(10).unwrap()),
        },
    };
    let checks = [receipt(), check];
    let raw_plan = plan(&review, &checks);
    let inputs = inputs(&files, raw_plan.as_bytes());
    let accepted = evidence("job-a", &inputs, "accepted");
    let template = accepted.replace("\"checkId\":\"receipt\"", "\"checkId\":\"density\"");
    for (value, observed, status) in [
        ("[11,10]", conditions, Status::Pass),
        ("[1101,1000]", conditions, Status::Mismatch),
        ("[11,10]", digest(b"changed instrument"), Status::Unverified),
    ] {
        let measured = format!(
            "{},\"measurement\":{{\"unit\":\"density\",\"conditions\":\"{}\",\"value\":{value}}}}}",
            template.strip_suffix('}').unwrap(),
            hex(&observed)
        );
        let report = evaluate(
            &review,
            &checks,
            &inputs,
            &BTreeMap::from([
                (
                    "receipt",
                    EvidenceFiles {
                        json: accepted.as_bytes(),
                        receipt: Some(RECEIPT),
                    },
                ),
                (
                    "density",
                    EvidenceFiles {
                        json: measured.as_bytes(),
                        receipt: None,
                    },
                ),
            ]),
        )
        .unwrap();
        assert_eq!(report.findings[0].status, status);
        assert_eq!(report.verified, status == Status::Pass);
    }
}

#[test]
fn adr0094_i3_order_reports_the_same_bytes_for_reversed_file_discovery() {
    let files = plates();
    let reversed = [files[1], files[0]];
    let review = delivery();
    let raw_plan = plan(&review, &[receipt()]);
    let b = inputs(&files, raw_plan.as_bytes());
    let record = evidence("job-a", &b, "accepted");
    let records = BTreeMap::from([(
        "receipt",
        EvidenceFiles {
            json: record.as_bytes(),
            receipt: Some(RECEIPT),
        },
    )]);
    let report = |files| {
        evaluate(
            &delivery(),
            &[receipt()],
            &inputs(files, raw_plan.as_bytes()),
            &records,
        )
        .unwrap()
    };
    let first = report(&files);
    assert!(first.verified);
    assert_eq!(first.to_json(), report(&reversed).to_json());
    assert_eq!(first.to_json().matches('\n').count(), 1);
}

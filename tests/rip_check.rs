//! Independent plan and report tests for ADR 0092.

use std::collections::BTreeMap;
use std::process::Command;

use shem::rip_input::check::{Observation, PageSize, Plan, Stage, Value, assemble};
use shem::rip_input::digest;

const PLAN: &[u8] = br#"{
  "version":1,"mode":"pdf","plates":["K","Spot","spot"],"tacPercent":300,
  "checks":[
    {"id":"last","kind":"visual","stage":"press","expected":"accepted"},
    {"id":"lower","kind":"sample","stage":"tiff","point":{"page":2,"plate":"Spot","x":0,"y":0},"expected":12},
    {"id":"right","kind":"sample","stage":"tiff","point":{"page":1,"plate":"spot","x":2,"y":1},"expected":2},
    {"id":"middle","kind":"sample","stage":"tiff","point":{"page":1,"plate":"Spot","x":0,"y":0},"expected":3},
    {"id":"before","kind":"pdfRule","stage":"input","expected":"accepted"}
  ]
}"#;

#[test]
fn adr0092_i1_missing_checks_and_invalid_plans() {
    let plan = Plan::read(PLAN).unwrap();
    let original = std::str::from_utf8(PLAN).unwrap();
    for bad in [
        original.replace("\"id\":\"last\"", "\"id\":\"right\""),
        original.replace("\"id\":\"last\"", "\"id\":\"../last\""),
        original.replace("\"plate\":\"Spot\"", "\"plate\":\"SPOT\""),
        original.replace("\"tacPercent\":300", "\"tacPercent\":401"),
        original.replace("\"pdf\"", "\"unknown\""),
        r#"{"version":1,"mode":"pdf","plates":["K"],"tacPercent":300,"checks":[]}"#.to_owned(),
    ] {
        assert!(Plan::read(bad.as_bytes()).is_err(), "{bad}");
    }
    assert!(
        plan.validate_points(
            &[PageSize {
                width: 2,
                height: 2
            }; 2]
        )
        .is_err()
    );
    plan.validate_points(
        &[PageSize {
            width: 3,
            height: 2,
        }; 2],
    )
    .unwrap();
    let report = assemble(&plan, BTreeMap::new(), &[]).unwrap();
    assert_eq!(report.exit_code(), 1);
    assert!(
        report
            .findings()
            .iter()
            .all(|item| item.status == shem::rip_input::Status::Unverified)
    );
    let later = Observation::actual("right", Value::UInt(2));
    let report = assemble(&plan, BTreeMap::new(), &[later]).unwrap();
    assert_eq!(
        report
            .findings()
            .iter()
            .find(|item| item.id == "right")
            .unwrap()
            .status,
        shem::rip_input::Status::Unverified
    );
    let unknown = Observation::actual("typo", Value::UInt(0));
    assert!(assemble(&plan, BTreeMap::new(), &[unknown]).is_err());
}

#[test]
fn adr0092_i2_order_report_bytes_follow_stage_page_plate_coordinates_and_id() {
    let plan = Plan::read(PLAN).unwrap();
    let inputs = BTreeMap::from([
        ("pdf".to_owned(), digest(b"pdf")),
        ("plan".to_owned(), digest(PLAN)),
    ]);
    let first = [
        Observation::actual("right", Value::UInt(2)),
        Observation::actual("before", Value::Text("accepted".to_owned())),
        Observation::actual("middle", Value::UInt(4)),
    ];
    let reversed: Vec<_> = first.iter().rev().cloned().collect();
    let a = assemble(&plan, inputs.clone(), &first).unwrap();
    let b = assemble(&plan, inputs, &reversed).unwrap();
    assert_eq!(a.to_json(), b.to_json());
    assert_eq!(a.to_json().matches('\n').count(), 1);
    assert_eq!(
        a.findings()
            .iter()
            .map(|item| (item.stage, item.id.as_str()))
            .collect::<Vec<_>>(),
        [
            (Stage::Input, "before"),
            (Stage::Tiff, "middle"),
            (Stage::Tiff, "right"),
            (Stage::Tiff, "lower"),
            (Stage::Press, "last"),
        ]
    );
    assert_eq!(a.exit_code(), 1);
    assert!(!a.to_json().contains("\"offsetResult\""));
}

#[test]
fn adr0092_a1_stages_rip_check_exit_codes() {
    let command = env!("CARGO_BIN_EXE_shem");
    let output = Command::new(command)
        .args(["rip-check", "--help"])
        .output()
        .unwrap();
    assert!(output.status.success());
    let help = String::from_utf8(output.stdout).unwrap();
    assert!(
        help.contains("usage: shem rip-check <input.pdf> --plates <plates.json> --job <job.json>")
    );
    let missing = Command::new(command)
        .args(["rip-check", "absent.pdf"])
        .output()
        .unwrap();
    assert_eq!(missing.status.code(), Some(2));
    assert!(missing.stdout.is_empty());
}

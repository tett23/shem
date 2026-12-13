//! Independent plan and report tests.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;
use std::process::Command;

use shem::rip_input::check::{Observation, PageSize, Plan, Stage, Value, assemble};
use shem::rip_input::digest;

#[allow(dead_code)]
#[path = "../src/json.rs"]
mod json;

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

#[test]
fn adr0102_i1_i2_a1_colorants_research_fixtures() {
    const PDFX4_PLAN: &str = r#"{
        "version":1,"mode":"pdfx4","plates":["C","M","Y","K"],"tacPercent":400,
        "checks":[{"id":"basics","stage":"input","kind":"plateSet","expected":4}]
    }"#;
    let cases: [(&str, &str, &[u32], &[u32]); 2] = [
        (
            "colorants.pdf",
            "af0465078f188892e182a07b735b66c24db66cf645e94991fec4a0cd2d9c73c5",
            &[1, 2, 3, 4, 5, 6],
            &[7, 8, 9, 10],
        ),
        (
            "complete.pdf",
            "b3dc23220ba13235434e6b114b2a220673343f1f0b54281c0a88a271b85593f6",
            &[],
            &[29, 30],
        ),
    ];

    let fixtures =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("docs/research/fixtures/2026-12-13-preflight");
    let scratch = std::env::temp_dir().join(format!("shem-rip-check-0102-{}", std::process::id()));
    let output_dir = scratch.join("output");
    fs::create_dir_all(&output_dir).unwrap();

    let plates_file = scratch.join("plates.json");
    let job_file = scratch.join("job.json");
    let plan_file = scratch.join("plan.json");
    let process_colors = ["C", "M", "Y", "K"];
    let plates = process_colors
        .map(|name| format!(r#""{name}":{{"kind":"gray","bits":8}}"#))
        .join(",");
    let delivery = process_colors
        .map(|name| {
            format!(
                r#""{name}":{{"embeddedScreenRequired":false,"compression":"none","acceptedBits":[8]}}"#
            )
        })
        .join(",");
    fs::write(
        &job_file,
        format!(r#"{{"dpi":72,"box":"media","plates":{{{plates}}},"delivery":{{{delivery}}}}}"#),
    )
    .unwrap();
    fs::write(&plan_file, PDFX4_PLAN).unwrap();

    for (name, sha256, expected_violations, expected_satisfied) in cases {
        let pdf = fixtures.join(name);
        let actual_digest = digest(&fs::read(&pdf).unwrap());
        assert_eq!(
            actual_digest.as_slice(),
            json::hex_bytes(sha256).unwrap(),
            "{name}: input digest differs from the Acrobat research"
        );
        fs::write(
            &plates_file,
            format!(r#"{{"version":1,"pdfSha256":"{sha256}","plates":[]}}"#),
        )
        .unwrap();

        let output = Command::new(env!("CARGO_BIN_EXE_shem"))
            .arg("rip-check")
            .arg(&pdf)
            .arg("--plates")
            .arg(&plates_file)
            .arg("--job")
            .arg(&job_file)
            .arg("--plan")
            .arg(&plan_file)
            .arg("--output")
            .arg(&output_dir)
            .output()
            .unwrap();
        assert_eq!(
            output.status.code(),
            Some(1),
            "{name}: {}",
            String::from_utf8_lossy(&output.stderr)
        );

        let report = json::parse(&output.stdout).expect("rip-check writes a JSON report");
        let conformance = report.object().unwrap()["inputConformance"]
            .object()
            .unwrap();
        assert_eq!(conformance["aggregate"].text(), Some("violation"), "{name}");

        let mut violations = BTreeSet::new();
        let mut satisfied = BTreeSet::new();
        let mut output_intent_violation = false;
        for rule in conformance["rules"].array().unwrap() {
            let rule = rule.object().unwrap();
            let verdict = rule["verdict"].text().unwrap();
            match rule["id"].text().unwrap() {
                "devicen.colorants" => {
                    let pages = match verdict {
                        "violation" => &mut violations,
                        "satisfied" => &mut satisfied,
                        _ => panic!("{name}: unexpected Colorants verdict {verdict}"),
                    };
                    pages.insert(
                        rule["location"].object().unwrap()["page"]
                            .integer::<u32>()
                            .unwrap(),
                    );
                }
                "output-intents" if verdict == "violation" => output_intent_violation = true,
                _ => {}
            }
        }
        assert_eq!(
            violations,
            expected_violations.iter().copied().collect(),
            "{name}: Colorants violation pages"
        );
        assert_eq!(
            satisfied,
            expected_satisfied.iter().copied().collect(),
            "{name}: Colorants satisfied pages"
        );
        assert!(output_intent_violation, "{name}: OutputIntent violation");
    }
    fs::remove_dir_all(scratch).unwrap();
}

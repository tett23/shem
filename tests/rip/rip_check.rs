//! Independent plan and report tests.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;
use std::process::Command;

use shem::rip_input::check::{Observation, PageSize, Plan, Stage, Value, assemble};
use shem::rip_input::digest;

#[allow(dead_code)]
#[path = "../../src/json.rs"]
pub(super) mod json;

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
    prepare_pdfx4_fixtures(&scratch);

    for (name, sha256, expected_violations, expected_satisfied) in cases {
        let report = check_pdfx4_fixture(&scratch, &fixtures.join(name), sha256);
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

fn prepare_pdfx4_fixtures(scratch: &Path) {
    const PDFX4_PLAN: &str = r#"{
        "version":1,"mode":"pdfx4","plates":["C","M","Y","K"],"tacPercent":400,
        "checks":[{"id":"basics","stage":"input","kind":"plateSet","expected":4}]
    }"#;
    let output_dir = scratch.join("output");
    fs::create_dir_all(&output_dir).unwrap();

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
}

fn check_pdfx4_fixture(scratch: &Path, pdf: &Path, sha256: &str) -> json::Value {
    let actual_digest = digest(&fs::read(pdf).unwrap());
    assert_eq!(
        actual_digest.as_slice(),
        json::hex_bytes(sha256).unwrap(),
        "{}: input digest differs from the Acrobat research",
        pdf.display()
    );

    let plates = scratch.join("plates.json");
    fs::write(
        &plates,
        format!(r#"{{"version":1,"pdfSha256":"{sha256}","plates":[]}}"#),
    )
    .unwrap();

    let output = Command::new(env!("CARGO_BIN_EXE_shem"))
        .arg("rip-check")
        .arg(pdf)
        .arg("--plates")
        .arg(plates)
        .arg("--job")
        .arg(scratch.join("job.json"))
        .arg("--plan")
        .arg(scratch.join("plan.json"))
        .arg("--output")
        .arg(scratch.join("output"))
        .output()
        .unwrap();
    assert_eq!(
        output.status.code(),
        Some(1),
        "{}: {}",
        pdf.display(),
        String::from_utf8_lossy(&output.stderr)
    );

    json::parse(&output.stdout).expect("rip-check writes a JSON report")
}

#[test]
fn adr0104_i1_i2_graphics_icc_contrasts() {
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("docs/research/fixtures/2026-12-13-preflight-graphics");
    let scratch = std::env::temp_dir().join(format!("shem-rip-check-0104-{}", std::process::id()));
    prepare_pdfx4_fixtures(&scratch);

    let report = check_pdfx4_fixture(
        &scratch,
        &fixtures.join("shem-op-icc-groups.pdf"),
        "86d4e88a269916b877be153e38158463d6e26523a47d88ef11e17692ca7eee6e",
    );
    let conformance = report.object().unwrap()["inputConformance"]
        .object()
        .unwrap();
    assert_eq!(conformance["aggregate"].text(), Some("violation"));

    let rules = conformance["rules"].array().unwrap();
    let pages = |id, verdict| {
        rules
            .iter()
            .map(|value| value.object().unwrap())
            .filter(|rule| rule["id"].text() == Some(id) && rule["verdict"].text() == Some(verdict))
            .map(|rule| {
                rule["location"].object().unwrap()["page"]
                    .integer::<u32>()
                    .unwrap()
            })
            .collect::<BTreeSet<_>>()
    };
    assert_eq!(
        pages("icc-overprint-mode", "satisfied"),
        BTreeSet::from([2, 4])
    );
    assert_eq!(
        pages("icc-overprint-mode", "violation"),
        BTreeSet::from([3, 5])
    );
    assert_eq!(
        pages("iccbased-output-profile-identity", "violation"),
        BTreeSet::from([11])
    );
    assert_eq!(
        pages("iccbased-output-profile-identity", "satisfied"),
        BTreeSet::from([2])
    );
    let group = "transparency-group-color-space";
    assert_eq!(pages(group, "satisfied"), (1..=11).collect());
    assert!(pages(group, "violation").is_empty());
    assert!(pages(group, "indeterminate").is_empty());
    for (page, object) in [(6, 19), (7, 21), (8, 22), (9, 25)] {
        assert!(
            rules
                .iter()
                .map(|value| value.object().unwrap())
                .any(|rule| {
                    if rule["id"].text() != Some(group)
                        || rule["verdict"].text() != Some("satisfied")
                    {
                        return false;
                    }
                    let location = rule["location"].object().unwrap();
                    location["page"].integer::<u32>() == Some(page)
                        && location["object"].integer::<u32>() == Some(object)
                }),
            "expected transparency group check for page {page}, object {object}"
        );
    }

    let nonisolated = check_pdfx4_fixture(
        &scratch,
        &fixtures.join("shem-op-icc-groups-unisolated.pdf"),
        "8d7358f1fb7c2796851e06d731d60439bc3d03a85a8fe2fcf7a4cd3ba1396ae0",
    );
    let conformance = nonisolated.object().unwrap()["inputConformance"]
        .object()
        .unwrap();
    assert_eq!(conformance["aggregate"].text(), Some("violation"));
    let group_violations: BTreeSet<_> = conformance["rules"]
        .array()
        .unwrap()
        .iter()
        .map(|value| value.object().unwrap())
        .filter(|rule| {
            rule["id"].text() == Some(group) && rule["verdict"].text() == Some("violation")
        })
        .map(|rule| {
            let location = rule["location"].object().unwrap();
            (
                location["page"].integer::<u32>().unwrap(),
                location["object"].integer::<u32>().unwrap(),
            )
        })
        .collect();
    assert_eq!(group_violations, BTreeSet::from([(8, 22)]));

    for (name, sha256, rule, verdict) in [
        (
            "shem-catalog-present.pdf",
            "7f8b029a3dabc3cd2b9cc1e074f60aebb48d29641885f1c4846fbecf97e42e30",
            "output-profile-icc",
            "satisfied",
        ),
        (
            "shem-catalog-missing.pdf",
            "b6290ca2a521c739a896750c4c1996dcbc25d17c9ee5bed30035862d32812daf",
            "output-intents",
            "violation",
        ),
        (
            "shem-catalog-class.pdf",
            "d89a145e848c96c1feba78dae7d6e7f341b17d05a040949e71cef52c7b5177a5",
            "output-profile-icc",
            "violation",
        ),
    ] {
        let report = check_pdfx4_fixture(&scratch, &fixtures.join(name), sha256);
        let conformance = report.object().unwrap()["inputConformance"]
            .object()
            .unwrap();
        assert_eq!(conformance["aggregate"].text(), Some(verdict), "{name}");
        assert!(
            conformance["rules"]
                .array()
                .unwrap()
                .iter()
                .map(|value| value.object().unwrap())
                .any(|finding| {
                    finding["id"].text() == Some(rule) && finding["verdict"].text() == Some(verdict)
                }),
            "{name}: expected {rule} to return {verdict}"
        );
    }

    fs::remove_dir_all(scratch).unwrap();
}

//! Read-only verification of the press evidence named by the plan.

use std::collections::BTreeMap;
use std::io::ErrorKind;
use std::path::Path;

use crate::delivery_evidence as delivery;
use crate::error::Result;
use crate::json::{self, Value as Json};
use crate::offset::{Basis, MeasurementCheck, Metric, Observation as Measured, Rational, Target};
use crate::rip_input::{Digest, Status, digest};

use super::{FileKey, Finding, Kind, Observation, Plan, Stage, Value, builtin};
use crate::rip_input::check::{Structured, bad, read_digest, status_name};

struct Record {
    bytes: Vec<u8>,
    receipt: Option<Vec<u8>>,
}

pub(super) struct Records {
    present: BTreeMap<String, Record>,
    absent: BTreeMap<String, &'static str>,
}

/// Reads only the filenames derived from previously validated check IDs.
pub(super) fn read(dir: &Path, plan: &Plan, inputs: &mut BTreeMap<String, Digest>) -> Records {
    let mut present = BTreeMap::new();
    let mut absent = BTreeMap::new();
    for check in &plan.checks {
        if !matches!(check.stage, Stage::External | Stage::Press) {
            continue;
        }
        let name = format!("{}.json", check.id);
        match std::fs::read(dir.join(&name)) {
            Ok(bytes) => {
                inputs.insert(format!("evidence/{name}"), digest(&bytes));
                let receipt_name = format!("{}.receipt", check.id);
                let receipt = if check.stage == Stage::Press && check.kind == Kind::Visual {
                    std::fs::read(dir.join(&receipt_name)).ok()
                } else {
                    None
                };
                if let Some(original) = &receipt {
                    inputs.insert(format!("evidence/{receipt_name}"), digest(original));
                }
                present.insert(check.id.clone(), Record { bytes, receipt });
            }
            Err(error) if error.kind() == ErrorKind::NotFound => {
                absent.insert(check.id.clone(), "missing evidence");
            }
            Err(_) => {
                absent.insert(check.id.clone(), "cannot read evidence");
            }
        }
    }
    Records { present, absent }
}

pub(super) struct Measurements {
    paper: String,
    targets: BTreeMap<String, Target>,
}

impl Measurements {
    pub(super) fn from_plan(plan: &Plan) -> Result<Self> {
        let Some(offset) = plan
            .json
            .object()
            .and_then(|p| p.get("offset"))
            .and_then(Json::object)
        else {
            return Ok(Self {
                paper: String::new(),
                targets: BTreeMap::new(),
            });
        };
        let paper = offset["paper"]
            .text()
            .expect("validated offset paper")
            .to_owned();
        let mut targets = BTreeMap::new();
        for (id, raw) in offset["measurements"]
            .object()
            .expect("validated measurement checks")
        {
            let check = plan
                .checks
                .iter()
                .find(|c| c.id == *id)
                .expect("validated measurement ID");
            if !matches!(&check.expected, Value::Structured(Structured(expected)) if expected == raw)
            {
                return Err(bad(&format!(
                    "measurement target differs from expected in check {id}"
                )));
            }
            let target =
                target(raw).ok_or_else(|| bad(&format!("invalid measurement target for {id}")))?;
            target.check(&paper, None)?;
            targets.insert(id.clone(), target);
        }
        Ok(Self { paper, targets })
    }

    fn observe(
        &self,
        id: &str,
        target: &Target,
        record: &Record,
        plan: &Plan,
        inputs: &BTreeMap<String, Digest>,
        files: &BTreeMap<FileKey, Vec<u8>>,
    ) -> Result<Observation> {
        let Some(raw) = json::parse(&record.bytes) else {
            return Ok(Observation::unverified(id, "invalid measurement evidence"));
        };
        let Some(raw) = raw.object() else {
            return Ok(Observation::unverified(id, "invalid measurement evidence"));
        };
        let delivery = known_delivery(plan);
        let mut unequal = Vec::new();
        for field in ["plan", "job", "pdf", "plates", "profile"] {
            let required = delivery.is_some() || matches!(field, "plan" | "job");
            if (required || raw.contains_key(field))
                && (inputs.get(field).is_none()
                    || raw
                        .get(field)
                        .and_then(Json::text)
                        .and_then(read_digest)
                        .as_ref()
                        != inputs.get(field))
            {
                unequal.push(field);
            }
        }
        if raw.get("checkId").and_then(Json::text) != Some(id) {
            unequal.push("checkId");
        }
        if let Some(delivery) = delivery
            && raw.get("caseId").and_then(Json::text) != delivery.get("caseId").and_then(Json::text)
        {
            unequal.push("caseId");
        }
        if (delivery.is_some() || raw.contains_key("files"))
            && !delivery::file_hashes_match(
                raw,
                files.keys().map(|key| {
                    (
                        key.page,
                        key.plate.as_slice(),
                        inputs.get(&format!("output/{}", key.path())).copied(),
                    )
                }),
            )
        {
            unequal.push("files");
        }
        if !unequal.is_empty() {
            return Ok(Observation::unverified(
                id,
                format!("different evidence fields: {}", unequal.join(", ")),
            ));
        }
        if delivery.is_some() || raw.contains_key("decision") {
            match raw.get("decision").and_then(Json::text) {
                Some("accepted") => {}
                Some("rejected") => {
                    return Ok(Observation::assessed(
                        id,
                        Status::Mismatch,
                        None,
                        Some("measurement record was rejected".into()),
                    ));
                }
                _ => return Ok(Observation::unverified(id, "pending measurement decision")),
            }
        }
        let Some(basis_value) = raw.get("basis") else {
            return Ok(Observation::unverified(id, "missing measurement basis"));
        };
        let Some(basis) = basis(basis_value) else {
            return Ok(Observation::unverified(id, "invalid measurement basis"));
        };
        let Some(measured_value) = raw.get("measured") else {
            return Ok(Observation::unverified(id, "missing measured value"));
        };
        let Some(metric) = metric(measured_value) else {
            return Ok(Observation::unverified(id, "invalid measured value"));
        };
        let measured = Measured { basis, metric };
        let (status, reason) = match target.check(&self.paper, Some(&measured))? {
            MeasurementCheck::WithinTolerance => (Status::Pass, None),
            MeasurementCheck::OutsideTolerance => (
                Status::Mismatch,
                Some("measurement outside tolerance".to_owned()),
            ),
            MeasurementCheck::Incomparable(fields) => (
                Status::Unverified,
                Some(format!("measurement conditions differ: {fields:?}")),
            ),
            MeasurementCheck::Missing => (Status::Unverified, Some("missing measurement".into())),
        };
        let actual = Value::Structured(Structured(Json::Object(BTreeMap::from([
            ("basis".into(), basis_value.clone()),
            ("measured".into(), measured_value.clone()),
        ]))));
        Ok(Observation::assessed(id, status, Some(actual), reason))
    }
}

fn target(value: &Json) -> Option<Target> {
    let target = json::fields(value, &["basis", "aim", "tolerance"])?;
    Some(Target {
        basis: basis(&target["basis"])?,
        aim: metric(&target["aim"])?,
        tolerance: rational(&target["tolerance"])?,
    })
}

fn basis(value: &Json) -> Option<Basis> {
    let basis = json::fields(
        value,
        &[
            "reference",
            "patch",
            "paper",
            "mode",
            "light",
            "observer",
            "geometry",
            "polarizer",
            "backing",
        ],
    )?;
    let text = |name: &str| {
        Some(
            basis[name]
                .text()
                .filter(|value| !value.trim().is_empty())?
                .to_owned(),
        )
    };
    Some(Basis {
        reference: read_digest(basis["reference"].text()?)?,
        patch: text("patch")?,
        paper: text("paper")?,
        mode: text("mode")?,
        light: text("light")?,
        observer: text("observer")?,
        geometry: text("geometry")?,
        polarizer: basis["polarizer"].boolean()?,
        backing: text("backing")?,
    })
}

fn metric(value: &Json) -> Option<Metric> {
    if let Some(lab) = json::fields(value, &["l", "a", "b"]) {
        return Some(Metric::Lab([
            rational(&lab["l"])?,
            rational(&lab["a"])?,
            rational(&lab["b"])?,
        ]));
    }
    let tvi = json::fields(value, &["inputPercent", "increasePoints"])?;
    Some(Metric::Tvi {
        input_percent: rational(&tvi["inputPercent"])?,
        increase_points: rational(&tvi["increasePoints"])?,
    })
}

fn rational(value: &Json) -> Option<Rational> {
    let [num, den] = value.array()? else {
        return None;
    };
    let den = den.integer::<i64>()?;
    if den <= 0 {
        return None;
    }
    Rational::new(num.integer()?, den).ok()
}

pub(super) struct PressResult {
    pub(super) observations: Vec<Observation>,
    pub(super) delivery: Option<Finding>,
    pub(super) measurements: json::Object,
}

pub(super) fn assess(
    plan: &Plan,
    plan_bytes: &[u8],
    files: &BTreeMap<FileKey, Vec<u8>>,
    records: &Records,
    inputs: &BTreeMap<String, Digest>,
    measurements: &Measurements,
    ready: bool,
) -> Result<PressResult> {
    let (receipt, delivery) = check_delivery(plan, plan_bytes, files, records, inputs, ready)?;
    let mut observations = Vec::new();
    let mut observed_measurements = BTreeMap::new();
    for check in &plan.checks {
        if !matches!(check.stage, Stage::External | Stage::Press) {
            continue;
        }
        let target = measurements.targets.get(&check.id);
        let observation = if receipt
            .as_ref()
            .is_some_and(|receipt| receipt.id == check.id)
        {
            receipt.clone().unwrap()
        } else if !ready {
            Observation::unverified(
                &check.id,
                "a preceding production or TIFF check did not pass",
            )
        } else if let Some(record) = records.present.get(&check.id) {
            match target {
                Some(target) => {
                    measurements.observe(&check.id, target, record, plan, inputs, files)?
                }
                None => Observation::unverified(
                    &check.id,
                    "evidence present; this comparison is not confirmed",
                ),
            }
        } else {
            Observation::unverified(
                &check.id,
                records
                    .absent
                    .get(&check.id)
                    .copied()
                    .unwrap_or("missing evidence"),
            )
        };
        if target.is_some() {
            let status = super::super::Finding::from_check(check, &observation.result).status;
            observed_measurements.insert(check.id.clone(), Json::Text(status_name(status).into()));
        }
        observations.push(observation);
    }
    Ok(PressResult {
        observations,
        delivery,
        measurements: observed_measurements,
    })
}

fn known_delivery(plan: &Plan) -> Option<&json::Object> {
    plan.json.object()?.get("delivery")?.object()
}

fn check_delivery(
    plan: &Plan,
    plan_bytes: &[u8],
    files: &BTreeMap<FileKey, Vec<u8>>,
    records: &Records,
    inputs: &BTreeMap<String, Digest>,
    ready: bool,
) -> Result<(Option<Observation>, Option<Finding>)> {
    let Some(raw) = known_delivery(plan) else {
        return Ok((None, None));
    };
    let summary = |status, reason| {
        Some(builtin(
            "delivery-evidence".into(),
            Stage::Press,
            status,
            reason,
        ))
    };
    let pending = |reason: &str| Ok((None, summary(Status::Unverified, Some(reason.into()))));
    if !ready {
        return pending("delivery inputs or TIFF verification are incomplete");
    }
    let Some(profile) = inputs.get("profile") else {
        return pending("delivery requires one bound output profile");
    };
    // A single job-wide visual check expecting accepted identifies a receipt.
    // The plan format has no role mapping for the other required press checks.
    let [required] = raw["required"].array().expect("validated IDs") else {
        return pending("required press roles cannot be determined from the plan");
    };
    let id = required.text().expect("validated ID");
    let check = plan
        .checks
        .iter()
        .find(|check| check.id == id)
        .expect("validated press ID");
    if check.point.is_some()
        || !raw["exclusions"]
            .array()
            .expect("validated exclusions")
            .is_empty()
    {
        return pending("receipt and plate-specific exclusions require explicit press roles");
    }
    let text = |name| {
        raw.get(name)
            .and_then(Json::text)
            .expect("validated delivery data")
    };
    let hash = |name| read_digest(text(name)).expect("validated digest");
    let review = delivery::DeliveryReview {
        case_id: text("caseId").into(),
        revision: text("revision").into(),
        instruction: hash("instruction"),
        rip_settings: hash("ripSettings"),
        reference: hash("reference"),
        required: vec![id.into()],
        exclusions: Vec::new(),
        dnp: false,
    };
    let required = delivery::Check {
        id: id.into(),
        press: true,
        category: delivery::Category::Receipt,
        plate: None,
        expected: delivery::Expected::Accepted,
    };
    let files: Vec<_> = files
        .iter()
        .map(|(key, bytes)| delivery::Plate {
            page: key.page,
            name: &key.plate,
            bytes,
        })
        .collect();
    let evidence = records
        .present
        .get(id)
        .map(|record| delivery::EvidenceFiles {
            json: &record.bytes,
            receipt: record.receipt.as_deref(),
        });
    let result = delivery::evaluate_plan(
        &review,
        &[required],
        delivery::PlanBytes {
            pdf: inputs["pdf"],
            plates: inputs["plates"],
            job: inputs["job"],
            profile: *profile,
            plan: plan_bytes,
            files: &files,
        },
        &evidence.into_iter().map(|record| (id, record)).collect(),
    )?;
    let finding = result
        .findings
        .into_iter()
        .next()
        .expect("one required receipt");
    let reason = if finding.fields.is_empty() {
        finding.reason.map(str::to_owned)
    } else {
        Some(format!(
            "{}: {}",
            finding.reason.unwrap_or("unconfirmed receipt"),
            finding.fields.join(", ")
        ))
    };
    let actual = match finding.status {
        Status::Pass => Some(Value::Text("accepted".into())),
        Status::Mismatch => Some(Value::Text("rejected".into())),
        _ => None,
    };
    let details = if finding.status == Status::Pass {
        finding.judge.map(|judge| {
            format!(
                "{} ({}) accepted by {judge}",
                result.case_id, result.revision
            )
        })
    } else {
        reason
    };
    Ok((
        Some(Observation::assessed(
            id,
            finding.status,
            actual,
            details.clone(),
        )),
        summary(finding.status, details),
    ))
}

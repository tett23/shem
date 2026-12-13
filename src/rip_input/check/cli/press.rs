//! Read-only verification of the press evidence named by the plan.

use std::collections::{BTreeMap, BTreeSet};
use std::io::ErrorKind;
use std::path::Path;

use crate::delivery_evidence as delivery;
use crate::error::Result;
use crate::json::{self, Value as Json};
use crate::offset::{Basis, MeasurementCheck, Metric, Observation as Measured, Rational, Target};
use crate::rip_input::{Digest, Status, digest};

use super::{FileKey, Finding, Kind, Observation, Plan, Stage, Value, builtin};
use crate::rip_input::check::delivery_scope::{DeliveryPlan, Policy, Scope, is_receipt};
use crate::rip_input::check::{Check, Structured, bad, read_digest, status_name};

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
        let delivery = plan.delivery.as_ref();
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
            && raw.get("caseId").and_then(Json::text) != Some(delivery.case_id.as_str())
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
    pub(super) delivery_result: Option<Json>,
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
    let reviewed = check_delivery(
        plan,
        plan_bytes,
        files,
        records,
        inputs,
        measurements,
        ready,
    )?;
    let mut observations = Vec::new();
    let mut observed_measurements = BTreeMap::new();
    for check in &plan.checks {
        if !matches!(check.stage, Stage::External | Stage::Press) {
            continue;
        }
        let target = measurements.targets.get(&check.id);
        let observation = if let Some(observation) = reviewed.observations.get(&check.id) {
            observation.clone()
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
        delivery: reviewed.summary,
        delivery_result: reviewed.report,
        measurements: observed_measurements,
    })
}

#[derive(Default)]
struct DeliveryResult {
    observations: BTreeMap<String, Observation>,
    summary: Option<Finding>,
    report: Option<Json>,
}

impl DeliveryResult {
    fn summarize(&mut self, review: &DeliveryPlan, status: Status, reason: Option<String>) {
        self.summary = Some(builtin(
            "delivery-evidence".into(),
            Stage::Press,
            status,
            reason,
        ));
        if review.policy != Policy::Legacy || review.scopes.is_some() {
            self.report = Some(review.to_json(status == Status::Pass));
        }
    }
}

fn check_delivery(
    plan: &Plan,
    plan_bytes: &[u8],
    files: &BTreeMap<FileKey, Vec<u8>>,
    records: &Records,
    inputs: &BTreeMap<String, Digest>,
    measurements: &Measurements,
    ready: bool,
) -> Result<DeliveryResult> {
    let mut result = DeliveryResult::default();
    let Some(plan_review) = &plan.delivery else {
        return Ok(result);
    };
    if !ready {
        result.summarize(
            plan_review,
            Status::Unverified,
            Some("delivery inputs or TIFF verification are incomplete".into()),
        );
        return Ok(result);
    }
    let Some(profile) = inputs.get("profile") else {
        result.summarize(
            plan_review,
            Status::Unverified,
            Some("delivery requires one bound output profile".into()),
        );
        return Ok(result);
    };
    let input_files: Vec<_> = files
        .iter()
        .map(|(key, bytes)| delivery::Plate {
            page: key.page,
            name: &key.plate,
            bytes,
        })
        .collect();
    let binding = delivery::Binding::new(&delivery::PlanBytes {
        pdf: inputs["pdf"],
        plates: inputs["plates"],
        job: inputs["job"],
        profile: *profile,
        plan: plan_bytes,
        files: &input_files,
    })?;
    let actual_plates: BTreeSet<_> = files
        .keys()
        .map(|key| delivery::PlateKey {
            page: key.page,
            name: key.plate.clone(),
        })
        .collect();
    let mut statuses = Vec::new();
    let mut legacy_receipt_only = false;
    for id in &plan_review.required {
        let check = plan
            .checks
            .iter()
            .find(|check| check.id == *id)
            .expect("validated press ID");
        let record = records.present.get(id);
        let scope = plan_review
            .scopes
            .as_ref()
            .and_then(|scopes| scopes.get(id));
        let implicit_receipt = plan_review.policy == Policy::Legacy
            && scope.is_none()
            && is_receipt(check)
            && (plan_review.required.len() == 1 || record.is_some_and(|r| r.receipt.is_some()));
        legacy_receipt_only |=
            implicit_receipt && plan_review.required.len() == 1 && !plan_review.has_exclusions();
        let category = match scope {
            Some(Scope::Receipt) => delivery::Category::Receipt,
            Some(Scope::PlateSet) => delivery::Category::NamesAndCount,
            Some(Scope::Plates(role, _)) => *role,
            None if implicit_receipt => delivery::Category::Receipt,
            None => delivery::Category::NamesAndCount,
        };
        let local_measurement = measurements.targets.get(id);
        let expected = match (&check.kind, &check.expected) {
            (Kind::Visual, Value::Text(text))
                if text == "accepted"
                    && (scope.is_some()
                        || implicit_receipt
                        || plan_review.policy == Policy::General) =>
            {
                delivery::Expected::Accepted
            }
            (Kind::PlateSet, Value::PlateSet(_)) => delivery::Expected::Accepted,
            (Kind::Measure, _) if local_measurement.is_some() => delivery::Expected::Accepted,
            (Kind::Measure, Value::Structured(Structured(raw))) => {
                measurement_expectation(raw).unwrap_or(delivery::Expected::Unsupported)
            }
            _ => delivery::Expected::Unsupported,
        };
        let requirements = delivery::Check {
            id: id.clone(),
            press: true,
            category,
            plate: None,
            expected,
        };
        let evidence = record.map(|record| delivery::EvidenceFiles {
            json: &record.bytes,
            receipt: record.receipt.as_deref(),
        });
        let finding = delivery::finding(
            id,
            &requirements,
            &plan_review.case_id,
            &binding,
            evidence.as_ref(),
        );
        let observation = if let (Status::Pass, Some(target), Some(record)) =
            (finding.status, local_measurement, record)
        {
            measurements.observe(id, target, record, plan, inputs, files)?
        } else {
            delivery_observation(check, finding, &actual_plates, plan_review)
        };
        let resolved = super::super::Finding::from_check(check, &observation.result);
        statuses.push((resolved.status, resolved.reason));
        result.observations.insert(id.clone(), observation);
    }
    let legacy_ambiguous = plan_review.policy == Policy::Legacy && !legacy_receipt_only;
    let first_failure = statuses.iter().find(|(status, _)| *status != Status::Pass);
    let (status, reason) = if legacy_ambiguous {
        (
            Status::Unverified,
            Some(
                "legacy delivery does not declare a verification policy and complete press scopes"
                    .into(),
            ),
        )
    } else if let Some((status, reason)) = first_failure {
        let summary = if plan_review.policy == Policy::Dnp {
            Status::Unverified
        } else {
            *status
        };
        (summary, reason.clone())
    } else {
        (
            Status::Pass,
            statuses.into_iter().find_map(|(_, reason)| reason),
        )
    };
    result.summarize(plan_review, status, reason);
    Ok(result)
}

fn measurement_expectation(value: &Json) -> Option<delivery::Expected> {
    let fields = json::fields(value, &["unit", "conditions", "value", "tolerance"])?;
    let unit = fields["unit"].text()?;
    let tolerance = delivery::read_rational(&fields["tolerance"])?;
    if unit.trim().is_empty() || tolerance.0 < 0 {
        return None;
    }
    Some(delivery::Expected::Measurement {
        unit: unit.into(),
        conditions: read_digest(fields["conditions"].text()?)?,
        value: delivery::read_rational(&fields["value"])?,
        tolerance,
    })
}

fn delivery_observation(
    check: &Check,
    finding: delivery::Finding,
    plates: &BTreeSet<delivery::PlateKey>,
    review: &DeliveryPlan,
) -> Observation {
    let reason = if finding.fields.is_empty() {
        finding.reason.map(str::to_owned)
    } else {
        Some(format!(
            "{}: {}",
            finding.reason.unwrap_or("unconfirmed evidence"),
            finding.fields.join(", ")
        ))
    };
    if finding.status == Status::Pass {
        if let Value::PlateSet(expected) = &check.expected {
            let (status, reason) = if expected == plates {
                (Status::Pass, None)
            } else {
                (
                    Status::Mismatch,
                    Some("evidence plate set differs from expected".into()),
                )
            };
            return Observation::assessed(
                &check.id,
                status,
                Some(Value::PlateSet(plates.clone())),
                reason,
            );
        }
        let details = finding.judge.map(|judge| {
            format!(
                "{} ({}) accepted by {judge}",
                review.case_id, review.revision
            )
        });
        let actual = (check.kind == Kind::Visual).then(|| Value::Text("accepted".into()));
        return Observation::assessed(&check.id, Status::Pass, actual, details);
    }
    if review.policy == Policy::Legacy && finding.status == Status::Unsupported {
        return Observation::unverified(
            &check.id,
            if finding.evidence.is_some() {
                "evidence present; this comparison is not confirmed"
            } else {
                "missing evidence"
            },
        );
    }
    let rejected = finding.reason == Some("rejected") && check.kind == Kind::Visual;
    Observation::assessed(
        &check.id,
        finding.status,
        rejected.then(|| Value::Text("rejected".into())),
        reason,
    )
}

//! Read-only checks of press records for a fixed delivery case (ADR 0094).

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write;
use std::num::NonZeroU32;

use crate::error::{Error, Result};
use crate::json;
use crate::rip_input::{Digest, Status, digest};

pub struct DeliveryReview {
    pub case_id: String,
    pub revision: String,
    pub instruction: Digest,
    pub rip_settings: Digest,
    pub reference: Digest,
    pub required: Vec<String>,
    pub exclusions: Vec<Exclusion>,
    pub dnp: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Category {
    NamesAndCount,
    Density,
    Registration,
    Screening,
    Polarity,
    Receipt,
}

const PLATE_CHECKS: [Category; 4] = [
    Category::Density,
    Category::Registration,
    Category::Screening,
    Category::Polarity,
];

impl Category {
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::NamesAndCount => "namesAndCount",
            Self::Density => "density",
            Self::Registration => "registration",
            Self::Screening => "screening",
            Self::Polarity => "polarity",
            Self::Receipt => "receipt",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Exclusion {
    /// The decoded bytes of the PDF plate name.
    pub plate: Vec<u8>,
    pub check: Category,
    pub clause: String,
}

pub struct Check {
    pub id: String,
    pub press: bool,
    pub category: Category,
    /// The decoded bytes of the PDF plate name, if the check is plate-specific.
    pub plate: Option<Vec<u8>>,
    pub expected: Expected,
}

pub enum Expected {
    /// A visual check whose expected response is `accepted`.
    Accepted,
    Measurement {
        unit: String,
        conditions: Digest,
        value: Rational,
        tolerance: Rational,
    },
    Unsupported,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rational(pub i64, pub NonZeroU32);

impl Rational {
    fn within(self, aim: Self, tolerance: Self) -> bool {
        let a = i128::from(self.1.get());
        let b = i128::from(aim.1.get());
        let delta = (i128::from(self.0) * b - i128::from(aim.0) * a).unsigned_abs();
        let max = u128::from(tolerance.0.unsigned_abs())
            * u128::from(self.1.get())
            * u128::from(aim.1.get());
        delta
            .checked_mul(u128::from(tolerance.1.get()))
            .is_some_and(|value| value <= max)
    }
}

/// Identifies one output plate using the page and the decoded PDF name.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct PlateKey {
    pub page: NonZeroU32,
    pub name: Vec<u8>,
}

impl PlateKey {
    pub(crate) fn read_set(value: &json::Value) -> Option<BTreeSet<Self>> {
        let values = value.array()?;
        let mut keys = BTreeSet::new();
        for value in values {
            let fields = json::fields(value, &["page", "plateHex"])?;
            let key = Self {
                page: NonZeroU32::new(fields["page"].integer()?)?,
                name: read_hex(fields["plateHex"].text()?)?,
            };
            if key.name.is_empty() || !keys.insert(key) {
                return None;
            }
        }
        (!keys.is_empty()).then_some(keys)
    }

    pub(crate) fn set_json(keys: &BTreeSet<Self>) -> json::Value {
        json::Value::Array(
            keys.iter()
                .map(|key| {
                    json::Value::Object(BTreeMap::from([
                        ("page".into(), json::Value::Number(key.page.to_string())),
                        ("plateHex".into(), json::Value::Text(hex(&key.name))),
                    ]))
                })
                .collect(),
        )
    }
}

#[derive(Clone, Copy)]
pub struct Plate<'a> {
    pub page: NonZeroU32,
    pub name: &'a [u8],
    pub bytes: &'a [u8],
}

#[derive(Clone, Copy)]
pub struct Bytes<'a> {
    pub pdf: &'a [u8],
    pub plates: &'a [u8],
    pub job: &'a [u8],
    pub profile: &'a [u8],
    /// The exact original plan bytes from which the caller read the review and checks.
    pub plan: &'a [u8],
    pub instruction: &'a [u8],
    pub rip_settings: &'a [u8],
    pub reference: &'a [u8],
    pub files: &'a [Plate<'a>],
}

/// Inputs available to the RIP checker after matching an approved plan.
/// The instruction, settings and reference digests are bound by that plan.
pub(crate) struct PlanBytes<'a> {
    pub(crate) pdf: Digest,
    pub(crate) plates: Digest,
    pub(crate) job: Digest,
    pub(crate) profile: Digest,
    pub(crate) plan: &'a [u8],
    pub(crate) files: &'a [Plate<'a>],
}

#[derive(Clone, Copy)]
pub struct EvidenceFiles<'a> {
    pub json: &'a [u8],
    pub receipt: Option<&'a [u8]>,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Finding {
    pub id: String,
    pub status: Status,
    pub reason: Option<&'static str>,
    pub fields: Vec<&'static str>,
    pub evidence: Option<Digest>,
    pub receipt: Option<Digest>,
    pub judge: Option<String>,
}

pub struct Report {
    pub case_id: String,
    pub revision: String,
    pub instruction: Digest,
    pub rip_settings: Digest,
    pub reference: Digest,
    pub verified: bool,
    pub exclusions: Vec<Exclusion>,
    pub findings: Vec<Finding>,
    inputs: Binding,
}

#[derive(Debug)]
struct FileHash {
    page: NonZeroU32,
    name: Vec<u8>,
    sha256: Digest,
}

pub(crate) struct Binding {
    plan: Digest,
    pdf: Digest,
    plates: Digest,
    job: Digest,
    profile: Digest,
    files: BTreeMap<(NonZeroU32, Vec<u8>), Digest>,
}

impl Binding {
    pub(crate) fn new(bytes: &PlanBytes<'_>) -> Result<Self> {
        let mut files = BTreeMap::new();
        for plate in bytes.files {
            if plate.name.is_empty()
                || files
                    .insert((plate.page, plate.name.to_vec()), digest(plate.bytes))
                    .is_some()
            {
                return Err(Error::new("empty or duplicate delivery file key"));
            }
        }
        if files.is_empty() {
            return Err(Error::new("the delivery has no plate files"));
        }
        Ok(Self {
            plan: digest(bytes.plan),
            pdf: bytes.pdf,
            plates: bytes.plates,
            job: bytes.job,
            profile: bytes.profile,
            files,
        })
    }

    fn fields(&self) -> [(&'static str, Digest); 5] {
        [
            ("plan", self.plan),
            ("pdf", self.pdf),
            ("plates", self.plates),
            ("job", self.job),
            ("profile", self.profile),
        ]
    }
}

/// Joins the original delivery inputs and externally supplied evidence.
/// The typed review and checks are read from the plan whose bytes are supplied
/// in `inputs`. File names in `files` are decoded PDF names.
pub fn evaluate(
    review: &DeliveryReview,
    checks: &[Check],
    inputs: &Bytes<'_>,
    records: &BTreeMap<&str, EvidenceFiles<'_>>,
) -> Result<Report> {
    for (key, expected, bytes) in [
        ("instruction", review.instruction, inputs.instruction),
        ("ripSettings", review.rip_settings, inputs.rip_settings),
        ("reference", review.reference, inputs.reference),
    ] {
        if digest(bytes) != expected {
            return Err(Error::new(format!("delivery plan does not match {key}")));
        }
    }
    evaluate_plan(
        review,
        checks,
        PlanBytes {
            pdf: digest(inputs.pdf),
            plates: digest(inputs.plates),
            job: digest(inputs.job),
            profile: digest(inputs.profile),
            plan: inputs.plan,
            files: inputs.files,
        },
        records,
    )
}

pub(crate) fn evaluate_plan(
    review: &DeliveryReview,
    checks: &[Check],
    inputs: PlanBytes<'_>,
    records: &BTreeMap<&str, EvidenceFiles<'_>>,
) -> Result<Report> {
    let binding = Binding::new(&inputs)?;
    let required = validate(review, checks, &inputs)?;
    let findings: Vec<_> = required
        .into_iter()
        .map(|(id, check)| finding(id, check, &review.case_id, &binding, records.get(id)))
        .collect();
    let verified = !review.dnp && findings.iter().all(|item| item.status == Status::Pass);
    let mut exclusions = review.exclusions.clone();
    exclusions.sort();
    Ok(Report {
        case_id: review.case_id.clone(),
        revision: review.revision.clone(),
        instruction: review.instruction,
        rip_settings: review.rip_settings,
        reference: review.reference,
        verified,
        exclusions,
        findings,
        inputs: binding,
    })
}

fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
}

fn plan_matches(
    review: &DeliveryReview,
    required: &BTreeMap<&str, &Check>,
    bytes: &[u8],
) -> Option<()> {
    let json = json::parse(bytes)?;
    let plan = json.object()?;
    let delivery = plan.get("delivery")?.object()?;
    // This adapter accepts the original typed review. A scoped plan must
    // not be evaluated by callers that have not declared its scopes.
    if delivery.contains_key("policy")
        || delivery.contains_key("scopes")
        || delivery.get("exclusions")?.array()?.iter().any(|item| {
            item.object()
                .is_some_and(|item| item.contains_key("page") || item.contains_key("role"))
        })
    {
        return None;
    }
    for (field, value) in [("caseId", &review.case_id), ("revision", &review.revision)] {
        if delivery.get(field)?.text()? != value {
            return None;
        }
    }
    for (field, value) in [
        ("instruction", review.instruction),
        ("ripSettings", review.rip_settings),
        ("reference", review.reference),
    ] {
        if read_digest(delivery.get(field)?)? != value {
            return None;
        }
    }
    let ids = delivery.get("required")?.array()?;
    if ids.len() != review.required.len()
        || ids
            .iter()
            .zip(&review.required)
            .any(|(actual, expected)| actual.text() != Some(expected))
    {
        return None;
    }
    let exclusions = delivery.get("exclusions")?.array()?;
    if exclusions.len() != review.exclusions.len() {
        return None;
    }
    for (actual, expected) in exclusions.iter().zip(&review.exclusions) {
        let actual = actual.object()?;
        if read_hex(actual.get("plateHex")?.text()?)? != expected.plate
            || actual.get("check")?.text()? != expected.check.name()
            || actual.get("clause")?.text()? != expected.clause
        {
            return None;
        }
    }
    let mut seen = BTreeSet::new();
    for check in plan.get("checks")?.array()? {
        let check = check.object()?;
        let id = check.get("id")?.text()?;
        if !seen.insert(id) {
            return None;
        }
        let Some(expected) = required.get(id) else {
            continue;
        };
        if check.get("stage")?.text()? != "press" {
            return None;
        }
        match &expected.expected {
            Expected::Accepted => {
                if check.get("kind")?.text()? != "visual"
                    || check.get("expected")?.text()? != "accepted"
                {
                    return None;
                }
            }
            Expected::Measurement {
                unit,
                conditions,
                value,
                tolerance,
            } => {
                if check.get("kind")?.text()? != "measure" {
                    return None;
                }
                let expected = check.get("expected")?.object()?;
                if expected.get("unit")?.text()? != unit
                    || read_digest(expected.get("conditions")?)? != *conditions
                    || read_rational(expected.get("value")?)? != *value
                    || read_rational(expected.get("tolerance")?)? != *tolerance
                {
                    return None;
                }
            }
            Expected::Unsupported => {}
        }
    }
    required.keys().all(|id| seen.contains(id)).then_some(())
}

fn validate<'c>(
    review: &DeliveryReview,
    checks: &'c [Check],
    inputs: &PlanBytes<'_>,
) -> Result<BTreeMap<&'c str, &'c Check>> {
    if review.case_id.trim().is_empty()
        || review.revision.trim().is_empty()
        || review.required.is_empty()
    {
        return Err(Error::new(
            "missing delivery case, revision or required checks",
        ));
    }
    let names: BTreeSet<_> = inputs.files.iter().map(|file| file.name).collect();
    let mut by_id = BTreeMap::new();
    for check in checks {
        if !valid_id(&check.id) || by_id.insert(check.id.as_str(), check).is_some() {
            return Err(Error::new("invalid or duplicate delivery check ID"));
        }
    }
    let mut required = BTreeMap::new();
    let mut assigned = BTreeSet::new();
    for id in &review.required {
        let check = *by_id
            .get(id.as_str())
            .ok_or_else(|| Error::new("unknown required delivery check"))?;
        if !check.press || required.insert(check.id.as_str(), check).is_some() {
            return Err(Error::new(
                "required delivery checks must be unique press checks",
            ));
        }
        if check
            .plate
            .as_deref()
            .is_some_and(|plate| !names.contains(plate))
        {
            return Err(Error::new("the delivery check names an unknown plate"));
        }
        match &check.expected {
            Expected::Accepted => {}
            Expected::Measurement {
                unit, tolerance, ..
            } if !unit.trim().is_empty() && tolerance.0 >= 0 => {}
            Expected::Unsupported if check.category != Category::Receipt => {}
            _ => return Err(Error::new("invalid required delivery check expectation")),
        }
        if check.category == Category::Receipt
            && (!matches!(check.expected, Expected::Accepted) || check.plate.is_some())
        {
            return Err(Error::new(
                "receipt must be a job-wide visual check expecting accepted",
            ));
        }
        assigned.insert((check.category, check.plate.as_deref()));
    }
    let mut excluded = BTreeSet::new();
    for item in &review.exclusions {
        let plate = item.plate.as_slice();
        if item.clause.trim().is_empty()
            || !names.contains(plate)
            || !PLATE_CHECKS.contains(&item.check)
            || assigned.contains(&(item.check, Some(plate)))
            || !excluded.insert((item.check, plate))
        {
            return Err(Error::new(
                "invalid, conflicting or duplicate delivery exclusion",
            ));
        }
    }
    if !assigned.contains(&(Category::Receipt, None)) {
        return Err(Error::new("missing required receipt check"));
    }
    if review.dnp {
        if !assigned.contains(&(Category::NamesAndCount, None)) {
            return Err(Error::new("missing required DNP names and count check"));
        }
        for name in names {
            for category in PLATE_CHECKS {
                if !assigned.contains(&(category, Some(name)))
                    && !excluded.contains(&(category, name))
                {
                    return Err(Error::new(format!(
                        "missing required DNP plate check {}",
                        category.name()
                    )));
                }
            }
        }
    }
    plan_matches(review, &required, inputs.plan)
        .ok_or_else(|| Error::new("delivery checks do not match the original plan"))?;
    Ok(required)
}

fn unverified(id: &str) -> Finding {
    Finding {
        id: id.to_owned(),
        status: Status::Unverified,
        reason: None,
        fields: Vec::new(),
        evidence: None,
        receipt: None,
        judge: None,
    }
}

pub(crate) fn finding(
    id: &str,
    check: &Check,
    case_id: &str,
    binding: &Binding,
    record: Option<&EvidenceFiles<'_>>,
) -> Finding {
    let mut result = unverified(id);
    if let Some(record) = record {
        result.evidence = Some(digest(record.json));
        result.receipt = record.receipt.map(digest);
    }
    if matches!(check.expected, Expected::Unsupported) {
        result.status = Status::Unsupported;
        result.reason = Some("unsupportedCheck");
        return result;
    }
    let Some(record) = record else {
        result.reason = Some("missingEvidence");
        return result;
    };
    let Some(value) = json::parse(record.json) else {
        result.reason = Some("invalidEvidence");
        return result;
    };
    let Some(evidence) = value.object() else {
        result.reason = Some("invalidEvidence");
        return result;
    };
    for (field, expected) in [("caseId", case_id), ("checkId", id)] {
        if evidence.get(field).and_then(json::Value::text) != Some(expected) {
            result.fields.push(field);
        }
    }
    for (field, expected) in binding.fields() {
        if evidence.get(field).and_then(read_digest) != Some(expected) {
            result.fields.push(field);
        }
    }
    if !file_hashes_match(
        evidence,
        binding
            .files
            .iter()
            .map(|((page, name), digest)| (*page, name.as_slice(), Some(*digest))),
    ) {
        result.fields.push("files");
    }
    if !result.fields.is_empty() {
        result.reason = Some("differentInputs");
        return result;
    }
    if check.category == Category::Receipt {
        let wanted = evidence.get("receipt").and_then(read_digest);
        if wanted.is_none() || wanted != result.receipt {
            result.reason = Some("unverifiedReceipt");
            result.fields.push("receipt");
            return result;
        }
    }
    result.judge = evidence
        .get("judge")
        .and_then(json::Value::text)
        .filter(|name| !name.trim().is_empty())
        .map(str::to_owned);
    if result.judge.is_none() {
        result.reason = Some("missingJudge");
        result.fields.push("judge");
        return result;
    }
    match evidence.get("decision").and_then(json::Value::text) {
        Some("rejected") => {
            result.status = Status::Mismatch;
            result.reason = Some("rejected");
        }
        Some("accepted") => {
            (result.status, result.reason) = compare(&check.expected, evidence, &mut result.fields);
        }
        _ => result.reason = Some("pendingDecision"),
    }
    result
}

pub(crate) fn file_hashes_match<'a>(
    evidence: &json::Object,
    expected: impl ExactSizeIterator<Item = (NonZeroU32, &'a [u8], Option<Digest>)>,
) -> bool {
    let Some(files) = evidence.get("files").and_then(json::Value::array) else {
        return false;
    };
    files.len() == expected.len()
        && files
            .iter()
            .zip(expected)
            .all(|(value, (page, name, sha))| {
                let Some(file) = read_file(value) else {
                    return false;
                };
                file.page == page && file.name == name && Some(file.sha256) == sha
            })
}

fn read_file(value: &json::Value) -> Option<FileHash> {
    let file = value.object()?;
    Some(FileHash {
        page: NonZeroU32::new(file.get("page")?.integer()?)?,
        name: read_hex(file.get("plateHex")?.text()?)?,
        sha256: read_digest(file.get("sha256")?)?,
    })
}

fn read_digest(value: &json::Value) -> Option<Digest> {
    let text = value.text()?;
    if text.len() != 64 {
        return None;
    }
    read_hex(text)?.try_into().ok()
}

fn read_hex(text: &str) -> Option<Vec<u8>> {
    let nibble = |byte| match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        _ => None,
    };
    let (bytes, suffix) = text.as_bytes().as_chunks::<2>();
    if !suffix.is_empty() {
        return None;
    }
    bytes
        .iter()
        .map(|&[a, b]| Some(nibble(a)? << 4 | nibble(b)?))
        .collect()
}

fn compare(
    expected: &Expected,
    record: &json::Object,
    fields: &mut Vec<&'static str>,
) -> (Status, Option<&'static str>) {
    let Expected::Measurement {
        unit,
        conditions,
        value,
        tolerance,
    } = expected
    else {
        return (Status::Pass, None);
    };
    let Some(measured) = record.get("measurement").and_then(json::Value::object) else {
        return (Status::Unverified, Some("missingMeasurement"));
    };
    if measured.get("unit").and_then(json::Value::text) != Some(unit) {
        fields.push("unit");
    }
    if measured.get("conditions").and_then(read_digest) != Some(*conditions) {
        fields.push("conditions");
    }
    if !fields.is_empty() {
        return (Status::Unverified, Some("differentMeasurementConditions"));
    }
    let measured = measured.get("value").and_then(read_rational);
    match measured {
        Some(actual) if actual.within(*value, *tolerance) => (Status::Pass, None),
        Some(_) => (Status::Mismatch, Some("measurementOutOfTolerance")),
        None => (Status::Unverified, Some("missingMeasurement")),
    }
}

pub(crate) fn read_rational(value: &json::Value) -> Option<Rational> {
    let [numerator, denominator] = value.array()? else {
        return None;
    };
    Some(Rational(
        numerator.integer()?,
        NonZeroU32::new(denominator.integer()?)?,
    ))
}

fn hex(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        write!(out, "{b:02x}").unwrap();
    }
    out
}

fn status_name(status: Status) -> &'static str {
    match status {
        Status::Pass => "pass",
        Status::Mismatch => "mismatch",
        Status::Unsupported => "unsupported",
        Status::Unverified => "unverified",
    }
}

impl Report {
    /// Stable UTF-8 JSON, with file keys sorted by page and decoded name.
    pub fn to_json(&self) -> String {
        let mut out = String::from("{\"caseId\":");
        json::quote(&mut out, &self.case_id);
        out.push_str(",\"revision\":");
        json::quote(&mut out, &self.revision);
        write!(out, ",\"instruction\":\"{}\",\"ripSettings\":\"{}\",\"reference\":\"{}\",\"verified\":{},\"inputs\":{{",
            hex(&self.instruction), hex(&self.rip_settings), hex(&self.reference), self.verified).unwrap();
        for (index, (field, hash)) in self.inputs.fields().into_iter().enumerate() {
            if index > 0 {
                out.push(',');
            }
            write!(out, "\"{field}\":\"{}\"", hex(&hash)).unwrap();
        }
        out.push_str(",\"files\":[");
        for (index, ((page, name), hash)) in self.inputs.files.iter().enumerate() {
            if index > 0 {
                out.push(',');
            }
            write!(
                out,
                "{{\"page\":{page},\"plateHex\":\"{}\",\"sha256\":\"{}\"}}",
                hex(name),
                hex(hash)
            )
            .unwrap();
        }
        out.push_str("]},\"exclusions\":[");
        for (index, item) in self.exclusions.iter().enumerate() {
            if index > 0 {
                out.push(',');
            }
            write!(
                out,
                "{{\"plateHex\":\"{}\",\"check\":\"{}\",\"clause\":",
                hex(&item.plate),
                item.check.name()
            )
            .unwrap();
            json::quote(&mut out, &item.clause);
            out.push('}');
        }
        out.push_str("],\"findings\":[");
        for (index, item) in self.findings.iter().enumerate() {
            if index > 0 {
                out.push(',');
            }
            out.push_str("{\"id\":");
            json::quote(&mut out, &item.id);
            write!(out, ",\"status\":\"{}\"", status_name(item.status)).unwrap();
            if let Some(reason) = item.reason {
                write!(out, ",\"reason\":\"{reason}\"").unwrap();
            }
            out.push_str(",\"fields\":[");
            for (index, field) in item.fields.iter().enumerate() {
                if index > 0 {
                    out.push(',');
                }
                json::quote(&mut out, field);
            }
            out.push(']');
            for (key, digest) in [("evidence", item.evidence), ("receipt", item.receipt)] {
                if let Some(digest) = digest {
                    write!(out, ",\"{key}\":\"{}\"", hex(&digest)).unwrap();
                }
            }
            if let Some(judge) = &item.judge {
                out.push_str(",\"judge\":");
                json::quote(&mut out, judge);
            }
            out.push('}');
        }
        out.push_str("]}\n");
        out
    }
}

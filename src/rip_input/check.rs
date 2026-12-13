//! Plans and deterministic reports for RIP verification (ADR 0092).

mod cli;

pub(crate) use cli::run;

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write;
use std::num::NonZeroU32;

use crate::error::{Error, Result};
use crate::json::{self, Value as Json};
use crate::rip::RipMode;

use super::{Digest, Status};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Stage {
    Input,
    Contone,
    Screen,
    Tiff,
    External,
    Press,
}

impl Stage {
    fn parse(stage: &str) -> Option<Self> {
        Some(match stage {
            "input" => Self::Input,
            "contone" => Self::Contone,
            "screen" => Self::Screen,
            "tiff" => Self::Tiff,
            "external" => Self::External,
            "press" => Self::Press,
            _ => return None,
        })
    }

    fn name(self) -> &'static str {
        match self {
            Self::Input => "input",
            Self::Contone => "contone",
            Self::Screen => "screen",
            Self::Tiff => "tiff",
            Self::External => "external",
            Self::Press => "press",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    PlateSet,
    PdfRule,
    Tint16,
    Tac,
    Dot,
    Sample,
    Tag,
    Digest,
    Visual,
    Measure,
}

impl Kind {
    fn parse(kind: &str) -> Option<Self> {
        Some(match kind {
            "plateSet" => Self::PlateSet,
            "pdfRule" => Self::PdfRule,
            "tint16" => Self::Tint16,
            "tac" => Self::Tac,
            "dot" => Self::Dot,
            "sample" => Self::Sample,
            "tag" => Self::Tag,
            "digest" => Self::Digest,
            "visual" => Self::Visual,
            "measure" => Self::Measure,
            _ => return None,
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Structured(Json);

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Value {
    UInt(u64),
    Text(String),
    Digest(Digest),
    Reject { code: String, location: String },
    Structured(Structured),
}

impl Value {
    fn from_json(kind: Kind, expected: &Json) -> Option<Self> {
        if kind == Kind::Digest {
            return expected.text().and_then(read_digest).map(Self::Digest);
        }
        if let Some(text) = expected.text() {
            return Some(Self::Text(text.to_owned()));
        }
        if let Some(integer) = expected.integer() {
            return Some(Self::UInt(integer));
        }
        if let Some(reject) = json::fields(expected, &["code", "location"]) {
            return Some(Self::Reject {
                code: reject["code"].text()?.to_owned(),
                location: reject["location"].text()?.to_owned(),
            });
        }
        let object = expected.object()?;
        if (object.contains_key("basis")
            && (object.contains_key("aim") || object.contains_key("measured")))
            || (object.contains_key("unit")
                && object.contains_key("value")
                && object.contains_key("tolerance"))
        {
            return Some(Self::Structured(Structured(expected.clone())));
        }
        None
    }

    fn write_json(&self, out: &mut String) {
        match self {
            Self::UInt(value) => write!(out, "{value}").unwrap(),
            Self::Text(text) => json::quote(out, text),
            Self::Digest(digest) => json::quote(out, &hex(digest)),
            Self::Reject { code, location } => {
                out.push_str("{\"code\":");
                json::quote(out, code);
                out.push_str(",\"location\":");
                json::quote(out, location);
                out.push('}');
            }
            Self::Structured(Structured(value)) => json::write(out, value),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Point {
    pub page: NonZeroU32,
    pub plate: Vec<u8>,
    pub coordinates: Option<(u32, u32)>,
}

impl Point {
    fn from_json(point: &Json) -> Option<Self> {
        let fields = json::fields(point, &["page", "plate", "x", "y"])?;
        Some(Self {
            page: NonZeroU32::new(fields["page"].integer()?)?,
            plate: nonempty(fields["plate"].text()?)?.as_bytes().to_vec(),
            coordinates: Some((fields["x"].integer()?, fields["y"].integer()?)),
        })
    }

    fn write_json(&self, out: &mut String) {
        write!(out, "{{\"page\":{}", self.page).unwrap();
        if let Ok(plate) = std::str::from_utf8(&self.plate) {
            out.push_str(",\"plate\":");
            json::quote(out, plate);
        } else {
            out.push_str(",\"plateHex\":");
            json::quote(out, &hex(&self.plate));
        }
        if let Some((x, y)) = self.coordinates {
            write!(out, ",\"x\":{x},\"y\":{y}").unwrap();
        }
        out.push('}');
    }
}

struct Check {
    id: String,
    kind: Kind,
    stage: Stage,
    point: Option<Point>,
    expected: Value,
}

impl Check {
    fn from_json(check: &Json, plates: &BTreeMap<Vec<u8>, usize>) -> Option<Self> {
        let fields = check.object()?;
        let point = fields.get("point").map(Point::from_json);
        let point = match point {
            Some(point) => Some(point?),
            None => None,
        };
        let keys = ["id", "kind", "stage", "point", "expected"];
        if fields.keys().any(|key| !keys.contains(&key.as_str()))
            || point
                .as_ref()
                .is_some_and(|p| !plates.contains_key(&p.plate))
        {
            return None;
        }
        let id = fields.get("id")?.text()?;
        let kind = Kind::parse(fields.get("kind")?.text()?)?;
        if !valid_id(id)
            || (matches!(kind, Kind::Tint16 | Kind::Dot | Kind::Sample) && point.is_none())
        {
            return None;
        }
        let expected = Value::from_json(kind, fields.get("expected")?)?;
        match kind {
            Kind::Tint16 | Kind::Sample if !matches!(expected, Value::UInt(n) if n <= u64::from(u16::MAX)) =>
            {
                return None;
            }
            Kind::Dot if !matches!(expected, Value::UInt(0 | 1)) => return None,
            _ => {}
        }
        Some(Self {
            id: id.to_owned(),
            kind,
            stage: Stage::parse(fields.get("stage")?.text()?)?,
            point,
            expected,
        })
    }
}

pub struct Plan {
    mode: RipMode,
    plates: BTreeMap<Vec<u8>, usize>,
    tac_percent: u16,
    checks: Vec<Check>,
    json: Json,
}

#[derive(Clone, Copy)]
pub struct PageSize {
    pub width: u32,
    pub height: u32,
}

impl Plan {
    pub fn read(bytes: &[u8]) -> Result<Self> {
        let json = json::parse(bytes).ok_or_else(|| bad("expected a UTF-8 JSON object"))?;
        let fields = json.object().ok_or_else(|| bad("expected an object"))?;
        let keys = [
            "version",
            "mode",
            "plates",
            "tacPercent",
            "offset",
            "delivery",
            "checks",
        ];
        if fields.keys().any(|key| !keys.contains(&key.as_str()))
            || fields.get("version").and_then(Json::integer::<u8>) != Some(1)
        {
            return Err(bad("unknown fields or version other than 1"));
        }
        let mode = match fields.get("mode").and_then(Json::text) {
            Some("pdf") => RipMode::Pdf,
            Some("pdfx4") => RipMode::PdfX4,
            _ => return Err(bad("mode must be pdf or pdfx4")),
        };
        let tac_percent = fields
            .get("tacPercent")
            .and_then(Json::integer::<u16>)
            .filter(|n| *n <= 400)
            .ok_or_else(|| bad("tacPercent must be an integer from 0 to 400"))?;
        let names = fields
            .get("plates")
            .and_then(Json::array)
            .filter(|names| !names.is_empty())
            .ok_or_else(|| bad("plates must be a nonempty array"))?;
        let mut plates = BTreeMap::new();
        for (index, plate) in names.iter().enumerate() {
            let name = plate
                .text()
                .and_then(nonempty)
                .ok_or_else(|| bad("a plate name must be nonempty text"))?;
            if plates.insert(name.as_bytes().to_vec(), index).is_some() {
                return Err(bad("duplicate plate name"));
            }
        }
        for key in ["offset", "delivery"] {
            if fields.get(key).is_some_and(|v| v.object().is_none()) {
                return Err(bad(&format!("{key} must be an object")));
            }
        }
        let raw = fields
            .get("checks")
            .and_then(Json::array)
            .filter(|checks| !checks.is_empty())
            .ok_or_else(|| bad("checks must be a nonempty array"))?;
        let mut checks = Vec::with_capacity(raw.len());
        let mut seen = BTreeSet::new();
        for (index, value) in raw.iter().enumerate() {
            let check = Check::from_json(value, &plates)
                .ok_or_else(|| bad(&format!("invalid check at index {index}")))?;
            if !seen.insert(check.id.clone()) {
                return Err(bad("duplicate check ID"));
            }
            checks.push(check);
        }
        if let Some(offset) = fields.get("offset").and_then(Json::object) {
            validate_offset(offset, &plates, &checks)?;
        }
        if let Some(delivery) = fields.get("delivery").and_then(Json::object) {
            validate_delivery(delivery, &plates, &checks)?;
        }
        Ok(Self {
            mode,
            plates,
            tac_percent,
            checks,
            json,
        })
    }

    pub fn validate_points(&self, pages: &[PageSize]) -> Result<()> {
        for check in &self.checks {
            if let Some(p) = &check.point {
                let page = pages.get(p.page.get() as usize - 1);
                if !page
                    .zip(p.coordinates)
                    .is_some_and(|(page, (x, y))| x < page.width && y < page.height)
                {
                    return Err(bad(&format!(
                        "coordinates outside the page in check {}",
                        check.id
                    )));
                }
            }
        }
        Ok(())
    }

    fn write_json(&self, out: &mut String) {
        let fields = self.json.object().expect("validated plan");
        write!(
            out,
            "{{\"version\":1,\"mode\":\"{}\",\"plates\":",
            match self.mode {
                RipMode::Pdf => "pdf",
                RipMode::PdfX4 => "pdfx4",
            }
        )
        .unwrap();
        json::write(out, &fields["plates"]);
        write!(out, ",\"tacPercent\":{}", self.tac_percent).unwrap();
        for key in ["offset", "delivery"] {
            if let Some(value) = fields.get(key) {
                write!(out, ",\"{key}\":").unwrap();
                json::write(out, value);
            }
        }
        out.push_str(",\"checks\":[");
        let raw = fields["checks"].array().expect("validated checks");
        for (index, (check, raw)) in self.checks.iter().zip(raw).enumerate() {
            if index > 0 {
                out.push(',');
            }
            let kind = &raw.object().expect("validated check")["kind"];
            out.push_str("{\"id\":");
            json::quote(out, &check.id);
            out.push_str(",\"kind\":");
            json::write(out, kind);
            write!(out, ",\"stage\":\"{}\"", check.stage.name()).unwrap();
            if let Some(point) = &check.point {
                out.push_str(",\"point\":");
                point.write_json(out);
            }
            out.push_str(",\"expected\":");
            check.expected.write_json(out);
            out.push('}');
        }
        out.push_str("]}");
    }

    fn has_offset(&self) -> bool {
        self.json
            .object()
            .is_some_and(|value| value.contains_key("offset"))
    }
}

fn validate_offset(
    offset: &json::Object,
    plates: &BTreeMap<Vec<u8>, usize>,
    checks: &[Check],
) -> Result<()> {
    let keys = [
        "stock",
        "paper",
        "press",
        "inkSet",
        "order",
        "screens",
        "measurements",
    ];
    if let Some(field) = offset.keys().find(|field| !keys.contains(&field.as_str())) {
        return Err(bad(&format!("unknown offset field {field}")));
    }
    if !matches!(
        offset.get("stock").and_then(Json::text),
        Some("coated" | "other")
    ) || !matches!(
        offset.get("press").and_then(Json::text),
        Some("sheet" | "heatsetWeb")
    ) || ["paper", "inkSet"].iter().any(|key| {
        offset
            .get(*key)
            .and_then(Json::text)
            .and_then(nonempty)
            .is_none()
    }) {
        return Err(bad("offset stock, paper, press and inkSet are required"));
    }
    let order = offset
        .get("order")
        .and_then(Json::array)
        .ok_or_else(|| bad("offset order must list the plates"))?;
    let sorted = order
        .iter()
        .map(|value| value.text().map(str::as_bytes))
        .collect::<Option<BTreeSet<_>>>();
    if order.len() != plates.len()
        || !sorted.is_some_and(|names| names.into_iter().eq(plates.keys().map(Vec::as_slice)))
    {
        return Err(bad("offset order must contain each plate once"));
    }
    let screens = offset
        .get("screens")
        .and_then(Json::object)
        .ok_or_else(|| bad("offset screens must be an object"))?;
    if screens
        .iter()
        .any(|(name, value)| !plates.contains_key(name.as_bytes()) || value.object().is_none())
    {
        return Err(bad("invalid offset screen or unknown plate"));
    }
    let measurements = offset
        .get("measurements")
        .and_then(Json::object)
        .ok_or_else(|| bad("offset measurements must be an object"))?;
    if measurements.iter().any(|(id, value)| {
        value.object().is_none()
            || !checks.iter().any(|check| {
                check.id == *id && check.stage == Stage::Press && check.kind == Kind::Measure
            })
    }) {
        return Err(bad("an offset measurement must name a press measure check"));
    }
    Ok(())
}

fn validate_delivery(
    delivery: &json::Object,
    plates: &BTreeMap<Vec<u8>, usize>,
    checks: &[Check],
) -> Result<()> {
    let keys = [
        "caseId",
        "revision",
        "instruction",
        "ripSettings",
        "reference",
        "required",
        "exclusions",
    ];
    if let Some(field) = delivery
        .keys()
        .find(|field| !keys.contains(&field.as_str()))
    {
        return Err(bad(&format!("unknown delivery field {field}")));
    }
    for field in ["caseId", "revision"] {
        if delivery
            .get(field)
            .and_then(Json::text)
            .and_then(nonempty)
            .is_none()
        {
            return Err(bad(&format!("missing delivery {field}")));
        }
    }
    for field in ["instruction", "ripSettings", "reference"] {
        if delivery
            .get(field)
            .and_then(Json::text)
            .and_then(read_digest)
            .is_none()
        {
            return Err(bad(&format!("invalid delivery {field} digest")));
        }
    }
    let ids = delivery
        .get("required")
        .and_then(Json::array)
        .filter(|ids| !ids.is_empty())
        .ok_or_else(|| bad("delivery required must be a nonempty array"))?;
    let mut seen = BTreeSet::new();
    let mut receipt = false;
    for id in ids {
        let id = id
            .text()
            .ok_or_else(|| bad("required delivery ID must be text"))?;
        let check = checks
            .iter()
            .find(|check| check.id == id && check.stage == Stage::Press)
            .ok_or_else(|| bad("required delivery ID must refer to a press check"))?;
        if !seen.insert(id) {
            return Err(bad("duplicate required delivery ID"));
        }
        receipt |= check.kind == Kind::Visual
            && matches!(&check.expected, Value::Text(s) if s == "accepted");
    }
    if !receipt {
        return Err(bad(
            "delivery requires a visual press check expecting accepted",
        ));
    }
    let exclusions = delivery
        .get("exclusions")
        .and_then(Json::array)
        .ok_or_else(|| bad("delivery exclusions must be an array"))?;
    let mut excluded = BTreeSet::new();
    for item in exclusions {
        let fields = json::fields(item, &["plateHex", "check", "clause"])
            .ok_or_else(|| bad("delivery exclusion requires plateHex, check and clause"))?;
        let plate = fields["plateHex"]
            .text()
            .and_then(json::hex_bytes)
            .filter(|name| plates.contains_key(name))
            .ok_or_else(|| bad("invalid excluded plate name"))?;
        let check = fields["check"]
            .text()
            .and_then(nonempty)
            .ok_or_else(|| bad("missing excluded check"))?;
        if fields["clause"].text().and_then(nonempty).is_none() || !excluded.insert((plate, check))
        {
            return Err(bad("missing exclusion clause or duplicate exclusion"));
        }
    }
    Ok(())
}

fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
}

fn nonempty(text: &str) -> Option<&str> {
    (!text.is_empty()).then_some(text)
}

fn bad(message: &str) -> Error {
    Error::new(format!("invalid RIP check plan: {message}"))
}

fn read_digest(text: &str) -> Option<Digest> {
    if text.len() != 64 {
        return None;
    }
    json::hex_bytes(text)?.try_into().ok()
}

fn hex(bytes: &[u8]) -> String {
    let mut text = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        write!(text, "{b:02x}").unwrap();
    }
    text
}

#[derive(Clone)]
enum ResultValue {
    Actual(Value),
    Unverified(String),
    Unsupported(String),
    Assessed {
        status: Status,
        actual: Option<Value>,
        reason: Option<String>,
    },
}

#[derive(Clone)]
pub struct Observation {
    id: String,
    result: ResultValue,
}

impl Observation {
    pub fn actual(id: impl Into<String>, actual: Value) -> Self {
        Self {
            id: id.into(),
            result: ResultValue::Actual(actual),
        }
    }

    pub fn unverified(id: impl Into<String>, reason: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            result: ResultValue::Unverified(reason.into()),
        }
    }

    pub fn unsupported(id: impl Into<String>, reason: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            result: ResultValue::Unsupported(reason.into()),
        }
    }

    fn assessed(id: &str, status: Status, actual: Option<Value>, reason: Option<String>) -> Self {
        Self {
            id: id.to_owned(),
            result: ResultValue::Assessed {
                status,
                actual,
                reason,
            },
        }
    }
}

pub struct Finding {
    pub id: String,
    pub stage: Stage,
    pub point: Option<Point>,
    pub status: Status,
    pub expected: Value,
    pub actual: Option<Value>,
    pub count: u64,
    pub reason: Option<String>,
}

impl Finding {
    fn from_check(check: &Check, observation: &ResultValue) -> Self {
        let (status, actual, reason) = match observation {
            ResultValue::Actual(value) if *value == check.expected => {
                (Status::Pass, Some(value.clone()), None)
            }
            ResultValue::Actual(value) => (
                Status::Mismatch,
                Some(value.clone()),
                Some("observed value differs".into()),
            ),
            ResultValue::Unverified(reason) => (Status::Unverified, None, Some(reason.clone())),
            ResultValue::Unsupported(reason) => (Status::Unsupported, None, Some(reason.clone())),
            ResultValue::Assessed {
                status,
                actual,
                reason,
            } => (*status, actual.clone(), reason.clone()),
        };
        Self {
            id: check.id.clone(),
            stage: check.stage,
            point: check.point.clone(),
            status,
            expected: check.expected.clone(),
            actual,
            count: u64::from(status == Status::Mismatch),
            reason,
        }
    }
}

pub struct Report<'a> {
    plan: &'a Plan,
    inputs: BTreeMap<String, Digest>,
    findings: Vec<Finding>,
    offset: Option<Json>,
    conformance: Option<super::pdfx4::InputReport>,
    rip_capability: Option<Status>,
}

/// Resolve planned checks against independent observations. Absence of an
/// observation is unverified. It cannot satisfy a dependent check.
pub fn assemble<'a>(
    plan: &'a Plan,
    inputs: BTreeMap<String, Digest>,
    observed: &[Observation],
) -> Result<Report<'a>> {
    let mut by_id = BTreeMap::new();
    for item in observed {
        if by_id.insert(item.id.as_str(), &item.result).is_some() {
            return Err(bad("duplicate observation ID"));
        }
    }
    let unavailable = ResultValue::Unverified("not measured".into());
    let mut findings: Vec<_> = plan
        .checks
        .iter()
        .map(|check| {
            Finding::from_check(
                check,
                by_id.remove(check.id.as_str()).unwrap_or(&unavailable),
            )
        })
        .collect();
    if !by_id.is_empty() {
        return Err(bad("observation ID is absent from the plan"));
    }
    let input_stopped = findings.iter().any(|finding| {
        finding.stage == Stage::Input
            && (!matches!(finding.status, Status::Pass)
                || matches!(finding.actual, Some(Value::Reject { .. })))
    });
    if input_stopped {
        for finding in &mut findings {
            if finding.stage != Stage::Input && finding.status == Status::Pass {
                finding.status = Status::Unverified;
                finding.actual = None;
                finding.reason = Some("preceding input check did not complete successfully".into());
            }
        }
    }
    sort_findings(plan, &mut findings);
    let offset = plan
        .has_offset()
        .then(|| json::parse(br#"{"ink":"unverified","screens":{},"measurements":{}}"#).unwrap());
    Ok(Report {
        plan,
        inputs,
        findings,
        offset,
        conformance: None,
        rip_capability: None,
    })
}

type FindingKey<'a> = (Stage, u32, usize, &'a [u8], Option<(u32, u32)>, &'a str);

fn sort_findings(plan: &Plan, findings: &mut [Finding]) {
    fn key<'a>(plan: &Plan, item: &'a Finding) -> FindingKey<'a> {
        let (page, order, name, yx) = item.point.as_ref().map_or((0, 0, &[][..], None), |p| {
            (
                p.page.get(),
                plan.plates.get(&p.plate).copied().unwrap_or(usize::MAX),
                p.plate.as_slice(),
                p.coordinates.map(|(x, y)| (y, x)),
            )
        });
        (item.stage, page, order, name, yx, &item.id)
    }
    findings.sort_by(|a, b| key(plan, a).cmp(&key(plan, b)));
}

fn status_name(status: Status) -> &'static str {
    match status {
        Status::Pass => "pass",
        Status::Mismatch => "mismatch",
        Status::Unsupported => "unsupported",
        Status::Unverified => "unverified",
    }
}

impl Report<'_> {
    pub fn findings(&self) -> &[Finding] {
        &self.findings
    }

    pub fn exit_code(&self) -> i32 {
        i32::from(
            self.findings.iter().any(|item| item.status != Status::Pass)
                || self
                    .conformance
                    .as_ref()
                    .is_some_and(|report| report.rejection().is_some()),
        )
    }

    pub fn to_json(&self) -> String {
        let mut out = format!(
            "{{\"version\":1,\"tool\":\"shem {}\",\"inputs\":{{",
            env!("CARGO_PKG_VERSION")
        );
        for (index, (name, digest)) in self.inputs.iter().enumerate() {
            if index > 0 {
                out.push(',');
            }
            json::quote(&mut out, name);
            write!(out, ":\"{}\"", hex(digest)).unwrap();
        }
        out.push_str("},\"plan\":");
        self.plan.write_json(&mut out);
        out.push_str(",\"findings\":[");
        for (index, item) in self.findings.iter().enumerate() {
            if index > 0 {
                out.push(',');
            }
            out.push_str("{\"id\":");
            json::quote(&mut out, &item.id);
            write!(out, ",\"stage\":\"{}\"", item.stage.name()).unwrap();
            if let Some(p) = &item.point {
                out.push_str(",\"point\":");
                p.write_json(&mut out);
            }
            write!(
                out,
                ",\"status\":\"{}\",\"expected\":",
                status_name(item.status)
            )
            .unwrap();
            item.expected.write_json(&mut out);
            if let Some(actual) = &item.actual {
                out.push_str(",\"actual\":");
                actual.write_json(&mut out);
            }
            write!(out, ",\"count\":{}", item.count).unwrap();
            if let Some(reason) = &item.reason {
                out.push_str(",\"reason\":");
                json::quote(&mut out, reason);
            }
            out.push('}');
        }
        out.push(']');
        if let Some(offset) = &self.offset {
            out.push_str(",\"offsetResult\":");
            json::write(&mut out, offset);
        }
        if let Some(conformance) = &self.conformance {
            out.push_str(",\"inputConformance\":");
            json::write(&mut out, &conformance.json());
        }
        if let Some(capability) = self.rip_capability {
            out.push_str(",\"production\":{\"ripCapability\":");
            json::quote(&mut out, status_name(capability));
            out.push_str(",\"deliveryChecks\":[");
            for (index, finding) in self
                .findings
                .iter()
                .filter(|finding| finding.stage == Stage::Press)
                .enumerate()
            {
                if index != 0 {
                    out.push(',');
                }
                out.push_str("{\"id\":");
                json::quote(&mut out, &finding.id);
                out.push_str(",\"status\":");
                json::quote(&mut out, status_name(finding.status));
                out.push('}');
            }
            out.push_str("]}");
        }
        out.push_str("}\n");
        out
    }
}

//! The declared scopes and coverage of a RIP delivery plan.

use std::collections::{BTreeMap, BTreeSet};

use crate::delivery_evidence::{Category, PlateKey};
use crate::error::Result;
use crate::json::{self, Value as Json};

use super::{Check, Kind, Stage, Value, bad, read_digest};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Policy {
    Legacy,
    General,
    Dnp,
}

impl Policy {
    pub(super) fn name(self) -> &'static str {
        match self {
            Self::Legacy => "legacy",
            Self::General => "general",
            Self::Dnp => "dnp",
        }
    }
}

#[derive(PartialEq, Eq)]
pub(super) enum Scope {
    PlateSet,
    Receipt,
    Plates(Category, BTreeSet<PlateKey>),
}

pub(super) struct DeliveryPlan {
    pub(super) case_id: String,
    pub(super) revision: String,
    pub(super) required: Vec<String>,
    pub(super) policy: Policy,
    pub(super) scopes: Option<BTreeMap<String, Scope>>,
    exclusions: Vec<Exclusion>,
}

#[derive(PartialEq, Eq, PartialOrd, Ord)]
struct Exclusion {
    page: Option<std::num::NonZeroU32>,
    name: Vec<u8>,
    role: Option<Category>,
    check: String,
    clause: String,
}

const PLATE_ROLES: [Category; 4] = [
    Category::Density,
    Category::Registration,
    Category::Screening,
    Category::Polarity,
];

fn plate_role(value: &Json) -> Option<Category> {
    Some(match value.text()? {
        "density" => Category::Density,
        "registration" => Category::Registration,
        "screen" => Category::Screening,
        "polarity" => Category::Polarity,
        _ => return None,
    })
}

fn role_name(category: Category) -> &'static str {
    match category {
        Category::Screening => "screen",
        _ => category.name(),
    }
}

impl Scope {
    fn read(value: &Json, check: &Check) -> Option<Self> {
        let fields = value.object()?;
        let role = fields.get("role")?;
        match role.text()? {
            "plateSet"
                if fields.len() == 1
                    && check.point.is_none()
                    && check.kind == Kind::PlateSet
                    && matches!(check.expected, Value::PlateSet(_)) =>
            {
                Some(Self::PlateSet)
            }
            "receipt" if fields.len() == 1 && is_receipt(check) => Some(Self::Receipt),
            _ if fields.len() == 2 && matches!(check.kind, Kind::Visual | Kind::Measure) => {
                let category = plate_role(role)?;
                let plates = PlateKey::read_set(fields.get("plates")?)?;
                if let Some(point) = &check.point
                    && (plates.len() != 1
                        || !plates.contains(&PlateKey {
                            page: point.page,
                            name: point.plate.clone(),
                        }))
                {
                    return None;
                }
                Some(Self::Plates(category, plates))
            }
            _ => None,
        }
    }
}

pub(super) fn is_receipt(check: &Check) -> bool {
    check.kind == Kind::Visual
        && check.point.is_none()
        && matches!(&check.expected, Value::Text(s) if s == "accepted")
}

fn text<'a>(object: &'a json::Object, key: &str) -> Option<&'a str> {
    object
        .get(key)?
        .text()
        .filter(|text| !text.trim().is_empty())
}

impl Exclusion {
    fn read(value: &Json, plates: &BTreeMap<Vec<u8>, usize>) -> Option<Self> {
        let item = value.object()?;
        let keys = ["plateHex", "check", "clause", "role", "page"];
        if item.keys().any(|key| !keys.contains(&key.as_str())) {
            return None;
        }
        let name = json::hex_bytes(text(item, "plateHex")?)?;
        if !plates.contains_key(&name) {
            return None;
        }
        let (role, page) = match (item.get("role"), item.get("page")) {
            (None, None) => (None, None),
            (Some(role), Some(page)) => (
                Some(plate_role(role)?),
                Some(std::num::NonZeroU32::new(page.integer()?)?),
            ),
            _ => return None,
        };
        Some(Self {
            page,
            name,
            role,
            check: text(item, "check")?.to_owned(),
            clause: text(item, "clause")?.to_owned(),
        })
    }

    fn key(&self) -> Option<(Category, PlateKey)> {
        Some((
            self.role?,
            PlateKey {
                page: self.page?,
                name: self.name.clone(),
            },
        ))
    }

    fn to_json(&self) -> Json {
        let mut item = BTreeMap::from([
            ("plateHex".into(), Json::Text(super::hex(&self.name))),
            ("check".into(), Json::Text(self.check.clone())),
            ("clause".into(), Json::Text(self.clause.clone())),
        ]);
        if let Some((role, key)) = self.key() {
            item.insert("role".into(), Json::Text(role_name(role).into()));
            item.insert("page".into(), Json::Number(key.page.to_string()));
        }
        Json::Object(item)
    }
}

impl DeliveryPlan {
    pub(super) fn read(
        delivery: &json::Object,
        plates: &BTreeMap<Vec<u8>, usize>,
        checks: &[Check],
    ) -> Result<Self> {
        let keys = [
            "caseId",
            "revision",
            "instruction",
            "ripSettings",
            "reference",
            "required",
            "exclusions",
            "policy",
            "scopes",
        ];
        if let Some(field) = delivery
            .keys()
            .find(|field| !keys.contains(&field.as_str()))
        {
            return Err(bad(&format!("unknown delivery field {field}")));
        }
        let policy = match delivery.get("policy") {
            None => Policy::Legacy,
            Some(value) => match value.text() {
                Some("general") => Policy::General,
                Some("dnp") => Policy::Dnp,
                _ => return Err(bad("delivery policy must be general or dnp")),
            },
        };
        let required = delivery
            .get("required")
            .and_then(Json::array)
            .filter(|ids| !ids.is_empty())
            .ok_or_else(|| bad("delivery required must be a nonempty array"))?;
        let mut selected = BTreeMap::new();
        let mut ids = Vec::with_capacity(required.len());
        for value in required {
            let id = value
                .text()
                .ok_or_else(|| bad("required delivery ID must be text"))?;
            let check = checks
                .iter()
                .find(|check| check.id == id && check.stage == Stage::Press)
                .ok_or_else(|| bad("required delivery ID must refer to a press check"))?;
            if selected.insert(id, check).is_some() {
                return Err(bad("duplicate required delivery ID"));
            }
            ids.push(id.to_owned());
        }
        let scopes = if let Some(raw) = delivery.get("scopes") {
            let raw = raw
                .object()
                .ok_or_else(|| bad("delivery scopes must be an object"))?;
            if !raw.keys().map(String::as_str).eq(selected.keys().copied()) {
                return Err(bad("delivery scopes must match all required IDs"));
            }
            let scopes = raw
                .iter()
                .map(|(id, value)| {
                    let scope = Scope::read(value, selected[id.as_str()])
                        .ok_or_else(|| bad(&format!("invalid delivery scope for {id}")))?;
                    let unknown_plate = match &scope {
                        Scope::Plates(_, keys) => {
                            keys.iter().any(|key| !plates.contains_key(&key.name))
                        }
                        _ => false,
                    };
                    if unknown_plate {
                        return Err(bad("delivery scope names an unknown plate"));
                    }
                    Ok((id.clone(), scope))
                })
                .collect::<Result<BTreeMap<_, _>>>()?;
            Some(scopes)
        } else {
            if policy == Policy::Dnp {
                return Err(bad("DNP delivery requires scopes"));
            }
            None
        };
        // The prior format required a visual check that could represent a receipt.
        if policy == Policy::Legacy
            && scopes.is_none()
            && !selected.values().any(|check| {
                check.kind == Kind::Visual
                    && matches!(&check.expected, Value::Text(s) if s == "accepted")
            })
        {
            return Err(bad(
                "delivery requires a visual press check expecting accepted",
            ));
        }
        if policy == Policy::Dnp {
            let values = scopes.as_ref().expect("DNP scopes checked").values();
            if values
                .clone()
                .filter(|scope| matches!(scope, Scope::Receipt))
                .count()
                != 1
                || !values.clone().any(|scope| matches!(scope, Scope::PlateSet))
            {
                return Err(bad(
                    "DNP delivery requires a plate set check and exactly one receipt check",
                ));
            }
        }

        let policy = if policy == Policy::Legacy && scopes.is_some() {
            Policy::General
        } else {
            policy
        };
        let raw_exclusions = delivery
            .get("exclusions")
            .and_then(Json::array)
            .ok_or_else(|| bad("delivery exclusions must be an array"))?;
        let mut exclusions = Vec::new();
        let mut seen = BTreeSet::new();
        for item in raw_exclusions {
            let item =
                Exclusion::read(item, plates).ok_or_else(|| bad("invalid delivery exclusion"))?;
            if !seen.insert((
                item.page,
                item.name.clone(),
                item.role,
                item.role.is_none().then(|| item.check.clone()),
            )) {
                return Err(bad("duplicate delivery exclusion"));
            }
            if policy == Policy::Dnp && item.key().is_none() {
                return Err(bad("DNP delivery exclusions require role and page"));
            }
            exclusions.push(item);
        }
        exclusions.sort();
        let string = |name| {
            text(delivery, name)
                .map(str::to_owned)
                .ok_or_else(|| bad(&format!("missing delivery {name}")))
        };
        for name in ["instruction", "ripSettings", "reference"] {
            if text(delivery, name).and_then(read_digest).is_none() {
                return Err(bad(&format!("invalid delivery {name} digest")));
            }
        }
        Ok(Self {
            case_id: string("caseId")?,
            revision: string("revision")?,
            required: ids,
            policy,
            scopes,
            exclusions,
        })
    }

    pub(super) fn validate_pages(&self, pages: usize, checks: &[Check]) -> Result<()> {
        let valid_page = |key: &PlateKey| key.page.get() as usize <= pages;
        let Some(scopes) = &self.scopes else {
            return if self
                .exclusions
                .iter()
                .filter_map(Exclusion::key)
                .all(|(_, key)| valid_page(&key))
            {
                Ok(())
            } else {
                Err(bad("delivery exclusion names an unknown page"))
            };
        };
        let mut assigned = BTreeSet::new();
        for (id, scope) in scopes {
            match scope {
                Scope::Plates(role, keys) => {
                    if keys.iter().any(|key| !valid_page(key)) {
                        return Err(bad("delivery scope names an unknown page"));
                    }
                    assigned.extend(keys.iter().cloned().map(|key| (*role, key)));
                }
                Scope::PlateSet => {
                    let check = checks
                        .iter()
                        .find(|check| check.id == *id)
                        .expect("validated ID");
                    if let Value::PlateSet(keys) = &check.expected
                        && keys.iter().any(|key| !valid_page(key))
                    {
                        return Err(bad("expected plate set names an unknown page"));
                    }
                }
                Scope::Receipt => {}
            }
        }
        for (role, key) in self.exclusions.iter().filter_map(Exclusion::key) {
            if !valid_page(&key) || !assigned.insert((role, key)) {
                return Err(bad("unknown or conflicting delivery exclusion"));
            }
        }
        Ok(())
    }

    pub(super) fn validate_coverage(&self, plates: &BTreeSet<PlateKey>) -> Result<()> {
        if self.policy != Policy::Dnp {
            return Ok(());
        }
        let mut assigned: BTreeMap<Category, BTreeSet<_>> = BTreeMap::new();
        for scope in self.scopes.as_ref().expect("validated DNP scopes").values() {
            if let Scope::Plates(role, keys) = scope {
                assigned
                    .entry(*role)
                    .or_default()
                    .extend(keys.iter().cloned());
            }
        }
        for (role, key) in self.exclusions.iter().filter_map(Exclusion::key) {
            assigned.entry(role).or_default().insert(key);
        }
        for role in PLATE_ROLES {
            if assigned.get(&role) != Some(plates) {
                return Err(bad(&format!(
                    "missing required DNP scope for {}",
                    role_name(role)
                )));
            }
        }
        Ok(())
    }

    pub(super) fn has_exclusions(&self) -> bool {
        !self.exclusions.is_empty()
    }

    pub(super) fn to_json(&self, verified: bool) -> Json {
        Json::Object(BTreeMap::from([
            ("caseId".into(), Json::Text(self.case_id.clone())),
            ("revision".into(), Json::Text(self.revision.clone())),
            ("policy".into(), Json::Text(self.policy.name().into())),
            ("verified".into(), Json::Bool(verified)),
            (
                "exclusions".into(),
                Json::Array(self.exclusions.iter().map(Exclusion::to_json).collect()),
            ),
        ]))
    }
}

//! The optional content configurations of ISO 15930-7:2010 clause 6.24
//! (docs/adr/0150).

use crate::pdf::{Dict, Document, Object};

use super::{PdfRuleResult, Verdict, catalog_object};

const AS: &str = "optional-content.AS";
const NAME: &str = "optional-content.Name";

/// A configuration, or the reason why it cannot be read, by the object that
/// holds it.
type Configuration = (Option<u32>, Result<Dict, &'static str>);

pub(super) fn inspect(doc: &Document) -> Vec<PdfRuleResult> {
    let configurations = configurations(doc);
    if configurations.is_empty() {
        return [AS, NAME]
            .map(|id| finding(id, None, Verdict::NotApplicable, None))
            .into();
    }
    configurations
        .into_iter()
        .flat_map(|(object, configuration)| {
            let configuration = match configuration {
                Ok(configuration) => configuration,
                Err(reason) => {
                    return [AS, NAME]
                        .map(|id| finding(id, object, Verdict::Indeterminate, Some(reason)));
                }
            };
            let (automatic, reason) = match doc.get(&configuration, "AS") {
                Ok(None) => (Verdict::Satisfied, None),
                Ok(Some(_)) => (
                    Verdict::Violation,
                    Some("an optional content configuration has AS"),
                ),
                Err(_) => (
                    Verdict::Indeterminate,
                    Some("cannot read AS of an optional content configuration"),
                ),
            };
            let automatic = finding(AS, object, automatic, reason);
            let (name, reason) = match doc.get(&configuration, "Name") {
                Ok(Some(Object::String(_))) => (Verdict::Satisfied, None),
                Ok(_) => (
                    Verdict::Violation,
                    Some("an optional content configuration has no Name"),
                ),
                Err(_) => (
                    Verdict::Indeterminate,
                    Some("cannot read Name of an optional content configuration"),
                ),
            };
            [automatic, finding(NAME, object, name, reason)]
        })
        .collect()
}

fn finding(
    id: &'static str,
    object: Option<u32>,
    verdict: Verdict,
    reason: Option<&str>,
) -> PdfRuleResult {
    PdfRuleResult::normative(id, "6.24", None, object, verdict, reason.map(Into::into))
}

/// `D` and the entries of `Configs`; none without `OCProperties`.
fn configurations(doc: &Document) -> Vec<Configuration> {
    const PROPERTIES: &str = "cannot read OCProperties";
    const DEFAULT: &str = "cannot read D of OCProperties";
    const OTHERS: &str = "cannot read Configs of OCProperties";

    let owner = catalog_object(doc);
    let Ok(catalog) = doc.catalog() else {
        return vec![(owner, Err("cannot read the catalog"))];
    };
    let Some(properties) = catalog.get(b"OCProperties".as_slice()) else {
        return Vec::new();
    };
    let (properties, owner) = match doc.resolve_with_ref(properties) {
        Ok((Object::Null, _)) => return Vec::new(),
        Ok((Object::Dict(properties), reference)) => {
            (properties, reference.map(|r| r.num).or(owner))
        }
        _ => return vec![(owner, Err(PROPERTIES))],
    };
    let read = |value: &Object, reason| match doc.resolve_with_ref(value) {
        Ok((Object::Dict(configuration), reference)) => {
            (reference.map(|r| r.num).or(owner), Ok(configuration))
        }
        _ => (owner, Err(reason)),
    };
    let mut found = vec![
        properties
            .get(b"D".as_slice())
            .map_or((owner, Err(DEFAULT)), |value| read(value, DEFAULT)),
    ];
    match doc.get(&properties, "Configs") {
        Ok(None) => {}
        Ok(Some(Object::Array(others))) => {
            found.extend(others.iter().map(|value| read(value, OTHERS)));
        }
        _ => found.push((owner, Err(OTHERS))),
    }
    found
}

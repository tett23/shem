//! Optional content: whether an optional content group (OCG) or a
//! membership dictionary (OCMD) is visible under the default
//! configuration of the document (docs/adr/0074, ISO 32000-2 8.11).
//!
//! [`OptionalContent::read`] takes the states of the OCGs from the `D`
//! configuration of the catalog's `OCProperties`: `BaseState` for every
//! OCG of `OCGs`, then `ON`, then `OFF`, then the `ViewState` of the OCGs
//! that the `AS` entries of the `View` event name for the `View`
//! category. [`OptionalContent::visible`] gives the visibility of the
//! value of an `OC` entry or of a `Properties` entry of `BDC /OC`.

use crate::error::{Error, Result};
use crate::pdf::{Dict, Document, Object, Ref};
use std::collections::BTreeMap;

/// The deepest nesting of the arrays of a `VE` expression.
pub const MAX_EXPRESSION_DEPTH: usize = 16;

/// The states of the OCGs that `OCProperties` names; any other OCG is
/// visible.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct OptionalContent {
    states: BTreeMap<Ref, bool>,
}

fn malformed(key: &str, value: &Object) -> Error {
    Error::new(format!("malformed {key} {}", value.describe()))
}

/// The references of an array of OCGs, or of one OCG where `single` allows
/// it (the `OCGs` of an OCMD). Nulls are skipped.
fn references(doc: &Document, key: &str, value: Option<&Object>, single: bool) -> Result<Vec<Ref>> {
    match value {
        None | Some(Object::Null) => Ok(Vec::new()),
        Some(Object::Array(items)) => items
            .iter()
            .filter(|item| **item != Object::Null)
            .map(|item| match item {
                Object::Ref(r) => Ok(*r),
                other => Err(malformed(key, other)),
            })
            .collect(),
        Some(Object::Ref(r)) => match doc.resolve(&Object::Ref(*r))? {
            Object::Null => Ok(Vec::new()),
            Object::Dict(_) if single => Ok(vec![*r]),
            array @ Object::Array(_) => references(doc, key, Some(&array), false),
            other => Err(malformed(key, &other)),
        },
        Some(other) => Err(malformed(key, other)),
    }
}

/// The state that a name of `BaseState` or `ViewState` gives.
fn state(key: &str, value: &Object) -> Result<bool> {
    match value.as_name() {
        Some(b"ON") => Ok(true),
        Some(b"OFF") => Ok(false),
        _ => Err(malformed(key, value)),
    }
}

/// The states that the `AS` entries of the `View` event give the OCGs
/// in their `View` category.
fn view_states(doc: &Document, config: &Dict) -> Result<Vec<(Ref, bool)>> {
    let entries = match doc.get(config, "AS")? {
        None => return Ok(Vec::new()),
        Some(Object::Array(entries)) => entries,
        Some(other) => return Err(malformed("AS", &other)),
    };
    entries.iter().try_fold(Vec::new(), |mut states, entry| {
        let entry = match doc.resolve(entry)? {
            Object::Dict(d) => d,
            other => return Err(malformed("AS", &other)),
        };
        let event = doc.get(&entry, "Event")?;
        let categories = match doc.get(&entry, "Category")? {
            Some(Object::Array(c)) => c,
            None => Vec::new(),
            Some(other) => return Err(malformed("Category", &other)),
        };
        let view = categories.iter().any(|c| c.as_name() == Some(b"View"));
        if event.as_ref().and_then(Object::as_name) != Some(b"View") || !view {
            return Ok(states);
        }
        references(doc, "OCGs", entry.get(b"OCGs".as_slice()), false)?
            .into_iter()
            .try_for_each(|r| {
                let group = doc.resolve(&Object::Ref(r))?;
                let usage = group
                    .as_dict()
                    .map(|g| doc.get_dict(g, "Usage"))
                    .transpose()?
                    .flatten();
                let view = usage
                    .map(|u| doc.get_dict(&u, "View"))
                    .transpose()?
                    .flatten();
                if let Some(value) = view
                    .map(|v| doc.get(&v, "ViewState"))
                    .transpose()?
                    .flatten()
                {
                    states.push((r, state("ViewState", &value)?));
                }
                Ok::<_, Error>(())
            })?;
        Ok(states)
    })
}

impl OptionalContent {
    /// The states of the OCGs under the `D` configuration of the
    /// `OCProperties` of `catalog`; none without it.
    pub fn read(doc: &Document, catalog: &Dict) -> Result<OptionalContent> {
        let Some(properties) = doc.get_dict(catalog, "OCProperties")? else {
            return Ok(OptionalContent::default());
        };
        let config = doc.get_dict(&properties, "D")?.unwrap_or_default();
        let base = match doc.get(&config, "BaseState")? {
            None => true,
            Some(Object::Name(n)) if n == b"Unchanged" => true,
            Some(value) => state("BaseState", &value)?,
        };
        let groups = references(doc, "OCGs", properties.get(b"OCGs".as_slice()), false)?;
        let listed = |key: &str, on: bool| -> Result<Vec<(Ref, bool)>> {
            Ok(references(doc, key, config.get(key.as_bytes()), false)?
                .into_iter()
                .map(|r| (r, on))
                .collect())
        };
        // Later entries replace earlier ones: OFF wins over ON, AS over both.
        let states = groups
            .into_iter()
            .map(|r| (r, base))
            .chain(listed("ON", true)?)
            .chain(listed("OFF", false)?)
            .chain(view_states(doc, &config)?)
            .collect();
        Ok(OptionalContent { states })
    }

    /// Whether the OCG of `reference` is on.
    pub fn is_on(&self, reference: Ref) -> bool {
        self.states.get(&reference).copied().unwrap_or(true)
    }

    /// Whether the content of an `OC` value is visible: an OCG, or an
    /// OCMD by its `VE`, or without it by its `OCGs` and `P`. A null value
    /// is visible.
    pub fn visible(&self, doc: &Document, oc: &Object) -> Result<bool> {
        let dict = match doc.resolve(oc)? {
            Object::Null => return Ok(true),
            Object::Dict(d) => d,
            _ => return Err(malformed("OC", oc)),
        };
        match doc.get(&dict, "Type")?.as_ref().and_then(Object::as_name) {
            Some(b"OCG") => Ok(match oc {
                Object::Ref(r) => self.is_on(*r),
                _ => true,
            }),
            Some(b"OCMD") => self.membership(doc, &dict),
            _ => Err(malformed("OC", oc)),
        }
    }

    fn membership(&self, doc: &Document, dict: &Dict) -> Result<bool> {
        if let Some(expression) = dict.get(b"VE".as_slice()).filter(|e| **e != Object::Null) {
            return self.expression(doc, expression, 1);
        }
        let states: Vec<bool> = references(doc, "OCGs", dict.get(b"OCGs".as_slice()), true)?
            .into_iter()
            .map(|r| self.is_on(r))
            .collect();
        if states.is_empty() {
            return Ok(true);
        }
        let policy = doc.get(dict, "P")?;
        match policy.as_ref().map(|p| p.as_name()) {
            None | Some(Some(b"AnyOn")) => Ok(states.iter().any(|&on| on)),
            Some(Some(b"AllOn")) => Ok(states.iter().all(|&on| on)),
            Some(Some(b"AnyOff")) => Ok(states.iter().any(|&on| !on)),
            Some(Some(b"AllOff")) => Ok(states.iter().all(|&on| !on)),
            Some(_) => Err(malformed("P", policy.as_ref().unwrap_or(&Object::Null))),
        }
    }

    /// The value of a `VE` expression whose array is at `depth`.
    fn expression(&self, doc: &Document, expression: &Object, depth: usize) -> Result<bool> {
        match expression {
            Object::Ref(r) => match doc.resolve(expression)? {
                Object::Dict(_) => Ok(self.is_on(*r)),
                array @ Object::Array(_) => self.expression(doc, &array, depth),
                other => Err(malformed("VE", &other)),
            },
            Object::Array(items) => {
                if depth > MAX_EXPRESSION_DEPTH {
                    return Err(Error::new("optional content expression nested too deeply"));
                }
                let Some((operator, operands)) = items.split_first() else {
                    return Err(malformed("VE", expression));
                };
                let values = operands
                    .iter()
                    .map(|o| self.expression(doc, o, depth + 1))
                    .collect::<Result<Vec<bool>>>()?;
                match (operator.as_name(), values.as_slice()) {
                    (Some(b"Not"), [value]) => Ok(!value),
                    (Some(b"And"), [_, ..]) => Ok(values.iter().all(|&v| v)),
                    (Some(b"Or"), [_, ..]) => Ok(values.iter().any(|&v| v)),
                    _ => Err(malformed("VE", expression)),
                }
            }
            other => Err(malformed("VE", other)),
        }
    }
}

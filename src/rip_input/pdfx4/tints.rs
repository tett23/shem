//! PDF object-level colorant checks for ISO 15930-7:2010 clause 6.4.3.4, and
//! the names of DeviceN of clause 6.1.1 (docs/adr/0150).

use std::collections::{BTreeMap, BTreeSet};

use crate::error::{Error, Result};
use crate::pdf::{Dict, Document, Object, Page};

use super::{PdfRuleResult, Verdict, reserved};

const COLORANTS: &str = "devicen.colorants";
const SEPARATION: &str = "separation.definition";
const NAMES: &str = "devicen.names";
const RULES: [&str; 3] = [COLORANTS, SEPARATION, NAMES];

fn clause(id: &str) -> &'static str {
    if id == NAMES { "6.1.1" } else { "6.4.3.4" }
}

pub(super) fn inspect_tints(doc: &Document, pages: &[Page]) -> Vec<PdfRuleResult> {
    let page_numbers: BTreeMap<_, _> = pages
        .iter()
        .map(|page| (page.object, page.index + 1))
        .collect();
    let mut checker = Checker {
        doc,
        definitions: BTreeMap::new(),
        results: Vec::new(),
        context: (None, 0),
    };
    for object in doc.object_numbers() {
        checker.context = (page_numbers.get(&object).copied(), object);
        match doc.load(object) {
            Ok(value) => checker.object(&value),
            Err(error) => {
                for id in RULES {
                    checker.record(id, Verdict::Indeterminate, Some(error.message().into()));
                }
            }
        }
    }
    for id in RULES {
        if !checker.results.iter().any(|rule| rule.id == id) {
            checker.results.push(PdfRuleResult::normative(
                id,
                clause(id),
                None,
                None,
                Verdict::NotApplicable,
                None,
            ));
        }
    }
    checker.results
}

struct Checker<'a> {
    doc: &'a Document,
    definitions: BTreeMap<Vec<u8>, (Object, Object)>,
    results: Vec<PdfRuleResult>,
    context: (Option<usize>, u32),
}

impl Checker<'_> {
    fn record(&mut self, id: &'static str, verdict: Verdict, reason: Option<String>) {
        self.results.push(PdfRuleResult::normative(
            id,
            clause(id),
            self.context.0,
            Some(self.context.1),
            verdict,
            reason,
        ));
    }

    fn object(&mut self, root: &Object) {
        // Every live indirect object is walked once by the caller. Descend
        // through its direct children to include unused Separation arrays.
        let mut pending = vec![root];
        while let Some(object) = pending.pop() {
            match object {
                Object::Array(values) => {
                    match values.as_slice() {
                        [Object::Name(kind), names, _, _, rest @ ..]
                            if kind == b"DeviceN" && rest.len() <= 1 =>
                        {
                            self.names(names);
                            match self.device_n(names, rest.first()) {
                                Ok(None) => self.record(COLORANTS, Verdict::NotApplicable, None),
                                Ok(Some(missing)) if missing.is_empty() => {
                                    self.record(COLORANTS, Verdict::Satisfied, None)
                                }
                                Ok(Some(missing)) => {
                                    for message in missing {
                                        self.record(COLORANTS, Verdict::Violation, Some(message));
                                    }
                                }
                                Err(error) => self.record(
                                    COLORANTS,
                                    Verdict::Indeterminate,
                                    Some(error.message().into()),
                                ),
                            }
                        }
                        [Object::Name(kind), name, alternate, function]
                            if kind == b"Separation" =>
                        {
                            self.separation(name, alternate, function)
                        }
                        _ => {}
                    }
                    pending.extend(values.iter().rev());
                }
                Object::Dict(entries) => pending.extend(entries.values().rev()),
                Object::Stream(stream) => pending.extend(stream.dict.values().rev()),
                _ => {}
            }
        }
    }

    /// The names of a DeviceN differ from each other, except for None
    /// (ISO 32000-1 8.6.6.5).
    fn names(&mut self, names: &Object) {
        let names = match self.doc.resolve(names) {
            Ok(Object::Array(names)) => names,
            _ => {
                let reason = "cannot read the DeviceN names";
                self.record(NAMES, Verdict::Indeterminate, Some(reason.into()));
                return;
            }
        };
        let (mut seen, mut repeated) = (BTreeSet::new(), BTreeSet::new());
        for name in &names {
            let Ok(Object::Name(name)) = self.doc.resolve(name) else {
                let reason = "cannot read a DeviceN name";
                self.record(NAMES, Verdict::Indeterminate, Some(reason.into()));
                return;
            };
            if name != b"None" && !seen.insert(name.clone()) {
                repeated.insert(name);
            }
        }
        if repeated.is_empty() {
            self.record(NAMES, Verdict::Satisfied, None);
        }
        for name in repeated {
            let name = String::from_utf8_lossy(&name);
            let reason = format!("DeviceN names {name} more than once");
            self.record(NAMES, Verdict::Violation, Some(reason));
        }
    }

    fn device_n(&self, names: &Object, attributes: Option<&Object>) -> Result<Option<Vec<String>>> {
        let Object::Array(names) = self.doc.resolve(names)? else {
            return Err(Error::new("cannot identify the DeviceN components"));
        };
        let attributes = match attributes
            .map(|attrs| self.doc.resolve(attrs))
            .transpose()?
        {
            Some(Object::Dict(attrs)) => attrs,
            Some(_) => return Err(Error::new("cannot read the DeviceN attributes")),
            None => Dict::new(),
        };
        let components = self
            .doc
            .get_dict(&attributes, "Process")?
            .map(|process| self.doc.get(&process, "Components"))
            .transpose()?
            .flatten();
        let process = match components {
            Some(Object::Array(names)) => names
                .iter()
                .map(|name| self.doc.resolve(name))
                .collect::<Result<Vec<_>>>()?,
            Some(_) => return Err(Error::new("cannot read DeviceN process component names")),
            None => Vec::new(),
        };
        let colorants = self
            .doc
            .get_dict(&attributes, "Colorants")?
            .unwrap_or_default();
        let mut messages = Vec::new();
        let mut applicable = false;
        for name in &names {
            let Object::Name(name) = self.doc.resolve(name)? else {
                return Err(Error::new("cannot read a DeviceN component name"));
            };
            if reserved(&name) || process.iter().any(|entry| entry.as_name() == Some(&name)) {
                continue;
            }
            applicable = true;
            let Some(definition) = colorants.get(&name) else {
                messages.push(format!(
                    "DeviceN Colorants is missing {}",
                    String::from_utf8_lossy(&name)
                ));
                continue;
            };
            let definition = self.doc.resolve(definition)?;
            let valid = if let Object::Array(values) = definition
                && let [Object::Name(kind), key, _, _] = values.as_slice()
                && kind == b"Separation"
            {
                self.doc.resolve(key)?.as_name() == Some(&name)
            } else {
                false
            };
            if !valid {
                messages.push(format!(
                    "DeviceN Colorants entry {} is not its Separation definition",
                    String::from_utf8_lossy(&name)
                ));
            }
        }
        Ok(applicable.then_some(messages))
    }

    fn separation(&mut self, name: &Object, alternate: &Object, function: &Object) {
        let Ok(Object::Name(name)) = self.doc.resolve(name) else {
            self.record(
                SEPARATION,
                Verdict::Indeterminate,
                Some("cannot identify the Separation name".into()),
            );
            return;
        };
        let result = match self.definitions.get(&name) {
            Some((previous_space, previous_function)) => {
                let mut comparison = Comparison {
                    doc: self.doc,
                    pairs: BTreeSet::new(),
                    remaining: 100_000,
                };
                let same = comparison
                    .object(previous_space, alternate, 0)
                    .and_then(|same| {
                        if same {
                            comparison.object(previous_function, function, 0)
                        } else {
                            Ok(false)
                        }
                    });
                match same {
                    Ok(true) => (Verdict::Satisfied, None),
                    Ok(false) => (
                        Verdict::Violation,
                        Some(format!(
                            "conflicting Separation definitions for {}",
                            String::from_utf8_lossy(&name)
                        )),
                    ),
                    Err(error) => (Verdict::Indeterminate, Some(error.message().into())),
                }
            }
            None => {
                self.definitions
                    .insert(name, (alternate.clone(), function.clone()));
                (Verdict::Satisfied, None)
            }
        };
        self.record(SEPARATION, result.0, result.1);
    }
}

struct Comparison<'a> {
    doc: &'a Document,
    pairs: BTreeSet<(crate::pdf::Ref, crate::pdf::Ref)>,
    remaining: usize,
}

impl Comparison<'_> {
    fn object(&mut self, left: &Object, right: &Object, depth: usize) -> Result<bool> {
        if depth >= 64 || self.remaining == 0 {
            return Err(Error::new(
                "Separation comparison exceeded its traversal limit",
            ));
        }
        self.remaining -= 1;
        let indirect = match (left, right) {
            (Object::Ref(a), Object::Ref(b)) => {
                if !self.pairs.insert((*a, *b)) {
                    return Err(Error::new("cycle in Separation definitions"));
                }
                Some((*a, *b))
            }
            _ => None,
        };
        let result = self.resolved(left, right, depth);
        if let Some(pair) = indirect {
            self.pairs.remove(&pair);
        }
        result
    }

    fn resolved(&mut self, left: &Object, right: &Object, depth: usize) -> Result<bool> {
        for object in [left, right] {
            if let Object::Ref(reference) = object
                && !self.doc.has_reference(*reference)
            {
                return Err(Error::new("undefined reference in a Separation definition"));
            }
        }
        let a = self.doc.resolve(left)?;
        let b = self.doc.resolve(right)?;
        match (a, b) {
            (Object::Array(a), Object::Array(b)) => {
                if a.len() != b.len() {
                    return Ok(false);
                }
                for (a, b) in a.iter().zip(&b) {
                    if !self.object(a, b, depth + 1)? {
                        return Ok(false);
                    }
                }
                Ok(true)
            }
            (Object::Dict(a), Object::Dict(b)) => self.dict(&a, &b, false, depth + 1),
            (Object::Stream(a), Object::Stream(b)) => {
                if !self.dict(&a.dict, &b.dict, true, depth + 1)? {
                    return Ok(false);
                }
                Ok(self.doc.stream_data(&a)? == self.doc.stream_data(&b)?)
            }
            (Object::Int(a), Object::Real(b)) | (Object::Real(b), Object::Int(a)) => {
                Ok(crate::fixed::Fixed::from_int(a).is_ok_and(|a| a == b))
            }
            (a, b) => Ok(a == b),
        }
    }

    fn dict(&mut self, a: &Dict, b: &Dict, stream: bool, depth: usize) -> Result<bool> {
        let included = |key: &&Vec<u8>| {
            !stream || !matches!(key.as_slice(), b"Length" | b"Filter" | b"DecodeParms")
        };
        if !a.keys().filter(included).eq(b.keys().filter(included)) {
            return Ok(false);
        }
        for key in a.keys().filter(included) {
            if !self.object(&a[key], &b[key], depth)? {
                return Ok(false);
            }
        }
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adr0101_i3_a2_colorants() {
        let separation = |name| {
            format!(
                "[/Separation /{name} /DeviceCMYK << /FunctionType 2 /Domain [0 1] /C0 [0 0 0 0] /C1 [0 1 0 0] /N 1 >>]"
            )
        };
        let varnish = separation("Varnish");
        let foil = separation("Foil");
        let first = format!("/Varnish {varnish}");
        let second = format!("/Foil {foil}");
        let both = format!("{first} {second}");
        let reversed = format!("{second} {first}");
        let variants = [None, Some(first), Some(second), Some(both), Some(reversed)];
        let pages = (3..13)
            .map(|object| format!("{object} 0 R"))
            .collect::<Vec<_>>()
            .join(" ");
        let mut objects = vec![
            "<< /Type /Catalog /Pages 2 0 R >>".to_owned(),
            format!("<< /Type /Pages /Count 10 /Kids [{pages}] >>"),
        ];
        for (i, variant) in variants.iter().enumerate() {
            let attributes = variant.as_ref().map_or(String::new(), |dict| {
                format!("<< /Colorants << {dict} >> >>")
            });
            for _ in 0..2 {
                objects.push(format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 1 1] /Resources << /ColorSpace << /S [/DeviceN [/Varnish /Foil] /DeviceCMYK 13 0 R {attributes}] >> >> >>"));
            }
            assert_eq!(objects.len(), 4 + i * 2);
        }
        objects.push("<< /FunctionType 4 /Domain [0 1 0 1] /Range [0 1 0 1 0 1 0 1] /Length 3 >>\nstream\n{ }\nendstream".into());
        let strings = objects.iter().map(String::as_str).collect::<Vec<_>>();
        let bytes = crate::pdf::tests::build_pdf(&strings, "");
        let doc = Document::parse(&bytes).unwrap();
        let pages = doc.pages().unwrap();
        let report = inspect_tints(&doc, &pages);
        let failed: BTreeSet<_> = report
            .iter()
            .filter(|row| row.id == COLORANTS && row.verdict == Verdict::Violation)
            .map(|row| row.page.unwrap())
            .collect();
        let satisfied: BTreeSet<_> = report
            .iter()
            .filter(|row| row.id == COLORANTS && row.verdict == Verdict::Satisfied)
            .map(|row| row.page.unwrap())
            .collect();
        assert_eq!(failed, BTreeSet::from([1, 2, 3, 4, 5, 6]));
        assert_eq!(satisfied, BTreeSet::from([7, 8, 9, 10]));
        assert!(
            report
                .iter()
                .filter(|row| row.id == SEPARATION)
                .all(|row| row.verdict == Verdict::Satisfied)
        );
    }

    #[test]
    fn adr0101_i2_separation_decodes_streams_and_resolves_references() {
        let objects = [
            "<< /Type /Catalog /Pages 2 0 R >>",
            "<< /Type /Pages /Kids [] /Count 0 >>",
            "[/Separation /Ink /DeviceCMYK 7 0 R]",
            "[/Separation /Ink 6 0 R 8 0 R]",
            "[/Separation /Different /DeviceCMYK 9 0 R]",
            "/DeviceCMYK",
            "<< /Length 1 /FunctionType 4 >>\nstream\nX\nendstream",
            "<< /Length 3 /FunctionType 4 /Filter /ASCIIHexDecode >>\nstream\n58>\nendstream",
            "<< /Length 3 /FunctionType 4 /Filter /DCTDecode >>\nstream\n???\nendstream",
            "[/Separation /Different /DeviceCMYK 7 0 R]",
            "[/Separation /Ink /DeviceCMYK 12 0 R]",
            "<< /Length 1 /FunctionType 4 >>\nstream\nY\nendstream",
        ];
        let bytes = crate::pdf::tests::build_pdf(&objects, "");
        let doc = Document::parse(&bytes).unwrap();
        let report = inspect_tints(&doc, &[]);
        let status = |object| {
            report
                .iter()
                .find(|row| row.id == SEPARATION && row.object == Some(object))
                .unwrap()
                .verdict
        };
        assert_eq!(status(4), Verdict::Satisfied);
        assert_eq!(status(10), Verdict::Indeterminate);
        assert_eq!(status(11), Verdict::Violation);
    }
}

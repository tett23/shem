//! Input rules shared by PDF/X-4 verification and RIP output (ADR 0092).

mod annotations;
mod color;
mod graphics;
mod metadata;
mod optional_content;
mod policy;
mod tints;
use tints::inspect_tints;

pub use policy::{
    AcrobatRecord, Ambiguity, InputReport, PdfRuleResult, Reading, Source, Trial, Verdict, decide,
};

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use crate::color::{ColorSpace, Tint};

use crate::error::{Error, Result};
use crate::pdf::{Annotation, Dict, Document, Object, Page, Ref};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rule {
    Transfer,
    Transfer2,
    HalftonePhase,
    HalftoneName,
    HalftoneType,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Issue {
    pub rule: Rule,
    pub page: usize,
    pub object: u32,
    /// The ExtGState or Pattern name in its resource dictionary.
    pub resource: Vec<u8>,
}

/// Checks transfer and halftone dictionaries in the page resources and in
/// Forms, tiling patterns, Type3 fonts and soft-mask groups reachable from
/// them. The first page owns the report for a shared indirect resource.
pub fn halftones(doc: &Document) -> Result<Vec<Issue>> {
    Ok(scan(doc, &doc.pages()?, true, false)?.issues)
}

#[derive(Default)]
pub(crate) struct InputRules {
    pub(crate) issues: Vec<Issue>,
    pub(crate) embedded_halftone: bool,
    unresolved_spots: BTreeMap<Vec<u8>, (usize, u32)>,
    pub(crate) spots: BTreeMap<Vec<u8>, Arc<Tint>>,
}

/// Scans the PDF page resources for shared production input rules.
pub(crate) fn check_production(doc: &Document, pages: &[Page]) -> Result<InputRules> {
    let input = scan(doc, pages, false, true)?;
    if let Some((name, (page, object))) = input
        .unresolved_spots
        .iter()
        .find(|(name, _)| !input.spots.contains_key(*name))
    {
        return Err(Error::new(format!(
            "RIP does not have an independent alternate for DeviceN plate {}",
            String::from_utf8_lossy(name)
        ))
        .at_page(*page)
        .at_object(*object));
    }
    Ok(input)
}

/// Tests the supported PDF/X-4 rules without imposing production settings.
pub fn inspect(doc: &Document) -> Result<InputReport> {
    Ok(inspect_pages(doc, &doc.pages()?))
}

pub(crate) fn inspect_pages(doc: &Document, pages: &[Page]) -> InputReport {
    let mut rules = color::inspect(doc, pages);
    rules.extend(graphics::inspect(doc, pages));
    rules.extend(inspect_tints(doc, pages));
    rules.extend(inspect_extgstate(doc, pages));
    rules.extend(metadata::inspect(doc));
    rules.extend(annotations::inspect(doc, pages));
    rules.extend(optional_content::inspect(doc));
    rules.sort_by_key(|rule| (rule.id, rule.page, rule.object));
    InputReport { rules }
}

/// The object of the catalog, if the trailer refers to it.
fn catalog_object(doc: &Document) -> Option<u32> {
    match doc.trailer().get(b"Root".as_slice()) {
        Some(Object::Ref(reference)) => Some(reference.num),
        _ => None,
    }
}

const EXTGSTATE_RULES: [Rule; 5] = [
    Rule::Transfer,
    Rule::Transfer2,
    Rule::HalftonePhase,
    Rule::HalftoneName,
    Rule::HalftoneType,
];

impl Rule {
    fn description(self) -> (&'static str, &'static str) {
        match self {
            Self::Transfer => ("extgstate.TR", "transfer function TR is forbidden"),
            Self::Transfer2 => ("extgstate.TR2", "TR2 must be Default"),
            Self::HalftonePhase => ("extgstate.HTP", "halftone phase HTP is forbidden"),
            Self::HalftoneName => ("halftone.name", "HalftoneName is forbidden"),
            Self::HalftoneType => ("halftone.type", "HalftoneType must be 1 or 5"),
        }
    }
}

fn inspect_extgstate(doc: &Document, pages: &[Page]) -> Vec<PdfRuleResult> {
    let mut rules = Vec::new();
    let mut checker = Checker::new(doc, true, false);
    for page in pages {
        if let Err(error) = checker.page(page) {
            // Keep both the already discovered violations and the coverage gap.
            for rule in EXTGSTATE_RULES {
                rules.push(PdfRuleResult::normative(
                    rule.description().0,
                    "6.13",
                    Some(page.index + 1),
                    error.object(),
                    Verdict::Indeterminate,
                    Some(error.message().into()),
                ));
            }
        }
    }
    let mut known = BTreeSet::new();
    for issue in checker.input.issues {
        let (id, reason) = issue.rule.description();
        if known.insert((id, issue.object)) {
            rules.push(PdfRuleResult::normative(
                id,
                "6.13",
                Some(issue.page),
                Some(issue.object),
                Verdict::Violation,
                Some(reason.into()),
            ));
        }
    }
    for rule in EXTGSTATE_RULES {
        let id = rule.description().0;
        if !rules.iter().any(|result| result.id == id) {
            rules.push(PdfRuleResult::normative(
                id,
                "6.13",
                None,
                None,
                Verdict::Satisfied,
                None,
            ));
        }
    }
    rules
}

fn scan(doc: &Document, pages: &[Page], pdfx4: bool, production: bool) -> Result<InputRules> {
    let mut checker = Checker::new(doc, pdfx4, production);
    for page in pages {
        checker.page(page)?;
    }
    Ok(checker.input)
}

/// Resource dictionaries still to check, each with the object that owns it.
struct Pending {
    stack: Vec<(Dict, u32)>,
    /// The indirect dictionaries already taken for an owner, by their key.
    /// A direct dictionary can hold a reference to one that contains it, so
    /// only these end a cycle.
    seen: BTreeSet<(&'static str, Ref, u32)>,
}

impl Pending {
    fn new(root: Dict, owner: u32) -> Self {
        Self {
            stack: vec![(root, owner)],
            seen: BTreeSet::new(),
        }
    }
}

struct Checker<'a> {
    doc: &'a Document,
    input: InputRules,
    visited: BTreeSet<(Category, Ref)>,
    pdfx4: bool,
    production: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Category {
    Graphics,
    XObject,
    Pattern,
    Font,
}

impl Category {
    fn key(self) -> &'static str {
        match self {
            Self::Graphics => "ExtGState",
            Self::XObject => "XObject",
            Self::Pattern => "Pattern",
            Self::Font => "Font",
        }
    }
}

impl<'a> Checker<'a> {
    fn new(doc: &'a Document, pdfx4: bool, production: bool) -> Self {
        Self {
            doc,
            input: InputRules::default(),
            visited: BTreeSet::new(),
            pdfx4,
            production,
        }
    }

    fn page(&mut self, page: &Page) -> Result<()> {
        let number = page.index + 1;
        self.resources(&page.resources, number, page.object)?;
        for annotation in &page.annotations {
            let Annotation::Appearance { dict, .. } = annotation else {
                continue;
            };
            let print = || -> Result<_> {
                Ok(matches!(
                    self.doc
                        .get(dict, "Subtype")?
                        .as_ref()
                        .and_then(Object::as_name),
                    Some(b"TrapNet" | b"PrinterMark")
                ))
            };
            if (self.production || (self.pdfx4 && print()?))
                && let Some((appearance, object)) = self.doc.normal_appearance(dict)?
                && let Some(resources) = self.doc.get_dict(&appearance.dict, "Resources")?
            {
                self.resources(&resources, number, object.unwrap_or(page.object))?;
            }
        }
        Ok(())
    }

    fn resources(&mut self, root: &Dict, page: usize, owner: u32) -> Result<()> {
        let mut pending = Pending::new(root.clone(), owner);
        while let Some((resources, owner)) = pending.stack.pop() {
            if self.production
                && let Some(spaces) = self.doc.get_dict(&resources, "ColorSpace")?
            {
                for space in spaces.values() {
                    self.colorants(space, page, owner)
                        .map_err(|e| e.at_page(page).at_object(owner))?;
                }
            }
            if self.production
                && let Some(shadings) = self.doc.get_dict(&resources, "Shading")?
            {
                for shading in shadings.values() {
                    self.shading_color(shading, page, owner)
                        .map_err(|e| e.at_page(page).at_object(owner))?;
                }
            }
            for category in [
                Category::Graphics,
                Category::XObject,
                Category::Pattern,
                Category::Font,
            ] {
                let list = self
                    .unseen(&resources, category.key(), owner, &mut pending.seen)?
                    .unwrap_or_default();
                for (name, value) in list {
                    let Some((dict, object)) = self.resource(category, &value, owner)? else {
                        continue;
                    };
                    match category {
                        Category::Graphics => {
                            self.graphics(&dict, page, object, &name, &mut pending)?;
                        }
                        Category::Pattern => {
                            if let Some(value) = dict.get(b"ExtGState".as_slice())
                                && let Some((state, object)) =
                                    self.resource(Category::Graphics, value, object)?
                            {
                                self.graphics(&state, page, object, &name, &mut pending)?;
                            }
                            if self.production
                                && let Some(shading) = dict.get(b"Shading".as_slice())
                            {
                                self.shading_color(shading, page, object)
                                    .map_err(|e| e.at_page(page).at_object(object))?;
                            }
                            self.push_resources(&dict, object, &mut pending)?;
                        }
                        Category::Font | Category::XObject => {
                            let subtype = self.doc.get(&dict, "Subtype")?;
                            if self.production
                                && category == Category::XObject
                                && let Some(space) = dict.get(b"ColorSpace".as_slice())
                            {
                                self.colorants(space, page, object)
                                    .map_err(|e| e.at_page(page).at_object(object))?;
                            }
                            if matches!(
                                (category, subtype.as_ref().and_then(Object::as_name)),
                                (Category::Font, Some(b"Type3"))
                                    | (Category::XObject, Some(b"Form"))
                            ) {
                                self.push_resources(&dict, object, &mut pending)?;
                            }
                        }
                    }
                }
            }
        }
        Ok(())
    }

    fn shading_color(&mut self, shading: &Object, page: usize, object: u32) -> Result<()> {
        let shading = self.doc.resolve(shading)?;
        if let Some(space) = shading
            .as_dict()
            .and_then(|dict| dict.get(b"ColorSpace".as_slice()))
        {
            self.colorants(space, page, object)?;
        }
        Ok(())
    }

    fn colorants(&mut self, value: &Object, page: usize, object: u32) -> Result<()> {
        self.colorants_at(value, 0, page, object)
    }

    fn colorants_at(
        &mut self,
        value: &Object,
        depth: usize,
        page: usize,
        object: u32,
    ) -> Result<()> {
        if depth == 64 {
            return Err(Error::new(
                "cyclic or too deeply nested color space in production input",
            ));
        }
        let value = self.doc.resolve(value)?;
        let Some(items) = value.as_array() else {
            return Ok(());
        };
        let Some(kind) = items.first().and_then(Object::as_name) else {
            return Ok(());
        };
        if kind == b"Indexed"
            && let Some(base) = items.get(1)
        {
            return self.colorants_at(base, depth + 1, page, object);
        }
        if !matches!(kind, b"Separation" | b"DeviceN") {
            return Ok(());
        }
        match ColorSpace::load(self.doc, &value)? {
            ColorSpace::Separation(tint) => self.add_spot(tint),
            ColorSpace::DeviceN(tint) => {
                let attributes = tint.attributes();
                let components = attributes
                    .map(|attrs| self.doc.get_dict(attrs, "Process"))
                    .transpose()?
                    .flatten()
                    .map(|dict| self.doc.get(&dict, "Components"))
                    .transpose()?
                    .flatten();
                let process = match components {
                    Some(Object::Array(names)) => names
                        .iter()
                        .map(|name| self.doc.resolve(name))
                        .collect::<Result<Vec<_>>>()?,
                    Some(_) => {
                        return Err(Error::new("DeviceN Process Components must be an array"));
                    }
                    None => Vec::new(),
                };
                let colorants = attributes
                    .map(|attrs| self.doc.get_dict(attrs, "Colorants"))
                    .transpose()?
                    .flatten()
                    .unwrap_or_default();
                for name in tint.names() {
                    if reserved(name) || process.iter().any(|c| c.as_name() == Some(name)) {
                        continue;
                    }
                    let Some(value) = colorants.get(name) else {
                        self.input
                            .unresolved_spots
                            .entry(name.clone())
                            .or_insert((page, object));
                        continue;
                    };
                    match ColorSpace::load(self.doc, value)? {
                        ColorSpace::Separation(tint) if tint.names()[0] == *name => {
                            self.add_spot(tint)?
                        }
                        _ => {
                            return Err(Error::new(
                                "a DeviceN Colorants entry must be the spot's Separation",
                            ));
                        }
                    }
                }
                Ok(())
            }
            _ => unreachable!("a checked tint array has a tint color space"),
        }
    }

    fn add_spot(&mut self, tint: Arc<Tint>) -> Result<()> {
        let name = &tint.names()[0];
        if reserved(name) {
            return Ok(());
        }
        if let Some(first) = self.input.spots.get(name) {
            if !first.same_plate_definition(&tint) {
                return Err(Error::new(format!(
                    "conflicting Separation definitions for {}",
                    String::from_utf8_lossy(name)
                )));
            }
        } else {
            self.input.spots.insert(name.clone(), tint);
        }
        Ok(())
    }

    fn resource(
        &mut self,
        category: Category,
        value: &Object,
        owner: u32,
    ) -> Result<Option<(Dict, u32)>> {
        let (object, reference) = self.doc.resolve_with_ref(value)?;
        if reference.is_some_and(|r| !self.visited.insert((category, r))) {
            return Ok(None);
        }
        let dict = match object {
            Object::Dict(dict) => dict,
            Object::Stream(stream) => stream.dict,
            _ => {
                return Err(Error::new(format!(
                    "{} resource is not a dictionary",
                    category.key()
                )));
            }
        };
        Ok(Some((dict, reference.map_or(owner, |r| r.num))))
    }

    fn push_resources(&self, dict: &Dict, owner: u32, pending: &mut Pending) -> Result<()> {
        if let Some(resources) = self.unseen(dict, "Resources", owner, &mut pending.seen)? {
            pending.stack.push((resources, owner));
        }
        Ok(())
    }

    /// The entry `key` of a dictionary as a dictionary; `None` if it is
    /// absent, null, or an indirect object that `seen` has for the owner.
    fn unseen(
        &self,
        dict: &Dict,
        key: &'static str,
        owner: u32,
        seen: &mut BTreeSet<(&'static str, Ref, u32)>,
    ) -> Result<Option<Dict>> {
        if let Some(value) = dict.get(key.as_bytes())
            && let Some(reference) = self.doc.resolve_with_ref(value)?.1
            && !seen.insert((key, reference, owner))
        {
            return Ok(None);
        }
        self.doc.get_dict(dict, key)
    }

    fn graphics(
        &mut self,
        dict: &Dict,
        page: usize,
        object: u32,
        resource: &[u8],
        pending: &mut Pending,
    ) -> Result<()> {
        let issue = |rule, object| Issue {
            rule,
            page,
            object,
            resource: resource.to_vec(),
        };
        if self.pdfx4 && dict.contains_key(b"TR".as_slice()) {
            self.input.issues.push(issue(Rule::Transfer, object));
        }
        if self.pdfx4
            && self
                .doc
                .get(dict, "TR2")?
                .is_some_and(|v| v.as_name() != Some(b"Default"))
        {
            self.input.issues.push(issue(Rule::Transfer2, object));
        }
        if self.pdfx4 && dict.contains_key(b"HTP".as_slice()) {
            self.input.issues.push(issue(Rule::HalftonePhase, object));
        }
        if let Some(value) = dict.get(b"HT".as_slice()) {
            if self.pdfx4 {
                self.halftone(value, object, &issue, &mut BTreeSet::new())?;
            } else if self.doc.resolve(value)?.as_dict().is_some() {
                self.input.embedded_halftone = true;
            }
        }
        if let Some(Object::Dict(mask)) = self.doc.get(dict, "SMask")?
            && let Some(value) = mask.get(b"G".as_slice())
            && let Some((group, object)) = self.resource(Category::XObject, value, object)?
        {
            self.push_resources(&group, object, pending)?;
        }
        Ok(())
    }

    fn halftone(
        &mut self,
        value: &Object,
        owner: u32,
        issue: &impl Fn(Rule, u32) -> Issue,
        chain: &mut BTreeSet<Ref>,
    ) -> Result<()> {
        let (object, reference) = self.doc.resolve_with_ref(value)?;
        if chain.len() >= 64 || reference.is_some_and(|r| !chain.insert(r)) {
            return Err(
                Error::new("cyclic or too deeply nested halftone dictionary").at_object(owner),
            );
        }
        let owner = reference.map_or(owner, |r| r.num);
        if let Some(dict) = object.as_dict() {
            self.input.embedded_halftone = true;
            if dict.contains_key(b"HalftoneName".as_slice()) {
                self.input.issues.push(issue(Rule::HalftoneName, owner));
            }
            match self.doc.get(dict, "HalftoneType")? {
                Some(Object::Int(1)) => {}
                Some(Object::Int(5)) => {
                    for (name, child) in dict {
                        if !matches!(name.as_slice(), b"Type" | b"HalftoneType" | b"HalftoneName") {
                            self.halftone(child, owner, issue, chain)?;
                        }
                    }
                }
                _ => self.input.issues.push(issue(Rule::HalftoneType, owner)),
            }
        } else if object.as_name() != Some(b"Default") {
            self.input.issues.push(issue(Rule::HalftoneType, owner));
        }
        if let Some(reference) = reference {
            chain.remove(&reference);
        }
        Ok(())
    }
}

fn reserved(name: &[u8]) -> bool {
    matches!(
        name,
        b"All" | b"None" | b"Cyan" | b"Magenta" | b"Yellow" | b"Black"
    )
}

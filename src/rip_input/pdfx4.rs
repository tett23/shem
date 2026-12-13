//! Input rules shared by PDF/X-4 verification and RIP output (ADR 0092).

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
    pub(crate) spots: BTreeMap<Vec<u8>, Arc<Tint>>,
}

/// Scans the PDF page resources for shared production input rules.
pub(crate) fn check_production(doc: &Document, pages: &[Page], pdfx4: bool) -> Result<InputRules> {
    scan(doc, pages, pdfx4, true)
}

fn scan(doc: &Document, pages: &[Page], pdfx4: bool, production: bool) -> Result<InputRules> {
    let mut checker = Checker {
        doc,
        input: InputRules::default(),
        visited: BTreeSet::new(),
        pdfx4,
        production,
    };
    for page in pages {
        let number = page.index + 1;
        checker.resources(&page.resources, number, page.object)?;
        for annotation in &page.annotations {
            if production
                && let Annotation::Appearance { dict, .. } = annotation
                && let Some((appearance, object)) = doc.normal_appearance(dict)?
                && let Some(resources) = doc.get_dict(&appearance.dict, "Resources")?
            {
                checker.resources(&resources, number, object.unwrap_or(page.object))?;
            }
        }
    }
    Ok(checker.input)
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

impl Checker<'_> {
    fn resources(&mut self, root: &Dict, page: usize, owner: u32) -> Result<()> {
        let mut pending = vec![(root.clone(), owner)];
        while let Some((resources, owner)) = pending.pop() {
            if self.production
                && let Some(spaces) = self.doc.get_dict(&resources, "ColorSpace")?
            {
                for space in spaces.values() {
                    self.colorants(space)
                        .map_err(|e| e.at_page(page).at_object(owner))?;
                }
            }
            if self.production
                && let Some(shadings) = self.doc.get_dict(&resources, "Shading")?
            {
                for shading in shadings.values() {
                    self.shading_color(shading)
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
                    .doc
                    .get_dict(&resources, category.key())?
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
                                self.shading_color(shading)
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
                                self.colorants(space)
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

    fn shading_color(&mut self, shading: &Object) -> Result<()> {
        let shading = self.doc.resolve(shading)?;
        if let Some(space) = shading
            .as_dict()
            .and_then(|dict| dict.get(b"ColorSpace".as_slice()))
        {
            self.colorants(space)?;
        }
        Ok(())
    }

    fn colorants(&mut self, value: &Object) -> Result<()> {
        self.colorants_at(value, 0)
    }

    fn colorants_at(&mut self, value: &Object, depth: usize) -> Result<()> {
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
            return self.colorants_at(base, depth + 1);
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
                    let value = colorants.get(name).ok_or_else(|| {
                        Error::new(format!(
                            "DeviceN Colorants is missing {}",
                            String::from_utf8_lossy(name)
                        ))
                    })?;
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

    fn push_resources(
        &self,
        dict: &Dict,
        owner: u32,
        pending: &mut Vec<(Dict, u32)>,
    ) -> Result<()> {
        if let Some(resources) = self.doc.get_dict(dict, "Resources")? {
            pending.push((resources, owner));
        }
        Ok(())
    }

    fn graphics(
        &mut self,
        dict: &Dict,
        page: usize,
        object: u32,
        resource: &[u8],
        pending: &mut Vec<(Dict, u32)>,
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
        if self.pdfx4
            && let Some(value) = dict.get(b"HT".as_slice())
        {
            self.halftone(value, object, &issue, &mut BTreeSet::new())?;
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

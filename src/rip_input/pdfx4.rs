//! Input rules shared by PDF/X-4 verification and RIP output (ADR 0092).

use std::collections::BTreeSet;

use crate::error::{Error, Result};
use crate::pdf::{Dict, Document, Object, Ref};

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
    let mut checker = Checker {
        doc,
        issues: Vec::new(),
        visited: BTreeSet::new(),
    };
    for (index, page) in doc.pages()?.into_iter().enumerate() {
        checker.resources(&page.resources, index + 1, page.object)?;
    }
    Ok(checker.issues)
}

struct Checker<'a> {
    doc: &'a Document,
    issues: Vec<Issue>,
    visited: BTreeSet<(Category, Ref)>,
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
                            self.push_resources(&dict, object, &mut pending)?;
                        }
                        Category::Font | Category::XObject => {
                            let subtype = self.doc.get(&dict, "Subtype")?;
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
        if dict.contains_key(b"TR".as_slice()) {
            self.issues.push(issue(Rule::Transfer, object));
        }
        if self
            .doc
            .get(dict, "TR2")?
            .is_some_and(|v| v.as_name() != Some(b"Default"))
        {
            self.issues.push(issue(Rule::Transfer2, object));
        }
        if dict.contains_key(b"HTP".as_slice()) {
            self.issues.push(issue(Rule::HalftonePhase, object));
        }
        if let Some(value) = dict.get(b"HT".as_slice()) {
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
            if dict.contains_key(b"HalftoneName".as_slice()) {
                self.issues.push(issue(Rule::HalftoneName, owner));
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
                _ => self.issues.push(issue(Rule::HalftoneType, owner)),
            }
        } else if object.as_name() != Some(b"Default") {
            self.issues.push(issue(Rule::HalftoneType, owner));
        }
        if let Some(reference) = reference {
            chain.remove(&reference);
        }
        Ok(())
    }
}

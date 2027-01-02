//! Tracks PDF/X-4 graphics rules without executing the renderer.

use crate::content::{self, GlyphKind, Op, Operator, Text, TextItem};
use crate::error::{Error, Result};
use crate::font::Font as PdfFont;
use crate::pdf::{Dict, Document, Object, Page, Ref, Stream};
use crate::transparency::BlendMode;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use super::color::ProfileAudit;
use super::{PdfRuleResult, Verdict};

mod color_space;
use color_space::{Device, Space, blending_profile, space};

const OPM: &str = "icc-overprint-mode";
const ICC_USE: &str = "icc-profile-use";
const GROUP: &str = "transparency-group-color-space";
const BLEND: &str = "transparency-blend-mode";
const DEVICE: &str = "device-color-space";
const MAX_DEPTH: usize = 32;
const MAX_STREAMS: usize = 10_000;
const MAX_BYTES: usize = 64 << 20;

#[derive(Clone)]
struct Paint {
    space: Result<Space>,
    pattern: Option<Vec<u8>>,
    /// Whether no operator has set the color. `device-color-space` takes the
    /// initial color of the state instead of `space` then.
    initial: bool,
}

impl Default for Paint {
    fn default() -> Self {
        Self {
            space: Ok(Space::Device(Device::Gray)),
            pattern: None,
            initial: true,
        }
    }
}

#[derive(Clone)]
enum Font {
    Unknown,
    Ordinary,
    Type3(Arc<PdfFont>),
}

#[derive(Clone)]
struct State {
    fill: Paint,
    stroke: Paint,
    /// The color space of the initial color, DeviceGray, after DefaultGray
    /// of the outermost content; `None` before that content is read.
    gray: Option<Result<Space>>,
    /// The state that gives the colors of a `d1` glyph or of an uncolored
    /// tiling pattern, whose own colors are ignored, and the resources with
    /// its pattern.
    ink: Option<Arc<(State, Dict)>>,
    op: Option<bool>,
    op_stroke: Option<bool>,
    opm: Option<bool>,
    text_mode: i64,
    font: Font,
}

impl Default for State {
    fn default() -> Self {
        Self {
            fill: Paint::default(),
            stroke: Paint::default(),
            gray: None,
            ink: None,
            op: Some(false),
            op_stroke: Some(false),
            opm: Some(false),
            text_mode: 0,
            font: Font::Unknown,
        }
    }
}

impl State {
    fn paint(&self, side: Side) -> (&Paint, Option<bool>) {
        match side {
            Side::Fill => (&self.fill, self.op),
            Side::Stroke => (&self.stroke, self.op_stroke),
        }
    }
}

#[derive(Clone, Copy)]
enum Side {
    Fill,
    Stroke,
}

/// The rules that a part of the traversal reports: `device-color-space`,
/// and all the others.
#[derive(Clone, Copy)]
struct Scope {
    device: bool,
    others: bool,
}

#[derive(Clone, Copy)]
enum Group {
    Page,
    Form,
    AlphaMask,
    LuminosityMask,
}

struct Inspection<'a> {
    doc: &'a Document,
    model: Option<[u8; 4]>,
    profiles: ProfileAudit<'a>,
    findings: Vec<PdfRuleResult>,
    reported: BTreeSet<(&'static str, u32, &'static str, String)>,
    page: usize,
    page_resources: Option<&'a Dict>,
    visited: BTreeSet<Ref>,
    remaining_streams: usize,
    remaining_bytes: usize,
    saw_opm: bool,
    /// Whether the page paints an element, and whether
    /// `device-color-space` has a finding on it.
    painted: bool,
    saw_device: bool,
    scope: Scope,
}

pub(super) fn inspect(doc: &Document, pages: &[Page]) -> Vec<PdfRuleResult> {
    let profiles = ProfileAudit::new(doc);
    let mut check = Inspection {
        doc,
        model: profiles.model(),
        profiles,
        findings: Vec::new(),
        reported: BTreeSet::new(),
        page: 0,
        page_resources: None,
        visited: BTreeSet::new(),
        remaining_streams: MAX_STREAMS,
        remaining_bytes: MAX_BYTES,
        saw_opm: false,
        painted: false,
        saw_device: false,
        scope: Scope {
            device: true,
            others: true,
        },
    };
    for page in pages {
        check.inspect_page(page);
    }
    check.findings.extend(check.profiles.finish());
    check.findings
}

impl<'a> Inspection<'a> {
    fn report(
        &mut self,
        rule: &'static str,
        object: u32,
        verdict: Verdict,
        reason: impl Into<String>,
    ) {
        let (clause, reported) = match rule {
            DEVICE => ("6.4.3.2", self.scope.device),
            OPM | ICC_USE => ("6.4.3.3", self.scope.others),
            _ => ("6.20", self.scope.others),
        };
        if !reported {
            return;
        }
        let reason = reason.into();
        if !self
            .reported
            .insert((rule, object, verdict.name(), reason.clone()))
        {
            return;
        }
        self.findings.push(PdfRuleResult::normative(
            rule,
            clause,
            Some(self.page),
            Some(object),
            verdict,
            Some(reason),
        ));
        match rule {
            OPM => self.saw_opm = true,
            DEVICE => self.saw_device = true,
            _ => {}
        }
    }

    /// Runs a check for these rules only, of those of the scope now.
    fn within(&mut self, device: bool, others: bool, check: impl FnOnce(&mut Self)) {
        let before = self.scope;
        self.scope = Scope {
            device: before.device && device,
            others: before.others && others,
        };
        if self.scope.device || self.scope.others {
            check(self);
        }
        self.scope = before;
    }

    fn observe(&mut self, profile: &Object, object: u32) {
        if self.scope.others {
            self.profiles.observe(profile, self.page, object);
        }
    }

    /// Checks the color space of a painted element (docs/adr/0150).
    fn device(&mut self, space: &Result<Space>, object: u32) {
        if !self.scope.device {
            return;
        }
        self.painted = true;
        match space {
            Ok(space) => {
                if let (Some(device), Some(condition)) = (space.device(), self.model)
                    && !device.matches(condition)
                {
                    let condition = match &condition {
                        b"CMYK" => "CMYK",
                        b"RGB " => "RGB",
                        _ => "gray",
                    };
                    self.report(
                        DEVICE,
                        object,
                        Verdict::Violation,
                        format!(
                            "{} does not match the {condition} output condition",
                            device.name()
                        ),
                    );
                }
            }
            Err(error) => self.report(
                DEVICE,
                object,
                Verdict::Indeterminate,
                format!(
                    "cannot read the color space of an element: {}",
                    error.message()
                ),
            ),
        }
    }

    fn incomplete(&mut self, object: u32, reason: impl Into<String>) {
        let reason = reason.into();
        self.report(OPM, object, Verdict::Indeterminate, reason.clone());
        self.report(GROUP, object, Verdict::Indeterminate, reason.clone());
        self.report(BLEND, object, Verdict::Indeterminate, reason.clone());
        self.report(ICC_USE, object, Verdict::Indeterminate, reason.clone());
        self.report(DEVICE, object, Verdict::Indeterminate, reason);
    }

    fn inspect_page(&mut self, page: &'a Page) {
        self.page = page.index + 1;
        self.page_resources = Some(&page.resources);
        self.reported.clear();
        self.remaining_streams = MAX_STREAMS;
        self.remaining_bytes = MAX_BYTES;
        self.saw_opm = false;
        self.painted = false;
        self.saw_device = false;
        match self.doc.page_dictionary(page) {
            Ok(dict) => {
                self.group(&dict, &page.resources, page.object, Group::Page);
                self.annotations(&dict, page.object);
            }
            Err(error) => self.incomplete(page.object, error.message()),
        }
        self.operators(
            &page.contents,
            &page.resources,
            State::default(),
            page.object,
            0,
        );
        if !self.saw_opm {
            self.report(
                OPM,
                page.object,
                Verdict::NotApplicable,
                "no applicable four-color ICCBased overprint on this page",
            );
        }
        if self.model.is_none() {
            self.report(
                DEVICE,
                page.object,
                Verdict::Indeterminate,
                "cannot read the output condition of the Catalog PDF/X output intent",
            );
        } else if !self.saw_device {
            let verdict = if self.painted {
                Verdict::Satisfied
            } else {
                Verdict::NotApplicable
            };
            self.findings.push(PdfRuleResult::normative(
                DEVICE,
                "6.4.3.2",
                Some(self.page),
                Some(page.object),
                verdict,
                None,
            ));
        }
    }

    fn group(&mut self, dict: &Dict, resources: &Dict, object: u32, context: Group) {
        let inherited = if matches!(context, Group::Page) {
            match self.model {
                Some(model) => (
                    Verdict::Satisfied,
                    format!("page blending color space comes from the Catalog PDF/X output intent ({})", String::from_utf8_lossy(&model)),
                ),
                None => (Verdict::Indeterminate, "cannot establish the page blending color space from the Catalog PDF/X output intent".into()),
            }
        } else if matches!(context, Group::LuminosityMask) {
            (
                Verdict::Violation,
                "a luminosity soft mask requires an explicit blending color space".into(),
            )
        } else {
            (
                Verdict::Satisfied,
                "Form transparency group inherits its blending color space".into(),
            )
        };
        let group = match self.doc.get(dict, "Group") {
            Ok(Some(Object::Dict(group))) => group,
            Ok(None) => {
                match context {
                    Group::Page => self.report(GROUP, object, inherited.0, inherited.1),
                    Group::Form => {}
                    Group::AlphaMask | Group::LuminosityMask => self.report(
                        GROUP,
                        object,
                        Verdict::Violation,
                        "soft-mask G must be a transparency group",
                    ),
                }
                return;
            }
            Ok(Some(_)) => {
                self.report(
                    GROUP,
                    object,
                    Verdict::Violation,
                    "Group is not a dictionary",
                );
                return;
            }
            Err(error) => {
                self.report(GROUP, object, Verdict::Indeterminate, error.message());
                return;
            }
        };
        match self.doc.get(&group, "S") {
            Ok(Some(Object::Name(name))) if name == b"Transparency" => {}
            Ok(_) => {
                self.report(
                    GROUP,
                    object,
                    Verdict::Violation,
                    "invalid transparency Group subtype",
                );
                return;
            }
            Err(error) => {
                self.report(GROUP, object, Verdict::Indeterminate, error.message());
                return;
            }
        }
        let mut isolated = false;
        for key in ["I", "K"] {
            match self.doc.get(&group, key) {
                Ok(Some(Object::Bool(value))) if key == "I" => isolated = value,
                Ok(None | Some(Object::Bool(_))) => {}
                Ok(Some(_)) => {
                    self.report(
                        GROUP,
                        object,
                        Verdict::Violation,
                        format!("transparency Group {key} must be a boolean"),
                    );
                    return;
                }
                Err(error) => {
                    self.report(GROUP, object, Verdict::Indeterminate, error.message());
                    return;
                }
            }
        }
        let selected = match self.doc.get(&group, "CS") {
            Ok(Some(selected)) => selected,
            Ok(None) => {
                self.report(GROUP, object, inherited.0, inherited.1);
                return;
            }
            Err(error) => {
                self.report(GROUP, object, Verdict::Indeterminate, error.message());
                return;
            }
        };
        if matches!(context, Group::Form | Group::AlphaMask) && !isolated {
            self.report(
                GROUP,
                object,
                Verdict::Violation,
                "an ordinary non-isolated Form transparency group cannot set CS",
            );
            return;
        }
        let (verdict, reason) = match space(self.doc, resources, &selected, true, 0) {
            Ok(Space::Calibrated) => (
                Verdict::Satisfied,
                "explicit calibrated blending color space",
            ),
            Ok(Space::Device(device)) => match self.model {
                Some(model) if device.matches(model) => (
                    Verdict::Satisfied,
                    "explicit device blending color space matches the output condition",
                ),
                Some(_) => (
                    Verdict::Violation,
                    "explicit device blending color space does not match the output condition",
                ),
                None => (
                    Verdict::Indeterminate,
                    "cannot compare a device blending color space without the Catalog output condition",
                ),
            },
            Ok(Space::Icc { stream, .. }) => {
                self.observe(&stream, object);
                blending_profile(self.doc, &stream)
            }
            Ok(_) => (
                Verdict::Violation,
                "color space is not allowed for transparency blending",
            ),
            Err(error) => {
                self.report(GROUP, object, Verdict::Indeterminate, error.message());
                return;
            }
        };
        self.report(GROUP, object, verdict, reason);
    }

    fn paint(&mut self, side: Side, state: &State, resources: &Dict, object: u32, depth: usize) {
        let Some(ink) = &state.ink else {
            self.paint_in(side, state, resources, object, depth);
            return;
        };
        self.within(false, true, |check| {
            check.paint_in(side, state, resources, object, depth)
        });
        self.within(true, false, |check| {
            check.paint_in(side, &ink.0, &ink.1, object, depth)
        });
    }

    /// Checks an element that is painted in the color of this state.
    fn paint_in(&mut self, side: Side, state: &State, resources: &Dict, object: u32, depth: usize) {
        let (paint, enabled) = state.paint(side);
        match &state.gray {
            Some(gray) if paint.initial => self.device(gray, object),
            _ => self.device(&paint.space, object),
        }
        let space = match &paint.space {
            Ok(space) => space,
            Err(error) => {
                self.report(OPM, object, Verdict::Indeterminate, error.message());
                self.report(ICC_USE, object, Verdict::Indeterminate, error.message());
                return;
            }
        };
        if let Some(profile) = space.profile() {
            self.observe(profile, object);
        }
        if space.four_icc()
            && enabled != Some(false)
            && self.model.is_none_or(|model| model == *b"CMYK")
        {
            match (self.model, enabled, state.opm) {
                (Some(_), Some(true), Some(false)) => self.report(OPM, object, Verdict::Satisfied, "CMYK-output four-color ICCBased overprint uses OPM 0"),
                (Some(_), Some(true), Some(true)) => self.report(OPM, object, Verdict::Violation, "CMYK-output four-color ICCBased overprint requires OPM 0"),
                _ => self.report(OPM, object, Verdict::Indeterminate, "cannot establish the output condition, OP/op, or OPM at a four-color ICCBased paint operation"),
            }
        }
        if let Space::Pattern(base) = space {
            let Some(name) = &paint.pattern else {
                self.incomplete(object, "pattern painting has no selected pattern");
                return;
            };
            self.pattern(resources, name, base.as_deref(), state, object, depth);
        }
    }

    fn xobject(&mut self, resources: &Dict, name: &[u8], state: &State, object: u32, depth: usize) {
        let (value, reference) = match resource(self.doc, resources, "XObject", name) {
            Ok(found) => found,
            Err(error) => {
                self.incomplete(object, error.message());
                return;
            }
        };
        let at = reference.map_or(object, |reference| reference.num);
        let Object::Stream(stream) = value else {
            self.incomplete(at, "referenced XObject is not a stream");
            return;
        };
        match self.doc.get(&stream.dict, "Subtype") {
            Ok(Some(Object::Name(name))) if name == b"Image" => {
                self.image(&stream.dict, resources, state, at, depth)
            }
            Ok(Some(Object::Name(name))) if name == b"Form" => {
                self.form(&stream, reference, state.clone(), at, depth, Group::Form)
            }
            _ => self.incomplete(at, "cannot inspect this XObject subtype"),
        }
    }

    fn image(&mut self, dict: &Dict, resources: &Dict, state: &State, object: u32, depth: usize) {
        match self.doc.get(dict, "ImageMask") {
            Ok(Some(Object::Bool(true))) => self.paint(Side::Fill, state, resources, object, depth),
            // Where the colors are ignored, only stencil masks are drawn.
            Ok(None | Some(Object::Bool(false))) => {
                self.within(state.ink.is_none(), true, |check| {
                    check.observe_space(dict, resources, object)
                })
            }
            _ => self.incomplete(
                object,
                "cannot determine whether the image is an image mask",
            ),
        }
    }

    fn observe_space(&mut self, dict: &Dict, resources: &Dict, object: u32) {
        let Some(value) = dict.get(b"ColorSpace".as_slice()) else {
            return;
        };
        let space = space(self.doc, resources, value, true, 0);
        self.device(&space, object);
        match space {
            Ok(space) => {
                if let Some(profile) = space.profile() {
                    self.observe(profile, object);
                }
            }
            Err(error) => self.report(ICC_USE, object, Verdict::Indeterminate, error.message()),
        }
    }

    fn shade(&mut self, resources: &Dict, name: &[u8], object: u32) {
        match resource(self.doc, resources, "Shading", name) {
            Ok((value, reference)) => {
                let at = reference.map_or(object, |reference| reference.num);
                if let Some(dict) = dict_of(&value) {
                    self.observe_space(dict, resources, at);
                } else {
                    self.shading_unreadable(at, "shading is not a dictionary or stream");
                }
            }
            Err(error) => self.shading_unreadable(object, error.message()),
        }
    }

    fn shading_unreadable(&mut self, object: u32, reason: &str) {
        self.report(ICC_USE, object, Verdict::Indeterminate, reason);
        self.report(DEVICE, object, Verdict::Indeterminate, reason);
    }

    fn stream(
        &mut self,
        stream: &Stream,
        reference: Option<Ref>,
        resources: &Dict,
        state: State,
        object: u32,
        depth: usize,
    ) {
        if depth >= MAX_DEPTH
            || self.remaining_streams == 0
            || reference.is_some_and(|id| !self.visited.insert(id))
        {
            self.incomplete(
                object,
                "nested graphics stream is circular or exceeds the inspection limit",
            );
            return;
        }
        self.remaining_streams -= 1;
        match self
            .doc
            .stream_data_with_limit(stream, self.remaining_bytes)
        {
            Ok(contents) => {
                self.remaining_bytes -= contents.len();
                self.operators(&contents, resources, state, object, depth + 1);
            }
            Err(error) => self.incomplete(object, error.message()),
        }
        if let Some(reference) = reference {
            self.visited.remove(&reference);
        }
    }

    fn form(
        &mut self,
        stream: &Stream,
        reference: Option<Ref>,
        state: State,
        object: u32,
        depth: usize,
        group: Group,
    ) {
        if stream.dict.contains_key(b"Ref".as_slice()) {
            self.incomplete(
                object,
                "external reference Form is not available to the graphics inspection",
            );
            return;
        }
        match self.doc.get_dict(&stream.dict, "Resources") {
            Ok(resources) => {
                let empty = Dict::new();
                let resources = resources.as_ref().unwrap_or_else(|| {
                    self.page_resources
                        .filter(|_| self.doc.version() < (2, 0))
                        .unwrap_or(&empty)
                });
                self.group(&stream.dict, resources, object, group);
                self.stream(stream, reference, resources, state, object, depth);
            }
            Err(error) => self.incomplete(object, error.message()),
        }
    }

    /// Checks a pattern whose color space has this base, painted in `outer`.
    fn pattern(
        &mut self,
        resources: &Dict,
        name: &[u8],
        base: Option<&Space>,
        outer: &State,
        object: u32,
        depth: usize,
    ) {
        let (value, reference) = match resource(self.doc, resources, "Pattern", name) {
            Ok(found) => found,
            Err(error) => {
                self.incomplete(object, error.message());
                return;
            }
        };
        let at = reference.map_or(object, |reference| reference.num);
        let Some(dict) = dict_of(&value) else {
            self.incomplete(at, "pattern is not a dictionary or stream");
            return;
        };
        // A colored tiling pattern starts with the initial color.
        let mut state = outer.clone();
        state.fill = Paint {
            space: Ok(base.cloned().unwrap_or(Space::Device(Device::Gray))),
            ..Paint::default()
        };
        state.stroke = state.fill.clone();
        state.gray = None;
        state.ink = None;
        match self.doc.get(dict, "PatternType") {
            Ok(Some(Object::Int(1))) => {
                match self.doc.get(dict, "PaintType") {
                    Ok(Some(Object::Int(1))) => {}
                    Ok(Some(Object::Int(2))) => {
                        let paint = Paint {
                            space: base.cloned().ok_or_else(|| {
                                Error::new("an uncolored pattern has no underlying color space")
                            }),
                            pattern: None,
                            initial: false,
                        };
                        let ink = State {
                            fill: paint.clone(),
                            stroke: paint,
                            ..state.clone()
                        };
                        state.ink = Some(Arc::new((ink, Dict::new())));
                    }
                    _ => self.report(
                        DEVICE,
                        at,
                        Verdict::Indeterminate,
                        "cannot read the PaintType of a tiling pattern",
                    ),
                }
                let (Object::Stream(stream), Ok(Some(resources))) =
                    (&value, self.doc.get_dict(dict, "Resources"))
                else {
                    self.incomplete(at, "tiling pattern stream or Resources are missing");
                    return;
                };
                self.stream(stream, reference, &resources, state, at, depth);
            }
            Ok(Some(Object::Int(2))) => {
                if let Ok(Some(gstate)) = self.doc.get_dict(dict, "ExtGState") {
                    self.blend(Some(&gstate), at);
                    self.apply(&gstate, &mut state, at, depth);
                }
                let shading = self.doc.get(dict, "Shading");
                match shading
                    .as_ref()
                    .ok()
                    .and_then(Option::as_ref)
                    .and_then(dict_of)
                {
                    Some(shading) => self.observe_space(shading, resources, at),
                    None => self.shading_unreadable(
                        at,
                        "shading pattern has no readable Shading dictionary",
                    ),
                }
            }
            _ => self.incomplete(at, "unknown pattern type"),
        }
    }

    fn annotations(&mut self, dict: &Dict, object: u32) {
        let items = match self.doc.get(dict, "Annots") {
            Ok(None) => return,
            Ok(Some(Object::Array(items))) => items,
            _ => {
                self.incomplete(object, "cannot inspect page annotations");
                return;
            }
        };
        for item in items {
            let Ok((Object::Dict(dict), reference)) = self.doc.resolve_with_ref(&item) else {
                self.incomplete(object, "cannot resolve a page annotation");
                continue;
            };
            match self.doc.get(&dict, "Subtype") {
                Ok(Some(Object::Name(name)))
                    if matches!(name.as_slice(), b"PrinterMark" | b"TrapNet") => {}
                Ok(_) => continue,
                Err(error) => {
                    self.incomplete(object, error.message());
                    continue;
                }
            }
            match self.doc.normal_appearance(&dict) {
                Ok(Some((stream, number))) => self.form(
                    &stream,
                    None,
                    State::default(),
                    number
                        .or_else(|| reference.map(|reference| reference.num))
                        .unwrap_or(object),
                    0,
                    Group::Form,
                ),
                Ok(None) => {
                    self.incomplete(object, "cannot locate the print annotation appearance")
                }
                Err(error) => self.incomplete(object, error.message()),
            }
        }
    }

    fn blend(&mut self, dict: Option<&Dict>, object: u32) {
        let Some(dict) = dict else {
            self.report(
                BLEND,
                object,
                Verdict::Indeterminate,
                "ExtGState is not a dictionary",
            );
            return;
        };
        let valid_name = |value: &Object| {
            value
                .as_name()
                .is_some_and(|name| BlendMode::from_name(name).is_some())
        };
        let verdict = match self.doc.get(dict, "BM") {
            Ok(None) => return,
            Ok(Some(Object::Array(items))) => {
                let results = items
                    .into_iter()
                    .map(|item| self.doc.resolve(&item))
                    .collect::<Result<Vec<_>>>();
                match results {
                    Ok(values) if values.iter().all(valid_name) => Verdict::Satisfied,
                    Ok(_) => Verdict::Violation,
                    Err(_) => Verdict::Indeterminate,
                }
            }
            Ok(Some(value)) if valid_name(&value) => Verdict::Satisfied,
            Ok(Some(_)) => Verdict::Violation,
            Err(_) => Verdict::Indeterminate,
        };
        let reason = match verdict {
            Verdict::Satisfied => "BM uses modes defined in PDF Reference 1.6",
            Verdict::Violation => "BM contains a blend mode not defined in PDF Reference 1.6",
            _ => "cannot resolve BM in ExtGState",
        };
        self.report(BLEND, object, verdict, reason);
    }

    fn blend_resources(&mut self, resources: &Dict, object: u32) {
        match self.doc.get_dict(resources, "ExtGState") {
            Ok(Some(states)) => {
                for value in states.values() {
                    match self.doc.resolve_with_ref(value) {
                        Ok((value, reference)) => {
                            self.blend(value.as_dict(), reference.map_or(object, |id| id.num))
                        }
                        Err(_) => self.blend(None, object),
                    }
                }
            }
            Ok(None) => {}
            Err(_) => self.blend(None, object),
        }
    }

    fn apply(&mut self, dict: &Dict, state: &mut State, object: u32, depth: usize) {
        fn set(
            value: Result<Option<Object>>,
            slot: &mut Option<bool>,
            decode: fn(Object) -> Option<bool>,
        ) {
            match value {
                Ok(None) => {}
                Ok(Some(value)) => *slot = decode(value),
                Err(_) => *slot = None,
            }
        }
        fn boolean(value: Object) -> Option<bool> {
            if let Object::Bool(value) = value {
                Some(value)
            } else {
                None
            }
        }
        let stroke = self.doc.get(dict, "OP");
        if !matches!(&stroke, Ok(None)) {
            set(stroke, &mut state.op_stroke, boolean);
            state.op = state.op_stroke;
        }
        set(self.doc.get(dict, "op"), &mut state.op, boolean);
        set(
            self.doc.get(dict, "OPM"),
            &mut state.opm,
            |value| match value {
                Object::Int(0) => Some(false),
                Object::Int(1) => Some(true),
                _ => None,
            },
        );
        match self.doc.get(dict, "Font") {
            Ok(None) => {}
            Ok(Some(Object::Array(items))) => {
                state.font = items
                    .first()
                    .and_then(|entry| self.doc.resolve(entry).ok())
                    .map_or(Font::Unknown, |value| self.font_kind(&value))
            }
            _ => state.font = Font::Unknown,
        }
        match self.doc.get_dict(dict, "SMask") {
            // The standard does not settle whether 6.4.3.2 covers the groups of
            // soft masks (docs/adr/0150).
            Ok(Some(mask)) => {
                self.within(false, true, |check| check.mask(&mask, state, object, depth))
            }
            Ok(None) => {}
            Err(error) => {
                // /None is the defined named value and contains no group.
                if !matches!(self.doc.get(dict, "SMask"), Ok(Some(Object::Name(name))) if name == b"None")
                {
                    self.incomplete(object, error.message());
                }
            }
        }
    }

    fn mask(&mut self, mask: &Dict, state: &State, object: u32, depth: usize) {
        let context = match self.doc.get(mask, "S") {
            Ok(Some(Object::Name(name))) if name == b"Luminosity" => Group::LuminosityMask,
            Ok(Some(Object::Name(name))) if name == b"Alpha" => Group::AlphaMask,
            _ => {
                self.incomplete(object, "unknown soft-mask subtype");
                return;
            }
        };
        let Some(group) = mask.get(b"G".as_slice()) else {
            self.incomplete(object, "soft mask has no group");
            return;
        };
        match self.doc.resolve_with_ref(group) {
            Ok((Object::Stream(stream), reference)) => self.form(
                &stream,
                reference,
                state.clone(),
                reference.map_or(object, |id| id.num),
                depth,
                context,
            ),
            _ => self.incomplete(object, "cannot resolve the soft-mask group stream"),
        }
    }

    fn font_kind(&self, value: &Object) -> Font {
        match dict_of(value).and_then(|font| self.doc.get(font, "Subtype").ok().flatten()) {
            Some(Object::Name(name)) if name == b"Type3" => PdfFont::load(self.doc, value)
                .map_or(Font::Unknown, |font| Font::Type3(Arc::new(font))),
            Some(Object::Name(_)) => Font::Ordinary,
            _ => Font::Unknown,
        }
    }

    fn operators(
        &mut self,
        bytes: &[u8],
        resources: &Dict,
        state: State,
        object: u32,
        depth: usize,
    ) {
        let mut ops = Vec::new();
        let spaces = content::space_components(self.doc, Some(resources));
        if let Err(error) =
            content::parse_into_with_spaces(bytes, &mut ops, self.doc.version(), &spaces)
        {
            self.incomplete(object, error.message());
        }
        self.walk(ops, resources, state, object, depth);
    }

    fn show_text<'s, 'b: 's>(
        &mut self,
        texts: impl Iterator<Item = &'s Text<'b>>,
        state: &State,
        resources: &Dict,
        object: u32,
        depth: usize,
    ) -> (bool, bool) {
        let mut bytes = texts.flat_map(Text::bytes).peekable();
        if bytes.peek().is_none() {
            return (false, false);
        }
        match (&state.font, state.text_mode) {
            (Font::Type3(font), _) => {
                // PDF 1.6 §5.2.5: Tr does not govern a Type3 glyph program.
                let Some(type3) = font.type3() else {
                    self.incomplete(object, "could not load Type3 glyph procedures");
                    return (false, false);
                };
                let mut seen = [false; 256];
                let mut ink = state.ink.clone();
                for code in bytes {
                    if std::mem::replace(&mut seen[usize::from(code)], true) {
                        continue;
                    }
                    if depth >= MAX_DEPTH || self.remaining_streams == 0 {
                        self.incomplete(object, "Type3 glyph inspection limit exceeded");
                        break;
                    }
                    self.remaining_streams -= 1;
                    match type3.procedure(self.doc, u16::from(code)) {
                        Ok(Some(procedure)) => {
                            let mut state = state.clone();
                            if procedure.kind == GlyphKind::Uncolored {
                                state.ink = Some(
                                    ink.get_or_insert_with(|| {
                                        Arc::new((state.clone(), resources.clone()))
                                    })
                                    .clone(),
                                );
                            }
                            self.walk(
                                procedure.ops.iter().cloned(),
                                type3.resources().unwrap_or(resources),
                                state,
                                object,
                                depth + 1,
                            )
                        }
                        Ok(None) => {}
                        Err(error) => self.incomplete(object, error.message()),
                    }
                }
                (false, false)
            }
            (Font::Ordinary, 3 | 7) => (false, false),
            (Font::Ordinary, 0 | 4) => (true, false),
            (Font::Ordinary, 1 | 5) => (false, true),
            (Font::Ordinary, 2 | 6) => (true, true),
            _ => {
                self.incomplete(object, "cannot establish the text paint operations");
                (false, false)
            }
        }
    }

    fn walk<'b>(
        &mut self,
        ops: impl IntoIterator<Item = Op<'b>>,
        resources: &Dict,
        mut state: State,
        object: u32,
        depth: usize,
    ) {
        self.blend_resources(resources, object);
        let mut stack = Vec::new();
        let doc = self.doc;
        state.gray.get_or_insert_with(|| {
            space(
                doc,
                resources,
                &Object::Name(b"DeviceGray".to_vec()),
                true,
                0,
            )
        });
        let mut spaces = BTreeMap::<Vec<u8>, Result<Space>>::new();
        let mut select = |name: &[u8]| {
            let selected = if let Some(selected) = spaces.get(name) {
                selected.clone()
            } else {
                let selected = space(doc, resources, &Object::Name(name.to_vec()), true, 0);
                spaces.insert(name.to_vec(), selected.clone());
                selected
            };
            Paint {
                space: selected,
                pattern: None,
                initial: false,
            }
        };
        for op in ops {
            use Operator::*;
            let (fill, stroke) = match op.operator {
                Save => {
                    stack.push(state.clone());
                    (false, false)
                }
                Restore => {
                    if let Some(before) = stack.pop() {
                        state = before;
                    }
                    (false, false)
                }
                ExtGState(name) => {
                    match resource(self.doc, resources, "ExtGState", &name) {
                        Ok((Object::Dict(dict), id)) => {
                            self.apply(&dict, &mut state, id.map_or(object, |id| id.num), depth)
                        }
                        _ => {
                            self.incomplete(
                                object,
                                "cannot resolve the applied ExtGState dictionary",
                            );
                            state.op = None;
                            state.op_stroke = None;
                            state.opm = None;
                            state.font = self::Font::Unknown;
                        }
                    }
                    (false, false)
                }
                FillSpace(name) => {
                    state.fill = select(&name);
                    (false, false)
                }
                StrokeSpace(name) => {
                    state.stroke = select(&name);
                    (false, false)
                }
                FillCmyk(_) => {
                    state.fill = select(b"DeviceCMYK");
                    (false, false)
                }
                StrokeCmyk(_) => {
                    state.stroke = select(b"DeviceCMYK");
                    (false, false)
                }
                FillGray(_) => {
                    state.fill = select(b"DeviceGray");
                    (false, false)
                }
                StrokeGray(_) => {
                    state.stroke = select(b"DeviceGray");
                    (false, false)
                }
                FillRgb(_) => {
                    state.fill = select(b"DeviceRGB");
                    (false, false)
                }
                StrokeRgb(_) => {
                    state.stroke = select(b"DeviceRGB");
                    (false, false)
                }
                FillPattern(name, _) => {
                    state.fill.pattern = Some(name.into_owned());
                    (false, false)
                }
                StrokePattern(name, _) => {
                    state.stroke.pattern = Some(name.into_owned());
                    (false, false)
                }
                Fill | FillEvenOdd => (true, false),
                Stroke | CloseStroke => (false, true),
                FillStroke | FillStrokeEvenOdd | CloseFillStroke | CloseFillStrokeEvenOdd => {
                    (true, true)
                }
                RenderMode(mode) => {
                    state.text_mode = mode;
                    (false, false)
                }
                Font(name, _) => {
                    state.font = resource(self.doc, resources, "Font", &name)
                        .map_or(self::Font::Unknown, |(value, _)| self.font_kind(&value));
                    (false, false)
                }
                ShowText(text) | ShowTextNextLine(text) | ShowTextWithSpacing(_, _, text) => {
                    self.show_text(std::iter::once(&text), &state, resources, object, depth)
                }
                ShowTextArray(items) => self.show_text(
                    items.iter().filter_map(|item| match item {
                        TextItem::Text(text) => Some(text),
                        TextItem::Adjustment(_) => None,
                    }),
                    &state,
                    resources,
                    object,
                    depth,
                ),
                Do(name) => {
                    self.xobject(resources, &name, &state, object, depth);
                    (false, false)
                }
                InlineImage(image) => {
                    self.image(&image.dict, resources, &state, object, depth);
                    (false, false)
                }
                Shade(name) => {
                    self.shade(resources, &name, object);
                    (false, false)
                }
                _ => (false, false),
            };
            if fill {
                self.paint(Side::Fill, &state, resources, object, depth);
            }
            if stroke {
                self.paint(Side::Stroke, &state, resources, object, depth);
            }
        }
    }
}

fn dict_of(value: &Object) -> Option<&Dict> {
    match value {
        Object::Dict(dict) => Some(dict),
        Object::Stream(stream) => Some(&stream.dict),
        _ => None,
    }
}

fn resource(
    doc: &Document,
    resources: &Dict,
    category: &str,
    name: &[u8],
) -> Result<(Object, Option<Ref>)> {
    let entries = doc.get_dict(resources, category)?.unwrap_or_default();
    let object = entries
        .get(name)
        .ok_or_else(|| Error::new(format!("{category} resource is missing")))?;
    doc.resolve_with_ref(object)
}

#[cfg(test)]
mod tests;

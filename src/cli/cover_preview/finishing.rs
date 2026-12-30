use crate::fixed::Fixed;
use crate::json::{self, Object, Value};
use crate::pdf::{Document, Page};

use super::die::Die;

pub(super) type Rect = [Fixed; 4];

#[derive(Clone, Copy)]
pub(super) enum Finish {
    None,
    Gloss,
    Matte,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Cover,
    Jacket,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum PanelKind {
    Front,
    Spine,
    Back,
    FrontFlap,
    BackFlap,
}

pub(super) struct Panel {
    kind: PanelKind,
    pub(super) bounds: Rect,
    index: usize,
}

pub(super) struct Finishing {
    pub(super) pdf_sha256: [u8; 32],
    pub(super) trim_box: Rect,
    bleed_box: Rect,
    pub(super) panels: Vec<Panel>,
    pub(super) finish: Finish,
    pub(super) template: bool,
    /// `None` in version 1, and for a cover of version 2 that is not cut to a die.
    pub(super) die: Option<Die>,
}

const VERSION_1_KEYS: [&str; 11] = [
    "version",
    "pdfSha256",
    "page",
    "kind",
    "trimBox",
    "bleedBox",
    "panels",
    "paper",
    "spine",
    "finish",
    "template",
];

pub(super) type Parsed<T> = Result<T, String>;

impl Finishing {
    pub(super) fn parse(bytes: &[u8]) -> Parsed<Self> {
        let value = json::parse(bytes).ok_or("$: invalid JSON")?;
        let root = object(&value, "$")?;
        let parse_field = |name| field(root, "$", name);
        let version_2 = match parse_field("version")?.integer::<u64>() {
            Some(1) => false,
            Some(2) => true,
            _ => return Err("version: expected integer 1 or 2".into()),
        };
        let added: &[&str] = if version_2 { &["binding", "die"] } else { &[] };
        check_keys(root, "$", &[&VERSION_1_KEYS, added].concat())?;
        let pdf_sha256 = sha256(parse_field("pdfSha256")?, "pdfSha256")?;
        if parse_field("page")?.integer::<u64>() != Some(1) {
            return Err("page: expected page 1 of a one-page PDF".into());
        }
        let kind = match parse_field("kind")?.text() {
            Some("cover") => Kind::Cover,
            Some("jacket") => Kind::Jacket,
            _ => return Err("kind: expected cover or jacket".into()),
        };
        let trim_box = rectangle(parse_field("trimBox")?, "trimBox")?;
        let bleed_box = rectangle(parse_field("bleedBox")?, "bleedBox")?;
        if !contains(bleed_box, trim_box) {
            return Err("trimBox: must lie within bleedBox".into());
        }
        let panels = panels(parse_field("panels")?, trim_box, kind)?;
        if version_2 {
            check_binding(parse_field("binding")?, &panels)?;
        }
        let papers = object(parse_field("paper")?, "paper")?;
        check_keys(papers, "paper", &["body", "output"])?;
        paper(field(papers, "paper", "body")?, "paper.body")?;
        paper(field(papers, "paper", "output")?, "paper.output")?;
        spine(parse_field("spine")?, version_2)?;
        let finish = match parse_field("finish")?.text() {
            Some("none") => Finish::None,
            Some("pp-gloss") => Finish::Gloss,
            Some("pp-matte") => Finish::Matte,
            _ => return Err("finish: expected none, pp-gloss or pp-matte".into()),
        };
        let template = parse_field("template")?
            .boolean()
            .ok_or("template: expected a boolean")?;
        let die = match version_2.then(|| parse_field("die")).transpose()? {
            None | Some(Value::Null) => None,
            Some(value) => Some(Die::parse(value, trim_box, kind == Kind::Jacket)?),
        };
        Ok(Self {
            pdf_sha256,
            trim_box,
            bleed_box,
            panels,
            finish,
            template,
            die,
        })
    }

    pub(super) fn check_pdf(&self, doc: &Document, pages: &[Page]) -> Parsed<()> {
        let [page] = pages else {
            return Err("page: expected the PDF to contain exactly one page".into());
        };
        let dict = doc
            .page_dictionary(page)
            .map_err(|error| format!("page: {error}"))?;
        for (field, key, expected) in [
            ("trimBox", "TrimBox", self.trim_box),
            ("bleedBox", "BleedBox", self.bleed_box),
        ] {
            let actual = doc
                .get(&dict, key)
                .map_err(|error| format!("{field}: {error}"))?
                .ok_or_else(|| format!("{field}: PDF has no explicit {key}"))?;
            if doc
                .rectangle(&actual)
                .map_err(|error| format!("{field}: {error}"))?
                != expected
            {
                return Err(format!("{field}: does not match the PDF {key}"));
            }
        }
        if !contains(page.media_box, self.bleed_box) {
            return Err("bleedBox: must lie within the PDF MediaBox".into());
        }
        Ok(())
    }
}

fn contains(outer: Rect, inner: Rect) -> bool {
    outer[0] <= inner[0] && outer[1] <= inner[1] && inner[2] <= outer[2] && inner[3] <= outer[3]
}

fn rectangle(value: &Value, path: &str) -> Parsed<Rect> {
    let Some([left, bottom, right, top]) = value.array() else {
        return Err(format!(
            "{path}: expected four coordinates [left,bottom,right,top]"
        ));
    };
    let left = number(left, &format!("{path}[0]"))?;
    let bottom = number(bottom, &format!("{path}[1]"))?;
    let right = number(right, &format!("{path}[2]"))?;
    let top = number(top, &format!("{path}[3]"))?;
    if left >= right || bottom >= top {
        return Err(format!("{path}: expected a rectangle with positive area"));
    }
    Ok([left, bottom, right, top])
}

fn panels(value: &Value, trim: Rect, kind: Kind) -> Parsed<Vec<Panel>> {
    use PanelKind::{Back, BackFlap, Front, FrontFlap, Spine};
    let expected: &[PanelKind] = match kind {
        Kind::Cover => &[Back, Spine, Front],
        Kind::Jacket => &[BackFlap, Back, Spine, Front, FrontFlap],
    };
    let values = value.array().ok_or("panels: expected an array")?;
    if values.len() != expected.len() {
        return Err(format!(
            "panels: expected {} panels for this kind",
            expected.len()
        ));
    }
    let mut panels = values
        .iter()
        .enumerate()
        .map(|(index, value)| {
            let path = format!("panels[{index}]");
            let data = object(value, &path)?;
            check_keys(data, &path, &["kind", "box"])?;
            let kind = match field(data, &path, "kind")?.text() {
                Some("front") => Front,
                Some("spine") => Spine,
                Some("back") => Back,
                Some("frontFlap") => FrontFlap,
                Some("backFlap") => BackFlap,
                _ => return Err(format!("{path}.kind: unknown panel kind")),
            };
            let bounds = rectangle(field(data, &path, "box")?, &format!("{path}.box"))?;
            if !contains(trim, bounds) || bounds[1] != trim[1] || bounds[3] != trim[3] {
                return Err(format!(
                    "{path}.box: must span the height of trimBox and lie inside it"
                ));
            }
            Ok(Panel {
                kind,
                bounds,
                index,
            })
        })
        .collect::<Parsed<Vec<_>>>()?;
    panels.sort_by_key(|panel| panel.bounds[0]);
    let mut edge = trim[0];
    for panel in &panels {
        if panel.bounds[0] != edge {
            return Err(format!(
                "panels[{}].box: panel leaves a gap or overlaps its neighbor",
                panel.index
            ));
        }
        edge = panel.bounds[2];
    }
    if edge != trim[2] {
        return Err("panels: must cover trimBox".into());
    }
    let order = panels.iter().map(|panel| panel.kind);
    if !order.clone().eq(expected.iter().copied()) && !order.eq(expected.iter().rev().copied()) {
        return Err("panels: expected the panel order of a left- or right-bound cover".into());
    }
    Ok(panels)
}

/// Checks the binding against the panels, which are in the order of their
/// left edges: the back is on the left of a left-bound cover.
fn check_binding(value: &Value, panels: &[Panel]) -> Parsed<()> {
    let left = match value.text() {
        Some("left") => true,
        Some("right") => false,
        _ => return Err("binding: expected left or right".into()),
    };
    if left == matches!(panels[0].kind, PanelKind::Back | PanelKind::BackFlap) {
        Ok(())
    } else {
        Err("binding: does not match the order of the panels".into())
    }
}

fn paper(value: &Value, path: &str) -> Parsed<()> {
    let data = object(value, path)?;
    check_keys(data, path, &["name", "weight", "thicknessMm"])?;
    if field(data, path, "name")?
        .text()
        .is_none_or(|name| name.trim().is_empty())
    {
        return Err(format!("{path}.name: expected a nonempty string"));
    }
    if let Some(value) = data.get("thicknessMm") {
        positive(value, &format!("{path}.thicknessMm"))?;
    }
    let weight_path = format!("{path}.weight");
    let weight = object(field(data, path, "weight")?, &weight_path)?;
    if let Some(gsm) = weight.get("grammageGsm") {
        check_keys(weight, &weight_path, &["grammageGsm"])?;
        positive(gsm, &format!("{weight_path}.grammageGsm"))?;
    } else {
        check_keys(
            weight,
            &weight_path,
            &["kg", "widthMm", "heightMm", "sheets"],
        )?;
        for key in ["kg", "widthMm", "heightMm"] {
            positive(
                field(weight, &weight_path, key)?,
                &format!("{weight_path}.{key}"),
            )?;
        }
        positive_integer(
            field(weight, &weight_path, "sheets")?,
            &format!("{weight_path}.sheets"),
        )?;
    }
    Ok(())
}

fn spine(value: &Value, version_2: bool) -> Parsed<()> {
    let data = object(value, "spine")?;
    positive(field(data, "spine", "widthMm")?, "spine.widthMm")?;
    match field(data, "spine", "mode")?.text() {
        Some("explicit") => check_keys(data, "spine", &["mode", "widthMm"])?,
        Some("automatic") => {
            check_keys(
                data,
                "spine",
                &["mode", "widthMm", "bodyPages", "adjustmentMm"],
            )?;
            positive_integer(field(data, "spine", "bodyPages")?, "spine.bodyPages")?;
            number(field(data, "spine", "adjustmentMm")?, "spine.adjustmentMm")?;
        }
        Some("production") if version_2 => {
            check_keys(
                data,
                "spine",
                &[
                    "mode",
                    "widthMm",
                    "productionPdfSha256",
                    "blockThicknessMm",
                    "adjustmentMm",
                ],
            )?;
            sha256(
                field(data, "spine", "productionPdfSha256")?,
                "spine.productionPdfSha256",
            )?;
            positive(
                field(data, "spine", "blockThicknessMm")?,
                "spine.blockThicknessMm",
            )?;
            number(field(data, "spine", "adjustmentMm")?, "spine.adjustmentMm")?;
        }
        _ if version_2 => {
            return Err("spine.mode: expected explicit, automatic or production".into());
        }
        _ => return Err("spine.mode: expected explicit or automatic".into()),
    }
    Ok(())
}

pub(super) fn object<'a>(value: &'a Value, path: &str) -> Parsed<&'a Object> {
    value
        .object()
        .ok_or_else(|| format!("{path}: expected an object"))
}

fn member(path: &str, key: &str) -> String {
    if path == "$" {
        key.to_owned()
    } else {
        format!("{path}.{key}")
    }
}

pub(super) fn field<'a>(value: &'a Object, path: &str, key: &str) -> Parsed<&'a Value> {
    value
        .get(key)
        .ok_or_else(|| format!("{}: missing member", member(path, key)))
}

pub(super) fn check_keys(value: &Object, path: &str, keys: &[&str]) -> Parsed<()> {
    match value.keys().find(|key| !keys.contains(&key.as_str())) {
        Some(key) => Err(format!("{}: unknown member", member(path, key))),
        None => Ok(()),
    }
}

fn positive_integer(value: &Value, path: &str) -> Parsed<()> {
    if value.integer::<u64>().is_some_and(|number| number > 0) {
        Ok(())
    } else {
        Err(format!("{path}: expected a positive integer"))
    }
}

/// A digest of 64 lowercase hexadecimal digits.
pub(super) fn sha256(value: &Value, path: &str) -> Parsed<[u8; 32]> {
    value
        .text()
        .filter(|text| text.len() == 64)
        .and_then(json::hex_bytes)
        .and_then(|bytes| bytes.try_into().ok())
        .ok_or_else(|| format!("{path}: expected 64 lowercase hexadecimal digits"))
}

pub(super) fn positive(value: &Value, path: &str) -> Parsed<Fixed> {
    let number = number(value, path)?;
    if number > Fixed::ZERO {
        Ok(number)
    } else {
        Err(format!("{path}: expected a positive number"))
    }
}

pub(super) fn number(value: &Value, path: &str) -> Parsed<Fixed> {
    let Value::Number(value) = value else {
        return Err(format!("{path}: expected a number"));
    };
    fixed_number(value)
        .ok_or_else(|| format!("{path}: number is outside the supported fixed-point range"))
}

fn fixed_number(value: &str) -> Option<Fixed> {
    let Some((base, exponent)) = value.split_once(['e', 'E']) else {
        return Fixed::parse(value.as_bytes()).ok();
    };
    let exponent: i64 = exponent.parse().ok()?;
    let unsigned = base.strip_prefix('-').unwrap_or(base);
    let (integer, fraction) = unsigned.split_once('.').unwrap_or((unsigned, ""));
    let decimal = i64::try_from(integer.len()).ok()?.checked_add(exponent)?;
    let digits = format!("{integer}{fraction}");
    let significant = digits.trim_start_matches('0');
    if significant.is_empty() {
        return Some(Fixed::ZERO);
    }
    let leading = i64::try_from(digits.len() - significant.len()).ok()?;
    let point = decimal.checked_sub(leading)?;
    let mut text = if base.starts_with('-') {
        "-".to_owned()
    } else {
        String::new()
    };
    match point {
        ..=-11 => return Some(Fixed::ZERO),
        -10..=0 => {
            text.push_str("0.");
            text.extend(std::iter::repeat_n('0', (-point) as usize));
            text.push_str(significant);
        }
        1..=10 => {
            let point = point as usize;
            if point < significant.len() {
                text.push_str(&significant[..point]);
                text.push('.');
                text.push_str(&significant[point..]);
            } else {
                text.push_str(significant);
                text.extend(std::iter::repeat_n('0', point - significant.len()));
            }
        }
        _ => return None,
    }
    Fixed::parse(text.as_bytes()).ok()
}

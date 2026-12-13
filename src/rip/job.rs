//! JSON production settings shared by rip and rip-check (ADR 0087).

use std::collections::{BTreeMap, BTreeSet};

use crate::error::{Error, Result};
use crate::json::{self, Value};
use crate::pdf::PageBox;

use super::{Compression, Delivery, GrayDepth, Output, Screen, TiffJob};

pub struct Job {
    pub tiff: TiffJob,
    pub page_box: PageBox,
}

impl Job {
    pub fn parse(bytes: &[u8]) -> Result<Self> {
        let value = json::parse(bytes).ok_or_else(|| invalid("expected JSON"))?;
        let fields = json::fields(&value, &["dpi", "box", "plates", "delivery"])
            .ok_or_else(|| invalid("expected dpi, box, plates and delivery"))?;
        let dpi = fields["dpi"]
            .integer::<u32>()
            .filter(|&dpi| dpi > 0)
            .ok_or_else(|| invalid("dpi must be positive"))?;
        let page_box = match fields["box"].text() {
            Some("media") => PageBox::Media,
            Some("crop") => PageBox::Crop,
            Some("bleed") => PageBox::Bleed,
            Some("trim") => PageBox::Trim,
            Some("art") => PageBox::Art,
            _ => return Err(invalid("box must be media, crop, bleed, trim or art")),
        };
        let plates = by_plate(&fields["plates"], "plates", output)?;
        let delivery = by_plate(&fields["delivery"], "delivery", delivery)?;
        if plates.is_empty() || plates.keys().ne(delivery.keys()) {
            return Err(invalid(
                "plates and delivery must name the same nonempty set of plates",
            ));
        }
        Ok(Self {
            tiff: TiffJob {
                dpi,
                plates,
                delivery,
            },
            page_box,
        })
    }
}

fn by_plate<T>(
    value: &Value,
    field: &str,
    read: impl Fn(&Value) -> Result<T>,
) -> Result<BTreeMap<Vec<u8>, T>> {
    let map = value
        .object()
        .ok_or_else(|| invalid(&format!("{field} must be an object")))?;
    map.iter()
        .map(|(name, value)| {
            if name.is_empty() {
                return Err(invalid("plate names must not be empty"));
            }
            Ok((name.as_bytes().to_vec(), read(value)?))
        })
        .collect()
}

fn output(value: &Value) -> Result<Output> {
    let kind = value
        .object()
        .and_then(|fields| fields.get("kind"))
        .and_then(Value::text);
    match kind {
        Some("screen") => {
            let value = json::fields(value, &["kind", "cell"])
                .ok_or_else(|| invalid("screen output requires a cell"))?;
            let cell = json::fields(&value["cell"], &["p", "q", "m", "dx", "dy"])
                .ok_or_else(|| invalid("screen cell requires p, q, m, dx and dy"))?;
            Ok(Output::Screen(Screen {
                p: cell["p"]
                    .integer::<u32>()
                    .filter(|&n| n > 0)
                    .ok_or_else(|| invalid("p must be positive"))?,
                q: cell["q"]
                    .integer()
                    .ok_or_else(|| invalid("q must be a signed integer"))?,
                m: cell["m"]
                    .integer::<u32>()
                    .filter(|&n| n > 0)
                    .ok_or_else(|| invalid("m must be positive"))?,
                dx: cell["dx"]
                    .integer()
                    .ok_or_else(|| invalid("dx must be a signed integer"))?,
                dy: cell["dy"]
                    .integer()
                    .ok_or_else(|| invalid("dy must be a signed integer"))?,
            }))
        }
        Some("gray") => {
            let value = json::fields(value, &["kind", "bits"])
                .ok_or_else(|| invalid("gray output requires bits"))?;
            let depth = match value["bits"].integer::<u8>() {
                Some(8) => GrayDepth::Eight,
                Some(16) => GrayDepth::Sixteen,
                _ => return Err(invalid("gray bits must be 8 or 16")),
            };
            Ok(Output::Gray(depth))
        }
        _ => Err(invalid("plate output kind must be screen or gray")),
    }
}

fn delivery(value: &Value) -> Result<Delivery> {
    let value = json::fields(
        value,
        &["embeddedScreenRequired", "compression", "acceptedBits"],
    )
    .ok_or_else(|| {
        invalid("delivery requires embeddedScreenRequired, compression and acceptedBits")
    })?;
    let embedded_screen_required = value["embeddedScreenRequired"]
        .boolean()
        .ok_or_else(|| invalid("embeddedScreenRequired must be a boolean"))?;
    let compression = match value["compression"].text() {
        Some("none") => Compression::None,
        Some("group4") => Compression::Group4,
        _ => return Err(invalid("compression must be none or group4")),
    };
    let accepted_bits = value["acceptedBits"]
        .array()
        .and_then(|bits| {
            bits.iter()
                .map(|item| item.integer::<u8>().filter(|n| matches!(n, 1 | 8 | 16)))
                .collect::<Option<Vec<_>>>()
        })
        .filter(|bits| !bits.is_empty() && bits.iter().collect::<BTreeSet<_>>().len() == bits.len())
        .ok_or_else(|| {
            invalid("acceptedBits must be a nonempty list of distinct values from 1, 8 and 16")
        })?;
    Ok(Delivery {
        embedded_screen_required,
        compression,
        accepted_bits,
    })
}

fn invalid(what: &str) -> Error {
    Error::new(format!("invalid job.json: {what}"))
}

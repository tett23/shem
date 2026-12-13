//! Golem root ADR 0660 plate-file input.

use std::collections::BTreeMap;

use crate::error::{Error, Result};
use crate::json::{self, Value};
use crate::rip_input::Digest;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlateRole {
    Spot,
    White,
    Varnish,
    OpVarnish,
    HighUv,
    Emboss,
    PseudoEmboss,
    Foil,
    Height,
}

impl PlateRole {
    fn parse(value: &str) -> Result<Self> {
        match value {
            "spot" => Ok(Self::Spot),
            "white" => Ok(Self::White),
            "varnish" => Ok(Self::Varnish),
            "op-varnish" => Ok(Self::OpVarnish),
            "high-uv" => Ok(Self::HighUv),
            "emboss" => Ok(Self::Emboss),
            "pseudo-emboss" => Ok(Self::PseudoEmboss),
            "foil" => Ok(Self::Foil),
            "height" => Ok(Self::Height),
            _ => Err(bad("unknown role")),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlateInstruction {
    pub role: PlateRole,
    pub cmyk: [u16; 4],
    pub max_um: Option<u64>,
}

/// The plate instructions and the bound PDF digest from plates.json v1.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlateFile {
    pub pdf_sha256: Digest,
    pub plates: BTreeMap<Vec<u8>, PlateInstruction>,
}

impl PlateFile {
    pub fn parse(bytes: &[u8]) -> Result<Self> {
        let value = json::parse(bytes).ok_or_else(|| bad("expected JSON"))?;
        let object = json::fields(&value, &["version", "pdfSha256", "plates"])
            .ok_or_else(|| bad("expected version, pdfSha256 and plates"))?;
        if object["version"].integer::<u8>() != Some(1) {
            return Err(bad("version must be 1"));
        }
        let pdf_sha256 = object["pdfSha256"]
            .text()
            .and_then(json::hex_bytes)
            .and_then(|bytes| bytes.try_into().ok())
            .ok_or_else(|| bad("pdfSha256 must have 64 lowercase hexadecimal digits"))?;
        let entries = object["plates"]
            .array()
            .ok_or_else(|| bad("plates must be an array"))?;
        let mut plates = BTreeMap::new();
        for entry in entries {
            let (name, instruction) = plate(entry)?;
            if plates.insert(name, instruction).is_some() {
                return Err(bad("duplicate plate name"));
            }
        }
        Ok(Self { pdf_sha256, plates })
    }
}

fn plate(value: &Value) -> Result<(Vec<u8>, PlateInstruction)> {
    let object = json::fields(value, &["name", "role", "cmyk", "maxUm"])
        .ok_or_else(|| bad("expected name, role, cmyk and maxUm"))?;
    let name = object["name"]
        .text()
        .ok_or_else(|| bad("name must be a string"))?
        .as_bytes();
    if name.is_empty()
        || matches!(
            name,
            b"C" | b"M"
                | b"Y"
                | b"K"
                | b"Cyan"
                | b"Magenta"
                | b"Yellow"
                | b"Black"
                | b"All"
                | b"None"
        )
    {
        return Err(bad("empty or reserved plate name"));
    }
    let role = PlateRole::parse(
        object["role"]
            .text()
            .ok_or_else(|| bad("role must be a string"))?,
    )?;
    let cmyk = object["cmyk"]
        .array()
        .and_then(|channels| <&[Value; 4]>::try_from(channels).ok())
        .ok_or_else(|| bad("cmyk needs four components"))?;
    let channel = |value: &Value| {
        value
            .integer::<u16>()
            .ok_or_else(|| bad("cmyk is outside 0–65535"))
    };
    let cmyk = [
        channel(&cmyk[0])?,
        channel(&cmyk[1])?,
        channel(&cmyk[2])?,
        channel(&cmyk[3])?,
    ];
    let max_um = match &object["maxUm"] {
        Value::Null => None,
        other => Some(
            other
                .integer::<u64>()
                .ok_or_else(|| bad("maxUm must be an integer or null"))?,
        ),
    };
    if (role == PlateRole::Height && max_um.is_none_or(|value| value == 0))
        || (role != PlateRole::Height && max_um.is_some())
    {
        return Err(bad(
            "maxUm must be positive for height and null for other roles",
        ));
    }
    Ok((name.to_vec(), PlateInstruction { role, cmyk, max_um }))
}

fn bad(what: &str) -> Error {
    Error::new(format!("invalid plates.json: {what}"))
}

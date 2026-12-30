//! Golem root ADR 0660 plate-file input.

use std::collections::BTreeMap;

use crate::error::{Error, Result};
use crate::json::{self, Value};
use crate::rip_input::Digest;

use super::UnprintedPlate;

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
    Deboss,
    Cut,
    Crease,
    Perforate,
}

/// How production treats a role (docs/adr/0145).
struct RoleRule {
    name: &'static str,
    role: PlateRole,
    /// The first version of plates.json with the role.
    since: u8,
    /// Whether the plate stops a painting of Separation `All`.
    rejects_all: bool,
    /// Whether the plate has a TIFF.
    printed: bool,
}

const fn rule(
    name: &'static str,
    role: PlateRole,
    since: u8,
    rejects_all: bool,
    printed: bool,
) -> RoleRule {
    RoleRule {
        name,
        role,
        since,
        rejects_all,
        printed,
    }
}

const ROLES: [RoleRule; 13] = [
    rule("spot", PlateRole::Spot, 1, false, true),
    rule("white", PlateRole::White, 1, true, true),
    rule("varnish", PlateRole::Varnish, 1, true, true),
    rule("op-varnish", PlateRole::OpVarnish, 1, true, true),
    rule("high-uv", PlateRole::HighUv, 1, true, true),
    rule("emboss", PlateRole::Emboss, 1, true, true),
    rule("pseudo-emboss", PlateRole::PseudoEmboss, 1, true, true),
    rule("foil", PlateRole::Foil, 1, true, true),
    rule("height", PlateRole::Height, 1, true, true),
    rule("deboss", PlateRole::Deboss, 2, true, true),
    rule("cut", PlateRole::Cut, 2, true, false),
    rule("crease", PlateRole::Crease, 2, true, false),
    rule("perforate", PlateRole::Perforate, 2, true, false),
];

impl PlateRole {
    fn parse(value: &str, version: u8) -> Result<Self> {
        ROLES
            .iter()
            .find(|rule| rule.name == value && rule.since <= version)
            .map(|rule| rule.role)
            .ok_or_else(|| bad("unknown role"))
    }

    fn rule(self) -> &'static RoleRule {
        ROLES
            .iter()
            .find(|rule| rule.role == self)
            .expect("the table has every role")
    }

    /// The name of the role in plates.json.
    pub fn name(self) -> &'static str {
        self.rule().name
    }

    pub(super) fn rejects_all(self) -> bool {
        self.rule().rejects_all
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlateInstruction {
    pub role: PlateRole,
    pub cmyk: [u16; 4],
    pub max_um: Option<u64>,
    /// What the printer is told of the material, such as a foil. Production
    /// does not interpret it. Version 1 has none.
    pub material: Option<String>,
}

/// The plate instructions and the bound PDF digest from plates.json version 1
/// or 2.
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
        let version = object["version"]
            .integer::<u8>()
            .filter(|version| matches!(version, 1 | 2))
            .ok_or_else(|| bad("version must be 1 or 2"))?;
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
            let (name, instruction) = plate(entry, version)?;
            if plates.insert(name, instruction).is_some() {
                return Err(bad("duplicate plate name"));
            }
        }
        Ok(Self { pdf_sha256, plates })
    }

    /// The plates that have no TIFF, in byte order of their names.
    pub(crate) fn unprinted(&self) -> Vec<UnprintedPlate> {
        self.plates
            .iter()
            .filter(|(_, plate)| !plate.role.rule().printed)
            .map(|(name, plate)| UnprintedPlate {
                name: name.clone(),
                role: plate.role,
            })
            .collect()
    }
}

fn plate(value: &Value, version: u8) -> Result<(Vec<u8>, PlateInstruction)> {
    let object = if version == 1 {
        json::fields(value, &["name", "role", "cmyk", "maxUm"])
            .ok_or_else(|| bad("expected name, role, cmyk and maxUm"))?
    } else {
        json::fields(value, &["name", "role", "cmyk", "maxUm", "material"])
            .ok_or_else(|| bad("expected name, role, cmyk, maxUm and material"))?
    };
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
        version,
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
    let material = match object.get("material") {
        None | Some(Value::Null) => None,
        Some(value) => Some(
            value
                .text()
                .filter(|material| !material.is_empty())
                .ok_or_else(|| bad("material must be a nonempty string or null"))?
                .to_owned(),
        ),
    };
    Ok((
        name.to_vec(),
        PlateInstruction {
            role,
            cmyk,
            max_um,
            material,
        },
    ))
}

fn bad(what: &str) -> Error {
    Error::new(format!("invalid plates.json: {what}"))
}

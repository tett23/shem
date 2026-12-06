//! PDF resource metadata checked before replacing unrenderable content.

use super::{Dict, Document, MAX_STREAM_BYTES, Object, Ref, Stream};
use crate::error::{Error, Result};
use crate::fixed::Fixed;

/// Undefined objects are normally PDF null. A replacement must not hide
/// a broken reference in the resource it is substituting.
pub(crate) fn resolve(doc: &Document, value: &Object) -> Result<(Object, Option<Ref>)> {
    let (resolved, reference) = doc.resolve_with_ref(value)?;
    if let Object::Ref(original) = value
        && reference.is_none()
    {
        return Err(Error::new("unresolved resource reference").at_object(original.num));
    }
    Ok((resolved, reference))
}

pub(crate) fn value(doc: &Document, object: &Object) -> Result<Object> {
    resolve(doc, object).map(|(value, _)| value)
}

pub(crate) fn get(doc: &Document, dict: &Dict, key: &str) -> Result<Option<Object>> {
    match dict
        .get(key.as_bytes())
        .map(|v| value(doc, v))
        .transpose()?
    {
        None | Some(Object::Null) => Ok(None),
        entry => Ok(entry),
    }
}

pub(crate) fn required(doc: &Document, dict: &Dict, key: &str) -> Result<Object> {
    get(doc, dict, key)?.ok_or_else(|| Error::new(format!("missing {key} in resource")))
}

pub(crate) fn invalid(key: &str) -> Error {
    Error::new(format!("invalid {key} in resource"))
}

pub(crate) fn number(doc: &Document, object: &Object) -> Result<Fixed> {
    value(doc, object)?
        .as_number()
        .ok_or_else(|| invalid("numeric value"))?
}

pub(crate) fn numbers(doc: &Document, object: &Object, key: &str) -> Result<Vec<Fixed>> {
    let Object::Array(array) = value(doc, object)? else {
        return Err(invalid(key));
    };
    array.iter().map(|sample| number(doc, sample)).collect()
}

pub(crate) fn range(doc: &Document, object: &Object, key: &str, count: usize) -> Result<()> {
    let values = numbers(doc, object, key)?;
    let (pairs, rest) = values.as_chunks::<2>();
    if !rest.is_empty() || pairs.len() != count || pairs.iter().any(|[a, b]| a > b) {
        return Err(invalid(key));
    }
    Ok(())
}

pub(crate) fn data(doc: &Document, stream: &Stream) -> Result<Vec<u8>> {
    let bytes = super::filter::decode_with(&stream.dict, &stream.data, MAX_STREAM_BYTES, |v| {
        value(doc, v)
    })?;
    if bytes.len() > MAX_STREAM_BYTES {
        return Err(crate::flate::too_large(MAX_STREAM_BYTES));
    }
    Ok(bytes)
}

/// Describes color metadata without applying a tint or an ICC profile.
pub(crate) struct Color {
    pub(crate) components: usize,
    pub(crate) indexed: bool,
}

pub(crate) fn color(doc: &Document, resources: &Dict, object: &Object) -> Result<Color> {
    color_space(doc, resources, object, 0)
}

fn color_space(doc: &Document, resources: &Dict, object: &Object, depth: usize) -> Result<Color> {
    if depth == 32 {
        return Err(invalid("ColorSpace nesting"));
    }
    let object = value(doc, object)?;
    let nested = |object| color_space(doc, resources, object, depth + 1);
    let components = match &object {
        Object::Name(name) => match name.as_slice() {
            b"DeviceGray" => 1,
            b"DeviceRGB" => 3,
            b"DeviceCMYK" => 4,
            b"Pattern" => return Err(invalid("ColorSpace")),
            _ => {
                let Some(Object::Dict(spaces)) = get(doc, resources, "ColorSpace")? else {
                    return Err(invalid("ColorSpace"));
                };
                return nested(spaces.get(name).ok_or_else(|| invalid("ColorSpace"))?);
            }
        },
        Object::Array(entries) => {
            let Some((kind, fields)) = entries.split_first() else {
                return Err(invalid("ColorSpace"));
            };
            match (value(doc, kind)?.as_name(), fields) {
                (Some(b"CalGray" | b"CalRGB" | b"Lab"), [parameters]) => {
                    let Object::Dict(parameters) = value(doc, parameters)? else {
                        return Err(invalid("ColorSpace parameters"));
                    };
                    let point = numbers(
                        doc,
                        &required(doc, &parameters, "WhitePoint")?,
                        "WhitePoint",
                    )?;
                    if !matches!(point.as_slice(), [x, y, z] if *x > Fixed::ZERO && *y == Fixed::ONE && *z > Fixed::ZERO)
                    {
                        return Err(invalid("WhitePoint"));
                    }
                    if value(doc, kind)?.as_name() == Some(b"CalGray") {
                        1
                    } else {
                        3
                    }
                }
                (Some(b"ICCBased"), [profile]) => {
                    let Object::Stream(profile) = value(doc, profile)? else {
                        return Err(invalid("ICCBased profile"));
                    };
                    let Some(n @ (1 | 3 | 4)) = required(doc, &profile.dict, "N")?.as_int() else {
                        return Err(invalid("ICCBased N"));
                    };
                    if let Some(alternate) = get(doc, &profile.dict, "Alternate")?
                        && nested(&alternate)?.components != n as usize
                    {
                        return Err(invalid("ICCBased Alternate"));
                    }
                    if let Some(ranges) = get(doc, &profile.dict, "Range")? {
                        range(doc, &ranges, "ICCBased Range", n as usize)?;
                    }
                    data(doc, &profile)?;
                    n as usize
                }
                (Some(b"Indexed"), [base, high, table]) => {
                    let base = nested(base)?;
                    let Some(high @ 0..=255) = value(doc, high)?.as_int() else {
                        return Err(invalid("Indexed hival"));
                    };
                    let table = match value(doc, table)? {
                        Object::String(bytes) => bytes,
                        Object::Stream(stream) => data(doc, &stream)?,
                        _ => return Err(invalid("Indexed lookup")),
                    };
                    if base.indexed || table.len() != (high as usize + 1) * base.components {
                        return Err(invalid("Indexed base or lookup"));
                    }
                    return Ok(Color {
                        components: 1,
                        indexed: true,
                    });
                }
                (Some(b"Separation"), [name, alternate, tint]) => {
                    if value(doc, name)?.as_name().is_none() {
                        return Err(invalid("Separation name"));
                    }
                    function(doc, tint, 1, nested(alternate)?.components)?;
                    1
                }
                (Some(b"DeviceN"), [names, alternate, tint, attributes @ ..])
                    if attributes.len() <= 1 =>
                {
                    let Object::Array(names) = value(doc, names)? else {
                        return Err(invalid("DeviceN names"));
                    };
                    if names.is_empty() || names.len() > 32 {
                        return Err(invalid("DeviceN names"));
                    }
                    for name in &names {
                        if value(doc, name)?.as_name().is_none() {
                            return Err(invalid("DeviceN name"));
                        }
                    }
                    for attributes in attributes {
                        if !matches!(value(doc, attributes)?, Object::Dict(_)) {
                            return Err(invalid("DeviceN attributes"));
                        }
                    }
                    function(doc, tint, names.len(), nested(alternate)?.components)?;
                    names.len()
                }
                _ => return Err(invalid("ColorSpace")),
            }
        }
        _ => return Err(invalid("ColorSpace")),
    };
    Ok(Color {
        components,
        indexed: false,
    })
}

pub(crate) fn function(
    doc: &Document,
    object: &Object,
    inputs: usize,
    outputs: usize,
) -> Result<()> {
    function_at(doc, object, inputs, outputs, 0)
}

fn function_at(
    doc: &Document,
    object: &Object,
    inputs: usize,
    outputs: usize,
    depth: usize,
) -> Result<()> {
    if depth == 32 {
        return Err(invalid("Function nesting"));
    }
    let object = value(doc, object)?;
    let (dict, stream) = match &object {
        Object::Dict(dict) => (dict, None),
        Object::Stream(stream) => (&stream.dict, Some(stream)),
        _ => return Err(invalid("Function")),
    };
    range(
        doc,
        &required(doc, dict, "Domain")?,
        "Function Domain",
        inputs,
    )?;
    let limits = get(doc, dict, "Range")?;
    if let Some(limits) = &limits {
        range(doc, limits, "Function Range", outputs)?;
    }
    match (required(doc, dict, "FunctionType")?.as_int(), stream) {
        (Some(0), Some(stream)) if limits.is_some() => {
            let Object::Array(sizes) = required(doc, dict, "Size")? else {
                return Err(invalid("Function Size"));
            };
            if sizes.len() != inputs {
                return Err(invalid("Function Size"));
            }
            let mut count = outputs;
            for size in &sizes {
                let size = value(doc, size)?
                    .as_int()
                    .and_then(|n| usize::try_from(n).ok().filter(|n| *n > 0))
                    .ok_or_else(|| invalid("Function Size"))?;
                count = count.checked_mul(size).ok_or_else(Error::overflow)?;
            }
            let Some(bits @ (1 | 2 | 4 | 8 | 12 | 16 | 24 | 32)) =
                required(doc, dict, "BitsPerSample")?.as_int()
            else {
                return Err(invalid("BitsPerSample"));
            };
            if let Some(order) = get(doc, dict, "Order")?
                && !matches!(order.as_int(), Some(1 | 3))
            {
                return Err(invalid("Function Order"));
            }
            for (key, size) in [("Encode", 2 * inputs), ("Decode", 2 * outputs)] {
                if let Some(values) = get(doc, dict, key)?
                    && numbers(doc, &values, key)?.len() != size
                {
                    return Err(invalid(key));
                }
            }
            let expected = count
                .checked_mul(bits as usize)
                .ok_or_else(Error::overflow)?
                .div_ceil(8);
            if expected > MAX_STREAM_BYTES || data(doc, stream)?.len() != expected {
                return Err(invalid("Function samples"));
            }
        }
        (Some(2), None) if inputs == 1 => {
            number(doc, &required(doc, dict, "N")?)?;
            for key in ["C0", "C1"] {
                let count = match get(doc, dict, key)? {
                    Some(values) => numbers(doc, &values, key)?.len(),
                    None => 1,
                };
                if count != outputs {
                    return Err(invalid(key));
                }
            }
        }
        (Some(3), None) if inputs == 1 => {
            let Object::Array(parts) = required(doc, dict, "Functions")? else {
                return Err(invalid("Functions"));
            };
            let bounds = numbers(doc, &required(doc, dict, "Bounds")?, "Bounds")?;
            let encode = numbers(doc, &required(doc, dict, "Encode")?, "Encode")?;
            if parts.is_empty()
                || bounds.len() != parts.len() - 1
                || encode.len() != 2 * parts.len()
            {
                return Err(invalid("Function pieces"));
            }
            let domain = numbers(doc, &required(doc, dict, "Domain")?, "Domain")?;
            if bounds.iter().any(|&b| b < domain[0] || b > domain[1])
                || bounds.windows(2).any(|pair| pair[0] > pair[1])
            {
                return Err(invalid("Bounds"));
            }
            for part in &parts {
                function_at(doc, part, inputs, outputs, depth + 1)?;
            }
        }
        (Some(4), Some(stream)) if limits.is_some() => {
            if data(doc, stream)?.is_empty() {
                return Err(invalid("calculator Function stream"));
            }
        }
        _ => return Err(invalid("FunctionType")),
    }
    Ok(())
}

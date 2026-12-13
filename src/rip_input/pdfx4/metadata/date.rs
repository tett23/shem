//! The PDF and XMP date components used in the ISO 15930-7 Info crosswalk.

use super::{Problem, Result};

const INVALID: Problem = Problem::Invalid("invalid PDF or XMP metadata date");
const LOCAL_TIME: Problem = Problem::Unsupported("metadata date has no UTC offset");

#[derive(Debug, PartialEq, Eq)]
pub(super) struct Date {
    utc_seconds: i64,
    precision: usize,
    fraction: String,
}

fn number(text: &str) -> Result<i64> {
    if !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit()) {
        text.parse().map_err(|_| INVALID)
    } else {
        Err(INVALID)
    }
}

fn offset(zone: &str, separator: char) -> Result<i64> {
    if zone == "Z" || zone == "z" {
        return Ok(0);
    }
    let (sign, body) = if let Some(zone) = zone.strip_prefix('+') {
        (1, zone)
    } else if let Some(zone) = zone.strip_prefix('-') {
        (-1, zone)
    } else if zone.is_empty() {
        return Err(LOCAL_TIME);
    } else {
        return Err(INVALID);
    };
    let (hours, minutes) = if separator == '\'' {
        let body = body.strip_suffix('\'').unwrap_or(body);
        body.split_once(separator).unwrap_or((body, "00"))
    } else {
        body.split_once(separator).ok_or(INVALID)?
    };
    if hours.len() != 2 || minutes.len() != 2 {
        return Err(INVALID);
    }
    let (hours, minutes) = (number(hours)?, number(minutes)?);
    if hours > 23 || minutes > 59 {
        return Err(INVALID);
    }
    Ok(sign * (hours * 60 + minutes) * 60)
}

fn normalize(parts: &[i64], zone: i64, fraction: &str) -> Result<Date> {
    let year = parts[0];
    let get = |index, default| parts.get(index).copied().unwrap_or(default);
    let (month, day, hour, minute, second) =
        (get(1, 1), get(2, 1), get(3, 0), get(4, 0), get(5, 0));
    if !(1..=9999).contains(&year)
        || !(1..=12).contains(&month)
        || hour > 23
        || minute > 59
        || second > 59
    {
        return Err(INVALID);
    }
    let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    let months = [
        31,
        if leap { 29 } else { 28 },
        31,
        30,
        31,
        30,
        31,
        31,
        30,
        31,
        30,
        31,
    ];
    if !(1..=months[(month - 1) as usize]).contains(&day) {
        return Err(INVALID);
    }
    let years = year - 1;
    let days = 365 * years + years / 4 - years / 100
        + years / 400
        + months[..(month - 1) as usize].iter().sum::<i64>()
        + day
        - 1;
    Ok(Date {
        utc_seconds: ((days * 24 + hour) * 60 + minute) * 60 + second - zone,
        precision: parts.len(),
        fraction: fraction.trim_end_matches('0').to_owned(),
    })
}

pub(super) fn pdf(text: &str) -> Result<Date> {
    let text = text.strip_prefix("D:").unwrap_or(text);
    let components = text.bytes().take_while(u8::is_ascii_digit).count();
    if !matches!(components, 4 | 6 | 8 | 10 | 12 | 14) {
        return Err(INVALID);
    }
    let (local, zone) = text.split_at(components);
    let mut parts = vec![number(&local[..4])?];
    for pair in local.as_bytes()[4..].as_chunks::<2>().0 {
        parts.push(number(std::str::from_utf8(pair).expect("ASCII digits"))?);
    }
    let zone = if zone.is_empty() && parts.len() < 4 {
        0
    } else {
        offset(zone, '\'')?
    };
    normalize(&parts, zone, "")
}

pub(super) fn xmp(text: &str) -> Result<Date> {
    let (date, time) = match text.split_once('T') {
        Some((date, time)) => (date, Some(time)),
        None => (text, None),
    };
    let mut parts = Vec::new();
    for (i, part) in date.split('-').enumerate() {
        if i > 2 || part.len() != if i == 0 { 4 } else { 2 } {
            return Err(INVALID);
        }
        parts.push(number(part)?);
    }
    let Some(time) = time else {
        return normalize(&parts, 0, "");
    };
    if parts.len() != 3 {
        return Err(INVALID);
    }
    let zone_at = time.find(['+', '-', 'Z']).unwrap_or(time.len());
    let (clock, zone) = time.split_at(zone_at);
    let mut values = clock.split(':');
    for _ in 0..2 {
        let part = values
            .next()
            .filter(|part| part.len() == 2)
            .ok_or(INVALID)?;
        parts.push(number(part)?);
    }
    let mut fraction = "";
    if let Some(seconds) = values.next() {
        let seconds = match seconds.split_once('.') {
            Some((second, decimal))
                if !decimal.is_empty() && decimal.bytes().all(|b| b.is_ascii_digit()) =>
            {
                fraction = decimal;
                second
            }
            Some(_) => return Err(INVALID),
            None => seconds,
        };
        if seconds.len() != 2 || values.next().is_some() {
            return Err(INVALID);
        }
        parts.push(number(seconds)?);
    }
    normalize(&parts, offset(zone, ':')?, fraction)
}

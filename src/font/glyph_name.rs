//! The Unicode string of a glyph name, by the rules of the Adobe Glyph
//! List Specification (docs/adr/0077): the names of `glyphlist.txt`,
//! `uniXXXX` and `uXXXX` to `uXXXXXX`, ligatures joined by `_`, and a
//! suffix after `.` dropped. Only the substitutes of docs/adr/0077 use
//! it; the `cmap` of an embedded TrueType keeps its own function.

use std::collections::BTreeMap;
use std::sync::OnceLock;

/// The values of a name of `glyphlist.txt`, of one or more scalars.
fn listed(name: &str) -> Option<&'static [u32]> {
    static LIST: OnceLock<BTreeMap<&'static str, Vec<u32>>> = OnceLock::new();
    LIST.get_or_init(|| {
        include_str!("truetype/glyphlist.txt")
            .lines()
            .filter(|line| !line.starts_with('#'))
            .filter_map(|line| {
                let (name, values) = line.split_once(';')?;
                let scalars = values
                    .split(' ')
                    .map(|v| u32::from_str_radix(v, 16).ok().filter(|&u| is_scalar(u)))
                    .collect::<Option<Vec<u32>>>()?;
                Some((name, scalars))
            })
            .collect()
    })
    .get(name)
    .map(Vec::as_slice)
}

fn is_scalar(u: u32) -> bool {
    char::from_u32(u).is_some()
}

/// The value of upper-case hexadecimal digits.
fn upper_hex(digits: &str) -> Option<u32> {
    digits
        .bytes()
        .all(|b| b.is_ascii_digit() || (b'A'..=b'F').contains(&b))
        .then(|| u32::from_str_radix(digits, 16).ok())
        .flatten()
}

/// The scalars of one component of a name, empty if it maps to none.
fn component(name: &str) -> Vec<u32> {
    if let Some(values) = listed(name) {
        return values.to_vec();
    }
    if let Some(digits) = name.strip_prefix("uni")
        && !digits.is_empty()
        && digits.len().is_multiple_of(4)
    {
        let groups: Option<Vec<u32>> = digits
            .as_bytes()
            .chunks(4)
            .map(|group| {
                upper_hex(std::str::from_utf8(group).ok()?)
                    .filter(|&u| !(0xD800..=0xDFFF).contains(&u))
            })
            .collect();
        if let Some(groups) = groups {
            return groups;
        }
    }
    if let Some(digits) = name.strip_prefix('u')
        && (4..=6).contains(&digits.len())
        && let Some(u) = upper_hex(digits).filter(|&u| is_scalar(u))
    {
        return vec![u];
    }
    Vec::new()
}

/// The Unicode string of a glyph name, or `None` if it maps to none.
pub(crate) fn unicode_of_name(name: &[u8]) -> Option<Vec<u32>> {
    let name = std::str::from_utf8(name).ok()?;
    let base = name.split('.').next().unwrap_or("");
    let out: Vec<u32> = base.split('_').flat_map(component).collect();
    (!out.is_empty()).then_some(out)
}

#[cfg(test)]
mod tests {
    use super::unicode_of_name;

    fn of(name: &str) -> Option<Vec<u32>> {
        unicode_of_name(name.as_bytes())
    }

    #[test]
    fn names_of_the_list_and_of_the_rules() {
        assert_eq!(of("A"), Some(vec![0x41]));
        assert_eq!(of("dalethatafpatah"), Some(vec![0x05D3, 0x05B2]));
        assert_eq!(of("uni0915"), Some(vec![0x0915]));
        assert_eq!(of("uni0915094D"), Some(vec![0x0915, 0x094D]));
        assert_eq!(of("uni0915094"), None);
        assert_eq!(of("uni09aF"), None);
        assert_eq!(of("uniD800"), None);
        assert_eq!(of("u1F600"), Some(vec![0x1F600]));
        assert_eq!(of("u110000"), None);
        assert_eq!(of("uD800"), None);
        assert_eq!(of("f_f_i"), Some(vec![0x66, 0x66, 0x69]));
        assert_eq!(of("uni0644_uni0627.rlig"), Some(vec![0x0644, 0x0627]));
        assert_eq!(of("a.sc"), Some(vec![0x61]));
        assert_eq!(of(".notdef"), None);
        assert_eq!(of("foo"), None);
    }
}

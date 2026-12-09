use super::*;

enum Section<'a> {
    Default,
    Predefined(u8),
    Bytes(&'a [u8]),
}

fn index(items: &[&[u8]]) -> Vec<u8> {
    let mut data = (items.len() as u16).to_be_bytes().to_vec();
    if !items.is_empty() {
        data.push(4);
        let mut offset = 1u32;
        data.extend_from_slice(&offset.to_be_bytes());
        for item in items {
            offset += item.len() as u32;
            data.extend_from_slice(&offset.to_be_bytes());
        }
        data.extend(items.iter().flat_map(|&item| item.iter().copied()));
    }
    data
}

fn font(
    charset: Section<'_>,
    encoding: Section<'_>,
    strings: &[&[u8]],
    glyphs: usize,
    extra_dict: &[u8],
) -> Vec<u8> {
    let mut data = vec![1, 0, 4, 2];
    data.extend(index(&[b"TestFont"]));
    let mut top_len = extra_dict.len() + 6;
    for section in [&charset, &encoding] {
        top_len += if matches!(section, Section::Default) {
            0
        } else {
            6
        };
    }
    let strings = index(strings);
    let charstrings = index(&vec![&[14_u8][..]; glyphs]);
    let charstrings_at = data.len() + 11 + top_len + strings.len() + 2;
    let mut offset = charstrings_at + charstrings.len();
    let mut top = extra_dict.to_vec();
    let mut body = Vec::new();
    for (section, op) in [(charset, 15), (encoding, 16)] {
        let operand = match section {
            Section::Default => continue,
            Section::Predefined(id) => u32::from(id),
            Section::Bytes(bytes) => {
                let at = offset;
                offset += bytes.len();
                body.extend_from_slice(bytes);
                at as u32
            }
        };
        top.push(29);
        top.extend_from_slice(&operand.to_be_bytes());
        top.push(op);
    }
    top.push(29);
    top.extend_from_slice(&(charstrings_at as u32).to_be_bytes());
    top.push(17);
    data.extend(index(&[&top]));
    data.extend(strings);
    data.extend([0, 0]);
    data.extend(charstrings);
    data.extend(body);
    data
}

#[test]
fn adr0050_i1_predefined_charsets_supply_glyph_names_in_gid_order() {
    for (charset, count, last) in [
        (0, 229, &b"zcaron"[..]),
        (1, 166, &b"Ydieresissmall"[..]),
        (2, 87, &b"commainferior"[..]),
    ] {
        let data = font(
            Section::Predefined(charset),
            Section::Default,
            &[],
            count,
            &[],
        );
        let (cff, map) = Cff::parse_type1c(&data).unwrap();
        assert_eq!(cff.glyph_count(), count);
        assert_eq!(map.gid_by_name(b".notdef"), 0);
        assert_eq!(map.gid_by_name(b"space"), 1);
        assert_eq!(map.gid_by_name(last), count as u16 - 1);
        assert!(cff.outline(0).unwrap().is_empty());
    }
}

#[test]
fn adr0050_i1_custom_charsets_resolve_standard_and_custom_sid_boundaries() {
    for format in [
        &[0, 0x01, 0x87, 0x01, 0x86, 0, 35, 0, 34][..],
        &[1, 0x01, 0x87, 0, 0x01, 0x86, 0, 0, 35, 0, 0, 34, 0],
        &[
            2, 0x01, 0x87, 0, 0, 0x01, 0x86, 0, 0, 0, 35, 0, 0, 0, 34, 0, 0,
        ],
    ] {
        let data = font(Section::Bytes(format), Section::Default, &[b"foo"], 5, &[]);
        let (_, map) = Cff::parse_type1c(&data).unwrap();
        assert_eq!(map.gid_by_name(b"foo"), 1);
        assert_eq!(map.gid_by_name(b"Semibold"), 2);
        assert_eq!(map.gid_by_name(b"B"), 3);
        assert_eq!(map.gid_by_name(b"A"), 4);
        assert_eq!(map.builtin_gids()[65..67], [4, 3]);
    }
}

#[test]
fn adr0050_i2_predefined_encodings_use_only_names_in_the_font() {
    let charset = [0, 0, 34, 0, 1, 0, 229];
    let input = font(Section::Bytes(&charset), Section::Default, &[], 4, &[]);
    let (_, standard) = Cff::parse_type1c(&input).unwrap();
    assert_eq!(standard.builtin_gids()[32..34], [2, 0]);
    assert_eq!(standard.builtin_gids()[65..67], [1, 0]);
    let input = font(
        Section::Bytes(&charset),
        Section::Predefined(1),
        &[],
        4,
        &[],
    );
    let (_, expert) = Cff::parse_type1c(&input).unwrap();
    assert_eq!(expert.builtin_gids()[32..34], [2, 3]);
    assert_eq!(expert.builtin_gids()[65], 0);
}

#[test]
fn adr0050_i2_custom_encodings_assign_gids_in_order_and_add_supplemental_codes() {
    let charset = [0, 1, 135, 0, 34, 0, 35];
    for encoding in [
        &[0x80, 3, 66, 65, 255, 2, 0, 1, 135, 3, 0, 35][..],
        &[0x81, 2, 65, 1, 255, 0, 2, 0, 1, 135, 3, 0, 35],
    ] {
        let data = font(
            Section::Bytes(&charset),
            Section::Bytes(encoding),
            &[b"foo"],
            4,
            &[],
        );
        let (_, map) = Cff::parse_type1c(&data).unwrap();
        let gids = map.builtin_gids();
        assert_eq!(gids[0], 1);
        assert_eq!(gids[3], 3);
        assert_eq!(
            gids[65..67],
            if encoding[0] == 0x80 { [2, 1] } else { [1, 2] }
        );
        assert_eq!(gids[255], 3);
        assert_eq!(gids[32], 0);
    }
}

#[test]
fn adr0050_i4_rejects_bad_charsets_and_missing_or_duplicate_names() {
    for (charset, strings, glyphs) in [
        (Section::Default, &[][..], 0),
        (Section::Default, &[][..], 230),
        (Section::Predefined(1), &[][..], 167),
        (Section::Predefined(2), &[][..], 88),
        (Section::Bytes(&[0, 0]), &[][..], 2),
        (Section::Bytes(&[1, 0, 34, 1]), &[][..], 2),
        (Section::Bytes(&[2, 255, 255, 0, 1]), &[][..], 3),
        (Section::Bytes(&[0, 1, 135]), &[][..], 2),
        (Section::Bytes(&[0, 0, 34, 0, 34]), &[][..], 3),
        (Section::Bytes(&[0, 0, 34, 1, 135]), &[&b"A"[..]][..], 3),
        (Section::Bytes(&[0, 0, 0]), &[][..], 2),
        (Section::Bytes(&[0, 1, 135]), &[&b""[..]][..], 2),
    ] {
        let data = font(charset, Section::Default, strings, glyphs, &[]);
        assert!(Cff::parse_type1c(&data).is_err());
    }
}

#[test]
fn adr0050_i4_rejects_bad_encodings_and_supplemental_references() {
    for encoding in [
        &[2, 0][..],
        &[0, 4, 1, 2, 3, 4],
        &[0, 2, 65, 65],
        &[1, 2, 65, 1, 66, 0],
        &[1, 1, 255, 1],
        &[1, 1, 0, 3],
        &[0x80, 1, 13, 1, 13, 0, 1],
        &[0x80, 1, 13, 1, 14, 0, 2],
        &[0x80, 1, 13, 1, 14, 0x7f, 0xff],
        &[0x80, 1, 13, 1, 14, 0, 0],
        &[0x80, 1, 13, 1, 14],
    ] {
        let data = font(Section::Default, Section::Bytes(encoding), &[], 4, &[]);
        assert!(Cff::parse_type1c(&data).is_err(), "{encoding:?}");
    }
}

#[test]
fn adr0050_i4_enforces_the_sid_limit_even_when_an_extra_string_exists() {
    let mut strings: Vec<&[u8]> = vec![b""; 65000 - 391 + 1];
    strings[64999 - 391] = b"last";
    strings[65000 - 391] = b"outOfRange";
    let [high, low] = 64999u16.to_be_bytes();
    let data = font(
        Section::Bytes(&[0, high, low]),
        Section::Default,
        &strings,
        2,
        &[],
    );
    let (_, map) = Cff::parse_type1c(&data).unwrap();
    assert_eq!(map.gid_by_name(b"last"), 1);
    let [high, low] = 65000u16.to_be_bytes();
    let data = font(
        Section::Bytes(&[0, high, low]),
        Section::Default,
        &strings,
        2,
        &[],
    );
    let Err(error) = Cff::parse_type1c(&data) else {
        panic!("accepted an out-of-range SID")
    };
    assert!(error.to_string().contains("SID exceeds 64999"));
}

#[test]
fn adr0050_i2_format_one_can_encode_all_256_codes() {
    let data = font(
        Section::Bytes(&[2, 0, 1, 0, 255]),
        Section::Bytes(&[1, 1, 0, 255]),
        &[],
        257,
        &[],
    );
    let (_, map) = Cff::parse_type1c(&data).unwrap();
    assert_eq!(
        *map.builtin_gids(),
        std::array::from_fn(|code| code as u16 + 1)
    );
}

#[test]
fn adr0050_i4_rejects_a_name_index_offset_past_the_end_on_32_bit() {
    let input = [1, 0, 4, 4, 0, 1, 4, 0, 0, 0, 1, 255, 255, 255, 255];
    let Err(error) = Cff::parse_type1c(&input) else {
        panic!("accepted an out-of-range INDEX offset")
    };
    assert!(error.to_string().contains("INDEX past the end"));
}

#[test]
fn adr0050_i4_limits_input_to_a_single_name_keyed_font_without_postscript() {
    for extra_dict in [&[139, 139, 139, 12, 30][..], &[139, 12, 20]] {
        let input = font(Section::Default, Section::Default, &[], 2, extra_dict);
        assert!(Cff::parse_type1c(&input).is_err());
    }
    // PostScript in the Top DICT is skipped since docs/adr/0067.
    let input = font(Section::Default, Section::Default, &[], 2, &[139, 12, 21]);
    assert!(Cff::parse_type1c(&input).is_ok());
    let mut input = font(Section::Default, Section::Default, &[], 2, &[]);
    input[0] = 2;
    assert!(Cff::parse_type1c(&input).is_err());
}

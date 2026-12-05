use super::{SimpleEncoding, TrueType, tests::font_with_tables};

#[test]
fn adr0049_i1_standard_and_mac_expert_names_follow_annex_d() {
    assert_eq!(SimpleEncoding::Standard.glyph_name(39), "quoteright");
    assert_eq!(SimpleEncoding::Standard.glyph_name(96), "quoteleft");
    assert_eq!(SimpleEncoding::Standard.glyph_name(193), "grave");
    assert_eq!(SimpleEncoding::Standard.glyph_name(194), "acute");
    assert_eq!(SimpleEncoding::Standard.glyph_name(255), "");
    assert_eq!(SimpleEncoding::MacExpert.glyph_name(65), "");
    assert_eq!(SimpleEncoding::MacExpert.glyph_name(97), "Asmall");
    assert_eq!(SimpleEncoding::MacExpert.glyph_name(95), "hypheninferior");
    assert_eq!(SimpleEncoding::MacExpert.glyph_name(138), "Adieresissmall");
    assert_eq!(SimpleEncoding::MacExpert.glyph_name(209), "hyphensuperior");
    assert_eq!(
        (0..=u8::MAX)
            .filter(|&byte| !SimpleEncoding::Standard.glyph_name(byte).is_empty())
            .count(),
        149
    );
    assert_eq!(
        (0..=u8::MAX)
            .filter(|&byte| !SimpleEncoding::MacExpert.glyph_name(byte).is_empty())
            .count(),
        165
    );
}

#[test]
fn adr0049_i1_raw_names_use_post_and_notdef_always_selects_zero() {
    let data = simple_font(
        4,
        cmap(&[(3, 1, format0(&[(b'A', 1), (b'B', 2)]))]),
        Some(post2(&[36, 258, 0, 259], &[b"\xffcustom", b"unused"])),
    );
    let mut names: [&[u8]; 256] = [b""; 256];
    names[65] = b"B";
    names[66] = b".notdef";
    names[67] = b"\xffcustom";
    names[68] = b"unmapped";
    let (_, gids) = TrueType::parse_simple_with_names(&data, &names).unwrap();
    assert_eq!(gids[65..69], [2, 0, 1, 0]);
}

fn words(values: &[u16]) -> Vec<u8> {
    values
        .iter()
        .flat_map(|value| value.to_be_bytes())
        .collect()
}

fn cmap(subtables: &[(u16, u16, Vec<u8>)]) -> Vec<u8> {
    let mut data = words(&[0, subtables.len() as u16]);
    let mut offset = 4 + 8 * subtables.len();
    for (platform, encoding, table) in subtables {
        data.extend(words(&[*platform, *encoding]));
        data.extend((offset as u32).to_be_bytes());
        offset += table.len();
    }
    for (_, _, table) in subtables {
        data.extend(table);
    }
    data
}

fn format0(entries: &[(u8, u8)]) -> Vec<u8> {
    let mut data = words(&[0, 262, 0]);
    data.resize(262, 0);
    for &(code, gid) in entries {
        data[6 + usize::from(code)] = gid;
    }
    data
}

fn format6(first: u16, gids: &[u16]) -> Vec<u8> {
    let mut data = words(&[6, 10 + 2 * gids.len() as u16, 0, first, gids.len() as u16]);
    data.extend(words(gids));
    data
}

fn post2(indices: &[u16], names: &[&[u8]]) -> Vec<u8> {
    let mut data = vec![0; 32];
    data[1] = 2;
    data.extend(words(&[indices.len() as u16]));
    data.extend(words(indices));
    for name in names {
        data.push(name.len() as u8);
        data.extend_from_slice(name);
    }
    data
}

fn simple_font(glyphs: usize, cmap: Vec<u8>, post: Option<Vec<u8>>) -> Vec<u8> {
    let mut tables = vec![(b"cmap", cmap)];
    if let Some(post) = post {
        tables.push((b"post", post));
    }
    font_with_tables(&vec![Vec::new(); glyphs], false, 1000, &tables)
}

#[test]
fn adr0047_i1_prefers_microsoft_unicode_and_keeps_pdf_aliases() {
    // A, space and hyphen come from AGL, not the byte values of aliases.
    let data = simple_font(
        5,
        cmap(&[
            (1, 0, format0(&[(b'A', 3)])),
            (3, 1, format0(&[(b'A', 4), (b' ', 1), (b'-', 2)])),
        ]),
        None,
    );
    let (_, gids) = TrueType::parse_simple(&data, SimpleEncoding::WinAnsi).unwrap();
    assert_eq!(gids[b'A' as usize], 4);
    assert_eq!(gids[0x20], 1);
    assert_eq!(gids[0xa0], 1);
    assert_eq!(gids[0xad], 2);
    let (_, gids) = TrueType::parse_simple(&data, SimpleEncoding::MacRoman).unwrap();
    assert_eq!(gids[0xca], 1);
}

#[test]
fn adr0047_i1_uses_mac_os_roman_and_post_names_as_a_fallback() {
    let data = simple_font(
        6,
        cmap(&[(1, 0, format6(0xdb, &[2]))]),
        Some(post2(
            &[0, 258, 0, 36, 259, 260],
            &[b"currency", b"bullet", b"space"],
        )),
    );
    let (_, windows) = TrueType::parse_simple(&data, SimpleEncoding::WinAnsi).unwrap();
    assert_eq!(windows[0x80], 2); // Mac OS Roman Euro in cmap
    assert_eq!(windows[0x81], 4); // Annex D gives the unused code the name bullet
    assert_eq!(windows[b'A' as usize], 3); // Macintosh standard glyph name
    assert_eq!(windows[0], 0); // unencoded code
    let (_, mac) = TrueType::parse_simple(&data, SimpleEncoding::MacRoman).unwrap();
    assert_eq!(mac[0xdb], 1); // PDF MacRoman currency, available only by name
}

#[test]
fn adr0047_i1_uses_the_first_mac_os_code_for_a_repeated_name() {
    let data = simple_font(3, cmap(&[(1, 0, format0(&[(0x20, 1), (0xca, 2)]))]), None);
    let (_, gids) = TrueType::parse_simple(&data, SimpleEncoding::MacRoman).unwrap();
    assert_eq!(gids[0x20], 1);
    assert_eq!(gids[0xca], 1);
}

#[test]
fn adr0047_i1_i3_checks_post1_and_treats_post3_as_nameless() {
    let mut post = vec![0; 32];
    post[1] = 1;
    let data = simple_font(258, cmap(&[(3, 1, format0(&[]))]), Some(post.clone()));
    let (_, gids) = TrueType::parse_simple(&data, SimpleEncoding::WinAnsi).unwrap();
    assert_eq!(gids[b'A' as usize], 36);
    let wrong_count = simple_font(257, cmap(&[(3, 1, format0(&[]))]), Some(post.clone()));
    assert!(TrueType::parse_simple(&wrong_count, SimpleEncoding::WinAnsi).is_err());

    post[1] = 3;
    let data = simple_font(2, cmap(&[(3, 1, format0(&[(b'B', 1)]))]), Some(post));
    let (_, gids) = TrueType::parse_simple(&data, SimpleEncoding::WinAnsi).unwrap();
    assert_eq!(gids[b'A' as usize], 0);
    assert_eq!(gids[b'B' as usize], 1);
}

#[test]
fn adr0047_i1_format4_handles_wrapping_delta_and_glyph_indices() {
    // A uses a nonzero range offset, B has an explicit zero glyph, C uses
    // the character-code delta directly, and FFFF terminates the subtable.
    let table = words(&[
        4,
        44,
        0,
        6,
        4,
        1,
        2,
        0x42,
        0x43,
        0xffff,
        0,
        0x41,
        0x43,
        0xffff,
        1,
        3u16.wrapping_sub(0x43),
        1,
        6,
        0,
        0,
        1,
        0,
    ]);
    let data = simple_font(4, cmap(&[(3, 1, table)]), None);
    let (_, gids) = TrueType::parse_simple(&data, SimpleEncoding::WinAnsi).unwrap();
    assert_eq!(&gids[0x41..=0x43], &[2, 0, 3]);
}

#[test]
fn adr0047_i3_rejects_invalid_tables_before_rendering() {
    let bad_format6 = words(&[6, 12, 0, 0x41, 2, 1]);
    let data = simple_font(3, cmap(&[(3, 1, bad_format6)]), None);
    assert!(TrueType::parse_simple(&data, SimpleEncoding::WinAnsi).is_err());

    let mut table = cmap(&[(3, 1, format0(&[]))]);
    table[8..12].copy_from_slice(&u32::MAX.to_be_bytes());
    let data = simple_font(3, table, None);
    assert!(TrueType::parse_simple(&data, SimpleEncoding::WinAnsi).is_err());

    let mut post = post2(&[0, 258, 36], &[b"bullet"]);
    post.pop();
    let data = simple_font(3, cmap(&[(3, 1, format0(&[]))]), Some(post));
    assert!(TrueType::parse_simple(&data, SimpleEncoding::WinAnsi).is_err());
}

fn format4_pair(mappings: [(u16, u16); 2]) -> Vec<u8> {
    let [(a, a_gid), (b, b_gid)] = mappings;
    // Three segments, each with identical start and end, including FFFF.
    words(&[
        4,
        40,
        0,
        6,
        4,
        1,
        2,
        a,
        b,
        0xffff,
        0,
        a,
        b,
        0xffff,
        a_gid.wrapping_sub(a),
        b_gid.wrapping_sub(b),
        1,
        0,
        0,
        0,
    ])
}

#[test]
fn adr0048_i1_selects_each_windows_symbol_range_in_preference_to_macintosh() {
    for base in [0, 0xf000, 0xf100, 0xf200] {
        let windows = match base {
            0 => format0(&[(0x00, 1), (0xff, 2)]),
            0xf000 => format4_pair([(base, 1), (base + 0xff, 2)]),
            _ => {
                let mut gids = [0; 256];
                gids[0] = 1;
                gids[255] = 2;
                format6(base, &gids)
            }
        };
        let data = simple_font(
            4,
            cmap(&[(1, 0, format0(&[(0x00, 3), (0x20, 3)])), (3, 0, windows)]),
            None,
        );
        let (_, gids) = TrueType::parse_simple_direct(&data).unwrap();
        assert_eq!(gids[0], 1, "high byte {base:#06x}");
        assert_eq!(gids[0xff], 2, "high byte {base:#06x}");
        assert!(gids[1..255].iter().all(|&gid| gid == 0));
    }
}

#[test]
fn adr0048_i1_uses_macintosh_bytes_directly_when_windows_symbol_is_absent() {
    let data = simple_font(
        4,
        cmap(&[
            (3, 1, format0(&[(b'A', 3)])),
            (1, 0, format0(&[(0x00, 1), (0xff, 2)])),
        ]),
        // A glyph supplied only through post must not fill an unmapped byte.
        Some(post2(&[0, 36, 0, 0], &[])),
    );
    let (_, gids) = TrueType::parse_simple_direct(&data).unwrap();
    assert_eq!(gids[0], 1);
    assert_eq!(gids[0xff], 2);
    assert!(gids[1..255].iter().all(|&gid| gid == 0));
}

#[test]
fn adr0048_i1_an_empty_windows_symbol_mapping_still_overrides_macintosh() {
    let data = simple_font(
        2,
        cmap(&[
            (1, 0, format0(&[(0x20, 1)])),
            (3, 0, format6(0x1234, &[0, 0])),
        ]),
        None,
    );
    let (_, gids) = TrueType::parse_simple_direct(&data).unwrap();
    assert_eq!(gids, [0; 256]);
}

#[test]
fn adr0048_i3_rejects_mixed_and_unrecognized_windows_symbol_ranges() {
    for table in [
        format4_pair([(0xf020, 1), (0xf120, 2)]),
        format6(0xf320, &[1]),
    ] {
        let data = simple_font(3, cmap(&[(3, 0, table)]), None);
        let Err(error) = TrueType::parse_simple_direct(&data) else {
            panic!("expected a Windows Symbol range error");
        };
        assert!(
            error.to_string().contains("Windows Symbol cmap range"),
            "{error}"
        );
    }
}

#[test]
fn adr0048_i3_requires_a_valid_preferred_direct_subtable() {
    let data = simple_font(
        2,
        cmap(&[(1, 0, format0(&[(0x20, 1)])), (3, 0, words(&[6, 12, 0]))]),
        None,
    );
    let Err(error) = TrueType::parse_simple_direct(&data) else {
        panic!("expected a truncated cmap error");
    };
    assert!(error.to_string().contains("truncated cmap"), "{error}");

    let data = simple_font(2, cmap(&[(3, 1, format0(&[(0x20, 1)]))]), None);
    let Err(error) = TrueType::parse_simple_direct(&data) else {
        panic!("expected an unsupported cmap error");
    };
    assert!(
        error.to_string().contains("expected (3,0) or (1,0)"),
        "{error}"
    );
}

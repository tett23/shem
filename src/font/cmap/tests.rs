use super::*;
use crate::pdf::Object;
use crate::pdf::tests::{build_pdf, build_pdf_bytes};

const HEADER: &str = "/CIDInit /ProcSet findresource begin 12 dict begin begincmap
/CMapName /Example def
/CIDSystemInfo 3 dict dup begin
/Registry (Adobe) def /Ordering (Identity) def /Supplement 0 def end def
";
const FOOTER: &str = "
endcmap CMapName currentdict /CMap defineresource pop end end
";

fn load(map: &str, dictionary_mode: Option<i64>, stream_mode: Option<i64>) -> Result<CMap> {
    load_with(map, dictionary_mode, stream_mode, |_, _| {})
}

fn load_with(
    map: &str,
    dictionary_mode: Option<i64>,
    stream_mode: Option<i64>,
    change: impl FnOnce(&mut Stream, &mut Dict),
) -> Result<CMap> {
    let doc = Document::parse(&build_pdf(&["<< /Type /Catalog >>"], ""))?;
    let system = Dict::from([
        (b"Registry".to_vec(), Object::String(b"Adobe".to_vec())),
        (b"Ordering".to_vec(), Object::String(b"Identity".to_vec())),
        (b"Supplement".to_vec(), Object::Int(0)),
    ]);
    let mut dictionary = Dict::from([
        (b"Type".to_vec(), Object::Name(b"CMap".to_vec())),
        (b"CMapName".to_vec(), Object::Name(b"Example".to_vec())),
        (b"CIDSystemInfo".to_vec(), Object::Dict(system.clone())),
    ]);
    let mut cidfont = Dict::from([(b"CIDSystemInfo".to_vec(), Object::Dict(system))]);
    if let Some(mode) = dictionary_mode {
        dictionary.insert(b"WMode".to_vec(), Object::Int(mode));
    }
    let declaration = stream_mode.map_or(String::new(), |value| format!("/WMode {value} def\n"));
    let data = format!("{HEADER}{declaration}{map}{FOOTER}").into_bytes();
    let mut stream = Stream {
        dict: dictionary,
        data,
    };
    change(&mut stream, &mut cidfont);
    CMap::load(&doc, &stream, &cidfont, None)
}

#[test]
fn adr0044_i1_codes_have_one_to_four_bytes_and_advance_in_order() {
    let map = load(
        "% The four code lengths can share one block.
         4 begincodespacerange
            <20><30> <8040><8150> <901040><90104f> <a0102040><a0102050>
         endcodespacerange 0 usefont
         4 begincidchar <20>1 <8148>2 <901047>3 <a0102050>4 endcidchar",
        Some(1),
        Some(1),
    )
    .unwrap();
    assert!(map.is_vertical());
    let mut bytes = [0x20, 0x81, 0x48, 0x90, 0x10, 0x47, 0xa0, 0x10, 0x20, 0x50].into_iter();
    for cid in 1..=4 {
        assert_eq!(
            map.decode_next(&mut bytes).unwrap(),
            Some(Code {
                cid: Some(cid),
                notdef: None,
                word_space: cid == 1,
                raw: [(1, 0x20), (2, 0x8148), (3, 0x901047), (4, 0xa0102050)][usize::from(cid) - 1],
            })
        );
    }
    assert_eq!(map.decode_next(&mut bytes).unwrap(), None);
}

#[test]
fn adr0044_i1_i4_codespace_matches_each_byte_and_requires_a_complete_code() {
    let map = load(
        "1 begincodespacerange <8040> <8150> endcodespacerange",
        None,
        None,
    )
    .unwrap();
    assert!(map.decode_next(&mut [0x80, 0xff].into_iter()).is_err());
    assert!(map.decode_next(&mut [0x81].into_iter()).is_err());
    assert_eq!(
        map.decode_next(&mut [0x81, 0x40].into_iter()).unwrap(),
        Some(Code {
            cid: None,
            notdef: None,
            word_space: false,
            raw: (2, 0x8140),
        })
    );
}

#[test]
fn adr0044_i1_codespaces_can_share_a_numeric_envelope_without_overlapping() {
    let map = load(
        "2 begincodespacerange <8060> <8170> <8040> <8150> endcodespacerange
         2 begincidrange <8140> <8150> 10 <8160> <8170> 30 endcidrange",
        None,
        None,
    )
    .unwrap();
    let mut bytes = [0x81, 0x50, 0x81, 0x60].into_iter();
    assert_eq!(map.decode_next(&mut bytes).unwrap().unwrap().cid, Some(26));
    assert_eq!(map.decode_next(&mut bytes).unwrap().unwrap().cid, Some(30));
    assert!(map.decode_next(&mut [0x81, 0x55].into_iter()).is_err());
}

#[test]
fn adr0044_i2_later_entries_win_and_notdef_ranges_are_constant() {
    let map = load(
        "1 begincodespacerange <20> <7f> endcodespacerange
         1 begincidrange <20> <2f> 10 endcidrange
         1 begincidchar <25> 2 endcidchar
         1 beginnotdefrange <20> <31> 8 endnotdefrange
         1 beginnotdefchar <25> 9 endnotdefchar",
        None,
        None,
    )
    .unwrap();
    for (byte, cid, notdef) in [
        (0x24, Some(14), Some(8)),
        (0x25, Some(2), Some(9)),
        (0x26, Some(16), Some(8)),
        (0x31, None, Some(8)),
        (0x32, None, None),
    ] {
        assert_eq!(
            map.decode_next(&mut [byte].into_iter()).unwrap(),
            Some(Code {
                cid,
                notdef,
                word_space: false,
                raw: (1, u32::from(byte)),
            })
        );
    }
}

#[test]
fn adr0044_i4_rejects_invalid_blocks_codespaces_and_mode_disagreements() {
    let valid = "1 begincodespacerange <00> <7f> endcodespacerange";
    assert!(load(valid, None, Some(1)).is_err());
    assert!(load(valid, Some(1), None).is_err());
    assert!(load(valid, Some(2), Some(2)).is_err());
    for invalid in [
        "2 begincodespacerange <00> <7f> <0060> <007f> endcodespacerange",
        "2 begincodespacerange <00> <7f> <60> <80> endcodespacerange",
        "2 begincodespacerange <00> <7f> endcodespacerange",
        "1 begincodespacerange <00> <7f> endcidrange",
        "1 begincidchar <20> 4 endcidchar 1 begincodespacerange <00> <7f> endcodespacerange",
        "1 begincodespacerange <00> <7f> endcodespacerange 1 begincidchar <80> 4 endcidchar",
        "2 begincodespacerange <00> <01> <03> <04> endcodespacerange 1 begincidrange <00> <04> 5 endcidrange",
        "1 begincodespacerange <00> <7f> endcodespacerange 1 begincidrange <7e> <7f> 65535 endcidrange",
        "1 begincodespacerange <8000> <81ff> endcodespacerange 1 begincidrange <807f> <8100> 123 endcidrange",
        "0 begincodespacerange endcodespacerange",
        "1 usefont 1 begincodespacerange <00> <7f> endcodespacerange",
    ] {
        assert!(load(invalid, None, None).is_err(), "{invalid}");
    }
}

#[test]
fn adr0044_i4_requires_matching_metadata_and_compatible_cidfont() {
    let valid = "1 begincodespacerange <00> <7f> endcodespacerange";
    for key in [b"Type".as_slice(), b"CMapName", b"CIDSystemInfo"] {
        assert!(
            load_with(valid, None, None, |stream, _| {
                stream.dict.remove(key);
            })
            .is_err()
        );
    }
    assert!(
        load_with(valid, None, None, |stream, _| {
            stream
                .dict
                .insert(b"CMapName".to_vec(), Object::Name(b"Other".to_vec()));
        })
        .is_err()
    );
    assert!(
        load_with(valid, None, None, |_, cidfont| {
            let Some(Object::Dict(system)) = cidfont.get_mut(b"CIDSystemInfo".as_slice()) else {
                unreachable!();
            };
            system.insert(b"Ordering".to_vec(), Object::String(b"Other".to_vec()));
        })
        .is_err()
    );
    assert!(
        load_with(valid, None, None, |_, cidfont| {
            let Some(Object::Dict(system)) = cidfont.get_mut(b"CIDSystemInfo".as_slice()) else {
                unreachable!();
            };
            system.insert(b"Supplement".to_vec(), Object::Int(1));
        })
        .is_ok()
    );
}

const IDENTITY_SYSTEM: &str = "<< /Registry (Adobe) /Ordering (Identity) /Supplement 0 >>";
const TWO_BYTE_SPACE: &str = "1 begincodespacerange <0000> <ffff> endcodespacerange";

fn cmap_body(name: &str, mode: i64, rules: &str) -> String {
    format!(
        "begincmap /CMapName /{name} def /CIDSystemInfo {IDENTITY_SYSTEM} def \
         /WMode {mode} def {rules} endcmap"
    )
}

fn cmap_object(name: &str, mode: i64, extra: &str, data: &[u8]) -> Vec<u8> {
    let mut object = format!(
        "<< /Length {} /Type /CMap /CMapName /{name} /WMode {mode} \
         /CIDSystemInfo {IDENTITY_SYSTEM} {extra} >>\nstream\n",
        data.len()
    )
    .into_bytes();
    object.extend_from_slice(data);
    object.extend_from_slice(b"\nendstream");
    object
}

fn cmap_link(name: &str, mode: i64, extra: &str, rules: &str) -> Vec<u8> {
    cmap_object(name, mode, extra, cmap_body(name, mode, rules).as_bytes())
}

fn load_chain(objects: Vec<Vec<u8>>) -> Result<CMap> {
    load_chain_for(objects, "Identity")
}

fn load_chain_for(mut objects: Vec<Vec<u8>>, ordering: &str) -> Result<CMap> {
    objects.insert(0, b"<< /Type /Catalog >>".to_vec());
    let doc = Document::parse(&build_pdf_bytes(&objects, ""))?;
    let font = test_cidfont(ordering, 0);
    let (Object::Stream(root), reference) = doc.resolve_with_ref(&Object::Ref(Ref {
        num: 2,
        generation: 0,
    }))?
    else {
        panic!("expected a CMap stream")
    };
    CMap::load(&doc, &root, font.as_dict().unwrap(), reference)
}

#[test]
fn adr0045_i1_i2_i3_identity_base_keeps_codes_two_bytes_and_uses_child_mode() {
    for (base, mode) in [("Identity-H", 1), ("Identity-V", 0)] {
        let map = load_chain(vec![cmap_link(
            "Child",
            mode,
            &format!("/UseCMap /{base}"),
            &format!("/{base} usecmap 1 begincidchar <0020> 7 endcidchar"),
        )])
        .unwrap();
        assert_eq!(map.is_vertical(), mode == 1);
        let mut bytes = [0, 32, 0x81, 0x40].into_iter();
        for cid in [7, 0x8140] {
            assert_eq!(
                map.decode_next(&mut bytes).unwrap(),
                Some(Code {
                    cid: Some(cid),
                    notdef: None,
                    word_space: false,
                    raw: (2, if cid == 7 { 0x20 } else { 0x8140 }),
                })
            );
        }
        assert!(map.decode_next(&mut [32].into_iter()).is_err());
    }
}

#[test]
fn adr0045_i1_i2_i3_layers_override_each_mapping_type_independently() {
    let map = load_chain(vec![
        cmap_link(
            "Child",
            0,
            "/UseCMap 3 0 R",
            "/Base usecmap 1 beginnotdefchar <0020> 19 endnotdefchar",
        ),
        // Repeating a CMapName across distinct objects is not a reference cycle.
        cmap_link(
            "Base",
            1,
            "/UseCMap 4 0 R",
            "1 begincidchar <0020> 5 endcidchar",
        ),
        cmap_link(
            "Base",
            1,
            "",
            &format!(
                "{TWO_BYTE_SPACE} 1 begincidrange <0020> <0022> 1 endcidrange \
                 1 beginnotdefrange <0020> <0022> 9 endnotdefrange"
            ),
        ),
    ])
    .unwrap();
    assert!(!map.is_vertical());
    let mut bytes = [0, 32, 0, 33, 0, 34].into_iter();
    for (cid, notdef) in [(5, 19), (2, 9), (3, 9)] {
        let code = map.decode_next(&mut bytes).unwrap().unwrap();
        assert_eq!((code.cid, code.notdef), (Some(cid), Some(notdef)));
    }
}

#[test]
fn adr0045_i1_i4_rejects_codespace_redeclaration_and_invalid_body_usecmap() {
    for (base, rules, diagnostic) in [
        ("/UseCMap /Identity-H", TWO_BYTE_SPACE, "codespace"),
        ("/UseCMap /Identity-H", "/Identity-V usecmap", "usecmap"),
        (
            "/UseCMap /Identity-H",
            "/Identity-H usecmap /Identity-H usecmap",
            "usecmap",
        ),
        (
            "/UseCMap /Identity-H",
            "0 begincidchar endcidchar /Identity-H usecmap",
            "usecmap",
        ),
        ("", "/Identity-H usecmap", "usecmap"),
        ("/UseCMap /Other", "", "UseCMap"),
        ("/UseCMap 42", "", "UseCMap"),
        ("/UseCMap 3 0 R", "", "UseCMap"),
        ("/UseCMap 2 1 R", "", "UseCMap"),
    ] {
        let error = load_chain(vec![cmap_link("Child", 0, base, rules)]).unwrap_err();
        assert!(
            error.message().contains(diagnostic),
            "{base} {rules}: {error}"
        );
    }
}

#[test]
fn adr0045_i4_null_usecmap_is_an_absent_optional_entry() {
    for base in ["/UseCMap null", "/UseCMap 3 0 R"] {
        let map = load_chain(vec![
            cmap_link("Child", 0, base, TWO_BYTE_SPACE),
            b"null".to_vec(),
        ])
        .unwrap();
        assert!(map.decode_next(&mut [0, 32].into_iter()).unwrap().is_some());
    }
}

#[test]
fn adr0045_i4_rejects_direct_and_indirect_stream_cycles() {
    for base in ["/UseCMap 2 0 R", "/UseCMap 3 0 R", "/UseCMap 4 0 R"] {
        let error = load_chain(vec![
            cmap_link("Child", 0, base, ""),
            cmap_link("Base", 0, "/UseCMap 2 0 R", ""),
            b"2 0 R".to_vec(),
        ])
        .unwrap_err();
        assert!(error.message().contains("cycle"), "{error}");
        assert_eq!(error.object(), Some(2));
    }
}

#[test]
fn adr0045_i4_depth_counts_named_base() {
    for uses_identity in [false, true] {
        for count in [5, 6] {
            let embedded = count - usize::from(uses_identity);
            let objects = (1..=embedded)
                .map(|level| {
                    let name = format!("Layer{level}");
                    if level < embedded {
                        return cmap_link(&name, 0, &format!("/UseCMap {} 0 R", level + 2), "");
                    }
                    if uses_identity {
                        cmap_link(&name, 0, "/UseCMap /Identity-H", "")
                    } else {
                        cmap_link(&name, 0, "", TWO_BYTE_SPACE)
                    }
                })
                .collect();
            let result = load_chain(objects);
            if count == 5 {
                assert!(result.is_ok(), "{result:?}");
            } else {
                let error = result.unwrap_err();
                assert!(error.message().contains("depth"), "{error}");
            }
        }
    }
}

#[test]
fn adr0045_i4_limits_total_decoded_bytes_across_streams() {
    // The two encoded streams are individually valid at either size.
    const CHAIN_LIMIT: usize = 1 << 26;
    let child = cmap_body("Child", 0, "");
    let base = cmap_body("Base", 0, TWO_BYTE_SPACE);
    for excess in [0, 1] {
        let padding = CHAIN_LIMIT - child.len() - base.len() + excess;
        let mut encoded = Vec::new();
        for chunk in base.as_bytes().chunks(128) {
            encoded.push((chunk.len() - 1) as u8);
            encoded.extend_from_slice(chunk);
        }
        for _ in 0..padding / 128 {
            encoded.extend_from_slice(&[129, b' ']);
        }
        let remainder = padding % 128;
        if remainder == 1 {
            encoded.extend_from_slice(&[0, b' ']);
        } else if remainder > 1 {
            encoded.extend_from_slice(&[(257 - remainder) as u8, b' ']);
        }
        encoded.push(128);
        let result = load_chain(vec![
            cmap_object("Child", 0, "/UseCMap 3 0 R", child.as_bytes()),
            cmap_object("Base", 0, "/Filter /RunLengthDecode", &encoded),
        ]);
        if excess == 0 {
            assert!(result.is_ok(), "{result:?}");
        } else {
            let error = result.unwrap_err();
            assert!(error.message().contains("decoded data larger"), "{error}");
        }
    }
}

#[test]
fn adr0045_i4_applies_the_byte_limit_to_unfiltered_cmaps() {
    let error = load_with(TWO_BYTE_SPACE, None, None, |stream, _| {
        stream.data.resize((1 << 26) + 1, b' ');
    })
    .unwrap_err();
    assert!(error.message().contains("decoded data larger"), "{error}");
}

fn load_gb1_base(base: &str) -> Result<CMap> {
    load_with("", None, None, |stream, cidfont| {
        let system = b"CIDSystemInfo".as_slice();
        let info = crate::pdf::parse_object_bytes(
            b"<< /Registry (Adobe) /Ordering (GB1) /Supplement 0 >>",
        )
        .unwrap();
        cidfont.insert(system.to_vec(), info.clone());
        stream.dict.insert(system.to_vec(), info);
        stream
            .dict
            .insert(b"UseCMap".to_vec(), Object::Name(base.as_bytes().to_vec()));
        stream.data = format!(
            "begincmap /CMapName /Example def
             /CIDSystemInfo << /Registry (Adobe) /Ordering (GB1) /Supplement 0 >> def
             /{base} usecmap endcmap"
        )
        .into_bytes();
    })
}

#[test]
fn adr0046_i2_decodes_one_two_and_four_byte_codes_from_a_predefined_base() {
    let map = load_gb1_base("GBK2K-H").unwrap();
    let mut bytes = [0x20, 0x81, 0x40, 0x81, 0x30, 0x84, 0x36].into_iter();
    for cid in [1, 10072, 22354] {
        assert_eq!(map.decode_next(&mut bytes).unwrap().unwrap().cid, Some(cid));
    }
    assert_eq!(map.decode_next(&mut bytes).unwrap(), None);
}

fn test_cidfont(ordering: &str, supplement: u8) -> Object {
    crate::pdf::parse_object_bytes(
        format!(
            "<< /CIDSystemInfo << /Registry (Adobe) /Ordering ({ordering}) \
             /Supplement {supplement} >> >>"
        )
        .as_bytes(),
    )
    .unwrap()
}

#[test]
fn adr0046_i1_loads_every_cjk_name_in_iso_table_118() {
    let groups = [
        (
            "GB1",
            "GB-EUC-H GB-EUC-V GBpc-EUC-H GBpc-EUC-V GBK-EUC-H GBK-EUC-V
                 GBKp-EUC-H GBKp-EUC-V GBK2K-H GBK2K-V UniGB-UCS2-H UniGB-UCS2-V
                 UniGB-UTF16-H UniGB-UTF16-V",
        ),
        (
            "CNS1",
            "B5pc-H B5pc-V HKscs-B5-H HKscs-B5-V ETen-B5-H ETen-B5-V
                  ETenms-B5-H ETenms-B5-V CNS-EUC-H CNS-EUC-V UniCNS-UCS2-H
                  UniCNS-UCS2-V UniCNS-UTF16-H UniCNS-UTF16-V",
        ),
        (
            "Japan1",
            "83pv-RKSJ-H 90ms-RKSJ-H 90ms-RKSJ-V 90msp-RKSJ-H
                    90msp-RKSJ-V 90pv-RKSJ-H Add-RKSJ-H Add-RKSJ-V EUC-H EUC-V
                    Ext-RKSJ-H Ext-RKSJ-V H V UniJIS-UCS2-H UniJIS-UCS2-V
                    UniJIS-UCS2-HW-H UniJIS-UCS2-HW-V UniJIS-UTF16-H UniJIS-UTF16-V",
        ),
        (
            "Korea1",
            "KSC-EUC-H KSC-EUC-V KSCms-UHC-H KSCms-UHC-V KSCms-UHC-HW-H
                    KSCms-UHC-HW-V KSCpc-EUC-H UniKS-UCS2-H UniKS-UCS2-V
                    UniKS-UTF16-H UniKS-UTF16-V",
        ),
    ];
    let doc = Document::parse(&build_pdf(&["<< /Type /Catalog >>"], "")).unwrap();
    let mut expected = Vec::new();
    for (ordering, names) in groups {
        let font = test_cidfont(ordering, 0);
        for name in names.split_whitespace() {
            let map = CMap::load_predefined(&doc, name.as_bytes(), font.as_dict().unwrap())
                .unwrap_or_else(|e| panic!("{name}: {e}"));
            assert_eq!(map.is_vertical(), name.ends_with('V'), "{name}");
            expected.push(name);
        }
    }
    expected.sort_unstable();
    let mut registered: Vec<_> = predefined::TABLE.iter().map(|(name, _)| *name).collect();
    registered.sort_unstable();
    assert_eq!(registered, expected);
    assert_eq!(registered.len(), 59);
}

#[test]
fn adr0046_i2_i3_predefined_vertical_maps_override_and_inherit() {
    let doc = Document::parse(&build_pdf(&["<< /Type /Catalog >>"], "")).unwrap();
    let font = test_cidfont("Japan1", 0);
    for (name, vertical, first) in [
        (b"UniJIS-UTF16-H", false, 842),
        (b"UniJIS-UTF16-V", true, 7918),
    ] {
        let map = CMap::load_predefined(&doc, name, font.as_dict().unwrap()).unwrap();
        assert_eq!(map.is_vertical(), vertical);
        let mut bytes = [0x30, 0x41, 0x30, 0x42].into_iter();
        assert_eq!(
            map.decode_next(&mut bytes).unwrap().unwrap().cid,
            Some(first)
        );
        assert_eq!(map.decode_next(&mut bytes).unwrap().unwrap().cid, Some(843));
    }
}

#[test]
fn adr0046_i4_rejects_unknown_predefined_names_and_wrong_collections() {
    let doc = Document::parse(&build_pdf(&["<< /Type /Catalog >>"], "")).unwrap();
    let font = test_cidfont("Japan1", 0);
    let error =
        CMap::load_predefined(&doc, b"UniJIS-UTF16-HH", font.as_dict().unwrap()).unwrap_err();
    assert!(error.message().contains("unsupported Encoding"));
    assert!(
        load_gb1_base("GBK2K-HH")
            .unwrap_err()
            .message()
            .contains("UseCMap")
    );
    for error in [
        CMap::load_predefined(&doc, b"GBK2K-H", font.as_dict().unwrap()).unwrap_err(),
        load_gb1_base("UniJIS-UTF16-V").unwrap_err(),
    ] {
        assert!(
            error.message().contains("different character collections"),
            "{error}"
        );
    }
}

#[test]
fn adr0046_i4_depth_includes_the_entire_predefined_chain() {
    const SYSTEM: &str = "<< /Registry (Adobe) /Ordering (GB1) /Supplement 0 >>";
    for embedded in [3, 4] {
        let objects = (0..embedded)
            .map(|i| {
                let use_cmap = if i + 1 == embedded {
                    // GBK2K-V extends GBK2K-H, so it adds two levels.
                    "/GBK2K-V".into()
                } else {
                    format!("{} 0 R", i + 3)
                };
                let body = format!(
                    "begincmap /CMapName /Layer{i} def /CIDSystemInfo {SYSTEM} def endcmap"
                );
                format!(
                    "<< /Length {} /Type /CMap /CMapName /Layer{i}
                     /CIDSystemInfo {SYSTEM} /UseCMap {use_cmap} >>\nstream\n{body}\nendstream",
                    body.len()
                )
                .into_bytes()
            })
            .collect();
        let result = load_chain_for(objects, "GB1");
        if embedded == 3 {
            let map = result.unwrap();
            // The outer embedded map's default mode is horizontal.
            assert!(!map.is_vertical());
            assert_eq!(
                map.decode_next(&mut [0x20].into_iter())
                    .unwrap()
                    .unwrap()
                    .cid,
                Some(1)
            );
        } else {
            let error = result.unwrap_err();
            assert!(error.message().contains("depth"), "{error}");
        }
    }
}

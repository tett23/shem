use super::*;
use crate::pdf::Object;
use crate::pdf::tests::build_pdf;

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
    CMap::load(&doc, &stream, &cidfont)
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

use std::collections::BTreeMap;

use super::{Type1, program::Program};

const METRICS: [u8; 3] = [139, 139, 13]; // 0 0 hsbw

fn composite(asb: u8, base: u8, accent: u8) -> Vec<u8> {
    [METRICS.as_slice(), &[asb, 139, 139, base, accent, 12, 6]].concat()
}

fn font(root: Vec<u8>, base: Vec<u8>, accent: Vec<u8>) -> Type1 {
    Type1(Program {
        encoding: [0; 256],
        names: BTreeMap::from([
            (b".notdef".to_vec(), 0),
            (b"A".to_vec(), 1),
            (b"exclam".to_vec(), 2),
            (b"Aacute".to_vec(), 3),
        ]),
        glyphs: vec![[METRICS.as_slice(), &[14]].concat(), base, accent, root],
        subrs: BTreeMap::from([(0, vec![11])]),
    })
}

#[test]
fn adr0052_i4_rejects_invalid_component_codes_and_composite_structure() {
    let glyph = [METRICS.as_slice(), &[14]].concat();
    let valid = composite(139, 204, 172); // 0 0 0 65 33 seac
    for (root, message) in [
        (composite(139, 139, 172), "undefined"),
        (
            [METRICS.as_slice(), &[139, 139, 139, 247, 147, 172, 12, 6]].concat(),
            "undefined", // 255
        ),
        (composite(139, 205, 172), "missing"), // B
        (composite(139, 138, 172), "integer"), // -1
        (
            [METRICS.as_slice(), &[139, 139, 139, 247, 148, 172, 12, 6]].concat(),
            "integer", // 256
        ),
        (
            [
                METRICS.as_slice(),
                &[139, 139, 139, 140, 141, 12, 12, 172, 12, 6],
            ]
            .concat(),
            "integer", // 1/2
        ),
        (composite(140, 204, 172), "accent sidebearing"),
        (
            [&[139, 140, 13], &valid[METRICS.len()..]].concat(),
            "base metrics",
        ),
        ([valid.as_slice(), &[14]].concat(), "terminal"),
        (
            [
                METRICS.as_slice(),
                &[139, 139, 21, 9],
                &valid[METRICS.len()..],
            ]
            .concat(),
            "before drawing",
        ),
    ] {
        let error = font(root, glyph.clone(), glyph.clone())
            .outline(3)
            .unwrap_err();
        assert!(error.message().contains(message), "{error}");
    }
    let error = font(valid.clone(), valid, glyph).outline(3).unwrap_err();
    assert!(error.message().contains("nested seac"), "{error}");
}

#[test]
fn adr0052_i4_counts_components_and_subroutines_in_one_step_limit() {
    let mut base = METRICS.to_vec();
    // Nine tokens in the composite, four in the accent, four in the base,
    // three per subroutine call, and two dotsection operators.
    base.extend([139, 10].repeat(21_839));
    base.extend([12, 0, 12, 0, 14]);
    let glyph = [METRICS.as_slice(), &[14]].concat();
    let root = composite(139, 204, 172);
    assert!(
        font(root.clone(), base.clone(), glyph.clone())
            .outline(3)
            .is_ok()
    );
    base.splice(3..3, [12, 0]);
    let error = font(root, base, glyph).outline(3).unwrap_err();
    assert!(error.message().contains("65536"), "{error}");
}

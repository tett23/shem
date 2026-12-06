use super::*;
use crate::fixed::Fixed;

fn n(value: i64) -> Fixed {
    Fixed::from_int(value).unwrap()
}

fn outline(code: &[u8], subrs: &BTreeMap<usize, Vec<u8>>) -> Result<Vec<Segment>> {
    Ok(decode(code, subrs, &mut 0)?.segments)
}

#[test]
fn adr0051_i2_uses_sidebearings_and_keeps_the_current_point_when_closing() {
    let code = [
        149, 159, 139, 139, 12, 7, // 10 20 0 0 sbw
        144, 22, // 5 hmoveto
        141, 6, // 2 hlineto
        142, 7, // 3 vlineto
        9, // closepath
        140, 4, // 1 vmoveto
        138, 142, 5, // -1 3 rlineto
        9, 14, // closepath endchar
    ];
    assert_eq!(
        outline(&code, &BTreeMap::new()).unwrap(),
        [
            Segment::Move(n(15), n(20)),
            Segment::Line(n(17), n(20)),
            Segment::Line(n(17), n(23)),
            Segment::Close,
            Segment::Move(n(17), n(24)),
            Segment::Line(n(16), n(27)),
            Segment::Close,
        ]
    );
}

#[test]
fn adr0051_i2_curves_and_relative_coordinates_survive_nested_subroutines() {
    let code = [
        149, 139, 13, // 10 0 hsbw
        139, 140, 21, // 0 1 rmoveto
        140, 141, 142, 143, 139, 10, // 1 2 3 4 0 callsubr
        9, 14,
    ];
    let subrs = BTreeMap::from([
        (0, vec![31, 140, 10, 11]), // hvcurveto 1 callsubr return
        (
            1,
            vec![140, 141, 142, 143, 30, 140, 141, 142, 143, 144, 145, 8, 11],
        ),
    ]);
    assert_eq!(
        outline(&code, &subrs).unwrap(),
        [
            Segment::Move(n(10), n(1)),
            Segment::Curve([n(11), n(1), n(13), n(4), n(13), n(8)]),
            Segment::Curve([n(13), n(9), n(15), n(12), n(19), n(12)]),
            Segment::Curve([n(20), n(14), n(23), n(18), n(28), n(24)]),
            Segment::Close,
        ]
    );
}

#[test]
fn adr0051_i2_decodes_both_multibyte_signs_and_divides_signed_integers() {
    let code = [
        249, 0, 139, 13, // 620 0 hsbw
        251, 0, 139, 21, // -108 0 rmoveto
        255, 255, 255, 255, 253, 141, 12, 12, 6, // -3 2 div hlineto
        14,
    ];
    assert_eq!(
        outline(&code, &BTreeMap::new()).unwrap(),
        [
            Segment::Move(n(512), n(0)),
            Segment::Line(Fixed::parse(b"510.5").unwrap(), n(0)),
        ]
    );
}

#[test]
fn adr0051_i2_validates_hints_without_moving_the_outline() {
    let code = [
        139, 139, 13, // hsbw
        139, 139, 1, 139, 139, 3, // hstem vstem
        139, 139, 139, 139, 139, 139, 12, 1, // vstem3
        139, 139, 139, 139, 139, 139, 12, 2, // hstem3
        12, 0, 140, 22, 140, 6, 9, 12, 0, 14,
    ];
    assert_eq!(
        outline(&code, &BTreeMap::new()).unwrap(),
        [
            Segment::Move(n(1), n(0)),
            Segment::Line(n(2), n(0)),
            Segment::Close
        ],
    );
}

#[test]
fn adr0051_i4_subroutine_depth_and_missing_slots() {
    let code = [139, 139, 13, 139, 10, 14];
    let mut subrs: BTreeMap<_, _> = (140..149)
        .enumerate()
        .map(|(index, next)| (index, vec![next, 10, 11]))
        .chain([(9, vec![11])])
        .collect();
    assert_eq!(outline(&code, &subrs).unwrap(), []);
    subrs.insert(10, vec![11]);
    subrs.insert(9, vec![149, 10, 11]);
    assert!(
        outline(&code, &subrs)
            .unwrap_err()
            .message()
            .contains("depth")
    );
    subrs.remove(&1);
    assert!(
        outline(&code, &subrs)
            .unwrap_err()
            .message()
            .contains("subroutine")
    );
}

#[test]
fn adr0051_i4_operand_and_step_limits_count_subroutine_tokens() {
    let mut code = vec![139, 139, 13];
    code.extend([139, 10].repeat(21_844));
    let subrs = BTreeMap::from([(0, vec![11])]);
    code.push(14);
    assert_eq!(outline(&code, &subrs).unwrap(), []);
    code.splice(code.len() - 1..code.len() - 1, [12, 0]);
    assert!(
        outline(&code, &subrs)
            .unwrap_err()
            .message()
            .contains("65536")
    );

    let mut full_stack = vec![139, 139, 13, 139, 22];
    full_stack.extend([140; 24]);
    // Twenty-three divisions reduce the full stack to one operand.
    full_stack.extend([12, 12].repeat(23));
    full_stack.extend([6, 14]);
    assert!(outline(&full_stack, &BTreeMap::new()).is_ok());
    full_stack.insert(5, 140);
    assert!(
        outline(&full_stack, &BTreeMap::new())
            .unwrap_err()
            .message()
            .contains("stack")
    );
}

#[test]
fn adr0051_i4_rejects_bad_arity_truncation_and_unsupported_charstrings() {
    for bad in [
        vec![],
        vec![14],                                 // no sidebearing
        vec![139, 139, 13, 139, 139, 13, 14],     // repeated sidebearing
        vec![139, 139, 13, 255, 0, 0, 0],         // truncated integer
        vec![139, 139, 13, 247],                  // truncated two-byte integer
        vec![139, 139, 13, 12],                   // truncated escaped command
        vec![139, 139, 13, 139, 1, 14],           // wrong hint arity
        vec![139, 139, 13, 139, 12, 0, 14],       // dotsection operand
        vec![139, 139, 13, 12, 6],                // seac without operands
        vec![139, 139, 13, 12, 16],               // callothersubr
        vec![139, 139, 13, 11],                   // return outside Subrs
        vec![139, 139, 13, 139, 6, 14],           // line before move
        vec![139, 139, 13, 139, 139, 12, 12, 14], // division by zero
        vec![139, 139, 13, 14, 14],               // content after endchar
    ] {
        assert!(outline(&bad, &BTreeMap::new()).is_err(), "{bad:?}");
    }
    for subr in [vec![], vec![14], vec![11, 11]] {
        // must end in return
        assert!(outline(&[139, 139, 13, 139, 10, 14], &BTreeMap::from([(0, subr)])).is_err());
    }
}

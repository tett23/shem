use super::super::tests::{calculator, load, stream};
use super::*;

/// A deterministic sequence of numbers.
fn next(state: &mut u64) -> u64 {
    *state = state
        .wrapping_mul(6364136223846793005)
        .wrapping_add(1442695040888963407);
    *state >> 20
}

/// Checks random ranges of `[-1/2, 3/2]` of every size: each output of a
/// value is within the bounds of its range.
fn holds(function: &Function) {
    let mut state = 65;
    for trial in 0..600 {
        let lo = (next(&mut state) % (1 << 33)) as i64 - (1 << 31);
        let width = (next(&mut state) % (1 << 32)) as i64 >> (trial % 32);
        let bounds = function
            .bounds(Bounds::new(
                Fixed::from_raw(lo),
                Fixed::from_raw(lo + width),
            ))
            .unwrap();
        for k in 0..12 {
            let x = match k {
                0 => lo,
                1 => lo + width,
                _ => lo + next(&mut state) as i64 % (width + 1),
            };
            let y = function.eval(&[Fixed::from_raw(x)]).unwrap();
            assert_eq!(y.len(), bounds.len());
            for (y, bounds) in y.iter().zip(&bounds) {
                assert!(bounds.lo <= *y && *y <= bounds.hi, "{x} in {lo} + {width}");
            }
        }
    }
}

const FALL: &[u8] = b"<< /FunctionType 2 /Domain [0 1] /C0 [1 0 .25] /C1 [0 1 .25] /N 1.7 >>";
const RISE: &[u8] =
    b"<< /FunctionType 2 /Domain [0 1] /C0 [-3 0 .5] /C1 [5 .2 1] /N 1 /Range [-1 1 0 1 0 1] >>";

#[test]
fn adr0143_i2_the_outputs_are_within_the_bounds() {
    holds(&load(&[FALL.to_vec()]).unwrap());
    holds(&load(&[RISE.to_vec()]).unwrap());
    // Stitched with a reversed Encode, an empty part and a nested function.
    let inner = b"<< /FunctionType 3 /Domain [0 1] /Bounds [.5 .5] /Encode [1 0 0 1 .2 .4] \
        /Functions [3 0 R 4 0 R 3 0 R] >>";
    let outer = b"<< /FunctionType 3 /Domain [0 1] /Bounds [.3] /Encode [0 1 1 0] \
        /Functions [5 0 R 4 0 R] >>";
    let bodies = [outer.to_vec(), FALL.to_vec(), RISE.to_vec(), inner.to_vec()];
    holds(&load(&bodies).unwrap());
    // Sampled, up and down, with a Decode that falls.
    for bits in [8, 16] {
        let size = 64 / bits;
        let sampled = stream(
            &format!(
                "/FunctionType 0 /Domain [0 1] /Range [0 1 -2 2] /Size [{size}] \
                 /BitsPerSample {bits} /Decode [0 1 2 -2]"
            ),
            &[0, 255, 13, 7, 200, 100, 1, 2, 90, 91, 255, 255, 0, 0, 34, 1],
        );
        holds(&load(&[sampled]).unwrap());
    }
}

#[test]
fn adr0143_i2_what_has_no_proof_has_no_bounds() {
    let program = calculator(1, 1, "{ 1 exch div }").unwrap();
    assert_eq!(program.bounds(Bounds::UNIT), None);
    let two = calculator(2, 1, "{ add }").unwrap();
    assert_eq!(two.bounds(Bounds::UNIT), None);
    // 0 to a negative power is an error.
    let pole = load(&[b"<< /FunctionType 2 /Domain [0 1] /N -1 >>".to_vec()]).unwrap();
    assert_eq!(pole.bounds(Bounds::UNIT), None);
    // An overflow at one end.
    let steep = b"<< /FunctionType 2 /Domain [0 9] /C0 [0] /C1 [2000000000] /N 1 >>".to_vec();
    let steep = load(&[steep]).unwrap();
    let nine = Fixed::from_int(9).unwrap();
    assert!(steep.eval(&[nine]).is_err());
    assert_eq!(steep.bounds(Bounds::new(Fixed::ZERO, nine)), None);
    assert!(steep.bounds(Bounds::UNIT).is_some());
}

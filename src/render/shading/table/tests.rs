use super::*;
use crate::error::Error;
use std::cell::Cell;

fn range(lo: i64, hi: i64) -> Bounds {
    Bounds::new(Fixed::from_raw(lo), Fixed::from_raw(hi))
}

/// A color that steps every 1000003 units.
fn step(value: Fixed) -> [u8; 3] {
    let k = value.raw().div_euclid(1_000_003);
    [k as u8, (k >> 8) as u8, 7]
}

fn proof(cell: Bounds) -> Option<[u8; 3]> {
    (step(cell.lo) == step(cell.hi)).then(|| step(cell.lo))
}

#[test]
fn adr0143_i3_the_table_gives_the_color_of_each_value() {
    for (lo, hi, pixels) in [
        (0, 1 << 32, 1),
        (0, 1 << 32, 1 << 24),
        (-(1 << 33), 1 << 31, 5000),
        (5, 5, 100),
        (0, 300, 1 << 20),
    ] {
        let mut table = Table::new(range(lo, hi), pixels).unwrap();
        assert!(table.cells.len() <= (1 << 16) + 1);
        // The values of the range twice, and beyond its ends.
        let last = 100_000;
        for k in (-2..=last + 2).chain(0..=last) {
            let value = Fixed::from_raw(lo + (hi - lo) / last * k + k % 3);
            let color = table.color(value, |v| Ok(step(v)), proof).unwrap();
            assert_eq!(color, step(value), "{value:?}");
        }
    }
}

#[test]
fn a_table_computes_a_value_once_and_proves_a_cell_at_its_second_value() {
    let mut table = Table::new(range(0, 1 << 32), 1 << 21).unwrap();
    let (exact, proofs) = (Cell::new(0), Cell::new(0));
    let mut color = |raw, constant: bool| {
        table
            .color(
                Fixed::from_raw(raw),
                |_| {
                    exact.set(exact.get() + 1);
                    Ok([1; 3])
                },
                |cell| {
                    proofs.set(proofs.get() + 1);
                    assert_eq!(cell.hi.raw() - cell.lo.raw(), 65535);
                    constant.then_some([1; 3])
                },
            )
            .unwrap();
        (exact.get(), proofs.get())
    };
    assert_eq!(color(5, true), (1, 0));
    assert_eq!(color(5, true), (1, 0));
    assert_eq!(color(6, true), (1, 1));
    assert_eq!(color(7, true), (1, 1));
    // The next cell has no proof: it is asked once.
    assert_eq!(color(65536, false), (2, 1));
    assert_eq!(color(65537, false), (3, 2));
    assert_eq!(color(65538, false), (4, 2));
    assert_eq!(color(65538, false), (4, 2));
}

#[test]
fn adr0143_i4_an_error_is_not_kept() {
    let mut table = Table::new(range(0, 1 << 32), 1 << 21).unwrap();
    let fail = |_| Err(Error::overflow());
    assert!(table.color(Fixed::ONE, fail, |_| None).is_err());
    assert!(table.color(Fixed::ONE, fail, |_| None).is_err());
    let color = table.color(Fixed::ONE, |_| Ok([3; 3]), |_| None);
    assert_eq!(color.unwrap(), [3; 3]);
}

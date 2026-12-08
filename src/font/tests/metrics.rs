//! The ranges of W and W2 are searched by bisection in any order, and give
//! the values of the first range that holds a CID (docs/adr/0057).

use super::{square_font, stream};
use crate::fixed::Fixed;
use crate::font::{FontCache, METRIC_PROBES, Metrics};
use crate::pdf::Document;
use crate::pdf::tests::build_pdf_bytes;
use crate::render::check_page_with;

type Range = (u32, u32, Vec<Fixed>);

fn value(n: usize) -> Vec<Fixed> {
    vec![Fixed::from_int(n as i64).unwrap()]
}

/// The ranges of the pairs, each with its place in the array as its value.
fn ranges(pairs: &[(u32, u32)]) -> Vec<Range> {
    pairs
        .iter()
        .enumerate()
        .map(|(i, &(a, b))| (a, b, value(i)))
        .collect()
}

/// The reference: the first range, in the order of the array, that holds
/// the CID.
fn first(ranges: &[Range], cid: u32) -> Option<Vec<Fixed>> {
    ranges
        .iter()
        .find(|(a, b, _)| (*a..=*b).contains(&cid))
        .map(|(_, _, v)| v.clone())
}

fn assert_same(ranges: Vec<Range>, cids: impl Iterator<Item = u32>, what: &str) {
    let metrics = Metrics::new(ranges.clone());
    cids.for_each(|cid| {
        assert_eq!(
            metrics.get(cid).map(<[Fixed]>::to_vec),
            first(&ranges, cid),
            "{what}: CID {cid}"
        );
    });
}

/// How many ranges `f` compared with a CID on this thread.
fn probes<T>(f: impl FnOnce() -> T) -> (T, usize) {
    METRIC_PROBES.with(|count| count.set(0));
    let out = f();
    (out, METRIC_PROBES.with(|count| count.get()))
}

fn xorshift(seed: u64) -> impl FnMut() -> u64 {
    let mut state = seed;
    move || {
        state ^= state >> 12;
        state ^= state << 25;
        state ^= state >> 27;
        state.wrapping_mul(0x2545_f491_4f6c_dd1d)
    }
}

#[test]
fn adr0057_i2_ascending_ranges_without_overlaps_keep_their_values() {
    let pairs = [(1, 3), (5, 5), (6, 9), (20, 29)];
    assert_same(ranges(&pairs), 0..40, "ascending");
    let metrics = Metrics::new(ranges(&pairs));
    assert_eq!(metrics.get(0), None);
    assert_eq!(metrics.get(2), Some(value(0).as_slice()));
    assert_eq!(metrics.get(5), Some(value(1).as_slice()));
    assert_eq!(metrics.get(9), Some(value(2).as_slice()));
    assert_eq!(metrics.get(10), None);
    assert_eq!(metrics.get(29), Some(value(3).as_slice()));
    assert_eq!(metrics.get(30), None);
}

#[test]
fn adr0057_i2_descending_ranges_keep_their_values() {
    let pairs = [(20, 29), (6, 9), (5, 5), (1, 3)];
    assert_same(ranges(&pairs), 0..40, "descending");
    let metrics = Metrics::new(ranges(&pairs));
    assert_eq!(metrics.get(25), Some(value(0).as_slice()));
    assert_eq!(metrics.get(1), Some(value(3).as_slice()));
    assert_eq!(metrics.get(4), None);
}

#[test]
fn adr0057_i2_the_range_written_first_wins_an_overlap() {
    let pairs = [(10, 20), (5, 15), (18, 30), (0, 40), (12, 13), (10, 20)];
    assert_same(ranges(&pairs), 0..50, "overlapping");
    let metrics = Metrics::new(ranges(&pairs));
    assert_eq!(metrics.get(9), Some(value(1).as_slice()));
    assert_eq!(metrics.get(10), Some(value(0).as_slice()));
    assert_eq!(metrics.get(12), Some(value(0).as_slice()));
    assert_eq!(metrics.get(20), Some(value(0).as_slice()));
    assert_eq!(metrics.get(21), Some(value(2).as_slice()));
    assert_eq!(metrics.get(31), Some(value(3).as_slice()));
    assert_eq!(metrics.get(4), Some(value(3).as_slice()));
    assert_eq!(metrics.get(41), None);
}

#[test]
fn adr0057_i2_a_range_whose_start_is_past_its_end_holds_no_cid() {
    let pairs = [(9, 3), (5, 6), (30, 10), (u32::MAX, 0)];
    assert_same(ranges(&pairs), 0..40, "reversed");
    let metrics = Metrics::new(ranges(&pairs));
    assert_eq!(metrics.get(4), None);
    assert_eq!(metrics.get(5), Some(value(1).as_slice()));
    assert_eq!(metrics.get(9), None);
    assert_eq!(metrics.get(20), None);
    assert_eq!(Metrics::new(ranges(&[(9, 3)])).get(5), None);
}

#[test]
fn adr0057_i2_no_ranges_hold_no_cid() {
    let metrics = Metrics::new(Vec::new());
    [0, 1, u32::from(u16::MAX), u32::MAX]
        .into_iter()
        .for_each(|cid| assert_eq!(metrics.get(cid), None));
}

#[test]
fn adr0057_i2_ranges_at_the_ends_of_the_cids() {
    let pairs = [
        (u32::MAX, u32::MAX),
        (u32::MAX - 3, u32::MAX),
        (0, 0),
        (0, 2),
        (0, u32::MAX),
    ];
    let cids = [
        0,
        1,
        2,
        3,
        77,
        u32::MAX - 4,
        u32::MAX - 3,
        u32::MAX - 1,
        u32::MAX,
    ];
    assert_same(ranges(&pairs), cids.into_iter(), "ends");
}

#[test]
fn adr0057_i2_random_ranges_give_the_first_range_of_every_cid() {
    let mut next = xorshift(0x0057_0002);
    (0..600).for_each(|k| {
        let count = next() % 48;
        let mut start = 0u32;
        let ranges: Vec<Range> = (0..count as usize)
            .map(|i| {
                let (a, b) = match k % 6 {
                    // ascending, with gaps
                    0 => {
                        let a = start + (next() % 5) as u32;
                        let b = a + (next() % 4) as u32;
                        start = b + 1;
                        (a, b)
                    }
                    // descending, with gaps
                    1 => {
                        let b = 400u32.saturating_sub(start + (next() % 5) as u32);
                        let a = b.saturating_sub((next() % 4) as u32);
                        start = 401 - a;
                        (a, b)
                    }
                    // overlaps, long and short
                    2 => {
                        let a = (next() % 300) as u32;
                        (a, a + (next() % 60) as u32)
                    }
                    // single CIDs, repeated
                    3 => {
                        let a = (next() % 40) as u32;
                        (a, a)
                    }
                    // some ranges start past their ends
                    4 => ((next() % 300) as u32, (next() % 300) as u32),
                    // nested ranges around one point
                    _ => {
                        let half = (next() % 150) as u32;
                        (150 - half, 150 + half)
                    }
                };
                (a, b, value(i))
            })
            .collect();
        assert_same(ranges, 0..420, &format!("set {k}"));
    });
}

#[test]
fn adr0057_i2_random_wide_ranges_and_random_cids() {
    let mut next = xorshift(0x0057_0012);
    (0..200).for_each(|k| {
        let ranges: Vec<Range> = (0..(next() % 30) as usize)
            .map(|i| {
                let a = next() as u32;
                let b = match next() % 4 {
                    0 => a,
                    1 => a.saturating_add((next() % 1_000) as u32),
                    2 => next() as u32,
                    _ => u32::MAX,
                };
                (a, b, value(i))
            })
            .collect();
        let ends: Vec<u32> = ranges
            .iter()
            .flat_map(|&(a, b, _)| {
                [
                    a,
                    b,
                    a.saturating_sub(1),
                    b.saturating_sub(1),
                    a.saturating_add(1),
                    b.saturating_add(1),
                ]
            })
            .collect();
        let random: Vec<u32> = (0..200).map(|_| next() as u32).collect();
        assert_same(
            ranges,
            ends.into_iter().chain(random).chain([0, u32::MAX]),
            &format!("set {k}"),
        );
    });
}

/// The work of a search is at most this many ranges for each CID: more
/// than the base 2 logarithm of twice 100,000 ranges.
const PROBES_OF_A_SEARCH: usize = 20;

#[test]
fn adr0057_a1_unsorted_ranges_are_searched_by_bisection() {
    let unsorted: Vec<Range> = (0..100_000u32)
        .rev()
        .map(|cid| (cid, cid, value(cid as usize)))
        .collect();
    let metrics = Metrics::new(unsorted);
    let ((), probes) = probes(|| {
        (0..20_000u32).for_each(|k| {
            let cid = k * 5 % 100_003;
            assert_eq!(
                metrics.get(cid),
                (cid < 100_000).then(|| value(cid as usize)).as_deref()
            );
        });
    });
    assert!(probes <= 20_000 * PROBES_OF_A_SEARCH, "{probes} probes");
}

#[test]
fn adr0057_a1_a_page_of_20000_characters_and_100000_unsorted_ranges() {
    let w: String = (1..=100_000u32)
        .rev()
        .map(|cid| format!("{cid} {cid} 500 "))
        .collect();
    let content = format!("BT /F1 1 Tf [<{}>] TJ ET", "0001".repeat(20_000));
    let objects = vec![
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 40 40] /Resources << /Font << /F1 5 0 R >> >> /Contents 4 0 R >>".to_vec(),
        stream("", content.as_bytes()),
        b"<< /Type /Font /Subtype /Type0 /BaseFont /X /Encoding /Identity-H /DescendantFonts [6 0 R] >>".to_vec(),
        format!("<< /Type /Font /Subtype /CIDFontType2 /BaseFont /X /FontDescriptor 7 0 R /W [{w}] >>").into_bytes(),
        b"<< /Type /FontDescriptor /FontName /X /Flags 4 /FontFile2 8 0 R >>".to_vec(),
        stream("", &square_font()),
    ];
    let data = build_pdf_bytes(&objects, "");
    let doc = Document::parse(&data).unwrap();
    let pages = doc.pages().unwrap();
    let (checked, probes) = probes(|| check_page_with(&doc, &pages[0], 72, &FontCache::new()));
    checked.unwrap();
    assert!(probes > 0);
    // A character asks for its width at most a few times.
    assert!(probes <= 20_000 * 4 * PROBES_OF_A_SEARCH, "{probes} probes");
}

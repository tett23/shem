//! The conformance codestreams of JPEG 2000 (ISO/IEC 15444-4, classes 0
//! and 1) against their reference images (docs/adr/0082).
//!
//! The files are not in the repository: `sh scripts/fetch-jpx-conformance.sh`
//! fetches them into `tests/fixtures/jpx/conformance/` (or the directory of
//! `SHEM_JPX_CONFORMANCE_DIR`). The comparison runs with
//! `cargo test --test jpx_conformance -- --ignored`.
//!
//! Every computation is in integers: the tolerance of the mean squared
//! error is in thousandths.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use shem::jpx::{self, Plane};

/// A compared component: its index in the codestream, its reference image,
/// the most absolute difference of a sample (PEAK) and the most mean
/// squared error in thousandths.
struct Component {
    index: usize,
    reference: String,
    peak: u32,
    mse_milli: u64,
}

/// A codestream of a class, with the number of components it has.
struct Item {
    class: u8,
    codestream: &'static str,
    components: usize,
    compared: Vec<Component>,
}

fn c(index: usize, reference: &str, peak: u32, mse_milli: u64) -> Component {
    Component {
        index,
        reference: reference.to_owned(),
        peak,
        mse_milli,
    }
}

/// The class 1 items (OpenJPEG's tests/conformance/CMakeLists.txt, Tables
/// C.6 and C.7): every component of every codestream but p0_08, which
/// needs a reduced resolution. p0_13 has 257 components and references of
/// the first four.
fn class1() -> Vec<Item> {
    let lossless = |codestream: &'static str, components: usize, compared: usize| Item {
        class: 1,
        codestream,
        components,
        compared: (0..compared)
            .map(|i| {
                let name = format!("c1{}_{i}.pgx", codestream.trim_end_matches(".j2k"));
                c(i, &name, 0, 0)
            })
            .collect(),
    };
    let lossy = |codestream: &'static str, tolerances: &[(u32, u64)]| Item {
        class: 1,
        codestream,
        components: tolerances.len(),
        compared: tolerances
            .iter()
            .enumerate()
            .map(|(i, &(peak, mse))| {
                let name = format!("c1{}_{i}.pgx", codestream.trim_end_matches(".j2k"));
                c(i, &name, peak, mse)
            })
            .collect(),
    };
    vec![
        lossless("p0_01.j2k", 1, 1),
        lossless("p0_02.j2k", 1, 1),
        lossless("p0_03.j2k", 1, 1),
        lossy("p0_04.j2k", &[(5, 776), (4, 626), (6, 1070)]),
        lossy("p0_05.j2k", &[(2, 302), (2, 307), (2, 269), (0, 0)]),
        lossy(
            "p0_06.j2k",
            &[
                (635, 11_287_000),
                (403, 6_124_000),
                (378, 3_968_000),
                (0, 0),
            ],
        ),
        lossless("p0_07.j2k", 3, 3),
        lossless("p0_09.j2k", 1, 1),
        lossless("p0_10.j2k", 3, 3),
        lossless("p0_11.j2k", 1, 1),
        lossless("p0_12.j2k", 1, 1),
        lossless("p0_13.j2k", 257, 4),
        lossless("p0_14.j2k", 3, 3),
        lossless("p0_15.j2k", 1, 1),
        lossless("p0_16.j2k", 1, 1),
        lossless("p1_01.j2k", 1, 1),
        lossy("p1_02.j2k", &[(5, 765), (4, 616), (6, 1051)]),
        lossy("p1_03.j2k", &[(2, 300), (2, 210), (1, 200), (0, 0)]),
        lossy("p1_04.j2k", &[(624, 3_080_000)]),
        lossy("p1_05.j2k", &[(40, 8458), (40, 9816), (40, 10_154)]),
        lossy("p1_06.j2k", &[(2, 600), (2, 600), (2, 600)]),
        lossless("p1_07.j2k", 2, 2),
    ]
}

/// The class 0 items whose ResFactor is 0 (Tables C.1 and C.4): the first
/// component only.
fn class0() -> Vec<Item> {
    let item = |codestream: &'static str, components: usize, reference, peak, mse| Item {
        class: 0,
        codestream,
        components,
        compared: vec![c(0, reference, peak, mse)],
    };
    vec![
        item("p0_01.j2k", 1, "c0p0_01.pgx", 0, 0),
        item("p0_02.j2k", 1, "c0p0_02.pgx", 0, 0),
        item("p0_03.j2k", 1, "c0p0_03r0.pgx", 0, 0),
        item("p0_07.j2k", 3, "c0p0_07.pgx", 10, 340),
        item("p0_10.j2k", 3, "c0p0_10.pgx", 10, 2840),
        item("p0_11.j2k", 1, "c0p0_11.pgx", 0, 0),
        item("p0_12.j2k", 1, "c0p0_12.pgx", 0, 0),
        item("p0_13.j2k", 257, "c0p0_13.pgx", 0, 0),
        item("p0_15.j2k", 1, "c0p0_15r0.pgx", 0, 0),
        item("p0_16.j2k", 1, "c0p0_16.pgx", 0, 0),
        item("p1_01.j2k", 1, "c0p1_01.pgx", 0, 0),
        item("p1_04.j2k", 1, "c0p1_04r0.pgx", 2, 550),
        item("p1_07.j2k", 2, "c0p1_07.pgx", 0, 0),
    ]
}

/// The known failures: the class, the codestream and the component, and
/// why it fails, as the first run before the implementation recorded them.
/// Each has an item in docs/roadmap.md. The class 1 references of the same
/// codestreams match.
const KNOWN_FAILURES: &[(&str, &str)] = &[
    (
        "class 0 p0_03 component 0",
        "size 256x256, expected 128x128",
    ),
    (
        "class 0 p0_07 component 0",
        "size 2048x2048, expected 128x128",
    ),
    (
        "class 0 p0_10 component 0",
        "PEAK 191, MSE 4843.176 (tolerance PEAK 10, MSE 2.840)",
    ),
    (
        "class 0 p0_13 component 0",
        "PEAK 1, MSE 1.000 (tolerance PEAK 0, MSE 0.000)",
    ),
    (
        "class 0 p0_15 component 0",
        "size 256x256, expected 128x128",
    ),
    (
        "class 0 p1_04 component 0",
        "size 1024x1024, expected 128x128",
    ),
];

/// A PGX image: its samples as they are, signed or not.
#[derive(Debug, PartialEq, Eq)]
struct Pgx {
    signed: bool,
    precision: u8,
    width: usize,
    height: usize,
    samples: Vec<i32>,
}

/// Reads the header `PG`, the byte order (`ML` big-endian, `LM`
/// little-endian), the sign (`+`, `-` or none), the precision, the width
/// and the height, then the samples in one byte up to 8 bits and in two
/// bytes up to 16.
fn read_pgx(data: &[u8]) -> Result<Pgx, String> {
    let end = data
        .iter()
        .position(|&b| b == b'\n')
        .ok_or("PGX: no header")?;
    let header = std::str::from_utf8(&data[..end]).map_err(|_| "PGX: header not text")?;
    let rest = header.strip_prefix("PG").ok_or("not a PGX")?.trim_start();
    let big_endian = match rest.get(..2) {
        Some("ML") => true,
        Some("LM") => false,
        _ => return Err(format!("PGX: byte order in {header:?}")),
    };
    let rest = rest[2..].trim_start();
    let (signed, rest) = match rest.as_bytes().first() {
        Some(b'-') => (true, &rest[1..]),
        Some(b'+') => (false, &rest[1..]),
        _ => (false, rest),
    };
    let fields = rest
        .split_ascii_whitespace()
        .map(|f| f.parse::<usize>())
        .collect::<Result<Vec<_>, _>>()
        .map_err(|_| format!("PGX: numbers in {header:?}"))?;
    let [precision, width, height] = fields[..] else {
        return Err(format!("PGX: fields of {header:?}"));
    };
    if !(1..=16).contains(&precision) {
        return Err(format!("PGX: precision {precision}"));
    }
    let bytes = if precision <= 8 { 1 } else { 2 };
    let count = width * height;
    let body = &data[end + 1..];
    if body.len() < count * bytes {
        return Err(format!(
            "PGX: {} bytes of samples, expected {}",
            body.len(),
            count * bytes
        ));
    }
    let samples = body
        .chunks_exact(bytes)
        .take(count)
        .map(|b| match (bytes, signed, big_endian) {
            (1, false, _) => i32::from(b[0]),
            (1, true, _) => i32::from(b[0] as i8),
            (_, false, true) => i32::from(u16::from_be_bytes([b[0], b[1]])),
            (_, false, false) => i32::from(u16::from_le_bytes([b[0], b[1]])),
            (_, true, true) => i32::from(i16::from_be_bytes([b[0], b[1]])),
            (_, true, false) => i32::from(i16::from_le_bytes([b[0], b[1]])),
        })
        .collect();
    Ok(Pgx {
        signed,
        precision: precision as u8,
        width,
        height,
        samples,
    })
}

/// The samples of a PGX as unsigned, as `jpx::decode` returns them: a
/// signed sample is shifted by `2^(p − 1)`.
fn unsigned_samples(pgx: &Pgx) -> Vec<i64> {
    let shift = if pgx.signed {
        1i64 << (pgx.precision - 1)
    } else {
        0
    };
    pgx.samples.iter().map(|&s| i64::from(s) + shift).collect()
}

/// PEAK and the sum of the squared differences.
fn measure(decoded: &[u16], reference: &[i64]) -> (u64, u128) {
    decoded
        .iter()
        .zip(reference)
        .fold((0, 0), |(peak, sum), (&d, &r)| {
            let difference = (i64::from(d) - r).unsigned_abs();
            (
                peak.max(difference),
                sum + u128::from(difference) * u128::from(difference),
            )
        })
}

/// `sum × 1000 ≤ tolerance × samples` and `peak ≤ tolerance`.
fn within(peak: u64, sum: u128, samples: usize, tolerance: &Component) -> bool {
    peak <= u64::from(tolerance.peak)
        && sum * 1000 <= u128::from(tolerance.mse_milli) * samples as u128
}

/// The size, the precision and the samples of a decoded component against
/// its reference.
fn compare(plane: &Plane, pgx: &Pgx, tolerance: &Component) -> Result<(), String> {
    if (plane.width, plane.height) != (pgx.width, pgx.height) {
        return Err(format!(
            "size {}x{}, expected {}x{}",
            plane.width, plane.height, pgx.width, pgx.height
        ));
    }
    if plane.precision != pgx.precision {
        return Err(format!(
            "precision {}, expected {}",
            plane.precision, pgx.precision
        ));
    }
    let count = pgx.width * pgx.height;
    if plane.samples.len() != count {
        return Err(format!("{} samples, expected {count}", plane.samples.len()));
    }
    let (peak, sum) = measure(&plane.samples, &unsigned_samples(pgx));
    if within(peak, sum, count, tolerance) {
        return Ok(());
    }
    let milli = sum * 1000 / count.max(1) as u128;
    Err(format!(
        "PEAK {peak}, MSE {}.{:03} (tolerance PEAK {}, MSE {}.{:03})",
        milli / 1000,
        milli % 1000,
        tolerance.peak,
        tolerance.mse_milli / 1000,
        tolerance.mse_milli % 1000
    ))
}

fn conformance_dir() -> PathBuf {
    std::env::var_os("SHEM_JPX_CONFORMANCE_DIR").map_or_else(
        || Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/jpx/conformance"),
        PathBuf::from,
    )
}

fn name(item: &Item, component: &Component) -> String {
    format!(
        "class {} {} component {}",
        item.class,
        item.codestream.trim_end_matches(".j2k"),
        component.index
    )
}

/// Every failing component, by its name, with the reason.
fn failures(dir: &Path) -> Result<BTreeMap<String, String>, String> {
    let items: Vec<Item> = class1().into_iter().chain(class0()).collect();
    let missing: BTreeSet<&str> = items
        .iter()
        .flat_map(|item| {
            std::iter::once(item.codestream)
                .chain(item.compared.iter().map(|c| c.reference.as_str()))
        })
        .filter(|file| !dir.join(file).is_file())
        .collect();
    if let Some(first) = missing.first() {
        return Err(format!(
            "{} conformance files are missing in {} (the first is {first}); \
             fetch them with `sh scripts/fetch-jpx-conformance.sh`",
            missing.len(),
            dir.display()
        ));
    }
    let read = |file: &str| std::fs::read(dir.join(file)).map_err(|e| format!("{file}: {e}"));
    let mut decoded: BTreeMap<&str, Result<jpx::Image, String>> = BTreeMap::new();
    let mut failed = BTreeMap::new();
    for item in &items {
        let image = decoded.entry(item.codestream).or_insert_with(|| {
            read(item.codestream)
                .and_then(|data| jpx::decode(&data).map_err(|e| format!("decode: {e}")))
        });
        for component in &item.compared {
            let result = match image {
                Err(e) => Err(e.clone()),
                Ok(image) if image.planes.len() != item.components => Err(format!(
                    "{} components, expected {}",
                    image.planes.len(),
                    item.components
                )),
                Ok(image) => read(&component.reference)
                    .and_then(|data| read_pgx(&data))
                    .and_then(|pgx| compare(&image.planes[component.index], &pgx, component)),
            };
            if let Err(reason) = result {
                failed.insert(name(item, component), reason);
            }
        }
    }
    Ok(failed)
}

#[test]
#[ignore = "needs the files of sh scripts/fetch-jpx-conformance.sh"]
fn adr0082_i3_i4_i6_conformance() {
    let failed = failures(&conformance_dir()).unwrap_or_else(|e| panic!("{e}"));
    let known: BTreeMap<&str, &str> = KNOWN_FAILURES.iter().copied().collect();
    let mut problems = Vec::new();
    for (name, reason) in &failed {
        if !known.contains_key(name.as_str()) {
            problems.push(format!("unexpected failure: {name}: {reason}"));
        }
    }
    for name in known.keys() {
        if !failed.contains_key(*name) {
            problems.push(format!(
                "known failure now passes, remove it from KNOWN_FAILURES and docs/roadmap.md: {name}"
            ));
        }
    }
    assert!(
        problems.is_empty(),
        "{} of the conformance:\n{}",
        problems.len(),
        problems.join("\n")
    );
}

/// A PGX of the given header and big-endian samples.
fn pgx(header: &str, bytes: &[u8]) -> Vec<u8> {
    let mut data = header.as_bytes().to_vec();
    data.extend_from_slice(bytes);
    data
}

fn plane(precision: u8, width: usize, height: usize, samples: Vec<u16>) -> Plane {
    Plane {
        x0: 0,
        y0: 0,
        width,
        height,
        dx: 1,
        dy: 1,
        precision,
        samples,
    }
}

#[test]
fn adr0082_i3_i4_pgx_and_error_measure() {
    // Unsigned 8 bits, the sign mark apart from the precision.
    let image = read_pgx(&pgx("PG ML + 8 2 1\n", &[0, 255])).unwrap();
    assert_eq!(
        image,
        Pgx {
            signed: false,
            precision: 8,
            width: 2,
            height: 1,
            samples: vec![0, 255],
        }
    );
    assert_eq!(unsigned_samples(&image), vec![0, 255]);
    // Signed 8 bits without a space: -128 is the decoder's 0.
    let image = read_pgx(&pgx("PG ML -8 3 1\n", &[0x80, 0xff, 0x7f])).unwrap();
    assert!(image.signed);
    assert_eq!(image.samples, vec![-128, -1, 127]);
    assert_eq!(unsigned_samples(&image), vec![0, 127, 255]);
    let tolerance = c(0, "", 0, 0);
    assert_eq!(
        compare(&plane(8, 3, 1, vec![0, 127, 255]), &image, &tolerance),
        Ok(())
    );
    // Unsigned 12 bits in two bytes, no sign mark.
    let image = read_pgx(&pgx("PG ML  12 1 2\n", &[0x0f, 0xff, 0x00, 0x01])).unwrap();
    assert_eq!((image.signed, image.precision), (false, 12));
    assert_eq!(image.samples, vec![4095, 1]);
    // Signed 16 bits, little-endian.
    let image = read_pgx(&pgx("PG LM -16 2 1\n", &[0x00, 0x80, 0xff, 0x7f])).unwrap();
    assert_eq!(image.samples, vec![-32768, 32767]);
    assert_eq!(unsigned_samples(&image), vec![0, 65535]);
    // Not a PGX, and too few samples.
    assert!(read_pgx(b"P5 2 1 255\n\0\0").is_err());
    assert!(read_pgx(&pgx("PG ML + 8 2 2\n", &[0, 0, 0])).is_err());

    // PEAK and the sum of the squared differences.
    assert_eq!(measure(&[1, 2, 3, 4], &[1, 3, 1, 4]), (2, 5));
    // The mean squared error of [1, 1, 1, 0] is 0.75: exactly 750 passes,
    // 749 does not.
    let (peak, sum) = measure(&[1, 1, 1, 0], &[0, 0, 0, 0]);
    assert!(within(peak, sum, 4, &c(0, "", 1, 750)));
    assert!(!within(peak, sum, 4, &c(0, "", 1, 749)));
    // PEAK at its tolerance passes, above it does not.
    assert!(!within(peak, sum, 4, &c(0, "", 0, 1000)));
    // A lossless component: any difference fails.
    let reference = read_pgx(&pgx("PG ML + 8 2 1\n", &[10, 20])).unwrap();
    assert_eq!(
        compare(&plane(8, 2, 1, vec![10, 20]), &reference, &tolerance),
        Ok(())
    );
    assert!(compare(&plane(8, 2, 1, vec![10, 21]), &reference, &tolerance).is_err());
    // The size and the precision must be those of the reference.
    assert!(compare(&plane(8, 1, 2, vec![10, 20]), &reference, &tolerance).is_err());
    assert!(compare(&plane(9, 2, 1, vec![10, 20]), &reference, &tolerance).is_err());
}

#[test]
fn adr0082_i5_missing_files_message() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/jpx/no-such-directory");
    let error = failures(&dir).unwrap_err();
    assert!(
        error.contains("sh scripts/fetch-jpx-conformance.sh"),
        "{error}"
    );
}

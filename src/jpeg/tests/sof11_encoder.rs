//! An Annex D encoder used only to produce lossless arithmetic JPEG tests.

use super::{fixture, reference};
use crate::jpeg::{arith::TABLE, lossless_samples};

struct Qm {
    low: u32,
    width: u32,
    shifts_left: u32,
    bytes: Vec<u8>,
}

impl Qm {
    fn new() -> Self {
        Self {
            low: 0,
            width: 0x10000,
            shifts_left: 11,
            bytes: Vec::new(),
        }
    }

    fn bit(&mut self, bin: &mut u8, value: bool) {
        let entry = TABLE[usize::from(*bin & 127)];
        let qe = entry >> 16;
        let mps = *bin & 128;
        let likely = value == (mps != 0);
        self.width -= qe;
        if likely && self.width >= 0x8000 {
            return;
        }
        if likely == (self.width < qe) {
            self.low += self.width;
            self.width = qe;
        }
        let transition = if likely { entry >> 8 } else { entry };
        *bin = mps ^ transition as u8;
        while self.width < 0x8000 {
            self.width <<= 1;
            self.low <<= 1;
            self.shifts_left -= 1;
            if self.shifts_left == 0 {
                self.take_byte();
                self.shifts_left = 8;
            }
        }
    }

    fn take_byte(&mut self) {
        let next = self.low >> 19;
        // Keep the unstuffed prefix until termination so that carry can
        // propagate into it without a separate stack of pending 0xFF bytes.
        if next > 255 {
            for byte in self.bytes.iter_mut().rev() {
                *byte = byte.wrapping_add(1);
                if *byte != 0 {
                    break;
                }
            }
        }
        self.bytes.push(next as u8);
        self.low &= 0x7ffff;
    }

    fn finish(mut self, out: &mut Vec<u8>) {
        // Choose the code in the interval with the most trailing zero bits.
        let aligned = (self.low + self.width - 1) & !0xffff;
        self.low = if aligned < self.low {
            aligned + 0x8000
        } else {
            aligned
        };
        self.low <<= self.shifts_left;
        for _ in 0..3 {
            self.take_byte();
            self.low <<= 8;
        }
        while self.bytes.last() == Some(&0) {
            self.bytes.pop();
        }
        for byte in self.bytes {
            out.push(byte);
            if byte == 0xff {
                out.push(0);
            }
        }
    }
}

struct Options {
    width: u16,
    height: u16,
    precision: u8,
    predictor: u8,
    pt: u8,
    td: [u8; 4],
    dac: [(u8, u8); 4],
    restart: u16,
    separate: bool,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            width: 37,
            height: 29,
            precision: 8,
            predictor: 1,
            pt: 0,
            td: [0; 4],
            dac: [(0, 1); 4],
            restart: 0,
            separate: false,
        }
    }
}

struct Contexts {
    signs: [[u8; 4]; 25],
    magnitudes: [[u8; 30]; 2],
}

impl Contexts {
    fn new() -> Self {
        Self {
            signs: [[0; 4]; 25],
            magnitudes: [[0; 30]; 2],
        }
    }

    fn write(&mut self, qm: &mut Qm, diff: i32, left: i32, above: i32, (l, u): (u8, u8)) {
        let category = |value: i32| {
            let magnitude = value.abs();
            let size = i32::from(magnitude > (1 << l) / 2) + i32::from(magnitude > (1 << u));
            (2 + size * value.signum()) as usize
        };
        let signs = &mut self.signs[category(left) * 5 + category(above)];
        qm.bit(&mut signs[0], diff != 0);
        if diff == 0 {
            return;
        }
        qm.bit(&mut signs[1], diff < 0);
        let magnitude = diff.unsigned_abs() - 1;
        qm.bit(&mut signs[2 + usize::from(diff < 0)], magnitude != 0);
        if magnitude == 0 {
            return;
        }
        let bins = &mut self.magnitudes[usize::from(above.abs() > (1 << u))];
        let size = magnitude.ilog2() as usize;
        for (i, x) in bins[..=size].iter_mut().enumerate() {
            qm.bit(x, i < size);
        }
        for bit in (0..size).rev() {
            qm.bit(&mut bins[15 + size], magnitude & (1 << bit) != 0);
        }
    }
}

fn segment(out: &mut Vec<u8>, marker: u8, body: &[u8]) {
    out.extend([0xff, marker]);
    out.extend((body.len() as u16 + 2).to_be_bytes());
    out.extend(body);
}

fn difference(options: &Options, plane: &[u16], m: usize, first_row: usize) -> i32 {
    let width = usize::from(options.width);
    let at = |i| i32::from(plane[i] >> options.pt);
    let prediction = if m < first_row + width {
        if m == first_row {
            1 << (options.precision - options.pt - 1)
        } else {
            at(m - 1)
        }
    } else if m.is_multiple_of(width) {
        at(m - width)
    } else {
        let (a, b, c) = (at(m - 1), at(m - width), at(m - width - 1));
        match options.predictor {
            1 => a,
            2 => b,
            3 => c,
            4 => a + b - c,
            5 => a + (b - c).div_euclid(2),
            6 => b + (a - c).div_euclid(2),
            7 => (a + b) / 2,
            _ => unreachable!(),
        }
    };
    i32::from((at(m) - prediction) as i16)
}

fn encode(options: &Options, planes: &[Vec<u16>]) -> Vec<u8> {
    let mut jpeg = vec![0xff, 0xd8];
    let mut frame = vec![options.precision];
    frame.extend(options.height.to_be_bytes());
    frame.extend(options.width.to_be_bytes());
    frame.push(planes.len() as u8);
    for c in 0..planes.len() {
        frame.extend([c as u8 + 1, 0x11, 0]);
    }
    segment(&mut jpeg, 0xcb, &frame);
    let dac: Vec<_> = options
        .dac
        .iter()
        .enumerate()
        .flat_map(|(td, &(l, u))| [td as u8, (u << 4) | l])
        .collect();
    segment(&mut jpeg, 0xcc, &dac);
    if options.restart != 0 {
        segment(&mut jpeg, 0xdd, &options.restart.to_be_bytes());
    }

    let width = usize::from(options.width);
    let pixels = usize::from(options.height) * width;
    let interval = if options.restart == 0 {
        pixels
    } else {
        usize::from(options.restart)
    };
    let scan_size = if options.separate { 1 } else { planes.len() };
    let indices: Vec<_> = (0..planes.len()).collect();
    for components in indices.chunks(scan_size) {
        let mut scan = vec![components.len() as u8];
        for &c in components {
            scan.extend([c as u8 + 1, options.td[c] << 4]);
        }
        scan.extend([options.predictor, 0, options.pt]);
        segment(&mut jpeg, 0xda, &scan);
        for first in (0..pixels).step_by(interval) {
            if first != 0 {
                jpeg.extend([0xff, 0xd0 + ((first / interval - 1) % 8) as u8]);
            }
            let mut qm = Qm::new();
            let mut contexts = std::array::from_fn::<_, 4, _>(|_| Contexts::new());
            let mut above = vec![vec![0; width]; planes.len()];
            let mut left = [0; 4];
            for m in first..(first + interval).min(pixels) {
                let x = m % width;
                for &c in components {
                    let diff = difference(options, &planes[c], m, first);
                    let td = usize::from(options.td[c]);
                    contexts[td].write(
                        &mut qm,
                        diff,
                        if x == 0 { 0 } else { left[c] },
                        above[c][x],
                        options.dac[td],
                    );
                    above[c][x] = diff;
                    left[c] = diff;
                }
            }
            qm.finish(&mut jpeg);
        }
    }
    jpeg.extend([0xff, 0xd9]);
    jpeg
}

fn entropy_start(jpeg: &[u8]) -> usize {
    let mut i = 2;
    while jpeg[i + 1] != 0xda {
        i += 2 + usize::from(u16::from_be_bytes([jpeg[i + 2], jpeg[i + 3]]));
    }
    i + 2 + usize::from(u16::from_be_bytes([jpeg[i + 2], jpeg[i + 3]]))
}

fn check_libjpeg(mut check: impl FnMut(&Options, &[Vec<u16>], &str)) {
    for (stem, suffix, precision) in [("g8", "pgm", 8), ("g16", "pgm", 16), ("rgb8", "ppm", 8)] {
        let source = reference(&format!("sof11-{stem}.{suffix}"));
        let channels = usize::from(source.components);
        let planes: Vec<Vec<_>> = (0..channels)
            .map(|c| {
                source
                    .samples
                    .iter()
                    .copied()
                    .skip(c)
                    .step_by(channels)
                    .collect()
            })
            .collect();
        let mut options = Options {
            width: source.width as u16,
            height: source.height as u16,
            precision,
            ..Options::default()
        };
        for predictor in 1..=7 {
            options.predictor = predictor;
            check(&options, &planes, &format!("sof11-{stem}-p{predictor}.jpg"));
        }
        if stem == "g8" {
            options.predictor = 2;
            options.restart = 3 * options.width;
            check(&options, &planes, "sof11-g8-p2-r3.jpg");
        }
    }
}

#[test]
fn adr0085_i2_libjpeg_samples() {
    check_libjpeg(|_, planes, path| {
        let actual = lossless_samples(&fixture(path)).unwrap_or_else(|e| panic!("{path}: {e:?}"));
        assert_eq!(actual, planes, "{path}");
    });
}

#[test]
fn adr0085_i6_libjpeg_entropy() {
    check_libjpeg(|options, planes, path| {
        let expected = fixture(path);
        let actual = encode(options, planes);
        let expected = &expected[entropy_start(&expected)..expected.len() - 2];
        let actual = &actual[entropy_start(&actual)..actual.len() - 2];
        if actual != expected {
            let offset = actual
                .iter()
                .zip(expected)
                .position(|(a, b)| a != b)
                .unwrap_or(actual.len().min(expected.len()));
            panic!(
                "{path}: entropy differs at {offset}: actual {:?} ({} bytes), expected {:?} ({} bytes)",
                actual.get(offset),
                actual.len(),
                expected.get(offset),
                expected.len()
            );
        }
    });
}

#[test]
fn adr0085_i1_round_trips() {
    let check = |options: Options, planes: Vec<Vec<u16>>| {
        let jpeg = encode(&options, &planes);
        let expected: Vec<Vec<_>> = planes
            .iter()
            .map(|p| p.iter().map(|&v| (v >> options.pt) << options.pt).collect())
            .collect();
        assert_eq!(lossless_samples(&jpeg).unwrap(), expected);
    };
    for (precision, sample) in [(2, 3), (16, 0), (16, 65535)] {
        check(
            Options {
                width: 1,
                height: 1,
                precision,
                ..Options::default()
            },
            vec![vec![sample]],
        );
    }
    let generate = |precision: u8| {
        (0..37 * 29)
            .map(|i| ((i * i * 17 + i * 43) % (1 << precision)) as u16)
            .collect::<Vec<_>>()
    };
    for predictor in 1..=7 {
        check(
            Options {
                predictor,
                ..Options::default()
            },
            vec![generate(8)],
        );
    }
    for pt in [0, 1, 11] {
        check(
            Options {
                precision: 12,
                pt,
                ..Options::default()
            },
            vec![generate(12)],
        );
    }
    for separate in [false, true] {
        for td in [[0; 4], [0, 1, 2, 3]] {
            check(
                Options {
                    separate,
                    td,
                    ..Options::default()
                },
                vec![
                    generate(8),
                    generate(8).into_iter().rev().collect(),
                    vec![17; 37 * 29],
                ],
            );
        }
    }
    for precision in 2..=16 {
        check(
            Options {
                width: 2,
                height: 2,
                precision,
                predictor: 7,
                td: [0, 1, 2, 3],
                ..Options::default()
            },
            vec![vec![0, 1, 2, 3]; 4],
        );
    }
    for dac in [(0, 0), (0, 1), (2, 3), (15, 15)] {
        check(
            Options {
                dac: [dac; 4],
                ..Options::default()
            },
            vec![generate(8)],
        );
    }
    // At predictor 1 the first row has differences 8, 2, 3, 9; the
    // next row encodes nontrivial magnitudes under both 8 and 9.
    check(
        Options {
            width: 4,
            height: 2,
            dac: [(2, 3); 4],
            ..Options::default()
        },
        vec![vec![136, 138, 141, 150, 143, 147, 154, 164]],
    );
    let mut value = 32768_u16;
    let plane = [1, -1, 2, -2, 3, -3, 32767, -32767, -32768].map(|d| {
        value = value.wrapping_add_signed(d);
        value
    });
    check(
        Options {
            width: plane.len() as u16,
            height: 1,
            precision: 16,
            ..Options::default()
        },
        vec![plane.to_vec()],
    );
    for restart in [37, 74, 37 * 29] {
        check(
            Options {
                restart,
                predictor: 6,
                ..Options::default()
            },
            vec![generate(8)],
        );
    }
}

#[test]
fn adr0085_i4_rejects_unsupported_sampling_and_restart() {
    let options = Options {
        width: 4,
        height: 2,
        restart: 3,
        ..Options::default()
    };
    let mut jpeg = encode(&options, &[vec![128; 8]]);
    assert_eq!(
        lossless_samples(&jpeg).unwrap_err().message(),
        "unsupported JPEG lossless restart interval that is not a number of rows"
    );
    jpeg[13] = 0x21; // Sampling factors of the first SOF11 component.
    assert_eq!(
        lossless_samples(&jpeg).unwrap_err().message(),
        "unsupported JPEG lossless frame with sampling factors over 1"
    );
}

#[test]
fn adr0085_i5_rejects_out_of_range_magnitude() {
    let options = Options {
        width: 1,
        height: 1,
        precision: 16,
        ..Options::default()
    };
    let mut jpeg = encode(&options, &[vec![0]]);
    jpeg.truncate(entropy_start(&jpeg));
    let mut qm = Qm::new();
    // A nonzero negative difference, then an unterminated category.
    for _ in 0..18 {
        qm.bit(&mut 0, true);
    }
    qm.finish(&mut jpeg);
    jpeg.extend([0xff, 0xd9]);
    assert_eq!(
        lossless_samples(&jpeg).unwrap_err().message(),
        "corrupt JPEG data: magnitude of an arithmetic-coded value over 2^15"
    );
}

#[test]
fn adr0085_i5_truncated_entropy_returns_a_result() {
    let mut jpeg = fixture("sof11-g16-p4.jpg");
    jpeg.remove(jpeg.len() - 3);
    match lossless_samples(&jpeg) {
        Ok(planes) => assert_eq!(planes[0].len(), 37 * 29),
        Err(e) => assert!(!e.message().is_empty()),
    }
}

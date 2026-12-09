//! The decoder against encoders of T.4 and T.6 written here, and against
//! the strips libtiff wrote (docs/adr/0069).

use super::*;

/// A row of pixels, `true` for black.
pub(crate) type Row = Vec<bool>;

/// Bits, the first one the most significant of the first byte.
#[derive(Default)]
struct Writer(Vec<bool>);

impl Writer {
    fn put(&mut self, len: u8, code: u16) {
        (0..len)
            .rev()
            .for_each(|i| self.0.push((code >> i) & 1 == 1));
    }

    fn bits(&mut self, bits: &str) {
        bits.bytes().for_each(|b| self.0.push(b == b'1'));
    }

    fn align(&mut self) {
        while !self.0.len().is_multiple_of(8) {
            self.0.push(false);
        }
    }

    fn eol(&mut self, align: bool) {
        if align {
            // Fill so that the EOL ends on a byte.
            while !(self.0.len() + 12).is_multiple_of(8) {
                self.0.push(false);
            }
        }
        self.put(12, 1);
    }

    fn bytes(&self) -> Vec<u8> {
        self.0
            .chunks(8)
            .map(|c| {
                c.iter()
                    .enumerate()
                    .fold(0u8, |b, (i, &bit)| b | (u8::from(bit) << (7 - i)))
            })
            .collect()
    }
}

fn code_of(black: bool, run: usize) -> RunCode {
    let table = if black { BLACK } else { WHITE };
    *table
        .iter()
        .chain(EXTENDED)
        .find(|c| usize::from(c.0) == run)
        .unwrap_or_else(|| panic!("no code of {run}"))
}

/// The codes of a run: make-ups of 2560, one make-up below it, and the
/// terminating code.
fn put_run(w: &mut Writer, black: bool, mut run: usize) {
    while run >= 2560 {
        let c = code_of(black, 2560);
        w.put(c.1, c.2);
        run -= 2560;
    }
    if run >= 64 {
        let c = code_of(black, run / 64 * 64);
        w.put(c.1, c.2);
    }
    let c = code_of(black, run % 64);
    w.put(c.1, c.2);
}

/// The columns where the colour changes, from white at the left.
fn changes(row: &[bool]) -> Vec<usize> {
    (0..row.len())
        .filter(|&x| row[x] != if x == 0 { false } else { row[x - 1] })
        .collect()
}

fn mh_row(w: &mut Writer, row: &[bool]) {
    let bounds: Vec<usize> = [0]
        .into_iter()
        .chain(changes(row))
        .chain([row.len()])
        .collect();
    bounds
        .windows(2)
        .enumerate()
        .for_each(|(i, b)| put_run(w, i % 2 == 1, b[1] - b[0]));
}

/// One row of T.4 2D and T.6 (T.4 4.2.1.3).
fn two_d_row(w: &mut Writer, reference: &[bool], row: &[bool]) {
    let columns = row.len() as isize;
    let cur: Vec<isize> = changes(row).into_iter().map(|c| c as isize).collect();
    let refs: Vec<isize> = changes(reference).into_iter().map(|c| c as isize).collect();
    let mut a0: isize = -1;
    let mut black = false;
    // The changing element of `list` after `a0` whose new colour is not
    // the colour of `a0`.
    let next = |list: &[isize], a0: isize, black: bool| -> (isize, isize) {
        let i = (0..list.len())
            .find(|&i| list[i] > a0 && (i % 2 == 1) == black)
            .unwrap_or(list.len());
        (
            list.get(i).copied().unwrap_or(columns),
            list.get(i + 1).copied().unwrap_or(columns),
        )
    };
    while a0 < columns {
        let a1 = cur.iter().copied().find(|&c| c > a0).unwrap_or(columns);
        let a2 = cur.iter().copied().find(|&c| c > a1).unwrap_or(columns);
        let (b1, b2) = next(&refs, a0, black);
        if b2 < a1 {
            w.bits("0001");
            a0 = b2;
        } else if (a1 - b1).abs() <= 3 {
            w.bits(match a1 - b1 {
                0 => "1",
                1 => "011",
                2 => "000011",
                3 => "0000011",
                -1 => "010",
                -2 => "000010",
                _ => "0000010",
            });
            a0 = a1;
            black = !black;
        } else {
            w.bits("001");
            put_run(w, black, (a1 - a0.max(0)) as usize);
            put_run(w, !black, (a2 - a1) as usize);
            a0 = a2;
        }
    }
}

/// T.6: the rows, each on a byte if `align`, and an EOFB if `eofb`.
pub(crate) fn g4(rows: &[Row], align: bool, eofb: bool) -> Vec<u8> {
    let mut w = Writer::default();
    let white = vec![false; rows.first().map_or(0, Vec::len)];
    rows.iter().enumerate().for_each(|(i, row)| {
        if align {
            w.align();
        }
        two_d_row(&mut w, if i == 0 { &white } else { &rows[i - 1] }, row);
    });
    if eofb {
        w.put(12, 1);
        w.put(12, 1);
    }
    w.bytes()
}

/// The ways of writing T.4.
#[derive(Clone, Copy, Default)]
struct G3 {
    /// 0 for MH, else every `k`-th row one-dimensional.
    k: usize,
    eol: bool,
    align: bool,
    rtc: bool,
}

/// T.4: the rows, with the rows of `damaged` replaced by bits that are
/// no code.
fn g3(rows: &[Row], options: G3, damaged: &[usize]) -> Vec<u8> {
    let mut w = Writer::default();
    rows.iter().enumerate().for_each(|(i, row)| {
        if options.eol {
            w.eol(options.align);
        } else if options.align {
            w.align();
        }
        let one_d = options.k == 0 || i % options.k == 0;
        if options.k > 0 {
            w.bits(if one_d { "1" } else { "0" });
        }
        if damaged.contains(&i) {
            w.bits("00000000101");
        } else if one_d {
            mh_row(&mut w, row);
        } else {
            two_d_row(&mut w, &rows[i - 1], row);
        }
    });
    if options.rtc {
        (0..6).for_each(|_| {
            w.put(12, 1);
            if options.k > 0 {
                w.bits("1");
            }
        });
    }
    w.bytes()
}

/// The rows packed as the decoder writes them.
fn pack(rows: &[Row], columns: usize, black_is_1: bool) -> Vec<u8> {
    rows.iter()
        .flat_map(|row| {
            (0..columns.div_ceil(8)).map(move |b| {
                (0..8).fold(0u8, |byte, i| {
                    let x = b * 8 + i;
                    let black = x < columns && row[x];
                    byte | (u8::from(black == black_is_1) << (7 - i))
                })
            })
        })
        .collect()
}

struct Random(u64);

impl Random {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn below(&mut self, n: u64) -> usize {
        (self.next() % n) as usize
    }
}

/// An image of runs of every length, noise, and rows that differ a
/// little from the row above.
fn image(random: &mut Random, columns: usize, height: usize) -> Vec<Row> {
    let mut rows: Vec<Row> = Vec::new();
    (0..height).for_each(|y| {
        let row = match random.below(4) {
            0 => (0..columns).map(|_| random.below(2) == 1).collect(),
            1 if y > 0 => {
                let mut row = rows[y - 1].clone();
                (0..random.below(4)).for_each(|_| {
                    let x = random.below(columns as u64);
                    row[x] = !row[x];
                });
                row
            }
            _ => {
                let mut row = Vec::new();
                let mut black = random.below(2) == 1;
                while row.len() < columns {
                    let run = match random.below(5) {
                        0 => random.below(4),
                        1 => random.below(70),
                        2 => random.below(3000),
                        _ => random.below(20),
                    };
                    row.extend(std::iter::repeat_n(black, run));
                    black = !black;
                }
                row.truncate(columns);
                row
            }
        };
        rows.push(row);
    });
    rows
}

fn params(k: i64, columns: usize) -> Params {
    Params {
        k,
        columns,
        black_is_1: true,
        ..Params::default()
    }
}

const LIMIT: usize = 1 << 26;

fn sizes() -> Vec<(usize, usize)> {
    let mut random = Random(0x0069);
    [(1, 1), (1, 7), (8, 1), (1728, 3), (2561, 4), (3000, 5)]
        .into_iter()
        .chain((0..40).map(|_| (1 + random.below(300), 1 + random.below(30))))
        .collect()
}

#[test]
fn adr0069_i1_one_white_pixel_in_g4() {
    let rows = vec![vec![false]];
    let data = g4(&rows, false, true);
    let out = decode(&data, &params(-1, 1), Some(1), LIMIT).unwrap();
    assert_eq!(out, pack(&rows, 1, true));
    assert_eq!(out, [0]);
}

#[test]
fn adr0069_i1_a_black_page_of_1728_columns_in_g4() {
    let rows = vec![vec![true; 1728]; 3];
    let data = g4(&rows, false, true);
    let mut p = params(-1, 1728);
    p.black_is_1 = false;
    let out = decode(&data, &p, Some(3), LIMIT).unwrap();
    assert_eq!(out, vec![0; 216 * 3]);
}

#[test]
fn adr0069_a1_i1_g4_round_trips_random_images() {
    let mut random = Random(0x6901);
    sizes().into_iter().for_each(|(columns, height)| {
        let rows = image(&mut random, columns, height);
        let data = g4(&rows, false, true);
        let out = decode(&data, &params(-1, columns), Some(height), LIMIT);
        assert_eq!(
            out.unwrap(),
            pack(&rows, columns, true),
            "{columns}×{height}"
        );
    });
}

#[test]
fn adr0069_a1_i1_mmr_is_g4_with_black_as_1() {
    let mut random = Random(0x6902);
    sizes().into_iter().for_each(|(columns, height)| {
        let rows = image(&mut random, columns, height);
        let data = g4(&rows, false, true);
        let (out, read) = decode_mmr(&data, columns, height, LIMIT).unwrap();
        assert_eq!(out, pack(&rows, columns, true), "{columns}×{height}");
        assert_eq!(read, data.len(), "{columns}×{height}");
        let bare = g4(&rows, false, false);
        let (out, read) = decode_mmr(&bare, columns, height, LIMIT).unwrap();
        assert_eq!(out, pack(&rows, columns, true));
        assert_eq!(read, bare.len());
    });
}

#[test]
fn adr0069_a1_i2_mh_mr_and_g4_give_the_same_samples() {
    let mut random = Random(0x6903);
    sizes().into_iter().for_each(|(columns, height)| {
        let rows = image(&mut random, columns, height);
        let expected = pack(&rows, columns, true);
        let ways: Vec<(&str, Params, Vec<u8>)> = vec![
            ("G4", params(-1, columns), g4(&rows, false, true)),
            (
                "G4 aligned",
                Params {
                    encoded_byte_align: true,
                    ..params(-1, columns)
                },
                g4(&rows, true, true),
            ),
            ("MH", params(0, columns), g3(&rows, G3::default(), &[])),
            (
                "MH with EOL and RTC",
                Params {
                    end_of_line: true,
                    ..params(0, columns)
                },
                g3(
                    &rows,
                    G3 {
                        eol: true,
                        rtc: true,
                        ..G3::default()
                    },
                    &[],
                ),
            ),
            (
                "MH aligned",
                Params {
                    encoded_byte_align: true,
                    ..params(0, columns)
                },
                g3(
                    &rows,
                    G3 {
                        align: true,
                        ..G3::default()
                    },
                    &[],
                ),
            ),
            (
                "MH aligned with EOL",
                Params {
                    encoded_byte_align: true,
                    end_of_line: true,
                    ..params(0, columns)
                },
                g3(
                    &rows,
                    G3 {
                        align: true,
                        eol: true,
                        ..G3::default()
                    },
                    &[],
                ),
            ),
            (
                "MR K 2",
                Params {
                    end_of_line: true,
                    ..params(2, columns)
                },
                g3(
                    &rows,
                    G3 {
                        k: 2,
                        eol: true,
                        rtc: true,
                        ..G3::default()
                    },
                    &[],
                ),
            ),
            (
                "MR K 4 without EOL",
                params(4, columns),
                g3(
                    &rows,
                    G3 {
                        k: 4,
                        ..G3::default()
                    },
                    &[],
                ),
            ),
        ];
        ways.into_iter().for_each(|(name, p, data)| {
            let out = decode(&data, &p, Some(height), LIMIT);
            assert_eq!(out.unwrap(), expected, "{name} {columns}×{height}");
        });
    });
}

#[test]
fn adr0069_i3_black_is_1_inverts_the_samples() {
    let mut random = Random(0x6904);
    sizes().into_iter().for_each(|(columns, height)| {
        let rows = image(&mut random, columns, height);
        [
            (-1, g4(&rows, false, true)),
            (0, g3(&rows, G3::default(), &[])),
        ]
        .into_iter()
        .for_each(|(k, data)| {
            let one = decode(&data, &params(k, columns), Some(height), LIMIT).unwrap();
            let zero = Params {
                black_is_1: false,
                ..params(k, columns)
            };
            let zero = decode(&data, &zero, Some(height), LIMIT).unwrap();
            assert_eq!(one.iter().map(|b| !b).collect::<Vec<_>>(), zero);
        });
    });
}

#[test]
fn adr0069_i4_output_past_the_limit_stops_before_it_is_allocated() {
    let columns = MAX_COLUMNS;
    let p = Params {
        rows: 1 << 20,
        ..params(-1, columns)
    };
    // Rows × 8192 bytes is past the limit; nothing of it is allocated.
    let error = decode(&[0xff; 16], &p, None, LIMIT).unwrap_err();
    assert_eq!(error, flate::too_large(LIMIT));
    let error = decode(&[0xff; 16], &params(-1, columns), Some(1 << 20), LIMIT).unwrap_err();
    assert_eq!(error, flate::too_large(LIMIT));
    // Without a count of rows, the rows stop at the limit: each bit is a
    // white row of V0.
    let row = columns / 8;
    let white = decode(&[0xff], &params(-1, columns), None, 8 * row).unwrap();
    assert_eq!(white, vec![0; 8 * row]);
    let error = decode(&[0xff, 0x80], &params(-1, columns), None, 8 * row).unwrap_err();
    assert_eq!(error, flate::too_large(8 * row));
}

#[test]
fn adr0069_i6_rows_cut_by_height_and_end_of_block_false() {
    let mut random = Random(0x6906);
    let rows = image(&mut random, 37, 20);
    let data = g4(&rows, false, false);
    let p = Params {
        rows: 10,
        end_of_block: false,
        ..params(-1, 37)
    };
    let out = decode(&data, &p, Some(20), LIMIT).unwrap();
    let mut expected = pack(&rows[..10], 37, true);
    expected.extend(vec![0; 5 * 10]);
    assert_eq!(out, expected);
    // Rows above Height: Height rows.
    let p = Params {
        rows: 30,
        ..params(-1, 37)
    };
    let out = decode(&g4(&rows, false, true), &p, Some(12), LIMIT).unwrap();
    assert_eq!(out, pack(&rows[..12], 37, true));
}

#[test]
fn adr0069_i6_rows_the_data_lacks_are_white() {
    let mut random = Random(0x6907);
    let rows = image(&mut random, 50, 5);
    let blank = vec![vec![false; 50]; 15];
    let full = [rows.clone(), blank].concat();
    let expected = pack(&full, 50, true);
    [
        (params(-1, 50), g4(&rows, false, true)),
        (params(-1, 50), g4(&rows, false, false)),
        (params(0, 50), g3(&rows, G3::default(), &[])),
        (
            Params {
                end_of_line: true,
                ..params(2, 50)
            },
            g3(
                &rows,
                G3 {
                    k: 2,
                    eol: true,
                    rtc: true,
                    ..G3::default()
                },
                &[],
            ),
        ),
    ]
    .into_iter()
    .for_each(|(p, data)| {
        assert_eq!(decode(&data, &p, Some(20), LIMIT).unwrap(), expected);
        let mut white = p;
        white.black_is_1 = false;
        let out = decode(&data, &white, Some(20), LIMIT).unwrap();
        assert!(out[5 * 7..].iter().all(|&b| b == 0xff));
    });
    // Without a height, the rows of the data.
    let out = decode(&g4(&rows, false, true), &params(-1, 50), None, LIMIT).unwrap();
    assert_eq!(out, pack(&rows, 50, true));
}

fn damaged(k: usize, eol: bool, rows: &[Row], bad: &[usize], tolerated: usize) -> Result<Vec<u8>> {
    let data = g3(
        rows,
        G3 {
            k,
            eol,
            ..G3::default()
        },
        bad,
    );
    let p = Params {
        end_of_line: eol,
        damaged_rows_before_error: tolerated,
        ..params(k as i64, rows[0].len())
    };
    decode(&data, &p, Some(rows.len()), LIMIT)
}

#[test]
fn adr0069_i7_a_damaged_row_is_a_copy_of_the_row_above() {
    let mut random = Random(0x6908);
    let rows = image(&mut random, 61, 8);
    let out = damaged(0, true, &rows, &[3], 1).unwrap();
    let mut expected = rows.clone();
    expected[3] = rows[2].clone();
    assert_eq!(out, pack(&expected, 61, true));
    // The first row damaged is white.
    let out = damaged(0, true, &rows, &[0], 1).unwrap();
    let mut expected = rows.clone();
    expected[0] = vec![false; 61];
    assert_eq!(out, pack(&expected, 61, true));
    // MR: the rows after a damaged row refer to its copy.
    let mut mr = rows.clone();
    mr[4] = mr[3].clone();
    let options = G3 {
        k: 4,
        eol: true,
        ..G3::default()
    };
    let p = Params {
        end_of_line: true,
        damaged_rows_before_error: 1,
        ..params(4, 61)
    };
    let out = decode(&g3(&mr, options, &[4]), &p, Some(8), LIMIT).unwrap();
    assert_eq!(out, pack(&mr, 61, true));
}

#[test]
fn adr0069_i7_damaged_rows_past_the_count_are_an_error() {
    let mut random = Random(0x6909);
    let rows = image(&mut random, 61, 8);
    let error = damaged(0, true, &rows, &[2, 5], 1).unwrap_err();
    assert_eq!(error.message(), "corrupt CCITT data at row 6");
    let error = damaged(0, true, &rows, &[2], 0).unwrap_err();
    assert_eq!(error.message(), "corrupt CCITT data at row 3");
    assert!(damaged(0, true, &rows, &[2, 5], 2).is_ok());
    // Without EOL, nothing is tolerated.
    let error = damaged(0, false, &rows, &[2], 5).unwrap_err();
    assert_eq!(error.message(), "corrupt CCITT data at row 3");
}

#[test]
fn adr0069_i7_damaged_g4_is_an_error() {
    let mut random = Random(0x690a);
    let rows = image(&mut random, 40, 6);
    let mut w = Writer::default();
    let white = vec![false; 40];
    (0..3).for_each(|i| two_d_row(&mut w, if i == 0 { &white } else { &rows[i - 1] }, &rows[i]));
    w.bits("00000001011111111");
    let p = Params {
        end_of_line: true,
        damaged_rows_before_error: 10,
        ..params(-1, 40)
    };
    let error = decode(&w.bytes(), &p, Some(6), LIMIT).unwrap_err();
    assert_eq!(error.message(), "corrupt CCITT data at row 4");
}

#[test]
fn adr0069_i8_the_uncompressed_mode_is_an_error() {
    let rows = [vec![false; 16]];
    let mut w = Writer::default();
    two_d_row(&mut w, &rows[0], &rows[0]);
    w.bits("0000001111");
    w.bits("1111111111");
    let p = Params {
        end_of_line: true,
        damaged_rows_before_error: 10,
        ..params(-1, 16)
    };
    let error = decode(&w.bytes(), &p, Some(4), LIMIT).unwrap_err();
    assert_eq!(error.message(), "unsupported CCITT uncompressed mode");
    let mut w = Writer::default();
    w.eol(false);
    w.bits("000000001111");
    w.bits("1111111111");
    let p = Params {
        end_of_line: true,
        damaged_rows_before_error: 10,
        ..params(0, 16)
    };
    let error = decode(&w.bytes(), &p, Some(4), LIMIT).unwrap_err();
    assert_eq!(error.message(), "unsupported CCITT uncompressed mode");
}

#[test]
fn adr0069_i1_the_codes_are_a_prefix_code() {
    [WHITE, BLACK].into_iter().for_each(|table| {
        let codes: Vec<RunCode> = table.iter().chain(EXTENDED).copied().collect();
        codes.iter().enumerate().for_each(|(i, a)| {
            codes.iter().skip(i + 1).for_each(|b| {
                let (short, long) = if a.1 <= b.1 { (a, b) } else { (b, a) };
                assert_ne!(long.2 >> (long.1 - short.1), short.2, "{a:?} {b:?}");
            });
        });
    });
}

/// The width, height and rows of a binary PBM.
fn pbm(bytes: &[u8]) -> (usize, usize, &[u8]) {
    let text = String::from_utf8_lossy(&bytes[..16]);
    let fields: Vec<&str> = text.split_ascii_whitespace().take(3).collect();
    assert_eq!(fields[0], "P4");
    let header = fields.iter().map(|f| f.len() + 1).sum::<usize>();
    (
        fields[1].parse().unwrap(),
        fields[2].parse().unwrap(),
        &bytes[header..],
    )
}

#[test]
fn adr0069_a2_the_strips_of_libtiff_decode_to_the_image() {
    let images: [(&str, &[u8]); 2] = [
        (
            "noise",
            include_bytes!("../../tests/fixtures/ccitt/noise.pbm"),
        ),
        (
            "runs",
            include_bytes!("../../tests/fixtures/ccitt/runs.pbm"),
        ),
    ];
    let strips: [(&str, &str, &[u8]); 8] = [
        (
            "noise",
            "g3-1d",
            include_bytes!("../../tests/fixtures/ccitt/noise-g3-1d.fax"),
        ),
        (
            "noise",
            "g3-2d",
            include_bytes!("../../tests/fixtures/ccitt/noise-g3-2d.fax"),
        ),
        (
            "noise",
            "g3-1d-fill",
            include_bytes!("../../tests/fixtures/ccitt/noise-g3-1d-fill.fax"),
        ),
        (
            "noise",
            "g4",
            include_bytes!("../../tests/fixtures/ccitt/noise-g4.fax"),
        ),
        (
            "runs",
            "g3-1d",
            include_bytes!("../../tests/fixtures/ccitt/runs-g3-1d.fax"),
        ),
        (
            "runs",
            "g3-2d",
            include_bytes!("../../tests/fixtures/ccitt/runs-g3-2d.fax"),
        ),
        (
            "runs",
            "g3-1d-fill",
            include_bytes!("../../tests/fixtures/ccitt/runs-g3-1d-fill.fax"),
        ),
        (
            "runs",
            "g4",
            include_bytes!("../../tests/fixtures/ccitt/runs-g4.fax"),
        ),
    ];
    strips.into_iter().for_each(|(image, mode, data)| {
        let (_, bytes) = images.iter().find(|(n, _)| *n == image).unwrap();
        let (columns, height, samples) = pbm(bytes);
        let p = Params {
            k: match mode {
                "g4" => -1,
                "g3-2d" => 4,
                _ => 0,
            },
            end_of_line: mode != "g4",
            encoded_byte_align: mode == "g3-1d-fill",
            ..params(0, columns)
        };
        let out = decode(data, &p, Some(height), LIMIT);
        assert_eq!(out.as_deref(), Ok(samples), "{image} {mode}");
    });
}

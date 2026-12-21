use super::*;
use crate::flate::inflate_zlib;
use crate::raster::Canvas;

fn lcg(n: usize, seed: u32) -> Vec<u8> {
    std::iter::successors(Some(seed), |x| {
        Some(x.wrapping_mul(1103515245).wrapping_add(12345) & 0x7fff_ffff)
    })
    .skip(1)
    .take(n)
    .map(|x| (x >> 16) as u8)
    .collect()
}

#[test]
fn crc32_of_a_known_string() {
    assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
    assert_eq!(crc32(b""), 0);
}

#[test]
fn deflate_round_trips() {
    let cases: Vec<Vec<u8>> = vec![
        vec![],
        b"a".to_vec(),
        b"abcabcabcabc".to_vec(),
        vec![0; 100_000],
        lcg(70_000, 5),
        // a match of distance 32768 and length 258: a random block repeated
        [lcg(32768, 9), lcg(32768, 9)[..1000].to_vec()].concat(),
        // a match of length 3 at distance 1
        b"xxxx".to_vec(),
    ];
    cases.iter().for_each(|data| {
        assert_eq!(
            &inflate_zlib(&zlib(data), 1 << 26).unwrap(),
            data,
            "{}",
            data.len()
        )
    });
}

#[test]
fn deflate_finds_the_longest_and_farthest_matches() {
    let data = [lcg(32768, 9), lcg(32768, 9)[..1000].to_vec()].concat();
    // the repeated kilobyte at distance 32768 costs a few matches, not a thousand literals
    assert!(zlib(&data).len() < zlib(&lcg(32768, 9)).len() + 40);
    assert!(zlib(&vec![7; 100_000]).len() < 1000);
    // the zlib header of the fastest level and no dictionary
    assert_eq!(&zlib(b"x")[..2], &[0x78, 0x01]);
}

#[test]
fn filters_are_chosen_by_the_smallest_sum() {
    // row 0 is flat: None and Up both sum to 0 for zeros, None wins the tie
    // row 1 increases by 1 each byte: Sub gives 1s; row 2 equals row 1: Up gives 0s
    let width = 4;
    let row0 = vec![0u8; width * 3];
    let row1: Vec<u8> = (0..width * 3).map(|i| (i * 10) as u8).collect();
    let rows = [row0.clone(), row1.clone(), row1.clone()];
    let types: Vec<u8> = rows
        .iter()
        .enumerate()
        .map(|(y, row)| {
            choose_filter(
                row,
                if y == 0 {
                    None
                } else {
                    Some(rows[y - 1].as_slice())
                },
            )
            .0
        })
        .collect();
    assert_eq!(types, vec![0, 1, 2]);
}

#[test]
fn paeth_predictor() {
    assert_eq!(paeth(10, 20, 15), 15);
    assert_eq!(paeth(10, 10, 10), 10);
    assert_eq!(paeth(0, 255, 255), 0);
    assert_eq!(paeth(255, 0, 255), 0);
}

/// Reads the chunks of a PNG, checking the signature and each CRC.
fn chunks(png: &[u8]) -> Vec<(String, Vec<u8>)> {
    assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
    let mut out = Vec::new();
    let mut i = 8;
    while i < png.len() {
        let len = u32::from_be_bytes(png[i..i + 4].try_into().unwrap()) as usize;
        let kind = &png[i + 4..i + 8];
        let data = &png[i + 8..i + 8 + len];
        let crc = u32::from_be_bytes(png[i + 8 + len..i + 12 + len].try_into().unwrap());
        assert_eq!(crc, crc32(&[kind, data].concat()));
        out.push((String::from_utf8(kind.to_vec()).unwrap(), data.to_vec()));
        i += 12 + len;
    }
    out
}

/// Undoes the filters of the rows.
fn unfilter(raw: &[u8], width: usize, height: usize) -> Vec<u8> {
    let stride = width * 3;
    let mut out: Vec<u8> = Vec::with_capacity(stride * height);
    (0..height).for_each(|y| {
        let line = &raw[y * (stride + 1)..(y + 1) * (stride + 1)];
        let kind = line[0];
        (0..stride).for_each(|x| {
            let a = if x >= 3 { out[y * stride + x - 3] } else { 0 };
            let b = if y > 0 { out[(y - 1) * stride + x] } else { 0 };
            let c = if x >= 3 && y > 0 {
                out[(y - 1) * stride + x - 3]
            } else {
                0
            };
            let predicted = match kind {
                0 => 0,
                1 => a,
                2 => b,
                3 => ((u16::from(a) + u16::from(b)) / 2) as u8,
                4 => paeth(a, b, c),
                _ => panic!("filter {kind}"),
            };
            out.push(line[1 + x].wrapping_add(predicted));
        });
    });
    out
}

fn canvas(width: usize, height: usize, pixels: Vec<u8>) -> Canvas {
    Canvas {
        width,
        height,
        pixels,
    }
}

#[test]
fn png_files_hold_the_pixels() {
    let images = [
        canvas(3, 2, vec![255; 18]),
        canvas(
            4,
            3,
            (0..36)
                .map(|i| if (i / 12) % 2 == 0 { 0 } else { 255 })
                .collect(),
        ),
        canvas(
            4,
            3,
            (0..36)
                .map(|i| if (i / 3) % 2 == 0 { 10 } else { 200 })
                .collect(),
        ),
        canvas(17, 13, lcg(17 * 13 * 3, 3)),
    ];
    images.iter().for_each(|c| {
        let png = encode_png(c);
        let parts = chunks(&png);
        assert_eq!(
            parts.iter().map(|(k, _)| k.as_str()).collect::<Vec<_>>(),
            vec!["IHDR", "IDAT", "IEND"]
        );
        let ihdr = &parts[0].1;
        assert_eq!(
            u32::from_be_bytes(ihdr[0..4].try_into().unwrap()) as usize,
            c.width
        );
        assert_eq!(
            u32::from_be_bytes(ihdr[4..8].try_into().unwrap()) as usize,
            c.height
        );
        assert_eq!(&ihdr[8..], &[8, 2, 0, 0, 0]);
        let raw = inflate_zlib(&parts[1].1, 1 << 26).unwrap();
        assert_eq!(unfilter(&raw, c.width, c.height), c.pixels);
        assert!(parts[2].1.is_empty());
    });
}

#[test]
fn ppm_files_hold_the_pixels() {
    let c = canvas(2, 1, vec![1, 2, 3, 4, 5, 6]);
    assert_eq!(
        encode_ppm(&c),
        b"P6\n2 1\n255\n\x01\x02\x03\x04\x05\x06".to_vec()
    );
}

/// A writer that keeps each write as its own chunk.
struct Chunks(Vec<Vec<u8>>);

impl std::io::Write for Chunks {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0.push(buf.to_vec());
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[test]
fn ppm_headers_of_every_size() {
    // docs/adr/0019: the header is the same text as before, written at
    // once; the pixels follow it as they are.
    [
        (1, 1),
        (1, 10),
        (10, 1),
        (10, 10),
        (1, 1000),
        (1000, 1),
        (1234, 5),
        (10000, 2),
        (65536, 1),
        (300, 400),
    ]
    .iter()
    .for_each(|&(w, h)| {
        let mut c = Canvas::new(w, h);
        c.pixels = lcg(w * h * 3, 7);
        let header = format!("P6\n{w} {h}\n255\n");
        let bytes = encode_ppm(&c);
        assert_eq!(bytes.len(), header.len() + w * h * 3, "{w}x{h}");
        assert_eq!(&bytes[..header.len()], header.as_bytes(), "{w}x{h}");
        assert_eq!(&bytes[header.len()..], &c.pixels[..], "{w}x{h}");
        let mut chunks = Chunks(Vec::new());
        write_ppm(&c, &mut chunks).unwrap();
        assert_eq!(chunks.0, vec![header.into_bytes(), c.pixels.clone()]);
    });
}

#[test]
fn ppm_writing_reports_the_error_of_the_writer() {
    struct Refusing;
    impl std::io::Write for Refusing {
        fn write(&mut self, _: &[u8]) -> std::io::Result<usize> {
            Err(std::io::Error::other("full"))
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let e = write_ppm(&Canvas::new(2, 2), &mut Refusing).unwrap_err();
    assert_eq!(e.to_string(), "full");
}

// --- the speed-ups that keep the bytes (docs/adr/0011)

/// The choice of filters before docs/adr/0011: every filtered row is made.
fn reference_choose_filter(row: &[u8], prev: Option<&[u8]>) -> (u8, Vec<u8>) {
    let up = |x: usize| prev.map_or(0, |p| p[x]);
    let left = |x: usize| if x >= BPP { row[x - BPP] } else { 0 };
    let up_left = |x: usize| {
        if x >= BPP {
            prev.map_or(0, |p| p[x - BPP])
        } else {
            0
        }
    };
    let filtered = |kind: u8| -> Vec<u8> {
        (0..row.len())
            .map(|x| {
                let predicted = match kind {
                    0 => 0,
                    1 => left(x),
                    2 => up(x),
                    3 => ((u16::from(left(x)) + u16::from(up(x))) / 2) as u8,
                    _ => paeth(left(x), up(x), up_left(x)),
                };
                row[x].wrapping_sub(predicted)
            })
            .collect()
    };
    let cost = |r: &[u8]| {
        r.iter()
            .map(|&b| u64::from((b as i8).unsigned_abs()))
            .sum::<u64>()
    };
    (0..4u8)
        .map(|k| (k, filtered(k)))
        .min_by_key(|(k, r)| (cost(r), *k))
        .unwrap_or((0, row.to_vec()))
}

#[test]
fn filters_are_chosen_as_before() {
    let width = 37 * 3;
    let random = lcg(width * 400, 21);
    let rows: Vec<Vec<u8>> = (0..1000)
        .map(|y| match y % 5 {
            0 => random[(y / 5 % 400) * width..(y / 5 % 400 + 1) * width].to_vec(),
            1 => vec![(y % 256) as u8; width],
            2 => (0..width)
                .map(|x| if (x + y) % 2 == 0 { 0 } else { 255 })
                .collect(),
            3 => (0..width).map(|x| (x * y % 256) as u8).collect(),
            _ => vec![255; width],
        })
        .collect();
    rows.iter().enumerate().for_each(|(y, row)| {
        let prev = if y == 0 {
            None
        } else {
            Some(rows[y - 1].as_slice())
        };
        assert_eq!(
            choose_filter(row, prev),
            reference_choose_filter(row, prev),
            "row {y}"
        );
    });
}

/// The length of a match before docs/adr/0011: one byte at a time.
fn reference_match_length(data: &[u8], candidate: usize, i: usize, max: usize) -> usize {
    data[candidate..]
        .iter()
        .zip(&data[i..i + max])
        .take_while(|(a, b)| a == b)
        .count()
}

#[test]
fn match_lengths_are_as_before() {
    for len in [0, 1, 3, 7, 8, 9, 15, 16, 17, 257, 258] {
        // a prefix of `len` equal bytes, then a different byte
        let mut data = lcg(300, 4);
        let mut second = data[..len.min(300)].to_vec();
        second.push(data.get(len).map_or(0, |b| b.wrapping_add(1)));
        second.extend(lcg(300, 5));
        let at = data.len();
        data.extend(second);
        let max = MAX_MATCH.min(data.len() - at);
        assert_eq!(
            match_length(&data, 0, at, max),
            reference_match_length(&data, 0, at, max),
            "{len}"
        );
    }
    // the maximum is a limit even when more bytes match
    let data = vec![9; 1000];
    for max in [3, 7, 8, 9, 258] {
        assert_eq!(match_length(&data, 0, 300, max), max);
    }
}

const PNG_ZLIB_GROUPS: usize = 4;

fn golden_png_paths() -> Vec<std::path::PathBuf> {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/golden");
    let mut names: Vec<_> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == "png"))
        .collect();
    names.sort();
    names
}

fn golden_png_group(part: usize, total: usize) -> Vec<std::path::PathBuf> {
    golden_png_paths()
        .into_iter()
        .enumerate()
        .filter(|(i, _)| i % total == part)
        .map(|(_, p)| p)
        .collect()
}

#[test]
fn adr0117_i1_i3_png_zlib_covers_all_goldens() {
    let all = golden_png_paths();
    assert!(!all.is_empty());
    let mut covered: Vec<_> = (0..PNG_ZLIB_GROUPS)
        .flat_map(|part| golden_png_group(part, PNG_ZLIB_GROUPS))
        .collect();
    covered.sort();
    assert_eq!(covered, all);
}

fn assert_zlib_streams_group(part: usize) {
    if part == 0 {
        let inputs: Vec<Vec<u8>> = vec![
            vec![],
            b"abcabcabcabc".to_vec(),
            vec![0; 100_000],
            lcg(70_000, 5),
            [lcg(32768, 9), lcg(32768, 9)[..1000].to_vec()].concat(),
        ];
        inputs
            .iter()
            .for_each(|d| assert_eq!(zlib(d), zlib_with(d, reference_match_length)));
    }
    // the filtered rows of the goldens of Golem's fixtures
    golden_png_group(part, PNG_ZLIB_GROUPS)
        .iter()
        .for_each(|p| {
            let c = crate::image::decode(&std::fs::read(p).unwrap()).unwrap();
            let rows: Vec<&[u8]> = c.pixels.chunks(c.width * 3).collect();
            let raw: Vec<u8> = rows
                .iter()
                .enumerate()
                .flat_map(|(y, row)| {
                    let (k, f) = choose_filter(row, if y == 0 { None } else { Some(rows[y - 1]) });
                    std::iter::once(k).chain(f)
                })
                .collect();
            assert_eq!(
                zlib(&raw),
                zlib_with(&raw, reference_match_length),
                "{}",
                p.display()
            );
        });
}

#[test]
fn zlib_streams_are_as_before_1() {
    assert_zlib_streams_group(0);
}

#[test]
fn zlib_streams_are_as_before_2() {
    assert_zlib_streams_group(1);
}

#[test]
fn zlib_streams_are_as_before_3() {
    assert_zlib_streams_group(2);
}

#[test]
fn zlib_streams_are_as_before_4() {
    assert_zlib_streams_group(3);
}

fn adr0123_boundary_inputs() -> Vec<Vec<u8>> {
    vec![
        vec![],
        vec![42],
        vec![7; 3],
        vec![7; 4],
        vec![7; 5],
        vec![7; 258],
        vec![7; 32_768],
        vec![7; 100_000],
        b"abcabcabcabc".to_vec(),
        (0..1024).map(|i| (i % 7) as u8).collect(),
        lcg(70_000, 5),
        [lcg(32_768, 9), lcg(32_768, 9)[..1000].to_vec()].concat(),
    ]
}

fn adr0123_test_canvases() -> Vec<Canvas> {
    vec![
        Canvas {
            width: 0,
            height: 0,
            pixels: vec![],
        },
        Canvas {
            width: 1,
            height: 1,
            pixels: vec![10, 20, 30],
        },
        Canvas {
            width: 64,
            height: 64,
            pixels: vec![128; 64 * 64 * 3],
        },
        Canvas {
            width: 32,
            height: 32,
            pixels: (0..32 * 32 * 3).map(|i| (i % 13) as u8).collect(),
        },
        Canvas {
            width: 32,
            height: 32,
            pixels: lcg(32 * 32 * 3, 17),
        },
    ]
}

#[test]
fn adr0123_i1_png_and_zlib_deterministic_on_boundary_inputs() {
    for input in adr0123_boundary_inputs() {
        let first = zlib(&input);
        assert_eq!(zlib(&input), first, "zlib len={}", input.len());
        assert_eq!(zlib(&input), first, "zlib len={}", input.len());
    }
    for canvas in adr0123_test_canvases() {
        let first = encode_png(&canvas);
        assert_eq!(
            encode_png(&canvas),
            first,
            "png {}x{}",
            canvas.width,
            canvas.height
        );
        assert_eq!(
            encode_png(&canvas),
            first,
            "png {}x{}",
            canvas.width,
            canvas.height
        );
    }
}

#[test]
fn adr0123_i2_zlib_and_png_match_reference_with_max_chain_4() {
    for input in adr0123_boundary_inputs() {
        assert_eq!(
            zlib(&input),
            super::reference::zlib(&input),
            "zlib len={}",
            input.len()
        );
    }
    for canvas in adr0123_test_canvases() {
        assert_eq!(
            encode_png(&canvas),
            super::reference::encode_png(&canvas),
            "png {}x{}",
            canvas.width,
            canvas.height
        );
    }
    for path in golden_png_paths() {
        let canvas = crate::image::decode(&std::fs::read(&path).unwrap()).unwrap();
        let rows: Vec<&[u8]> = canvas.pixels.chunks(canvas.width * 3).collect();
        let raw: Vec<u8> = rows
            .iter()
            .enumerate()
            .flat_map(|(y, row)| {
                let (k, f) = choose_filter(row, if y == 0 { None } else { Some(rows[y - 1]) });
                std::iter::once(k).chain(f)
            })
            .collect();
        assert_eq!(
            zlib(&raw),
            super::reference::zlib(&raw),
            "golden zlib {}",
            path.display()
        );
        assert_eq!(
            encode_png(&canvas),
            super::reference::encode_png(&canvas),
            "golden png {}",
            path.display()
        );
    }
}

#[test]
fn adr0123_i3_png_and_zlib_round_trip_valid() {
    for input in adr0123_boundary_inputs() {
        assert_eq!(
            inflate_zlib(&zlib(&input), 1 << 26).unwrap(),
            input,
            "zlib round-trip len={}",
            input.len()
        );
    }
    for canvas in adr0123_test_canvases() {
        let png = encode_png(&canvas);
        let cs = chunks(&png);
        let names: Vec<&str> = cs.iter().map(|(n, _)| n.as_str()).collect();
        assert_eq!(names, vec!["IHDR", "IDAT", "IEND"]);
        let mut expected_ihdr = Vec::with_capacity(13);
        expected_ihdr.extend((canvas.width as u32).to_be_bytes());
        expected_ihdr.extend((canvas.height as u32).to_be_bytes());
        expected_ihdr.extend([8, 2, 0, 0, 0]);
        assert_eq!(cs[0].1, expected_ihdr);
        let raw = inflate_zlib(&cs[1].1, 1 << 26).unwrap();
        assert_eq!(unfilter(&raw, canvas.width, canvas.height), canvas.pixels);
    }
}

#[test]
fn adr0126_i1_choose_filter_matches_reference_on_boundaries() {
    // 空行
    assert_eq!(
        choose_filter(&[], None),
        super::reference::choose_filter(&[], None)
    );
    assert_eq!(
        choose_filter(&[], Some(&[])),
        super::reference::choose_filter(&[], Some(&[]))
    );

    // 全ゼロ行
    for len in [1usize, 2, 3, 4, 300] {
        let zeros = vec![0u8; len];
        assert_eq!(
            choose_filter(&zeros, None),
            super::reference::choose_filter(&zeros, None),
            "zeros len={len} None"
        );
        assert_eq!(
            choose_filter(&zeros, Some(&zeros)),
            super::reference::choose_filter(&zeros, Some(&zeros)),
            "zeros len={len} Some"
        );
    }

    // 非ゼロ定数行
    for c in [1u8, 127, 128, 255] {
        for len in [1usize, 2, 3, 4, 300] {
            let row = vec![c; len];
            assert_eq!(
                choose_filter(&row, Some(&row)),
                super::reference::choose_filter(&row, Some(&row)),
                "const c={c} len={len}"
            );
        }
    }

    // 直前行と同一の任意行、先頭/末尾のみ異なる行、擬似乱数行
    for len in [1usize, 2, 3, 4, 37 * 3, 300] {
        let row = lcg(len, 101 + len as u32);
        assert_eq!(
            choose_filter(&row, Some(&row)),
            super::reference::choose_filter(&row, Some(&row)),
            "equal lcg len={len}"
        );
        let mut head_diff = row.clone();
        head_diff[0] = head_diff[0].wrapping_add(1);
        assert_eq!(
            choose_filter(&row, Some(&head_diff)),
            super::reference::choose_filter(&row, Some(&head_diff)),
            "head_diff len={len}"
        );
        let mut tail_diff = row.clone();
        *tail_diff.last_mut().unwrap() = tail_diff.last().unwrap().wrapping_add(1);
        assert_eq!(
            choose_filter(&row, Some(&tail_diff)),
            super::reference::choose_filter(&row, Some(&tail_diff)),
            "tail_diff len={len}"
        );
        let other = lcg(len, 202 + len as u32);
        assert_eq!(
            choose_filter(&row, None),
            super::reference::choose_filter(&row, None),
            "other None len={len}"
        );
        assert_eq!(
            choose_filter(&row, Some(&other)),
            super::reference::choose_filter(&row, Some(&other)),
            "other Some len={len}"
        );
    }
}

#[test]
fn adr0126_i1_choose_filter_into_resets_dirty_best_row() {
    let row = vec![10u8, 20, 30, 40, 50, 60];
    let mut best_row = vec![0xAAu8; row.len()];
    let mut cand_row = vec![0x55u8; row.len()];
    let kind = choose_filter_into::<BPP>(&row, Some(&row), &mut best_row, &mut cand_row);
    assert_eq!(kind, 2);
    assert!(
        best_row.iter().all(|&b| b == 0),
        "best_row not zeroed: {best_row:?}"
    );
}

#[test]
fn adr0126_i2_encode_png_identical_on_equal_rows_and_golden() {
    let mut canvases = vec![
        Canvas {
            width: 0,
            height: 0,
            pixels: vec![],
        },
        Canvas {
            width: 1,
            height: 1,
            pixels: vec![1, 2, 3],
        },
        Canvas {
            width: 64,
            height: 32,
            pixels: vec![255; 64 * 32 * 3],
        },
        // 横帯（連続同一行を含む）
        Canvas {
            width: 32,
            height: 16,
            pixels: (0..16)
                .flat_map(|y| {
                    let row = lcg(32 * 3, (y / 4) as u32 + 10);
                    row.into_iter()
                })
                .collect(),
        },
        // 部分一致（一部行のみ直前行と同一）
        Canvas {
            width: 17,
            height: 10,
            pixels: (0..10)
                .flat_map(|y| {
                    let seed = if y == 3 || y == 4 || y == 8 {
                        99
                    } else {
                        y as u32 + 1
                    };
                    lcg(17 * 3, seed).into_iter()
                })
                .collect(),
        },
    ];
    for path in golden_png_paths().into_iter().take(4) {
        canvases.push(crate::image::decode(&std::fs::read(&path).unwrap()).unwrap());
    }
    for canvas in canvases {
        assert_eq!(
            encode_png(&canvas),
            super::reference::encode_png(&canvas),
            "adr0126 {}x{}",
            canvas.width,
            canvas.height
        );
    }
}

fn adr0124_boundary_inputs() -> Vec<Vec<u8>> {
    // 一致終端が連続の途中に掛かる列を含む
    let mut split_run = vec![1, 2, 3, 4];
    split_run.extend(std::iter::repeat_n(9u8, 20));
    split_run.extend([5, 6, 7]);
    split_run.extend(std::iter::repeat_n(9u8, 15));

    let mut inputs = adr0123_boundary_inputs();
    inputs.push(split_run);
    inputs
}

#[test]
fn adr0124_i1_png_and_zlib_deterministic_on_boundary_inputs() {
    for input in adr0124_boundary_inputs() {
        let first = zlib(&input);
        assert_eq!(zlib(&input), first, "zlib len={}", input.len());
    }
    for canvas in adr0123_test_canvases() {
        let first = encode_png(&canvas);
        assert_eq!(
            encode_png(&canvas),
            first,
            "png {}x{}",
            canvas.width,
            canvas.height
        );
    }
}

#[test]
fn adr0124_i2_zlib_and_png_match_reference_skipping_match_interior_hashes() {
    for input in adr0124_boundary_inputs() {
        assert_eq!(
            zlib(&input),
            super::reference::zlib(&input),
            "zlib len={}",
            input.len()
        );
    }
    for canvas in adr0123_test_canvases() {
        assert_eq!(
            encode_png(&canvas),
            super::reference::encode_png(&canvas),
            "png {}x{}",
            canvas.width,
            canvas.height
        );
    }
    for path in golden_png_paths() {
        let canvas = crate::image::decode(&std::fs::read(&path).unwrap()).unwrap();
        let rows: Vec<&[u8]> = canvas.pixels.chunks(canvas.width * 3).collect();
        let raw: Vec<u8> = rows
            .iter()
            .enumerate()
            .flat_map(|(y, row)| {
                let (k, f) = choose_filter(row, if y == 0 { None } else { Some(rows[y - 1]) });
                std::iter::once(k).chain(f)
            })
            .collect();
        assert_eq!(
            zlib(&raw),
            super::reference::zlib(&raw),
            "golden zlib {}",
            path.display()
        );
        assert_eq!(
            encode_png(&canvas),
            super::reference::encode_png(&canvas),
            "golden png {}",
            path.display()
        );
    }
}

#[test]
fn adr0124_i3_png_and_zlib_round_trip_valid() {
    for input in adr0124_boundary_inputs() {
        assert_eq!(
            inflate_zlib(&zlib(&input), 1 << 26).unwrap(),
            input,
            "zlib round-trip len={}",
            input.len()
        );
    }
    for canvas in adr0123_test_canvases() {
        let png = encode_png(&canvas);
        let cs = chunks(&png);
        let names: Vec<&str> = cs.iter().map(|(n, _)| n.as_str()).collect();
        assert_eq!(names, vec!["IHDR", "IDAT", "IEND"]);
        let raw = inflate_zlib(&cs[1].1, 1 << 26).unwrap();
        assert_eq!(unfilter(&raw, canvas.width, canvas.height), canvas.pixels);
    }
}

#[test]
fn adr0125_i1_filter_and_png_deterministic_on_boundary_inputs() {
    let mut canvases = adr0123_test_canvases();
    // 白紙 (255)、グラデーション
    canvases.push(Canvas {
        width: 16,
        height: 4,
        pixels: vec![255; 16 * 4 * 3],
    });
    canvases.push(Canvas {
        width: 16,
        height: 16,
        pixels: (0..16 * 16 * 3)
            .map(|i| ((i * 11 + i / 7) % 256) as u8)
            .collect(),
    });
    for canvas in canvases {
        let first = encode_png(&canvas);
        assert_eq!(
            encode_png(&canvas),
            first,
            "adr0125 {}x{}",
            canvas.width,
            canvas.height
        );
        let stride = canvas.width * 3;
        let rows: Vec<&[u8]> = canvas
            .pixels
            .chunks(stride.max(1))
            .take(canvas.height)
            .collect();
        for (y, row) in rows.iter().enumerate() {
            let prev = (y > 0).then(|| rows[y - 1]);
            assert_eq!(choose_filter(row, prev), choose_filter(row, prev));
        }
    }
}

#[test]
fn adr0125_i2_choose_filter_selects_min_cost_in_kinds_0_to_3() {
    let brute_0_to_3 = |row: &[u8], prev: Option<&[u8]>| -> (u8, Vec<u8>) {
        let up = |x: usize| prev.map_or(0, |p| p[x]);
        let left = |x: usize| if x >= BPP { row[x - BPP] } else { 0 };
        let filtered = |kind: u8| -> Vec<u8> {
            (0..row.len())
                .map(|x| {
                    let predicted = match kind {
                        0 => 0,
                        1 => left(x),
                        2 => up(x),
                        _ => ((u16::from(left(x)) + u16::from(up(x))) / 2) as u8,
                    };
                    row[x].wrapping_sub(predicted)
                })
                .collect()
        };
        let cost = |r: &[u8]| {
            r.iter()
                .map(|&b| u64::from((b as i8).unsigned_abs()))
                .sum::<u64>()
        };
        (0..4u8)
            .map(|k| (k, filtered(k)))
            .min_by_key(|(k, r)| (cost(r), *k))
            .unwrap_or((0, row.to_vec()))
    };

    // 斜め階調（Paeth が最小コストになりやすい行）を含む境界行群
    let prev_diag: Vec<u8> = (0..30).map(|x| (x * 7) as u8).collect();
    let row_diag: Vec<u8> = (0..30)
        .map(|x| if x < 3 { 10 } else { (x * 7 + 5) as u8 })
        .collect();
    let boundary_cases: Vec<(Vec<u8>, Option<Vec<u8>>)> = vec![
        (vec![], None),
        (vec![], Some(vec![])),
        (vec![10, 20, 30], None),
        (vec![10, 20, 30], Some(vec![15, 25, 35])),
        (vec![0; 12], None),
        (vec![0; 12], Some(vec![0; 12])),
        (vec![255; 12], None),
        (vec![255; 12], Some(vec![255; 12])),
        (row_diag, Some(prev_diag)),
    ];
    for (row, prev) in &boundary_cases {
        let p = prev.as_deref();
        let (kind, filtered) = choose_filter(row, p);
        assert!(kind <= 3, "kind={kind}");
        assert_eq!((kind, filtered), brute_0_to_3(row, p));
    }

    // 2,000 行の擬似乱数入力
    for k in 0..2000u32 {
        let len = 3 + ((k as usize * 7) % 60);
        let row = lcg(len, 1000 + k);
        let prev = if k % 3 == 0 {
            None
        } else if k % 3 == 1 {
            Some(row.clone())
        } else {
            Some(lcg(len, 5000 + k))
        };
        let (kind, filtered) = choose_filter(&row, prev.as_deref());
        assert!(kind <= 3, "k={k} kind={kind}");
        assert_eq!(
            (kind, filtered),
            brute_0_to_3(&row, prev.as_deref()),
            "k={k}"
        );
    }
}

#[test]
fn adr0125_i3_encode_png_round_trip_matches_canvas_pixels() {
    let mut canvases = adr0123_test_canvases();
    canvases.push(Canvas {
        width: 16,
        height: 8,
        pixels: vec![255; 16 * 8 * 3],
    });
    canvases.push(Canvas {
        width: 24,
        height: 24,
        pixels: (0..24 * 24 * 3)
            .map(|i| ((i * 13 + i / 5) % 256) as u8)
            .collect(),
    });
    for canvas in canvases {
        let png = encode_png(&canvas);
        let cs = chunks(&png);
        let names: Vec<&str> = cs.iter().map(|(n, _)| n.as_str()).collect();
        assert_eq!(names, vec!["IHDR", "IDAT", "IEND"]);
        let raw = inflate_zlib(&cs[1].1, 1 << 26).unwrap();
        assert_eq!(unfilter(&raw, canvas.width, canvas.height), canvas.pixels);
    }
}

#[test]
fn adr0132_i1_workspace_matches_encode_png_on_boundary_and_mixed_sizes() {
    let mut canvases = vec![
        Canvas {
            width: 0,
            height: 0,
            pixels: vec![],
        },
        Canvas {
            width: 0,
            height: 4,
            pixels: vec![],
        },
        Canvas {
            width: 4,
            height: 0,
            pixels: vec![],
        },
        Canvas {
            width: 1,
            height: 1,
            pixels: vec![42, 128, 255],
        },
        // Non-zero pixels followed by all-zero and equal-row canvases.
        Canvas {
            width: 16,
            height: 16,
            pixels: lcg(16 * 16 * 3, 77),
        },
        Canvas {
            width: 16,
            height: 16,
            pixels: vec![0; 16 * 16 * 3],
        },
        Canvas {
            width: 16,
            height: 16,
            pixels: (0..16)
                .flat_map(|_| (0..16 * 3).map(|x| (x * 5) as u8))
                .collect(),
        },
        // Exceeds WINDOW (32,768 B) with pseudo-random and periodic patterns.
        Canvas {
            width: 256,
            height: 256,
            pixels: lcg(256 * 256 * 3, 1234),
        },
        Canvas {
            width: 256,
            height: 256,
            pixels: (0..256 * 256 * 3)
                .map(|i| ((i * 7 + (i / 257)) & 0xff) as u8)
                .collect(),
        },
        // Size fluctuations: 64x64 -> 512x512 -> 32x32.
        Canvas {
            width: 64,
            height: 64,
            pixels: lcg(64 * 64 * 3, 11),
        },
        Canvas {
            width: 512,
            height: 512,
            pixels: lcg(512 * 512 * 3, 22),
        },
        Canvas {
            width: 32,
            height: 32,
            pixels: lcg(32 * 32 * 3, 33),
        },
    ];
    canvases.extend(adr0123_test_canvases());

    let mut ws = PngWorkspace::default();
    for (idx, canvas) in canvases.iter().enumerate() {
        let expected = encode_png(canvas);
        assert_eq!(
            expected,
            super::reference::encode_png(canvas),
            "reference mismatch at index {idx}"
        );
        let actual = encode_png_with(canvas, &mut ws);
        assert_eq!(
            actual,
            expected.as_slice(),
            "workspace mismatch at index {idx}"
        );
    }
}

#[test]
fn adr0132_i1_generation_wrap_resets_hash_table_cleanly() {
    let mut ws = PngWorkspace::default();
    // Warm up tables, then set generation just before u32::MAX wrap.
    let warmup = Canvas {
        width: 128,
        height: 128,
        pixels: lcg(128 * 128 * 3, 901),
    };
    assert_eq!(
        encode_png_with(&warmup, &mut ws),
        encode_png(&warmup).as_slice()
    );

    ws.generation = u32::MAX - 1;
    let pages = [
        Canvas {
            width: 128,
            height: 128,
            pixels: lcg(128 * 128 * 3, 902),
        },
        Canvas {
            width: 128,
            height: 128,
            pixels: lcg(128 * 128 * 3, 903),
        },
        Canvas {
            width: 128,
            height: 128,
            pixels: lcg(128 * 128 * 3, 904),
        },
        Canvas {
            width: 128,
            height: 128,
            pixels: warmup.pixels.clone(),
        },
    ];
    for (idx, canvas) in pages.iter().enumerate() {
        let expected = encode_png(canvas);
        let actual = encode_png_with(canvas, &mut ws);
        assert_eq!(actual, expected.as_slice(), "wrap page {idx} mismatch");
    }
}

#[test]
fn adr0137_i5_gray_png_filters_by_the_bytes_of_a_pixel() {
    let mut ws = PngWorkspace::default();
    for (width, height, seed) in [(1, 1, 1), (7, 5, 2), (64, 9, 3), (3, 40, 4)] {
        for (depth, bits, bpp) in [(GrayDepth::Eight, 8, 1), (GrayDepth::Sixteen, 16, 2)] {
            let stride = width * bpp;
            let noise = lcg(stride * height, seed);
            let ramp: Vec<u8> = (0..stride * height)
                .map(|i| (i % stride / bpp * 5 + i % bpp * 90 + i / stride) as u8)
                .collect();
            for samples in [noise, ramp, vec![255; stride * height]] {
                let png = encode_gray_with(&samples, (width, height), depth, &mut ws).to_vec();
                assert_eq!(png[24..29], [bits, 0, 0, 0, 0]);
                let length = u32::from_be_bytes(png[33..37].try_into().unwrap()) as usize;
                assert_eq!(png.len(), 33 + 12 + length + 12);
                let raw = inflate_zlib(&png[41..41 + length], 1 << 20).unwrap();
                assert_eq!(raw.len(), (stride + 1) * height);
                for (y, line) in raw.chunks_exact(stride + 1).enumerate() {
                    let row = &samples[y * stride..][..stride];
                    let up = |x: usize| {
                        if y > 0 {
                            samples[(y - 1) * stride + x]
                        } else {
                            0
                        }
                    };
                    let left = |x: usize| if x >= bpp { row[x - bpp] } else { 0 };
                    // The first of the cheapest filters, written plainly.
                    let expected = (0..4u8)
                        .map(|kind| {
                            let filtered: Vec<u8> = (0..stride)
                                .map(|x| {
                                    row[x].wrapping_sub(match kind {
                                        0 => 0,
                                        1 => left(x),
                                        2 => up(x),
                                        _ => ((u16::from(left(x)) + u16::from(up(x))) / 2) as u8,
                                    })
                                })
                                .collect();
                            (kind, filtered)
                        })
                        .min_by_key(|(_, filtered)| {
                            filtered
                                .iter()
                                .map(|&b| u64::from((b as i8).unsigned_abs()))
                                .sum::<u64>()
                        })
                        .unwrap();
                    assert_eq!((line[0], &line[1..]), (expected.0, &expected.1[..]));
                }
            }
        }
    }
}

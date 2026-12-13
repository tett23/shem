use super::*;
use std::collections::BTreeMap;

#[test]
fn adr0087_i1_cell() {
    for (p, q, points) in [
        (
            2,
            1,
            &[(0, 0, 4), (0, 1, 0), (1, 1, 2), (0, 2, 1), (1, 2, 3)][..],
        ),
        (
            4,
            2,
            &[
                (0, 0, 19),
                (0, 1, 14),
                (1, 1, 10),
                (2, 1, 16),
                (-1, 2, 13),
                (0, 2, 5),
                (1, 2, 2),
                (2, 2, 7),
                (3, 2, 17),
                (-1, 3, 9),
                (0, 3, 1),
                (1, 3, 0),
                (2, 3, 4),
                (3, 3, 12),
                (-1, 4, 15),
                (0, 4, 6),
                (1, 4, 3),
                (2, 4, 8),
                (1, 5, 11),
                (2, 5, 18),
            ][..],
        ),
    ] {
        let cell = Screen {
            p,
            q,
            m: 1,
            dx: 0,
            dy: 0,
        }
        .compile()
        .unwrap();
        for &(x, y, rank) in points {
            assert_eq!(cell.rank(x, y), rank, "{p}/{q}: {x},{y}");
            assert_eq!(cell.rank(x - i64::from(p), y - i64::from(q)), rank);
            assert_eq!(cell.rank(x - i64::from(q), y + i64::from(p)), rank);
        }
        for (density, expected) in [
            (0, 0),
            (32768, points.len().div_ceil(2)),
            (65535, points.len()),
        ] {
            assert_eq!(
                points
                    .iter()
                    .filter(|&&(x, y, _)| cell.ink(x, y, density))
                    .count(),
                expected
            );
        }
        let shifted = Screen {
            p,
            q,
            m: 1,
            dx: -1,
            dy: 3,
        }
        .compile()
        .unwrap();
        assert_eq!(shifted.rank(0, 0), cell.rank(-1, 3));
    }
}

fn job() -> TiffJob {
    let settings = [
        (
            b"OP".to_vec(),
            Output::Screen(Screen {
                p: 2,
                q: 1,
                m: 1,
                dx: 0,
                dy: 0,
            }),
            1,
        ),
        (b"Emboss".to_vec(), Output::Gray(GrayDepth::Eight), 8),
    ];
    TiffJob {
        dpi: 1200,
        plates: settings
            .iter()
            .map(|(name, output, _)| (name.clone(), *output))
            .collect(),
        delivery: settings
            .iter()
            .map(|(name, _, bits)| {
                (
                    name.clone(),
                    Delivery {
                        embedded_screen_required: false,
                        compression: Compression::None,
                        accepted_bits: vec![*bits],
                    },
                )
            })
            .collect::<BTreeMap<_, _>>(),
    }
}

fn tile(x: u32, y: u32, width: u32, height: u32, samples: &[u16]) -> Tile<'_> {
    Tile {
        x,
        y,
        width,
        height,
        samples,
    }
}

type TiffTags = BTreeMap<u16, (u16, u32, u32)>;

fn read_tiff(data: &[u8]) -> (TiffTags, &[u8]) {
    let short = |at| u16::from_le_bytes(data[at..at + 2].try_into().unwrap());
    let long = |at| u32::from_le_bytes(data[at..at + 4].try_into().unwrap());
    assert_eq!(&data[..4], b"II*\0");
    let ifd = long(4) as usize;
    let entries = usize::from(short(ifd));
    let tags: Vec<_> = (0..entries)
        .map(|i| {
            let at = ifd + 2 + i * 12;
            (short(at), (short(at + 2), long(at + 4), long(at + 8)))
        })
        .collect();
    assert!(tags.windows(2).all(|tags| tags[0].0 < tags[1].0));
    assert_eq!(long(ifd + 2 + 12 * entries), 0);
    let tags: BTreeMap<_, _> = tags.into_iter().collect();
    for key in [282, 283] {
        let (kind, count, offset) = tags[&key];
        assert_eq!((kind, count), (5, 1));
        assert_eq!(long(offset as usize + 4), 1);
        assert_eq!(long(offset as usize), 1200);
        assert_eq!(offset % 2, 0);
    }
    for (key, expected) in [(259, 1), (266, 1), (274, 1), (277, 1), (296, 2), (339, 1)] {
        assert_eq!(tags[&key], (3, 1, expected));
    }
    let start = tags[&273].2 as usize;
    let count = tags[&279].2 as usize;
    assert_eq!(start % 2, 0);
    (tags, &data[start..start + count])
}

#[test]
fn adr0087_i2_tiles() {
    let mut controls = job();
    let ink = [65535; 18];
    let height = [32768; 18];
    let op = [tile(0, 0, 9, 2, &ink)];
    let emboss = [tile(0, 0, 9, 2, &height)];
    let job_planes = |op, emboss| {
        [
            Plane {
                name: b"OP",
                tiles: op,
            },
            Plane {
                name: b"Emboss",
                tiles: emboss,
            },
        ]
    };
    let complete = controls
        .encode_page(1, 9, 2, &job_planes(&op, &emboss), None)
        .unwrap();
    let op = [tile(0, 1, 9, 1, &ink[9..]), tile(0, 0, 9, 1, &ink[..9])];
    let emboss = [
        tile(0, 0, 9, 1, &height[..9]),
        tile(0, 1, 9, 1, &height[9..]),
    ];
    let split = controls
        .encode_page(1, 9, 2, &job_planes(&op, &emboss), None)
        .unwrap();
    assert_eq!(complete, split);
    assert_ne!(complete.plates[0].tiff, complete.plates[1].tiff);
    assert_eq!(complete.plates[0].path, "1/4f50.tiff");
    let (tags, pixels) = read_tiff(&complete.plates[0].tiff);
    assert_eq!(tags[&258], (3, 1, 1));
    assert_eq!(tags[&262], (3, 1, 0));
    assert_eq!(tags[&256], (4, 1, 9));
    assert_eq!(tags[&257], (4, 1, 2));
    assert_eq!(tags[&278], (4, 1, 2));
    assert_eq!(pixels, &[0xff, 0x80, 0xff, 0x80]);
    let (tags, pixels) = read_tiff(&complete.plates[1].tiff);
    assert_eq!(tags[&258], (3, 1, 8));
    assert_eq!(tags[&262], (3, 1, 1));
    assert_eq!(pixels, &[128; 18]);

    controls
        .plates
        .insert(b"Emboss".to_vec(), Output::Gray(GrayDepth::Sixteen));
    controls
        .delivery
        .get_mut(b"Emboss".as_slice())
        .unwrap()
        .accepted_bits = vec![16];
    let encoded = controls
        .encode_page(1, 9, 2, &job_planes(&op, &emboss), None)
        .unwrap();
    let (tags, pixels) = read_tiff(&encoded.plates[1].tiff);
    assert_eq!(tags[&258], (3, 1, 16));
    assert_eq!(pixels, &[0, 128].repeat(18));

    // A row cutting through a cell uses page coordinates on both tiles.
    let ink = [32768; 9];
    let height = [32768; 9];
    let emboss = [tile(0, 0, 9, 1, &height)];
    let op = [tile(0, 0, 9, 1, &ink)];
    let complete = controls
        .encode_page(1, 9, 1, &job_planes(&op, &emboss), None)
        .unwrap();
    let op = [tile(4, 0, 5, 1, &ink[4..]), tile(0, 0, 4, 1, &ink[..4])];
    let split = controls
        .encode_page(1, 9, 1, &job_planes(&op, &emboss), None)
        .unwrap();
    assert_eq!(complete, split);
    let (_, pixels) = read_tiff(&split.plates[0].tiff);
    assert_eq!(pixels, &[0x5a, 0x80]);

    let op = [tile(0, 0, 8, 1, &[65535; 8])];
    let emboss = [tile(0, 0, 8, 1, &height[..8])];
    let encoded = controls
        .encode_page(1, 8, 1, &job_planes(&op, &emboss), None)
        .unwrap();
    let (_, pixels) = read_tiff(&encoded.plates[0].tiff);
    assert_eq!(pixels, &[0xff]);
}

#[test]
fn adr0087_i3_delivery() {
    let mut job = job();
    let tile = [tile(0, 0, 1, 1, &[65535])];
    let planes = [
        Plane {
            name: b"OP",
            tiles: &tile,
        },
        Plane {
            name: b"Emboss",
            tiles: &tile,
        },
    ];
    let screen = PdfX4Screening {
        embedded_halftone: true,
        halftone_types: &[6],
        ..Default::default()
    };
    let bad_input = job
        .encode_page(1, 1, 1, &planes, Some(&screen))
        .unwrap_err();
    assert!(bad_input.message().contains("HalftoneType 6"));

    let screen = PdfX4Screening {
        embedded_halftone: true,
        halftone_types: &[1],
        ..Default::default()
    };
    assert!(
        job.encode_page(1, 1, 1, &planes, Some(&screen))
            .unwrap()
            .ignored_embedded_halftone
    );
    job.delivery
        .get_mut(b"OP".as_slice())
        .unwrap()
        .embedded_screen_required = true;
    assert!(
        job.encode_page(1, 1, 1, &planes, Some(&screen))
            .unwrap_err()
            .message()
            .contains("embedded")
    );
    let rules = job.delivery.get_mut(b"OP".as_slice()).unwrap();
    rules.embedded_screen_required = false;
    rules.compression = Compression::Group4;
    assert!(
        job.encode_page(1, 1, 1, &planes, Some(&screen))
            .unwrap_err()
            .message()
            .contains("Group 4")
    );
    job.delivery.get_mut(b"OP".as_slice()).unwrap().compression = Compression::None;
    assert!(
        job.encode_page(1, 1, 1, &planes[..1], Some(&screen))
            .unwrap_err()
            .message()
            .contains("names")
    );
}

#[test]
fn adr0087_i3_incomplete_or_overlapping_tiles_reject_the_set() {
    let job = job();
    let full = [tile(0, 0, 2, 1, &[0, 65535])];
    let half = tile(0, 0, 1, 1, &[32768]);
    let repeated = [tile(0, 0, 1, 1, &[0]), tile(0, 0, 1, 1, &[0])];
    for (invalid, expected) in [
        (&[half][..], "plate tiles do not cover the page"),
        (&repeated[..], "plate tiles overlap"),
    ] {
        let planes = [
            Plane {
                name: b"OP",
                tiles: &full,
            },
            Plane {
                name: b"Emboss",
                tiles: invalid,
            },
        ];
        let failure = job.encode_page(1, 2, 1, &planes, None).unwrap_err();
        assert_eq!(failure.message(), expected);
    }
    let planes = [
        Plane {
            name: b"OP",
            tiles: &[],
        },
        Plane {
            name: b"Emboss",
            tiles: &[],
        },
    ];
    let failure = job
        .encode_page(1, u32::MAX, u32::MAX, &planes, None)
        .unwrap_err();
    assert_eq!(failure.message(), "arithmetic overflow");
}

#[test]
fn adr0087_i1_screen_measurements_are_fixed() {
    use crate::fixed::Fixed;

    let screen = Screen {
        p: 5,
        q: 0,
        m: 1,
        dx: 0,
        dy: 0,
    };
    let (angle, ruling) = screen.measurements(1016).unwrap();
    assert_eq!(angle, Fixed::ZERO);
    assert_eq!(ruling, Fixed::parse(b"203.2").unwrap());

    let screen = Screen {
        p: 1,
        q: -1,
        ..screen
    };
    let (angle, _) = screen.measurements(1200).unwrap();
    assert!(angle.raw().abs_diff(Fixed::from_int(-45).unwrap().raw()) <= 16);
}

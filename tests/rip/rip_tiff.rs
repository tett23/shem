//! Independent TIFF byte fixtures for ADR 0092. No production writer is used.

use std::num::NonZeroU32;

use shem::rip_input::digest;
use shem::rip_input::tiff::{
    ExpectedPlate, FindingKind, Format, Layout, PlateFile, PlateKey, Point, ReadKind, Registration,
    compare_plates, read,
};

const WIDTH: usize = 0;
const OFFSET: usize = 6;
const COUNTS: usize = 10;
const XR: usize = 11;
const ENTRIES: u16 = 14;

fn tiff(width: u32, height: u32, bits: u16, samples: &[u8]) -> Vec<u8> {
    let ifd_end = 8 + 2 + u32::from(ENTRIES) * 12 + 4;
    let start = ifd_end + 16;
    let tags = [
        (256u16, 4u16, width),
        (257, 4, height),
        (258, 3, u32::from(bits)),
        (259, 3, 1),
        (262, 3, u32::from(bits != 1)),
        (266, 3, 1),
        (273, 4, start),
        (274, 3, 1),
        (277, 3, 1),
        (278, 4, height),
        (279, 4, u32::try_from(samples.len()).unwrap()),
        (282, 5, ifd_end),
        (283, 5, ifd_end + 8),
        (296, 3, 2),
    ];
    let mut data = b"II\x2a\x00\x08\x00\x00\x00".to_vec();
    data.extend(ENTRIES.to_le_bytes());
    for (tag, kind, value) in tags {
        data.extend(tag.to_le_bytes());
        data.extend(kind.to_le_bytes());
        data.extend(1u32.to_le_bytes());
        data.extend(value.to_le_bytes());
    }
    data.extend(0u32.to_le_bytes());
    for value in [600u32, 1, 600, 1] {
        data.extend(value.to_le_bytes());
    }
    data.extend(samples);
    data
}

fn entry(index: usize) -> usize {
    10 + 12 * index
}

fn set_u16(bytes: &mut [u8], at: usize, value: u16) {
    bytes[at..at + 2].copy_from_slice(&value.to_le_bytes());
}

fn set_u32(bytes: &mut [u8], at: usize, value: u32) {
    bytes[at..at + 4].copy_from_slice(&value.to_le_bytes());
}

#[test]
fn adr0092_i5_tiff_checks_row_boundaries_and_offsets() {
    for (width, pixels) in [(8, &[0xff, 0x00][..]), (9, &[0xff, 0x80, 0, 0x80][..])] {
        let bytes = tiff(width, 2, 1, pixels);
        let image = read(&bytes).unwrap();
        assert_eq!(
            image.layout(),
            Layout {
                width,
                height: 2,
                dpi: 600,
                format: Format::Screen1
            }
        );
        assert_eq!(image.sample(Point { x: width - 1, y: 0 }), Some(1));
        assert_eq!(image.sample(Point { x: width, y: 0 }), None);
        assert_eq!(
            image.sample(Point { x: width - 1, y: 1 }),
            Some(u16::from(width == 9))
        );
    }
    assert_eq!(
        read(&tiff(9, 2, 1, &[0xff, 0x80, 0])).unwrap_err().kind,
        ReadKind::StripLength
    );
    assert_eq!(
        read(&tiff(u32::MAX, u32::MAX, 16, &[])).unwrap_err().kind,
        ReadKind::StripLength
    );
    let original = tiff(9, 2, 1, &[0xff, 0x80, 0, 0]);
    let mut odd_ifd = original.clone();
    set_u32(&mut odd_ifd, 4, 9);
    assert_eq!(read(&odd_ifd).unwrap_err().kind, ReadKind::OddOffset);
    let mut duplicate = original.clone();
    set_u16(&mut duplicate, entry(1), 256);
    assert_eq!(read(&duplicate).unwrap_err().kind, ReadKind::TagOrder);
    let mut truncated = original.clone();
    truncated.pop();
    assert_eq!(read(&truncated).unwrap_err().kind, ReadKind::OutOfBounds);
    let mut bad_rational = original.clone();
    set_u32(&mut bad_rational, entry(XR) + 8, u32::MAX - 1);
    assert_eq!(read(&bad_rational).unwrap_err().kind, ReadKind::OutOfBounds);
    let mut bad_strip = original.clone();
    set_u32(&mut bad_strip, entry(OFFSET) + 8, u32::MAX - 1);
    assert_eq!(read(&bad_strip).unwrap_err().kind, ReadKind::OutOfBounds);
    let mut strips = original.clone();
    set_u32(&mut strips, entry(COUNTS) + 4, 2);
    assert!(read(&strips).is_err());
    let multi_ifd = 10 + usize::from(ENTRIES) * 12;
    let mut multi = original.clone();
    set_u32(&mut multi, multi_ifd, 8);
    assert_eq!(read(&multi).unwrap_err().kind, ReadKind::Layout);
    let mut mm = original;
    mm[..2].copy_from_slice(b"MM");
    assert_eq!(read(&mm).unwrap_err().kind, ReadKind::Header);
    assert_eq!(
        read(&tiff(9, 2, 1, &[0, 1, 0, 0])).unwrap_err().kind,
        ReadKind::Padding
    );
}

fn key(name: &[u8]) -> PlateKey<'_> {
    PlateKey {
        page: NonZeroU32::MIN,
        name,
    }
}

#[test]
fn adr0092_i3_bit_finds_the_named_plate_and_exact_point() {
    let layout = Layout {
        width: 5,
        height: 1,
        dpi: 600,
        format: Format::Screen1,
    };
    let a = key(b"Spot");
    let b = key(b"spot");
    let expected = [
        ExpectedPlate {
            key: a,
            layout,
            samples: &[0, 1, 0, 1, 1],
            sha256: None,
        },
        ExpectedPlate {
            key: b,
            layout,
            samples: &[1, 0, 0, 0, 1],
            sha256: None,
        },
    ];
    let original_a = tiff(5, 1, 1, &[0x58]);
    let original_b = tiff(5, 1, 1, &[0x88]);
    let point = Point { x: 4, y: 0 };
    let marks = [Registration {
        page: a.page,
        point,
    }];
    let files = [
        PlateFile {
            key: b,
            bytes: &original_b,
        },
        PlateFile {
            key: a,
            bytes: &original_a,
        },
    ];
    assert!(
        compare_plates(&expected, &files, &marks)
            .unwrap()
            .is_empty()
    );
    let flipped = tiff(5, 1, 1, &[0x50]);
    let files = [
        PlateFile {
            key: a,
            bytes: &flipped,
        },
        PlateFile {
            key: b,
            bytes: &original_b,
        },
    ];
    let report = compare_plates(&expected, &files, &marks).unwrap();
    assert_eq!(report.len(), 2);
    assert!(report.iter().all(|item| item.key == a));
    assert_eq!(
        report[0].kind,
        FindingKind::Samples {
            count: 1,
            first: point,
            expected: 1,
            actual: 0
        }
    );
    assert_eq!(
        report[1].kind,
        FindingKind::Registration {
            point,
            expected: 1,
            actual: 0
        }
    );

    let swapped = [
        PlateFile {
            key: a,
            bytes: &original_b,
        },
        PlateFile {
            key: b,
            bytes: &original_a,
        },
    ];
    let report = compare_plates(&expected, &swapped, &marks).unwrap();
    assert_eq!(
        report.iter().map(|item| item.key).collect::<Vec<_>>(),
        [a, b]
    );
    let unknown = key(b"unknown");
    let files = [
        PlateFile {
            key: unknown,
            bytes: &original_b,
        },
        PlateFile {
            key: a,
            bytes: &original_a,
        },
    ];
    let report = compare_plates(&expected, &files, &marks).unwrap();
    assert_eq!(report[0].key, b);
    assert_eq!(report[0].kind, FindingKind::Missing);
    assert_eq!(report[1].key, unknown);
    assert_eq!(report[1].kind, FindingKind::Extra);
}

#[test]
fn adr0092_a1_stages_reads_grayscale_and_distinguishes_serialization() {
    for (bits, format, pixels, samples) in [
        (8, Format::Gray8, &[0, 128, 255][..], &[0, 128, 255][..]),
        (
            16,
            Format::Gray16,
            &[0, 0, 0, 128, 255, 255][..],
            &[0, 32768, 65535][..],
        ),
    ] {
        let original = tiff(3, 1, bits, pixels);
        let mut other = original.clone();
        set_u16(&mut other, entry(WIDTH) + 2, 3); // SHORT width, same value
        let plate = key(b"emboss");
        let expected = [ExpectedPlate {
            key: plate,
            layout: Layout {
                width: 3,
                height: 1,
                dpi: 600,
                format,
            },
            samples,
            sha256: Some(digest(&original)),
        }];
        assert!(
            compare_plates(
                &expected,
                &[PlateFile {
                    key: plate,
                    bytes: &original
                }],
                &[]
            )
            .unwrap()
            .is_empty()
        );
        let report = compare_plates(
            &expected,
            &[PlateFile {
                key: plate,
                bytes: &other,
            }],
            &[],
        )
        .unwrap();
        assert_eq!(report.len(), 1);
        assert_eq!(
            report[0].kind,
            FindingKind::Digest {
                expected: digest(&original),
                actual: digest(&other),
                serialization_only: true
            }
        );
    }
}

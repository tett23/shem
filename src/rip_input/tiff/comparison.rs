//! Compare decoded TIFF samples with an independent plate reference.

use std::collections::BTreeMap;
use std::num::NonZeroU32;

use crate::error::{Error, Result};
use crate::rip_input::{Digest, digest};

use super::{Image, Layout, Point, ReadError, read};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct PlateKey<'a> {
    pub page: NonZeroU32,
    /// Decoded PDF plate-name bytes.
    pub name: &'a [u8],
}

#[derive(Clone, Copy)]
pub struct PlateFile<'a> {
    pub key: PlateKey<'a>,
    pub bytes: &'a [u8],
}

pub struct ExpectedPlate<'a> {
    pub key: PlateKey<'a>,
    pub layout: Layout,
    /// Raw expected samples, one per pixel in row-major order.
    pub samples: &'a [u16],
    /// Approved digest, if the exact serialization is required.
    pub sha256: Option<Digest>,
}

#[derive(Clone, Copy)]
pub struct Registration {
    pub page: NonZeroU32,
    /// A coordinate that must be marked in every plate of this page.
    pub point: Point,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Finding<'a> {
    pub key: PlateKey<'a>,
    pub kind: FindingKind,
}

#[derive(Debug, PartialEq, Eq)]
pub enum FindingKind {
    Missing,
    Extra,
    Structure(ReadError),
    Layout {
        expected: Layout,
        actual: Layout,
    },
    Samples {
        count: usize,
        first: Point,
        expected: u16,
        actual: u16,
    },
    Registration {
        point: Point,
        expected: u16,
        actual: u16,
    },
    Digest {
        expected: Digest,
        actual: Digest,
        serialization_only: bool,
    },
}

/// Compares the complete sample planes. The registration list identifies
/// approved coordinates on the already-aligned page rasters.
pub fn compare_plates<'a>(
    expected: &[ExpectedPlate<'a>],
    files: &[PlateFile<'a>],
    registration: &[Registration],
) -> Result<Vec<Finding<'a>>> {
    if expected.is_empty() {
        return Err(Error::new("no expected TIFF plates"));
    }
    let mut order = BTreeMap::new();
    for (index, plate) in expected.iter().enumerate() {
        let layout = plate.layout;
        if plate.key.name.is_empty()
            || order.insert(plate.key, index).is_some()
            || layout.width == 0
            || layout.height == 0
            || layout.dpi == 0
            || u64::from(layout.width) * u64::from(layout.height) != plate.samples.len() as u64
            || plate
                .samples
                .iter()
                .any(|&value| value > layout.format.max())
        {
            return Err(Error::new("invalid or duplicate expected TIFF plate"));
        }
    }
    let mut actual = BTreeMap::new();
    for plate in files {
        if plate.key.name.is_empty() || actual.insert(plate.key, plate.bytes).is_some() {
            return Err(Error::new("invalid or duplicate TIFF file key"));
        }
    }
    let marks = marks_by_page(expected, registration)?;
    let mut findings = Vec::new();
    for plate in expected {
        let key = plate.key;
        let Some(bytes) = actual.remove(&key) else {
            findings.push(Finding {
                key,
                kind: FindingKind::Missing,
            });
            continue;
        };
        let image = match read(bytes) {
            Ok(image) => image,
            Err(error) => {
                findings.push(Finding {
                    key,
                    kind: FindingKind::Structure(error),
                });
                continue;
            }
        };
        if image.layout() != plate.layout {
            findings.push(Finding {
                key,
                kind: FindingKind::Layout {
                    expected: plate.layout,
                    actual: image.layout(),
                },
            });
            continue;
        }
        let before = findings.len();
        if let Some(kind) = sample_differences(plate, &image) {
            findings.push(Finding { key, kind });
        }
        if let Some(points) = marks.get(&key.page) {
            for &point in points {
                let expected =
                    reference_sample(plate, point).expect("validated registration point");
                let actual = image.sample(point).expect("validated TIFF sample");
                if actual != expected {
                    findings.push(Finding {
                        key,
                        kind: FindingKind::Registration {
                            point,
                            expected,
                            actual,
                        },
                    });
                }
            }
        }
        if let Some(expected) = plate.sha256 {
            let actual = digest(bytes);
            if actual != expected {
                findings.push(Finding {
                    key,
                    kind: FindingKind::Digest {
                        expected,
                        actual,
                        serialization_only: before == findings.len(),
                    },
                });
            }
        }
    }
    findings.extend(actual.into_keys().map(|key| Finding {
        key,
        kind: FindingKind::Extra,
    }));
    findings.sort_by_key(|item| {
        let key = item.key;
        (
            key.page,
            order.get(&key).copied().unwrap_or(usize::MAX),
            key.name,
        )
    });
    Ok(findings)
}

fn marks_by_page(
    expected: &[ExpectedPlate<'_>],
    registration: &[Registration],
) -> Result<BTreeMap<NonZeroU32, Vec<Point>>> {
    let mut marks: BTreeMap<_, Vec<_>> = BTreeMap::new();
    for mark in registration {
        let mut plates = expected
            .iter()
            .filter(|plate| plate.key.page == mark.page)
            .peekable();
        if plates.peek().is_none()
            || !plates
                .all(|plate| reference_sample(plate, mark.point).is_some_and(|value| value > 0))
        {
            return Err(Error::new(
                "registration point is absent from an expected plate",
            ));
        }
        marks.entry(mark.page).or_default().push(mark.point);
    }
    for points in marks.values_mut() {
        points.sort_by_key(|point| (point.y, point.x));
        if points.windows(2).any(|pair| pair[0] == pair[1]) {
            return Err(Error::new("duplicate registration point"));
        }
    }
    Ok(marks)
}

fn reference_sample(plate: &ExpectedPlate<'_>, point: Point) -> Option<u16> {
    if point.x >= plate.layout.width || point.y >= plate.layout.height {
        return None;
    }
    let index = u64::from(point.y) * u64::from(plate.layout.width) + u64::from(point.x);
    plate.samples.get(usize::try_from(index).ok()?).copied()
}

fn sample_differences(plate: &ExpectedPlate<'_>, image: &Image<'_>) -> Option<FindingKind> {
    let mut first = None;
    let mut count = 0;
    let width = plate.layout.width as usize;
    for (index, &expected) in plate.samples.iter().enumerate() {
        let point = Point {
            x: (index % width) as u32,
            y: (index / width) as u32,
        };
        let actual = image.sample(point).expect("validated TIFF sample");
        if actual != expected {
            first.get_or_insert((point, expected, actual));
            count += 1;
        }
    }
    first.map(|(first, expected, actual)| FindingKind::Samples {
        count,
        first,
        expected,
        actual,
    })
}

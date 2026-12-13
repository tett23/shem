use super::*;
use crate::render::{Planar, Plane};
use std::collections::{BTreeMap, BTreeSet};

fn page() -> Planar {
    let samples = (0..20).map(|i| 13106 + i % 3).collect();
    let mut relief = (0..20).map(|i| i * 3000).collect::<Vec<_>>();
    relief[19] = 65535;
    let planes = [
        (b"C".as_slice(), vec![65535; 20]),
        (b"M", vec![65535; 20]),
        (b"Y", vec![65535; 20]),
        (b"K", samples),
        (b"HeightMap", relief),
        (b"White_Ink", vec![65535; 20]),
    ]
    .into_iter()
    .map(|(name, samples)| Plane {
        name: name.to_vec(),
        samples,
    })
    .collect();
    Planar {
        width: 5,
        height: 4,
        planes,
    }
}

fn lookup(region: Region, index: usize) -> (usize, usize) {
    (
        region.x + index % region.width,
        region.y + index / region.width,
    )
}

fn vertex_map(surface: &Surface) -> BTreeMap<(usize, usize), Vertex> {
    surface
        .vertices
        .iter()
        .enumerate()
        .map(|(i, &vertex)| (lookup(surface.region, i), vertex))
        .collect()
}

fn triangles(surface: &Surface) -> BTreeSet<[(usize, usize); 3]> {
    surface
        .triangles
        .iter()
        .map(|triangle| triangle.map(|i| lookup(surface.region, i as usize)))
        .collect()
}

#[test]
fn adr0090_i2_seam() {
    let page = page();
    let height_spec = HeightMap {
        plate: b"HeightMap",
        max_um: Micrometres::new(3, 2).unwrap(),
    };
    let preview = PreviewSource::new(&page, 254, 320, Some(height_spec)).unwrap();
    let whole = preview.regions(5).unwrap().collect::<Vec<_>>();
    assert_eq!(whole.len(), 1);
    let full = preview.tile(whole[0]).unwrap();
    let surface = full.relief.as_ref().unwrap();
    let expected = vertex_map(surface);
    assert_eq!(expected[&(0, 0)].height_um, Micrometres::new(0, 1).unwrap());
    assert_eq!(expected[&(4, 3)].height_um, Micrometres::new(3, 2).unwrap());
    assert_eq!(expected[&(0, 0)].x_um, Micrometres::new(50, 1).unwrap());
    assert_eq!(expected[&(4, 3)].x_um, Micrometres::new(450, 1).unwrap());
    assert_eq!(expected[&(4, 3)].y_um, Micrometres::new(350, 1).unwrap());
    assert_eq!(
        expected[&(2, 1)].height_um,
        Micrometres::new(3 * 21000, 2 * 65535).unwrap()
    );
    let full_triangles = triangles(surface);
    assert_eq!(full_triangles.len(), 24);
    assert!(full_triangles.contains(&[(0, 0), (1, 0), (1, 1)]));
    assert!(full_triangles.contains(&[(0, 0), (1, 1), (0, 1)]));
    assert_eq!(
        &full.ink[..3],
        &[
            InkPixel::WithinLimit,
            InkPixel::WithinLimit,
            InkPixel::AboveLimit
        ]
    );

    let mut split_ink = BTreeMap::new();
    let mut split_triangles = BTreeSet::new();
    let mut overlap = 0;
    let regions = preview.regions(4).unwrap().collect::<Vec<_>>();
    assert_eq!(regions.len(), 6);
    for region in regions.into_iter().rev() {
        let tile = preview.tile(region).unwrap();
        for (i, value) in tile.ink.into_iter().enumerate() {
            assert!(split_ink.insert(lookup(region, i), value).is_none());
        }
        let surface = tile.relief.unwrap();
        assert!(surface.region.width <= 4 && surface.region.height <= 4);
        assert_eq!(surface.region.x, region.x.saturating_sub(1));
        assert_eq!(surface.region.y, region.y.saturating_sub(1));
        let tile_points = vertex_map(&surface);
        for (point, vertex) in tile_points {
            if point.0 < region.x
                || point.0 >= region.x + region.width
                || point.1 < region.y
                || point.1 >= region.y + region.height
            {
                overlap += 1;
            }
            assert_eq!(vertex, expected[&point]);
        }
        for triangle in triangles(&surface) {
            assert!(
                split_triangles.insert(triangle),
                "each cell belongs to one tile"
            );
        }
    }
    assert!(overlap > 0);
    assert_eq!(split_triangles, full_triangles);
    for (i, value) in full.ink.into_iter().enumerate() {
        assert_eq!(split_ink[&lookup(whole[0], i)], value);
    }
}

#[test]
fn adr0090_i2_invalid_samples_are_separate_from_limit_excess() {
    let mut page = page();
    page.planes[3].samples.truncate(19);
    let preview = PreviewSource::new(&page, 72, 320, None).unwrap();
    let tile = preview
        .tile(Region {
            x: 0,
            y: 0,
            width: 5,
            height: 4,
        })
        .unwrap();
    assert_eq!(tile.ink[2], InkPixel::AboveLimit);
    assert_eq!(tile.ink[19], InkPixel::Invalid);
    assert!(preview.has_invalid_ink());
    assert!(tile.relief.is_none());
}

#[test]
fn adr0090_i2_relief_requires_explicit_height_metadata() {
    let page = page();
    let preview = PreviewSource::new(&page, 72, 320, None).unwrap();
    assert!(
        preview
            .tile(Region {
                x: 0,
                y: 0,
                width: 1,
                height: 1
            })
            .unwrap()
            .relief
            .is_none()
    );
    let bogus = HeightMap {
        plate: b"unknown",
        max_um: Micrometres::new(20, 1).unwrap(),
    };
    assert!(PreviewSource::new(&page, 72, 320, Some(bogus)).is_err());
    assert!(Micrometres::new(20, 0).is_err());
    assert_eq!(preview.regions(2).unwrap().count(), 6);
    let height_spec = HeightMap {
        plate: b"HeightMap",
        max_um: Micrometres::new(20, 1).unwrap(),
    };
    let relief = PreviewSource::new(&page, 72, 320, Some(height_spec)).unwrap();
    assert!(relief.regions(2).is_err());
    assert!(
        preview
            .tile(Region {
                x: 4,
                y: 0,
                width: 2,
                height: 1
            })
            .is_err()
    );
}

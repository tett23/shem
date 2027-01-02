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

#[path = "../../tests/common/production_text.rs"]
pub(crate) mod production_text;

mod pdf_production {
    use super::*;
    use crate::color::fixture_proof_profile;
    use crate::render::tests::page_pdf;

    mod version_2;

    const MAGENTA: &str = "<< /FunctionType 2 /Domain [0 1] /C0 [0 0 0 0] /C1 [0 1 0 0] /N 1 >>";

    fn tiff_job(names: &[&[u8]]) -> TiffJob {
        let names = [b"C".as_slice(), b"M", b"Y", b"K"]
            .into_iter()
            .chain(names.iter().copied());
        let plates: BTreeMap<_, _> = names
            .map(|name| (name.to_vec(), Output::Gray(GrayDepth::Eight)))
            .collect();
        let delivery = plates
            .keys()
            .map(|name| {
                (
                    name.clone(),
                    Delivery {
                        embedded_screen_required: false,
                        compression: Compression::None,
                        accepted_bits: vec![8],
                    },
                )
            })
            .collect();
        TiffJob {
            dpi: 72,
            plates,
            delivery,
        }
    }

    fn page_pdf_x4(resources: &str, ops: &str) -> Vec<u8> {
        page_pdf_x4_with_page_intent(resources, ops, "")
    }

    fn page_pdf_x4_with_page_intent(resources: &str, ops: &str, page_intent: &str) -> Vec<u8> {
        let xmp = include_str!("../rip_input/pdfx4/test-xmp.xml");
        let metadata = format!(
            "<< /Type /Metadata /Subtype /XML /Length {} >>\nstream\n{xmp}\nendstream",
            xmp.len()
        );
        let profile = fixture_proof_profile();
        let mut stream = format!("<< /Length {} /N 4 >>\nstream\n", profile.len()).into_bytes();
        stream.extend(profile);
        stream.extend_from_slice(b"\nendstream");
        let contents = format!("<< /Length {} >>\nstream\n{ops}\nendstream", ops.len());
        crate::pdf::tests::build_pdf_bytes(
            &[
                b"<< /Type /Catalog /Pages 2 0 R /OutputIntents [5 0 R] /Metadata 7 0 R >>".to_vec(),
                b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
                format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 1 1] /Resources << {resources} >> /Contents 4 0 R {page_intent} >>").into_bytes(),
                contents.into_bytes(),
                b"<< /Type /OutputIntent /S /GTS_PDFX /OutputConditionIdentifier (Fixture) /DestOutputProfile 6 0 R >>".to_vec(),
                stream,
                metadata.into_bytes(),
            ], "/ID [(0000000000000000)(0000000000000001)]",
        )
    }

    fn platefile(pdf: &[u8], entries: &str) -> String {
        versioned_platefile(1, pdf, entries)
    }

    fn versioned_platefile(version: u8, pdf: &[u8], entries: &str) -> String {
        let hash: String = crate::rip_input::digest(pdf)
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        format!(r#"{{"version":{version},"pdfSha256":"{hash}","plates":[{entries}]}}"#)
    }

    fn output_pixels(tiff: &[u8]) -> &[u8] {
        let tags = u16::from_le_bytes(tiff[8..10].try_into().unwrap()) as usize;
        let value = |key| {
            (0..tags)
                .find_map(|i| {
                    let at = 10 + i * 12;
                    (u16::from_le_bytes(tiff[at..at + 2].try_into().unwrap()) == key).then(|| {
                        u32::from_le_bytes(tiff[at + 8..at + 12].try_into().unwrap()) as usize
                    })
                })
                .unwrap()
        };
        &tiff[value(273)..value(273) + value(279)]
    }

    #[test]
    fn adr0087_i2_pdf_separates_finish_roles_and_decodes_names() {
        let pdf = page_pdf(
            "0 0 4 1",
            &format!(
                "/ColorSpace << /OP [/Separation /OP#20Varnish /DeviceCMYK {MAGENTA}] /PE [/Separation /Pseudo#20#C3#A9 /DeviceCMYK {MAGENTA}] >>"
            ),
            "/OP cs 1 scn 0 0 2 1 re f /PE cs .5 scn 2 0 2 1 re f",
            &[],
        );
        let entries = concat!(
            r#"{"name":"OP Varnish","role":"op-varnish","cmyk":[0,65535,0,0],"maxUm":null},"#,
            r#"{"name":"Pseudo \u00e9","role":"pseudo-emboss","cmyk":[0,65535,0,0],"maxUm":null}"#
        );
        let manifest = platefile(&pdf, entries);
        let job = tiff_job(&[b"OP Varnish", "Pseudo é".as_bytes()]);
        let profile = fixture_proof_profile();
        let options = PdfRipOptions {
            profile: Some(&profile),
            ..Default::default()
        };
        let pages = job
            .render_pdf(&pdf, Some(manifest.as_bytes()), options)
            .unwrap();
        assert_eq!(pages.len(), 1);
        assert_eq!(pages[0].plates.len(), 6);
        assert_eq!(pages[0].plates[4].path, "1/4f50205661726e697368.tiff");
        assert_eq!(pages[0].plates[5].path, "1/50736575646f20c3a9.tiff");
        assert_eq!(output_pixels(&pages[0].plates[4].tiff), &[255, 255, 0, 0]);
        assert_eq!(output_pixels(&pages[0].plates[5].tiff), &[0, 0, 128, 128]);
        let wrong = platefile(&pdf, &entries.replace("OP Varnish", "OP varnish"));
        assert!(
            job.render_pdf(&pdf, Some(wrong.as_bytes()), options)
                .is_err()
        );
        let wrong = platefile(&pdf, &entries.replace("65535", "65534"));
        assert!(
            job.render_pdf(&pdf, Some(wrong.as_bytes()), options)
                .is_err()
        );
        assert!(job.render_pdf(&pdf, None, options).is_err());
    }

    #[test]
    fn adr0087_i2_illustrator_fixtures_produce_independent_tiffs() {
        let pdf = include_bytes!("../../docs/research/fixtures/2026-12-13-books.pdf");
        let names = ["DIC 1", "PANTONE 185 C", "PANTONE 185 U", "PANTONE 185 c"];
        let entries = names
            .map(|name| {
                format!(r#"{{"name":"{name}","role":"spot","cmyk":[0,65535,0,0],"maxUm":null}}"#)
            })
            .join(",");
        let manifest = platefile(pdf, &entries);
        let profile = fixture_proof_profile();
        let pages = tiff_job(&names.map(str::as_bytes))
            .render_pdf(
                pdf,
                Some(manifest.as_bytes()),
                PdfRipOptions {
                    profile: Some(&profile),
                    ..Default::default()
                },
            )
            .unwrap();
        assert_eq!(pages[0].plates.len(), 8);
        for (column, x) in [100, 270, 440, 610].into_iter().enumerate() {
            let tiff = &pages[0].plates[4 + column].tiff;
            assert_eq!(output_pixels(tiff)[65 * 710 + x], 255);
            assert_eq!(output_pixels(tiff)[295 * 710 + x], 128);
        }
    }

    #[test]
    fn adr0087_i3_pdf_x4_rejects_production_input_before_returning_tiffs() {
        let profile = fixture_proof_profile();
        let options = PdfRipOptions {
            profile: Some(&profile),
            mode: RipMode::PdfX4,
            ..Default::default()
        };
        let job = tiff_job(&[]);
        let pdf = page_pdf_x4(
            "/ExtGState << /Bad << /HT << /HalftoneType 6 >> >> >>",
            "0 0 1 1 re f",
        );
        let error = job.render_pdf(&pdf, None, options).unwrap_err();
        assert!(error.message().contains("HalftoneType"));
        let pdf = page_pdf_x4(
            "/ExtGState << /HT1 << /HT << /HalftoneType 1 >> >> >>",
            "0 0 1 1 re f",
        );
        let pages = job.render_pdf(&pdf, None, options).unwrap();
        assert!(pages[0].ignored_embedded_halftone);
        assert_eq!(pages[0].plates.len(), 4);
    }

    #[test]
    fn adr0101_i3_pdf_x4_rip_uses_the_catalog_profile() {
        let job = tiff_job(&[]);
        let pdf =
            page_pdf_x4_with_page_intent("", "0 0 1 1 re f", "/OutputIntents [<< /S /GTS_PDFX >>]");
        let strict = PdfRipOptions {
            mode: RipMode::PdfX4,
            ..Default::default()
        };
        assert!(job.render_pdf(&pdf, None, strict).is_ok());
        assert!(
            job.render_pdf(&pdf, None, PdfRipOptions::default())
                .unwrap_err()
                .message()
                .contains("DestOutputProfile")
        );

        let mut other = fixture_proof_profile();
        other[80] ^= 1;
        let explicit = PdfRipOptions {
            profile: Some(&other),
            ..strict
        };
        assert!(
            job.render_pdf(&pdf, None, explicit)
                .unwrap_err()
                .message()
                .contains("cannot replace the Catalog output profile")
        );
    }

    #[test]
    fn adr0087_i3_a_late_pdf_page_error_returns_no_tiff_set() {
        let streams = [b"0 0 1 1 re f".as_slice(), b"/Missing sh"].map(|ops| {
            let mut buffer = format!("<< /Length {} >>\nstream\n", ops.len()).into_bytes();
            buffer.extend(ops);
            buffer.extend_from_slice(b"\nendstream");
            buffer
        });
        let pdf = crate::pdf::tests::build_pdf_bytes(
            &[
                b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
                b"<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 /MediaBox [0 0 1 1] >>".to_vec(),
                b"<< /Type /Page /Parent 2 0 R /Contents 5 0 R >>".to_vec(),
                b"<< /Type /Page /Parent 2 0 R /Contents 6 0 R >>".to_vec(),
                streams[0].clone(),
                streams[1].clone(),
            ],
            "",
        );
        let profile = fixture_proof_profile();
        let job = tiff_job(&[]);
        let opts = PdfRipOptions {
            profile: Some(&profile),
            ..Default::default()
        };
        let error = job.render_pdf(&pdf, None, opts).unwrap_err();
        assert_eq!(error.page(), Some(2));
        assert!(error.message().contains("shading") || error.message().contains("Shading"));
    }

    #[test]
    fn adr0087_i3_conflicting_definitions_and_missing_colorants_are_rejected() {
        let profile = fixture_proof_profile();
        let opts = PdfRipOptions {
            profile: Some(&profile),
            mode: RipMode::PdfX4,
            ..Default::default()
        };
        let job = tiff_job(&[b"Spot"]);
        let resources = format!(
            "/ColorSpace << /First [/Separation /Spot /DeviceCMYK {MAGENTA}] /Second [/Separation /Spot /DeviceCMYK {}] >>",
            MAGENTA.replace("/N 1", "/N 2")
        );
        let duplicate = page_pdf_x4(&resources, "/First cs 1 scn 0 0 1 1 re f");
        let manifest = platefile(
            &duplicate,
            r#"{"name":"Spot","role":"spot","cmyk":[0,65535,0,0],"maxUm":null}"#,
        );
        let err = job
            .render_pdf(&duplicate, Some(manifest.as_bytes()), opts)
            .unwrap_err();
        assert!(err.message().contains("conflicting Separation definitions"));

        let resources = format!("/ColorSpace << /N [/DeviceN [/Spot] /DeviceCMYK {MAGENTA}] >>");
        let missing = page_pdf_x4(&resources, "/N cs 1 scn 0 0 1 1 re f");
        let manifest = platefile(
            &missing,
            r#"{"name":"Spot","role":"spot","cmyk":[0,65535,0,0],"maxUm":null}"#,
        );
        let err = job
            .render_pdf(&missing, Some(manifest.as_bytes()), opts)
            .unwrap_err();
        assert!(err.message().contains("DeviceN Colorants is missing Spot"));
    }

    #[test]
    fn adr0087_i3_all_in_the_finishing_output_box_is_rejected() {
        let profile = fixture_proof_profile();
        let job = tiff_job(&[b"Finish"]);
        let resources = format!(
            "/ColorSpace << /All [/Separation /All /DeviceCMYK {MAGENTA}] /Finish [/Separation /Finish /DeviceCMYK {MAGENTA}] >>",
        );
        let pdf = page_pdf(
            "0 0 4 1] /CropBox [1 0 4 1",
            &resources,
            "/All cs 1 scn 0 0 1 1 re f /Finish cs 1 scn 1 0 1 1 re f",
            &[],
        );
        let manifest = platefile(
            &pdf,
            r#"{"name":"Finish","role":"varnish","cmyk":[0,65535,0,0],"maxUm":null}"#,
        );
        let opts = PdfRipOptions {
            profile: Some(&profile),
            ..Default::default()
        };
        let err = job
            .render_pdf(&pdf, Some(manifest.as_bytes()), opts)
            .unwrap_err();
        assert!(err.message().contains("Separation All"));
        let cropped = PdfRipOptions {
            page_box: crate::pdf::PageBox::Crop,
            ..opts
        };
        let pages = job
            .render_pdf(&pdf, Some(manifest.as_bytes()), cropped)
            .unwrap();
        assert_eq!(output_pixels(&pages[0].plates[4].tiff), &[255, 0, 0]);
    }

    #[test]
    fn adr0151_i1_a_thin_line_on_a_finishing_plate() {
        let profile = fixture_proof_profile();
        let resources =
            format!("/ColorSpace << /Finish [/Separation /Finish /DeviceCMYK {MAGENTA}] >>");
        let pdf = page_pdf(
            "0 0 4 1",
            &resources,
            "/Finish cs 1 scn 2.7 0 .01 1 re f",
            &[],
        );
        let manifest = platefile(
            &pdf,
            r#"{"name":"Finish","role":"varnish","cmyk":[0,65535,0,0],"maxUm":null}"#,
        );
        let options = PdfRipOptions {
            profile: Some(&profile),
            ..Default::default()
        };
        let pages = tiff_job(&[b"Finish"])
            .render_pdf(&pdf, Some(manifest.as_bytes()), options)
            .unwrap();
        assert_eq!(output_pixels(&pages[0].plates[4].tiff), &[0, 0, 255, 0]);
    }

    #[test]
    fn adr0087_i3_plate_file_rejects_bad_height_and_duplicate_fields() {
        let pdf = b"test digest";
        let valid = platefile(
            pdf,
            r#"{"name":"Height","role":"height","cmyk":[0,0,0,65535],"maxUm":500}"#,
        );
        assert_eq!(
            PlateFile::parse(valid.as_bytes()).unwrap().plates[b"Height".as_slice()].max_um,
            Some(500)
        );
        assert!(PlateFile::parse(valid.replace("500", "0").as_bytes()).is_err());
        assert!(
            PlateFile::parse(
                valid
                    .replace(r#""maxUm":500"#, r#""maxUm":500,"maxUm":20"#)
                    .as_bytes()
            )
            .is_err()
        );
    }

    #[test]
    fn adr0140_i2_other_text_keeps_the_same_tiffs() {
        let profile = fixture_proof_profile();
        let job = tiff_job(&[]);
        for case in production_text::cases() {
            if case.error.is_some() {
                continue;
            }
            let pdf = case.pdf(&profile);
            let doc = crate::pdf::Document::parse(&pdf).unwrap();
            let session = crate::render::Session::new(&doc, 72).unwrap();
            let mut expected: Vec<_> = (0..case.pages.len())
                .map(|page| {
                    let (planar, geometry) =
                        session.render_separations(page, Some(&profile)).unwrap();
                    let (width, height) = (geometry.width as u32, geometry.height as u32);
                    let tiles: Vec<_> = planar
                        .planes
                        .iter()
                        .map(|plane| [tile(0, 0, width, height, &plane.samples)])
                        .collect();
                    let planes: Vec<_> = planar
                        .planes
                        .iter()
                        .zip(&tiles)
                        .map(|(plane, tiles)| Plane {
                            name: &plane.name,
                            tiles,
                        })
                        .collect();
                    job.encode_page(page + 1, width, height, &planes, None)
                        .unwrap()
                })
                .collect();
            for mode in [RipMode::Pdf, RipMode::PdfX4] {
                let options = PdfRipOptions {
                    mode,
                    ..Default::default()
                };
                let pages = job.render_pdf(&pdf, None, options);
                // Where an edge has a share of the ink on the separations,
                // the RIP has all of it or none (docs/adr/0151).
                let plates = pages.iter().flatten().flat_map(|page| &page.plates);
                for (edged, plate) in expected
                    .iter_mut()
                    .flat_map(|page| &mut page.plates)
                    .zip(plates)
                {
                    let start = edged.tiff.len() - output_pixels(&edged.tiff).len();
                    assert_eq!(&edged.tiff[start..], output_pixels(&edged.tiff));
                    for (sample, &new) in edged.tiff[start..].iter_mut().zip(&plate.tiff[start..]) {
                        if (1..255).contains(sample) && [0, 255].contains(&new) {
                            *sample = new;
                        }
                    }
                }
                assert!(pages.as_ref() == Ok(&expected), "{}: {mode:?}", case.name);
            }
        }
    }

    #[test]
    fn adr0140_i5_hidden_content_is_checked_as_visible() {
        use production_text::{hide, show, show_in_mode};

        let profile = fixture_proof_profile();
        let job = tiff_job(&[]);
        let result = |content: String| {
            let pdf = production_text::pdf(&profile, &[content]);
            job.render_pdf(&pdf, None, PdfRipOptions::default())
                .map(drop)
                .map_err(|error| error.message().to_owned())
        };
        for (visible, hidden, fails) in [
            (show("I", "<0000>"), None, true),
            ("/V Do".to_owned(), Some("/O Do".to_owned()), true),
            (show("H", "( )"), None, true),
            (show("H", "(A)"), None, true),
            (show("T", "(A)"), None, true),
            (show_in_mode(3, "H", "(A)"), None, false),
        ] {
            let hidden = hidden.unwrap_or_else(|| hide(&visible));
            let expected = result(visible);
            assert_eq!(expected.is_err(), fails, "{hidden}");
            assert_eq!(result(hidden.clone()), expected, "{hidden}");
        }
    }
}

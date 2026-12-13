use crate::color::fixture_proof_profile;
use crate::pdf::Document;
use crate::render::{Session, tests::page_pdf};

const TINT: &str = "<< /FunctionType 2 /Domain [0 1] /C0 [0 0 0 0] /C1 [0 1 0 0] /N 1 >>";

#[test]
fn adr0086_a1_knockout_overprint_and_reserved_colorants() {
    let data = page_pdf(
        "0 0 5 1",
        &format!(
            "/ColorSpace << /A [/Separation /Spot#20A /DeviceCMYK {TINT}] \
             /B [/Separation /Spot#20B /DeviceCMYK {TINT}] \
             /All [/Separation /All /DeviceCMYK {TINT}] \
             /None [/Separation /None /DeviceCMYK {TINT}] >> \
             /ExtGState << /Over << /OP true /OPM 1 >> /Over0 << /op true /OPM 0 >> >>"
        ),
        "1 0 0 0 k 0 0 5 1 re f \
         q /A cs 1 scn 0 0 2 1 re f Q \
         q /Over gs 0 0 0 1 k 1 0 2 1 re f Q \
         q /Over0 gs /B cs .5 scn 2 0 1 1 re f Q \
         q /All cs .25 scn 3 0 1 1 re f Q \
         q /None cs 1 scn 4 0 1 1 re f Q",
        &[],
    );
    let doc = Document::parse(&data).unwrap();
    let session = Session::new(&doc, 72).unwrap();
    let (page, _) = session
        .render_separations(0, Some(&fixture_proof_profile()))
        .unwrap();
    let name = |i: usize| page.planes[i].name.as_slice();
    assert_eq!(
        [name(0), name(1), name(2), name(3), name(4), name(5)],
        [b"C" as &[u8], b"M", b"Y", b"K", b"Spot A", b"Spot B"]
    );
    assert_eq!(page.planes[0].samples, [0, 0, 65535, 16384, 65535]);
    assert_eq!(page.planes[1].samples, [0, 0, 0, 16384, 0]);
    assert_eq!(page.planes[2].samples, [0, 0, 0, 16384, 0]);
    assert_eq!(page.planes[3].samples, [0, 65535, 65535, 16384, 0]);
    assert_eq!(page.planes[4].samples, [65535, 65535, 0, 16384, 0]);
    assert_eq!(page.planes[5].samples, [0, 0, 32768, 16384, 0]);
}

#[test]
fn adr0088_a1_geometry() {
    let data = page_pdf("-1 -2 4 3", "", "1 0 0 0 k 0 0 2 2 re f", &[]);
    let doc = Document::parse(&data).unwrap();
    let session = Session::new(&doc, 100).unwrap();
    let (_, regular) = session.render_geometry_v1(0).unwrap();
    let (planar, separated) = session
        .render_separations(0, Some(&fixture_proof_profile()))
        .unwrap();
    assert_eq!(
        (planar.width, planar.height),
        (regular.width, regular.height)
    );
    assert_eq!(regular, separated);
}

#[test]
fn adr0086_i6_missing_output_condition_is_an_error() {
    let data = page_pdf("0 0 1 1", "", "0 0 1 1 re f", &[]);
    let doc = Document::parse(&data).unwrap();
    let session = Session::new(&doc, 72).unwrap();
    let error = session.render_separations(0, None).err().unwrap();
    assert!(error.message().contains("output intent"), "{error}");
}

#[test]
fn adr0086_a1_illustrator_spot_names_keep_their_independent_planes() {
    let data = include_bytes!("../../../docs/research/fixtures/2026-12-13-books.pdf");
    let doc = Document::parse(data).unwrap();
    let session = Session::new(&doc, 72).unwrap();
    let (page, _) = session
        .render_separations(0, Some(&fixture_proof_profile()))
        .unwrap();
    let names = [
        b"DIC 1" as &[u8],
        b"PANTONE 185 C",
        b"PANTONE 185 U",
        b"PANTONE 185 c",
    ];
    assert_eq!(
        page.planes
            .iter()
            .skip(4)
            .map(|plane| plane.name.as_slice())
            .collect::<Vec<_>>(),
        names
    );
    for (column, x) in [100, 270, 440, 610].into_iter().enumerate() {
        for (y, cyan, spot) in [(65, 0, 65535), (180, 65535, 65535), (295, 65535, 32768)] {
            let sample = y * page.width + x;
            assert_eq!(page.planes[0].samples[sample], cyan);
            for (i, plane) in page.planes.iter().enumerate().skip(1) {
                let expected = if i == 4 + column { spot } else { 0 };
                assert_eq!(plane.samples[sample], expected, "plate {i}, x {x}, y {y}");
            }
        }
    }
}

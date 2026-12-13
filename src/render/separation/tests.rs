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
    let data = crate::pdf::tests::build_pdf(
        &[
            "<< /Type /Catalog /Pages 2 0 R >>",
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
            "<< /Type /Page /Parent 2 0 R /MediaBox [-5 -5 5 5] /CropBox [-1 -2 4 3] /Rotate 90 /UserUnit 1.25 /Contents 4 0 R >>",
            "<< /Length 22 >>\nstream\n1 0 0 0 k 0 0 2 2 re f\nendstream",
        ],
        "",
    );
    let doc = Document::parse(&data).unwrap();
    let pages = doc
        .pages_with_box(std::num::NonZeroUsize::MIN, crate::pdf::PageBox::Crop)
        .unwrap();
    let session = Session::from_pages(&doc, &pages, 100);
    let (_, regular) = session.render_geometry_v1(0).unwrap();
    let (planar, separated) = session
        .render_separations(0, Some(&fixture_proof_profile()))
        .unwrap();
    assert_eq!(
        (planar.width, planar.height),
        (regular.width, regular.height)
    );
    assert_eq!(regular.rotate, 90);
    assert_eq!(regular.dpi, 100);
    assert_eq!(
        regular.bounds,
        [-1, -2, 4, 3].map(|v| crate::fixed::Fixed::from_int(v).unwrap())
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

fn proof_profile_with_black() -> Vec<u8> {
    let mut profile = fixture_proof_profile();
    let tag = u32::from_be_bytes(profile[148..152].try_into().unwrap()) as usize;
    // The first B2A1 vertex starts after the header and the three pairs
    // of input samples. The forward transform maps these inputs below D50.
    profile[tag + 64..tag + 72].copy_from_slice(&[32, 0, 32, 0, 32, 0, 32, 0]);
    profile
}

#[test]
fn adr0086_a2_paper_and_black_are_independent_settings() {
    use crate::color::{DisplaySpace, Simulation};

    let bytes = page_pdf("0 0 2 1", "", ".125 .125 .125 .125 k 0 0 1 1 re f", &[]);
    let doc = Document::parse(&bytes).unwrap();
    let session = Session::new(&doc, 72).unwrap();
    let (page, _) = session
        .render_proof_page(0, Some(&proof_profile_with_black()))
        .unwrap();
    let visible = [true; 4];
    let image = |paper_white, black_ink| {
        page.image(
            &visible,
            Simulation {
                paper_white,
                black_ink,
            },
            DisplaySpace::Srgb,
        )
        .unwrap()
        .rgba
    };
    let default = image(false, false);
    assert_eq!(default, [0, 0, 0, 255, 255, 255, 255, 255]);
    let black = image(false, true);
    assert!(black[..3].iter().all(|&value| value > 0));
    assert_eq!(black[4..], [255; 4]);
    let paper = image(true, false);
    assert_eq!(paper, image(true, true));
    assert_ne!(paper[4..], [255; 4]);
}

#[test]
fn adr0086_i2_i3_hidden_spots_leave_the_planes_and_the_paper_alone() {
    use crate::color::{DisplaySpace, Simulation};

    let tint = "<< /FunctionType 2 /Domain [0 1] /C0 [1] /C1 [.5] /N 1 >>";
    let bytes = page_pdf(
        "0 0 2 1",
        &format!(
            "/ColorSpace << /A [/Separation /A /DeviceGray {tint}] /B [/Separation /B /DeviceGray {tint}] >> \
             /ExtGState << /Together << /op true >> >>"
        ),
        "/Together gs /A cs 1 scn 0 0 1 1 re f /B cs 1 scn 0 0 1 1 re f",
        &[],
    );
    let doc = Document::parse(&bytes).unwrap();
    let session = Session::new(&doc, 72).unwrap();
    let (page, _) = session
        .render_proof_page(0, Some(&proof_profile_with_black()))
        .unwrap();
    let display = |a, b| {
        page.image(
            &[false, false, false, false, a, b],
            Simulation {
                paper_white: false,
                black_ink: true,
            },
            DisplaySpace::Srgb,
        )
        .unwrap()
    };
    let invisible = display(false, false);
    let single = display(true, false);
    let double = display(true, true);
    assert_eq!(invisible.rgba, [255; 8]);
    assert_eq!(single.rgba, display(false, true).rgba);
    assert!(
        double.rgba[..3]
            .iter()
            .zip(&single.rgba)
            .all(|(two, one)| two < one)
    );
    assert_eq!(double.rgba[4..], [255; 4]);
    assert!(!invisible.approximates_spots);
    assert!(double.approximates_spots);
    assert_eq!(page.planar().planes[4].samples, [65535, 0]);
    assert_eq!(page.planar().planes[5].samples, [65535, 0]);
}

#[test]
fn adr0086_i6_an_unreadable_input_profile_is_not_substituted_in_a_proof() {
    let bytes = page_pdf(
        "0 0 2 1",
        "/ColorSpace << /Input [/ICCBased 5 0 R] >>",
        "/Input cs .3 .4 .5 sc 0 0 2 1 re f",
        &["<< /N 3 /Alternate /DeviceRGB /Length 4 >>\nstream\nthis\nendstream"],
    );
    let doc = Document::parse(&bytes).unwrap();
    let session = Session::new(&doc, 72).unwrap();
    assert!(session.render(0).is_ok());
    let error = session
        .render_proof_page(0, Some(&fixture_proof_profile()))
        .err()
        .unwrap();
    assert!(
        error
            .message()
            .contains("ICCBased profile cannot be used for proofing"),
        "{error}"
    );
}

#[test]
fn adr0086_a1_sampled_cmyk_black_overprints_without_opm1_zero_preservation() {
    let resources = format!(
        "/ColorSpace << /Spot [/Separation /Spot /DeviceCMYK {TINT}] >> \
         /ExtGState << /Over << /op true /OPM 1 >> >> /XObject << /Image 5 0 R >>"
    );
    let image = "<< /Type /XObject /Subtype /Image /Width 1 /Height 1 \
                 /ColorSpace /DeviceCMYK /BitsPerComponent 8 /Filter /ASCIIHexDecode /Length 9 >>\n\
                 stream\n000000ff>\nendstream";
    let bytes = page_pdf(
        "0 0 2 1",
        &resources,
        "1 0 0 0 k 0 0 2 1 re f /Over gs /Spot cs 1 scn 0 0 2 1 re f /Image Do",
        &[image],
    );
    let doc = Document::parse(&bytes).unwrap();
    let session = Session::new(&doc, 72).unwrap();
    let (page, _) = session
        .render_separations(0, Some(&fixture_proof_profile()))
        .unwrap();
    assert_eq!(page.planes[0].samples, [0, 65535]);
    assert_eq!(page.planes[3].samples, [65535, 0]);
    assert_eq!(page.planes[4].samples, [65535, 65535]);
}

#[test]
fn adr0086_a1_overprint_in_a_direct_cmyk_group() {
    let resources = format!(
        "/ColorSpace << /Spot [/Separation /Spot /DeviceCMYK {TINT}] >> \
         /ExtGState << /Over << /op true /OPM 1 >> >> /XObject << /Form 5 0 R >>"
    );
    let ops = "/Over gs 0 0 0 1 k 0 0 1 1 re f";
    for isolated in [false, true] {
        let form = format!(
            "<< /Type /XObject /Subtype /Form /BBox [0 0 1 1] \
                 /Group << /S /Transparency /CS /DeviceCMYK /I {isolated} >> \
                 /Length {} >>\nstream\n{ops}\nendstream",
            ops.len()
        );
        let bytes = page_pdf(
            "0 0 2 1",
            &resources,
            "1 0 0 0 k 0 0 2 1 re f /Over gs /Spot cs 1 scn 0 0 2 1 re f /Form Do",
            &[&form],
        );
        let doc = Document::parse(&bytes).unwrap();
        let session = Session::new(&doc, 72).unwrap();
        let result = session.render_separations(0, Some(&fixture_proof_profile()));
        if isolated {
            assert!(
                result
                    .unwrap_err()
                    .message()
                    .contains("separate compositing")
            );
        } else {
            let (page, _) = result.unwrap();
            assert_eq!(page.planes[0].samples, [65535, 65535]);
            assert_eq!(page.planes[3].samples, [65535, 0]);
            assert_eq!(page.planes[4].samples, [65535, 65535]);
        }
    }
}

#[test]
fn adr0086_a1_contone_keeps_sixteen_bit_samples_and_composites_an_image_mask() {
    let resources = "/XObject << /Image 5 0 R >>";
    let image = "<< /Type /XObject /Subtype /Image /Width 2 /Height 1 \
                 /ColorSpace /DeviceGray /BitsPerComponent 16 /SMask 6 0 R \
                 /Decode [1 0] /Filter /ASCIIHexDecode /Length 9 >>\n\
                 stream\n40014001>\nendstream";
    let mask = "<< /Width 2 /Height 1 /ColorSpace /DeviceGray /BitsPerComponent 8 \
                /Filter /ASCIIHexDecode /Length 5 >>\nstream\nff80>\nendstream";
    let bytes = page_pdf(
        "0 0 2 1",
        resources,
        "2 0 0 1 0 0 cm /Image Do",
        &[image, mask],
    );
    let doc = Document::parse(&bytes).unwrap();
    let session = Session::new(&doc, 72).unwrap();
    let (page, _) = session
        .render_separations(0, Some(&fixture_proof_profile()))
        .unwrap();
    assert_eq!(page.planes[0].samples, [0, 0]);
    assert_eq!(page.planes[3].samples, [16385, 8225]);
}

#[test]
fn adr0086_i6_output_profiles_are_selected_before_validation() {
    let doc_profile = fixture_proof_profile();
    let mut page_profile = doc_profile.clone();
    page_profile[80..84].copy_from_slice(b"test");
    let as_stream = |payload: &[u8]| {
        let mut data = format!("<< /N 4 /Length {} >>\nstream\n", payload.len()).into_bytes();
        data.extend(payload);
        data.extend(b"\nendstream");
        data
    };
    let pdf = |page_intents: &str| {
        crate::pdf::tests::build_pdf_bytes(
            &[
                b"<< /Type /Catalog /Pages 2 0 R /OutputIntents [<< /S /GTS_PDFX /DestOutputProfile 4 0 R >>] >>".to_vec(),
                b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
                format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 2 1] {page_intents} >>").into_bytes(),
                as_stream(&doc_profile),
                as_stream(&page_profile),
                as_stream(b"unreadable ICC profile"),
            ],
            "",
        )
    };
    let selected = |data: &[u8], explicit: Option<&[u8]>| {
        let doc = Document::parse(data).unwrap();
        let session = Session::new(&doc, 72).unwrap();
        session
            .render_proof_page(0, explicit)
            .map(|(proof, _)| proof.profile_sha256())
    };
    let page = pdf("/OutputIntents [<< /S /GTS_PDFX /DestOutputProfile 5 0 R >>]");
    assert_eq!(
        selected(&page, None).unwrap(),
        crate::crypto::sha256(&page_profile)
    );
    assert_eq!(
        selected(&page, Some(&doc_profile)).unwrap(),
        crate::crypto::sha256(&doc_profile)
    );
    assert_eq!(
        selected(&pdf(""), None).unwrap(),
        crate::crypto::sha256(&doc_profile)
    );
    let unreadable = pdf("/OutputIntents [<< /S /GTS_PDFX /DestOutputProfile 6 0 R >>]");
    assert!(
        selected(&unreadable, None)
            .unwrap_err()
            .message()
            .contains("ICC profile")
    );
    assert!(selected(&unreadable, Some(&page_profile)).is_ok());
    let duplicate = pdf(
        "/OutputIntents [<< /S /GTS_PDFX /DestOutputProfile 4 0 R >> << /S /GTS_PDFX /DestOutputProfile 5 0 R >>]",
    );
    assert!(
        selected(&duplicate, None)
            .unwrap_err()
            .message()
            .contains("more than one PDF/X")
    );
}

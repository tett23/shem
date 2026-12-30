use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use super::icc_profile;

#[path = "cover_preview/die.rs"]
mod die;

fn scratch(name: &str) -> PathBuf {
    let path = std::env::temp_dir().join(format!("shem-cover-{}-{name}", std::process::id()));
    std::fs::create_dir_all(&path).unwrap();
    path
}

fn fixture_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/cover-finishing/golem-0697")
}

fn run(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_shem"))
        .args(args)
        .output()
        .unwrap()
}

fn preview(pdf: &Path, json: &Path, png: &Path, options: &[&str]) -> Output {
    let mut args = vec!["cover-preview", "--finishing", json.to_str().unwrap()];
    args.extend(options);
    args.extend([pdf.to_str().unwrap(), png.to_str().unwrap()]);
    run(&args)
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

fn good(output: Output) {
    assert!(output.status.success(), "{}", stderr(&output));
}

fn digest(bytes: &[u8]) -> String {
    shem::rip_input::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn sample_pdf(trim: &str, bleed: &str) -> Vec<u8> {
    page_pdf(
        &format!("/MediaBox [0 -2 18 14] {trim} {bleed} /Rotate 90 /UserUnit 1.25"),
        "1 0 0 0 k 0 -2 18 16 re f",
    )
}

fn page_pdf(attributes: &str, contents: &str) -> Vec<u8> {
    let objects = [
        b"<< /Type /Catalog /Pages 2 0 R /OutputIntents [5 0 R] >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        format!("<< /Type /Page /Parent 2 0 R {attributes} /Contents 4 0 R >>").into_bytes(),
        stream("", contents.as_bytes()),
        b"<< /Type /OutputIntent /S /GTS_PDFX /OutputConditionIdentifier (Fixture) /DestOutputProfile 6 0 R >>".to_vec(),
        stream("/N 4", &icc_profile::fixture_profile()),
    ];
    let mut bytes = b"%PDF-1.6\n".to_vec();
    let mut offsets = Vec::new();
    for (i, object) in objects.iter().enumerate() {
        offsets.push(bytes.len());
        bytes.extend(format!("{} 0 obj\n", i + 1).as_bytes());
        bytes.extend(object);
        bytes.extend_from_slice(b"\nendobj\n");
    }
    let xref = bytes.len();
    bytes.extend(format!("xref\n0 {}\n0000000000 65535 f \n", offsets.len() + 1).as_bytes());
    for offset in offsets {
        bytes.extend(format!("{offset:010} 00000 n \n").as_bytes());
    }
    bytes.extend(
        format!("trailer\n<< /Root 1 0 R /Size 7 >>\nstartxref\n{xref}\n%%EOF\n").as_bytes(),
    );
    bytes
}

fn stream(dictionary: &str, data: &[u8]) -> Vec<u8> {
    let mut bytes = format!("<< {dictionary} /Length {} >>\nstream\n", data.len()).into_bytes();
    bytes.extend_from_slice(data);
    bytes.extend_from_slice(b"\nendstream");
    bytes
}

fn sidecar(pdf: &[u8], finish: &str) -> String {
    format!(
        r#"{{"version":1,"page":1,"pdfSha256":"{}","kind":"cover","finish":"{finish}",
        "trimBox":[3,2,13,10],"bleedBox":[1,0,15,12],"template":false,
        "panels":[{{"kind":"back","box":[3,2,7,10]}},{{"kind":"spine","box":[7,2,9,10]}},
                  {{"kind":"front","box":[9,2,13,10]}}],
        "paper":{{"body":{{"name":"text","weight":{{"grammageGsm":75}}}},
                  "output":{{"name":"cover","weight":{{"kg":110,"widthMm":788,"heightMm":1091,"sheets":1000}}}}}},
        "spine":{{"mode":"explicit","widthMm":1}}}}"#,
        digest(pdf),
    )
}

#[test]
fn adr0112_i1_source_and_panel_validation() {
    let dir = scratch("validation");
    let pdf = dir.join("cover.pdf");
    let json = dir.join("finishing.json");
    let png = dir.join("preview.png");
    let invalid = |bytes: &[u8], data: &str, field: &str| {
        std::fs::write(&pdf, bytes).unwrap();
        std::fs::write(&json, data).unwrap();
        let result = preview(&pdf, &json, &png, &[]);
        assert_eq!(result.status.code(), Some(1), "{}", stderr(&result));
        assert!(
            stderr(&result).contains(&format!("finishing.json: {field}:")),
            "{}",
            stderr(&result)
        );
        assert!(!png.exists());
    };
    let valid = sample_pdf("/TrimBox [3 2 13 10]", "/BleedBox [1 0 15 12]");
    let manifest = sidecar(&valid, "none");
    invalid(
        &valid,
        &manifest.replace(&digest(&valid), &"0".repeat(64)),
        "pdfSha256",
    );
    invalid(
        &valid,
        &manifest.replace("\"page\":1", "\"page\":2"),
        "page",
    );
    invalid(
        &valid,
        &manifest.replace("\"version\":1", "\"version\":3"),
        "version",
    );
    invalid(
        &valid,
        &manifest.replace("[7,2,9,10]", "[6,2,9,10]"),
        "panels[1].box",
    );
    invalid(&valid, &manifest.replace("none", "pp-satin"), "finish");
    let absent = sample_pdf("", "/BleedBox [1 0 15 12]");
    invalid(&absent, &sidecar(&absent, "none"), "trimBox");
    let outside = sample_pdf("/TrimBox [3 2 13 10]", "/BleedBox [-1 0 15 12]");
    invalid(
        &outside,
        &sidecar(&outside, "none").replace("[1,0,15,12]", "[-1,0,15,12]"),
        "bleedBox",
    );
}

#[test]
fn adr0112_i2_guides_follow_render_geometry() {
    let dir = scratch("geometry");
    let pdf = dir.join("cover.pdf");
    let json = dir.join("finishing.json");
    let png = dir.join("preview.png");
    let bytes = sample_pdf("/TrimBox [3 2 13 10]", "/BleedBox [1 0 15 12]");
    std::fs::write(&pdf, &bytes).unwrap();
    std::fs::write(&json, sidecar(&bytes, "none")).unwrap();
    good(preview(
        &pdf,
        &json,
        &png,
        &["--box", "bleed", "--dpi", "95", "--guides"],
    ));
    let guided = shem::image::decode(&std::fs::read(&png).unwrap()).unwrap();
    good(preview(
        &pdf,
        &json,
        &png,
        &["--box", "bleed", "--dpi", "95"],
    ));
    let base = shem::image::decode(&std::fs::read(&png).unwrap()).unwrap();
    assert_eq!((guided.width, guided.height), (20, 24));
    // At Rotate 90, the two PDF x coordinates become y and start at the
    // bleed's left edge. At 95 DPI and UserUnit 1.25 they land in rows 9 and 13.
    for row in [9, 13] {
        assert_ne!(guided.pixel(10, row), base.pixel(10, row));
        assert_eq!(guided.pixel(10, row - 1), base.pixel(10, row - 1));
        assert_eq!(guided.pixel(10, row + 1), base.pixel(10, row + 1));
    }
    assert_eq!(guided.pixel(10, 23), base.pixel(10, 23));
}

/// The separations, the contract proof and the RIP TIFFs of a PDF file.
fn products(pdf: &Path) -> impl PartialEq + std::fmt::Debug + use<> {
    use shem::color::{DisplaySpace, Simulation};
    use shem::pdf::{Document, PageBox};
    use shem::render::Session;
    use shem::rip::{
        Compression, Delivery, GrayDepth, Output as PlateOutput, PdfRipOptions, TiffJob,
    };

    let bytes = std::fs::read(pdf).unwrap();
    let document = Document::parse(&bytes).unwrap();
    let session = Session::new(&document, 48).unwrap();
    let mut profile = icc_profile::fixture_profile();
    // The generic profile maps the PCS origin to no ink, which is white.
    // Map it to pure K instead. The forward fixture maps this vertex to black.
    let offset = u32::from_be_bytes(profile[148..152].try_into().unwrap()) as usize;
    profile[offset + 70..offset + 72].copy_from_slice(&[255, 255]);
    let (proof, _) = session.render_proof_page(0, Some(&profile)).unwrap();
    let confirmed = proof
        .image(&[true; 4], Simulation::default(), DisplaySpace::Srgb)
        .unwrap()
        .png()
        .unwrap();
    let names = [b"C", b"M", b"Y", b"K"];
    let job = TiffJob {
        dpi: 48,
        plates: names
            .iter()
            .map(|name| (name.to_vec(), PlateOutput::Gray(GrayDepth::Eight)))
            .collect(),
        delivery: names
            .iter()
            .map(|name| {
                (
                    name.to_vec(),
                    Delivery {
                        embedded_screen_required: false,
                        compression: Compression::None,
                        accepted_bits: vec![8],
                    },
                )
            })
            .collect(),
    };
    let tiffs = job
        .render_pdf(
            &bytes,
            None,
            PdfRipOptions {
                page_box: PageBox::Media,
                profile: Some(&profile),
                ..Default::default()
            },
        )
        .unwrap();
    (
        session.render_separations(0, Some(&profile)).unwrap().0,
        confirmed,
        tiffs,
    )
}

#[test]
fn adr0112_i3_i4_pp_is_display_only() {
    let dir = scratch("pp");
    let pdf = dir.join("cover.pdf");
    let json = dir.join("finishing.json");
    let png = dir.join("preview.png");
    let bytes = sample_pdf("/TrimBox [3 2 13 10]", "/BleedBox [1 0 15 12]");
    std::fs::write(&pdf, &bytes).unwrap();
    let before = products(&pdf);
    let regular_dir = dir.join("render");
    let render = || {
        good(run(&[
            "render",
            "--box",
            "bleed",
            "--dpi",
            "72",
            pdf.to_str().unwrap(),
            regular_dir.to_str().unwrap(),
        ]));
        std::fs::read(regular_dir.join("page-0001.png")).unwrap()
    };
    let normal_before = render();
    let variants = ["none", "pp-gloss", "pp-matte"].map(|finish| {
        std::fs::write(&json, sidecar(&bytes, finish)).unwrap();
        good(preview(
            &pdf,
            &json,
            &png,
            &["--box", "bleed", "--dpi", "72", "--pp"],
        ));
        std::fs::read(&png).unwrap()
    });
    assert_eq!(variants[0], normal_before);
    assert_ne!(variants[1], variants[0]);
    assert_ne!(variants[2], variants[0]);
    assert_ne!(variants[1], variants[2]);
    let images = variants.map(|data| shem::image::decode(&data).unwrap());
    assert_eq!(images[0].pixel(6, 7), [0, 255, 255]);
    assert_eq!(images[1].pixel(6, 7), [72, 255, 255]);
    assert_eq!(images[2].pixel(6, 7), [45, 255, 255]);
    assert_eq!(images[0].pixel(0, 0), images[1].pixel(0, 0));
    assert_eq!(images[0].pixel(0, 0), images[2].pixel(0, 0));
    good(preview(
        &pdf,
        &json,
        &png,
        &["--box", "bleed", "--dpi", "72", "--guides", "--pp"],
    ));
    assert_eq!(normal_before, render());
    assert_eq!(before, products(&pdf));
}

#[test]
fn adr0112_a3_golem_finishing_fixture() {
    let dir = scratch("producer");
    let root = fixture_root();
    let png = dir.join("preview.png");
    let sums = std::fs::read_to_string(root.join("SHA256SUMS")).unwrap();
    for row in sums.lines() {
        let (sha, name) = row.split_once("  ").unwrap();
        assert_eq!(
            digest(&std::fs::read(root.join(name)).unwrap()),
            sha,
            "{name}"
        );
    }
    for (name, file) in [
        ("cover-right-none", "cover.pdf"),
        ("jacket-left-none", "jacket.pdf"),
        ("jacket-left-pp-gloss", "jacket.pdf"),
        ("jacket-left-pp-matte", "jacket.pdf"),
        ("jacket-right-pp-matte", "jacket.pdf"),
        ("jacket-right-template-pp-gloss", "jacket.pdf"),
        ("jacket-right-template-pp-matte", "jacket.pdf"),
    ] {
        let folder = root.join(name);
        good(preview(
            &folder.join(file),
            &folder.join("finishing.json"),
            &png,
            &["--dpi", "30", "--guides", "--pp"],
        ));
    }
    let guide = |name: &str| {
        let folder = root.join(name);
        good(preview(
            &folder.join("jacket.pdf"),
            &folder.join("finishing.json"),
            &png,
            &["--dpi", "30", "--guides"],
        ));
        std::fs::read(&png).unwrap()
    };
    assert_ne!(guide("jacket-left-none"), guide("jacket-right-pp-matte"));
}

#[test]
fn adr0112_i4_preview_keeps_inputs_at_old_temporary_name() {
    let dir = scratch("temporary-name");
    let pdf = dir.join(".preview.png.tmp");
    let json = dir.join("finishing.json");
    let png = dir.join("preview.png");
    let bytes = sample_pdf("/TrimBox [3 2 13 10]", "/BleedBox [1 0 15 12]");
    std::fs::write(&pdf, &bytes).unwrap();
    std::fs::write(&json, sidecar(&bytes, "pp-gloss")).unwrap();
    good(preview(&pdf, &json, &png, &["--guides", "--pp"]));
    assert_eq!(std::fs::read(&pdf).unwrap(), bytes);
}

//! Covers cut to a die: version 2 of finishing.json (docs/adr/0146).

use std::path::{Path, PathBuf};

use shem::raster::Canvas;

use super::{digest, fixture_root, good, page_pdf, preview, products, run, scratch, stderr};

const TRIM_RECTANGLE: &str = r#"["M",10,10],["L",90,10],["L",90,82],["L",10,82],["Z"]"#;
const SQUARE: &str = r#"["M",20,30],["L",40,30],["L",40,50],["L",20,50],["Z"]"#;

/// Two colors on a page whose trim box is 80 by 72 points (25.4 mm high),
/// which is 80 by 72 pixels at 72 DPI.
fn cover(rotate: u32) -> Vec<u8> {
    page_pdf(
        &format!(
            "/MediaBox [0 0 100 92] /TrimBox [10 10 90 82] /BleedBox [4 4 96 88] /Rotate {rotate}"
        ),
        "1 0 0 0 k 0 0 50 92 re f 0 0 0 0.5 k 50 0 50 92 re f",
    )
}

fn sidecar(pdf: &[u8], finish: &str, die: &str) -> String {
    format!(
        r#"{{"version":2,"page":1,"pdfSha256":"{}","kind":"cover","finish":"{finish}",
        "trimBox":[10,10,90,82],"bleedBox":[4,4,96,88],"template":false,"binding":"left",
        "panels":[{{"kind":"back","box":[10,10,45,82]}},{{"kind":"spine","box":[45,10,55,82]}},
                  {{"kind":"front","box":[55,10,90,82]}}],
        "paper":{{"body":{{"name":"text","weight":{{"grammageGsm":75}}}},
                  "output":{{"name":"cover","weight":{{"grammageGsm":200}}}}}},
        "spine":{{"mode":"explicit","widthMm":3.5}},"die":{die}}}"#,
        digest(pdf),
    )
}

/// The `die` with an outline, windows and corners written as JSON.
fn die(outline: &str, windows: &[&str], corners: &str) -> String {
    let outline = match outline {
        "" => "null".to_owned(),
        commands => format!("[{commands}]"),
    };
    let windows = windows.iter().map(|window| format!("[{window}]"));
    format!(
        r#"{{"outline":{outline},"corners":{corners},"windows":[{}],"plate":null,"pdf":null,"pdfSha256":null}}"#,
        windows.collect::<Vec<_>>().join(",")
    )
}

fn corners(radius: &str, at: &[&str]) -> String {
    let at = at.iter().map(|corner| format!("\"{corner}\""));
    format!(
        r#"{{"radiusMm":{radius},"at":[{}]}}"#,
        at.collect::<Vec<_>>().join(",")
    )
}

/// A cover on disk, previewed with several finishing files.
struct Case {
    dir: PathBuf,
    pdf: PathBuf,
    json: PathBuf,
    png: PathBuf,
}

impl Case {
    fn new(name: &str, pdf: &[u8]) -> Self {
        let dir = scratch(name);
        let case = Self {
            pdf: dir.join("cover.pdf"),
            json: dir.join("finishing.json"),
            png: dir.join("preview.png"),
            dir,
        };
        std::fs::write(&case.pdf, pdf).unwrap();
        case
    }

    fn bytes(&self, manifest: &str, options: &[&str]) -> Vec<u8> {
        std::fs::write(&self.json, manifest).unwrap();
        let mut all = options.to_vec();
        if !options.contains(&"--dpi") {
            all.extend(["--dpi", "72"]);
        }
        good(preview(&self.pdf, &self.json, &self.png, &all));
        std::fs::read(&self.png).unwrap()
    }

    fn image(&self, manifest: &str, options: &[&str]) -> Canvas {
        shem::image::decode(&self.bytes(manifest, options)).unwrap()
    }
}

fn composite(background: [u8; 3], kept: u8, pixel: [u8; 3]) -> [u8; 3] {
    std::array::from_fn(|i| shem::raster::composite(background[i], 255 - kept, pixel[i]))
}

/// A finishing.json of version 1 as version 2.
fn version_2(manifest: &str, binding: &str, die: &str) -> String {
    let version = "\"version\":1";
    assert!(manifest.contains(version));
    manifest.replace(
        version,
        &format!(r#""version":2,"binding":"{binding}","die":{die}"#),
    )
}

fn golem_manifest(name: &str) -> String {
    std::fs::read_to_string(fixture_root().join(name).join("finishing.json")).unwrap()
}

#[test]
fn adr0146_i1_version_1_output_is_unchanged() {
    let dir = scratch("die-version-1");
    let png = dir.join("preview.png");
    // The PNGs of a59c2b1, before the options of the die: trim, trim with
    // the guides and PP, and bleed with both, one after another.
    for (name, file, expected) in [
        (
            "cover-right-none",
            "cover.pdf",
            "841598734196f4cd50c607cd3c6dcab1336e25cb6a46fc90fa6d564de2d0a9b3",
        ),
        (
            "jacket-left-none",
            "jacket.pdf",
            "e781b2578d62264b3e72047d767757d847bf2f88efcf2c5c809de4b29ddf4523",
        ),
        (
            "jacket-left-pp-gloss",
            "jacket.pdf",
            "e0f6711260592893da35f29685146839167ebc58f77edc91f35d47e51208897c",
        ),
        (
            "jacket-left-pp-matte",
            "jacket.pdf",
            "e781b2578d62264b3e72047d767757d847bf2f88efcf2c5c809de4b29ddf4523",
        ),
        (
            "jacket-right-pp-matte",
            "jacket.pdf",
            "d46ba9e912b44511becbff027938edbb24b478bbaae623cc7dcd0cc04ab4dcf3",
        ),
        (
            "jacket-right-template-pp-gloss",
            "jacket.pdf",
            "ca45bd0ff0e593a8de5a01c6dc2b6531d8b098ce208b925777625d9e2623822c",
        ),
        (
            "jacket-right-template-pp-matte",
            "jacket.pdf",
            "ca45bd0ff0e593a8de5a01c6dc2b6531d8b098ce208b925777625d9e2623822c",
        ),
    ] {
        let folder = fixture_root().join(name);
        let json = folder.join("finishing.json");
        for new in [
            &[][..],
            &["--die", "on", "--die-background", "d0D0d0"],
            &["--die", "off", "--die-background", "000000"],
        ] {
            let mut images = Vec::new();
            for old in [
                &["--dpi", "30"][..],
                &["--dpi", "30", "--guides", "--pp"],
                &["--dpi", "30", "--box", "bleed", "--guides", "--pp"],
            ] {
                let output = preview(&folder.join(file), &json, &png, &[old, new].concat());
                let notice = if name.contains("template") || name.starts_with("cover") {
                    format!("shem: {}: design template\n", json.display())
                } else {
                    String::new()
                };
                assert_eq!(stderr(&output), notice, "{name} {new:?}");
                good(output);
                images.extend(std::fs::read(&png).unwrap());
            }
            assert_eq!(digest(&images), expected, "{name} {new:?}");
        }
    }

    // What only version 2 has is refused with the messages of version 1.
    let case = Case::new("die-version-1-errors", &cover(0));
    let valid = sidecar(&cover(0), "none", "null")
        .replace("\"version\":2", "\"version\":1")
        .replace("\"binding\":\"left\",", "")
        .replace(",\"die\":null", "");
    case.bytes(&valid, &[]);
    for (manifest, message) in [
        (
            valid.replace("\"explicit\"", "\"production\""),
            "spine.mode: expected explicit or automatic",
        ),
        (
            valid.replace("\"version\":1", "\"version\":1,\"die\":null"),
            "die: unknown member",
        ),
        (
            valid.replace("\"version\":1", "\"version\":1,\"binding\":\"left\""),
            "binding: unknown member",
        ),
    ] {
        std::fs::write(&case.json, manifest).unwrap();
        let output = preview(&case.pdf, &case.json, &case.png, &["--die", "off"]);
        assert_eq!(output.status.code(), Some(1));
        assert_eq!(
            stderr(&output),
            format!("shem: {}: {message}\n", case.json.display())
        );
    }
}

#[test]
fn adr0146_i2_kept_and_removed_pixels() {
    const GRAY: [u8; 3] = [0xd0, 0x10, 0x40];
    let on = &["--die-background", "D01040"][..];
    let off = &["--die", "off", "--die-background", "D01040"][..];
    let bytes = cover(0);
    let case = Case::new("die-pixels", &bytes);

    // No die, or an outline that is the trim box, keeps everything.
    let plain = case.bytes(&sidecar(&bytes, "none", "null"), &[]);
    let whole = sidecar(&bytes, "none", &die(TRIM_RECTANGLE, &[], "null"));
    assert_eq!(case.bytes(&whole, on), plain);
    assert_eq!(case.bytes(&whole, off), plain);

    // A square window, whose left edge is in the middle of a pixel.
    let square = SQUARE.replace("20,", "20.5,");
    let window = sidecar(&bytes, "none", &die("", &[&square], "null"));
    let base = case.image(&window, off);
    let cut = case.image(&window, on);
    assert_eq!((cut.width, cut.height), (80, 72));
    for y in 0..72 {
        for x in 0..80 {
            let kept = match (x, y) {
                (10, 32..52) => 127,
                (11..30, 32..52) => 0,
                _ => 255,
            };
            assert_eq!(
                cut.pixel(x, y),
                composite(GRAY, kept, base.pixel(x, y)),
                "{x},{y}"
            );
        }
    }

    // The outline of a triangle.
    let triangle = r#"["M",10,10],["L",90,10],["L",10,82],["Z"]"#;
    let triangle = sidecar(&bytes, "none", &die(triangle, &[], "null"));
    let cut = case.image(&triangle, on);
    assert_eq!(cut.pixel(5, 60), base.pixel(5, 60));
    assert_eq!(cut.pixel(70, 5), GRAY);
    let edge = cut.pixel(40, 36);
    assert!(edge != GRAY && edge != base.pixel(40, 36), "{edge:?}");

    // A window past the outline brings nothing back.
    let outside = r#"["M",60,60],["L",90,60],["L",90,82],["L",60,82],["Z"]"#;
    let both = die(
        r#"["M",10,10],["L",90,10],["L",10,82],["Z"]"#,
        &[outside],
        "null",
    );
    let both = case.image(&sidecar(&bytes, "none", &both), on);
    assert_eq!(both.pixel(75, 5), GRAY);

    // Only the top left corner of the page in its own space is round. The
    // rotation of the page moves it clockwise.
    for (rotate, round) in [(0, 0), (90, 1), (180, 2), (270, 3)] {
        let bytes = cover(rotate);
        let case = Case::new(&format!("die-corner-{rotate}"), &bytes);
        let manifest = sidecar(
            &bytes,
            "none",
            &die("", &[], &corners("7.055555", &["topLeft"])),
        );
        let (base, cut) = (case.image(&manifest, off), case.image(&manifest, on));
        let (right, bottom) = (cut.width - 1, cut.height - 1);
        for (index, (x, y)) in [(0, 0), (right, 0), (right, bottom), (0, bottom)]
            .into_iter()
            .enumerate()
        {
            let expected = if index == round {
                GRAY
            } else {
                base.pixel(x, y)
            };
            assert_eq!(cut.pixel(x, y), expected, "{rotate} {index}");
        }
        // The radius is 20 pixels: (20 - 6) √2 is just inside the arc.
        let inward = |at: usize, end: usize| if at == 0 { 7 } else { end - 7 };
        let (x, y) = [(0, 0), (right, 0), (right, bottom), (0, bottom)][round];
        let (x, y) = (inward(x, right), inward(y, bottom));
        assert_eq!(cut.pixel(x, y), base.pixel(x, y), "{rotate}");
    }
}

#[test]
fn adr0146_i3_i4_golden_pixels_in_both_directions() {
    let bytes = cover(90);
    let case = Case::new("die-golden", &bytes);
    let outlines = [
        r#"["M",10,10],["L",90,10],["C",90,60,70,95,50,82],["C",30,70,10,70,10,40],["Z"]"#,
        r#"["M",10,10],["L",10,40],["C",10,70,30,70,50,82],["C",70,95,90,60,90,10],["Z"]"#,
    ];
    let windows = [
        r#"["M",30,30.3],["C",45,30.3,45,55,30,55],["C",15,55,15,30.3,30,30.3],["Z"]"#,
        r#"["M",30,30.3],["C",15,30.3,15,55,30,55],["C",45,55,45,30.3,30,30.3],["Z"]"#,
    ];
    for outline in outlines {
        for window in windows {
            let manifest = sidecar(&bytes, "pp-gloss", &die(outline, &[window], "null"));
            for (options, expected) in [
                (
                    &["--dpi", "95", "--pp"][..],
                    "225db22705e4d1bee634b66f219160237f91da9e7baaf1b69582455ae5633def",
                ),
                (
                    &["--dpi", "95", "--guides", "--box", "bleed"][..],
                    "f83860ac8388bbd05b48d7039588c654e7144bfd2b4614acca70deb1fa7129ce",
                ),
            ] {
                let png = case.bytes(&manifest, options);
                assert_eq!(digest(&png), expected, "{outline} {window} {options:?}");
            }
        }
    }
}

#[test]
fn adr0146_guides_follow_the_die() {
    const TRIM: [u8; 3] = [215, 0, 85];
    const FOLD: [u8; 3] = [0, 85, 200];
    let bytes = cover(0);
    let case = Case::new("die-guides", &bytes);
    let outline = r#"["M",10,10],["L",90,10],["L",90,62],["L",10,62],["Z"]"#;
    let manifest = sidecar(&bytes, "none", &die(outline, &[SQUARE], "null"));
    // The origin of the bleed box is 6 pixels up and left of the trim box.
    for (options, at) in [(&["--box", "bleed"][..], 6), (&[][..], 0)] {
        let guided = case.image(&manifest, &[options, &["--guides"]].concat());
        // The outline is 20 pixels below the top of the trim box. The line
        // is inside of it, and around the window.
        assert_eq!(guided.pixel(at + 5, at + 20), TRIM);
        assert_ne!(guided.pixel(at + 5, at + 19), TRIM);
        assert_ne!(guided.pixel(at + 5, at + 21), TRIM);
        assert_ne!(guided.pixel(at + 5, at), TRIM);
        assert_eq!(guided.pixel(at, at + 60), TRIM);
        assert_eq!(guided.pixel(at + 9, at + 40), TRIM);
        assert_ne!(guided.pixel(at + 10, at + 40), TRIM);
        assert_eq!(guided.pixel(at + 35, at + 60), FOLD);

        // Without the die, the guides are those of version 1.
        let off = case.image(
            &manifest,
            &[options, &["--guides", "--die", "off"]].concat(),
        );
        let none = sidecar(&bytes, "none", "null");
        assert_eq!(off, case.image(&none, &[options, &["--guides"]].concat()));
        assert_eq!(off.pixel(at + 5, at), TRIM);
    }
    // The bleed is not cut.
    let bleed = case.image(&manifest, &["--box", "bleed"]);
    let off = case.image(&manifest, &["--box", "bleed", "--die", "off"]);
    assert_eq!(bleed, off);
}

#[test]
fn adr0146_i5_other_outputs_are_unchanged() {
    let bytes = cover(90);
    let case = Case::new("die-products", &bytes);
    let regular = case.dir.join("render");
    let render = || {
        good(run(&[
            "render",
            "--dpi",
            "72",
            "--box",
            "trim",
            case.pdf.to_str().unwrap(),
            regular.to_str().unwrap(),
        ]));
        std::fs::read(regular.join("page-0001.png")).unwrap()
    };
    let before = (render(), products(&case.pdf));
    let manifest = sidecar(&bytes, "pp-matte", &die(TRIM_RECTANGLE, &[SQUARE], "null"));
    let cut = case.bytes(&manifest, &["--die-background", "102030"]);
    assert_ne!(cut, before.0);
    assert_eq!(case.bytes(&manifest, &["--die", "off"]), before.0);
    case.bytes(&manifest, &["--guides", "--pp"]);
    assert_eq!(before, (render(), products(&case.pdf)));
}

#[test]
fn adr0146_i6_bad_dies_make_no_png() {
    let bytes = cover(0);
    let case = Case::new("die-errors", &bytes);
    let with = |die: &str| sidecar(&bytes, "none", die);
    let outline = |commands: &str| with(&die(commands, &[], "null"));
    let round = |radius: &str, at: &[&str]| with(&die("", &[], &corners(radius, at)));
    let left = |x: &str| {
        outline(&format!(
            r#"["M",{x},10],["L",90,10],["L",90,82],["L",10,82],["Z"]"#
        ))
    };

    for manifest in [
        round("12.7", &["topLeft", "bottomLeft"]),
        round(
            "12.7",
            &["topLeft", "topRight", "bottomRight", "bottomLeft"],
        ),
        round("25.4", &["topLeft"]),
        // Within the rounding of trimBox to four decimals of a point.
        round("25.40003", &["topLeft"]),
        round("12.700015", &["topLeft", "bottomLeft"]),
        left("9.9717"),
        outline(r#"["M",10,10],["C",-500,400,900,400,90,10],["Z"]"#),
        with(&die("", &[SQUARE], &corners("2", &["topLeft"]))),
        with(&die("", &[SQUARE], "null").replace(
            r#""pdf":null,"pdfSha256":null"#,
            &format!(
                r#""pdf":"die.pdf","pdfSha256":"{}""#,
                "0123456789abcdef".repeat(4)
            ),
        )),
    ] {
        case.bytes(&manifest, &[]);
    }

    let production = |thickness: &str, adjustment: &str| {
        with("null").replace(
            r#"{"mode":"explicit","widthMm":3.5}"#,
            &format!(
                r#"{{"mode":"production","widthMm":3.5,"productionPdfSha256":"{}",
                "blockThicknessMm":{thickness},"adjustmentMm":{adjustment}}}"#,
                "0".repeat(64)
            ),
        )
    };
    case.bytes(&production("3.5", "0"), &[]);
    case.bytes(&production("3.8", "-0.3"), &[]);
    std::fs::remove_file(&case.png).unwrap();

    // A control point that has no pixel coordinate stops only the preview
    // that needs it.
    let far = outline(r#"["M",10,10],["C",1,2147483000,1,1,20,20],["Z"]"#);
    std::fs::write(&case.json, far).unwrap();
    let output = preview(&case.pdf, &case.json, &case.png, &[]);
    assert_eq!(output.status.code(), Some(1));
    assert!(stderr(&output).contains("finishing.json: die.outline: "));
    assert!(!case.png.exists());

    let panels_reversed = with("null").replace("\"binding\":\"left\"", "\"binding\":\"right\"");
    let jacket = with(&die("", &[], &corners("2", &["topLeft"])))
        .replace("\"kind\":\"cover\"", "\"kind\":\"jacket\"")
        .replace(
            r#"{"kind":"back","box":[10,10,45,82]}"#,
            r#"{"kind":"backFlap","box":[10,10,20,82]},{"kind":"back","box":[20,10,45,82]}"#,
        )
        .replace(
            r#"{"kind":"front","box":[55,10,90,82]}"#,
            r#"{"kind":"front","box":[55,10,80,82]},{"kind":"frontFlap","box":[80,10,90,82]}"#,
        );
    let window = die("", &[SQUARE], "null");
    for (manifest, field) in [
        (
            round("12.7001", &["topLeft", "bottomLeft"]),
            "die.corners.radiusMm",
        ),
        (round("25.4001", &["topLeft"]), "die.corners.radiusMm"),
        (round("0", &["topLeft"]), "die.corners.radiusMm"),
        (round("2", &[]), "die.corners.at"),
        (round("2", &["topRight", "topLeft"]), "die.corners.at[1]"),
        (round("2", &["topLeft", "topLeft"]), "die.corners.at[1]"),
        (round("2", &["top"]), "die.corners.at[0]"),
        (jacket, "die.corners"),
        (
            with(&die(TRIM_RECTANGLE, &[], &corners("2", &["topLeft"]))),
            "die",
        ),
        (with(&die("", &[], "null")), "die"),
        (left("9.9150"), "die.outline[0]"),
        (left("9.9432"), "die.outline[0]"),
        (
            outline(r#"["M",10,10],["C",10,20,20,30,40,82.1],["Z"]"#),
            "die.outline[1]",
        ),
        (
            with(&die(
                "",
                &[SQUARE, r#"["M",20,9],["L",30,30],["Z"]"#],
                "null",
            )),
            "die.windows[1][0]",
        ),
        (outline(r#"["M",10,10],["L",90,10]"#), "die.outline"),
        (
            outline(r#"["L",10,10],["L",90,10],["Z"]"#),
            "die.outline[0]",
        ),
        (outline(r#"["M",10,10],["Z"]"#), "die.outline"),
        (
            outline(r#"["M",10,10],["L",90,10],["Z"],["M",20,20],["L",30,30],["Z"]"#),
            "die.outline[2]",
        ),
        (outline(r#"["M",10,10],["L",90],["Z"]"#), "die.outline[1]"),
        (
            outline(r#"["M",10,10],["L",90,"10"],["Z"]"#),
            "die.outline[1][2]",
        ),
        (
            with(&window.replace("\"plate\":null", "\"plate\":\"cut\"")),
            "die.plate",
        ),
        (
            with(&window.replace("\"pdf\":null", "\"pdf\":\"die.pdf\"")),
            "die.pdfSha256",
        ),
        (
            with(&window.replace(
                "\"pdfSha256\":null",
                &format!("\"pdfSha256\":\"{}\"", "0".repeat(64)),
            )),
            "die.pdf",
        ),
        (with(&window.replace(",\"plate\":null", "")), "die.plate"),
        (
            with(&window.replace("\"plate\"", "\"extra\":0,\"plate\"")),
            "die.extra",
        ),
        (with("null").replace(",\"die\":null", ""), "die"),
        (with("null").replace("\"binding\":\"left\",", ""), "binding"),
        (with("null").replace("\"left\"", "\"top\""), "binding"),
        (panels_reversed, "binding"),
        (
            with("null").replace("\"kind\":\"cover\"", "\"kind\":\"board\""),
            "kind",
        ),
        (
            with("null").replace("\"version\":2", "\"version\":3"),
            "version",
        ),
        (production("0", "0"), "spine.blockThicknessMm"),
        (
            production("3.5", "0").replace(&"0".repeat(64), "00"),
            "spine.productionPdfSha256",
        ),
    ] {
        std::fs::write(&case.json, &manifest).unwrap();
        // The die is checked even when it is not shown.
        for options in [&[][..], &["--die", "off", "--box", "bleed"]] {
            let output = preview(&case.pdf, &case.json, &case.png, options);
            assert_eq!(output.status.code(), Some(1), "{manifest}");
            assert!(
                stderr(&output).contains(&format!("finishing.json: {field}: ")),
                "{field}: {}",
                stderr(&output)
            );
            assert!(!case.png.exists());
        }
    }
}

#[test]
fn adr0146_die_options_are_checked() {
    let case = Case::new("die-options", &cover(0));
    for options in [
        &["--die", "maybe"][..],
        &["--die"],
        &["--die", "on", "--die", "on"],
        &["--die-background", "FFFFF"],
        &["--die-background", "GGGGGG"],
        &["--die-background", "+FFFFF"],
        &["--die-background", "FFFFFF", "--die-background", "FFFFFF"],
    ] {
        let output = preview(&case.pdf, &case.json, &case.png, options);
        assert_eq!(output.status.code(), Some(64), "{options:?}");
        assert!(stderr(&output).contains("usage: shem cover-preview"));
    }
    let text = |args: &[&str]| String::from_utf8(run(args).stdout).unwrap();
    let human = text(&["cover-preview", "--help"]);
    let ai = text(&["help", "cover-preview", "--ai"]);
    for option in ["--die on|off", "--die-background"] {
        assert!(human.contains(option) && ai.contains(option), "{option}");
    }
    for option in ["\"die\"", "\"die-background\""] {
        assert!(ai.contains(option), "{option}");
    }
}

#[test]
fn adr0146_a1_die_cut_covers() {
    const GRAY: [u8; 3] = [0xd0; 3];
    let dir = scratch("die-covers");
    let json = dir.join("finishing.json");
    let png = dir.join("preview.png");
    let image = |pdf: &Path, manifest: &str, options: &[&str]| {
        std::fs::write(&json, manifest).unwrap();
        let options = [&["--dpi", "72", "--die-background", "D0D0D0"], options].concat();
        good(preview(pdf, &json, &png, &options));
        shem::image::decode(&std::fs::read(&png).unwrap()).unwrap()
    };
    let cover = fixture_root().join("cover-right-none/cover.pdf");
    let jacket = fixture_root().join("jacket-left-none/jacket.pdf");
    let window =
        r#"["M",150,320],["C",196,320,196,220,150,220],["C",104,220,104,320,150,320],["Z"]"#;
    let wave = r#"["M",19.8425,17.0079],["L",742.6772,17.0079],["L",742.6772,400],
        ["C",560,300,200,500,19.8425,400],["Z"]"#;
    let all = ["topLeft", "topRight", "bottomRight", "bottomLeft"];
    // A pixel that is cut off and one that is kept, from the trim box, and
    // one on the line around the kept area, from the bleed box.
    for (pdf, name, binding, die, removed, kept, line) in [
        (
            &cover,
            "cover-right-none",
            "right",
            die("", &[], &corners("10", &all)),
            (1, 1),
            (12, 12),
            (8, 200),
        ),
        (
            &jacket,
            "jacket-left-none",
            "left",
            die(wave, &[], "null"),
            (10, 20),
            (400, 100),
            (8, 200),
        ),
        (
            &cover,
            "cover-right-none",
            "right",
            die("", &[window], "null"),
            (141, 164),
            (90, 164),
            (8, 200),
        ),
    ] {
        let manifest = version_2(&golem_manifest(name), binding, &die);
        let off = image(pdf, &manifest, &["--die", "off"]);
        let cut = image(pdf, &manifest, &[]);
        assert_eq!(cut.pixel(removed.0, removed.1), GRAY, "{die}");
        assert_ne!(off.pixel(removed.0, removed.1), GRAY, "{die}");
        assert_eq!(
            cut.pixel(kept.0, kept.1),
            off.pixel(kept.0, kept.1),
            "{die}"
        );
        let bleed = image(pdf, &manifest, &["--box", "bleed"]);
        let guided = image(pdf, &manifest, &["--box", "bleed", "--guides"]);
        assert_eq!(
            bleed.pixel(line.0 - 6, line.1),
            guided.pixel(line.0 - 6, line.1)
        );
        assert_ne!(bleed.pixel(line.0, line.1), guided.pixel(line.0, line.1));
    }
}

#[test]
fn adr0146_a2_pp_stays_on_the_kept_area() {
    let bytes = cover(0);
    let case = Case::new("die-pp", &bytes);
    let shape = die("", &[SQUARE], &corners("7", &["topLeft", "bottomRight"]));
    let [none, gloss, matte] = ["none", "pp-gloss", "pp-matte"].map(|finish| {
        case.image(
            &sidecar(&bytes, finish, &shape),
            &["--pp", "--die-background", "204060"],
        )
    });
    for (x, y) in [(0, 0), (79, 71), (20, 42)] {
        for image in [&none, &gloss, &matte] {
            assert_eq!(image.pixel(x, y), [0x20, 0x40, 0x60]);
        }
    }
    for (x, y) in [(5, 42), (60, 20), (0, 71)] {
        assert_ne!(gloss.pixel(x, y), matte.pixel(x, y));
        assert_ne!(gloss.pixel(x, y), none.pixel(x, y));
    }
}

#[test]
fn adr0146_a3_production_spine() {
    let dir = scratch("die-production");
    let json = dir.join("finishing.json");
    let png = dir.join("preview.png");
    let pdf = fixture_root().join("jacket-left-pp-gloss/jacket.pdf");
    let explicit = golem_manifest("jacket-left-pp-gloss");
    let spine = r#""spine":{"mode":"explicit","widthMm":5}"#;
    assert!(explicit.contains(spine));
    let production = version_2(&explicit, "left", "null").replace(
        spine,
        &format!(
            r#""spine":{{"mode":"production","widthMm":5,"productionPdfSha256":"{}",
            "blockThicknessMm":4.9,"adjustmentMm":0.1}}"#,
            "a".repeat(64)
        ),
    );
    for options in [
        &["--dpi", "30"][..],
        &["--dpi", "30", "--guides", "--pp"],
        &["--dpi", "30", "--guides", "--pp", "--box", "bleed"],
    ] {
        let [one, two] = [&explicit, &production].map(|manifest| {
            std::fs::write(&json, manifest).unwrap();
            good(preview(&pdf, &json, &png, options));
            std::fs::read(&png).unwrap()
        });
        assert_eq!(one, two, "{options:?}");
    }
}

#[test]
fn adr0146_a4_read_the_version_2_of_golem() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/golem-version-2/cover");
    let dir = scratch("die-golem");
    let png = dir.join("preview.png");
    for name in ["window", "round"] {
        let folder = root.join(name);
        let image = |options: &[&str]| {
            let mut all = vec!["--dpi", "72"];
            all.extend(options);
            good(preview(
                &folder.join("cover.pdf"),
                &folder.join("finishing.json"),
                &png,
                &all,
            ));
            shem::image::decode(&std::fs::read(&png).unwrap()).unwrap()
        };
        let cut = image(&[]);
        let whole = image(&["--die", "off"]);
        assert_eq!((cut.width, cut.height), (whole.width, whole.height));
        // The middle of the window of the front, and the corner of the
        // trim that the die rounds, are cut away; the back is not.
        let pixel = |image: &Canvas, x: usize, y: usize| {
            let at = (y * image.width + x) * 3;
            image.pixels[at..at + 3].to_vec()
        };
        for (x, y, kept) in [(439, 227, false), (1, 1, false), (100, 200, true)] {
            assert_eq!(
                pixel(&cut, x, y) == pixel(&whole, x, y),
                kept,
                "{name}: {x}, {y}"
            );
        }
        image(&["--box", "bleed", "--guides"]);
    }
    std::fs::remove_dir_all(dir).unwrap();
}

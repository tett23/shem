//! The commands on a book with version 2 of plates.json (docs/adr/0145).

use std::fs;
use std::path::Path;

use super::rip_check::json;
use super::rip_cli::{book_pdf, rip, scratch, shem, strip};

/// A book with a foil, a debossing and a die-cutting plate. The die line
/// overprints. The PDF and the JSON are by hand.
fn inputs(directory: &Path) -> [String; 3] {
    let space = |name: &str| {
        format!(
            "/{name} [/Separation /{name} /DeviceCMYK \
             << /FunctionType 2 /Domain [0 1] /C0 [0 0 0 0] /C1 [0 1 0 0] /N 1 >>] "
        )
    };
    let resources = format!(
        "/ColorSpace << {} >> /ExtGState << /OV << /OP true /op true /OPM 1 >> >>",
        ["Foil", "Press", "Die"].map(space).concat()
    );
    let pdf = book_pdf(
        &resources,
        b"1 0 0 0 k 1 0 1 1 re f /Foil cs 1 scn 2 0 1 1 re f /Press cs 1 scn 3 0 1 1 re f \
          /OV gs /Die CS 1 SCN 1 0 3 1 re S",
        b"0 0 0 1 k 1 0 1 1 re f",
    );
    let digest: String = shem::rip_input::digest(&pdf)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    let entry = |name: &str, role: &str, material: &str| {
        format!(
            r#"{{"name":"{name}","role":"{role}","cmyk":[0,65535,0,0],"maxUm":null,"material":{material}}}"#
        )
    };
    let entries = [
        entry("Foil", "foil", r#""金 1 号""#),
        entry("Press", "deboss", "null"),
        entry("Die", "cut", "null"),
    ]
    .join(",");
    let each = |value: &str| {
        ["C", "M", "Y", "K", "Foil", "Press"]
            .map(|name| format!(r#""{name}":{value}"#))
            .join(",")
    };
    let job = format!(
        r#"{{"dpi":72,"box":"crop","plates":{{{}}},"delivery":{{{}}}}}"#,
        each(r#"{"kind":"gray","bits":8}"#),
        each(r#"{"embeddedScreenRequired":false,"compression":"none","acceptedBits":[8]}"#)
    );
    let paths = ["book.pdf", "plates.json", "job.json"].map(|name| directory.join(name));
    fs::write(&paths[0], pdf).unwrap();
    fs::write(
        &paths[1],
        format!(r#"{{"version":2,"pdfSha256":"{digest}","plates":[{entries}]}}"#),
    )
    .unwrap();
    fs::write(&paths[2], job).unwrap();
    paths.map(|path| path.to_str().unwrap().to_owned())
}

#[test]
fn adr0145_a1_rip_a_version_2_book() {
    let directory = scratch("version-2");
    let input = inputs(&directory);
    let output = directory.join("output");
    let warning = format!(
        "shem: {}: warning: plate Die (cut) is not printed; no TIFF was written\n",
        input[0]
    );
    assert_eq!(rip(&input, &output), (0, String::new(), warning));
    for page in ["1", "2"] {
        let mut files: Vec<_> = fs::read_dir(output.join(page))
            .unwrap()
            .map(|file| file.unwrap().file_name().into_string().unwrap())
            .collect();
        files.sort();
        assert_eq!(
            files,
            [
                "43.tiff",
                "466f696c.tiff",
                "4b.tiff",
                "4d.tiff",
                "5072657373.tiff",
                "59.tiff",
            ]
        );
    }
    let plate = |name: &str| fs::read(output.join("1").join(name)).unwrap();
    assert_eq!(strip(&plate("43.tiff")), [255, 0, 0]);
    assert_eq!(strip(&plate("466f696c.tiff")), [0, 255, 0]);
    assert_eq!(strip(&plate("5072657373.tiff")), [0, 0, 255]);
    fs::remove_dir_all(directory).unwrap();
}

#[test]
fn adr0145_a2_rip_check_lists_unprinted_plates() {
    let directory = scratch("version-2-check");
    let input = inputs(&directory);
    let output = directory.join("output");
    assert_eq!(rip(&input, &output).0, 0);
    let plan = directory.join("plan.json");
    fs::write(
        &plan,
        r#"{"version":1,"mode":"pdfx4","plates":["C","M","Y","K","Foil","Press"],"tacPercent":400,
            "checks":[{"id":"set","kind":"plateSet","stage":"input","expected":6}]}"#,
    )
    .unwrap();
    let check = || {
        let (code, out, err) = shem(&[
            "rip-check",
            &input[0],
            "--plates",
            &input[1],
            "--job",
            &input[2],
            "--plan",
            plan.to_str().unwrap(),
            "--output",
            output.to_str().unwrap(),
        ]);
        assert_eq!(err, "");
        (code, out)
    };
    let (code, out) = check();
    assert_eq!(code, 0, "{out}");
    let report = json::parse(out.as_bytes()).unwrap();
    let production = report.object().unwrap()["production"].object().unwrap();
    assert_eq!(
        Some(&production["unprintedPlates"]),
        json::parse(br#"[{"name":"Die","role":"cut"}]"#).as_ref()
    );

    // A TIFF of the die line is an extra plate.
    fs::copy(output.join("1/43.tiff"), output.join("1/446965.tiff")).unwrap();
    let (code, out) = check();
    assert_eq!(code, 1);
    assert!(out.contains("tiff-extra-1-446965"), "{out}");
    fs::remove_dir_all(directory).unwrap();
}

/// The version 2 books that Golem wrote (tests/fixtures/golem-version-2).
fn golem_book(project: &str, pdf: &str) -> [String; 3] {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/golem-version-2")
        .join(project);
    [pdf, "plates.json", "job.json"].map(|name| root.join(name).to_str().unwrap().to_owned())
}

#[test]
fn adr0145_a3_read_the_version_2_of_golem() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/golem-version-2");
    for row in fs::read_to_string(root.join("SHA256SUMS")).unwrap().lines() {
        let (sha, name) = row.split_once("  ").unwrap();
        let digest: String = shem::rip_input::digest(&fs::read(root.join(name)).unwrap())
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        assert_eq!(digest, sha, "{name}");
    }

    let directory = scratch("version-2-golem");
    let files = |output: &Path| {
        let mut files: Vec<_> = fs::read_dir(output.join("1"))
            .unwrap()
            .map(|file| file.unwrap().file_name().into_string().unwrap())
            .collect();
        files.sort();
        files
    };
    let process = ["43.tiff", "4b.tiff", "4d.tiff", "59.tiff"];

    // Two foils, one with a material, and a debossing.
    let foils = golem_book("foils", "foils.pdf");
    let output = directory.join("foils");
    assert_eq!(rip(&foils, &output), (0, String::new(), String::new()));
    let special = [
        "466f696c20476f6c64.tiff",
        "466f696c2053696c766572.tiff",
        "5469746c65204465626f7373.tiff",
    ];
    let mut expected = [&process[..], &special[..]].concat();
    expected.sort_unstable();
    assert_eq!(files(&output), expected);
    for name in special {
        let tiff = fs::read(output.join("1").join(name)).unwrap();
        assert!(strip(&tiff).iter().any(|sample| *sample != 0), "{name}");
    }

    // The line of the die is on a plate that is not printed.
    let panels = golem_book("panels", "die-panels.pdf");
    let output = directory.join("panels");
    let warning = format!(
        "shem: {}: warning: plate Die Cut (cut) is not printed; no TIFF was written\n",
        panels[0]
    );
    assert_eq!(rip(&panels, &output), (0, String::new(), warning));
    assert_eq!(files(&output), process);
    fs::remove_dir_all(directory).unwrap();
}

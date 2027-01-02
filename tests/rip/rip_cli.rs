use std::process::Command;

const RIP_HELP: &str = "使い方: shem rip INPUT.pdf --plates FILE --job FILE --output DIR [--profile [text|json]] [--profile-detail]

  INPUT.pdf      分版する PDF
  --plates FILE  PDF と対応する版の定義
  --job FILE     出力領域、解像度と版ごとの出力条件を持つ JSON
  --output DIR   ページ別の TIFF を書き出すディレクトリ
  --profile [text|json]  フェーズ別時間と確保統計を標準エラーに出力する（既定 SHEM_PROFILE、省略時は text）
  --profile-detail       --profile 有効時に Canvas::fill 等も細粒度計測する（既定 SHEM_PROFILE_DETAIL）
  -h, --help  このヘルプを表示する

shem rip verifies the supported PDF/X-4 input rules before publishing TIFFs.
";

pub(super) fn shem(args: &[&str]) -> (i32, String, String) {
    let process = Command::new(env!("CARGO_BIN_EXE_shem"))
        .args(args)
        .output()
        .unwrap();
    (
        process.status.code().unwrap(),
        String::from_utf8(process.stdout).unwrap(),
        String::from_utf8(process.stderr).unwrap(),
    )
}

#[test]
fn adr0090_a1_help() {
    for flag in ["--help", "-h"] {
        let (status, out, err) = shem(&["rip", flag]);
        assert_eq!((status, out.as_str(), err.as_str()), (0, RIP_HELP, ""));
    }
    assert!(
        shem(&["--help"])
            .1
            .contains("shem rip INPUT.pdf --plates FILE --job FILE --output DIR")
    );
}

#[test]
fn adr0090_a1_help_rejects_missing_and_unknown_arguments() {
    let cases = [
        (&[][..], "INPUT.pdf"),
        (&["--bad"][..], "unknown option --bad"),
        (&["book.pdf"][..], "--plates is required"),
        (&["book.pdf", "--plates"][..], "--plates needs a value"),
        (
            &["book.pdf", "--plates", "plates.json"][..],
            "--job is required",
        ),
        (
            &["book.pdf", "--plates", "plates.json", "--job", "--output"][..],
            "--job needs a value",
        ),
        (
            &["book.pdf", "--plates", "plates.json", "--job", "job.json"][..],
            "--output is required",
        ),
        (
            &[
                "book.pdf",
                "--plates",
                "plates.json",
                "--plates",
                "extra.json",
            ][..],
            "--plates is given twice",
        ),
        (&["book.pdf", "second.pdf"][..], "one INPUT.pdf"),
    ];
    for (args, expected) in cases {
        let mut invocation = vec!["rip"];
        invocation.extend(args);
        let (status, out, err) = shem(&invocation);
        assert_eq!(status, 64, "{args:?}: {err}");
        assert!(out.is_empty(), "{args:?}: {out}");
        assert!(err.contains(expected), "{args:?}: {err}");
        assert!(
            err.contains("使い方: shem rip INPUT.pdf"),
            "{args:?}: {err}"
        );
    }
}

#[path = "../common/icc_profile.rs"]
pub(super) mod icc_profile;

pub(super) fn scratch(name: &str) -> std::path::PathBuf {
    let directory =
        std::env::temp_dir().join(format!("shem-rip-cli-{}-{name}", std::process::id()));
    std::fs::create_dir(&directory).unwrap();
    directory
}

fn production_pdf(second_page: &[u8]) -> Vec<u8> {
    book_pdf(
        concat!(
            "/ColorSpace << /Finish [/Separation /OP#20Varnish /DeviceCMYK ",
            "<< /FunctionType 2 /Domain [0 1] /C0 [0 0 0 0] /C1 [0 1 0 0] /N 1 >>] >> ",
            "/ExtGState << /HT1 << /HT << /HalftoneType 1 >> >> >>"
        ),
        b"1 0 0 0 k 1 0 1 1 re f /Finish cs 1 scn 2 0 2 1 re f",
        second_page,
    )
}

/// A PDF/X-4 book of two pages that share the resources.
pub(super) fn book_pdf(resources: &str, first_page: &[u8], second_page: &[u8]) -> Vec<u8> {
    let stream = |dictionary: &str, data: &[u8]| {
        let mut stream =
            format!("<< {dictionary} /Length {} >>\nstream\n", data.len()).into_bytes();
        stream.extend(data);
        stream.extend_from_slice(b"\nendstream");
        stream
    };
    let xmp = include_bytes!("../../src/rip_input/pdfx4/test-xmp.xml");
    let objects = [
        b"<< /Type /Catalog /Pages 2 0 R /OutputIntents [7 0 R] /Metadata 9 0 R >>".to_vec(),
        format!(
            "<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 /MediaBox [0 0 4 1] /CropBox [1 0 4 1] \
             /Resources << {resources} >> >>"
        )
        .into_bytes(),
        b"<< /Type /Page /Parent 2 0 R /Contents 5 0 R >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /Contents 6 0 R >>".to_vec(),
        stream("", first_page),
        stream("", second_page),
        b"<< /Type /OutputIntent /S /GTS_PDFX /OutputConditionIdentifier (Fixture) /DestOutputProfile 8 0 R >>".to_vec(),
        stream("/N 4", &icc_profile::fixture_profile()),
        stream("/Type /Metadata /Subtype /XML", xmp),
    ];
    let mut pdf = b"%PDF-1.6\n".to_vec();
    let mut offsets = vec![0];
    for (i, object) in objects.into_iter().enumerate() {
        offsets.push(pdf.len());
        pdf.extend(format!("{} 0 obj\n", i + 1).as_bytes());
        pdf.extend(object);
        pdf.extend_from_slice(b"\nendobj\n");
    }
    let xref = pdf.len();
    pdf.extend(format!("xref\n0 {}\n0000000000 65535 f \n", offsets.len()).as_bytes());
    for offset in &offsets[1..] {
        pdf.extend(format!("{offset:010} 00000 n \n").as_bytes());
    }
    pdf.extend(
        format!(
            "trailer\n<< /Root 1 0 R /ID [(0000000000000000)(0000000000000001)] /Size {} >>\nstartxref\n{xref}\n%%EOF\n",
            offsets.len(),
        )
        .as_bytes(),
    );
    pdf
}

fn inputs(directory: &std::path::Path, second_page: &[u8]) -> [String; 3] {
    let paths = ["book.pdf", "plates.json", "job.json"].map(|name| directory.join(name));
    let pdf = production_pdf(second_page);
    let digest: String = shem::rip_input::digest(&pdf)
        .into_iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    std::fs::write(&paths[0], pdf).unwrap();
    std::fs::write(&paths[1], format!(concat!(
        r#"{{"version":1,"pdfSha256":"{digest}","plates":[{{"name":"OP Varnish","role":"op-varnish","#,
        r#""cmyk":[0,65535,0,0],"maxUm":null}}]}}"#,
    ), digest = digest)).unwrap();
    let names = ["C", "M", "Y", "K", "OP Varnish"];
    let plates = names
        .map(|name| format!(r#""{name}":{{"kind":"gray","bits":8}}"#))
        .join(",");
    let delivery = names.map(|name| format!(
        r#""{name}":{{"embeddedScreenRequired":false,"compression":"none","acceptedBits":[8]}}"#
    )).join(",");
    std::fs::write(
        &paths[2],
        format!(r#"{{"dpi":72,"box":"crop","plates":{{{plates}}},"delivery":{{{delivery}}}}}"#,),
    )
    .unwrap();
    paths.map(|path| path.to_str().unwrap().to_owned())
}

pub(super) fn rip(input: &[String; 3], output: &std::path::Path) -> (i32, String, String) {
    shem(&[
        "rip",
        &input[0],
        "--plates",
        &input[1],
        "--job",
        &input[2],
        "--output",
        output.to_str().unwrap(),
    ])
}

pub(super) fn strip(tiff: &[u8]) -> &[u8] {
    assert_eq!(&tiff[..4], b"II*\0");
    let n = u16::from_le_bytes(tiff[8..10].try_into().unwrap()) as usize;
    let value = |key| {
        tiff[10..][..n * 12]
            .as_chunks::<12>()
            .0
            .iter()
            .find(|entry| u16::from_le_bytes(entry[..2].try_into().unwrap()) == key)
            .map(|entry| u32::from_le_bytes(entry[8..12].try_into().unwrap()) as usize)
            .unwrap()
    };
    let start = value(273);
    &tiff[start..start + value(279)]
}

#[test]
fn adr0090_a1_cli_writes_the_complete_pdf_tiff_set() {
    let directory = scratch("complete");
    let input = inputs(&directory, b"0 0 0 1 k 1 0 3 1 re f");
    let output = directory.join("output");
    let (status, out, err) = rip(&input, &output);
    assert_eq!(status, 0, "{err}");
    assert!(out.is_empty());
    assert!(err.contains("embedded halftone ignored"), "{err}");
    for page in 1..=2 {
        assert_eq!(
            std::fs::read_dir(output.join(page.to_string()))
                .unwrap()
                .count(),
            5
        );
    }
    let plate = "4f50205661726e697368.tiff";
    let first = std::fs::read(output.join("1").join(plate)).unwrap();
    let second = std::fs::read(output.join("2").join(plate)).unwrap();
    assert_eq!(strip(&first), &[0, 255, 255]);
    assert_eq!(strip(&second), &[0, 0, 0]);
    assert_eq!(
        strip(&std::fs::read(output.join("1/43.tiff")).unwrap()),
        &[255, 0, 0]
    );

    let (status, _, err) = rip(&input, &output);
    assert_eq!(status, 1);
    assert!(err.contains("output already exists"), "{err}");
    assert_eq!(std::fs::read(output.join("1").join(plate)).unwrap(), first);
    assert_eq!(std::fs::read_dir(&directory).unwrap().count(), 4);
    std::fs::remove_dir_all(directory).unwrap();
}

#[test]
fn adr0090_a1_cli_leaves_no_output_for_a_late_pdf_error() {
    let directory = scratch("late-error");
    let input = inputs(&directory, b"/Missing sh");
    let output = directory.join("output");
    let (status, out, err) = rip(&input, &output);
    assert_eq!(status, 1, "{err}");
    assert!(out.is_empty());
    assert!(err.contains("page 2"), "{err}");
    assert!(!output.exists());
    assert_eq!(std::fs::read_dir(&directory).unwrap().count(), 3);
    std::fs::remove_dir_all(directory).unwrap();
}

#[path = "../common/production_text.rs"]
pub(super) mod production_text;

fn text_pdf(pages: &[String]) -> Vec<u8> {
    production_text::pdf(&icc_profile::fixture_profile(), pages)
}

/// Writes the inputs of a job of the process plates for this PDF.
pub(super) fn text_inputs(directory: &std::path::Path, pdf: &[u8]) -> [String; 3] {
    let paths = ["book.pdf", "plates.json", "job.json"].map(|name| directory.join(name));
    let digest: String = shem::rip_input::digest(pdf)
        .into_iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    std::fs::write(&paths[0], pdf).unwrap();
    std::fs::write(
        &paths[1],
        format!(r#"{{"version":1,"pdfSha256":"{digest}","plates":[]}}"#),
    )
    .unwrap();
    std::fs::write(&paths[2], text_job(&["C", "M", "Y", "K"])).unwrap();
    paths.map(|path| path.to_str().unwrap().to_owned())
}

pub(super) fn text_job(names: &[&str]) -> String {
    let each = |value: &str| {
        names
            .iter()
            .map(|name| format!(r#""{name}":{value}"#))
            .collect::<Vec<_>>()
            .join(",")
    };
    format!(
        r#"{{"dpi":72,"box":"media","plates":{{{}}},"delivery":{{{}}}}}"#,
        each(r#"{"kind":"gray","bits":8}"#),
        each(r#"{"embeddedScreenRequired":false,"compression":"none","acceptedBits":[8]}"#)
    )
}

#[test]
fn adr0140_i1_a_font_violation_publishes_nothing() {
    for (i, case) in production_text::cases().into_iter().enumerate() {
        let directory = scratch(&format!("unembedded-{i}"));
        let input = text_inputs(&directory, &case.pdf(&icc_profile::fixture_profile()));
        let output = directory.join("output");
        let (status, out, err) = rip(&input, &output);
        assert_eq!(out, "", "{}", case.name);
        let published = case.error.is_none();
        assert_eq!(status, i32::from(!published), "{}: {err}", case.name);
        assert_eq!(output.exists(), published, "{}", case.name);
        // No staging directory is left beside the three inputs.
        assert_eq!(
            std::fs::read_dir(&directory).unwrap().count(),
            3 + usize::from(published),
            "{}",
            case.name
        );
        std::fs::remove_dir_all(directory).unwrap();
    }
}

#[test]
fn adr0140_i3_the_first_code_is_reported() {
    let directory = scratch("first-code");
    let output = directory.join("output");
    for case in production_text::cases() {
        let Some(error) = case.error else { continue };
        let input = text_inputs(&directory, &case.pdf(&icc_profile::fixture_profile()));
        let expected = format!("shem: {}: {error}\n", input[0]);
        assert_eq!(
            rip(&input, &output),
            (1, String::new(), expected),
            "{}",
            case.name
        );
    }

    // The checks before the pages, and the plates of an earlier page, win.
    const THAI: &str = "no glyph for code <41> of Courier, which is not embedded";
    const NAMES: &str = "contone, output and delivery plate names must match";
    let thai = production_text::show("T", "(A)");
    let embedded = production_text::show("E", "(A)");
    for (pages, error) in [
        (vec![thai.clone()], format!("page 1: offset 23: {THAI}")),
        (vec![embedded, thai.clone()], format!("page 1: {NAMES}")),
    ] {
        let input = text_inputs(&directory, &text_pdf(&pages));
        std::fs::write(&input[2], text_job(&["C", "M", "Y"])).unwrap();
        let expected = format!("shem: {}: {error}\n", input[0]);
        assert_eq!(rip(&input, &output), (1, String::new(), expected));
    }

    // A violation of the input rules comes before a .notdef.
    let notdef = text_pdf(&[production_text::show("I", "<0000>")]);
    let intent = b"/S /GTS_PDFX ";
    let at = notdef
        .windows(intent.len())
        .position(|bytes| bytes == intent)
        .unwrap();
    let mut other = notdef;
    other[at + intent.len() - 2] = b'A';
    let input = text_inputs(&directory, &other);
    let expected = format!(
        "shem: {}: object 1: PDF/X-4 input violation: output-intents: Catalog OutputIntents \
         must contain exactly one GTS_PDFX dictionary\n",
        input[0]
    );
    assert_eq!(rip(&input, &output), (1, String::new(), expected));

    let input = text_inputs(&directory, &text_pdf(&[thai]));
    let plates = std::fs::read_to_string(&input[1]).unwrap();
    std::fs::write(
        &input[1],
        format!(
            r#"{{"version":1,"pdfSha256":"{}","plates":[]}}"#,
            "0".repeat(64)
        ),
    )
    .unwrap();
    let expected = format!(
        "shem: {}: plates.json PDF SHA-256 does not match the input PDF\n",
        input[0]
    );
    assert_eq!(rip(&input, &output), (1, String::new(), expected));
    std::fs::write(&input[1], plates).unwrap();

    std::fs::create_dir(&output).unwrap();
    std::fs::write(output.join("kept"), b"kept").unwrap();
    let expected = format!("shem: {}: output already exists\n", output.display());
    assert_eq!(rip(&input, &output), (1, String::new(), expected));
    assert_eq!(std::fs::read_dir(&output).unwrap().count(), 1);
    assert_eq!(std::fs::read(output.join("kept")).unwrap(), b"kept");
    std::fs::remove_dir_all(directory).unwrap();
}

#[test]
fn adr0151_i7_rip_check_passes_the_plates_of_rip() {
    const IMAGE: &str = "BI /W 1 /H 1 /BPC 8 /CS /CMYK /F /AHx ID FF000000> EI";
    let directory = scratch("thin-lines");
    let contents = [
        // Lines, the letters of a font, a clip and a narrow image.
        format!(
            "0 0 0 1 K .01 w 1 1 m 50 33 l S 0 w 3.3 1 m 3.3 39 l S \
             {} q 20.3 2 0 30 re W n 0 1 0 0 k 0 0 60 40 re f Q \
             q .05 0 0 30 40.7 5 cm {IMAGE} Q",
            production_text::show("E", "(A)")
        ),
        format!(
            "q {} 0 0 1 0 k 0 0 60 40 re f Q",
            production_text::show_in_mode(7, "E", "(A)")
        ),
    ];
    let input = text_inputs(&directory, &text_pdf(&contents));
    let output = directory.join("output");
    let (status, _, err) = rip(&input, &output);
    assert_eq!(status, 0, "{err}");
    let plate = |page: &str, name: &str| {
        let tiff = std::fs::read(output.join(page).join(name)).unwrap();
        let samples = strip(&tiff).to_vec();
        // Every sample is paper or ink.
        assert!(
            samples.iter().all(|s| [0, 255].contains(s)),
            "{page} {name}"
        );
        samples.iter().filter(|&&s| s == 255).count()
    };
    assert_eq!(plate("1", "43.tiff"), 30);
    assert_eq!(plate("1", "4d.tiff"), 30);
    assert!(plate("1", "4b.tiff") > 49 + 38);
    assert!(plate("2", "59.tiff") > 0);

    let plan = directory.join("plan.json");
    std::fs::write(
        &plan,
        r#"{"version":1,"mode":"pdfx4","plates":["C","M","Y","K"],"tacPercent":400,
            "checks":[{"id":"set","kind":"plateSet","stage":"input","expected":4}]}"#,
    )
    .unwrap();
    let check = || {
        shem(&[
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
        ])
    };
    let (status, out, err) = check();
    assert_eq!((status, err.as_str()), (0, ""), "{out}");

    // The comparison sees one sample that differs.
    let path = output.join("1/43.tiff");
    let mut tiff = std::fs::read(&path).unwrap();
    let at = tiff.len() - strip(&tiff).len();
    assert_eq!(&tiff[at..], strip(&tiff));
    tiff[at] ^= 255;
    std::fs::write(&path, tiff).unwrap();
    assert_eq!(check().0, 1);
    std::fs::remove_dir_all(directory).unwrap();
}

//! Real production fixture using a synthetic profile and fixed expectations.

use super::*;

fn fixture_pdf() -> Vec<u8> {
    let profile = crate::color::fixture_proof_profile();
    let mut stream = format!("<< /Length {} /N 4 >>\nstream\n", profile.len()).into_bytes();
    stream.extend(profile);
    stream.extend_from_slice(b"\nendstream");
    let ops = b"1 0 0 0 k 0 0 1 1 re f";
    let contents = format!(
        "<< /Length {} >>\nstream\n{}\nendstream",
        ops.len(),
        std::str::from_utf8(ops).unwrap()
    );
    crate::pdf::tests::build_pdf_bytes(
        &[
            b"<< /Type /Catalog /Pages 2 0 R /OutputIntents [5 0 R] >>".to_vec(),
            b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
            b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 1 1] /Resources << >> /Contents 4 0 R >>"
                .to_vec(),
            contents.into_bytes(),
            b"<< /Type /OutputIntent /S /GTS_PDFX /DestOutputProfile 6 0 R >>".to_vec(),
            stream,
        ],
        "",
    )
}

fn fixture_job() -> String {
    let names = ["C", "M", "Y", "K"];
    let outputs = names
        .map(|name| format!(r#""{name}":{{"kind":"gray","bits":8}}"#))
        .join(",");
    let limits = names.map(|name| format!(r#""{name}":{{"embeddedScreenRequired":false,"compression":"none","acceptedBits":[8]}}"#)).join(",");
    format!(r#"{{"dpi":72,"box":"media","plates":{{{outputs}}},"delivery":{{{limits}}}}}"#)
}

#[test]
fn adr0092_i3_bit_command_recalculates_planes_and_detects_a_changed_tiff() {
    let root = std::env::temp_dir().join(format!("shem-rip-check-{}", std::process::id()));
    let output = root.join("output");
    std::fs::create_dir_all(&output).unwrap();
    let pdf = fixture_pdf();
    let manifest = format!(
        r#"{{"version":1,"pdfSha256":"{}","plates":[]}}"#,
        hex(&digest(&pdf))
    );
    let job = fixture_job();
    let plan = br#"{"version":1,"mode":"pdf","plates":["C","M","Y","K"],"tacPercent":100,
        "checks":[
            {"id":"ink","kind":"tint16","stage":"contone","point":{"page":1,"plate":"C","x":0,"y":0},"expected":65535},
            {"id":"sample","kind":"sample","stage":"tiff","point":{"page":1,"plate":"C","x":0,"y":0},"expected":255}
        ]}"#;
    let pdf_file = root.join("input.pdf");
    let plates_file = root.join("plates.json");
    let job_file = root.join("job.json");
    let plan_file = root.join("plan.json");
    std::fs::write(&pdf_file, &pdf).unwrap();
    std::fs::write(&plates_file, &manifest).unwrap();
    std::fs::write(&job_file, &job).unwrap();
    std::fs::write(&plan_file, plan).unwrap();
    let spec = Job::parse(job.as_bytes()).unwrap();
    let generated = spec
        .tiff
        .render_pdf(&pdf, Some(manifest.as_bytes()), PdfRipOptions::default())
        .unwrap();
    for plate in &generated[0].plates {
        let path = output.join(&plate.path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, &plate.tiff).unwrap();
    }
    let args = Args {
        pdf: pdf_file.to_str().unwrap(),
        plates: plates_file.to_str().unwrap(),
        job: job_file.to_str().unwrap(),
        plan: plan_file.to_str().unwrap(),
        output: output.to_str().unwrap(),
    };
    let mut out = Vec::new();
    assert_eq!(execute(&args, &mut out).unwrap(), 0);
    let report = json::parse(&out).unwrap();
    assert!(
        report.object().unwrap()["inputs"]
            .object()
            .unwrap()
            .contains_key("profile")
    );
    assert!(
        std::str::from_utf8(&out)
            .unwrap()
            .contains(r#""id":"ink","stage":"contone""#)
    );
    assert!(
        !std::str::from_utf8(&out)
            .unwrap()
            .contains(root.to_str().unwrap())
    );

    let changed = output.join("1/43.tiff");
    let mut bytes = std::fs::read(&changed).unwrap();
    let count = usize::from(u16::from_le_bytes(bytes[8..10].try_into().unwrap()));
    let offset = bytes[10..10 + 12 * count]
        .as_chunks::<12>()
        .0
        .iter()
        .find_map(|tag| {
            (u16::from_le_bytes(tag[..2].try_into().unwrap()) == 273)
                .then(|| u32::from_le_bytes(tag[8..12].try_into().unwrap()) as usize)
        })
        .unwrap();
    bytes[offset] = 254;
    std::fs::write(changed, bytes).unwrap();
    out.clear();
    assert_eq!(execute(&args, &mut out).unwrap(), 1);
    let report = std::str::from_utf8(&out).unwrap();
    assert!(report.contains(
        r#""expected":255,"actual":254,"count":1,"reason":"decoded TIFF samples differ""#
    ));
    assert!(report.contains(r#""status":"mismatch""#));
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn adr0093_a1_report_checks_the_job_screen_ruling_and_phase() {
    let plan = Plan::read(
        br#"{
        "version":1,"mode":"pdf","plates":["C"],"tacPercent":300,
        "offset":{
            "stock":"coated","paper":"test sheet","press":"sheet","inkSet":"test ink",
            "order":["C"],"screens":{"C":{
                "cell":{"p":2,"q":0,"m":1,"dx":0,"dy":0},
                "minLpi":[300,1],"maxLpi":[310,1]
            }},"measurements":{}
        },
        "checks":[{"id":"structure","kind":"tag","stage":"tiff","expected":"accepted"}]
    }"#,
    )
    .unwrap();
    let targets = offset_screens(&plan).unwrap();
    let mut job = Job::parse(br#"{
        "dpi":600,"box":"media","plates":{"C":{"kind":"screen","cell":{"p":2,"q":0,"m":1,"dx":0,"dy":0}}},
        "delivery":{"C":{"embeddedScreenRequired":false,"compression":"none","acceptedBits":[1]}}
    }"#).unwrap();
    let mut report = assemble(&plan, BTreeMap::new(), &[]).unwrap();
    add_screens(&mut report, &job, &targets, false).unwrap();
    assert_eq!(report.findings.len(), 1);
    add_screens(&mut report, &job, &targets, true).unwrap();
    assert_eq!(report.findings.last().unwrap().status, Status::Pass);
    assert!(report.to_json().contains(r#""screens":{"C":"pass"}"#));
    let Output::Screen(screen) = job.tiff.plates.get_mut(b"C".as_slice()).unwrap() else {
        unreachable!();
    };
    screen.dx = 1;
    add_screens(&mut report, &job, &targets, true).unwrap();
    assert_eq!(report.findings.last().unwrap().status, Status::Mismatch);
    assert!(report.to_json().contains(r#""screens":{"C":"mismatch"}"#));
}

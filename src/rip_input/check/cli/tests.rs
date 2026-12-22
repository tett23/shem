//! Real production fixture using a synthetic profile and fixed expectations.

use super::*;

mod tiff_tags;

fn fixture_pdf() -> Vec<u8> {
    fixture_pdf_with_operators("1 0 0 0 k 0 0 1 1 re f")
}

fn fixture_pdf_with_operators(ops: &str) -> Vec<u8> {
    fixture_pdf_with_intent(ops, "")
}

fn fixture_pdf_with_intent(ops: &str, identifier: &str) -> Vec<u8> {
    fixture_pdf_parts(
        ops,
        identifier,
        Some(include_str!("../../pdfx4/test-xmp.xml")),
        "/ID [(original-id-0001)(revision-id-0001)]",
    )
}

fn x4_identifier_fixture(metadata: Option<&str>, trailer: &str, has_intent: bool) -> Vec<u8> {
    let identifier = if has_intent {
        "/OutputConditionIdentifier (Fixture)"
    } else {
        ""
    };
    fixture_pdf_parts("1 0 0 0 k 0 0 1 1 re f", identifier, metadata, trailer)
}

fn fixture_pdf_parts(
    ops: &str,
    identifier: &str,
    metadata: Option<&str>,
    trailer: &str,
) -> Vec<u8> {
    let metadata_ref = if metadata.is_some() {
        "/Metadata 7 0 R"
    } else {
        ""
    };
    let metadata = metadata.unwrap_or_default();
    let xmp = format!(
        "<< /Type /Metadata /Subtype /XML /Length {} >>\nstream\n{metadata}\nendstream",
        metadata.len()
    );
    let profile = crate::color::fixture_proof_profile();
    let mut stream = format!("<< /Length {} /N 4 >>\nstream\n", profile.len()).into_bytes();
    stream.extend(profile);
    stream.extend_from_slice(b"\nendstream");
    let contents = format!("<< /Length {} >>\nstream\n{ops}\nendstream", ops.len());
    crate::pdf::tests::build_pdf_bytes(
        &[
            format!("<< /Type /Catalog /Pages 2 0 R /OutputIntents [5 0 R] {metadata_ref} >>")
                .into_bytes(),
            b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
            b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 1 1] /Resources << >> /Contents 4 0 R >>"
                .to_vec(),
            contents.into_bytes(),
            format!("<< /Type /OutputIntent /S /GTS_PDFX {identifier} /DestOutputProfile 6 0 R >>")
                .into_bytes(),
            stream,
            xmp.into_bytes(),
            b"<< /GTS_PDFXVersion (PDF/X-4) /Title (Fixture) /ModDate (D:20261213090000+09'00') >>"
                .to_vec(),
        ],
        trailer,
    )
}

fn scoped_pdf() -> Vec<u8> {
    let profile = crate::color::fixture_proof_profile();
    let mut stream = format!("<< /Length {} /N 4 >>\nstream\n", profile.len()).into_bytes();
    stream.extend(profile);
    stream.extend_from_slice(b"\nendstream");
    let ops = "/A cs 1 scn 0 0 1 1 re f /B cs .5 scn 1 0 1 1 re f";
    let contents = format!("<< /Length {} >>\nstream\n{ops}\nendstream", ops.len());
    let tint = "<< /FunctionType 2 /Domain [0 1] /C0 [0 0 0 0] /C1 [0 1 0 0] /N 1 >>";
    let page = format!(
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 2 1] /Resources << /ColorSpace << \
         /A [/Separation /SpotA /DeviceCMYK {tint}] /B [/Separation /SpotB /DeviceCMYK {tint}] \
         >> >> /Contents 4 0 R >>"
    );
    crate::pdf::tests::build_pdf_bytes(
        &[
            b"<< /Type /Catalog /Pages 2 0 R /OutputIntents [5 0 R] >>".to_vec(),
            b"<< /Type /Pages /Kids [3 0 R 7 0 R] /Count 2 >>".to_vec(),
            page.as_bytes().to_vec(),
            contents.into_bytes(),
            b"<< /Type /OutputIntent /S /GTS_PDFX /DestOutputProfile 6 0 R >>".to_vec(),
            stream,
            page.as_bytes().to_vec(),
        ],
        "",
    )
}

fn job_for(names: &[&str]) -> String {
    let outputs = names
        .iter()
        .map(|name| format!(r#""{name}":{{"kind":"gray","bits":8}}"#))
        .collect::<Vec<_>>()
        .join(",");
    let limits = names.iter().map(|name| format!(r#""{name}":{{"embeddedScreenRequired":false,"compression":"none","acceptedBits":[8]}}"#)).collect::<Vec<_>>().join(",");
    format!(r#"{{"dpi":72,"box":"media","plates":{{{outputs}}},"delivery":{{{limits}}}}}"#)
}

fn fixture_job() -> String {
    job_for(&["C", "M", "Y", "K"])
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

struct EvidenceFixture {
    root: std::path::PathBuf,
    pdf: Vec<u8>,
    manifest: String,
    job: String,
    files: Vec<PlateTiff>,
}

impl EvidenceFixture {
    fn new(name: &str) -> Self {
        Self::with_pdf(name, fixture_pdf())
    }

    fn with_pdf(name: &str, pdf: Vec<u8>) -> Self {
        Self::with_materials(name, pdf, "", fixture_job())
    }

    fn with_job(name: &str, pdf: Vec<u8>, job: String) -> Self {
        Self::with_materials(name, pdf, "", job)
    }

    fn for_scopes(name: &str) -> Self {
        Self::with_materials(
            name,
            scoped_pdf(),
            concat!(
                r#"{"name":"SpotA","role":"spot","cmyk":[0,65535,0,0],"maxUm":null},"#,
                r#"{"name":"SpotB","role":"spot","cmyk":[0,65535,0,0],"maxUm":null}"#,
            ),
            job_for(&["C", "M", "Y", "K", "SpotA", "SpotB"]),
        )
    }

    fn with_materials(name: &str, pdf: Vec<u8>, entries: &str, job: String) -> Self {
        let root = std::env::temp_dir().join(format!("shem-{name}-{}", std::process::id()));
        std::fs::create_dir_all(root.join("evidence")).unwrap();
        let manifest = format!(
            r#"{{"version":1,"pdfSha256":"{}","plates":[{entries}]}}"#,
            hex(&digest(&pdf))
        );
        let spec = Job::parse(job.as_bytes()).unwrap();
        let files: Vec<_> = spec
            .tiff
            .render_pdf(&pdf, Some(manifest.as_bytes()), PdfRipOptions::default())
            .unwrap()
            .into_iter()
            .flat_map(|page| page.plates)
            .collect();
        for plate in &files {
            let path = root.join("output").join(&plate.path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, &plate.tiff).unwrap();
        }
        for (name, bytes) in [
            ("input.pdf", pdf.as_slice()),
            ("plates.json", manifest.as_bytes()),
            ("job.json", job.as_bytes()),
        ] {
            std::fs::write(root.join(name), bytes).unwrap();
        }
        Self {
            root,
            pdf,
            manifest,
            job,
            files,
        }
    }

    fn run(&self, plan: &str) -> (i32, Json) {
        let (code, out, err) = self.run_raw(plan);
        assert!(err.is_empty(), "{err}");
        (code, json::parse(&out).unwrap())
    }

    fn run_raw(&self, plan: &str) -> (i32, Vec<u8>, String) {
        std::fs::write(self.root.join("plan.json"), plan).unwrap();
        let path = |file| self.root.join(file).into_os_string().into_string().unwrap();
        let args = [
            path("input.pdf"),
            "--plates".into(),
            path("plates.json"),
            "--job".into(),
            path("job.json"),
            "--plan".into(),
            path("plan.json"),
            "--output".into(),
            path("output"),
        ];
        let mut out = Vec::new();
        let mut err = Vec::new();
        let code = super::run(&args, &mut out, &mut err);
        (code, out, String::from_utf8(err).unwrap())
    }

    fn record(&self, plan: &str, id: &str, extra_fields: &str) -> String {
        let mut files: Vec<_> = self.files.iter().collect();
        files.sort_by_key(|a| &a.path);
        let files = files
            .into_iter()
            .map(|file| {
                let (page, name) = file.path.split_once('/').unwrap();
                let name = name.strip_suffix(".tiff").unwrap();
                format!(
                    r#"{{"page":{page},"plateHex":"{name}","sha256":"{}"}}"#,
                    hex(&digest(&file.tiff))
                )
            })
            .collect::<Vec<_>>()
            .join(",");
        format!(
            r#"{{"checkId":"{id}","plan":"{}","job":"{}","pdf":"{}","plates":"{}","profile":"{}","files":[{files}],{extra_fields}}}"#,
            hex(&digest(plan.as_bytes())),
            hex(&digest(self.job.as_bytes())),
            hex(&digest(&self.pdf)),
            hex(&digest(self.manifest.as_bytes())),
            hex(&digest(&crate::color::fixture_proof_profile())),
        )
    }
}

impl Drop for EvidenceFixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn finding<'a>(report: &'a Json, id: &str) -> &'a json::Object {
    report.object().unwrap()["findings"]
        .array()
        .unwrap()
        .iter()
        .filter_map(Json::object)
        .find(|item| item["id"].text() == Some(id))
        .unwrap()
}

#[test]
fn adr0096_a2_release_evidence() {
    let fixture = EvidenceFixture::new("rip-receipt");
    let fixed = hex(&digest(b"approved material"));
    let plan = format!(
        r#"{{"version":1,"mode":"pdf","plates":["C","M","Y","K"],"tacPercent":100,
        "delivery":{{"caseId":"case-a","revision":"rev-1","instruction":"{fixed}","ripSettings":"{fixed}","reference":"{fixed}",
            "required":["approval"],"exclusions":[]}},
        "checks":[{{"id":"approval","kind":"visual","stage":"press","expected":"accepted"}}]
    }}"#
    );
    let receipt_file = fixture.root.join("evidence/approval.receipt");
    let json_file = fixture.root.join("evidence/approval.json");
    let write_evidence = |plan: &str, case_id: &str, receipt: &[u8]| {
        let fields = format!(
            r#""caseId":"{case_id}","receipt":"{}","decision":"accepted","judge":"synthetic reviewer""#,
            hex(&digest(receipt))
        );
        std::fs::write(&json_file, fixture.record(plan, "approval", &fields)).unwrap();
        std::fs::write(&receipt_file, receipt).unwrap();
    };
    let assert_tiffs_pass = |report: &Json| {
        assert_eq!(fixture.files.len(), 4);
        for plate in &fixture.files {
            let (page, name) = plate.path.split_once('/').unwrap();
            let name = name.strip_suffix(".tiff").unwrap();
            assert_eq!(
                finding(report, &format!("tiff-{page}-{name}"))["status"].text(),
                Some("pass")
            );
        }
    };
    let assert_unverified = |reason| {
        let (code, report) = fixture.run(&plan);
        assert_eq!(code, 1);
        assert_tiffs_pass(&report);
        let approval = finding(&report, "approval");
        assert_eq!(approval["status"].text(), Some("unverified"));
        assert_eq!(approval["reason"].text(), Some(reason));
    };

    let receipt = b"synthetic receipt for case a";
    write_evidence(&plan, "case-a", receipt);
    let (code, report) = fixture.run(&plan);
    assert_eq!(code, 0);
    assert_tiffs_pass(&report);
    assert_eq!(finding(&report, "approval")["status"].text(), Some("pass"));
    let inputs = report.object().unwrap()["inputs"].object().unwrap();
    assert!(inputs.contains_key("evidence/approval.receipt"));

    std::fs::remove_file(&receipt_file).unwrap();
    assert_unverified("unverifiedReceipt: receipt");

    write_evidence(&plan, "case-b", b"synthetic receipt for case b");
    assert_unverified("differentInputs: caseId");

    // An attempted DNP designation must not silently select the generic review.
    let designated = plan.replace(
        r#""delivery":{"caseId""#,
        r#""delivery":{"dnp":true,"caseId""#,
    );
    assert_ne!(plan, designated);
    write_evidence(&designated, "case-a", receipt);
    let (code, out, err) = fixture.run_raw(&designated);
    assert_eq!(code, 2);
    assert!(out.is_empty());
    assert!(err.contains("unknown delivery field dnp"));
}

#[test]
fn adr0093_i4_cli_checks_bound_measurements_with_matching_basis() {
    let fixture = EvidenceFixture::new("rip-measurement");
    let reference = hex(&digest(b"measurement reference"));
    let basis = format!(
        r#"{{"reference":"{reference}","patch":"solid","paper":"fixture sheet","mode":"M1",
        "light":"D50","observer":"2deg","geometry":"45:0","polarizer":false,"backing":"white"}}"#
    );
    let target = format!(
        r#"{{"basis":{basis},"aim":{{"l":[50,1],"a":[0,1],"b":[0,1]}},"tolerance":[1,1]}}"#
    );
    let plan = format!(
        r#"{{"version":1,"mode":"pdf","plates":["C","M","Y","K"],"tacPercent":100,
        "offset":{{"stock":"coated","paper":"fixture sheet","press":"sheet","inkSet":"fixture ink","order":["C","M","Y","K"],
            "screens":{{}},"measurements":{{"lab":{target}}}}},
        "checks":[{{"id":"lab","kind":"measure","stage":"press","expected":{target}}}]
    }}"#
    );
    let path = fixture.root.join("evidence/lab.json");
    let (code, report) = fixture.run(&plan);
    assert_eq!(code, 1);
    assert_eq!(finding(&report, "lab")["status"].text(), Some("unverified"));
    let another_reference = hex(&digest(b"different measurement reference"));
    for (actual, observed_basis, decision, result, code, reason) in [
        (51, basis.clone(), "", "pass", 0, None),
        (
            52,
            basis.clone(),
            "",
            "mismatch",
            1,
            Some("outside tolerance"),
        ),
        (
            51,
            basis.replace("white", "black"),
            "",
            "unverified",
            1,
            Some("Backing"),
        ),
        (
            51,
            basis.replace(&reference, &another_reference),
            "",
            "unverified",
            1,
            Some("Reference"),
        ),
        (
            51,
            basis.clone(),
            r#","decision":"rejected""#,
            "mismatch",
            1,
            Some("rejected"),
        ),
    ] {
        let fields = format!(
            r#""basis":{observed_basis},"measured":{{"l":[{actual},1],"a":[0,1],"b":[0,1]}}{decision}"#
        );
        std::fs::write(&path, fixture.record(&plan, "lab", &fields)).unwrap();
        let (status, report) = fixture.run(&plan);
        assert_eq!(status, code);
        let lab = finding(&report, "lab");
        assert_eq!(lab["status"].text(), Some(result));
        if let Some(reason) = reason {
            assert!(lab["reason"].text().unwrap().contains(reason));
        }
        let offset = report.object().unwrap()["offsetResult"].object().unwrap();
        assert_eq!(
            offset["measurements"].object().unwrap()["lab"].text(),
            Some(result)
        );
    }
}

#[test]
fn adr0093_a1_cli_reproduces_changed_order_limit_for_the_same_plates() {
    let fixture = EvidenceFixture::with_pdf(
        "rip-customer-tac",
        fixture_pdf_with_operators("1 1 1 .4 k 0 0 1 1 re f"),
    );
    let plan = |limit| {
        format!(
            r#"{{"version":1,"mode":"pdf","plates":["C","M","Y","K"],"tacPercent":{limit},
        "offset":{{"stock":"coated","paper":"fixture sheet","press":"sheet","inkSet":"fixture ink","order":["C","M","Y","K"],
            "screens":{{}},"measurements":{{}}}},
        "checks":[{{"id":"black","kind":"tint16","stage":"contone","point":{{"page":1,"plate":"K","x":0,"y":0}},"expected":26214}}]
    }}"#
        )
    };
    let (lower_code, lower_report) = fixture.run(&plan(320));
    let (higher_code, higher_report) = fixture.run(&plan(350));
    assert_eq!((lower_code, higher_code), (1, 0));
    fn ink(report: &Json) -> &json::Object {
        report.object().unwrap()["offsetResult"].object().unwrap()["ink"]
            .object()
            .unwrap()
    }
    let lower = ink(&lower_report);
    let higher = ink(&higher_report);
    assert_eq!(lower["maxSum"].integer::<u32>(), Some(222819));
    assert_eq!(lower["maxSum"], higher["maxSum"]);
    assert_eq!(lower["advisory"], higher["advisory"]);
    assert_eq!(lower["process"], higher["process"]);
    assert_eq!(
        lower["advisory"].object().unwrap()["count"].integer::<u32>(),
        Some(1)
    );
    assert_eq!(
        lower["process"].object().unwrap()["count"].integer::<u32>(),
        Some(0)
    );
    assert_eq!(
        lower["customer"].object().unwrap()["count"].integer::<u32>(),
        Some(1)
    );
    assert_eq!(
        higher["customer"].object().unwrap()["count"].integer::<u32>(),
        Some(0)
    );
    let first = lower["customer"].object().unwrap()["first"]
        .object()
        .unwrap();
    for (key, value) in [("page", 1), ("x", 0), ("y", 0)] {
        assert_eq!(first[key].integer::<u32>(), Some(value));
    }
    let lower_finding = finding(&lower_report, "contone-tac");
    let higher_finding = finding(&higher_report, "contone-tac");
    assert_eq!(
        lower_finding["reason"].text(),
        Some("customer TAC exceeds 320%")
    );
    assert_eq!(lower_finding["status"].text(), Some("mismatch"));
    assert_eq!(higher_finding["status"].text(), Some("pass"));
    let hashes = |report: &Json| {
        report.object().unwrap()["inputs"]
            .object()
            .unwrap()
            .iter()
            .filter(|(key, _)| key.starts_with("output/"))
            .map(|(key, value)| (key.clone(), value.clone()))
            .collect::<BTreeMap<_, _>>()
    };
    assert_eq!(hashes(&lower_report), hashes(&higher_report));
    assert_eq!(hashes(&lower_report).len(), 4);

    let designated = plan(350).replace(r#""offset":{"stock""#, r#""offset":{"dnp":true,"stock""#);
    let (code, out, err) = fixture.run_raw(&designated);
    assert_eq!(code, 2);
    assert!(out.is_empty());
    assert!(err.contains("unknown offset field dnp"));
}

fn scoped_keys(files: &[PlateTiff]) -> String {
    let keys = files
        .iter()
        .map(|plate| {
            let (page, name) = plate.path.split_once('/').unwrap();
            let name = name.strip_suffix(".tiff").unwrap();
            format!(r#"{{"page":{page},"plateHex":"{name}"}}"#)
        })
        .collect::<Vec<_>>();
    format!("[{}]", keys.join(","))
}

const SCOPED_IDS: [&str; 6] = [
    "plates",
    "density",
    "registration",
    "screen",
    "polarity",
    "receipt",
];

fn scoped_plan(fixture: &EvidenceFixture) -> String {
    let all = scoped_keys(&fixture.files);
    let screen = all.replace(r#"{"page":1,"plateHex":"53706f7441"},"#, "");
    assert_ne!(all, screen);
    let fixed = hex(&digest(b"approved material"));
    format!(
        r#"{{"version":1,"mode":"pdf","plates":["C","M","Y","K","SpotA","SpotB"],"tacPercent":400,
        "delivery":{{"policy":"dnp","caseId":"case-a","revision":"rev-1",
        "instruction":"{fixed}","ripSettings":"{fixed}","reference":"{fixed}",
        "required":["plates","density","registration","screen","polarity","receipt"],
        "scopes":{{
            "plates":{{"role":"plateSet"}},
            "density":{{"role":"density","plates":{all}}},
            "registration":{{"role":"registration","plates":{all}}},
            "screen":{{"role":"screen","plates":{screen}}},
            "polarity":{{"role":"polarity","plates":{all}}},
            "receipt":{{"role":"receipt"}}
        }},
        "exclusions":[{{"page":1,"plateHex":"53706f7441","check":"screening","role":"screen","clause":"not screened on the first page"}}]}},
        "checks":[
          {{"id":"plates","kind":"plateSet","stage":"press","expected":{all}}},
          {{"id":"density","kind":"measure","stage":"press","expected":{{"unit":"D","conditions":"{fixed}","value":[1,1],"tolerance":[1,10]}}}},
          {{"id":"registration","kind":"visual","stage":"press","expected":"accepted"}},
          {{"id":"screen","kind":"visual","stage":"press","expected":"accepted"}},
          {{"id":"polarity","kind":"visual","stage":"press","expected":"accepted"}},
          {{"id":"receipt","kind":"visual","stage":"press","expected":"accepted"}}
        ]}}"#
    )
}

fn write_scoped_evidence(fixture: &EvidenceFixture, plan: &str) {
    let receipt = b"synthetic signed receipt";
    let fixed = hex(&digest(b"approved material"));
    std::fs::write(fixture.root.join("evidence/receipt.receipt"), receipt).unwrap();
    for id in SCOPED_IDS {
        let extra = match id {
            "receipt" => format!(r#","receipt":"{}""#, hex(&digest(receipt))),
            "density" => {
                format!(r#","measurement":{{"unit":"D","conditions":"{fixed}","value":[1,1]}}"#)
            }
            _ => String::new(),
        };
        let fields = format!(
            r#""caseId":"case-a","decision":"accepted","judge":"synthetic reviewer"{extra}"#
        );
        std::fs::write(
            fixture.root.join(format!("evidence/{id}.json")),
            fixture.record(plan, id, &fields),
        )
        .unwrap();
    }
}

#[test]
fn adr0098_i2_a1_required_scope() {
    let fixture = EvidenceFixture::for_scopes("rip-dnp-scopes");
    let plan = scoped_plan(&fixture);
    write_scoped_evidence(&fixture, &plan);
    let (code, report) = fixture.run(&plan);
    assert_eq!(code, 0);
    for id in SCOPED_IDS {
        assert_eq!(finding(&report, id)["status"].text(), Some("pass"), "{id}");
    }
    let delivery = report.object().unwrap()["delivery"].object().unwrap();
    assert_eq!(delivery["verified"].boolean(), Some(true));
    let exclusions = delivery["exclusions"].array().unwrap();
    assert_eq!(exclusions.len(), 1);
    assert_eq!(
        exclusions[0].object().unwrap()["page"].integer::<u32>(),
        Some(1)
    );

    let expected = scoped_keys(&fixture.files);
    let incomplete = expected.replace(r#"{"page":1,"plateHex":"53706f7441"},"#, "");
    assert_ne!(incomplete, expected);
    let wrong_set = plan.replace(
        &format!(r#""expected":{expected}"#),
        &format!(r#""expected":{incomplete}"#),
    );
    assert_ne!(wrong_set, plan);
    write_scoped_evidence(&fixture, &wrong_set);
    let (code, report) = fixture.run(&wrong_set);
    assert_eq!(code, 1);
    assert_eq!(
        finding(&report, "plates")["status"].text(),
        Some("mismatch")
    );
    assert_eq!(
        finding(&report, "delivery-evidence")["status"].text(),
        Some("unverified")
    );

    let missing = plan.replace(
        r#"{"role":"registration","plates":[{"page":1,"plateHex":"43"},"#,
        r#"{"role":"registration","plates":["#,
    );
    let conflict = plan.replace(
        r#""page":1,"plateHex":"53706f7441","check":"screening""#,
        r#""page":2,"plateHex":"53706f7441","check":"screening""#,
    );
    for bad in [
        missing,
        conflict,
        plan.replace(r#""role":"plateSet""#, r#""role":"receipt""#),
    ] {
        assert_ne!(bad, plan);
        let (code, out, err) = fixture.run_raw(&bad);
        assert_eq!(code, 2, "{err}");
        assert!(out.is_empty());
    }
}

#[test]
fn adr0098_i3_plan_digest() {
    let fixture = EvidenceFixture::for_scopes("rip-dnp-stale-plan");
    let plan = scoped_plan(&fixture);
    write_scoped_evidence(&fixture, &plan);
    let changed = plan.replace(
        "not screened on the first page",
        "first page exclusion updated",
    );
    let (code, report) = fixture.run(&changed);
    assert_eq!(code, 1);
    let approval = finding(&report, "receipt");
    assert_eq!(approval["status"].text(), Some("unverified"));
    assert!(approval["reason"].text().unwrap().contains("plan"));
}

#[test]
fn adr0098_i1_a2_legacy_scope() {
    let fixture = EvidenceFixture::for_scopes("rip-dnp-legacy");
    let scoped = scoped_plan(&fixture);
    let mut raw = json::parse(scoped.as_bytes()).unwrap();
    let Json::Object(plan) = &mut raw else {
        unreachable!()
    };
    let Json::Object(delivery) = plan.get_mut("delivery").unwrap() else {
        unreachable!()
    };
    delivery.remove("policy");
    delivery.remove("scopes");
    delivery.insert("exclusions".into(), Json::Array(Vec::new()));
    let Json::Array(checks) = plan.get_mut("checks").unwrap() else {
        unreachable!();
    };
    checks[0] =
        json::parse(br#"{"id":"plates","kind":"visual","stage":"press","expected":"accepted"}"#)
            .unwrap();
    let mut legacy = String::new();
    json::write(&mut legacy, &raw);
    write_scoped_evidence(&fixture, &legacy);
    let (code, report) = fixture.run(&legacy);
    assert_eq!(code, 1);
    assert_eq!(finding(&report, "receipt")["status"].text(), Some("pass"));
    assert_eq!(
        finding(&report, "delivery-evidence")["status"].text(),
        Some("unverified")
    );
}

#[test]
fn adr0098_a1_general_visual_needs_no_receipt() {
    let fixture = EvidenceFixture::new("rip-general-visual");
    let fixed = hex(&digest(b"approved material"));
    let plan = format!(
        r#"{{"version":1,"mode":"pdf","plates":["C","M","Y","K"],"tacPercent":100,
        "delivery":{{"policy":"general","caseId":"case-a","revision":"rev-1",
          "instruction":"{fixed}","ripSettings":"{fixed}","reference":"{fixed}",
          "required":["visual"],"exclusions":[]}},
        "checks":[{{"id":"visual","kind":"visual","stage":"press","expected":"accepted"}}]
    }}"#
    );
    let fields = r#""caseId":"case-a","decision":"accepted","judge":"synthetic reviewer""#;
    std::fs::write(
        fixture.root.join("evidence/visual.json"),
        fixture.record(&plan, "visual", fields),
    )
    .unwrap();
    let (code, report) = fixture.run(&plan);
    assert_eq!(code, 0);
    assert_eq!(finding(&report, "visual")["status"].text(), Some("pass"));
}

#[test]
fn adr0101_i3_a3_rip_and_check() {
    // The legacy fixture has a usable profile, but lacks OutputConditionIdentifier.
    let fixture = EvidenceFixture::new("x4-rule-report");
    let plan = |mode| {
        format!(
            r#"{{"version":1,"mode":"{mode}","plates":["C","M","Y","K"],"tacPercent":400,"checks":[{{"id":"input","stage":"input","kind":"plateSet","expected":4}}]}}"#
        )
    };
    let (code, report) = fixture.run(&plan("pdf"));
    assert_eq!(code, 0);
    assert!(!report.object().unwrap().contains_key("inputConformance"));
    let (code, report) = fixture.run(&plan("pdfx4"));
    assert_eq!(code, 1);
    let report = report.object().unwrap();
    assert_eq!(
        report["inputConformance"].object().unwrap()["aggregate"].text(),
        Some("violation")
    );
    // Rejection by an input rule tells us nothing about RIP capability.
    assert_eq!(
        report["production"].object().unwrap()["ripCapability"].text(),
        Some("unverified")
    );
    let job = Job::parse(fixture.job.as_bytes()).unwrap();
    let result = job.tiff.render_pdf(
        &fixture.pdf,
        Some(fixture.manifest.as_bytes()),
        PdfRipOptions {
            mode: crate::rip::RipMode::PdfX4,
            ..PdfRipOptions::default()
        },
    );
    let Some(error) = result.err() else {
        panic!("a PDF/X-4 input violation did not stop RIP")
    };
    assert!(error.to_string().contains("PDF/X-4 input violation"));
}

#[test]
fn adr0101_i3_reports_an_embedded_screen_requirement_as_delivery() {
    let fixture = EvidenceFixture::with_pdf(
        "x4-delivery-separation",
        fixture_pdf_with_intent(
            "1 0 0 0 k 0 0 1 1 re f",
            "/OutputConditionIdentifier (Fixture)",
        ),
    );
    let plan = r#"{"version":1,"mode":"pdfx4","plates":["C","M","Y","K"],"tacPercent":400,"checks":[{"id":"input","stage":"input","kind":"plateSet","expected":4}]}"#;
    let (code, original) = fixture.run(plan);
    assert_eq!(code, 0, "{original:?}");
    let required = fixture.job.replace(
        r#""embeddedScreenRequired":false"#,
        r#""embeddedScreenRequired":true"#,
    );
    std::fs::write(fixture.root.join("job.json"), required).unwrap();
    for mode in ["pdfx4", "pdf"] {
        let current = plan.replace("pdfx4", mode);
        let (code, report) = fixture.run(&current);
        assert_eq!(code, 1);
        let report = report.object().unwrap();
        if mode == "pdfx4" {
            assert_eq!(
                report["inputConformance"],
                original.object().unwrap()["inputConformance"]
            );
        } else {
            assert!(!report.contains_key("inputConformance"));
        }
        let production = report["production"].object().unwrap();
        assert_eq!(production["ripCapability"].text(), Some("unverified"));
        assert!(
            production["deliveryChecks"]
                .array()
                .unwrap()
                .iter()
                .any(|check| {
                    let fields = check.object().unwrap();
                    fields["id"].text() == Some("delivery-input")
                        && fields["status"].text() == Some("mismatch")
                })
        );
    }
}

const PDFX4_IDENTIFIER_PLAN: &str = r#"{"version":1,"mode":"pdfx4","plates":["C","M","Y","K"],"tacPercent":400,"checks":[{"id":"input","stage":"input","kind":"plateSet","expected":4}]}"#;

fn x4_result<'a>(report: &'a Json, id: &str) -> &'a str {
    report.object().unwrap()["inputConformance"]
        .object()
        .unwrap()["rules"]
        .array()
        .unwrap()
        .iter()
        .filter_map(Json::object)
        .find(|rule| rule["id"].text() == Some(id))
        .and_then(|rule| rule["verdict"].text())
        .unwrap_or_else(|| panic!("no PDF/X-4 rule {id}: {report:?}"))
}

#[test]
fn adr0103_i1_i2_a1_document_identifiers() {
    let xmp = include_str!("../../pdfx4/test-xmp.xml");
    let id = "/ID [(original-id-0001)(revision-id-0001)]";
    let cases = [
        (Some(xmp.to_owned()), id, "trailer-id", "satisfied"),
        (Some(xmp.to_owned()), "", "trailer-id", "violation"),
        (None, id, "xmp-catalog-metadata", "violation"),
        (
            None,
            "/ID [(original-id-0001)(revision-id-0001)] /Info 8 0 R",
            "pdfx4-declaration",
            "violation",
        ),
        (
            Some(xmp.replace("xmpMM:VersionID=\"1\"", "xmpMM:VersionID=\"\"")),
            id,
            "xmp-version-id",
            "violation",
        ),
        (
            Some(xmp.to_owned()),
            "/ID [(original-id-0001)(revision-id-0001)] /Info 8 0 R",
            "xmp-info-dates",
            "satisfied",
        ),
        (
            Some(xmp.replace(">Fixture<", ">Different<")),
            "/ID [(original-id-0001)(revision-id-0001)] /Info 8 0 R",
            "xmp-info-text",
            "violation",
        ),
    ];
    let previous = x4_identifier_fixture(Some(xmp), id, true);
    let last_xref = previous
        .rsplit(|&byte| byte == b'\n')
        .nth(2)
        .map(|line| std::str::from_utf8(line).unwrap().parse::<usize>().unwrap())
        .unwrap();
    let mut updated = previous;
    let next_xref = updated.len();
    updated.extend(
        format!("xref\n0 1\n0000000000 65535 f \ntrailer\n<< /Size 9 /Root 1 0 R /Prev {last_xref} /ID [(incomplete)] >>\nstartxref\n{next_xref}\n%%EOF\n").bytes()
    );
    let fixture = EvidenceFixture::with_pdf("x4-identifiers-incremental", updated);
    let (_, report) = fixture.run(PDFX4_IDENTIFIER_PLAN);
    assert_eq!(x4_result(&report, "trailer-id"), "violation");
    assert_eq!(x4_result(&report, "xmp-document-id"), "satisfied");

    for (index, (metadata, trailer, rule, expected)) in cases.into_iter().enumerate() {
        let pdf = x4_identifier_fixture(metadata.as_deref(), trailer, true);
        let fixture = EvidenceFixture::with_pdf(&format!("x4-identifiers-{index}"), pdf);
        let (code, report) = fixture.run(PDFX4_IDENTIFIER_PLAN);
        assert_eq!(x4_result(&report, rule), expected);
        if index == 0 {
            assert_eq!(code, 0, "{report:?}");
        }
        if index == 1 {
            assert_eq!(x4_result(&report, "xmp-document-id"), "satisfied");
        }
        if index == 2 {
            assert_eq!(x4_result(&report, "trailer-id"), "satisfied");
        }
    }
}

#[test]
fn adr0103_i3_a2_rip_gate() {
    let xmp = include_str!("../../pdfx4/test-xmp.xml");
    let id = "/ID [(original-id-0001)(revision-id-0001)]";
    for (index, (metadata, has_intent, rule, verdict)) in [
        (xmp.to_owned(), true, "pdfx4-declaration", "satisfied"),
        (
            xmp.to_owned(),
            false,
            "output-condition-identifier",
            "violation",
        ),
        (
            xmp.replace("PDF/X-4", "PDF/X-4p"),
            true,
            "pdfx4-declaration",
            "violation",
        ),
        (
            format!("<!DOCTYPE x:xmpmeta SYSTEM 'urn:unsupported'>{xmp}"),
            true,
            "pdfx4-declaration",
            "indeterminate",
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let pdf = x4_identifier_fixture(Some(&metadata), id, has_intent);
        let fixture = EvidenceFixture::with_pdf(&format!("x4-id-gate-{index}"), pdf);
        let (code, report) = fixture.run(PDFX4_IDENTIFIER_PLAN);
        assert_eq!(x4_result(&report, rule), verdict);
        assert_eq!(code, i32::from(verdict != "satisfied"));
        let job = Job::parse(fixture.job.as_bytes()).unwrap();
        let result = job.tiff.render_pdf(
            &fixture.pdf,
            Some(fixture.manifest.as_bytes()),
            PdfRipOptions {
                mode: crate::rip::RipMode::PdfX4,
                ..PdfRipOptions::default()
            },
        );
        if verdict == "satisfied" {
            assert!(result.is_ok());
        } else {
            assert!(result.unwrap_err().message().contains(rule));
        }
        let (code, normal) = fixture.run(&PDFX4_IDENTIFIER_PLAN.replace("pdfx4", "pdf"));
        assert_eq!(code, 0);
        assert!(!normal.object().unwrap().contains_key("inputConformance"));
    }
}

#[test]
fn adr0139_i5_adr0140_i4_modes_and_rip_check_agree() {
    use crate::rip::tests::production_text;

    let profile = crate::color::fixture_proof_profile();
    let pdf = |font, string| production_text::pdf(&profile, &[production_text::show(font, string)]);
    let fixture = EvidenceFixture::with_pdf("unembedded-fonts", pdf("E", "(A)"));
    let plan = |mode| PDFX4_IDENTIFIER_PLAN.replace("pdfx4", mode);
    let (code, embedded) = fixture.run(&plan("pdfx4"));
    assert_eq!(code, 0, "{embedded:?}");
    let conformance = |report: &Json| {
        let report = report.object().unwrap()["inputConformance"].object();
        let rules = report.unwrap()["rules"].array().unwrap().iter();
        rules
            .map(|rule| ["id", "verdict"].map(|key| rule.object().unwrap()[key].clone()))
            .collect::<Vec<_>>()
    };
    let job = Job::parse(fixture.job.as_bytes()).unwrap();
    for (font, string, message) in [
        (
            "I",
            "<0000>",
            "page 1: offset 26: code <0000> of ABCDEF+Sans selects the .notdef glyph",
        ),
        (
            "H",
            "( )",
            "page 1: offset 23: font program not embedded: Helvetica",
        ),
        (
            "H",
            "(A)",
            "page 1: offset 23: font program not embedded: Helvetica",
        ),
        (
            "T",
            "(A)",
            "page 1: offset 23: no glyph for code <41> of Courier, which is not embedded",
        ),
    ] {
        let pdf = pdf(font, string);
        let manifest = fixture
            .manifest
            .replace(&hex(&digest(&fixture.pdf)), &hex(&digest(&pdf)));
        std::fs::write(fixture.root.join("input.pdf"), &pdf).unwrap();
        std::fs::write(fixture.root.join("plates.json"), &manifest).unwrap();
        for (name, mode) in [("pdf", RipMode::Pdf), ("pdfx4", RipMode::PdfX4)] {
            let options = PdfRipOptions {
                mode,
                ..PdfRipOptions::default()
            };
            let result = job
                .tiff
                .render_pdf(&pdf, Some(manifest.as_bytes()), options);
            assert_eq!(result.unwrap_err().to_string(), message, "{name}");

            let (code, report) = fixture.run(&plan(name));
            assert_eq!(code, 1, "{name}");
            let capability = finding(&report, "rip-capability");
            assert_eq!(capability["status"].text(), Some("unsupported"));
            assert_eq!(capability["reason"].text(), Some(message));
            assert_eq!(
                finding(&report, "tiff-1-4b")["status"].text(),
                Some("unverified")
            );
            if mode == RipMode::PdfX4 {
                assert_eq!(conformance(&report), conformance(&embedded));
                let conformance = report.object().unwrap()["inputConformance"].object();
                assert_eq!(conformance.unwrap()["aggregate"].text(), Some("satisfied"));
            }
        }
    }
}

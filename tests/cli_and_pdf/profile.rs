//! Tests for the built-in phase, worker, and allocation profiler (docs/adr/0131).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;

#[path = "../common/icc_profile.rs"]
mod icc_profile;

use super::json::{self, Value};

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("shem-profile-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&path_or_create(&dir)).unwrap();
    dir
}

fn path_or_create(p: &Path) -> PathBuf {
    p.to_path_buf()
}

fn shem(args: &[&str], env: &[(&str, &str)]) -> (i32, Vec<u8>, String) {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_shem"));
    cmd.args(args);
    cmd.env_remove("SHEM_PROFILE");
    cmd.env_remove("SHEM_PROFILE_DETAIL");
    for (k, v) in env {
        cmd.env(k, v);
    }
    let out = cmd.output().unwrap();
    (
        out.status.code().unwrap(),
        out.stdout,
        String::from_utf8(out.stderr).unwrap(),
    )
}

fn build_pdf(objects: &[Vec<u8>]) -> Vec<u8> {
    let mut pdf = b"%PDF-1.6\n".to_vec();
    let mut offsets = vec![0usize];
    for (i, obj) in objects.iter().enumerate() {
        offsets.push(pdf.len());
        pdf.extend(format!("{} 0 obj\n", i + 1).as_bytes());
        pdf.extend(obj);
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
            offsets.len()
        )
        .as_bytes(),
    );
    pdf
}

fn stream_obj(dict: &str, data: &[u8]) -> Vec<u8> {
    let mut bytes = format!("<< {dict} /Length {} >>\nstream\n", data.len()).into_bytes();
    bytes.extend_from_slice(data);
    bytes.extend_from_slice(b"\nendstream");
    bytes
}

fn empty_pdf() -> Vec<u8> {
    build_pdf(&[
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [] /Count 0 >>".to_vec(),
    ])
}

fn multi_page_pdf(pages: usize) -> Vec<u8> {
    let mut objs = vec![b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(), Vec::new()];
    let mut kids = Vec::new();
    for i in 0..pages {
        let page_num = 3 + i * 2;
        let content_num = page_num + 1;
        kids.push(format!("{page_num} 0 R"));
        objs.push(
            format!(
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 40 40] /Contents {content_num} 0 R >>"
            )
            .into_bytes(),
        );
        let op = format!("0 0 0 1 k {} {} 10 10 re f", (i % 3) * 5, (i % 2) * 5);
        objs.push(stream_obj("", op.as_bytes()));
    }
    objs[1] = format!(
        "<< /Type /Pages /Kids [{}] /Count {pages} >>",
        kids.join(" ")
    )
    .into_bytes();
    build_pdf(&objs)
}

fn jpeg_segment(data: &mut Vec<u8>, marker: u8, body: &[u8]) {
    data.extend_from_slice(&[0xFF, marker]);
    data.extend_from_slice(&(body.len() as u16 + 2).to_be_bytes());
    data.extend_from_slice(body);
}

fn jpeg_header(width: u16, height: u16) -> [u8; 9] {
    let [x1, x0] = width.to_be_bytes();
    let [y1, y0] = height.to_be_bytes();
    [8, y1, y0, x1, x0, 1, 1, 0x11, 0]
}

fn jpeg_tables(data: &mut Vec<u8>) {
    let mut quant = [1; 65];
    quant[0] = 0;
    jpeg_segment(data, 0xDB, &quant);
    let mut huffman = vec![0; 17];
    huffman[4] = 12;
    huffman.extend(0..12);
    huffman.extend([0x10, 1]);
    huffman.extend([0; 16]);
    jpeg_segment(data, 0xC4, &huffman);
}

fn jpeg_frame(data: &mut Vec<u8>, marker: u8, dims: (u16, u16), dc_codes: &[i16]) {
    jpeg_segment(data, marker, &jpeg_header(dims.0, dims.1));
    jpeg_segment(data, 0xDA, &[1, 1, 0, 0, 63, 0]);
    let mut bits = Vec::new();
    let mut write = |value: u16, count| {
        bits.extend((0..count).rev().map(|bit| ((value >> bit) & 1) as u8));
    };
    for &dc in dc_codes {
        let width = 16 - dc.unsigned_abs().leading_zeros();
        write(width as u16, 4);
        if width != 0 {
            let value = if dc < 0 {
                ((1i32 << width) - 1 + i32::from(dc)) as u16
            } else {
                dc as u16
            };
            write(value, width);
        }
        write(0, 1);
    }
    bits.resize(bits.len().div_ceil(8) * 8, 1);
    for octet in bits.as_chunks::<8>().0 {
        let byte = octet.iter().fold(0, |value, &bit| (value << 1) | bit);
        data.push(byte);
        if byte == 0xFF {
            data.push(0);
        }
    }
}

fn sof5_hierarchical_jpeg() -> Vec<u8> {
    let mut data = vec![0xFF, 0xD8];
    jpeg_tables(&mut data);
    jpeg_segment(&mut data, 0xDE, &jpeg_header(17, 1));
    jpeg_frame(&mut data, 0xC0, (9, 1), &[-952, 24]);
    jpeg_segment(&mut data, 0xDF, &[0x10]);
    jpeg_frame(&mut data, 0xC5, (17, 1), &[24, -16, 8]);
    data.extend([0xFF, 0xD9]);
    data
}

fn unsupported_sof_jpeg(marker: u8) -> Vec<u8> {
    let mut data = vec![0xFF, 0xD8];
    jpeg_tables(&mut data);
    jpeg_segment(&mut data, 0xDE, &jpeg_header(8, 8));
    jpeg_frame(&mut data, marker, (8, 8), &[0]);
    data.extend([0xFF, 0xD9]);
    data
}

fn jpeg_pdf(jpeg: &[u8], width: usize, height: usize) -> Vec<u8> {
    let objects = [
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 20 20] /Resources << /XObject << /Im1 4 0 R >> >> /Contents 5 0 R >>"
        )
        .into_bytes(),
        stream_obj(
            &format!(
                "/Type /XObject /Subtype /Image /Width {width} /Height {height} /ColorSpace /DeviceGray /BitsPerComponent 8 /Filter /DCTDecode"
            ),
            jpeg,
        ),
        stream_obj("", b"q 20 0 0 20 0 0 cm /Im1 Do Q"),
    ];
    build_pdf(&objects)
}

fn cover_inputs(dir: &Path) -> (PathBuf, PathBuf) {
    let contents = b"1 0 0 0 k 0 -2 18 16 re f";
    let pdf = build_pdf(&[
        b"<< /Type /Catalog /Pages 2 0 R /OutputIntents [5 0 R] >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 -2 18 14] /TrimBox [3 2 13 10] /BleedBox [1 0 15 12] /Contents 4 0 R >>".to_vec(),
        stream_obj("", contents),
        b"<< /Type /OutputIntent /S /GTS_PDFX /OutputConditionIdentifier (Fixture) /DestOutputProfile 6 0 R >>".to_vec(),
        stream_obj("/N 4", &icc_profile::fixture_profile()),
    ]);
    let digest: String = shem::rip_input::digest(&pdf)
        .into_iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    let finishing = format!(
        r#"{{"version":1,"page":1,"pdfSha256":"{digest}","kind":"cover","finish":"none",
        "trimBox":[3,2,13,10],"bleedBox":[1,0,15,12],"template":false,
        "panels":[{{"kind":"back","box":[3,2,7,10]}},{{"kind":"spine","box":[7,2,9,10]}},{{"kind":"front","box":[9,2,13,10]}}],
        "paper":{{"body":{{"name":"text","weight":{{"grammageGsm":75}}}},
                  "output":{{"name":"cover","weight":{{"kg":110,"widthMm":788,"heightMm":1091,"sheets":1000}}}}}},
        "spine":{{"mode":"explicit","widthMm":2}}}}"#
    );
    let pdf_path = dir.join("cover.pdf");
    let json_path = dir.join("finishing.json");
    std::fs::write(&pdf_path, pdf).unwrap();
    std::fs::write(&json_path, finishing).unwrap();
    (pdf_path, json_path)
}

fn rip_inputs(dir: &Path) -> (PathBuf, PathBuf, PathBuf) {
    let xmp = include_bytes!("../../src/rip_input/pdfx4/test-xmp.xml");
    let pdf = build_pdf(&[
        b"<< /Type /Catalog /Pages 2 0 R /OutputIntents [5 0 R] /Metadata 7 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 /MediaBox [0 0 4 4] /CropBox [0 0 4 4] >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /Contents 4 0 R >>".to_vec(),
        stream_obj("", b"1 0 0 0 k 0 0 4 4 re f"),
        b"<< /Type /OutputIntent /S /GTS_PDFX /OutputConditionIdentifier (Fixture) /DestOutputProfile 6 0 R >>".to_vec(),
        stream_obj("/N 4", &icc_profile::fixture_profile()),
        stream_obj("/Type /Metadata /Subtype /XML", xmp),
    ]);
    let digest: String = shem::rip_input::digest(&pdf)
        .into_iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    let plates = format!(r#"{{"version":1,"pdfSha256":"{digest}","plates":[]}}"#);
    let names = ["C", "M", "Y", "K"];
    let p_spec = names
        .map(|n| format!(r#""{n}":{{"kind":"gray","bits":8}}"#))
        .join(",");
    let d_spec = names
        .map(|n| format!(r#""{n}":{{"embeddedScreenRequired":false,"compression":"none","acceptedBits":[8]}}"#))
        .join(",");
    let job = format!(r#"{{"dpi":72,"box":"crop","plates":{{{p_spec}}},"delivery":{{{d_spec}}}}}"#);
    let pdf_path = dir.join("rip.pdf");
    let plates_path = dir.join("plates.json");
    let job_path = dir.join("job.json");
    std::fs::write(&pdf_path, pdf).unwrap();
    std::fs::write(&plates_path, plates).unwrap();
    std::fs::write(&job_path, job).unwrap();
    (pdf_path, plates_path, job_path)
}

fn collect_files(dir: &Path) -> BTreeMap<String, Vec<u8>> {
    let mut map = BTreeMap::new();
    if let Ok(entries) = std::fs::read_dir(dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_file() {
                let name = path.file_name().unwrap().to_string_lossy().into_owned();
                map.insert(name, std::fs::read(&path).unwrap());
            }
        }
    }
    map
}

fn last_json_line(stderr: &str) -> Value {
    let line = stderr
        .lines()
        .rev()
        .find(|l| !l.trim().is_empty())
        .expect("expected profile JSON line in stderr");
    json::parse(line.as_bytes()).expect("valid profile JSON")
}

fn u64_field(obj: &BTreeMap<String, Value>, key: &str) -> u64 {
    obj.get(key)
        .and_then(Value::integer::<u64>)
        .unwrap_or_else(|| panic!("missing or non-u64 field {key}"))
}

#[test]
fn adr0131_i1_profile_does_not_change_output_bytes_or_exit_code() {
    let dir = scratch("i1");
    let empty = dir.join("empty.pdf");
    let multi = dir.join("multi.pdf");
    let sof5 = dir.join("sof5.pdf");
    let bad = dir.join("bad.pdf");
    std::fs::write(&empty, empty_pdf()).unwrap();
    std::fs::write(&multi, multi_page_pdf(4)).unwrap();
    std::fs::write(&sof5, jpeg_pdf(&sof5_hierarchical_jpeg(), 17, 1)).unwrap();
    std::fs::write(&bad, b"not a pdf").unwrap();

    for (label, pdf_path, format) in [
        ("empty-png", &empty, "png"),
        ("multi-png", &multi, "png"),
        ("multi-ppm", &multi, "ppm"),
        ("sof5-png", &sof5, "png"),
        ("bad-png", &bad, "png"),
    ] {
        let out_off = dir.join(format!("{label}-off"));
        let out_text = dir.join(format!("{label}-text"));
        let out_json = dir.join(format!("{label}-json"));
        let out_env = dir.join(format!("{label}-env"));
        let (c0, s0, _) = shem(
            &[
                "render",
                "--format",
                format,
                "--jobs",
                "2",
                pdf_path.to_str().unwrap(),
                out_off.to_str().unwrap(),
            ],
            &[],
        );
        let (c1, s1, e1) = shem(
            &[
                "render",
                "--format",
                format,
                "--jobs",
                "2",
                "--profile",
                "text",
                pdf_path.to_str().unwrap(),
                out_text.to_str().unwrap(),
            ],
            &[],
        );
        let (c2, s2, e2) = shem(
            &[
                "render",
                "--format",
                format,
                "--jobs",
                "2",
                "--profile=json",
                pdf_path.to_str().unwrap(),
                out_json.to_str().unwrap(),
            ],
            &[],
        );
        let (c3, s3, e3) = shem(
            &[
                "render",
                "--format",
                format,
                "--jobs",
                "2",
                pdf_path.to_str().unwrap(),
                out_env.to_str().unwrap(),
            ],
            &[("SHEM_PROFILE", "json")],
        );
        assert_eq!((c1, &s1), (c0, &s0), "{label} text mismatch");
        assert_eq!((c2, &s2), (c0, &s0), "{label} json mismatch");
        assert_eq!((c3, &s3), (c0, &s0), "{label} env mismatch");
        assert_eq!(
            collect_files(&out_off),
            collect_files(&out_text),
            "{label} text files"
        );
        assert_eq!(
            collect_files(&out_off),
            collect_files(&out_json),
            "{label} json files"
        );
        assert_eq!(
            collect_files(&out_off),
            collect_files(&out_env),
            "{label} env files"
        );
        assert!(e1.contains("shem profile:"), "{e1}");
        assert!(last_json_line(&e2).object().is_some(), "{e2}");
        assert!(last_json_line(&e3).object().is_some(), "{e3}");
    }

    // Cover-preview parity
    let (cov_pdf, cov_json) = cover_inputs(&dir);
    let cov_off = dir.join("cov-off.png");
    let cov_txt = dir.join("cov-txt.png");
    let cov_jsn = dir.join("cov-jsn.png");
    let (cc0, cs0, _) = shem(
        &[
            "cover-preview",
            "--finishing",
            cov_json.to_str().unwrap(),
            cov_pdf.to_str().unwrap(),
            cov_off.to_str().unwrap(),
        ],
        &[],
    );
    let (cc1, cs1, ce1) = shem(
        &[
            "cover-preview",
            "--finishing",
            cov_json.to_str().unwrap(),
            "--profile",
            cov_pdf.to_str().unwrap(),
            cov_txt.to_str().unwrap(),
        ],
        &[],
    );
    let (cc2, cs2, ce2) = shem(
        &[
            "cover-preview",
            "--finishing",
            cov_json.to_str().unwrap(),
            "--profile=json",
            cov_pdf.to_str().unwrap(),
            cov_jsn.to_str().unwrap(),
        ],
        &[],
    );
    assert_eq!((cc0, cs0.as_slice()), (0, &[][..]));
    assert_eq!((cc1, cs1.as_slice()), (cc0, cs0.as_slice()));
    assert_eq!((cc2, cs2.as_slice()), (cc0, cs0.as_slice()));
    assert_eq!(
        std::fs::read(&cov_off).unwrap(),
        std::fs::read(&cov_txt).unwrap()
    );
    assert_eq!(
        std::fs::read(&cov_off).unwrap(),
        std::fs::read(&cov_jsn).unwrap()
    );
    assert!(ce1.contains("shem profile: command=cover-preview"), "{ce1}");
    assert_eq!(
        last_json_line(&ce2)
            .object()
            .unwrap()
            .get("command")
            .and_then(Value::text),
        Some("cover-preview")
    );

    // RIP parity (valid and empty PDF error)
    let (rip_pdf, rip_plates, rip_job) = rip_inputs(&dir);
    let rip_off = dir.join("rip-off");
    let rip_jsn = dir.join("rip-jsn");
    let (rc0, rs0, _) = shem(
        &[
            "rip",
            rip_pdf.to_str().unwrap(),
            "--plates",
            rip_plates.to_str().unwrap(),
            "--job",
            rip_job.to_str().unwrap(),
            "--output",
            rip_off.to_str().unwrap(),
        ],
        &[],
    );
    let (rc1, rs1, re1) = shem(
        &[
            "rip",
            rip_pdf.to_str().unwrap(),
            "--plates",
            rip_plates.to_str().unwrap(),
            "--job",
            rip_job.to_str().unwrap(),
            "--output",
            rip_jsn.to_str().unwrap(),
            "--profile",
            "json",
        ],
        &[],
    );
    assert_eq!(rc0, 0);
    assert_eq!((rc1, rs1), (rc0, rs0));
    assert_eq!(collect_files(&rip_off), collect_files(&rip_jsn));
    assert_eq!(
        last_json_line(&re1)
            .object()
            .unwrap()
            .get("command")
            .and_then(Value::text),
        Some("rip")
    );

    // Empty PDF on rip errors with code 1
    let rip_err_off = dir.join("rip-err-off");
    let rip_err_jsn = dir.join("rip-err-jsn");
    let (rec0, _, _) = shem(
        &[
            "rip",
            empty.to_str().unwrap(),
            "--plates",
            rip_plates.to_str().unwrap(),
            "--job",
            rip_job.to_str().unwrap(),
            "--output",
            rip_err_off.to_str().unwrap(),
        ],
        &[],
    );
    let (rec1, _, ree1) = shem(
        &[
            "rip",
            empty.to_str().unwrap(),
            "--plates",
            rip_plates.to_str().unwrap(),
            "--job",
            rip_job.to_str().unwrap(),
            "--output",
            rip_err_jsn.to_str().unwrap(),
            "--profile",
            "json",
        ],
        &[],
    );
    assert_eq!(rec0, 1);
    assert_eq!(rec1, 1);
    assert_eq!(
        last_json_line(&ree1)
            .object()
            .unwrap()
            .get("exitCode")
            .and_then(Value::integer::<i32>),
        Some(1)
    );

    // Invalid --profile / SHEM_PROFILE -> exit 64
    let (bad_cli, _, _) = shem(
        &[
            "render",
            "--profile=yaml",
            multi.to_str().unwrap(),
            dir.join("x").to_str().unwrap(),
        ],
        &[],
    );
    let (bad_env, _, _) = shem(
        &[
            "render",
            multi.to_str().unwrap(),
            dir.join("y").to_str().unwrap(),
        ],
        &[("SHEM_PROFILE", "xml")],
    );
    assert_eq!(bad_cli, 64);
    assert_eq!(bad_env, 64);
}

#[test]
fn adr0131_i2_profile_totals_and_json_schema_consistent() {
    let dir = scratch("i2");
    let multi = dir.join("multi.pdf");
    let sof5 = dir.join("sof5.pdf");
    std::fs::write(&multi, multi_page_pdf(6)).unwrap();
    std::fs::write(&sof5, jpeg_pdf(&sof5_hierarchical_jpeg(), 17, 1)).unwrap();

    for (jobs, pdf_path, expected_pages, check_hierarchy) in [
        (1usize, &multi, 6usize, false),
        (4usize, &multi, 6usize, false),
        (1usize, &sof5, 1usize, true),
    ] {
        let out = dir.join(format!(
            "out-{jobs}-{}",
            if check_hierarchy { "sof5" } else { "m" }
        ));
        let jobs_str = jobs.to_string();
        let (code, _, stderr) = shem(
            &[
                "render",
                "--jobs",
                &jobs_str,
                "--profile",
                "json",
                pdf_path.to_str().unwrap(),
                out.to_str().unwrap(),
            ],
            &[],
        );
        assert_eq!(code, 0, "{stderr}");
        let val = last_json_line(&stderr);
        let root = val.object().unwrap();
        assert_eq!(u64_field(root, "schemaVersion"), 1);
        assert_eq!(root.get("command").and_then(Value::text), Some("render"));
        assert_eq!(u64_field(root, "jobs") as usize, jobs);
        let pages = u64_field(root, "pages") as usize;
        assert_eq!(pages, expected_pages);
        assert_eq!(u64_field(root, "exitCode"), 0);
        let total_us = u64_field(root, "totalUs");

        let phases = root.get("phases").and_then(Value::object).unwrap();
        let pdf_parse_us = u64_field(phases, "pdfParseUs");
        let check_pages_us = u64_field(phases, "checkPagesUs");
        let render_ws_us = u64_field(phases, "renderToWorkspaceUs");
        let canvas_fill_us = u64_field(phases, "canvasFillUs");
        let encode_png_us = u64_field(phases, "encodePngUs");
        let write_file_us = u64_field(phases, "writeFileUs");
        let _rip_us = u64_field(phases, "ripUs");
        let _cov_us = u64_field(phases, "coverPreviewUs");

        assert!(render_ws_us >= canvas_fill_us);
        if jobs == 1 {
            let sum_phases =
                pdf_parse_us + check_pages_us + render_ws_us + encode_png_us + write_file_us;
            assert!(
                total_us >= sum_phases,
                "total_us={total_us} < sum_phases={sum_phases}"
            );
        }

        let workers = root.get("workers").and_then(Value::array).unwrap();
        assert!(workers.len() <= jobs);
        let mut worker_pages = 0usize;
        for (idx, w) in workers.iter().enumerate() {
            let wo = w.object().unwrap();
            assert_eq!(u64_field(wo, "workerId") as usize, idx);
            let wp = u64_field(wo, "pages") as usize;
            worker_pages += wp;
            let elapsed = u64_field(wo, "elapsedUs");
            let w_check = u64_field(wo, "checkPagesUs");
            let w_render = u64_field(wo, "renderToWorkspaceUs");
            let w_fill = u64_field(wo, "canvasFillUs");
            let w_enc = u64_field(wo, "encodePngUs");
            let w_write = u64_field(wo, "writeFileUs");
            assert!(w_render >= w_fill);
            assert!(
                elapsed >= w_check + w_render + w_enc + w_write,
                "worker elapsed {elapsed} < phase sum"
            );
        }
        assert_eq!(worker_pages, pages);

        let alloc = root.get("alloc").and_then(Value::object).unwrap();
        let alloc_bytes = u64_field(alloc, "allocBytes");
        let peak_bytes = u64_field(alloc, "peakBytes");
        let live_bytes = u64_field(alloc, "liveBytes");
        let _ = u64_field(alloc, "allocCount");
        let _ = u64_field(alloc, "reallocCount");
        let _ = u64_field(alloc, "deallocCount");
        assert!(
            alloc_bytes >= peak_bytes,
            "alloc={alloc_bytes} < peak={peak_bytes}"
        );
        assert!(
            peak_bytes >= live_bytes,
            "peak={peak_bytes} < live={live_bytes}"
        );

        let jh = root.get("jpegHierarchy").and_then(Value::object).unwrap();
        let images = u64_field(jh, "images");
        let frames = u64_field(jh, "frames");
        let scans = u64_field(jh, "scans");
        let _ = u64_field(jh, "dhpUs");
        let _ = u64_field(jh, "expUs");
        let _ = u64_field(jh, "frameUs");
        let _ = u64_field(jh, "scanUs");
        let _ = u64_field(jh, "reconstructUs");
        let breakdown = jh.get("markerBreakdown").and_then(Value::array).unwrap();
        if check_hierarchy {
            assert!(images >= 1);
            assert!(frames >= 2);
            assert!(scans >= 2);
            let markers: Vec<&str> = breakdown
                .iter()
                .filter_map(|m| m.object()?.get("marker")?.text())
                .collect();
            assert!(markers.contains(&"SOF0"), "{markers:?}");
            assert!(markers.contains(&"SOF5"), "{markers:?}");
        }
    }
}

#[test]
fn adr0131_i2_hierarchical_jpeg_sof_markers_and_errors() {
    let dir = scratch("i2-sof");
    for (marker, name) in [(0xC6u8, "SOF6"), (0xC7u8, "SOF7"), (0xCDu8, "SOF13")] {
        let pdf_path = dir.join(format!("{name}.pdf"));
        let out = dir.join(format!("out-{name}"));
        std::fs::write(&pdf_path, jpeg_pdf(&unsupported_sof_jpeg(marker), 8, 8)).unwrap();
        let (code, _, stderr) = shem(
            &[
                "render",
                "--jobs",
                "1",
                "--profile",
                "json",
                pdf_path.to_str().unwrap(),
                out.to_str().unwrap(),
            ],
            &[],
        );
        assert_eq!(code, 1, "{stderr}");
        let val = last_json_line(&stderr);
        let root = val.object().unwrap();
        assert_eq!(
            root.get("exitCode").and_then(Value::integer::<i32>),
            Some(1)
        );
        let jh = root.get("jpegHierarchy").and_then(Value::object).unwrap();
        let breakdown = jh.get("markerBreakdown").and_then(Value::array).unwrap();
        let has_marker = breakdown.iter().any(|m| {
            m.object()
                .and_then(|o| o.get("marker"))
                .and_then(Value::text)
                == Some(name)
        });
        assert!(has_marker, "expected {name} in markerBreakdown: {stderr}");
    }
}

#[test]
fn adr0133_i1_output_bytes_and_exit_code_unchanged_across_profile_modes() {
    let dir = scratch("adr0133-i1");
    let empty = dir.join("empty.pdf");
    let one = dir.join("one.pdf");
    let multi = dir.join("multi.pdf");
    let bad = dir.join("bad.pdf");
    std::fs::write(&empty, empty_pdf()).unwrap();
    std::fs::write(&one, multi_page_pdf(1)).unwrap();
    std::fs::write(&multi, multi_page_pdf(6)).unwrap();
    std::fs::write(&bad, b"not a pdf").unwrap();

    for (label, pdf_path, format) in [
        ("empty-png", &empty, "png"),
        ("one-png", &one, "png"),
        ("multi-png", &multi, "png"),
        ("multi-ppm", &multi, "ppm"),
        ("bad-png", &bad, "png"),
    ] {
        let out_off = dir.join(format!("{label}-off"));
        let out_text = dir.join(format!("{label}-text"));
        let out_json = dir.join(format!("{label}-json"));
        let out_detail = dir.join(format!("{label}-detail"));
        let out_env_detail = dir.join(format!("{label}-env-detail"));
        let (c0, s0, _) = shem(
            &[
                "render",
                "--format",
                format,
                "--jobs",
                "2",
                pdf_path.to_str().unwrap(),
                out_off.to_str().unwrap(),
            ],
            &[],
        );
        let (c1, s1, _) = shem(
            &[
                "render",
                "--format",
                format,
                "--jobs",
                "2",
                "--profile",
                "text",
                pdf_path.to_str().unwrap(),
                out_text.to_str().unwrap(),
            ],
            &[],
        );
        let (c2, s2, _) = shem(
            &[
                "render",
                "--format",
                format,
                "--jobs",
                "2",
                "--profile",
                "json",
                pdf_path.to_str().unwrap(),
                out_json.to_str().unwrap(),
            ],
            &[],
        );
        let (c3, s3, _) = shem(
            &[
                "render",
                "--format",
                format,
                "--jobs",
                "2",
                "--profile",
                "json",
                "--profile-detail",
                pdf_path.to_str().unwrap(),
                out_detail.to_str().unwrap(),
            ],
            &[],
        );
        let (c4, s4, _) = shem(
            &[
                "render",
                "--format",
                format,
                "--jobs",
                "2",
                pdf_path.to_str().unwrap(),
                out_env_detail.to_str().unwrap(),
            ],
            &[("SHEM_PROFILE", "json"), ("SHEM_PROFILE_DETAIL", "1")],
        );
        assert_eq!((c1, &s1), (c0, &s0), "{label} text mismatch");
        assert_eq!((c2, &s2), (c0, &s0), "{label} json mismatch");
        assert_eq!((c3, &s3), (c0, &s0), "{label} detail mismatch");
        assert_eq!((c4, &s4), (c0, &s0), "{label} env detail mismatch");
        let files0 = collect_files(&out_off);
        assert_eq!(collect_files(&out_text), files0, "{label} text files");
        assert_eq!(collect_files(&out_json), files0, "{label} json files");
        assert_eq!(collect_files(&out_detail), files0, "{label} detail files");
        assert_eq!(
            collect_files(&out_env_detail),
            files0,
            "{label} env detail files"
        );
    }

    // Cover-preview parity
    let (cov_pdf, cov_json) = cover_inputs(&dir);
    let cov_off = dir.join("cov-off.png");
    let cov_detail = dir.join("cov-detail.png");
    let (cc0, cs0, _) = shem(
        &[
            "cover-preview",
            "--finishing",
            cov_json.to_str().unwrap(),
            cov_pdf.to_str().unwrap(),
            cov_off.to_str().unwrap(),
        ],
        &[],
    );
    let (cc1, cs1, ce1) = shem(
        &[
            "cover-preview",
            "--finishing",
            cov_json.to_str().unwrap(),
            "--profile",
            "json",
            "--profile-detail",
            cov_pdf.to_str().unwrap(),
            cov_detail.to_str().unwrap(),
        ],
        &[],
    );
    assert_eq!((cc1, cs1.as_slice()), (cc0, cs0.as_slice()));
    assert_eq!(
        std::fs::read(&cov_off).unwrap(),
        std::fs::read(&cov_detail).unwrap()
    );
    assert_eq!(
        last_json_line(&ce1).object().unwrap().get("detail"),
        Some(&Value::Bool(true))
    );

    // RIP parity
    let (rip_pdf, rip_plates, rip_job) = rip_inputs(&dir);
    let rip_off = dir.join("rip-off");
    let rip_detail = dir.join("rip-detail");
    let (rc0, rs0, _) = shem(
        &[
            "rip",
            rip_pdf.to_str().unwrap(),
            "--plates",
            rip_plates.to_str().unwrap(),
            "--job",
            rip_job.to_str().unwrap(),
            "--output",
            rip_off.to_str().unwrap(),
        ],
        &[],
    );
    let (rc1, rs1, re1) = shem(
        &[
            "rip",
            rip_pdf.to_str().unwrap(),
            "--plates",
            rip_plates.to_str().unwrap(),
            "--job",
            rip_job.to_str().unwrap(),
            "--output",
            rip_detail.to_str().unwrap(),
            "--profile",
            "json",
            "--profile-detail",
        ],
        &[],
    );
    assert_eq!((rc1, rs1), (rc0, rs0));
    assert_eq!(collect_files(&rip_off), collect_files(&rip_detail));
    assert_eq!(
        last_json_line(&re1).object().unwrap().get("detail"),
        Some(&Value::Bool(true))
    );
}

#[test]
fn adr0133_i2_default_and_detail_profile_consistency() {
    let dir = scratch("adr0133-i2");
    let multi = dir.join("multi.pdf");
    std::fs::write(&multi, multi_page_pdf(8)).unwrap();

    for jobs in [1usize, 4usize] {
        let jobs_str = jobs.to_string();
        for (mode_label, extra_args, env, expect_detail) in [
            ("default", vec![], vec![], false),
            ("flag-detail", vec!["--profile-detail"], vec![], true),
            (
                "env-detail",
                vec![],
                vec![("SHEM_PROFILE_DETAIL", "1")],
                true,
            ),
        ] {
            let out = dir.join(format!("out-{jobs}-{mode_label}"));
            let mut args = vec!["render", "--jobs", &jobs_str, "--profile", "json"];
            args.extend(extra_args);
            args.push(multi.to_str().unwrap());
            args.push(out.to_str().unwrap());
            let (code, _, stderr) = shem(&args, &env);
            assert_eq!(code, 0, "{mode_label} jobs={jobs}: {stderr}");

            let val = last_json_line(&stderr);
            let root = val.object().unwrap();
            assert_eq!(u64_field(root, "schemaVersion"), 1);
            assert_eq!(
                root.get("detail"),
                Some(&Value::Bool(expect_detail)),
                "{mode_label} jobs={jobs}: {stderr}"
            );
            let total_us = u64_field(root, "totalUs");
            let pages = u64_field(root, "pages") as usize;
            assert_eq!(pages, 8);

            let phases = root.get("phases").and_then(Value::object).unwrap();
            let pdf_parse_us = u64_field(phases, "pdfParseUs");
            let check_pages_us = u64_field(phases, "checkPagesUs");
            let render_ws_us = u64_field(phases, "renderToWorkspaceUs");
            let canvas_fill_us = u64_field(phases, "canvasFillUs");
            let encode_png_us = u64_field(phases, "encodePngUs");
            let write_file_us = u64_field(phases, "writeFileUs");

            if expect_detail {
                assert!(
                    render_ws_us >= canvas_fill_us,
                    "render_ws_us={render_ws_us} < canvas_fill_us={canvas_fill_us}"
                );
            } else {
                assert_eq!(canvas_fill_us, 0, "default mode must report canvasFillUs=0");
            }
            if jobs == 1 {
                let sum_phases =
                    pdf_parse_us + check_pages_us + render_ws_us + encode_png_us + write_file_us;
                assert!(
                    total_us >= sum_phases,
                    "total_us={total_us} < sum_phases={sum_phases}"
                );
            }

            let workers = root.get("workers").and_then(Value::array).unwrap();
            let mut worker_pages = 0usize;
            for w in workers {
                let wo = w.object().unwrap();
                worker_pages += u64_field(wo, "pages") as usize;
                let elapsed = u64_field(wo, "elapsedUs");
                let w_check = u64_field(wo, "checkPagesUs");
                let w_render = u64_field(wo, "renderToWorkspaceUs");
                let w_fill = u64_field(wo, "canvasFillUs");
                let w_enc = u64_field(wo, "encodePngUs");
                let w_write = u64_field(wo, "writeFileUs");
                assert!(w_render >= w_fill);
                if !expect_detail {
                    assert_eq!(w_fill, 0);
                }
                assert!(elapsed >= w_check + w_render + w_enc + w_write);
            }
            assert_eq!(worker_pages, pages);

            let alloc = root.get("alloc").and_then(Value::object).unwrap();
            let alloc_bytes = u64_field(alloc, "allocBytes");
            let peak_bytes = u64_field(alloc, "peakBytes");
            let live_bytes = u64_field(alloc, "liveBytes");
            assert!(alloc_bytes >= peak_bytes);
            assert!(peak_bytes >= live_bytes);
        }
    }
}

#[test]
fn adr0133_i1_i2_profile_detail_flag_and_env_validation() {
    let dir = scratch("adr0133-val");
    let multi = dir.join("multi.pdf");
    std::fs::write(&multi, multi_page_pdf(1)).unwrap();

    // --profile-detail without --profile or SHEM_PROFILE -> exit 64
    let (c_render, _, _) = shem(
        &[
            "render",
            "--profile-detail",
            multi.to_str().unwrap(),
            dir.join("out-bad1").to_str().unwrap(),
        ],
        &[],
    );
    assert_eq!(c_render, 64);

    let (cov_pdf, cov_json) = cover_inputs(&dir);
    let (c_cov, _, _) = shem(
        &[
            "cover-preview",
            "--finishing",
            cov_json.to_str().unwrap(),
            "--profile-detail",
            cov_pdf.to_str().unwrap(),
            dir.join("cov-bad.png").to_str().unwrap(),
        ],
        &[],
    );
    assert_eq!(c_cov, 64);

    let (rip_pdf, rip_plates, rip_job) = rip_inputs(&dir);
    let (c_rip, _, _) = shem(
        &[
            "rip",
            rip_pdf.to_str().unwrap(),
            "--plates",
            rip_plates.to_str().unwrap(),
            "--job",
            rip_job.to_str().unwrap(),
            "--output",
            dir.join("rip-bad").to_str().unwrap(),
            "--profile-detail",
        ],
        &[],
    );
    assert_eq!(c_rip, 64);

    // Invalid SHEM_PROFILE_DETAIL=2 -> exit 64
    let (c_env_bad, _, _) = shem(
        &[
            "render",
            "--profile",
            "json",
            multi.to_str().unwrap(),
            dir.join("out-bad2").to_str().unwrap(),
        ],
        &[("SHEM_PROFILE_DETAIL", "2")],
    );
    assert_eq!(c_env_bad, 64);

    let (c_env_bad_no_prof, _, _) = shem(
        &[
            "render",
            multi.to_str().unwrap(),
            dir.join("out-bad3").to_str().unwrap(),
        ],
        &[("SHEM_PROFILE_DETAIL", "2")],
    );
    assert_eq!(c_env_bad_no_prof, 64);

    // SHEM_PROFILE_DETAIL=1 without --profile -> exit 0, no profile output on stderr
    let out_off = dir.join("out-off");
    let out_env_only = dir.join("out-env-only");
    let (c_off, s_off, _) = shem(
        &["render", multi.to_str().unwrap(), out_off.to_str().unwrap()],
        &[],
    );
    let (c_env_only, s_env_only, e_env_only) = shem(
        &[
            "render",
            multi.to_str().unwrap(),
            out_env_only.to_str().unwrap(),
        ],
        &[("SHEM_PROFILE_DETAIL", "1")],
    );
    assert_eq!((c_env_only, s_env_only), (c_off, s_off));
    assert_eq!(collect_files(&out_env_only), collect_files(&out_off));
    assert!(
        !e_env_only.contains("shem profile:") && !e_env_only.contains("schemaVersion"),
        "unexpected profile output when profiling is disabled: {e_env_only}"
    );
}

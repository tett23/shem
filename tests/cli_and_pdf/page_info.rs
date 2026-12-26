//! Geometry-only page information (docs/adr/0144).

#[path = "../common/pdfcrypt.rs"]
mod pdfcrypt;

use crate::cli::{pdf_of_objects, scratch, shem};
use crate::json::{self, Value};
use pdfcrypt::{Encryption, sample_objects, write};
use std::process::Command;

fn info(out: &str) -> Value {
    json::parse(out.as_bytes()).expect("page-info JSON")
}

fn integer(value: &Value, key: &str) -> usize {
    value.object().unwrap()[key].integer().unwrap()
}

#[test]
fn adr0144_i1_i2_dimensions_match_png_and_pages_are_ordered() {
    let dir = scratch("adr0144-dimensions");
    let pdf = pdf_of_objects(&[
        "<< /Type /Catalog /Pages 2 0 R >>".into(),
        "<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 /MediaBox [0 0 20 10] /CropBox [2 1 9 5] >>".into(),
        "<< /Type /Page /Parent 2 0 R /Resources << >> >>".into(),
        "<< /Type /Page /Parent 2 0 R /Rotate 90 /UserUnit 2 /TrimBox [3 2 8 4] /Resources << >> >>".into(),
    ]);
    let input = dir.join("input.pdf");
    std::fs::write(&input, &pdf).unwrap();
    let input = input.to_str().unwrap();
    for box_name in ["media", "crop", "trim"] {
        let (status, out, err) = shem(&["page-info", "--dpi", "72", "--box", box_name, input]);
        assert_eq!(status, 0, "{err}");
        assert!(out.ends_with('\n'));
        let value = info(&out);
        let object = value.object().unwrap();
        assert_eq!(integer(&value, "schemaVersion"), 1);
        assert_eq!(integer(&value, "dpi"), 72);
        assert_eq!(object["box"].text(), Some(box_name));
        assert_eq!(integer(&value, "pageCount"), 2);
        let sha = object["pdfSha256"].text().unwrap();
        assert_eq!(sha.len(), 64);
        assert!(
            sha.bytes()
                .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
        );
        let pages = object["pages"].array().unwrap();
        assert_eq!(pages.len(), 2);
        for (index, page) in pages.iter().enumerate() {
            assert_eq!(integer(page, "page"), index + 1);
            let output = dir.join(format!("out-{box_name}-{index}"));
            let (render_status, _, render_err) = shem(&[
                "render",
                "--dpi",
                "72",
                "--box",
                box_name,
                "--pages",
                &(index + 1).to_string(),
                input,
                output.to_str().unwrap(),
            ]);
            assert_eq!(render_status, 0, "{render_err}");
            let png = std::fs::read(output.join(format!("page-{:04}.png", index + 1))).unwrap();
            let width = u32::from_be_bytes(png[16..20].try_into().unwrap()) as usize;
            let height = u32::from_be_bytes(png[20..24].try_into().unwrap()) as usize;
            assert_eq!(
                (integer(page, "width"), integer(page, "height")),
                (width, height)
            );
        }
    }
}

#[test]
fn adr0144_i3_geometry_failure_has_no_partial_json() {
    let dir = scratch("adr0144-bad-geometry");
    let pdf = pdf_of_objects(&[
        "<< /Type /Catalog /Pages 2 0 R >>".into(),
        "<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 >>".into(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 20 10] >>".into(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 20 10] /UserUnit 0 >>".into(),
    ]);
    let input = dir.join("input.pdf");
    std::fs::write(&input, pdf).unwrap();
    let (status, out, err) = shem(&["page-info", input.to_str().unwrap()]);
    assert_eq!(status, 1, "{err}");
    assert!(out.is_empty());
    assert!(err.contains("page 2"), "{err}");
}

#[test]
fn adr0144_i4_does_not_decode_broken_content_stream() {
    let dir = scratch("adr0144-bad-content");
    let pdf = pdf_of_objects(&[
        "<< /Type /Catalog /Pages 2 0 R >>".into(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".into(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 20 10] /Contents 4 0 R >>".into(),
        "<< /Filter /FlateDecode /Length 4 >>\nstream\njunk\nendstream".into(),
    ]);
    let input = dir.join("input.pdf");
    std::fs::write(&input, pdf).unwrap();
    let input = input.to_str().unwrap();
    let (status, out, err) = shem(&["page-info", input]);
    assert_eq!(status, 0, "{err}");
    let value = info(&out);
    assert_eq!(integer(&value, "pageCount"), 1);
    assert_eq!(integer(&value, "dpi"), 150);
    assert_eq!(value.object().unwrap()["box"].text(), Some("media"));
    let (render_status, _, _) = shem(&["render", input, dir.join("render").to_str().unwrap()]);
    assert_eq!(render_status, 1);
}

#[test]
fn adr0144_a2_password_option_and_environment() {
    let dir = scratch("adr0144-encrypted");
    let input = dir.join("input.pdf");
    std::fs::write(
        &input,
        write(
            &sample_objects(),
            Some(&Encryption::new(4, b"user", b"owner")),
        ),
    )
    .unwrap();
    let input = input.to_str().unwrap();
    for (password, environment) in [(Some("user"), None), (None, Some("owner"))] {
        let mut command = Command::new(env!("CARGO_BIN_EXE_shem"));
        command.arg("page-info").env_remove("SHEM_PASSWORD");
        if let Some(value) = password {
            command.args(["--password", value]);
        }
        if let Some(value) = environment {
            command.env("SHEM_PASSWORD", value);
        }
        let output = command.arg(input).output().unwrap();
        assert_eq!(
            output.status.code(),
            Some(0),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert_eq!(
            integer(
                &info(&String::from_utf8(output.stdout).unwrap()),
                "pageCount"
            ),
            1
        );
    }
    let (status, out, err) = shem(&["page-info", "--password", "wrong", input]);
    assert_eq!(status, 1, "{err}");
    assert!(out.is_empty());
}

#[test]
fn adr0144_a4_help_and_error_codes() {
    let (status, human, err) = shem(&["help", "page-info"]);
    assert_eq!(status, 0, "{err}");
    assert!(human.contains("shem page-info"));
    let (status, ai, err) = shem(&["help", "page-info", "--ai"]);
    assert_eq!(status, 0, "{err}");
    assert_eq!(
        info(&ai).object().unwrap()["command"].text(),
        Some("page-info")
    );
    for args in [
        &["page-info", "--dpi", "0"][..],
        &["page-info", "--box", "bad"][..],
        &["page-info", "--dpi", "72", "--dpi", "72"][..],
        &["page-info", "--unknown"][..],
    ] {
        let (status, out, _) = shem(args);
        assert_eq!(status, 64, "{args:?}");
        assert!(out.is_empty());
    }
    let (status, out, _) = shem(&["page-info", "/no/such/input.pdf"]);
    assert_eq!(status, 1);
    assert!(out.is_empty());
}

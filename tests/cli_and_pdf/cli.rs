//! The command line (docs/adr/0007).

use std::path::{Path, PathBuf};
use std::process::Command;

#[path = "../common/type1.rs"]
pub(crate) mod type1;

use crate::json;

pub(crate) fn shem(args: &[&str]) -> (i32, String, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_shem"))
        .args(args)
        .output()
        .unwrap();
    (
        out.status.code().unwrap(),
        String::from_utf8(out.stdout).unwrap(),
        String::from_utf8(out.stderr).unwrap(),
    )
}

/// A new empty directory for a test.
pub(crate) fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("shem-cli-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn fixture(name: &str) -> String {
    format!(
        "{}/tests/fixtures/golem/{name}.pdf",
        env!("CARGO_MANIFEST_DIR")
    )
}

#[test]
fn render_selects_a_page_box_with_rotation_and_user_unit() {
    let dir = scratch("page-box");
    let pdf = pdf_of_objects(&[
        "<< /Type /Catalog /Pages 2 0 R >>".into(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".into(),
        concat!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 20 10] ",
            "/CropBox [2 1 9 5] /Rotate 90 /UserUnit 2 /Resources << >> >>"
        )
        .into(),
    ]);
    let input = write_pdf(&dir, "boxes.pdf", &pdf);
    for (options, width, height) in [(&["--box", "crop"][..], 8, 14), (&[][..], 20, 40)] {
        let mut args = vec!["render", "--dpi", "72"];
        args.extend_from_slice(options);
        args.extend([&input, dir.to_str().unwrap()]);
        let (status, _, err) = shem(&args);
        assert_eq!(status, 0, "{err}");
        let png = std::fs::read(dir.join("page-0001.png")).unwrap();
        assert_eq!(u32::from_be_bytes(png[16..20].try_into().unwrap()), width);
        assert_eq!(u32::from_be_bytes(png[20..24].try_into().unwrap()), height);
    }
}

#[test]
fn render_rejects_incorrect_page_box_options() {
    for (options, diagnostic) in [
        (&["--box"][..], "--box needs a value"),
        (&["--box", "unknown"][..], "--box must be"),
        (
            &["--box", "media", "--box", "crop"][..],
            "--box is given twice",
        ),
    ] {
        let mut args = vec!["render"];
        args.extend_from_slice(options);
        let (status, _, err) = shem(&args);
        assert_eq!(status, 64, "{err}");
        assert!(err.contains(diagnostic), "{err}");
    }
}

fn files(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .map(|r| {
            r.map(|e| e.unwrap().file_name().into_string().unwrap())
                .collect()
        })
        .unwrap_or_default();
    names.sort();
    names
}

/// A PDF of pages with the given contents.
fn pdf(contents: &[&str], media_box: &str) -> Vec<u8> {
    let n = contents.len();
    let kids: Vec<String> = (0..n).map(|i| format!("{} 0 R", 3 + 2 * i)).collect();
    let mut objects = vec![
        "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
        format!("<< /Type /Pages /Kids [{}] /Count {n} >>", kids.join(" ")),
    ];
    contents.iter().enumerate().for_each(|(i, c)| {
        objects.push(format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [{media_box}] /Resources << >> /Contents {} 0 R >>",
            4 + 2 * i
        ));
        objects.push(format!("<< /Length {} >>\nstream\n{c}\nendstream", c.len()));
    });
    let mut out = b"%PDF-1.6\n".to_vec();
    let offsets: Vec<usize> = objects
        .iter()
        .enumerate()
        .map(|(i, o)| {
            let at = out.len();
            out.extend(format!("{} 0 obj\n{o}\nendobj\n", i + 1).into_bytes());
            at
        })
        .collect();
    let xref = out.len();
    out.extend(format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).into_bytes());
    offsets
        .iter()
        .for_each(|o| out.extend(format!("{o:010} 00000 n \n").into_bytes()));
    out.extend(
        format!(
            "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n",
            objects.len() + 1
        )
        .into_bytes(),
    );
    out
}

/// A one-page PDF with the given MediaBox and content, whose font F1 is
/// the font F2 of the fixture sample.pdf (Source Sans Pro, CFF), with the
/// CIDs of its W array.
fn pdf_with_a_font(content: &str, media_box: &str) -> Vec<u8> {
    use shem::pdf::{Document, Object};
    let sample = std::fs::read(fixture("sample")).unwrap();
    let doc = Document::parse(&sample).unwrap();
    let page = &doc.pages().unwrap()[0];
    let fonts = doc.get_dict(&page.resources, "Font").unwrap().unwrap();
    let type0 = doc.resolve(&fonts[b"F2".as_slice()]).unwrap();
    let Some(Object::Array(descendants)) = doc
        .get(type0.as_dict().unwrap(), "DescendantFonts")
        .unwrap()
    else {
        panic!()
    };
    let cidfont = doc.resolve(&descendants[0]).unwrap();
    let cidfont = cidfont.as_dict().unwrap();
    let descriptor = doc.get_dict(cidfont, "FontDescriptor").unwrap().unwrap();
    let Some(Object::Stream(file)) = doc.get(&descriptor, "FontFile3").unwrap() else {
        panic!()
    };
    let program = file.data;
    let objects: Vec<Vec<u8>> = vec![
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [{media_box}] /Resources << /Font << /F1 5 0 R >> >> /Contents 4 0 R >>"
        )
        .into_bytes(),
        format!("<< /Length {} >>\nstream\n{content}\nendstream", content.len()).into_bytes(),
        b"<< /Type /Font /Subtype /Type0 /BaseFont /X /Encoding /Identity-H /DescendantFonts [6 0 R] >>".to_vec(),
        b"<< /Type /Font /Subtype /CIDFontType0 /BaseFont /X /CIDSystemInfo << /Registry (Adobe) /Ordering (Identity) /Supplement 0 >> /FontDescriptor 7 0 R /DW 500 >>".to_vec(),
        b"<< /Type /FontDescriptor /FontName /X /Flags 4 /FontFile3 8 0 R >>".to_vec(),
        [
            format!(
                "<< /Filter /FlateDecode /Length {} /Subtype /CIDFontType0C >>\nstream\n",
                program.len()
            )
            .into_bytes(),
            program,
            b"\nendstream".to_vec(),
        ]
        .concat(),
    ];
    let mut out = b"%PDF-1.6\n".to_vec();
    let offsets: Vec<usize> = objects
        .iter()
        .enumerate()
        .map(|(i, o)| {
            let at = out.len();
            out.extend(format!("{} 0 obj\n", i + 1).into_bytes());
            out.extend(o);
            out.extend(b"\nendobj\n");
            at
        })
        .collect();
    let xref = out.len();
    out.extend(format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).into_bytes());
    offsets
        .iter()
        .for_each(|o| out.extend(format!("{o:010} 00000 n \n").into_bytes()));
    out.extend(
        format!(
            "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n",
            objects.len() + 1
        )
        .into_bytes(),
    );
    out
}

fn write_pdf(dir: &Path, name: &str, data: &[u8]) -> String {
    let path = dir.join(name);
    std::fs::write(&path, data).unwrap();
    path.to_str().unwrap().to_string()
}

#[test]
fn renders_every_page() {
    let dir = scratch("every");
    let out = dir.join("out");
    let (code, stdout, stderr) = shem(&["render", &fixture("sample"), out.to_str().unwrap()]);
    assert_eq!((code, stdout.as_str(), stderr.as_str()), (0, "", ""));
    assert_eq!(
        files(&out),
        vec!["page-0001.png", "page-0002.png", "page-0003.png"]
    );
    let png = std::fs::read(out.join("page-0001.png")).unwrap();
    assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
}

#[test]
fn page_numbers_have_as_many_digits_as_the_page_count() {
    let dir = scratch("digits");
    let input = write_pdf(&dir, "many.pdf", &pdf(&vec![""; 12345], "0 0 1 1"));
    let out = dir.join("out");
    let (code, _, stderr) = shem(&["render", "--pages", "1-2", &input, out.to_str().unwrap()]);
    assert_eq!(code, 0, "{stderr}");
    assert_eq!(files(&out), vec!["page-00001.png", "page-00002.png"]);
}

#[test]
fn pages_and_their_errors() {
    let dir = scratch("pages");
    let out = dir.join("out");
    let o = out.to_str().unwrap();
    let input = fixture("sample");
    assert_eq!(shem(&["render", "--pages", "2-3", &input, o]).0, 0);
    assert_eq!(files(&out), vec!["page-0002.png", "page-0003.png"]);
    let out2 = dir.join("out2");
    assert_eq!(
        shem(&["render", "--pages", "1,3", &input, out2.to_str().unwrap()]).0,
        0
    );
    assert_eq!(files(&out2), vec!["page-0001.png", "page-0003.png"]);
    for bad in ["0", "3-2", "x", "1-", "-2", ""] {
        assert_eq!(shem(&["render", "--pages", bad, &input, o]).0, 64, "{bad}");
    }
    let (code, _, stderr) = shem(&["render", "--pages", "99", &input, o]);
    assert_eq!(code, 1);
    assert!(stderr.contains("page 99"), "{stderr}");
}

#[test]
fn usage_errors() {
    let input = fixture("sample");
    let dir = scratch("usage");
    let o = dir.join("out");
    let o = o.to_str().unwrap();
    for args in [
        vec!["render", "--dpi", "0", &input, o],
        vec!["render", "--dpi", "1201", &input, o],
        vec!["render", "--dpi", "1.5", &input, o],
        vec!["render", "--dpi", "72", "--dpi", "72", &input, o],
        vec!["render", "--format", "jpg", &input, o],
        vec!["render", "--unknown", &input, o],
        vec!["render", &input],
        vec!["render", &input, o, "extra"],
        vec!["render", "--dpi"],
        vec!["paint", &input, o],
    ] {
        let (code, _, stderr) = shem(&args);
        assert_eq!(code, 64, "{args:?}");
        assert!(stderr.contains("usage"), "{args:?}: {stderr}");
    }
    assert!(files(&dir).is_empty());
}

#[test]
fn options_may_come_anywhere_after_the_subcommand() {
    let dir = scratch("anywhere");
    let out = dir.join("out");
    let (code, _, stderr) = shem(&[
        "render",
        &fixture("sample"),
        "--dpi",
        "36",
        out.to_str().unwrap(),
        "--format",
        "ppm",
    ]);
    assert_eq!(code, 0, "{stderr}");
    let ppm = std::fs::read(out.join("page-0001.ppm")).unwrap();
    assert!(ppm.starts_with(b"P6\n"));
    // The file written as it is rendered is the bytes of encode_ppm (docs/adr/0013).
    let data = std::fs::read(fixture("sample")).unwrap();
    let doc = shem::pdf::Document::parse(&data).unwrap();
    let canvas = shem::render::render_page(&doc, &doc.pages().unwrap()[0], 36).unwrap();
    assert_eq!(ppm, shem::png::encode_ppm(&canvas));
}

#[test]
fn the_output_directory() {
    let dir = scratch("output");
    let out = dir.join("a").join("b");
    std::fs::create_dir_all(&out).unwrap();
    std::fs::write(out.join("page-0001.png"), b"old").unwrap();
    std::fs::write(out.join("other.txt"), b"keep").unwrap();
    assert_eq!(
        shem(&[
            "render",
            "--pages",
            "1",
            &fixture("sample"),
            out.to_str().unwrap()
        ])
        .0,
        0
    );
    assert_ne!(std::fs::read(out.join("page-0001.png")).unwrap(), b"old");
    assert_eq!(std::fs::read(out.join("other.txt")).unwrap(), b"keep");
    // a directory that does not exist is made
    let fresh = dir.join("x").join("y");
    assert_eq!(
        shem(&[
            "render",
            "--pages",
            "1",
            &fixture("sample"),
            fresh.to_str().unwrap()
        ])
        .0,
        0
    );
    assert_eq!(files(&fresh), vec!["page-0001.png"]);
}

#[test]
fn nothing_is_written_when_a_later_page_is_out_of_the_subset() {
    let dir = scratch("later");
    let input = write_pdf(
        &dir,
        "bad.pdf",
        &pdf(&["0 0 1 1 re f", "", "q /GS d0 Q"], "0 0 10 10"),
    );
    let out = dir.join("out");
    let (code, stdout, stderr) = shem(&["render", &input, out.to_str().unwrap()]);
    assert_eq!(code, 1);
    assert_eq!(stdout, "");
    assert_eq!(
        stderr,
        format!("shem: {input}: page 3: offset 6: unsupported operator d0\n")
    );
    assert!(files(&out).is_empty());
}

#[test]
fn adr0040_i3_leaving_a_text_clip_mode_stops_before_writing() {
    let dir = scratch("invalid-text-clip");
    let input = write_pdf(
        &dir,
        "bad.pdf",
        &pdf(&["0 0 1 1 re f", "BT 7 Tr 0 Tr ET"], "0 0 10 10"),
    );
    let out = dir.join("out");
    let (code, stdout, stderr) = shem(&["render", &input, out.to_str().unwrap()]);
    assert_eq!(code, 1);
    assert!(stdout.is_empty());
    assert!(stderr.contains("page 2: offset 10:"), "{stderr}");
    assert!(stderr.contains("clipping text rendering mode"), "{stderr}");
    assert!(files(&out).is_empty());
}

fn pdf_with_truetype_on_page_two(
    encoding: &str,
    cid_map: &str,
    text: &str,
    extra_stream_options: &str,
    extra_stream_data: &[u8],
) -> Vec<u8> {
    pdf_of_byte_objects(&truetype_page_two_objects(
        encoding,
        cid_map,
        text,
        extra_stream_options,
        extra_stream_data,
    ))
}

fn truetype_page_two_objects(
    encoding: &str,
    cid_map: &str,
    text: &str,
    extra_stream_options: &str,
    extra_stream_data: &[u8],
) -> Vec<Vec<u8>> {
    use shem::pdf::{Document, Object};

    let sample = std::fs::read(fixture("truetype")).unwrap();
    let source = Document::parse(&sample).unwrap();
    // Object 10 in this fixture holds the embedded Source Serif TrueType.
    let Object::Stream(program) = source.load(10).unwrap() else {
        panic!("missing TrueType program in the fixture");
    };
    let program = source.stream_data(&program).unwrap();
    let stream = |data: &[u8], options: &str| {
        let mut bytes = format!("<< /Length {} {options} >>\nstream\n", data.len()).into_bytes();
        bytes.extend_from_slice(data);
        bytes.extend(b"\nendstream");
        bytes
    };
    vec![
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R 5 0 R] /Count 2 >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 40 40] /Contents 4 0 R >>".to_vec(),
        stream(b"0 0 10 10 re f", ""),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 40 40] /Resources << /Font << /F1 7 0 R >> >> /Contents 6 0 R >>".to_vec(),
        stream(format!("BT /F1 10 Tf 1 0 0 1 5 5 Tm {text} Tj ET").as_bytes(), ""),
        format!("<< /Type /Font /Subtype /Type0 /BaseFont /X /Encoding {encoding} /DescendantFonts [8 0 R] >>").into_bytes(),
        format!("<< /Type /Font /Subtype /CIDFontType2 /BaseFont /X /CIDSystemInfo << /Registry (Adobe) /Ordering (Identity) /Supplement 0 >> /FontDescriptor 9 0 R /CIDToGIDMap {cid_map} >>").into_bytes(),
        b"<< /Type /FontDescriptor /FontName /X /Flags 4 /FontFile2 10 0 R >>".to_vec(),
        stream(&program, ""),
        stream(extra_stream_data, extra_stream_options),
    ]
}

#[test]
fn adr0055_i3_unsupported_opentype_on_the_last_page_writes_no_images() {
    let dir = scratch("unsupported-opentype");
    let mut objects = truetype_page_two_objects("/Identity-H", "/Identity", "<0001>", "", b"");
    objects[8] = b"<< /Type /FontDescriptor /FontName /X /Flags 4 /FontFile3 10 0 R >>".to_vec();
    let cidfont_type2 = objects[7].clone();
    let cidfont_type0 = String::from_utf8(cidfont_type2.clone())
        .unwrap()
        .replace("CIDFontType2", "CIDFontType0")
        .into_bytes();
    let empty_otto = b"OTTO\0\0\0\0\0\0\0\0";
    let fvar = b"\0\x01\0\0\0\x01\0\0\0\0\0\0fvar\0\0\0\0\0\0\0\x1c\0\0\0\0";
    let cff2 = b"OTTO\0\x02\0\0\0\0\0\0\
        CFF2\0\0\0\0\0\0\0\x2c\0\0\0\x04\
        cmap\0\0\0\0\0\0\0\x30\0\0\0\x04\x02\0\0\0\0\0\0\0";
    let collection = b"ttcf\0\x01\0\0\0\0\0\x01\0\0\0\x10";
    // CFF2 and fvar are read since docs/adr/0067; these two programs are
    // malformed, and still stop the rendering.
    for (name, program, descendant, diagnostic) in [
        ("mismatch", &empty_otto[..], &cidfont_type2, "sfnt version"),
        (
            "cff2",
            &cff2[..],
            &cidfont_type0,
            "FontFile3 Subtype OpenType",
        ),
        (
            "collection",
            &collection[..],
            &cidfont_type2,
            "sfnt version",
        ),
        (
            "variable",
            &fvar[..],
            &cidfont_type2,
            "FontFile3 Subtype OpenType",
        ),
        (
            "pdf-1.5",
            &empty_otto[..],
            &cidfont_type0,
            "requires PDF 1.6 or later",
        ),
    ] {
        objects[7] = descendant.clone();
        objects[9] = [
            format!(
                "<< /Length {} /Subtype /OpenType >>\nstream\n",
                program.len()
            )
            .as_bytes(),
            program,
            b"\nendstream",
        ]
        .concat();
        let mut pdf = pdf_of_byte_objects(&objects);
        if name == "pdf-1.5" {
            pdf[b"%PDF-1.".len()] = b'5';
        }
        let input = write_pdf(&dir, &format!("{name}.pdf"), &pdf);
        for (mode, options) in [
            ("default", &[][..]),
            ("mark", &["--on-unsupported", "mark"][..]),
        ] {
            let out = dir.join(format!("{name}-{mode}"));
            let mut args = vec!["render"];
            args.extend_from_slice(options);
            args.extend([input.as_str(), out.to_str().unwrap()]);
            let (status, stdout, stderr) = shem(&args);
            assert_eq!(status, 1, "{name}/{mode}: {stderr}");
            assert!(stdout.is_empty(), "{name}/{mode}: {stdout}");
            assert!(
                stderr.contains("page 2:") && stderr.contains(diagnostic),
                "{name}/{mode}: {stderr}"
            );
            assert!(files(&out).is_empty(), "{name}/{mode}");
        }
    }
}

#[test]
fn adr0043_i3_invalid_used_mappings_on_page_two_prevent_all_output() {
    for (name, map, diagnostic) in [
        ("missing", &[0, 0][..], "CIDToGIDMap has no entry for CID 1"),
        (
            "out-of-range",
            &[0, 0, 0xff, 0xff][..],
            "glyph 65535 is not in the font",
        ),
    ] {
        let pdf = pdf_with_truetype_on_page_two("/Identity-H", "11 0 R", "<0001>", "", map);
        let dir = scratch(name);
        let pathname = write_pdf(&dir, "map.pdf", &pdf);
        let (code, _, error) = shem(&["render", "--dpi", "72", &pathname, dir.to_str().unwrap()]);
        assert_eq!(code, 1);
        assert!(
            error.contains("page 2:") && error.contains(diagnostic),
            "{error}"
        );
        assert_eq!(files(&dir), ["map.pdf"]);
    }
}

#[test]
fn adr0044_i4_a_malformed_cmap_on_page_two_prevents_all_output() {
    let data = pdf_with_truetype_on_page_two(
        "11 0 R",
        "/Identity",
        "<41>",
        "/Type /CMap /CMapName /Example /CIDSystemInfo << /Registry (Adobe) /Ordering (Identity) /Supplement 0 >>",
        b"begincmap /CMapName /Example def \
          /CIDSystemInfo << /Registry (Adobe) /Ordering (Identity) /Supplement 0 >> def \
          1 begincodespacerange <00> <7f> endcodespacerange \
          2 begincidchar <41> 1 endcidchar endcmap",
    );
    let dir = scratch("malformed-embedded-cmap");
    let path = write_pdf(&dir, "cmap.pdf", &data);
    let out = dir.join("out");
    let (code, stdout, error) = shem(&["render", &path, out.to_str().unwrap()]);
    assert_eq!(code, 1);
    assert!(stdout.is_empty());
    assert!(
        error.contains("page 2:") && error.contains("CMap") && error.contains("endcidchar"),
        "{error}"
    );
    assert!(files(&out).is_empty());
}

#[test]
fn adr0045_i4_a_cmap_cycle_on_page_two_prevents_all_output() {
    let data = pdf_with_truetype_on_page_two(
        "11 0 R",
        "/Identity",
        "<0001>",
        "/Type /CMap /CMapName /Example /CIDSystemInfo << /Registry (Adobe) /Ordering (Identity) /Supplement 0 >> /UseCMap 11 0 R",
        b"begincmap /CMapName /Example def \
          /CIDSystemInfo << /Registry (Adobe) /Ordering (Identity) /Supplement 0 >> def \
          /Example usecmap endcmap",
    );
    let dir = scratch("cyclic-embedded-cmap");
    let path = write_pdf(&dir, "cmap.pdf", &data);
    let out = dir.join("out");
    let (code, stdout, error) = shem(&["render", &path, out.to_str().unwrap()]);
    assert_eq!(code, 1);
    assert!(stdout.is_empty());
    assert!(
        error.contains("page 2:") && error.contains("cycle in CMap UseCMap chain"),
        "{error}"
    );
    assert!(files(&out).is_empty());
}

#[test]
fn adr0047_i3_bad_simple_font_widths_on_page_two_prevent_all_output() {
    let mut objects = truetype_page_two_objects("/Identity-H", "/Identity", "<41>", "", b"");
    objects[6] = b"<< /Type /Font /Subtype /TrueType /BaseFont /X /Encoding /WinAnsiEncoding /FontDescriptor 9 0 R /FirstChar 65 /LastChar 66 /Widths [500] >>".to_vec();
    objects[8] = b"<< /Type /FontDescriptor /FontName /X /Flags 32 /FontFile2 10 0 R >>".to_vec();
    let dir = scratch("bad-simple-font");
    let path = write_pdf(&dir, "font.pdf", &pdf_of_byte_objects(&objects));
    let out = dir.join("out");
    let (code, stdout, error) = shem(&["render", &path, out.to_str().unwrap()]);
    assert_eq!(code, 1);
    assert!(stdout.is_empty());
    assert!(
        error.contains("page 2:") && error.contains("Widths"),
        "{error}"
    );
    assert!(files(&out).is_empty());
}

#[test]
fn adr0048_i3_a_broken_symbol_font_on_page_two_prevents_all_output() {
    let mut objects = truetype_page_two_objects("/Identity-H", "/Identity", "<41>", "", b"");
    objects[6] = b"<< /Type /Font /Subtype /TrueType /BaseFont /X /Encoding /WinAnsiEncoding /FontDescriptor 9 0 R /FirstChar 65 /LastChar 65 /Widths [500] >>".to_vec();
    objects[9] = b"<< /Length 4 >>\nstream\nXXXX\nendstream".to_vec();
    let dir = scratch("bad-symbol-font");
    let path = write_pdf(&dir, "font.pdf", &pdf_of_byte_objects(&objects));
    let out = dir.join("out");
    let (code, stdout, error) = shem(&["render", &path, out.to_str().unwrap()]);
    assert_eq!(code, 1);
    assert!(stdout.is_empty());
    assert!(
        error.contains("page 2:") && error.contains("malformed TrueType font: sfnt version"),
        "{error}"
    );
    assert!(files(&out).is_empty());
}

#[test]
fn adr0049_i3_overlapping_differences_on_page_two_prevent_all_output() {
    let mut objects = truetype_page_two_objects("/Identity-H", "/Identity", "<41>", "", b"");
    objects[6] = b"<< /Type /Font /Subtype /TrueType /BaseFont /X /Encoding << /Differences [65 /A 65 /B] >> /FontDescriptor 9 0 R /FirstChar 65 /LastChar 65 /Widths [500] >>".to_vec();
    objects[8] = b"<< /Type /FontDescriptor /FontName /X /Flags 32 /FontFile2 10 0 R >>".to_vec();
    let dir = scratch("overlapping-differences");
    let path = write_pdf(&dir, "font.pdf", &pdf_of_byte_objects(&objects));
    let out = dir.join("out");
    let (code, stdout, error) = shem(&["render", &path, out.to_str().unwrap()]);
    assert_eq!(code, 1);
    assert!(stdout.is_empty());
    assert!(
        error.contains("page 2:") && error.contains("Differences") && error.contains("overlap"),
        "{error}"
    );
    assert!(files(&out).is_empty());
}

#[test]
fn adr0050_i4_a_type1c_missing_a_charset_string_on_page_two_writes_no_png() {
    let program = [
        &[1, 0, 4, 1][..],                  // header
        &[0, 1, 1, 1, 2, b'X'],             // Name INDEX
        &[0, 1, 1, 1, 5, 162, 15, 165, 17], // Top DICT INDEX
        &[0, 0, 0, 0],                      // empty String and Global Subr INDEXes
        &[0, 1, 135],                       // charset format 0, missing SID 391
        &[0, 2, 1, 1, 2, 3, 14, 14],        // CharStrings INDEX
    ]
    .concat();
    let stream = |data: &[u8], options: &str| {
        let mut bytes = format!("<< /Length {} {options} >>\nstream\n", data.len()).into_bytes();
        bytes.extend_from_slice(data);
        bytes.extend(b"\nendstream");
        bytes
    };
    let pdf = pdf_of_byte_objects(&[
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R 5 0 R] /Count 2 >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 40 40] /Contents 4 0 R >>".to_vec(),
        stream(b"0 0 10 10 re f", ""),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 40 40] /Resources << /Font << /F1 7 0 R >> >> /Contents 6 0 R >>".to_vec(),
        stream(b"BT /F1 10 Tf <41> Tj ET", ""),
        b"<< /Type /Font /Subtype /Type1 /BaseFont /X /FontDescriptor 8 0 R /FirstChar 65 /LastChar 65 /Widths [500] >>".to_vec(),
        b"<< /Type /FontDescriptor /FontName /X /Flags 4 /FontFile3 9 0 R >>".to_vec(),
        stream(&program, "/Subtype /Type1C"),
    ]);
    let dir = scratch("missing-charset-string");
    let path = write_pdf(&dir, "font.pdf", &pdf);
    let out = dir.join("out");
    let (code, stdout, error) = shem(&["render", &path, out.to_str().unwrap()]);
    assert_eq!(code, 1);
    assert!(stdout.is_empty());
    assert!(
        error.contains("page 2:") && error.contains("SID"),
        "{error}"
    );
    assert!(files(&out).is_empty());
}

#[test]
fn adr0051_i4_an_unsupported_type1_glyph_on_page_two_writes_no_png() {
    let (program, [clear, cipher, trailer]) = type1::program(true, true);
    let stream = |data: &[u8], options: &str| {
        let mut bytes = format!("<< /Length {} {options} >>\nstream\n", data.len()).into_bytes();
        bytes.extend_from_slice(data);
        bytes.extend(b"\nendstream");
        bytes
    };
    let pdf = pdf_of_byte_objects(&[
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R 5 0 R] /Count 2 >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 40 40] /Contents 4 0 R >>".to_vec(),
        stream(b"0 0 10 10 re f", ""),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 40 40] /Resources << /Font << /F1 7 0 R >> >> /Contents 6 0 R >>".to_vec(),
        stream(b"BT /F1 10 Tf <41> Tj ET", ""),
        b"<< /Type /Font /Subtype /Type1 /BaseFont /X /FontDescriptor 8 0 R /FirstChar 65 /LastChar 65 /Widths [500] >>".to_vec(),
        b"<< /Type /FontDescriptor /FontName /X /Flags 4 /FontFile 9 0 R >>".to_vec(),
        stream(&program, &format!("/Length1 {clear} /Length2 {cipher} /Length3 {trailer}")),
    ]);
    let dir = scratch("type1-unsupported-charstring");
    let path = write_pdf(&dir, "font.pdf", &pdf);
    let out = dir.join("out");
    let (code, stdout, error) = shem(&["render", &path, out.to_str().unwrap()]);
    assert_eq!(code, 1);
    assert!(stdout.is_empty());
    assert!(
        error.contains("page 2:")
            && error.contains("unsupported")
            && error.contains("callothersubr"),
        "{error}"
    );
    assert!(files(&out).is_empty());
}

#[test]
fn adr0054_i4_mismatched_flex_endpoint_on_page_two_writes_no_png() {
    let (font, [clear, cipher, trailer]) = type1::flex_program(type1::FlexFixture::WrongEndpoint);
    let stream = |data: &[u8], options: &str| {
        let mut bytes = format!("<< /Length {} {options} >>\nstream\n", data.len()).into_bytes();
        bytes.extend_from_slice(data);
        bytes.extend(b"\nendstream");
        bytes
    };
    let pdf = pdf_of_byte_objects(&[
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R 5 0 R] /Count 2 >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 40 40] /Contents 4 0 R >>".to_vec(),
        stream(b"0 0 10 10 re f", ""),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 40 40] /Resources << /Font << /F1 7 0 R >> >> /Contents 6 0 R >>".to_vec(),
        stream(b"BT /F1 10 Tf <21> Tj ET", ""),
        b"<< /Type /Font /Subtype /Type1 /BaseFont /X /FontDescriptor 8 0 R /FirstChar 33 /LastChar 33 /Widths [500] >>".to_vec(),
        b"<< /Type /FontDescriptor /FontName /X /Flags 4 /FontFile 9 0 R >>".to_vec(),
        stream(&font, &format!("/Length1 {clear} /Length2 {cipher} /Length3 {trailer}")),
    ]);
    let dir = scratch("type1-flex-endpoint");
    let input = write_pdf(&dir, "font.pdf", &pdf);
    let out = dir.join("out");
    let (code, stdout, error) = shem(&["render", &input, out.to_str().unwrap()]);
    assert_eq!(code, 1);
    assert!(stdout.is_empty());
    assert!(
        error.contains("page 2:") && error.contains("Flex") && error.contains("end"),
        "{error}"
    );
    assert!(!out.exists());
}

#[test]
fn adr0033_i3_an_unknown_shading_on_page_two_writes_no_png() {
    let dir = scratch("missing-shading");
    let input = write_pdf(&dir, "bad.pdf", &pdf(&["", "/Ramp sh"], "0 0 10 10"));
    let out = dir.join("out");
    let (code, stdout, stderr) = shem(&["render", &input, out.to_str().unwrap()]);
    assert_eq!(code, 1);
    assert!(stdout.is_empty());
    assert_eq!(
        stderr,
        format!("shem: {input}: page 2: offset 6: no shading Ramp in the resources\n")
    );
    assert!(files(&out).is_empty());
}

#[test]
fn the_messages_of_broken_contents_are_unchanged() {
    // docs/adr/0019: the operands and the Error changed inside; the text on
    // stderr, with the page and the offset, is what it was before. Each
    // content is the only page of its own PDF.
    let dir = scratch("messages");
    [
        ("q /A w Q", "page 1: offset 5: wrong operands of w"),
        (
            "q 2147483648 0 m f Q",
            "page 1: offset 15: wrong operands of m",
        ),
        (
            "q 9223372036854775808 w Q",
            "page 1: offset 2: integer out of range: 9223372036854775808",
        ),
        (
            "q 2147483647.9999999999 w Q",
            "page 1: offset 2: number out of range: 2147483647.9999999999",
        ),
        ("BT 2.0 Tr ET", "page 1: offset 7: wrong operands of Tr"),
        ("BT 8 Tr ET", "page 1: offset 5: unsupported Tr 8"),
        ("q 1 2 Q", "page 1: offset 6: wrong operands of Q"),
        (
            "1 2",
            "page 1: offset 3: operands without an operator at the end of the content",
        ),
        ("q (x) TJ Q", "page 1: offset 6: wrong operands of TJ"),
        (
            "q /F1 1 Tf Q",
            "page 1: offset 8: no font F1 in the resources",
        ),
    ]
    .iter()
    .enumerate()
    .for_each(|(i, (content, message))| {
        let input = write_pdf(&dir, &format!("bad-{i}.pdf"), &pdf(&[content], "0 0 10 10"));
        let out = dir.join(format!("out-{i}"));
        let (code, stdout, stderr) = shem(&["render", &input, out.to_str().unwrap()]);
        assert_eq!(code, 1, "{content}");
        assert_eq!(stdout, "");
        assert_eq!(stderr, format!("shem: {input}: {message}\n"));
        assert!(files(&out).is_empty());
    });
}

#[test]
fn a_stroked_glyph_beyond_the_device_writes_nothing() {
    // docs/adr/0022: a glyph of Tr 2 placed where its points with the
    // margin of the stroke pass i32 in device space fails the check, so no
    // file is written; placed where they fit, the page is written. At 72
    // dpi, i32::MAX is 8388607.996 points.
    let dir = scratch("stroke-range");
    let text = |x: &str| format!("BT /F1 10 Tf 2 Tr 2 w 1 0 0 1 {x} 5 Tm <0005> Tj ET");
    let beyond = write_pdf(
        &dir,
        "beyond.pdf",
        &pdf_with_a_font(&text("8388590"), "0 0 40 40"),
    );
    let out = dir.join("beyond");
    let (code, stdout, stderr) = shem(&["render", "--dpi", "72", &beyond, out.to_str().unwrap()]);
    assert_eq!(code, 1);
    assert_eq!(stdout, "");
    assert!(
        stderr.ends_with("glyph stroke outside the range of coordinates\n"),
        "{stderr}"
    );
    assert!(files(&out).is_empty());
    let within = write_pdf(
        &dir,
        "within.pdf",
        &pdf_with_a_font(&text("8388500"), "0 0 40 40"),
    );
    let out = dir.join("within");
    let (code, _, stderr) = shem(&["render", "--dpi", "72", &within, out.to_str().unwrap()]);
    assert_eq!(code, 0, "{stderr}");
    assert_eq!(files(&out), ["page-0001.png"]);
}

#[test]
fn a_stroke_beyond_the_device_on_a_later_page_writes_nothing() {
    // docs/adr/0025: a path stroked where its points with the margin of
    // the stroke pass i32 in device space fails the check of its page, so
    // no file is written, even when it is on the third page.
    let dir = scratch("path-stroke-range");
    let input = write_pdf(
        &dir,
        "beyond.pdf",
        &pdf(
            &[
                "0 0 1 1 re f",
                "1 w 0 5 m 5 5 l S",
                "2 w 8388590 5 m 8388600 5 l S",
            ],
            "0 0 40 40",
        ),
    );
    let out = dir.join("out");
    let (code, stdout, stderr) = shem(&["render", "--dpi", "72", &input, out.to_str().unwrap()]);
    assert_eq!(code, 1);
    assert_eq!(stdout, "");
    assert_eq!(
        stderr,
        format!("shem: {input}: page 3: offset 28: stroke outside the range of coordinates\n")
    );
    assert!(files(&out).is_empty());
}

#[test]
fn errors_of_the_input() {
    let dir = scratch("input");
    let o = dir.join("out");
    let o = o.to_str().unwrap();
    let (code, _, stderr) = shem(&["render", "/nonexistent/x.pdf", o]);
    assert_eq!(code, 1);
    assert!(stderr.starts_with("shem: /nonexistent/x.pdf: "), "{stderr}");
    let huge = write_pdf(&dir, "huge.pdf", &pdf(&[""], "0 0 100000 100000"));
    let (code, _, stderr) = shem(&["render", &huge, o]);
    assert_eq!(code, 1);
    assert!(stderr.contains("too large"), "{stderr}");
}

/// A PDF from object bodies, numbered from 1, with object 1 as the Root.
pub(crate) fn pdf_of_objects(objects: &[String]) -> Vec<u8> {
    let bytes: Vec<Vec<u8>> = objects.iter().map(|o| o.clone().into_bytes()).collect();
    pdf_of_byte_objects(&bytes)
}

/// [`pdf_of_objects`] for objects with bytes that are not UTF-8.
pub(crate) fn pdf_of_byte_objects(objects: &[Vec<u8>]) -> Vec<u8> {
    let mut out = b"%PDF-1.6\n".to_vec();
    let offsets: Vec<usize> = objects
        .iter()
        .enumerate()
        .map(|(i, o)| {
            let at = out.len();
            out.extend(format!("{} 0 obj\n", i + 1).into_bytes());
            out.extend(o);
            out.extend(b"\nendobj\n");
            at
        })
        .collect();
    let xref = out.len();
    out.extend(format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).into_bytes());
    offsets
        .iter()
        .for_each(|o| out.extend(format!("{o:010} 00000 n \n").into_bytes()));
    out.extend(
        format!(
            "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n",
            objects.len() + 1
        )
        .into_bytes(),
    );
    out
}

#[test]
fn deep_nesting_is_an_error_and_not_a_crash() {
    // docs/adr/0021: 100,000 [ in the trailer, and in a content stream.
    let dir = scratch("nesting");
    let brackets = "[".repeat(100_000);
    let mut trailer = pdf_of_objects(&[
        "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
        "<< /Type /Pages /Kids [] /Count 0 >>".to_string(),
    ]);
    let at = trailer.windows(7).position(|w| w == b"/Root 1").unwrap();
    trailer.splice(at..at, format!("/Deep {brackets} ").into_bytes());
    let content = pdf(&[&brackets], "0 0 10 10");
    for (name, data) in [("trailer.pdf", trailer), ("content.pdf", content)] {
        let input = write_pdf(&dir, name, &data);
        let out = dir.join("out");
        let (code, stdout, stderr) = shem(&["render", &input, out.to_str().unwrap()]);
        assert_eq!(code, 1, "{name}: {stderr}");
        assert_eq!(stdout, "");
        assert!(stderr.starts_with(&format!("shem: {input}: ")), "{stderr}");
        assert!(
            stderr.contains("arrays and dictionaries nested deeper than 64"),
            "{stderr}"
        );
        assert!(files(&out).is_empty());
    }
}

#[test]
fn a_deep_page_tree_is_an_error_and_not_a_crash() {
    // docs/adr/0021: a chain of 100,000 Pages.
    let dir = scratch("page-tree");
    let depth = 100_000;
    let objects: Vec<String> = std::iter::once("<< /Type /Catalog /Pages 2 0 R >>".to_string())
        .chain((0..depth).map(|k| format!("<< /Type /Pages /Kids [{} 0 R] /Count 1 >>", k + 3)))
        .chain(std::iter::once(
            "<< /Type /Page /MediaBox [0 0 10 10] >>".to_string(),
        ))
        .collect();
    let input = write_pdf(&dir, "chain.pdf", &pdf_of_objects(&objects));
    let out = dir.join("out");
    let (code, stdout, stderr) = shem(&["render", &input, out.to_str().unwrap()]);
    assert_eq!(code, 1, "{stderr}");
    assert_eq!(stdout, "");
    assert_eq!(
        stderr,
        format!("shem: {input}: object 66: page tree nested deeper than 64\n")
    );
    assert!(files(&out).is_empty());
}

#[test]
fn version_and_help() {
    let (code, stdout, _) = shem(&["--version"]);
    assert_eq!(
        (code, stdout.as_str()),
        (0, concat!("shem ", env!("CARGO_PKG_VERSION"), "\n"))
    );
    assert_eq!(shem(&["-V"]).1, stdout);
    let (code, help, _) = shem(&["--help"]);
    assert_eq!(code, 0);
    for needle in [
        "render",
        "--dpi",
        "--format",
        "--pages",
        "Exit status",
        "64",
        "unsupported",
    ] {
        assert!(help.contains(needle), "{needle}");
    }
    assert_eq!(shem(&["-h"]).1, help);
}

#[test]
fn adr0136_i1_help_defaults_to_human_and_rejects_conflicting_flags() {
    let (code_default, out_default, err_default) = shem(&["help"]);
    let (code_human, out_human, err_human) = shem(&["help", "--human"]);
    assert_eq!(code_default, 0, "{err_default}");
    assert_eq!(code_human, 0, "{err_human}");
    assert!(err_default.is_empty(), "{err_default}");
    assert!(err_human.is_empty(), "{err_human}");
    assert_eq!(out_default, out_human);

    let (code_sub_default, out_sub_default, err_sub_default) = shem(&["help", "render"]);
    let (code_sub_human, out_sub_human, err_sub_human) = shem(&["help", "--human", "render"]);
    assert_eq!(code_sub_default, 0, "{err_sub_default}");
    assert_eq!(code_sub_human, 0, "{err_sub_human}");
    assert_eq!(out_sub_default, out_sub_human);

    for args in [
        &["help", "--human", "--ai"][..],
        &["help", "--ai", "--human"][..],
        &["help", "render", "--human", "--ai"][..],
    ] {
        let (code, stdout, stderr) = shem(args);
        assert_eq!(code, 64, "{args:?}");
        assert!(stdout.is_empty(), "{args:?}: {stdout}");
        assert!(!stderr.is_empty(), "{args:?}");
    }
}

#[test]
fn adr0136_i2_help_ai_outputs_valid_json_for_root_and_subcommands() {
    let required_keys = [
        "schema_version",
        "command",
        "path",
        "about",
        "usage",
        "args",
        "options",
        "subcommands",
        "examples",
    ];
    let subcommands = [
        "render",
        "diff",
        "text",
        "cover-preview",
        "rip",
        "rip-check",
        "separate",
        "help",
    ];

    let (code, stdout, stderr) = shem(&["help", "--ai"]);
    assert_eq!(code, 0, "{stderr}");
    assert!(stderr.is_empty(), "{stderr}");
    let root = json::parse(stdout.as_bytes()).expect("root help --ai must be valid JSON");
    let root_obj = root.object().expect("root JSON must be an object");
    for key in required_keys {
        assert!(root_obj.contains_key(key), "missing key {key}");
    }
    assert_eq!(
        root_obj.get("schema_version").and_then(json::Value::text),
        Some("1")
    );
    assert_eq!(
        root_obj.get("command").and_then(json::Value::text),
        Some("shem")
    );
    let root_path: Vec<&str> = root_obj
        .get("path")
        .and_then(json::Value::array)
        .unwrap()
        .iter()
        .filter_map(json::Value::text)
        .collect();
    assert_eq!(root_path, vec!["shem"]);
    let listed_subs: Vec<&str> = root_obj
        .get("subcommands")
        .and_then(json::Value::array)
        .unwrap()
        .iter()
        .filter_map(|v| {
            let obj = v.object()?;
            let name = obj.get("name")?.text()?;
            assert!(obj.contains_key("about"), "subcommand {name} missing about");
            Some(name)
        })
        .collect();
    for cmd in subcommands {
        assert!(
            listed_subs.contains(&cmd),
            "root subcommands missing {cmd}: {listed_subs:?}"
        );
    }

    for cmd in subcommands {
        for args in [&["help", cmd, "--ai"][..], &["help", "--ai", cmd][..]] {
            let (code, stdout, stderr) = shem(args);
            assert_eq!(code, 0, "{args:?}: {stderr}");
            assert!(stderr.is_empty(), "{args:?}: {stderr}");
            let doc = json::parse(stdout.as_bytes())
                .unwrap_or_else(|| panic!("{args:?} must output valid JSON: {stdout}"));
            let obj = doc.object().expect("help --ai must be a JSON object");
            for key in required_keys {
                assert!(obj.contains_key(key), "{args:?}: missing key {key}");
            }
            assert_eq!(
                obj.get("schema_version").and_then(json::Value::text),
                Some("1")
            );
            assert_eq!(obj.get("command").and_then(json::Value::text), Some(cmd));
            let path: Vec<&str> = obj
                .get("path")
                .and_then(json::Value::array)
                .unwrap()
                .iter()
                .filter_map(json::Value::text)
                .collect();
            assert_eq!(path, vec!["shem", cmd]);
        }
    }
}

#[test]
fn adr0136_i3_help_unknown_or_extra_subcommand_fails_with_nonzero_exit() {
    for args in [
        &["help", "unknown"][..],
        &["help", "unknown", "--human"][..],
        &["help", "unknown", "--ai"][..],
        &["help", "render", "extra"][..],
        &["help", "render", "extra", "--ai"][..],
        &["help", "--unknown-flag"][..],
    ] {
        let (code, stdout, stderr) = shem(args);
        assert_eq!(code, 64, "{args:?}");
        assert!(stdout.is_empty(), "{args:?}: {stdout}");
        assert!(!stderr.is_empty(), "{args:?}");
    }
}

#[test]
fn adr0136_i4_no_args_prints_human_help_with_ai_guidance() {
    let (code_no_args, out_no_args, err_no_args) = shem(&[]);
    let (code_help, out_help, err_help) = shem(&["help"]);
    assert_eq!(code_no_args, 0, "{err_no_args}");
    assert!(err_no_args.is_empty(), "{err_no_args}");
    assert_eq!(code_help, 0, "{err_help}");
    assert_eq!(out_no_args, out_help);

    for needle in [
        "commands:",
        "render",
        "diff",
        "text",
        "cover-preview",
        "rip",
        "rip-check",
        "help",
        "AI Help:",
        "shem help [<SUBCOMMAND>...] --ai",
    ] {
        assert!(out_no_args.contains(needle), "missing {needle}");
    }
}

/// The bytes of every file of a directory, by name.
fn contents(dir: &Path) -> Vec<(String, Vec<u8>)> {
    files(dir)
        .into_iter()
        .map(|n| (n.clone(), std::fs::read(dir.join(&n)).unwrap()))
        .collect()
}

const MARK_IMAGE: &str = "/Width 8 /Height 8 /ColorSpace /DeviceGray";
const MARK_MESH: &str = "/ShadingType 4 /ColorSpace /DeviceRGB /BitsPerCoordinate 8 \
                         /BitsPerComponent 8 /BitsPerFlag 2";
const MARK_DECODE: &str = "/Decode [0 20 0 20 0 1 0 1 0 1]";
const PLAIN_IMAGE: &str = "/BitsPerComponent 1";
const RED_PAGE: &str = "1 0 0 rg 0 0 20 20 re f";

fn marker_pdf(pages: &[(&str, &str)], image: &str, mesh: &str) -> Vec<u8> {
    let kids: Vec<_> = (0..pages.len())
        .map(|i| format!("{} 0 R", 3 + 2 * i))
        .collect();
    let resources = 3 + 2 * pages.len();
    let stream = |dict: &str, data: &str| {
        format!(
            "<< {dict} /Length {} >>\nstream\n{data}\nendstream",
            data.len()
        )
    };
    let mut objects = vec![
        "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
        format!(
            "<< /Type /Pages /Kids [{}] /Count {} >>",
            kids.join(" "),
            pages.len()
        ),
    ];
    for (i, (options, data)) in pages.iter().enumerate() {
        let contents = 4 + 2 * i;
        objects.push(format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 20 20] {options} \
             /Resources {resources} 0 R /Contents {contents} 0 R >>"
        ));
        objects.push(stream("", data));
    }
    let (image_object, mesh_object, form_object) = (resources + 1, resources + 2, resources + 3);
    objects.extend([
        format!(
            "<< /XObject << /Image {image_object} 0 R /Form {form_object} 0 R >> \
             /Shading << /Mesh {mesh_object} 0 R >> >>"
        ),
        stream(&format!("/Type /XObject /Subtype /Image {image}"), "ff>"),
        stream(mesh, "bytes"),
        stream(
            &format!(
                "/Type /XObject /Subtype /Form /BBox [0 0 8 8] /Matrix [1 0 0 1 4 4] \
                 /Resources << /Shading << /Mesh {mesh_object} 0 R >> >>"
            ),
            "1 0 0 1 100 100 cm /Mesh sh",
        ),
    ]);
    pdf_of_objects(&objects)
}

#[test]
fn adr0072_a1_meshes_are_drawn_alike_with_and_without_marks() {
    // Meshes are drawn (docs/adr/0072): no content is substituted, and
    // the mark mode writes what the default mode writes.
    let dir = scratch("fallback-page");
    let input = write_pdf(
        &dir,
        "meshes.pdf",
        &marker_pdf(
            &[
                ("", RED_PAGE),
                (
                    "/CropBox [0 0 20 16] /Rotate 90",
                    "q 12 0 0 12 4 2 cm /Mesh sh Q /Mesh sh /Form Do",
                ),
                ("", "0 0 1 rg 0 0 5 5 re f"),
            ],
            &format!("{MARK_IMAGE} {PLAIN_IMAGE}"),
            &format!("{MARK_MESH} {MARK_DECODE}"),
        ),
    );
    let args = ["render", "--dpi", "72", "--box", "crop", "--format", "ppm"];
    let run = |options: &[&str], output: &Path| {
        let mut command = args.to_vec();
        command.extend_from_slice(options);
        command.extend_from_slice(&[input.as_str(), output.to_str().unwrap()]);
        shem(&command)
    };
    let (strict, one, many) = (dir.join("strict"), dir.join("one"), dir.join("many"));
    let quiet = (0, String::new(), String::new());
    assert_eq!(run(&[], &strict), quiet);
    assert_eq!(
        run(&["--on-unsupported", "mark", "--jobs", "1"], &one),
        quiet
    );
    assert_eq!(
        run(&["--on-unsupported", "mark", "--jobs", "3"], &many),
        quiet
    );
    assert_eq!(
        files(&one),
        ["page-0001.ppm", "page-0002.ppm", "page-0003.ppm"]
    );
    assert_eq!(contents(&strict), contents(&one));
    assert_eq!(contents(&one), contents(&many));
}

#[test]
fn adr0053_i4_a2_a_fatal_error_after_an_eligible_fallback_prevents_output() {
    let dir = scratch("fallback-fatal");
    let default_image = format!("{MARK_IMAGE} {PLAIN_IMAGE}");
    let broken_prefix =
        format!("{MARK_IMAGE} /BitsPerComponent 1 /Filter [/FlateDecode /JBIG2Decode]");
    for (name, second, third, image, mesh, needle) in [
        (
            "same-page",
            "/Mesh sh /Missing Do",
            "",
            default_image.as_str(),
            MARK_DECODE,
            "Missing",
        ),
        (
            "later-page",
            "/Mesh sh",
            "1 2 ]",
            default_image.as_str(),
            MARK_DECODE,
            "page 3:",
        ),
        (
            "required-key",
            "/Mesh sh",
            "",
            default_image.as_str(),
            "",
            "Decode",
        ),
        (
            "after-whole-page",
            "/Mesh sh 100000000 0 1 1 re f",
            "",
            default_image.as_str(),
            MARK_DECODE,
            "arithmetic overflow",
        ),
        (
            "broken-prefix",
            "/Mesh sh /Image Do",
            "",
            broken_prefix.as_str(),
            MARK_DECODE,
            "corrupt Flate data",
        ),
        (
            "sample-limit",
            "/Mesh sh /Image Do",
            "",
            "/Width 100000 /Height 100000 /ColorSpace /DeviceGray /BitsPerComponent 1 /Filter /JBIG2Decode",
            MARK_DECODE,
            "image larger than",
        ),
    ] {
        let input = write_pdf(
            &dir,
            &format!("{name}.pdf"),
            &marker_pdf(
                &[("", RED_PAGE), ("", second), ("", third)],
                image,
                &format!("{MARK_MESH} {mesh}"),
            ),
        );
        let out = dir.join(name);
        for jobs in ["1", "3"] {
            let (status, stdout, stderr) = shem(&[
                "render",
                "--on-unsupported",
                "mark",
                "--jobs",
                jobs,
                &input,
                out.to_str().unwrap(),
            ]);
            assert_eq!(status, 1, "{name}: {stderr}");
            assert!(stdout.is_empty());
            assert!(stderr.contains(needle), "{name}: {stderr}");
            assert!(!stderr.contains("substituted"), "{name}: {stderr}");
            assert!(!out.exists(), "{name}");
        }
    }
}

#[test]
fn adr0053_i1_a2_mark_mode_leaves_supported_fixtures_byte_identical() {
    let dir = scratch("fallback-supported");
    for (name, format) in [("sample", "ppm"), ("sample-marks", "png")] {
        let check = |options: &[&str], output: &str| {
            let input = fixture(name);
            let out = dir.join(output);
            let mut args = vec!["render", "--dpi", "50", "--format", format];
            args.extend_from_slice(options);
            args.extend_from_slice(&[input.as_str(), out.to_str().unwrap()]);
            assert_eq!(shem(&args), (0, String::new(), String::new()));
            contents(&out)
        };
        let normal = check(&[], "normal");
        assert!(!normal.is_empty());
        assert_eq!(normal, check(&["--on-unsupported", "mark"], "mark"));
    }
}

#[test]
fn adr0053_i1_on_unsupported_option_requires_mark_once() {
    for (options, needle) in [
        (&["--on-unsupported"][..], "--on-unsupported needs a value"),
        (
            &["--on-unsupported", "omit"][..],
            "--on-unsupported must be mark",
        ),
        (
            &["--on-unsupported", "mark", "--on-unsupported", "mark"][..],
            "--on-unsupported is given twice",
        ),
    ] {
        let mut args = vec!["render"];
        args.extend_from_slice(options);
        let (status, _, stderr) = shem(&args);
        assert_eq!(status, 64, "{stderr}");
        assert!(stderr.contains(needle), "{stderr}");
    }
    assert!(shem(&["--help"]).1.contains("--on-unsupported mark"));
}

#[test]
fn the_output_does_not_depend_on_jobs() {
    let dir = scratch("jobs-same");
    ["sample", "sample-marks", "figures", "truetype"]
        .iter()
        .for_each(|name| {
            ["png", "ppm"].iter().for_each(|format| {
                let outputs: Vec<_> = ["1", "2", "16"]
                    .iter()
                    .map(|jobs| {
                        let out = dir.join(format!("{name}-{format}-{jobs}"));
                        let (code, _, stderr) = shem(&[
                            "render",
                            "--dpi",
                            "50",
                            "--format",
                            format,
                            "--jobs",
                            jobs,
                            &fixture(name),
                            out.to_str().unwrap(),
                        ]);
                        assert_eq!(code, 0, "{stderr}");
                        contents(&out)
                    })
                    .collect();
                assert!(!outputs[0].is_empty());
                assert_eq!(outputs[0], outputs[1], "{name} {format}");
                assert_eq!(outputs[0], outputs[2], "{name} {format}");
            });
        });
}

#[test]
fn many_pages_with_many_jobs() {
    let dir = scratch("jobs-many");
    let input = write_pdf(
        &dir,
        "many.pdf",
        &pdf(&vec!["0 0 1 1 re f"; 12345], "0 0 2 2"),
    );
    let one = dir.join("one");
    let eight = dir.join("eight");
    assert_eq!(
        shem(&[
            "render",
            "--jobs",
            "1",
            "--pages",
            "1-64",
            &input,
            one.to_str().unwrap()
        ])
        .0,
        0
    );
    assert_eq!(
        shem(&[
            "render",
            "--jobs",
            "8",
            "--pages",
            "1-64",
            &input,
            eight.to_str().unwrap()
        ])
        .0,
        0
    );
    assert_eq!(files(&eight).len(), 64);
    assert_eq!(contents(&one), contents(&eight));
}

#[test]
fn the_error_of_the_first_bad_page_is_reported_whatever_the_jobs() {
    let dir = scratch("jobs-error");
    let input = write_pdf(
        &dir,
        "bad.pdf",
        &pdf(&["", "q /GS d0 Q", "", "q /RI d0 Q", ""], "0 0 10 10"),
    );
    let out = dir.join("out");
    for jobs in ["1", "8"] {
        for _ in 0..20 {
            let (code, stdout, stderr) =
                shem(&["render", "--jobs", jobs, &input, out.to_str().unwrap()]);
            assert_eq!(code, 1);
            assert_eq!(stdout, "");
            assert_eq!(
                stderr,
                format!("shem: {input}: page 2: offset 6: unsupported operator d0\n")
            );
            assert!(files(&out).is_empty());
        }
    }
}

#[test]
fn wrong_jobs_are_usage_errors() {
    let dir = scratch("jobs-usage");
    let o = dir.join("out");
    let o = o.to_str().unwrap();
    let input = fixture("sample");
    for args in [
        vec!["render", "--jobs", "0", &input, o],
        vec!["render", "--jobs", "1025", &input, o],
        vec!["render", "--jobs", "x", &input, o],
        vec!["render", "--jobs", "2", "--jobs", "2", &input, o],
    ] {
        assert_eq!(shem(&args).0, 64, "{args:?}");
    }
    assert!(shem(&["--help"]).1.contains("--jobs"));
}

/// A three-page PDF whose third page places the image XObject of the
/// given dictionary and raw data (docs/adr/0027).
fn pdf_with_an_image_on_the_third_page(dict: &str, data: &[u8]) -> Vec<u8> {
    let mut objects: Vec<Vec<u8>> = vec![
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R 5 0 R 7 0 R] /Count 3 >>".to_vec(),
    ];
    ["0 0 1 1 re f", "", "q 10 0 0 10 0 0 cm /Im1 Do Q"]
        .iter()
        .enumerate()
        .for_each(|(i, c)| {
            objects.push(format!(
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 10 10] /Resources << /XObject << /Im1 9 0 R >> >> /Contents {} 0 R >>",
                4 + 2 * i
            ).into_bytes());
            objects.push(
                format!("<< /Length {} >>\nstream\n{c}\nendstream", c.len()).into_bytes(),
            );
        });
    objects.push(
        [
            format!(
                "<< /Type /XObject /Subtype /Image {dict} /Length {} >>\nstream\n",
                data.len()
            )
            .into_bytes(),
            data.to_vec(),
            b"\nendstream".to_vec(),
        ]
        .concat(),
    );
    pdf_of_byte_objects(&objects)
}

#[test]
fn nothing_is_written_when_a_stroke_of_a_later_page_is_an_error() {
    // docs/adr/0025, 0028: the checks of the strokes (a dash period under
    // 1/16 pixel under a general CTM, a user point beyond 2^30 points) find
    // the error of the third page before any file is written.
    let dir = scratch("broken-stroke");
    let cases = [
        (
            "2 0 0 1 0 0 cm [0.001 0.001] 0 d 1 w 0 5 m 10 5 l S",
            "dash pattern shorter than 1/16 pixel",
        ),
        (
            "0.001 0 0 0.5 0 0 cm 2 w 1073741824 5 m 1073741824 8 l S",
            "stroke outside the range of coordinates",
        ),
    ];
    cases.iter().enumerate().for_each(|(i, (content, text))| {
        let input = write_pdf(
            &dir,
            &format!("stroke-{i}.pdf"),
            &pdf(&["0 0 1 1 re f", "", content], "0 0 20 10"),
        );
        let out = dir.join(format!("out-{i}"));
        let (code, stdout, stderr) = shem(&["render", &input, out.to_str().unwrap()]);
        assert_eq!(code, 1, "{stderr}");
        assert_eq!(stdout, "");
        assert!(
            stderr.starts_with(&format!("shem: {input}: page 3: ")),
            "{stderr}"
        );
        assert!(stderr.contains(text), "{stderr}");
        assert!(files(&out).is_empty());
    });
}

#[test]
fn nothing_is_written_when_a_jpeg_of_a_later_page_is_broken() {
    // docs/adr/0027: the check decodes the JPEG, so one that is cut off, or
    // whose size is not that of the dictionary, on the third page stops the
    // rendering before any file is written. The whole file is the control.
    let dir = scratch("broken-jpeg");
    let gray = std::fs::read(format!(
        "{}/tests/fixtures/jpeg/gray.jpg",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap();
    let dict = |w: u32| {
        format!(
            "/Filter /DCTDecode /Width {w} /Height 13 /ColorSpace /DeviceGray /BitsPerComponent 8"
        )
    };
    let render = |name: &str, dict: &str, data: &[u8]| {
        let input = write_pdf(
            &dir,
            &format!("{name}.pdf"),
            &pdf_with_an_image_on_the_third_page(dict, data),
        );
        let out = dir.join(format!("out-{name}"));
        let (code, stdout, stderr) = shem(&["render", &input, out.to_str().unwrap()]);
        (code, stdout, stderr, files(&out), input)
    };
    let (code, _, stderr, written, _) = render("whole", &dict(19), &gray);
    assert_eq!((code, written.len()), (0, 3), "{stderr}");
    let broken: [(&str, String, &[u8], &str); 3] = [
        (
            "cut",
            dict(19),
            &gray[..gray.len() / 2],
            "corrupt JPEG data",
        ),
        ("width", dict(20), &gray, "does not match the JPEG frame"),
        ("junk", dict(19), b"not a jpeg", "JPEG"),
    ];
    broken.iter().for_each(|(name, dict, data, text)| {
        let (code, stdout, stderr, written, input) = render(name, dict, data);
        assert_eq!(code, 1, "{name}: {stderr}");
        assert_eq!(stdout, "");
        assert!(
            stderr.starts_with(&format!("shem: {input}: page 3: ")),
            "{name}: {stderr}"
        );
        assert!(stderr.contains(text), "{name}: {stderr}");
        assert!(written.is_empty(), "{name}: {written:?}");
    });
}

#[test]
fn nothing_is_written_when_an_image_of_a_later_page_is_broken() {
    // docs/adr/0027: the check decodes the images, so a corrupt one on
    // the third page stops the rendering before any file is written.
    let dir = scratch("broken-image");
    let cases: [(&str, &[u8], &str); 4] = [
        (
            "/Width 2 /Height 2 /ColorSpace /DeviceGray /BitsPerComponent 8 /Filter /FlateDecode",
            b"xyz",
            "page 3: object 9",
        ),
        (
            "/Width 2 /Height 2 /ColorSpace [/Indexed /DeviceGray 1 <40c0>] /BitsPerComponent 8",
            b"\x00\x01\x02\x00",
            "out of range",
        ),
        (
            "/Width 8192 /Height 8193 /ColorSpace /DeviceGray /BitsPerComponent 8",
            b"",
            "image larger than 67108864 samples",
        ),
        (
            "/Width 2 /Height 2 /ImageMask true /BitsPerComponent 8",
            b"abcd",
            "unsupported BitsPerComponent 8",
        ),
    ];
    cases
        .iter()
        .enumerate()
        .for_each(|(i, (dict, data, text))| {
            let input = write_pdf(
                &dir,
                &format!("bad-{i}.pdf"),
                &pdf_with_an_image_on_the_third_page(dict, data),
            );
            let out = dir.join(format!("out-{i}"));
            let (code, stdout, stderr) = shem(&["render", &input, out.to_str().unwrap()]);
            assert_eq!(code, 1, "{stderr}");
            assert_eq!(stdout, "");
            assert!(
                stderr.starts_with(&format!("shem: {input}: page 3: ")),
                "{stderr}"
            );
            assert!(stderr.contains(text), "{stderr}");
            assert!(files(&out).is_empty());
        });
}

/// A PDF whose xref stream has `rows` entries of one byte, encoded by the
/// filters of `filter`.
fn xref_stream_pdf(rows: usize, filter: &str, encoded: &[u8]) -> Vec<u8> {
    let mut data = b"%PDF-1.5\n1 0 obj\n<< /Type /Catalog >>\nendobj\n".to_vec();
    let at = data.len();
    data.extend(
        format!(
            "2 0 obj\n<< /Type /XRef /W [0 1 0] /Size {rows} /Root 1 0 R {filter} /Length {} >>\nstream\n",
            encoded.len()
        )
        .bytes(),
    );
    data.extend(encoded);
    data.extend(format!("\nendstream\nendobj\nstartxref\n{at}\n%%EOF\n").bytes());
    data
}

#[test]
fn adr0057_i3_a1_too_many_xref_entries_stop_before_writing() {
    let dir = scratch("xref-entries");
    let past = (1 << 22) + 1;
    let bomb = shem::png::zlib(&shem::png::zlib(&vec![0u8; 1 << 26]));
    let cases = [
        ("past.pdf", xref_stream_pdf(past, "", &vec![0u8; past])),
        (
            "bomb.pdf",
            xref_stream_pdf(1 << 26, "/Filter [/FlateDecode /FlateDecode]", &bomb),
        ),
    ];
    cases.iter().for_each(|(name, data)| {
        let input = write_pdf(&dir, name, data);
        let out = dir.join(format!("out-{name}"));
        let (code, stdout, stderr) = shem(&["render", &input, out.to_str().unwrap()]);
        assert_eq!(code, 1, "{stderr}");
        assert_eq!(stdout, "");
        assert!(
            stderr.contains("more than 4194304 xref entries"),
            "{stderr}"
        );
        assert!(files(&out).is_empty());
        assert!(!out.exists());
    });
}

/// Appends an update to a PDF: each object is replaced by a body, or
/// deleted when it has none (docs/adr/0036).
fn incremental_update(base: &[u8], changes: &[(u32, Option<&str>)], size: u32) -> Vec<u8> {
    let start = base.windows(9).rposition(|w| w == b"startxref").unwrap() + 9;
    let previous: usize = std::str::from_utf8(&base[start..])
        .unwrap()
        .split_whitespace()
        .next()
        .unwrap()
        .parse()
        .unwrap();
    let mut out = base.to_vec();
    let entries: Vec<String> = changes
        .iter()
        .map(|&(number, body)| match body {
            Some(body) => {
                let at = out.len();
                out.extend(format!("{number} 0 obj\n{body}\nendobj\n").into_bytes());
                format!("{number} 1\n{at:010} 00000 n \n")
            }
            None => format!("{number} 1\n0000000000 00001 f \n"),
        })
        .collect();
    let xref = out.len();
    out.extend(
        format!(
            "xref\n{}trailer\n<< /Size {size} /Root 1 0 R /Prev {previous} >>\nstartxref\n{xref}\n%%EOF\n",
            entries.concat()
        )
        .into_bytes(),
    );
    out
}

fn stream_object(dict: &str, content: &str) -> String {
    format!(
        "<< {dict} /Length {} >>\nstream\n{content}\nendstream",
        content.len()
    )
}

/// Two pages; the second draws the Form 7.
fn two_pages_with_a_form(form: &str) -> Vec<u8> {
    pdf_of_objects(&[
        "<< /Type /Catalog /Pages 2 0 R >>".into(),
        "<< /Type /Pages /Kids [3 0 R 5 0 R] /Count 2 >>".into(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 10 10] /Resources << >> /Contents 4 0 R >>"
            .into(),
        stream_object("", "0 0 10 10 re f"),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 10 10] \
         /Resources << /XObject << /X1 7 0 R >> >> /Contents 6 0 R >>"
            .into(),
        stream_object("", "/X1 Do"),
        stream_object(
            "/Type /XObject /Subtype /Form /BBox [0 0 10 10] /Resources << >>",
            form,
        ),
    ])
}

#[test]
fn adr0036_a2_an_update_draws_the_latest_pages_and_a_broken_later_page_writes_nothing() {
    let dir = scratch("incremental-update");
    let base = two_pages_with_a_form("0 0 5 5 re f");
    let red = stream_object("", "1 0 0 rg 0 0 10 10 re f");
    // Page 1 gets a new content, and page 2 is deleted from the tree.
    let latest = incremental_update(
        &base,
        &[
            (2, Some("<< /Type /Pages /Kids [3 0 R] /Count 1 >>")),
            (4, Some(&red)),
            (5, None),
        ],
        8,
    );
    let input = write_pdf(&dir, "latest.pdf", &latest);
    let out = dir.join("latest");
    let (code, _, stderr) = shem(&["render", &input, out.to_str().unwrap()]);
    assert_eq!(code, 0, "{stderr}");
    let fresh = write_pdf(
        &dir,
        "fresh.pdf",
        &pdf(&["1 0 0 rg 0 0 10 10 re f"], "0 0 10 10"),
    );
    let expected = dir.join("fresh");
    assert_eq!(shem(&["render", &fresh, expected.to_str().unwrap()]).0, 0);
    assert_eq!(files(&out).len(), 1);
    assert_eq!(contents(&out), contents(&expected));

    // Page 1 is drawn as before, but the Form of page 2 is deleted.
    let broken = incremental_update(&base, &[(4, Some(&red)), (7, None)], 8);
    let input = write_pdf(&dir, "broken.pdf", &broken);
    let out = dir.join("broken");
    let (code, stdout, stderr) = shem(&["render", &input, out.to_str().unwrap()]);
    assert_eq!(code, 1);
    assert_eq!(stdout, "");
    assert!(
        stderr.starts_with(&format!("shem: {input}: page 2: ")),
        "{stderr}"
    );
    assert!(stderr.contains("not a stream"), "{stderr}");
    assert!(files(&out).is_empty());
}

#[test]
fn adr0037_a2_errors_of_marks_and_known_operators_on_a_later_page_write_nothing() {
    let dir = scratch("later-marks");
    [
        (
            pdf(&["0 0 1 1 re f", "/P BMC 0 0 1 1 re f"], "0 0 10 10"),
            "page 2: offset ",
            "not closed at the end of the content",
        ),
        (
            pdf(&["0 0 1 1 re f", "BX /GS d0 EX"], "0 0 10 10"),
            "page 2: offset 7: ",
            "unsupported operator d0",
        ),
        (
            two_pages_with_a_form("BX /P BMC EX EMC"),
            "page 2: object 7: offset ",
            "EX",
        ),
        (
            two_pages_with_a_form("BX /GS d0 EX"),
            "page 2: object 7: offset 7: ",
            "unsupported operator d0",
        ),
    ]
    .iter()
    .enumerate()
    .for_each(|(i, (data, place, message))| {
        let input = write_pdf(&dir, &format!("bad-{i}.pdf"), data);
        let out = dir.join(format!("out-{i}"));
        let (code, stdout, stderr) = shem(&["render", &input, out.to_str().unwrap()]);
        assert_eq!(code, 1, "{i}");
        assert_eq!(stdout, "");
        assert!(
            stderr.starts_with(&format!("shem: {input}: {place}")),
            "{i}: {stderr}"
        );
        assert!(stderr.contains(message), "{i}: {stderr}");
        assert!(files(&out).is_empty(), "{i}");
    });
}

/// The bytes before the last `startxref`: a PDF whose cross-reference
/// table must be rebuilt (docs/adr/0062).
pub(crate) fn without_startxref(data: &[u8]) -> Vec<u8> {
    let at = data.windows(9).rposition(|w| w == b"startxref").unwrap();
    data[..at].to_vec()
}

#[test]
fn adr0062_i7_images_and_warnings_do_not_depend_on_jobs() {
    let dir = scratch("rebuilt-jobs");
    let original = pdf(
        &["0 0 1 rg 0 0 5 5 re f", "", "1 0 0 rg 2 2 4 4 re f", ""],
        "0 0 10 10",
    );
    let input = write_pdf(&dir, "rebuilt.pdf", &without_startxref(&original));
    let reference = write_pdf(&dir, "original.pdf", &original);
    let expected_out = dir.join("original");
    assert_eq!(
        shem(&[
            "render",
            "--dpi",
            "72",
            &reference,
            expected_out.to_str().unwrap()
        ]),
        (0, String::new(), String::new())
    );
    let runs: Vec<_> = ["1", "8"]
        .iter()
        .map(|jobs| {
            let out = dir.join(format!("out-{jobs}"));
            let (code, stdout, stderr) = shem(&[
                "render",
                "--dpi",
                "72",
                "--jobs",
                jobs,
                &input,
                out.to_str().unwrap(),
            ]);
            assert_eq!((code, stdout.as_str()), (0, ""), "{stderr}");
            assert_eq!(
                stderr,
                format!("shem: {input}: warning: rebuilt the cross-reference table\n")
            );
            (stderr, contents(&out))
        })
        .collect();
    assert_eq!(runs[0], runs[1]);
    assert_eq!(runs[0].1, contents(&expected_out));
}

#[test]
fn adr0062_i7_the_rebuild_warning_comes_before_the_page_warnings() {
    // The warnings of the substitutes stand for the warnings of the pages
    // (docs/adr/0067), since no content is marked (docs/adr/0072).
    let dir = scratch("rebuilt-marks");
    let content = "BT /F1 10 Tf 2 2 Td (A) Tj /F3 10 Tf (A) Tj ET";
    let original = pdf_of_byte_objects(&substituted_page(content));
    let input = write_pdf(&dir, "rebuilt.pdf", &without_startxref(&original));
    let runs: Vec<_> = ["1", "8"]
        .iter()
        .map(|jobs| {
            let out = dir.join(format!("out-{jobs}"));
            let (code, _, stderr) = shem(&[
                "render",
                "--dpi",
                "72",
                "--on-unsupported",
                "mark",
                "--jobs",
                jobs,
                &input,
                out.to_str().unwrap(),
            ]);
            assert_eq!(code, 0, "{stderr}");
            (stderr, contents(&out))
        })
        .collect();
    assert_eq!(runs[0], runs[1]);
    let lines: Vec<_> = runs[0].0.lines().collect();
    assert_eq!(lines.len(), 3, "{}", runs[0].0);
    assert_eq!(
        lines[0],
        format!("shem: {input}: warning: rebuilt the cross-reference table")
    );
    assert!(lines[1].contains("Helvetica"), "{}", lines[1]);
    assert!(lines[2].contains("#82l#82r"), "{}", lines[2]);
}

/// A page whose fonts are not embedded: two simple fonts and a CJK font.
fn substituted_page(content: &str) -> Vec<Vec<u8>> {
    let stream = |data: &str| format!("<< /Length {} >>\nstream\n{data}\nendstream", data.len());
    [
        "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
        "<< /Type /Pages /Kids [3 0 R 10 0 R] /Count 2 >>".to_string(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 40 40] /Resources << /Font << /F1 5 0 R /F2 6 0 R /F3 7 0 R >> >> /Contents 4 0 R >>".to_string(),
        stream(content),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_string(),
        "<< /Type /Font /Subtype /Type0 /BaseFont /Ryumin-Light /Encoding /UniJIS-UCS2-H /DescendantFonts [8 0 R] >>".to_string(),
        "<< /Type /Font /Subtype /Type1 /BaseFont /#82l#82r#20#96#BE#92#A9 /FirstChar 65 /LastChar 65 /Widths [500] /Encoding /WinAnsiEncoding /FontDescriptor 9 0 R >>".to_string(),
        "<< /Type /Font /Subtype /CIDFontType0 /BaseFont /Ryumin-Light /CIDSystemInfo << /Registry (Adobe) /Ordering (Japan1) /Supplement 2 >> /FontDescriptor 9 0 R >>".to_string(),
        "<< /Type /FontDescriptor /FontName /X /Flags 6 >>".to_string(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 40 40] /Resources << /Font << /F1 5 0 R >> >> /Contents 11 0 R >>".to_string(),
        stream("BT /F1 10 Tf 2 2 Td (A) Tj ET"),
    ]
    .map(String::into_bytes)
    .to_vec()
}

#[test]
fn adr0067_i2_the_cli_warns_of_each_substitution_once_in_the_order_of_use() {
    let dir = scratch("substituted");
    let content = "BT /F2 10 Tf 2 20 Td <3042> Tj /F1 10 Tf 2 2 Td (A) Tj /F3 10 Tf (A) Tj /F2 10 Tf <3042> Tj ET";
    let input = write_pdf(
        &dir,
        "substituted.pdf",
        &pdf_of_byte_objects(&substituted_page(content)),
    );
    let runs: Vec<_> = ["1", "8"]
        .iter()
        .map(|jobs| {
            let out = dir.join(format!("out-{jobs}"));
            let (code, stdout, stderr) = shem(&[
                "render",
                "--dpi",
                "72",
                "--jobs",
                jobs,
                &input,
                out.to_str().unwrap(),
            ]);
            assert_eq!((code, stdout.as_str()), (0, ""), "{stderr}");
            (stderr, contents(&out))
        })
        .collect();
    assert_eq!(runs[0], runs[1]);
    assert_eq!(
        runs[0].0,
        [
            "substituted NotoSerifCJKjp-Regular for Ryumin-Light",
            "substituted LiberationSans-Regular.ttf for Helvetica",
            "substituted LiberationSerif-Regular.ttf for #82l#82r#20#96#BE#92#A9",
        ]
        .map(|warning| format!("shem: {input}: warning: {warning}\n"))
        .concat()
    );
}

/// A PDF whose page fills with `[/ICCBased 5 0 R]`, the stream of `profile`
/// with `N` and the alternate space in `dict` (docs/adr/0066).
fn icc_pdf(dict: &str, profile: &[u8]) -> Vec<u8> {
    let content = "/C cs 0.5 scn 0 0 4 4 re f";
    let mut stream = format!("<< {dict} /Length {} >>\nstream\n", profile.len()).into_bytes();
    stream.extend(profile);
    stream.extend(b"\nendstream");
    pdf_of_byte_objects(&[
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 4 4] /Resources << /ColorSpace << /C [/ICCBased 5 0 R] >> >> /Contents 4 0 R >>".to_vec(),
        format!("<< /Length {} >>\nstream\n{content}\nendstream", content.len()).into_bytes(),
        stream,
    ])
}

#[test]
fn adr0066_i3_an_unreadable_profile_is_a_warning() {
    let dir = scratch("unreadable-icc");
    for (name, dict) in [
        ("by-n.pdf", "/N 1"),
        ("alternate.pdf", "/N 1 /Alternate /DeviceGray"),
    ] {
        let input = write_pdf(&dir, name, &icc_pdf(dict, b"not a profile"));
        let runs: Vec<_> = ["1", "8"]
            .iter()
            .map(|jobs| {
                let out = dir.join(format!("{name}-{jobs}"));
                let (code, stdout, stderr) = shem(&[
                    "render",
                    "--dpi",
                    "72",
                    "--jobs",
                    jobs,
                    &input,
                    out.to_str().unwrap(),
                ]);
                assert_eq!((code, stdout.as_str()), (0, ""), "{stderr}");
                (stderr, contents(&out))
            })
            .collect();
        assert_eq!(runs[0], runs[1]);
        assert_eq!(
            runs[0].0,
            format!("shem: {input}: warning: unreadable ICC profile in object 5\n")
        );
    }
}

#[test]
fn adr0089_a1_help() {
    let (status, output, error) = shem(&["text", "--help"]);
    assert_eq!(status, 0, "{error}");
    assert!(output.starts_with("使い方: shem text INPUT.pdf"));
    for args in [
        vec!["text"],
        vec!["text", "book.pdf", "--pages"],
        vec!["text", "book.pdf", "--unknown"],
    ] {
        assert_eq!(shem(&args).0, 64);
    }
}

fn adr0089_pdf(content: &str, mapping: &str) -> Vec<u8> {
    let cmap = format!("1 begincodespacerange <00> <FF> endcodespacerange {mapping}");
    pdf_of_objects(&[
        "<< /Type /Catalog /Pages 2 0 R >>".into(),
        "<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 >>".into(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] /Resources << >> >>".into(),
        concat!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] ",
            "/Resources << /Font << /A 6 0 R >> /XObject << /Outer 8 0 R >> >> /Contents 5 0 R >>"
        )
        .into(),
        stream_object("", content),
        concat!(
            "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica ",
            "/Encoding /WinAnsiEncoding /ToUnicode 7 0 R >>"
        )
        .into(),
        stream_object("", &cmap),
        stream_object(
            "/Type /XObject /Subtype /Form /BBox [0 0 100 100] /Resources << /XObject << /Inner 9 0 R >> >>",
            "/Inner Do",
        ),
        stream_object(
            "/Type /XObject /Subtype /Form /BBox [0 0 100 100] /Resources << /Font << /A 6 0 R >> >>",
            "BT /A 10 Tf 10 20 Td (B) Tj ET",
        ),
    ])
}

#[test]
fn adr0089_i1_extract() {
    let dir = scratch("adr0089-extract");
    let pdf = adr0089_pdf(
        "BT /A 10 Tf 10 80 Td (A) Tj (C) Tj ET /Outer Do",
        "2 beginbfchar <41> <0259> <42> <00610301> endbfchar",
    );
    let path = write_pdf(&dir, "book.pdf", &pdf);
    assert_eq!(
        shem(&["text", &path]),
        (0, "\u{c}əC\na\u{301}".into(), String::new())
    );
    assert_eq!(shem(&["text", &path, "--pages", "2-2"]).1, "əC\na\u{301}");
    let json_args = ["text", &path, "--format", "json"];
    let (code, json, err) = shem(&json_args);
    assert_eq!(code, 0, "{err}");
    assert!(json.contains("\"page\":1,\"runs\":[],\"diagnostics\":[{\"page\":1"));
    assert!(json.contains("no_text"));
    assert_eq!(shem(&json_args).1, json);
}

#[test]
fn adr0089_i2_actual() {
    let dir = scratch("adr0089-actual");
    let pdf = adr0089_pdf(
        concat!(
            "BT /A 10 Tf 10 80 Td /Span << /ActualText <FEFF004E> >> BDC ",
            "(C) Tj /Span << /ActualText (nested) >> BDC (C) Tj EMC EMC (A) Tj ET"
        ),
        "1 beginbfchar <41> <00660069> endbfchar",
    );
    let path = write_pdf(&dir, "book.pdf", &pdf);
    assert_eq!(shem(&["text", &path, "--pages", "2-2"]).1, "Nfi");
}

#[test]
fn adr0089_a1_search() {
    for name in ["complex-horizontal", "complex-vertical"] {
        let path = fixture(name);
        let (code, full, err) = shem(&["text", &path, "--pages", "1-1"]);
        assert_eq!(code, 0, "{name}: {err}");
        let literal = full
            .chars()
            .find(|c| c.is_alphabetic())
            .unwrap()
            .to_string();
        let expected: String = full
            .split('\n')
            .filter(|line| line.contains(&literal))
            .map(|line| format!("1:{line}\n"))
            .collect();
        assert_eq!(
            shem(&["text", &path, "--pages", "1-1", "--literal", &literal]),
            (0, expected, String::new())
        );
    }
}

#[test]
fn adr0089_i1_extract_vertical_baselines_and_missing_mapping() {
    let dir = scratch("adr0089-vertical");
    let pdf = pdf_of_objects(&[
        "<< /Type /Catalog /Pages 2 0 R >>".into(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".into(),
        concat!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] ",
            "/Resources << /Font << /A 5 0 R >> >> /Contents 4 0 R >>"
        ).into(),
        stream_object("", concat!(
            "BT /A 10 Tf 1 0 0 1 90 80 Tm <0001> Tj 1 0 0 1 90 40 Tm <0002> Tj ",
            "1 0 0 1 85 80 Tm <00030041> Tj ET"
        )),
        "<< /Type /Font /Subtype /Type0 /BaseFont /Test /Encoding /Identity-V /DescendantFonts [6 0 R] /ToUnicode 7 0 R >>".into(),
        "<< /Type /Font /Subtype /CIDFontType2 /BaseFont /Test /DW 1000 >>".into(),
        stream_object("", "1 begincodespacerange <0000> <FFFF> endcodespacerange 3 beginbfchar <0001> <7e26> <0002> <66f8> <0003> <304d> endbfchar"),
    ]);
    let path = write_pdf(&dir, "vertical.pdf", &pdf);
    assert_eq!(shem(&["text", &path]).1, "縦書\nき\u{fffd}");
    let (status, json, error) = shem(&["text", &path, "--format", "json"]);
    assert_eq!(status, 0, "{error}");
    assert!(json.contains("\"object\":3,\"offset\":"));
    assert!(json.contains("unmapped_code"));
    assert!(json.contains("\"source\":\"replacement\""));
}

#[test]
fn adr0089_i2_actual_replaces_a_graphic_without_glyphs() {
    let dir = scratch("adr0089-actual-image");
    for (name, content, expected) in [
        (
            "actual",
            "/Span << /ActualText (image) >> BDC BI /W 1 /H 1 /BPC 8 /CS /G ID @ EI EMC",
            "image",
        ),
        ("bare", "BI /W 1 /H 1 /BPC 8 /CS /G ID @ EI", ""),
    ] {
        let pdf = adr0089_pdf(content, "");
        let path = write_pdf(&dir, &format!("{name}.pdf"), &pdf);
        assert_eq!(
            shem(&["text", &path, "--pages", "2-2"]),
            (0, expected.into(), String::new())
        );
    }
}

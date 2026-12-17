use std::process::Command;

#[path = "../common/type1.rs"]
mod type1;

#[test]
fn adr0052_i4_missing_seac_component_on_page_two_writes_no_png() {
    // 0 0 hsbw; 0 0 0 66 33 seac. B is absent from the font.
    let (font, [clear, cipher, trailer]) =
        type1::seac_program(Some(&[139, 139, 13, 139, 139, 139, 205, 172, 12, 6]));
    let mut pdf = b"%PDF-1.4\n".to_vec();
    let mut offsets = Vec::new();
    let mut object = |body: &[u8]| {
        offsets.push(pdf.len());
        pdf.extend(format!("{} 0 obj\n", offsets.len()).as_bytes());
        pdf.extend(body);
        pdf.extend(b"\nendobj\n");
    };
    object(b"<< /Type /Catalog /Pages 2 0 R >>");
    object(b"<< /Type /Pages /Kids [3 0 R 5 0 R] /Count 2 >>");
    object(b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 40 40] /Contents 4 0 R >>");
    object(b"<< /Length 12 >>\nstream\n0 0 5 5 re f\nendstream");
    object(b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 40 40] /Resources << /Font << /F1 7 0 R >> >> /Contents 6 0 R >>");
    object(b"<< /Length 23 >>\nstream\nBT /F1 10 Tf <20> Tj ET\nendstream");
    object(b"<< /Type /Font /Subtype /Type1 /BaseFont /X /FontDescriptor 8 0 R /FirstChar 32 /LastChar 32 /Widths [500] >>");
    object(b"<< /Type /FontDescriptor /FontName /X /Flags 4 /FontFile 9 0 R >>");
    let mut stream = format!(
        "<< /Length {} /Length1 {clear} /Length2 {cipher} /Length3 {trailer} >>\nstream\n",
        font.len()
    )
    .into_bytes();
    stream.extend(font);
    stream.extend(b"\nendstream");
    object(&stream);
    let xref = pdf.len();
    let size = offsets.len() + 1;
    pdf.extend(format!("xref\n0 {size}\n0000000000 65535 f \n").as_bytes());
    for offset in offsets {
        pdf.extend(format!("{offset:010} 00000 n \n").as_bytes());
    }
    pdf.extend(
        format!("trailer\n<< /Size {size} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n").as_bytes(),
    );

    let dir = std::env::temp_dir().join(format!("shem-seac-{}", std::process::id()));
    std::fs::create_dir(&dir).unwrap();
    let input = dir.join("input.pdf");
    let output = dir.join("out");
    std::fs::write(&input, pdf).unwrap();
    let result = Command::new(env!("CARGO_BIN_EXE_shem"))
        .arg("render")
        .arg(input)
        .arg(&output)
        .output()
        .unwrap();
    let error = String::from_utf8_lossy(&result.stderr);
    assert_eq!(result.status.code(), Some(1), "{error}");
    assert!(
        error.contains("page 2:") && error.contains("seac") && error.contains("missing"),
        "{error}"
    );
    assert!(!output.exists());
    std::fs::remove_dir_all(dir).unwrap();
}

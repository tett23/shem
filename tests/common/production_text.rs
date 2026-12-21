//! PDF/X-4 files that show text, for the plates of the RIP (docs/adr/0139).

// Different test crates use different parts of this fixture.
#![allow(dead_code)]

// The tests of the fonts load the same file.
#[allow(clippy::duplicate_mod)]
#[path = "type1.rs"]
mod type1;

/// The pages of a case, and the error that stops the RIP without the path
/// of the input; `None` if the plates are written.
pub struct Case {
    pub name: &'static str,
    pub pages: Vec<String>,
    pub error: Option<&'static str>,
}

/// Shows a string, with its delimiters, in a font of [`pdf`]. `Tj` is at
/// offset 20 plus the length of the string.
pub fn show(font: &str, string: &str) -> String {
    format!("BT /{font} 20 Tf 5 5 Td {string} Tj ET")
}

/// [`show`] in a text rendering mode, which moves `Tj` by 5 bytes.
fn show_in_mode(mode: u8, font: &str, string: &str) -> String {
    show(font, string).replacen("BT ", &format!("BT {mode} Tr "), 1)
}

pub const PATTERN: &str = "/Pattern cs /P0 scn 0 0 9 9 re f";

/// The rows of the table of docs/adr/0139 that only a PDF decides.
pub fn cases() -> Vec<Case> {
    let case = |name, pages: &[String], error| Case {
        name,
        pages: pages.to_vec(),
        error,
    };
    let thai = show("T", "(A)");
    vec![
        case("a page without text", &[String::new()], None),
        case(
            "a font that is only selected",
            &["BT /H 9 Tf ET".into()],
            None,
        ),
        case("spaces", &[show("H", "(  )")], None),
        case(
            "a letter",
            &[show("H", "(A)")],
            Some("page 1: offset 23: font program not embedded: Helvetica"),
        ),
        case(
            "a Thai letter",
            std::slice::from_ref(&thai),
            Some("page 1: offset 23: no glyph for code <41> of Courier, which is not embedded"),
        ),
        case(
            "a letter before a code without a glyph",
            &[show("H", "(A\\001)")],
            Some("page 1: offset 27: font program not embedded: Helvetica"),
        ),
        case(
            "a code without a glyph",
            &[show("H", "(\\001)")],
            Some("page 1: offset 26: no glyph for code <01> of Helvetica, which is not embedded"),
        ),
        case(
            "a CID of Japan1",
            &[show("J", "<0022>")],
            Some("page 1: offset 26: font program not embedded: Jp#20Font"),
        ),
        case(
            "a CID of Japan1 without a Unicode value",
            &[show("J", "<EA60>")],
            Some("page 1: offset 26: no glyph for code <EA60> of Jp#20Font, which is not embedded"),
        ),
        case(
            "a Thai letter of ToUnicode",
            &[show("U", "<0001>")],
            Some("page 1: offset 26: no glyph for code <0001> of Other, which is not embedded"),
        ),
        case(
            "a code without an entry in ToUnicode",
            &[show("U", "<0003>")],
            Some("page 1: offset 26: no glyph for code <0003> of Other, which is not embedded"),
        ),
        case(
            "a letter of ToUnicode",
            &[show("U", "<0002>")],
            Some("page 1: offset 26: font program not embedded: Other"),
        ),
        case("a zero width space", &[show("Z", "(A)")], None),
        case("an invisible letter", &[show_in_mode(3, "H", "(A)")], None),
        case(
            "an invisible Thai letter",
            &[show_in_mode(3, "T", "(A)")],
            None,
        ),
        case(
            "a hidden layer",
            &[format!("/OC /L BDC {thai} {} EMC", show("H", "(A)"))],
            None,
        ),
        case(
            "a letter that clips",
            &[show_in_mode(7, "H", "(A)")],
            Some("page 1: offset 28: font program not embedded: Helvetica"),
        ),
        case(
            "a Thai letter that clips",
            &[show_in_mode(7, "T", "(A)")],
            Some("page 1: offset 28: no glyph for code <41> of Courier, which is not embedded"),
        ),
        case("an embedded font", &[show("E", "(A)")], None),
        case("the .notdef of an embedded font", &[show("E", "(B)")], None),
        case(
            "a Type3 glyph without a procedure",
            &[show("P", "(B)")],
            None,
        ),
        case(
            "a Thai letter in a form",
            &["/F Do".into()],
            Some(
                "page 1: object 7: offset 23: no glyph for code <41> of Courier, \
                 which is not embedded",
            ),
        ),
        case(
            "a Thai letter on the second page",
            &[show("E", "(A)"), thai.clone()],
            Some("page 2: offset 23: no glyph for code <41> of Courier, which is not embedded"),
        ),
        case(
            "a Thai letter before a pattern",
            &[format!("{thai} {PATTERN}")],
            Some("page 1: offset 23: no glyph for code <41> of Courier, which is not embedded"),
        ),
        case(
            "a Thai letter after a pattern",
            &[format!("{PATTERN} {thai}")],
            Some("page 1: offset 31: unsupported in page separations: patterns"),
        ),
    ]
}

/// A PDF/X-4 file with pages of 60 by 40 points that share these resources:
///
/// - /H, /T and /Z, not embedded: Helvetica, Courier whose `A` is a Thai
///   letter, and Times-Roman whose `A` is U+200B;
/// - /J, a CIDFont of Japan1 that is not embedded; /U, one of another
///   collection, whose ToUnicode maps 1 to a Thai letter and 2 to `A`;
/// - /E, an embedded Type 1 font, and /P, a Type3 font, without `B`;
/// - /L, a layer that is off; /F, a form with the Thai letter; /P0, a
///   pattern, which the separations do not support.
pub fn pdf(profile: &[u8], pages: &[String]) -> Vec<u8> {
    let stream = |entries: &str, data: &[u8]| {
        let head = format!("<< {entries} /Length {} >>\nstream\n", data.len());
        [head.as_bytes(), data, b"\nendstream"].concat()
    };
    let simple = |base: &str, encoding: &str| {
        format!("<< /Type /Font /Subtype /Type1 /BaseFont /{base} /Encoding {encoding} >>")
    };
    let cid = |base: &str, ordering: &str, entries: &str| {
        format!(
            "<< /Type /Font /Subtype /Type0 /BaseFont /{base} /Encoding /Identity-H {entries} \
             /DescendantFonts [<< /Type /Font /Subtype /CIDFontType2 /BaseFont /{base} \
             /CIDSystemInfo << /Registry (Adobe) /Ordering ({ordering}) /Supplement 0 >> \
             /FontDescriptor << /Type /FontDescriptor /FontName /{base} /Flags 4 >> >>] >>"
        )
    };
    let fonts = [
        ("H", simple("Helvetica", "/WinAnsiEncoding")),
        ("T", simple("Courier", "<< /Differences [65 /uni0E01] >>")),
        (
            "Z",
            simple("Times-Roman", "<< /Differences [65 /uni200B] >>"),
        ),
        ("J", cid("Jp#20Font", "Japan1", "")),
        ("U", cid("Other", "Identity", "/ToUnicode 4 0 R")),
        (
            "E",
            "<< /Type /Font /Subtype /Type1 /BaseFont /X /FirstChar 65 /LastChar 66 \
             /Widths [500 500] /FontDescriptor \
             << /Type /FontDescriptor /FontName /X /Flags 4 /FontFile 5 0 R >> >>"
                .to_owned(),
        ),
        (
            "P",
            "<< /Type /Font /Subtype /Type3 /FontMatrix [.001 0 0 .001 0 0] \
             /FontBBox [0 0 1000 1000] /CharProcs << /a 6 0 R >> \
             /Encoding << /Differences [65 /a /b] >> \
             /FirstChar 65 /LastChar 66 /Widths [1000 1000] >>"
                .to_owned(),
        ),
    ]
    .map(|(name, font)| format!("/{name} {font} "))
    .concat();
    let (program, [clear, cipher, trailer]) = type1::program(true, false);
    let first = 12;
    let kids: String = (0..pages.len())
        .map(|i| format!("{} 0 R ", first + 2 * i))
        .collect();
    let mut objects = vec![
        b"<< /Type /Catalog /Pages 2 0 R /OutputIntents [9 0 R] /Metadata 11 0 R \
          /OCProperties << /OCGs [8 0 R] /D << /OFF [8 0 R] >> >> >>"
            .to_vec(),
        format!(
            "<< /Type /Pages /Kids [{kids}] /Count {} /MediaBox [0 0 60 40] /Resources 3 0 R >>",
            pages.len()
        )
        .into_bytes(),
        format!(
            "<< /Font << {fonts} >> /Properties << /L 8 0 R >> /XObject << /F 7 0 R >> \
             /Pattern << /P0 << /PatternType 2 /Shading \
             << /ShadingType 2 /ColorSpace /DeviceCMYK /Coords [0 0 10 0] /Function \
             << /FunctionType 2 /Domain [0 1] /C0 [0 0 0 0] /C1 [0 1 0 0] /N 1 >> >> >> >> >>"
        )
        .into_bytes(),
        stream(
            "",
            b"1 begincodespacerange <0000> <FFFF> endcodespacerange \
              2 beginbfchar <0001> <0E01> <0002> <0041> endbfchar",
        ),
        stream(
            &format!("/Length1 {clear} /Length2 {cipher} /Length3 {trailer}"),
            &program,
        ),
        stream("", b"1000 0 0 0 900 900 d1 0 0 900 900 re f"),
        stream(
            "/Type /XObject /Subtype /Form /BBox [0 0 60 40] /Resources 3 0 R",
            show("T", "(A)").as_bytes(),
        ),
        b"<< /Type /OCG /Name (L) >>".to_vec(),
        b"<< /Type /OutputIntent /S /GTS_PDFX /OutputConditionIdentifier (Fixture) \
          /DestOutputProfile 10 0 R >>"
            .to_vec(),
        stream("/N 4", profile),
        stream(
            "/Type /Metadata /Subtype /XML",
            include_bytes!("../../src/rip_input/pdfx4/test-xmp.xml"),
        ),
    ];
    for (i, content) in pages.iter().enumerate() {
        objects.push(
            format!(
                "<< /Type /Page /Parent 2 0 R /Contents {} 0 R >>",
                first + 2 * i + 1
            )
            .into_bytes(),
        );
        objects.push(stream("", content.as_bytes()));
    }
    write(&objects)
}

fn write(objects: &[Vec<u8>]) -> Vec<u8> {
    let mut pdf = b"%PDF-1.6\n".to_vec();
    let mut table = String::new();
    for (i, object) in objects.iter().enumerate() {
        table.push_str(&format!("{:010} 00000 n \n", pdf.len()));
        pdf.extend(format!("{} 0 obj\n", i + 1).into_bytes());
        pdf.extend(object);
        pdf.extend(b"\nendobj\n");
    }
    let (xref, size) = (pdf.len(), objects.len() + 1);
    pdf.extend(
        format!(
            "xref\n0 {size}\n0000000000 65535 f \n{table}trailer\n<< /Root 1 0 R /Size {size} \
             /ID [(0000000000000000)(0000000000000001)] >>\nstartxref\n{xref}\n%%EOF\n"
        )
        .into_bytes(),
    );
    pdf
}

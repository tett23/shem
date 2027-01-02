//! PDF/X-4 files that show text, for the plates of the RIP (docs/adr/0139,
//! 0140, 0150).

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
    /// More entries of the page dictionaries.
    pub entries: String,
    pub error: Option<&'static str>,
}

impl Case {
    pub fn pdf(&self, profile: &[u8]) -> Vec<u8> {
        Parts {
            entries: &format!("{BOXES} {}", self.entries),
            ..Parts::default()
        }
        .pdf(profile, &self.pages)
    }
}

/// The boxes of the pages of [`cases`]. Annotations stay below the TrimBox
/// (docs/adr/0150).
const BOXES: &str = "/TrimBox [10 10 50 30]";

/// What a file adds to, or has in place of, the parts of [`pdf`].
pub struct Parts<'a> {
    /// The boxes and other entries of the page dictionaries.
    pub entries: &'a str,
    /// More fonts.
    pub fonts: &'a str,
    /// More form and image XObjects.
    pub xobjects: &'a str,
    /// More patterns.
    pub patterns: &'a str,
    /// More categories of the resources.
    pub resources: &'a str,
    /// The entry `OCProperties` of the catalog.
    pub layers: &'a str,
    /// More objects, numbered from 23 in a file of one page.
    pub objects: &'a [Vec<u8>],
}

impl Default for Parts<'_> {
    fn default() -> Self {
        Self {
            entries: BOXES,
            fonts: "",
            xobjects: "",
            patterns: "",
            resources: "",
            layers: "/OCProperties << /OCGs [8 0 R] /D << /Name (Default) /OFF [8 0 R] >> >>",
            objects: &[],
        }
    }
}

/// A stream object with these entries.
pub fn stream(entries: &str, data: &[u8]) -> Vec<u8> {
    let head = format!("<< {entries} /Length {} >>\nstream\n", data.len());
    [head.as_bytes(), data, b"\nendstream"].concat()
}

/// Shows a string, with its delimiters, in a font of [`pdf`]. `Tj` is at
/// offset 20 plus the length of the string.
pub fn show(font: &str, string: &str) -> String {
    format!("BT /{font} 20 Tf 5 5 Td {string} Tj ET")
}

/// [`show`] in a text rendering mode, which moves `Tj` by 5 bytes.
pub fn show_in_mode(mode: u8, font: &str, string: &str) -> String {
    show(font, string).replacen("BT ", &format!("BT {mode} Tr "), 1)
}

/// Content in the layer that is off, which moves an operator by 11 bytes.
pub fn hide(content: &str) -> String {
    format!("/OC /L BDC {content} EMC")
}

pub const PATTERN: &str = "/Pattern cs /P0 scn 0 0 9 9 re f";

/// The rows of the tables of docs/adr/0139 and 0140 that only a PDF decides.
pub fn cases() -> Vec<Case> {
    let case = |name, pages: &[String], error| Case {
        name,
        pages: pages.to_vec(),
        entries: String::new(),
        error,
    };
    let annotation = |name, subtype: &str, entries: &str, error| Case {
        entries: format!(
            "/Annots [<< /Type /Annot /Subtype /{subtype} /Rect [0 0 60 8] /F 4 {entries} \
             /AP << /N 20 0 R >> >>]"
        ),
        ..case(name, &[String::new()], error)
    };
    let thai = show("T", "(A)");
    let notdef = show("I", "<0000>");
    vec![
        case("a page without text", &[String::new()], None),
        case(
            "a font that is only selected",
            &["BT /H 9 Tf ET".into()],
            None,
        ),
        case("an empty string", &[show("H", "()")], None),
        case(
            "only an adjustment",
            &["BT /H 20 Tf [ -500 ] TJ ET".into()],
            None,
        ),
        case(
            "a space",
            &[show("H", "( )")],
            Some("page 1: offset 23: font program not embedded: Helvetica"),
        ),
        case(
            "spaces",
            &[show("H", "(  )")],
            Some("page 1: offset 24: font program not embedded: Helvetica"),
        ),
        case(
            "a hidden space",
            &[hide(&show("H", "( )"))],
            Some("page 1: offset 34: font program not embedded: Helvetica"),
        ),
        case(
            "a space that is invisible and then visible",
            &[format!(
                "{} {}",
                show_in_mode(3, "H", "( )"),
                show_in_mode(0, "H", "( )")
            )],
            Some("page 1: offset 62: font program not embedded: Helvetica"),
        ),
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
        case(
            "a zero width space",
            &[show("Z", "(A)")],
            Some("page 1: offset 23: font program not embedded: Times-Roman"),
        ),
        case("an invisible letter", &[show_in_mode(3, "H", "(A)")], None),
        case(
            "an invisible letter in a hidden layer",
            &[hide(&show_in_mode(3, "H", "(A)"))],
            None,
        ),
        case(
            "an invisible Thai letter",
            &[show_in_mode(3, "T", "(A)")],
            None,
        ),
        case(
            "a hidden layer",
            &[hide(&format!("{thai} {}", show("H", "(A)")))],
            Some("page 1: offset 34: no glyph for code <41> of Courier, which is not embedded"),
        ),
        case(
            "a hidden letter",
            &[hide(&show("H", "(A)"))],
            Some("page 1: offset 34: font program not embedded: Helvetica"),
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
        case(
            "the .notdef of an embedded font",
            &[show("E", "(B)")],
            Some("page 1: offset 23: code <42> of X selects the .notdef glyph"),
        ),
        case("an embedded TrueType font", &[show("S", "( A)")], None),
        case(
            "the .notdef of a TrueType font",
            &[show("S", "(\\001)")],
            Some("page 1: offset 26: code <01> of ABCDEF+Sans selects the .notdef glyph"),
        ),
        case(
            "the .notdef after a letter",
            &[show("S", "(A\\001)")],
            Some("page 1: offset 27: code <01> of ABCDEF+Sans selects the .notdef glyph"),
        ),
        case("an embedded CFF font", &[show("C", "(A)")], None),
        case(
            "the .notdef of a CFF font",
            &[show("C", "(B)")],
            Some("page 1: offset 23: code <42> of Compact selects the .notdef glyph"),
        ),
        case(
            "a .notdef without an outline",
            &[show("N", "(B)")],
            Some("page 1: offset 23: code <42> of Blank selects the .notdef glyph"),
        ),
        case("a CID", &[show("I", "<0024>")], None),
        case(
            "CID 0",
            std::slice::from_ref(&notdef),
            Some("page 1: offset 26: code <0000> of ABCDEF+Sans selects the .notdef glyph"),
        ),
        case("a CID of CIDToGIDMap", &[show("G", "<0001>")], None),
        case(
            "a CID that CIDToGIDMap maps to 0",
            &[show("G", "<0002>")],
            Some("page 1: offset 26: code <0002> of ABCDEF+Sans selects the .notdef glyph"),
        ),
        case("a code of an embedded CMap", &[show("M", "<0041>")], None),
        case(
            "a code whose CID has no glyph",
            &[show("M", "<0042>")],
            Some("page 1: offset 26: code <0042> of ABCDEF+Sans selects the .notdef glyph"),
        ),
        case(
            "a code of a notdef range with a glyph",
            &[show("M", "<0043>")],
            None,
        ),
        case(
            "a code that the CMap does not map",
            &[show("M", "<0044>")],
            Some("page 1: offset 26: code <0044> of ABCDEF+Sans selects the .notdef glyph"),
        ),
        case(
            "a CID outside the font",
            &[show("I", "<FFF0>")],
            Some("page 1: offset 26: glyph 65520 is not in the font"),
        ),
        case(
            "an invisible .notdef",
            &[show_in_mode(3, "I", "<0000>")],
            Some("page 1: offset 31: code <0000> of ABCDEF+Sans selects the .notdef glyph"),
        ),
        case(
            "a .notdef that clips",
            &[show_in_mode(7, "I", "<0000>")],
            Some("page 1: offset 31: code <0000> of ABCDEF+Sans selects the .notdef glyph"),
        ),
        case(
            "a hidden .notdef",
            &[hide(&notdef)],
            Some("page 1: offset 37: code <0000> of ABCDEF+Sans selects the .notdef glyph"),
        ),
        case(
            "a .notdef in a hidden form",
            &["/O Do".into()],
            Some(
                "page 1: object 19: offset 26: code <0000> of ABCDEF+Sans selects the \
                 .notdef glyph",
            ),
        ),
        case(
            "a .notdef before a space",
            &[format!("{notdef} {}", show("H", "( )"))],
            Some("page 1: offset 26: code <0000> of ABCDEF+Sans selects the .notdef glyph"),
        ),
        case(
            "a space before a .notdef",
            &[format!("{} {notdef}", show("H", "( )"))],
            Some("page 1: offset 23: font program not embedded: Helvetica"),
        ),
        case(
            "a .notdef on the second page",
            &[show("S", "(A)"), notdef.clone()],
            Some("page 2: offset 26: code <0000> of ABCDEF+Sans selects the .notdef glyph"),
        ),
        case(
            "a .notdef in a Type3 glyph",
            &[show("P", "(C)")],
            // `Tj` in the glyph procedure, after `1000 0 d0 `.
            Some("page 1: offset 36: code <0000> of ABCDEF+Sans selects the .notdef glyph"),
        ),
        case(
            "a .notdef in an invisible Type3 glyph",
            &[show_in_mode(3, "P", "(C)")],
            None,
        ),
        annotation(
            "a .notdef in a printer's mark",
            "PrinterMark",
            "",
            Some("page 1: offset 26: code <0000> of ABCDEF+Sans selects the .notdef glyph"),
        ),
        annotation(
            "a .notdef in a stamp",
            "Stamp",
            "",
            Some("page 1: offset 26: code <0000> of ABCDEF+Sans selects the .notdef glyph"),
        ),
        annotation("a .notdef in a pop-up", "Popup", "", None),
        annotation(
            "a .notdef in a hidden printer's mark",
            "PrinterMark",
            "/OC 8 0 R",
            None,
        ),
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
/// - /E, an embedded Type 1 font, and /P, a Type3 font, without `B`; `C` of
///   /P shows CID 0 of /I;
/// - /S, an embedded TrueType font; /I, /G and /M, CIDFonts of its program
///   by the CID, by a CIDToGIDMap with a glyph for CID 1 only, and by a CMap
///   that maps 0041 to a glyph, 0042 to a CID without one and 0043 as an
///   undefined code to another glyph;
/// - /C and /N, embedded CFF fonts without `B`; the `.notdef` of /N has no
///   outline;
/// - /L, a layer that is off; /F, a form with the Thai letter; /V and /O,
///   forms with CID 0, of which /O is hidden; /P0, a pattern, which the
///   separations do not support.
pub fn pdf(profile: &[u8], pages: &[String]) -> Vec<u8> {
    Parts::default().pdf(profile, pages)
}

impl Parts<'_> {
    /// The file of [`pdf`] with these parts.
    pub fn pdf(&self, profile: &[u8], pages: &[String]) -> Vec<u8> {
        pdf_with(profile, pages, self)
    }
}

fn pdf_with(profile: &[u8], pages: &[String], parts: &Parts) -> Vec<u8> {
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
    let sans = |encoding: &str, map: &str| {
        format!(
            "<< /Type /Font /Subtype /Type0 /BaseFont /ABCDEF+Sans /Encoding {encoding} \
             /DescendantFonts [<< /Type /Font /Subtype /CIDFontType2 /BaseFont /ABCDEF+Sans \
             /CIDToGIDMap {map} /CIDSystemInfo << /Registry (Adobe) /Ordering (Identity) \
             /Supplement 0 >> /FontDescriptor 13 0 R >>] >>"
        )
    };
    let compact = |base: &str, program: u32| {
        format!(
            "<< /Type /Font /Subtype /Type1 /BaseFont /{base} /FirstChar 65 /LastChar 66 \
             /Widths [600 600] /FontDescriptor << /Type /FontDescriptor /FontName /{base} \
             /Flags 4 /FontFile3 {program} 0 R >> >>"
        )
    };
    let fonts = [
        ("I", sans("/Identity-H", "/Identity")),
        ("G", sans("/Identity-H", "14 0 R")),
        ("M", sans("15 0 R", "/Identity")),
        (
            "S",
            "<< /Type /Font /Subtype /TrueType /BaseFont /ABCDEF+Sans /FirstChar 65 \
             /LastChar 65 /Widths [667] /Encoding /WinAnsiEncoding /FontDescriptor 13 0 R >>"
                .to_owned(),
        ),
        ("C", compact("Compact", 16)),
        ("N", compact("Blank", 17)),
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
             /FontBBox [0 0 1000 1000] /CharProcs << /a 6 0 R /c 18 0 R >> \
             /Encoding << /Differences [65 /a /b /c] >> /FirstChar 65 /LastChar 67 \
             /Widths [1000 1000 1000] /Resources << /Font << /I "
                .to_owned()
                + &sans("/Identity-H", "/Identity")
                + " >> >> >>",
        ),
    ]
    .map(|(name, font)| format!("/{name} {font} "))
    .concat();
    let (program, [clear, cipher, trailer]) = type1::program(true, false);
    let notdef = show("I", "<0000>");
    let first = 21;
    let kids: String = (0..pages.len())
        .map(|i| format!("{} 0 R ", first + 2 * i))
        .collect();
    let mut objects = vec![
        format!(
            "<< /Type /Catalog /Pages 2 0 R /OutputIntents [9 0 R] /Metadata 11 0 R {} >>",
            parts.layers
        )
        .into_bytes(),
        format!(
            "<< /Type /Pages /Kids [{kids}] /Count {} /MediaBox [0 0 60 40] /Resources 3 0 R >>",
            pages.len()
        )
        .into_bytes(),
        format!(
            "<< /Font << {fonts} {} >> {} /Properties << /L 8 0 R >> \
             /XObject << /F 7 0 R /O 19 0 R /V 20 0 R {} >> \
             /Pattern << {} /P0 << /PatternType 2 /Shading \
             << /ShadingType 2 /ColorSpace /DeviceCMYK /Coords [0 0 10 0] /Function \
             << /FunctionType 2 /Domain [0 1] /C0 [0 0 0 0] /C1 [0 1 0 0] /N 1 >> >> >> >> >>",
            parts.fonts, parts.resources, parts.xobjects, parts.patterns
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
        stream(&format!("/Length1 {}", SANS.len()), SANS),
        b"<< /Type /FontDescriptor /FontName /ABCDEF+Sans /Flags 32 /FontFile2 12 0 R >>".to_vec(),
        stream("", &[0, 0, 0, 36, 0, 0]),
        stream(
            "/Type /CMap /CMapName /X /CIDSystemInfo \
             << /Registry (Adobe) /Ordering (Identity) /Supplement 0 >>",
            b"begincmap /CMapName /X def /CIDSystemInfo \
              << /Registry (Adobe) /Ordering (Identity) /Supplement 0 >> def \
              1 begincodespacerange <0000> <FFFF> endcodespacerange \
              2 begincidchar <0041> 36 <0042> 60000 endcidchar \
              1 beginnotdefrange <0043> <0043> 3 endnotdefrange endcmap",
        ),
        stream("/Subtype /Type1C", &type1c(&BOX)),
        stream("/Subtype /Type1C", &type1c(&[14])),
        stream("", format!("1000 0 d0 {notdef}").as_bytes()),
        stream(
            "/Type /XObject /Subtype /Form /BBox [0 0 60 40] /Resources 3 0 R /OC 8 0 R",
            notdef.as_bytes(),
        ),
        stream(
            "/Type /XObject /Subtype /Form /BBox [0 0 60 40] /Resources 3 0 R",
            notdef.as_bytes(),
        ),
    ];
    for (i, content) in pages.iter().enumerate() {
        objects.push(
            format!(
                "<< /Type /Page /Parent 2 0 R /Contents {} 0 R {} >>",
                first + 2 * i + 1,
                parts.entries
            )
            .into_bytes(),
        );
        objects.push(stream("", content.as_bytes()));
    }
    objects.extend_from_slice(parts.objects);
    write(&objects)
}

const SANS: &[u8] = include_bytes!("../../fonts/liberation/LiberationSans-Regular.ttf");

/// A Type 2 charstring of a square: `0 0 rmoveto 100 hlineto 100 vlineto
/// -100 hlineto endchar`.
const BOX: [u8; 10] = [139, 139, 21, 239, 6, 239, 7, 39, 6, 14];

/// A CFF font of `.notdef` by this charstring and of `A`, a square of code
/// 65.
fn type1c(notdef: &[u8]) -> Vec<u8> {
    let index = |items: &[&[u8]]| {
        let mut out = vec![0, items.len() as u8, 1, 1];
        let mut end = 1;
        for item in items {
            end += item.len() as u8;
            out.push(end);
        }
        out.extend(items.concat());
        out
    };
    let start = [&[1, 0, 4, 1][..], &index(&[b"Compact"])].concat();
    // The charset names glyph 1 `A` (SID 34), and the encoding gives it 65.
    let (charset, encoding) = ([0, 0, 34], [0, 1, 65]);
    let dict = |charset_at: usize| {
        let entry = |at: usize, operator: u8| [28, (at >> 8) as u8, at as u8, operator];
        [
            entry(charset_at, 15),
            entry(charset_at + charset.len(), 16),
            entry(charset_at + charset.len() + encoding.len(), 17),
        ]
        .concat()
    };
    // Empty indexes of the strings and of the global subroutines follow.
    let charset_at = start.len() + index(&[&dict(0)]).len() + 4;
    [
        &start[..],
        &index(&[&dict(charset_at)]),
        &[0; 4],
        &charset,
        &encoding,
        &index(&[notdef, &BOX]),
    ]
    .concat()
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

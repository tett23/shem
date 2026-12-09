//! The system fonts that substitute the fonts that are neither embedded
//! nor bundled (docs/adr/0078). Every test runs the CLI with
//! SHEM_SYSTEM_FONT_DIRS on a directory that it makes, so that no test
//! depends on the fonts of the machine.

mod common;

use std::path::{Path, PathBuf};
use std::process::Command;

use common::golem_fixture;
use shem::image::decode;

const DEPENDS: &str = "output depends on the system fonts of this machine";

/// A new empty directory for a test.
fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("shem-system-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// Runs `shem render --dpi <dpi>` with SHEM_SYSTEM_FONT_DIRS set to
/// `dirs`: the status, stderr, and the files written, by name.
fn render(
    dirs: &str,
    input: &Path,
    out: &Path,
    dpi: &str,
) -> (i32, String, Vec<(String, Vec<u8>)>) {
    let _ = std::fs::remove_dir_all(out);
    let result = Command::new(env!("CARGO_BIN_EXE_shem"))
        .args(["render", "--dpi", dpi])
        .arg(input)
        .arg(out)
        .env("SHEM_SYSTEM_FONT_DIRS", dirs)
        .output()
        .unwrap();
    let mut files: Vec<(String, Vec<u8>)> = std::fs::read_dir(out)
        .map(|entries| {
            entries
                .map(|e| e.unwrap())
                .map(|e| {
                    (
                        e.file_name().to_string_lossy().into_owned(),
                        std::fs::read(e.path()).unwrap(),
                    )
                })
                .collect()
        })
        .unwrap_or_default();
    files.sort();
    (
        result.status.code().unwrap(),
        String::from_utf8(result.stderr).unwrap(),
        files,
    )
}

/// The lines of the warnings that the CLI writes for `input`.
fn warnings(input: &Path, lines: &[String]) -> String {
    lines
        .iter()
        .map(|line| format!("shem: {}: warning: {line}\n", input.display()))
        .collect()
}

/// The name of a path in a warning: the bytes that are not printable
/// ASCII, and `#`, as `#xx`.
fn escaped(text: &str) -> String {
    text.bytes()
        .map(|b| {
            if (0x21..=0x7e).contains(&b) && b != b'#' {
                char::from(b).to_string()
            } else {
                format!("#{b:02X}")
            }
        })
        .collect()
}

fn substituted(font: &Path, index: usize, base: &str) -> String {
    format!(
        "substituted system font {}#{index} for {}",
        escaped(&font.display().to_string()),
        escaped(base)
    )
}

/// Whether a PNG has a pixel that is not white.
fn has_ink(png: &[u8]) -> bool {
    decode(png).unwrap().pixels.iter().any(|&v| v != 255)
}

// The fonts of the tests.

/// What a test font has: its names, its style, the Unicode characters of
/// its box glyph (glyph 1), the codes of its `(1, 0)` cmap, and the names
/// of its glyphs in a `post` of format 2 (else format 3).
#[derive(Clone)]
struct Spec {
    postscript: &'static str,
    family: &'static str,
    weight: u16,
    italic: bool,
    unicode: Vec<u32>,
    mac: Vec<(u8, u8)>,
    /// Whether each glyph from 1 is a box (else empty).
    glyphs: Vec<bool>,
    post_names: Option<Vec<&'static str>>,
}

impl Spec {
    fn new(postscript: &'static str, family: &'static str) -> Spec {
        Spec {
            postscript,
            family,
            weight: 400,
            italic: false,
            unicode: Vec::new(),
            mac: Vec::new(),
            glyphs: vec![true],
            post_names: None,
        }
    }

    fn unicode(mut self, unicode: &[u32]) -> Spec {
        self.unicode = unicode.to_vec();
        self
    }

    fn mac(mut self, mac: &[(u8, u8)]) -> Spec {
        self.mac = mac.to_vec();
        self
    }

    fn weight(mut self, weight: u16) -> Spec {
        self.weight = weight;
        self
    }

    fn glyphs(mut self, glyphs: &[bool]) -> Spec {
        self.glyphs = glyphs.to_vec();
        self
    }

    fn post_names(mut self, names: &[&'static str]) -> Spec {
        self.post_names = Some(names.to_vec());
        self
    }
}

fn be16(v: u16) -> [u8; 2] {
    v.to_be_bytes()
}

fn be32(v: u32) -> [u8; 4] {
    v.to_be_bytes()
}

/// A box from (100, 0) to (900, 700), as a simple glyph.
fn box_glyph() -> Vec<u8> {
    let mut g = Vec::new();
    g.extend(be16(1));
    for v in [100u16, 0, 900, 700] {
        g.extend(be16(v));
    }
    g.extend(be16(3)); // the end point of the contour
    g.extend(be16(0)); // no instructions
    g.extend([1u8; 4]); // on the curve, 16-bit deltas
    for dx in [100i16, 800, 0, -800] {
        g.extend(dx.to_be_bytes());
    }
    for dy in [0i16, 0, 700, 0] {
        g.extend(dy.to_be_bytes());
    }
    g
}

fn name_table(spec: &Spec) -> Vec<u8> {
    let records: Vec<(u16, Vec<u8>)> = [(1, spec.family), (6, spec.postscript)]
        .iter()
        .map(|&(id, text)| (id, text.encode_utf16().flat_map(u16::to_be_bytes).collect()))
        .collect();
    let mut t = Vec::new();
    t.extend(be16(0));
    t.extend(be16(records.len() as u16));
    t.extend(be16(6 + 12 * records.len() as u16));
    let mut strings: Vec<u8> = Vec::new();
    for (id, bytes) in &records {
        for v in [
            3u16,
            1,
            0x409,
            *id,
            bytes.len() as u16,
            strings.len() as u16,
        ] {
            t.extend(be16(v));
        }
        strings.extend(bytes);
    }
    t.extend(strings);
    t
}

fn cmap_table(spec: &Spec) -> Vec<u8> {
    let mut subtables: Vec<(u16, u16, Vec<u8>)> = Vec::new();
    if !spec.unicode.is_empty() {
        let mut codes: Vec<u16> = spec.unicode.iter().map(|&c| c as u16).collect();
        codes.sort_unstable();
        codes.dedup();
        let segments: Vec<(u16, u16, u16)> = codes
            .iter()
            .map(|&c| (c, c, 1u16.wrapping_sub(c)))
            .chain([(0xffff, 0xffff, 1)])
            .collect();
        let n = segments.len() as u16;
        let mut s = Vec::new();
        for v in [4u16, 16 + 8 * n, 0, 2 * n, 2, 0, 0] {
            s.extend(be16(v));
        }
        segments.iter().for_each(|&(_, end, _)| s.extend(be16(end)));
        s.extend(be16(0));
        segments
            .iter()
            .for_each(|&(start, _, _)| s.extend(be16(start)));
        segments
            .iter()
            .for_each(|&(_, _, delta)| s.extend(be16(delta)));
        segments.iter().for_each(|_| s.extend(be16(0)));
        subtables.push((3, 1, s));
    }
    if !spec.mac.is_empty() {
        let mut s = Vec::new();
        for v in [0u16, 262, 0] {
            s.extend(be16(v));
        }
        let mut glyphs = [0u8; 256];
        spec.mac
            .iter()
            .for_each(|&(code, gid)| glyphs[usize::from(code)] = gid);
        s.extend(glyphs);
        subtables.push((1, 0, s));
    }
    let mut t = Vec::new();
    t.extend(be16(0));
    t.extend(be16(subtables.len() as u16));
    let mut offset = 4 + 8 * subtables.len() as u32;
    let mut data: Vec<u8> = Vec::new();
    for (platform, encoding, s) in &subtables {
        t.extend(be16(*platform));
        t.extend(be16(*encoding));
        t.extend(be32(offset));
        offset += s.len() as u32;
        data.extend(s);
    }
    t.extend(data);
    t
}

fn post_table(spec: &Spec, glyphs: usize) -> Vec<u8> {
    let mut t = Vec::new();
    let format = if spec.post_names.is_some() {
        0x0002_0000
    } else {
        0x0003_0000
    };
    t.extend(be32(format));
    t.extend([0; 28]);
    if let Some(names) = &spec.post_names {
        t.extend(be16(glyphs as u16));
        t.extend(be16(0)); // .notdef
        (0..glyphs - 1).for_each(|k| t.extend(be16(258 + k as u16)));
        (0..glyphs - 1).for_each(|k| {
            let name = names.get(k).copied().unwrap_or("x");
            t.push(name.len() as u8);
            t.extend(name.as_bytes());
        });
    }
    t
}

/// The tables of a TrueType font.
fn tables(spec: &Spec) -> Vec<([u8; 4], Vec<u8>)> {
    let glyphs = 1 + spec.glyphs.len();
    let mut glyf = Vec::new();
    let mut loca = vec![0u32];
    for &is_box in &spec.glyphs {
        if is_box {
            glyf.extend(box_glyph());
        }
        while glyf.len() % 4 != 0 {
            glyf.push(0);
        }
        loca.push(glyf.len() as u32);
    }
    loca.insert(0, 0); // glyph 0 is empty
    let mut head = Vec::new();
    head.extend(be32(0x0001_0000));
    head.extend(be32(0x0001_0000));
    head.extend(be32(0));
    head.extend(be32(0x5f0f_3cf5));
    head.extend(be16(0));
    head.extend(be16(1000));
    head.extend([0; 16]);
    for v in [0u16, 0, 1000, 1000, 0, 8, 2, 1, 0] {
        head.extend(be16(v));
    }
    let mut hhea = Vec::new();
    hhea.extend(be32(0x0001_0000));
    hhea.extend([0; 28]);
    hhea.extend(be16(0));
    hhea.extend(be16(glyphs as u16));
    let mut maxp = Vec::new();
    maxp.extend(be32(0x0000_5000));
    maxp.extend(be16(glyphs as u16));
    let hmtx: Vec<u8> = (0..glyphs).flat_map(|_| [0x03, 0xe8, 0, 0]).collect();
    let mut os2 = vec![0u8; 96];
    os2[0..2].copy_from_slice(&be16(4));
    os2[4..6].copy_from_slice(&be16(spec.weight));
    os2[62..64].copy_from_slice(&be16(if spec.italic { 1 } else { 0x40 }));
    vec![
        (*b"OS/2", os2),
        (*b"cmap", cmap_table(spec)),
        (*b"glyf", glyf),
        (*b"head", head),
        (*b"hhea", hhea),
        (*b"hmtx", hmtx),
        (*b"loca", loca.iter().flat_map(|&v| be32(v)).collect()),
        (*b"maxp", maxp),
        (*b"name", name_table(spec)),
        (*b"post", post_table(spec, glyphs)),
    ]
}

/// A TrueType collection of the fonts, or the one font alone.
fn sfnt(specs: &[Spec]) -> Vec<u8> {
    let fonts: Vec<Vec<([u8; 4], Vec<u8>)>> = specs.iter().map(tables).collect();
    let collection = specs.len() > 1;
    let header = if collection { 12 + 4 * specs.len() } else { 0 };
    let directories: Vec<usize> = fonts.iter().map(|t| 12 + 16 * t.len()).collect();
    let mut at = header + directories.iter().sum::<usize>();
    let mut out = Vec::new();
    if collection {
        out.extend(b"ttcf");
        out.extend(be32(0x0001_0000));
        out.extend(be32(specs.len() as u32));
        let mut offset = header;
        for size in &directories {
            out.extend(be32(offset as u32));
            offset += size;
        }
    }
    let mut data = Vec::new();
    for font in &fonts {
        out.extend(be32(0x0001_0000));
        out.extend(be16(font.len() as u16));
        out.extend([0; 6]);
        for (tag, table) in font {
            out.extend(tag);
            out.extend(be32(0));
            out.extend(be32(at as u32));
            out.extend(be32(table.len() as u32));
            let mut padded = table.clone();
            while padded.len() % 4 != 0 {
                padded.push(0);
            }
            at += padded.len();
            data.extend(padded);
        }
    }
    out.extend(data);
    out
}

// The PDFs of the tests.

fn pdf_of_objects(objects: &[String]) -> Vec<u8> {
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

/// A PDF of one page per content, each with the fonts `/F1`, `/F2`, ...
fn pdf(fonts: &[&str], contents: &[&str]) -> Vec<u8> {
    let first_font = 3;
    let first_page = first_font + fonts.len();
    let font_names: String = (0..fonts.len())
        .map(|k| format!("/F{} {} 0 R ", k + 1, first_font + k))
        .collect();
    let kids: String = (0..contents.len())
        .map(|k| format!("{} 0 R ", first_page + 2 * k))
        .collect();
    let mut objects = vec![
        "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
        format!(
            "<< /Type /Pages /Kids [{kids}] /Count {} >>",
            contents.len()
        ),
    ];
    objects.extend(fonts.iter().map(|f| f.to_string()));
    contents.iter().enumerate().for_each(|(k, content)| {
        objects.push(format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 40 40] /Resources << /Font << {font_names}>> >> /Contents {} 0 R >>",
            first_page + 2 * k + 1
        ));
        objects.push(format!(
            "<< /Length {} >>\nstream\n{content}\nendstream",
            content.len()
        ));
    });
    pdf_of_objects(&objects)
}

const SYMBOL: &str = "<< /Type /Font /Subtype /Type1 /BaseFont /Symbol /FirstChar 65 /LastChar 65 /Widths [1000] /FontDescriptor << /Type /FontDescriptor /FontName /Symbol /Flags 4 >> >>";
const SHOW_A: &str = "BT /F1 30 Tf 5 5 Td (A) Tj ET";
/// U+0BA4 TAMIL LETTER TA.
const TA: u32 = 0x0ba4;

fn tamil(base_font: &str) -> String {
    format!(
        "<< /Type /Font /Subtype /Type1 /BaseFont /{base_font} /Encoding << /Differences [65 /uni0BA4] >> >>"
    )
}

fn write(dir: &Path, name: &str, data: &[u8]) -> PathBuf {
    let path = dir.join(name);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).unwrap();
    }
    std::fs::write(&path, data).unwrap();
    path
}

fn symbol_font() -> Vec<u8> {
    sfnt(&[Spec::new("Symbol", "Symbol").mac(&[(0x41, 1)])])
}

// I1, I2

#[test]
fn adr0078_i1_i2_the_goldens_and_the_bundled_substitutes_do_not_use_the_system_fonts() {
    let dir = scratch("goldens");
    let empty = dir.join("empty");
    std::fs::create_dir_all(&empty).unwrap();
    let named = dir.join("named");
    let ascii: Vec<u32> = (0x20..0x7f).collect();
    write(
        &named,
        "Helvetica.ttf",
        &sfnt(&[Spec::new("Helvetica", "Helvetica").unicode(&ascii)]),
    );
    for dirs in ["", empty.to_str().unwrap(), named.to_str().unwrap()] {
        for (name, pages) in [("sample", 3), ("truetype", 2)] {
            let out = dir.join("out");
            let (code, err, files) = render(dirs, Path::new(&golem_fixture(name)), &out, "100");
            assert_eq!((code, err.as_str()), (0, ""), "{name} with {dirs:?}");
            assert_eq!(files.len(), pages);
            files.iter().enumerate().for_each(|(k, (_, png))| {
                let golden = std::fs::read(format!(
                    "{}/tests/golden/{name}-{}.png",
                    env!("CARGO_MANIFEST_DIR"),
                    k + 1
                ))
                .unwrap();
                assert!(*png == golden, "{name}-{} with {dirs:?}", k + 1);
            });
        }
    }
    // Helvetica is drawn with Liberation Sans, whatever the directory.
    let input = write(
        &dir,
        "helvetica.pdf",
        &pdf(
            &["<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>"],
            &[SHOW_A],
        ),
    );
    let runs: Vec<_> = ["", named.to_str().unwrap()]
        .iter()
        .map(|dirs| render(dirs, &input, &dir.join("out"), "72"))
        .collect();
    assert_eq!(runs[0], runs[1]);
    assert_eq!(
        runs[0].1,
        warnings(
            &input,
            &["substituted LiberationSans-Regular.ttf for Helvetica".to_string()]
        )
    );
}

#[test]
fn adr0078_i2_symbol_without_system_fonts_is_not_embedded() {
    let dir = scratch("no-symbol");
    let input = write(&dir, "symbol.pdf", &pdf(&[SYMBOL], &[SHOW_A]));
    let (code, err, files) = render("", &input, &dir.join("out"), "72");
    assert_eq!(code, 1);
    assert!(err.contains("font program not embedded"), "{err}");
    assert!(files.is_empty());
}

// I3, I4

#[test]
fn adr0078_i4_symbol_is_drawn_with_the_mac_cmap_of_the_font_named_symbol() {
    let dir = scratch("symbol");
    let fonts = dir.join("fonts");
    let font = write(&fonts, "Symbol.ttf", &symbol_font());
    let input = write(&dir, "symbol.pdf", &pdf(&[SYMBOL], &[SHOW_A]));
    let (code, err, files) = render(fonts.to_str().unwrap(), &input, &dir.join("out"), "72");
    assert_eq!(code, 0, "{err}");
    assert_eq!(
        err,
        warnings(
            &input,
            &[substituted(&font, 0, "Symbol"), DEPENDS.to_string()]
        )
    );
    assert!(has_ink(&files[0].1));
}

#[test]
fn adr0078_i4_symbol_with_differences_takes_the_glyph_by_its_post_name() {
    let dir = scratch("symbol-post");
    let symbol = "<< /Type /Font /Subtype /Type1 /BaseFont /Symbol /FirstChar 65 /LastChar 65 /Widths [1000] /Encoding << /Differences [65 /alpha] >> /FontDescriptor << /Type /FontDescriptor /FontName /Symbol /Flags 4 >> >>";
    let input = write(&dir, "symbol.pdf", &pdf(&[symbol], &[SHOW_A]));
    // Glyph 1, of the (1, 0) cmap, is empty; glyph 2, alpha, is a box.
    let spec = Spec::new("Symbol", "Symbol")
        .mac(&[(0x41, 1)])
        .glyphs(&[false, true]);
    for (name, spec, ink) in [
        ("format-2", spec.clone().post_names(&["A", "alpha"]), true),
        ("format-3", spec, false),
    ] {
        let fonts = dir.join(name);
        let font = write(&fonts, "Symbol.ttf", &sfnt(&[spec]));
        let (code, err, files) = render(fonts.to_str().unwrap(), &input, &dir.join("out"), "72");
        assert_eq!(code, 0, "{name}: {err}");
        assert_eq!(
            err,
            warnings(
                &input,
                &[substituted(&font, 0, "Symbol"), DEPENDS.to_string()]
            ),
            "{name}"
        );
        assert_eq!(has_ink(&files[0].1), ink, "{name}");
    }
}

#[test]
fn adr0078_i3_i4_tamil_takes_the_first_font_in_the_index_order() {
    let dir = scratch("tamil");
    let fonts = dir.join("fonts");
    let first = write(
        &fonts,
        "a/Tamil.ttf",
        &sfnt(&[Spec::new("TamilA", "Tamil A").unicode(&[TA])]),
    );
    write(
        &fonts,
        "b.ttf",
        &sfnt(&[Spec::new("TamilB", "Tamil B").unicode(&[TA])]),
    );
    write(
        &fonts,
        "c.ttf",
        &sfnt(&[Spec::new("Latin", "Latin").unicode(&[0x41])]),
    );
    let input = write(&dir, "tamil.pdf", &pdf(&[&tamil("Helvetica")], &[SHOW_A]));
    let runs: Vec<_> = ["out-1", "out-2"]
        .iter()
        .map(|out| render(fonts.to_str().unwrap(), &input, &dir.join(out), "72"))
        .collect();
    assert_eq!(runs[0], runs[1]);
    let (code, err, files) = &runs[0];
    assert_eq!(*code, 0, "{err}");
    assert_eq!(
        *err,
        warnings(
            &input,
            &[
                "substituted LiberationSans-Regular.ttf for Helvetica".to_string(),
                substituted(&first, 0, "Helvetica"),
                DEPENDS.to_string()
            ]
        )
    );
    assert!(has_ink(&files[0].1));
}

#[test]
fn adr0078_i4_without_a_name_the_weight_nearest_to_bold_is_taken() {
    let dir = scratch("bold");
    let fonts = dir.join("fonts");
    write(
        &fonts,
        "a.ttf",
        &sfnt(&[Spec::new("Alpha-Regular", "Alpha").unicode(&[TA])]),
    );
    let bold = write(
        &fonts,
        "b.ttf",
        &sfnt(&[Spec::new("Alpha-Bold", "Alpha").unicode(&[TA]).weight(700)]),
    );
    let input = write(
        &dir,
        "bold.pdf",
        &pdf(&[&tamil("Helvetica-Bold")], &[SHOW_A]),
    );
    let (code, err, _) = render(fonts.to_str().unwrap(), &input, &dir.join("out"), "72");
    assert_eq!(code, 0, "{err}");
    assert!(
        err.contains(&substituted(&bold, 0, "Helvetica-Bold")),
        "{err}"
    );
}

#[test]
fn adr0078_i4_the_family_name_matches_the_name_before_the_hyphen() {
    let dir = scratch("family");
    let fonts = dir.join("fonts");
    write(
        &fonts,
        "a.ttf",
        &sfnt(&[Spec::new("Zed-Regular", "Zed").unicode(&[TA])]),
    );
    let foo = write(
        &fonts,
        "b.ttf",
        &sfnt(&[Spec::new("Foo-Regular", "Foo").unicode(&[TA])]),
    );
    let font = "<< /Type /Font /Subtype /TrueType /BaseFont /Foo-Bold /FirstChar 65 /LastChar 65 /Widths [1000] /Encoding << /Differences [65 /uni0BA4] >> /FontDescriptor 4 0 R >>";
    let descriptor = "<< /Type /FontDescriptor /FontName /Foo-Bold /Flags 32 >>";
    let input = write(&dir, "family.pdf", &pdf(&[font, descriptor], &[SHOW_A]));
    let (code, err, _) = render(fonts.to_str().unwrap(), &input, &dir.join("out"), "72");
    assert_eq!(code, 0, "{err}");
    assert!(err.contains(&substituted(&foo, 0, "Foo-Bold")), "{err}");
}

// I5

#[test]
fn adr0078_i5_the_dependence_is_written_once_and_each_font_once() {
    let dir = scratch("warnings");
    let fonts = dir.join("fonts");
    let symbol = write(&fonts, "a.ttf", &symbol_font());
    let ta = write(
        &fonts,
        "b.ttf",
        &sfnt(&[Spec::new("Tamil", "Tamil").unicode(&[TA])]),
    );
    let show = "BT /F1 30 Tf 5 5 Td (A) Tj /F2 30 Tf (AA) Tj ET";
    let input = write(
        &dir,
        "two.pdf",
        &pdf(&[SYMBOL, &tamil("Helvetica")], &[show, show]),
    );
    let (code, err, files) = render(fonts.to_str().unwrap(), &input, &dir.join("out"), "72");
    assert_eq!(code, 0, "{err}");
    assert_eq!(files.len(), 2);
    assert_eq!(
        err,
        warnings(
            &input,
            &[
                substituted(&symbol, 0, "Symbol"),
                DEPENDS.to_string(),
                "substituted LiberationSans-Regular.ttf for Helvetica".to_string(),
                substituted(&ta, 0, "Helvetica"),
            ]
        )
    );
}

#[test]
fn adr0078_i5_a_font_of_a_collection_is_named_by_its_number() {
    let dir = scratch("collection");
    let fonts = dir.join("fonts");
    let collection = write(
        &fonts,
        "Fonts.ttc",
        &sfnt(&[
            Spec::new("Zero", "Zero"),
            Spec::new("One", "One"),
            Spec::new("Symbol", "Symbol").mac(&[(0x41, 1)]),
        ]),
    );
    let input = write(&dir, "symbol.pdf", &pdf(&[SYMBOL], &[SHOW_A]));
    let (code, err, files) = render(fonts.to_str().unwrap(), &input, &dir.join("out"), "72");
    assert_eq!(code, 0, "{err}");
    assert_eq!(
        err,
        warnings(
            &input,
            &[substituted(&collection, 2, "Symbol"), DEPENDS.to_string()]
        )
    );
    assert!(has_ink(&files[0].1));
}

// I6

/// Whether `shem` draws the Symbol PDF with the fonts of `fonts`.
fn draws_symbol(dir: &Path, fonts: &Path) -> bool {
    let input = write(dir, "symbol.pdf", &pdf(&[SYMBOL], &[SHOW_A]));
    let (code, err, _) = render(fonts.to_str().unwrap(), &input, &dir.join("out"), "72");
    assert!(
        code == 0 || err.contains("font program not embedded"),
        "{err}"
    );
    code == 0
}

#[test]
fn adr0078_i6_files_deeper_than_8_are_not_read() {
    let dir = scratch("depth");
    let path = |depth: usize| -> PathBuf {
        (1..depth)
            .map(|k| format!("d{k}"))
            .chain(["Symbol.ttf".to_string()])
            .collect()
    };
    let eight = dir.join("eight");
    write(&eight, path(8).to_str().unwrap(), &symbol_font());
    assert!(draws_symbol(&dir, &eight));
    let nine = dir.join("nine");
    write(&nine, path(9).to_str().unwrap(), &symbol_font());
    assert!(!draws_symbol(&dir, &nine));
}

#[test]
fn adr0078_i6_only_the_first_20000_font_files_are_read() {
    let dir = scratch("count");
    for (name, before, drawn) in [("first", 19_999, true), ("past", 20_000, false)] {
        let fonts = dir.join(name);
        std::fs::create_dir_all(&fonts).unwrap();
        (0..before).for_each(|k| {
            std::fs::File::create(fonts.join(format!("a{k:05}.ttf"))).unwrap();
        });
        // A file of another extension is not counted.
        std::fs::File::create(fonts.join("a.txt")).unwrap();
        write(&fonts, "b.ttf", &symbol_font());
        assert_eq!(draws_symbol(&dir, &fonts), drawn, "{name}");
    }
}

#[test]
fn adr0078_i6_files_larger_than_256_mib_are_not_read() {
    let dir = scratch("size");
    for (name, size, drawn) in [("exact", 256 << 20, true), ("over", (256 << 20) + 1, false)] {
        let fonts = dir.join(name);
        let font = write(&fonts, "Symbol.ttf", &symbol_font());
        // A sparse file: the font, then zeros.
        std::fs::OpenOptions::new()
            .write(true)
            .open(&font)
            .unwrap()
            .set_len(size)
            .unwrap();
        assert_eq!(draws_symbol(&dir, &fonts), drawn, "{name}");
    }
}

// I7

#[test]
fn adr0078_i7_the_wasm_module_does_not_use_the_system_fonts() {
    let data = pdf(&[SYMBOL], &[SHOW_A]);
    let mut module = shem::wasm::Module::new();
    let ptr = module.alloc(data.len());
    module.input_mut(ptr).unwrap().copy_from_slice(&data);
    let doc = module.open(ptr, data.len(), 72);
    assert_ne!(doc, 0, "{}", module.error());
    assert_eq!(module.render(doc, 0), 0);
    assert!(
        module.error().contains("font program not embedded"),
        "{}",
        module.error()
    );
}

// docs/adr/0080: the names are compared without their spaces.

/// `ZapfDingbats` without a font descriptor, as the PDFs that do not embed
/// it.
const ZAPF: &str = "<< /Type /Font /Subtype /Type1 /BaseFont /ZapfDingbats /FirstChar 65 /LastChar 65 /Widths [1000] >>";

/// A font of the names that draws `A` by its `(1, 0)` cmap.
fn zapf_spec(postscript: &'static str, family: &'static str) -> Spec {
    Spec::new(postscript, family).mac(&[(0x41, 1)])
}

/// Renders the `ZapfDingbats` PDF with the fonts of `fonts`.
fn render_zapf(dir: &Path, fonts: &Path) -> (PathBuf, i32, String) {
    let input = write(dir, "zapf.pdf", &pdf(&[ZAPF], &[SHOW_A]));
    let (code, err, _) = render(fonts.to_str().unwrap(), &input, &dir.join("out"), "72");
    (input, code, err)
}

/// Asserts that the `ZapfDingbats` PDF is drawn with `font` alone.
fn assert_zapf_with(dir: &Path, fonts: &Path, font: &Path) {
    let (input, code, err) = render_zapf(dir, fonts);
    assert_eq!(code, 0, "{err}");
    assert_eq!(
        err,
        warnings(
            &input,
            &[substituted(font, 0, "ZapfDingbats"), DEPENDS.to_string()]
        )
    );
}

/// Asserts that no font is chosen for the `ZapfDingbats` PDF: the error
/// of docs/adr/0078 without a font descriptor.
fn assert_zapf_without(dir: &Path, fonts: &Path) {
    let (_, code, err) = render_zapf(dir, fonts);
    assert_eq!(code, 1, "{err}");
    assert!(
        err.contains("a simple Type 1 font without a FontDescriptor"),
        "{err}"
    );
    assert!(!err.contains("substituted system font"), "{err}");
}

/// A simple font of `base_font` that is not embedded, with a font
/// descriptor, whose `A` is U+0BA4: the font and its descriptor, as the
/// objects 3 and 4.
fn tamil_described(base_font: &str) -> [String; 2] {
    [
        format!(
            "<< /Type /Font /Subtype /Type1 /BaseFont /{base_font} /FirstChar 65 /LastChar 65 /Widths [1000] /Encoding << /Differences [65 /uni0BA4] >> /FontDescriptor 4 0 R >>"
        ),
        format!("<< /Type /FontDescriptor /FontName /{base_font} /Flags 32 >>"),
    ]
}

/// Renders the Tamil PDF of `base_font` with the fonts of `fonts`: the
/// status and stderr.
fn render_tamil(dir: &Path, fonts: &Path, base_font: &str) -> (i32, String) {
    let [font, descriptor] = tamil_described(base_font);
    let input = write(dir, "tamil.pdf", &pdf(&[&font, &descriptor], &[SHOW_A]));
    let (code, err, _) = render(fonts.to_str().unwrap(), &input, &dir.join("out"), "72");
    (code, err)
}

// I1

#[test]
fn adr0080_i1_a_postscript_name_with_a_space_matches_first() {
    let dir = scratch("0080-postscript-first");
    let fonts = dir.join("fonts");
    write(
        &fonts,
        "a.ttf",
        &sfnt(&[zapf_spec("Other-Regular", "ZapfDingbats")]),
    );
    let a = write(
        &fonts,
        "b.ttf",
        &sfnt(&[zapf_spec("Zapf Dingbats", "Other")]),
    );
    assert_zapf_with(&dir, &fonts, &a);
}

#[test]
fn adr0080_i1_the_weight_decides_among_names_that_differ_by_spaces() {
    let dir = scratch("0080-postscript-weight");
    let fonts = dir.join("fonts");
    let regular = write(
        &fonts,
        "a.ttf",
        &sfnt(&[zapf_spec("Zapf Dingbats", "Zapf")]),
    );
    write(
        &fonts,
        "b.ttf",
        &sfnt(&[zapf_spec("ZapfDingbats", "Zapf").weight(700)]),
    );
    assert_zapf_with(&dir, &fonts, &regular);
}

#[test]
fn adr0080_i1_a_base_font_with_a_space_matches_the_postscript_name() {
    let dir = scratch("0080-base-space");
    let fonts = dir.join("fonts");
    write(
        &fonts,
        "a.ttf",
        &sfnt(&[Spec::new("Decoy", "Decoy").unicode(&[TA])]),
    );
    let foo = write(
        &fonts,
        "b.ttf",
        &sfnt(&[Spec::new("FooBar", "Baz").unicode(&[TA])]),
    );
    let (code, err) = render_tamil(&dir, &fonts, "Foo#20Bar");
    assert_eq!(code, 0, "{err}");
    assert!(err.contains(&substituted(&foo, 0, "Foo Bar")), "{err}");
    assert!(!err.contains("a.ttf"), "{err}");
}

// I2

#[test]
fn adr0080_i2_the_family_name_matches_without_its_space() {
    let dir = scratch("0080-family-space");
    let fonts = dir.join("fonts");
    let font = write(
        &fonts,
        "ZapfDingbats.ttf",
        &sfnt(&[zapf_spec("ZapfDingbatsITC", "Zapf Dingbats")]),
    );
    assert_zapf_with(&dir, &fonts, &font);
}

#[test]
fn adr0080_i2_the_family_name_matches_without_its_two_spaces() {
    let dir = scratch("0080-family-spaces");
    let fonts = dir.join("fonts");
    let font = write(
        &fonts,
        "ZapfDingbats.ttf",
        &sfnt(&[zapf_spec("ZapfDingbatsITC", "Zapf  Dingbats")]),
    );
    assert_zapf_with(&dir, &fonts, &font);
}

#[test]
fn adr0080_i2_a_hyphen_is_not_removed() {
    let dir = scratch("0080-family-hyphen");
    let fonts = dir.join("fonts");
    write(
        &fonts,
        "ZapfDingbats.ttf",
        &sfnt(&[zapf_spec("ZapfDingbatsITC", "Zapf-Dingbats")]),
    );
    assert_zapf_without(&dir, &fonts);
}

#[test]
fn adr0080_i2_a_tab_is_not_removed() {
    let dir = scratch("0080-family-tab");
    let fonts = dir.join("fonts");
    write(
        &fonts,
        "ZapfDingbats.ttf",
        &sfnt(&[zapf_spec("ZapfDingbatsITC", "Zapf\tDingbats")]),
    );
    assert_zapf_without(&dir, &fonts);
}

#[test]
fn adr0080_i2_a_family_name_with_a_space_takes_the_weight_of_the_style() {
    let dir = scratch("0080-family-weight");
    let fonts = dir.join("fonts");
    write(
        &fonts,
        "a.ttf",
        &sfnt(&[Spec::new("Decoy-Bold", "Decoy").unicode(&[TA]).weight(700)]),
    );
    write(
        &fonts,
        "b.ttf",
        &sfnt(&[Spec::new("Foo-Regular", "Foo Bar").unicode(&[TA])]),
    );
    let bold = write(
        &fonts,
        "c.ttf",
        &sfnt(&[Spec::new("Foo-Bold", "Foo Bar").unicode(&[TA]).weight(700)]),
    );
    let (code, err) = render_tamil(&dir, &fonts, "FooBar,Bold");
    assert_eq!(code, 0, "{err}");
    assert!(err.contains(&substituted(&bold, 0, "FooBar,Bold")), "{err}");
    assert!(!err.contains("a.ttf"), "{err}");
}

// I3

#[test]
fn adr0080_i3_a_name_of_spaces_only_matches_nothing() {
    let dir = scratch("0080-space-name");
    let fonts = dir.join("fonts");
    let a = write(
        &fonts,
        "a.ttf",
        &sfnt(&[Spec::new("Space", " ").unicode(&[TA])]),
    );
    write(
        &fonts,
        "b.ttf",
        &sfnt(&[Spec::new("Other", "Other").unicode(&[TA])]),
    );
    let (code, err) = render_tamil(&dir, &fonts, "#20");
    assert_eq!(code, 0, "{err}");
    assert!(err.contains(&substituted(&a, 0, " ")), "{err}");
}

#[test]
fn adr0080_i3_a_family_of_spaces_only_matches_nothing() {
    let dir = scratch("0080-space-family");
    let fonts = dir.join("fonts");
    let b = write(
        &fonts,
        "a.ttf",
        &sfnt(&[Spec::new("Other", "Other").unicode(&[TA])]),
    );
    write(
        &fonts,
        "b.ttf",
        &sfnt(&[Spec::new("Space", " ").unicode(&[TA])]),
    );
    let (code, err) = render_tamil(&dir, &fonts, "#20-Bold");
    assert_eq!(code, 0, "{err}");
    assert!(err.contains(&substituted(&b, 0, " -Bold")), "{err}");
}

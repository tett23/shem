//! `shem separate`: the plates of the pages as grayscale PNGs (docs/adr/0137).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;

use shem::pdf::Document;
use shem::render::{Planar, Session};

use crate::cli::{pdf_of_byte_objects, pdf_of_objects, scratch, shem, type1, without_startxref};
use crate::icc_profile::fixture_profile;
use crate::json;

const HELP: &str = "\
usage: shem separate [--dpi <N>] [--pages <range>] [--jobs <N>] [--box media|crop|bleed|trim|art] [--output-icc <FILE>] [--depth 8|16] [--password <password>] [--profile [text|json]] [--profile-detail] <input.pdf> <output directory>

Write each process and spot plate of the selected pages as a grayscale PNG.
Darker pixels carry more ink.

  <input.pdf>         PDF to separate
  <output directory>  new directory to publish page-NNNN/<kind>-<name>.png into
  --dpi <N>           resolution, 1 to 1200 (default 150)
  --pages <range>     pages such as 3, 2-5 or 1,3,5-7 (default all)
  --jobs <N>          pages separated at once, 1 to 1024 (default available cores)
  --box <BOX>         media, crop, bleed, trim or art (default media)
  --output-icc <FILE> CMYK output ICC profile (default the PDF/X output intent)
  --depth 8|16        bits per sample (default 8)
  --password <password>   password of an encrypted PDF (default SHEM_PASSWORD)
  --profile [text|json]   print phase timings to stderr (default SHEM_PROFILE)
  --profile-detail        enable fine-grained timers with --profile
  -h, --help          print this help
";

const PROCESS: [&str; 4] = [
    "process-black.png",
    "process-cyan.png",
    "process-magenta.png",
    "process-yellow.png",
];

/// Pages of 10 by 4 points. The spots, given as decoded names, are the color
/// spaces /S0, /S1 and so on of every page.
fn pdf(pages: &[&str], spots: &[&[u8]]) -> Vec<u8> {
    let kids: String = (0..pages.len())
        .map(|i| format!("{} 0 R ", 4 + 2 * i))
        .collect();
    let spaces: String = spots
        .iter()
        .enumerate()
        .map(|(i, name)| {
            let name: String = name.iter().map(|b| format!("#{b:02x}")).collect();
            format!(
                "/S{i} [/Separation /{name} /DeviceCMYK << /FunctionType 2 /Domain [0 1] \
                 /C0 [0 0 0 0] /C1 [0 1 0 0] /N 1 >>] "
            )
        })
        .collect();
    let mut objects = vec![
        "<< /Type /Catalog /Pages 2 0 R >>".to_owned(),
        format!(
            "<< /Type /Pages /Kids [{kids}] /Count {} /MediaBox [0 0 10 4] /Resources 3 0 R >>",
            pages.len()
        ),
        format!(
            "<< /ColorSpace << {spaces} >> /Pattern << /P0 << /PatternType 2 /Shading \
             << /ShadingType 2 /ColorSpace /DeviceCMYK /Coords [0 0 10 0] /Function \
             << /FunctionType 2 /Domain [0 1] /C0 [0 0 0 0] /C1 [0 1 0 0] /N 1 >> >> >> >> >>"
        ),
    ];
    for (i, content) in pages.iter().enumerate() {
        objects.push(format!(
            "<< /Type /Page /Parent 2 0 R /Contents {} 0 R >>",
            5 + 2 * i
        ));
        objects.push(format!(
            "<< /Length {} >>\nstream\n{content}\nendstream",
            content.len()
        ));
    }
    pdf_of_objects(&objects)
}

/// A directory with the input and the profile of a test.
struct Case {
    dir: PathBuf,
    data: Vec<u8>,
}

impl Case {
    fn new(name: &str, data: Vec<u8>) -> Self {
        let dir = scratch(&format!("separate-{name}"));
        std::fs::write(dir.join("in.pdf"), &data).unwrap();
        std::fs::write(dir.join("cmyk.icc"), fixture_profile()).unwrap();
        Self { dir, data }
    }

    fn path(&self, name: &str) -> String {
        self.dir.join(name).to_str().unwrap().to_owned()
    }

    /// Runs `separate` at 72 dpi with the profile, and returns the status
    /// and the standard error.
    fn run(&self, options: &[&str], output: &str) -> (i32, String) {
        let (icc, input, output) = (
            self.path("cmyk.icc"),
            self.path("in.pdf"),
            self.path(output),
        );
        let mut args = vec!["separate", "--dpi", "72", "--output-icc", &icc];
        args.extend(options);
        args.extend([input.as_str(), &output]);
        let (code, stdout, stderr) = shem(&args);
        assert_eq!(stdout, "", "{args:?}");
        (code, stderr)
    }

    fn publish(&self, options: &[&str], output: &str) -> BTreeMap<String, Vec<u8>> {
        assert_eq!(self.run(options, output), (0, String::new()));
        tree(&self.dir.join(output))
    }

    fn planar(&self, page: usize) -> Planar {
        let doc = Document::parse(&self.data).unwrap();
        let session = Session::new(&doc, 72).unwrap();
        session
            .render_separations(page, Some(&fixture_profile()))
            .unwrap()
            .0
    }

    /// Nothing is left in the directory but the input and the profile.
    fn assert_nothing_published(&self) {
        let names: Vec<String> = tree(&self.dir).into_keys().collect();
        assert_eq!(names, ["cmyk.icc", "in.pdf"]);
        assert_eq!(std::fs::read_dir(&self.dir).unwrap().count(), 2);
    }
}

/// The bytes of every file below a directory, by relative path.
fn tree(dir: &Path) -> BTreeMap<String, Vec<u8>> {
    std::fs::read_dir(dir)
        .unwrap()
        .map(Result::unwrap)
        .flat_map(|entry| {
            let name = entry.file_name().into_string().unwrap();
            if entry.path().is_dir() {
                tree(&entry.path())
                    .into_iter()
                    .map(|(below, data)| (format!("{name}/{below}"), data))
                    .collect::<Vec<_>>()
            } else {
                vec![(name, std::fs::read(entry.path()).unwrap())]
            }
        })
        .collect()
}

fn names_of(files: &BTreeMap<String, Vec<u8>>, page: &str) -> Vec<String> {
    files
        .keys()
        .filter_map(|path| path.strip_prefix(page)?.strip_prefix('/'))
        .map(str::to_owned)
        .collect()
}

/// The chunks of a PNG: the types and the data.
fn chunks(png: &[u8]) -> Vec<(&[u8], &[u8])> {
    let mut rest = png.strip_prefix(b"\x89PNG\r\n\x1a\n").expect("signature");
    let mut chunks = Vec::new();
    while !rest.is_empty() {
        let length = u32::from_be_bytes(rest[..4].try_into().unwrap()) as usize;
        let (kind, data) = (&rest[4..8], &rest[8..8 + length]);
        let crc = u32::from_be_bytes(rest[8 + length..12 + length].try_into().unwrap());
        assert_eq!(crc, shem::png::crc32(&rest[4..8 + length]));
        chunks.push((kind, data));
        rest = &rest[12 + length..];
    }
    chunks
}

struct Gray {
    width: usize,
    height: usize,
    samples: Vec<u16>,
}

/// Decodes a grayscale PNG of 8 or 16 bits without interlacing.
fn decode(png: &[u8]) -> Gray {
    let chunks = chunks(png);
    let ihdr = chunks[0].1;
    let number = |at: usize| u32::from_be_bytes(ihdr[at..at + 4].try_into().unwrap()) as usize;
    let (width, height) = (number(0), number(4));
    let bpp = usize::from(ihdr[8]) / 8;
    let stride = width * bpp;
    let raw = shem::flate::inflate_zlib(chunks[1].1, 1 << 24).unwrap();
    assert_eq!(raw.len(), (stride + 1) * height);
    let mut above = vec![0u8; stride];
    let mut samples = Vec::new();
    for line in raw.chunks_exact(stride + 1) {
        let mut row = line[1..].to_vec();
        for x in 0..stride {
            let left = if x >= bpp { row[x - bpp] } else { 0 };
            let predicted = match line[0] {
                0 => 0,
                1 => left,
                2 => above[x],
                3 => ((u16::from(left) + u16::from(above[x])) / 2) as u8,
                kind => panic!("filter {kind}"),
            };
            row[x] = row[x].wrapping_add(predicted);
        }
        samples.extend(row.chunks_exact(bpp).map(|sample| match *sample {
            [high, low] => u16::from_be_bytes([high, low]),
            _ => u16::from(sample[0]),
        }));
        above = row;
    }
    Gray {
        width,
        height,
        samples,
    }
}

const TWO_PAGES: [&str; 2] = [
    "1 0 0 0 k 0 0 5 4 re f 0 .3 .7 0 k 5 1 3.5 2 re f",
    "0 0 0 .4 k 1 1 8 2 re f /S0 cs .6 scn 2 0 3 4 re f",
];

#[test]
fn adr0137_i1_jobs_do_not_change_output() {
    let case = Case::new("i1", pdf(&TWO_PAGES, &[b"DIC 156"]));
    let one = case.publish(&["--jobs", "1"], "one");
    let eight = case.publish(&["--jobs", "8"], "eight");
    assert_eq!(one.len(), 9);
    assert_eq!(one, eight);
}

/// The name of a case, its pages, its spot, and the spot files of each page.
type PlateCase<'a> = (&'a str, &'a [&'a str], &'a [u8], &'a [&'a [&'a str]]);

#[test]
fn adr0137_i2_plates_follow_page_planar() {
    let plain = "1 0 0 0 k 0 0 5 4 re f";
    let spot = "/S0 cs 1 scn 0 0 5 4 re f";
    let cases: [PlateCase; 4] = [
        ("none", &[plain], b"gold", &[&[]]),
        ("one", &[spot], b"gold", &[&["spot-gold.png"]]),
        (
            "second",
            &[plain, spot],
            b"gold",
            &[&[], &["spot-gold.png"]],
        ),
        ("c", &[spot], b"C", &[&["spot-%43.png"]]),
    ];
    for (name, pages, plate, spots) in cases {
        let case = Case::new(&format!("i2-{name}"), pdf(pages, &[plate]));
        let files = case.publish(&[], "out");
        for (i, spots) in spots.iter().enumerate() {
            let expected: Vec<&str> = PROCESS.iter().chain(*spots).copied().collect();
            let names = names_of(&files, &format!("page-{:04}", i + 1));
            assert_eq!(names, expected, "{name}: page {}", i + 1);
            assert_eq!(names.len(), case.planar(i).planes.len());
        }
        assert_eq!(
            files.len(),
            4 * pages.len() + 1 - usize::from(name == "none")
        );
    }
}

#[test]
fn adr0137_i3_spot_names_become_distinct_files() {
    let names: [&[u8]; 8] = [b"Gold", b"gold", b"", b".", b"..", b"%", b"\x80", b"a/b _-"];
    let content: String = (0..names.len())
        .map(|i| format!("/S{i} cs 1 scn {i} 0 1 4 re f "))
        .collect();
    let case = Case::new("i3", pdf(&[&content], &names));
    let files = case.publish(&["--pages", "1"], "out");
    let expected = [
        "spot-%25.png",
        "spot-%2E%2E.png",
        "spot-%2E.png",
        "spot-%47old.png",
        "spot-%80.png",
        "spot-.png",
        "spot-a%2Fb%20_-.png",
        "spot-gold.png",
    ];
    assert_eq!(names_of(&files, "page-0001")[4..], expected);
    // Each file is the plate of its name: spot i inks only column i.
    for (i, file) in [(0, "spot-%47old.png"), (1, "spot-gold.png")] {
        let image = decode(&files[&format!("page-0001/{file}")]);
        let row: Vec<u16> = (0..10).map(|x| if x == i { 0 } else { 255 }).collect();
        assert_eq!(image.samples[..10], row, "{file}");
    }
}

#[test]
fn adr0137_i6_i7_file_name_length_limit() {
    let spot = "/S0 cs 1 scn 0 0 5 4 re f";
    // "spot-" and ".png" take 9 of the 255 bytes; an escaped byte takes 3.
    for (i, name) in [vec![b'a'; 246], vec![b'A'; 82]].into_iter().enumerate() {
        let case = Case::new(&format!("i7-{i}-255"), pdf(&[spot], &[&name]));
        let files = case.publish(&[], "out");
        let names = names_of(&files, "page-0001");
        assert_eq!(names.iter().map(String::len).max(), Some(255));

        let longer = [name.as_slice(), b"a"].concat();
        let case = Case::new(
            &format!("i7-{i}-256"),
            pdf(&["1 0 0 0 k 0 0 5 4 re f", spot], &[&longer]),
        );
        let (code, stderr) = case.run(&["--jobs", "1"], "out");
        assert_eq!(code, 1, "{stderr}");
        let place = format!("shem: {}: page 2: ", case.path("in.pdf"));
        assert!(stderr.starts_with(&place), "{stderr}");
        assert_eq!(stderr.lines().count(), 1, "{stderr}");
        case.assert_nothing_published();
    }
}

#[test]
fn adr0137_i4_pixels_invert_ink() {
    let case = Case::new("i4", pdf(&TWO_PAGES, &[b"varnish"]));
    let (eight, sixteen) = (
        case.publish(&[], "eight"),
        case.publish(&["--depth", "16"], "sixteen"),
    );
    assert_eq!(eight, case.publish(&["--depth", "8"], "again"));
    let cyan = decode(&eight["page-0001/process-cyan.png"]);
    assert_eq!((cyan.width, cyan.height), (10, 4));
    assert_eq!(cyan.samples[..10], [0, 0, 0, 0, 0, 255, 255, 255, 255, 255]);
    let cyan = decode(&sixteen["page-0001/process-cyan.png"]);
    assert_eq!(cyan.samples[..5], [0; 5]);
    assert_eq!(cyan.samples[5..10], [65535; 5]);

    let files = [
        "process-cyan",
        "process-magenta",
        "process-yellow",
        "process-black",
        "spot-varnish",
    ];
    for page in 0..2 {
        let planar = case.planar(page);
        for (plane, file) in planar.planes.iter().zip(files) {
            let path = format!("page-{:04}/{file}.png", page + 1);
            for (files, depth) in [(&eight, 8), (&sixteen, 16)] {
                let image = decode(&files[&path]);
                assert_eq!((image.width, image.height), (planar.width, planar.height));
                let expected: Vec<u16> = plane
                    .samples
                    .iter()
                    .map(|&c| match depth {
                        8 => 255 - ((u32::from(c) + 128) / 257) as u16,
                        _ => 65535 - c,
                    })
                    .collect();
                assert_eq!(image.samples, expected, "{path} at {depth} bits");
            }
        }
    }
}

#[test]
fn adr0137_i5_png_chunks() {
    let case = Case::new("i5", pdf(&TWO_PAGES, &[b"varnish"]));
    for depth in ["8", "16"] {
        let files = case.publish(&["--depth", depth], depth);
        assert_eq!(files.len(), 9);
        for (path, png) in &files {
            let chunks = chunks(png);
            let kinds: Vec<&[u8]> = chunks.iter().map(|(kind, _)| *kind).collect();
            assert_eq!(kinds, [b"IHDR", b"IDAT", b"IEND"], "{path}");
            let depth: u8 = depth.parse().unwrap();
            assert_eq!(chunks[0].1[8..], [depth, 0, 0, 0, 0], "{path}");
        }
    }
}

#[test]
fn adr0137_i6_failure_publishes_nothing() {
    let cyan = "1 0 0 0 k 0 0 5 4 re f";
    let case = Case::new(
        "i6",
        pdf(&[cyan, "/Pattern cs /P0 scn 0 0 5 4 re f"], &[b"gold"]),
    );
    let (input, icc, out) = (case.path("in.pdf"), case.path("cmyk.icc"), case.path("out"));

    // The second page has content that the separations do not support.
    for jobs in ["1", "8"] {
        let (code, stderr) = case.run(&["--jobs", jobs], "out");
        assert_eq!(code, 1);
        let start = format!("shem: {input}: page 2: ");
        assert!(stderr.starts_with(&start), "{stderr}");
        assert!(stderr.contains("unsupported in page separations"));
        assert_eq!(stderr.lines().count(), 1, "{stderr}");
        case.assert_nothing_published();
    }

    // No output intent, a profile that cannot be read, a page that is not there.
    for (options, needle) in [
        (&[][..], "no PDF/X output intent for page separations"),
        (&["--output-icc", "absent.icc"][..], "absent.icc: "),
        (&["--output-icc", &input][..], "ICC profile"),
        (
            &["--output-icc", &icc, "--pages", "3"][..],
            "page 3 does not exist: the document has 2 pages",
        ),
    ] {
        let args = [&["separate"], options, &[&input, &out]].concat();
        let (code, stdout, stderr) = shem(&args);
        assert_eq!((code, stdout.as_str()), (1, ""), "{args:?}");
        assert!(stderr.starts_with(&format!("shem: {input}: ")), "{stderr}");
        assert!(stderr.contains(needle), "{stderr}");
        case.assert_nothing_published();
    }

    // The wrong command line.
    for options in [
        &["--depth", "12"][..],
        &["--depth", "8", "--depth", "8"][..],
        &["--dpi", "0"][..],
        &["--box", "page"][..],
        &["--pages", "2-1"][..],
        &["--jobs", "0"][..],
        &["--format", "png"][..],
        &["--on-unsupported", "mark"][..],
        &["--profile-detail"][..],
        &["extra"][..],
    ] {
        let args = [
            &["separate", "--output-icc", &icc],
            options,
            &[&input, &out],
        ]
        .concat();
        let (code, stdout, stderr) = shem(&args);
        assert_eq!((code, stdout.as_str()), (64, ""), "{args:?}");
        assert!(stderr.contains("usage: shem separate"), "{stderr}");
    }
    for args in [
        &["separate"][..],
        &["separate", &input][..],
        &["separate", &input, &out, "--output-icc"][..],
        &["separate", "--output-icc", "--depth", "8", &input, &out][..],
    ] {
        assert_eq!(shem(args).0, 64, "{args:?}");
    }
    case.assert_nothing_published();

    // An output that is already there, a directory or a file, stays as it is.
    let old = case.dir.join("old");
    std::fs::create_dir(&old).unwrap();
    std::fs::write(old.join("kept"), "old").unwrap();
    std::fs::create_dir(case.dir.join("empty")).unwrap();
    let before = tree(&case.dir);
    for output in ["old", "old/kept", "empty"] {
        let (code, stderr) = case.run(&["--pages", "1"], output);
        assert_eq!(code, 1);
        assert!(stderr.contains("output already exists"), "{stderr}");
        assert_eq!(tree(&case.dir), before);
        assert_eq!(std::fs::read_dir(&case.dir).unwrap().count(), 4);
    }
    assert!(tree(&case.dir.join("empty")).is_empty());

    // The first page alone is published.
    assert_eq!(case.publish(&["--pages", "1"], "out").len(), 4);
}

#[test]
fn adr0137_a2_help_lists_separate() {
    let names = |document: &json::Value, list: &str, key: &str| -> Vec<String> {
        document.object().unwrap()[list]
            .array()
            .unwrap()
            .iter()
            .filter_map(|item| item.object()?.get(key)?.text().map(str::to_owned))
            .collect()
    };
    let (code, root, _) = shem(&["help", "--ai"]);
    assert_eq!(code, 0);
    let root = json::parse(root.as_bytes()).unwrap();
    assert_eq!(
        names(&root, "subcommands", "name"),
        [
            "render",
            "page-info",
            "diff",
            "text",
            "cover-preview",
            "rip",
            "rip-check",
            "separate",
            "help"
        ]
    );

    let (code, document, _) = shem(&["help", "separate", "--ai"]);
    assert_eq!(code, 0);
    let document = json::parse(document.as_bytes()).unwrap();
    assert_eq!(
        names(&document, "options", "long"),
        [
            "dpi",
            "pages",
            "jobs",
            "box",
            "output-icc",
            "depth",
            "password",
            "profile",
            "profile-detail",
            "help"
        ]
    );
    assert_eq!(names(&document, "args", "name"), ["input.pdf", "output"]);

    for flag in ["--help", "-h"] {
        let (code, stdout, stderr) = shem(&["separate", flag]);
        assert_eq!((code, stdout.as_str(), stderr.as_str()), (0, HELP, ""));
    }
    let (_, human, _) = shem(&["help"]);
    assert!(human.contains("\n  separate "), "{human}");
    assert!(human.contains("\n  shem separate [--dpi <N>]"), "{human}");
}

#[test]
fn adr0137_profile_reports_to_standard_error() {
    let case = Case::new("profile", pdf(&TWO_PAGES, &[b"gold"]));
    let plain = case.publish(&[], "plain");
    let (code, stderr) = case.run(&["--profile", "json"], "profiled");
    assert_eq!(code, 0, "{stderr}");
    let report = json::parse(stderr.as_bytes()).expect("a JSON report");
    let command = report.object().unwrap().get("command");
    assert_eq!(command.and_then(json::Value::text), Some("separate"));
    assert_eq!(tree(&case.dir.join("profiled")), plain);
}

const REBUILT: &str = "rebuilt the cross-reference table";
const HELVETICA: &str = "substituted LiberationSans-Regular.ttf for Helvetica";
const COURIER: &str = "substituted LiberationMono-Regular.ttf for Courier";
const TIMES: &str = "substituted LiberationSerif-Regular.ttf for Times-Roman";
const JAPAN: &str = "substituted NotoSansCJKjp-Regular for Jp#20Font";
const NO_HELVETICA: &str = "no glyph for some characters of Helvetica";
const NO_COURIER: &str = "no glyph for some characters of Courier";
const NO_JAPAN: &str = "no glyph for some characters of Jp#20Font";
const NO_OTHER: &str = "no glyph for some characters of Other";

const PATTERN: &str = "/Pattern cs /P0 scn 0 0 9 9 re f";
const BAD_ICC: &str = "/I cs .5 scn 0 0 9 9 re f";

/// Shows a string, with its delimiters, in a font of [`text_pdf`].
fn show(font: &str, string: &str) -> String {
    format!("BT /{font} 20 Tf 5 5 Td {string} Tj ET")
}

/// Pages of 60 by 40 points that share these resources:
///
/// - /H, /T and /Z, not embedded: Helvetica with WinAnsiEncoding, Courier
///   whose `A` is a Thai letter, and Times-Roman whose `A` is U+200B;
/// - /J, a CIDFont of Japan1 that is not embedded; /U, one of another
///   collection, whose ToUnicode maps 1 to a Thai letter and 2 to `A`;
/// - /E, an embedded Type 1 font, and /P, a Type3 font, without `B`;
/// - /L, a layer that is off; /I, an ICCBased space of a broken profile;
///   /P0, a pattern, which the separations do not support.
fn text_pdf(pages: &[&str]) -> Vec<u8> {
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
    let (program, [clear, cipher, trailer]) = type1::program(true, false);
    let first = 9;
    let kids: String = (0..pages.len())
        .map(|i| format!("{} 0 R ", first + 2 * i))
        .collect();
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
    let mut objects = vec![
        b"<< /Type /Catalog /Pages 2 0 R /OCProperties << /OCGs [7 0 R] /D << /OFF [7 0 R] >> >> >>"
            .to_vec(),
        format!(
            "<< /Type /Pages /Kids [{kids}] /Count {} /MediaBox [0 0 60 40] /Resources 3 0 R >>",
            pages.len()
        )
        .into_bytes(),
        format!(
            "<< /Font << {fonts} >> /Properties << /L 7 0 R >> \
             /ColorSpace << /I [/ICCBased 8 0 R] >> /Pattern << /P0 << /PatternType 2 /Shading \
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
        b"<< /Type /OCG /Name (L) >>".to_vec(),
        stream("/N 1", b"not a profile"),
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
    pdf_of_byte_objects(&objects)
}

impl Case {
    /// The lines of these warnings on the standard error.
    fn warnings(&self, warnings: &[&str]) -> String {
        let input = self.path("in.pdf");
        warnings
            .iter()
            .map(|warning| format!("shem: {input}: warning: {warning}\n"))
            .collect()
    }

    /// Runs `render` at 72 dpi without system fonts.
    fn render(&self, options: &[&str]) -> (i32, String) {
        let out = Command::new(env!("CARGO_BIN_EXE_shem"))
            .args(["render", "--dpi", "72"])
            .args(options)
            .args([self.path("in.pdf"), self.path("rendered")])
            .env("SHEM_SYSTEM_FONT_DIRS", "")
            .output()
            .unwrap();
        (
            out.status.code().unwrap(),
            String::from_utf8(out.stderr).unwrap(),
        )
    }
}

#[test]
fn adr0138_i1_warnings_do_not_change_the_plates() {
    let pages = [
        String::new(),
        show("H", "(A)"),
        show("T", "(A)"),
        show("H", "(A\\001)"),
    ];
    let case = Case::new("w1", text_pdf(&pages.each_ref().map(String::as_str)));
    assert_eq!(
        case.run(&[], "out"),
        (
            0,
            case.warnings(&[HELVETICA, COURIER, NO_COURIER, NO_HELVETICA])
        )
    );
    let files = tree(&case.dir.join("out"));
    assert_eq!(files.len(), 4 * pages.len());
    for page in 0..pages.len() {
        let planar = case.planar(page);
        for (plane, name) in planar
            .planes
            .iter()
            .zip(["cyan", "magenta", "yellow", "black"])
        {
            let image = decode(&files[&format!("page-{:04}/process-{name}.png", page + 1)]);
            let expected: Vec<u16> = plane
                .samples
                .iter()
                .map(|&ink| 255 - ((u32::from(ink) + 128) / 257) as u16)
                .collect();
            assert!(image.samples == expected, "page {}: {name}", page + 1);
        }
        // The missing character leaves the page blank.
        let blank = planar.planes[3].samples.iter().all(|&ink| ink == 0);
        assert_eq!(blank, [0, 2].contains(&page), "page {}", page + 1);
    }
}

#[test]
fn adr0138_i2_warnings_match_render_without_system_fonts() {
    let shown = [
        show("H", "(A)"),
        show("T", "(A)"),
        show("J", "<0022>"),
        show("J", "<EA60>"),
        show("U", "<0001>"),
        show("U", "<0002>"),
        show("U", "<0003>"),
        show("H", "(A\\001)"),
    ];
    let pages = shown.each_ref().map(String::as_str);
    let same = |case: &Case, options: &[&str], output: &str, lines: usize| {
        let (code, separated) = case.run(options, output);
        assert_eq!(code, 0, "{separated}");
        let (code, rendered) = case.render(options);
        assert_eq!(code, 0, "{rendered}");
        let without = |lines: &str, warning: &str| -> Vec<String> {
            let warning = format!(": warning: {warning}");
            lines
                .lines()
                .filter(|line| !line.contains(&warning))
                .map(str::to_owned)
                .collect()
        };
        let kept = without(&separated, "no glyph for some characters of ");
        assert_eq!(kept, without(&rendered, "unreadable ICC profile "));
        assert_eq!(kept.len(), lines, "{separated}");
    };
    for (i, (page, lines)) in pages.iter().zip([1, 1, 1, 1, 0, 1, 0, 1]).enumerate() {
        let case = Case::new(&format!("w2-{i}"), text_pdf(&[page]));
        same(&case, &[], "out", lines);
    }
    let case = Case::new("w2-rebuilt", without_startxref(&text_pdf(&pages)));
    same(&case, &[], "all", 5);
    same(&case, &["--pages", "3,8"], "some", 3);
    same(&case, &["--box", "crop", "--pages", "2"], "box", 2);
}

#[test]
fn adr0138_i3_missing_glyphs_are_warned() {
    let cases: [(&str, String, &[&str]); 7] = [
        ("thai", show("T", "(A)"), &[COURIER, NO_COURIER]),
        ("code", show("H", "(A\\001)"), &[HELVETICA, NO_HELVETICA]),
        ("japan", show("J", "<EA60>"), &[JAPAN, NO_JAPAN]),
        ("unicode", show("U", "<0001>"), &[NO_OTHER]),
        ("unmapped", show("U", "<0003>"), &[NO_OTHER]),
        (
            "clip",
            format!("7 Tr {}", show("T", "(A)")),
            &[COURIER, NO_COURIER],
        ),
        (
            "mixed",
            format!("{} {}", show("U", "<00020001>"), show("Z", "(AB\\001)")),
            &[
                "substituted LiberationSans-Regular.ttf for Other",
                NO_OTHER,
                TIMES,
                "no glyph for some characters of Times-Roman",
            ],
        ),
    ];
    for (name, content, warnings) in cases {
        let case = Case::new(&format!("w3-{name}"), text_pdf(&[&content]));
        assert_eq!(case.run(&[], "out"), (0, case.warnings(warnings)), "{name}");
    }
}

#[test]
fn adr0138_i3_invisible_and_embedded_glyphs_are_not_warned() {
    let cases: [(&str, String, &[&str], bool); 10] = [
        ("empty", String::new(), &[], false),
        ("drawn", show("H", "(A)"), &[HELVETICA], true),
        ("space", show("H", "( \\240)"), &[HELVETICA], false),
        ("zero-width", show("Z", "(A)"), &[TIMES], false),
        (
            "invisible",
            format!("3 Tr {}", show("T", "(A)")),
            &[COURIER],
            false,
        ),
        (
            "layer",
            format!("/OC /L BDC {} EMC", show("T", "(A)")),
            &[COURIER],
            false,
        ),
        ("notdef", show("E", "(B)"), &[], true),
        ("type3", show("P", "(B)"), &[], false),
        ("japan", show("J", "<0022>"), &[JAPAN], true),
        (
            "unicode",
            show("U", "<0002>"),
            &["substituted LiberationSans-Regular.ttf for Other"],
            true,
        ),
    ];
    for (name, content, warnings, inked) in cases {
        let case = Case::new(&format!("w3n-{name}"), text_pdf(&[&content]));
        assert_eq!(case.run(&[], "out"), (0, case.warnings(warnings)), "{name}");
        let black = &case.planar(0).planes[3].samples;
        assert_eq!(black.iter().any(|&ink| ink != 0), inked, "{name}");
    }
}

#[test]
fn adr0138_i4_order_does_not_depend_on_jobs() {
    let (first, last) = (
        show("H", "(A)"),
        format!("{} {}", show("T", "(AB)"), show("H", "(A\\001)")),
    );
    let thai = show("T", "(A)");
    let pages = [&first, &thai, &last, &first, &thai, &last, &first, &first].map(String::as_str);
    let case = Case::new("w4", without_startxref(&text_pdf(&pages)));
    let all = [REBUILT, HELVETICA, COURIER, NO_COURIER, NO_HELVETICA];
    let runs = ["1", "2", "8"].map(|jobs| {
        let ran = case.run(&["--jobs", jobs], jobs);
        assert_eq!(ran, (0, case.warnings(&all)), "--jobs {jobs}");
        tree(&case.dir.join(jobs))
    });
    assert_eq!(runs[0], runs[1]);
    assert_eq!(runs[0], runs[2]);
    for (selected, warnings) in [
        ("1,4,7-8", &[REBUILT, HELVETICA][..]),
        ("2", &[REBUILT, COURIER, NO_COURIER]),
        (
            "5,3",
            &[REBUILT, COURIER, NO_COURIER, HELVETICA, NO_HELVETICA],
        ),
    ] {
        assert_eq!(
            case.run(&["--pages", selected], &format!("pages-{selected}")),
            (0, case.warnings(warnings)),
            "--pages {selected}"
        );
    }
}

#[test]
fn adr0138_i5_failure_writes_only_the_rebuild_warning() {
    let thai = show("T", "(A)");
    let whole = text_pdf(&[&thai, PATTERN]);
    let failed = |case: &Case, options: &[&str], warnings: &[&str], error: &str| {
        let (code, stderr) = case.run(options, "out");
        assert_eq!(code, 1, "{stderr}");
        let rest = stderr
            .strip_prefix(&case.warnings(warnings))
            .unwrap_or_else(|| panic!("{stderr}"));
        assert_eq!(rest.lines().count(), 1, "{stderr}");
        assert!(rest.contains(error), "{stderr}");
        assert!(!rest.contains(": warning: "), "{stderr}");
    };
    let rebuilt = Case::new("w5-rebuilt", without_startxref(&whole));
    let plain = Case::new("w5-plain", whole);
    for jobs in ["1", "8"] {
        let pattern = "page 2: offset 31: unsupported in page separations: patterns";
        failed(&rebuilt, &["--jobs", jobs], &[REBUILT], pattern);
        failed(&plain, &["--jobs", jobs], &[], pattern);
    }
    failed(
        &rebuilt,
        &["--pages", "3"],
        &[REBUILT],
        "page 3 does not exist",
    );
    rebuilt.assert_nothing_published();
    plain.assert_nothing_published();

    let icc = Case::new("w5-icc", text_pdf(&[&thai, BAD_ICC]));
    failed(&icc, &[], &[], "the ICCBased profile cannot be used");
    icc.assert_nothing_published();

    std::fs::create_dir(plain.dir.join("out")).unwrap();
    failed(&plain, &["--pages", "1"], &[], "output already exists");

    let (code, stderr) = rebuilt.run(&["--depth", "12"], "out");
    assert_eq!(code, 64);
    assert!(!stderr.contains("warning: "), "{stderr}");
}

#[test]
fn adr0139_i6_separations_still_draw_substitutes() {
    let pages = [show("H", "(A)"), show("T", "(A)")];
    let case = Case::new("w6", text_pdf(&pages.each_ref().map(String::as_str)));
    assert_eq!(
        case.run(&[], "out"),
        (0, case.warnings(&[HELVETICA, COURIER, NO_COURIER]))
    );
    let inked = [0, 1].map(|page| {
        case.planar(page).planes[3]
            .samples
            .iter()
            .any(|&ink| ink > 0)
    });
    assert_eq!(inked, [true, false]);
}

#[path = "../common/production_text.rs"]
mod production_text;

#[test]
fn adr0140_i6_separations_accept_notdef() {
    use production_text::{hide, show};

    let profile = super::icc_profile::fixture_profile();
    let notdef = show("I", "<0000>");
    for (name, page, warnings) in [
        ("cid", notdef.clone(), &[][..]),
        ("hidden", hide(&notdef), &[]),
        ("form", "/O Do".to_owned(), &[]),
        ("space", show("H", "( )"), &[HELVETICA]),
    ] {
        let pdf = production_text::pdf(&profile, &[page]);
        let case = Case::new(&format!("w0140-{name}"), pdf);
        assert_eq!(case.run(&[], "out"), (0, case.warnings(warnings)), "{name}");
    }
}

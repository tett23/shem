//! The PDF/X-4 input rules for device colors, annotations, layers and the
//! names of DeviceN (docs/adr/0150).

use std::path::Path;

use shem::pdf::Document;
use shem::rip_input::digest;
use shem::rip_input::pdfx4::{self, Verdict};

use super::rip_check::json;
use super::rip_cli::icc_profile::fixture_profile;
use super::rip_cli::production_text::{Parts, hide, show, show_in_mode, stream};
use super::rip_cli::{rip, scratch, shem, text_job};

const DEVICE: &str = "device-color-space";
const ANNOTATION: &str = "annotation-rect";
const MARK: &str = "printer-mark-rect";
const AS: &str = "optional-content.AS";
const NAME: &str = "optional-content.Name";
const NAMES: &str = "devicen.names";

const RGB_IN_CMYK: &str = "DeviceRGB does not match the CMYK output condition";

/// The object of the only page.
const PAGE: u32 = 21;

/// A file and the finding that stops the RIP: the page, the object, the
/// verdict, the rule and the reason. `None` if the plates are written.
struct Case {
    name: String,
    pdf: Vec<u8>,
    spots: Vec<&'static str>,
    stop: Option<Stop>,
}

#[derive(Clone)]
struct Stop {
    page: Option<u32>,
    object: u32,
    verdict: &'static str,
    rule: &'static str,
    reason: String,
}

impl Case {
    fn new(name: &str, pdf: Vec<u8>) -> Self {
        Self {
            name: name.to_owned(),
            pdf,
            spots: Vec::new(),
            stop: None,
        }
    }

    fn spots(mut self, spots: &[&'static str]) -> Self {
        self.spots = spots.to_vec();
        self
    }

    fn stops(
        mut self,
        page: impl Into<Option<u32>>,
        object: u32,
        verdict: &'static str,
        rule: &'static str,
        reason: impl Into<String>,
    ) -> Self {
        self.stop = Some(Stop {
            page: page.into(),
            object,
            verdict,
            rule,
            reason: reason.into(),
        });
        self
    }

    fn violates(
        self,
        page: impl Into<Option<u32>>,
        object: u32,
        rule: &'static str,
        reason: &str,
    ) -> Self {
        self.stops(page, object, "violation", rule, reason)
    }

    /// Writes the inputs of a job of the process and spot plates.
    fn inputs(&self, directory: &Path) -> [String; 3] {
        let paths = ["book.pdf", "plates.json", "job.json"].map(|name| directory.join(name));
        let hash: String = digest(&self.pdf)
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        let plates = self
            .spots
            .iter()
            .map(|name| {
                format!(r#"{{"name":"{name}","role":"spot","cmyk":[0,65535,0,0],"maxUm":null}}"#)
            })
            .collect::<Vec<_>>()
            .join(",");
        let names: Vec<_> = ["C", "M", "Y", "K"]
            .into_iter()
            .chain(self.spots.iter().copied())
            .collect();
        std::fs::write(&paths[0], &self.pdf).unwrap();
        std::fs::write(
            &paths[1],
            format!(r#"{{"version":1,"pdfSha256":"{hash}","plates":[{plates}]}}"#),
        )
        .unwrap();
        std::fs::write(&paths[2], text_job(&names)).unwrap();
        paths.map(|path| path.to_str().unwrap().to_owned())
    }

    /// Runs `rip`, and checks its exit code, its message and its output.
    fn check_rip(&self, directory: &Path) {
        let input = self.inputs(directory);
        let output = directory.join("output");
        let expected = match &self.stop {
            None => (0, String::new(), String::new()),
            Some(stop) => {
                let page = stop
                    .page
                    .map_or(String::new(), |page| format!("page {page}: "));
                let message = format!(
                    "shem: {}: {page}object {}: PDF/X-4 input {}: {}: {}\n",
                    input[0], stop.object, stop.verdict, stop.rule, stop.reason
                );
                (1, String::new(), message)
            }
        };
        assert_eq!(rip(&input, &output), expected, "{}", self.name);
        assert_eq!(output.exists(), self.stop.is_none(), "{}", self.name);
        if self.stop.is_none() {
            std::fs::remove_dir_all(output).unwrap();
        }
        // No staging directory is left beside the three inputs.
        assert_eq!(
            std::fs::read_dir(directory).unwrap().count(),
            3,
            "{}",
            self.name
        );
    }
}

fn check(name: &str, cases: Vec<Case>) {
    let directory = scratch(name);
    for case in cases {
        case.check_rip(&directory);
    }
    std::fs::remove_dir_all(directory).unwrap();
}

/// A profile with these tags.
fn profile(class: &[u8; 4], model: &[u8; 4], tags: &[(&[u8; 4], Vec<u8>)]) -> Vec<u8> {
    let mut out = vec![0; 132];
    out[8] = 4;
    out[12..16].copy_from_slice(class);
    out[16..20].copy_from_slice(model);
    out[20..24].copy_from_slice(b"XYZ ");
    out[36..40].copy_from_slice(b"acsp");
    out[68..80].copy_from_slice(&[0, 0, 0xf6, 0xd6, 0, 1, 0, 0, 0, 0, 0xd3, 0x2d]);
    out[128..132].copy_from_slice(&(tags.len() as u32).to_be_bytes());
    let mut data: Vec<u8> = Vec::new();
    for (signature, tag) in tags {
        out.extend(*signature);
        out.extend(((132 + 12 * tags.len() + data.len()) as u32).to_be_bytes());
        out.extend((tag.len() as u32).to_be_bytes());
        data.extend(tag);
    }
    out.extend(data);
    let size = out.len() as u32;
    out[..4].copy_from_slice(&size.to_be_bytes());
    out
}

fn xyz(values: [u32; 3]) -> Vec<u8> {
    let mut tag = b"XYZ \0\0\0\0".to_vec();
    tag.extend(values.into_iter().flat_map(u32::to_be_bytes));
    tag
}

/// An RGB display profile of the sRGB colorants with linear curves.
fn rgb_profile() -> Vec<u8> {
    let linear = b"curv\0\0\0\0\0\0\0\0".to_vec();
    profile(
        b"mntr",
        b"RGB ",
        &[
            (b"wtpt", xyz([0xf6d6, 0x10000, 0xd32d])),
            (b"rXYZ", xyz([0x6fa2, 0x38f5, 0x0390])),
            (b"gXYZ", xyz([0x6299, 0xb785, 0x18da])),
            (b"bXYZ", xyz([0x24a0, 0x0f84, 0xb6cf])),
            (b"rTRC", linear.clone()),
            (b"gTRC", linear.clone()),
            (b"bTRC", linear),
        ],
    )
}

/// A file of one page with objects in every device color space.
///
/// - 23, an RGB profile; 24 to 26, images in DeviceRGB, as a stencil mask,
///   and Indexed over DeviceRGB; 27 and 28, an uncolored and a colored
///   tiling pattern that only fill;
/// - 29 and 30, the glyph `a` of /D0 and /D1, which fill in DeviceRGB after
///   `d0` and `d1`; 31, a form that fills in DeviceRGB; 32, the group of a
///   soft mask, the same; 33, a glyph of `d1` with an image in DeviceRGB;
///   34, a form that fills in the initial color.
fn sheet(content: &str, colors: &str, parts: &Parts) -> Vec<u8> {
    sheet_for(&fixture_profile(), content, colors, parts)
}

fn sheet_for(condition: &[u8], content: &str, colors: &str, parts: &Parts) -> Vec<u8> {
    const IMAGE: &str = "/Type /XObject /Subtype /Image /Width 1 /Height 1";
    const TILING: &str = "/PatternType 1 /TilingType 1 /BBox [0 0 2 2] /XStep 2 /YStep 2 \
                          /Resources << >>";
    const RED: &[u8] = b"1 0 0 rg 0 0 900 900 re f";
    let red = |first: &[u8]| stream("", &[first, RED].concat());
    let form = |entries: &str| {
        stream(
            &format!("/Type /XObject /Subtype /Form /BBox [0 0 60 40] /Resources << >> {entries}"),
            RED,
        )
    };
    let glyph = |procedure: u32| {
        format!(
            "<< /Type /Font /Subtype /Type3 /FontMatrix [.001 0 0 .001 0 0] \
             /FontBBox [0 0 1000 1000] /CharProcs << /a {procedure} 0 R >> \
             /Encoding << /Differences [65 /a] >> /FirstChar 65 /LastChar 65 /Widths [1000] \
             /Resources << /XObject << /Im 24 0 R >> >> >>"
        )
    };
    let objects = [
        stream("/N 3", &rgb_profile()),
        stream(
            &format!("{IMAGE} /BitsPerComponent 8 /ColorSpace /DeviceRGB"),
            &[0; 3],
        ),
        stream(&format!("{IMAGE} /ImageMask true"), &[0]),
        stream(
            &format!("{IMAGE} /BitsPerComponent 8 /ColorSpace [/Indexed /DeviceRGB 0 <000000>]"),
            &[0],
        ),
        stream(&format!("{TILING} /PaintType 2"), b"0 0 1 1 re f"),
        stream(&format!("{TILING} /PaintType 1"), b"0 0 1 1 re f"),
        red(b"1000 0 d0 "),
        red(b"1000 0 0 0 900 900 d1 1 0 0 RG "),
        form(""),
        form("/Group << /S /Transparency /CS /DeviceGray >>"),
        stream("", b"1000 0 0 0 900 900 d1 /Im Do"),
        stream(
            "/Type /XObject /Subtype /Form /BBox [0 0 60 40] /Resources << >>",
            b"0 0 9 9 re f",
        ),
    ];
    Parts {
        fonts: &format!(
            "/D0 {} /D1 {} /Di {} {}",
            glyph(29),
            glyph(30),
            glyph(33),
            parts.fonts
        ),
        xobjects: "/Im 24 0 R /Mask 25 0 R /Index 26 0 R /Red 31 0 R",
        patterns: "/Uncolored 27 0 R /Colored 28 0 R",
        resources: &format!(
            "/ColorSpace << /Icc [/ICCBased 23 0 R] /Index [/Indexed /DeviceRGB 0 <000000>] \
             /Base [/Pattern /DeviceRGB] {colors} >> \
             /ExtGState << /Masked << /SMask << /S /Alpha /G 32 0 R >> >> >> \
             /Shading << /Sh << /ShadingType 2 /ColorSpace /DeviceRGB /Coords [0 0 10 0] /Function \
             << /FunctionType 2 /Domain [0 1] /C0 [0 0 0] /C1 [0 1 0] /N 1 >> >> \
             /Cmyk << /ShadingType 2 /ColorSpace /DeviceCMYK /Coords [0 0 10 0] /Function \
             << /FunctionType 2 /Domain [0 1] /C0 [0 0 0 0] /C1 [0 1 0 0] /N 1 >> >> >> {}",
            parts.resources
        ),
        objects: &[&objects[..], parts.objects].concat(),
        ..*parts
    }
    .pdf(condition, &[content.to_owned()])
}

const FILL: &str = "0 0 9 9 re f";

fn page(content: &str) -> Vec<u8> {
    sheet(content, "", &Parts::default())
}

/// The findings of a rule of the input check alone.
fn findings(pdf: &[u8], rule: &str) -> Vec<(Verdict, Option<String>)> {
    let doc = Document::parse(pdf).unwrap();
    pdfx4::inspect(&doc)
        .unwrap()
        .rules
        .into_iter()
        .filter(|finding| finding.id == rule)
        .map(|finding| (finding.verdict, finding.reason))
        .collect()
}

#[test]
fn adr0150_i1_device_rgb_stops_every_kind_of_paint() {
    let rgb = |name, content: &str, object| {
        Case::new(name, page(content)).violates(1, object, DEVICE, RGB_IN_CMYK)
    };
    check(
        "0150-paint",
        vec![
            rgb("fill", &format!("0 0 0 rg {FILL}"), PAGE),
            rgb("stroke", "0 0 0 RG 0 0 m 9 9 l S", PAGE),
            rgb("fill of both", "0 0 0 rg 0 0 9 9 re B", PAGE),
            rgb("text", &format!("0 0 0 rg {}", show("E", "(A)")), PAGE),
            rgb(
                "stroked text",
                &format!("0 0 0 RG {}", show_in_mode(1, "E", "(A)")),
                PAGE,
            ),
            rgb("stencil mask", "0 0 0 rg q 9 0 0 9 0 0 cm /Mask Do Q", 25),
            rgb("image", "q 9 0 0 9 0 0 cm /Im Do Q", 24),
            rgb(
                "inline image",
                "q 9 0 0 9 0 0 cm BI /W 1 /H 1 /BPC 8 /CS /RGB ID abc EI Q",
                PAGE,
            ),
            rgb("shading", "/Sh sh", PAGE),
            rgb("form", "/Red Do", 31),
        ],
    );
}

#[test]
fn adr0150_i1_indexed_and_uncolored_patterns_use_their_base() {
    let rgb = |name, content: &str, object| {
        Case::new(name, page(content)).violates(1, object, DEVICE, RGB_IN_CMYK)
    };
    check(
        "0150-base",
        vec![
            rgb("Indexed fill", &format!("/Index cs 0 sc {FILL}"), PAGE),
            rgb("Indexed image", "q 9 0 0 9 0 0 cm /Index Do Q", 26),
            rgb(
                "uncolored pattern",
                &format!("/Base cs 0 0 0 /Uncolored scn {FILL}"),
                27,
            ),
        ],
    );
    // A colored pattern starts with the initial color, not with the base.
    let colored = page(&format!("/Base cs /Colored scn {FILL}"));
    assert_eq!(findings(&colored, DEVICE), [(Verdict::Satisfied, None)]);
}

#[test]
fn adr0150_i1_hidden_layers_are_checked() {
    let hidden = hide(&format!("0 0 0 rg {FILL}"));
    check(
        "0150-hidden",
        vec![Case::new("hidden", page(&hidden)).violates(1, PAGE, DEVICE, RGB_IN_CMYK)],
    );
}

#[test]
fn adr0150_i6_allowed_colors_write_the_plates() {
    let ok = |name, content: &str| Case::new(name, page(content));
    check(
        "0150-allowed",
        vec![
            ok("DeviceGray", &format!("0 g {FILL} 0 G 0 0 m 9 9 l S")),
            ok(
                "DeviceCMYK",
                &format!("0 0 0 1 k {FILL} 0 0 0 1 K 0 0 m 9 9 l S"),
            ),
            ok("DeviceCMYK shading", "/Cmyk sh"),
            ok("no color", &format!("{FILL} {}", show("E", "(A)"))),
            Case::new(
                "DefaultRGB",
                sheet(
                    &format!("0 0 0 rg {FILL}"),
                    "/DefaultRGB [/ICCBased 23 0 R]",
                    &Parts::default(),
                ),
            ),
            ok("ICCBased RGB", &format!("/Icc cs 0 0 0 sc {FILL}")),
            ok(
                "only selected",
                &format!("0 0 0 rg 0 0 0 RG 0 0 9 9 re n 0 0 0 1 k {FILL}"),
            ),
            ok("nothing painted", "0 0 0 rg"),
        ],
    );
}

/// The reasons of the violations of `device-color-space`, which has no
/// other finding than these or that it is satisfied.
fn device_violations(model: &[u8; 4], content: &str, colors: &str) -> Vec<String> {
    let condition = profile(b"prtr", model, &[]);
    let pdf = sheet_for(&condition, content, colors, &Parts::default());
    let findings = findings(&pdf, DEVICE);
    if findings == [(Verdict::Satisfied, None)] {
        return Vec::new();
    }
    findings
        .into_iter()
        .map(|(verdict, reason)| {
            assert_eq!(verdict, Verdict::Violation, "{content}");
            reason.unwrap()
        })
        .collect()
}

#[test]
fn adr0150_i1_the_rgb_condition_allows_only_device_rgb() {
    let check = |color: &str| device_violations(b"RGB ", &format!("{color} {FILL}"), "");
    assert!(check("0 0 0 rg").is_empty());
    let stop = |space| [format!("{space} does not match the RGB output condition")];
    assert_eq!(check("0 g"), stop("DeviceGray"));
    assert_eq!(check("0 0 0 1 k"), stop("DeviceCMYK"));
    assert_eq!(check(""), stop("DeviceGray"));
}

#[test]
fn adr0150_i1_the_gray_condition_allows_only_device_gray() {
    let check = |color: &str| device_violations(b"GRAY", &format!("{color} {FILL}"), "");
    assert!(check("0 g").is_empty());
    assert!(check("").is_empty());
    let stop = |space| [format!("{space} does not match the gray output condition")];
    assert_eq!(check("0 0 0 rg"), stop("DeviceRGB"));
    assert_eq!(check("0 0 0 1 k"), stop("DeviceCMYK"));
}

#[test]
fn adr0150_i1_default_gray_replaces_the_initial_color() {
    let gray = "/DefaultGray [/ICCBased 23 0 R]";
    for content in [
        FILL.to_owned(),
        show("E", "(A)"),
        show("D1", "(A)"),
        "0 0 m 9 9 l S".to_owned(),
    ] {
        assert!(device_violations(b"RGB ", &content, gray).is_empty());
        assert!(!device_violations(b"RGB ", &content, "").is_empty());
    }
}

#[test]
fn adr0150_i1_an_unknown_condition_is_indeterminate() {
    let pdf = sheet_for(b"not a profile", FILL, "", &Parts::default());
    let found = findings(&pdf, DEVICE);
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].0, Verdict::Indeterminate);
    assert!(found[0].1.as_ref().unwrap().contains("output condition"));
}

#[test]
fn adr0150_i1_i6_text_without_paint_is_not_checked() {
    let ok = |name, mode| {
        let content = format!("0 0 0 rg 0 0 0 RG {}", show_in_mode(mode, "E", "(A)"));
        Case::new(name, page(&content))
    };
    check("0150-modes", vec![ok("invisible", 3), ok("clip", 7)]);
}

#[test]
fn adr0150_i1_invisible_type3_glyphs_are_checked() {
    check(
        "0150-type3",
        vec![
            Case::new("d0", page(&show_in_mode(3, "D0", "(A)"))).violates(
                1,
                PAGE,
                DEVICE,
                RGB_IN_CMYK,
            ),
        ],
    );
}

#[test]
fn adr0150_i1_i6_uncolored_glyphs_use_the_color_of_the_text() {
    check(
        "0150-uncolored",
        vec![
            Case::new(
                "colors in d1",
                page(&format!("0 0 0 1 k {}", show("D1", "(A)"))),
            ),
            Case::new(
                "an image in d1",
                page(&format!("0 0 0 1 k {}", show("Di", "(A)"))),
            ),
            Case::new(
                "DeviceRGB text of d1",
                page(&format!("0 0 0 rg {}", show("D1", "(A)"))),
            )
            .violates(1, PAGE, DEVICE, RGB_IN_CMYK),
        ],
    );
    // The pattern of the text comes from the resources of the page.
    let pattern = |name: &str| page(&format!("/Base cs 0 0 0 /{name} scn {}", show("D1", "(A)")));
    assert_eq!(
        findings(&pattern("Uncolored"), DEVICE),
        [(Verdict::Violation, Some(RGB_IN_CMYK.to_owned()))]
    );
}

#[test]
fn adr0150_i1_soft_masks_are_not_checked() {
    let found = findings(&page(&format!("/Masked gs 0 g {FILL}")), DEVICE);
    assert_eq!(found, [(Verdict::Satisfied, None)]);
}

/// A page with these boxes and annotations, on a MediaBox of 60 by 40.
fn annotated(boxes: &str, annotations: &str) -> Vec<u8> {
    let parts = Parts {
        entries: &format!("{boxes} /Annots [{annotations}]"),
        ..Parts::default()
    };
    sheet("", "", &parts)
}

fn annotation(subtype: &str, rect: &str, entries: &str) -> String {
    format!("<< /Type /Annot /Subtype /{subtype} /Rect [{rect}] {entries} >>")
}

const BOXES: &str = "/BleedBox [8 8 52 32] /TrimBox [10 10 50 30]";
const APPEARANCE: &str = "/AP << /N 31 0 R >>";
const EMPTY_APPEARANCE: &str = "/AP << /N 34 0 R >>";

#[test]
fn adr0150_i1_i6_other_annotations_may_use_device_rgb_outside_the_sheet() {
    let stamp = annotation("Stamp", "0 0 60 8", &format!("/F 4 {APPEARANCE}"));
    let mark = annotation("PrinterMark", "0 0 60 8", &format!("/F 4 {APPEARANCE}"));
    check(
        "0150-stamp",
        vec![
            Case::new("stamp", annotated(BOXES, &stamp)),
            Case::new("printer's mark", annotated(BOXES, &mark)).violates(
                1,
                31,
                DEVICE,
                RGB_IN_CMYK,
            ),
        ],
    );
}

#[test]
fn adr0150_i6_pages_without_annotations_write_the_plates() {
    let none = Parts {
        entries: BOXES,
        ..Parts::default()
    };
    check(
        "0150-no-annotations",
        vec![
            Case::new("no Annots", sheet("", "", &none)),
            Case::new("empty Annots", annotated(BOXES, "")),
        ],
    );
}

#[test]
fn adr0150_i2_annotations_on_the_sheet_stop() {
    let stop = |name, subtype: &str, entries: &str| {
        let pdf = annotated(BOXES, &annotation(subtype, "20 20 30 25", entries));
        let reason = format!("a {subtype} annotation overlaps the BleedBox");
        Case::new(name, pdf).violates(1, PAGE, ANNOTATION, &reason)
    };
    check(
        "0150-inside",
        vec![
            stop("no appearance", "Link", ""),
            stop("Hidden", "Stamp", &format!("/F 2 {APPEARANCE}")),
            stop("NoView", "Stamp", &format!("/F 36 {APPEARANCE}")),
            stop("no Print", "Stamp", APPEARANCE),
            stop(
                "hidden by OC",
                "Stamp",
                &format!("/F 4 /OC 8 0 R {APPEARANCE}"),
            ),
            stop("Popup", "Popup", ""),
        ],
    );
}

#[test]
fn adr0150_i2_i6_annotations_that_touch_the_sheet_are_outside() {
    let ok = |name, rect| Case::new(name, annotated(BOXES, &annotation("Link", rect, "")));
    check(
        "0150-touch",
        vec![
            ok("edge", "0 10 8 20"),
            ok("top edge", "10 32 20 40"),
            ok("corner", "0 0 8 8"),
            ok("reversed corner", "60 40 52 32"),
            ok("no area", "20 20 20 30"),
        ],
    );
}

#[test]
fn adr0150_i2_one_point_of_overlap_stops() {
    let stop = |name, boxes, rect| {
        Case::new(name, annotated(boxes, &annotation("Link", rect, ""))).violates(
            1,
            PAGE,
            ANNOTATION,
            "a Link annotation overlaps the BleedBox",
        )
    };
    check(
        "0150-overlap",
        vec![
            stop("edge", BOXES, "0 10 9 20"),
            stop("corner", BOXES, "0 0 9 9"),
            stop("reversed Rect", BOXES, "9 20 0 10"),
            stop("reversed box", "/BleedBox [52 32 8 8]", "0 10 9 20"),
        ],
    );
}

#[test]
fn adr0150_i2_i6_without_a_bleed_box_the_next_box_is_used() {
    let link = |boxes, rect| annotated(boxes, &annotation("Link", rect, ""));
    let stop = |boxes, rect, name| {
        Case::new(boxes, link(boxes, rect)).violates(
            1,
            PAGE,
            ANNOTATION,
            &format!("a Link annotation overlaps the {name}"),
        )
    };
    let trim = "/TrimBox [10 10 50 30] /CropBox [0 0 60 40]";
    check(
        "0150-boxes",
        vec![
            Case::new("outside TrimBox", link(trim, "0 0 60 10")),
            stop(trim, "0 0 60 11", "TrimBox"),
            Case::new("outside ArtBox", link("/ArtBox [10 10 50 30]", "0 0 60 10")),
            stop("/ArtBox [10 10 50 30]", "0 0 60 11", "ArtBox"),
            Case::new(
                "outside CropBox",
                link("/CropBox [10 10 50 30]", "0 0 60 10"),
            ),
            stop("/CropBox [10 10 50 30]", "0 0 60 11", "CropBox"),
        ],
    );
}

#[test]
fn adr0150_i2_a_page_with_only_a_media_box_uses_it() {
    let pdf = annotated("", &annotation("Link", "0 0 1 1", ""));
    check(
        "0150-media",
        vec![Case::new("MediaBox", pdf).violates(
            1,
            PAGE,
            ANNOTATION,
            "a Link annotation overlaps the MediaBox",
        )],
    );
}

#[test]
fn adr0150_i7_unreadable_annotations_are_indeterminate() {
    let stop = |name, boxes, annotations: &str, rule, reason: &str| {
        Case::new(name, annotated(boxes, annotations)).stops(1, PAGE, "indeterminate", rule, reason)
    };
    let stamp = annotation("Stamp", "0 0 8 8", "");
    let mark = annotation("PrinterMark", "0 0 8", &format!("/F 4 {EMPTY_APPEARANCE}"));
    check(
        "0150-unreadable",
        vec![
            stop(
                "Rect",
                BOXES,
                "<< /Subtype /Stamp /Rect [0 0 8] >>",
                ANNOTATION,
                "cannot read the Rect of a Stamp annotation",
            ),
            stop(
                "no Rect",
                BOXES,
                "<< /Subtype /Stamp >>",
                ANNOTATION,
                "cannot read the Rect of a Stamp annotation",
            ),
            stop(
                "no Subtype",
                BOXES,
                "<< /Rect [0 0 8 8] >>",
                ANNOTATION,
                "cannot read the Subtype of an annotation",
            ),
            stop(
                "box",
                "/BleedBox [0 0 8]",
                &stamp,
                ANNOTATION,
                "cannot read the BleedBox",
            ),
        ],
    );
    let found = findings(&annotated(BOXES, &mark), MARK);
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].0, Verdict::Indeterminate);
}

#[test]
fn adr0150_i3_i6_a_printer_mark_may_overlap_the_bleed() {
    let mark = annotation(
        "PrinterMark",
        "0 0 60 10",
        &format!("/F 4 {EMPTY_APPEARANCE}"),
    );
    check(
        "0150-mark-bleed",
        vec![Case::new("bleed", annotated(BOXES, &mark))],
    );
}

#[test]
fn adr0150_i3_a_printer_mark_on_the_trimmed_page_stops() {
    let mark = annotation(
        "PrinterMark",
        "0 0 60 11",
        &format!("/F 4 {EMPTY_APPEARANCE}"),
    );
    let stop = |name, boxes, frame| {
        Case::new(name, annotated(boxes, &mark)).violates(
            1,
            PAGE,
            MARK,
            &format!("a PrinterMark annotation overlaps the {frame}"),
        )
    };
    check(
        "0150-mark-trim",
        vec![
            stop("TrimBox", BOXES, "TrimBox"),
            stop("ArtBox", "/ArtBox [10 10 50 30]", "ArtBox"),
        ],
    );
    // A trap network covers the page (6.17).
    let trap = annotation("TrapNet", "0 0 60 40", &format!("/F 4 {EMPTY_APPEARANCE}"));
    for rule in [ANNOTATION, MARK] {
        assert_eq!(
            findings(&annotated(BOXES, &trap), rule),
            [(Verdict::NotApplicable, None)]
        );
    }
}

/// A file with this `OCProperties`.
fn layered(properties: &str) -> Vec<u8> {
    let parts = Parts {
        layers: &format!("/OCProperties << /OCGs [8 0 R] {properties} >>"),
        ..Parts::default()
    };
    sheet("", "", &parts)
}

const HAS_AS: &str = "an optional content configuration has AS";
const NO_NAME: &str = "an optional content configuration has no Name";

#[test]
fn adr0150_i4_automatic_states_stop() {
    let stop =
        |name, properties| Case::new(name, layered(properties)).violates(None, 1, AS, HAS_AS);
    check(
        "0150-as",
        vec![
            stop(
                "D",
                "/D << /Name (D) /AS [<< /Event /Print /OCGs [8 0 R] /Category [/Print] >>] >>",
            ),
            stop("empty", "/D << /Name (D) /AS [] >>"),
            stop(
                "Configs",
                "/D << /Name (D) >> /Configs [<< /Name (A) >> << /Name (B) /AS [] >>]",
            ),
        ],
    );
}

#[test]
fn adr0150_i4_a_configuration_without_a_name_stops() {
    let stop =
        |name, properties| Case::new(name, layered(properties)).violates(None, 1, NAME, NO_NAME);
    check(
        "0150-name",
        vec![
            stop("D", "/D << >>"),
            stop("not a string", "/D << /Name /D >>"),
            stop(
                "Configs",
                "/D << /Name (D) >> /Configs [<< /Creator (A) >>]",
            ),
        ],
    );
}

#[test]
fn adr0150_i4_i6_a_null_as_and_an_empty_name_are_allowed() {
    check(
        "0150-null-as",
        vec![
            Case::new("AS", layered("/D << /Name (D) /AS null >>")),
            Case::new("Name", layered("/D << /Name () >>")),
        ],
    );
}

#[test]
fn adr0150_i7_unreadable_configurations_are_indeterminate() {
    let stop = |name, properties, reason: &str| {
        Case::new(name, layered(properties)).stops(None, 1, "indeterminate", AS, reason)
    };
    check(
        "0150-no-d",
        vec![
            stop("no D", "", "cannot read D of OCProperties"),
            stop("D", "/D [] ", "cannot read D of OCProperties"),
            stop(
                "Configs",
                "/D << /Name (D) >> /Configs [null]",
                "cannot read Configs of OCProperties",
            ),
        ],
    );
    assert_eq!(findings(&layered(""), NAME)[0].0, Verdict::Indeterminate);
}

#[test]
fn adr0150_i6_a_file_without_layers_writes_the_plates() {
    let parts = Parts {
        layers: "",
        ..Parts::default()
    };
    let pdf = sheet(FILL, "", &parts);
    for rule in [AS, NAME] {
        assert_eq!(findings(&pdf, rule), [(Verdict::NotApplicable, None)]);
    }
    check("0150-no-layers", vec![Case::new("no layers", pdf)]);
}

/// A file whose color space /N is a DeviceN of these names.
fn device_n(names: &str, function: &str, spots: &[&str], content: &str) -> Vec<u8> {
    let inputs = names.split_whitespace().count();
    let colorants: String = spots
        .iter()
        .map(|name| {
            format!(
                "/{name} [/Separation /{name} /DeviceCMYK << /FunctionType 2 /Domain [0 1] \
                 /C0 [0 0 0 0] /C1 [0 1 0 0] /N 1 >>] "
            )
        })
        .collect();
    let function = stream(
        &format!(
            "/FunctionType 4 /Domain [{}] /Range [0 1 0 1 0 1 0 1]",
            "0 1 ".repeat(inputs)
        ),
        function.as_bytes(),
    );
    sheet(
        content,
        &format!("/N [/DeviceN [{names}] /DeviceCMYK 35 0 R << /Colorants << {colorants} >> >>]"),
        &Parts {
            objects: &[function],
            ..Parts::default()
        },
    )
}

#[test]
fn adr0150_i5_repeated_names_stop() {
    let stop = |name, content: &str| {
        let pdf = device_n("/Foil /Foil", "{ pop 0 exch 0 0 }", &["Foil"], content);
        // The resources are an object of no page.
        Case::new(name, pdf).spots(&["Foil"]).violates(
            None,
            3,
            NAMES,
            "DeviceN names Foil more than once",
        )
    };
    check(
        "0150-names",
        vec![
            stop("used", &format!("/N cs .3 1 scn {FILL}")),
            stop("unused", ""),
        ],
    );
    let process = device_n("/Cyan /Cyan /Cyan", "{ pop pop 0 exch 0 0 }", &[], "");
    assert_eq!(
        findings(&process, NAMES),
        [(
            Verdict::Violation,
            Some("DeviceN names Cyan more than once".to_owned())
        )]
    );
}

#[test]
fn adr0150_i5_i6_none_may_repeat_and_names_differ_by_case() {
    check(
        "0150-none",
        vec![
            Case::new(
                "None",
                device_n(
                    "/None /None /Foil",
                    "{ 3 1 roll pop pop 0 exch 0 0 }",
                    &["Foil"],
                    &format!("/N cs 0 0 1 scn {FILL}"),
                ),
            )
            .spots(&["Foil"]),
            Case::new(
                "case",
                device_n(
                    "/Foil /foil",
                    "{ pop 0 exch 0 0 }",
                    &["Foil", "foil"],
                    &format!("/N cs 1 .5 scn {FILL}"),
                ),
            )
            .spots(&["Foil", "foil"]),
        ],
    );
}

#[test]
fn adr0150_i7_rip_check_reports_the_finding_that_stops_the_rip() {
    let mark = annotation(
        "PrinterMark",
        "0 0 60 11",
        &format!("/F 4 {EMPTY_APPEARANCE}"),
    );
    let cases = [
        Case::new("colors", page(&format!("0 0 0 rg {FILL}"))).violates(
            1,
            PAGE,
            DEVICE,
            RGB_IN_CMYK,
        ),
        Case::new(
            "link",
            annotated(BOXES, &annotation("Link", "9 9 20 20", "")),
        )
        .violates(
            1,
            PAGE,
            ANNOTATION,
            "a Link annotation overlaps the BleedBox",
        ),
        Case::new("mark", annotated(BOXES, &mark)).violates(
            1,
            PAGE,
            MARK,
            "a PrinterMark annotation overlaps the TrimBox",
        ),
        Case::new("AS", layered("/D << /Name (D) /AS [] >>")).violates(None, 1, AS, HAS_AS),
        Case::new("Name", layered("/D << >>")).violates(None, 1, NAME, NO_NAME),
        Case::new(
            "names",
            device_n("/Foil /Foil", "{ pop 0 exch 0 0 }", &["Foil"], ""),
        )
        .spots(&["Foil"])
        .violates(None, 3, NAMES, "DeviceN names Foil more than once"),
        Case::new("Rect", annotated(BOXES, "<< /Subtype /Stamp >>")).stops(
            1,
            PAGE,
            "indeterminate",
            ANNOTATION,
            "cannot read the Rect of a Stamp annotation",
        ),
        Case::new("D", layered("")).stops(
            None,
            1,
            "indeterminate",
            AS,
            "cannot read D of OCProperties",
        ),
    ];
    let directory = scratch("0150-rip-check");
    for case in cases {
        case.check_rip(&directory);
        let stop = case.stop.as_ref().unwrap();
        let conformance = input_conformance(&case, &directory);
        let conformance = conformance.object().unwrap();
        assert_eq!(
            conformance["aggregate"].text(),
            Some(stop.verdict),
            "{}",
            case.name
        );
        let agree = conformance["rules"].array().unwrap().iter().any(|rule| {
            let rule = rule.object().unwrap();
            let location = rule.get("location").and_then(json::Value::object);
            let at = |key: &str| location?.get(key)?.integer::<u32>();
            rule["id"].text() == Some(stop.rule)
                && rule["verdict"].text() == Some(stop.verdict)
                && rule.get("reason").and_then(json::Value::text) == Some(&stop.reason)
                && at("page") == stop.page
                && at("object") == Some(stop.object)
        });
        assert!(agree, "{}: {conformance:?}", case.name);
    }
    std::fs::remove_dir_all(directory).unwrap();
}

/// The `inputConformance` of `rip-check` for the inputs in the directory.
fn input_conformance(case: &Case, directory: &Path) -> json::Value {
    let names = ["C", "M", "Y", "K"]
        .into_iter()
        .chain(case.spots.iter().copied());
    let names: Vec<_> = names.map(|name| format!(r#""{name}""#)).collect();
    let plan = format!(
        r#"{{"version":1,"mode":"pdfx4","plates":[{}],"tacPercent":400,"checks":[{{"id":"basics","stage":"input","kind":"plateSet","expected":{}}}]}}"#,
        names.join(","),
        names.len()
    );
    let path = |name| directory.join(name).to_str().unwrap().to_owned();
    std::fs::write(path("plan.json"), plan).unwrap();
    std::fs::create_dir(path("plates")).unwrap();
    let (status, out, err) = shem(&[
        "rip-check",
        &path("book.pdf"),
        "--plates",
        &path("plates.json"),
        "--job",
        &path("job.json"),
        "--plan",
        &path("plan.json"),
        "--output",
        &path("plates"),
    ]);
    assert_eq!((status, err.as_str()), (1, ""), "{}", case.name);
    std::fs::remove_file(path("plan.json")).unwrap();
    std::fs::remove_dir(path("plates")).unwrap();
    let report = json::parse(out.as_bytes()).unwrap();
    report.object().unwrap()["inputConformance"].clone()
}

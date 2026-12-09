//! The `ColorSpace` dictionary of the resources is resolved once for each
//! indirect reference in the rendering, and in the check, of one page
//! (docs/adr/0057).

use super::tests::page_pdf;
use super::{COLOR_SPACE_RESOLUTIONS, check_page_with, render_page_with};
use crate::error::Result;
use crate::font::FontCache;
use crate::pdf::Document;
use crate::raster::Canvas;

/// A color space that a name of the resources can select.
const SEPARATION: &str = "[/Separation /Spot /DeviceCMYK << /FunctionType 2 /Domain [0 1] /C0 [0 0 0 0] /C1 [0 0 0 1] /N 1 >>]";
/// The dictionary of the color spaces, as object 5.
const SPACES: &str = "<< /CS1 [/Separation /Spot /DeviceCMYK << /FunctionType 2 /Domain [0 1] /C0 [0 0 0 0] /C1 [0 0 0 1] /N 1 >>] >>";
const INDIRECT: &str = "/ColorSpace 5 0 R";

/// How many times `f` resolved an indirect `ColorSpace` on this thread.
fn counting<T>(f: impl FnOnce() -> T) -> (T, usize) {
    COLOR_SPACE_RESOLUTIONS.with(|count| count.set(0));
    let out = f();
    (out, COLOR_SPACE_RESOLUTIONS.with(|count| count.get()))
}

/// The check and the rendering of the first page, each with the number of
/// its resolutions.
fn check_and_render(data: &[u8]) -> ((Result<()>, usize), (Result<Canvas>, usize)) {
    let doc = Document::parse(data).unwrap();
    let pages = doc.pages().unwrap();
    let cache = FontCache::new();
    (
        counting(|| check_page_with(&doc, &pages[0], 72, &cache)),
        counting(|| render_page_with(&doc, &pages[0], 72, &cache)),
    )
}

/// The resolutions of the check and of the rendering of a page that draws.
fn resolutions(data: &[u8]) -> (usize, usize) {
    let ((checked, in_check), (rendered, in_render)) = check_and_render(data);
    checked.unwrap();
    rendered.unwrap();
    (in_check, in_render)
}

fn error_of(data: &[u8]) -> String {
    let ((checked, _), (rendered, _)) = check_and_render(data);
    let checked = checked.unwrap_err().to_string();
    assert_eq!(checked, rendered.unwrap_err().to_string());
    checked
}

fn form(resources: &str, content: &str) -> String {
    format!(
        "<< /Type /XObject /Subtype /Form /BBox [0 0 4 4] /Resources << {resources} >> /Length {} >>\nstream\n{content}\nendstream",
        content.len()
    )
}

#[test]
fn adr0057_i1_a_direct_color_space_dictionary_is_not_resolved() {
    let content = "/CS1 cs 1 scn 0 0 2 2 re f";
    let direct = page_pdf(
        "0 0 4 4",
        &format!("/ColorSpace << /CS1 {SEPARATION} >>"),
        content,
        &[],
    );
    let indirect = page_pdf("0 0 4 4", INDIRECT, content, &[SPACES]);
    assert_eq!(resolutions(&direct), (0, 0));
    let (_, (direct, _)) = check_and_render(&direct);
    let (_, (indirect, _)) = check_and_render(&indirect);
    assert!(direct.unwrap() == indirect.unwrap());
}

#[test]
fn adr0057_i1_an_indirect_color_space_without_color_operators_is_not_resolved() {
    let data = page_pdf("0 0 4 4", INDIRECT, "0 0 2 2 re f", &[SPACES]);
    assert_eq!(resolutions(&data), (0, 0));
}

#[test]
fn adr0057_i1_ten_thousand_color_operators_resolve_the_dictionary_once() {
    let content = "0 g 0 G 1 0 0 rg 0 0 0 1 k /DeviceGray cs ".repeat(2_000);
    let data = page_pdf("0 0 4 4", INDIRECT, &content, &[SPACES]);
    assert_eq!(resolutions(&data), (1, 1));
}

#[test]
fn adr0057_i1_ten_thousand_named_color_spaces_resolve_the_dictionary_once() {
    let content = "/CS1 cs /CS1 CS ".repeat(5_000);
    let data = page_pdf("0 0 4 4", INDIRECT, &content, &[SPACES]);
    assert_eq!(resolutions(&data), (1, 1));
}

#[test]
fn adr0057_i1_a_form_placed_4096_times_resolves_its_color_space_once() {
    let content = "/Fm Do ".repeat(4_096);
    let data = page_pdf(
        "0 0 4 4",
        "/XObject << /Fm 6 0 R >>",
        &content,
        &[SPACES, &form(INDIRECT, "0 g /CS1 cs 0 0 1 1 re f")],
    );
    assert_eq!(resolutions(&data), (1, 1));
}

#[test]
fn adr0057_i1_the_page_and_its_forms_share_the_resolved_dictionary() {
    let data = page_pdf(
        "0 0 4 4",
        &format!("{INDIRECT} /XObject << /Fm 6 0 R >>"),
        "0 g /Fm Do /CS1 cs /Fm Do 0 g",
        &[SPACES, &form(INDIRECT, "0 g /CS1 cs 0 0 1 1 re f")],
    );
    assert_eq!(resolutions(&data), (1, 1));
}

#[test]
fn adr0057_i1_two_references_are_resolved_once_each() {
    let data = page_pdf(
        "0 0 4 4",
        &format!("{INDIRECT} /XObject << /Fm 6 0 R >>"),
        "0 g /Fm Do 0 g /Fm Do 0 g",
        &[SPACES, &form("/ColorSpace 7 0 R", "0 g 0 g"), SPACES],
    );
    assert_eq!(resolutions(&data), (2, 2));
}

#[test]
fn adr0057_i1_a_default_color_space_is_the_same_error() {
    for (default, other, operator) in [
        ("DefaultGray", "DeviceRGB", "0 g"),
        ("DefaultRGB", "DeviceGray", "0 0 0 RG"),
        ("DefaultCMYK", "DeviceGray", "/DeviceCMYK cs"),
    ] {
        // A default space of other components is an error (docs/adr/0065).
        let spaces = format!("<< /{default} /{other} >>");
        let content = format!("0 0 1 1 re f {operator} {operator}");
        let direct = page_pdf("0 0 4 4", &format!("/ColorSpace {spaces}"), &content, &[]);
        let indirect = page_pdf("0 0 4 4", INDIRECT, &content, &[&spaces]);
        let error = error_of(&indirect);
        assert_eq!(error, error_of(&direct));
        assert!(error.contains(&format!("{default} of")), "{error}");
        let ((_, in_check), (_, in_render)) = check_and_render(&indirect);
        assert_eq!((in_check, in_render), (1, 1));
    }
}

#[test]
fn adr0057_i1_a_default_color_space_of_another_device_is_no_error() {
    let data = page_pdf(
        "0 0 4 4",
        INDIRECT,
        "0 g 1 0 0 rg 0 g",
        &["<< /DefaultCMYK /DeviceGray >>"],
    );
    assert_eq!(resolutions(&data), (1, 1));
}

#[test]
fn adr0057_i1_a_name_missing_from_the_resources_is_the_same_error() {
    let content = "/Fm Do";
    let xobject = "/XObject << /Fm 6 0 R >>";
    let direct = page_pdf(
        "0 0 4 4",
        xobject,
        content,
        &[
            SPACES,
            &form(
                &format!("/ColorSpace << /CS1 {SEPARATION} >>"),
                "0 g /Nope cs",
            ),
        ],
    );
    let indirect = page_pdf(
        "0 0 4 4",
        xobject,
        content,
        &[SPACES, &form(INDIRECT, "0 g /Nope cs")],
    );
    let error = error_of(&indirect);
    assert_eq!(error, error_of(&direct));
    assert!(
        error.contains("no color space Nope in the resources"),
        "{error}"
    );
}

#[test]
fn adr0057_i1_a_color_space_that_is_not_a_dictionary_is_the_same_error() {
    let data = page_pdf("0 0 4 4", INDIRECT, "0 0 1 1 re f 0 g 0 g", &["[ /X ]"]);
    let error = error_of(&data);
    assert!(error.contains("ColorSpace is not a dictionary"), "{error}");
}

#[test]
fn adr0057_a1_fifty_thousand_color_spaces_and_a_thousand_operators_resolve_once() {
    let spaces: String = (0..50_000).map(|i| format!("/N{i} /DeviceGray ")).collect();
    let data = page_pdf(
        "0 0 4 4",
        INDIRECT,
        &"0 g ".repeat(1_000),
        &[&format!("<< {spaces}>>")],
    );
    assert_eq!(resolutions(&data), (1, 1));
}

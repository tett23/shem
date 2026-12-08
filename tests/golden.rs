//! The images of Golem's PDFs are the same bytes on every machine
//! (docs/adr/0001). CI runs this test on Linux x86-64, Linux aarch64 and
//! macOS aarch64. To make the goldens again after an intended change of
//! the pixels or of the PNG, run it with SHEM_UPDATE_GOLDEN=1.

mod common;

use common::images;
use shem::image::decode;
use shem::png::encode_png;

/// The acceptance criteria that keep the images of before: the goldens of
/// the PNGs and the lists of SHA-256 of tests/common/images.rs, checked
/// once for all of them (docs/adr/0058). The comparisons run in parallel;
/// the message of a failure names the fixture.
#[test]
fn adr0040_a3_adr0041_a2_adr0042_a2_adr0045_a2_adr0046_a3_adr0047_a2_adr0048_a2_adr0049_a2_adr0050_a2_adr0051_a2_adr0052_a2_adr0054_a2_adr0055_a2_existing_images_are_unchanged()
 {
    std::thread::scope(|scope| {
        [
            images::goldens,
            images::goldens_of_the_strokes,
            images::goldens_of_the_figures,
            images::complex_fixtures_are_the_same_bytes,
            images::every_kanikosen_image_is_the_same_bytes_as_before,
        ]
        .into_iter()
        .for_each(|compare| {
            scope.spawn(compare);
        });
    });
}

/// The diff image of the first pages of sample and sample-marks, which also
/// differ in size (docs/adr/0010).
#[test]
fn diff_golden() {
    let read = |name: &str| {
        decode(
            &std::fs::read(format!(
                "{}/tests/golden/{name}.png",
                env!("CARGO_MANIFEST_DIR")
            ))
            .unwrap(),
        )
        .unwrap()
    };
    let d = shem::diff::diff(&read("sample-1"), &read("sample-marks-1"))
        .unwrap()
        .unwrap();
    assert_eq!(images::check("diff-sample-1", &encode_png(&d.image)), None);
}

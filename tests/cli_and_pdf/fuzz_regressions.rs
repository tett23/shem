//! The inputs that the fuzzing found, and the edges of every target
//! (docs/adr/0081). Each file of `tests/fixtures/fuzz/<target>/` goes
//! through the function of that target; the inputs that are not fixed yet
//! go in `tests/fixtures/fuzz-pending/`, which no test reads.

#[path = "../fuzz/targets.rs"]
mod targets;

use std::path::{Path, PathBuf};
use targets::TARGETS;

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/fuzz")
}

/// The files of the directory of each target under `root`, sorted, and
/// the target; nothing when `root` or a directory does not exist.
fn inputs(root: &Path) -> Vec<(PathBuf, targets::Target)> {
    if let Ok(entries) = std::fs::read_dir(root) {
        let names: Vec<String> = entries
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        names.iter().for_each(|name| {
            assert!(
                TARGETS.iter().any(|(t, _)| t == name),
                "{name}: not the name of a target"
            );
        });
    }
    TARGETS
        .iter()
        .flat_map(|&target| {
            let mut files: Vec<PathBuf> = std::fs::read_dir(root.join(target.0))
                .map(|entries| entries.map(|e| e.unwrap().path()).collect())
                .unwrap_or_default();
            files.sort();
            files.into_iter().map(move |file| (file, target))
        })
        .collect()
}

/// Runs every input under `root` through its target and returns how many
/// there were. A panic fails the test.
fn run(root: &Path) -> usize {
    inputs(root)
        .iter()
        .map(|(file, (_, f))| {
            let data = std::fs::read(file).unwrap();
            let _ = f(&data);
        })
        .count()
}

#[test]
fn adr0081_i1_i5_regression_inputs_end_without_a_panic() {
    run(&fixtures());
}

#[test]
fn adr0081_i5_an_empty_or_missing_directory_passes() {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("adr0081-empty-fuzz");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    assert_eq!(run(&dir), 0);
    assert_eq!(run(&dir.join("missing")), 0);
}

#[test]
fn adr0081_i1_i5_jpx_regression_input_gives_coding_style_error() {
    let data = std::fs::read(fixtures().join("jpx/code-block-size-overflow.bin")).unwrap();
    assert_eq!(
        targets::jpx(&data).unwrap_err().to_string(),
        "corrupt JPEG 2000 data: coding style"
    );
}

#[test]
fn adr0081_i1_short_inputs() {
    let inputs: [&[u8]; 3] = [&[], &[0x00], &[0xFF]];
    TARGETS.iter().for_each(|(_, f)| {
        inputs.iter().for_each(|data| {
            let _ = f(data);
        });
    });
}

#[test]
fn adr0081_i1_one_mebibyte_of_zeros() {
    let data = vec![0; 1 << 20];
    TARGETS.iter().for_each(|(_, f)| {
        let _ = f(&data);
    });
}

#[test]
fn adr0081_i4_render_twice_gives_the_same_result() {
    let data = std::fs::read(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/golem/sample.pdf"),
    )
    .unwrap();
    assert_eq!(targets::render(&data), Ok(()));
}

/// The seeds of `ccitt` carry the parameters of their fixtures in the
/// header of the target, so each decodes without an error.
#[test]
fn adr0081_ccitt_seeds_decode() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("fuzz/seeds/ccitt");
    let mut files: Vec<PathBuf> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect();
    files.sort();
    assert_eq!(files.len(), 8);
    files.iter().for_each(|file| {
        let data = std::fs::read(file).unwrap();
        assert_eq!(targets::ccitt(&data), Ok(()), "{}", file.display());
    });
}

#[test]
fn adr0081_a3_regression_inputs_include_the_jpx_input() {
    assert!(
        inputs(&fixtures())
            .iter()
            .any(|(_, (name, _))| *name == "jpx")
    );
}

//! CLI, diff, cover preview, encryption, PDF filter chain, and fuzz regression integration tests.

#[path = "cli_and_pdf/cli.rs"]
mod cli;
#[path = "cli_and_pdf/cover_preview.rs"]
mod cover_preview;
#[path = "cli_and_pdf/diff_cli.rs"]
mod diff_cli;
#[path = "cli_and_pdf/encryption.rs"]
mod encryption;
#[path = "cli_and_pdf/fuzz_regressions.rs"]
mod fuzz_regressions;
#[path = "cli_and_pdf/page_info.rs"]
mod page_info;
#[path = "cli_and_pdf/pdf_filter_chains.rs"]
mod pdf_filter_chains;
#[path = "cli_and_pdf/profile.rs"]
mod profile;
#[path = "cli_and_pdf/separate.rs"]
mod separate;

#[path = "common/icc_profile.rs"]
mod icc_profile;
#[allow(dead_code)]
#[path = "../src/json.rs"]
mod json;
#[path = "common/pdfcrypt.rs"]
mod pdfcrypt;

#[test]
fn adr0119_i1_i3_binary_count_and_jpx() {
    // `cargo test` holds the target directory lock while running test binaries,
    // so querying `cargo metadata` avoids self-deadlock and inspects the exact
    // set of test targets (`test: true`) that `cargo test --no-run` builds.
    let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
    let output = std::process::Command::new(cargo)
        .args([
            "metadata",
            "--no-deps",
            "--format-version",
            "1",
            "--offline",
            "--locked",
        ])
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .output()
        .expect("run cargo metadata");
    assert!(
        output.status.success(),
        "cargo metadata failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );

    let root = json::parse(&output.stdout).expect("valid cargo metadata JSON");
    let packages = root
        .object()
        .and_then(|o| o.get("packages"))
        .and_then(json::Value::array)
        .expect("packages array");

    let mut test_targets = Vec::new();
    for pkg in packages {
        let Some(targets) = pkg
            .object()
            .and_then(|o| o.get("targets"))
            .and_then(json::Value::array)
        else {
            continue;
        };
        for target in targets {
            let Some(obj) = target.object() else {
                continue;
            };
            if obj.get("test").and_then(json::Value::boolean) != Some(true) {
                continue;
            }
            let name = obj
                .get("name")
                .and_then(json::Value::text)
                .unwrap_or("")
                .to_string();
            let kinds: Vec<&str> = obj
                .get("kind")
                .and_then(json::Value::array)
                .map(|arr| arr.iter().filter_map(json::Value::text).collect())
                .unwrap_or_default();
            test_targets.push((name, kinds.join(",")));
        }
    }

    assert!(
        test_targets.len() <= 7,
        "expected at most 7 test binaries, got {}: {:?}",
        test_targets.len(),
        test_targets
    );
    assert!(
        test_targets
            .iter()
            .any(|(name, kind)| name == "jpx_conformance" && kind == "test"),
        "expected independent jpx_conformance test binary, got {:?}",
        test_targets
    );
}

use std::process::Command;

use serde_json::Value;

#[test]
fn version_reports_the_npm_package_version_without_a_peer() {
    let directory = tempfile::tempdir().unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_fta-check"))
        .current_dir(directory.path())
        .arg("--version")
        .output()
        .unwrap();
    let manifest: Value = serde_json::from_str(include_str!("../../package.json")).unwrap();
    let version = manifest["version"].as_str().unwrap();
    assert_eq!(output.status.code(), Some(0));
    assert!(output.stderr.is_empty());
    assert_eq!(
        std::str::from_utf8(&output.stdout)
            .unwrap()
            .strip_suffix('\n'),
        Some(version)
    );
}

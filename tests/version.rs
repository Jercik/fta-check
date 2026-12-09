use std::process::Command;

#[test]
fn version_reports_the_crate_version_without_a_peer() {
    let directory = tempfile::tempdir().unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_fta-check"))
        .current_dir(directory.path())
        .arg("--version")
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(0));
    assert!(output.stderr.is_empty());
    assert_eq!(
        std::str::from_utf8(&output.stdout)
            .unwrap()
            .strip_suffix('\n'),
        Some(env!("CARGO_PKG_VERSION"))
    );
}

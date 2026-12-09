#![cfg(unix)]

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::process::{Command, Output};
use tempfile::tempdir;

fn run_fixture(script: &str, args: &[&str]) -> Output {
    let platform = match (std::env::consts::OS, std::env::consts::ARCH) {
        ("macos", "aarch64") => "aarch64-apple-darwin",
        ("macos", "x86_64") => "x86_64-apple-darwin",
        ("linux", "aarch64") => "aarch64-unknown-linux-musl",
        ("linux", "x86_64") => "x86_64-unknown-linux-musl",
        ("linux", "arm") => "arm-unknown-linux-musleabi",
        other => panic!("unsupported analyzer platform: {other:?}"),
    };
    let root = tempdir().unwrap();
    let peer = root.path().join("node_modules/fta-cli");
    let bin_dir = peer.join("binaries").join(format!("fta-{platform}"));
    fs::create_dir_all(&bin_dir).unwrap();
    fs::write(
        peer.join("package.json"),
        r#"{"name":"fta-cli","version":"3.1.0"}"#,
    )
    .unwrap();
    let binary = bin_dir.join("fta");
    fs::write(&binary, format!("#!/bin/sh\n{script}\n")).unwrap();
    fs::set_permissions(binary, fs::Permissions::from_mode(0o755)).unwrap();
    Command::new(env!("CARGO_BIN_EXE_fta-check"))
        .current_dir(root.path())
        .args(args)
        .output()
        .unwrap()
}

#[test]
fn verbose_success_from_the_installed_peer_is_only_on_stderr() {
    let result = run_fixture("printf '[]'", &["--verbose"]);
    assert_eq!(result.status.code(), Some(0));
    assert!(result.stdout.is_empty());
    assert_eq!(
        result.stderr,
        b"All files pass FTA threshold check (threshold: 60)\n"
    );
}

#[test]
fn prints_findings_only_after_fta_succeeds_with_a_complete_report() {
    let result = run_fixture(
        r#"printf '%s' '[{"fta_score":61,"file_name":"sample.ts","assessment":"Needs improvement","cyclo":3,"line_count":19,"halstead":{"uniq_operators":1,"uniq_operands":1,"total_operators":1,"total_operands":1,"volume":3,"difficulty":2,"bugs":0}}]'"#,
        &[],
    );
    assert_eq!(result.status.code(), Some(1));
    assert!(result.stdout.is_empty());
    let report = String::from_utf8(result.stderr).unwrap();
    assert!(report.contains("X sample.ts\n   FTA Score: 61.00 (Needs improvement)"));
    assert!(report.ends_with("Found 1 file(s) exceeding threshold of 60\n"));
}

#[test]
fn an_unfinished_report_is_not_a_verdict() {
    let result = run_fixture("printf '['; printf 'analyzer interrupted' >&2; exit 1", &[]);
    assert_eq!(result.status.code(), Some(2));
    assert!(result.stdout.is_empty());
    assert_eq!(
        result.stderr,
        b"Error: FTA CLI failed with exit code 1: analyzer interrupted\n"
    );
}

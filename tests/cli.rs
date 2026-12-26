#![cfg(unix)]

#[path = "fixtures/analyzer.rs"]
mod analyzer;

#[path = "fixtures/pipe.rs"]
mod pipe;

use std::fs;
use std::os::unix::fs::symlink;
use std::path::Path;
use std::process::{Command, Output};
use tempfile::tempdir;

fn run_fixture(script: &str, args: &[&str]) -> Output {
    run_configured(script, |command| {
        command.args(args);
    })
}

fn run_configured(script: &str, configure: impl FnOnce(&mut Command)) -> Output {
    let root = tempdir().unwrap();
    run_in(root.path(), script, configure)
}

fn run_in(root: &Path, script: &str, configure: impl FnOnce(&mut Command)) -> Output {
    let platform = match (std::env::consts::OS, std::env::consts::ARCH) {
        ("macos", "aarch64") => "aarch64-apple-darwin",
        ("macos", "x86_64") => "x86_64-apple-darwin",
        ("linux", "aarch64") => "aarch64-unknown-linux-musl",
        ("linux", "x86_64") => "x86_64-unknown-linux-musl",
        ("linux", "arm") => "arm-unknown-linux-musleabi",
        other => panic!("unsupported analyzer platform: {other:?}"),
    };
    let peer = root.join("node_modules/fta-cli");
    let bin_dir = peer.join("binaries").join(format!("fta-{platform}"));
    fs::create_dir_all(&bin_dir).unwrap();
    fs::write(
        peer.join("package.json"),
        r#"{"name":"fta-cli","version":"3.1.0"}"#,
    )
    .unwrap();
    let binary = bin_dir.join("fta");
    analyzer::install(&binary, script);
    let mut command = Command::new(env!("CARGO_BIN_EXE_fta-check"));
    command.current_dir(root);
    configure(&mut command);
    command.output().unwrap()
}

#[test]
fn fta_check_returns_2_on_analyzer_failure_when_stderr_is_closed() {
    let output = run_configured("exit 7", |command| {
        command.stderr(pipe::disconnected_writer());
    });
    assert_eq!(output.status.code(), Some(2));
    assert!(output.stdout.is_empty());
}

#[test]
fn a_usage_error_keeps_its_status_when_stderr_is_closed() {
    let output = Command::new(env!("CARGO_BIN_EXE_fta-check"))
        .arg("--unknown")
        .stderr(pipe::disconnected_writer())
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2));
    assert!(output.stdout.is_empty());
}

#[test]
fn verbose_success_requires_writable_stderr() {
    let output = run_configured("printf '[]'", |command| {
        command
            .arg("--verbose")
            .stderr(fs::File::open("/dev/null").unwrap());
    });
    assert_eq!(output.status.code(), Some(2));
    assert!(output.stdout.is_empty());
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

const PRINT_FINDING: &str = r#"printf '%s' '[{"fta_score":61,"file_name":"sample.ts","assessment":"Needs improvement","cyclo":3,"line_count":19,"halstead":{"uniq_operators":1,"uniq_operands":1,"total_operators":1,"total_operands":1,"volume":3,"difficulty":2,"bugs":0}}]'"#;

#[test]
fn prints_findings_only_after_fta_succeeds_with_a_complete_report() {
    let result = run_fixture(PRINT_FINDING, &[]);
    assert_eq!(result.status.code(), Some(1));
    assert!(result.stdout.is_empty());
    let report = String::from_utf8(result.stderr).unwrap();
    assert!(report.contains("X sample.ts\n   FTA Score: 61.00 (Needs improvement)"));
    assert!(report.ends_with("Found 1 file(s) exceeding threshold of 60\n"));
}

#[test]
fn withholds_findings_when_the_analyzer_fails_after_printing_a_complete_report() {
    let result = run_fixture(
        &format!("{PRINT_FINDING}; printf 'analysis failed' >&2; exit 7"),
        &[],
    );
    assert_eq!(result.status.code(), Some(2));
    assert!(result.stdout.is_empty());
    assert_eq!(
        result.stderr,
        b"Error: FTA CLI failed with exit code 7: analysis failed\n"
    );
}

fn check_short_file(directory: &Path) -> Output {
    let root = tempdir().unwrap();
    let result = run_in(
        root.path(),
        &format!(
            r#"cp "$3" config-used.json || exit 1
{PRINT_FINDING}"#
        ),
        |command| {
            command.arg(directory);
        },
    );
    let config = fs::read(root.path().join("config-used.json")).unwrap();
    let settings: serde_json::Value = serde_json::from_slice(&config).unwrap();
    assert_eq!(settings["exclude_under"], 0);
    result
}

#[test]
fn follows_symlinks_before_parent_components_for_config_and_reported_files() {
    let project = tempdir().unwrap();
    let root = project.path();
    fs::create_dir_all(root.join("app/lib")).unwrap();
    fs::create_dir(root.join("app/src")).unwrap();
    fs::create_dir(root.join("mirror")).unwrap();
    symlink("../app/lib", root.join("mirror/lib")).unwrap();
    fs::write(root.join("mirror/fta.json"), r#"{"exclude_under":30}"#).unwrap();
    fs::write(root.join("app/src/fta.json"), r#"{"exclude_under":0}"#).unwrap();
    fs::write(root.join("app/src/sample.ts"), "export const total = 5;").unwrap();

    let result = check_short_file(&root.join("mirror/lib/../src"));
    assert_eq!(result.status.code(), Some(1));
    let report = String::from_utf8(result.stderr).unwrap();
    let file = report
        .lines()
        .find_map(|line| line.strip_prefix("X "))
        .unwrap();
    assert_eq!(fs::read_to_string(file).unwrap(), "export const total = 5;");
}

#[test]
fn unrelated_parent_traversals_preserve_the_linking_projects_config() {
    let project = tempdir().unwrap();
    let root = project.path();
    fs::create_dir(root.join("plain")).unwrap();
    fs::create_dir(root.join("project")).unwrap();
    fs::create_dir_all(root.join("external/src/child")).unwrap();
    symlink("../external/src", root.join("project/src")).unwrap();
    symlink("child", root.join("external/src/alias")).unwrap();
    fs::write(root.join("project/fta.json"), r#"{"exclude_under":0}"#).unwrap();
    fs::write(root.join("external/fta.json"), r#"{"exclude_under":30}"#).unwrap();

    let direct = check_short_file(&root.join("project/src"));
    let prefix = check_short_file(&root.join("plain/../project/src"));
    let suffix = check_short_file(&root.join("project/src/child/.."));
    let linked_child = check_short_file(&root.join("project/src/alias/.."));
    assert_eq!(direct.status.code(), Some(1));
    assert_eq!(prefix.status.code(), Some(1));
    let report = String::from_utf8(prefix.stderr).unwrap();
    assert!(report.contains("/project/src/sample.ts\n   FTA Score: 61.00 (Needs improvement)"));
    assert_eq!(suffix.status.code(), Some(1));
    let report = String::from_utf8(suffix.stderr).unwrap();
    assert!(report.contains("/project/src/sample.ts\n   FTA Score: 61.00 (Needs improvement)"));
    assert_eq!(linked_child.status.code(), Some(1));
    let report = String::from_utf8(linked_child.stderr).unwrap();
    assert!(report.contains("/project/src/sample.ts\n   FTA Score: 61.00 (Needs improvement)"));
}

#[test]
fn follows_a_second_link_after_resolving_a_parent_in_the_first_target() {
    let project = tempdir().unwrap();
    let root = project.path();
    fs::create_dir(root.join("plain")).unwrap();
    fs::create_dir_all(root.join("app/child")).unwrap();
    symlink("plain/../alias", root.join("chain")).unwrap();
    symlink("app/child", root.join("alias")).unwrap();
    fs::write(root.join("fta.json"), r#"{"exclude_under":30}"#).unwrap();
    fs::write(root.join("app/fta.json"), r#"{"exclude_under":0}"#).unwrap();

    let result = check_short_file(&root.join("chain/.."));
    assert_eq!(result.status.code(), Some(1));
    let report = String::from_utf8(result.stderr).unwrap();
    assert!(report.contains("/app/sample.ts\n   FTA Score: 61.00 (Needs improvement)"));
}

#[test]
fn a_parent_component_cannot_traverse_a_regular_file() {
    let project = tempdir().unwrap();
    fs::write(project.path().join("input.ts"), "").unwrap();
    let directory = project.path().join("input.ts/..");
    let result = run_fixture("printf '[]'", &[directory.to_str().unwrap()]);
    assert_eq!(result.status.code(), Some(2));
    let error = String::from_utf8(result.stderr).unwrap();
    assert!(error.contains("input.ts/.."));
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

#[test]
fn rejects_an_unfinished_report_even_if_the_analyzer_exits_successfully() {
    let result = run_fixture("printf '['", &[]);
    assert_eq!(result.status.code(), Some(2));
    assert!(result.stdout.is_empty());
    let error = String::from_utf8(result.stderr).unwrap();
    assert!(error.starts_with("Error: FTA CLI printed output that is not JSON: SyntaxError:"));
    assert!(!error.contains("FTA Score Violations"));
    assert!(!error.contains("exceeding threshold"));
}

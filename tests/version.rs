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

#[test]
fn help_reports_a_read_only_stdout() {
    let file = tempfile::NamedTempFile::new().unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_fta-check"))
        .arg("--help")
        .stdout(std::fs::File::open(file.path()).unwrap())
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2));
    assert!(
        output
            .stderr
            .starts_with(b"Error: Cannot write to stdout: ")
    );
}

fn assert_closed_pipe(flag: &str) {
    let (reader, writer) = std::io::pipe().unwrap();
    drop(reader);
    let output = Command::new(env!("CARGO_BIN_EXE_fta-check"))
        .arg(flag)
        .stdout(writer)
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(141));
    assert!(output.stderr.is_empty());
}

#[test]
fn help_exits_with_the_closed_pipe_status_when_its_reader_is_gone() {
    assert_closed_pipe("--help");
}

#[test]
fn version_exits_with_the_closed_pipe_status_when_its_reader_is_gone() {
    assert_closed_pipe("--version");
}

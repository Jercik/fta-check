#[cfg(all(test, unix))]
#[path = "../tests/fixtures/analyzer.rs"]
mod analyzer;

use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread;

use serde_json::Value;
use tempfile::NamedTempFile;

use crate::analysis_directory::AnalysisDirectory;
use crate::report::{self, ReadError, Violation};

pub fn check(
    binary: &Path,
    directory: &AnalysisDirectory,
    config: Option<&Path>,
    threshold: f64,
) -> Result<Vec<Violation>, String> {
    let config_file = temporary_config(directory, config)?;
    let mut child = Command::new(binary)
        .arg("--json")
        .arg("--config-path")
        .arg(config_file.path())
        .arg("--")
        .arg(directory.operand())
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| match error.kind() {
            io::ErrorKind::NotFound => format!("FTA binary not found at {}", binary.display()),
            _ => format!("Failed to execute FTA CLI at {}: {error}", binary.display()),
        })?;

    let stdout = child.stdout.take().expect("piped stdout");
    let stderr = child.stderr.take().expect("piped stderr");
    let stderr_reader = thread::Builder::new()
        .spawn(move || read_stderr(stderr))
        .map_err(|error| reader_start_failure(error, &mut child))?;

    let report = read_report(stdout, threshold);
    let status = child.wait();
    let diagnostics = stderr_reader.join();
    finish(status, diagnostics, report)
}

trait AnalyzerProcess {
    fn kill(&mut self) -> io::Result<()>;
    fn wait(&mut self) -> io::Result<()>;
}

impl AnalyzerProcess for std::process::Child {
    fn kill(&mut self) -> io::Result<()> {
        self.kill()
    }
    fn wait(&mut self) -> io::Result<()> {
        self.wait().map(|_| ())
    }
}

fn reader_start_failure(error: io::Error, child: &mut impl AnalyzerProcess) -> String {
    let reason = format!("Cannot start FTA stderr reader: {error}");
    if let Err(error) = child.kill() {
        return format!("{reason}; cannot stop FTA: {error}");
    }
    match child.wait() {
        Ok(()) => reason,
        Err(error) => format!("{reason}; cannot wait for FTA: {error}"),
    }
}

struct Capture<T, E = io::Error> {
    prefix: Vec<u8>,
    result: Result<T, E>,
    drain: io::Result<()>,
}

fn capture<T, E: From<io::Error>>(
    mut pipe: impl Read,
    consume: impl FnOnce(&mut dyn Read) -> Result<T, E>,
) -> Capture<T, E> {
    let mut prefix = Vec::new();
    let result = pipe
        .by_ref()
        .take(CAPTURE_SIZE as u64)
        .read_to_end(&mut prefix)
        .map_err(E::from)
        .and_then(|_| consume(&mut prefix.as_slice().chain(&mut pipe)));
    // Let FTA finish writing even after a read or parse error so its exit status and diagnostics take precedence.
    let drain = io::copy(&mut pipe, &mut io::sink()).map(|_| ());
    Capture {
        prefix,
        result,
        drain,
    }
}

fn read_stderr(stderr: impl Read) -> Capture<()> {
    capture(stderr, |_| Ok(()))
}

fn read_report(stdout: impl Read, threshold: f64) -> Capture<Vec<Violation>, ReadError> {
    capture(stdout, |reader| report::read(reader, threshold))
}

fn finish(
    status: io::Result<std::process::ExitStatus>,
    stderr: thread::Result<Capture<()>>,
    stdout: Capture<Vec<Violation>, ReadError>,
) -> Result<Vec<Violation>, String> {
    let analyzer_succeeded = status.as_ref().is_ok_and(|exit| exit.success());
    let mut failures = Vec::new();
    match status {
        Ok(status) if status.success() => {}
        Ok(status) => {
            let mut reason = match status.code() {
                Some(code) => format!("FTA CLI failed with exit code {code}"),
                None => format!("FTA CLI terminated: {status}"),
            };
            let detail = match &stderr {
                Ok(capture) => diagnostic_text(&capture.prefix),
                Err(_) => String::new(),
            };
            let detail = if detail.is_empty() {
                diagnostic_text(&stdout.prefix)
            } else {
                detail
            };
            if !detail.is_empty() {
                reason.push_str(": ");
                reason.push_str(&detail);
            }
            failures.push(reason);
        }
        Err(error) => failures.push(format!("Cannot wait for FTA: {error}")),
    }
    match stderr {
        Err(_) => failures.push("FTA stderr reader panicked".into()),
        Ok(capture) => {
            if let Err(error) = capture.result {
                failures.push(format!("Cannot read FTA stderr: {error}"));
            }
            if let Err(error) = capture.drain {
                failures.push(format!("Cannot drain FTA stderr: {error}"));
            }
        }
    }
    let violations = match stdout.result {
        Ok(violations) => Some(violations),
        Err(error) => {
            match error {
                ReadError::Io(error) => failures.push(format!("Cannot read FTA stdout: {error}")),
                ReadError::Invalid(reason) if analyzer_succeeded => failures.push(reason),
                ReadError::Invalid(_) => {}
            }
            None
        }
    };
    if let Err(error) = stdout.drain {
        failures.push(format!("Cannot drain FTA stdout: {error}"));
    }
    match violations {
        Some(violations) if failures.is_empty() => Ok(violations),
        _ => Err(failures.join("; ")),
    }
}

const DIAGNOSTIC_LIMIT: usize = 8 * 1024;
const CAPTURE_SIZE: usize = DIAGNOSTIC_LIMIT + 1;

fn diagnostic_text(prefix: &[u8]) -> String {
    let shown = prefix.get(..DIAGNOSTIC_LIMIT).unwrap_or(prefix);
    let text = String::from_utf8_lossy(shown);
    let text = text.trim();
    if !text.is_empty() && prefix.len() > DIAGNOSTIC_LIMIT {
        format!("{text}… (output truncated)")
    } else {
        text.to_owned()
    }
}

fn temporary_config(
    directory: &AnalysisDirectory,
    config: Option<&Path>,
) -> Result<NamedTempFile, String> {
    let selected = match config {
        Some(path) => Some(path.to_owned()),
        None => nearest_config(directory)?,
    };
    let mut settings = crate::bundled::default_config();
    if let Some(path) = selected {
        let contents =
            fs::read(&path).map_err(|error| format!("Cannot read {}: {error}", path.display()))?;
        let value: Value = serde_json::from_slice(&contents)
            .map_err(|error| format!("Invalid JSON in {}: {error}", path.display()))?;
        let Value::Object(overrides) = value else {
            return Err(format!("Expected a JSON object in {}", path.display()));
        };
        settings.extend(overrides);
    }

    let file = tempfile::Builder::new()
        .prefix("fta-check-")
        .suffix(".json")
        .tempfile()
        .map_err(|error| format!("Cannot create temporary FTA configuration: {error}"))?;
    serde_json::to_writer(file.as_file(), &settings)
        .map_err(|error| format!("Cannot write {}: {error}", file.path().display()))?;
    Ok(file)
}

fn nearest_config(directory: &AnalysisDirectory) -> Result<Option<PathBuf>, String> {
    for ancestor in directory.ancestors() {
        let path = ancestor.join("fta.json");
        if path
            .try_exists()
            .map_err(|error| format!("Cannot access {}: {error}", path.display()))?
        {
            return Ok(Some(path));
        }
    }
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use tempfile::tempdir;

    enum CleanupFailure {
        Kill,
        Wait,
    }

    impl AnalyzerProcess for CleanupFailure {
        fn kill(&mut self) -> io::Result<()> {
            match self {
                Self::Kill => Err(io::Error::other("permission denied")),
                Self::Wait => Ok(()),
            }
        }
        fn wait(&mut self) -> io::Result<()> {
            match self {
                Self::Kill => panic!("must not wait for a running analyzer"),
                Self::Wait => Err(io::Error::other("status unavailable")),
            }
        }
    }

    #[test]
    fn a_reader_start_failure_includes_a_failed_stop() {
        assert_eq!(
            reader_start_failure(
                io::Error::other("thread unavailable"),
                &mut CleanupFailure::Kill
            ),
            "Cannot start FTA stderr reader: thread unavailable; cannot stop FTA: permission denied"
        );
    }

    #[test]
    fn a_failed_wait_after_stopping_fta_names_the_failed_operation() {
        assert_eq!(
            reader_start_failure(
                io::Error::other("thread unavailable"),
                &mut CleanupFailure::Wait
            ),
            "Cannot start FTA stderr reader: thread unavailable; cannot wait for FTA: status unavailable"
        );
    }

    fn read_effective(directory: &Path, config: Option<&Path>) -> Value {
        let directory = AnalysisDirectory::resolve(directory.to_owned()).unwrap();
        let file = temporary_config(&directory, config).unwrap();
        serde_json::from_slice(&fs::read(file.path()).unwrap()).unwrap()
    }

    #[test]
    fn applies_the_nearest_config_only_and_preserves_unknown_settings() {
        let scratch = tempdir().unwrap();
        let package = scratch.path().join("package");
        let project = package.join("src");
        fs::create_dir_all(&project).unwrap();
        fs::write(scratch.path().join("fta.json"), r#"{"score_cap":9}"#).unwrap();
        fs::write(
            package.join("fta.json"),
            r#"{"future_setting":{"enabled":false}}"#,
        )
        .unwrap();
        assert_eq!(
            read_effective(&project, None),
            json!({"future_setting":{"enabled":false},"exclude_filenames":["*.test.{ts,tsx}"]})
        );
    }

    #[test]
    fn skips_config_in_a_directory_left_through_dot_dot() {
        let scratch = tempdir().unwrap();
        let root = scratch.path();
        fs::create_dir_all(root.join("project/a")).unwrap();
        fs::create_dir(root.join("project/b")).unwrap();
        fs::write(root.join("project/a/fta.json"), r#"{"exclude_under":30}"#).unwrap();
        fs::write(root.join("fta.json"), r#"{"exclude_under":0}"#).unwrap();

        assert_eq!(
            read_effective(&root.join("project/a/../b"), None),
            json!({"exclude_under":0,"exclude_filenames":["*.test.{ts,tsx}"]})
        );
    }

    #[test]
    fn empty_explicit_config_keeps_the_default_filename_exclusions() {
        let scratch = tempdir().unwrap();
        let config = scratch.path().join("custom.json");
        fs::write(&config, "{}").unwrap();
        assert_eq!(
            read_effective(scratch.path(), Some(&config)),
            json!({"exclude_filenames":["*.test.{ts,tsx}"]})
        );
    }

    #[test]
    fn explicit_config_replaces_defaults_and_ignores_nearer_config() {
        let scratch = tempdir().unwrap();
        fs::write(scratch.path().join("fta.json"), "invalid").unwrap();
        let config = scratch.path().join("custom.json");
        fs::write(&config, r#"{"exclude_filenames":[]}"#).unwrap();
        assert_eq!(
            read_effective(scratch.path(), Some(&config)),
            json!({"exclude_filenames":[]})
        );
    }

    #[cfg(unix)]
    mod subprocess {
        use super::*;
        use std::os::unix::process::ExitStatusExt;

        struct ReadFailure(std::vec::IntoIter<io::Error>);

        fn read_failure() -> ReadFailure {
            ReadFailure(vec![io::Error::other("read failed")].into_iter())
        }

        impl Read for ReadFailure {
            fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
                match self.0.next() {
                    Some(error) => Err(error),
                    None => Ok(0),
                }
            }
        }

        fn padded_prefix(text: &[u8]) -> impl Read {
            let padding = CAPTURE_SIZE - text.len();
            text.chain(io::repeat(b' ').take(padding as u64))
        }

        #[test]
        fn a_valid_report_cannot_hide_a_failed_stderr_drain_after_a_successful_exit() {
            let result = finish(
                Ok(std::process::ExitStatus::from_raw(0)),
                Ok(read_stderr(padded_prefix(b"").chain(read_failure()))),
                read_report(b"[]".as_slice(), 60.0),
            );
            assert_eq!(result.unwrap_err(), "Cannot drain FTA stderr: read failed");
        }

        #[test]
        fn a_failed_prefix_read_does_not_skip_the_drain() {
            let input = ReadFailure(
                vec![
                    io::Error::other("prefix failed"),
                    io::Error::other("drain failed"),
                ]
                .into_iter(),
            );
            let result = finish(
                Ok(std::process::ExitStatus::from_raw(0)),
                Ok(read_stderr(io::empty())),
                read_report(input, 60.0),
            );
            assert_eq!(
                result.unwrap_err(),
                "Cannot read FTA stdout: prefix failed; Cannot drain FTA stdout: drain failed"
            );
        }

        #[test]
        fn a_failed_analyzer_does_not_hide_unreadable_stdout() {
            let result = finish(
                Ok(std::process::ExitStatus::from_raw(256)),
                Ok(read_stderr(b"interrupted".as_slice())),
                read_report(
                    padded_prefix(b"").chain(ReadFailure(
                        vec![
                            io::Error::other("parse read failed"),
                            io::Error::other("drain failed"),
                        ]
                        .into_iter(),
                    )),
                    60.0,
                ),
            );
            assert_eq!(
                result.unwrap_err(),
                "FTA CLI failed with exit code 1: interrupted; Cannot read FTA stdout: parse read failed; Cannot drain FTA stdout: drain failed"
            );
        }

        #[test]
        fn missing_diagnostics_are_distinct_from_unreadable_stdout() {
            let result = finish(
                Ok(std::process::ExitStatus::from_raw(256)),
                Ok(read_stderr(io::empty())),
                read_report(read_failure(), 60.0),
            );
            assert_eq!(
                result.unwrap_err(),
                "FTA CLI failed with exit code 1; Cannot read FTA stdout: read failed"
            );
        }

        #[test]
        fn a_failed_drain_preserves_the_analyzer_diagnostic() {
            let result = finish(
                Ok(std::process::ExitStatus::from_raw(256)),
                Ok(read_stderr(io::empty())),
                read_report(padded_prefix(b"bad file").chain(read_failure()), 60.0),
            );
            assert_eq!(
                result.unwrap_err(),
                "FTA CLI failed with exit code 1: bad file… (output truncated); Cannot drain FTA stdout: read failed"
            );
        }

        #[test]
        fn a_reader_panic_preserves_the_stdout_diagnostic() {
            let result = finish(
                Ok(std::process::ExitStatus::from_raw(256)),
                Err(Box::new("reader failure")),
                read_report(b"bad file".as_slice(), 60.0),
            );
            assert_eq!(
                result.unwrap_err(),
                "FTA CLI failed with exit code 1: bad file; FTA stderr reader panicked"
            );
        }

        #[test]
        fn a_successful_exit_reports_invalid_json_and_both_stderr_read_and_stdout_drain_errors() {
            let error = finish(
                Ok(std::process::ExitStatus::from_raw(0)),
                Ok(read_stderr(read_failure())),
                read_report(padded_prefix(b"bad file").chain(read_failure()), 60.0),
            )
            .unwrap_err();
            assert!(
                error.contains("Cannot drain FTA stdout: read failed"),
                "{error}"
            );
            assert!(
                error.contains("Cannot read FTA stderr: read failed"),
                "{error}"
            );
            assert!(
                error.contains("FTA CLI printed output that is not JSON"),
                "{error}"
            );
        }

        #[test]
        fn a_failed_stderr_read_preserves_the_exit_reason() {
            let result = finish(
                Ok(std::process::ExitStatus::from_raw(256)),
                Ok(read_stderr(read_failure())),
                read_report(b"".as_slice(), 60.0),
            );
            assert_eq!(
                result.unwrap_err(),
                "FTA CLI failed with exit code 1; Cannot read FTA stderr: read failed"
            );
        }

        #[test]
        fn a_failed_wait_does_not_hide_unreadable_stdout() {
            let result = finish(
                Err(io::Error::other("wait failed")),
                Ok(read_stderr(io::empty())),
                read_report(read_failure(), 60.0),
            );
            assert_eq!(
                result.unwrap_err(),
                "Cannot wait for FTA: wait failed; Cannot read FTA stdout: read failed"
            );
        }

        fn run_fixture(script: &str, directory: &Path) -> Result<Vec<Violation>, String> {
            let binary = directory.join("fake analyzer");
            analyzer::install(&binary, &format!("set -eu\n{script}\n"));
            let directory = AnalysisDirectory::resolve(directory.to_owned())?;
            check(&binary, &directory, None, 60.0)
        }

        #[test]
        fn preserves_spaces_and_removes_the_temporary_configuration() {
            let scratch = tempdir().unwrap();
            let project = scratch.path().join("project dir");
            fs::create_dir(&project).unwrap();
            fs::write(project.join("input.ts"), "").unwrap();
            run_fixture(
                r#"test -f "$5/input.ts"
                   test -f "$3"
                   printf '%s' "$3" >"$5/config-used"
                   printf '[]'"#,
                &project,
            )
            .unwrap();
            let path = fs::read_to_string(project.join("config-used")).unwrap();
            assert!(!Path::new(&path).exists());
        }

        #[test]
        fn stdout_only_failure_is_preserved_instead_of_the_parse_error() {
            let scratch = tempdir().unwrap();
            let failure = run_fixture("printf 'cannot analyze file'; exit 3", scratch.path());
            assert_eq!(
                failure.err().as_deref(),
                Some("FTA CLI failed with exit code 3: cannot analyze file")
            );
        }
    }
}

use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread;

use serde_json::Value;
use tempfile::NamedTempFile;

use crate::analysis_directory::AnalysisDirectory;
use crate::report::{self, Violation};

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

    let mut stdout = child.stdout.take().expect("piped stdout");
    let mut stderr = child.stderr.take().expect("piped stderr");
    let stderr_reader = thread::Builder::new()
        .spawn(move || {
            let prefix = diagnostic_prefix(&mut stderr)?;
            io::copy(&mut stderr, &mut io::sink())?;
            Ok::<_, io::Error>(prefix)
        })
        .map_err(|error| {
            let _ = child.kill();
            let _ = child.wait();
            format!("Cannot start FTA stderr reader: {error}")
        })?;

    let stdout_prefix = diagnostic_prefix(&mut stdout);
    let parsed = match &stdout_prefix {
        Ok(prefix) => report::read(prefix.as_slice().chain(&mut stdout), threshold),
        Err(error) => Err(format!("Cannot read FTA stdout: {error}")),
    };
    // A parse error may leave the pipe full. FTA must finish so its exit status
    // and diagnostics take precedence over a malformed or incomplete report.
    let drained = io::copy(&mut stdout, &mut io::sink());
    drop(stdout);
    let status = child
        .wait()
        .map_err(|error| format!("Cannot wait for FTA: {error}"));
    let stderr_prefix = stderr_reader
        .join()
        .map_err(|_| "FTA stderr reader panicked".to_owned())?
        .map_err(|error| format!("Cannot read FTA stderr: {error}"))?;
    let status = status?;
    if !status.success() {
        let stderr_text = diagnostic_text(&stderr_prefix);
        let detail = if stderr_text.is_empty() {
            stdout_prefix
                .as_deref()
                .map(diagnostic_text)
                .unwrap_or_default()
        } else {
            stderr_text
        };
        let mut message = match status.code() {
            Some(code) => format!("FTA CLI failed with exit code {code}"),
            None => format!("FTA CLI terminated: {status}"),
        };
        if !detail.is_empty() {
            message.push_str(": ");
            message.push_str(&detail);
        }
        return Err(message);
    }
    drained.map_err(|error| format!("Cannot read FTA stdout: {error}"))?;
    parsed
}

const DIAGNOSTIC_LIMIT: usize = 8 * 1024;

fn diagnostic_prefix(reader: &mut impl Read) -> io::Result<Vec<u8>> {
    let mut prefix = Vec::new();
    reader
        .take(DIAGNOSTIC_LIMIT as u64 + 1)
        .read_to_end(&mut prefix)?;
    Ok(prefix)
}

fn diagnostic_text(prefix: &[u8]) -> String {
    if let Some((head, rest)) = prefix.split_at_checked(DIAGNOSTIC_LIMIT)
        && !rest.is_empty()
    {
        let first = String::from_utf8_lossy(head);
        format!("{}… (output truncated)", first.trim())
    } else {
        String::from_utf8_lossy(prefix).trim().to_owned()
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
        use std::os::unix::fs::PermissionsExt;

        fn run_fixture(script: &str, directory: &Path) -> Result<Vec<Violation>, String> {
            let binary = directory.join("fake analyzer");
            fs::write(&binary, format!("#!/bin/sh\nset -eu\n{script}\n")).unwrap();
            fs::set_permissions(&binary, fs::Permissions::from_mode(0o755)).unwrap();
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
        fn stderr_failure_wins_over_the_report_parse_error() {
            let scratch = tempdir().unwrap();
            let failure = run_fixture(
                "printf 'incomplete report'; printf 'cannot analyze file' >&2; exit 3",
                scratch.path(),
            );
            assert_eq!(
                failure.err().as_deref(),
                Some("FTA CLI failed with exit code 3: cannot analyze file")
            );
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

        #[test]
        fn a_report_does_not_override_an_unsuccessful_exit() {
            let scratch = tempdir().unwrap();
            let failure = run_fixture("printf '[]'; exit 7", scratch.path());
            assert_eq!(
                failure.err().as_deref(),
                Some("FTA CLI failed with exit code 7: []")
            );
        }
    }
}

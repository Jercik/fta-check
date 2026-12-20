use std::collections::{BTreeMap, BTreeSet};

#[test]
fn plain_clippy_denies_debugging_and_placeholder_macros_and_matches_generated_checks() {
    let manifest: toml::Table = toml::from_str(include_str!("../Cargo.toml")).unwrap();
    let denied: BTreeSet<_> = manifest["lints"]["clippy"]
        .as_table()
        .unwrap()
        .iter()
        .filter(|(_, level)| level.as_str() == Some("deny"))
        .map(|(name, _)| name.as_str())
        .collect();
    const REQUIRED_MACRO_LINTS: [&str; 3] = ["dbg_macro", "todo", "unimplemented"];
    assert!(BTreeSet::from(REQUIRED_MACRO_LINTS).is_subset(&denied));
    assert_eq!(
        lint_differences(&denied, include_str!("../.githooks/pre-commit")),
        []
    );
    assert_eq!(
        lint_differences(&denied, include_str!("../.forgejo/workflows/lint.yml")),
        []
    );
}

#[derive(Debug, PartialEq)]
enum LintDifference<'a> {
    MissingFromCommand { command: &'a str, lint: String },
    MissingFromManifest { command: &'a str, lint: String },
}

fn canonical_lint_name(name: &str) -> String {
    name.replace('-', "_")
}

fn denied_lints(command: &str) -> Option<BTreeSet<String>> {
    enum Level {
        Deny,
        Forbid,
        ForceWarn,
        WarnOrAllow,
    }

    let args = shlex::split(command).expect("invalid Clippy command");
    let mut levels = BTreeMap::new();
    let separator = args.iter().position(|arg| arg == "--")?;
    for pair in args[separator..].windows(2) {
        let Some((prefix, lint)) = pair[1].split_once("clippy::") else {
            continue;
        };
        let flag = match prefix {
            "" => pair[0].as_str(),
            long if long.starts_with("--") => {
                let Some(flag) = long.strip_suffix('=') else {
                    continue;
                };
                flag
            }
            short => short,
        };
        let level = match flag {
            "-D" | "--deny" => Level::Deny,
            "-F" | "--forbid" => Level::Forbid,
            "--force-warn" => Level::ForceWarn,
            "-A" | "-W" | "--allow" | "--warn" => Level::WarnOrAllow,
            _ => continue,
        };
        let name = canonical_lint_name(lint);
        if !matches!(levels.get(&name), Some(Level::Forbid | Level::ForceWarn)) {
            levels.insert(name, level);
        }
    }
    Some(
        levels
            .into_iter()
            .filter(|(_, level)| matches!(level, Level::Deny | Level::Forbid))
            .map(|(name, _)| name)
            .collect(),
    )
}

fn lint_differences<'a>(denied: &BTreeSet<&str>, checks: &'a str) -> Vec<LintDifference<'a>> {
    let denied: BTreeSet<_> = denied
        .iter()
        .map(|name| canonical_lint_name(name))
        .collect();
    let mut differences = Vec::new();
    let mut commands = checks
        .lines()
        .map(str::trim)
        .filter(|line| line.contains("cargo clippy "))
        .filter_map(|command| denied_lints(command).map(|flags| (command, flags)))
        .peekable();
    commands
        .peek()
        .expect("no cargo clippy command with a -- separator");
    for (command, flags) in commands {
        for lint in denied.difference(&flags) {
            differences.push(LintDifference::MissingFromCommand {
                command,
                lint: lint.clone(),
            });
        }
        for lint in flags.difference(&denied) {
            differences.push(LintDifference::MissingFromManifest {
                command,
                lint: lint.clone(),
            });
        }
    }
    differences
}

#[test]
fn lint_differences_identify_which_side_lacks_each_lint() {
    let checks = "cargo clippy -- -D clippy::todo -D clippy::panic
                  cargo clippy --all-features -- -D warnings";
    assert_eq!(
        lint_differences(&BTreeSet::from(["todo"]), checks),
        [
            LintDifference::MissingFromManifest {
                command: "cargo clippy -- -D clippy::todo -D clippy::panic",
                lint: "panic".into(),
            },
            LintDifference::MissingFromCommand {
                command: "cargo clippy --all-features -- -D warnings",
                lint: "todo".into(),
            },
        ]
    );
}

#[test]
fn lint_differences_use_the_last_level_for_each_lint() {
    let checks = "cargo clippy -- -A clippy::todo -D clippy::todo
                  cargo clippy --all-features -- -D clippy::todo -A clippy::todo";
    assert_eq!(
        lint_differences(&BTreeSet::from(["todo"]), checks),
        [LintDifference::MissingFromCommand {
            command: "cargo clippy --all-features -- -D clippy::todo -A clippy::todo",
            lint: "todo".into(),
        }]
    );
}

#[test]
fn lint_differences_respect_forced_levels_and_shell_arguments() {
    let checks = "cargo clippy -- --force-warn clippy::todo -D clippy::todo
                  cargo clippy -- -D clippy::todo # avoid -A clippy::todo
                  cargo clippy -- -F 'clippy::todo' -A clippy::todo";
    assert_eq!(
        lint_differences(&BTreeSet::from(["todo"]), checks),
        [LintDifference::MissingFromCommand {
            command: "cargo clippy -- --force-warn clippy::todo -D clippy::todo",
            lint: "todo".into(),
        }]
    );
}

#[test]
fn lint_overrides_accept_hyphenated_names() {
    let command = "cargo clippy -- -D clippy::dbg_macro --allow=clippy::dbg-macro";
    assert_eq!(
        lint_differences(&BTreeSet::from(["dbg_macro"]), command),
        [LintDifference::MissingFromCommand {
            command,
            lint: "dbg_macro".into(),
        }]
    );
}

#[test]
fn malformed_denials_do_not_satisfy_the_manifest() {
    let checks = "cargo clippy -- --denyclippy::todo
                  cargo clippy -- --deny==clippy::todo
                  cargo clippy --all-features\t-- -D warnings";
    assert_eq!(
        lint_differences(&BTreeSet::from(["todo"]), checks),
        [
            LintDifference::MissingFromCommand {
                command: "cargo clippy -- --denyclippy::todo",
                lint: "todo".into(),
            },
            LintDifference::MissingFromCommand {
                command: "cargo clippy -- --deny==clippy::todo",
                lint: "todo".into(),
            },
            LintDifference::MissingFromCommand {
                command: "cargo clippy --all-features\t-- -D warnings",
                lint: "todo".into(),
            },
        ]
    );
}

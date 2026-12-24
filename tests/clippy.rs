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
    // Cargo.toml's lints also apply to tests, so these shipped-code lints are not listed there.
    let shipped_code = BTreeSet::from(["unwrap_used", "indexing_slicing", "string_slice"]);
    for (scope, lints) in [
        (Scope::AllTargets, &denied),
        (Scope::ShippedCode, &shipped_code),
    ] {
        assert_eq!(
            lint_differences(
                scope,
                lints,
                include_str!("../.githooks/pre-commit").lines()
            ),
            []
        );
        assert_eq!(
            lint_differences(
                scope,
                lints,
                workflow_commands(include_str!("../.forgejo/workflows/lint.yml"))
            ),
            []
        );
    }
}

fn workflow_commands(workflow: &str) -> impl Iterator<Item = &str> {
    workflow.lines().map(|line| {
        let line = line.trim_start();
        line.strip_prefix("run:")
            .or_else(|| line.strip_prefix("- run:"))
            .unwrap_or(line)
    })
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Scope {
    AllTargets,
    ShippedCode,
}

#[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Pass {
    Default,
    AllFeatures,
}

#[derive(Debug, PartialEq)]
enum LintDifference<'a> {
    CommandLacks { command: &'a str, lint: String },
    CommandAdds { command: &'a str, lint: String },
    MissingPass(Scope, Pass),
}

use LintDifference::{CommandAdds, CommandLacks, MissingPass};

fn canonical_lint_name(name: &str) -> String {
    name.replace('-', "_")
}

fn denied_lints(args: &[String]) -> BTreeSet<String> {
    enum Level {
        Deny,
        Forbid,
        ForceWarn,
        WarnOrAllow,
    }

    let mut levels = BTreeMap::new();
    for (index, arg) in args.iter().enumerate() {
        let Some((prefix, lint)) = arg.split_once("clippy::") else {
            continue;
        };
        let flag: &str = match prefix {
            "" if index > 0 => &args[index - 1],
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
    levels
        .into_iter()
        .filter(|(_, level)| matches!(level, Level::Deny | Level::Forbid))
        .map(|(name, _)| name)
        .collect()
}

fn clippy_pass(command: &str) -> Option<(Scope, Pass, BTreeSet<String>)> {
    if !command.split_whitespace().take(2).eq(["cargo", "clippy"]) {
        return None;
    }
    let args = shlex::split(command).unwrap_or_else(|| {
        panic!("Could not split Clippy command into shell arguments: {command}")
    });
    let mut args = args.iter();
    let mut scope = Scope::ShippedCode;
    let mut mode = Pass::Default;
    for arg in args.by_ref() {
        let flag = arg.split_once('=').map_or(arg.as_str(), |(flag, _)| flag);
        match flag {
            "--" => break,
            "-V" | "--version" => return None,
            // A narrowed target selection is neither of the required passes.
            "--lib" | "--bin" | "--bins" | "--example" | "--examples" | "--test" | "--tests"
            | "--bench" | "--benches" => return None,
            "--all-targets" => scope = Scope::AllTargets,
            "--all-features" => mode = Pass::AllFeatures,
            _ => {}
        }
    }
    Some((scope, mode, denied_lints(args.as_slice())))
}

fn lint_differences<'a>(
    scope: Scope,
    denied: &BTreeSet<&str>,
    checks: impl Iterator<Item = &'a str>,
) -> Vec<LintDifference<'a>> {
    let denied: BTreeSet<_> = denied
        .iter()
        .map(|name| canonical_lint_name(name))
        .collect();
    let mut differences = Vec::new();
    let mut missing = BTreeSet::from([Pass::Default, Pass::AllFeatures]);
    for command in checks.map(str::trim) {
        let Some((command_scope, mode, explicit)) = clippy_pass(command) else {
            continue;
        };
        if command_scope != scope {
            continue;
        }
        missing.remove(&mode);
        for lint in denied.difference(&explicit) {
            differences.push(CommandLacks {
                command,
                lint: lint.clone(),
            });
        }
        for lint in explicit.difference(&denied) {
            differences.push(CommandAdds {
                command,
                lint: lint.clone(),
            });
        }
    }
    differences.extend(missing.into_iter().map(|mode| MissingPass(scope, mode)));
    differences
}

#[test]
fn lint_differences_identify_which_side_lacks_each_lint() {
    let checks = "cargo clippy -- -Dclippy::todo -D clippy::panic
                  cargo clippy --all-features\t-- -D warnings";
    assert_eq!(
        lint_differences(
            Scope::ShippedCode,
            &BTreeSet::from(["todo"]),
            checks.lines()
        ),
        [
            CommandAdds {
                command: "cargo clippy -- -Dclippy::todo -D clippy::panic",
                lint: "panic".into(),
            },
            CommandLacks {
                command: "cargo clippy --all-features\t-- -D warnings",
                lint: "todo".into(),
            },
        ]
    );
}

#[test]
fn passes_without_lint_arguments_still_need_explicit_denials() {
    let checks = "- run: cargo clippy -- -D clippy::todo
                  run: cargo clippy --all-features";
    assert_eq!(
        lint_differences(
            Scope::ShippedCode,
            &BTreeSet::from(["todo"]),
            workflow_commands(checks)
        ),
        [CommandLacks {
            command: "cargo clippy --all-features",
            lint: "todo".into(),
        }]
    );
    let checks = "cargo clippy
                  cargo clippy --all-features -- -D clippy::todo";
    assert_eq!(
        lint_differences(
            Scope::ShippedCode,
            &BTreeSet::from(["todo"]),
            checks.lines()
        ),
        [CommandLacks {
            command: "cargo clippy",
            lint: "todo".into(),
        }]
    );
}

#[test]
fn a_version_probe_does_not_replace_a_missing_pass() {
    let checks = "cargo clippy -V
                  cargo clippy --all-features -- -D clippy::todo";
    assert_eq!(
        lint_differences(
            Scope::ShippedCode,
            &BTreeSet::from(["todo"]),
            checks.lines()
        ),
        [MissingPass(Scope::ShippedCode, Pass::Default)]
    );
}

#[test]
fn a_narrowed_target_selection_does_not_count_as_a_pass() {
    for selector in ["--tests", "--bin=fta-check", "--lib"] {
        assert!(clippy_pass(&format!("cargo clippy {selector} -- -D clippy::todo")).is_none());
    }
}

fn denials(flags: &str) -> Vec<String> {
    let (_, _, denied) = clippy_pass(&format!("cargo clippy -- {flags}")).unwrap();
    denied.into_iter().collect()
}

#[test]
fn denied_lints_use_the_last_allow_or_deny_for_todo() {
    assert_eq!(denials("-A clippy::todo -D clippy::todo"), ["todo"]);
    assert!(denials("-D clippy::todo -A clippy::todo").is_empty());
}

#[test]
fn clippy_pass_respects_forced_levels_and_shell_arguments() {
    assert!(denials("--force-warn clippy::todo -D clippy::todo").is_empty());
    assert_eq!(denials("-D clippy::todo # avoid -A clippy::todo"), ["todo"]);
    assert_eq!(denials("-F 'clippy::todo' -A clippy::todo"), ["todo"]);
}

#[test]
fn lint_overrides_accept_hyphenated_names() {
    assert!(denials("-D clippy::dbg_macro --allow=clippy::dbg-macro").is_empty());
}

#[test]
fn malformed_denials_do_not_satisfy_the_manifest() {
    assert!(denials("--denyclippy::todo").is_empty());
    assert!(denials("--deny==clippy::todo").is_empty());
}

use std::collections::BTreeSet;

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
    assert_generated_checks_deny(Scope::AllTargets, &denied);
}

#[test]
fn generated_checks_include_required_shipped_code_lints() {
    // Cargo.toml's lints also apply to tests, so these shipped-code lints are not listed there.
    let shipped_code = BTreeSet::from([
        "unwrap_used",
        "indexing_slicing",
        "string_slice",
        "let_underscore_must_use",
        "unused_result_ok",
    ]);
    assert_generated_checks_deny(Scope::ShippedCode, &shipped_code);
}

#[track_caller]
fn assert_generated_checks_deny(scope: Scope, lints: &BTreeSet<&str>) {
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
    CommandLacks { command: &'a str, lint: &'a str },
    CommandAdds { command: &'a str, lint: &'a str },
    MissingPass(Scope, Pass),
}

use LintDifference::{CommandAdds, CommandLacks, MissingPass};

fn clippy_pass(command: &str) -> Option<(Scope, Pass, BTreeSet<&str>)> {
    let args: Vec<_> = command.split_whitespace().collect();
    let ["cargo", "clippy", args @ ..] = args.as_slice() else {
        return None;
    };
    let mut args = args.iter();
    let mut scope = Scope::ShippedCode;
    let mut mode = Pass::Default;
    for arg in args.by_ref() {
        let flag = arg.split_once('=').map_or(*arg, |(flag, _)| flag);
        match flag {
            "--" => break,
            "--lib" | "--bin" | "--bins" | "--example" | "--examples" | "--test" | "--tests"
            | "--bench" | "--benches" => return None,
            "--all-targets" => scope = Scope::AllTargets,
            "--all-features" => mode = Pass::AllFeatures,
            _ => {}
        }
    }
    let denied = args
        .as_slice()
        .chunks(2)
        .filter_map(|pair| match pair {
            ["-D", lint] => lint.strip_prefix("clippy::"),
            _ => panic!("Unsupported lint arguments {pair:?} in: {command}"),
        })
        .collect();
    Some((scope, mode, denied))
}

fn lint_differences<'a>(
    scope: Scope,
    denied: &BTreeSet<&'a str>,
    checks: impl Iterator<Item = &'a str>,
) -> Vec<LintDifference<'a>> {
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
            differences.push(CommandLacks { command, lint });
        }
        if scope == Scope::AllTargets {
            for lint in explicit.difference(denied) {
                differences.push(CommandAdds { command, lint });
            }
        }
    }
    differences.extend(missing.into_iter().map(|mode| MissingPass(scope, mode)));
    differences
}

#[test]
fn lint_differences_identify_which_side_lacks_each_lint() {
    let checks = "cargo clippy --all-targets -- -D clippy::todo -D clippy::panic
                  cargo clippy --all-targets --all-features\t-- -D warnings";
    assert_eq!(
        lint_differences(Scope::AllTargets, &BTreeSet::from(["todo"]), checks.lines()),
        [
            CommandAdds {
                command: "cargo clippy --all-targets -- -D clippy::todo -D clippy::panic",
                lint: "panic",
            },
            CommandLacks {
                command: "cargo clippy --all-targets --all-features\t-- -D warnings",
                lint: "todo",
            },
        ]
    );
}

#[test]
fn additional_shipped_code_denials_are_allowed() {
    let checks = "cargo clippy -- -D clippy::todo -D clippy::panic
                  cargo clippy --all-features -- -D clippy::todo -D clippy::panic";
    assert!(
        lint_differences(
            Scope::ShippedCode,
            &BTreeSet::from(["todo"]),
            checks.lines()
        )
        .is_empty()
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
            lint: "todo",
        }]
    );
}

#[test]
fn a_missing_pass_is_reported() {
    let checks = "cargo clippy --all-features -- -D clippy::todo";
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
    assert!(clippy_pass("cargo clippy --tests -- -D clippy::todo").is_none());
    assert!(clippy_pass("cargo clippy --bin=fta-check -- -D clippy::todo").is_none());
    assert!(clippy_pass("cargo clippy --lib -- -D clippy::todo").is_none());
}

#[test]
#[should_panic(expected = "Unsupported lint arguments [\"-A\", \"clippy::todo\"] in: cargo clippy")]
fn lint_arguments_other_than_denials_are_rejected() {
    clippy_pass("cargo clippy -- -D clippy::todo -A clippy::todo");
}

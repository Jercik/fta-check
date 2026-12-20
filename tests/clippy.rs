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
    MissingFromCommand { command: &'a str, lint: &'a str },
    MissingFromManifest { command: &'a str, lint: &'a str },
}

fn lint_differences<'a>(denied: &BTreeSet<&'a str>, checks: &'a str) -> Vec<LintDifference<'a>> {
    let mut differences = Vec::new();
    let mut commands = checks
        .lines()
        .filter(|line| line.contains("cargo clippy ") && line.contains(" -- "))
        .peekable();
    commands.peek().expect("missing Clippy check");
    for command in commands {
        let command = command.trim();
        let args: Vec<_> = command.split_whitespace().collect();
        let flags = args
            .windows(2)
            .filter(|pair| pair[0] == "-D")
            .filter_map(|pair| pair[1].strip_prefix("clippy::"))
            .collect();
        for lint in denied.difference(&flags) {
            differences.push(LintDifference::MissingFromCommand { command, lint });
        }
        for lint in flags.difference(denied) {
            differences.push(LintDifference::MissingFromManifest { command, lint });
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
                lint: "panic",
            },
            LintDifference::MissingFromCommand {
                command: "cargo clippy --all-features -- -D warnings",
                lint: "todo",
            },
        ]
    );
}

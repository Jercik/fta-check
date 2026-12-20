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
        BTreeSet::new()
    );
    assert_eq!(
        lint_differences(&denied, include_str!("../.forgejo/workflows/lint.yml")),
        BTreeSet::new()
    );
}

fn lint_differences(denied: &BTreeSet<&str>, checks: &str) -> BTreeSet<String> {
    let mut differences = BTreeSet::new();
    let mut commands = checks
        .lines()
        .filter(|line| line.contains("cargo clippy ") && line.contains(" -- "))
        .peekable();
    commands.peek().expect("missing Clippy check");
    for command in commands {
        let args: Vec<_> = command.split_whitespace().collect();
        let flags = args
            .windows(2)
            .filter(|pair| pair[0] == "-D")
            .filter_map(|pair| pair[1].strip_prefix("clippy::"))
            .collect();
        differences.extend(
            denied
                .symmetric_difference(&flags)
                .map(|name| name.to_string()),
        );
    }
    differences
}

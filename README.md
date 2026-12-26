# fta-check

Fail a build when a file's FTA complexity score goes over a threshold, and tell the developer or agent how to fix it.

Source: https://code.j4k.dev/j4k-oss/fta-check. github.com/Jercik/fta-check is a read-only mirror; open issues and pull requests on the Forge.

## Why

[FTA (Fast TypeScript Analyzer)](https://github.com/sgb-io/fta) scores every file, but a score alone doesn't say what to do about it. `fta-check` runs your project's installed `fta-cli`, compares each score with a threshold, and prints the metrics plus guidance on rethinking the design of a file that is too complex, including which shortcuts only move the score.

## Quick start

First, apply the [pnpm workspace settings](#pnpm-project) for the `@j4k-oss` registry and `minimumReleaseAge` exemption.

```bash
pnpm add -D @j4k-oss/fta-check fta-cli
pnpm exec fta-check ./src
```

## Installation

The npm package is published only as `@j4k-oss/fta-check` on the `code.j4k.dev` registry, which reads anonymously. The unscoped `fta-check` package on npmjs.org is deprecated and gets no updates.

Without a registry mapping, a bare `@j4k-oss/fta-check` command looks on npmjs.org, finds nothing, and fails with a 404. Map the scope to the Forge registry by adding this line to `~/.npmrc` once:

```
@j4k-oss:registry=https://code.j4k.dev/api/packages/j4k-oss/npm/
```

The inline flag in the commands below is enough for a single `npx` run. Keep the `~/.npmrc` line for global installs: `npm update -g` and `npm outdated -g` read the registry from the configuration and would otherwise look the scoped name up on npmjs.org.

Run it once without installing:

```bash
npx -y --@j4k-oss:registry=https://code.j4k.dev/api/packages/j4k-oss/npm/ @j4k-oss/fta-check@latest ./src
```

If you installed the unscoped package globally before, run `npm uninstall -g fta-check` before installing. Both packages provide the `fta-check` command, so `npm install -g` stops with `EEXIST`.

Install the `fta-check` command globally:

```bash
npm install -g --@j4k-oss:registry=https://code.j4k.dev/api/packages/j4k-oss/npm/ @j4k-oss/fta-check fta-cli
```

Add it to an npm project:

```bash
npm install --save-dev --@j4k-oss:registry=https://code.j4k.dev/api/packages/j4k-oss/npm/ @j4k-oss/fta-check fta-cli
```

Also commit the mapping line to the project's `.npmrc`, so collaborators and CI resolve the scope from the Forge. Without a mapping in the user or project configuration, a later plain `npm install` looks the scope up on npmjs.org and fails with a 404.

### pnpm project

Map the scope in `pnpm-workspace.yaml` and exempt it from `minimumReleaseAge`, then add the package:

```yaml
registries:
  "@j4k-oss": https://code.j4k.dev/api/packages/j4k-oss/npm/
minimumReleaseAgeExclude:
  - "@j4k-oss/*"
```

```bash
pnpm add -D @j4k-oss/fta-check fta-cli
```

### The `fta-cli` peer

For a project install, add `fta-cli` to the project. For a global npm install, install `fta-cli` globally alongside `fta-check`.

`fta-check` runs the platform binary inside the installed `fta-cli` package directly, bypassing the `fta` command, which fails when the install path contains a space. If it can't find the package, it exits with status 2 and asks you to install `fta-cli`.

If the executable’s path after resolving symlinks is under `node_modules`, `fta-check` searches upward from that executable’s directory for the nearest `node_modules/fta-cli`. Otherwise, as with a typical release archive or `cargo install`, it searches upward from the current directory.

### Supported platforms

Apple Silicon macOS, and Linux with glibc on x64 and arm64. The package ships one prebuilt binary per platform and picks the right one at run time.

## Usage

The examples run the `fta-check` command. In a project that has it as a dev dependency, use `pnpm exec fta-check` or call it from a package script.

```bash
# Analyze the current directory
fta-check

# Analyze a specific directory
fta-check ./src

# Report files scoring above 50 instead of 60
fta-check --threshold 50

# Use this fta.json instead of the nearest one
fta-check --config config/fta.json

# Print a success message (silent by default)
fta-check --verbose

# List every option
fta-check --help
```

`fta-check --help` is the reference for the options. `--threshold` takes a positive number; JavaScript number syntax such as `1e2`, `0x40` or `Infinity` is accepted.

### Output and exit status

`--help` and `--version` print to stdout and exit with status 0, 141 if the reader closes the pipe first, or 2 on other output errors. Otherwise `fta-check` writes nothing to stdout: reports, errors and the `--verbose` message go to stderr. When every file passes, `fta-check` is silent unless you specify `--verbose`.

If FTA fails or its JSON is incomplete, `fta-check` withholds the formatted report. If FTA fails without a message on stderr, the error can include the start of its stdout.

| Status | Meaning                                                                                                                    |
| ------ | -------------------------------------------------------------------------------------------------------------------------- |
| 0      | Every file scores at or below the threshold.                                                                               |
| 1      | At least one file scores above the threshold.                                                                              |
| 2      | The check could not produce or write a verdict. Check the options, `fta-cli`, `fta.json` and the output destination.       |

When all files pass with `--verbose`:

```
All files pass FTA threshold check (threshold: 60)
```

## Configuration

Most projects need no `fta.json`. By default `fta-check` excludes test files:

```json
{
  "exclude_filenames": ["*.test.{ts,tsx}"]
}
```

To customize FTA, create an `fta.json` in your project. `fta-check` uses the nearest one in the analyzed directory or any directory above it, so a package in a monorepo can keep its own. `--config <file>` names one to use instead. The file must contain a JSON object. FTA settings such as `exclude_under` go there, and each key you set replaces the default for that key completely, with no merging. See the [FTA configuration docs](https://ftaproject.dev/docs/configuration) for the available keys.

To include test files, override the default with an empty array:

```json
{
  "exclude_filenames": []
}
```

Set the cutoff with `--threshold`, not `score_cap`, so `fta-check` still receives every score and can write a complete report.

## Development

Build and test with Cargo:

```bash
cargo build --release --locked
cargo test
```

Run the result from a project that has `fta-cli` installed. A binary outside `node_modules` looks for `fta-cli` from the current directory.

## After a stable release

The npm package is built from this repository's release binaries in https://code.j4k.dev/j4k-oss/npm-tools. To publish a new release to npm, [update the package definition](https://code.j4k.dev/j4k-oss/npm-tools#publish-a-package) there.

## License

MIT © Łukasz Jerciński

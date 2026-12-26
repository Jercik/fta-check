use std::env;
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

pub fn resolve() -> Result<PathBuf, String> {
    let os = match env::consts::OS {
        "macos" => "darwin",
        "windows" => "win32",
        os => os,
    };
    let arch = match env::consts::ARCH {
        "aarch64" => "arm64",
        "x86_64" => "x64",
        arch => arch,
    };
    let platform = format!("{os}-{arch}");
    let binaries = crate::bundled::binary_paths();
    let binary = binaries.get(platform.as_str()).ok_or_else(|| {
        format!(
            "fta-cli ships no binary for {}-{}",
            env::consts::OS,
            env::consts::ARCH
        )
    })?;
    let executable = env::current_exe()
        .and_then(fs::canonicalize)
        .map_err(|error| format!("Cannot locate the fta-check executable: {error}"))?;
    let peer = peer_for(&executable, || {
        env::current_dir().map_err(|error| format!("Cannot locate current directory: {error}"))
    })?;
    Ok(peer.join("binaries").join(binary))
}

fn peer_for(
    executable: &Path,
    current_dir: impl FnOnce() -> Result<PathBuf, String>,
) -> Result<PathBuf, String> {
    let installed_by_package_manager = executable
        .ancestors()
        .skip(1)
        .any(|dir| dir.file_name().is_some_and(|name| name == "node_modules"));
    if installed_by_package_manager {
        find_peer(executable.parent().expect("installed executable has a parent"))?.ok_or_else(||
            "fta-cli not found. For a global npm install of fta-check, run npm i -g fta-cli. For a project install, add fta-cli alongside fta-check using your package manager.".into()
        )
    } else {
        find_peer(&current_dir()?)?.ok_or_else(||
            "fta-cli not found. Run npm i -D fta-cli in the project and run fta-check from there.".into()
        )
    }
}

fn find_peer(start: &Path) -> Result<Option<PathBuf>, String> {
    for directory in start
        .ancestors()
        .filter(|dir| !dir.ends_with("node_modules"))
    {
        let peer = directory.join("node_modules/fta-cli");
        let manifest = peer.join("package.json");
        match fs::metadata(&manifest) {
            Ok(metadata) if metadata.is_file() => return Ok(Some(peer)),
            Ok(_) => return Err(format!("Not a file: {}", manifest.display())),
            Err(error) if error.kind() == ErrorKind::NotFound => continue,
            Err(error) => return Err(format!("Cannot read {}: {error}", manifest.display())),
        }
    }
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    fn package(root: &Path, name: &str) {
        fs::create_dir_all(root).unwrap();
        fs::write(
            root.join("package.json"),
            serde_json::json!({"name": name}).to_string(),
        )
        .unwrap();
    }

    fn peer_from(executable: &Path, current_dir: &Path) -> Result<PathBuf, String> {
        peer_for(executable, || Ok(current_dir.to_owned()))
    }

    #[test]
    fn a_binary_outside_node_modules_uses_the_working_directorys_project() {
        let scratch = tempdir().unwrap();
        let stray = scratch.path().join("tools/node_modules/fta-cli");
        let project_peer = scratch.path().join("project/node_modules/fta-cli");
        package(&stray, "fta-cli");
        package(&project_peer, "fta-cli");
        let executable = scratch.path().join("tools/bin/fta-check");
        let working_directory = scratch.path().join("project/src");
        fs::create_dir_all(&working_directory).unwrap();

        assert_eq!(
            peer_from(&executable, &working_directory).unwrap(),
            project_peer
        );
    }

    #[test]
    fn a_binary_outside_node_modules_without_a_project_peer_fails() {
        let scratch = tempdir().unwrap();
        package(
            &scratch.path().join("tools/node_modules/fta-cli"),
            "fta-cli",
        );
        let working_directory = scratch.path().join("project");
        fs::create_dir_all(&working_directory).unwrap();

        let error = peer_from(
            &scratch.path().join("tools/bin/fta-check"),
            &working_directory,
        )
        .unwrap_err();
        assert!(error.contains("npm i -D fta-cli"), "{error}");
        assert!(!error.contains("npm i -g"), "{error}");
    }

    #[test]
    fn an_installed_binary_finds_a_hoisted_peer() {
        let scratch = tempdir().unwrap();
        let hoisted = scratch.path().join("project/node_modules/fta-cli");
        package(&hoisted, "fta-cli");
        let executable = scratch
            .path()
            .join("project/node_modules/@j4k-oss/fta-check/bin/fta-check");
        let elsewhere = scratch.path().join("elsewhere");
        fs::create_dir_all(&elsewhere).unwrap();

        assert_eq!(peer_from(&executable, &elsewhere).unwrap(), hoisted);
    }

    #[test]
    fn an_installed_binary_prefers_the_nearest_peer_over_a_hoisted_copy() {
        let scratch = tempdir().unwrap();
        let hoisted = scratch.path().join("project/node_modules/fta-cli");
        let package_root = scratch
            .path()
            .join("project/node_modules/@j4k-oss/fta-check");
        let nested = package_root.join("node_modules/fta-cli");
        package(&hoisted, "fta-cli");
        package(&nested, "fta-cli");

        assert_eq!(
            peer_from(&package_root.join("fta-check"), scratch.path()).unwrap(),
            nested
        );
    }

    #[test]
    fn an_installed_binary_without_a_reachable_peer_fails_even_if_the_working_directory_has_one() {
        let scratch = tempdir().unwrap();
        let project = scratch.path().join("project");
        package(&project.join("node_modules/fta-cli"), "fta-cli");
        let executable = scratch
            .path()
            .join("global/node_modules/@j4k-oss/fta-check/bin/fta-check");

        let error = peer_from(&executable, &project).unwrap_err();
        assert!(error.starts_with("fta-cli not found."), "{error}");
        assert!(error.contains("npm i -g fta-cli"), "{error}");
    }

    #[test]
    fn an_installed_binary_does_not_read_the_working_directory() {
        let scratch = tempdir().unwrap();
        let executable = scratch.path().join("node_modules/pkg/fta-check");
        let error = peer_for(&executable, || Err("no working directory".into())).unwrap_err();
        assert!(error.starts_with("fta-cli not found."), "{error}");
    }

    #[cfg(unix)]
    #[test]
    fn pnpm_store_peers_resolve_from_the_physical_package() {
        use std::os::unix::fs::symlink;

        let scratch = tempdir().unwrap();
        let virtual_modules = scratch.path().join("store/wrapper/node_modules");
        let installed = virtual_modules.join("@j4k-oss/fta-check");
        let peer = scratch.path().join("store/analyzer/node_modules/fta-cli");
        fs::create_dir_all(installed.join("bin")).unwrap();
        fs::write(installed.join("bin/fta-check"), "").unwrap();
        package(&peer, "fta-cli");
        symlink(&peer, virtual_modules.join("fta-cli")).unwrap();
        let scope = scratch.path().join("project/node_modules/@j4k-oss");
        fs::create_dir_all(&scope).unwrap();
        symlink(&installed, scope.join("fta-check")).unwrap();
        package(
            &scratch.path().join("project/node_modules/fta-cli"),
            "fta-cli",
        );

        let executable = scope
            .join("fta-check/bin/fta-check")
            .canonicalize()
            .unwrap();
        assert_eq!(
            peer_from(&executable, scratch.path())
                .unwrap()
                .canonicalize()
                .unwrap(),
            peer.canonicalize().unwrap()
        );
    }
}

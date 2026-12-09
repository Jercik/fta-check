use std::env;
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use serde_json::Value;

pub fn resolve() -> Result<PathBuf, String> {
    let binary = match (env::consts::OS, env::consts::ARCH) {
        ("macos", "aarch64") => "fta-aarch64-apple-darwin/fta",
        ("macos", "x86_64") => "fta-x86_64-apple-darwin/fta",
        ("linux", "arm") => "fta-arm-unknown-linux-musleabi/fta",
        ("linux", "aarch64") => "fta-aarch64-unknown-linux-musl/fta",
        ("linux", "x86_64") => "fta-x86_64-unknown-linux-musl/fta",
        ("windows", "aarch64") => "fta-aarch64-pc-windows-msvc/fta.exe",
        ("windows", "x86_64") => "fta-x86_64-pc-windows-msvc/fta.exe",
        (os, arch) => return Err(format!("fta-cli ships no binary for {os}-{arch}")),
    };
    let executable = env::current_exe()
        .and_then(fs::canonicalize)
        .map_err(|error| format!("Cannot locate the fta-check executable: {error}"))?;
    let root = match bundled_package(&executable)? {
        Some(package) => package.to_owned(),
        None => env::current_dir()
            .map_err(|error| format!("Cannot locate current directory: {error}"))?,
    };
    Ok(find_peer(&root)?.join("binaries").join(binary))
}

fn bundled_package(executable: &Path) -> Result<Option<&Path>, String> {
    let Some(native) = executable.parent().filter(|dir| dir.ends_with("native")) else {
        return Ok(None);
    };
    let Some(package) = native.parent() else {
        return Ok(None);
    };
    let manifest = package.join("package.json");
    let bytes = match fs::read(&manifest) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(format!("Cannot read {}: {error}", manifest.display())),
    };
    let metadata: Value = serde_json::from_slice(&bytes)
        .map_err(|error| format!("Invalid {}: {error}", manifest.display()))?;
    Ok((metadata["name"] == "@j4k-oss/fta-check").then_some(package))
}

fn find_peer(start: &Path) -> Result<PathBuf, String> {
    for directory in start
        .ancestors()
        .filter(|dir| !dir.ends_with("node_modules"))
    {
        let peer = directory.join("node_modules/fta-cli");
        let manifest = peer.join("package.json");
        match fs::metadata(&manifest) {
            Ok(metadata) if metadata.is_file() => return Ok(peer),
            Ok(_) => return Err(format!("Not a file: {}", manifest.display())),
            Err(error) if error.kind() == ErrorKind::NotFound => continue,
            Err(error) => return Err(format!("Cannot read {}: {error}", manifest.display())),
        }
    }
    Err("fta-cli not found. Please install 'fta-cli' (peer dependency) in your project and re-run: npm i -D fta-cli".into())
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

    #[test]
    fn only_a_bundled_executable_uses_its_own_package_as_the_anchor() {
        let scratch = tempdir().unwrap();
        let wrapper = scratch.path().join("node_modules/@j4k-oss/fta-check");
        package(&wrapper, "@j4k-oss/fta-check");
        assert_eq!(
            bundled_package(&wrapper.join("native/fta-check")).unwrap(),
            Some(wrapper.as_path())
        );
        assert_eq!(
            bundled_package(&wrapper.join("native/target/debug/fta-check")).unwrap(),
            None
        );

        let other = scratch.path().join("unrelated");
        package(&other, "another-package");
        assert_eq!(
            bundled_package(&other.join("native/fta-check")).unwrap(),
            None
        );
    }

    #[test]
    fn nearest_peer_shadows_a_hoisted_copy() {
        let scratch = tempdir().unwrap();
        let hoisted = scratch.path().join("node_modules/fta-cli");
        let wrapper = scratch.path().join("node_modules/@j4k-oss/fta-check");
        let nested = wrapper.join("node_modules/fta-cli");
        package(&hoisted, "fta-cli");
        package(&nested, "fta-cli");
        assert_eq!(find_peer(&wrapper).unwrap(), nested);
        assert_eq!(
            find_peer(&scratch.path().join("packages/app/src")).unwrap(),
            hoisted
        );
    }

    #[cfg(unix)]
    #[test]
    fn pnpm_store_peers_resolve_from_the_physical_package() {
        use std::os::unix::fs::symlink;

        let scratch = tempdir().unwrap();
        let virtual_modules = scratch.path().join("store/wrapper/node_modules");
        let wrapper = virtual_modules.join("@j4k-oss/fta-check");
        let peer = scratch.path().join("store/analyzer/node_modules/fta-cli");
        package(&wrapper, "@j4k-oss/fta-check");
        package(&peer, "fta-cli");
        symlink(&peer, virtual_modules.join("fta-cli")).unwrap();
        let scope = scratch.path().join("project/node_modules/@j4k-oss");
        fs::create_dir_all(&scope).unwrap();
        symlink(&wrapper, scope.join("fta-check")).unwrap();
        package(
            &scratch.path().join("project/node_modules/fta-cli"),
            "fta-cli",
        );

        let linked_wrapper = scope.join("fta-check").canonicalize().unwrap();
        assert_eq!(
            find_peer(&linked_wrapper).unwrap().canonicalize().unwrap(),
            peer.canonicalize().unwrap()
        );
    }
}

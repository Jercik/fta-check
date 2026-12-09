#[path = "src/bundled.rs"]
mod bundled;

use serde_json::Value;

fn main() {
    println!("cargo::rerun-if-changed=../package.json");
    println!("cargo::rerun-if-changed=../bin/fta-binaries.json");
    println!("cargo::rerun-if-changed=../bin/fta-defaults.json");
    bundled::binary_paths();
    bundled::default_config();

    let manifest: Value =
        serde_json::from_str(include_str!("../package.json")).expect("invalid package.json");
    let version = manifest["version"]
        .as_str()
        .expect("missing package.json version");
    println!("cargo::rustc-env=FTA_CHECK_VERSION={version}");
}

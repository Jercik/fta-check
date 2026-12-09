#[path = "src/bundled.rs"]
mod bundled;

fn main() {
    println!("cargo::rerun-if-changed=assets/fta-binaries.json");
    println!("cargo::rerun-if-changed=assets/fta-defaults.json");
    bundled::binary_paths();
    bundled::default_config();
}

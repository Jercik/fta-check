use std::fs;
use std::os::unix::fs::symlink;
use std::path::Path;

pub fn install(binary: &Path, script: &str) {
    let mut source = binary.as_os_str().to_owned();
    source.push(".sh");
    fs::write(source, script).unwrap();
    symlink(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/analyzer"),
        binary,
    )
    .unwrap();
}

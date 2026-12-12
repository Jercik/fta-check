use std::ffi::OsStr;
use std::io;
use std::path::{Ancestors, Component, Path, PathBuf};

pub struct AnalysisDirectory {
    absolute: PathBuf,
    relative: Option<PathBuf>,
}

impl AnalysisDirectory {
    pub fn resolve(directory: PathBuf) -> Result<Self, String> {
        let metadata = directory
            .metadata()
            .map_err(|error| format!("Cannot access {}: {error}", directory.display()))?;
        if !metadata.is_dir() {
            return Err(format!("Not a directory: {}", directory.display()));
        }
        let resolve_error = |error| format!("Cannot resolve {}: {error}", directory.display());
        let absolute = std::path::absolute(&directory).map_err(resolve_error)?;
        if !directory
            .components()
            .any(|part| part == Component::ParentDir)
        {
            return Ok(Self {
                absolute,
                relative: directory.is_relative().then_some(directory),
            });
        }

        let absolute = resolve_parent_components(&absolute).map_err(resolve_error)?;
        let relative = if directory.is_relative() {
            let cwd = std::env::current_dir()
                .map_err(|error| format!("Cannot locate current directory: {error}"))?;
            absolute
                .strip_prefix(cwd)
                .ok()
                .map(|path| Path::new(".").join(path))
        } else {
            None
        };
        Ok(Self { absolute, relative })
    }

    pub fn operand(&self) -> &Path {
        self.relative.as_deref().unwrap_or(&self.absolute)
    }

    pub fn ancestors(&self) -> Ancestors<'_> {
        self.absolute.ancestors()
    }
}

fn resolve_parent_components(path: &Path) -> io::Result<PathBuf> {
    let mut pending: Vec<_> = path.iter().rev().map(OsStr::to_owned).collect();
    let mut resolved = PathBuf::new();
    while let Some(part) = pending.pop() {
        if part == ".." {
            if resolved.symlink_metadata()?.is_symlink() {
                let target_parent = resolved.read_link()?.join("..");
                pending.extend(target_parent.iter().rev().map(OsStr::to_owned));
            }
            resolved.pop();
        } else if part != "." {
            resolved.push(part);
        }
    }
    Ok(resolved)
}

//! 项目根目录发现。

use std::env;
use std::fs;
use std::path::{Path, PathBuf};

pub(crate) fn find_project_root() -> Option<PathBuf> {
    let mut directory = env::current_dir().ok()?;
    loop {
        if contains_uproject(&directory) {
            return Some(directory);
        }
        if !directory.pop() {
            return None;
        }
    }
}

pub(crate) fn contains_uproject(directory: &Path) -> bool {
    let Ok(entries) = fs::read_dir(directory) else {
        return false;
    };

    entries.flatten().any(|entry| {
        entry
            .path()
            .extension()
            .and_then(|extension| extension.to_str())
            .is_some_and(|extension| extension.eq_ignore_ascii_case("uproject"))
    })
}

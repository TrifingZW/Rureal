//! 项目根目录发现。

use std::env;
use std::fs;
use std::path::{Path, PathBuf};

/// 手动 stage、watch 和编辑器热重载沿用 UE 约定；多个工程共用目录时必须显式传目标。
pub(crate) fn default_target(root: &Path, target_type: &str) -> Result<String, String> {
    let mut name = None;
    for entry in
        fs::read_dir(root).map_err(|error| format!("cannot read {}: {error}", root.display()))?
    {
        let path = entry.map_err(|error| error.to_string())?.path();
        if !path.is_file()
            || !path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("uproject"))
        {
            continue;
        }
        if name.is_some() {
            return Err("multiple .uproject files; pass --target to disambiguate".to_string());
        }
        name = path.file_stem().and_then(|value| value.to_str()).map(str::to_owned);
    }
    let name =
        name.ok_or_else(|| format!("no .uproject under {}; pass --target", root.display()))?;
    let suffix = if target_type == "Game" {
        ""
    } else {
        target_type
    };
    Ok(format!("{name}{suffix}"))
}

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

//! 产物写入：仅在内容变化时原子替换目标文件。

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT_TEMP_FILE: AtomicU64 = AtomicU64::new(0);

/// 仅在内容变化时写文件；同目录临时文件写完后再替换目标，避免留下半截文件。
pub(crate) fn write_if_changed(path: &Path, content: &str) -> Result<bool, String> {
    if let Ok(existing) = fs::read_to_string(path)
        && existing == content
    {
        return Ok(false);
    }

    let parent = path.parent().filter(|parent| !parent.as_os_str().is_empty());
    if let Some(parent) = parent {
        fs::create_dir_all(parent)
            .map_err(|error| format!("cannot create {}: {error}", parent.display()))?;
    }

    let file_name = path
        .file_name()
        .ok_or_else(|| format!("output path has no file name: {}", path.display()))?
        .to_string_lossy();
    let temp_name = format!(
        ".{file_name}.{}.{}.tmp",
        std::process::id(),
        NEXT_TEMP_FILE.fetch_add(1, Ordering::Relaxed)
    );
    let temp_path =
        parent.map_or_else(|| PathBuf::from(&temp_name), |parent| parent.join(&temp_name));

    if let Err(error) = fs::write(&temp_path, content.as_bytes()) {
        let _ = fs::remove_file(&temp_path);
        return Err(format!("cannot write {}: {error}", path.display()));
    }
    if let Err(error) = fs::rename(&temp_path, path) {
        let _ = fs::remove_file(&temp_path);
        return Err(format!("cannot replace {}: {error}", path.display()));
    }
    Ok(true)
}

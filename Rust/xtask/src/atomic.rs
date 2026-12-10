//! 原子文件发布。
//!
//! 所有的最终文件都先写入同目录的临时文件，`sync_all` 后通过 rename 替换。
//! 任何未提交的句柄在析构时都会清理临时文件，因此进程 panic 或提前返回不会
//! 留下半写文件。清单由调用方最后提交，作为整组文件的提交点。

use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime};

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

/// 一次按内容比较后的写入结果。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WriteOutcome {
    /// 目标内容不同，已替换。
    Changed,
    /// 目标内容已经相同，未触碰文件。
    Unchanged,
}

/// 同目录临时文件；未提交即删除。
pub struct AtomicFile {
    final_path: PathBuf,
    temp_path: PathBuf,
    file: Option<File>,
    committed: bool,
}

impl AtomicFile {
    /// 在 `final_path` 所在目录创建唯一临时文件。
    pub fn create(final_path: &Path) -> Result<Self, String> {
        let parent = final_path
            .parent()
            .ok_or_else(|| format!("cannot determine parent of {}", final_path.display()))?;
        let file_name = final_path
            .file_name()
            .and_then(|name| name.to_str())
            .ok_or_else(|| format!("invalid file name: {}", final_path.display()))?;
        let counter = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        let temp_path = parent.join(format!(".{file_name}.{}.{counter}.tmp", std::process::id()));
        let file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temp_path)
            .map_err(|error| format!("cannot create {}: {error}", temp_path.display()))?;
        Ok(Self {
            final_path: final_path.to_path_buf(),
            temp_path,
            file: Some(file),
            committed: false,
        })
    }

    /// 临时文件路径，便于测试与诊断。
    pub fn temp_path(&self) -> &Path {
        &self.temp_path
    }

    pub fn write_all(&mut self, bytes: &[u8]) -> Result<(), String> {
        self.file
            .as_mut()
            .ok_or_else(|| format!("temporary file already closed: {}", self.temp_path.display()))?
            .write_all(bytes)
            .map_err(|error| format!("cannot write {}: {error}", self.temp_path.display()))
    }

    /// 刷盘并替换目标文件。成功后再返回；失败时析构会清理临时文件。
    pub fn commit(mut self) -> Result<(), String> {
        if let Some(mut file) = self.file.take() {
            file.flush()
                .map_err(|error| format!("cannot flush {}: {error}", self.temp_path.display()))?;
            file.sync_all()
                .map_err(|error| format!("cannot sync {}: {error}", self.temp_path.display()))?;
        }
        replace_file(&self.temp_path, &self.final_path)?;
        self.committed = true;
        Ok(())
    }
}

impl Drop for AtomicFile {
    fn drop(&mut self) {
        if !self.committed {
            self.file.take();
            let _ = fs::remove_file(&self.temp_path);
        }
    }
}

/// 目标内容不同时原子替换，否则完全不触碰文件。
pub fn write_if_changed(path: &Path, bytes: &[u8]) -> Result<WriteOutcome, String> {
    if let Ok(existing) = fs::read(path)
        && existing == bytes
    {
        return Ok(WriteOutcome::Unchanged);
    }

    let mut file = AtomicFile::create(path)?;
    file.write_all(bytes)?;
    file.commit()?;
    Ok(WriteOutcome::Changed)
}

/// 删除 `directory` 中属于 `final_name` 且早于 `max_age` 的遗留临时文件。
///
/// 只匹配本模块的临时文件前缀，不会清理其它模块或其它进程正在写入的新文件。
pub fn cleanup_stale_temps(directory: &Path, final_name: &str, max_age: Duration) -> usize {
    let prefix = format!(".{final_name}.");
    let Ok(entries) = fs::read_dir(directory) else {
        return 0;
    };

    let now = SystemTime::now();
    let mut removed = 0usize;
    for entry in entries.flatten() {
        let path = entry.path();
        let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
            continue;
        };
        if !name.starts_with(&prefix) || !name.ends_with(".tmp") {
            continue;
        }
        let is_stale = entry
            .metadata()
            .and_then(|metadata| metadata.modified())
            .ok()
            .and_then(|modified| now.duration_since(modified).ok())
            .is_some_and(|age| age > max_age);
        if is_stale && fs::remove_file(&path).is_ok() {
            removed += 1;
        }
    }
    removed
}

fn replace_file(source: &Path, destination: &Path) -> Result<(), String> {
    fs::rename(source, destination).map_err(|error| {
        format!("failed to replace {} with {}: {error}", destination.display(), source.display())
    })?;
    sync_parent(destination);
    Ok(())
}

#[cfg(unix)]
fn sync_parent(path: &Path) {
    if let Some(parent) = path.parent()
        && let Ok(directory) = File::open(parent)
    {
        let _ = directory.sync_all();
    }
}

#[cfg(not(unix))]
fn sync_parent(_path: &Path) {}

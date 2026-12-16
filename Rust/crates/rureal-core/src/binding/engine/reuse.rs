//! M6-03 前向调用实验。启动前显式设置 `RUREAL_FRAME_REUSE=1`；
//! 每个 Rust 模块独立取样一次，不依赖新宿主能力，也不改变帧 ABI。

use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::Mutex;

use super::{FunctionLayout, MAX_PARAMS, ReflectionBinds};

#[cfg(test)]
thread_local! {
    // Do not mutate the process environment or change unrelated host fixtures.
    static TEST_MODE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

#[cfg(test)]
pub(super) fn with_mode<R>(enabled: bool, run: impl FnOnce() -> R) -> R {
    struct Restore(bool);
    impl Drop for Restore {
        fn drop(&mut self) {
            TEST_MODE.set(self.0);
        }
    }
    let _restore = Restore(TEST_MODE.replace(enabled));
    run()
}

pub(super) fn enabled() -> bool {
    #[cfg(test)]
    {
        TEST_MODE.get()
    }
    #[cfg(not(test))]
    {
        static ENABLED: std::sync::LazyLock<bool> = std::sync::LazyLock::new(|| {
            matches!(std::env::var("RUREAL_FRAME_REUSE").as_deref(), Ok("1"))
        });
        *ENABLED
    }
}

/// 当前 Rust 模块的具名布局查找次数；不能据此判断 UE 计划或帧是否复用。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FrameReuseStats {
    /// 完整签名、绑定和世代均匹配。
    pub layout_hits: u64,
    /// 包括冷查找、冲突、超出暂存上限和后续解析失败。
    pub layout_misses: u64,
}

impl FrameReuseStats {
    /// 同一进程内两个快照的差；计数器不回绕，也不因读取而清零。
    /// 采样端必须在计时区间外各取一次，不能把命中数当作耗时结论。
    #[must_use]
    pub const fn saturating_since(self, earlier: Self) -> Self {
        Self {
            layout_hits: self.layout_hits.saturating_sub(earlier.layout_hits),
            layout_misses: self.layout_misses.saturating_sub(earlier.layout_misses),
        }
    }
}

/// 未启用或缓存不可用时返回 `None`。在计时区间外取两次快照并比较差值。
#[must_use]
pub fn frame_reuse_stats() -> Option<FrameReuseStats> {
    enabled().then_some(())?;
    Some(CACHE.lock().ok()?.stats)
}

pub(super) const MAX_LAYOUTS: usize = 64;
pub(super) const MAX_NAME_BYTES: usize = 512;

/// No heap owners or TLS destructors left behind when unloading the DLL. Each
/// slot owns a compact copy of the non-static names. Hash collisions only evict:
/// the entire ordered, length-delimited signature is compared on every hit.
struct Entry {
    epoch: (usize, u64),
    layout: FunctionLayout,
    name_bytes: [u8; MAX_NAME_BYTES],
    name_lengths: [u16; MAX_PARAMS],
    name_count: usize,
    directions: [u8; MAX_PARAMS],
    direction_count: usize,
}

impl Entry {
    fn matches(&self, query: &Query<'_>) -> bool {
        if self.epoch != query.epoch
            || (self.layout.class_name, self.layout.function_name) != query.target
            || self.layout.generation != query.epoch.1
            || self.name_count != query.names.len()
            || &self.directions[..self.direction_count] != query.directions
        {
            return false;
        }
        let mut start = 0;
        for (name, &len) in query.names.iter().zip(&self.name_lengths) {
            let end = start + usize::from(len);
            if &self.name_bytes[start..end] != name.as_bytes() {
                return false;
            }
            start = end;
        }
        true
    }
}

struct Cache {
    entries: [Option<Entry>; MAX_LAYOUTS],
    stats: FrameReuseStats,
}

static CACHE: Mutex<Cache> = Mutex::new(Cache {
    entries: [const { None }; MAX_LAYOUTS],
    stats: FrameReuseStats {
        layout_hits: 0,
        layout_misses: 0,
    },
});

#[cfg(test)]
static TEST_CACHE_LOCK: Mutex<()> = Mutex::new(());

/// 串行化访问模块级布局缓存及其统计的测试。
#[cfg(test)]
pub(super) fn test_cache_guard() -> std::sync::MutexGuard<'static, ()> {
    TEST_CACHE_LOCK.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// No mutex guard crosses reflection, logging or other host calls.
pub(super) struct Query<'a> {
    epoch: (usize, u64),
    target: (&'static str, &'static str),
    names: &'a [&'a str],
    directions: &'a [u8],
}

impl<'a> Query<'a> {
    pub(super) fn new(
        reflection: &'static ReflectionBinds,
        generation: u64,
        target: (&'static str, &'static str),
        names: &'a [&'a str],
        directions: &'a [u8],
    ) -> Self {
        Self {
            epoch: (std::ptr::from_ref(reflection).addr(), generation),
            target,
            names,
            directions,
        }
    }

    fn index(&self) -> usize {
        let mut hash = DefaultHasher::new();
        (self.target, self.names, self.directions).hash(&mut hash);
        hash.finish() as usize % MAX_LAYOUTS
    }

    #[cfg(test)]
    pub(super) fn slot(&self) -> usize {
        self.index()
    }

    pub(super) fn lookup(&self) -> Option<FunctionLayout> {
        let index = self.index();
        let mut cache = CACHE.lock().ok()?;
        let found = cache.entries[index].as_ref().filter(|e| e.matches(self)).map(|e| e.layout);
        if found.is_some() {
            cache.stats.layout_hits = cache.stats.layout_hits.saturating_add(1);
        } else {
            cache.stats.layout_misses = cache.stats.layout_misses.saturating_add(1);
        }
        found
    }

    pub(super) fn insert(&self, layout: FunctionLayout) {
        // 只接受与本次查询完全同源的计划，避免把别的类/函数或世代写入本槽位。
        if (layout.class_name, layout.function_name) != self.target
            || layout.generation != self.epoch.1
            || self.names.len() > MAX_PARAMS
            || self.directions.len() > MAX_PARAMS
        {
            return;
        }
        let mut entry = Entry {
            epoch: self.epoch,
            layout,
            name_bytes: [0; MAX_NAME_BYTES],
            name_lengths: [0; MAX_PARAMS],
            name_count: self.names.len(),
            directions: [0; MAX_PARAMS],
            direction_count: self.directions.len(),
        };
        let mut start = 0;
        for (name, len) in self.names.iter().zip(&mut entry.name_lengths) {
            if name.len() > MAX_NAME_BYTES - start {
                return;
            }
            let end = start + name.len();
            entry.name_bytes[start..end].copy_from_slice(name.as_bytes());
            *len = name.len() as u16;
            start = end;
        }
        entry.directions[..self.directions.len()].copy_from_slice(self.directions);
        // Class loading may already have populated a newer cache by reentry.
        let index = self.index();
        if let Ok(mut cache) = CACHE.lock() {
            cache.entries[index] = Some(entry);
        }
    }
}

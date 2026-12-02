//! 带 claim 计数的实例存储。
//!
//! 存储由库分配并附加到宿主侧表中的对象 id 上。宿主删除监听器上报销毁；
//! 在途访问会持有 claim，使分配能在重入式销毁后继续存活，并在最后一个
//! claim 释放后恰好释放一次。

use core::ffi::c_void;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

use crate::binds;

/// 存储在一次实例 claim 之后的数据。
pub struct StoragePayload {
    pub touches: u64,
    pub label: String,
}

/// 宿主侧表引用的不透明存储条目。
pub(crate) struct Entry {
    alive: AtomicBool,
    claims: AtomicU32,
    payload: Mutex<StoragePayload>,
}

impl Entry {
    pub(crate) fn new(label: &str) -> Self {
        Self {
            alive: AtomicBool::new(true),
            claims: AtomicU32::new(0),
            payload: Mutex::new(StoragePayload {
                touches: 0,
                label: label.to_string(),
            }),
        }
    }
}

/// 存储访问被拒绝的原因。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StorageAccessError {
    /// 该对象 id 不存在存储映射。
    Missing,
    /// 对象已销毁；本次访问已失效。
    Released,
    /// 数据已被在途访问借用（重入调用）。
    Reentrant,
    /// 存储的数据具有不同的 Rust 类型。
    TypeMismatch,
}

impl StorageAccessError {
    /// 严格日志中使用的简短诊断名称。
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Missing => "missing storage mapping",
            Self::Released => "object released",
            Self::Reentrant => "reentrant borrow",
            Self::TypeMismatch => "type mismatch",
        }
    }
}

struct ClaimGuard {
    entry: *mut Entry,
}

impl Drop for ClaimGuard {
    fn drop(&mut self) {
        // SAFETY: 守卫持有对存活内存的一次 claim；最后一个 claim 仅在对象
        // 已销毁后释放条目。
        let entry = unsafe { &*self.entry };
        let previous = entry.claims.fetch_sub(1, Ordering::AcqRel);

        if previous == 1 && !entry.alive.load(Ordering::Acquire) {
            drop(unsafe { Box::from_raw(self.entry) });
        }
    }
}

/// 在持有 claim 的情况下，对 `object_id` 的数据执行 `f`。
pub(crate) fn with_storage<R>(
    object_id: u64,
    f: impl FnOnce(&mut StoragePayload) -> R,
) -> Result<R, StorageAccessError> {
    let Some(binds) = binds::get() else {
        return Err(StorageAccessError::Missing);
    };

    // SAFETY: 绑定返回的是先前为该 id 附加的指针。
    let pointer = unsafe { (binds.instance_table_find)(object_id) };
    if pointer.is_null() {
        report_stale(object_id, StorageAccessError::Missing);
        return Err(StorageAccessError::Missing);
    }

    let entry = pointer as *mut Entry;

    // SAFETY: 在释放所有 claim 之前，该指针属于一份存活的内存分配。
    unsafe { (*entry).claims.fetch_add(1, Ordering::AcqRel) };
    let guard = ClaimGuard {
        entry,
    };

    // SAFETY: 由上述 claim 保证。
    if !unsafe { (*entry).alive.load(Ordering::Acquire) } {
        report_stale(object_id, StorageAccessError::Released);
        drop(guard);
        return Err(StorageAccessError::Released);
    }

    // SAFETY: 由上述 claim 保证。
    let mut payload = match unsafe { (*entry).payload.try_lock() } {
        Ok(held) => held,
        Err(std::sync::TryLockError::WouldBlock) => {
            crate::log_error(&format!(
                "storage for object {object_id} re-entered while already borrowed"
            ));
            report_stale(object_id, StorageAccessError::Reentrant);
            drop(guard);
            return Err(StorageAccessError::Reentrant);
        }
        Err(std::sync::TryLockError::Poisoned(poisoned)) => poisoned.into_inner(),
    };
    Ok(f(&mut payload))
}

/// 宿主删除监听器回调：将条目标记为已死亡，并把释放推迟到最后一个
/// 在途 claim 释放之后。
///
/// # 安全性
/// `storage` 必须是由 `Box::into_raw` 为某个 `Entry` 返回的指针，
/// 且宿主对每份已附加的存储至多调用一次。
pub(crate) unsafe extern "C" fn on_object_deleted(_object_id: u64, storage: *mut c_void) {
    if storage.is_null() {
        return;
    }

    let entry = storage as *mut Entry;

    // SAFETY: 由调用方保证；在 claim 存在期间分配保持有效。
    let entry_ref = unsafe { &*entry };
    entry_ref.alive.store(false, Ordering::Release);

    if entry_ref.claims.load(Ordering::Acquire) == 0 {
        drop(unsafe { Box::from_raw(entry) });
    }
}

pub(crate) fn report_stale(object_id: u64, reason: StorageAccessError) {
    #[cfg(feature = "strict")]
    crate::log_error(&format!(
        "strict: stale storage access (object {object_id}: {})",
        reason.as_str()
    ));

    #[cfg(all(feature = "balanced", not(feature = "strict")))]
    crate::log_warn(&format!(
        "balanced: stale storage access (object {object_id}: {})",
        reason.as_str()
    ));

    #[cfg(all(feature = "disengaged", not(feature = "strict"), not(feature = "balanced")))]
    {
        let _ = (object_id, reason);
    }
}

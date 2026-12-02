//! 按对象存储的类型擦除脚本实例。
//!
//! 实例由宿主通过脚本类描述符创建，并一直存活到宿主的删除监听器销毁其
//! 所属 UObject。访问仅限游戏线程，与宿主的单线程契约一致。
//!
//! 每次访问都持有一个 claim。销毁会把条目标记为已死亡，并把内存释放推迟到
//! 最后一个在途 claim 退出之后，因此重入式对象销毁不会使活跃的 Rust 借用失效。

use std::any::Any;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Mutex, MutexGuard, TryLockError};

use crate::runtime::storage::{StorageAccessError, report_stale};

struct Entry {
    alive: AtomicBool,
    claims: AtomicU32,
    value: Mutex<Box<dyn Any>>,
}

impl Entry {
    fn new<T: 'static>(value: T) -> Self {
        Self {
            alive: AtomicBool::new(true),
            claims: AtomicU32::new(0),
            value: Mutex::new(Box::new(value)),
        }
    }
}

struct Slot {
    object_id: u64,
    entry: *mut Entry,
}

// SAFETY: 注册表由其互斥锁保护。只有在持有 claim 时才会解引用条目，且所有
// 变更均由游戏线程完成。
unsafe impl Send for Slot {}

static REGISTRY: Mutex<Vec<Slot>> = Mutex::new(Vec::new());

fn registry() -> MutexGuard<'static, Vec<Slot>> {
    REGISTRY.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

struct ClaimGuard {
    entry: *mut Entry,
}

impl ClaimGuard {
    fn acquire(entry: *mut Entry) -> Self {
        // SAFETY: 注册表提供的是存活条目的指针。
        unsafe { (*entry).claims.fetch_add(1, Ordering::AcqRel) };
        Self {
            entry,
        }
    }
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

/// 将条目标记为已死亡，并在没有在途访问时立即释放。
///
/// # 安全性
/// `entry` 必须是由 `Box::into_raw` 为某个 `Entry` 返回的指针，
/// 且不得再从注册表中可达。
unsafe fn retire(entry: *mut Entry) {
    if entry.is_null() {
        return;
    }

    // SAFETY: 由调用方保证；在 claim 存在期间分配保持有效。
    let entry_ref = unsafe { &*entry };
    entry_ref.alive.store(false, Ordering::Release);

    if entry_ref.claims.load(Ordering::Acquire) == 0 {
        drop(unsafe { Box::from_raw(entry) });
    }
}

/// 为 `object_id` 创建或替换实例。
pub fn insert<T: 'static>(object_id: u64, value: T) {
    let new_entry = Box::into_raw(Box::new(Entry::new(value)));

    let old_entry = {
        let mut slots = registry();
        if let Some(slot) = slots.iter_mut().find(|slot| slot.object_id == object_id) {
            std::mem::replace(&mut slot.entry, new_entry)
        } else {
            slots.push(Slot {
                object_id,
                entry: new_entry,
            });
            return;
        }
    };

    // SAFETY: 被替换的条目已不再从注册表中可达。
    unsafe { retire(old_entry) };
}

/// 销毁 `object_id` 的实例（如存在）。
pub fn remove(object_id: u64) {
    let old_entry = {
        let mut slots = registry();
        slots
            .iter()
            .position(|slot| slot.object_id == object_id)
            .map(|index| slots.remove(index).entry)
    };

    if let Some(entry) = old_entry {
        // SAFETY: 被移除的条目已不再从注册表中可达。
        unsafe { retire(entry) };
    }
}

/// 在持有 claim 的情况下，对 `object_id` 的类型化实例执行 `f`。
pub fn with<T: 'static, R>(object_id: u64, f: impl FnOnce(&mut T) -> R) -> Option<R> {
    let entry = {
        let slots = registry();
        slots.iter().find(|slot| slot.object_id == object_id).map(|slot| slot.entry)?
    };

    let _claim = ClaimGuard::acquire(entry);

    // SAFETY: 该 claim 使条目分配在当前作用域内保持有效。
    if !unsafe { (*entry).alive.load(Ordering::Acquire) } {
        report_stale(object_id, StorageAccessError::Released);
        return None;
    }

    // SAFETY: 由上述 claim 保证。
    let mut value = match unsafe { (*entry).value.try_lock() } {
        Ok(held) => held,
        Err(TryLockError::WouldBlock) => {
            crate::log_error(&format!(
                "script instance {object_id} re-entered while already borrowed; nested call was rejected"
            ));
            report_stale(object_id, StorageAccessError::Reentrant);
            return None;
        }
        Err(TryLockError::Poisoned(poisoned)) => poisoned.into_inner(),
    };

    let Some(value) = (**value).downcast_mut::<T>() else {
        report_stale(object_id, StorageAccessError::TypeMismatch);
        return None;
    };

    Some(f(value))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use std::sync::atomic::AtomicU64;

    static NEXT_ID: AtomicU64 = AtomicU64::new(1);

    fn unique_id() -> u64 {
        0xFFFF_0000_0000_0000 | NEXT_ID.fetch_add(1, Ordering::Relaxed)
    }

    struct DropProbe(Arc<AtomicBool>);

    impl Drop for DropProbe {
        fn drop(&mut self) {
            self.0.store(true, Ordering::SeqCst);
        }
    }

    #[test]
    fn access_mutates_and_removes() {
        let id = unique_id();
        insert(id, 41i32);

        let value = with::<i32, _>(id, |value| {
            *value += 1;
            *value
        });

        assert_eq!(value, Some(42));
        remove(id);
        assert!(with::<i32, _>(id, |_| ()).is_none());
    }

    #[test]
    fn replace_keeps_latest_value() {
        let id = unique_id();
        insert(id, 1i32);
        insert(id, 2i32);

        assert_eq!(with::<i32, _>(id, |value| *value), Some(2));
        remove(id);
    }

    #[test]
    fn removal_during_access_defers_drop() {
        let id = unique_id();
        let dropped = Arc::new(AtomicBool::new(false));
        insert(id, DropProbe(dropped.clone()));

        let dropped_inside = with::<DropProbe, _>(id, |_| {
            remove(id);
            dropped.load(Ordering::SeqCst)
        })
        .expect("outer access");

        assert!(!dropped_inside);
        assert!(dropped.load(Ordering::SeqCst));
    }

    #[test]
    fn reentrant_access_is_rejected() {
        let id = unique_id();
        insert(id, 7i32);

        let nested_rejected =
            with::<i32, _>(id, |_| with::<i32, _>(id, |_| ()).is_none()).expect("outer access");

        assert!(nested_rejected);
        remove(id);
    }

    #[test]
    fn type_mismatch_is_rejected_without_losing_entry() {
        let id = unique_id();
        insert(id, 7i32);

        assert!(with::<String, _>(id, |_| ()).is_none());
        assert_eq!(with::<i32, _>(id, |value| *value), Some(7));
        remove(id);
    }
}

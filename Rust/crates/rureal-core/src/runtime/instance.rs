//! 一个 UObject 可以有多个声明类。每个 `#[uclass]` 拥有独立的 Rust 值，
//! 共享真实的 UE 对象 id，但从不共享可变借用，也不假设 Rust 结构体布局兼容。
//!
//! 与宿主一样只在游戏线程上操作。取出 `Rc` 后再借用值，用户代码和析构均不
//! 持有注册表的借用；重入删除会立即撤销可见性，最后一个在途访问退出才释放值。

use std::any::{Any, TypeId};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use crate::runtime::storage::{StorageAccessError, report_stale};
use rureal_sys::RsScriptClassDescriptor;

type Value = Rc<RefCell<dyn Any>>;

struct Slot {
    /// 只在本 DLL 内比较静态描述符地址。None 留给未使用类分片的独立实例。
    declaration: Option<usize>,
    ty: TypeId,
    value: Value,
}

#[derive(Clone, Copy)]
struct Lifecycle {
    object_id: u64,
    declaration: usize,
    creating: bool,
}

thread_local! {
    // 脚本允许持有 !Send 的字段；不能通过全局裸指针把它们送给其它线程。
    static INSTANCES: RefCell<HashMap<u64, Vec<Slot>>> = RefCell::new(HashMap::new());
    static LIFECYCLE: Cell<Option<Lifecycle>> = const { Cell::new(None) };
}

struct RestoreLifecycle(Option<Lifecycle>);

impl Drop for RestoreLifecycle {
    fn drop(&mut self) {
        LIFECYCLE.set(self.0);
    }
}

fn has_declaration(scope: Lifecycle) -> bool {
    INSTANCES.with_borrow(|instances| {
        instances.get(&scope.object_id).is_some_and(|slots| {
            slots.iter().any(|slot| slot.declaration == Some(scope.declaration))
        })
    })
}

/// `script_class_shard!` 为原有的 `void(u64)` 回调设置声明作用域。不同对象的
/// 嵌套构造/销毁会恢复外层上下文。即便构造在 insert 之前 panic，也不会在回滚时
/// 误删同一对象上最后创建的父类值。
///
/// # Safety
/// `descriptor` 必须是本库静态类分片的原始描述符，回调必须满足脚本 ABI，
/// 仅允许宿主在游戏线程、模块仍加载时调用。
#[doc(hidden)]
pub unsafe fn run_lifecycle(
    descriptor: &'static RsScriptClassDescriptor,
    object_id: u64,
    creating: bool,
) {
    let _call = crate::CallGuard::enter();
    let _ = crate::guard_invoke(|| {
        let scope = Lifecycle {
            object_id,
            declaration: std::ptr::from_ref(descriptor).addr(),
            creating,
        };
        let installed = has_declaration(scope);
        if object_id == 0 || (creating && installed) || (!creating && !installed) {
            return;
        }
        let _restore = RestoreLifecycle(LIFECYCLE.replace(Some(scope)));
        let callback = if creating {
            descriptor.create_instance
        } else {
            descriptor.destroy_instance
        };
        if let Some(callback) = callback {
            // SAFETY: 原始回调由该分片静态持有；不通过装配后的包装描述符递归。
            unsafe { callback(object_id) };
        }
        if creating && !has_declaration(scope) {
            // 复用宿主已有的 pending exception 通道。缺失的声明不能被当作构造成功，
            // 包括 guard_invoke 已在原始回调内捕获了 Default 的 panic 的情况。
            crate::report_error_structured(
                rureal_sys::RESULT_PANIC,
                rureal_sys::ERROR_CATEGORY_PANIC,
                "script constructor did not install its declaring-class state",
                "instance::run_lifecycle",
            );
        } else if !creating && has_declaration(scope) {
            // 自定义销毁回调未执行 remove 时仍要撤销本声明，且只撤销一次。
            remove(object_id);
        }
    });
}

/// 安装当前声明的值。手写的独立实例仅可替换同类型的独立值；已发布的声明
/// 不可被覆盖。类型冲突时不安装，新声明由生命周期包装器报告失败。
pub fn insert<T: 'static>(object_id: u64, value: T) {
    if object_id == 0 {
        return;
    }
    let declaration = match LIFECYCLE.get() {
        Some(scope) if scope.object_id == object_id && scope.creating => Some(scope.declaration),
        Some(_) => return,
        None => None,
    };
    let ty = TypeId::of::<T>();
    let value: Value = Rc::new(RefCell::new(value));
    // 仅在成功时移交一份引用。替换和拒绝的值都在退出注册表借用后析构。
    let old = INSTANCES.with_borrow_mut(|instances| {
        let slots = instances.entry(object_id).or_default();
        // 不允许手写插入与宿主管理的声明混合，避免缺失的层由外部值冒充。
        if slots.first().is_some_and(|slot| slot.declaration.is_some() != declaration.is_some()) {
            return None;
        }
        if let Some(slot) = slots.iter_mut().find(|slot| {
            slot.ty == ty || (declaration.is_some() && slot.declaration == declaration)
        }) {
            if declaration.is_none() && slot.declaration.is_none() {
                return Some(std::mem::replace(&mut slot.value, Rc::clone(&value)));
            }
            return None;
        }
        slots.push(Slot {
            declaration,
            ty,
            value: Rc::clone(&value),
        });
        None
    });
    drop(old);
}

/// 清空当前游戏线程上的全部实例值与生命周期作用域，并释放实例值。
///
/// 可重复调用。调用前提：宿主在游戏线程执行模块关闭；`INSTANCES` 与
/// `LIFECYCLE` 都是线程局部状态，此路径不会覆盖其他线程。
pub(crate) fn cleanup() {
    LIFECYCLE.set(None);
    let retired = INSTANCES.with_borrow_mut(std::mem::take);
    drop(retired);
}

/// 销毁回调只撤销自己的声明。作用域外的旧接口只移除手写独立值，不能释放
/// 仍由 UE 持有的父/子类；重复删除和失败构造后的清理均为空操作。
pub fn remove(object_id: u64) {
    let declaration = match LIFECYCLE.get() {
        Some(scope) if scope.object_id == object_id && !scope.creating => Some(scope.declaration),
        Some(_) => return,
        None => None,
    };
    if declaration.is_none() {
        let retired = INSTANCES.with_borrow_mut(|instances| {
            if instances.get(&object_id)?.first()?.declaration.is_some() {
                return None;
            }
            instances.remove(&object_id)
        });
        drop(retired);
        return;
    }
    let retired = INSTANCES.with_borrow_mut(|instances| {
        let slots = instances.get_mut(&object_id)?;
        let index = slots.iter().position(|slot| slot.declaration == declaration)?;
        let removed = slots.swap_remove(index);
        if slots.is_empty() {
            instances.remove(&object_id);
            if instances.is_empty() {
                // 库卸载不等于游戏线程退出；最后一个对象退出时归还 TLS 表容量。
                *instances = HashMap::new();
            }
        }
        Some(removed)
    });
    drop(retired);
}

/// 生成的调用/校验跳板传入声明方法的 `Self`。只查找该精确类型，不尝试把
/// 派生状态转换为父类型；子方法借用期间可调用父方法，但同一层不能重入。
pub fn with<T: 'static, R>(object_id: u64, f: impl FnOnce(&mut T) -> R) -> Option<R> {
    let lookup = INSTANCES.with_borrow(|instances| {
        let slots = instances.get(&object_id)?;
        Some(
            slots
                .iter()
                .find(|slot| slot.ty == TypeId::of::<T>())
                .map(|slot| Rc::clone(&slot.value)),
        )
    })?;
    let Some(value) = lookup else {
        report_stale(object_id, StorageAccessError::TypeMismatch);
        return None;
    };
    let Ok(mut borrowed) = value.try_borrow_mut() else {
        crate::log_error(&format!(
            "script instance {object_id} re-entered while already borrowed; nested call was rejected"
        ));
        report_stale(object_id, StorageAccessError::Reentrant);
        return None;
    };
    let Some(typed) = borrowed.downcast_mut::<T>() else {
        report_stale(object_id, StorageAccessError::TypeMismatch);
        return None;
    };
    Some(f(typed))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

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
    fn independent_types_share_an_id_but_not_a_borrow() {
        let id = unique_id();
        insert(id, 7i32);
        insert(id, String::from("child"));
        with::<String, _>(id, |child| {
            assert_eq!(with::<i32, _>(id, |parent| *parent), Some(7));
            remove(id);
            assert!(with::<i32, _>(id, |_| ()).is_none());
            assert_eq!(child.as_str(), "child");
        })
        .expect("child was preserved");
        assert!(with::<String, _>(id, |_| ()).is_none());
    }

    #[test]
    fn type_mismatch_is_rejected_without_losing_entry() {
        let id = unique_id();
        insert(id, 7i32);

        assert!(with::<String, _>(id, |_| ()).is_none());
        assert_eq!(with::<i32, _>(id, |value| *value), Some(7));
        remove(id);
    }

    #[test]
    fn cleanup_releases_instances_clears_lifecycle_and_is_idempotent() {
        let id = unique_id();
        let dropped = Arc::new(AtomicBool::new(false));
        LIFECYCLE.set(Some(Lifecycle {
            object_id: id,
            declaration: 0x5001,
            creating: true,
        }));
        insert(id, DropProbe(dropped.clone()));
        assert!(with::<DropProbe, _>(id, |_| ()).is_some());
        assert!(LIFECYCLE.get().is_some());

        cleanup();
        assert!(dropped.load(Ordering::SeqCst));
        assert!(LIFECYCLE.get().is_none());
        assert!(with::<DropProbe, _>(id, |_| ()).is_none());
        assert!(INSTANCES.with_borrow(HashMap::is_empty));

        cleanup();
        assert!(dropped.load(Ordering::SeqCst));
        assert!(INSTANCES.with_borrow(HashMap::is_empty));
    }
}

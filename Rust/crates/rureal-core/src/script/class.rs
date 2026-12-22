//! 生成的代码与运行时共享的脚本类契约。
//!
//! `#[uclass]`、`#[ufunction]` 与 `#[uapi]` 会展开为本模块中各类 trait 的
//! 实现。宿主从不看到 Rust 类型，只会看到静态或装配后的描述符。

use core::ffi::{c_char, c_void};
use std::ffi::CString;
use std::ptr;

use rureal_sys as sys;

use crate::binds;
use crate::binds::keyed::Bind_RsScript::RegisterScriptClassV2Fn;
use crate::registry;
pub use crate::value::Path;

/// 脚本类的类型擦除创建与同步契约。
///
/// 生成的代码实现创建与同步方法；脚本 crate 为 Rust 结构体实现 [`Default`]。
///
/// `#[ufunction(client)] fn notify(&self, value: i32)` 等网络声明另生成同可见性的
/// `Self::rpc_notify(&UObj<Self>, value) -> bool`。原方法是接收实现，不负责发送。
/// 发送可能同步回调本地接收实现，调用时不要持有同一实例的借用。
///
/// `#[uclass(base = "/Script/Rureal.RsReplicationActor", custom_replication)]` 需要在
/// 普通 impl 中定义 `fn custom_replication_state(&self) -> u32`。第 0 位对应第一个
/// `#[uproperty(replicated, lifetime = "Custom")]`，只计 Custom 字段，至多 32 个。
/// 条件按实例而不是按连接查询，查询必须无副作用。
pub trait ScriptClass: Default + 'static {
    /// 导出到宿主的 UClass 名称。
    const NAME: &'static str;

    /// `#[uclass]` 生成的完整 UE 类路径。手写分片可覆盖短名回退以消除歧义。
    const CLASS_PATH: &'static str = Self::NAME;

    /// 为新构造的对象创建 Rust 部分。
    fn create(_object_id: u64) -> Self {
        Self::default()
    }

    /// 在调用前将引擎属性值拷贝到 Rust 字段。
    fn sync_from_host(&mut self, _object_id: u64) {}

    /// 生成的调用入口使用此方法拒绝读取失败，不执行脚本函数体。
    #[doc(hidden)]
    fn try_sync_from_host(&mut self, object_id: u64) -> bool {
        self.sync_from_host(object_id);
        true
    }

    /// 在调用后将 Rust 字段值回写到对应的引擎属性。
    fn sync_to_host(&self, _object_id: u64) {}

    /// 在发布出参和返回值前回写属性；任一受检属性写入失败时返回 `false`。
    /// 这不会回滚已经成功写入的其他属性。未覆写的自定义实现默认沿用无返回值的
    /// [`Self::sync_to_host`]，并报告成功。
    fn try_sync_to_host(&self, object_id: u64) -> bool {
        self.sync_to_host(object_id);
        true
    }
}

/// 由生成的条件回调调用；只读取实例，不回写属性，也不在失败时沿用旧掩码。
#[doc(hidden)]
pub fn custom_replication_mask<T: ScriptClass>(object_id: u64, query: fn(&T) -> u32) -> u32 {
    if object_id == 0 {
        return 0;
    }
    let _guard = crate::CallGuard::enter();
    crate::guard_invoke(|| {
        crate::instance::with::<T, _>(object_id, |value| {
            if value.try_sync_from_host(object_id) {
                query(value)
            } else {
                0
            }
        })
        .unwrap_or(0)
    })
    .unwrap_or(0)
}

/// Shared send path for generated `T::rpc_method(&target, inputs...)` wrappers.
/// No script borrow crosses dispatch: local callspace (including multicast) may reenter
/// the receiver thunk. `true` means host dispatch, not remote delivery or validation.
#[doc(hidden)]
pub fn invoke_declared_rpc<T: ScriptClass>(
    target: &crate::UObj<T>,
    function: &'static str,
    names: &[&str],
    directions: &[u8],
    containers: &[(i32, (u32, u32, u32))],
    encode: impl FnOnce(&mut crate::CallBuffer, &crate::FunctionLayout) -> bool,
) -> bool {
    if target.id() == 0
        || !crate::ObjectPtr::is_game_thread()
        || directions
            .iter()
            .any(|&dir| !matches!(dir, sys::PARAM_DIRECTION_IN | sys::PARAM_DIRECTION_CONST_REF))
    {
        return false;
    }
    let _guard = crate::CallGuard::enter();
    let Some(layout) =
        crate::FunctionLayout::resolve_with_directions(T::CLASS_PATH, function, names, directions)
    else {
        return false;
    };
    if layout.return_offset() != -1 {
        return false;
    }
    let Some(mut call) = crate::CallBuffer::new_with_containers(&layout, containers) else {
        return false;
    };
    if !encode(&mut call, &layout) {
        return false;
    }
    // Resolve after encoding: no stale raw context survives an encoder/host call.
    let context = target.object();
    !context.is_null()
        && context.is_valid()
        && context.is_a(T::CLASS_PATH)
        && !crate::object_is_template(context)
        && call.invoke_rpc(context, &layout)
}

pub(crate) enum ClassDescriptor {
    Static(&'static sys::RsScriptClassDescriptor),
    Owned(Box<BuiltClass>),
}

pub(crate) struct BuiltClass {
    _functions: Vec<sys::RsScriptFunctionDescriptor>,
    _interfaces: Vec<*const c_char>,
    descriptor: sys::RsScriptClassDescriptor,
    #[cfg(test)]
    drop_count: Option<std::sync::Arc<core::sync::atomic::AtomicUsize>>,
}

impl BuiltClass {
    fn new(
        mut descriptor: sys::RsScriptClassDescriptor,
        functions: Vec<sys::RsScriptFunctionDescriptor>,
        interfaces: Vec<*const c_char>,
    ) -> Box<Self> {
        descriptor.functions = if functions.is_empty() {
            ptr::null()
        } else {
            functions.as_ptr()
        };
        descriptor.function_count = functions.len() as i32;
        descriptor.interfaces = if interfaces.is_empty() {
            ptr::null()
        } else {
            interfaces.as_ptr()
        };
        descriptor.interface_count = interfaces.len() as i32;

        Box::new(Self {
            _functions: functions,
            _interfaces: interfaces,
            descriptor,
            #[cfg(test)]
            drop_count: None,
        })
    }

    /// # Safety
    /// `register` must follow the v2 ownership contract: on success the host
    /// releases the owner exactly once (possibly inline), after its last access.
    /// On failure it neither retains the descriptor nor releases the owner.
    pub(crate) unsafe fn register(self: Box<Self>, register: RegisterScriptClassV2Fn) -> bool {
        let owner = Box::into_raw(self);
        // SAFETY: The field is in the live Box. No Rust reference spans the call.
        let descriptor = unsafe { ptr::addr_of!((*owner).descriptor) };
        let owner = owner.cast::<c_void>();
        // SAFETY: The descriptor and both tables live until the owner is released.
        if unsafe { register(descriptor, owner, release_built_class) } {
            return true;
        }
        // SAFETY: A rejecting host leaves the original Box entirely to Rust.
        unsafe { release_built_class(owner) };
        false
    }
}

unsafe extern "C" fn release_built_class(owner: *mut c_void) {
    // SAFETY: This is the original Box address, reclaimed exactly once.
    unsafe { drop(Box::from_raw(owner.cast::<BuiltClass>())) };
}

#[cfg(test)]
impl Drop for BuiltClass {
    fn drop(&mut self) {
        if let Some(count) = &self.drop_count {
            count.fetch_add(1, core::sync::atomic::Ordering::Relaxed);
        }
    }
}

fn class_name(descriptor: &sys::RsScriptClassDescriptor) -> Option<&'static str> {
    let pointer = descriptor.class_name;
    if pointer.is_null() {
        return None;
    }

    // SAFETY: 描述符由宏生成的静态 C 字符串构建。
    unsafe { core::ffi::CStr::from_ptr(pointer) }.to_str().ok()
}

/// 为每个 `#[uclass]` 装配一个宿主描述符，并附加 `#[ufunction]` / `#[uapi]`
/// 为同名类注册的函数。
///
/// 按注册顺序返回描述符；装配后的动态表随其描述符所有者释放。
pub(crate) fn build_class_descriptors() -> Vec<ClassDescriptor> {
    let shards = registry::collect_classes();
    let functions = registry::collect_functions();
    let interface_impls = registry::collect_interface_impls();
    let mut descriptors = Vec::new();

    for shard in shards {
        let Some(name) = class_name(shard.descriptor) else {
            crate::log_error("script class descriptor has no class name");
            continue;
        };

        let registered: Vec<sys::RsScriptFunctionDescriptor> = functions
            .iter()
            .filter(|function| function.class_name == name)
            .map(|function| *function.descriptor)
            .collect();

        let interfaces: Vec<*const c_char> = interface_impls
            .iter()
            .filter(|implementation| implementation.class_name == name)
            .map(|implementation| implementation.interface_name)
            .collect();

        // 未装配新表且原描述符已经是空表时，直接借用模块静态量。
        // 手写分片的非空字段仍按原逻辑覆盖，不因复用静态量而改变。
        if registered.is_empty()
            && interfaces.is_empty()
            && shard.descriptor.functions.is_null()
            && shard.descriptor.function_count == 0
            && shard.descriptor.interfaces.is_null()
            && shard.descriptor.interface_count == 0
        {
            descriptors.push(ClassDescriptor::Static(shard.descriptor));
            continue;
        }

        descriptors.push(ClassDescriptor::Owned(BuiltClass::new(
            *shard.descriptor,
            registered,
            interfaces,
        )));
    }

    descriptors
}

/// 以 UScriptStruct 形式导出的 Rust 结构体的类型擦除同步契约。
pub trait StructSync {
    /// 将引擎结构体字段拷贝到 Rust 值。
    ///
    /// 读取失败时按字段类型保留默认值；需要区分合法零值与读取失败时应使用
    /// [`Self::try_sync_from_host`]。
    fn sync_from_host(&mut self, object_id: u64, property_name: &str);

    /// 将引擎结构体字段拷贝到 Rust 值；任一字段无法从宿主读取时返回 `false`。
    ///
    /// 合法的零值、空字符串、空容器与未设置的可选值都是成功读取。失败时不保证
    /// 部分字段保持不变，但实现应尽量在全部读取成功后提交。内建与生成实现会
    /// 执行受检读取；未覆写的自定义实现默认沿用 [`Self::sync_from_host`] 并报告成功。
    #[doc(hidden)]
    fn try_sync_from_host(&mut self, object_id: u64, property_name: &str) -> bool {
        self.sync_from_host(object_id, property_name);
        true
    }

    /// 将 Rust 字段回写到引擎结构体值。
    ///
    /// 写入失败被忽略；需要获知宿主拒绝时应使用 [`Self::try_sync_to_host`]。
    fn sync_to_host(&self, object_id: u64, property_name: &str);

    /// 将 Rust 字段回写到引擎结构体值；任一字段写入被宿主拒绝时返回 `false`。
    ///
    /// 这不会回滚已经成功写入的其他字段。内建与生成实现会传播受检写入失败；
    /// 未覆写的自定义实现默认沿用 [`Self::sync_to_host`] 并报告成功。
    fn try_sync_to_host(&self, object_id: u64, property_name: &str) -> bool {
        self.sync_to_host(object_id, property_name);
        true
    }
}

/// 传给宿主映射/集合写入的类型擦除值。
pub use rureal_sys::RsScriptValue as ScriptValue;

/// 调用脚本事件的原生父类实现。
pub fn invoke_parent(object_id: u64, function_name: &str) -> bool {
    let Some(reflection) = binds::reflection() else {
        return false;
    };
    let Ok(name) = CString::new(function_name) else {
        return false;
    };

    // SAFETY: 宿主会在父类上解析该函数。
    unsafe { (reflection.invoke_parent)(object_id, name.as_ptr()) }
}

#[cfg(test)]
mod tests {
    use core::cell::Cell;
    use core::ffi::CStr;
    use core::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    use super::{BuiltClass, ScriptClass, StructSync, c_void, ptr, sys};

    type Release = unsafe extern "C" fn(*mut c_void);
    type Pending = (*const sys::RsScriptClassDescriptor, *mut c_void, Release);

    std::thread_local! {
        static PENDING: Cell<Option<Pending>> = const { Cell::new(None) };
    }

    fn owned_class() -> (Box<BuiltClass>, Arc<AtomicUsize>) {
        let descriptor = sys::RsScriptClassDescriptor {
            abi_version: sys::SCRIPT_ABI_VERSION,
            size: core::mem::size_of::<sys::RsScriptClassDescriptor>() as i32,
            class_name: c"UTestClass".as_ptr(),
            base_class_path: c"/Script/CoreUObject.Object".as_ptr(),
            functions: ptr::null(),
            function_count: 0,
            properties: ptr::null(),
            property_count: 0,
            components: ptr::null(),
            component_count: 0,
            create_instance: None,
            destroy_instance: None,
            interfaces: ptr::null(),
            interface_count: 0,
            class_flags: 0,
            get_custom_replication_state: None,
            metadata: ptr::null(),
            metadata_count: 0,
            config_name: ptr::null(),
            module_name: ptr::null(),
            module_version: ptr::null(),
            feature_flags: 0,
        };
        let function = sys::RsScriptFunctionDescriptor {
            name: c"TestFunction".as_ptr(),
            flags: 0,
            params: ptr::null(),
            param_count: 0,
            invoke: None,
            validate: None,
            metadata: ptr::null(),
            metadata_count: 0,
        };
        let mut class =
            BuiltClass::new(descriptor, vec![function], vec![c"TestInterface".as_ptr()]);
        let drops = Arc::new(AtomicUsize::new(0));
        class.drop_count = Some(Arc::clone(&drops));
        (class, drops)
    }

    unsafe extern "C" fn accept_inline(
        _: *const sys::RsScriptClassDescriptor,
        owner: *mut c_void,
        release: Release,
    ) -> bool {
        // SAFETY: The test host accepts ownership and no longer needs the descriptor.
        unsafe { release(owner) };
        true
    }

    unsafe extern "C" fn accept_deferred(
        descriptor: *const sys::RsScriptClassDescriptor,
        owner: *mut c_void,
        release: Release,
    ) -> bool {
        PENDING.with(|pending| pending.set(Some((descriptor, owner, release))));
        true
    }

    unsafe extern "C" fn reject(
        _: *const sys::RsScriptClassDescriptor,
        _: *mut c_void,
        _: Release,
    ) -> bool {
        false
    }

    #[test]
    fn owned_registration_can_release_before_returning_success() {
        let (class, drops) = owned_class();
        // SAFETY: The mock follows the v2 contract and releases inline.
        assert!(unsafe { class.register(accept_inline) });
        assert_eq!(drops.load(Ordering::Relaxed), 1);
    }

    #[test]
    fn owned_registration_keeps_the_descriptor_and_tables_until_deferred_release() {
        let (class, drops) = owned_class();
        let original_owner = ptr::from_ref(class.as_ref()).cast::<c_void>();
        // SAFETY: The mock queues the pointer and the test invokes its release exactly once.
        assert!(unsafe { class.register(accept_deferred) });
        assert_eq!(drops.load(Ordering::Relaxed), 0);

        let (descriptor, owner, release) = PENDING.with(|pending| pending.take()).unwrap();
        assert_eq!(owner.cast_const(), original_owner);
        // SAFETY: The mock retained the owner, and both tables contain one entry until release.
        unsafe {
            let descriptor = &*descriptor;
            assert_eq!(descriptor.function_count, 1);
            assert_eq!(CStr::from_ptr((*descriptor.functions).name), c"TestFunction");
            assert_eq!(descriptor.interface_count, 1);
            assert_eq!(CStr::from_ptr(*descriptor.interfaces), c"TestInterface");
        }
        // SAFETY: The mock has finished reading the descriptor and hands the owner back once.
        unsafe { release(owner) };
        assert_eq!(drops.load(Ordering::Relaxed), 1);
    }

    #[test]
    fn rejected_owned_registration_is_reclaimed_by_rust() {
        let (class, drops) = owned_class();
        // SAFETY: The rejecting mock neither retains nor releases the owner.
        assert!(!unsafe { class.register(reject) });
        assert_eq!(drops.load(Ordering::Relaxed), 1);
    }

    #[test]
    fn checked_struct_sync_preserves_handwritten_hook() {
        #[derive(Default)]
        struct LegacyStruct(i32);

        impl StructSync for LegacyStruct {
            fn sync_from_host(&mut self, object_id: u64, _: &str) {
                self.0 = object_id as i32;
            }

            fn sync_to_host(&self, object_id: u64, _: &str) {
                assert_eq!(self.0, object_id as i32);
            }
        }

        let mut value = LegacyStruct::default();
        assert!(value.try_sync_from_host(7, "Value"));
        assert_eq!(value.0, 7);
        assert!(value.try_sync_to_host(7, "Value"));
    }

    #[test]
    fn checked_sync_preserves_handwritten_class_hook() {
        #[derive(Default)]
        struct LegacyClass(Cell<Option<u64>>);

        impl ScriptClass for LegacyClass {
            const NAME: &'static str = "LegacyClass";

            fn sync_to_host(&self, object_id: u64) {
                assert_eq!(self.0.replace(Some(object_id)), None);
            }
        }

        let value = LegacyClass::default();
        assert!(value.try_sync_to_host(42));
        assert_eq!(value.0.get(), Some(42));
    }
}

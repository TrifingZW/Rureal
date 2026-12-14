//! 使用真实的类分片、生命周期回调和方法跳板；不需要模拟 UE 的对象内存布局。
#![cfg(any(target_os = "windows", target_os = "linux", target_os = "macos"))]
#![allow(non_snake_case)]

use std::cell::RefCell;
use std::ffi::CStr;
use std::ptr;

use rureal::core::registry::{self, DECLARED_INSTANCE_STATE};
use rureal::core::script::ScriptClass;
use rureal::sys::{
    RESULT_INVALID_ARGUMENT, RESULT_OK, RsScriptCallContext, RsScriptClassDescriptor,
};
use rureal::{Base, instance};

// 手写分片不经过 #[uclass]，用于区分旧 ABI 使用者与显式选择分层状态的新声明。
unsafe extern "C" fn legacy_create(id: u64) {
    instance::insert(id, 17_i32);
}

unsafe extern "C" fn legacy_destroy(id: u64) {
    instance::remove(id);
}

static LEGACY: RsScriptClassDescriptor = RsScriptClassDescriptor {
    abi_version: rureal::sys::SCRIPT_ABI_VERSION,
    size: size_of::<RsScriptClassDescriptor>() as i32,
    class_name: c"ULegacyState".as_ptr(),
    base_class_path: c"/Script/CoreUObject.Object".as_ptr(),
    functions: ptr::null(),
    function_count: 0,
    properties: ptr::null(),
    property_count: 0,
    components: ptr::null(),
    component_count: 0,
    create_instance: Some(legacy_create),
    destroy_instance: Some(legacy_destroy),
    interfaces: ptr::null(),
    interface_count: 0,
    class_flags: 0,
    get_custom_replication_state: None,
    metadata: ptr::null(),
    metadata_count: 0,
    config_name: ptr::null(),
    module_name: c"inheritance_fixture".as_ptr(),
    module_version: c"1".as_ptr(),
    feature_flags: rureal::sys::SCRIPT_CLASS_FEATURE_MODULE_INFO,
};

static LEGACY_STATELESS: RsScriptClassDescriptor = RsScriptClassDescriptor {
    class_name: c"ULegacyStateless".as_ptr(),
    create_instance: None,
    destroy_instance: None,
    ..LEGACY
};

static INCOMPLETE: RsScriptClassDescriptor = RsScriptClassDescriptor {
    class_name: c"UIncompleteState".as_ptr(),
    feature_flags: LEGACY.feature_flags | rureal::sys::SCRIPT_CLASS_FEATURE_DECLARED_INSTANCE_STATE,
    destroy_instance: None,
    ..LEGACY
};

static DESTROY_ONLY: RsScriptClassDescriptor = RsScriptClassDescriptor {
    class_name: c"UDestroyOnly".as_ptr(),
    feature_flags: INCOMPLETE.feature_flags,
    create_instance: None,
    ..LEGACY
};

static MISSING_BOTH: RsScriptClassDescriptor = RsScriptClassDescriptor {
    class_name: c"UMissingBoth".as_ptr(),
    feature_flags: INCOMPLETE.feature_flags,
    ..LEGACY_STATELESS
};

rureal::script_class_shard!(LEGACY);
rureal::script_class_shard!(LEGACY_STATELESS);
rureal::script_class_shard!(INCOMPLETE);
rureal::script_class_shard!(DESTROY_ONLY);
rureal::script_class_shard!(MISSING_BOTH);

/// 双空只允许用于旧独立类；非法组合也应原样留给宿主拒绝。
#[test]
fn legacy_and_incomplete_shards_keep_their_original_descriptors() {
    let shards = registry::collect_classes();
    for original in [&LEGACY, &LEGACY_STATELESS, &INCOMPLETE, &DESTROY_ONLY, &MISSING_BOTH] {
        let matches = shards.iter().filter(|shard| ptr::eq(shard.descriptor, original)).count();
        assert_eq!(matches, 1, "unwrapped descriptor must retain its static identity");
    }
    assert_eq!(LEGACY.feature_flags & DECLARED_INSTANCE_STATE, 0);
    assert_ne!(INCOMPLETE.feature_flags & DECLARED_INSTANCE_STATE, 0);
    assert!(INCOMPLETE.destroy_instance.is_none());

    let id = 0x1234_0000_0004;
    // SAFETY: 使用旧描述符原有的回调对和本测试独有的对象 id。
    unsafe { LEGACY.create_instance.unwrap()(id) };
    assert_eq!(instance::with::<i32, _>(id, |value| *value), Some(17));
    unsafe { LEGACY.destroy_instance.unwrap()(id) };
    assert!(instance::with::<i32, _>(id, |_| ()).is_none());
}

thread_local! {
    static DROPS: RefCell<Vec<(&'static str, u64)>> = const { RefCell::new(Vec::new()) };
}

// 故意先写派生类：热重载不能依赖链接段顺序。
mod leaf {
    // 调用方的同名构造器不得影响类宏生成的 Option::Some 回调对。
    #[derive(Default)]
    struct Some;

    /// 无 base、无反射成员的零大小类型也独占一个声明层。
    #[rureal::uclass(base = "/Script/RurealGenerated.UStateChild_C")]
    #[derive(Default)]
    pub(super) struct UStateLeaf {
        _marker: Some,
    }
}

#[rureal::uclass(base = "/Script/RurealGenerated.UStateParent_C")]
#[derive(Default)]
struct UStateChild {
    base: Base<UStateParent>,
    history: Vec<u8>,
}

#[rureal::ufunction]
impl UStateChild {
    fn advance_history(&mut self) -> i32 {
        self.history.push(1);
        self.history.len() as i32
    }
}

impl Drop for UStateChild {
    fn drop(&mut self) {
        DROPS.with_borrow_mut(|events| events.push((Self::NAME, self.base.id())));
    }
}

#[rureal::uclass(base = "/Script/CoreUObject.Object")]
#[derive(Default)]
struct UStateParent {
    count: i32,
    base: Base<UStateParent>,
}

#[rureal::ufunction]
impl UStateParent {
    fn advance(&mut self) -> i32 {
        self.count += 10;
        self.count
    }
}

impl Drop for UStateParent {
    fn drop(&mut self) {
        DROPS.with_borrow_mut(|events| events.push((Self::NAME, self.base.id())));
    }
}

#[rureal::uclass(base = "/Script/RurealGenerated.UStateParent")]
struct UFailedChild {}

impl Default for UFailedChild {
    fn default() -> Self {
        panic!("constructor before insert")
    }
}

fn descriptor<T: ScriptClass>() -> (usize, &'static RsScriptClassDescriptor) {
    let (index, shard) = registry::collect_classes()
        .into_iter()
        .enumerate()
        // SAFETY: 本夹具所有类名均为静态、以 NUL 结尾的 C 字符串。
        .find(|(_, shard)| {
            unsafe { CStr::from_ptr(shard.descriptor.class_name) }.to_bytes() == T::NAME.as_bytes()
        })
        .expect("generated class");
    let class = shard.descriptor;
    assert_eq!(class.abi_version, rureal::sys::SCRIPT_ABI_VERSION);
    assert_ne!(class.feature_flags & rureal::sys::SCRIPT_CLASS_FEATURE_MODULE_INFO, 0);
    assert_ne!(class.feature_flags & DECLARED_INSTANCE_STATE, 0);
    assert!(class.create_instance.is_some() && class.destroy_instance.is_some(), "{}", T::NAME);
    (index, class)
}

fn advance<T: ScriptClass>(id: u64, output: &mut i32) -> i32 {
    let functions = registry::functions_for(T::NAME);
    assert_eq!(functions.len(), 1);
    let context = RsScriptCallContext {
        params: ptr::null_mut(),
        param_offsets: ptr::null(),
        return_address: ptr::from_mut(output).cast(),
        reserved: 0,
        function: ptr::null(),
    };
    // SAFETY: Advance 与 AdvanceHistory 均无输入且只有一个已初始化的 i32 返回槽。
    unsafe { functions[0].descriptor.invoke.expect("method")(id, &context) }
}

#[test]
fn generated_callbacks_keep_declaring_state_and_defer_only_the_borrowed_drop() {
    let (parent_index, parent) = descriptor::<UStateParent>();
    let (child_index, child) = descriptor::<UStateChild>();
    let (leaf_index, leaf) = descriptor::<leaf::UStateLeaf>();
    assert!(parent_index < child_index && child_index < leaf_index);
    DROPS.with_borrow_mut(Vec::clear);
    let id = 0x1234_0000_0001;
    let peer = id + 1;
    let mut output = -1;
    // SAFETY: 按宿主顺序以真实的同一对象 id 建立各层，重复回调必须幂等。
    unsafe {
        parent.create_instance.unwrap()(id);
        child.create_instance.unwrap()(id);
        leaf.create_instance.unwrap()(id);
        parent.create_instance.unwrap()(peer);
    }
    // 非宿主的旧接口不能移除仍由 UE 所有的声明，也不能注入缺失的子声明。
    instance::remove(id);
    instance::insert(peer, UStateChild::default());
    DROPS.with_borrow_mut(|events| {
        assert_eq!(events.as_slice(), &[(UStateChild::NAME, 0)]);
        events.clear();
    });
    assert_eq!(advance::<UStateChild>(peer, &mut output), RESULT_INVALID_ARGUMENT);
    assert_eq!(output, -1);
    // 同时借用首尾两层，中间层的方法仍能执行；已借用的父方法不能改借邻层。
    instance::with::<leaf::UStateLeaf, _>(id, |_| {
        instance::with::<UStateParent, _>(id, |parent| {
            assert_eq!(advance::<UStateChild>(id, &mut output), RESULT_OK);
            assert_eq!(output, 1);
            assert_eq!(advance::<UStateParent>(id, &mut output), RESULT_INVALID_ARGUMENT);
            assert_eq!(output, 1);
            assert_eq!(parent.count, 0);
        })
        .expect("parent state");
    })
    .expect("leaf state");
    assert_eq!(advance::<UStateParent>(id, &mut output), RESULT_OK);
    assert_eq!(output, 10);
    // SAFETY: 重复构造通知不能替换已有的父值。
    unsafe { parent.create_instance.unwrap()(id) };
    instance::with::<UStateChild, _>(id, |derived| {
        assert_eq!(derived.base.id(), id);
        assert_eq!(advance::<UStateParent>(id, &mut output), RESULT_OK);
        assert_eq!(output, 20);
        assert_eq!(advance::<UStateChild>(id, &mut output), RESULT_INVALID_ARGUMENT);
        assert_eq!(output, 20);
        // SAFETY: 模拟父方法返回后，派生方法仍在途时 UObject 被销毁。
        unsafe {
            leaf.destroy_instance.unwrap()(id);
            child.destroy_instance.unwrap()(id);
            child.destroy_instance.unwrap()(id);
        }
        assert!(instance::with::<leaf::UStateLeaf, _>(id, |_| ()).is_none());
        assert_eq!(advance::<UStateChild>(id, &mut output), RESULT_INVALID_ARGUMENT);
        assert_eq!(advance::<UStateParent>(id, &mut output), RESULT_OK);
        assert_eq!(output, 30);
        assert_eq!(derived.history, vec![1]);
        DROPS.with_borrow(|events| assert!(events.is_empty()));
    })
    .expect("derived state");
    // SAFETY: 父回调只清理该实例的父声明。
    unsafe { parent.destroy_instance.unwrap()(id) };
    assert_eq!(advance::<UStateParent>(id, &mut output), RESULT_INVALID_ARGUMENT);
    assert_eq!(output, 30);
    assert_eq!(advance::<UStateParent>(peer, &mut output), RESULT_OK);
    assert_eq!(output, 10);
    // SAFETY: 与 peer 的创建配对。
    unsafe { parent.destroy_instance.unwrap()(peer) };
    DROPS.with_borrow(|events| {
        assert_eq!(
            events.as_slice(),
            &[(UStateChild::NAME, id), (UStateParent::NAME, id), (UStateParent::NAME, peer)]
        );
    });
}

#[test]
fn failed_child_cleanup_cannot_pop_parent() {
    let (_, parent) = descriptor::<UStateParent>();
    let (_, child) = descriptor::<UFailedChild>();
    DROPS.with_borrow_mut(Vec::clear);
    let id = 0x1234_0000_0003;
    // SAFETY: 测试构造在 insert 前失败时宿主撤销已开始的声明。
    unsafe {
        parent.create_instance.unwrap()(id);
        child.create_instance.unwrap()(id);
        child.destroy_instance.unwrap()(id);
    }
    assert!(instance::with::<UFailedChild, _>(id, |_| ()).is_none());
    assert_eq!(instance::with::<UStateParent, _>(id, |p| p.base.id()), Some(id));
    // SAFETY: 清理剩余的父声明。
    unsafe { parent.destroy_instance.unwrap()(id) };
    DROPS.with_borrow(|events| assert_eq!(events.as_slice(), &[(UStateParent::NAME, id)]));
}

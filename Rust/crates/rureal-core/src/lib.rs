//! Rureal 脚本模块的运行时核心。
//!
//! 这一层负责与 Unreal 宿主的模块生命周期契约：校验并保留宿主表、路由 UTF-8 日志
//! 与错误消息、在 C ABI 边界上封闭 Rust panic、运行从链接段收集到的模块分片，
//! 并向宿主注册脚本类型描述符。

#![deny(unsafe_op_in_unsafe_fn)]

use std::any::Any;
use std::ffi::{CStr, CString};
use std::panic::{self, AssertUnwindSafe, PanicHookInfo};
use std::ptr;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Mutex, OnceLock};

use rureal_sys as sys;
pub use rureal_sys;

mod binding;
pub mod error;
mod runtime;
pub mod script;

pub(crate) use binding::binds;
pub use binding::engine;
pub use binding::extensions;
pub use binding::fastpath;
pub use binding::object;

pub use runtime::api;
pub use runtime::async_load;
pub use runtime::async_task;
pub use runtime::executor;
pub use runtime::instance;
pub(crate) use runtime::selftest;
pub use runtime::static_vars;
pub(crate) use runtime::storage;
pub use runtime::timer;

pub use script::asset_path::FTopLevelAssetPath;
pub use script::class_ref::SubclassOf;
pub use script::codec;
pub use script::container;
pub use script::delegate;
pub use script::descriptor;
pub use script::field_path::FFieldPath;
pub use script::gameplay_tag::GameplayTag;
pub use script::gameplay_tag_container::GameplayTagContainer;
pub use script::gameplay_tag_query::GameplayTagQuery;
pub use script::guid::FGuid;
pub use script::handle;
pub use script::input_event::{FInputEvent, FKeyEvent, FMargin};
pub use script::instanced_struct::FInstancedStruct;
pub use script::int_vector::{FIntPoint, FIntVector};
pub use script::key::FKey;
pub use script::lazy_ptr::LazyObjectPtr;
pub use script::matrix::{FMatrix, FMatrix44f};
pub use script::name::FName;
pub use script::primary_asset::{FPrimaryAssetId, FPrimaryAssetType};
pub use script::random_stream::FRandomStream;
pub use script::reflection::{UClass, UFunction, load_class, load_object};
pub use script::registry;
pub use script::soft_object_path::FSoftObjectPath;
pub use script::soft_ptr::{SoftClassPtr, SoftObjectPtr};
pub use script::text::FText;
pub use script::types;
pub use script::utf8_string::FUtf8String;
pub use script::value;
pub use script::vector4::{FVector2f, FVector3f, FVector4, FVector4f};
pub use script::weak_ptr::{StrongObjectPtr, WeakObjectPtr};

pub use api::{
    EEndPlayReason, IActor, IAsyncAction, IEditorSubsystem, IEngineSubsystem,
    IGameInstanceSubsystem, ILocalPlayerSubsystem, IObject, IWorldSubsystem,
};
pub use async_load::{
    AsyncClass, AsyncObject, AsyncPrimaryAsset, load_class_async, load_class_async_in_world,
    load_object_async, load_object_async_in_world, load_primary_asset, load_primary_asset_in_world,
};
pub use async_task::{run_on_background, run_on_game_thread};
pub use container::{RsArray, RsMap, RsSet, RurealKey};
pub use engine::{CallBuffer, FunctionLayout, ObjectPtr};
pub use error::{
    RurealError, RurealResult, ScriptError, ScriptErrorCode, ScriptErrorContext, ScriptResult,
};
pub use executor::{JoinHandle, spawn, spawn_detached, yield_now};
pub use extensions::{
    AssetManager, DataTable, EInputEvent, ETriggerEvent, StringTable, actor_bounds,
    actor_component_by_class, actor_component_by_name, actor_replicates,
    add_actor_replicated_sub_object, add_component_replicated_sub_object, bind_enhanced_action,
    bind_input_action, bind_input_axis, cancel_async_action, controller_local_player,
    create_user_widget, editor_object, engine_object, engine_subsystem, game_instance_subsystem,
    is_actor_replicated_sub_object, is_async_action_active, is_component_replicated,
    is_component_replicated_sub_object, is_gameplay_tag_valid, is_pie_active,
    local_player_subsystem, mark_actor_network_addressable, mark_object_as_garbage,
    matrix_from_rotator, mount_point_exists, object_is_in_blueprint, object_is_template,
    object_outer, print_string, register_async_action, register_gameplay_tag, register_mount_point,
    remove_actor_replicated_sub_object, remove_component_replicated_sub_object,
    remove_enhanced_binding, request_end_pie, resolve_soft_object, seamless_travel, server_travel,
    set_actor_replicates, set_async_ready_to_destroy, set_component_replicated,
    set_widget_owning_controller, unregister_mount_point, widget_owning_controller,
    widget_owning_local_player, world_game_instance, world_map_name, world_real_time_seconds,
    world_settings, world_subsystem, world_time_seconds, world_type,
};
pub use object::{Base, UObj, UObjView};
pub use registry::{ClassShard, FunctionShard, ModuleShard};
pub use script::ScriptClass;
pub use static_vars::{GameStaticVar, WorldStaticVar, clear_world as clear_world_static_vars};
pub use timer::{Delay, TimerHandle, set_interval, set_timeout, sleep};
pub use value::{InterfaceResult, Path, RurealValue, ScriptEnum, ToOwnedScriptValue, UInterface};

/// 由 `#[rureal::entry]` 宏提供的编译期元数据。
#[derive(Clone, Copy)]
pub struct ModuleMetadata {
    pub crate_name: &'static str,
    pub crate_version: &'static str,
}

/// 宿主回调与元数据副本，在库的整个生命周期内保留。
struct State {
    host: Host,
    metadata: ModuleMetadata,
    engine_version: String,
    project_dir: String,
}

struct Host {
    table: sys::RsHostTable,
}

// 该表在 entry 之后不可变；回调只在游戏线程上调用。
unsafe impl Send for Host {}
unsafe impl Sync for Host {}

impl Host {
    fn from_raw(table: &sys::RsHostTable) -> Result<Self, i32> {
        let host = Self {
            // Only callback addresses survive entry; metadata is copied separately into State.
            table: sys::RsHostTable {
                engine_version: ptr::null(),
                project_dir: ptr::null(),
                ..*table
            },
        };
        if let Some(name) = table.missing_required_callback() {
            host.report_error(
                sys::RESULT_ENTRY_FAILED,
                &format!("required host callback {name} is missing"),
            );
            return Err(sys::RESULT_ENTRY_FAILED);
        }
        Ok(host)
    }

    fn log(&self, level: u8, message: &str) {
        let Some(log) = self.table.log else {
            return;
        };

        let crate_name = to_c_string(current_crate_name());
        let message = to_c_string(message);

        // SAFETY: 回调属于宿主，并在模块生命周期内保持有效；
        // 两个 C 字符串的生命周期都长于本次调用。
        unsafe { log(crate_name.as_ptr(), message.as_ptr(), level) };
    }

    fn report_error(&self, code: i32, message: &str) {
        let Some(report) = self.table.report_error else {
            return;
        };

        let crate_name = to_c_string(current_crate_name());
        let message = to_c_string(message);

        // SAFETY: 与 `log` 相同。
        unsafe { report(crate_name.as_ptr(), message.as_ptr(), code) };
    }

    fn get_bound_function(
        &self,
        binder: &str,
        function: &str,
        param_size: i32,
    ) -> Option<*const core::ffi::c_void> {
        let get = self.table.get_bound_function?;
        let binder_name = to_c_string(binder);
        let function_name = to_c_string(function);

        // SAFETY: 回调属于宿主；两个 C 字符串的生命周期都覆盖本次调用。
        let pointer = unsafe { get(binder_name.as_ptr(), function_name.as_ptr(), param_size) };
        (!pointer.is_null()).then_some(pointer)
    }
}

static STATE: OnceLock<State> = OnceLock::new();
static SHUTDOWN: AtomicBool = AtomicBool::new(false);
static ACTIVE_CALLS: AtomicU32 = AtomicU32::new(0);
static ENGINE_SELF_TEST: Mutex<Option<fn() -> i32>> = Mutex::new(None);

fn state() -> Option<&'static State> {
    STATE.get()
}

fn current_crate_name() -> &'static str {
    state().map(|state| state.metadata.crate_name).unwrap_or("rureal")
}

fn to_c_string(value: &str) -> CString {
    // 内部 NUL 会截断 C 字符串，转换前先剔除。
    let bytes: Vec<u8> = value.bytes().filter(|byte| *byte != 0).collect();
    CString::new(bytes).unwrap_or_default()
}

/// 同步复制宿主元数据，避免在模块状态中保留宿主字符串的借用。
///
/// # Safety
/// A non-null pointer must address an immutable NUL-terminated byte string for this call.
unsafe fn copy_host_text(pointer: *const core::ffi::c_char) -> String {
    if pointer.is_null() {
        return "<unknown>".to_owned();
    }

    // SAFETY: The caller supplies the string for the duration of the copy.
    unsafe { CStr::from_ptr(pointer) }.to_str().unwrap_or("<invalid utf-8>").to_owned()
}

fn panic_payload_message(payload: &(dyn Any + Send)) -> String {
    if let Some(message) = payload.downcast_ref::<&str>() {
        (*message).to_string()
    } else if let Some(message) = payload.downcast_ref::<String>() {
        message.clone()
    } else {
        "<non-string panic payload>".to_string()
    }
}

fn panic_location(info: &PanicHookInfo<'_>) -> String {
    info.location()
        .map(|location| format!("{}:{}:{}", location.file(), location.line(), location.column()))
        .unwrap_or_else(|| "<unknown location>".to_string())
}

fn install_panic_hook() {
    let chained = panic::take_hook();

    panic::set_hook(Box::new(move |info: &PanicHookInfo<'_>| {
        let location = panic_location(info);
        let message = panic_payload_message(info.payload());
        log_error(&format!("panic at {location}: {message}"));
        chained(info);
    }));
}

/// 将信息级消息路由到宿主日志。
pub fn log_info(message: &str) {
    with_host(|host| host.log(sys::LOG_INFO, message));
}

/// 将警告级消息路由到宿主日志。
pub fn log_warn(message: &str) {
    with_host(|host| host.log(sys::LOG_WARNING, message));
}

/// 将错误级消息路由到宿主日志。
pub fn log_error(message: &str) {
    with_host(|host| host.log(sys::LOG_ERROR, message));
}

/// 宿主上报的绝对项目目录；未连接宿主时返回空串。
pub fn project_dir() -> &'static str {
    state().map(|state| state.project_dir.as_str()).unwrap_or("")
}

fn with_host(action: impl FnOnce(&Host)) {
    if let Some(state) = state() {
        action(&state.host);
    }
}

/// 在脚本调用运行期间，使该调用对宿主可见。
pub struct CallGuard;

impl CallGuard {
    /// 将一次脚本调用标记为在途。
    pub fn enter() -> Self {
        ACTIVE_CALLS.fetch_add(1, Ordering::AcqRel);
        Self
    }
}

impl Drop for CallGuard {
    fn drop(&mut self) {
        ACTIVE_CALLS.fetch_sub(1, Ordering::AcqRel);
    }
}

/// 当前正在本库中执行的脚本调用数。
pub fn active_calls() -> u32 {
    ACTIVE_CALLS.load(Ordering::Acquire)
}

/// 运行一次脚本调用，并在 C ABI 边界处封闭任何 panic。
pub fn guard_invoke<R>(action: impl FnOnce() -> R) -> Option<R> {
    match panic::catch_unwind(AssertUnwindSafe(action)) {
        Ok(value) => Some(value),
        Err(payload) => {
            let message = panic_payload_message(payload.as_ref());
            report_error_structured(
                sys::RESULT_PANIC,
                sys::ERROR_CATEGORY_PANIC,
                &format!("script invocation panic contained: {message}"),
                "guard_invoke",
            );
            None
        }
    }
}

#[macro_export]
macro_rules! info {
    ($($arg:tt)*) => {
        $crate::log_info(&::std::format!($($arg)*))
    };
}

#[macro_export]
macro_rules! warn {
    ($($arg:tt)*) => {
        $crate::log_warn(&::std::format!($($arg)*))
    };
}

#[macro_export]
macro_rules! error {
    ($($arg:tt)*) => {
        $crate::log_error(&::std::format!($($arg)*))
    };
}

/// 每个已加载脚本库实例唯一的稳定标识。
///
/// 该地址位于本动态库的数据段，因此不同加载实例不会相同。宿主用它把异步
/// 任务归属到具体模块。
static MODULE_TOKEN: u8 = 0;

/// 返回当前脚本库的模块令牌。
pub fn module_token() -> u64 {
    &MODULE_TOKEN as *const u8 as u64
}

/// 入口导出实现；由宏生成的 `rureal_entry` 调用。
///
/// # Safety
/// The host must meet [`sys::RsHostTable::read_for_entry`]'s pointer contract.
/// Non-null metadata strings must be readable through entry. Any callback or
/// resolved function address must remain callable for as long as the module can
/// use it, and its implementation must follow the host ABI.
pub unsafe fn entry_impl(host: *const sys::RsHostTable, metadata: ModuleMetadata) -> i32 {
    match panic::catch_unwind(AssertUnwindSafe(|| unsafe { entry_impl_inner(host, metadata) })) {
        Ok(code) => code,
        Err(payload) => {
            let message = panic_payload_message(payload.as_ref());
            log_error(&format!("module entry panicked: {message}"));
            report_error_structured(
                sys::RESULT_PANIC,
                sys::ERROR_CATEGORY_PANIC,
                &format!("module entry panic contained: {message}"),
                "entry",
            );
            sys::RESULT_PANIC
        }
    }
}

unsafe fn entry_impl_inner(host: *const sys::RsHostTable, metadata: ModuleMetadata) -> i32 {
    // SAFETY: The caller supplies the prefix and, if compatible, the complete table.
    let table = match unsafe { sys::RsHostTable::read_for_entry(host) } {
        Ok(table) => table,
        Err(code) => return code,
    };
    let host = match Host::from_raw(&table) {
        Ok(host) => host,
        Err(code) => return code,
    };

    if STATE
        .set(State {
            host,
            metadata,
            // SAFETY: Non-null metadata remains valid until entry returns.
            engine_version: unsafe { copy_host_text(table.engine_version) },
            // SAFETY: Same entry-borrow contract as EngineVersion.
            project_dir: unsafe { copy_host_text(table.project_dir) },
        })
        .is_err()
    {
        if let Some(state) = state() {
            state
                .host
                .log(sys::LOG_WARNING, "rureal_entry called twice; re-initialization rejected");
        }
        return sys::RESULT_ENTRY_FAILED;
    }

    let state = state().expect("state is set before use");
    let Some(registration) = binds::resolve_registration(&state.host) else {
        state.host.report_error(
            sys::RESULT_ENTRY_FAILED,
            "required script registration bindings unavailable",
        );
        return sys::RESULT_ENTRY_FAILED;
    };

    if binds::resolve(&state.host).is_err() {
        return sys::RESULT_ENTRY_FAILED;
    }

    // Check the ownership ABI before any registration can publish types or queue descriptors.
    let class_descriptors = script::build_class_descriptors();
    let register_script_class_v2 = if class_descriptors
        .iter()
        .any(|descriptor| matches!(descriptor, script::ClassDescriptor::Owned(_)))
    {
        let Some(register) = binds::keyed::Bind_RsScript::RegisterScriptClassV2.resolve_optional()
        else {
            report_error_structured(
                sys::RESULT_REGISTRATION_FAILED,
                sys::ERROR_CATEGORY_REGISTRATION,
                "assembled script class descriptors require a compatible Bind_RsScript.RegisterScriptClassV2",
                "entry",
            );
            return sys::RESULT_REGISTRATION_FAILED;
        };
        Some(register)
    } else {
        None
    };

    // Probe independently; absence disables CallBuffer without blocking module registration.
    let _ = binds::call_frame();
    install_panic_hook();
    static_vars::install_world_cleanup();

    if let Some(resolved) = binds::get() {
        let callback = storage::on_object_deleted as *const () as *mut core::ffi::c_void;
        // SAFETY: 该回调在本动态库中存活，直至模块生命周期结束。
        unsafe { (resolved.instance_table_register_deletion_callback)(callback) };
    }

    let mut registration_failed = false;
    {
        for shard in registry::collect_enums() {
            if !unsafe { (registration.register_script_enum)(shard.descriptor) } {
                registration_failed = true;
                report_error_structured(
                    sys::RESULT_REGISTRATION_FAILED,
                    sys::ERROR_CATEGORY_REGISTRATION,
                    "script enum registration failed",
                    "entry",
                );
            }
        }

        let mut pending_structs = registry::collect_structs();
        while !pending_structs.is_empty() {
            let count = pending_structs.len();
            let mut deferred = Vec::new();
            for shard in pending_structs {
                // SAFETY: 描述符在模块生命周期内保持有效。
                if !unsafe { (registration.register_script_struct)(shard.descriptor) } {
                    deferred.push(shard);
                }
            }

            if deferred.len() == count {
                registration_failed = true;
                report_error_structured(
                    sys::RESULT_REGISTRATION_FAILED,
                    sys::ERROR_CATEGORY_REGISTRATION,
                    "script struct registration failed; unresolved struct dependencies or unsupported fields",
                    "entry",
                );
                break;
            }
            pending_structs = deferred;
        }

        for shard in registry::collect_delegates() {
            if !unsafe { (registration.register_script_delegate)(shard.descriptor) } {
                registration_failed = true;
                report_error_structured(
                    sys::RESULT_REGISTRATION_FAILED,
                    sys::ERROR_CATEGORY_REGISTRATION,
                    "script delegate registration failed",
                    "entry",
                );
            }
        }

        for shard in registry::collect_interfaces() {
            if !unsafe { (registration.register_script_interface)(shard.descriptor) } {
                registration_failed = true;
                report_error_structured(
                    sys::RESULT_REGISTRATION_FAILED,
                    sys::ERROR_CATEGORY_REGISTRATION,
                    "script interface registration failed",
                    "entry",
                );
            }
        }

        for descriptor in class_descriptors {
            let accepted = match descriptor {
                script::ClassDescriptor::Static(descriptor) => {
                    // SAFETY: The static descriptor lives until the module is unloaded.
                    unsafe { (registration.register_script_class)(descriptor) }
                }
                script::ClassDescriptor::Owned(descriptor) => {
                    let register = register_script_class_v2.expect("checked before registration");
                    // SAFETY: The versioned v2 binding implements the ownership contract.
                    unsafe { descriptor.register(register) }
                }
            };
            if !accepted {
                registration_failed = true;
                report_error_structured(
                    sys::RESULT_REGISTRATION_FAILED,
                    sys::ERROR_CATEGORY_REGISTRATION,
                    "script class registration failed",
                    "entry",
                );
            }
        }

        for shard in registry::collect_delegate_impls() {
            let Ok(class_name) = std::ffi::CString::new(shard.class_name) else {
                continue;
            };
            if !unsafe {
                (registration.register_script_delegate_impl)(
                    class_name.as_ptr(),
                    shard.property_name,
                )
            } {
                registration_failed = true;
                report_error_structured(
                    sys::RESULT_REGISTRATION_FAILED,
                    sys::ERROR_CATEGORY_REGISTRATION,
                    "script delegate implementation registration failed",
                    "entry",
                );
            }
        }
    }

    register_module_extension();

    if registration_failed {
        state.host.report_error(
            sys::RESULT_REGISTRATION_FAILED,
            "module registration failed; the host must roll back published types",
        );
        return sys::RESULT_REGISTRATION_FAILED;
    }

    state.host.log(
        sys::LOG_INFO,
        &format!(
            "runtime online: crate={} version={} abi={} capabilities=0x{:x} engine={}",
            state.metadata.crate_name,
            state.metadata.crate_version,
            sys::ABI_VERSION,
            crate::host_capabilities(),
            state.engine_version
        ),
    );

    let shards = registry::collect();
    if shards.is_empty() {
        log_warn("no module shards registered; the entry completed without user initialization");
    }

    let mut result = sys::RESULT_OK;
    for shard in &shards {
        let mut context = InitContext {
            _private: (),
        };
        let outcome = panic::catch_unwind(AssertUnwindSafe(|| (shard.init)(&mut context)));

        if let Err(payload) = outcome {
            log_error(&format!(
                "module shard '{}' panicked during initialization: {}",
                shard.name,
                panic_payload_message(payload.as_ref())
            ));
            result = sys::RESULT_PANIC;
        }
    }

    result
}

/// 关闭导出实现。静态量在库卸载前保持有效。
///
/// 可重复调用。调用前提：宿主在游戏线程执行关闭导出；实例、生命周期与自检
/// 状态是线程局部量，本地清理路径只覆盖该游戏线程。
pub fn shutdown_impl() {
    if let Err(payload) = panic::catch_unwind(AssertUnwindSafe(shutdown_impl_inner)) {
        let message = panic_payload_message(payload.as_ref());
        log_error(&format!("module shutdown panicked: {message}"));
    }
    SHUTDOWN.store(true, Ordering::SeqCst);
}

fn shutdown_impl_inner() {
    // 先注销宿主持有的本模块回调，再运行用户 shutdown；否则卸载后宿主仍会
    // 跳入已释放代码。
    static_vars::uninstall_world_cleanup();

    if let Some(binds) = binds::get() {
        let callback = storage::on_object_deleted as *const () as *mut core::ffi::c_void;
        // SAFETY: 该回调在 entry 中注册，模块仍处于可调用状态。
        unsafe { (binds.instance_table_unregister_deletion_callback)(callback) };
    }

    let mut shards = registry::collect_shutdowns();
    for shard in shards.drain(..).rev() {
        let outcome = panic::catch_unwind(AssertUnwindSafe(|| (shard.shutdown)()));
        if let Err(payload) = outcome {
            log_error(&format!(
                "module shutdown '{}' panicked: {}",
                shard.name,
                panic_payload_message(payload.as_ref())
            ));
        }
    }

    cleanup_local_state();

    with_host(|host| host.log(sys::LOG_INFO, "runtime offline"));
}

/// 清理本模块保留在 Rust 侧的全部本地状态。
///
/// 各步骤均幂等：先关闭执行器并释放未完成 Future，再释放实例值与自检强引用句柄，
/// 最后仅清空本模块的 codec 元数据缓存。共享 codec arena 由宿主生命周期管理，
/// 此处不调用 `reset_registry`。
fn cleanup_local_state() {
    contained_cleanup("executor", executor::cleanup);
    contained_cleanup("instance", instance::cleanup);
    contained_cleanup("selftest", selftest::cleanup);
    contained_cleanup("codec", codec::cleanup);
}

fn contained_cleanup(step: &str, cleanup: impl FnOnce()) {
    if let Err(payload) = panic::catch_unwind(AssertUnwindSafe(cleanup)) {
        log_error(&format!(
            "module shutdown cleanup '{step}' panicked: {}",
            panic_payload_message(payload.as_ref())
        ));
    }
}

/// 是否观测到关闭导出被调用。
pub fn shutdown_requested() -> bool {
    SHUTDOWN.load(Ordering::SeqCst)
}

/// 在封闭边界内运行一次故意的 panic。
///
/// panic 被捕获并上报时返回 [`sys::RESULT_PANIC`]；未发生 panic 时返回
/// [`sys::RESULT_OK`]。
pub fn panic_self_test_impl() -> i32 {
    let outcome = panic::catch_unwind(|| -> () { panic!("rureal self-test panic (expected)") });

    match outcome {
        Ok(()) => sys::RESULT_OK,
        Err(payload) => {
            let message = panic_payload_message(payload.as_ref());
            report_error_structured(
                sys::RESULT_PANIC,
                sys::ERROR_CATEGORY_PANIC,
                &format!("self-test panic contained: {message}"),
                "panic_self_test",
            );
            sys::RESULT_PANIC
        }
    }
}

/// 自检导出实现；由宏生成的 `rureal_self_test` 调用。
pub fn self_test_impl(op: u32, arg: u64) -> i32 {
    let outcome = panic::catch_unwind(AssertUnwindSafe(|| selftest::dispatch(op, arg)));

    match outcome {
        Ok(code) => code,
        Err(payload) => {
            let message = panic_payload_message(payload.as_ref());
            log_error(&format!("self-test op {op} panicked: {message}"));
            sys::RESULT_PANIC
        }
    }
}

/// 宿主通过 `Bind_RurealHost` 暴露的可选能力集合。
pub fn host_capabilities() -> u64 {
    binds::host_capabilities()
}

/// 宿主是否声明了某项可选能力。
pub fn host_has_capability(capability: u64) -> bool {
    host_capabilities() & capability != 0
}

/// 通过可选 `Bind_RurealHost.ReportErrorV2` 上报结构化错误；缺失时回退旧回调。
pub(crate) fn report_error_structured(code: i32, category: i32, message: &str, context: &str) {
    if crate::state().is_none() {
        return;
    }

    static REPORT: OnceLock<Option<binds::keyed::Bind_RurealHost::ReportErrorV2Fn>> =
        OnceLock::new();
    let report = binds::cached_optional(&REPORT, || {
        binds::keyed::Bind_RurealHost::ReportErrorV2.resolve_optional()
    });

    if let Some(report) = report {
        let crate_name = to_c_string(current_crate_name());
        let message = to_c_string(message);
        let context = to_c_string(context);
        // SAFETY: 回调属于宿主；所有字符串生命周期覆盖本次调用。
        unsafe { report(crate_name.as_ptr(), code, category, message.as_ptr(), context.as_ptr()) };
        return;
    }

    with_host(|host| host.report_error(code, &format!("[{category}] {message} ({context})")));
}

/// 注册当前模块的通用扩展；宿主不支持时静默跳过。
pub(crate) fn register_module_extension() {
    let Some(register) = binds::keyed::Bind_RsScript::RegisterScriptExtensionsV2.resolve_optional()
    else {
        return;
    };
    let Some(state) = state() else {
        return;
    };

    let Ok(name) = CString::new(state.metadata.crate_name) else {
        return;
    };
    let Ok(version) = CString::new(state.metadata.crate_version) else {
        return;
    };
    let info = sys::RsModuleInfoExtension {
        schema_version: 1,
        pad: 0,
        module_name: name.as_ptr(),
        module_version: version.as_ptr(),
    };
    let extension = sys::RsScriptExtension {
        scope: sys::SCRIPT_EXTENSION_SCOPE_MODULE,
        kind: sys::SCRIPT_EXTENSION_MODULE_INFO,
        size: core::mem::size_of::<sys::RsScriptExtension>() as i32,
        data_size: core::mem::size_of::<sys::RsModuleInfoExtension>() as i32,
        owner_path: name.as_ptr(),
        data: ptr::from_ref(&info).cast(),
    };

    // SAFETY: 记录、载荷和字符串在本次调用期间均有效；v2 宿主同步复制所需数据，不保留调用方地址。
    if !unsafe { register(&extension, 1) } {
        log_error("module extension registration failed; see host log for details");
    }
}

/// 将 `task` 调度到游戏线程的下一个任务。
///
/// 仅支持普通函数指针；闭包需改写为模块级函数，捕获的状态存放于模块存储中。
/// 该路径与 [`async_task::run_on_game_thread`] 共用 panic 隔离。
pub fn defer(task: fn()) -> bool {
    async_task::run_on_game_thread(task)
}

/// 注册由 `rureal.TestEngineCalls` 执行的引擎调用自检。
pub fn register_engine_self_test(callback: fn() -> i32) {
    *ENGINE_SELF_TEST.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(callback);
}

pub(crate) fn run_engine_self_test() -> i32 {
    let callback = *ENGINE_SELF_TEST.lock().unwrap_or_else(|poisoned| poisoned.into_inner());

    match callback {
        Some(callback) => callback(),
        // 未使用引擎绑定的模块无需实现自检；缺失回调不代表失败。
        None => 0,
    }
}

/// 传递给模块分片初始化函数的上下文。
pub struct InitContext {
    _private: (),
}

impl InitContext {
    /// 脚本 crate 的名称，取自 `CARGO_PKG_NAME`。
    pub fn crate_name(&self) -> &'static str {
        current_crate_name()
    }

    /// 宿主上报的引擎版本，例如 `5.8.0-...`。
    pub fn engine_version(&self) -> &'static str {
        state().map(|state| state.engine_version.as_str()).unwrap_or("<unknown>")
    }

    /// 宿主上报的绝对项目目录。
    pub fn project_dir(&self) -> &'static str {
        state().map(|state| state.project_dir.as_str()).unwrap_or("<unknown>")
    }

    /// 将信息级消息路由到宿主日志。
    pub fn log_info(&self, message: &str) {
        log_info(message);
    }

    /// 将警告级消息路由到宿主日志。
    pub fn log_warn(&self, message: &str) {
        log_warn(message);
    }

    /// 将错误级消息路由到宿主日志。
    pub fn log_error(&self, message: &str) {
        log_error(message);
    }
}

#[cfg(test)]
mod tests {

    #[test]
    fn host_table_rejects_missing_required_lookup() {
        use super::{Host, sys};

        let table = sys::RsHostTable {
            abi_version: sys::ABI_VERSION,
            size: core::mem::size_of::<sys::RsHostTable>() as i32,
            engine_version: core::ptr::null(),
            project_dir: core::ptr::null(),
            log: None,
            report_error: None,
            get_bound_function: None,
        };
        assert!(matches!(Host::from_raw(&table), Err(sys::RESULT_ENTRY_FAILED)));
    }

    #[test]
    fn guard_invoke_contains_panics() {
        assert!(crate::guard_invoke(|| panic!("contained")).is_none());
    }

    #[test]
    fn host_capabilities_are_empty_without_host() {
        assert_eq!(crate::host_capabilities(), 0);
        assert!(!crate::host_has_capability(rureal_sys::CAPABILITY_TASK_SCHEDULER_V2));
    }

    #[test]
    fn structured_errors_without_host_are_ignored() {
        crate::report_error_structured(
            rureal_sys::RESULT_INVALID_ARGUMENT,
            rureal_sys::ERROR_CATEGORY_RUNTIME,
            "test",
            "unit",
        );
    }
}

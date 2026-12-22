//! 针对宿主扁平 C API 注册表的命名绑定解析。
//!
//! The legacy registry checks total argument bytes, not type identity. Versioned
//! binding keys can keep incompatible interfaces out of the legacy lookup path.

use core::ffi::{c_char, c_void};
use std::sync::OnceLock;

use rureal_sys as sys;

use crate::Host;

include!(concat!(env!("OUT_DIR"), "/binding_policy.rs"));

static BINDS: OnceLock<Binds> = OnceLock::new();
static REFLECTION: OnceLock<Option<ReflectionBinds>> = OnceLock::new();

struct FrameBinding<T> {
    key: &'static str,
    param_size: i32,
    signature: core::marker::PhantomData<fn() -> T>,
}

impl<T: Copy> FrameBinding<T> {
    fn resolve(&self, host: &Host) -> Option<T> {
        resolve_binding(host, FRAME_BINDER, self.key, self.param_size)
    }
}

/// Typed lookup for a shared c64 signature; never probes an unversioned name.
pub(crate) struct KeyedBinding<T> {
    binder: &'static str,
    key: &'static str,
    param_size: i32,
    signature: core::marker::PhantomData<fn() -> T>,
}

impl<T: Copy> KeyedBinding<T> {
    const fn new(binder: &'static str, key: &'static str, param_size: i32) -> Self {
        Self {
            binder,
            key,
            param_size,
            signature: core::marker::PhantomData,
        }
    }

    fn resolve(&self, host: &Host) -> Option<T> {
        resolve_binding(host, self.binder, self.key, self.param_size)
    }

    fn resolve_required_registration(&self, host: &Host, name: &str) -> Option<T> {
        self.resolve(host).or_else(|| {
            host.log(sys::LOG_ERROR, &format!("required registration binding unavailable: {name}"));
            None
        })
    }

    pub(crate) fn resolve_optional(&self) -> Option<T> {
        self.resolve(&crate::state()?.host)
    }
}

// Match the native binder/function spelling. Some host exports have no in-tree Rust caller.
#[allow(non_snake_case, non_upper_case_globals, dead_code)]
pub(crate) mod keyed {
    use super::{KeyedBinding, c_char, c_void, sys};
    include!(concat!(env!("OUT_DIR"), "/keyed_bindings.rs"));
}
use keyed::Bind_RurealHost;

include!(concat!(env!("OUT_DIR"), "/forward_frame_abi.rs"));

const _: () = {
    use core::mem::{align_of, size_of};

    assert!(size_of::<*const c_void>() == 8 && align_of::<*const c_void>() == 8);
    assert!(size_of::<i32>() == 4 && align_of::<i32>() == 4);
    assert!(size_of::<u64>() == 8 && align_of::<u64>() == 8);
    assert!(size_of::<c_char>() == 1 && align_of::<c_char>() == 1);
};

fn resolve_call_frame(host: &Host) -> Option<DescribeCallFrame> {
    DESCRIBE.resolve(host)
}

/// Creation, release, frame identity, and typed slot validation are negotiated together.
#[derive(Clone, Copy)]
pub(crate) struct OwnedCallFrameBinds {
    pub create: CreateOwnedCallFrame,
    pub release: ReleaseOwnedCallFrame,
    pub live: OwnedCallFrameLive,
    pub slot_width: OwnedCallFrameSlotWidth,
}

fn resolve_owned_call_frames(host: &Host) -> Result<OwnedCallFrameBinds, &'static str> {
    Ok(OwnedCallFrameBinds {
        create: CREATE.resolve(host).ok_or(CREATE.key)?,
        release: RELEASE.resolve(host).ok_or(RELEASE.key)?,
        slot_width: SLOT_WIDTH.resolve(host).ok_or(SLOT_WIDTH.key)?,
        live: LIVE.resolve(host).ok_or(LIVE.key)?,
    })
}

#[cfg(test)]
pub(crate) mod delegate_test_support {
    use super::*;
    use std::cell::Cell;

    pub(crate) struct DelegateTestBinds {
        pub reflection: ReflectionBinds,
        pub describe: DescribeCallFrame,
        pub owned: OwnedCallFrameBinds,
        pub container_match: OwnedCallFrameContainerMatch,
    }

    #[derive(Clone, Copy, Default)]
    struct TestBindings {
        delegate: Option<&'static DelegateTestBinds>,
        reflection: Option<&'static ReflectionBinds>,
    }

    thread_local! {
        static BINDINGS: Cell<TestBindings> = const {
            Cell::new(TestBindings { delegate: None, reflection: None })
        };
    }

    pub(super) fn bindings() -> Option<&'static DelegateTestBinds> {
        BINDINGS.with(|bindings| bindings.get().delegate)
    }

    pub(super) fn reflection() -> Option<&'static ReflectionBinds> {
        BINDINGS.with(|bindings| bindings.get().reflection)
    }

    pub(crate) fn with_bindings<T>(
        bindings: &'static DelegateTestBinds,
        test: impl FnOnce() -> T,
    ) -> T {
        with_test_bindings(
            TestBindings {
                delegate: Some(bindings),
                reflection: Some(&bindings.reflection),
            },
            test,
        )
    }

    pub(crate) fn with_reflection<T>(
        reflection: &'static ReflectionBinds,
        test: impl FnOnce() -> T,
    ) -> T {
        let bindings = TestBindings {
            reflection: Some(reflection),
            ..BINDINGS.get()
        };
        with_test_bindings(bindings, test)
    }

    // Do not populate the process-wide OnceLocks with a fixture host.
    fn with_test_bindings<T>(bindings: TestBindings, test: impl FnOnce() -> T) -> T {
        struct Restore(TestBindings);
        impl Drop for Restore {
            fn drop(&mut self) {
                BINDINGS.set(self.0);
            }
        }
        let _restore = Restore(BINDINGS.replace(bindings));
        test()
    }

    pub(super) trait UnusedBinding {
        fn unused() -> Self;
    }

    impl<T> UnusedBinding for Option<T> {
        fn unused() -> Self {
            None
        }
    }

    // Unused required entries still need real function pointers of the correct ABI.
    macro_rules! unused_callback {
        ($($arg:ident),*) => {
            impl<R, $($arg,)*> UnusedBinding for unsafe extern "C" fn($($arg),*) -> R {
                fn unused() -> Self {
                    unsafe extern "C" fn unexpected<R, $($arg,)*>($(_: $arg),*) -> R {
                        std::process::abort()
                    }
                    unexpected::<R, $($arg,)*>
                }
            }
        };
    }
    unused_callback!();
    unused_callback!(A);
    unused_callback!(A, B);
    unused_callback!(A, B, C);
    unused_callback!(A, B, C, D);
    unused_callback!(A, B, C, D, E);
    unused_callback!(A, B, C, D, E, F);
    unused_callback!(A, B, C, D, E, F, G);
    unused_callback!(A, B, C, D, E, F, G, H);
    unused_callback!(A, B, C, D, E, F, G, H, I);
    unused_callback!(A, B, C, D, E, F, G, H, I, J);
}

/// Thread-local reference-pool override used only by unit tests.
#[cfg(test)]
pub(crate) mod reference_pool_test_support {
    use std::cell::RefCell;

    #[derive(Clone, Copy)]
    pub(crate) struct ReferencePoolOverride {
        pub add_strong: fn(u64) -> bool,
        pub release_strong: fn(u64),
        pub is_object_alive: fn(u64) -> bool,
    }

    thread_local! {
        static OVERRIDE: RefCell<Option<ReferencePoolOverride>> = const { RefCell::new(None) };
    }

    struct Restore(Option<ReferencePoolOverride>);

    impl Drop for Restore {
        fn drop(&mut self) {
            OVERRIDE.with(|cell| *cell.borrow_mut() = self.0);
        }
    }

    pub(crate) fn with_reference_pool<T>(
        override_callbacks: ReferencePoolOverride,
        test: impl FnOnce() -> T,
    ) -> T {
        let previous = OVERRIDE.with(|cell| cell.replace(Some(override_callbacks)));
        let _restore = Restore(previous);
        test()
    }

    pub(super) fn add_strong(id: u64) -> Option<bool> {
        OVERRIDE.with(|cell| {
            let callbacks = *cell.borrow();
            callbacks.map(|callbacks| (callbacks.add_strong)(id))
        })
    }

    pub(super) fn release_strong(id: u64) -> bool {
        OVERRIDE.with(|cell| {
            let callbacks = *cell.borrow();
            callbacks.map_or(false, |callbacks| {
                (callbacks.release_strong)(id);
                true
            })
        })
    }

    pub(super) fn is_object_alive(id: u64) -> Option<bool> {
        OVERRIDE.with(|cell| {
            let callbacks = *cell.borrow();
            callbacks.map(|callbacks| (callbacks.is_object_alive)(id))
        })
    }
}

/// Add a strong reference; `None` means host bindings are unavailable.
pub(crate) fn reference_pool_add_strong(id: u64) -> Option<bool> {
    #[cfg(test)]
    if let Some(result) = reference_pool_test_support::add_strong(id) {
        return Some(result);
    }
    let binds = get()?;
    // SAFETY: 宿主注册的引用池绑定接受普通对象 id。
    Some(unsafe { (binds.reference_pool_add_strong)(id) })
}

/// Release a strong reference; unavailable bindings are ignored on this best-effort drop path.
pub(crate) fn reference_pool_release_strong(id: u64) {
    #[cfg(test)]
    if reference_pool_test_support::release_strong(id) {
        return;
    }
    if let Some(binds) = get() {
        // SAFETY: 拥有句柄只释放自身持有的强引用。
        unsafe { (binds.reference_pool_release_strong)(id) };
    }
}

/// Check object liveness; `None` means host bindings are unavailable.
pub(crate) fn reference_pool_is_object_alive(id: u64) -> Option<bool> {
    #[cfg(test)]
    if let Some(result) = reference_pool_test_support::is_object_alive(id) {
        return Some(result);
    }
    let binds = get()?;
    // SAFETY: 宿主注册的引用池绑定接受普通对象 id。
    Some(unsafe { (binds.reference_pool_is_object_alive)(id) })
}

/// Host handle-registry bindings introduced for host-assigned type/member ids.
#[derive(Clone, Copy)]
pub(crate) struct HandleBindings {
    // Read through the cfg(test) mock table; production epoch lookup resolves
    // the standalone epoch binding so it can prefer it independently.
    #[allow(dead_code)]
    pub get_epoch: keyed::Bind_RsScript::GetHandleRegistryEpochFn,
    pub resolve_type: keyed::Bind_RsScript::ResolveTypeHandleFn,
    pub resolve_member: keyed::Bind_RsScript::ResolveMemberHandleFn,
    pub validate_type: keyed::Bind_RsScript::ValidateTypeHandleFn,
    pub validate_member: keyed::Bind_RsScript::ValidateMemberHandleFn,
}

/// Generic data-oriented codec bindings.
#[derive(Clone, Copy)]
pub(crate) struct CodecBindings {
    pub get_builtin: keyed::Bind_RsScript::ValueCodecGetBuiltinFn,
    pub compose_container_owned: keyed::Bind_RsScript::ValueCodecComposeContainerOwnedFn,
    pub compose_struct_owned: keyed::Bind_RsScript::ValueCodecComposeStructOwnedFn,
    pub describe: keyed::Bind_RsScript::ValueCodecDescribeFn,
    pub read_value: keyed::Bind_RsScript::ValueCodecReadValueFn,
    pub write_value: keyed::Bind_RsScript::ValueCodecWriteValueFn,
    pub clone_value: keyed::Bind_RsScript::ValueCodecCloneValueFn,
    pub get_value_size: keyed::Bind_RsScript::ValueCodecGetValueSizeFn,
    pub container_op: keyed::Bind_RsScript::ValueCodecContainerOpFn,
    pub validate: keyed::Bind_RsScript::ValueCodecValidateFn,
    pub reset_registry: keyed::Bind_RsScript::ValueCodecResetRegistryFn,
}

#[cfg(test)]
pub(crate) mod bridge_test_support {
    use super::*;
    use std::cell::Cell;

    #[derive(Clone, Copy, Default)]
    struct Overrides {
        handles: Option<&'static HandleBindings>,
        codec: Option<&'static CodecBindings>,
    }

    thread_local! {
        static OVERRIDES: Cell<Overrides> = const {
            Cell::new(Overrides { handles: None, codec: None })
        };
    }

    pub(crate) fn handle_bindings() -> Option<&'static HandleBindings> {
        OVERRIDES.with(|overrides| overrides.get().handles)
    }

    pub(crate) fn codec_bindings() -> Option<&'static CodecBindings> {
        OVERRIDES.with(|overrides| overrides.get().codec)
    }

    pub(crate) fn with_handle_bindings<T>(
        bindings: &'static HandleBindings,
        test: impl FnOnce() -> T,
    ) -> T {
        let previous = OVERRIDES.with(|overrides| overrides.get());
        OVERRIDES.with(|overrides| {
            overrides.set(Overrides {
                handles: Some(bindings),
                codec: previous.codec,
            });
        });
        struct Restore(Overrides);
        impl Drop for Restore {
            fn drop(&mut self) {
                OVERRIDES.with(|overrides| overrides.set(self.0));
            }
        }
        let _restore = Restore(previous);
        test()
    }

    pub(crate) fn with_codec_bindings<T>(
        bindings: &'static CodecBindings,
        test: impl FnOnce() -> T,
    ) -> T {
        let previous = OVERRIDES.with(|overrides| overrides.get());
        OVERRIDES.with(|overrides| {
            overrides.set(Overrides {
                handles: previous.handles,
                codec: Some(bindings),
            });
        });
        struct Restore(Overrides);
        impl Drop for Restore {
            fn drop(&mut self) {
                OVERRIDES.with(|overrides| overrides.set(self.0));
            }
        }
        let _restore = Restore(previous);
        test()
    }
}

pub(crate) fn handle_epoch_binding() -> Option<keyed::Bind_RsScript::GetHandleRegistryEpochFn> {
    #[cfg(test)]
    if let Some(bindings) = bridge_test_support::handle_bindings() {
        return Some(bindings.get_epoch);
    }
    static EPOCH: OnceLock<Option<keyed::Bind_RsScript::GetHandleRegistryEpochFn>> =
        OnceLock::new();
    cached_optional(&EPOCH, || keyed::Bind_RsScript::GetHandleRegistryEpoch.resolve_optional())
}

pub(crate) fn handle_bindings() -> Option<HandleBindings> {
    #[cfg(test)]
    if let Some(bindings) = bridge_test_support::handle_bindings() {
        return Some(*bindings);
    }
    static HANDLES: OnceLock<Option<HandleBindings>> = OnceLock::new();
    cached_optional(&HANDLES, || {
        Some(HandleBindings {
            get_epoch: keyed::Bind_RsScript::GetHandleRegistryEpoch.resolve_optional()?,
            resolve_type: keyed::Bind_RsScript::ResolveTypeHandle.resolve_optional()?,
            resolve_member: keyed::Bind_RsScript::ResolveMemberHandle.resolve_optional()?,
            validate_type: keyed::Bind_RsScript::ValidateTypeHandle.resolve_optional()?,
            validate_member: keyed::Bind_RsScript::ValidateMemberHandle.resolve_optional()?,
        })
    })
}

pub(crate) fn codec_bindings() -> Option<CodecBindings> {
    #[cfg(test)]
    if let Some(bindings) = bridge_test_support::codec_bindings() {
        return Some(*bindings);
    }
    static CODEC: OnceLock<Option<CodecBindings>> = OnceLock::new();
    cached_optional(&CODEC, || {
        Some(CodecBindings {
            get_builtin: keyed::Bind_RsScript::ValueCodecGetBuiltin.resolve_optional()?,
            compose_container_owned: keyed::Bind_RsScript::ValueCodecComposeContainerOwned
                .resolve_optional()?,
            compose_struct_owned: keyed::Bind_RsScript::ValueCodecComposeStructOwned
                .resolve_optional()?,
            describe: keyed::Bind_RsScript::ValueCodecDescribe.resolve_optional()?,
            read_value: keyed::Bind_RsScript::ValueCodecReadValue.resolve_optional()?,
            write_value: keyed::Bind_RsScript::ValueCodecWriteValue.resolve_optional()?,
            clone_value: keyed::Bind_RsScript::ValueCodecCloneValue.resolve_optional()?,
            get_value_size: keyed::Bind_RsScript::ValueCodecGetValueSize.resolve_optional()?,
            container_op: keyed::Bind_RsScript::ValueCodecContainerOp.resolve_optional()?,
            validate: keyed::Bind_RsScript::ValueCodecValidate.resolve_optional()?,
            reset_registry: keyed::Bind_RsScript::ValueCodecResetRegistry.resolve_optional()?,
        })
    })
}

pub(crate) fn cached_optional<T: Copy>(
    slot: &OnceLock<Option<T>>,
    resolve: impl FnOnce() -> Option<T>,
) -> Option<T> {
    if let Some(value) = slot.get() {
        return *value;
    }
    let value = resolve();
    if value.is_some() {
        let _ = slot.set(value);
    }
    value
}

pub(crate) fn owned_call_frames() -> Option<OwnedCallFrameBinds> {
    #[cfg(test)]
    if let Some(mock) = delegate_test_support::bindings() {
        return Some(mock.owned);
    }
    static OWNED: OnceLock<Option<OwnedCallFrameBinds>> = OnceLock::new();
    let host = &crate::state()?.host;
    *OWNED.get_or_init(|| match resolve_owned_call_frames(host) {
        Ok(owned) => Some(owned),
        Err(key) => {
            host.log(
                sys::LOG_WARNING,
                &format!(
                    "owned forward frames unavailable: missing or incompatible {FRAME_BINDER}.{key}"
                ),
            );
            None
        }
    })
}

/// Optional shape check used before decoding generated delegate container outputs.
pub(crate) fn owned_frame_container_match() -> Option<OwnedCallFrameContainerMatch> {
    #[cfg(test)]
    if let Some(mock) = delegate_test_support::bindings() {
        return Some(mock.container_match);
    }
    static BIND: OnceLock<Option<OwnedCallFrameContainerMatch>> = OnceLock::new();
    let host = &crate::state()?.host;
    *BIND.get_or_init(|| CONTAINER_MATCH.resolve(host))
}

/// Resolves atomic property replacement independently of incremental property bindings.
pub(crate) fn replace_path_value() -> Option<keyed::Bind_RsScript::ReplacePathValueFn> {
    static BIND: OnceLock<Option<keyed::Bind_RsScript::ReplacePathValueFn>> = OnceLock::new();
    let host = &crate::state()?.host;
    *BIND.get_or_init(|| keyed::Bind_RsScript::ReplacePathValue.resolve(host))
}

/// Optional: verifies one top-level POD struct slot by its exact reflected path.
///
/// Absence only disables struct arguments; scalars and containers still work.
pub(crate) fn owned_frame_struct_width() -> Option<OwnedCallFrameStructWidth> {
    static BIND: OnceLock<Option<OwnedCallFrameStructWidth>> = OnceLock::new();
    let host = &crate::state()?.host;
    *BIND.get_or_init(|| {
        let resolved = STRUCT_WIDTH.resolve(host);
        if resolved.is_none() {
            host.log(
                sys::LOG_WARNING,
                "struct call-frame arguments disabled: missing or incompatible owned frame struct validation binding",
            );
        }
        resolved
    })
}

/// Optional: classifies a top-level object/class slot. Absence disables object
/// arguments while scalars, strings, containers and verified structs still work.
pub(crate) fn owned_frame_object_kind() -> Option<OwnedCallFrameObjectKind> {
    static BIND: OnceLock<Option<OwnedCallFrameObjectKind>> = OnceLock::new();
    let host = &crate::state()?.host;
    *BIND.get_or_init(|| {
        let resolved = OBJECT_KIND.resolve(host);
        if resolved.is_none() {
            host.log(
                sys::LOG_WARNING,
                "object call-frame arguments disabled: missing or incompatible owned frame object validation binding",
            );
        }
        resolved
    })
}

/// The checked forward-frame protocol is optional, independently of the base reflection table.
pub(crate) fn call_frame() -> Option<DescribeCallFrame> {
    #[cfg(test)]
    if let Some(mock) = delegate_test_support::bindings() {
        return Some(mock.describe);
    }
    static CALL_FRAME: OnceLock<Option<DescribeCallFrame>> = OnceLock::new();
    let state = crate::state()?;
    *CALL_FRAME.get_or_init(|| {
        let describe = resolve_call_frame(&state.host);
        if describe.is_none() {
            state.host.log(
                sys::LOG_WARNING,
                &format!(
                    "checked forward frames unavailable: missing or incompatible {FRAME_BINDER}.{}",
                    DESCRIBE.key,
                ),
            );
        }
        describe
    })
}

/// 若 entry 已完成解析，返回已解析的绑定。
pub(crate) fn get() -> Option<&'static Binds> {
    BINDS.get()
}

/// Lazily resolve the legacy runtime reflection group after entry has a host.
pub(crate) fn reflection() -> Option<&'static ReflectionBinds> {
    #[cfg(test)]
    if let Some(reflection) = delegate_test_support::reflection() {
        return Some(reflection);
    }
    let state = crate::state()?;
    REFLECTION.get_or_init(|| resolve_reflection(&state.host)).as_ref()
}

/// 解析所有必需绑定；记录缺失集合并快速失败。
pub(crate) fn resolve(host: &Host) -> Result<(), ()> {
    BINDS.set(resolve_startup(host).ok_or(())?).map_err(|_| ())
}

fn probe_required<T: Copy>(
    binding: KeyedBinding<T>,
    host: &Host,
    name: &'static str,
    missing: &mut Vec<&'static str>,
) -> Option<T> {
    let resolved = binding.resolve(host);
    if resolved.is_none() {
        missing.push(name);
    }
    resolved
}

fn probe_optional<T: Copy>(binding: KeyedBinding<T>, host: &Host, name: &str) -> Option<T> {
    let resolved = binding.resolve(host);
    if resolved.is_none() {
        host.log(sys::LOG_WARNING, &format!("optional binding unavailable: {name}"));
    }
    resolved
}

fn resolve_binding<T: Copy>(
    host: &Host,
    binder: &str,
    function: &str,
    param_size: i32,
) -> Option<T> {
    if core::mem::size_of::<T>() != core::mem::size_of::<*const c_void>() {
        return None;
    }

    let pointer = host.get_bound_function(binder, function, param_size)?;

    // SAFETY: Callers supply the function pointer type declared for this exact
    // binder/key/width. The host callback is trusted to return that function or null;
    // matching widths alone would not justify this cast.
    Some(unsafe { core::mem::transmute_copy::<*const c_void, T>(&pointer) })
}

/// 查询宿主通过 `Bind_RurealHost` 暴露的可选能力。
pub(crate) fn host_capabilities() -> u64 {
    static CAPABILITIES: OnceLock<u64> = OnceLock::new();
    if let Some(value) = CAPABILITIES.get() {
        return *value;
    }
    if crate::state().is_none() {
        return 0;
    }

    let value = Bind_RurealHost::GetCapabilities
        .resolve_optional()
        .map(|get| {
            // SAFETY: The capability query takes no arguments, only reads host state,
            // and resolves through a versioned key after the host table was accepted.
            unsafe { get() }
        })
        .unwrap_or(0);
    let _ = CAPABILITIES.set(value);
    value
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::ffi::CStr;
    use std::ptr;

    #[derive(Default)]
    struct PolicyProbe {
        missing: &'static [&'static str],
        requests: Vec<(String, String, i32)>,
        logs: Vec<(u8, String)>,
    }

    thread_local! {
        static POLICY_PROBE: RefCell<PolicyProbe> = RefCell::new(PolicyProbe::default());
    }

    unsafe extern "C" fn not_called() {
        std::process::abort();
    }

    unsafe extern "C" fn probe_lookup(
        binder: *const c_char,
        key: *const c_char,
        width: i32,
    ) -> *const c_void {
        // SAFETY: The resolver lends NUL-terminated names for this call.
        let (binder, key) = unsafe { (CStr::from_ptr(binder), CStr::from_ptr(key)) };
        POLICY_PROBE.with_borrow_mut(|probe| {
            let key = key.to_string_lossy().into_owned();
            let missing = probe.missing.contains(&key.as_str());
            probe.requests.push((binder.to_string_lossy().into_owned(), key, width));
            // All positive addresses in this fixture are for lookup only, not calls.
            if missing {
                ptr::null()
            } else {
                not_called as *const () as *const c_void
            }
        })
    }

    unsafe extern "C" fn probe_log(_: *const c_char, message: *const c_char, level: u8) {
        // SAFETY: The resolver lends a NUL-terminated log message for this call.
        let message = unsafe { CStr::from_ptr(message) }.to_string_lossy().into_owned();
        POLICY_PROBE.with_borrow_mut(|probe| probe.logs.push((level, message)));
    }

    fn probe_host(missing: &'static [&'static str]) -> Host {
        POLICY_PROBE.with_borrow_mut(|probe| {
            *probe = PolicyProbe {
                missing,
                ..Default::default()
            }
        });
        Host::from_raw(&sys::RsHostTable {
            abi_version: sys::ABI_VERSION,
            size: size_of::<sys::RsHostTable>() as i32,
            engine_version: ptr::null(),
            project_dir: ptr::null(),
            log: Some(probe_log),
            report_error: None,
            get_bound_function: Some(probe_lookup),
        })
        .expect("complete current-ABI host")
    }

    #[test]
    fn registration_preflight_stops_at_missing_required_key() {
        let host = probe_host(&["Bind_RsScript_RegisterScriptEnum_v1_bool_enumdescriptor_c64"]);
        assert!(resolve_registration(&host).is_none());
        POLICY_PROBE.with_borrow(|probe| {
            assert_eq!(probe.requests.len(), 2);
            assert_eq!(
                probe.requests[0],
                (
                    "Bind_RsScript".into(),
                    "Bind_RsScript_RegisterScriptClass_v1_bool_classdescriptor_c64".into(),
                    8,
                )
            );
            assert_eq!(
                probe.requests[1],
                (
                    "Bind_RsScript".into(),
                    "Bind_RsScript_RegisterScriptEnum_v1_bool_enumdescriptor_c64".into(),
                    8,
                )
            );
            assert_eq!(probe.logs.len(), 1);
            assert_eq!(probe.logs[0].0, sys::LOG_ERROR);
            assert!(probe.logs[0].1.contains("Bind_RsScript.RegisterScriptEnum"));
        });
    }

    #[test]
    fn deferred_registration_versions_do_not_gate_unconditional_preflight() {
        const OWNED_KEY: &str =
            "Bind_RsScript_RegisterScriptClassV2_v2_bool_classdescriptor_ptr_payloadcallback_c64";
        const COPY_KEY: &str = "Bind_RsScript_RegisterScriptExtensionsV2_v2_bool_extension_i32_c64";
        let host = probe_host(&[OWNED_KEY, COPY_KEY]);
        assert!(resolve_registration(&host).is_some());
        assert!(resolve_startup(&host).is_some());
        POLICY_PROBE.with_borrow(|probe| {
            assert_eq!(probe.requests.iter().filter(|entry| entry.0 == "Bind_RsScript").count(), 6);
            assert!(probe.logs.is_empty());
        });

        assert!(keyed::Bind_RsScript::RegisterScriptClassV2.resolve(&host).is_none());
        assert!(keyed::Bind_RsScript::RegisterScriptExtensionsV2.resolve(&host).is_none());
        POLICY_PROBE.with_borrow(|probe| {
            let deferred = &probe.requests[probe.requests.len() - 2..];
            assert_eq!(
                deferred,
                &[
                    ("Bind_RsScript".into(), OWNED_KEY.into(), 24),
                    ("Bind_RsScript".into(), COPY_KEY.into(), 12),
                ]
            );
        });
    }

    #[test]
    fn startup_and_lazy_reflection_fail_only_at_their_own_required_gate() {
        let host = probe_host(&["Bind_RsInstanceTable_Find_v1_u64"]);
        assert!(resolve_startup(&host).is_none());
        assert!(resolve_reflection(&host).is_some());
        POLICY_PROBE.with_borrow(|probe| {
            assert_eq!(probe.logs.len(), 1);
            assert_eq!(probe.logs[0].0, sys::LOG_ERROR);
            assert!(probe.logs[0].1.contains("Bind_RsInstanceTable.Find"));
        });

        let host = probe_host(&[
            "Bind_RsScript_ValueCodecReflectionPropertyRead_v1_bool_u64_utf8_u32_u32_valuepayloadout_valueerrorout_c64",
        ]);
        assert!(resolve_startup(&host).is_some());
        assert!(resolve_reflection(&host).is_none());
        POLICY_PROBE.with_borrow(|probe| {
            assert_eq!(probe.logs.len(), 1);
            assert_eq!(probe.logs[0].0, sys::LOG_ERROR);
            assert!(probe.logs[0].1.contains("Bind_RsScript.ValueCodecReflectionPropertyRead"));
        });
    }

    #[test]
    fn optional_reflection_keys_are_independent_without_legacy_fallback() {
        let host = probe_host(&[
            "Bind_UReflection_InvokeRpc_v1_ptr_ptr_u8ptr_u8ptr",
            "Bind_RsScript_ValueCodecFrameCellRead_v1_bool_bytes_ptr_bytes_u32_i32_i32_u32_u32_u32_valuepayloadout_valueerrorout_c64",
        ]);
        let reflection =
            resolve_reflection(&host).expect("optional misses may not disable reflection");
        assert!(reflection.invoke_event.is_some());
        assert!(reflection.invoke_rpc.is_none());
        assert!(reflection.value_codec_frame_cell_read.is_none());
        POLICY_PROBE.with_borrow(|probe| {
            assert_eq!(probe.logs.len(), 2);
            assert!(probe.logs.iter().all(|(level, _)| *level == sys::LOG_WARNING));
            assert!(probe.requests.iter().all(|(_, key, _)| key.starts_with("Bind_")));
        });
    }

    unsafe extern "C" fn checked_frame(
        _: *const c_void,
        _: *const *const c_char,
        count: i32,
        _: *mut i32,
    ) -> i32 {
        count
    }

    // Same argument bytes, but a different return type and third argument.
    unsafe extern "C" fn legacy_frame(
        _: *const c_void,
        _: *const *const c_char,
        _: f32,
        _: *mut i32,
    ) -> bool {
        false
    }

    unsafe extern "C" fn lookup(
        binder: *const c_char,
        name: *const c_char,
        bytes: i32,
    ) -> *const c_void {
        // SAFETY: Host lookup passes borrowed NUL-terminated names.
        let (binder, name) = unsafe { (CStr::from_ptr(binder), CStr::from_ptr(name)) };
        match (binder.to_bytes(), name.to_bytes(), bytes) {
            (
                b"Bind_UReflection",
                b"DescribeCallFrameV1_i32_ptr_utf8ptrarray_i32_i32ptr_c64",
                28,
            ) => checked_frame as *const () as *const c_void,
            (b"Bind_UReflection", b"DescribeCallFrameV1", 28) => {
                legacy_frame as *const () as *const c_void
            }
            _ => ptr::null(),
        }
    }

    unsafe extern "C" fn lookup_legacy_only(
        binder: *const c_char,
        name: *const c_char,
        bytes: i32,
    ) -> *const c_void {
        // SAFETY: Host lookup passes borrowed NUL-terminated names.
        if unsafe { CStr::from_ptr(name) }.to_bytes() != b"DescribeCallFrameV1" {
            return ptr::null();
        }
        unsafe { lookup(binder, name, bytes) }
    }

    unsafe extern "C" fn owned_create(
        _: *const c_void,
        _: i32,
        _: i32,
        _: *mut u64,
    ) -> *mut c_void {
        ptr::null_mut()
    }

    unsafe extern "C" fn owned_release(_: u64) {}

    unsafe extern "C" fn owned_slot_width(_: u64, _: *const c_void, _: i32, _: i32) -> i32 {
        0
    }

    unsafe extern "C" fn lookup_owned_create_only(
        binder: *const c_char,
        name: *const c_char,
        bytes: i32,
    ) -> *const c_void {
        // SAFETY: Host lookup supplies valid NUL-terminated names.
        let (binder, name) = unsafe { (CStr::from_ptr(binder), CStr::from_ptr(name)) };
        match (binder.to_bytes(), name.to_bytes(), bytes) {
            (b"Bind_UReflection", b"CreateOwnedCallFrameV1_ptr_ptr_i32_i32_u64ptr_c64", 24) => {
                owned_create as *const () as *const c_void
            }
            _ => ptr::null(),
        }
    }

    unsafe extern "C" fn owned_live(_: u64, _: *const c_void, _: *const c_void) -> i32 {
        1
    }

    const _: DescribeCallFrame = checked_frame;
    const _: CreateOwnedCallFrame = owned_create;
    const _: ReleaseOwnedCallFrame = owned_release;
    const _: OwnedCallFrameLive = owned_live;
    const _: OwnedCallFrameSlotWidth = owned_slot_width;

    // u64 and i64 have the same width; do not cast or call this as a V1 release.
    unsafe extern "C" fn incompatible_release(_: i64) {}

    unsafe extern "C" fn lookup_owned_release_only(
        binder: *const c_char,
        name: *const c_char,
        bytes: i32,
    ) -> *const c_void {
        // SAFETY: Host lookup supplies valid NUL-terminated names.
        let (binder, name) = unsafe { (CStr::from_ptr(binder), CStr::from_ptr(name)) };
        match (binder.to_bytes(), name.to_bytes(), bytes) {
            (b"Bind_UReflection", b"ReleaseOwnedCallFrameV1_void_u64_c64", 8) => {
                owned_release as *const () as *const c_void
            }
            _ => ptr::null(),
        }
    }

    unsafe extern "C" fn lookup_owned_pair(
        binder: *const c_char,
        name: *const c_char,
        bytes: i32,
    ) -> *const c_void {
        // SAFETY: Forward the original host lookup arguments unchanged.
        let release = unsafe { lookup_owned_release_only(binder, name, bytes) };
        if release.is_null() {
            unsafe { lookup_owned_create_only(binder, name, bytes) }
        } else {
            release
        }
    }

    unsafe extern "C" fn lookup_owned_incompatible_release(
        binder: *const c_char,
        name: *const c_char,
        bytes: i32,
    ) -> *const c_void {
        // SAFETY: Host lookup supplies valid NUL-terminated names.
        let (binder_name, function_name) =
            unsafe { (CStr::from_ptr(binder), CStr::from_ptr(name)) };
        match (binder_name.to_bytes(), function_name.to_bytes(), bytes) {
            (b"Bind_UReflection", b"ReleaseOwnedCallFrameV1_void_i64_c64", 8) => {
                incompatible_release as *const () as *const c_void
            }
            _ => unsafe { lookup_owned_create_only(binder, name, bytes) },
        }
    }

    unsafe extern "C" fn lookup_owned_with_slots(
        binder: *const c_char,
        name: *const c_char,
        bytes: i32,
    ) -> *const c_void {
        let (binder_name, function_name) =
            unsafe { (CStr::from_ptr(binder), CStr::from_ptr(name)) };
        match (binder_name.to_bytes(), function_name.to_bytes(), bytes) {
            (b"Bind_UReflection", b"OwnedCallFrameSlotWidthV1_i32_u64_ptr_i32_i32_c64", 24) => {
                owned_slot_width as *const () as *const c_void
            }
            _ => unsafe { lookup_owned_pair(binder, name, bytes) },
        }
    }

    unsafe extern "C" fn lookup_owned_with_live(
        binder: *const c_char,
        name: *const c_char,
        bytes: i32,
    ) -> *const c_void {
        let (binder_name, function_name) =
            unsafe { (CStr::from_ptr(binder), CStr::from_ptr(name)) };
        match (binder_name.to_bytes(), function_name.to_bytes(), bytes) {
            (b"Bind_UReflection", b"OwnedCallFrameLiveV1_i32_u64_ptr_ptr_c64", 24) => {
                owned_live as *const () as *const c_void
            }
            _ => unsafe { lookup_owned_with_slots(binder, name, bytes) },
        }
    }

    #[test]
    fn owned_frame_probe_requires_compatible_lifecycle_and_slot_validation() {
        let mut host = Host {
            table: sys::RsHostTable {
                abi_version: sys::ABI_VERSION,
                size: core::mem::size_of::<sys::RsHostTable>() as i32,
                engine_version: ptr::null(),
                project_dir: ptr::null(),
                log: None,
                report_error: None,
                get_bound_function: Some(lookup_owned_create_only),
            },
        };
        assert_eq!(resolve_owned_call_frames(&host).err(), Some(RELEASE.key));
        host.table.get_bound_function = Some(lookup_owned_release_only);
        assert_eq!(resolve_owned_call_frames(&host).err(), Some(CREATE.key));
        host.table.get_bound_function = Some(lookup_owned_incompatible_release);
        assert!(
            host.get_bound_function(FRAME_BINDER, "ReleaseOwnedCallFrameV1_void_i64_c64", 8)
                .is_some()
        );
        assert_eq!(resolve_owned_call_frames(&host).err(), Some(RELEASE.key));
        host.table.get_bound_function = Some(lookup_owned_pair);
        assert_eq!(resolve_owned_call_frames(&host).err(), Some(SLOT_WIDTH.key));
        host.table.get_bound_function = Some(lookup_owned_with_slots);
        assert_eq!(resolve_owned_call_frames(&host).err(), Some(LIVE.key));
        host.table.get_bound_function = Some(lookup_owned_with_live);
        assert!(resolve_call_frame(&host).is_none());
        let owned = resolve_owned_call_frames(&host).unwrap();
        assert_eq!(owned.create as *const (), owned_create as *const ());
        assert_eq!(owned.release as *const (), owned_release as *const ());
        assert_eq!(owned.slot_width as *const (), owned_slot_width as *const ());
        assert_eq!(owned.live as *const (), owned_live as *const ());
    }

    #[test]
    fn forward_frame_binding_widths_match_the_shared_contract() {
        assert_eq!(DESCRIBE.param_size, 28);
        assert_eq!(CREATE.param_size, 24);
        assert_eq!(RELEASE.param_size, 8);
        assert_eq!(LIVE.key, "OwnedCallFrameLiveV1_i32_u64_ptr_ptr_c64");
        assert_eq!(LIVE.param_size, 24);
        assert_eq!(SLOT_WIDTH.param_size, 24);
        assert_eq!(STRUCT_WIDTH.param_size, 32);
        assert_eq!(OBJECT_KIND.param_size, 24);
        // Distinct operations must not collapse onto one registry key.
        let keys = [
            DESCRIBE.key,
            CREATE.key,
            RELEASE.key,
            LIVE.key,
            SLOT_WIDTH.key,
            STRUCT_WIDTH.key,
            OBJECT_KIND.key,
        ];
        for (index, key) in keys.iter().enumerate() {
            assert!(
                keys.iter()
                    .enumerate()
                    .all(|(other, candidate)| index == other || candidate != key),
                "duplicate forward-frame key {key}"
            );
        }
    }

    #[test]
    fn optional_frame_probe_does_not_fall_back_to_same_size_legacy_key() {
        let mut host = Host {
            table: sys::RsHostTable {
                abi_version: sys::ABI_VERSION,
                size: core::mem::size_of::<sys::RsHostTable>() as i32,
                engine_version: ptr::null(),
                project_dir: ptr::null(),
                log: None,
                report_error: None,
                get_bound_function: Some(lookup),
            },
        };
        let frame = resolve_call_frame(&host).unwrap();
        assert_eq!(frame as *const (), checked_frame as *const ());
        assert_eq!(resolve_owned_call_frames(&host).err(), Some(CREATE.key));
        host.table.get_bound_function = Some(lookup_legacy_only);
        assert!(host.get_bound_function(FRAME_BINDER, "DescribeCallFrameV1", 28).is_some());
        assert!(resolve_call_frame(&host).is_none());
        assert!(resolve_registration(&host).is_none());
    }

    unsafe extern "C" fn set_actor_replicates(_: u64, enabled: bool) -> bool {
        enabled
    }

    const _: keyed::Bind_URurealGameplay::SetActorReplicatesFn = set_actor_replicates;

    unsafe extern "C" fn migrated_lookup(
        binder: *const c_char,
        name: *const c_char,
        bytes: i32,
    ) -> *const c_void {
        // SAFETY: Host lookup passes borrowed NUL-terminated names.
        let (binder, name) = unsafe { (CStr::from_ptr(binder), CStr::from_ptr(name)) };
        match (binder.to_bytes(), name.to_bytes(), bytes) {
            (
                b"Bind_URurealGameplay",
                b"Bind_URurealGameplay_SetActorReplicates_v1_bool_u64_bool_c64",
                9,
            ) => set_actor_replicates as *const () as *const c_void,
            _ => ptr::null(),
        }
    }

    unsafe extern "C" fn bare_lookup(
        binder: *const c_char,
        name: *const c_char,
        bytes: i32,
    ) -> *const c_void {
        // SAFETY: Host lookup passes borrowed NUL-terminated names.
        let (binder, name) = unsafe { (CStr::from_ptr(binder), CStr::from_ptr(name)) };
        match (binder.to_bytes(), name.to_bytes(), bytes) {
            (b"Bind_URurealGameplay", b"SetActorReplicates", 9) => {
                set_actor_replicates as *const () as *const c_void
            }
            _ => ptr::null(),
        }
    }

    #[test]
    fn migrated_binding_does_not_probe_its_bare_name() {
        let mut host = Host {
            table: sys::RsHostTable {
                abi_version: sys::ABI_VERSION,
                size: core::mem::size_of::<sys::RsHostTable>() as i32,
                engine_version: ptr::null(),
                project_dir: ptr::null(),
                log: None,
                report_error: None,
                get_bound_function: Some(migrated_lookup),
            },
        };
        let binding = keyed::Bind_URurealGameplay::SetActorReplicates;
        assert_eq!(binding.resolve(&host).unwrap() as *const (), set_actor_replicates as *const ());
        host.table.get_bound_function = Some(bare_lookup);
        assert!(host.get_bound_function("Bind_URurealGameplay", "SetActorReplicates", 9).is_some());
        assert!(binding.resolve(&host).is_none());
    }

    #[test]
    fn frame_failure_reasons_are_negative_and_stable() {
        assert_eq!(frame_failure_reason(-1), Some("NotGameThread"));
        assert_eq!(frame_failure_reason(-5), Some("UnknownId"));
        assert_eq!(frame_failure_reason(-6), Some("AddressMismatch"));
        assert_eq!(frame_failure_reason(-10), Some("NoSlot"));
        assert_eq!(frame_failure_reason(-11), Some("ScalarKind"));
        assert_eq!(frame_failure_reason(-15), Some("StructPath"));
        assert_eq!(frame_failure_reason(-16), Some("ObjectKind"));
        assert_eq!(frame_failure_reason(-17), Some("BadArgument"));
        // Legacy hosts return 0 and positive values are successful widths/kinds.
        assert_eq!(frame_failure_reason(0), None);
        assert_eq!(frame_failure_reason(4), None);
    }
}

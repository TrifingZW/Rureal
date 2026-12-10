//! Rust probes for the Win64 loaded registration automation fixture.

use core::ffi::{c_char, c_void};
use core::mem::size_of;
use core::ptr;
use core::sync::atomic::{AtomicPtr, AtomicU32, Ordering};
use rureal::core::InitContext;
use rureal::sys::{
    RESULT_ENTRY_FAILED, RESULT_REGISTRATION_FAILED, RsScriptClassDescriptor, SCRIPT_ABI_VERSION,
};
use std::ffi::{CStr, CString};

type ReleaseOwner = extern "C" fn(*mut c_void);
type RegisterClassV2 =
    unsafe extern "C" fn(*const RsScriptClassDescriptor, *mut c_void, ReleaseOwner) -> bool;

struct OwnedClass {
    descriptor: RsScriptClassDescriptor,
    class_name: CString,
}

static INIT_CALLS: AtomicU32 = AtomicU32::new(0);
static PENDING_OWNER: AtomicPtr<OwnedClass> = AtomicPtr::new(ptr::null_mut());
static RELEASE_CALLS: AtomicU32 = AtomicU32::new(0);
static RELEASED_ALLOCATIONS: AtomicU32 = AtomicU32::new(0);
static REJECTED_ALLOCATIONS: AtomicU32 = AtomicU32::new(0);
static ROLLBACK_SHUTDOWN_CALLS: AtomicU32 = AtomicU32::new(0);
static ROLLBACK_SHUTDOWN_RELEASE_CALLS: AtomicU32 = AtomicU32::new(0);
static ROLLBACK_SHUTDOWN_RELEASED_ALLOCATIONS: AtomicU32 = AtomicU32::new(0);

#[rureal::entry]
fn on_load(_context: &mut InitContext) {
    INIT_CALLS.fetch_add(1, Ordering::Relaxed);
}

#[unsafe(no_mangle)]
pub extern "C" fn rureal_fixture_init_calls() -> u32 {
    INIT_CALLS.load(Ordering::Relaxed)
}

fn owner_token() -> *mut c_void {
    // Keep the opaque token valid even after the allocation has been returned.
    (&raw const RELEASE_CALLS).cast_mut().cast()
}

extern "C" fn release_owner(owner: *mut c_void) {
    RELEASE_CALLS.fetch_add(1, Ordering::Relaxed);
    if owner != owner_token() {
        return;
    }

    let allocation = PENDING_OWNER.swap(ptr::null_mut(), Ordering::Relaxed);
    if !allocation.is_null() {
        // Only the caller that removes this pointer can reconstruct the Box.
        drop(unsafe { Box::from_raw(allocation) });
        RELEASED_ALLOCATIONS.fetch_add(1, Ordering::Relaxed);
    }
}

/// # Safety
/// `register` must follow the RegisterScriptClassV2 ABI and ownership contract.
/// `class_name` must be a valid NUL-terminated UTF-8 string for this call.
/// Registration and release run on the game thread; only one owner may be outstanding.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rureal_fixture_register_owned_class(
    register: RegisterClassV2,
    class_name: *const c_char,
) -> bool {
    // SAFETY: The native fixture keeps the NUL-terminated input alive for this call. Copy it
    // so the descriptor does not borrow the caller's buffer if the host queues registration.
    let class_name = unsafe { CStr::from_ptr(class_name) }.to_owned();
    let allocation = Box::into_raw(Box::new(OwnedClass {
        descriptor: RsScriptClassDescriptor {
            abi_version: SCRIPT_ABI_VERSION,
            size: size_of::<RsScriptClassDescriptor>() as i32,
            class_name: ptr::null(),
            base_class_path: c"/Script/Engine.Actor".as_ptr(),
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
        },
        class_name,
    }));
    // SAFETY: This allocation is still exclusively ours. Take the string pointer after placing
    // the CString in its final location; the Box keeps both fields alive until ownership returns.
    let descriptor = unsafe {
        (*allocation).descriptor.class_name = (*allocation).class_name.as_ptr();
        &raw const (*allocation).descriptor
    };
    if PENDING_OWNER
        .compare_exchange(
            ptr::null_mut(),
            allocation,
            Ordering::Relaxed,
            Ordering::Relaxed,
        )
        .is_err()
    {
        // This allocation was never published or offered to the host.
        drop(unsafe { Box::from_raw(allocation) });
        return false;
    }

    // SAFETY: The descriptor is initialized and the slot owns the allocation until the
    // callback or rejection. Immediate success may release it before register returns.
    let accepted = unsafe { register(descriptor, owner_token(), release_owner) };
    if !accepted {
        // Rejection leaves ownership with Rust; the callback may already have
        // emptied the slot if the host violated that part of the contract.
        let rejected = PENDING_OWNER.swap(ptr::null_mut(), Ordering::Relaxed);
        if !rejected.is_null() {
            drop(unsafe { Box::from_raw(rejected) });
            REJECTED_ALLOCATIONS.fetch_add(1, Ordering::Relaxed);
        }
    }
    accepted
}

#[unsafe(no_mangle)]
pub extern "C" fn rureal_fixture_release_calls() -> u32 {
    RELEASE_CALLS.load(Ordering::Relaxed)
}

#[unsafe(no_mangle)]
pub extern "C" fn rureal_fixture_released_allocations() -> u32 {
    RELEASED_ALLOCATIONS.load(Ordering::Relaxed)
}

#[unsafe(no_mangle)]
pub extern "C" fn rureal_fixture_rejected_allocations() -> u32 {
    REJECTED_ALLOCATIONS.load(Ordering::Relaxed)
}

/// # Safety
/// The registration callback and class name must satisfy the contract of
/// `rureal_fixture_register_owned_class`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rureal_fixture_rollback_entry(
    register: RegisterClassV2,
    class_name: *const c_char,
) -> i32 {
    // SAFETY: The native fixture supplies the same inputs as the ownership probe.
    if unsafe { rureal_fixture_register_owned_class(register, class_name) } {
        RESULT_ENTRY_FAILED
    } else {
        RESULT_REGISTRATION_FAILED
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn rureal_fixture_rollback_shutdown() {
    // Record what the failed-entry shutdown hook saw, without doing any cleanup here.
    ROLLBACK_SHUTDOWN_RELEASE_CALLS.store(rureal_fixture_release_calls(), Ordering::Relaxed);
    ROLLBACK_SHUTDOWN_RELEASED_ALLOCATIONS.store(
        rureal_fixture_released_allocations(),
        Ordering::Relaxed,
    );
    ROLLBACK_SHUTDOWN_CALLS.fetch_add(1, Ordering::Relaxed);
}

#[unsafe(no_mangle)]
pub extern "C" fn rureal_fixture_rollback_shutdown_calls() -> u32 {
    ROLLBACK_SHUTDOWN_CALLS.load(Ordering::Relaxed)
}

#[unsafe(no_mangle)]
pub extern "C" fn rureal_fixture_rollback_shutdown_release_calls() -> u32 {
    ROLLBACK_SHUTDOWN_RELEASE_CALLS.load(Ordering::Relaxed)
}

#[unsafe(no_mangle)]
pub extern "C" fn rureal_fixture_rollback_shutdown_released_allocations() -> u32 {
    ROLLBACK_SHUTDOWN_RELEASED_ALLOCATIONS.load(Ordering::Relaxed)
}

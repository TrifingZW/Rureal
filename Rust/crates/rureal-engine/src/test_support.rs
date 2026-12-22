//! 仅在单元测试中安装的宿主反射 mock。
//!
//! 通过公开的 `entry_impl` 握手把一次性的假宿主表注入 core；各测试再用线程
//! 局部的写入记录检查受检同步路径的调用与拒绝行为。

use core::ffi::{CStr, c_char, c_void};
use std::cell::RefCell;
use std::ptr;
use std::sync::Once;

use rureal_core::rureal_sys as sys;

/// 一次 `ReplacePathValue`/结构体字段写入的根节点摘要。
#[derive(Clone, Debug)]
pub(crate) struct WriteRecord {
    pub field: String,
    pub kind: u32,
    pub number: f64,
    pub bits: u64,
    pub object: u64,
}

thread_local! {
    static WRITES: RefCell<Vec<WriteRecord>> = const { RefCell::new(Vec::new()) };
}

/// 读取并清空当前线程记录的写入。
pub(crate) fn take_writes() -> Vec<WriteRecord> {
    WRITES.with(|writes| core::mem::take(&mut *writes.borrow_mut()))
}

static HOST_INIT: Once = Once::new();

/// 安装一次性的 mock 宿主；后续调用无操作。
pub(crate) fn ensure_mock_host() {
    HOST_INIT.call_once(|| {
        let table = sys::RsHostTable {
            abi_version: sys::ABI_VERSION,
            size: core::mem::size_of::<sys::RsHostTable>() as i32,
            engine_version: c"mock-engine".as_ptr(),
            project_dir: c"mock-project".as_ptr(),
            log: Some(host_log),
            report_error: Some(host_error),
            get_bound_function: Some(host_get_bound_function),
        };
        let metadata = rureal_core::ModuleMetadata {
            crate_name: "rureal-engine-tests",
            crate_version: "0.0.0",
        };
        // SAFETY: the table callbacks are static functions and metadata strings are static.
        let result = unsafe { rureal_core::entry_impl(&table, metadata) };
        assert_eq!(result, sys::RESULT_OK, "mock host entry failed");
    });
}

unsafe extern "C" fn host_log(_: *const c_char, _: *const c_char, _: u8) {}

unsafe extern "C" fn host_error(_: *const c_char, _: *const c_char, _: i32) {}

unsafe extern "C" fn get_capabilities() -> u64 {
    0
}

unsafe extern "C" fn register_deletion_callback(_: *mut c_void) {}

unsafe extern "C" fn unregister_deletion_callback(_: *mut c_void) {}

unsafe extern "C" fn reference_pool_bool(_: u64) -> bool {
    false
}

unsafe extern "C" fn reference_pool_true(_: u64) -> bool {
    true
}

unsafe extern "C" fn attach_object(_: u64, _: *mut c_void) -> bool {
    false
}

unsafe extern "C" fn detach_or_find_object(_: u64) -> *mut c_void {
    ptr::null_mut()
}

unsafe extern "C" fn round_trip_text(_: *const c_char, _: *mut c_char, _: i32) -> i32 {
    -1
}

unsafe extern "C" fn unexpected_binding() {
    panic!("unexpected mock host binding call");
}

fn required_binding(name: &str) -> bool {
    const REQUIRED_PREFIXES: &[&str] = &[
        "Bind_FReferencePool_AddStrong_",
        "Bind_FReferencePool_ReleaseStrong_",
        "Bind_FReferencePool_IsObjectAlive_",
        "Bind_RsInstanceTable_RegisterDeletionCallback_",
        "Bind_RsInstanceTable_UnregisterDeletionCallback_",
        "Bind_RsInstanceTable_Attach_",
        "Bind_RsInstanceTable_Detach_",
        "Bind_RsInstanceTable_Find_",
        "Bind_RurealTest_DestroyObject_",
        "Bind_RurealTest_RoundTripFName_",
        "Bind_RurealTest_RoundTripString_",
        "Bind_RsScript_RegisterScriptClass_v1_",
        "Bind_RsScript_RegisterScriptEnum_v1_",
        "Bind_RsScript_RegisterScriptStruct_v1_",
        "Bind_RsScript_RegisterScriptInterface_v1_",
        "Bind_RsScript_RegisterScriptDelegate_v1_",
        "Bind_RsScript_RegisterScriptDelegateImpl_v1_",
        "Bind_RsScript_GetReflectionGeneration_",
        "Bind_RsScript_InvokeParent_",
        "Bind_RsScript_CallInterfaceFunction_",
        "Bind_RsScript_ValueCodecReflectionPropertyRead_",
        "Bind_RsScript_ValueCodecReflectionPropertyWrite_",
        "Bind_RsScript_ValueCodecReflectionStructRead_",
        "Bind_RsScript_ValueCodecReflectionStructWrite_",
        "Bind_RsScript_ValueCodecReflectionPathRead_",
        "Bind_RsScript_ValueCodecReflectionPathWrite_",
    ];
    if REQUIRED_PREFIXES.iter().any(|prefix| name.starts_with(prefix)) {
        return true;
    }
    if !name.starts_with("Bind_UReflection_") {
        return false;
    }
    const OPTIONAL_PREFIXES: &[&str] = &[
        "Bind_UReflection_InvokeEvent_",
        "Bind_UReflection_InvokeRpc_",
        "Bind_UReflection_GetParamFlags_",
        "Bind_UReflection_GetReturnOffset_",
        "Bind_UReflection_ValidateFrameObject_",
        "Bind_UReflection_MatchFrameReference_",
        "Bind_UReflection_ReadFrameReference_",
        "Bind_UReflection_ReadFrameBool_",
        "Bind_UReflection_WriteFrameBool_",
        "Bind_UReflection_ReadFrameInterface_",
        "Bind_UReflection_WriteFrameInterface_",
        "Bind_UReflection_SetTextParamChecked_",
        "Bind_UReflection_ScheduleGameThreadForToken_",
        "Bind_UReflection_ScheduleBackgroundForToken_",
    ];
    !OPTIONAL_PREFIXES.iter().any(|prefix| name.starts_with(prefix))
}

unsafe extern "C" fn host_get_bound_function(
    _binder_name: *const c_char,
    function_name: *const c_char,
    _parameter_size: i32,
) -> *const c_void {
    if function_name.is_null() {
        return ptr::null();
    }
    // SAFETY: the host lends a NUL-terminated function name for this lookup.
    let Ok(name) = (unsafe { CStr::from_ptr(function_name) }).to_str() else {
        return ptr::null();
    };
    let address: *const () = if name.starts_with("Bind_RsScript_ValueCodecReflectionPathRead_") {
        path_read as *const ()
    } else if name.starts_with("Bind_RsScript_ValueCodecReflectionPathWrite_") {
        path_write as *const ()
    } else if name.starts_with("Bind_RsScript_ReplacePathValue_") {
        replace_path_value as *const ()
    } else if name.starts_with("Bind_RurealHost_GetCapabilities_") {
        get_capabilities as *const ()
    } else if name.starts_with("Bind_RsInstanceTable_RegisterDeletionCallback_") {
        register_deletion_callback as *const ()
    } else if name.starts_with("Bind_RsInstanceTable_UnregisterDeletionCallback_") {
        unregister_deletion_callback as *const ()
    } else if name.starts_with("Bind_RsInstanceTable_Attach_") {
        attach_object as *const ()
    } else if name.starts_with("Bind_RsInstanceTable_Detach_")
        || name.starts_with("Bind_RsInstanceTable_Find_")
    {
        detach_or_find_object as *const ()
    } else if name.starts_with("Bind_FReferencePool_AddStrong_")
        || name.starts_with("Bind_FReferencePool_ReleaseStrong_")
    {
        reference_pool_true as *const ()
    } else if name.starts_with("Bind_FReferencePool_IsObjectAlive_") {
        reference_pool_bool as *const ()
    } else if name.starts_with("Bind_RurealTest_DestroyObject_") {
        reference_pool_bool as *const ()
    } else if name.starts_with("Bind_RurealTest_RoundTripFName_")
        || name.starts_with("Bind_RurealTest_RoundTripString_")
    {
        round_trip_text as *const ()
    } else if required_binding(name) {
        unexpected_binding as *const ()
    } else {
        return ptr::null();
    };
    address.cast::<c_void>()
}

fn field_name(path: &sys::RsScriptAccessPath) -> Option<String> {
    if path.field.is_null() {
        return None;
    }
    // SAFETY: the host lends a NUL-terminated field name for this call.
    unsafe { CStr::from_ptr(path.field) }.to_str().ok().map(str::to_owned)
}

fn fails_partial(field: &str) -> bool {
    matches!(field, "PhysMaterial" | "CallbackTarget" | "ValueType" | "W" | "Scale3D.Z")
}

fn record_write(path: &sys::RsScriptAccessPath, kind: u32, number: f64, bits: u64, object: u64) {
    let Some(field) = field_name(path) else {
        return;
    };
    WRITES.with(|writes| {
        writes.borrow_mut().push(WriteRecord {
            field,
            kind,
            number,
            bits,
            object,
        });
    });
}

unsafe extern "C" fn path_read(
    object_id: u64,
    path: *const sys::RsScriptAccessPath,
    _index: i32,
    kind: u32,
    _side: u32,
    mode: u32,
    out: *mut sys::RsValuePayload,
    _error: *mut sys::RsValueError,
) -> bool {
    if path.is_null() || out.is_null() {
        return false;
    }
    // SAFETY: the host lends a live path and a writable payload.
    let path = unsafe { &*path };
    let Some(field) = field_name(path) else {
        return false;
    };
    if !matches!(object_id, 1 | 2 | 4 | 5) {
        return false;
    }
    if object_id == 4 && fails_partial(&field) {
        return false;
    }

    if mode == u32::from(sys::VALUE_MODE_BITS) {
        let value = match kind {
            sys::SCRIPT_TYPE_BOOL => match field.as_str() {
                "bBlockingHit" | "bStartPenetrating" => u64::from(object_id != 1),
                _ => return false,
            },
            sys::SCRIPT_TYPE_INT32 => match field.as_str() {
                "Item" => {
                    if object_id == 1 {
                        0u64
                    } else {
                        11
                    }
                }
                "ElementIndex" => {
                    if object_id == 1 {
                        0u64
                    } else {
                        12
                    }
                }
                "FaceIndex" => {
                    if object_id == 1 {
                        0u64
                    } else {
                        13
                    }
                }
                "Linkage" => {
                    if object_id == 1 {
                        0u64
                    } else {
                        21
                    }
                }
                "UUID" => {
                    if object_id == 1 {
                        0u64
                    } else {
                        22
                    }
                }
                "ValueType" => match object_id {
                    1 => 0,
                    5 => 9,
                    _ => 3,
                },
                _ => return false,
            },
            _ => return false,
        };
        // SAFETY: out is a valid writable payload supplied by the module.
        unsafe { (*out).bits = value };
        return true;
    }

    if mode == u32::from(sys::VALUE_MODE_NUMBER) {
        let value = match kind {
            sys::SCRIPT_TYPE_FLOAT => match field.as_str() {
                "Time" => {
                    if object_id == 1 {
                        0.0
                    } else {
                        1.5
                    }
                }
                "Distance" => {
                    if object_id == 1 {
                        0.0
                    } else {
                        2.5
                    }
                }
                _ => return false,
            },
            sys::SCRIPT_TYPE_DOUBLE => {
                if object_id == 1 {
                    0.0
                } else {
                    match field.rsplit('.').next() {
                        Some("X") => 1.0,
                        Some("Y") => 2.0,
                        Some("Z") => 3.0,
                        Some("W") => 4.0,
                        _ => return false,
                    }
                }
            }
            _ => return false,
        };
        // SAFETY: out is a valid writable payload supplied by the module.
        unsafe { (*out).number = value };
        return true;
    }

    if mode == u32::from(sys::VALUE_MODE_TEXT) {
        if kind != sys::SCRIPT_TYPE_NAME {
            return false;
        }
        let text: &[u8] = match (object_id, field.as_str()) {
            (1, "BoneName" | "ExecutionFunction") => b"",
            (_, "BoneName") => b"Bone",
            (_, "ExecutionFunction") => b"Exec",
            _ => return false,
        };
        // SAFETY: out is a writable payload; out_text is either null or backed by capacity bytes.
        unsafe {
            let out = &mut *out;
            if !out.out_text.is_null() {
                if out.capacity <= text.len() as i32 {
                    return false;
                }
                ptr::copy_nonoverlapping(text.as_ptr(), out.out_text.cast::<u8>(), text.len());
            }
            out.text_length = text.len() as i32;
        }
        return true;
    }

    if mode == u32::from(sys::VALUE_MODE_OBJECT) {
        let value = match (object_id, field.as_str()) {
            (1, "Actor" | "Component" | "PhysMaterial" | "CallbackTarget") => 0,
            (_, "Actor") => 101,
            (_, "Component") => 202,
            (_, "PhysMaterial") => 303,
            (_, "CallbackTarget") => 404,
            _ => return false,
        };
        // SAFETY: out is a valid writable payload supplied by the module.
        unsafe { (*out).object_id = value };
        return true;
    }

    false
}

unsafe extern "C" fn path_write(
    object_id: u64,
    path: *const sys::RsScriptAccessPath,
    _index: i32,
    kind: u32,
    _side: u32,
    _mode: u32,
    payload: *const sys::RsValuePayload,
    _error: *mut sys::RsValueError,
) -> bool {
    if path.is_null() || payload.is_null() {
        return false;
    }
    // SAFETY: the host lends a live path and a readable payload.
    let (path, payload) = unsafe { (&*path, &*payload) };
    record_write(path, kind, payload.number, payload.bits, payload.object_id);
    let Some(field) = field_name(path) else {
        return false;
    };
    matches!(object_id, 1 | 2 | 4) && !(object_id == 4 && fails_partial(&field))
}

unsafe extern "C" fn replace_path_value(
    object_id: u64,
    path: *const sys::RsScriptAccessPath,
    nodes: *const sys::RsPropertyValueNode,
    count: i32,
) -> bool {
    if path.is_null() || nodes.is_null() || count <= 0 {
        return false;
    }
    // SAFETY: the host lends a live path and a non-empty preorder node slice.
    let (path, node) = unsafe { (&*path, &*nodes) };
    record_write(path, node.value.kind, node.value.number, node.value.bits, node.value.object);
    let Some(field) = field_name(path) else {
        return false;
    };
    matches!(object_id, 1 | 2 | 4) && !(object_id == 4 && fails_partial(&field))
}

//! 针对宿主扁平 C API 注册表的命名绑定解析。
//!
//! 每个绑定都声明其参数大小；宿主在解析时拒绝不匹配的调用，从而把 ABI 漂移
//! 转化为启动错误，而不是运行时崩溃。

use core::ffi::{c_char, c_void};
use std::sync::OnceLock;

use rureal_sys as sys;

use crate::Host;

const ADD_STRONG_SIZE: i32 = 8;
const RELEASE_STRONG_SIZE: i32 = 8;
const IS_OBJECT_ALIVE_SIZE: i32 = 8;
const REGISTER_DELETION_CALLBACK_SIZE: i32 = 8;
const ATTACH_SIZE: i32 = 16;
const DETACH_SIZE: i32 = 8;
const FIND_SIZE: i32 = 8;
const DESTROY_OBJECT_SIZE: i32 = 8;
const ROUND_TRIP_SIZE: i32 = 20;

const PATH_CONTAINER_LENGTH_SIZE: i32 =
    (core::mem::size_of::<u64>() + core::mem::size_of::<*const sys::RsScriptAccessPath>()) as i32;
const PATH_RESIZE_ARRAY_SIZE: i32 = PATH_CONTAINER_LENGTH_SIZE + core::mem::size_of::<i32>() as i32;
const PATH_CLEAR_SIZE: i32 = PATH_CONTAINER_LENGTH_SIZE;
const PATH_GET_NUMBER_SIZE: i32 = PATH_CONTAINER_LENGTH_SIZE
    + (core::mem::size_of::<i32>() + core::mem::size_of::<u32>() * 2) as i32;
const PATH_SET_NUMBER_SIZE: i32 = PATH_GET_NUMBER_SIZE + core::mem::size_of::<f64>() as i32;
const PATH_GET_STRING_SIZE: i32 = PATH_GET_NUMBER_SIZE
    + (core::mem::size_of::<*mut c_char>() + core::mem::size_of::<i32>()) as i32;
const PATH_SET_STRING_SIZE: i32 =
    PATH_GET_NUMBER_SIZE + core::mem::size_of::<*const c_char>() as i32;
const PATH_GET_OBJECT_SIZE: i32 =
    PATH_CONTAINER_LENGTH_SIZE + (core::mem::size_of::<i32>() + core::mem::size_of::<u32>()) as i32;
const PATH_SET_OBJECT_SIZE: i32 = PATH_GET_OBJECT_SIZE + core::mem::size_of::<u64>() as i32;
const PATH_ADD_MAP_VALUE_SIZE: i32 = PATH_CONTAINER_LENGTH_SIZE
    + (core::mem::size_of::<*const crate::script::ScriptValue>() * 2) as i32;
const PATH_ADD_MAP_CONTAINER_SIZE: i32 = PATH_CONTAINER_LENGTH_SIZE
    + (core::mem::size_of::<*const crate::script::ScriptValue>() + core::mem::size_of::<u32>())
        as i32;
const PATH_ADD_SET_VALUE_SIZE: i32 =
    PATH_CONTAINER_LENGTH_SIZE + core::mem::size_of::<*const crate::script::ScriptValue>() as i32;

/// 运行时使用的已解析宿主绑定。
pub struct Binds {
    pub reference_pool_add_strong: unsafe extern "C" fn(u64) -> bool,
    pub reference_pool_release_strong: unsafe extern "C" fn(u64) -> bool,
    pub reference_pool_is_object_alive: unsafe extern "C" fn(u64) -> bool,
    pub instance_table_register_deletion_callback: unsafe extern "C" fn(*mut c_void),
    pub instance_table_unregister_deletion_callback: unsafe extern "C" fn(*mut c_void),
    pub instance_table_attach: unsafe extern "C" fn(u64, *mut c_void) -> bool,
    pub instance_table_detach: unsafe extern "C" fn(u64) -> *mut c_void,
    pub instance_table_find: unsafe extern "C" fn(u64) -> *mut c_void,
    pub test_destroy_object: unsafe extern "C" fn(u64) -> bool,
    pub test_fname_round_trip: unsafe extern "C" fn(*const c_char, *mut c_char, i32) -> i32,
    pub test_string_round_trip: unsafe extern "C" fn(*const c_char, *mut c_char, i32) -> i32,
}

static BINDS: OnceLock<Binds> = OnceLock::new();

/// 惰性解析的反射绑定：引擎调用对模块而言是可选的。
pub(crate) struct ReflectionBinds {
    pub find_class: unsafe extern "C" fn(*const c_char) -> *mut c_void,
    pub find_function: unsafe extern "C" fn(*mut c_void, *const c_char) -> *mut c_void,
    pub get_parms_size: unsafe extern "C" fn(*mut c_void) -> i32,
    pub get_property_offset: unsafe extern "C" fn(*mut c_void, *const c_char) -> i32,
    pub initialize_params: unsafe extern "C" fn(*mut c_void, *mut u8),
    pub destroy_params: unsafe extern "C" fn(*mut c_void, *mut u8),
    pub invoke_function: unsafe extern "C" fn(*mut c_void, *mut c_void, *mut u8, *mut u8) -> bool,
    pub invoke_static_function:
        unsafe extern "C" fn(*mut c_void, *mut c_void, *mut u8, *mut u8) -> bool,
    pub get_class_default_object: unsafe extern "C" fn(*mut c_void) -> *mut c_void,
    pub get_script_struct_size: unsafe extern "C" fn(*const c_char) -> i32,
    pub set_string_param: unsafe extern "C" fn(*mut u8, *const c_char),
    pub set_utf8_string_param: unsafe extern "C" fn(*mut u8, *const c_char),
    pub copy_utf8_string_param: unsafe extern "C" fn(*const u8, *mut c_char, i32) -> i32,
    pub copy_string_param: unsafe extern "C" fn(*const u8, *mut c_char, i32) -> i32,
    pub set_name_param: unsafe extern "C" fn(*mut u8, *const c_char),
    pub copy_name_param: unsafe extern "C" fn(*const u8, *mut c_char, i32) -> i32,
    pub set_text_param: unsafe extern "C" fn(*mut u8, *const c_char),
    pub copy_text_param: unsafe extern "C" fn(*const u8, *mut c_char, i32) -> i32,
    pub set_soft_path_param: unsafe extern "C" fn(*mut u8, *const c_char),
    pub copy_soft_path_param: unsafe extern "C" fn(*const u8, *mut c_char, i32) -> i32,
    pub is_valid_object: unsafe extern "C" fn(*const c_void) -> bool,
    pub get_object_pointer: unsafe extern "C" fn(u64) -> *mut c_void,
    pub get_object_class: unsafe extern "C" fn(*const c_void) -> *mut c_void,
    pub get_object_id: unsafe extern "C" fn(*const c_void) -> u64,
    pub get_object_outer: unsafe extern "C" fn(*const c_void) -> *mut c_void,
    pub get_object_world: unsafe extern "C" fn(*const c_void) -> *mut c_void,
    pub copy_object_name: unsafe extern "C" fn(*const c_void, *mut c_char, i32) -> i32,
    pub copy_object_path_name: unsafe extern "C" fn(*const c_void, *mut c_char, i32) -> i32,
    pub copy_object_display_name: unsafe extern "C" fn(*const c_void, *mut c_char, i32) -> i32,
    pub is_class_child_of: unsafe extern "C" fn(*const c_void, *const c_char) -> bool,
    pub is_object_a: unsafe extern "C" fn(*const c_void, *const c_char) -> bool,
    pub new_object: unsafe extern "C" fn(*const c_char, *mut c_void, *const c_char) -> *mut c_void,
    pub duplicate_object:
        unsafe extern "C" fn(*const c_void, *mut c_void, *const c_char) -> *mut c_void,
    pub load_object: unsafe extern "C" fn(*const c_char) -> *mut c_void,
    pub load_class: unsafe extern "C" fn(*const c_char) -> *mut c_void,
    pub resolve_soft_object: unsafe extern "C" fn(*const c_char) -> *mut c_void,
    pub resolve_soft_class: unsafe extern "C" fn(*const c_char) -> *mut c_void,
    pub spawn_actor: unsafe extern "C" fn(
        *mut c_void,
        *mut c_void,
        f64,
        f64,
        f64,
        f64,
        f64,
        f64,
        *mut c_void,
        *mut c_void,
    ) -> *mut c_void,
    pub create_widget: unsafe extern "C" fn(*mut c_void, *mut c_void) -> *mut c_void,
    pub destroy_object: unsafe extern "C" fn(*mut c_void) -> bool,
    pub is_game_thread: unsafe extern "C" fn() -> bool,
    pub are_names_equal: unsafe extern "C" fn(*const c_char, *const c_char) -> bool,
    pub compare_names: unsafe extern "C" fn(*const c_char, *const c_char) -> i32,
    pub sanitize_name: unsafe extern "C" fn(*const c_char, *mut c_char, i32) -> i32,
    pub set_timer: unsafe extern "C" fn(
        *mut c_void,
        *const c_void,
        *const c_void,
        *mut c_void,
        f32,
        bool,
    ) -> u64,
    pub clear_timer: unsafe extern "C" fn(*mut c_void, u64) -> bool,
    pub request_async_load: unsafe extern "C" fn(
        *mut c_void,
        *const c_char,
        *const c_void,
        *const c_void,
        *mut c_void,
    ) -> u64,
    pub cancel_async_load: unsafe extern "C" fn(u64) -> bool,
    pub schedule_game_thread:
        unsafe extern "C" fn(*const c_void, *const c_void, *mut c_void) -> bool,
    pub schedule_background:
        unsafe extern "C" fn(*const c_void, *const c_void, *mut c_void) -> bool,
    pub register_script_class: unsafe extern "C" fn(*const sys::RsScriptClassDescriptor) -> bool,
    pub register_script_enum: unsafe extern "C" fn(*const sys::RsScriptEnumDescriptor) -> bool,
    pub register_script_struct: unsafe extern "C" fn(*const sys::RsScriptStructDescriptor) -> bool,
    pub register_script_interface:
        unsafe extern "C" fn(*const sys::RsScriptInterfaceDescriptor) -> bool,
    pub register_script_delegate:
        unsafe extern "C" fn(*const sys::RsScriptDelegateDescriptor) -> bool,
    pub register_script_delegate_impl: unsafe extern "C" fn(*const c_char, *const c_char) -> bool,
    pub find_delegate: unsafe extern "C" fn(u64, *const c_char) -> *mut c_void,
    pub add_delegate: unsafe extern "C" fn(u64, *const c_char, u64, *const c_char) -> bool,
    pub remove_delegate: unsafe extern "C" fn(u64, *const c_char, u64, *const c_char) -> bool,
    pub contains_delegate: unsafe extern "C" fn(u64, *const c_char, u64, *const c_char) -> bool,
    pub get_param_offset_by_index: unsafe extern "C" fn(*mut c_void, i32) -> i32,
    pub is_param_array_optional_set: unsafe extern "C" fn(*mut u8, *mut c_void, i32, i32) -> bool,
    pub clear_param_array_optional: unsafe extern "C" fn(*mut u8, *mut c_void, i32, i32) -> bool,
    pub is_param_map_value_optional_set:
        unsafe extern "C" fn(*mut u8, *mut c_void, i32, i32) -> bool,
    pub clear_param_map_value_optional:
        unsafe extern "C" fn(*mut u8, *mut c_void, i32, i32) -> bool,
    pub is_param_set_element_optional_set:
        unsafe extern "C" fn(*mut u8, *mut c_void, i32, i32) -> bool,
    pub clear_param_set_element_optional:
        unsafe extern "C" fn(*mut u8, *mut c_void, i32, i32) -> bool,
    pub is_param_optional_set: unsafe extern "C" fn(*mut u8, *mut c_void, i32) -> bool,
    pub clear_param_optional: unsafe extern "C" fn(*mut u8, *mut c_void, i32) -> bool,
    pub get_param_optional_number: unsafe extern "C" fn(*mut u8, *mut c_void, i32, u32) -> f64,
    pub set_param_optional_number:
        unsafe extern "C" fn(*mut u8, *mut c_void, i32, u32, f64) -> bool,
    pub get_param_optional_string:
        unsafe extern "C" fn(*mut u8, *mut c_void, i32, *mut c_char, i32) -> i32,
    pub set_param_optional_string:
        unsafe extern "C" fn(*mut u8, *mut c_void, i32, *const c_char) -> bool,
    pub get_param_optional_object: unsafe extern "C" fn(*mut u8, *mut c_void, i32) -> u64,
    pub set_param_optional_object: unsafe extern "C" fn(*mut u8, *mut c_void, i32, u64) -> bool,
    pub clear_return_optional: unsafe extern "C" fn(*mut u8, *mut c_void) -> bool,
    pub set_return_optional_number: unsafe extern "C" fn(*mut u8, *mut c_void, u32, f64) -> bool,
    pub set_return_optional_string:
        unsafe extern "C" fn(*mut u8, *mut c_void, *const c_char) -> bool,
    pub set_return_optional_object: unsafe extern "C" fn(*mut u8, *mut c_void, u64) -> bool,
    pub get_return_array_length: unsafe extern "C" fn(*mut u8, *mut c_void) -> i32,
    pub get_return_array_number: unsafe extern "C" fn(*mut u8, *mut c_void, i32, u32) -> f64,
    pub get_return_array_string:
        unsafe extern "C" fn(*mut u8, *mut c_void, i32, *mut c_char, i32) -> i32,
    pub get_return_array_object: unsafe extern "C" fn(*mut u8, *mut c_void, i32) -> u64,
    pub get_return_map_length: unsafe extern "C" fn(*mut u8, *mut c_void) -> i32,
    pub get_return_map_number: unsafe extern "C" fn(*mut u8, *mut c_void, i32, u32, bool) -> f64,
    pub get_return_map_string:
        unsafe extern "C" fn(*mut u8, *mut c_void, i32, *mut c_char, i32, bool) -> i32,
    pub get_return_map_object: unsafe extern "C" fn(*mut u8, *mut c_void, i32, bool) -> u64,
    pub get_return_set_length: unsafe extern "C" fn(*mut u8, *mut c_void) -> i32,
    pub get_return_set_element_number: unsafe extern "C" fn(*mut u8, *mut c_void, i32, u32) -> f64,
    pub get_return_set_element_string:
        unsafe extern "C" fn(*mut u8, *mut c_void, i32, *mut c_char, i32) -> i32,
    pub get_return_set_element_object: unsafe extern "C" fn(*mut u8, *mut c_void, i32) -> u64,
    pub get_param_array_length: unsafe extern "C" fn(*mut u8, *mut c_void, i32) -> i32,
    pub resize_param_array: unsafe extern "C" fn(*mut u8, *mut c_void, i32, i32) -> bool,
    pub get_param_array_number: unsafe extern "C" fn(*mut u8, *mut c_void, i32, i32, u32) -> f64,
    pub set_param_array_number:
        unsafe extern "C" fn(*mut u8, *mut c_void, i32, i32, u32, f64) -> bool,
    pub get_param_array_string:
        unsafe extern "C" fn(*mut u8, *mut c_void, i32, i32, *mut c_char, i32) -> i32,
    pub set_param_array_string:
        unsafe extern "C" fn(*mut u8, *mut c_void, i32, i32, *const c_char) -> bool,
    pub get_param_array_object: unsafe extern "C" fn(*mut u8, *mut c_void, i32, i32) -> u64,
    pub set_param_array_object: unsafe extern "C" fn(*mut u8, *mut c_void, i32, i32, u64) -> bool,
    pub get_param_map_length: unsafe extern "C" fn(*mut u8, *mut c_void, i32) -> i32,
    pub get_param_map_key_number: unsafe extern "C" fn(*mut u8, *mut c_void, i32, i32, u32) -> f64,
    pub get_param_map_value_number:
        unsafe extern "C" fn(*mut u8, *mut c_void, i32, i32, u32) -> f64,
    pub get_param_map_key_string:
        unsafe extern "C" fn(*mut u8, *mut c_void, i32, i32, *mut c_char, i32) -> i32,
    pub get_param_map_value_string:
        unsafe extern "C" fn(*mut u8, *mut c_void, i32, i32, *mut c_char, i32) -> i32,
    pub get_param_map_key_object: unsafe extern "C" fn(*mut u8, *mut c_void, i32, i32) -> u64,
    pub get_param_map_value_object: unsafe extern "C" fn(*mut u8, *mut c_void, i32, i32) -> u64,
    pub get_param_set_length: unsafe extern "C" fn(*mut u8, *mut c_void, i32) -> i32,
    pub get_param_set_element_number:
        unsafe extern "C" fn(*mut u8, *mut c_void, i32, i32, u32) -> f64,
    pub get_param_set_element_string:
        unsafe extern "C" fn(*mut u8, *mut c_void, i32, i32, *mut c_char, i32) -> i32,
    pub get_param_set_element_object: unsafe extern "C" fn(*mut u8, *mut c_void, i32, i32) -> u64,
    pub clear_param_map: unsafe extern "C" fn(*mut u8, *mut c_void, i32) -> bool,
    pub clear_param_set: unsafe extern "C" fn(*mut u8, *mut c_void, i32) -> bool,
    pub add_param_map_value: unsafe extern "C" fn(
        *mut u8,
        *mut c_void,
        i32,
        *const crate::script::ScriptValue,
        *const crate::script::ScriptValue,
    ) -> bool,
    pub add_param_set_value:
        unsafe extern "C" fn(*mut u8, *mut c_void, i32, *const crate::script::ScriptValue) -> bool,
    pub broadcast_delegate: unsafe extern "C" fn(u64, *const c_char, *mut u8) -> bool,
    pub get_property_number: unsafe extern "C" fn(u64, *const c_char, u32) -> f64,
    pub set_property_number: unsafe extern "C" fn(u64, *const c_char, u32, f64) -> bool,
    pub get_property_string: unsafe extern "C" fn(u64, *const c_char, *mut c_char, i32) -> i32,
    pub set_property_string: unsafe extern "C" fn(u64, *const c_char, *const c_char) -> bool,
    pub get_property_object: unsafe extern "C" fn(u64, *const c_char) -> u64,
    pub set_property_object: unsafe extern "C" fn(u64, *const c_char, u64) -> bool,
    pub is_property_optional_set: unsafe extern "C" fn(u64, *const c_char) -> bool,
    pub clear_property_optional: unsafe extern "C" fn(u64, *const c_char) -> bool,
    pub is_path_optional_set: unsafe extern "C" fn(u64, *const sys::RsScriptAccessPath) -> bool,
    pub clear_path_optional: unsafe extern "C" fn(u64, *const sys::RsScriptAccessPath) -> bool,
    pub invoke_parent: unsafe extern "C" fn(u64, *const c_char) -> bool,
    pub get_array_length: unsafe extern "C" fn(u64, *const c_char) -> i32,
    pub get_array_raw_data:
        unsafe extern "C" fn(u64, *const c_char, *mut *mut c_void, *mut i32, *mut i32) -> bool,
    pub resize_array: unsafe extern "C" fn(u64, *const c_char, i32) -> bool,
    pub get_array_number: unsafe extern "C" fn(u64, *const c_char, i32, u32) -> f64,
    pub set_array_number: unsafe extern "C" fn(u64, *const c_char, i32, u32, f64) -> bool,
    pub get_array_string: unsafe extern "C" fn(u64, *const c_char, i32, *mut c_char, i32) -> i32,
    pub set_array_string: unsafe extern "C" fn(u64, *const c_char, i32, *const c_char) -> bool,
    pub get_array_object: unsafe extern "C" fn(u64, *const c_char, i32) -> u64,
    pub set_array_object: unsafe extern "C" fn(u64, *const c_char, i32, u64) -> bool,
    pub get_map_length: unsafe extern "C" fn(u64, *const c_char) -> i32,
    pub get_map_key_number: unsafe extern "C" fn(u64, *const c_char, i32, u32) -> f64,
    pub get_map_value_number: unsafe extern "C" fn(u64, *const c_char, i32, u32) -> f64,
    pub get_map_key_string: unsafe extern "C" fn(u64, *const c_char, i32, *mut c_char, i32) -> i32,
    pub get_map_value_string:
        unsafe extern "C" fn(u64, *const c_char, i32, *mut c_char, i32) -> i32,
    pub get_map_key_object: unsafe extern "C" fn(u64, *const c_char, i32) -> u64,
    pub get_map_value_object: unsafe extern "C" fn(u64, *const c_char, i32) -> u64,
    pub get_set_length: unsafe extern "C" fn(u64, *const c_char) -> i32,
    pub get_set_element_number: unsafe extern "C" fn(u64, *const c_char, i32, u32) -> f64,
    pub get_set_element_string:
        unsafe extern "C" fn(u64, *const c_char, i32, *mut c_char, i32) -> i32,
    pub get_set_element_object: unsafe extern "C" fn(u64, *const c_char, i32) -> u64,
    pub clear_map: unsafe extern "C" fn(u64, *const c_char) -> bool,
    pub clear_set: unsafe extern "C" fn(u64, *const c_char) -> bool,
    pub add_map_value: unsafe extern "C" fn(
        u64,
        *const c_char,
        *const crate::script::ScriptValue,
        *const crate::script::ScriptValue,
    ) -> bool,
    pub add_set_value:
        unsafe extern "C" fn(u64, *const c_char, *const crate::script::ScriptValue) -> bool,
    pub get_struct_field_number:
        unsafe extern "C" fn(u64, *const c_char, *const c_char, u32) -> f64,
    pub set_struct_field_number:
        unsafe extern "C" fn(u64, *const c_char, *const c_char, u32, f64) -> bool,
    pub get_struct_field_string:
        unsafe extern "C" fn(u64, *const c_char, *const c_char, *mut c_char, i32) -> i32,
    pub set_struct_field_string:
        unsafe extern "C" fn(u64, *const c_char, *const c_char, *const c_char) -> bool,
    pub get_struct_field_object: unsafe extern "C" fn(u64, *const c_char, *const c_char) -> u64,
    pub set_struct_field_object:
        unsafe extern "C" fn(u64, *const c_char, *const c_char, u64) -> bool,
    pub get_path_container_length: unsafe extern "C" fn(u64, *const sys::RsScriptAccessPath) -> i32,
    pub resize_path_array: unsafe extern "C" fn(u64, *const sys::RsScriptAccessPath, i32) -> bool,
    pub clear_path_container: unsafe extern "C" fn(u64, *const sys::RsScriptAccessPath) -> bool,
    pub get_path_element_number:
        unsafe extern "C" fn(u64, *const sys::RsScriptAccessPath, i32, u32, u32) -> f64,
    pub set_path_element_number:
        unsafe extern "C" fn(u64, *const sys::RsScriptAccessPath, i32, u32, u32, f64) -> bool,
    pub get_path_element_string: unsafe extern "C" fn(
        u64,
        *const sys::RsScriptAccessPath,
        i32,
        u32,
        u32,
        *mut c_char,
        i32,
    ) -> i32,
    pub set_path_element_string: unsafe extern "C" fn(
        u64,
        *const sys::RsScriptAccessPath,
        i32,
        u32,
        u32,
        *const c_char,
    ) -> bool,
    pub get_path_element_object:
        unsafe extern "C" fn(u64, *const sys::RsScriptAccessPath, i32, u32) -> u64,
    pub set_path_element_object:
        unsafe extern "C" fn(u64, *const sys::RsScriptAccessPath, i32, u32, u64) -> bool,
    pub add_path_map_value: unsafe extern "C" fn(
        u64,
        *const sys::RsScriptAccessPath,
        *const crate::script::ScriptValue,
        *const crate::script::ScriptValue,
    ) -> bool,
    pub add_path_map_container: unsafe extern "C" fn(
        u64,
        *const sys::RsScriptAccessPath,
        *const crate::script::ScriptValue,
        u32,
    ) -> bool,
    pub add_path_set_value: unsafe extern "C" fn(
        u64,
        *const sys::RsScriptAccessPath,
        *const crate::script::ScriptValue,
    ) -> bool,
    pub call_interface_function: unsafe extern "C" fn(
        u64,
        *const c_char,
        *const crate::script::ScriptValue,
        i32,
        *mut crate::script::ScriptValue,
    ) -> bool,
}

static REFLECTION: OnceLock<Option<ReflectionBinds>> = OnceLock::new();

/// 若 entry 已完成解析，返回已解析的绑定。
pub(crate) fn get() -> Option<&'static Binds> {
    BINDS.get()
}

/// 返回反射绑定，首次使用时进行解析。
pub(crate) fn reflection() -> Option<&'static ReflectionBinds> {
    REFLECTION
        .get_or_init(|| crate::state().and_then(|state| resolve_reflection(&state.host)))
        .as_ref()
}

fn resolve_reflection(host: &Host) -> Option<ReflectionBinds> {
    let mut missing = String::new();

    let find_class = resolve_binding::<unsafe extern "C" fn(*const c_char) -> *mut c_void>(
        host,
        "Bind_UReflection",
        "FindClass",
        8,
    );
    let find_function = resolve_binding::<
        unsafe extern "C" fn(*mut c_void, *const c_char) -> *mut c_void,
    >(host, "Bind_UReflection", "FindFunction", 16);
    let get_parms_size = resolve_binding::<unsafe extern "C" fn(*mut c_void) -> i32>(
        host,
        "Bind_UReflection",
        "GetParmsSize",
        8,
    );
    let get_property_offset = resolve_binding::<
        unsafe extern "C" fn(*mut c_void, *const c_char) -> i32,
    >(host, "Bind_UReflection", "GetPropertyOffset", 16);
    let initialize_params = resolve_binding::<unsafe extern "C" fn(*mut c_void, *mut u8)>(
        host,
        "Bind_UReflection",
        "InitializeParams",
        16,
    );
    let destroy_params = resolve_binding::<unsafe extern "C" fn(*mut c_void, *mut u8)>(
        host,
        "Bind_UReflection",
        "DestroyParams",
        16,
    );
    let invoke_function = resolve_binding::<
        unsafe extern "C" fn(*mut c_void, *mut c_void, *mut u8, *mut u8) -> bool,
    >(host, "Bind_UReflection", "InvokeFunction", 32);
    let invoke_static_function = resolve_binding::<
        unsafe extern "C" fn(*mut c_void, *mut c_void, *mut u8, *mut u8) -> bool,
    >(host, "Bind_UReflection", "InvokeStaticFunction", 32);
    let get_class_default_object = resolve_binding::<
        unsafe extern "C" fn(*mut c_void) -> *mut c_void,
    >(host, "Bind_UReflection", "GetClassDefaultObject", 8);
    let get_script_struct_size = resolve_binding::<unsafe extern "C" fn(*const c_char) -> i32>(
        host,
        "Bind_UReflection",
        "GetScriptStructSize",
        8,
    );
    let set_string_param = resolve_binding::<unsafe extern "C" fn(*mut u8, *const c_char)>(
        host,
        "Bind_UReflection",
        "SetStringParam",
        16,
    );
    let set_utf8_string_param = resolve_binding::<unsafe extern "C" fn(*mut u8, *const c_char)>(
        host,
        "Bind_UReflection",
        "SetUtf8StringParam",
        16,
    );
    let copy_utf8_string_param = resolve_binding::<
        unsafe extern "C" fn(*const u8, *mut c_char, i32) -> i32,
    >(host, "Bind_UReflection", "CopyUtf8StringParam", 20);
    let copy_string_param = resolve_binding::<
        unsafe extern "C" fn(*const u8, *mut c_char, i32) -> i32,
    >(host, "Bind_UReflection", "CopyStringParam", 20);
    let set_name_param = resolve_binding::<unsafe extern "C" fn(*mut u8, *const c_char)>(
        host,
        "Bind_UReflection",
        "SetNameParam",
        16,
    );
    let copy_name_param = resolve_binding::<unsafe extern "C" fn(*const u8, *mut c_char, i32) -> i32>(
        host,
        "Bind_UReflection",
        "CopyNameParam",
        20,
    );
    let set_text_param = resolve_binding::<unsafe extern "C" fn(*mut u8, *const c_char)>(
        host,
        "Bind_UReflection",
        "SetTextParam",
        16,
    );
    let copy_text_param = resolve_binding::<unsafe extern "C" fn(*const u8, *mut c_char, i32) -> i32>(
        host,
        "Bind_UReflection",
        "CopyTextParam",
        20,
    );
    let set_soft_path_param = resolve_binding::<unsafe extern "C" fn(*mut u8, *const c_char)>(
        host,
        "Bind_UReflection",
        "SetSoftPathParam",
        16,
    );
    let copy_soft_path_param = resolve_binding::<
        unsafe extern "C" fn(*const u8, *mut c_char, i32) -> i32,
    >(host, "Bind_UReflection", "CopySoftPathParam", 20);
    let is_valid_object = resolve_binding::<unsafe extern "C" fn(*const c_void) -> bool>(
        host,
        "Bind_UReflection",
        "IsValidObject",
        8,
    );
    let get_object_pointer = resolve_binding::<unsafe extern "C" fn(u64) -> *mut c_void>(
        host,
        "Bind_UReflection",
        "GetObjectPointer",
        8,
    );
    let get_object_class = resolve_binding::<unsafe extern "C" fn(*const c_void) -> *mut c_void>(
        host,
        "Bind_UReflection",
        "GetObjectClass",
        8,
    );
    let get_object_id = resolve_binding::<unsafe extern "C" fn(*const c_void) -> u64>(
        host,
        "Bind_UReflection",
        "GetObjectId",
        8,
    );
    let get_object_outer = resolve_binding::<unsafe extern "C" fn(*const c_void) -> *mut c_void>(
        host,
        "Bind_UReflection",
        "GetObjectOuter",
        8,
    );
    let get_object_world = resolve_binding::<unsafe extern "C" fn(*const c_void) -> *mut c_void>(
        host,
        "Bind_UReflection",
        "GetObjectWorld",
        8,
    );
    let copy_object_name = resolve_binding::<
        unsafe extern "C" fn(*const c_void, *mut c_char, i32) -> i32,
    >(host, "Bind_UReflection", "CopyObjectName", 20);
    let copy_object_path_name = resolve_binding::<
        unsafe extern "C" fn(*const c_void, *mut c_char, i32) -> i32,
    >(host, "Bind_UReflection", "CopyObjectPathName", 20);
    let copy_object_display_name = resolve_binding::<
        unsafe extern "C" fn(*const c_void, *mut c_char, i32) -> i32,
    >(host, "Bind_UReflection", "CopyObjectDisplayName", 20);
    let is_class_child_of = resolve_binding::<
        unsafe extern "C" fn(*const c_void, *const c_char) -> bool,
    >(host, "Bind_UReflection", "IsClassChildOf", 16);
    let is_object_a = resolve_binding::<unsafe extern "C" fn(*const c_void, *const c_char) -> bool>(
        host,
        "Bind_UReflection",
        "IsObjectA",
        16,
    );
    let new_object = resolve_binding::<
        unsafe extern "C" fn(*const c_char, *mut c_void, *const c_char) -> *mut c_void,
    >(host, "Bind_UReflection", "NewObjectFromPath", 24);
    let duplicate_object = resolve_binding::<
        unsafe extern "C" fn(*const c_void, *mut c_void, *const c_char) -> *mut c_void,
    >(host, "Bind_UReflection", "DuplicateObject", 24);
    let load_object = resolve_binding::<unsafe extern "C" fn(*const c_char) -> *mut c_void>(
        host,
        "Bind_UReflection",
        "LoadObjectFromPath",
        8,
    );
    let load_class = resolve_binding::<unsafe extern "C" fn(*const c_char) -> *mut c_void>(
        host,
        "Bind_UReflection",
        "LoadClassFromPath",
        8,
    );
    let resolve_soft_object = resolve_binding::<unsafe extern "C" fn(*const c_char) -> *mut c_void>(
        host,
        "Bind_UReflection",
        "ResolveSoftObject",
        8,
    );
    let resolve_soft_class = resolve_binding::<unsafe extern "C" fn(*const c_char) -> *mut c_void>(
        host,
        "Bind_UReflection",
        "ResolveSoftClass",
        8,
    );
    let spawn_actor = resolve_binding::<
        unsafe extern "C" fn(
            *mut c_void,
            *mut c_void,
            f64,
            f64,
            f64,
            f64,
            f64,
            f64,
            *mut c_void,
            *mut c_void,
        ) -> *mut c_void,
    >(host, "Bind_UReflection", "SpawnActorFromClass", 80);
    let create_widget = resolve_binding::<
        unsafe extern "C" fn(*mut c_void, *mut c_void) -> *mut c_void,
    >(host, "Bind_UReflection", "CreateWidgetFromClass", 16);
    let destroy_object = resolve_binding::<unsafe extern "C" fn(*mut c_void) -> bool>(
        host,
        "Bind_UReflection",
        "DestroyObject",
        8,
    );
    let is_game_thread = resolve_binding::<unsafe extern "C" fn() -> bool>(
        host,
        "Bind_UReflection",
        "IsGameThread",
        0,
    );
    let are_names_equal = resolve_binding::<
        unsafe extern "C" fn(*const c_char, *const c_char) -> bool,
    >(host, "Bind_UReflection", "AreNamesEqual", 16);
    let compare_names = resolve_binding::<unsafe extern "C" fn(*const c_char, *const c_char) -> i32>(
        host,
        "Bind_UReflection",
        "CompareNames",
        16,
    );
    let sanitize_name = resolve_binding::<
        unsafe extern "C" fn(*const c_char, *mut c_char, i32) -> i32,
    >(host, "Bind_UReflection", "SanitizeName", 20);
    let set_timer = resolve_binding::<
        unsafe extern "C" fn(
            *mut c_void,
            *const c_void,
            *const c_void,
            *mut c_void,
            f32,
            bool,
        ) -> u64,
    >(host, "Bind_UReflection", "SetWorldTimer", 37);
    let clear_timer = resolve_binding::<unsafe extern "C" fn(*mut c_void, u64) -> bool>(
        host,
        "Bind_UReflection",
        "ClearWorldTimer",
        16,
    );
    let request_async_load = resolve_binding::<
        unsafe extern "C" fn(
            *mut c_void,
            *const c_char,
            *const c_void,
            *const c_void,
            *mut c_void,
        ) -> u64,
    >(host, "Bind_UReflection", "RequestAsyncLoad", 40);
    let cancel_async_load = resolve_binding::<unsafe extern "C" fn(u64) -> bool>(
        host,
        "Bind_UReflection",
        "CancelAsyncLoad",
        8,
    );
    let schedule_game_thread = resolve_binding::<
        unsafe extern "C" fn(*const c_void, *const c_void, *mut c_void) -> bool,
    >(host, "Bind_UReflection", "ScheduleGameThread", 24);
    let schedule_background = resolve_binding::<
        unsafe extern "C" fn(*const c_void, *const c_void, *mut c_void) -> bool,
    >(host, "Bind_UReflection", "ScheduleBackground", 24);
    let register_script_class = resolve_binding::<
        unsafe extern "C" fn(*const sys::RsScriptClassDescriptor) -> bool,
    >(host, "Bind_RsScript", "RegisterScriptClass", 8);
    let register_script_enum = resolve_binding::<
        unsafe extern "C" fn(*const sys::RsScriptEnumDescriptor) -> bool,
    >(host, "Bind_RsScript", "RegisterScriptEnum", 8);
    let register_script_struct = resolve_binding::<
        unsafe extern "C" fn(*const sys::RsScriptStructDescriptor) -> bool,
    >(host, "Bind_RsScript", "RegisterScriptStruct", 8);
    let register_script_interface = resolve_binding::<
        unsafe extern "C" fn(*const sys::RsScriptInterfaceDescriptor) -> bool,
    >(host, "Bind_RsScript", "RegisterScriptInterface", 8);
    let register_script_delegate = resolve_binding::<
        unsafe extern "C" fn(*const sys::RsScriptDelegateDescriptor) -> bool,
    >(host, "Bind_RsScript", "RegisterScriptDelegate", 8);
    let register_script_delegate_impl = resolve_binding::<
        unsafe extern "C" fn(*const c_char, *const c_char) -> bool,
    >(
        host, "Bind_RsScript", "RegisterScriptDelegateImpl", 16
    );
    let find_delegate = resolve_binding::<unsafe extern "C" fn(u64, *const c_char) -> *mut c_void>(
        host,
        "Bind_RsScript",
        "FindDelegate",
        16,
    );
    let add_delegate = resolve_binding::<
        unsafe extern "C" fn(u64, *const c_char, u64, *const c_char) -> bool,
    >(host, "Bind_RsScript", "AddDelegate", 32);
    let remove_delegate = resolve_binding::<
        unsafe extern "C" fn(u64, *const c_char, u64, *const c_char) -> bool,
    >(host, "Bind_RsScript", "RemoveDelegate", 32);
    let contains_delegate = resolve_binding::<
        unsafe extern "C" fn(u64, *const c_char, u64, *const c_char) -> bool,
    >(host, "Bind_RsScript", "ContainsDelegate", 32);
    let get_param_offset_by_index = resolve_binding::<unsafe extern "C" fn(*mut c_void, i32) -> i32>(
        host,
        "Bind_RsScript",
        "GetParamOffsetByIndex",
        12,
    );
    let is_param_array_optional_set = resolve_binding::<
        unsafe extern "C" fn(*mut u8, *mut c_void, i32, i32) -> bool,
    >(host, "Bind_RsScript", "IsParamArrayOptionalSet", 24);
    let clear_param_array_optional = resolve_binding::<
        unsafe extern "C" fn(*mut u8, *mut c_void, i32, i32) -> bool,
    >(host, "Bind_RsScript", "ClearParamArrayOptional", 24);
    let is_param_map_value_optional_set = resolve_binding::<
        unsafe extern "C" fn(*mut u8, *mut c_void, i32, i32) -> bool,
    >(
        host, "Bind_RsScript", "IsParamMapValueOptionalSet", 24
    );
    let clear_param_map_value_optional = resolve_binding::<
        unsafe extern "C" fn(*mut u8, *mut c_void, i32, i32) -> bool,
    >(
        host, "Bind_RsScript", "ClearParamMapValueOptional", 24
    );
    let is_param_set_element_optional_set =
        resolve_binding::<unsafe extern "C" fn(*mut u8, *mut c_void, i32, i32) -> bool>(
            host,
            "Bind_RsScript",
            "IsParamSetElementOptionalSet",
            24,
        );
    let clear_param_set_element_optional =
        resolve_binding::<unsafe extern "C" fn(*mut u8, *mut c_void, i32, i32) -> bool>(
            host,
            "Bind_RsScript",
            "ClearParamSetElementOptional",
            24,
        );
    let is_param_optional_set = resolve_binding::<
        unsafe extern "C" fn(*mut u8, *mut c_void, i32) -> bool,
    >(host, "Bind_RsScript", "IsParamOptionalSet", 20);
    let clear_param_optional = resolve_binding::<
        unsafe extern "C" fn(*mut u8, *mut c_void, i32) -> bool,
    >(host, "Bind_RsScript", "ClearParamOptional", 20);
    let get_param_optional_number = resolve_binding::<
        unsafe extern "C" fn(*mut u8, *mut c_void, i32, u32) -> f64,
    >(host, "Bind_RsScript", "GetParamOptionalNumber", 24);
    let set_param_optional_number = resolve_binding::<
        unsafe extern "C" fn(*mut u8, *mut c_void, i32, u32, f64) -> bool,
    >(host, "Bind_RsScript", "SetParamOptionalNumber", 32);
    let get_param_optional_string = resolve_binding::<
        unsafe extern "C" fn(*mut u8, *mut c_void, i32, *mut c_char, i32) -> i32,
    >(host, "Bind_RsScript", "GetParamOptionalString", 32);
    let set_param_optional_string = resolve_binding::<
        unsafe extern "C" fn(*mut u8, *mut c_void, i32, *const c_char) -> bool,
    >(host, "Bind_RsScript", "SetParamOptionalString", 28);
    let get_param_optional_object = resolve_binding::<
        unsafe extern "C" fn(*mut u8, *mut c_void, i32) -> u64,
    >(host, "Bind_RsScript", "GetParamOptionalObject", 20);
    let set_param_optional_object = resolve_binding::<
        unsafe extern "C" fn(*mut u8, *mut c_void, i32, u64) -> bool,
    >(host, "Bind_RsScript", "SetParamOptionalObject", 28);
    let clear_return_optional = resolve_binding::<unsafe extern "C" fn(*mut u8, *mut c_void) -> bool>(
        host,
        "Bind_RsScript",
        "ClearReturnOptional",
        16,
    );
    let set_return_optional_number = resolve_binding::<
        unsafe extern "C" fn(*mut u8, *mut c_void, u32, f64) -> bool,
    >(host, "Bind_RsScript", "SetReturnOptionalNumber", 28);
    let set_return_optional_string = resolve_binding::<
        unsafe extern "C" fn(*mut u8, *mut c_void, *const c_char) -> bool,
    >(host, "Bind_RsScript", "SetReturnOptionalString", 24);
    let set_return_optional_object = resolve_binding::<
        unsafe extern "C" fn(*mut u8, *mut c_void, u64) -> bool,
    >(host, "Bind_RsScript", "SetReturnOptionalObject", 24);
    let get_return_array_length = resolve_binding::<
        unsafe extern "C" fn(*mut u8, *mut c_void) -> i32,
    >(host, "Bind_RsScript", "GetReturnArrayLength", 16);
    let get_return_array_number = resolve_binding::<
        unsafe extern "C" fn(*mut u8, *mut c_void, i32, u32) -> f64,
    >(host, "Bind_RsScript", "GetReturnArrayNumber", 24);
    let get_return_array_string = resolve_binding::<
        unsafe extern "C" fn(*mut u8, *mut c_void, i32, *mut c_char, i32) -> i32,
    >(host, "Bind_RsScript", "GetReturnArrayString", 32);
    let get_return_array_object = resolve_binding::<
        unsafe extern "C" fn(*mut u8, *mut c_void, i32) -> u64,
    >(host, "Bind_RsScript", "GetReturnArrayObject", 20);
    let get_return_map_length = resolve_binding::<unsafe extern "C" fn(*mut u8, *mut c_void) -> i32>(
        host,
        "Bind_RsScript",
        "GetReturnMapLength",
        16,
    );
    let get_return_map_number = resolve_binding::<
        unsafe extern "C" fn(*mut u8, *mut c_void, i32, u32, bool) -> f64,
    >(host, "Bind_RsScript", "GetReturnMapNumber", 25);
    let get_return_map_string = resolve_binding::<
        unsafe extern "C" fn(*mut u8, *mut c_void, i32, *mut c_char, i32, bool) -> i32,
    >(host, "Bind_RsScript", "GetReturnMapString", 33);
    let get_return_map_object = resolve_binding::<
        unsafe extern "C" fn(*mut u8, *mut c_void, i32, bool) -> u64,
    >(host, "Bind_RsScript", "GetReturnMapObject", 21);
    let get_return_set_length = resolve_binding::<unsafe extern "C" fn(*mut u8, *mut c_void) -> i32>(
        host,
        "Bind_RsScript",
        "GetReturnSetLength",
        16,
    );
    let get_return_set_element_number = resolve_binding::<
        unsafe extern "C" fn(*mut u8, *mut c_void, i32, u32) -> f64,
    >(
        host, "Bind_RsScript", "GetReturnSetElementNumber", 24
    );
    let get_return_set_element_string = resolve_binding::<
        unsafe extern "C" fn(*mut u8, *mut c_void, i32, *mut c_char, i32) -> i32,
    >(
        host, "Bind_RsScript", "GetReturnSetElementString", 32
    );
    let get_return_set_element_object = resolve_binding::<
        unsafe extern "C" fn(*mut u8, *mut c_void, i32) -> u64,
    >(
        host, "Bind_RsScript", "GetReturnSetElementObject", 20
    );
    let get_param_array_length = resolve_binding::<
        unsafe extern "C" fn(*mut u8, *mut c_void, i32) -> i32,
    >(host, "Bind_RsScript", "GetParamArrayLength", 20);
    let resize_param_array = resolve_binding::<
        unsafe extern "C" fn(*mut u8, *mut c_void, i32, i32) -> bool,
    >(host, "Bind_RsScript", "ResizeParamArray", 24);
    let get_param_array_number = resolve_binding::<
        unsafe extern "C" fn(*mut u8, *mut c_void, i32, i32, u32) -> f64,
    >(host, "Bind_RsScript", "GetParamArrayNumber", 28);
    let set_param_array_number = resolve_binding::<
        unsafe extern "C" fn(*mut u8, *mut c_void, i32, i32, u32, f64) -> bool,
    >(host, "Bind_RsScript", "SetParamArrayNumber", 36);
    let get_param_array_string = resolve_binding::<
        unsafe extern "C" fn(*mut u8, *mut c_void, i32, i32, *mut c_char, i32) -> i32,
    >(host, "Bind_RsScript", "GetParamArrayString", 36);
    let set_param_array_string = resolve_binding::<
        unsafe extern "C" fn(*mut u8, *mut c_void, i32, i32, *const c_char) -> bool,
    >(host, "Bind_RsScript", "SetParamArrayString", 32);
    let get_param_array_object = resolve_binding::<
        unsafe extern "C" fn(*mut u8, *mut c_void, i32, i32) -> u64,
    >(host, "Bind_RsScript", "GetParamArrayObject", 24);
    let set_param_array_object = resolve_binding::<
        unsafe extern "C" fn(*mut u8, *mut c_void, i32, i32, u64) -> bool,
    >(host, "Bind_RsScript", "SetParamArrayObject", 32);
    let get_param_map_length = resolve_binding::<
        unsafe extern "C" fn(*mut u8, *mut c_void, i32) -> i32,
    >(host, "Bind_RsScript", "GetParamMapLength", 20);
    let get_param_map_key_number = resolve_binding::<
        unsafe extern "C" fn(*mut u8, *mut c_void, i32, i32, u32) -> f64,
    >(host, "Bind_RsScript", "GetParamMapKeyNumber", 28);
    let get_param_map_value_number = resolve_binding::<
        unsafe extern "C" fn(*mut u8, *mut c_void, i32, i32, u32) -> f64,
    >(host, "Bind_RsScript", "GetParamMapValueNumber", 28);
    let get_param_map_key_string = resolve_binding::<
        unsafe extern "C" fn(*mut u8, *mut c_void, i32, i32, *mut c_char, i32) -> i32,
    >(host, "Bind_RsScript", "GetParamMapKeyString", 36);
    let get_param_map_value_string = resolve_binding::<
        unsafe extern "C" fn(*mut u8, *mut c_void, i32, i32, *mut c_char, i32) -> i32,
    >(host, "Bind_RsScript", "GetParamMapValueString", 36);
    let get_param_map_key_object = resolve_binding::<
        unsafe extern "C" fn(*mut u8, *mut c_void, i32, i32) -> u64,
    >(host, "Bind_RsScript", "GetParamMapKeyObject", 24);
    let get_param_map_value_object = resolve_binding::<
        unsafe extern "C" fn(*mut u8, *mut c_void, i32, i32) -> u64,
    >(host, "Bind_RsScript", "GetParamMapValueObject", 24);
    let get_param_set_length = resolve_binding::<
        unsafe extern "C" fn(*mut u8, *mut c_void, i32) -> i32,
    >(host, "Bind_RsScript", "GetParamSetLength", 20);
    let get_param_set_element_number = resolve_binding::<
        unsafe extern "C" fn(*mut u8, *mut c_void, i32, i32, u32) -> f64,
    >(host, "Bind_RsScript", "GetParamSetElementNumber", 28);
    let get_param_set_element_string = resolve_binding::<
        unsafe extern "C" fn(*mut u8, *mut c_void, i32, i32, *mut c_char, i32) -> i32,
    >(host, "Bind_RsScript", "GetParamSetElementString", 36);
    let get_param_set_element_object = resolve_binding::<
        unsafe extern "C" fn(*mut u8, *mut c_void, i32, i32) -> u64,
    >(host, "Bind_RsScript", "GetParamSetElementObject", 24);
    let clear_param_map = resolve_binding::<unsafe extern "C" fn(*mut u8, *mut c_void, i32) -> bool>(
        host,
        "Bind_RsScript",
        "ClearParamMap",
        20,
    );
    let clear_param_set = resolve_binding::<unsafe extern "C" fn(*mut u8, *mut c_void, i32) -> bool>(
        host,
        "Bind_RsScript",
        "ClearParamSet",
        20,
    );
    let add_param_map_value = resolve_binding::<
        unsafe extern "C" fn(
            *mut u8,
            *mut c_void,
            i32,
            *const crate::script::ScriptValue,
            *const crate::script::ScriptValue,
        ) -> bool,
    >(host, "Bind_RsScript", "AddParamMapValue", 36);
    let add_param_set_value = resolve_binding::<
        unsafe extern "C" fn(*mut u8, *mut c_void, i32, *const crate::script::ScriptValue) -> bool,
    >(host, "Bind_RsScript", "AddParamSetValue", 28);
    let broadcast_delegate = resolve_binding::<
        unsafe extern "C" fn(u64, *const c_char, *mut u8) -> bool,
    >(host, "Bind_RsScript", "BroadcastDelegate", 24);
    let get_property_number = resolve_binding::<unsafe extern "C" fn(u64, *const c_char, u32) -> f64>(
        host,
        "Bind_RsScript",
        "GetPropertyNumber",
        20,
    );
    let set_property_number = resolve_binding::<
        unsafe extern "C" fn(u64, *const c_char, u32, f64) -> bool,
    >(host, "Bind_RsScript", "SetPropertyNumber", 28);
    let get_property_string = resolve_binding::<
        unsafe extern "C" fn(u64, *const c_char, *mut c_char, i32) -> i32,
    >(host, "Bind_RsScript", "GetPropertyString", 28);
    let set_property_string = resolve_binding::<
        unsafe extern "C" fn(u64, *const c_char, *const c_char) -> bool,
    >(host, "Bind_RsScript", "SetPropertyString", 24);
    let get_property_object = resolve_binding::<unsafe extern "C" fn(u64, *const c_char) -> u64>(
        host,
        "Bind_RsScript",
        "GetPropertyObject",
        16,
    );
    let set_property_object = resolve_binding::<
        unsafe extern "C" fn(u64, *const c_char, u64) -> bool,
    >(host, "Bind_RsScript", "SetPropertyObject", 24);
    let is_property_optional_set = resolve_binding::<
        unsafe extern "C" fn(u64, *const c_char) -> bool,
    >(host, "Bind_RsScript", "IsPropertyOptionalSet", 16);
    let clear_property_optional = resolve_binding::<unsafe extern "C" fn(u64, *const c_char) -> bool>(
        host,
        "Bind_RsScript",
        "ClearPropertyOptional",
        16,
    );
    let is_path_optional_set = resolve_binding::<
        unsafe extern "C" fn(u64, *const sys::RsScriptAccessPath) -> bool,
    >(host, "Bind_RsScript", "IsPathOptionalSet", 16);
    let clear_path_optional = resolve_binding::<
        unsafe extern "C" fn(u64, *const sys::RsScriptAccessPath) -> bool,
    >(host, "Bind_RsScript", "ClearPathOptional", 16);
    let invoke_parent = resolve_binding::<unsafe extern "C" fn(u64, *const c_char) -> bool>(
        host,
        "Bind_RsScript",
        "InvokeParent",
        16,
    );
    let get_array_length = resolve_binding::<unsafe extern "C" fn(u64, *const c_char) -> i32>(
        host,
        "Bind_RsScript",
        "GetArrayLength",
        16,
    );
    let get_array_raw_data = resolve_binding::<
        unsafe extern "C" fn(u64, *const c_char, *mut *mut c_void, *mut i32, *mut i32) -> bool,
    >(host, "Bind_RsScript", "GetArrayRawData", 40);
    let resize_array = resolve_binding::<unsafe extern "C" fn(u64, *const c_char, i32) -> bool>(
        host,
        "Bind_RsScript",
        "ResizeArray",
        20,
    );
    let get_array_number = resolve_binding::<
        unsafe extern "C" fn(u64, *const c_char, i32, u32) -> f64,
    >(host, "Bind_RsScript", "GetArrayNumber", 24);
    let set_array_number = resolve_binding::<
        unsafe extern "C" fn(u64, *const c_char, i32, u32, f64) -> bool,
    >(host, "Bind_RsScript", "SetArrayNumber", 32);
    let get_array_string = resolve_binding::<
        unsafe extern "C" fn(u64, *const c_char, i32, *mut c_char, i32) -> i32,
    >(host, "Bind_RsScript", "GetArrayString", 32);
    let set_array_string = resolve_binding::<
        unsafe extern "C" fn(u64, *const c_char, i32, *const c_char) -> bool,
    >(host, "Bind_RsScript", "SetArrayString", 28);
    let get_array_object = resolve_binding::<unsafe extern "C" fn(u64, *const c_char, i32) -> u64>(
        host,
        "Bind_RsScript",
        "GetArrayObject",
        20,
    );
    let set_array_object = resolve_binding::<
        unsafe extern "C" fn(u64, *const c_char, i32, u64) -> bool,
    >(host, "Bind_RsScript", "SetArrayObject", 28);
    let get_map_length = resolve_binding::<unsafe extern "C" fn(u64, *const c_char) -> i32>(
        host,
        "Bind_RsScript",
        "GetMapLength",
        16,
    );
    let get_map_key_number = resolve_binding::<
        unsafe extern "C" fn(u64, *const c_char, i32, u32) -> f64,
    >(host, "Bind_RsScript", "GetMapKeyNumber", 24);
    let get_map_value_number = resolve_binding::<
        unsafe extern "C" fn(u64, *const c_char, i32, u32) -> f64,
    >(host, "Bind_RsScript", "GetMapValueNumber", 24);
    let get_map_key_string = resolve_binding::<
        unsafe extern "C" fn(u64, *const c_char, i32, *mut c_char, i32) -> i32,
    >(host, "Bind_RsScript", "GetMapKeyString", 32);
    let get_map_value_string = resolve_binding::<
        unsafe extern "C" fn(u64, *const c_char, i32, *mut c_char, i32) -> i32,
    >(host, "Bind_RsScript", "GetMapValueString", 32);
    let get_map_key_object = resolve_binding::<unsafe extern "C" fn(u64, *const c_char, i32) -> u64>(
        host,
        "Bind_RsScript",
        "GetMapKeyObject",
        20,
    );
    let get_map_value_object = resolve_binding::<
        unsafe extern "C" fn(u64, *const c_char, i32) -> u64,
    >(host, "Bind_RsScript", "GetMapValueObject", 20);
    let get_set_length = resolve_binding::<unsafe extern "C" fn(u64, *const c_char) -> i32>(
        host,
        "Bind_RsScript",
        "GetSetLength",
        16,
    );
    let get_set_element_number = resolve_binding::<
        unsafe extern "C" fn(u64, *const c_char, i32, u32) -> f64,
    >(host, "Bind_RsScript", "GetSetElementNumber", 24);
    let get_set_element_string = resolve_binding::<
        unsafe extern "C" fn(u64, *const c_char, i32, *mut c_char, i32) -> i32,
    >(host, "Bind_RsScript", "GetSetElementString", 32);
    let get_set_element_object = resolve_binding::<
        unsafe extern "C" fn(u64, *const c_char, i32) -> u64,
    >(host, "Bind_RsScript", "GetSetElementObject", 20);
    let clear_map = resolve_binding::<unsafe extern "C" fn(u64, *const c_char) -> bool>(
        host,
        "Bind_RsScript",
        "ClearMap",
        16,
    );
    let clear_set = resolve_binding::<unsafe extern "C" fn(u64, *const c_char) -> bool>(
        host,
        "Bind_RsScript",
        "ClearSet",
        16,
    );
    let add_map_value = resolve_binding::<
        unsafe extern "C" fn(
            u64,
            *const c_char,
            *const crate::script::ScriptValue,
            *const crate::script::ScriptValue,
        ) -> bool,
    >(host, "Bind_RsScript", "AddMapValue", 32);
    let add_set_value = resolve_binding::<
        unsafe extern "C" fn(u64, *const c_char, *const crate::script::ScriptValue) -> bool,
    >(host, "Bind_RsScript", "AddSetValue", 24);
    let get_struct_field_number = resolve_binding::<
        unsafe extern "C" fn(u64, *const c_char, *const c_char, u32) -> f64,
    >(host, "Bind_RsScript", "GetStructFieldNumber", 28);
    let set_struct_field_number = resolve_binding::<
        unsafe extern "C" fn(u64, *const c_char, *const c_char, u32, f64) -> bool,
    >(host, "Bind_RsScript", "SetStructFieldNumber", 36);
    let get_struct_field_string = resolve_binding::<
        unsafe extern "C" fn(u64, *const c_char, *const c_char, *mut c_char, i32) -> i32,
    >(host, "Bind_RsScript", "GetStructFieldString", 36);
    let set_struct_field_string = resolve_binding::<
        unsafe extern "C" fn(u64, *const c_char, *const c_char, *const c_char) -> bool,
    >(host, "Bind_RsScript", "SetStructFieldString", 32);
    let get_struct_field_object = resolve_binding::<
        unsafe extern "C" fn(u64, *const c_char, *const c_char) -> u64,
    >(host, "Bind_RsScript", "GetStructFieldObject", 24);
    let set_struct_field_object = resolve_binding::<
        unsafe extern "C" fn(u64, *const c_char, *const c_char, u64) -> bool,
    >(host, "Bind_RsScript", "SetStructFieldObject", 32);
    let get_path_container_length =
        resolve_binding::<unsafe extern "C" fn(u64, *const sys::RsScriptAccessPath) -> i32>(
            host,
            "Bind_RsScript",
            "GetPathContainerLength",
            PATH_CONTAINER_LENGTH_SIZE,
        );
    let resize_path_array = resolve_binding::<
        unsafe extern "C" fn(u64, *const sys::RsScriptAccessPath, i32) -> bool,
    >(host, "Bind_RsScript", "ResizePathArray", PATH_RESIZE_ARRAY_SIZE);
    let clear_path_container = resolve_binding::<
        unsafe extern "C" fn(u64, *const sys::RsScriptAccessPath) -> bool,
    >(host, "Bind_RsScript", "ClearPathContainer", PATH_CLEAR_SIZE);
    let get_path_element_number =
        resolve_binding::<
            unsafe extern "C" fn(u64, *const sys::RsScriptAccessPath, i32, u32, u32) -> f64,
        >(host, "Bind_RsScript", "GetPathElementNumber", PATH_GET_NUMBER_SIZE);
    let set_path_element_number =
        resolve_binding::<
            unsafe extern "C" fn(u64, *const sys::RsScriptAccessPath, i32, u32, u32, f64) -> bool,
        >(host, "Bind_RsScript", "SetPathElementNumber", PATH_SET_NUMBER_SIZE);
    let get_path_element_string =
        resolve_binding::<
            unsafe extern "C" fn(
                u64,
                *const sys::RsScriptAccessPath,
                i32,
                u32,
                u32,
                *mut c_char,
                i32,
            ) -> i32,
        >(host, "Bind_RsScript", "GetPathElementString", PATH_GET_STRING_SIZE);
    let set_path_element_string =
        resolve_binding::<
            unsafe extern "C" fn(
                u64,
                *const sys::RsScriptAccessPath,
                i32,
                u32,
                u32,
                *const c_char,
            ) -> bool,
        >(host, "Bind_RsScript", "SetPathElementString", PATH_SET_STRING_SIZE);
    let get_path_element_object = resolve_binding::<
        unsafe extern "C" fn(u64, *const sys::RsScriptAccessPath, i32, u32) -> u64,
    >(
        host,
        "Bind_RsScript",
        "GetPathElementObject",
        PATH_GET_OBJECT_SIZE,
    );
    let set_path_element_object =
        resolve_binding::<
            unsafe extern "C" fn(u64, *const sys::RsScriptAccessPath, i32, u32, u64) -> bool,
        >(host, "Bind_RsScript", "SetPathElementObject", PATH_SET_OBJECT_SIZE);
    let add_path_map_value =
        resolve_binding::<
            unsafe extern "C" fn(
                u64,
                *const sys::RsScriptAccessPath,
                *const crate::script::ScriptValue,
                *const crate::script::ScriptValue,
            ) -> bool,
        >(host, "Bind_RsScript", "AddPathMapValue", PATH_ADD_MAP_VALUE_SIZE);
    let add_path_map_container =
        resolve_binding::<
            unsafe extern "C" fn(
                u64,
                *const sys::RsScriptAccessPath,
                *const crate::script::ScriptValue,
                u32,
            ) -> bool,
        >(host, "Bind_RsScript", "AddPathMapContainer", PATH_ADD_MAP_CONTAINER_SIZE);
    let add_path_set_value =
        resolve_binding::<
            unsafe extern "C" fn(
                u64,
                *const sys::RsScriptAccessPath,
                *const crate::script::ScriptValue,
            ) -> bool,
        >(host, "Bind_RsScript", "AddPathSetValue", PATH_ADD_SET_VALUE_SIZE);
    let call_interface_function = resolve_binding::<
        unsafe extern "C" fn(
            u64,
            *const c_char,
            *const crate::script::ScriptValue,
            i32,
            *mut crate::script::ScriptValue,
        ) -> bool,
    >(host, "Bind_RsScript", "CallInterfaceFunction", 36);

    if find_class.is_none() {
        missing.push_str(" Bind_UReflection.FindClass");
    }
    if find_function.is_none() {
        missing.push_str(" Bind_UReflection.FindFunction");
    }
    if get_parms_size.is_none() {
        missing.push_str(" Bind_UReflection.GetParmsSize");
    }
    if get_property_offset.is_none() {
        missing.push_str(" Bind_UReflection.GetPropertyOffset");
    }
    if initialize_params.is_none() {
        missing.push_str(" Bind_UReflection.InitializeParams");
    }
    if destroy_params.is_none() {
        missing.push_str(" Bind_UReflection.DestroyParams");
    }
    if invoke_function.is_none() {
        missing.push_str(" Bind_UReflection.InvokeFunction");
    }
    if invoke_static_function.is_none() {
        missing.push_str(" Bind_UReflection.InvokeStaticFunction");
    }
    if get_class_default_object.is_none() {
        missing.push_str(" Bind_UReflection.GetClassDefaultObject");
    }
    if get_script_struct_size.is_none() {
        missing.push_str(" Bind_UReflection.GetScriptStructSize");
    }
    if set_string_param.is_none() {
        missing.push_str(" Bind_UReflection.SetStringParam");
    }
    if set_utf8_string_param.is_none() {
        missing.push_str(" Bind_UReflection.SetUtf8StringParam");
    }
    if copy_utf8_string_param.is_none() {
        missing.push_str(" Bind_UReflection.CopyUtf8StringParam");
    }
    if copy_string_param.is_none() {
        missing.push_str(" Bind_UReflection.CopyStringParam");
    }
    if set_name_param.is_none() {
        missing.push_str(" Bind_UReflection.SetNameParam");
    }
    if copy_name_param.is_none() {
        missing.push_str(" Bind_UReflection.CopyNameParam");
    }
    if set_text_param.is_none() {
        missing.push_str(" Bind_UReflection.SetTextParam");
    }
    if copy_text_param.is_none() {
        missing.push_str(" Bind_UReflection.CopyTextParam");
    }
    if set_soft_path_param.is_none() {
        missing.push_str(" Bind_UReflection.SetSoftPathParam");
    }
    if copy_soft_path_param.is_none() {
        missing.push_str(" Bind_UReflection.CopySoftPathParam");
    }
    if is_valid_object.is_none() {
        missing.push_str(" Bind_UReflection.IsValidObject");
    }
    if get_object_pointer.is_none() {
        missing.push_str(" Bind_UReflection.GetObjectPointer");
    }
    if get_object_class.is_none() {
        missing.push_str(" Bind_UReflection.GetObjectClass");
    }
    if get_object_id.is_none() {
        missing.push_str(" Bind_UReflection.GetObjectId");
    }
    if get_object_outer.is_none() {
        missing.push_str(" Bind_UReflection.GetObjectOuter");
    }
    if get_object_world.is_none() {
        missing.push_str(" Bind_UReflection.GetObjectWorld");
    }
    if copy_object_name.is_none() {
        missing.push_str(" Bind_UReflection.CopyObjectName");
    }
    if copy_object_path_name.is_none() {
        missing.push_str(" Bind_UReflection.CopyObjectPathName");
    }
    if copy_object_display_name.is_none() {
        missing.push_str(" Bind_UReflection.CopyObjectDisplayName");
    }
    if is_class_child_of.is_none() {
        missing.push_str(" Bind_UReflection.IsClassChildOf");
    }
    if is_object_a.is_none() {
        missing.push_str(" Bind_UReflection.IsObjectA");
    }
    if new_object.is_none() {
        missing.push_str(" Bind_UReflection.NewObjectFromPath");
    }
    if duplicate_object.is_none() {
        missing.push_str(" Bind_UReflection.DuplicateObject");
    }
    if load_object.is_none() {
        missing.push_str(" Bind_UReflection.LoadObjectFromPath");
    }
    if load_class.is_none() {
        missing.push_str(" Bind_UReflection.LoadClassFromPath");
    }
    if resolve_soft_object.is_none() {
        missing.push_str(" Bind_UReflection.ResolveSoftObject");
    }
    if resolve_soft_class.is_none() {
        missing.push_str(" Bind_UReflection.ResolveSoftClass");
    }
    if spawn_actor.is_none() {
        missing.push_str(" Bind_UReflection.SpawnActorFromClass");
    }
    if create_widget.is_none() {
        missing.push_str(" Bind_UReflection.CreateWidgetFromClass");
    }
    if destroy_object.is_none() {
        missing.push_str(" Bind_UReflection.DestroyObject");
    }
    if is_game_thread.is_none() {
        missing.push_str(" Bind_UReflection.IsGameThread");
    }
    if are_names_equal.is_none() {
        missing.push_str(" Bind_UReflection.AreNamesEqual");
    }
    if compare_names.is_none() {
        missing.push_str(" Bind_UReflection.CompareNames");
    }
    if sanitize_name.is_none() {
        missing.push_str(" Bind_UReflection.SanitizeName");
    }
    if set_timer.is_none() {
        missing.push_str(" Bind_UReflection.SetWorldTimer");
    }
    if clear_timer.is_none() {
        missing.push_str(" Bind_UReflection.ClearWorldTimer");
    }
    if request_async_load.is_none() {
        missing.push_str(" Bind_UReflection.RequestAsyncLoad");
    }
    if cancel_async_load.is_none() {
        missing.push_str(" Bind_UReflection.CancelAsyncLoad");
    }
    if schedule_game_thread.is_none() {
        missing.push_str(" Bind_UReflection.ScheduleGameThread");
    }
    if schedule_background.is_none() {
        missing.push_str(" Bind_UReflection.ScheduleBackground");
    }
    if register_script_class.is_none() {
        missing.push_str(" Bind_RsScript.RegisterScriptClass");
    }
    if register_script_enum.is_none() {
        missing.push_str(" Bind_RsScript.RegisterScriptEnum");
    }
    if register_script_struct.is_none() {
        missing.push_str(" Bind_RsScript.RegisterScriptStruct");
    }
    if register_script_interface.is_none() {
        missing.push_str(" Bind_RsScript.RegisterScriptInterface");
    }
    if register_script_delegate.is_none() {
        missing.push_str(" Bind_RsScript.RegisterScriptDelegate");
    }
    if register_script_delegate_impl.is_none() {
        missing.push_str(" Bind_RsScript.RegisterScriptDelegateImpl");
    }
    if find_delegate.is_none() {
        missing.push_str(" Bind_RsScript.FindDelegate");
    }
    if add_delegate.is_none() {
        missing.push_str(" Bind_RsScript.AddDelegate");
    }
    if remove_delegate.is_none() {
        missing.push_str(" Bind_RsScript.RemoveDelegate");
    }
    if contains_delegate.is_none() {
        missing.push_str(" Bind_RsScript.ContainsDelegate");
    }
    if get_param_offset_by_index.is_none() {
        missing.push_str(" Bind_RsScript.GetParamOffsetByIndex");
    }
    if is_param_array_optional_set.is_none() {
        missing.push_str(" Bind_RsScript.IsParamArrayOptionalSet");
    }
    if clear_param_array_optional.is_none() {
        missing.push_str(" Bind_RsScript.ClearParamArrayOptional");
    }
    if is_param_map_value_optional_set.is_none() {
        missing.push_str(" Bind_RsScript.IsParamMapValueOptionalSet");
    }
    if clear_param_map_value_optional.is_none() {
        missing.push_str(" Bind_RsScript.ClearParamMapValueOptional");
    }
    if is_param_set_element_optional_set.is_none() {
        missing.push_str(" Bind_RsScript.IsParamSetElementOptionalSet");
    }
    if clear_param_set_element_optional.is_none() {
        missing.push_str(" Bind_RsScript.ClearParamSetElementOptional");
    }
    if is_param_optional_set.is_none() {
        missing.push_str(" Bind_RsScript.IsParamOptionalSet");
    }
    if clear_param_optional.is_none() {
        missing.push_str(" Bind_RsScript.ClearParamOptional");
    }
    if get_param_optional_number.is_none() {
        missing.push_str(" Bind_RsScript.GetParamOptionalNumber");
    }
    if set_param_optional_number.is_none() {
        missing.push_str(" Bind_RsScript.SetParamOptionalNumber");
    }
    if get_param_optional_string.is_none() {
        missing.push_str(" Bind_RsScript.GetParamOptionalString");
    }
    if set_param_optional_string.is_none() {
        missing.push_str(" Bind_RsScript.SetParamOptionalString");
    }
    if get_param_optional_object.is_none() {
        missing.push_str(" Bind_RsScript.GetParamOptionalObject");
    }
    if set_param_optional_object.is_none() {
        missing.push_str(" Bind_RsScript.SetParamOptionalObject");
    }
    if clear_return_optional.is_none() {
        missing.push_str(" Bind_RsScript.ClearReturnOptional");
    }
    if set_return_optional_number.is_none() {
        missing.push_str(" Bind_RsScript.SetReturnOptionalNumber");
    }
    if set_return_optional_string.is_none() {
        missing.push_str(" Bind_RsScript.SetReturnOptionalString");
    }
    if set_return_optional_object.is_none() {
        missing.push_str(" Bind_RsScript.SetReturnOptionalObject");
    }
    if get_return_array_length.is_none() {
        missing.push_str(" Bind_RsScript.GetReturnArrayLength");
    }
    if get_return_array_number.is_none() {
        missing.push_str(" Bind_RsScript.GetReturnArrayNumber");
    }
    if get_return_array_string.is_none() {
        missing.push_str(" Bind_RsScript.GetReturnArrayString");
    }
    if get_return_array_object.is_none() {
        missing.push_str(" Bind_RsScript.GetReturnArrayObject");
    }
    if get_return_map_length.is_none() {
        missing.push_str(" Bind_RsScript.GetReturnMapLength");
    }
    if get_return_map_number.is_none() {
        missing.push_str(" Bind_RsScript.GetReturnMapNumber");
    }
    if get_return_map_string.is_none() {
        missing.push_str(" Bind_RsScript.GetReturnMapString");
    }
    if get_return_map_object.is_none() {
        missing.push_str(" Bind_RsScript.GetReturnMapObject");
    }
    if get_return_set_length.is_none() {
        missing.push_str(" Bind_RsScript.GetReturnSetLength");
    }
    if get_return_set_element_number.is_none() {
        missing.push_str(" Bind_RsScript.GetReturnSetElementNumber");
    }
    if get_return_set_element_string.is_none() {
        missing.push_str(" Bind_RsScript.GetReturnSetElementString");
    }
    if get_return_set_element_object.is_none() {
        missing.push_str(" Bind_RsScript.GetReturnSetElementObject");
    }
    if get_param_array_length.is_none() {
        missing.push_str(" Bind_RsScript.GetParamArrayLength");
    }
    if resize_param_array.is_none() {
        missing.push_str(" Bind_RsScript.ResizeParamArray");
    }
    if get_param_array_number.is_none() {
        missing.push_str(" Bind_RsScript.GetParamArrayNumber");
    }
    if set_param_array_number.is_none() {
        missing.push_str(" Bind_RsScript.SetParamArrayNumber");
    }
    if get_param_array_string.is_none() {
        missing.push_str(" Bind_RsScript.GetParamArrayString");
    }
    if set_param_array_string.is_none() {
        missing.push_str(" Bind_RsScript.SetParamArrayString");
    }
    if get_param_array_object.is_none() {
        missing.push_str(" Bind_RsScript.GetParamArrayObject");
    }
    if set_param_array_object.is_none() {
        missing.push_str(" Bind_RsScript.SetParamArrayObject");
    }
    if get_param_map_length.is_none() {
        missing.push_str(" Bind_RsScript.GetParamMapLength");
    }
    if get_param_map_key_number.is_none() {
        missing.push_str(" Bind_RsScript.GetParamMapKeyNumber");
    }
    if get_param_map_value_number.is_none() {
        missing.push_str(" Bind_RsScript.GetParamMapValueNumber");
    }
    if get_param_map_key_string.is_none() {
        missing.push_str(" Bind_RsScript.GetParamMapKeyString");
    }
    if get_param_map_value_string.is_none() {
        missing.push_str(" Bind_RsScript.GetParamMapValueString");
    }
    if get_param_map_key_object.is_none() {
        missing.push_str(" Bind_RsScript.GetParamMapKeyObject");
    }
    if get_param_map_value_object.is_none() {
        missing.push_str(" Bind_RsScript.GetParamMapValueObject");
    }
    if get_param_set_length.is_none() {
        missing.push_str(" Bind_RsScript.GetParamSetLength");
    }
    if get_param_set_element_number.is_none() {
        missing.push_str(" Bind_RsScript.GetParamSetElementNumber");
    }
    if get_param_set_element_string.is_none() {
        missing.push_str(" Bind_RsScript.GetParamSetElementString");
    }
    if get_param_set_element_object.is_none() {
        missing.push_str(" Bind_RsScript.GetParamSetElementObject");
    }
    if clear_param_map.is_none() {
        missing.push_str(" Bind_RsScript.ClearParamMap");
    }
    if clear_param_set.is_none() {
        missing.push_str(" Bind_RsScript.ClearParamSet");
    }
    if add_param_map_value.is_none() {
        missing.push_str(" Bind_RsScript.AddParamMapValue");
    }
    if add_param_set_value.is_none() {
        missing.push_str(" Bind_RsScript.AddParamSetValue");
    }
    if broadcast_delegate.is_none() {
        missing.push_str(" Bind_RsScript.BroadcastDelegate");
    }
    if get_property_number.is_none() {
        missing.push_str(" Bind_RsScript.GetPropertyNumber");
    }
    if set_property_number.is_none() {
        missing.push_str(" Bind_RsScript.SetPropertyNumber");
    }
    if get_property_string.is_none() {
        missing.push_str(" Bind_RsScript.GetPropertyString");
    }
    if set_property_string.is_none() {
        missing.push_str(" Bind_RsScript.SetPropertyString");
    }
    if get_property_object.is_none() {
        missing.push_str(" Bind_RsScript.GetPropertyObject");
    }
    if set_property_object.is_none() {
        missing.push_str(" Bind_RsScript.SetPropertyObject");
    }
    if is_property_optional_set.is_none() {
        missing.push_str(" Bind_RsScript.IsPropertyOptionalSet");
    }
    if clear_property_optional.is_none() {
        missing.push_str(" Bind_RsScript.ClearPropertyOptional");
    }
    if is_path_optional_set.is_none() {
        missing.push_str(" Bind_RsScript.IsPathOptionalSet");
    }
    if clear_path_optional.is_none() {
        missing.push_str(" Bind_RsScript.ClearPathOptional");
    }
    if invoke_parent.is_none() {
        missing.push_str(" Bind_RsScript.InvokeParent");
    }
    if get_array_length.is_none() {
        missing.push_str(" Bind_RsScript.GetArrayLength");
    }
    if get_array_raw_data.is_none() {
        missing.push_str(" Bind_RsScript.GetArrayRawData");
    }
    if resize_array.is_none() {
        missing.push_str(" Bind_RsScript.ResizeArray");
    }
    if get_array_number.is_none() {
        missing.push_str(" Bind_RsScript.GetArrayNumber");
    }
    if set_array_number.is_none() {
        missing.push_str(" Bind_RsScript.SetArrayNumber");
    }
    if get_array_string.is_none() {
        missing.push_str(" Bind_RsScript.GetArrayString");
    }
    if set_array_string.is_none() {
        missing.push_str(" Bind_RsScript.SetArrayString");
    }
    if get_array_object.is_none() {
        missing.push_str(" Bind_RsScript.GetArrayObject");
    }
    if set_array_object.is_none() {
        missing.push_str(" Bind_RsScript.SetArrayObject");
    }
    if get_map_length.is_none() {
        missing.push_str(" Bind_RsScript.GetMapLength");
    }
    if get_map_key_number.is_none() {
        missing.push_str(" Bind_RsScript.GetMapKeyNumber");
    }
    if get_map_value_number.is_none() {
        missing.push_str(" Bind_RsScript.GetMapValueNumber");
    }
    if get_map_key_string.is_none() {
        missing.push_str(" Bind_RsScript.GetMapKeyString");
    }
    if get_map_value_string.is_none() {
        missing.push_str(" Bind_RsScript.GetMapValueString");
    }
    if get_map_key_object.is_none() {
        missing.push_str(" Bind_RsScript.GetMapKeyObject");
    }
    if get_map_value_object.is_none() {
        missing.push_str(" Bind_RsScript.GetMapValueObject");
    }
    if get_set_length.is_none() {
        missing.push_str(" Bind_RsScript.GetSetLength");
    }
    if get_set_element_number.is_none() {
        missing.push_str(" Bind_RsScript.GetSetElementNumber");
    }
    if get_set_element_string.is_none() {
        missing.push_str(" Bind_RsScript.GetSetElementString");
    }
    if get_set_element_object.is_none() {
        missing.push_str(" Bind_RsScript.GetSetElementObject");
    }
    if clear_map.is_none() {
        missing.push_str(" Bind_RsScript.ClearMap");
    }
    if clear_set.is_none() {
        missing.push_str(" Bind_RsScript.ClearSet");
    }
    if add_map_value.is_none() {
        missing.push_str(" Bind_RsScript.AddMapValue");
    }
    if add_set_value.is_none() {
        missing.push_str(" Bind_RsScript.AddSetValue");
    }
    if get_struct_field_number.is_none() {
        missing.push_str(" Bind_RsScript.GetStructFieldNumber");
    }
    if set_struct_field_number.is_none() {
        missing.push_str(" Bind_RsScript.SetStructFieldNumber");
    }
    if get_struct_field_string.is_none() {
        missing.push_str(" Bind_RsScript.GetStructFieldString");
    }
    if set_struct_field_string.is_none() {
        missing.push_str(" Bind_RsScript.SetStructFieldString");
    }
    if get_struct_field_object.is_none() {
        missing.push_str(" Bind_RsScript.GetStructFieldObject");
    }
    if set_struct_field_object.is_none() {
        missing.push_str(" Bind_RsScript.SetStructFieldObject");
    }
    if get_path_container_length.is_none() {
        missing.push_str(" Bind_RsScript.GetPathContainerLength");
    }
    if resize_path_array.is_none() {
        missing.push_str(" Bind_RsScript.ResizePathArray");
    }
    if clear_path_container.is_none() {
        missing.push_str(" Bind_RsScript.ClearPathContainer");
    }
    if get_path_element_number.is_none() {
        missing.push_str(" Bind_RsScript.GetPathElementNumber");
    }
    if set_path_element_number.is_none() {
        missing.push_str(" Bind_RsScript.SetPathElementNumber");
    }
    if get_path_element_string.is_none() {
        missing.push_str(" Bind_RsScript.GetPathElementString");
    }
    if set_path_element_string.is_none() {
        missing.push_str(" Bind_RsScript.SetPathElementString");
    }
    if get_path_element_object.is_none() {
        missing.push_str(" Bind_RsScript.GetPathElementObject");
    }
    if set_path_element_object.is_none() {
        missing.push_str(" Bind_RsScript.SetPathElementObject");
    }
    if add_path_map_value.is_none() {
        missing.push_str(" Bind_RsScript.AddPathMapValue");
    }
    if add_path_map_container.is_none() {
        missing.push_str(" Bind_RsScript.AddPathMapContainer");
    }
    if add_path_set_value.is_none() {
        missing.push_str(" Bind_RsScript.AddPathSetValue");
    }
    if call_interface_function.is_none() {
        missing.push_str(" Bind_RsScript.CallInterfaceFunction");
    }

    if !missing.is_empty() {
        host.log(
            sys::LOG_ERROR,
            &format!("reflection bindings unavailable; engine calls disabled:{missing}"),
        );
        return None;
    }

    Some(ReflectionBinds {
        find_class: find_class.expect("checked above"),
        find_function: find_function.expect("checked above"),
        get_parms_size: get_parms_size.expect("checked above"),
        get_property_offset: get_property_offset.expect("checked above"),
        initialize_params: initialize_params.expect("checked above"),
        destroy_params: destroy_params.expect("checked above"),
        invoke_function: invoke_function.expect("checked above"),
        invoke_static_function: invoke_static_function.expect("checked above"),
        get_class_default_object: get_class_default_object.expect("checked above"),
        get_script_struct_size: get_script_struct_size.expect("checked above"),
        set_string_param: set_string_param.expect("checked above"),
        set_utf8_string_param: set_utf8_string_param.expect("checked above"),
        copy_utf8_string_param: copy_utf8_string_param.expect("checked above"),
        copy_string_param: copy_string_param.expect("checked above"),
        set_name_param: set_name_param.expect("checked above"),
        copy_name_param: copy_name_param.expect("checked above"),
        set_text_param: set_text_param.expect("checked above"),
        copy_text_param: copy_text_param.expect("checked above"),
        set_soft_path_param: set_soft_path_param.expect("checked above"),
        copy_soft_path_param: copy_soft_path_param.expect("checked above"),
        is_valid_object: is_valid_object.expect("checked above"),
        get_object_pointer: get_object_pointer.expect("checked above"),
        get_object_class: get_object_class.expect("checked above"),
        get_object_id: get_object_id.expect("checked above"),
        get_object_outer: get_object_outer.expect("checked above"),
        get_object_world: get_object_world.expect("checked above"),
        copy_object_name: copy_object_name.expect("checked above"),
        copy_object_path_name: copy_object_path_name.expect("checked above"),
        copy_object_display_name: copy_object_display_name.expect("checked above"),
        is_class_child_of: is_class_child_of.expect("checked above"),
        is_object_a: is_object_a.expect("checked above"),
        new_object: new_object.expect("checked above"),
        duplicate_object: duplicate_object.expect("checked above"),
        load_object: load_object.expect("checked above"),
        load_class: load_class.expect("checked above"),
        resolve_soft_object: resolve_soft_object.expect("checked above"),
        resolve_soft_class: resolve_soft_class.expect("checked above"),
        spawn_actor: spawn_actor.expect("checked above"),
        create_widget: create_widget.expect("checked above"),
        destroy_object: destroy_object.expect("checked above"),
        is_game_thread: is_game_thread.expect("checked above"),
        are_names_equal: are_names_equal.expect("checked above"),
        compare_names: compare_names.expect("checked above"),
        sanitize_name: sanitize_name.expect("checked above"),
        set_timer: set_timer.expect("checked above"),
        clear_timer: clear_timer.expect("checked above"),
        request_async_load: request_async_load.expect("checked above"),
        cancel_async_load: cancel_async_load.expect("checked above"),
        schedule_game_thread: schedule_game_thread.expect("checked above"),
        schedule_background: schedule_background.expect("checked above"),
        register_script_class: register_script_class.expect("checked above"),
        register_script_enum: register_script_enum.expect("checked above"),
        register_script_struct: register_script_struct.expect("checked above"),
        register_script_interface: register_script_interface.expect("checked above"),
        register_script_delegate: register_script_delegate.expect("checked above"),
        register_script_delegate_impl: register_script_delegate_impl.expect("checked above"),
        find_delegate: find_delegate.expect("checked above"),
        add_delegate: add_delegate.expect("checked above"),
        remove_delegate: remove_delegate.expect("checked above"),
        contains_delegate: contains_delegate.expect("checked above"),
        get_param_offset_by_index: get_param_offset_by_index.expect("checked above"),
        is_param_array_optional_set: is_param_array_optional_set.expect("checked above"),
        clear_param_array_optional: clear_param_array_optional.expect("checked above"),
        is_param_map_value_optional_set: is_param_map_value_optional_set.expect("checked above"),
        clear_param_map_value_optional: clear_param_map_value_optional.expect("checked above"),
        is_param_set_element_optional_set: is_param_set_element_optional_set
            .expect("checked above"),
        clear_param_set_element_optional: clear_param_set_element_optional.expect("checked above"),
        is_param_optional_set: is_param_optional_set.expect("checked above"),
        clear_param_optional: clear_param_optional.expect("checked above"),
        get_param_optional_number: get_param_optional_number.expect("checked above"),
        set_param_optional_number: set_param_optional_number.expect("checked above"),
        get_param_optional_string: get_param_optional_string.expect("checked above"),
        set_param_optional_string: set_param_optional_string.expect("checked above"),
        get_param_optional_object: get_param_optional_object.expect("checked above"),
        set_param_optional_object: set_param_optional_object.expect("checked above"),
        clear_return_optional: clear_return_optional.expect("checked above"),
        set_return_optional_number: set_return_optional_number.expect("checked above"),
        set_return_optional_string: set_return_optional_string.expect("checked above"),
        set_return_optional_object: set_return_optional_object.expect("checked above"),
        get_return_array_length: get_return_array_length.expect("checked above"),
        get_return_array_number: get_return_array_number.expect("checked above"),
        get_return_array_string: get_return_array_string.expect("checked above"),
        get_return_array_object: get_return_array_object.expect("checked above"),
        get_return_map_length: get_return_map_length.expect("checked above"),
        get_return_map_number: get_return_map_number.expect("checked above"),
        get_return_map_string: get_return_map_string.expect("checked above"),
        get_return_map_object: get_return_map_object.expect("checked above"),
        get_return_set_length: get_return_set_length.expect("checked above"),
        get_return_set_element_number: get_return_set_element_number.expect("checked above"),
        get_return_set_element_string: get_return_set_element_string.expect("checked above"),
        get_return_set_element_object: get_return_set_element_object.expect("checked above"),
        get_param_array_length: get_param_array_length.expect("checked above"),
        resize_param_array: resize_param_array.expect("checked above"),
        get_param_array_number: get_param_array_number.expect("checked above"),
        set_param_array_number: set_param_array_number.expect("checked above"),
        get_param_array_string: get_param_array_string.expect("checked above"),
        set_param_array_string: set_param_array_string.expect("checked above"),
        get_param_array_object: get_param_array_object.expect("checked above"),
        set_param_array_object: set_param_array_object.expect("checked above"),
        get_param_map_length: get_param_map_length.expect("checked above"),
        get_param_map_key_number: get_param_map_key_number.expect("checked above"),
        get_param_map_value_number: get_param_map_value_number.expect("checked above"),
        get_param_map_key_string: get_param_map_key_string.expect("checked above"),
        get_param_map_value_string: get_param_map_value_string.expect("checked above"),
        get_param_map_key_object: get_param_map_key_object.expect("checked above"),
        get_param_map_value_object: get_param_map_value_object.expect("checked above"),
        get_param_set_length: get_param_set_length.expect("checked above"),
        get_param_set_element_number: get_param_set_element_number.expect("checked above"),
        get_param_set_element_string: get_param_set_element_string.expect("checked above"),
        get_param_set_element_object: get_param_set_element_object.expect("checked above"),
        clear_param_map: clear_param_map.expect("checked above"),
        clear_param_set: clear_param_set.expect("checked above"),
        add_param_map_value: add_param_map_value.expect("checked above"),
        add_param_set_value: add_param_set_value.expect("checked above"),
        broadcast_delegate: broadcast_delegate.expect("checked above"),
        get_property_number: get_property_number.expect("checked above"),
        set_property_number: set_property_number.expect("checked above"),
        get_property_string: get_property_string.expect("checked above"),
        set_property_string: set_property_string.expect("checked above"),
        get_property_object: get_property_object.expect("checked above"),
        set_property_object: set_property_object.expect("checked above"),
        is_property_optional_set: is_property_optional_set.expect("checked above"),
        clear_property_optional: clear_property_optional.expect("checked above"),
        is_path_optional_set: is_path_optional_set.expect("checked above"),
        clear_path_optional: clear_path_optional.expect("checked above"),
        invoke_parent: invoke_parent.expect("checked above"),
        get_array_length: get_array_length.expect("checked above"),
        get_array_raw_data: get_array_raw_data.expect("checked above"),
        resize_array: resize_array.expect("checked above"),
        get_array_number: get_array_number.expect("checked above"),
        set_array_number: set_array_number.expect("checked above"),
        get_array_string: get_array_string.expect("checked above"),
        set_array_string: set_array_string.expect("checked above"),
        get_array_object: get_array_object.expect("checked above"),
        set_array_object: set_array_object.expect("checked above"),
        get_map_length: get_map_length.expect("checked above"),
        get_map_key_number: get_map_key_number.expect("checked above"),
        get_map_value_number: get_map_value_number.expect("checked above"),
        get_map_key_string: get_map_key_string.expect("checked above"),
        get_map_value_string: get_map_value_string.expect("checked above"),
        get_map_key_object: get_map_key_object.expect("checked above"),
        get_map_value_object: get_map_value_object.expect("checked above"),
        get_set_length: get_set_length.expect("checked above"),
        get_set_element_number: get_set_element_number.expect("checked above"),
        get_set_element_string: get_set_element_string.expect("checked above"),
        get_set_element_object: get_set_element_object.expect("checked above"),
        clear_map: clear_map.expect("checked above"),
        clear_set: clear_set.expect("checked above"),
        add_map_value: add_map_value.expect("checked above"),
        add_set_value: add_set_value.expect("checked above"),
        get_struct_field_number: get_struct_field_number.expect("checked above"),
        set_struct_field_number: set_struct_field_number.expect("checked above"),
        get_struct_field_string: get_struct_field_string.expect("checked above"),
        set_struct_field_string: set_struct_field_string.expect("checked above"),
        get_struct_field_object: get_struct_field_object.expect("checked above"),
        set_struct_field_object: set_struct_field_object.expect("checked above"),
        get_path_container_length: get_path_container_length.expect("checked above"),
        resize_path_array: resize_path_array.expect("checked above"),
        clear_path_container: clear_path_container.expect("checked above"),
        get_path_element_number: get_path_element_number.expect("checked above"),
        set_path_element_number: set_path_element_number.expect("checked above"),
        get_path_element_string: get_path_element_string.expect("checked above"),
        set_path_element_string: set_path_element_string.expect("checked above"),
        get_path_element_object: get_path_element_object.expect("checked above"),
        set_path_element_object: set_path_element_object.expect("checked above"),
        add_path_map_value: add_path_map_value.expect("checked above"),
        add_path_map_container: add_path_map_container.expect("checked above"),
        add_path_set_value: add_path_set_value.expect("checked above"),
        call_interface_function: call_interface_function.expect("checked above"),
    })
}

/// 解析所有必需绑定；记录缺失集合并快速失败。
pub(crate) fn resolve(host: &Host) -> Result<(), ()> {
    let mut missing = String::new();

    let reference_pool_add_strong = resolve_binding::<unsafe extern "C" fn(u64) -> bool>(
        host,
        "Bind_FReferencePool",
        "AddStrong",
        ADD_STRONG_SIZE,
    );
    let reference_pool_release_strong = resolve_binding::<unsafe extern "C" fn(u64) -> bool>(
        host,
        "Bind_FReferencePool",
        "ReleaseStrong",
        RELEASE_STRONG_SIZE,
    );
    let reference_pool_is_object_alive = resolve_binding::<unsafe extern "C" fn(u64) -> bool>(
        host,
        "Bind_FReferencePool",
        "IsObjectAlive",
        IS_OBJECT_ALIVE_SIZE,
    );
    let instance_table_register_deletion_callback =
        resolve_binding::<unsafe extern "C" fn(*mut c_void)>(
            host,
            "Bind_RsInstanceTable",
            "RegisterDeletionCallback",
            REGISTER_DELETION_CALLBACK_SIZE,
        );
    let instance_table_unregister_deletion_callback =
        resolve_binding::<unsafe extern "C" fn(*mut c_void)>(
            host,
            "Bind_RsInstanceTable",
            "UnregisterDeletionCallback",
            REGISTER_DELETION_CALLBACK_SIZE,
        );
    let instance_table_attach = resolve_binding::<unsafe extern "C" fn(u64, *mut c_void) -> bool>(
        host,
        "Bind_RsInstanceTable",
        "Attach",
        ATTACH_SIZE,
    );
    let instance_table_detach = resolve_binding::<unsafe extern "C" fn(u64) -> *mut c_void>(
        host,
        "Bind_RsInstanceTable",
        "Detach",
        DETACH_SIZE,
    );
    let instance_table_find = resolve_binding::<unsafe extern "C" fn(u64) -> *mut c_void>(
        host,
        "Bind_RsInstanceTable",
        "Find",
        FIND_SIZE,
    );
    let test_destroy_object = resolve_binding::<unsafe extern "C" fn(u64) -> bool>(
        host,
        "Bind_RurealTest",
        "DestroyObject",
        DESTROY_OBJECT_SIZE,
    );
    let test_fname_round_trip = resolve_binding::<
        unsafe extern "C" fn(*const c_char, *mut c_char, i32) -> i32,
    >(host, "Bind_RurealTest", "RoundTripFName", ROUND_TRIP_SIZE);
    let test_string_round_trip = resolve_binding::<
        unsafe extern "C" fn(*const c_char, *mut c_char, i32) -> i32,
    >(host, "Bind_RurealTest", "RoundTripString", ROUND_TRIP_SIZE);

    if reference_pool_add_strong.is_none() {
        missing.push_str(" Bind_FReferencePool.AddStrong");
    }
    if reference_pool_release_strong.is_none() {
        missing.push_str(" Bind_FReferencePool.ReleaseStrong");
    }
    if reference_pool_is_object_alive.is_none() {
        missing.push_str(" Bind_FReferencePool.IsObjectAlive");
    }
    if instance_table_register_deletion_callback.is_none() {
        missing.push_str(" Bind_RsInstanceTable.RegisterDeletionCallback");
    }
    if instance_table_unregister_deletion_callback.is_none() {
        missing.push_str(" Bind_RsInstanceTable.UnregisterDeletionCallback");
    }
    if instance_table_attach.is_none() {
        missing.push_str(" Bind_RsInstanceTable.Attach");
    }
    if instance_table_detach.is_none() {
        missing.push_str(" Bind_RsInstanceTable.Detach");
    }
    if instance_table_find.is_none() {
        missing.push_str(" Bind_RsInstanceTable.Find");
    }
    if test_destroy_object.is_none() {
        missing.push_str(" Bind_RurealTest.DestroyObject");
    }
    if test_fname_round_trip.is_none() {
        missing.push_str(" Bind_RurealTest.RoundTripFName");
    }
    if test_string_round_trip.is_none() {
        missing.push_str(" Bind_RurealTest.RoundTripString");
    }

    if !missing.is_empty() {
        host.log(sys::LOG_ERROR, &format!("missing or ABI-mismatched bindings:{missing}"));
        return Err(());
    }

    let binds = Binds {
        reference_pool_add_strong: reference_pool_add_strong.expect("checked above"),
        reference_pool_release_strong: reference_pool_release_strong.expect("checked above"),
        reference_pool_is_object_alive: reference_pool_is_object_alive.expect("checked above"),
        instance_table_register_deletion_callback: instance_table_register_deletion_callback
            .expect("checked above"),
        instance_table_unregister_deletion_callback: instance_table_unregister_deletion_callback
            .expect("checked above"),
        instance_table_attach: instance_table_attach.expect("checked above"),
        instance_table_detach: instance_table_detach.expect("checked above"),
        instance_table_find: instance_table_find.expect("checked above"),
        test_destroy_object: test_destroy_object.expect("checked above"),
        test_fname_round_trip: test_fname_round_trip.expect("checked above"),
        test_string_round_trip: test_string_round_trip.expect("checked above"),
    };

    BINDS.set(binds).map_err(|_| ())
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

    // SAFETY: 宿主注册表只返回以匹配参数大小注册的指针；此处函数指针与
    // 数据指针大小相同。
    Some(unsafe { core::mem::transmute_copy::<*const c_void, T>(&pointer) })
}

/// 按名称解析一个可选的宿主绑定；未完成入口握手时返回 `None`。
pub(crate) fn resolve_optional<T: Copy>(
    binder: &str,
    function: &str,
    param_size: i32,
) -> Option<T> {
    crate::state().and_then(|state| resolve_binding(&state.host, binder, function, param_size))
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

    let value = resolve_optional::<unsafe extern "C" fn() -> u64>(
        "Bind_RurealHost",
        "GetCapabilities",
        0,
    )
    .map(|get| unsafe { get() })
    .unwrap_or(0);
    let _ = CAPABILITIES.set(value);
    value
}

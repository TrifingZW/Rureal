//! 引擎扩展绑定：资产、数据表、子系统、输入、GameplayTags 与动态结构体。
//!
//! 这些绑定是可选的：宿主未注册对应 binder 时，API 返回 `None` 或空集合，
//! 模块加载与脚本类型注册不受影响。

use core::ffi::{c_char, c_void};
use std::ffi::CString;
use std::mem::MaybeUninit;
use std::sync::OnceLock;

use crate::binding::binds;
use crate::script::instanced_struct::FInstancedStruct;
use crate::script::matrix::FMatrix;
use crate::script::primary_asset::FPrimaryAssetId;
use crate::script::soft_object_path::FSoftObjectPath;
use crate::script::structure::{ScriptStructBlittable, ScriptStructInfo};
use crate::{ObjectPtr, UObj};

macro_rules! lazy_bind {
    ($name:ident, $ty:ty, $binder:literal, $function:literal, $size:expr) => {
        fn $name() -> Option<$ty> {
            static BIND: OnceLock<Option<$ty>> = OnceLock::new();
            *BIND.get_or_init(|| binds::resolve_optional($binder, $function, $size))
        }
    };
}

lazy_bind!(
    instanced_struct_get_size,
    unsafe extern "C" fn(u64, *const c_char) -> i32,
    "Bind_URurealInstancedStruct",
    "GetSize",
    16
);
lazy_bind!(
    instanced_struct_get_path,
    unsafe extern "C" fn(u64, *const c_char, *mut c_char, i32) -> i32,
    "Bind_URurealInstancedStruct",
    "GetStructPath",
    28
);
lazy_bind!(
    instanced_struct_read_bytes,
    unsafe extern "C" fn(u64, *const c_char, *mut u8, i32) -> i32,
    "Bind_URurealInstancedStruct",
    "ReadBytes",
    28
);
lazy_bind!(
    instanced_struct_write_bytes,
    unsafe extern "C" fn(u64, *const c_char, *const c_char, *const u8, i32) -> bool,
    "Bind_URurealInstancedStruct",
    "WriteBytes",
    36
);
lazy_bind!(
    asset_manager_get,
    unsafe extern "C" fn() -> *mut c_void,
    "Bind_URurealAssetManager",
    "GetAssetManager",
    0
);
lazy_bind!(
    asset_manager_id_list,
    unsafe extern "C" fn(*const c_char, *mut c_char, i32) -> i32,
    "Bind_URurealAssetManager",
    "GetPrimaryAssetIdList",
    20
);
lazy_bind!(
    asset_manager_path,
    unsafe extern "C" fn(*const c_char, *const c_char, *mut c_char, i32) -> i32,
    "Bind_URurealAssetManager",
    "GetPrimaryAssetPath",
    28
);
lazy_bind!(
    asset_manager_has_asset,
    unsafe extern "C" fn(*const c_char, *const c_char) -> bool,
    "Bind_URurealAssetManager",
    "DoesPrimaryAssetExist",
    16
);
lazy_bind!(
    data_table_row_names,
    unsafe extern "C" fn(u64, *mut c_char, i32) -> i32,
    "Bind_URurealDataTable",
    "GetRowNames",
    20
);
lazy_bind!(
    data_table_copy_row,
    unsafe extern "C" fn(u64, *const c_char, *mut c_void, i32) -> i32,
    "Bind_URurealDataTable",
    "CopyRow",
    24
);
lazy_bind!(
    data_table_has_row,
    unsafe extern "C" fn(u64, *const c_char) -> bool,
    "Bind_URurealDataTable",
    "DoesRowExist",
    16
);
lazy_bind!(
    data_table_row_struct_path,
    unsafe extern "C" fn(u64, *mut c_char, i32) -> i32,
    "Bind_URurealDataTable",
    "GetRowStructPath",
    20
);
lazy_bind!(
    subsystem_engine,
    unsafe extern "C" fn(*const c_char) -> *mut c_void,
    "Bind_URurealSubsystem",
    "GetEngineSubsystem",
    8
);
lazy_bind!(
    subsystem_game_instance,
    unsafe extern "C" fn(u64, *const c_char) -> *mut c_void,
    "Bind_URurealSubsystem",
    "GetGameInstanceSubsystem",
    16
);
lazy_bind!(
    subsystem_local_player,
    unsafe extern "C" fn(u64, *const c_char) -> *mut c_void,
    "Bind_URurealSubsystem",
    "GetLocalPlayerSubsystem",
    16
);
lazy_bind!(
    subsystem_world,
    unsafe extern "C" fn(u64, *const c_char) -> *mut c_void,
    "Bind_URurealSubsystem",
    "GetWorldSubsystem",
    16
);
lazy_bind!(
    input_bind_action,
    unsafe extern "C" fn(u64, *const c_char, i32, u64, *const c_char, bool, bool) -> bool,
    "Bind_URurealInput",
    "BindAction",
    38
);
lazy_bind!(
    input_bind_axis,
    unsafe extern "C" fn(u64, *const c_char, u64, *const c_char, bool, bool) -> bool,
    "Bind_URurealInput",
    "BindAxis",
    34
);
lazy_bind!(
    input_bind_enhanced_action,
    unsafe extern "C" fn(u64, *const c_char, i32, u64, *const c_char, *mut u32) -> bool,
    "Bind_URurealInput",
    "BindEnhancedAction",
    44
);
lazy_bind!(
    input_remove_enhanced_binding,
    unsafe extern "C" fn(u64, u32) -> bool,
    "Bind_URurealInput",
    "RemoveEnhancedBinding",
    12
);
lazy_bind!(
    gameplay_tag_add,
    unsafe extern "C" fn(*const c_char, *const c_char, *mut c_char, i32) -> i32,
    "Bind_URurealGameplayTags",
    "AddTag",
    28
);
lazy_bind!(
    gameplay_tag_is_valid,
    unsafe extern "C" fn(*const c_char) -> bool,
    "Bind_URurealGameplayTags",
    "IsTagValid",
    8
);
lazy_bind!(
    string_table_get_registered,
    unsafe extern "C" fn(*mut c_char, i32) -> i32,
    "Bind_URurealStringTable",
    "GetRegisteredTables",
    12
);
lazy_bind!(
    string_table_get_keys,
    unsafe extern "C" fn(*const c_char, *mut c_char, i32) -> i32,
    "Bind_URurealStringTable",
    "GetKeys",
    20
);
lazy_bind!(
    string_table_get_namespace,
    unsafe extern "C" fn(*const c_char, *mut c_char, i32) -> i32,
    "Bind_URurealStringTable",
    "GetNamespace",
    20
);
lazy_bind!(
    string_table_get_entry,
    unsafe extern "C" fn(*const c_char, *const c_char, *mut c_char, i32) -> i32,
    "Bind_URurealStringTable",
    "GetEntry",
    28
);
lazy_bind!(
    string_table_is_registered,
    unsafe extern "C" fn(*const c_char) -> bool,
    "Bind_URurealStringTable",
    "IsRegisteredTable",
    8
);
lazy_bind!(
    string_table_is_registered_entry,
    unsafe extern "C" fn(*const c_char, *const c_char) -> bool,
    "Bind_URurealStringTable",
    "IsRegisteredEntry",
    16
);
lazy_bind!(
    matrix_from_rotator_fn,
    unsafe extern "C" fn(f64, f64, f64, *mut c_void),
    "Bind_URurealCoreUObject",
    "MatrixFromRotator",
    32
);
lazy_bind!(
    core_resolve_soft_object_path,
    unsafe extern "C" fn(*const c_char, *mut u64) -> bool,
    "Bind_URurealCoreUObject",
    "ResolveSoftObjectPath",
    16
);

fn read_text(mut read: impl FnMut(*mut c_char, i32) -> i32) -> Option<String> {
    let needed = read(core::ptr::null_mut(), 0);
    if needed < 0 {
        return None;
    }

    let mut buffer = vec![0u8; needed as usize + 1];
    let written = read(buffer.as_mut_ptr().cast::<c_char>(), buffer.len() as i32);
    if written < 0 {
        return None;
    }

    buffer.truncate(written as usize);
    String::from_utf8(buffer).ok()
}

fn split_lines(text: &str) -> impl Iterator<Item = &str> {
    text.lines().map(str::trim).filter(|line| !line.is_empty())
}

/// 读取实例化结构体属性；宿主未注册绑定或结构体不是逐字节兼容时返回 `None`。
pub(crate) fn read_instanced_struct(
    object_id: u64,
    property_name: &str,
) -> Option<FInstancedStruct> {
    let property = CString::new(property_name).ok()?;
    let get_size = instanced_struct_get_size()?;
    let get_path = instanced_struct_get_path()?;
    let read_bytes = instanced_struct_read_bytes()?;

    // SAFETY: 属性名以 NUL 结尾；宿主负责解析对象与属性。
    let size = unsafe { get_size(object_id, property.as_ptr()) };
    if size <= 0 {
        return None;
    }

    let path = read_text(|out, capacity| {
        // SAFETY: 输出缓冲区容量由调用方声明。
        unsafe { get_path(object_id, property.as_ptr(), out, capacity) }
    })?;
    if path.is_empty() {
        return None;
    }

    let mut bytes = vec![0u8; size as usize];
    // SAFETY: 缓冲区至少可容纳 `size` 字节。
    let written =
        unsafe { read_bytes(object_id, property.as_ptr(), bytes.as_mut_ptr(), bytes.len() as i32) };
    if written != size {
        return None;
    }

    Some(FInstancedStruct::from_bytes(path, bytes))
}

/// 写入实例化结构体属性；结构体路径不可解析或大小不匹配时返回 `false`。
pub(crate) fn write_instanced_struct(
    object_id: u64,
    property_name: &str,
    struct_path: &str,
    bytes: &[u8],
) -> bool {
    let Some(write_bytes) = instanced_struct_write_bytes() else {
        return false;
    };
    let (Ok(property), Ok(struct_path)) = (CString::new(property_name), CString::new(struct_path))
    else {
        return false;
    };
    let Ok(length) = i32::try_from(bytes.len()) else {
        return false;
    };

    // SAFETY: 所有指针在调用期间有效，宿主会校验结构体路径与长度。
    unsafe {
        write_bytes(object_id, property.as_ptr(), struct_path.as_ptr(), bytes.as_ptr(), length)
    }
}

/// 资产管理器查询。
pub struct AssetManager;

impl AssetManager {
    /// 初始化完成的资产管理器。
    pub fn get() -> Option<ObjectPtr> {
        let raw = unsafe { (asset_manager_get()?)() };
        (!raw.is_null()).then(|| ObjectPtr::from_raw(raw))
    }

    /// 某个主资产类型下的全部主资产标识。
    pub fn primary_asset_ids(type_name: &str) -> Vec<FPrimaryAssetId> {
        let Some(list) = asset_manager_id_list() else {
            return Vec::new();
        };
        let Ok(type_name) = CString::new(type_name) else {
            return Vec::new();
        };

        read_text(|out, capacity| {
            // SAFETY: 输出缓冲区容量由调用方声明。
            unsafe { list(type_name.as_ptr(), out, capacity) }
        })
        .map(|text| split_lines(&text).filter_map(FPrimaryAssetId::parse).collect())
        .unwrap_or_default()
    }

    /// 主资产对应的软引用路径。
    pub fn primary_asset_path(id: &FPrimaryAssetId) -> Option<FSoftObjectPath> {
        let path = asset_manager_path()?;
        let (Ok(type_name), Ok(asset_name)) = (
            CString::new(id.primary_asset_type().as_str()),
            CString::new(id.primary_asset_name().as_str()),
        ) else {
            return None;
        };

        read_text(|out, capacity| {
            // SAFETY: 两个名称均以 NUL 结尾。
            unsafe { path(type_name.as_ptr(), asset_name.as_ptr(), out, capacity) }
        })
        .and_then(|text| FSoftObjectPath::parse(&text))
        .filter(FSoftObjectPath::is_valid)
    }

    /// 主资产是否存在。
    pub fn does_primary_asset_exist(id: &FPrimaryAssetId) -> bool {
        let Some(has_asset) = asset_manager_has_asset() else {
            return false;
        };
        let (Ok(type_name), Ok(asset_name)) = (
            CString::new(id.primary_asset_type().as_str()),
            CString::new(id.primary_asset_name().as_str()),
        ) else {
            return false;
        };

        // SAFETY: 两个名称均以 NUL 结尾且在调用期间有效。
        unsafe { has_asset(type_name.as_ptr(), asset_name.as_ptr()) }
    }

    /// 同步加载主资产。
    pub fn load_primary_asset(id: &FPrimaryAssetId) -> Option<ObjectPtr> {
        Self::primary_asset_path(id)?.resolve_object()
    }

    /// 异步加载主资产。
    pub fn load_primary_asset_async<T: ?Sized>(
        id: FPrimaryAssetId,
    ) -> crate::runtime::async_load::AsyncPrimaryAsset<T> {
        crate::runtime::async_load::load_primary_asset(id)
    }
}

/// 数据表行访问。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DataTable {
    object: ObjectPtr,
}

impl DataTable {
    /// 包装已有的数据表对象。
    pub const fn from_object(object: ObjectPtr) -> Self {
        Self {
            object,
        }
    }

    /// 按资产路径加载数据表。
    pub fn load(path: &str) -> Option<Self> {
        ObjectPtr::load(path).map(Self::from_object)
    }

    /// 底层对象。
    pub const fn object(&self) -> ObjectPtr {
        self.object
    }

    /// 行名称。
    pub fn row_names(&self) -> Vec<String> {
        let Some(get_names) = data_table_row_names() else {
            return Vec::new();
        };
        let id = self.object.id();

        read_text(|out, capacity| {
            // SAFETY: 对象 id 由调用方持有，输出缓冲区容量已声明。
            unsafe { get_names(id, out, capacity) }
        })
        .map(|text| split_lines(&text).map(str::to_string).collect())
        .unwrap_or_default()
    }

    /// 是否存在某一行。
    pub fn has_row(&self, row_name: &str) -> bool {
        let Some(has_row) = data_table_has_row() else {
            return false;
        };
        let Ok(row_name) = CString::new(row_name) else {
            return false;
        };

        // SAFETY: 行名以 NUL 结尾且在调用期间有效。
        unsafe { has_row(self.object.id(), row_name.as_ptr()) }
    }

    /// 以逐字节兼容的 Rust 类型读取一行。
    ///
    /// 行结构体必须声明为 `#[ustruct]` 并实现 `ScriptStructBlittable`；
    /// 含引用字段的行会被拒绝。
    pub fn row<T: ScriptStructInfo + ScriptStructBlittable>(&self, row_name: &str) -> Option<T> {
        let copy = data_table_copy_row()?;
        let row_name = CString::new(row_name).ok()?;
        let mut buffer = vec![0u8; core::mem::size_of::<T>()];

        // SAFETY: 行名以 NUL 结尾；缓冲区容量与目标类型大小一致。
        let size = unsafe {
            copy(
                self.object.id(),
                row_name.as_ptr(),
                buffer.as_mut_ptr() as *mut c_void,
                buffer.len() as i32,
            )
        };

        if size as usize != core::mem::size_of::<T>() {
            return None;
        }

        // SAFETY: 宿主仅复制了 `size` 字节，且已校验与 `T` 大小一致。
        Some(unsafe { core::ptr::read_unaligned(buffer.as_ptr().cast::<T>()) })
    }

    /// 行结构体路径。
    pub fn row_struct_path(&self) -> Option<String> {
        let get_path = data_table_row_struct_path()?;
        let id = self.object.id();

        read_text(|out, capacity| {
            // SAFETY: 与 `row_names` 相同。
            unsafe { get_path(id, out, capacity) }
        })
        .filter(|path| !path.is_empty())
    }
}

fn subsystem_object(read: impl FnOnce() -> *mut c_void) -> Option<UObj<()>> {
    let raw = read();
    if raw.is_null() {
        return None;
    }

    let id = ObjectPtr::from_raw(raw).id();
    (id != 0).then(|| UObj::from_id(id))
}

/// 获取引擎子系统。
pub fn engine_subsystem<T: ?Sized>(class_path: &str) -> Option<UObj<T>> {
    let get = subsystem_engine()?;
    let class_path = CString::new(class_path).ok()?;

    // SAFETY: 类路径以 NUL 结尾且在调用期间有效。
    let raw = unsafe { get(class_path.as_ptr()) };
    if raw.is_null() {
        return None;
    }

    let id = ObjectPtr::from_raw(raw).id();
    (id != 0).then(|| UObj::from_id(id))
}

/// 获取 GameInstance 子系统。
pub fn game_instance_subsystem<T: ?Sized>(
    world_context: ObjectPtr,
    class_path: &str,
) -> Option<UObj<T>> {
    let get = subsystem_game_instance()?;
    let class_path = CString::new(class_path).ok()?;

    subsystem_object(|| {
        // SAFETY: 两个参数在调用期间有效。
        unsafe { get(world_context.id(), class_path.as_ptr()) }
    })
    .map(|object| UObj::from_id(object.id()))
}

/// 获取本地玩家子系统。
pub fn local_player_subsystem<T: ?Sized>(
    player_context: ObjectPtr,
    class_path: &str,
) -> Option<UObj<T>> {
    let get = subsystem_local_player()?;
    let class_path = CString::new(class_path).ok()?;

    subsystem_object(|| {
        // SAFETY: 两个参数在调用期间有效。
        unsafe { get(player_context.id(), class_path.as_ptr()) }
    })
    .map(|object| UObj::from_id(object.id()))
}

/// 获取世界子系统。
pub fn world_subsystem<T: ?Sized>(world_context: ObjectPtr, class_path: &str) -> Option<UObj<T>> {
    let get = subsystem_world()?;
    let class_path = CString::new(class_path).ok()?;

    subsystem_object(|| {
        // SAFETY: 两个参数在调用期间有效。
        unsafe { get(world_context.id(), class_path.as_ptr()) }
    })
    .map(|object| UObj::from_id(object.id()))
}

/// 字符串表查询。
pub struct StringTable;

impl StringTable {
    /// 已注册的字符串表 id。
    pub fn registered_tables() -> Vec<String> {
        let Some(get_tables) = string_table_get_registered() else {
            return Vec::new();
        };

        read_text(|out, capacity| {
            // SAFETY: 输出缓冲区容量由调用方声明。
            unsafe { get_tables(out, capacity) }
        })
        .map(|text| split_lines(&text).map(str::to_string).collect())
        .unwrap_or_default()
    }

    /// 字符串表中的键。
    pub fn keys(table_id: &str) -> Vec<String> {
        let Some(get_keys) = string_table_get_keys() else {
            return Vec::new();
        };
        let Ok(table_id) = CString::new(table_id) else {
            return Vec::new();
        };

        read_text(|out, capacity| {
            // SAFETY: 表 id 以 NUL 结尾且在调用期间有效。
            unsafe { get_keys(table_id.as_ptr(), out, capacity) }
        })
        .map(|text| split_lines(&text).map(str::to_string).collect())
        .unwrap_or_default()
    }

    /// 字符串表的命名空间。
    pub fn namespace(table_id: &str) -> Option<String> {
        let get_namespace = string_table_get_namespace()?;
        let table_id = CString::new(table_id).ok()?;

        read_text(|out, capacity| {
            // SAFETY: 与 `keys` 相同。
            unsafe { get_namespace(table_id.as_ptr(), out, capacity) }
        })
    }

    /// 字符串表条目。
    pub fn entry(table_id: &str, key: &str) -> Option<String> {
        let get_entry = string_table_get_entry()?;
        let (Ok(table_id), Ok(key)) = (CString::new(table_id), CString::new(key)) else {
            return None;
        };

        read_text(|out, capacity| {
            // SAFETY: 两个名称均以 NUL 结尾。
            unsafe { get_entry(table_id.as_ptr(), key.as_ptr(), out, capacity) }
        })
    }

    /// 表是否已注册。
    pub fn is_registered(table_id: &str) -> bool {
        let Some(is_registered) = string_table_is_registered() else {
            return false;
        };
        let Ok(table_id) = CString::new(table_id) else {
            return false;
        };

        // SAFETY: 表 id 以 NUL 结尾且在调用期间有效。
        unsafe { is_registered(table_id.as_ptr()) }
    }

    /// 条目是否已注册。
    pub fn is_registered_entry(table_id: &str, key: &str) -> bool {
        let Some(is_registered) = string_table_is_registered_entry() else {
            return false;
        };
        let (Ok(table_id), Ok(key)) = (CString::new(table_id), CString::new(key)) else {
            return false;
        };

        // SAFETY: 两个名称均以 NUL 结尾。
        unsafe { is_registered(table_id.as_ptr(), key.as_ptr()) }
    }
}

/// 传统输入事件的类型。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(i32)]
pub enum EInputEvent {
    /// 按下。
    Pressed = 0,
    /// 释放。
    Released = 1,
    /// 重复触发。
    Repeat = 2,
    /// 双击。
    DoubleClick = 3,
    /// 轴事件。
    Axis = 4,
}

/// 增强输入触发阶段，与 `ETriggerEvent` 的位值一致。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum ETriggerEvent {
    /// 无触发状态变化。
    None = 0,
    /// 已触发。
    Triggered = 1 << 0,
    /// 开始评估。
    Started = 1 << 1,
    /// 持续评估中。
    Ongoing = 1 << 2,
    /// 已取消。
    Canceled = 1 << 3,
    /// 已完成。
    Completed = 1 << 4,
}

impl ETriggerEvent {
    /// 该触发器阶段是否包含另一个阶段。
    pub const fn contains(self, other: Self) -> bool {
        (self as u8 & other as u8) == other as u8
    }
}

/// 将传统动作绑定到目标对象上的脚本函数。
pub fn bind_input_action(
    component: ObjectPtr,
    action_name: &str,
    event: EInputEvent,
    target: ObjectPtr,
    function_name: &str,
    consume_input: bool,
    execute_when_paused: bool,
) -> bool {
    let Some(bind) = input_bind_action() else {
        return false;
    };
    let (Ok(action_name), Ok(function_name)) =
        (CString::new(action_name), CString::new(function_name))
    else {
        return false;
    };

    // SAFETY: 所有参数在调用期间有效。
    unsafe {
        bind(
            component.id(),
            action_name.as_ptr(),
            event as i32,
            target.id(),
            function_name.as_ptr(),
            consume_input,
            execute_when_paused,
        )
    }
}

/// 将传统轴绑定到目标对象上的脚本函数。
pub fn bind_input_axis(
    component: ObjectPtr,
    axis_name: &str,
    target: ObjectPtr,
    function_name: &str,
    consume_input: bool,
    execute_when_paused: bool,
) -> bool {
    let Some(bind) = input_bind_axis() else {
        return false;
    };
    let (Ok(axis_name), Ok(function_name)) = (CString::new(axis_name), CString::new(function_name))
    else {
        return false;
    };

    // SAFETY: 所有参数在调用期间有效。
    unsafe {
        bind(
            component.id(),
            axis_name.as_ptr(),
            target.id(),
            function_name.as_ptr(),
            consume_input,
            execute_when_paused,
        )
    }
}

/// 将增强输入动作绑定到目标对象上的脚本函数；返回可用于解绑的句柄。
pub fn bind_enhanced_action(
    component: ObjectPtr,
    action_path: &str,
    trigger_event: ETriggerEvent,
    target: ObjectPtr,
    function_name: &str,
) -> Option<u32> {
    let bind = input_bind_enhanced_action()?;
    let (Ok(action_path), Ok(function_name)) =
        (CString::new(action_path), CString::new(function_name))
    else {
        return None;
    };
    let mut handle = 0u32;

    // SAFETY: 所有参数在调用期间有效，句柄指向栈上的可写位置。
    let bound = unsafe {
        bind(
            component.id(),
            action_path.as_ptr(),
            trigger_event as i32,
            target.id(),
            function_name.as_ptr(),
            &mut handle,
        )
    };
    bound.then_some(handle)
}

/// 按句柄移除增强输入动作绑定。
pub fn remove_enhanced_binding(component: ObjectPtr, handle: u32) -> bool {
    let Some(remove) = input_remove_enhanced_binding() else {
        return false;
    };

    // SAFETY: 组件 id 由调用方持有，句柄来自 `bind_enhanced_action`。
    unsafe { remove(component.id(), handle) }
}

/// 注册一个运行时 GameplayTag；已存在时返回现有标签。
pub fn register_gameplay_tag(name: &str, comment: &str) -> Option<String> {
    let add = gameplay_tag_add()?;
    let (Ok(name), Ok(comment)) = (CString::new(name), CString::new(comment)) else {
        return None;
    };

    read_text(|out, capacity| {
        // SAFETY: 名称与注释均以 NUL 结尾。
        unsafe { add(name.as_ptr(), comment.as_ptr(), out, capacity) }
    })
    .filter(|tag| !tag.is_empty())
}

/// 判断 GameplayTag 是否已在标签管理器中注册。
pub fn is_gameplay_tag_valid(name: &str) -> bool {
    let Some(is_valid) = gameplay_tag_is_valid() else {
        return false;
    };
    let Ok(name) = CString::new(name) else {
        return false;
    };

    // SAFETY: 名称以 NUL 结尾且在调用期间有效。
    unsafe { is_valid(name.as_ptr()) }
}

/// 由欧拉旋转构造矩阵。
pub fn matrix_from_rotator(pitch: f64, yaw: f64, roll: f64) -> Option<FMatrix> {
    let from_rotator = matrix_from_rotator_fn()?;
    let mut matrix = MaybeUninit::<FMatrix>::uninit();

    // SAFETY: 宿主会把完整的 `FMatrix` 写入输出缓冲区。
    unsafe {
        from_rotator(pitch, yaw, roll, matrix.as_mut_ptr().cast::<c_void>());
        Some(matrix.assume_init())
    }
}

/// 同步解析软对象路径并返回对象句柄。
pub fn resolve_soft_object(path: &str) -> Option<ObjectPtr> {
    let resolve = core_resolve_soft_object_path()?;
    let path = CString::new(path).ok()?;
    let mut object_id = 0u64;

    // SAFETY: 路径以 NUL 结尾，输出位置可写。
    let resolved = unsafe { resolve(path.as_ptr(), &mut object_id) };
    resolved.then_some(object_id).filter(|id| *id != 0).map(ObjectPtr::from_id)
}

lazy_bind!(
    async_register_with_game_instance,
    unsafe extern "C" fn(u64, u64) -> bool,
    "Bind_URurealAsync",
    "RegisterWithGameInstance",
    16
);
lazy_bind!(
    async_set_ready_to_destroy,
    unsafe extern "C" fn(u64) -> bool,
    "Bind_URurealAsync",
    "SetReadyToDestroy",
    8
);
lazy_bind!(async_cancel, unsafe extern "C" fn(u64) -> bool, "Bind_URurealAsync", "Cancel", 8);
lazy_bind!(async_is_active, unsafe extern "C" fn(u64) -> bool, "Bind_URurealAsync", "IsActive", 8);

lazy_bind!(
    actor_add_replicated_subobject_binding,
    unsafe extern "C" fn(u64, u64, i32) -> bool,
    "Bind_URurealGameplay",
    "AddActorReplicatedSubObject",
    20
);
lazy_bind!(
    actor_remove_replicated_subobject_binding,
    unsafe extern "C" fn(u64, u64) -> bool,
    "Bind_URurealGameplay",
    "RemoveActorReplicatedSubObject",
    16
);
lazy_bind!(
    actor_is_replicated_subobject_binding,
    unsafe extern "C" fn(u64, u64) -> bool,
    "Bind_URurealGameplay",
    "IsActorReplicatedSubObjectRegistered",
    16
);
lazy_bind!(
    component_add_replicated_subobject_binding,
    unsafe extern "C" fn(u64, u64, i32) -> bool,
    "Bind_URurealGameplay",
    "AddComponentReplicatedSubObject",
    20
);
lazy_bind!(
    component_remove_replicated_subobject_binding,
    unsafe extern "C" fn(u64, u64) -> bool,
    "Bind_URurealGameplay",
    "RemoveComponentReplicatedSubObject",
    16
);
lazy_bind!(
    component_is_replicated_subobject_binding,
    unsafe extern "C" fn(u64, u64) -> bool,
    "Bind_URurealGameplay",
    "IsComponentReplicatedSubObjectRegistered",
    16
);
lazy_bind!(
    component_set_replicated_binding,
    unsafe extern "C" fn(u64, bool),
    "Bind_URurealGameplay",
    "SetComponentIsReplicated",
    9
);
lazy_bind!(
    component_get_replicated_binding,
    unsafe extern "C" fn(u64) -> bool,
    "Bind_URurealGameplay",
    "GetComponentIsReplicated",
    8
);
lazy_bind!(
    actor_set_replicates_binding,
    unsafe extern "C" fn(u64, bool),
    "Bind_URurealGameplay",
    "SetActorReplicates",
    9
);
lazy_bind!(
    actor_get_replicates_binding,
    unsafe extern "C" fn(u64) -> bool,
    "Bind_URurealGameplay",
    "GetActorReplicates",
    8
);
lazy_bind!(
    actor_mark_network_addressable_binding,
    unsafe extern "C" fn(u64),
    "Bind_URurealGameplay",
    "MarkActorNetworkAddressable",
    8
);
lazy_bind!(
    actor_bounds_binding,
    unsafe extern "C" fn(u64, bool, *mut f64, *mut f64) -> bool,
    "Bind_URurealGameplay",
    "GetActorBounds",
    25
);
lazy_bind!(
    actor_component_by_class_binding,
    unsafe extern "C" fn(u64, *const c_char) -> u64,
    "Bind_URurealGameplay",
    "GetComponentByClass",
    16
);
lazy_bind!(
    actor_get_component_by_name_binding,
    unsafe extern "C" fn(u64, *const c_char) -> u64,
    "Bind_URurealGameplay",
    "GetComponentByName",
    16
);
lazy_bind!(
    controller_get_local_player_binding,
    unsafe extern "C" fn(u64) -> u64,
    "Bind_URurealGameplay",
    "GetLocalPlayer",
    8
);
lazy_bind!(
    widget_get_owning_controller_binding,
    unsafe extern "C" fn(u64) -> u64,
    "Bind_URurealGameplay",
    "GetOwningPlayerController",
    8
);
lazy_bind!(
    widget_set_owning_controller_binding,
    unsafe extern "C" fn(u64, u64) -> bool,
    "Bind_URurealGameplay",
    "SetOwningPlayerController",
    16
);
lazy_bind!(
    widget_get_owning_local_player_binding,
    unsafe extern "C" fn(u64) -> u64,
    "Bind_URurealGameplay",
    "GetOwningLocalPlayer",
    8
);
lazy_bind!(
    create_user_widget_binding,
    unsafe extern "C" fn(u64, *const c_char, u64) -> u64,
    "Bind_URurealGameplay",
    "CreateWidget",
    24
);
lazy_bind!(
    object_get_world_settings_binding,
    unsafe extern "C" fn(u64) -> u64,
    "Bind_URurealGameplay",
    "GetWorldSettings",
    8
);
lazy_bind!(
    object_is_template_binding,
    unsafe extern "C" fn(u64) -> bool,
    "Bind_URurealGameplay",
    "IsTemplate",
    8
);
lazy_bind!(
    object_is_in_blueprint_binding,
    unsafe extern "C" fn(u64) -> bool,
    "Bind_URurealGameplay",
    "IsInBlueprint",
    8
);
lazy_bind!(
    object_mark_as_garbage_binding,
    unsafe extern "C" fn(u64),
    "Bind_URurealGameplay",
    "MarkAsGarbage",
    8
);
lazy_bind!(
    object_get_outer_binding,
    unsafe extern "C" fn(u64) -> u64,
    "Bind_URurealGameplay",
    "GetOuter",
    8
);
lazy_bind!(
    world_get_type_binding,
    unsafe extern "C" fn(u64) -> i32,
    "Bind_URurealGameplay",
    "GetWorldType",
    8
);
lazy_bind!(
    world_server_travel_binding,
    unsafe extern "C" fn(u64, *const c_char, bool, bool) -> bool,
    "Bind_URurealGameplay",
    "ServerTravel",
    18
);
lazy_bind!(
    world_seamless_travel_binding,
    unsafe extern "C" fn(u64, *const c_char, bool) -> bool,
    "Bind_URurealGameplay",
    "SeamlessTravel",
    17
);
lazy_bind!(
    package_register_mount_point_binding,
    unsafe extern "C" fn(*const c_char, *const c_char),
    "Bind_URurealGameplay",
    "RegisterMountPoint",
    16
);
lazy_bind!(
    package_unregister_mount_point_binding,
    unsafe extern "C" fn(*const c_char, *const c_char),
    "Bind_URurealGameplay",
    "UnRegisterMountPoint",
    16
);
lazy_bind!(
    package_mount_point_exists_binding,
    unsafe extern "C" fn(*const c_char) -> bool,
    "Bind_URurealGameplay",
    "MountPointExists",
    8
);
lazy_bind!(
    world_print_string_binding,
    unsafe extern "C" fn(u64, *const c_char, bool, bool, f32),
    "Bind_URurealGameplay",
    "PrintString",
    22
);
lazy_bind!(
    world_time_seconds_binding,
    unsafe extern "C" fn(u64) -> f64,
    "Bind_URurealGameplay",
    "GetWorldTimeSeconds",
    8
);
lazy_bind!(
    world_real_time_seconds_binding,
    unsafe extern "C" fn(u64) -> f64,
    "Bind_URurealGameplay",
    "GetRealTimeSeconds",
    8
);
lazy_bind!(
    world_map_name_binding,
    unsafe extern "C" fn(u64, *mut c_char, i32) -> i32,
    "Bind_URurealGameplay",
    "GetMapName",
    20
);
lazy_bind!(
    world_game_instance_binding,
    unsafe extern "C" fn(u64) -> u64,
    "Bind_URurealGameplay",
    "GetGameInstance",
    8
);
lazy_bind!(
    editor_object_binding,
    unsafe extern "C" fn() -> u64,
    "Bind_URurealEditor",
    "GetEditor",
    0
);
lazy_bind!(
    engine_object_binding,
    unsafe extern "C" fn() -> u64,
    "Bind_URurealEditor",
    "GetEngine",
    0
);
lazy_bind!(
    editor_is_pie_active_binding,
    unsafe extern "C" fn() -> bool,
    "Bind_URurealEditor",
    "IsPIEActive",
    0
);
lazy_bind!(
    editor_request_end_pie_binding,
    unsafe extern "C" fn(),
    "Bind_URurealEditor",
    "RequestEndPIE",
    0
);

/// 将异步动作注册到世界上下文所属的 GameInstance。
pub fn register_async_action(action: ObjectPtr, world_context: ObjectPtr) -> bool {
    let Some(register) = async_register_with_game_instance() else {
        return false;
    };

    // SAFETY: 两个句柄均为宿主提供的存活对象。
    unsafe { register(action.id(), world_context.id()) }
}

/// 标记异步动作完成，允许 GameInstance 释放它。
pub fn set_async_ready_to_destroy(action: ObjectPtr) -> bool {
    let Some(set_ready) = async_set_ready_to_destroy() else {
        return false;
    };

    // SAFETY: 句柄在调用期间保持存活。
    unsafe { set_ready(action.id()) }
}

/// 取消可取消异步动作。
pub fn cancel_async_action(action: ObjectPtr) -> bool {
    let Some(cancel) = async_cancel() else {
        return false;
    };

    // SAFETY: 句柄在调用期间保持存活。
    unsafe { cancel(action.id()) }
}

/// 查询可取消异步动作是否仍处于活动状态。
pub fn is_async_action_active(action: ObjectPtr) -> bool {
    let Some(is_active) = async_is_active() else {
        return false;
    };

    // SAFETY: 句柄在调用期间保持存活。
    unsafe { is_active(action.id()) }
}

/// 向 Actor 注册可复制子对象。
pub fn add_actor_replicated_sub_object(
    actor: ObjectPtr,
    sub_object: ObjectPtr,
    lifetime_condition: i32,
) -> bool {
    let Some(add) = actor_add_replicated_subobject_binding() else {
        return false;
    };

    // SAFETY: 句柄在调用期间保持存活。
    unsafe { add(actor.id(), sub_object.id(), lifetime_condition) }
}

/// 从 Actor 移除可复制子对象。
pub fn remove_actor_replicated_sub_object(actor: ObjectPtr, sub_object: ObjectPtr) -> bool {
    let Some(remove) = actor_remove_replicated_subobject_binding() else {
        return false;
    };

    // SAFETY: 句柄在调用期间保持存活。
    unsafe { remove(actor.id(), sub_object.id()) }
}

/// 子对象是否已在 Actor 上注册复制。
pub fn is_actor_replicated_sub_object(actor: ObjectPtr, sub_object: ObjectPtr) -> bool {
    let Some(is_registered) = actor_is_replicated_subobject_binding() else {
        return false;
    };

    // SAFETY: 句柄在调用期间保持存活。
    unsafe { is_registered(actor.id(), sub_object.id()) }
}

/// 向组件注册可复制子对象。
pub fn add_component_replicated_sub_object(
    component: ObjectPtr,
    sub_object: ObjectPtr,
    lifetime_condition: i32,
) -> bool {
    let Some(add) = component_add_replicated_subobject_binding() else {
        return false;
    };

    // SAFETY: 句柄在调用期间保持存活。
    unsafe { add(component.id(), sub_object.id(), lifetime_condition) }
}

/// 从组件移除可复制子对象。
pub fn remove_component_replicated_sub_object(component: ObjectPtr, sub_object: ObjectPtr) -> bool {
    let Some(remove) = component_remove_replicated_subobject_binding() else {
        return false;
    };

    // SAFETY: 句柄在调用期间保持存活。
    unsafe { remove(component.id(), sub_object.id()) }
}

/// 子对象是否已在组件上注册复制。
pub fn is_component_replicated_sub_object(component: ObjectPtr, sub_object: ObjectPtr) -> bool {
    let Some(is_registered) = component_is_replicated_subobject_binding() else {
        return false;
    };

    // SAFETY: 句柄在调用期间保持存活。
    unsafe { is_registered(component.id(), sub_object.id()) }
}

/// 设置组件是否参与复制。
pub fn set_component_replicated(component: ObjectPtr, replicated: bool) -> bool {
    let Some(set_replicated) = component_set_replicated_binding() else {
        return false;
    };

    // SAFETY: 句柄在调用期间保持存活。
    unsafe { set_replicated(component.id(), replicated) };
    true
}

/// 组件是否参与复制。
pub fn is_component_replicated(component: ObjectPtr) -> bool {
    let Some(is_replicated) = component_get_replicated_binding() else {
        return false;
    };

    // SAFETY: 句柄在调用期间保持存活。
    unsafe { is_replicated(component.id()) }
}

/// 设置 Actor 是否参与复制。
pub fn set_actor_replicates(actor: ObjectPtr, replicates: bool) -> bool {
    let Some(set_replicates) = actor_set_replicates_binding() else {
        return false;
    };

    // SAFETY: 句柄在调用期间保持存活。
    unsafe { set_replicates(actor.id(), replicates) };
    true
}

/// Actor 是否参与复制。
pub fn actor_replicates(actor: ObjectPtr) -> bool {
    let Some(get_replicates) = actor_get_replicates_binding() else {
        return false;
    };

    // SAFETY: 句柄在调用期间保持存活。
    unsafe { get_replicates(actor.id()) }
}

/// 将 Actor 标记为网络可寻址。
pub fn mark_actor_network_addressable(actor: ObjectPtr) -> bool {
    let Some(mark) = actor_mark_network_addressable_binding() else {
        return false;
    };

    // SAFETY: 句柄在调用期间保持存活。
    unsafe { mark(actor.id()) };
    true
}

/// 返回 Actor 的世界包围盒。
pub fn actor_bounds(
    actor: ObjectPtr,
    only_colliding_components: bool,
) -> Option<([f64; 3], [f64; 3])> {
    let get_bounds = actor_bounds_binding()?;
    let mut origin = [0.0f64; 3];
    let mut extent = [0.0f64; 3];

    // SAFETY: 输出数组在调用期间可写，句柄保持存活。
    let valid = unsafe {
        get_bounds(actor.id(), only_colliding_components, origin.as_mut_ptr(), extent.as_mut_ptr())
    };
    valid.then_some((origin, extent))
}

/// 按类路径查找 Actor 上的组件。
pub fn actor_component_by_class(actor: ObjectPtr, class_path: &str) -> Option<ObjectPtr> {
    let get = actor_component_by_class_binding()?;
    let class_path = CString::new(class_path).ok()?;

    // SAFETY: 路径以 NUL 结尾，句柄在调用期间保持存活。
    let id = unsafe { get(actor.id(), class_path.as_ptr()) };
    (id != 0).then_some(ObjectPtr::from_id(id))
}

/// 按名称查找 Actor 上的组件。
pub fn actor_component_by_name(actor: ObjectPtr, name: &str) -> Option<ObjectPtr> {
    let get = actor_get_component_by_name_binding()?;
    let name = CString::new(name).ok()?;

    // SAFETY: 名称以 NUL 结尾，句柄在调用期间保持存活。
    let id = unsafe { get(actor.id(), name.as_ptr()) };
    (id != 0).then_some(ObjectPtr::from_id(id))
}

/// 返回玩家控制器关联的本地玩家。
pub fn controller_local_player(controller: ObjectPtr) -> Option<ObjectPtr> {
    let get = controller_get_local_player_binding()?;

    // SAFETY: 句柄在调用期间保持存活。
    let id = unsafe { get(controller.id()) };
    (id != 0).then_some(ObjectPtr::from_id(id))
}

/// 返回 UserWidget 的控制器。
pub fn widget_owning_controller(widget: ObjectPtr) -> Option<ObjectPtr> {
    let get = widget_get_owning_controller_binding()?;

    // SAFETY: 句柄在调用期间保持存活。
    let id = unsafe { get(widget.id()) };
    (id != 0).then_some(ObjectPtr::from_id(id))
}

/// 设置 UserWidget 的控制器。
pub fn set_widget_owning_controller(widget: ObjectPtr, controller: Option<ObjectPtr>) -> bool {
    let Some(set) = widget_set_owning_controller_binding() else {
        return false;
    };

    // SAFETY: 句柄在调用期间保持存活。
    unsafe { set(widget.id(), controller.map_or(0, |value| value.id())) }
}

/// 返回 UserWidget 的本地玩家。
pub fn widget_owning_local_player(widget: ObjectPtr) -> Option<ObjectPtr> {
    let get = widget_get_owning_local_player_binding()?;

    // SAFETY: 句柄在调用期间保持存活。
    let id = unsafe { get(widget.id()) };
    (id != 0).then_some(ObjectPtr::from_id(id))
}

/// 创建 UserWidget。
pub fn create_user_widget(
    world_context: ObjectPtr,
    class_path: &str,
    owning_controller: Option<ObjectPtr>,
) -> Option<ObjectPtr> {
    let create = create_user_widget_binding()?;
    let class_path = CString::new(class_path).ok()?;

    // SAFETY: 路径以 NUL 结尾，句柄在调用期间保持存活。
    let id = unsafe {
        create(
            world_context.id(),
            class_path.as_ptr(),
            owning_controller.map_or(0, |value| value.id()),
        )
    };
    (id != 0).then_some(ObjectPtr::from_id(id))
}

/// 返回对象所在世界的 WorldSettings。
pub fn world_settings(object: ObjectPtr) -> Option<ObjectPtr> {
    let get = object_get_world_settings_binding()?;

    // SAFETY: 句柄在调用期间保持存活。
    let id = unsafe { get(object.id()) };
    (id != 0).then_some(ObjectPtr::from_id(id))
}

/// 对象是否为模板。
pub fn object_is_template(object: ObjectPtr) -> bool {
    let Some(is_template) = object_is_template_binding() else {
        return false;
    };

    // SAFETY: 句柄在调用期间保持存活。
    unsafe { is_template(object.id()) }
}

/// 对象是否声明在蓝图中。
pub fn object_is_in_blueprint(object: ObjectPtr) -> bool {
    let Some(is_in_blueprint) = object_is_in_blueprint_binding() else {
        return false;
    };

    // SAFETY: 句柄在调用期间保持存活。
    unsafe { is_in_blueprint(object.id()) }
}

/// 将对象标记为垃圾。
pub fn mark_object_as_garbage(object: ObjectPtr) -> bool {
    let Some(mark) = object_mark_as_garbage_binding() else {
        return false;
    };

    // SAFETY: 句柄在调用期间保持存活。
    unsafe { mark(object.id()) };
    true
}

/// 返回对象的外部对象。
pub fn object_outer(object: ObjectPtr) -> Option<ObjectPtr> {
    let get = object_get_outer_binding()?;

    // SAFETY: 句柄在调用期间保持存活。
    let id = unsafe { get(object.id()) };
    (id != 0).then_some(ObjectPtr::from_id(id))
}

/// 返回世界类型；0 表示无法解析世界。
pub fn world_type(world_context: ObjectPtr) -> i32 {
    let Some(get_type) = world_get_type_binding() else {
        return 0;
    };

    // SAFETY: 句柄在调用期间保持存活。
    unsafe { get_type(world_context.id()) }
}

/// 请求服务器切换关卡。
pub fn server_travel(
    world_context: ObjectPtr,
    url: &str,
    absolute: bool,
    skip_game_notify: bool,
) -> bool {
    let Some(travel) = world_server_travel_binding() else {
        return false;
    };
    let url = match CString::new(url) {
        Ok(url) => url,
        Err(_) => return false,
    };

    // SAFETY: 路径以 NUL 结尾，句柄在调用期间保持存活。
    unsafe { travel(world_context.id(), url.as_ptr(), absolute, skip_game_notify) }
}

/// 请求无缝切换关卡。
pub fn seamless_travel(world_context: ObjectPtr, url: &str, absolute: bool) -> bool {
    let Some(travel) = world_seamless_travel_binding() else {
        return false;
    };
    let url = match CString::new(url) {
        Ok(url) => url,
        Err(_) => return false,
    };

    // SAFETY: 路径以 NUL 结尾，句柄在调用期间保持存活。
    unsafe { travel(world_context.id(), url.as_ptr(), absolute) }
}

/// 注册包挂载点。
pub fn register_mount_point(root_path: &str, content_path: &str) -> bool {
    let Some(register) = package_register_mount_point_binding() else {
        return false;
    };
    let (Ok(root_path), Ok(content_path)) = (CString::new(root_path), CString::new(content_path))
    else {
        return false;
    };

    // SAFETY: 两个路径均以 NUL 结尾。
    unsafe { register(root_path.as_ptr(), content_path.as_ptr()) };
    true
}

/// 注销包挂载点。
pub fn unregister_mount_point(root_path: &str, content_path: &str) -> bool {
    let Some(unregister) = package_unregister_mount_point_binding() else {
        return false;
    };
    let (Ok(root_path), Ok(content_path)) = (CString::new(root_path), CString::new(content_path))
    else {
        return false;
    };

    // SAFETY: 两个路径均以 NUL 结尾。
    unsafe { unregister(root_path.as_ptr(), content_path.as_ptr()) };
    true
}

/// 包挂载点是否存在。
pub fn mount_point_exists(root_path: &str) -> bool {
    let Some(exists) = package_mount_point_exists_binding() else {
        return false;
    };
    let Ok(root_path) = CString::new(root_path) else {
        return false;
    };

    // SAFETY: 路径以 NUL 结尾。
    unsafe { exists(root_path.as_ptr()) }
}

/// 向屏幕与日志打印字符串。
pub fn print_string(
    world_context: ObjectPtr,
    message: &str,
    print_to_screen: bool,
    print_to_log: bool,
    duration: f32,
) -> bool {
    let Some(print) = world_print_string_binding() else {
        return false;
    };
    let Ok(message) = CString::new(message) else {
        return false;
    };

    // SAFETY: 文本以 NUL 结尾，句柄在调用期间保持存活。
    unsafe { print(world_context.id(), message.as_ptr(), print_to_screen, print_to_log, duration) };
    true
}

/// 世界游戏时间（秒）。
pub fn world_time_seconds(world_context: ObjectPtr) -> f64 {
    let Some(get_time) = world_time_seconds_binding() else {
        return 0.0;
    };

    // SAFETY: 句柄在调用期间保持存活。
    unsafe { get_time(world_context.id()) }
}

/// 世界真实时间（秒）。
pub fn world_real_time_seconds(world_context: ObjectPtr) -> f64 {
    let Some(get_time) = world_real_time_seconds_binding() else {
        return 0.0;
    };

    // SAFETY: 句柄在调用期间保持存活。
    unsafe { get_time(world_context.id()) }
}

/// 世界地图名称。
pub fn world_map_name(world_context: ObjectPtr) -> Option<String> {
    let get_name = world_map_name_binding()?;
    read_text(|out, capacity| {
        // SAFETY: 输出缓冲区容量由调用方声明。
        unsafe { get_name(world_context.id(), out, capacity) }
    })
}

/// 世界所属的 GameInstance。
pub fn world_game_instance(world_context: ObjectPtr) -> Option<ObjectPtr> {
    let get_instance = world_game_instance_binding()?;

    // SAFETY: 句柄在调用期间保持存活。
    let id = unsafe { get_instance(world_context.id()) };
    (id != 0).then_some(ObjectPtr::from_id(id))
}

/// 返回编辑器实例；非编辑器环境下为 `None`。
pub fn editor_object() -> Option<ObjectPtr> {
    let get = editor_object_binding()?;

    // SAFETY: 无参数。
    let id = unsafe { get() };
    (id != 0).then_some(ObjectPtr::from_id(id))
}

/// 返回引擎实例。
pub fn engine_object() -> Option<ObjectPtr> {
    let get = engine_object_binding()?;

    // SAFETY: 无参数。
    let id = unsafe { get() };
    (id != 0).then_some(ObjectPtr::from_id(id))
}

/// 编辑器是否正在 PIE。
pub fn is_pie_active() -> bool {
    let Some(is_active) = editor_is_pie_active_binding() else {
        return false;
    };

    // SAFETY: 无参数。
    unsafe { is_active() }
}

/// 请求结束 PIE。
pub fn request_end_pie() -> bool {
    let Some(request) = editor_request_end_pie_binding() else {
        return false;
    };

    // SAFETY: 无参数。
    unsafe { request() };
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trigger_event_bit_helpers() {
        let flags = ETriggerEvent::Triggered;
        assert!(flags.contains(ETriggerEvent::Triggered));
        assert!(!flags.contains(ETriggerEvent::Started));
        assert_eq!(ETriggerEvent::Completed as u8, 16);
    }

    #[test]
    fn unavailable_bindings_return_empty_results() {
        assert!(AssetManager::primary_asset_ids("Character").is_empty());
        let table = DataTable::from_object(ObjectPtr::null());
        assert!(table.row_names().is_empty());
        assert!(!table.has_row("Row"));
        assert_eq!(table.row_struct_path(), None);
        assert_eq!(engine_subsystem::<()>("/Script/Engine.Test"), None);
        assert!(!is_gameplay_tag_valid("Test.Tag"));
        assert_eq!(register_gameplay_tag("Test.Tag", ""), None);
    }
}

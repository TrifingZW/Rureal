//! 引擎扩展绑定：资产、数据表、子系统、输入、GameplayTags 与动态结构体。
//!
//! 这些绑定是可选的：宿主未注册对应 binder 时，API 返回 `None` 或空集合，
//! 模块加载与脚本类型注册不受影响。

use core::ffi::{c_char, c_void};
use std::ffi::CString;
use std::mem::MaybeUninit;
use std::sync::OnceLock;

use crate::binding::binds;
use crate::error::{ScriptError, ScriptErrorCode, ScriptResult};
use crate::script::instanced_struct::FInstancedStruct;
use crate::script::matrix::FMatrix;
use crate::script::primary_asset::FPrimaryAssetId;
use crate::script::soft_object_path::FSoftObjectPath;
use crate::script::structure::{ScriptStructBlittable, ScriptStructInfo};
use crate::{ObjectPtr, UObj};

macro_rules! lazy_bind {
    ($name:ident, $binding:ident, $function:ident => $ty:ident) => {
        fn $name() -> Option<binds::keyed::$binding::$ty> {
            static BIND: OnceLock<Option<binds::keyed::$binding::$ty>> = OnceLock::new();
            binds::cached_optional(&BIND, || binds::keyed::$binding::$function.resolve_optional())
        }
    };
}

lazy_bind!(instanced_struct_get_size, Bind_URurealInstancedStruct, GetSize => GetSizeFn);
lazy_bind!(instanced_struct_get_path, Bind_URurealInstancedStruct, GetStructPath => GetStructPathFn);
lazy_bind!(instanced_struct_read_bytes, Bind_URurealInstancedStruct, ReadBytes => ReadBytesFn);
lazy_bind!(instanced_struct_write_bytes, Bind_URurealInstancedStruct, WriteBytes => WriteBytesFn);
lazy_bind!(asset_manager_get, Bind_URurealAssetManager, GetAssetManager => GetAssetManagerFn);
lazy_bind!(asset_manager_id_list, Bind_URurealAssetManager, GetPrimaryAssetIdList => GetPrimaryAssetIdListFn);
lazy_bind!(asset_manager_path, Bind_URurealAssetManager, GetPrimaryAssetPath => GetPrimaryAssetPathFn);
lazy_bind!(asset_manager_has_asset, Bind_URurealAssetManager, DoesPrimaryAssetExist => DoesPrimaryAssetExistFn);
lazy_bind!(data_table_row_names, Bind_URurealDataTable, GetRowNames => GetRowNamesFn);
lazy_bind!(data_table_copy_row, Bind_URurealDataTable, CopyRow => CopyRowFn);
lazy_bind!(data_table_has_row, Bind_URurealDataTable, DoesRowExist => DoesRowExistFn);
lazy_bind!(data_table_row_struct_path, Bind_URurealDataTable, GetRowStructPath => GetRowStructPathFn);
lazy_bind!(subsystem_engine, Bind_URurealSubsystem, GetEngineSubsystem => GetEngineSubsystemFn);
lazy_bind!(subsystem_game_instance, Bind_URurealSubsystem, GetGameInstanceSubsystem => GetGameInstanceSubsystemFn);
lazy_bind!(subsystem_local_player, Bind_URurealSubsystem, GetLocalPlayerSubsystem => GetLocalPlayerSubsystemFn);
lazy_bind!(subsystem_world, Bind_URurealSubsystem, GetWorldSubsystem => GetWorldSubsystemFn);
lazy_bind!(input_bind_action, Bind_URurealInput, BindAction => BindActionFn);
lazy_bind!(input_bind_axis, Bind_URurealInput, BindAxis => BindAxisFn);
lazy_bind!(input_bind_enhanced_action, Bind_URurealInput, BindEnhancedAction => BindEnhancedActionFn);
lazy_bind!(input_remove_enhanced_binding, Bind_URurealInput, RemoveEnhancedBinding => RemoveEnhancedBindingFn);
lazy_bind!(gameplay_tag_add, Bind_URurealGameplayTags, AddTag => AddTagFn);
lazy_bind!(gameplay_tag_is_valid, Bind_URurealGameplayTags, IsTagValid => IsTagValidFn);
lazy_bind!(string_table_get_registered, Bind_URurealStringTable, GetRegisteredTables => GetRegisteredTablesFn);
lazy_bind!(string_table_get_keys, Bind_URurealStringTable, GetKeys => GetKeysFn);
lazy_bind!(string_table_get_namespace, Bind_URurealStringTable, GetNamespace => GetNamespaceFn);
lazy_bind!(string_table_get_entry, Bind_URurealStringTable, GetEntry => GetEntryFn);
lazy_bind!(string_table_is_registered, Bind_URurealStringTable, IsRegisteredTable => IsRegisteredTableFn);
lazy_bind!(string_table_is_registered_entry, Bind_URurealStringTable, IsRegisteredEntry => IsRegisteredEntryFn);
lazy_bind!(matrix_from_rotator_fn, Bind_URurealCoreUObject, MatrixFromRotator => MatrixFromRotatorFn);
lazy_bind!(core_resolve_soft_object_path, Bind_URurealCoreUObject, ResolveSoftObjectPath => ResolveSoftObjectPathFn);

fn read_text(mut read: impl FnMut(*mut c_char, i32) -> i32) -> Option<String> {
    let needed = read(core::ptr::null_mut(), 0);
    if needed < 0 {
        return None;
    }

    let capacity = needed.checked_add(1)?;
    let mut buffer = vec![0u8; capacity as usize];
    let written = read(buffer.as_mut_ptr().cast::<c_char>(), capacity);
    if written < 0 || written > needed {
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

    Some(FInstancedStruct::from_host_snapshot(path, bytes))
}

/// 写入实例化结构体属性；结构体路径不可解析或大小不匹配时返回 `false`。
///
/// # Safety
/// `bytes` must represent a complete, independently copyable engine value at `struct_path`.
pub(crate) unsafe fn write_instanced_struct(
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
        (!raw.is_null()).then(|| unsafe { ObjectPtr::from_raw(raw) })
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

    /// 主资产对应的软引用路径；失败时保留具体错误分类。
    pub(crate) fn try_primary_asset_path(id: &FPrimaryAssetId) -> ScriptResult<FSoftObjectPath> {
        let target = format!("primary asset '{id}'");
        if !id.is_valid() {
            return Err(ScriptError::new(ScriptErrorCode::InvalidArgument)
                .with_context("primary asset id is invalid")
                .with_target(target, "primary_asset_path"));
        }
        let (Ok(type_name), Ok(asset_name)) = (
            CString::new(id.primary_asset_type().as_str()),
            CString::new(id.primary_asset_name().as_str()),
        ) else {
            return Err(ScriptError::new(ScriptErrorCode::InvalidUtf8)
                .with_context("primary asset id contains NUL")
                .with_target(target, "primary_asset_path"));
        };
        let Some(path) = asset_manager_path() else {
            return Err(ScriptError::new(ScriptErrorCode::BindingsUnavailable)
                .with_context("asset manager bindings unavailable")
                .with_target(target, "primary_asset_path"));
        };
        let text = read_text(|out, capacity| {
            // SAFETY: 两个名称均以 NUL 结尾。
            unsafe { path(type_name.as_ptr(), asset_name.as_ptr(), out, capacity) }
        })
        .ok_or_else(|| {
            ScriptError::new(ScriptErrorCode::NotFound)
                .with_context("primary asset path could not be resolved")
                .with_target(target.clone(), "primary_asset_path")
        })?;
        FSoftObjectPath::parse(&text).filter(FSoftObjectPath::is_valid).ok_or_else(|| {
            ScriptError::new(ScriptErrorCode::NotFound)
                .with_context("primary asset path could not be resolved")
                .with_target(target, "primary_asset_path")
        })
    }

    /// 主资产对应的软引用路径。
    pub fn primary_asset_path(id: &FPrimaryAssetId) -> Option<FSoftObjectPath> {
        Self::try_primary_asset_path(id).ok()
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

    /// 同步加载主资产；兼容包装，内部保留具体错误分类。
    pub fn load_primary_asset(id: &FPrimaryAssetId) -> Option<ObjectPtr> {
        Self::try_load_primary_asset(id).ok()
    }

    /// 同步加载主资产，区分无效标识、非法 UTF-8、缺少绑定和解析失败。
    pub(crate) fn try_load_primary_asset(id: &FPrimaryAssetId) -> ScriptResult<ObjectPtr> {
        let target = format!("primary asset '{id}'");
        let path = Self::try_primary_asset_path(id)
            .map_err(|error| error.with_target(target.clone(), "load_primary_asset"))?;
        load_primary_asset_from_path(&target, &path)
    }

    /// 异步加载主资产。
    pub fn load_primary_asset_async<T: ?Sized>(
        id: FPrimaryAssetId,
    ) -> crate::runtime::async_load::AsyncPrimaryAsset<T> {
        crate::runtime::async_load::load_primary_asset(id)
    }
}

/// 将主资产路径解析为对象，并保留主资产加载的诊断位置。
fn load_primary_asset_from_path(target: &str, path: &FSoftObjectPath) -> ScriptResult<ObjectPtr> {
    path.try_resolve_object()
        .map_err(|error| error.with_target(target.to_string(), "load_primary_asset"))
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

    /// 按资产路径加载数据表；兼容包装，内部通过 `ObjectPtr::load` 的 `ScriptResult` 桥接后丢弃错误。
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
    /// 行结构体必须显式实现 `ScriptStructBlittable`；
    /// 宿主行类型必须与 `T::ENGINE_PATH` 完全一致。
    pub fn row<T: ScriptStructBlittable>(&self, row_name: &str) -> Option<T> {
        let copy = data_table_copy_row()?;
        if !self.row_struct_matches::<T>() {
            return None;
        }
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

        // SAFETY: the path and size match, and the trait permits every initialized bit pattern.
        Some(unsafe { core::ptr::read_unaligned(buffer.as_ptr().cast::<T>()) })
    }

    /// Confirm the table row struct is exactly the requested Rust layout.
    fn row_struct_matches<T: ScriptStructInfo>(&self) -> bool {
        let Some(row_struct_path) = data_table_row_struct_path() else {
            return false;
        };
        let mut buffer = vec![0u8; T::ENGINE_PATH.len().saturating_add(1)];
        // SAFETY: 缓冲区容量与 `T::ENGINE_PATH` 长度一致。
        let written = unsafe {
            row_struct_path(self.object.id(), buffer.as_mut_ptr().cast(), buffer.len() as i32)
        };
        let Ok(written) = usize::try_from(written) else {
            return false;
        };
        written == T::ENGINE_PATH.len()
            && buffer.get(..written).is_some_and(|path| path == T::ENGINE_PATH.as_bytes())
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

fn subsystem_error(
    code: ScriptErrorCode,
    message: &str,
    class_path: &str,
    operation: &str,
) -> ScriptError {
    ScriptError::new(code)
        .with_context(message)
        .with_target(format!("subsystem '{class_path}'"), operation)
}

fn subsystem_path(class_path: &str, operation: &str) -> ScriptResult<CString> {
    if class_path.is_empty() {
        return Err(subsystem_error(
            ScriptErrorCode::InvalidArgument,
            "subsystem class path is empty",
            class_path,
            operation,
        ));
    }
    CString::new(class_path).map_err(|_| {
        subsystem_error(
            ScriptErrorCode::InvalidUtf8,
            "subsystem class path contains NUL",
            class_path,
            operation,
        )
    })
}

fn subsystem_binding_missing(class_path: &str, operation: &str) -> ScriptError {
    subsystem_error(
        ScriptErrorCode::BindingsUnavailable,
        "subsystem bindings unavailable",
        class_path,
        operation,
    )
}

fn acquire_subsystem<T: ?Sized>(
    raw: *mut c_void,
    class_path: &str,
    operation: &str,
) -> ScriptResult<UObj<T>> {
    if raw.is_null() {
        return Err(subsystem_error(
            ScriptErrorCode::NotFound,
            "subsystem object not found",
            class_path,
            operation,
        ));
    }
    // SAFETY: 非空指针由宿主子系统解析返回，仅用于读取对象 id 与取得强引用。
    let id = unsafe { ObjectPtr::from_raw(raw) }.id();
    if id == 0 {
        return Err(subsystem_error(
            ScriptErrorCode::NotFound,
            "subsystem resolution returned an invalid object id",
            class_path,
            operation,
        ));
    }
    UObj::acquire(id)
        .map_err(|error| error.with_target(format!("subsystem '{class_path}'"), operation))
}

/// 获取引擎子系统并持有拥有强引用的非空句柄；失败返回带上下文的错误。
pub fn engine_subsystem<T: ?Sized>(class_path: &str) -> ScriptResult<UObj<T>> {
    let path = subsystem_path(class_path, "engine_subsystem")?;
    let get = subsystem_engine()
        .ok_or_else(|| subsystem_binding_missing(class_path, "engine_subsystem"))?;

    // SAFETY: 类路径以 NUL 结尾且在调用期间有效。
    let raw = unsafe { get(path.as_ptr()) };
    acquire_subsystem(raw, class_path, "engine_subsystem")
}

/// 获取 GameInstance 子系统并持有拥有强引用的非空句柄；失败返回带上下文的错误。
pub fn game_instance_subsystem<T: ?Sized>(
    world_context: ObjectPtr,
    class_path: &str,
) -> ScriptResult<UObj<T>> {
    let path = subsystem_path(class_path, "game_instance_subsystem")?;
    let get = subsystem_game_instance()
        .ok_or_else(|| subsystem_binding_missing(class_path, "game_instance_subsystem"))?;

    // SAFETY: 两个参数在调用期间有效。
    let raw = unsafe { get(world_context.id(), path.as_ptr()) };
    acquire_subsystem(raw, class_path, "game_instance_subsystem")
}

/// 获取本地玩家子系统并持有拥有强引用的非空句柄；失败返回带上下文的错误。
pub fn local_player_subsystem<T: ?Sized>(
    player_context: ObjectPtr,
    class_path: &str,
) -> ScriptResult<UObj<T>> {
    let path = subsystem_path(class_path, "local_player_subsystem")?;
    let get = subsystem_local_player()
        .ok_or_else(|| subsystem_binding_missing(class_path, "local_player_subsystem"))?;

    // SAFETY: 两个参数在调用期间有效。
    let raw = unsafe { get(player_context.id(), path.as_ptr()) };
    acquire_subsystem(raw, class_path, "local_player_subsystem")
}

/// 获取世界子系统并持有拥有强引用的非空句柄；失败返回带上下文的错误。
pub fn world_subsystem<T: ?Sized>(
    world_context: ObjectPtr,
    class_path: &str,
) -> ScriptResult<UObj<T>> {
    let path = subsystem_path(class_path, "world_subsystem")?;
    let get = subsystem_world()
        .ok_or_else(|| subsystem_binding_missing(class_path, "world_subsystem"))?;

    // SAFETY: 两个参数在调用期间有效。
    let raw = unsafe { get(world_context.id(), path.as_ptr()) };
    acquire_subsystem(raw, class_path, "world_subsystem")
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

lazy_bind!(async_register_with_game_instance, Bind_URurealAsync, RegisterWithGameInstance => RegisterWithGameInstanceFn);
lazy_bind!(async_set_ready_to_destroy, Bind_URurealAsync, SetReadyToDestroy => SetReadyToDestroyFn);
lazy_bind!(async_cancel, Bind_URurealAsync, Cancel => CancelFn);
lazy_bind!(async_is_active, Bind_URurealAsync, IsActive => IsActiveFn);

lazy_bind!(actor_add_replicated_subobject_binding, Bind_URurealGameplay, AddActorReplicatedSubObject => AddActorReplicatedSubObjectFn);
lazy_bind!(actor_remove_replicated_subobject_binding, Bind_URurealGameplay, RemoveActorReplicatedSubObject => RemoveActorReplicatedSubObjectFn);
lazy_bind!(actor_is_replicated_subobject_binding, Bind_URurealGameplay, IsActorReplicatedSubObjectRegistered => IsActorReplicatedSubObjectRegisteredFn);
lazy_bind!(component_add_replicated_subobject_binding, Bind_URurealGameplay, AddComponentReplicatedSubObject => AddComponentReplicatedSubObjectFn);
lazy_bind!(component_remove_replicated_subobject_binding, Bind_URurealGameplay, RemoveComponentReplicatedSubObject => RemoveComponentReplicatedSubObjectFn);
lazy_bind!(component_is_replicated_subobject_binding, Bind_URurealGameplay, IsComponentReplicatedSubObjectRegistered => IsComponentReplicatedSubObjectRegisteredFn);
lazy_bind!(component_set_replicated_binding, Bind_URurealGameplay, SetComponentIsReplicated => SetComponentIsReplicatedFn);
lazy_bind!(component_get_replicated_binding, Bind_URurealGameplay, GetComponentIsReplicated => GetComponentIsReplicatedFn);
lazy_bind!(actor_set_replicates_binding, Bind_URurealGameplay, SetActorReplicates => SetActorReplicatesFn);
lazy_bind!(actor_get_replicates_binding, Bind_URurealGameplay, GetActorReplicates => GetActorReplicatesFn);
lazy_bind!(actor_mark_network_addressable_binding, Bind_URurealGameplay, MarkActorNetworkAddressable => MarkActorNetworkAddressableFn);
lazy_bind!(actor_bounds_binding, Bind_URurealGameplay, GetActorBounds => GetActorBoundsFn);
lazy_bind!(actor_component_by_class_binding, Bind_URurealGameplay, GetComponentByClass => GetComponentByClassFn);
lazy_bind!(actor_get_component_by_name_binding, Bind_URurealGameplay, GetComponentByName => GetComponentByNameFn);
lazy_bind!(controller_get_local_player_binding, Bind_URurealGameplay, GetLocalPlayer => GetLocalPlayerFn);
lazy_bind!(widget_get_owning_controller_binding, Bind_URurealGameplay, GetOwningPlayerController => GetOwningPlayerControllerFn);
lazy_bind!(widget_set_owning_controller_binding, Bind_URurealGameplay, SetOwningPlayerController => SetOwningPlayerControllerFn);
lazy_bind!(widget_get_owning_local_player_binding, Bind_URurealGameplay, GetOwningLocalPlayer => GetOwningLocalPlayerFn);
lazy_bind!(create_user_widget_binding, Bind_URurealGameplay, CreateWidget => CreateWidgetFn);
lazy_bind!(object_get_world_settings_binding, Bind_URurealGameplay, GetWorldSettings => GetWorldSettingsFn);
lazy_bind!(object_is_template_binding, Bind_URurealGameplay, IsTemplate => IsTemplateFn);
lazy_bind!(object_is_in_blueprint_binding, Bind_URurealGameplay, IsInBlueprint => IsInBlueprintFn);
lazy_bind!(object_mark_as_garbage_binding, Bind_URurealGameplay, MarkAsGarbage => MarkAsGarbageFn);
lazy_bind!(object_get_outer_binding, Bind_URurealGameplay, GetOuter => GetOuterFn);
lazy_bind!(world_get_type_binding, Bind_URurealGameplay, GetWorldType => GetWorldTypeFn);
lazy_bind!(world_server_travel_binding, Bind_URurealGameplay, ServerTravel => ServerTravelFn);
lazy_bind!(world_seamless_travel_binding, Bind_URurealGameplay, SeamlessTravel => SeamlessTravelFn);
lazy_bind!(package_register_mount_point_binding, Bind_URurealGameplay, RegisterMountPoint => RegisterMountPointFn);
lazy_bind!(package_unregister_mount_point_binding, Bind_URurealGameplay, UnRegisterMountPoint => UnRegisterMountPointFn);
lazy_bind!(package_mount_point_exists_binding, Bind_URurealGameplay, MountPointExists => MountPointExistsFn);
lazy_bind!(world_print_string_binding, Bind_URurealGameplay, PrintString => PrintStringFn);
lazy_bind!(world_time_seconds_binding, Bind_URurealGameplay, GetWorldTimeSeconds => GetWorldTimeSecondsFn);
lazy_bind!(world_real_time_seconds_binding, Bind_URurealGameplay, GetRealTimeSeconds => GetRealTimeSecondsFn);
lazy_bind!(world_map_name_binding, Bind_URurealGameplay, GetMapName => GetMapNameFn);
lazy_bind!(world_game_instance_binding, Bind_URurealGameplay, GetGameInstance => GetGameInstanceFn);
lazy_bind!(editor_object_binding, Bind_URurealEditor, GetEditor => GetEditorFn);
lazy_bind!(engine_object_binding, Bind_URurealEditor, GetEngine => GetEngineFn);
lazy_bind!(editor_is_pie_active_binding, Bind_URurealEditor, IsPIEActive => IsPIEActiveFn);
lazy_bind!(editor_request_end_pie_binding, Bind_URurealEditor, RequestEndPIE => RequestEndPIEFn);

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
    unsafe { set_replicated(component.id(), replicated) }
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
    unsafe { set_replicates(actor.id(), replicates) }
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
    unsafe { mark(actor.id()) }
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
        let unavailable = engine_subsystem::<()>("/Script/Engine.Test").unwrap_err();
        assert_eq!(unavailable.code(), ScriptErrorCode::BindingsUnavailable);
        let context = unavailable.context().expect("context");
        assert_eq!(context.target.as_deref(), Some("subsystem '/Script/Engine.Test'"));
        assert_eq!(context.member.as_deref(), Some("engine_subsystem"));
        assert_eq!(context.message, "subsystem bindings unavailable");

        let empty = engine_subsystem::<()>("").unwrap_err();
        assert_eq!(empty.code(), ScriptErrorCode::InvalidArgument);
        assert_eq!(empty.context().expect("context").message, "subsystem class path is empty");
        let nul = engine_subsystem::<()>("bad\0path").unwrap_err();
        assert_eq!(nul.code(), ScriptErrorCode::InvalidUtf8);
        assert_eq!(nul.context().expect("context").message, "subsystem class path contains NUL");

        assert_eq!(
            AssetManager::try_primary_asset_path(&FPrimaryAssetId::default()).unwrap_err().code(),
            ScriptErrorCode::InvalidArgument
        );
        assert_eq!(
            AssetManager::try_primary_asset_path(&FPrimaryAssetId::new("Character", "Hero"))
                .unwrap_err()
                .code(),
            ScriptErrorCode::BindingsUnavailable
        );

        for function_name in
            ["game_instance_subsystem", "local_player_subsystem", "world_subsystem"]
        {
            let error = match function_name {
                "game_instance_subsystem" => {
                    game_instance_subsystem::<()>(ObjectPtr::null(), "/Script/Engine.Test")
                        .unwrap_err()
                }
                "local_player_subsystem" => {
                    local_player_subsystem::<()>(ObjectPtr::null(), "/Script/Engine.Test")
                        .unwrap_err()
                }
                _ => world_subsystem::<()>(ObjectPtr::null(), "/Script/Engine.Test").unwrap_err(),
            };
            assert_eq!(error.code(), ScriptErrorCode::BindingsUnavailable);
            let context = error.context().expect("context");
            assert_eq!(context.member.as_deref(), Some(function_name));
        }
        assert!(!is_gameplay_tag_valid("Test.Tag"));
        assert_eq!(register_gameplay_tag("Test.Tag", ""), None);
    }
}

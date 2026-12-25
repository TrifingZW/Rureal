//! 基于反射绑定的类型化引擎调用。
//!
//! 这些包装器是针对反射接口手写的；代码生成阶段会从 UHT 反射 JSON
//! 生成相同的调用。
//!
//! **M6-03 实验，默认关闭。** 在进程启动前设置 `RUREAL_FRAME_REUSE=1`
//! 启用固定槽位布局缓存和调用局部的编组优化；支持该实验的 UE 宿主独立读取同一
//! 开关。未启用时仍使用旧式布局缓存，但它也固定容量，并按反射绑定身份与世代
//! 校验命中，不会无界增长。两端都只使用现有 V1 绑定。用 [`frame_reuse_stats`]
//! 观察 Rust 命中，UE 计划与帧的实际命中需在宿主侧另取快照。

use core::any::TypeId;
use core::ffi::{c_char, c_void};
use std::alloc::Layout;
use std::collections::BTreeMap;
use std::ffi::CString;
use std::marker::PhantomData;
use std::num::NonZeroU64;
use std::ptr;
use std::rc::Rc;
use std::sync::{Mutex, OnceLock};

use crate::binds::{
    self, OwnedCallFrameLive, OwnedCallFrameSlotWidth, OwnedSlotKind, ReflectionBinds,
};
use crate::error::{ScriptError, ScriptErrorCode, ScriptResult};
use crate::script::cell;
use rureal_sys as sys;

#[cfg(test)]
mod frame_tests;
mod marshal;
mod reuse;
#[cfg(test)]
mod reuse_tests;

pub use marshal::{MarshalStats, stats as marshal_stats};
pub use reuse::{FrameReuseStats, frame_reuse_stats};

/// [`FunctionLayout`] 记录的最大命名参数数量。
const MAX_PARAMS: usize = 64;

/// 非拥有的引擎对象指针。
///
/// 裸指针仅在 crate 内部绑定层使用；外部应通过类型化句柄（`UObj`/`UObjView`）
/// 或对象 id 获取身份。
#[derive(Clone, Copy)]
pub struct ObjectPtr {
    raw: *mut c_void,
}

impl ObjectPtr {
    /// 空指针；可安全传给接受可选对象的函数。
    pub const fn null() -> Self {
        Self {
            raw: ptr::null_mut(),
        }
    }

    /// 从原始指针构造，不取得所有权。
    /// # Safety
    /// `raw` must be null or a live engine object pointer whose ownership remains with the engine.
    pub unsafe fn from_raw(raw: *mut c_void) -> Self {
        Self {
            raw,
        }
    }

    /// 将宿主对象 id 解析为非拥有的引擎指针。
    pub fn from_id(id: u64) -> Self {
        let Some(reflection) = binds::reflection() else {
            return Self::null();
        };

        // SAFETY: 宿主会把该 id 解析为存活的对象指针。
        unsafe { Self::from_raw((reflection.get_object_pointer)(id)) }
    }

    /// 返回底层的原始指针，仅供 crate 内部绑定层使用。
    pub(crate) fn raw_ptr(self) -> *mut c_void {
        self.raw
    }

    /// 指针是否为空。
    pub fn is_null(self) -> bool {
        self.raw.is_null()
    }

    /// 宿主对象 id；空指针返回 0。
    pub fn id(self) -> u64 {
        match binds::reflection() {
            // SAFETY: 该指针由引擎获得。
            Some(reflection) => unsafe { (reflection.get_object_id)(self.raw) },
            None => 0,
        }
    }

    /// 解析对象路径（如 `/Script/Engine.KismetMathLibrary`）对应的类默认对象。
    pub fn class_default_object(class_path: &str) -> Option<Self> {
        let reflection = binds::reflection()?;
        let class = find_class(reflection, class_path)?;

        // SAFETY: 该类由宿主解析，且该绑定返回 CDO。
        let default_object = unsafe { (reflection.get_class_default_object)(class) };
        (!default_object.is_null()).then_some(unsafe { Self::from_raw(default_object) })
    }

    /// 根据宿主判断对象是否仍然存活。
    pub fn is_valid(self) -> bool {
        match binds::reflection() {
            // SAFETY: 该指针由引擎获得。
            Some(reflection) => unsafe { (reflection.is_valid_object)(self.raw) },
            None => false,
        }
    }

    /// 对象的类。
    pub fn class(self) -> Option<Self> {
        let reflection = binds::reflection()?;
        // SAFETY: `self` 是调用方持有的对象引用。
        let class = unsafe { (reflection.get_object_class)(self.raw) };
        (!class.is_null()).then_some(unsafe { Self::from_raw(class) })
    }

    /// 所在的外部对象。
    pub fn outer(self) -> Option<Self> {
        let reflection = binds::reflection()?;
        // SAFETY: 与 `class` 相同。
        let outer = unsafe { (reflection.get_object_outer)(self.raw) };
        (!outer.is_null()).then_some(unsafe { Self::from_raw(outer) })
    }

    /// 对象所属的世界；非世界对象返回空。
    pub fn world(self) -> Option<Self> {
        let reflection = binds::reflection()?;
        // SAFETY: 与 `class` 相同。
        let world = unsafe { (reflection.get_object_world)(self.raw) };
        (!world.is_null()).then_some(unsafe { Self::from_raw(world) })
    }

    /// 短名称。
    pub fn name(self) -> Option<String> {
        let reflection = binds::reflection()?;
        copy_utf8(|out, capacity| {
            // SAFETY: 宿主将名称拷贝到调用方提供的缓冲区。
            unsafe { (reflection.copy_object_name)(self.raw, out, capacity) }
        })
    }

    /// 完整对象路径。
    pub fn path_name(self) -> Option<String> {
        let reflection = binds::reflection()?;
        copy_utf8(|out, capacity| {
            // SAFETY: 与 `name` 相同。
            unsafe { (reflection.copy_object_path_name)(self.raw, out, capacity) }
        })
    }

    /// 类显示名。
    pub fn display_name(self) -> Option<String> {
        let reflection = binds::reflection()?;
        copy_utf8(|out, capacity| {
            // SAFETY: 与 `name` 相同。
            unsafe { (reflection.copy_object_display_name)(self.raw, out, capacity) }
        })
    }

    /// 对象是否属于 `class_path` 或其子类。
    pub fn is_a(self, class_path: &str) -> bool {
        let Some(reflection) = binds::reflection() else {
            return false;
        };
        let Ok(class_path) = CString::new(class_path) else {
            return false;
        };

        // SAFETY: 路径以 NUL 结尾，且在调用期间保持有效。
        unsafe { (reflection.is_object_a)(self.raw, class_path.as_ptr()) }
    }

    /// 创建一个新的对象实例。
    pub fn new_object(class_path: &str, outer: Option<Self>, name: Option<&str>) -> Option<Self> {
        let reflection = binds::reflection()?;
        let class_path = CString::new(class_path).ok()?;
        let name = name.map(CString::new).transpose().ok()?;

        // SAFETY: 可选的名称指针在调用期间有效。
        let object = unsafe {
            (reflection.new_object)(
                class_path.as_ptr(),
                outer.map_or(ptr::null_mut(), |value| value.raw),
                name.as_ref().map_or(ptr::null(), |value| value.as_ptr()),
            )
        };
        (!object.is_null()).then_some(unsafe { Self::from_raw(object) })
    }

    /// 复制一个对象。
    pub fn duplicate(self, outer: Option<Self>, name: Option<&str>) -> Option<Self> {
        let reflection = binds::reflection()?;
        let name = name.map(CString::new).transpose().ok()?;

        // SAFETY: 可选的名称指针在调用期间有效。
        let object = unsafe {
            (reflection.duplicate_object)(
                self.raw,
                outer.map_or(ptr::null_mut(), |value| value.raw),
                name.as_ref().map_or(ptr::null(), |value| value.as_ptr()),
            )
        };
        (!object.is_null()).then_some(unsafe { Self::from_raw(object) })
    }

    /// 按资产路径加载对象；兼容包装，内部保留具体错误分类；公开签名不变。
    pub fn load(path: &str) -> Option<Self> {
        Self::try_load(path).ok()
    }

    /// 按资产路径加载对象；空路径、非法 UTF-8、缺少绑定或未找到时返回具体错误。
    pub(crate) fn try_load(path: &str) -> ScriptResult<Self> {
        let target = format!("object path '{path}'");
        if path.is_empty() {
            return Err(ScriptError::new(ScriptErrorCode::InvalidArgument)
                .with_context("object path is empty")
                .with_target(target, "load"));
        }
        if path.as_bytes().contains(&0) {
            return Err(ScriptError::new(ScriptErrorCode::InvalidUtf8)
                .with_context("object path contains NUL")
                .with_target(target, "load"));
        }
        let reflection = binds::reflection().ok_or_else(|| {
            ScriptError::new(ScriptErrorCode::BindingsUnavailable)
                .with_context("reflection bindings unavailable")
                .with_target(target.clone(), "load")
        })?;
        let path = CString::new(path).map_err(|_| {
            ScriptError::new(ScriptErrorCode::InvalidUtf8)
                .with_context("object path contains NUL")
                .with_target(target.clone(), "load")
        })?;

        // SAFETY: 路径以 NUL 结尾，且在加载期间保持有效。
        let object = unsafe { (reflection.load_object)(path.as_ptr()) };
        if object.is_null() {
            return Err(ScriptError::new(ScriptErrorCode::NotFound)
                .with_context("object path could not be resolved")
                .with_target(target, "load"));
        }
        // SAFETY: 非空指针由宿主返回；指针不取得所有权。
        Ok(unsafe { Self::from_raw(object) })
    }

    /// 按资产路径加载类；兼容包装，内部保留具体错误分类。
    pub fn load_class(path: &str) -> Option<Self> {
        Self::try_load_class(path).ok()
    }

    /// 按资产路径加载类；空路径、非法 UTF-8、缺少绑定或未找到时返回具体错误。
    pub(crate) fn try_load_class(path: &str) -> ScriptResult<Self> {
        let target = format!("class path '{path}'");
        if path.is_empty() {
            return Err(ScriptError::new(ScriptErrorCode::InvalidArgument)
                .with_context("class path is empty")
                .with_target(target, "load_class"));
        }
        if path.as_bytes().contains(&0) {
            return Err(ScriptError::new(ScriptErrorCode::InvalidUtf8)
                .with_context("class path contains NUL")
                .with_target(target, "load_class"));
        }
        let reflection = binds::reflection().ok_or_else(|| {
            ScriptError::new(ScriptErrorCode::BindingsUnavailable)
                .with_context("reflection bindings unavailable")
                .with_target(target.clone(), "load_class")
        })?;
        let path = CString::new(path).map_err(|_| {
            ScriptError::new(ScriptErrorCode::InvalidUtf8)
                .with_context("class path contains NUL")
                .with_target(target.clone(), "load_class")
        })?;

        // SAFETY: 与 `try_load` 相同。
        let class = unsafe { (reflection.load_class)(path.as_ptr()) };
        if class.is_null() {
            return Err(ScriptError::new(ScriptErrorCode::NotFound)
                .with_context("class path could not be resolved")
                .with_target(target, "load_class"));
        }
        // SAFETY: 非空指针由宿主返回；指针不取得所有权。
        Ok(unsafe { Self::from_raw(class) })
    }

    /// 销毁对象；仅在游戏线程上调用。
    pub fn destroy(self) -> bool {
        let Some(reflection) = binds::reflection() else {
            return false;
        };

        // SAFETY: `self` 是存活的引擎对象。
        unsafe { (reflection.destroy_object)(self.raw) }
    }

    /// 当前线程是否为游戏线程。
    pub fn is_game_thread() -> bool {
        binds::reflection().is_some_and(|reflection| {
            // SAFETY: 该绑定没有参数且不取得所有权。
            unsafe { (reflection.is_game_thread)() }
        })
    }
}

impl core::fmt::Debug for ObjectPtr {
    fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        if self.raw.is_null() {
            formatter.write_str("ObjectPtr(null)")
        } else {
            write!(formatter, "ObjectPtr({:p})", self.raw)
        }
    }
}

impl PartialEq for ObjectPtr {
    fn eq(&self, other: &Self) -> bool {
        self.raw == other.raw
    }
}

impl Eq for ObjectPtr {}

impl PartialOrd for ObjectPtr {
    fn partial_cmp(&self, other: &Self) -> Option<core::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for ObjectPtr {
    fn cmp(&self, other: &Self) -> core::cmp::Ordering {
        (self.raw as usize).cmp(&(other.raw as usize))
    }
}

impl core::hash::Hash for ObjectPtr {
    fn hash<H: core::hash::Hasher>(&self, state: &mut H) {
        (self.raw as usize).hash(state);
    }
}

fn copy_utf8(read: impl Fn(*mut c_char, i32) -> i32) -> Option<String> {
    let needed = read(ptr::null_mut(), 0);
    if needed < 0 {
        return None;
    }

    let capacity = needed.checked_add(1)?;
    let mut buffer = vec![0u8; capacity as usize];
    let written = read(buffer.as_mut_ptr().cast(), capacity);
    if !(0..capacity).contains(&written) {
        return None;
    }

    buffer.truncate(written as usize);
    String::from_utf8(buffer).ok()
}

/// 由对象路径解析类。
pub(crate) fn find_class(reflection: &ReflectionBinds, class_path: &str) -> Option<*mut c_void> {
    let class = marshal::with_utf8(class_path, |path| {
        // SAFETY: 路径以 NUL 结尾，且在本次调用期间保持有效。
        unsafe { (reflection.find_class)(path.as_ptr()) }
    })?;
    (!class.is_null()).then_some(class)
}

/// 已解析的引擎函数及其参数偏移。
#[derive(Clone, Copy)]
pub struct FunctionLayout {
    class: *mut c_void,
    function: *mut c_void,
    generation: u64,
    shape: FrameShape,
    offsets: [i32; MAX_PARAMS],
    class_name: &'static str,
    function_name: &'static str,
}

// SAFETY: 缓存仅复制不透明句柄，不延长 UE 对象寿命。解引用由宿主在游戏线程
// 完成；使用前必须检查反射世代。不要把锁或对缓存项的引用带入宿主调用。
unsafe impl Send for FunctionLayout {}
unsafe impl Sync for FunctionLayout {}

/// 未启用帧复用时的旧式布局缓存容量上界。
const MAX_LEGACY_LAYOUTS: usize = 256;

/// 旧缓存条目同时固定反射绑定身份与布局世代；命中前两者都必须匹配。
#[derive(Clone, Copy)]
struct LegacyEntry {
    identity: usize,
    layout: FunctionLayout,
}

type LayoutKey = (String, String, Vec<String>, Vec<u8>);
type LayoutCache = Mutex<BTreeMap<LayoutKey, LegacyEntry>>;

fn layout_cache() -> &'static LayoutCache {
    static CACHE: OnceLock<LayoutCache> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(BTreeMap::new()))
}

/// 只在反射绑定身份与布局世代同时匹配时返回缓存布局。
fn legacy_cache_get(
    cache: &BTreeMap<LayoutKey, LegacyEntry>,
    identity: usize,
    generation: u64,
    key: &LayoutKey,
) -> Option<FunctionLayout> {
    let entry = cache.get(key)?;
    (entry.identity == identity && entry.layout.generation == generation).then_some(entry.layout)
}

/// 固定容量内保留多个绑定身份或世代的条目；命中时按两者过滤，容量满时整体清空。
///
/// 不做偏序清理：其它身份或世代的条目不会被本次写入误删，但它们永远不会被
/// 当作命中返回。这里不保存任何 UE 对象地址，也不延长缓存的生存期。
fn legacy_cache_put(
    cache: &mut BTreeMap<LayoutKey, LegacyEntry>,
    identity: usize,
    key: LayoutKey,
    layout: FunctionLayout,
) {
    if cache.len() >= MAX_LEGACY_LAYOUTS && !cache.contains_key(&key) {
        cache.clear();
    }
    cache.insert(
        key,
        LegacyEntry {
            identity,
            layout,
        },
    );
}

fn layout_key(class: &str, function: &str, names: &[&str], directions: &[u8]) -> LayoutKey {
    (
        class.into(),
        function.into(),
        names.iter().map(|name| (*name).into()).collect(),
        directions.to_vec(),
    )
}

fn host_reflection_generation(reflection: &ReflectionBinds) -> Option<u64> {
    // The host generation counter is game-thread-only. Shutdown bars further
    // lookups, but Drop must still hand back any token already issued.
    if crate::shutdown_requested() || !unsafe { (reflection.is_game_thread)() } {
        return None;
    }
    // SAFETY: The host reserves zero and invalidates its frame registry on every bump.
    NonZeroU64::new(unsafe { (reflection.get_reflection_generation)() }).map(NonZeroU64::get)
}

/// 读取当前宿主反射世代；仅在游戏线程且反射绑定可用时返回。
///
/// 生成的函数跳板在入口处记录该值，并在函数体返回后、发布任何参数或
/// 返回值之前再次读取。两次不一致说明调用期间发生了 reinstance、蓝图
/// 重编译、GC 或模块生命周期变化，此时不得把 Rust 结果写入已失效的帧。
///
/// `None` 表示模块已关闭、错线程、无有效世代或缺少绑定；此时跳板保持原有
/// 失败路径，由各写入辅助函数自行拒绝。
#[must_use]
pub fn reflection_generation() -> Option<u64> {
    binds::reflection().and_then(host_reflection_generation)
}

const PARAM_FLAG_FOUND: u32 = 16;

/// 将宿主 `CPF_OutParm`/`CPF_ReferenceParm`/`CPF_ConstParm` 标志归一化为生成器方向码。
fn direction_from_flags(flags: u32) -> Option<u8> {
    if flags & PARAM_FLAG_FOUND == 0 || flags & 8 != 0 {
        return None;
    }
    Some(sys::ue_param_direction(flags & 1 != 0, flags & 2 != 0, flags & 4 != 0))
}

/// 核对具名参数的实际反射方向；没有方向约束的布局不需要查询绑定。
fn validate_param_directions(
    get_flags: Option<binds::keyed::Bind_UReflection::GetParamFlagsFn>,
    function: *mut c_void,
    names: &[&str],
    expected: &[u8],
) -> bool {
    if expected.is_empty() {
        return true;
    }
    if names.len() != expected.len() {
        return false;
    }
    let Some(get_flags) = get_flags else {
        crate::log_error(
            "engine: Bind_UReflection.GetParamFlags unavailable for direction-checked layout",
        );
        return false;
    };
    for (name, expected) in names.iter().zip(expected) {
        let Some(flags) = marshal::with_utf8(name, |name| {
            // SAFETY: 函数与名称由当前布局解析持有；宿主在游戏线程读取反射标志。
            unsafe { get_flags(function, name.as_ptr()) }
        }) else {
            return false;
        };
        if direction_from_flags(flags) != Some(*expected) {
            crate::log_error(&format!(
                "engine: parameter '{name:?}' direction mismatch (flags {flags:#x}, expected {expected})"
            ));
            return false;
        }
    }
    true
}

fn validate_indexed_param_directions(
    get_flags: Option<binds::keyed::Bind_UReflection::GetParamFlagsFn>,
    get_indexed_offset: impl Fn(*mut c_void, i32) -> i32,
    function: *mut c_void,
    names: &[&str],
    expected: &[u8],
    offsets: &[i32],
) -> bool {
    if names.len() != expected.len()
        || names.len() != offsets.len()
        || !validate_param_directions(get_flags, function, names, expected)
    {
        return false;
    }
    for (index, &offset) in offsets.iter().enumerate() {
        if get_indexed_offset(function, index as i32) != offset {
            crate::log_error(&format!(
                "engine: parameter '{}' does not match delegate slot {index}",
                names[index]
            ));
            return false;
        }
    }
    true
}

impl FunctionLayout {
    /// 解析 `class_path` 与 `function_name`，以及具名参数（按声明顺序）的偏移。
    ///
    /// 缓存按宿主反射世代失效；蓝图重编译、reinstance、热重载或模块
    /// 生命周期变化后，旧计划不会被继续使用。
    pub fn resolve(
        class_path: &'static str,
        function_name: &'static str,
        param_names: &[&str],
    ) -> Option<Self> {
        Self::resolve_impl(class_path, function_name, param_names, &[])
    }

    /// 解析布局并核对宿主参数方向。
    ///
    /// `directions` 使用生成器编码：0 输入、1 纯输出、2 引用、3 只读引用。
    /// 非空的 `directions` 要求宿主提供 `GetParamFlags`，否则拒绝布局。
    pub fn resolve_with_directions(
        class_path: &'static str,
        function_name: &'static str,
        param_names: &[&str],
        directions: &[u8],
    ) -> Option<Self> {
        if directions.len() != param_names.len() {
            return None;
        }
        Self::resolve_impl(class_path, function_name, param_names, directions)
    }

    fn resolve_impl(
        class_path: &'static str,
        function_name: &'static str,
        param_names: &[&str],
        directions: &[u8],
    ) -> Option<Self> {
        let reflection = binds::reflection()?;
        let generation = host_reflection_generation(reflection)?;
        let query = reuse::Query::new(
            reflection,
            generation,
            (class_path, function_name),
            param_names,
            directions,
        );
        let legacy_key = (!reuse::enabled())
            .then(|| layout_key(class_path, function_name, param_names, directions));
        let identity = ptr::from_ref(reflection).addr();
        let cached = match &legacy_key {
            Some(key) => layout_cache()
                .lock()
                .ok()
                .and_then(|cache| legacy_cache_get(&cache, identity, generation, key)),
            None => query.lookup(),
        };
        if let Some(layout) = cached {
            return Some(layout);
        }

        let Some(layout) = Self::resolve_uncached(
            reflection,
            generation,
            class_path,
            function_name,
            param_names,
            directions,
        ) else {
            crate::log_error(&format!(
                "engine: rejected {class_path}.{function_name} with parameters {param_names:?} and directions {directions:?}"
            ));
            crate::report_error_structured(
                sys::ERROR_CODE_LAYOUT_REJECTED,
                sys::ERROR_CATEGORY_CALL,
                "engine call layout rejected",
                &format!(
                    "target={class_path}; member={function_name}; params={param_names:?}; directions={directions:?}"
                ),
            );
            return None;
        };
        if let Some(key) = legacy_key {
            if let Ok(mut cache) = layout_cache().lock() {
                legacy_cache_put(&mut cache, identity, key, layout);
            }
        } else {
            query.insert(layout);
        }
        Some(layout)
    }

    fn resolve_uncached(
        reflection: &ReflectionBinds,
        generation: u64,
        class_path: &'static str,
        function_name: &'static str,
        param_names: &[&str],
        directions: &[u8],
    ) -> Option<Self> {
        let class = find_class(reflection, class_path)?;
        // Loading the class can reenter Rust or replace reflection. Do not use
        // or cache a handle resolved across that boundary, even on a cold miss.
        if host_reflection_generation(reflection)? != generation {
            return None;
        }
        let function = marshal::with_utf8(function_name, |name| {
            // SAFETY: 类有效，且名称在调用期间以 NUL 结尾。
            unsafe { (reflection.find_function)(class, name.as_ptr()) }
        })?;
        if function.is_null() || host_reflection_generation(reflection)? != generation {
            return None;
        }

        // SAFETY: Both handles were resolved in the current generation.
        let layout = unsafe {
            Self::for_function_named(class, function, param_names, class_path, function_name)
        }?;
        if layout.generation != generation
            || !validate_param_directions(
                reflection.get_param_flags,
                function,
                param_names,
                directions,
            )
            || host_reflection_generation(reflection)? != generation
        {
            return None;
        }
        Some(layout)
    }

    /// 解析已取得的 UFunction 及其具名参数偏移。
    ///
    /// # Safety
    /// `class` 与 `function` 必须是宿主拥有的存活反射对象，且 `function`
    /// 属于 `class`。
    pub unsafe fn for_function(
        class: *mut c_void,
        function: *mut c_void,
        param_names: &[&str],
    ) -> Option<Self> {
        // SAFETY: Forwarded from the caller.
        unsafe {
            Self::for_function_named(class, function, param_names, "<reflection>", "<function>")
        }
    }

    unsafe fn for_function_named(
        class: *mut c_void,
        function: *mut c_void,
        param_names: &[&str],
        class_name: &'static str,
        function_name: &'static str,
    ) -> Option<Self> {
        let reflection = binds::reflection()?;
        let generation = host_reflection_generation(reflection)?;
        if class.is_null() || function.is_null() {
            return None;
        }

        // SAFETY: The caller supplies a live UFunction, and we are on the game thread.
        let (shape, offsets) = unsafe { describe_frame(function, Some(param_names)) }?;
        if host_reflection_generation(reflection)? != generation {
            return None;
        }
        Some(Self {
            class,
            function,
            generation,
            shape,
            offsets,
            class_name,
            function_name,
        })
    }

    /// 返回值的偏移；没有返回槽时为 -1。
    pub const fn return_offset(&self) -> i32 {
        self.shape.return_offset
    }

    /// 解析时的规范类路径。
    pub const fn class_name(&self) -> &'static str {
        self.class_name
    }

    /// 解析时的函数名称。
    pub const fn function_name(&self) -> &'static str {
        self.function_name
    }

    /// 已解析参数的数量。
    pub fn parameter_count(&self) -> usize {
        self.offsets.iter().take_while(|&&offset| offset >= 0).count()
    }

    /// 第 `index` 个参数的偏移；未解析时为 -1。
    pub fn offset(&self, index: usize) -> i32 {
        self.offsets.get(index).copied().unwrap_or(-1)
    }

    /// 用已解析的布局核对宿主参数方向；不重新查找类或函数。
    ///
    /// 方向码与生成器一致：0 输入、1 纯输出、2 引用、3 只读引用。
    /// 缺少 `GetParamFlags` 绑定、布局世代过期或任一方向不匹配时返回 `false`。
    pub fn validate_parameter_directions(&self, param_names: &[&str], directions: &[u8]) -> bool {
        if directions.len() != param_names.len() {
            return false;
        }
        let Some(reflection) = binds::reflection() else {
            return false;
        };
        if host_reflection_generation(reflection) != Some(self.generation) {
            return false;
        }
        if !validate_param_directions(
            reflection.get_param_flags,
            self.function,
            param_names,
            directions,
        ) {
            return false;
        }
        host_reflection_generation(reflection) == Some(self.generation)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct FrameShape {
    size: i32,
    alignment: i32,
    return_offset: i32,
}

const FRAME_HEADER_WORDS: usize = 3;

fn decode_frame(
    out: &[i32; FRAME_HEADER_WORDS + MAX_PARAMS],
    count: usize,
) -> Option<(FrameShape, [i32; MAX_PARAMS])> {
    let shape = FrameShape {
        size: out[0],
        alignment: out[1],
        return_offset: out[2],
    };
    shape.allocation()?;
    if shape.return_offset != -1 && !(0..shape.size).contains(&shape.return_offset) {
        return None;
    }
    let mut offsets = [-1; MAX_PARAMS];
    let mut previous = -1;
    let named = out.get(FRAME_HEADER_WORDS..FRAME_HEADER_WORDS.checked_add(count)?)?;
    for (slot, &offset) in offsets.iter_mut().zip(named) {
        if !(0..shape.size).contains(&offset) || offset <= previous || offset == shape.return_offset
        {
            return None;
        }
        previous = offset;
        *slot = offset;
    }
    Some((shape, offsets))
}

// The caller supplies a live UFunction on the game thread.
unsafe fn describe_frame(
    function: *mut c_void,
    names: Option<&[&str]>,
) -> Option<(FrameShape, [i32; MAX_PARAMS])> {
    let describe = binds::call_frame()?;
    let count = names.map_or(0, |names| names.len());
    if count > MAX_PARAMS {
        return None;
    }
    let mut out = [-1; FRAME_HEADER_WORDS + MAX_PARAMS];
    let status = marshal::with_names(names.unwrap_or_default(), |pointers| {
        // SAFETY: Names and output are live through this call; count bounds the host writes.
        unsafe {
            describe(
                function.cast_const(),
                pointers,
                names.map_or(-1, |_| count as i32),
                out.as_mut_ptr(),
            )
        }
    })?;
    if status != 0 {
        crate::log_error(&format!(
            "engine: checked frame query rejected {function:?} (status {status})"
        ));
        return None;
    }
    decode_frame(&out, count)
}

impl FrameShape {
    /// `decode_frame` also rejects malformed return offsets before allocation.
    fn matches_return_presence(self, has_return: bool) -> bool {
        if has_return {
            (0..self.size).contains(&self.return_offset)
        } else {
            self.return_offset == -1
        }
    }

    fn allocation(self) -> Option<Layout> {
        // UE receives a valid aligned address even when ParmsSize is zero.
        Layout::from_size_align(
            usize::try_from(self.size).ok()?.max(1),
            usize::try_from(self.alignment).ok()?,
        )
        .ok()
    }
}

// Only these exact Rust types may be copied out of initialized host storage.
// They have no padding and every bit pattern is valid. Copy alone proves neither.
fn raw_scalar_kind<T: 'static>() -> Option<OwnedSlotKind> {
    let ty = TypeId::of::<T>();
    macro_rules! kinds {
        ($($rust:ty => $kind:ident),+ $(,)?) => {
            $(if ty == TypeId::of::<$rust>() {
                return Some(OwnedSlotKind::$kind);
            })+
        };
    }
    kinds! {
        i8 => I8, u8 => U8, i16 => I16, u16 => U16, i32 => I32, u32 => U32,
        i64 => I64, u64 => U64, f32 => F32, f64 => F64,
    }
    None
}

/// 单次调用的宿主所有参数帧。失效后不可访问；仅在游戏线程上使用和释放。
pub struct CallBuffer {
    function: *mut c_void,
    generation: u64,
    shape: FrameShape,
    params: ptr::NonNull<u8>,
    id: NonZeroU64,
    class_name: &'static str,
    function_name: &'static str,
    release: binds::ReleaseOwnedCallFrame,
    live: OwnedCallFrameLive,
    slot_width: OwnedCallFrameSlotWidth,
    _game_thread_only: PhantomData<Rc<()>>,
}

impl CallBuffer {
    /// 为 `layout` 分配并初始化参数缓冲区。
    pub fn new(layout: &FunctionLayout) -> Option<Self> {
        let reflection = binds::reflection()?;
        if host_reflection_generation(reflection)? != layout.generation {
            crate::log_error(&format!(
                "engine: {}.{} frame rejected: reflection generation changed",
                layout.class_name, layout.function_name
            ));
            return None;
        }
        // SAFETY: The layout was validated in the current generation.
        let frame = unsafe {
            Self::allocate_named(
                layout.function,
                layout.generation,
                layout.shape,
                layout.class_name,
                layout.function_name,
            )
        };
        if frame.is_none() {
            crate::log_error(&format!(
                "engine: {}.{} frame rejected by host (size {}, alignment {}); rebuild the Rureal host if the owned-frame ABI is missing",
                layout.class_name, layout.function_name, layout.shape.size, layout.shape.alignment
            ));
        }
        frame
    }

    /// Allocate a generated forward call frame and check all expected container slots
    /// before exposing it to argument writers. Indices exclude the return slot, which
    /// uses `-1`. A missing live matcher is a failed check, not an empty container.
    #[doc(hidden)]
    pub fn new_with_containers(
        layout: &FunctionLayout,
        slots: &[(i32, (u32, u32, u32))],
    ) -> Option<Self> {
        let frame = Self::new(layout)?;
        frame.check_container_slots(slots)?;
        Some(frame)
    }

    fn check_container_slots(&self, slots: &[(i32, (u32, u32, u32))]) -> Option<()> {
        for &(index, kinds) in slots {
            if !self.container_matches(index, kinds) {
                let slot = if index == -1 {
                    "return slot".to_owned()
                } else {
                    format!("parameter at index {index}")
                };
                crate::log_error(&format!(
                    "engine: {}.{} {slot}: container slot mismatch or live matcher unavailable (expected {kinds:?})",
                    self.class_name, self.function_name
                ));
                return None;
            }
        }
        Some(())
    }

    /// 为原始 UFunction 分配并初始化参数缓冲区。
    ///
    /// 委派签名等由宿主解析、但没有类包装的函数使用此入口。
    ///
    /// # Safety
    /// `function` 必须是宿主拥有的存活 UFunction，且其参数大小与
    /// `parms_size` 一致。
    pub unsafe fn for_function(function: *mut c_void, parms_size: i32) -> Option<Self> {
        unsafe { Self::for_function_impl(function, parms_size, None) }.map(|(call, _)| call)
    }

    /// The same live-function requirement as `for_function` applies. The offsets
    /// come from the named description after checking them against the indexed layout.
    pub(crate) unsafe fn for_indexed_signature(
        function: *mut c_void,
        parms_size: i32,
        names: &[&str],
        directions: &[u8],
        has_return: bool,
    ) -> Option<(Self, [i32; MAX_PARAMS])> {
        unsafe {
            Self::for_function_impl(function, parms_size, Some((names, directions, has_return)))
        }
    }

    unsafe fn for_function_impl(
        function: *mut c_void,
        parms_size: i32,
        signature: Option<(&[&str], &[u8], bool)>,
    ) -> Option<(Self, [i32; MAX_PARAMS])> {
        let reflection = binds::reflection()?;
        let generation = host_reflection_generation(reflection)?;
        if function.is_null() {
            return None;
        }
        // Named description checks the complete non-return parameter list, even when empty.
        // SAFETY: The caller supplies a live UFunction on the game thread.
        let (shape, offsets) =
            unsafe { describe_frame(function, signature.map(|(names, _, _)| names)) }?;
        if shape.size != parms_size || host_reflection_generation(reflection)? != generation {
            return None;
        }
        if let Some((names, directions, has_return)) = signature
            && (!shape.matches_return_presence(has_return)
                || !validate_indexed_param_directions(
                    reflection.get_param_flags,
                    |function, index| cell::param_offset(reflection, function, index),
                    function,
                    names,
                    directions,
                    &offsets[..names.len()],
                ))
        {
            return None;
        }
        let call = unsafe {
            Self::allocate_named(function, generation, shape, "<reflection>", "<function>")
        }?;
        Some((call, offsets))
    }

    unsafe fn allocate_named(
        function: *mut c_void,
        generation: u64,
        shape: FrameShape,
        class_name: &'static str,
        function_name: &'static str,
    ) -> Option<Self> {
        let owned = binds::owned_call_frames()?;
        let allocation = shape.allocation()?;
        if reflection_generation()? != generation {
            return None;
        }
        let mut id = 0;
        // SAFETY: This function is live in the checked generation on the game thread.
        let params = unsafe { (owned.create)(function, shape.size, shape.alignment, &mut id) };
        let id = NonZeroU64::new(id)?;
        let Some(params) = ptr::NonNull::new(params.cast::<u8>())
            .filter(|address| (address.as_ptr().addr() & (allocation.align() - 1)) == 0)
        else {
            // SAFETY: A nonzero token belongs to the creating host, even on malformed output.
            unsafe { (owned.release)(id.get()) };
            return None;
        };
        let frame = Self {
            function,
            generation,
            shape,
            params,
            id,
            class_name,
            function_name,
            release: owned.release,
            live: owned.live,
            slot_width: owned.slot_width,
            _game_thread_only: PhantomData,
        };
        frame.is_current().then_some(frame)
    }

    /// Borrow the base address for immediate use by a synchronous legacy binding.
    /// The liveness check is a snapshot; it does not pin the frame across callbacks.
    pub(crate) fn raw_params(&mut self) -> Option<*mut u8> {
        self.is_current().then(|| self.base())
    }

    pub(crate) fn is_current(&self) -> bool {
        binds::reflection().is_some_and(|reflection| self.is_live(reflection))
    }

    // Token-bearing slot operations do their own host-side liveness check.
    fn generation_matches(&self) -> bool {
        binds::reflection().and_then(host_reflection_generation) == Some(self.generation)
    }

    fn is_live(&self, reflection: &ReflectionBinds) -> bool {
        if self.function.is_null()
            || host_reflection_generation(reflection) != Some(self.generation)
        {
            return false;
        }
        // SAFETY: The host only compares the address and function against the token.
        unsafe {
            (self.live)(self.id.get(), self.base_const().cast(), self.function.cast_const()) == 1
        }
    }

    fn base(&mut self) -> *mut u8 {
        self.params.as_ptr()
    }

    fn base_const(&self) -> *const u8 {
        self.params.as_ptr().cast_const()
    }

    /// Match the live frame's container slot without reading its value. Neither
    /// an empty write nor a zero length from a legacy reader proves the slot type.
    pub(crate) fn container_matches(&self, index: i32, kinds: (u32, u32, u32)) -> bool {
        let Some(check) = binds::owned_frame_container_match() else {
            return false;
        };
        if !self.generation_matches() {
            return false;
        }
        let (kind, first, second) = kinds;
        // SAFETY: The host checks the token and address before using its own frame metadata.
        unsafe {
            check(
                self.id.get(),
                self.base_const().cast(),
                index,
                kind as i32,
                first as i32,
                second as i32,
            ) == 1
        }
    }

    pub(crate) fn described_return_offset(&self) -> i32 {
        self.shape.return_offset
    }

    pub(crate) fn bool_slot_accessible(&self, offset: i32, read: bool, write: bool) -> bool {
        match self.bool_slot_kind(offset) {
            Some(OwnedSlotKind::Bool) => true,
            Some(OwnedSlotKind::BoolBitfield) => binds::reflection().is_some_and(|reflection| {
                (!read || reflection.read_frame_bool.is_some())
                    && (!write || reflection.write_frame_bool.is_some())
            }),
            _ => false,
        }
    }

    pub(crate) fn reference_slot_matches(
        &self,
        offset: i32,
        kind: OwnedSlotKind,
        expected_path: &str,
        read: bool,
        write: bool,
    ) -> bool {
        let Some(reflection) = binds::reflection() else {
            return false;
        };
        let Some(matches) = reflection.match_frame_reference else {
            return false;
        };
        if read && reflection.read_frame_reference.is_none() {
            return false;
        }
        let script_kind = match kind {
            OwnedSlotKind::Object | OwnedSlotKind::Class => {
                if (write && reflection.validate_frame_object.is_none())
                    || self.object_slot_kind(offset) != Some(kind)
                {
                    return false;
                }
                if kind == OwnedSlotKind::Class {
                    sys::SCRIPT_TYPE_CLASS
                } else {
                    sys::SCRIPT_TYPE_OBJECT
                }
            }
            OwnedSlotKind::Interface => {
                if (write && reflection.write_frame_interface.is_none())
                    || !self.checked_slot(offset, kind, Some(16))
                {
                    return false;
                }
                sys::SCRIPT_TYPE_INTERFACE
            }
            _ => return false,
        };
        marshal::with_utf8(expected_path, |path| {
            // SAFETY: The host checks the live frame and property metadata, not slot contents.
            unsafe { matches(self.id.get(), self.base_const(), offset, script_kind, path.as_ptr()) }
        })
        .unwrap_or(false)
    }

    pub(crate) fn read_frame_reference(
        &self,
        offset: i32,
        kind: u32,
        path: &str,
    ) -> Option<ObjectPtr> {
        let read = binds::reflection()?.read_frame_reference?;
        if !self.generation_matches() {
            return None;
        }
        let mut id = 0;
        let ok = marshal::with_utf8(path, |path| {
            // SAFETY: The host validates the token, address, slot and value. The path
            // and ID destination are valid throughout the call.
            unsafe { read(self.id.get(), self.base_const(), offset, kind, path.as_ptr(), &mut id) }
        })?;
        ok.then(|| ObjectPtr::from_id(id))
    }

    pub(crate) fn checked_slot(
        &self,
        offset: i32,
        kind: OwnedSlotKind,
        width: Option<usize>,
    ) -> bool {
        if !self.generation_matches() {
            self.log_slot_failure(offset, 0, "reflection generation changed");
            return false;
        }
        self.host_slot_matches(offset, kind, width)
    }

    fn host_slot_matches(&self, offset: i32, kind: OwnedSlotKind, width: Option<usize>) -> bool {
        // The query compares the ID and address against the live frame registry.
        // It does not dereference the Rust-supplied pointer or call back into Rust.
        let actual = unsafe {
            (self.slot_width)(self.id.get(), self.base_const().cast(), offset, kind as i32)
        };
        if actual > 0
            && width.is_none_or(|width| width == actual as usize)
            && self.span_ok(offset, actual as usize)
        {
            return true;
        }
        self.log_slot_failure(offset, actual, "width or span mismatch");
        false
    }

    fn log_slot_failure(&self, offset: i32, code: i32, fallback: &str) {
        let reason = if code == 0 {
            fallback
        } else {
            binds::frame_failure_reason(code).unwrap_or(fallback)
        };
        crate::log_error(&format!(
            "engine: {}.{} frame id {} (size {}, alignment {}) rejected slot {}: {} (code {})",
            self.class_name,
            self.function_name,
            self.id.get(),
            self.shape.size,
            self.shape.alignment,
            offset,
            reason,
            code
        ));
        crate::report_error_structured(
            sys::ERROR_CODE_FRAME_SLOT_REJECTED,
            sys::ERROR_CATEGORY_CALL,
            "engine call frame slot rejected",
            &format!(
                "target={}; member={}; frame={}; offset={offset}; size={}; alignment={}; reason={reason}; code={code}",
                self.class_name,
                self.function_name,
                self.id.get(),
                self.shape.size,
                self.shape.alignment,
            ),
        );
    }

    fn span_ok(&self, offset: i32, size: usize) -> bool {
        usize::try_from(offset)
            .ok()
            .and_then(|offset| offset.checked_add(size))
            .is_some_and(|end| end <= self.shape.size as usize)
    }

    /// Write a primitive numeric value to a slot of the exact same kind and width.
    /// Arbitrary `Copy` structs and other types are not supported.
    pub fn write_struct<T: Copy + 'static>(&mut self, offset: i32, value: &T) -> bool {
        let Some(kind) = raw_scalar_kind::<T>() else {
            return false;
        };
        let size = core::mem::size_of::<T>();
        if !self.checked_slot(offset, kind, Some(size)) {
            return false;
        }

        // SAFETY: The allowlist and host check establish a live, exact-width numeric
        // slot. The Rust primitive has no padding, and the storage does not overlap it.
        unsafe {
            ptr::copy_nonoverlapping(
                value as *const T as *const u8,
                self.base().add(offset as usize),
                size,
            )
        };
        true
    }

    /// Read a primitive numeric value from a slot of the exact same kind and width.
    /// Arbitrary `Copy` structs and other types are not supported.
    pub fn read_struct<T: Copy + 'static>(&self, offset: i32) -> Option<T> {
        let kind = raw_scalar_kind::<T>()?;
        let size = core::mem::size_of::<T>();
        if !self.checked_slot(offset, kind, Some(size)) {
            return None;
        }

        // SAFETY: The host reports initialized storage of the exact numeric kind and
        // width. Every bit pattern is valid for T; read_unaligned needs no Rust alignment.
        Some(unsafe { self.base_const().add(offset as usize).cast::<T>().read_unaligned() })
    }

    /// Check the reflected slot's path and width, not the mirror's field layout.
    fn struct_slot_matches(&self, offset: i32, struct_path: &str, size: usize) -> bool {
        let Some(width) = binds::owned_frame_struct_width() else {
            return false;
        };
        if size == 0 || !self.generation_matches() || !self.span_ok(offset, size) {
            self.log_slot_failure(offset, 0, "frame is stale or struct span is out of range");
            return false;
        }
        let Some(actual) = marshal::with_utf8(struct_path, |path| {
            // SAFETY: The host checks a live idle frame by ID; Params is only compared.
            unsafe {
                width(self.id.get(), self.base_const().cast(), offset, path.as_ptr(), size as i32)
            }
        }) else {
            return false;
        };
        if actual != size as i32 {
            self.log_slot_failure(offset, actual, "struct slot rejected");
            return false;
        }
        self.generation_matches()
    }

    /// Copy a struct mirror into a slot checked for the exact reflected path and width.
    ///
    /// # Safety
    /// If the slot checks succeed, `T` must have the same byte layout as the live
    /// reflected struct, including field offsets and representations. The slot must
    /// support bytewise replacement without violating host invariants or ownership.
    /// `value` must not overlap the slot, and its bytes must be valid and initialized
    /// wherever the host may read them. `Copy` and the slot checks do not prove this.
    pub unsafe fn write_struct_verified<T: Copy>(
        &mut self,
        offset: i32,
        struct_path: &str,
        value: &T,
    ) -> bool {
        let size = core::mem::size_of::<T>();
        if !self.struct_slot_matches(offset, struct_path, size) {
            return false;
        }

        // SAFETY: The checks establish a live, in-bounds slot. The caller guarantees
        // non-overlap and that the mirror can safely replace the slot's bytes.
        unsafe {
            ptr::copy_nonoverlapping(
                value as *const T as *const u8,
                self.base().add(offset as usize),
                size,
            )
        };
        true
    }

    /// Copy a struct mirror out of a slot checked for the exact reflected path and width.
    ///
    /// # Safety
    /// If the slot checks succeed, `T` must have the same byte layout as the live
    /// reflected struct, including field offsets and representations. The slot must
    /// contain initialized bytes wherever `T` requires them, forming a valid `T`
    /// that can be copied out without borrowing or taking ownership of host state.
    /// `Copy` and the slot checks do not prove this.
    pub unsafe fn read_struct_verified<T: Copy>(
        &self,
        offset: i32,
        struct_path: &str,
    ) -> Option<T> {
        let size = core::mem::size_of::<T>();
        if !self.struct_slot_matches(offset, struct_path, size) {
            return None;
        }

        // SAFETY: The checks establish a live, in-bounds slot and the caller guarantees
        // it contains a valid T. read_unaligned does not require Rust alignment.
        Some(unsafe { self.base_const().add(offset as usize).cast::<T>().read_unaligned() })
    }

    /// 写入 f64 参数。
    pub fn write_f64(&mut self, offset: i32, value: f64) -> bool {
        self.write_struct(offset, &value)
    }

    /// 写入 f32 参数。
    pub fn write_f32(&mut self, offset: i32, value: f32) -> bool {
        self.write_struct(offset, &value)
    }

    /// 写入 i32 参数。
    pub fn write_i32(&mut self, offset: i32, value: i32) -> bool {
        self.write_struct(offset, &value)
    }

    /// 写入枚举参数：按宿主反射的属性和元数据验证槽位宽度与枚举值。
    pub fn write_enum(&mut self, offset: i32, value: i64) -> bool {
        let Some(reflection) = binds::reflection() else {
            return false;
        };
        if !self.is_current() {
            return false;
        }
        let Some(params) = self.raw_params() else {
            return false;
        };
        let payload = sys::RsValuePayload {
            bits: value as u64,
            ..sys::RsValuePayload::default()
        };
        cell::frame_write(
            reflection,
            params,
            self.function,
            ptr::null_mut(),
            cell::FRAME_TARGET_PARAM_BY_OFFSET,
            offset,
            -1,
            cell::FRAME_ACCESS_TOP,
            sys::SCRIPT_TYPE_ENUM,
            cell::FRAME_MODE_TOP_ENUM,
            &payload,
        )
    }

    /// 写入 u32 参数。
    pub fn write_u32(&mut self, offset: i32, value: u32) -> bool {
        self.write_struct(offset, &value)
    }

    /// 写入 u8 参数。
    pub fn write_u8(&mut self, offset: i32, value: u8) -> bool {
        self.write_struct(offset, &value)
    }

    /// 写入 i16 参数。
    pub fn write_i16(&mut self, offset: i32, value: i16) -> bool {
        self.write_struct(offset, &value)
    }

    /// 写入 u16 参数。
    pub fn write_u16(&mut self, offset: i32, value: u16) -> bool {
        self.write_struct(offset, &value)
    }

    /// 写入 i64 参数。
    pub fn write_i64(&mut self, offset: i32, value: i64) -> bool {
        self.write_struct(offset, &value)
    }

    /// 写入 u64 参数。
    pub fn write_u64(&mut self, offset: i32, value: u64) -> bool {
        self.write_struct(offset, &value)
    }

    /// 写入 i8 参数。
    pub fn write_i8(&mut self, offset: i32, value: i8) -> bool {
        self.write_struct(offset, &value)
    }

    /// 写入布尔参数。
    pub fn write_bool(&mut self, offset: i32, value: bool) -> bool {
        let kind = self.bool_slot_kind(offset);
        let Some(kind) = kind else {
            return false;
        };
        if let Some(write) = binds::reflection().and_then(|reflection| reflection.write_frame_bool)
        {
            // SAFETY: 宿主校验帧、槽位与偏移后写入取值。
            return unsafe { write(self.id.get(), self.base(), offset, u32::from(value)) };
        }
        if kind != OwnedSlotKind::Bool {
            self.log_slot_failure(offset, 0, "bitfield bool requires the host bool writer");
            return false;
        }

        // SAFETY: The host confirmed a live, one-byte native bool, not a bitfield.
        unsafe { *self.base().add(offset as usize) = u8::from(value) };
        true
    }

    /// Owned frames admit only plain object and class slots.
    pub fn write_object(&mut self, offset: i32, object: ObjectPtr) -> bool {
        if !matches!(
            self.object_slot_kind(offset),
            Some(OwnedSlotKind::Object | OwnedSlotKind::Class)
        ) || !self.generation_matches()
        {
            return false;
        }
        let raw = object.raw_ptr() as usize;
        // SAFETY: The host confirmed an eight-byte plain object/class slot here and
        // the frame is alive, so the aligned pointer write stays in bounds.
        unsafe { ptr::write_unaligned(self.base().add(offset as usize).cast::<usize>(), raw) };
        true
    }

    /// 写入对象/类参数槽，并由宿主核验反射类路径、对象类型与 null 约束。
    ///
    /// 缺少校验绑定时拒绝写入。
    pub fn write_object_checked(
        &mut self,
        offset: i32,
        object: ObjectPtr,
        expected_path: &str,
        is_class: bool,
    ) -> bool {
        let Some(validate) =
            binds::reflection().and_then(|reflection| reflection.validate_frame_object)
        else {
            return false;
        };
        let kind = if is_class {
            sys::SCRIPT_TYPE_CLASS
        } else {
            sys::SCRIPT_TYPE_OBJECT
        };
        if !self.generation_matches() {
            return false;
        }
        let valid = marshal::with_utf8(expected_path, |path| {
            // SAFETY: 帧 id、参数地址与偏移由本帧持有；宿主校验槽位、类路径与对象。
            unsafe {
                validate(self.id.get(), self.base(), offset, kind, path.as_ptr(), object.id())
            }
        });
        if valid != Some(true) {
            return false;
        }
        self.write_object(offset, object)
    }

    /// 读取接口槽的对象句柄；未初始化或旧宿主缺少绑定时返回 `None`。
    pub fn read_interface(&self, offset: i32) -> Option<ObjectPtr> {
        let read = binds::reflection().and_then(|reflection| reflection.read_frame_interface)?;
        if !self.checked_slot(offset, OwnedSlotKind::Interface, Some(16)) {
            return None;
        }
        let mut id = 0u64;
        // SAFETY: 宿主校验帧、接口槽与偏移后写入对象 id。
        if !unsafe { read(self.id.get(), self.base_const().cast_mut(), offset, &mut id) } {
            return None;
        }
        Some(ObjectPtr::from_id(id))
    }

    /// 写入接口槽，并由宿主校验接口路径、对象实现与 null 约束。
    pub fn write_interface_checked(
        &mut self,
        offset: i32,
        object: ObjectPtr,
        expected_path: &str,
    ) -> bool {
        let Some(write) =
            binds::reflection().and_then(|reflection| reflection.write_frame_interface)
        else {
            return false;
        };
        if !self.checked_slot(offset, OwnedSlotKind::Interface, Some(16)) {
            return false;
        }
        marshal::with_utf8(expected_path, |path| {
            // SAFETY: 帧与接口槽已校验；宿主负责写入对象与接口指针。
            unsafe { write(self.id.get(), self.base(), offset, object.id(), path.as_ptr()) }
        })
        .unwrap_or(false)
    }

    fn object_slot_kind(&self, offset: i32) -> Option<OwnedSlotKind> {
        let query = binds::owned_frame_object_kind()?;
        if !self.generation_matches() || !self.span_ok(offset, core::mem::size_of::<usize>()) {
            self.log_slot_failure(offset, 0, "frame is stale or offset is out of range");
            return None;
        }
        // SAFETY: The host classifies an idle frame slot by ID without dereferencing.
        let kind = unsafe { query(self.id.get(), self.base_const().cast(), offset, 0) };
        match kind {
            k if k == OwnedSlotKind::Object as i32 => Some(OwnedSlotKind::Object),
            k if k == OwnedSlotKind::Class as i32 => Some(OwnedSlotKind::Class),
            _ => {
                self.log_slot_failure(offset, kind, "object slot kind mismatch");
                None
            }
        }
    }

    /// 赋值 FString 参数槽。
    pub fn set_string(&mut self, offset: i32, value: &str) -> bool {
        let Some(reflection) = binds::reflection() else {
            return false;
        };
        self.set_utf8_slot(offset, OwnedSlotKind::String, reflection.set_string_param, value)
    }

    /// 赋值 FName 参数槽。
    pub fn set_name(&mut self, offset: i32, value: &str) -> bool {
        let Some(reflection) = binds::reflection() else {
            return false;
        };
        self.set_utf8_slot(offset, OwnedSlotKind::Name, reflection.set_name_param, value)
    }

    /// 赋值 FUtf8String 参数槽。
    pub fn set_utf8_string(&mut self, offset: i32, value: &str) -> bool {
        let Some(reflection) = binds::reflection() else {
            return false;
        };
        self.set_utf8_slot(
            offset,
            OwnedSlotKind::Utf8String,
            reflection.set_utf8_string_param,
            value,
        )
    }

    fn set_utf8_slot(
        &mut self,
        offset: i32,
        kind: OwnedSlotKind,
        setter: unsafe extern "C" fn(*mut u8, *const c_char),
        value: &str,
    ) -> bool {
        marshal::with_utf8(value, |value| {
            if !self.checked_slot(offset, kind, None) || !self.is_current() {
                return false;
            }
            // SAFETY: The host confirmed an initialized slot of the setter's exact kind.
            unsafe { setter(self.base().add(offset as usize), value.as_ptr()) };
            self.is_current()
        })
        .unwrap_or(false)
    }

    /// 读取 FUtf8String 参数槽。
    pub fn read_utf8_string(&self, offset: i32) -> Option<String> {
        let reflection = binds::reflection()?;
        self.read_utf8_slot(offset, OwnedSlotKind::Utf8String, reflection.copy_utf8_string_param)
    }

    /// 读取 FName 参数槽为字符串。
    pub fn read_name(&self, offset: i32) -> Option<String> {
        let reflection = binds::reflection()?;
        self.read_utf8_slot(offset, OwnedSlotKind::Name, reflection.copy_name_param)
    }

    /// 读取 f64 参数。
    pub fn read_f64(&self, offset: i32) -> Option<f64> {
        self.read_struct(offset)
    }

    /// 读取 i16 参数。
    pub fn read_i16(&self, offset: i32) -> Option<i16> {
        self.read_struct(offset)
    }

    /// 读取 u16 参数。
    pub fn read_u16(&self, offset: i32) -> Option<u16> {
        self.read_struct(offset)
    }

    /// 读取 i64 参数。
    pub fn read_i64(&self, offset: i32) -> Option<i64> {
        self.read_struct(offset)
    }

    /// 读取 u64 参数。
    pub fn read_u64(&self, offset: i32) -> Option<u64> {
        self.read_struct(offset)
    }

    /// 读取 i8 参数。
    pub fn read_i8(&self, offset: i32) -> Option<i8> {
        self.read_struct(offset)
    }

    /// 读取 f32 参数。
    pub fn read_f32(&self, offset: i32) -> Option<f32> {
        self.read_struct(offset)
    }

    /// 读取 i32 参数。
    pub fn read_i32(&self, offset: i32) -> Option<i32> {
        self.read_struct(offset)
    }

    /// 读取 u32 参数。
    pub fn read_u32(&self, offset: i32) -> Option<u32> {
        self.read_struct(offset)
    }

    /// 读取 u8 参数。
    pub fn read_u8(&self, offset: i32) -> Option<u8> {
        self.read_struct(offset)
    }

    /// 读取布尔参数。
    pub fn read_bool(&self, offset: i32) -> Option<bool> {
        let kind = self.bool_slot_kind(offset)?;
        if let Some(read) = binds::reflection().and_then(|reflection| reflection.read_frame_bool) {
            let mut value = 0u32;
            // SAFETY: 宿主校验帧、槽位与偏移后写入取值。
            if unsafe { read(self.id.get(), self.base_const().cast_mut(), offset, &mut value) } {
                return Some(value != 0);
            }
            return None;
        }
        if kind != OwnedSlotKind::Bool {
            self.log_slot_failure(offset, 0, "bitfield bool requires the host bool reader");
            return None;
        }

        // SAFETY: The host confirmed a live, one-byte native bool, not a bitfield.
        Some(unsafe { *self.base_const().add(offset as usize) != 0 })
    }

    fn bool_slot_kind(&self, offset: i32) -> Option<OwnedSlotKind> {
        if !self.generation_matches() || !self.span_ok(offset, 1) {
            self.log_slot_failure(offset, 0, "frame is stale or offset is out of range");
            return None;
        }
        // SAFETY: The host classifies idle frame slots by ID without dereferencing.
        let native = unsafe {
            (self.slot_width)(
                self.id.get(),
                self.base_const().cast(),
                offset,
                OwnedSlotKind::Bool as i32,
            )
        };
        if native == 1 {
            return Some(OwnedSlotKind::Bool);
        }
        // SAFETY: Same idle-frame classification for the bitfield kind.
        let bitfield = unsafe {
            (self.slot_width)(
                self.id.get(),
                self.base_const().cast(),
                offset,
                OwnedSlotKind::BoolBitfield as i32,
            )
        };
        if bitfield == 1 {
            return Some(OwnedSlotKind::BoolBitfield);
        }
        self.log_slot_failure(offset, bitfield, "bool slot kind mismatch");
        None
    }

    /// Owned frames admit only plain object and class slots.
    pub fn read_object(&self, offset: i32) -> Option<ObjectPtr> {
        if !matches!(
            self.object_slot_kind(offset),
            Some(OwnedSlotKind::Object | OwnedSlotKind::Class)
        ) || !self.generation_matches()
        {
            return None;
        }
        // SAFETY: The host confirmed an eight-byte plain object/class slot here and
        // the frame is alive.
        let raw =
            unsafe { self.base_const().add(offset as usize).cast::<usize>().read_unaligned() };
        Some(unsafe { ObjectPtr::from_raw(raw as *mut c_void) })
    }

    /// 读取 FString 参数槽为 UTF-8 字符串。
    pub fn read_string(&self, offset: i32) -> Option<String> {
        let reflection = binds::reflection()?;
        self.read_utf8_slot(offset, OwnedSlotKind::String, reflection.copy_string_param)
    }

    fn read_utf8_slot(
        &self,
        offset: i32,
        kind: OwnedSlotKind,
        reader: unsafe extern "C" fn(*const u8, *mut c_char, i32) -> i32,
    ) -> Option<String> {
        if !self.checked_slot(offset, kind, None) || !self.is_current() {
            return None;
        }

        // SAFETY: The host confirmed an initialized slot of the reader's exact kind.
        let slot = unsafe { self.base_const().add(offset as usize) };
        marshal::read_utf8(
            || self.is_current(),
            // SAFETY: The slot stays live between reads; capacity includes the terminator.
            |out, capacity| unsafe { reader(slot, out, capacity) },
        )
    }

    /// 为容器参数访问解析宿主绑定、参数缓冲区与函数。
    fn param_call(&self) -> Option<(&'static ReflectionBinds, *mut u8, *mut c_void)> {
        let reflection = binds::reflection()?;
        if !self.is_live(reflection) {
            return None;
        }

        Some((reflection, self.base_const() as *mut u8, self.function))
    }

    // Mirrors the host frame-cell callback parameter order.
    #[allow(clippy::too_many_arguments)]
    fn param_read_cell_checked(
        &self,
        index: usize,
        entry: i32,
        access: u32,
        kind: u32,
        mode: u32,
        out_text: *mut c_char,
        capacity: i32,
    ) -> ScriptResult<sys::RsValuePayload> {
        let Some((reflection, params, function)) = self.param_call() else {
            return Err(ScriptError::new(ScriptErrorCode::Rejected)
                .with_context("container parameter frame is unavailable"));
        };
        cell::try_frame_read(
            reflection,
            params,
            function,
            ptr::null_mut(),
            cell::FRAME_TARGET_PARAM,
            index as i32,
            entry,
            access,
            kind,
            mode,
            out_text,
            capacity,
        )
    }

    fn param_container_cell_checked(
        &self,
        index: i32,
        op: u32,
        access: u32,
        length: i32,
        key: *const crate::script::ScriptValue,
        value: *const crate::script::ScriptValue,
    ) -> ScriptResult<i32> {
        let Some((reflection, params, function)) = self.param_call() else {
            return Err(ScriptError::new(ScriptErrorCode::Rejected)
                .with_context("container parameter frame is unavailable"));
        };
        let mut count = 0;
        cell::try_frame_container_op(
            reflection,
            params,
            function,
            ptr::null_mut(),
            cell::FRAME_TARGET_PARAM,
            index,
            op,
            access,
            length,
            key,
            value,
            &mut count,
        )?;
        Ok(count)
    }

    fn param_container_number_checked(
        &self,
        index: usize,
        entry: i32,
        kind: u32,
        access: u32,
    ) -> ScriptResult<f64> {
        Ok(self
            .param_read_cell_checked(
                index,
                entry,
                access,
                kind,
                cell::MODE_NUMBER,
                ptr::null_mut(),
                0,
            )?
            .number)
    }

    fn param_container_bits_checked(
        &self,
        index: usize,
        entry: i32,
        kind: u32,
        access: u32,
    ) -> ScriptResult<u64> {
        Ok(self
            .param_read_cell_checked(
                index,
                entry,
                access,
                kind,
                cell::MODE_BITS,
                ptr::null_mut(),
                0,
            )?
            .bits)
    }

    fn param_container_object_checked(
        &self,
        index: usize,
        entry: i32,
        access: u32,
    ) -> ScriptResult<u64> {
        Ok(self
            .param_read_cell_checked(
                index,
                entry,
                access,
                0,
                cell::MODE_OBJECT,
                ptr::null_mut(),
                0,
            )?
            .object_id)
    }

    fn read_text_cell_checked(
        current: impl Fn() -> bool,
        read: impl Fn(*mut c_char, i32) -> ScriptResult<i32>,
    ) -> ScriptResult<String> {
        let failure = core::cell::RefCell::new(None);
        let value = marshal::read_utf8(current, |out, capacity| match read(out, capacity) {
            Ok(length) => length,
            Err(error) => {
                let mut slot = failure.borrow_mut();
                if slot.is_none() {
                    *slot = Some(error);
                }
                -1
            }
        });
        value.ok_or_else(|| {
            failure.into_inner().unwrap_or_else(|| {
                ScriptError::new(ScriptErrorCode::ConversionFailed)
                    .with_context("host returned no decodable container string element")
                    .with_types("String", "host returned no decodable slot value")
            })
        })
    }

    fn param_container_string_checked(
        &self,
        index: usize,
        entry: i32,
        access: u32,
    ) -> ScriptResult<String> {
        let index = i32::try_from(index).map_err(|_| {
            ScriptError::new(ScriptErrorCode::InvalidArgument)
                .with_context("container parameter index exceeds i32")
        })?;
        let Some((reflection, params, function)) = self.param_call() else {
            return Err(ScriptError::new(ScriptErrorCode::Rejected)
                .with_context("container parameter frame is unavailable"));
        };
        Self::read_text_cell_checked(
            || self.is_current(),
            |out, capacity| {
                Ok(cell::try_frame_read(
                    reflection,
                    params,
                    function,
                    ptr::null_mut(),
                    cell::FRAME_TARGET_PARAM,
                    index,
                    entry,
                    access,
                    0,
                    cell::MODE_TEXT,
                    out,
                    capacity,
                )?
                .text_length)
            },
        )
    }

    fn param_write_cell(
        &self,
        index: i32,
        entry: i32,
        access: u32,
        kind: u32,
        mode: u32,
        payload: &sys::RsValuePayload,
    ) -> bool {
        let Some((reflection, params, function)) = self.param_call() else {
            return false;
        };
        cell::frame_write(
            reflection,
            params,
            function,
            ptr::null_mut(),
            cell::FRAME_TARGET_PARAM,
            index,
            entry,
            access,
            kind,
            mode,
            payload,
        )
    }

    fn param_container_cell(
        &self,
        index: i32,
        op: u32,
        access: u32,
        length: i32,
        key: *const crate::script::ScriptValue,
        value: *const crate::script::ScriptValue,
    ) -> (bool, i32) {
        let Some((reflection, params, function)) = self.param_call() else {
            return (false, 0);
        };
        let mut count = 0;
        let ok = cell::frame_container_op(
            reflection,
            params,
            function,
            ptr::null_mut(),
            cell::FRAME_TARGET_PARAM,
            index,
            op,
            access,
            length,
            key,
            value,
            &mut count,
        );
        (ok, count)
    }

    // Mirrors the host return-frame-cell callback parameter order.
    #[allow(clippy::too_many_arguments)]
    fn return_read_cell_checked(
        &self,
        layout: &FunctionLayout,
        entry: i32,
        access: u32,
        kind: u32,
        mode: u32,
        out_text: *mut c_char,
        capacity: i32,
    ) -> ScriptResult<sys::RsValuePayload> {
        let Some((address, function)) = self.return_call(layout) else {
            return Err(ScriptError::new(ScriptErrorCode::Rejected)
                .with_context("container return frame is unavailable"));
        };
        let Some(reflection) = binds::reflection() else {
            return Err(ScriptError::new(ScriptErrorCode::BindingsUnavailable)
                .with_context("reflection bindings unavailable"));
        };
        cell::try_frame_read(
            reflection,
            ptr::null_mut(),
            function,
            address,
            cell::FRAME_TARGET_RETURN,
            0,
            entry,
            access,
            kind,
            mode,
            out_text,
            capacity,
        )
    }

    fn return_container_number_checked(
        &self,
        layout: &FunctionLayout,
        entry: i32,
        kind: u32,
        access: u32,
    ) -> ScriptResult<f64> {
        Ok(self
            .return_read_cell_checked(
                layout,
                entry,
                access,
                kind,
                cell::MODE_NUMBER,
                ptr::null_mut(),
                0,
            )?
            .number)
    }

    fn return_container_bits_checked(
        &self,
        layout: &FunctionLayout,
        entry: i32,
        kind: u32,
        access: u32,
    ) -> ScriptResult<u64> {
        Ok(self
            .return_read_cell_checked(
                layout,
                entry,
                access,
                kind,
                cell::MODE_BITS,
                ptr::null_mut(),
                0,
            )?
            .bits)
    }

    fn return_container_object_checked(
        &self,
        layout: &FunctionLayout,
        entry: i32,
        access: u32,
    ) -> ScriptResult<u64> {
        Ok(self
            .return_read_cell_checked(
                layout,
                entry,
                access,
                0,
                cell::MODE_OBJECT,
                ptr::null_mut(),
                0,
            )?
            .object_id)
    }

    fn return_container_string_checked(
        &self,
        layout: &FunctionLayout,
        entry: i32,
        access: u32,
    ) -> ScriptResult<String> {
        let Some((address, function)) = self.return_call(layout) else {
            return Err(ScriptError::new(ScriptErrorCode::Rejected)
                .with_context("container return frame is unavailable"));
        };
        let Some(reflection) = binds::reflection() else {
            return Err(ScriptError::new(ScriptErrorCode::BindingsUnavailable)
                .with_context("reflection bindings unavailable"));
        };
        Self::read_text_cell_checked(
            || self.is_current(),
            |out, capacity| {
                Ok(cell::try_frame_read(
                    reflection,
                    ptr::null_mut(),
                    function,
                    address,
                    cell::FRAME_TARGET_RETURN,
                    0,
                    entry,
                    access,
                    0,
                    cell::MODE_TEXT,
                    out,
                    capacity,
                )?
                .text_length)
            },
        )
    }

    fn return_container_cell(
        &self,
        layout: &FunctionLayout,
        op: u32,
        access: u32,
        length: i32,
    ) -> (bool, i32) {
        let Some((address, function)) = self.return_call(layout) else {
            return (false, 0);
        };
        let Some(reflection) = binds::reflection() else {
            return (false, 0);
        };
        let mut count = 0;
        let ok = cell::frame_container_op(
            reflection,
            ptr::null_mut(),
            function,
            address,
            cell::FRAME_TARGET_RETURN,
            0,
            op,
            access,
            length,
            ptr::null(),
            ptr::null(),
            &mut count,
        );
        (ok, count)
    }

    /// 读取容器参数的元素数量。
    pub fn param_array_length(&self, index: usize) -> i32 {
        self.param_array_length_checked(index).unwrap_or(0)
    }

    pub(crate) fn param_array_length_checked(&self, index: usize) -> Option<i32> {
        let (ok, count) = self.param_container_cell(
            index as i32,
            cell::FRAME_CONTAINER_OP_LENGTH,
            cell::FRAME_ACCESS_ARRAY,
            0,
            ptr::null(),
            ptr::null(),
        );
        ok.then_some(count)
    }

    /// 调整容器参数的大小。
    pub fn resize_param_array(&mut self, index: usize, length: i32) -> bool {
        self.param_container_cell(
            index as i32,
            cell::FRAME_CONTAINER_OP_RESIZE,
            cell::FRAME_ACCESS_ARRAY,
            length,
            ptr::null(),
            ptr::null(),
        )
        .0
    }

    /// 写入数组元素数值。
    pub fn set_param_array_number(
        &mut self,
        index: usize,
        entry: i32,
        kind: u32,
        value: f64,
    ) -> bool {
        let payload = sys::RsValuePayload {
            number: value,
            ..sys::RsValuePayload::default()
        };
        self.param_write_cell(
            index as i32,
            entry,
            cell::FRAME_ACCESS_ARRAY,
            kind,
            cell::MODE_NUMBER,
            &payload,
        )
    }

    /// 读取数组元素数值。
    pub fn param_array_number(&self, index: usize, entry: i32, kind: u32) -> f64 {
        self.param_array_number_checked(index, entry, kind).unwrap_or(0.0)
    }

    pub(crate) fn param_array_number_checked(
        &self,
        index: usize,
        entry: i32,
        kind: u32,
    ) -> ScriptResult<f64> {
        self.param_container_number_checked(index, entry, kind, cell::FRAME_ACCESS_ARRAY)
    }

    /// 读取数组元素整数的精确载荷。
    pub fn param_array_bits(&self, index: usize, entry: i32, kind: u32) -> u64 {
        self.param_array_bits_checked(index, entry, kind).unwrap_or(0)
    }

    pub(crate) fn param_array_bits_checked(
        &self,
        index: usize,
        entry: i32,
        kind: u32,
    ) -> ScriptResult<u64> {
        self.param_container_bits_checked(index, entry, kind, cell::FRAME_ACCESS_ARRAY)
    }

    /// 写入数组元素整数的精确载荷。
    pub fn set_param_array_bits(
        &mut self,
        index: usize,
        entry: i32,
        kind: u32,
        value: u64,
    ) -> bool {
        let payload = sys::RsValuePayload {
            bits: value,
            ..sys::RsValuePayload::default()
        };
        self.param_write_cell(
            index as i32,
            entry,
            cell::FRAME_ACCESS_ARRAY,
            kind,
            cell::MODE_BITS,
            &payload,
        )
    }

    /// 一次调整数组长度并批量写入数值元素。
    ///
    /// 与逐元素调用不同，这里只在调整长度后取一次帧快照；宿主仍逐项校验
    /// 存活帧、槽位和元素类型。任一项失败即停止，不提交后续元素，也不回滚
    /// 已写入项；调用方必须放弃本帧。`values` 只在本调用期间被读取，不会被
    /// 借出或保存，因此不对宿主存储做零拷贝借用。
    #[must_use]
    pub fn set_param_array_numbers(&mut self, index: usize, kind: u32, values: &[f64]) -> bool {
        let (Ok(slot), Ok(count)) = (i32::try_from(index), i32::try_from(values.len())) else {
            return false;
        };
        if !self.container_matches(slot, (sys::SCRIPT_TYPE_ARRAY, kind, 0))
            || !self.resize_param_array(index, count)
        {
            return false;
        }
        values.iter().enumerate().all(|(entry, value)| {
            self.param_write_cell(
                slot,
                entry as i32,
                cell::FRAME_ACCESS_ARRAY,
                kind,
                cell::MODE_NUMBER,
                &sys::RsValuePayload {
                    number: *value,
                    ..sys::RsValuePayload::default()
                },
            )
        }) && self.is_current()
    }

    /// 一次调整数组长度并批量写入整数位载荷。
    ///
    /// 校验与失败语义同 [`Self::set_param_array_numbers`]。
    #[must_use]
    pub fn set_param_array_bits_bulk(&mut self, index: usize, kind: u32, values: &[u64]) -> bool {
        let (Ok(slot), Ok(count)) = (i32::try_from(index), i32::try_from(values.len())) else {
            return false;
        };
        if !self.container_matches(slot, (sys::SCRIPT_TYPE_ARRAY, kind, 0))
            || !self.resize_param_array(index, count)
        {
            return false;
        }
        values.iter().enumerate().all(|(entry, value)| {
            self.param_write_cell(
                slot,
                entry as i32,
                cell::FRAME_ACCESS_ARRAY,
                kind,
                cell::MODE_BITS,
                &sys::RsValuePayload {
                    bits: *value,
                    ..sys::RsValuePayload::default()
                },
            )
        }) && self.is_current()
    }

    /// 一次调整数组长度并批量写入对象 ID。
    ///
    /// `kind` 必须是实际元素类型（对象、类、接口或相应弱引用）；宿主在调用时
    /// 解析并拒绝失效或类型不符的对象。失败语义同 [`Self::set_param_array_numbers`]。
    #[must_use]
    pub fn set_param_array_objects(&mut self, index: usize, kind: u32, values: &[u64]) -> bool {
        let (Ok(slot), Ok(count)) = (i32::try_from(index), i32::try_from(values.len())) else {
            return false;
        };
        if !self.container_matches(slot, (sys::SCRIPT_TYPE_ARRAY, kind, 0))
            || !self.resize_param_array(index, count)
        {
            return false;
        }
        values.iter().enumerate().all(|(entry, value)| {
            self.param_write_cell(
                slot,
                entry as i32,
                cell::FRAME_ACCESS_ARRAY,
                kind,
                cell::MODE_OBJECT,
                &sys::RsValuePayload {
                    object_id: *value,
                    ..sys::RsValuePayload::default()
                },
            )
        }) && self.is_current()
    }

    /// 把数组数值元素读入调用方提供的连续存储，不新建 `Vec`。
    ///
    /// 返回实际读取的元素数；`None` 表示槽位不匹配、帧已失效、宿主读取失败
    /// 或 `out` 容量不足。容量不足时不截断，也不会用默认值填补剩余元素；
    /// 调用方必须把 `None` 当作失败而不是空数组。输出切片只在本调用期间被
    /// 写入，不持有宿主元素地址。
    #[must_use]
    pub fn param_array_numbers_into(
        &self,
        index: usize,
        kind: u32,
        out: &mut [f64],
    ) -> Option<usize> {
        self.param_array_numbers_into_checked(index, kind, out).ok()
    }

    pub(crate) fn param_array_numbers_into_checked(
        &self,
        index: usize,
        kind: u32,
        out: &mut [f64],
    ) -> ScriptResult<usize> {
        let slot = i32::try_from(index).map_err(|_| {
            ScriptError::new(ScriptErrorCode::InvalidArgument)
                .with_context("array parameter index exceeds i32")
        })?;
        if !self.container_matches(slot, (sys::SCRIPT_TYPE_ARRAY, kind, 0)) {
            return Err(ScriptError::new(ScriptErrorCode::Rejected)
                .with_context("array parameter slot does not match element kind"));
        }
        let length = self.param_container_cell_checked(
            slot,
            cell::FRAME_CONTAINER_OP_LENGTH,
            cell::FRAME_ACCESS_ARRAY,
            0,
            ptr::null(),
            ptr::null(),
        )?;
        let count = usize::try_from(length).map_err(|_| {
            ScriptError::new(ScriptErrorCode::ConversionFailed)
                .with_context("host returned a negative array length")
        })?;
        if count > out.len() {
            return Err(ScriptError::new(ScriptErrorCode::InvalidArgument)
                .with_context("output buffer is smaller than array length"));
        }
        for (entry, value) in out.iter_mut().take(count).enumerate() {
            *value = self.param_container_number_checked(
                index,
                entry as i32,
                kind,
                cell::FRAME_ACCESS_ARRAY,
            )?;
        }
        if !self.is_current() {
            return Err(ScriptError::new(ScriptErrorCode::Rejected)
                .with_context("call frame became stale while reading array elements"));
        }
        Ok(count)
    }

    /// 把数组整数位载荷读入调用方提供的连续存储。语义同
    /// [`Self::param_array_numbers_into`]。
    #[must_use]
    pub fn param_array_bits_into(&self, index: usize, kind: u32, out: &mut [u64]) -> Option<usize> {
        self.param_array_bits_into_checked(index, kind, out).ok()
    }

    pub(crate) fn param_array_bits_into_checked(
        &self,
        index: usize,
        kind: u32,
        out: &mut [u64],
    ) -> ScriptResult<usize> {
        let slot = i32::try_from(index).map_err(|_| {
            ScriptError::new(ScriptErrorCode::InvalidArgument)
                .with_context("array parameter index exceeds i32")
        })?;
        if !self.container_matches(slot, (sys::SCRIPT_TYPE_ARRAY, kind, 0)) {
            return Err(ScriptError::new(ScriptErrorCode::Rejected)
                .with_context("array parameter slot does not match element kind"));
        }
        let length = self.param_container_cell_checked(
            slot,
            cell::FRAME_CONTAINER_OP_LENGTH,
            cell::FRAME_ACCESS_ARRAY,
            0,
            ptr::null(),
            ptr::null(),
        )?;
        let count = usize::try_from(length).map_err(|_| {
            ScriptError::new(ScriptErrorCode::ConversionFailed)
                .with_context("host returned a negative array length")
        })?;
        if count > out.len() {
            return Err(ScriptError::new(ScriptErrorCode::InvalidArgument)
                .with_context("output buffer is smaller than array length"));
        }
        for (entry, value) in out.iter_mut().take(count).enumerate() {
            *value = self.param_container_bits_checked(
                index,
                entry as i32,
                kind,
                cell::FRAME_ACCESS_ARRAY,
            )?;
        }
        if !self.is_current() {
            return Err(ScriptError::new(ScriptErrorCode::Rejected)
                .with_context("call frame became stale while reading array elements"));
        }
        Ok(count)
    }

    /// 把数组对象 ID 读入调用方提供的连续存储。语义同
    /// [`Self::param_array_numbers_into`]，但不会解析或保留对象。
    #[must_use]
    pub fn param_array_objects_into(
        &self,
        index: usize,
        kind: u32,
        out: &mut [u64],
    ) -> Option<usize> {
        self.param_array_objects_into_checked(index, kind, out).ok()
    }

    pub(crate) fn param_array_objects_into_checked(
        &self,
        index: usize,
        kind: u32,
        out: &mut [u64],
    ) -> ScriptResult<usize> {
        let slot = i32::try_from(index).map_err(|_| {
            ScriptError::new(ScriptErrorCode::InvalidArgument)
                .with_context("array parameter index exceeds i32")
        })?;
        if !self.container_matches(slot, (sys::SCRIPT_TYPE_ARRAY, kind, 0)) {
            return Err(ScriptError::new(ScriptErrorCode::Rejected)
                .with_context("array parameter slot does not match element kind"));
        }
        let length = self.param_container_cell_checked(
            slot,
            cell::FRAME_CONTAINER_OP_LENGTH,
            cell::FRAME_ACCESS_ARRAY,
            0,
            ptr::null(),
            ptr::null(),
        )?;
        let count = usize::try_from(length).map_err(|_| {
            ScriptError::new(ScriptErrorCode::ConversionFailed)
                .with_context("host returned a negative array length")
        })?;
        if count > out.len() {
            return Err(ScriptError::new(ScriptErrorCode::InvalidArgument)
                .with_context("output buffer is smaller than array length"));
        }
        for (entry, value) in out.iter_mut().take(count).enumerate() {
            *value =
                self.param_container_object_checked(index, entry as i32, cell::FRAME_ACCESS_ARRAY)?;
        }
        if !self.is_current() {
            return Err(ScriptError::new(ScriptErrorCode::Rejected)
                .with_context("call frame became stale while reading array elements"));
        }
        Ok(count)
    }

    /// 读取数组元素字符串。
    pub fn param_array_string(&self, index: usize, entry: i32) -> Option<String> {
        self.param_array_string_checked(index, entry).ok()
    }

    pub(crate) fn param_array_string_checked(
        &self,
        index: usize,
        entry: i32,
    ) -> ScriptResult<String> {
        self.param_container_string_checked(index, entry, cell::FRAME_ACCESS_ARRAY)
    }

    /// 写入数组元素字符串。
    pub fn set_param_array_string(&mut self, index: usize, entry: i32, value: &str) -> bool {
        let Ok(index) = i32::try_from(index) else {
            return false;
        };
        marshal::with_utf8(value, |value| self.write_array_string(index, entry, value))
            .unwrap_or(false)
    }

    fn write_array_string(&mut self, index: i32, entry: i32, value: &std::ffi::CStr) -> bool {
        let payload = sys::RsValuePayload {
            text: value.as_ptr(),
            ..sys::RsValuePayload::default()
        };
        let ok = self.param_write_cell(
            index,
            entry,
            cell::FRAME_ACCESS_ARRAY,
            0,
            cell::MODE_TEXT,
            &payload,
        );
        ok && self.is_current()
    }

    /// 用一批 Rust 字符串填充 `TArray<FString>` 入参。包括空数组也核对元素种类。
    ///
    /// 先排除嵌入 NUL，再由 UE 一次调整长度、逐项赋值。失败不回滚已写的元素，
    /// 调用方必须放弃本帧，不得派发。这里不借出 UE 数组内存，也不缓存元素地址。
    #[must_use]
    pub fn set_param_string_array(&mut self, index: usize, values: &[String]) -> bool {
        let (Ok(slot), Ok(count)) = (i32::try_from(index), i32::try_from(values.len())) else {
            return false;
        };
        if values.iter().any(|s| s.as_bytes().contains(&0))
            || !self.container_matches(slot, (sys::SCRIPT_TYPE_ARRAY, sys::SCRIPT_TYPE_STRING, 0))
            || !self.resize_param_array(index, count)
            || !self.is_current()
        {
            return false;
        }
        if !reuse::enabled() {
            return values
                .iter()
                .enumerate()
                .all(|(entry, value)| self.set_param_array_string(index, entry as i32, value));
        }
        let mut scratch = marshal::Utf8Scratch::default();
        values.iter().enumerate().all(|(entry, value)| {
            scratch
                .encode(value)
                .is_some_and(|text| self.write_array_string(slot, entry as i32, text))
        })
    }

    /// 读取数组元素对象 id。
    pub fn param_array_object(&self, index: usize, entry: i32) -> u64 {
        self.param_array_object_checked(index, entry).unwrap_or(0)
    }

    pub(crate) fn param_array_object_checked(&self, index: usize, entry: i32) -> ScriptResult<u64> {
        self.param_container_object_checked(index, entry, cell::FRAME_ACCESS_ARRAY)
    }

    /// 写入数组元素对象 id。
    pub fn set_param_array_object(&mut self, index: usize, entry: i32, value: u64) -> bool {
        self.param_write_cell(
            index as i32,
            entry,
            cell::FRAME_ACCESS_ARRAY,
            0,
            cell::MODE_OBJECT,
            &sys::RsValuePayload {
                object_id: value,
                ..sys::RsValuePayload::default()
            },
        )
    }

    /// 映射条目数量。
    pub fn param_map_length(&self, index: usize) -> i32 {
        self.param_map_length_checked(index).unwrap_or(0)
    }

    pub(crate) fn param_map_length_checked(&self, index: usize) -> Option<i32> {
        let (ok, count) = self.param_container_cell(
            index as i32,
            cell::FRAME_CONTAINER_OP_LENGTH,
            cell::FRAME_ACCESS_MAP_KEY,
            0,
            ptr::null(),
            ptr::null(),
        );
        ok.then_some(count)
    }

    /// 读取映射键数值。
    pub fn param_map_key_number(&self, index: usize, entry: i32, kind: u32) -> f64 {
        self.param_map_key_number_checked(index, entry, kind).unwrap_or(0.0)
    }

    pub(crate) fn param_map_key_number_checked(
        &self,
        index: usize,
        entry: i32,
        kind: u32,
    ) -> ScriptResult<f64> {
        self.param_container_number_checked(index, entry, kind, cell::FRAME_ACCESS_MAP_KEY)
    }

    /// 读取映射键整数的精确载荷。
    pub fn param_map_key_bits(&self, index: usize, entry: i32, kind: u32) -> u64 {
        self.param_map_key_bits_checked(index, entry, kind).unwrap_or(0)
    }

    pub(crate) fn param_map_key_bits_checked(
        &self,
        index: usize,
        entry: i32,
        kind: u32,
    ) -> ScriptResult<u64> {
        self.param_container_bits_checked(index, entry, kind, cell::FRAME_ACCESS_MAP_KEY)
    }

    /// 读取映射值整数的精确载荷。
    pub fn param_map_value_bits(&self, index: usize, entry: i32, kind: u32) -> u64 {
        self.param_map_value_bits_checked(index, entry, kind).unwrap_or(0)
    }

    pub(crate) fn param_map_value_bits_checked(
        &self,
        index: usize,
        entry: i32,
        kind: u32,
    ) -> ScriptResult<u64> {
        self.param_container_bits_checked(index, entry, kind, cell::FRAME_ACCESS_MAP_VALUE)
    }

    /// 读取映射值数值。
    pub fn param_map_value_number(&self, index: usize, entry: i32, kind: u32) -> f64 {
        self.param_map_value_number_checked(index, entry, kind).unwrap_or(0.0)
    }

    pub(crate) fn param_map_value_number_checked(
        &self,
        index: usize,
        entry: i32,
        kind: u32,
    ) -> ScriptResult<f64> {
        self.param_container_number_checked(index, entry, kind, cell::FRAME_ACCESS_MAP_VALUE)
    }

    /// 读取映射键字符串。
    pub fn param_map_key_string(&self, index: usize, entry: i32) -> Option<String> {
        self.param_map_key_string_checked(index, entry).ok()
    }

    pub(crate) fn param_map_key_string_checked(
        &self,
        index: usize,
        entry: i32,
    ) -> ScriptResult<String> {
        self.param_container_string_checked(index, entry, cell::FRAME_ACCESS_MAP_KEY)
    }

    /// 读取映射值字符串。
    pub fn param_map_value_string(&self, index: usize, entry: i32) -> Option<String> {
        self.param_map_value_string_checked(index, entry).ok()
    }

    pub(crate) fn param_map_value_string_checked(
        &self,
        index: usize,
        entry: i32,
    ) -> ScriptResult<String> {
        self.param_container_string_checked(index, entry, cell::FRAME_ACCESS_MAP_VALUE)
    }

    /// 读取映射键对象 id。
    pub fn param_map_key_object(&self, index: usize, entry: i32) -> u64 {
        self.param_map_key_object_checked(index, entry).unwrap_or(0)
    }

    pub(crate) fn param_map_key_object_checked(
        &self,
        index: usize,
        entry: i32,
    ) -> ScriptResult<u64> {
        self.param_container_object_checked(index, entry, cell::FRAME_ACCESS_MAP_KEY)
    }

    /// 读取映射值对象 id。
    pub fn param_map_value_object(&self, index: usize, entry: i32) -> u64 {
        self.param_map_value_object_checked(index, entry).unwrap_or(0)
    }

    pub(crate) fn param_map_value_object_checked(
        &self,
        index: usize,
        entry: i32,
    ) -> ScriptResult<u64> {
        self.param_container_object_checked(index, entry, cell::FRAME_ACCESS_MAP_VALUE)
    }

    /// 清空映射参数。
    pub fn clear_param_map(&mut self, index: usize) -> bool {
        self.param_container_cell(
            index as i32,
            cell::FRAME_CONTAINER_OP_CLEAR,
            cell::FRAME_ACCESS_MAP_KEY,
            0,
            ptr::null(),
            ptr::null(),
        )
        .0
    }

    /// Add a map entry from raw script values.
    ///
    /// # Safety
    /// Any non-null string payload in `key` or `value` must point to readable,
    /// NUL-terminated UTF-8 that remains valid and unchanged until this call returns.
    /// The host copies the string during the call; borrowing a `ScriptValue` does
    /// not keep its string payload alive.
    pub unsafe fn add_param_map_value(
        &mut self,
        index: usize,
        key: &crate::script::ScriptValue,
        value: &crate::script::ScriptValue,
    ) -> bool {
        self.param_container_cell(
            index as i32,
            cell::FRAME_CONTAINER_OP_ADD_MAP,
            cell::FRAME_ACCESS_MAP_KEY,
            0,
            key,
            value,
        )
        .0
    }

    /// 集合元素数量。
    pub fn param_set_length(&self, index: usize) -> i32 {
        self.param_set_length_checked(index).unwrap_or(0)
    }

    pub(crate) fn param_set_length_checked(&self, index: usize) -> Option<i32> {
        let (ok, count) = self.param_container_cell(
            index as i32,
            cell::FRAME_CONTAINER_OP_LENGTH,
            cell::FRAME_ACCESS_SET,
            0,
            ptr::null(),
            ptr::null(),
        );
        ok.then_some(count)
    }

    /// 读取集合元素数值。
    pub fn param_set_element_number(&self, index: usize, entry: i32, kind: u32) -> f64 {
        self.param_set_element_number_checked(index, entry, kind).unwrap_or(0.0)
    }

    pub(crate) fn param_set_element_number_checked(
        &self,
        index: usize,
        entry: i32,
        kind: u32,
    ) -> ScriptResult<f64> {
        self.param_container_number_checked(index, entry, kind, cell::FRAME_ACCESS_SET)
    }

    /// 读取集合元素整数的精确载荷。
    pub fn param_set_element_bits(&self, index: usize, entry: i32, kind: u32) -> u64 {
        self.param_set_element_bits_checked(index, entry, kind).unwrap_or(0)
    }

    pub(crate) fn param_set_element_bits_checked(
        &self,
        index: usize,
        entry: i32,
        kind: u32,
    ) -> ScriptResult<u64> {
        self.param_container_bits_checked(index, entry, kind, cell::FRAME_ACCESS_SET)
    }

    /// 读取集合元素字符串。
    pub fn param_set_element_string(&self, index: usize, entry: i32) -> Option<String> {
        self.param_set_element_string_checked(index, entry).ok()
    }

    pub(crate) fn param_set_element_string_checked(
        &self,
        index: usize,
        entry: i32,
    ) -> ScriptResult<String> {
        self.param_container_string_checked(index, entry, cell::FRAME_ACCESS_SET)
    }

    /// 读取集合元素对象 id。
    pub fn param_set_element_object(&self, index: usize, entry: i32) -> u64 {
        self.param_set_element_object_checked(index, entry).unwrap_or(0)
    }

    pub(crate) fn param_set_element_object_checked(
        &self,
        index: usize,
        entry: i32,
    ) -> ScriptResult<u64> {
        self.param_container_object_checked(index, entry, cell::FRAME_ACCESS_SET)
    }

    /// 清空集合参数。
    pub fn clear_param_set(&mut self, index: usize) -> bool {
        self.param_container_cell(
            index as i32,
            cell::FRAME_CONTAINER_OP_CLEAR,
            cell::FRAME_ACCESS_SET,
            0,
            ptr::null(),
            ptr::null(),
        )
        .0
    }

    /// Add a set element from a raw script value.
    ///
    /// # Safety
    /// Any non-null string payload in `value` must point to readable, NUL-terminated
    /// UTF-8 that remains valid and unchanged until this call returns. The host
    /// copies the string during the call; borrowing a `ScriptValue` does not keep
    /// its string payload alive.
    pub unsafe fn add_param_set_value(
        &mut self,
        index: usize,
        value: &crate::script::ScriptValue,
    ) -> bool {
        self.param_container_cell(
            index as i32,
            cell::FRAME_CONTAINER_OP_ADD_SET,
            cell::FRAME_ACCESS_SET,
            0,
            ptr::null(),
            value,
        )
        .0
    }

    /// 验证布局属于本帧，并返回槽位偏移（-1 表示无返回值）。
    fn checked_return_offset(&self, layout: &FunctionLayout) -> Option<i32> {
        if self.function.is_null()
            || self.function != layout.function
            || self.shape != layout.shape
            || self.generation != layout.generation
        {
            return None;
        }

        let offset = layout.return_offset();
        (offset == -1 || self.span_ok(offset, 1)).then_some(offset)
    }

    /// Check whether the frame can publish outputs for this layout.
    /// A void function can still have out parameters, so no return slot is required.
    pub fn return_readable(&self, layout: &FunctionLayout) -> bool {
        self.checked_return_offset(layout).is_some() && self.is_current()
    }

    /// 为容器返回值访问解析返回槽与函数。
    fn return_call(&self, layout: &FunctionLayout) -> Option<(*mut u8, *mut c_void)> {
        let offset = usize::try_from(self.checked_return_offset(layout)?).ok()?;
        if !self.is_current() {
            return None;
        }
        let address = self.base_const().wrapping_add(offset).cast_mut();
        Some((address, self.function))
    }

    /// 数组返回值长度。
    pub fn return_array_length(&self, layout: &FunctionLayout) -> i32 {
        self.return_array_length_checked(layout).unwrap_or(0)
    }

    pub(crate) fn return_array_length_checked(&self, layout: &FunctionLayout) -> Option<i32> {
        let (ok, count) = self.return_container_cell(
            layout,
            cell::FRAME_CONTAINER_OP_LENGTH,
            cell::FRAME_ACCESS_ARRAY,
            0,
        );
        ok.then_some(count)
    }

    /// 读取数组返回值元素数值。
    pub fn return_array_number(&self, layout: &FunctionLayout, entry: i32, kind: u32) -> f64 {
        self.return_array_number_checked(layout, entry, kind).unwrap_or(0.0)
    }

    pub(crate) fn return_array_number_checked(
        &self,
        layout: &FunctionLayout,
        entry: i32,
        kind: u32,
    ) -> ScriptResult<f64> {
        self.return_container_number_checked(layout, entry, kind, cell::FRAME_ACCESS_ARRAY)
    }

    /// 读取数组返回值元素的精确整数载荷。
    pub fn return_array_bits(&self, layout: &FunctionLayout, entry: i32, kind: u32) -> u64 {
        self.return_array_bits_checked(layout, entry, kind).unwrap_or(0)
    }

    pub(crate) fn return_array_bits_checked(
        &self,
        layout: &FunctionLayout,
        entry: i32,
        kind: u32,
    ) -> ScriptResult<u64> {
        self.return_container_bits_checked(layout, entry, kind, cell::FRAME_ACCESS_ARRAY)
    }

    /// 读取数组返回值元素字符串。
    pub fn return_array_string(&self, layout: &FunctionLayout, entry: i32) -> Option<String> {
        self.return_array_string_checked(layout, entry).ok()
    }

    pub(crate) fn return_array_string_checked(
        &self,
        layout: &FunctionLayout,
        entry: i32,
    ) -> ScriptResult<String> {
        self.return_container_string_checked(layout, entry, cell::FRAME_ACCESS_ARRAY)
    }

    /// 读取数组返回值元素对象 id。
    pub fn return_array_object(&self, layout: &FunctionLayout, entry: i32) -> u64 {
        self.return_array_object_checked(layout, entry).unwrap_or(0)
    }

    pub(crate) fn return_array_object_checked(
        &self,
        layout: &FunctionLayout,
        entry: i32,
    ) -> ScriptResult<u64> {
        self.return_container_object_checked(layout, entry, cell::FRAME_ACCESS_ARRAY)
    }

    /// 映射返回值长度。
    pub fn return_map_length(&self, layout: &FunctionLayout) -> i32 {
        self.return_map_length_checked(layout).unwrap_or(0)
    }

    pub(crate) fn return_map_length_checked(&self, layout: &FunctionLayout) -> Option<i32> {
        let (ok, count) = self.return_container_cell(
            layout,
            cell::FRAME_CONTAINER_OP_LENGTH,
            cell::FRAME_ACCESS_MAP_VALUE,
            0,
        );
        ok.then_some(count)
    }

    /// 读取映射返回值键/值数值。
    pub fn return_map_number(
        &self,
        layout: &FunctionLayout,
        entry: i32,
        kind: u32,
        key: bool,
    ) -> f64 {
        self.return_map_number_checked(layout, entry, kind, key).unwrap_or(0.0)
    }

    pub(crate) fn return_map_number_checked(
        &self,
        layout: &FunctionLayout,
        entry: i32,
        kind: u32,
        key: bool,
    ) -> ScriptResult<f64> {
        let access = if key {
            cell::FRAME_ACCESS_MAP_KEY
        } else {
            cell::FRAME_ACCESS_MAP_VALUE
        };
        self.return_container_number_checked(layout, entry, kind, access)
    }

    /// 读取映射返回值键/值的精确整数载荷。
    pub fn return_map_bits(
        &self,
        layout: &FunctionLayout,
        entry: i32,
        kind: u32,
        key: bool,
    ) -> u64 {
        self.return_map_bits_checked(layout, entry, kind, key).unwrap_or(0)
    }

    pub(crate) fn return_map_bits_checked(
        &self,
        layout: &FunctionLayout,
        entry: i32,
        kind: u32,
        key: bool,
    ) -> ScriptResult<u64> {
        let access = if key {
            cell::FRAME_ACCESS_MAP_KEY
        } else {
            cell::FRAME_ACCESS_MAP_VALUE
        };
        self.return_container_bits_checked(layout, entry, kind, access)
    }

    /// 读取映射返回值键/值字符串。
    pub fn return_map_string(
        &self,
        layout: &FunctionLayout,
        entry: i32,
        key: bool,
    ) -> Option<String> {
        self.return_map_string_checked(layout, entry, key).ok()
    }

    pub(crate) fn return_map_string_checked(
        &self,
        layout: &FunctionLayout,
        entry: i32,
        key: bool,
    ) -> ScriptResult<String> {
        let access = if key {
            cell::FRAME_ACCESS_MAP_KEY
        } else {
            cell::FRAME_ACCESS_MAP_VALUE
        };
        self.return_container_string_checked(layout, entry, access)
    }

    /// 读取映射返回值键/值对象 id。
    pub fn return_map_object(&self, layout: &FunctionLayout, entry: i32, key: bool) -> u64 {
        self.return_map_object_checked(layout, entry, key).unwrap_or(0)
    }

    pub(crate) fn return_map_object_checked(
        &self,
        layout: &FunctionLayout,
        entry: i32,
        key: bool,
    ) -> ScriptResult<u64> {
        let access = if key {
            cell::FRAME_ACCESS_MAP_KEY
        } else {
            cell::FRAME_ACCESS_MAP_VALUE
        };
        self.return_container_object_checked(layout, entry, access)
    }

    /// 集合返回值长度。
    pub fn return_set_length(&self, layout: &FunctionLayout) -> i32 {
        self.return_set_length_checked(layout).unwrap_or(0)
    }

    pub(crate) fn return_set_length_checked(&self, layout: &FunctionLayout) -> Option<i32> {
        let (ok, count) = self.return_container_cell(
            layout,
            cell::FRAME_CONTAINER_OP_LENGTH,
            cell::FRAME_ACCESS_SET,
            0,
        );
        ok.then_some(count)
    }

    /// 读取集合返回值元素数值。
    pub fn return_set_element_number(&self, layout: &FunctionLayout, entry: i32, kind: u32) -> f64 {
        self.return_set_element_number_checked(layout, entry, kind).unwrap_or(0.0)
    }

    pub(crate) fn return_set_element_number_checked(
        &self,
        layout: &FunctionLayout,
        entry: i32,
        kind: u32,
    ) -> ScriptResult<f64> {
        self.return_container_number_checked(layout, entry, kind, cell::FRAME_ACCESS_SET)
    }

    /// 读取集合返回值元素的精确整数载荷。
    pub fn return_set_element_bits(&self, layout: &FunctionLayout, entry: i32, kind: u32) -> u64 {
        self.return_set_element_bits_checked(layout, entry, kind).unwrap_or(0)
    }

    pub(crate) fn return_set_element_bits_checked(
        &self,
        layout: &FunctionLayout,
        entry: i32,
        kind: u32,
    ) -> ScriptResult<u64> {
        self.return_container_bits_checked(layout, entry, kind, cell::FRAME_ACCESS_SET)
    }

    /// 读取集合返回值元素字符串。
    pub fn return_set_element_string(&self, layout: &FunctionLayout, entry: i32) -> Option<String> {
        self.return_set_element_string_checked(layout, entry).ok()
    }

    pub(crate) fn return_set_element_string_checked(
        &self,
        layout: &FunctionLayout,
        entry: i32,
    ) -> ScriptResult<String> {
        self.return_container_string_checked(layout, entry, cell::FRAME_ACCESS_SET)
    }

    /// 读取集合返回值元素对象 id。
    pub fn return_set_element_object(&self, layout: &FunctionLayout, entry: i32) -> u64 {
        self.return_set_element_object_checked(layout, entry).unwrap_or(0)
    }

    pub(crate) fn return_set_element_object_checked(
        &self,
        layout: &FunctionLayout,
        entry: i32,
    ) -> ScriptResult<u64> {
        self.return_container_object_checked(layout, entry, cell::FRAME_ACCESS_SET)
    }

    /// 从同一次可变借用获取参数帧和对应的返回槽地址。
    fn invoke_addresses(
        &mut self,
        reflection: &ReflectionBinds,
        layout: &FunctionLayout,
    ) -> Option<(*mut u8, *mut u8)> {
        let offset = self.checked_return_offset(layout)?;
        if !self.is_live(reflection) {
            return None;
        }
        let params = self.base();
        // Reject unregistered frames before the pointer-only ABI can treat them
        // as caller-owned legacy buffers.
        let result = if offset == -1 {
            ptr::null_mut()
        } else {
            params.wrapping_add(offset as usize)
        };
        Some((params, result))
    }

    /// 以类默认对象作为上下文调用该函数。
    pub fn invoke_static(&mut self, layout: &FunctionLayout) -> bool {
        let Some(reflection) = binds::reflection() else {
            return false;
        };

        let Some((params, result)) = self.invoke_addresses(reflection, layout) else {
            return false;
        };
        // SAFETY: 布局已与本帧匹配；两个指针来自同一次独占借用。
        let invoked = unsafe {
            (reflection.invoke_static_function)(layout.class, layout.function, params, result)
        };
        invoked && self.is_current()
    }

    /// 在 `context` 上通过 `ProcessEvent` 调用 Blueprint/原生事件。
    ///
    /// 事件没有原生函数入口；宿主必须接受对应事件标志，并在调用期间保持帧存活。
    pub fn invoke_event(&mut self, context: ObjectPtr, layout: &FunctionLayout) -> bool {
        let Some(reflection) = binds::reflection() else {
            return false;
        };
        let Some(invoke) = reflection.invoke_event else {
            return false;
        };

        let Some((params, result)) = self.invoke_addresses(reflection, layout) else {
            return false;
        };
        // SAFETY: 布局已与本帧匹配；事件入口由宿主校验事件标志与对象身份。
        let invoked = unsafe { invoke(context.raw_ptr(), layout.function, params, result) };
        invoked && self.is_current()
    }

    /// 在 `context` 上调用原生 RPC，由宿主按 callspace 选择远端发送或本地执行。
    pub fn invoke_rpc(&mut self, context: ObjectPtr, layout: &FunctionLayout) -> bool {
        let Some(reflection) = binds::reflection() else {
            return false;
        };
        let Some(invoke) = reflection.invoke_rpc else {
            return false;
        };

        let Some((params, result)) = self.invoke_addresses(reflection, layout) else {
            return false;
        };
        // SAFETY: 布局已与本帧匹配；宿主校验网络标志、原生入口与 callspace。
        let invoked = unsafe { invoke(context.raw_ptr(), layout.function, params, result) };
        invoked && self.is_current()
    }

    /// 在 `context` 上调用该函数。
    pub fn invoke_instance(&mut self, context: ObjectPtr, layout: &FunctionLayout) -> bool {
        let Some(reflection) = binds::reflection() else {
            return false;
        };

        let Some((params, result)) = self.invoke_addresses(reflection, layout) else {
            return false;
        };
        // SAFETY: 布局已与本帧匹配，`context` 是调用方提供的引擎对象指针。
        let invoked = unsafe {
            (reflection.invoke_function)(context.raw_ptr(), layout.function, params, result)
        };
        invoked && self.is_current()
    }
}

impl Drop for CallBuffer {
    fn drop(&mut self) {
        // SAFETY: Release is token-based and idempotent after host invalidation. The
        // game-thread-only frame cannot be dropped from a worker through safe Rust.
        unsafe { (self.release)(self.id.get()) };
    }
}

/// 对照 Rust 镜像验证反射结构体的单个字段偏移。
pub fn assert_struct_field_offset(struct_path: &str, field_name: &str, expected: usize) -> bool {
    let Some(reflection) = binds::reflection() else {
        crate::log_error("engine: reflection bindings unavailable");
        return false;
    };
    let (Ok(path), Ok(field)) = (CString::new(struct_path), CString::new(field_name)) else {
        return false;
    };

    // SAFETY: Both paths are NUL-terminated and live for this call.
    let actual =
        unsafe { (reflection.get_script_struct_field_offset)(path.as_ptr(), field.as_ptr()) };
    if actual < 0 || actual as usize != expected {
        crate::log_error(&format!(
            "engine: struct field offset mismatch for {struct_path}.{field_name}: expected {expected}, actual {actual}"
        ));
        return false;
    }
    true
}

/// 对照 Rust 镜像验证反射结构体的对齐。
pub fn assert_struct_alignment(struct_path: &str, expected: usize) -> bool {
    let Some(reflection) = binds::reflection() else {
        crate::log_error("engine: reflection bindings unavailable");
        return false;
    };
    let Ok(path) = CString::new(struct_path) else {
        return false;
    };

    // SAFETY: The path is NUL-terminated and lives for this call.
    let actual = unsafe { (reflection.get_script_struct_alignment)(path.as_ptr()) };
    if actual < 0 || actual as usize != expected {
        crate::log_error(&format!(
            "engine: struct alignment mismatch for {struct_path}: expected {expected}, actual {actual}"
        ));
        return false;
    }
    true
}

/// 对照 Rust 镜像验证反射结构体的布局。
pub fn assert_struct_size(struct_path: &str, expected: usize) -> bool {
    let Some(reflection) = binds::reflection() else {
        crate::log_error("engine: reflection bindings unavailable");
        return false;
    };
    let Ok(path) = CString::new(struct_path) else {
        return false;
    };

    // SAFETY: 路径以 NUL 结尾，且在本次调用期间保持有效。
    let actual = unsafe { (reflection.get_script_struct_size)(path.as_ptr()) };
    if actual < 0 || actual as usize != expected {
        crate::log_error(&format!(
            "engine: struct size mismatch for {struct_path}: expected {expected}, actual {actual}"
        ));
        return false;
    }

    true
}

#[cfg(test)]
mod tests {
    use super::*;

    thread_local! {
        static LOAD_OBJECT_RESULT: core::cell::Cell<usize> = const { core::cell::Cell::new(0) };
        static LOAD_CLASS_RESULT: core::cell::Cell<usize> = const { core::cell::Cell::new(0) };
    }

    unsafe extern "C" fn mock_load_object(_: *const c_char) -> *mut c_void {
        LOAD_OBJECT_RESULT.with(|value| value.get() as *mut c_void)
    }

    unsafe extern "C" fn mock_load_class(_: *const c_char) -> *mut c_void {
        LOAD_CLASS_RESULT.with(|value| value.get() as *mut c_void)
    }

    unsafe extern "C" fn mock_object_id(raw: *const c_void) -> u64 {
        raw as usize as u64
    }

    static LOAD_REFLECTION: std::sync::LazyLock<ReflectionBinds> = std::sync::LazyLock::new(|| {
        let mut reflection = ReflectionBinds::unused_for_test();
        reflection.load_object = mock_load_object;
        reflection.load_class = mock_load_class;
        reflection.get_object_id = mock_object_id;
        reflection
    });

    #[test]
    fn object_load_validates_paths_and_reports_unavailable_bindings() {
        let empty = ObjectPtr::try_load("").unwrap_err();
        assert_eq!(empty.code(), ScriptErrorCode::InvalidArgument);
        let context = empty.context().expect("context");
        assert_eq!(context.message, "object path is empty");
        assert_eq!(context.target.as_deref(), Some("object path ''"));
        assert_eq!(context.member.as_deref(), Some("load"));
        assert!(ObjectPtr::load("").is_none());

        let nul = ObjectPtr::try_load("bad\0path").unwrap_err();
        assert_eq!(nul.code(), ScriptErrorCode::InvalidUtf8);
        let context = nul.context().expect("context");
        assert_eq!(context.message, "object path contains NUL");
        assert_eq!(context.target.as_deref(), Some("object path 'bad\0path'"));
        assert_eq!(context.member.as_deref(), Some("load"));
        assert!(ObjectPtr::load("bad\0path").is_none());

        let unavailable = ObjectPtr::try_load("/Game/Hero.Hero").unwrap_err();
        assert_eq!(unavailable.code(), ScriptErrorCode::BindingsUnavailable);
        let context = unavailable.context().expect("context");
        assert_eq!(context.message, "reflection bindings unavailable");
        assert_eq!(context.target.as_deref(), Some("object path '/Game/Hero.Hero'"));
        assert_eq!(context.member.as_deref(), Some("load"));
        assert!(ObjectPtr::load("/Game/Hero.Hero").is_none());

        let empty_class = ObjectPtr::try_load_class("").unwrap_err();
        assert_eq!(empty_class.code(), ScriptErrorCode::InvalidArgument);
        let context = empty_class.context().expect("context");
        assert_eq!(context.message, "class path is empty");
        assert_eq!(context.target.as_deref(), Some("class path ''"));
        assert_eq!(context.member.as_deref(), Some("load_class"));

        let nul_class = ObjectPtr::try_load_class("bad\0path").unwrap_err();
        assert_eq!(nul_class.code(), ScriptErrorCode::InvalidUtf8);
        let context = nul_class.context().expect("context");
        assert_eq!(context.message, "class path contains NUL");
        assert_eq!(context.member.as_deref(), Some("load_class"));

        let unavailable_class = ObjectPtr::try_load_class("/Script/Engine.Actor").unwrap_err();
        assert_eq!(unavailable_class.code(), ScriptErrorCode::BindingsUnavailable);
        let context = unavailable_class.context().expect("context");
        assert_eq!(context.message, "reflection bindings unavailable");
        assert_eq!(context.target.as_deref(), Some("class path '/Script/Engine.Actor'"));
        assert_eq!(context.member.as_deref(), Some("load_class"));
    }

    #[test]
    fn object_load_maps_null_to_not_found_and_returns_success() {
        use binds::delegate_test_support::with_reflection;

        LOAD_OBJECT_RESULT.with(|value| value.set(0));
        LOAD_CLASS_RESULT.with(|value| value.set(0));
        let missing = with_reflection(&LOAD_REFLECTION, || {
            ObjectPtr::try_load("/Game/Missing.Missing").unwrap_err()
        });
        assert_eq!(missing.code(), ScriptErrorCode::NotFound);
        let context = missing.context().expect("context");
        assert_eq!(context.message, "object path could not be resolved");
        assert_eq!(context.target.as_deref(), Some("object path '/Game/Missing.Missing'"));
        assert_eq!(context.member.as_deref(), Some("load"));
        assert!(with_reflection(&LOAD_REFLECTION, || ObjectPtr::load("/Game/Missing.Missing")
            .is_none()));

        let missing_class = with_reflection(&LOAD_REFLECTION, || {
            ObjectPtr::try_load_class("/Script/Engine.DoesNotExist").unwrap_err()
        });
        assert_eq!(missing_class.code(), ScriptErrorCode::NotFound);
        let context = missing_class.context().expect("context");
        assert_eq!(context.message, "class path could not be resolved");
        assert_eq!(context.member.as_deref(), Some("load_class"));

        LOAD_OBJECT_RESULT.with(|value| value.set(42));
        LOAD_CLASS_RESULT.with(|value| value.set(77));
        with_reflection(&LOAD_REFLECTION, || {
            let object = ObjectPtr::try_load("/Game/Hero.Hero").expect("object");
            assert!(!object.is_null());
            assert_eq!(object.id(), 42);
            assert_eq!(ObjectPtr::load("/Game/Hero.Hero").map(ObjectPtr::id), Some(42));

            let class = ObjectPtr::try_load_class("/Script/Engine.Actor").expect("class");
            assert!(!class.is_null());
            assert_eq!(class.id(), 77);
            assert_eq!(ObjectPtr::load_class("/Script/Engine.Actor").map(ObjectPtr::id), Some(77));
        });
        LOAD_OBJECT_RESULT.with(|value| value.set(0));
        LOAD_CLASS_RESULT.with(|value| value.set(0));
    }

    unsafe extern "C" fn no_live_frame(_: u64, _: *const c_void, _: *const c_void) -> i32 {
        0
    }

    thread_local! {
        static LIVE_FRAME: core::cell::Cell<Option<(u64, *const c_void, *const c_void)>> =
            const { core::cell::Cell::new(None) };
    }

    unsafe extern "C" fn mock_frame_live(
        id: u64,
        params: *const c_void,
        function: *const c_void,
    ) -> i32 {
        if LIVE_FRAME.get() == Some((id, params, function)) {
            1
        } else {
            -5
        }
    }

    unsafe extern "C" fn no_slots(_: u64, _: *const c_void, _: i32, _: i32) -> i32 {
        0
    }

    #[test]
    fn public_generation_reads_the_binding_only_on_the_game_thread() {
        use binds::delegate_test_support::with_reflection;
        use std::sync::LazyLock;

        unsafe extern "C" fn on_game_thread() -> bool {
            true
        }
        unsafe extern "C" fn off_game_thread() -> bool {
            false
        }
        unsafe extern "C" fn current_generation() -> u64 {
            41
        }

        static ON_GAME_THREAD: LazyLock<ReflectionBinds> = LazyLock::new(|| {
            let mut reflection = ReflectionBinds::unused_for_test();
            reflection.is_game_thread = on_game_thread;
            reflection.get_reflection_generation = current_generation;
            reflection
        });
        static OFF_GAME_THREAD: LazyLock<ReflectionBinds> = LazyLock::new(|| {
            let mut reflection = ReflectionBinds::unused_for_test();
            reflection.is_game_thread = off_game_thread;
            reflection.get_reflection_generation = current_generation;
            reflection
        });

        assert_eq!(with_reflection(&ON_GAME_THREAD, reflection_generation), Some(41));
        assert_eq!(with_reflection(&OFF_GAME_THREAD, reflection_generation), None);
    }

    #[test]
    fn raw_typed_access_accepts_only_exact_numeric_primitives() {
        #[derive(Clone, Copy)]
        #[repr(transparent)]
        struct SameWidth(i32);

        assert_eq!(raw_scalar_kind::<i32>(), Some(OwnedSlotKind::I32));
        assert_eq!(raw_scalar_kind::<u32>(), Some(OwnedSlotKind::U32));
        assert_eq!(raw_scalar_kind::<f32>(), Some(OwnedSlotKind::F32));
        assert_eq!(raw_scalar_kind::<SameWidth>(), None);
        assert_eq!(raw_scalar_kind::<&'static i32>(), None);
        assert_eq!(raw_scalar_kind::<core::num::NonZeroI32>(), None);
        assert_eq!(raw_scalar_kind::<bool>(), None);
        assert_eq!(raw_scalar_kind::<[u8; 4]>(), None);
        assert_eq!(raw_scalar_kind::<()>(), None);
    }

    #[test]
    fn host_slot_must_match_kind_width_and_frame_span() {
        unsafe extern "C" fn slot_width(
            id: u64,
            params: *const c_void,
            offset: i32,
            kind: i32,
        ) -> i32 {
            // Also return a spurious successful result at 8 to exercise the Rust bounds check.
            if id == 9
                && !params.is_null()
                && matches!(offset, 0 | 4 | 8)
                && kind == OwnedSlotKind::I32 as i32
            {
                4
            } else {
                0
            }
        }
        let layout = test_layout();
        let mut storage = [0u64; 1];
        let frame = core::mem::ManuallyDrop::new(CallBuffer {
            function: layout.function,
            generation: layout.generation,
            shape: layout.shape,
            params: ptr::NonNull::from(&mut storage).cast(),
            id: NonZeroU64::new(9).unwrap(),
            class_name: "<test>",
            function_name: "<test>",
            release: unexpected_release,
            live: no_live_frame,
            slot_width,
            _game_thread_only: PhantomData,
        });
        assert!(frame.host_slot_matches(0, OwnedSlotKind::I32, Some(4)));
        assert!(!frame.host_slot_matches(0, OwnedSlotKind::F32, Some(4)));
        assert!(!frame.host_slot_matches(0, OwnedSlotKind::I32, Some(2)));
        assert!(!frame.host_slot_matches(1, OwnedSlotKind::I32, Some(4)));
        assert!(!frame.host_slot_matches(8, OwnedSlotKind::I32, Some(4)));

        let return_offset = frame.described_return_offset();
        assert_eq!(return_offset, 4);
        assert!(frame.host_slot_matches(return_offset, OwnedSlotKind::I32, Some(4)));
        assert!(!frame.host_slot_matches(return_offset, OwnedSlotKind::F32, Some(4)));
    }

    #[test]
    fn generated_forward_container_preflight_rejects_before_writes_and_dispatch() {
        use binds::delegate_test_support::{DelegateTestBinds, with_bindings, with_reflection};
        use core::cell::RefCell;
        use std::sync::LazyLock;

        const TOKEN: u64 = 9;
        const SLOTS: [(i32, (u32, u32, u32)); 3] = [
            (1, (sys::SCRIPT_TYPE_ARRAY, sys::SCRIPT_TYPE_UINT64, 0)),
            (2, (sys::SCRIPT_TYPE_MAP, sys::SCRIPT_TYPE_NAME, sys::SCRIPT_TYPE_STRING)),
            (-1, (sys::SCRIPT_TYPE_SET, sys::SCRIPT_TYPE_INT32, 0)),
        ];
        struct MockHost {
            storage: Option<Box<[i32; 4]>>,
            slots: [(i32, (u32, u32, u32)); 3],
            checks: Vec<i32>,
            writes: usize,
            dispatches: usize,
            released_guard: Option<i32>,
        }
        thread_local! {
            static HOST: RefCell<MockHost> = const { RefCell::new(MockHost {
                storage: None, slots: SLOTS, checks: Vec::new(), writes: 0,
                dispatches: 0, released_guard: None,
            }) };
        }
        unsafe extern "C" fn game_thread() -> bool {
            true
        }
        unsafe extern "C" fn generation() -> u64 {
            1
        }
        unsafe extern "C" fn unused_description(
            _: *const c_void,
            _: *const *const c_char,
            _: i32,
            _: *mut i32,
        ) -> i32 {
            -1
        }
        unsafe extern "C" fn create(
            function: *const c_void,
            size: i32,
            alignment: i32,
            out: *mut u64,
        ) -> *mut c_void {
            if size != 16 || alignment != 4 {
                return ptr::null_mut();
            }
            let params = HOST.with_borrow_mut(|host| {
                host.released_guard = None;
                host.storage.insert(Box::new([0; 4])).as_mut_ptr().cast::<c_void>()
            });
            LIVE_FRAME.set(Some((TOKEN, params.cast_const(), function)));
            // SAFETY: The frame creation binding supplies a valid token output pointer.
            unsafe { out.write(TOKEN) };
            params
        }
        unsafe extern "C" fn release(id: u64) {
            if id == TOKEN {
                LIVE_FRAME.set(None);
                HOST.with_borrow_mut(|host| {
                    host.released_guard = host.storage.take().map(|storage| storage[0]);
                });
            }
        }
        unsafe extern "C" fn container_match(
            id: u64,
            params: *const c_void,
            index: i32,
            kind: i32,
            first: i32,
            second: i32,
        ) -> i32 {
            HOST.with_borrow_mut(|host| {
                host.checks.push(index);
                i32::from(
                    LIVE_FRAME
                        .get()
                        .is_some_and(|(token, address, _)| id == token && params == address)
                        && host
                            .slots
                            .contains(&(index, (kind as u32, first as u32, second as u32))),
                )
            })
        }
        unsafe extern "C" fn slot_width(_: u64, _: *const c_void, offset: i32, kind: i32) -> i32 {
            if offset == 0 && kind == OwnedSlotKind::I32 as i32 {
                4
            } else {
                0
            }
        }
        unsafe extern "C" fn resize(_: *mut u8, _: *mut c_void, index: i32, length: i32) -> bool {
            HOST.with_borrow_mut(|host| host.writes += 1);
            index == 1 && length == 0
        }
        unsafe extern "C" fn frame_container_op(
            _: *mut u8,
            _: *mut c_void,
            _: *mut u8,
            target: u32,
            param_index: i32,
            op: u32,
            access: u32,
            length: i32,
            _: *const crate::script::ScriptValue,
            _: *const crate::script::ScriptValue,
            _: *mut i32,
            _: *mut sys::RsValueError,
        ) -> bool {
            unsafe {
                if target != cell::FRAME_TARGET_PARAM
                    || op != cell::FRAME_CONTAINER_OP_RESIZE
                    || access != cell::FRAME_ACCESS_ARRAY
                {
                    return false;
                }
                resize(ptr::null_mut(), ptr::null_mut(), param_index, length)
            }
        }
        unsafe extern "C" fn invoke(
            _: *mut c_void,
            _: *mut c_void,
            _: *mut u8,
            _: *mut u8,
        ) -> bool {
            HOST.with_borrow_mut(|host| host.dispatches += 1);
            true
        }
        static BINDS: LazyLock<DelegateTestBinds> = LazyLock::new(|| {
            let mut reflection = ReflectionBinds::unused_for_test();
            reflection.is_game_thread = game_thread;
            reflection.get_reflection_generation = generation;
            reflection.value_codec_frame_container_op = Some(frame_container_op);
            reflection.invoke_static_function = invoke;
            DelegateTestBinds {
                reflection,
                describe: unused_description,
                owned: binds::OwnedCallFrameBinds {
                    create,
                    release,
                    live: mock_frame_live,
                    slot_width,
                },
                container_match,
            }
        });

        let mut layout = test_layout();
        layout.offsets[..3].copy_from_slice(&[0, 4, 8]);
        layout.shape = FrameShape {
            size: 16,
            alignment: 4,
            return_offset: 12,
        };
        // Mirror the generated sequence: create/check, write the scalar and empty array,
        // then dispatch. The pure-out map and set return have no input writer.
        let forward = || {
            let mut call = CallBuffer::new_with_containers(&layout, &SLOTS)?;
            (call.write_i32(layout.offset(0), 42)
                && call.resize_param_array(1, 0)
                && call.invoke_static(&layout))
            .then_some(())
        };
        with_bindings(&BINDS, || {
            for (index, wrong_kinds) in [
                (0, (sys::SCRIPT_TYPE_ARRAY, sys::SCRIPT_TYPE_INT64, 0)),
                (1, (sys::SCRIPT_TYPE_MAP, sys::SCRIPT_TYPE_UTF8_STRING, sys::SCRIPT_TYPE_STRING)),
                (1, (sys::SCRIPT_TYPE_MAP, sys::SCRIPT_TYPE_NAME, sys::SCRIPT_TYPE_NAME)),
                (2, (sys::SCRIPT_TYPE_SET, sys::SCRIPT_TYPE_FLOAT, 0)),
                (2, (sys::SCRIPT_TYPE_ARRAY, sys::SCRIPT_TYPE_INT32, 0)),
            ] {
                HOST.with_borrow_mut(|host| {
                    host.slots = SLOTS;
                    host.slots[index].1 = wrong_kinds;
                    host.checks.clear();
                });
                assert_eq!(forward(), None, "unexpected success for {wrong_kinds:?}");
                HOST.with_borrow(|host| {
                    assert_eq!(host.checks, [1, 2, -1][..=index]);
                    assert_eq!(host.released_guard, Some(0));
                    assert_eq!((host.writes, host.dispatches), (0, 0));
                });
            }
            HOST.with_borrow_mut(|host| {
                host.slots = SLOTS;
                host.checks.clear();
            });
            assert_eq!(forward(), Some(()));
            HOST.with_borrow(|host| {
                assert_eq!(host.checks, [1, 2, -1]);
                assert_eq!(host.released_guard, Some(42));
                assert_eq!((host.writes, host.dispatches), (1, 1));
            });
        });

        // Keep the frame live with reflection present but without the matcher binding.
        let frame = with_bindings(&BINDS, || CallBuffer::new(&layout)).unwrap();
        with_reflection(&BINDS.reflection, || {
            assert!(frame.is_current());
            assert!(frame.check_container_slots(&SLOTS).is_none());
            assert_eq!(frame.check_container_slots(&[]), Some(()));
        });
    }

    #[test]
    fn checked_delegate_return_presence_rejects_missing_unexpected_and_invalid_offsets() {
        let mut shape = test_layout().shape;
        for size in [0, 8] {
            shape.size = size;
            shape.return_offset = -1;
            assert!(shape.matches_return_presence(false));
            assert!(!shape.matches_return_presence(true));
        }
        for offset in [0, 4] {
            shape.return_offset = offset;
            assert!(shape.matches_return_presence(true));
            assert!(!shape.matches_return_presence(false));
        }
        for offset in [-2, shape.size] {
            shape.return_offset = offset;
            assert!(!shape.matches_return_presence(true));
            assert!(!shape.matches_return_presence(false));
        }
    }

    unsafe extern "C" fn unexpected_release(_: u64) {
        unreachable!("the test frame is not registered with the host");
    }

    /// 构造不经过宿主的布局，仅用于校验逻辑。
    fn test_layout() -> FunctionLayout {
        FunctionLayout {
            class: ptr::null_mut(),
            function: ptr::dangling_mut::<u8>().cast(),
            generation: 1,
            shape: FrameShape {
                size: 8,
                alignment: 4,
                return_offset: 4,
            },
            offsets: [-1; MAX_PARAMS],
            class_name: "Test.Class",
            function_name: "TestFunction",
        }
    }

    /// 未解析项不得退化为合法的首槽偏移。
    #[test]
    fn unresolved_parameter_offsets_are_negative() {
        let mut layout = test_layout();
        layout.offsets[0] = 0;
        assert_eq!(layout.offset(0), 0);
        assert_eq!(layout.offset(1), -1);
        assert_eq!(layout.offset(MAX_PARAMS), -1);
    }

    /// 只有本帧内的有效返回槽可参与调用或读取。
    #[test]
    fn return_slots_must_match_the_frame() {
        unsafe extern "C" fn on_game_thread() -> bool {
            true
        }
        unsafe extern "C" fn off_game_thread() -> bool {
            false
        }
        unsafe extern "C" fn current_generation() -> u64 {
            1
        }
        unsafe extern "C" fn next_generation() -> u64 {
            2
        }

        let mut reflection = ReflectionBinds::unused_for_test();
        reflection.is_game_thread = on_game_thread;
        reflection.get_reflection_generation = current_generation;
        let layout = test_layout();
        let mut storage = [0u64; 1];
        let mut frame = core::mem::ManuallyDrop::new(CallBuffer {
            function: layout.function,
            generation: layout.generation,
            shape: layout.shape,
            params: ptr::NonNull::from(&mut storage).cast(),
            id: NonZeroU64::MIN,
            class_name: "<test>",
            function_name: "<test>",
            release: unexpected_release,
            live: mock_frame_live,
            slot_width: no_slots,
            _game_thread_only: PhantomData,
        });
        LIVE_FRAME.set(Some((
            frame.id.get(),
            frame.base_const().cast(),
            frame.function.cast_const(),
        )));
        let (params, result) = frame.invoke_addresses(&reflection, &layout).unwrap();
        assert_eq!(result, params.wrapping_add(4));
        assert_eq!(frame.checked_return_offset(&layout), Some(4));

        let void = FunctionLayout {
            shape: FrameShape {
                size: 0,
                return_offset: -1,
                ..layout.shape
            },
            ..layout
        };
        frame.shape = void.shape;
        let (params, result) = frame.invoke_addresses(&reflection, &void).unwrap();
        assert!(!params.is_null());
        assert!(result.is_null());
        LIVE_FRAME.set(None);
        assert!(frame.invoke_addresses(&reflection, &void).is_none());
        LIVE_FRAME.set(Some((
            frame.id.get(),
            frame.base_const().cast(),
            frame.function.cast_const(),
        )));

        reflection.is_game_thread = off_game_thread;
        assert!(frame.invoke_addresses(&reflection, &void).is_none());
        reflection.is_game_thread = on_game_thread;
        reflection.get_reflection_generation = next_generation;
        assert!(frame.invoke_addresses(&reflection, &void).is_none());
        reflection.get_reflection_generation = current_generation;

        frame.shape = layout.shape;
        for invalid in [
            void,
            FunctionLayout {
                function: ptr::dangling_mut::<u16>().cast(),
                ..layout
            },
            FunctionLayout {
                generation: layout.generation + 1,
                ..layout
            },
            FunctionLayout {
                shape: FrameShape {
                    size: 4,
                    ..layout.shape
                },
                ..layout
            },
            FunctionLayout {
                shape: FrameShape {
                    alignment: 8,
                    ..layout.shape
                },
                ..layout
            },
        ] {
            assert!(frame.invoke_addresses(&reflection, &invalid).is_none());
            assert!(frame.return_call(&invalid).is_none());
        }
        LIVE_FRAME.set(None);
        assert!(!frame.span_ok(1, usize::MAX));
        assert!(frame.raw_params().is_none());
        assert!(!frame.write_i32(0, 42));
        assert_eq!(frame.read_i32(0), None);
    }

    /// 事件与 RPC 入口各自需要宿主路由；缺路由或布局不符时不得退回其他入口。
    #[test]
    fn event_and_rpc_entries_require_their_host_route_and_a_matching_layout() {
        use binds::delegate_test_support::with_reflection;
        use core::cell::Cell;
        use std::sync::LazyLock;

        thread_local! {
            static DISPATCHES: Cell<usize> = const { Cell::new(0) };
        }
        unsafe extern "C" fn on_game_thread() -> bool {
            true
        }
        unsafe extern "C" fn current_generation() -> u64 {
            1
        }
        unsafe extern "C" fn dispatch(
            _: *mut c_void,
            _: *mut c_void,
            _: *mut u8,
            _: *mut u8,
        ) -> bool {
            DISPATCHES.with(|count| count.set(count.get() + 1));
            true
        }
        static NO_ROUTES: LazyLock<ReflectionBinds> = LazyLock::new(|| {
            let mut reflection = ReflectionBinds::unused_for_test();
            reflection.is_game_thread = on_game_thread;
            reflection.get_reflection_generation = current_generation;
            reflection
        });
        static ROUTES: LazyLock<ReflectionBinds> = LazyLock::new(|| {
            let mut reflection = ReflectionBinds::unused_for_test();
            reflection.is_game_thread = on_game_thread;
            reflection.get_reflection_generation = current_generation;
            reflection.invoke_event = Some(dispatch);
            reflection.invoke_rpc = Some(dispatch);
            reflection
        });

        let layout = test_layout();
        let mut storage = [0u64; 1];
        let mut frame = core::mem::ManuallyDrop::new(CallBuffer {
            function: layout.function,
            generation: layout.generation,
            shape: layout.shape,
            params: ptr::NonNull::from(&mut storage).cast(),
            id: NonZeroU64::MIN,
            class_name: "<test>",
            function_name: "<test>",
            release: unexpected_release,
            live: mock_frame_live,
            slot_width: no_slots,
            _game_thread_only: PhantomData,
        });
        LIVE_FRAME.set(Some((
            frame.id.get(),
            frame.base_const().cast(),
            frame.function.cast_const(),
        )));

        // 1) 缺少宿主 `InvokeEvent`/`InvokeRpc` 时直接失败，不借用实例或静态入口。
        with_reflection(&NO_ROUTES, || {
            assert!(!frame.invoke_event(ObjectPtr::null(), &layout));
            assert!(!frame.invoke_rpc(ObjectPtr::null(), &layout));
        });
        assert_eq!(DISPATCHES.with(|count| count.get()), 0);

        // 2) 返回槽、函数身份或世代不符时必须在分派前失败。
        let stale = [
            FunctionLayout {
                shape: FrameShape {
                    return_offset: -1,
                    ..layout.shape
                },
                ..layout
            },
            FunctionLayout {
                function: ptr::dangling_mut::<u16>().cast(),
                ..layout
            },
            FunctionLayout {
                generation: layout.generation + 1,
                ..layout
            },
        ];
        with_reflection(&ROUTES, || {
            for wrong in &stale {
                assert!(!frame.invoke_event(ObjectPtr::null(), wrong));
                assert!(!frame.invoke_rpc(ObjectPtr::null(), wrong));
            }
            assert_eq!(DISPATCHES.with(|count| count.get()), 0);
            // 3) 路由与布局都匹配时各分派一次，并按各自入口报告成功。
            assert!(frame.invoke_event(ObjectPtr::null(), &layout));
            assert!(frame.invoke_rpc(ObjectPtr::null(), &layout));
        });
        assert_eq!(DISPATCHES.with(|count| count.get()), 2);
        assert_eq!(DISPATCHES.with(Cell::get), 2);
        LIVE_FRAME.set(None);
    }

    #[test]
    fn legacy_buffer_access_rejects_same_generation_retirement() {
        unsafe extern "C" fn game_thread() -> bool {
            true
        }
        unsafe extern "C" fn generation() -> u64 {
            1
        }
        unsafe extern "C" fn param_length(_: *mut u8, _: *mut c_void, _: i32) -> i32 {
            7
        }
        unsafe extern "C" fn return_length(_: *mut u8, _: *mut c_void) -> i32 {
            9
        }
        unsafe extern "C" fn malformed_live(_: u64, _: *const c_void, _: *const c_void) -> i32 {
            2
        }

        thread_local! {
            static STRING_COPIES: core::cell::Cell<u32> = const { core::cell::Cell::new(0) };
        }

        unsafe extern "C" fn retire_during_array_string_size(
            _: *mut u8,
            _: *mut c_void,
            _: i32,
            _: i32,
            out: *mut c_char,
            _: i32,
        ) -> i32 {
            if out.is_null() {
                LIVE_FRAME.set(None);
            } else {
                STRING_COPIES.set(STRING_COPIES.get() + 1);
            }
            1
        }

        unsafe extern "C" fn frame_cell_read(
            params: *mut u8,
            function: *mut c_void,
            return_address: *mut u8,
            target: u32,
            param_index: i32,
            entry: i32,
            access: u32,
            kind: u32,
            mode: u32,
            out: *mut sys::RsValuePayload,
            _: *mut sys::RsValueError,
        ) -> bool {
            unsafe {
                if target == cell::FRAME_TARGET_PARAM
                    && access == cell::FRAME_ACCESS_ARRAY
                    && mode == cell::MODE_TEXT
                    && entry == 0
                    && !out.is_null()
                {
                    let written = retire_during_array_string_size(
                        params,
                        function,
                        param_index,
                        entry,
                        (*out).out_text,
                        (*out).capacity,
                    );
                    (*out).text_length = written;
                    return written >= 0;
                }
                if target == cell::FRAME_TARGET_RETURN {
                    // No element reads are expected from this fixture.
                    let _ = (return_address, kind);
                    return false;
                }
                false
            }
        }

        unsafe extern "C" fn frame_cell_write(
            _: *mut u8,
            _: *mut c_void,
            _: *mut u8,
            _: u32,
            _: i32,
            _: i32,
            _: u32,
            _: u32,
            _: u32,
            _: *const sys::RsValuePayload,
            _: *mut sys::RsValueError,
        ) -> bool {
            false
        }

        unsafe extern "C" fn frame_container_op(
            params: *mut u8,
            function: *mut c_void,
            _: *mut u8,
            target: u32,
            param_index: i32,
            op: u32,
            access: u32,
            _: i32,
            _: *const crate::script::ScriptValue,
            _: *const crate::script::ScriptValue,
            out_count: *mut i32,
            _: *mut sys::RsValueError,
        ) -> bool {
            unsafe {
                if access != cell::FRAME_ACCESS_ARRAY || op != cell::FRAME_CONTAINER_OP_LENGTH {
                    return false;
                }
                let count = if target == cell::FRAME_TARGET_PARAM {
                    param_length(params, function, param_index)
                } else if target == cell::FRAME_TARGET_RETURN {
                    return_length(params, function)
                } else {
                    0
                };
                if !out_count.is_null() {
                    *out_count = count;
                }
                true
            }
        }

        static REFLECTION: std::sync::LazyLock<ReflectionBinds> = std::sync::LazyLock::new(|| {
            let mut reflection = ReflectionBinds::unused_for_test();
            reflection.is_game_thread = game_thread;
            reflection.get_reflection_generation = generation;
            reflection.value_codec_frame_cell_read = Some(frame_cell_read);
            reflection.value_codec_frame_cell_write = Some(frame_cell_write);
            reflection.value_codec_frame_container_op = Some(frame_container_op);
            reflection
        });
        binds::delegate_test_support::with_reflection(&REFLECTION, || {
            let layout = test_layout();
            let mut storage = [0u64; 1];
            let mut frame = core::mem::ManuallyDrop::new(CallBuffer {
                function: layout.function,
                generation: layout.generation,
                shape: layout.shape,
                params: ptr::NonNull::from(&mut storage).cast(),
                id: NonZeroU64::MIN,
                class_name: layout.class_name,
                function_name: layout.function_name,
                release: unexpected_release,
                live: mock_frame_live,
                slot_width: no_slots,
                _game_thread_only: PhantomData,
            });
            let identity = (frame.id.get(), frame.base_const().cast(), frame.function.cast_const());
            LIVE_FRAME.set(Some(identity));
            assert!(frame.raw_params().is_some());
            assert!(frame.return_readable(&layout));
            assert_eq!(frame.param_array_length(0), 7);
            assert_eq!(frame.return_array_length(&layout), 9);
            STRING_COPIES.set(0);
            assert_eq!(frame.param_array_string(0, 0), None);
            assert_eq!(STRING_COPIES.get(), 0);
            assert!(!frame.is_current());
            LIVE_FRAME.set(Some(identity));

            let void = FunctionLayout {
                shape: FrameShape {
                    return_offset: -1,
                    ..layout.shape
                },
                ..layout
            };
            frame.shape = void.shape;
            assert!(frame.return_readable(&void));
            assert!(frame.return_call(&void).is_none());
            LIVE_FRAME.set(None);
            assert!(!frame.return_readable(&void));
            frame.shape = layout.shape;
            assert!(frame.generation_matches());
            assert!(frame.raw_params().is_none());
            assert!(!frame.return_readable(&layout));
            assert_eq!(frame.param_array_length(0), 0);
            assert_eq!(frame.return_array_length(&layout), 0);

            frame.live = malformed_live;
            assert!(frame.raw_params().is_none());
        });
    }

    #[test]
    fn frame_shapes_allow_zero_size_and_extended_alignment() {
        for (size, alignment) in [(0, 1), (32, 16), (33, 16), (8, 64)] {
            let shape = FrameShape {
                size,
                alignment,
                return_offset: -1,
            };
            let allocation = shape.allocation().unwrap();
            assert_eq!(allocation.size(), size.max(1) as usize);
            assert_eq!(allocation.align(), alignment as usize);
        }
    }

    #[test]
    fn drop_releases_host_token_even_when_frame_is_not_current() {
        use std::sync::atomic::{AtomicU64, Ordering};
        static RELEASED: AtomicU64 = AtomicU64::new(0);
        unsafe extern "C" fn release(id: u64) {
            RELEASED.store(id, Ordering::Relaxed);
        }
        let layout = test_layout();
        let frame = CallBuffer {
            function: layout.function,
            generation: layout.generation,
            shape: layout.shape,
            params: ptr::NonNull::dangling(),
            id: NonZeroU64::new(42).unwrap(),
            class_name: "<test>",
            function_name: "<test>",
            release,
            live: no_live_frame,
            slot_width: no_slots,
            _game_thread_only: PhantomData,
        };
        assert!(!frame.is_current());
        drop(frame);
        assert_eq!(RELEASED.load(Ordering::Relaxed), 42);
    }

    #[test]
    fn return_readable_rejects_stale_frames_before_container_reads() {
        let layout = test_layout();
        let frame = core::mem::ManuallyDrop::new(CallBuffer {
            function: layout.function,
            generation: layout.generation,
            shape: layout.shape,
            params: ptr::NonNull::dangling(),
            id: NonZeroU64::MIN,
            class_name: "<test>",
            function_name: "<test>",
            release: unexpected_release,
            live: no_live_frame,
            slot_width: no_slots,
            _game_thread_only: PhantomData,
        });
        // Without host reflection bindings the frame is never readable, even when
        // its shape and generation match: empty output must not mask a stale frame.
        assert!(!frame.return_readable(&layout));
        assert!(!frame.return_readable(&FunctionLayout {
            generation: layout.generation + 1,
            ..layout
        }));
        assert!(!frame.return_readable(&FunctionLayout {
            shape: FrameShape {
                size: 4,
                ..layout.shape
            },
            ..layout
        }));
    }

    #[test]
    fn struct_access_requires_a_host_verified_slot() {
        let layout = test_layout();
        let mut storage = [0u64; 1];
        let mut frame = core::mem::ManuallyDrop::new(CallBuffer {
            function: layout.function,
            generation: layout.generation,
            shape: layout.shape,
            params: ptr::NonNull::from(&mut storage).cast(),
            id: NonZeroU64::new(9).unwrap(),
            class_name: "<test>",
            function_name: "<test>",
            release: unexpected_release,
            live: no_live_frame,
            slot_width: no_slots,
            _game_thread_only: PhantomData,
        });
        // SAFETY: The optional struct-width binding is absent, so neither method
        // reaches the raw copy or read and no mirror layout is assumed.
        unsafe {
            assert!(!frame.write_struct_verified(0, "/Script/Test.FVector", &0u64));
            assert_eq!(frame.read_struct_verified::<u64>(0, "/Script/Test.FVector"), None);
            assert!(!frame.write_struct_verified(0, "/Script/Test.FVector", &0u32));
        }
    }

    #[test]
    fn struct_field_offset_requires_a_host() {
        assert!(!assert_struct_field_offset("/Script/Test.Point", "X", 0));
        assert!(!assert_struct_alignment("/Script/Test.Point", 8));
    }

    #[test]
    fn object_access_requires_a_host_validated_slot() {
        let layout = test_layout();
        let mut storage = [0u64; 1];
        let mut frame = core::mem::ManuallyDrop::new(CallBuffer {
            function: layout.function,
            generation: layout.generation,
            shape: layout.shape,
            params: ptr::NonNull::from(&mut storage).cast(),
            id: NonZeroU64::new(9).unwrap(),
            class_name: "<test>",
            function_name: "<test>",
            release: unexpected_release,
            live: no_live_frame,
            slot_width: no_slots,
            _game_thread_only: PhantomData,
        });
        // Without the optional object-kind binding object access fails closed.
        assert_eq!(frame.object_slot_kind(0), None);
        assert!(!frame.write_object(0, ObjectPtr::null()));
        assert!(frame.read_object(0).is_none());
    }

    #[test]
    fn frame_description_rejects_invalid_layouts() {
        let mut out = [-1; FRAME_HEADER_WORDS + MAX_PARAMS];
        out[..5].copy_from_slice(&[12, 4, 8, 0, 4]);
        assert_eq!(&decode_frame(&out, 2).unwrap().1[..3], &[0, 4, -1]);
        for (index, invalid) in [(0, -1), (1, 0), (1, 3), (2, 12), (2, -2), (4, 0), (4, 8), (4, 12)]
        {
            let mut invalid_out = out;
            invalid_out[index] = invalid;
            assert!(decode_frame(&invalid_out, 2).is_none());
        }
        assert!(decode_frame(&out, MAX_PARAMS + 1).is_none());
    }

    #[test]
    fn ordered_parameter_lists_have_distinct_cache_keys() {
        let key = layout_key("Class", "Function", &["A", "B"], &[0, 0]);
        assert_ne!(key, layout_key("Class", "Function", &["B", "A"], &[0, 0]));
        assert_ne!(key, layout_key("Class", "Function", &["A"], &[0]));
        assert_ne!(key, layout_key("Class", "Function", &["A", "B"], &[0, 1]));
        assert_ne!(key, layout_key("Class", "Function", &["A", "B"], &[]));
    }

    #[test]
    fn missing_param_flags_binding_only_rejects_direction_checked_layouts() {
        let function = core::ptr::null_mut();
        assert!(
            !validate_param_directions(None, function, &["Input"], &[sys::PARAM_DIRECTION_IN],)
        );
        assert!(validate_param_directions(None, function, &["Input"], &[]));
        assert!(validate_param_directions(None, function, &[], &[]));
    }

    #[test]
    fn direction_checked_layout_requires_matching_named_param_flags() {
        unsafe extern "C" fn get_param_flags(
            _: *mut c_void,
            name: *const core::ffi::c_char,
        ) -> u32 {
            // SAFETY: the validator passes a live CString to the host binding.
            match unsafe { std::ffi::CStr::from_ptr(name) }.to_bytes() {
                b"Input" => PARAM_FLAG_FOUND,
                b"Output" => PARAM_FLAG_FOUND | 1,
                b"ReturnValue" => PARAM_FLAG_FOUND | 8,
                _ => 0,
            }
        }

        let function = core::ptr::null_mut();
        let directions = [sys::PARAM_DIRECTION_IN, sys::PARAM_DIRECTION_OUT];
        for (name, matches) in
            [("Output", true), ("Input", false), ("Missing", false), ("ReturnValue", false)]
        {
            assert_eq!(
                validate_param_directions(
                    Some(get_param_flags),
                    function,
                    &["Input", name],
                    &directions
                ),
                matches,
                "unexpected direction check result for {name}"
            );
        }
    }

    #[test]
    fn indexed_delegate_signature_rejects_direction_drift_before_using_slots() {
        unsafe extern "C" fn flags(_: *mut c_void, name: *const core::ffi::c_char) -> u32 {
            match unsafe { std::ffi::CStr::from_ptr(name) }.to_bytes() {
                b"Input" => PARAM_FLAG_FOUND,
                b"Output" => PARAM_FLAG_FOUND | 1,
                b"InOut" => PARAM_FLAG_FOUND | 1 | 2,
                b"ConstRef" => PARAM_FLAG_FOUND | 2 | 4,
                b"ReturnValue" => PARAM_FLAG_FOUND | 8,
                _ => 0,
            }
        }
        let function = core::ptr::null_mut();
        let names = ["Input", "Output", "InOut", "ConstRef"];
        let directions = [
            sys::PARAM_DIRECTION_IN,
            sys::PARAM_DIRECTION_OUT,
            sys::PARAM_DIRECTION_INOUT,
            sys::PARAM_DIRECTION_CONST_REF,
        ];
        let offsets = [0, 4, 8, 12];
        let validate = |binding, names: &[&str], directions: &[u8], offsets: &[i32]| {
            validate_indexed_param_directions(
                binding,
                |_, index| index * 4,
                function,
                names,
                directions,
                offsets,
            )
        };
        assert!(validate(Some(flags), &names, &directions, &offsets));
        assert!(validate(None, &[], &[], &[]));
        assert!(!validate(None, &names, &directions, &offsets));
        assert!(!validate(Some(flags), &names, &[], &offsets));
        for (index, &direction) in directions.iter().enumerate() {
            let mut drifted = directions;
            drifted[index] = directions[(index + 1) % directions.len()];
            assert_ne!(drifted[index], direction);
            assert!(!validate(Some(flags), &names, &drifted, &offsets));
        }
        assert!(!validate(Some(flags), &["ReturnValue"], &directions[..1], &offsets[..1]));
        assert!(!validate(Some(flags), &names, &directions, &[0, 4, 12, 8]));
    }

    #[test]
    fn host_param_flags_map_to_generated_directions() {
        assert_eq!(direction_from_flags(16), Some(sys::PARAM_DIRECTION_IN));
        assert_eq!(direction_from_flags(16 | 1), Some(sys::PARAM_DIRECTION_OUT));
        assert_eq!(direction_from_flags(16 | 1 | 2), Some(sys::PARAM_DIRECTION_INOUT));
        assert_eq!(direction_from_flags(16 | 2), Some(sys::PARAM_DIRECTION_INOUT));
        assert_eq!(direction_from_flags(16 | 1 | 4), Some(sys::PARAM_DIRECTION_CONST_REF));
        assert_eq!(direction_from_flags(16 | 2 | 4), Some(sys::PARAM_DIRECTION_CONST_REF));
        assert_eq!(direction_from_flags(16 | 4), Some(sys::PARAM_DIRECTION_IN));
        assert_eq!(direction_from_flags(16 | 1 | 2 | 4), Some(sys::PARAM_DIRECTION_CONST_REF));
        assert_eq!(direction_from_flags(0), None);
        assert_eq!(direction_from_flags(16 | 8), None);
    }

    #[test]
    fn resolved_layout_validates_directions_without_re_resolution() {
        unsafe extern "C" fn on_game_thread() -> bool {
            true
        }
        unsafe extern "C" fn generation() -> u64 {
            1
        }
        unsafe extern "C" fn flags(_: *mut c_void, name: *const core::ffi::c_char) -> u32 {
            // SAFETY: the validator passes a live CString to the host binding.
            match unsafe { std::ffi::CStr::from_ptr(name) }.to_bytes() {
                b"Input" => PARAM_FLAG_FOUND,
                b"Output" => PARAM_FLAG_FOUND | 1,
                _ => 0,
            }
        }
        static REFLECTION: std::sync::LazyLock<ReflectionBinds> = std::sync::LazyLock::new(|| {
            let mut reflection = ReflectionBinds::unused_for_test();
            reflection.is_game_thread = on_game_thread;
            reflection.get_reflection_generation = generation;
            reflection.get_param_flags = Some(flags);
            reflection
        });
        let layout = test_layout();
        let names = ["Input", "Output"];
        let directions = [sys::PARAM_DIRECTION_IN, sys::PARAM_DIRECTION_OUT];
        crate::binds::delegate_test_support::with_reflection(&REFLECTION, || {
            assert!(layout.validate_parameter_directions(&names, &directions));
            assert!(!layout.validate_parameter_directions(&names, &[directions[1], directions[0]]));
            assert!(!layout.validate_parameter_directions(&names, &[directions[0]]));
            assert!(layout.validate_parameter_directions(&[], &[]));
            let mut stale = test_layout();
            stale.generation = 9;
            assert!(!stale.validate_parameter_directions(&names, &directions));
        });
    }
}

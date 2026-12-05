//! 基于反射绑定的类型化引擎调用。
//!
//! 这些包装器是针对反射接口手写的；代码生成阶段会从 UHT 反射 JSON
//! 生成相同的调用。

use core::ffi::{c_char, c_void};
use std::ffi::CString;
use std::ptr;

use crate::binds::{self, ReflectionBinds};

/// [`FunctionLayout`] 记录的最大命名参数数量。
const MAX_PARAMS: usize = 64;

/// 非拥有的引擎对象指针。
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
    pub fn from_raw(raw: *mut c_void) -> Self {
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
        Self::from_raw(unsafe { (reflection.get_object_pointer)(id) })
    }

    /// 返回底层的原始指针。
    pub fn raw(self) -> *mut c_void {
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

    /// 非拥有的类型化句柄。
    pub fn handle<T: ?Sized>(self) -> crate::object::UObj<T> {
        crate::object::UObj::from_id(self.id())
    }

    /// 解析对象路径（如 `/Script/Engine.KismetMathLibrary`）对应的类默认对象。
    pub fn class_default_object(class_path: &str) -> Option<Self> {
        let reflection = binds::reflection()?;
        let class = find_class(reflection, class_path)?;

        // SAFETY: 该类由宿主解析，且该绑定返回 CDO。
        let default_object = unsafe { (reflection.get_class_default_object)(class) };
        (!default_object.is_null()).then_some(Self::from_raw(default_object))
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
        (!class.is_null()).then_some(Self::from_raw(class))
    }

    /// 所在的外部对象。
    pub fn outer(self) -> Option<Self> {
        let reflection = binds::reflection()?;
        // SAFETY: 与 `class` 相同。
        let outer = unsafe { (reflection.get_object_outer)(self.raw) };
        (!outer.is_null()).then_some(Self::from_raw(outer))
    }

    /// 对象所属的世界；非世界对象返回空。
    pub fn world(self) -> Option<Self> {
        let reflection = binds::reflection()?;
        // SAFETY: 与 `class` 相同。
        let world = unsafe { (reflection.get_object_world)(self.raw) };
        (!world.is_null()).then_some(Self::from_raw(world))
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
        (!object.is_null()).then_some(Self::from_raw(object))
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
        (!object.is_null()).then_some(Self::from_raw(object))
    }

    /// 按资产路径加载对象。
    pub fn load(path: &str) -> Option<Self> {
        let reflection = binds::reflection()?;
        let path = CString::new(path).ok()?;

        // SAFETY: 路径以 NUL 结尾，且在加载期间保持有效。
        let object = unsafe { (reflection.load_object)(path.as_ptr()) };
        (!object.is_null()).then_some(Self::from_raw(object))
    }

    /// 按资产路径加载类。
    pub fn load_class(path: &str) -> Option<Self> {
        let reflection = binds::reflection()?;
        let path = CString::new(path).ok()?;

        // SAFETY: 与 `load` 相同。
        let class = unsafe { (reflection.load_class)(path.as_ptr()) };
        (!class.is_null()).then_some(Self::from_raw(class))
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

    let mut buffer = vec![0u8; needed as usize + 1];
    let written = read(buffer.as_mut_ptr() as *mut c_char, buffer.len() as i32);
    if written < 0 {
        return None;
    }

    buffer.truncate(written as usize);
    String::from_utf8(buffer).ok()
}

/// 由对象路径解析类。
pub(crate) fn find_class(reflection: &ReflectionBinds, class_path: &str) -> Option<*mut c_void> {
    let path = CString::new(class_path).ok()?;

    // SAFETY: 路径以 NUL 结尾，且在本次调用期间保持有效。
    let class = unsafe { (reflection.find_class)(path.as_ptr()) };
    (!class.is_null()).then_some(class)
}

/// 已解析的引擎函数及其参数偏移。
#[derive(Clone, Copy)]
pub struct FunctionLayout {
    pub class: *mut c_void,
    pub function: *mut c_void,
    pub parms_size: i32,
    pub return_offset: i32,
    offsets: [i32; MAX_PARAMS],
}

// 布局缓存在静态量中，且仅在游戏线程上使用；其中的指针是进程生命周期内
// 由引擎持有的不透明句柄。
unsafe impl Send for FunctionLayout {}
unsafe impl Sync for FunctionLayout {}

impl FunctionLayout {
    /// 解析 `class_path` 与 `function_name`，以及具名参数（按声明顺序）的偏移。
    pub fn resolve(class_path: &str, function_name: &str, param_names: &[&str]) -> Option<Self> {
        let reflection = binds::reflection()?;
        let class = find_class(reflection, class_path)?;
        let function_c = CString::new(function_name).ok()?;

        // SAFETY: 类有效，且名称在调用期间以 NUL 结尾。
        let function = unsafe { (reflection.find_function)(class, function_c.as_ptr()) };
        if function.is_null() {
            return None;
        }

        // SAFETY: `class` and `function` were resolved by the host and are alive for
        // the lifetime of the module.
        unsafe { Self::for_function(class, function, param_names) }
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
        let reflection = binds::reflection()?;
        if class.is_null() || function.is_null() {
            return None;
        }

        if param_names.len() > MAX_PARAMS {
            crate::log_error(&format!(
                "engine: too many parameters for {function:?} (max {MAX_PARAMS})"
            ));
            return None;
        }

        // SAFETY: 函数指针由宿主解析。
        let parms_size = unsafe { (reflection.get_parms_size)(function) };
        if parms_size < 0 {
            crate::log_error(&format!("engine: invalid parameter size for {function:?}"));
            return None;
        }

        let mut offsets = [0i32; MAX_PARAMS];
        for (index, param_name) in param_names.iter().enumerate() {
            let name = CString::new(*param_name).ok()?;

            // SAFETY: 与 `find_function` 相同。
            let offset = unsafe { (reflection.get_property_offset)(function, name.as_ptr()) };
            if offset < 0 {
                return None;
            }

            offsets[index] = offset;
        }

        let return_name = CString::new("ReturnValue").ok()?;

        // SAFETY: 与 `find_function` 相同。
        let return_offset =
            unsafe { (reflection.get_property_offset)(function, return_name.as_ptr()) };

        Some(Self {
            class,
            function,
            parms_size,
            return_offset,
            offsets,
        })
    }

    /// 第 `index` 个参数的偏移；未解析时为 -1。
    pub fn offset(&self, index: usize) -> i32 {
        self.offsets.get(index).copied().unwrap_or(-1)
    }
}

/// 与 UE 参数帧对齐要求一致的缓冲区字块。
///
/// 引擎参数可能包含 `alignas(16)` 的值类型（如 `FVector4`、`FMatrix`、`FQuat`），
/// 因此缓冲区不能只按 `u64` 对齐。
#[repr(C, align(16))]
#[derive(Clone, Copy)]
struct AlignedWords<const N: usize>([u64; N]);

/// 小型调用参数使用栈内缓冲区，避免零/少参数调用每次分配堆内存。
enum CallWords {
    Inline(AlignedWords<4>),
    Heap(Vec<u128>),
}

// `Vec<u128>` 为堆缓冲区提供 16 字节对齐；Rureal 仅支持 64 位 UE 目标。
const _: () = assert!(core::mem::align_of::<u128>() >= 16);

impl CallWords {
    fn as_mut_ptr(&mut self) -> *mut u8 {
        match self {
            Self::Inline(words) => words.0.as_mut_ptr() as *mut u8,
            Self::Heap(words) => words.as_mut_ptr() as *mut u8,
        }
    }

    fn as_ptr(&self) -> *const u8 {
        match self {
            Self::Inline(words) => words.0.as_ptr() as *const u8,
            Self::Heap(words) => words.as_ptr() as *const u8,
        }
    }
}

/// 单次调用的参数缓冲区；drop 时销毁参数。
pub struct CallBuffer {
    function: *mut c_void,
    parms_size: i32,
    words: CallWords,
}

impl CallBuffer {
    /// 为 `layout` 分配并初始化参数缓冲区。
    pub fn new(layout: &FunctionLayout) -> Option<Self> {
        // SAFETY: 该布局是由宿主为这个 UFunction 解析的。
        unsafe { Self::for_function(layout.function, layout.parms_size) }
    }

    /// 为原始 UFunction 分配并初始化参数缓冲区。
    ///
    /// 委派签名等由宿主解析、但没有类包装的函数使用此入口。
    ///
    /// # Safety
    /// `function` 必须是宿主拥有的存活 UFunction，且其参数大小与
    /// `parms_size` 一致。
    pub unsafe fn for_function(function: *mut c_void, parms_size: i32) -> Option<Self> {
        let reflection = binds::reflection()?;
        if function.is_null() || parms_size < 0 {
            return None;
        }

        // 无参函数仍需要一个有效的缓冲区地址供反射调用使用。
        let word_count = (parms_size as usize).div_ceil(8) + 1;
        let mut words = if word_count <= 4 {
            CallWords::Inline(AlignedWords([0; 4]))
        } else {
            CallWords::Heap(vec![0u128; word_count.div_ceil(2)])
        };

        // SAFETY: 缓冲区足够容纳该函数的参数。
        unsafe { (reflection.initialize_params)(function, words.as_mut_ptr()) };

        Some(Self {
            function,
            parms_size,
            words,
        })
    }

    /// 提供给自行管理调用的宿主的原始参数缓冲区。
    pub fn raw_params(&mut self) -> *mut u8 {
        self.words.as_mut_ptr()
    }

    fn base(&mut self) -> *mut u8 {
        self.words.as_mut_ptr()
    }

    fn base_const(&self) -> *const u8 {
        self.words.as_ptr()
    }

    fn span_ok(&self, offset: i32, size: usize) -> bool {
        offset >= 0 && offset as usize + size <= self.parms_size as usize
    }

    /// 在 `offset` 处写入普通值。
    pub fn write_struct<T: Copy>(&mut self, offset: i32, value: &T) -> bool {
        let size = core::mem::size_of::<T>();
        if !self.span_ok(offset, size) {
            crate::log_error(&format!(
                "engine: write out of bounds (offset {offset}, size {size})"
            ));
            return false;
        }

        // SAFETY: 已在上面完成边界检查。
        unsafe {
            ptr::copy_nonoverlapping(
                value as *const T as *const u8,
                self.base().add(offset as usize),
                size,
            )
        };
        true
    }

    /// 从 `offset` 处读取普通值。
    pub fn read_struct<T: Copy>(&self, offset: i32) -> Option<T> {
        let size = core::mem::size_of::<T>();
        if !self.span_ok(offset, size) {
            crate::log_error(&format!("engine: read out of bounds (offset {offset}, size {size})"));
            return None;
        }

        let mut value = core::mem::MaybeUninit::<T>::uninit();

        // SAFETY: 已在上面完成边界检查；T 为 Copy。
        unsafe {
            ptr::copy_nonoverlapping(
                self.base_const().add(offset as usize),
                value.as_mut_ptr() as *mut u8,
                size,
            );
            Some(value.assume_init())
        }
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
        if !self.span_ok(offset, 1) {
            return false;
        }

        // SAFETY: 已对单个字节完成边界检查。
        unsafe { *self.base().add(offset as usize) = u8::from(value) };
        true
    }

    /// 写入对象指针参数。
    pub fn write_object(&mut self, offset: i32, object: ObjectPtr) -> bool {
        self.write_struct(offset, &(object.raw() as usize))
    }

    /// 赋值 FString 参数槽。
    pub fn set_string(&mut self, offset: i32, value: &str) -> bool {
        let Some(reflection) = binds::reflection() else {
            return false;
        };
        if !self.span_ok(offset, core::mem::size_of::<usize>() * 2) {
            return false;
        }
        let Ok(value) = CString::new(value) else {
            return false;
        };

        // SAFETY: 该槽已由 `InitializeParams` 初始化。
        unsafe { (reflection.set_string_param)(self.base().add(offset as usize), value.as_ptr()) };
        true
    }

    /// 赋值 FName 参数槽。
    pub fn set_name(&mut self, offset: i32, value: &str) -> bool {
        let Some(reflection) = binds::reflection() else {
            return false;
        };
        if !self.span_ok(offset, core::mem::size_of::<usize>()) {
            return false;
        }
        let Ok(value) = CString::new(value) else {
            return false;
        };

        // SAFETY: 该槽已由 `InitializeParams` 初始化。
        unsafe { (reflection.set_name_param)(self.base().add(offset as usize), value.as_ptr()) };
        true
    }

    /// 赋值 FUtf8String 参数槽。
    pub fn set_utf8_string(&mut self, offset: i32, value: &str) -> bool {
        let Some(reflection) = binds::reflection() else {
            return false;
        };
        if !self.span_ok(offset, core::mem::size_of::<usize>() * 2) {
            return false;
        }
        let Ok(value) = CString::new(value) else {
            return false;
        };

        // SAFETY: 该槽已由 `InitializeParams` 初始化。
        unsafe {
            (reflection.set_utf8_string_param)(self.base().add(offset as usize), value.as_ptr())
        };
        true
    }

    /// 读取 FUtf8String 参数槽。
    pub fn read_utf8_string(&self, offset: i32) -> Option<String> {
        let reflection = binds::reflection()?;
        self.read_utf8_slot(
            offset,
            reflection.copy_utf8_string_param,
            core::mem::size_of::<usize>() * 2,
        )
    }

    /// 赋值 FText 参数槽。
    pub fn set_text(&mut self, offset: i32, value: &str) -> bool {
        let Some(reflection) = binds::reflection() else {
            return false;
        };
        if !self.span_ok(offset, core::mem::size_of::<usize>() * 2) {
            return false;
        }
        let Ok(value) = CString::new(value) else {
            return false;
        };

        // SAFETY: 该槽已由 `InitializeParams` 初始化。
        unsafe { (reflection.set_text_param)(self.base().add(offset as usize), value.as_ptr()) };
        true
    }

    /// 赋值软引用参数槽。
    pub fn set_soft_path(&mut self, offset: i32, value: &str) -> bool {
        let Some(reflection) = binds::reflection() else {
            return false;
        };
        if !self.span_ok(offset, core::mem::size_of::<usize>() * 2) {
            return false;
        }
        let Ok(value) = CString::new(value) else {
            return false;
        };

        // SAFETY: 该槽已由 `InitializeParams` 初始化。
        unsafe {
            (reflection.set_soft_path_param)(self.base().add(offset as usize), value.as_ptr())
        };
        true
    }

    /// 读取 FName 参数槽为字符串。
    pub fn read_name(&self, offset: i32) -> Option<String> {
        let reflection = binds::reflection()?;
        if !self.span_ok(offset, core::mem::size_of::<usize>()) {
            return None;
        }

        let slot = unsafe { self.base_const().add(offset as usize) };

        // SAFETY: 该槽保存着已初始化的 FName。
        let needed = unsafe { (reflection.copy_name_param)(slot, ptr::null_mut(), 0) };
        if needed < 0 {
            return None;
        }

        let mut buffer = vec![0u8; needed as usize + 1];
        // SAFETY: 缓冲区的生命周期长于该调用，且留有终止符空间。
        let written = unsafe {
            (reflection.copy_name_param)(
                slot,
                buffer.as_mut_ptr() as *mut c_char,
                buffer.len() as i32,
            )
        };
        if written < 0 {
            return None;
        }

        buffer.truncate(written as usize);
        String::from_utf8(buffer).ok()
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

    /// 读取 u8 参数。
    pub fn read_u8(&self, offset: i32) -> Option<u8> {
        self.read_struct(offset)
    }

    /// 读取布尔参数。
    pub fn read_bool(&self, offset: i32) -> Option<bool> {
        if !self.span_ok(offset, 1) {
            return None;
        }

        // SAFETY: 已对单个字节完成边界检查。
        Some(unsafe { *self.base_const().add(offset as usize) != 0 })
    }

    /// 读取对象指针参数。
    pub fn read_object(&self, offset: i32) -> Option<ObjectPtr> {
        Some(ObjectPtr::from_raw(self.read_struct::<usize>(offset)? as *mut c_void))
    }

    /// 读取 FString 参数槽为 UTF-8 字符串。
    pub fn read_string(&self, offset: i32) -> Option<String> {
        let reflection = binds::reflection()?;
        self.read_utf8_slot(offset, reflection.copy_string_param, core::mem::size_of::<usize>() * 2)
    }

    /// 读取 FText 参数槽为 UTF-8 字符串。
    pub fn read_text(&self, offset: i32) -> Option<String> {
        let reflection = binds::reflection()?;
        self.read_utf8_slot(offset, reflection.copy_text_param, core::mem::size_of::<usize>() * 2)
    }

    /// 读取软引用参数槽为路径字符串。
    pub fn read_soft_path(&self, offset: i32) -> Option<String> {
        let reflection = binds::reflection()?;
        self.read_utf8_slot(
            offset,
            reflection.copy_soft_path_param,
            core::mem::size_of::<usize>() * 2,
        )
    }

    fn read_utf8_slot(
        &self,
        offset: i32,
        reader: unsafe extern "C" fn(*const u8, *mut c_char, i32) -> i32,
        minimum_size: usize,
    ) -> Option<String> {
        if !self.span_ok(offset, minimum_size) {
            return None;
        }

        let slot = unsafe { self.base_const().add(offset as usize) };

        // SAFETY: 该槽保存着已初始化的字符串类值。
        let needed = unsafe { reader(slot, ptr::null_mut(), 0) };
        if needed < 0 {
            return None;
        }

        let mut buffer = vec![0u8; needed as usize + 1];
        // SAFETY: 缓冲区的生命周期长于该调用，且留有终止符空间。
        let written =
            unsafe { reader(slot, buffer.as_mut_ptr() as *mut c_char, buffer.len() as i32) };
        if written < 0 {
            return None;
        }

        buffer.truncate(written as usize);
        String::from_utf8(buffer).ok()
    }

    /// 为容器参数访问解析宿主绑定、参数缓冲区与函数。
    fn param_call(&self) -> Option<(&'static ReflectionBinds, *mut u8, *mut c_void)> {
        let reflection = binds::reflection()?;
        if self.function.is_null() {
            return None;
        }

        Some((reflection, self.base_const() as *mut u8, self.function))
    }

    /// 读取容器参数的元素数量。
    pub fn param_array_length(&self, index: usize) -> i32 {
        let Some((reflection, params, function)) = self.param_call() else {
            return 0;
        };
        // SAFETY: 宿主按描述符解析该数组参数。
        unsafe { (reflection.get_param_array_length)(params, function, index as i32) }
    }

    /// 调整容器参数的大小。
    pub fn resize_param_array(&mut self, index: usize, length: i32) -> bool {
        let Some((reflection, params, function)) = self.param_call() else {
            return false;
        };
        // SAFETY: 与 `param_array_length` 相同。
        unsafe { (reflection.resize_param_array)(params, function, index as i32, length) }
    }

    /// 读取数组元素或映射键/值数值。
    fn param_container_number(
        &self,
        index: usize,
        entry: i32,
        kind: u32,
        reader: unsafe extern "C" fn(*mut u8, *mut c_void, i32, i32, u32) -> f64,
    ) -> f64 {
        let Some((_, params, function)) = self.param_call() else {
            return 0.0;
        };
        // SAFETY: 宿主按描述符解析该容器参数。
        unsafe { reader(params, function, index as i32, entry, kind) }
    }

    /// 写入数组元素数值。
    pub fn set_param_array_number(
        &mut self,
        index: usize,
        entry: i32,
        kind: u32,
        value: f64,
    ) -> bool {
        let Some((reflection, params, function)) = self.param_call() else {
            return false;
        };
        // SAFETY: 与 `param_array_length` 相同。
        unsafe {
            (reflection.set_param_array_number)(params, function, index as i32, entry, kind, value)
        }
    }

    /// 读取数组元素数值。
    pub fn param_array_number(&self, index: usize, entry: i32, kind: u32) -> f64 {
        let Some((reflection, _, _)) = self.param_call() else {
            return 0.0;
        };
        self.param_container_number(index, entry, kind, reflection.get_param_array_number)
    }

    /// 读取容器参数元素字符串。
    fn param_container_string(
        &self,
        index: usize,
        entry: i32,
        reader: unsafe extern "C" fn(*mut u8, *mut c_void, i32, i32, *mut c_char, i32) -> i32,
    ) -> Option<String> {
        let (_, params, function) = self.param_call()?;
        let needed = unsafe { reader(params, function, index as i32, entry, ptr::null_mut(), 0) };
        if needed < 0 {
            return None;
        }

        let mut buffer = vec![0u8; needed as usize + 1];
        let written = unsafe {
            reader(
                params,
                function,
                index as i32,
                entry,
                buffer.as_mut_ptr() as *mut c_char,
                buffer.len() as i32,
            )
        };
        if written < 0 {
            return None;
        }

        buffer.truncate(written as usize);
        String::from_utf8(buffer).ok()
    }

    /// 读取数组元素字符串。
    pub fn param_array_string(&self, index: usize, entry: i32) -> Option<String> {
        let (reflection, _, _) = self.param_call()?;
        self.param_container_string(index, entry, reflection.get_param_array_string)
    }

    /// 写入数组元素字符串。
    pub fn set_param_array_string(&mut self, index: usize, entry: i32, value: &str) -> bool {
        let Some((reflection, params, function)) = self.param_call() else {
            return false;
        };
        let Ok(value) = CString::new(value) else {
            return false;
        };
        // SAFETY: 宿主把 UTF-8 值拷贝到元素中。
        unsafe {
            (reflection.set_param_array_string)(
                params,
                function,
                index as i32,
                entry,
                value.as_ptr(),
            )
        }
    }

    /// 读取数组元素对象 id。
    pub fn param_array_object(&self, index: usize, entry: i32) -> u64 {
        let Some((reflection, params, function)) = self.param_call() else {
            return 0;
        };
        // SAFETY: 宿主按描述符解析该数组参数。
        unsafe { (reflection.get_param_array_object)(params, function, index as i32, entry) }
    }

    /// 写入数组元素对象 id。
    pub fn set_param_array_object(&mut self, index: usize, entry: i32, value: u64) -> bool {
        let Some((reflection, params, function)) = self.param_call() else {
            return false;
        };
        // SAFETY: 与 `param_array_object` 相同。
        unsafe { (reflection.set_param_array_object)(params, function, index as i32, entry, value) }
    }

    /// 映射条目数量。
    pub fn param_map_length(&self, index: usize) -> i32 {
        let Some((reflection, params, function)) = self.param_call() else {
            return 0;
        };
        // SAFETY: 宿主按描述符解析该映射参数。
        unsafe { (reflection.get_param_map_length)(params, function, index as i32) }
    }

    /// 读取映射键数值。
    pub fn param_map_key_number(&self, index: usize, entry: i32, kind: u32) -> f64 {
        let Some((reflection, _, _)) = self.param_call() else {
            return 0.0;
        };
        self.param_container_number(index, entry, kind, reflection.get_param_map_key_number)
    }

    /// 读取映射值数值。
    pub fn param_map_value_number(&self, index: usize, entry: i32, kind: u32) -> f64 {
        let Some((reflection, _, _)) = self.param_call() else {
            return 0.0;
        };
        self.param_container_number(index, entry, kind, reflection.get_param_map_value_number)
    }

    /// 读取映射键字符串。
    pub fn param_map_key_string(&self, index: usize, entry: i32) -> Option<String> {
        let (reflection, _, _) = self.param_call()?;
        self.param_container_string(index, entry, reflection.get_param_map_key_string)
    }

    /// 读取映射值字符串。
    pub fn param_map_value_string(&self, index: usize, entry: i32) -> Option<String> {
        let (reflection, _, _) = self.param_call()?;
        self.param_container_string(index, entry, reflection.get_param_map_value_string)
    }

    /// 读取映射键对象 id。
    pub fn param_map_key_object(&self, index: usize, entry: i32) -> u64 {
        let Some((reflection, params, function)) = self.param_call() else {
            return 0;
        };
        // SAFETY: 宿主按描述符解析该映射参数。
        unsafe { (reflection.get_param_map_key_object)(params, function, index as i32, entry) }
    }

    /// 读取映射值对象 id。
    pub fn param_map_value_object(&self, index: usize, entry: i32) -> u64 {
        let Some((reflection, params, function)) = self.param_call() else {
            return 0;
        };
        // SAFETY: 与 `param_map_key_object` 相同。
        unsafe { (reflection.get_param_map_value_object)(params, function, index as i32, entry) }
    }

    /// 清空映射参数。
    pub fn clear_param_map(&mut self, index: usize) -> bool {
        let Some((reflection, params, function)) = self.param_call() else {
            return false;
        };
        // SAFETY: 与 `param_map_length` 相同。
        unsafe { (reflection.clear_param_map)(params, function, index as i32) }
    }

    /// 添加映射条目。
    pub fn add_param_map_value(
        &mut self,
        index: usize,
        key: &crate::script::ScriptValue,
        value: &crate::script::ScriptValue,
    ) -> bool {
        let Some((reflection, params, function)) = self.param_call() else {
            return false;
        };
        // SAFETY: 键与值在本次调用期间保持有效。
        unsafe { (reflection.add_param_map_value)(params, function, index as i32, key, value) }
    }

    /// 集合元素数量。
    pub fn param_set_length(&self, index: usize) -> i32 {
        let Some((reflection, params, function)) = self.param_call() else {
            return 0;
        };
        // SAFETY: 宿主按描述符解析该集合参数。
        unsafe { (reflection.get_param_set_length)(params, function, index as i32) }
    }

    /// 读取集合元素数值。
    pub fn param_set_element_number(&self, index: usize, entry: i32, kind: u32) -> f64 {
        let Some((reflection, _, _)) = self.param_call() else {
            return 0.0;
        };
        self.param_container_number(index, entry, kind, reflection.get_param_set_element_number)
    }

    /// 读取集合元素字符串。
    pub fn param_set_element_string(&self, index: usize, entry: i32) -> Option<String> {
        let (reflection, _, _) = self.param_call()?;
        self.param_container_string(index, entry, reflection.get_param_set_element_string)
    }

    /// 读取集合元素对象 id。
    pub fn param_set_element_object(&self, index: usize, entry: i32) -> u64 {
        let Some((reflection, params, function)) = self.param_call() else {
            return 0;
        };
        // SAFETY: 宿主按描述符解析该集合参数。
        unsafe { (reflection.get_param_set_element_object)(params, function, index as i32, entry) }
    }

    /// 清空集合参数。
    pub fn clear_param_set(&mut self, index: usize) -> bool {
        let Some((reflection, params, function)) = self.param_call() else {
            return false;
        };
        // SAFETY: 与 `param_set_length` 相同。
        unsafe { (reflection.clear_param_set)(params, function, index as i32) }
    }

    /// 添加集合元素。
    pub fn add_param_set_value(
        &mut self,
        index: usize,
        value: &crate::script::ScriptValue,
    ) -> bool {
        let Some((reflection, params, function)) = self.param_call() else {
            return false;
        };
        // SAFETY: 值在本次调用期间保持有效。
        unsafe { (reflection.add_param_set_value)(params, function, index as i32, value) }
    }

    /// 为容器返回值访问解析返回槽与函数。
    fn return_call(&self, layout: &FunctionLayout) -> Option<(*mut u8, *mut c_void)> {
        if layout.return_offset < 0 || self.function.is_null() {
            return None;
        }
        Some((
            unsafe { self.base_const().add(layout.return_offset as usize) as *mut u8 },
            self.function,
        ))
    }

    /// 数组返回值长度。
    pub fn return_array_length(&self, layout: &FunctionLayout) -> i32 {
        let Some((address, function)) = self.return_call(layout) else {
            return 0;
        };
        let Some(reflection) = binds::reflection() else {
            return 0;
        };
        // SAFETY: 返回槽与函数属于同一次调用。
        unsafe { (reflection.get_return_array_length)(address, function) }
    }

    /// 读取数组返回值元素数值。
    pub fn return_array_number(&self, layout: &FunctionLayout, entry: i32, kind: u32) -> f64 {
        let Some((address, function)) = self.return_call(layout) else {
            return 0.0;
        };
        let Some(reflection) = binds::reflection() else {
            return 0.0;
        };
        // SAFETY: 与 `return_array_length` 相同。
        unsafe { (reflection.get_return_array_number)(address, function, entry, kind) }
    }

    /// 读取数组返回值元素字符串。
    pub fn return_array_string(&self, layout: &FunctionLayout, entry: i32) -> Option<String> {
        let (address, function) = self.return_call(layout)?;
        let reflection = binds::reflection()?;
        let needed = unsafe {
            (reflection.get_return_array_string)(address, function, entry, ptr::null_mut(), 0)
        };
        if needed < 0 {
            return None;
        }

        let mut buffer = vec![0u8; needed as usize + 1];
        let written = unsafe {
            (reflection.get_return_array_string)(
                address,
                function,
                entry,
                buffer.as_mut_ptr() as *mut c_char,
                buffer.len() as i32,
            )
        };
        if written < 0 {
            return None;
        }

        buffer.truncate(written as usize);
        String::from_utf8(buffer).ok()
    }

    /// 读取数组返回值元素对象 id。
    pub fn return_array_object(&self, layout: &FunctionLayout, entry: i32) -> u64 {
        let Some((address, function)) = self.return_call(layout) else {
            return 0;
        };
        let Some(reflection) = binds::reflection() else {
            return 0;
        };
        // SAFETY: 与 `return_array_length` 相同。
        unsafe { (reflection.get_return_array_object)(address, function, entry) }
    }

    /// 映射返回值长度。
    pub fn return_map_length(&self, layout: &FunctionLayout) -> i32 {
        let Some((address, function)) = self.return_call(layout) else {
            return 0;
        };
        let Some(reflection) = binds::reflection() else {
            return 0;
        };
        // SAFETY: 与 `return_array_length` 相同。
        unsafe { (reflection.get_return_map_length)(address, function) }
    }

    /// 读取映射返回值键/值数值。
    pub fn return_map_number(
        &self,
        layout: &FunctionLayout,
        entry: i32,
        kind: u32,
        key: bool,
    ) -> f64 {
        let Some((address, function)) = self.return_call(layout) else {
            return 0.0;
        };
        let Some(reflection) = binds::reflection() else {
            return 0.0;
        };
        // SAFETY: 与 `return_array_length` 相同。
        unsafe { (reflection.get_return_map_number)(address, function, entry, kind, key) }
    }

    /// 读取映射返回值键/值字符串。
    pub fn return_map_string(
        &self,
        layout: &FunctionLayout,
        entry: i32,
        key: bool,
    ) -> Option<String> {
        let (address, function) = self.return_call(layout)?;
        let reflection = binds::reflection()?;
        let needed = unsafe {
            (reflection.get_return_map_string)(address, function, entry, ptr::null_mut(), 0, key)
        };
        if needed < 0 {
            return None;
        }

        let mut buffer = vec![0u8; needed as usize + 1];
        let written = unsafe {
            (reflection.get_return_map_string)(
                address,
                function,
                entry,
                buffer.as_mut_ptr() as *mut c_char,
                buffer.len() as i32,
                key,
            )
        };
        if written < 0 {
            return None;
        }

        buffer.truncate(written as usize);
        String::from_utf8(buffer).ok()
    }

    /// 读取映射返回值键/值对象 id。
    pub fn return_map_object(&self, layout: &FunctionLayout, entry: i32, key: bool) -> u64 {
        let Some((address, function)) = self.return_call(layout) else {
            return 0;
        };
        let Some(reflection) = binds::reflection() else {
            return 0;
        };
        // SAFETY: 与 `return_array_length` 相同。
        unsafe { (reflection.get_return_map_object)(address, function, entry, key) }
    }

    /// 集合返回值长度。
    pub fn return_set_length(&self, layout: &FunctionLayout) -> i32 {
        let Some((address, function)) = self.return_call(layout) else {
            return 0;
        };
        let Some(reflection) = binds::reflection() else {
            return 0;
        };
        // SAFETY: 与 `return_array_length` 相同。
        unsafe { (reflection.get_return_set_length)(address, function) }
    }

    /// 读取集合返回值元素数值。
    pub fn return_set_element_number(&self, layout: &FunctionLayout, entry: i32, kind: u32) -> f64 {
        let Some((address, function)) = self.return_call(layout) else {
            return 0.0;
        };
        let Some(reflection) = binds::reflection() else {
            return 0.0;
        };
        // SAFETY: 与 `return_array_length` 相同。
        unsafe { (reflection.get_return_set_element_number)(address, function, entry, kind) }
    }

    /// 读取集合返回值元素字符串。
    pub fn return_set_element_string(&self, layout: &FunctionLayout, entry: i32) -> Option<String> {
        let (address, function) = self.return_call(layout)?;
        let reflection = binds::reflection()?;
        let needed = unsafe {
            (reflection.get_return_set_element_string)(address, function, entry, ptr::null_mut(), 0)
        };
        if needed < 0 {
            return None;
        }

        let mut buffer = vec![0u8; needed as usize + 1];
        let written = unsafe {
            (reflection.get_return_set_element_string)(
                address,
                function,
                entry,
                buffer.as_mut_ptr() as *mut c_char,
                buffer.len() as i32,
            )
        };
        if written < 0 {
            return None;
        }

        buffer.truncate(written as usize);
        String::from_utf8(buffer).ok()
    }

    /// 读取集合返回值元素对象 id。
    pub fn return_set_element_object(&self, layout: &FunctionLayout, entry: i32) -> u64 {
        let Some((address, function)) = self.return_call(layout) else {
            return 0;
        };
        let Some(reflection) = binds::reflection() else {
            return 0;
        };
        // SAFETY: 与 `return_array_length` 相同。
        unsafe { (reflection.get_return_set_element_object)(address, function, entry) }
    }

    fn return_address(&mut self, layout: &FunctionLayout) -> *mut u8 {
        if layout.return_offset >= 0 {
            unsafe { self.base().add(layout.return_offset as usize) }
        } else {
            ptr::null_mut()
        }
    }

    /// 以类默认对象作为上下文调用该函数。
    pub fn invoke_static(&mut self, layout: &FunctionLayout) -> bool {
        let Some(reflection) = binds::reflection() else {
            return false;
        };

        let return_address = self.return_address(layout);

        // SAFETY: 布局与缓冲区来自同一个已解析函数。
        unsafe {
            (reflection.invoke_static_function)(
                layout.class,
                layout.function,
                self.base(),
                return_address,
            )
        }
    }

    /// 在 `context` 上调用该函数。
    pub fn invoke_instance(&mut self, context: ObjectPtr, layout: &FunctionLayout) -> bool {
        let Some(reflection) = binds::reflection() else {
            return false;
        };

        let return_address = self.return_address(layout);

        // SAFETY: `context` 是调用方提供的引擎对象指针。
        unsafe {
            (reflection.invoke_function)(
                context.raw(),
                layout.function,
                self.base(),
                return_address,
            )
        }
    }
}

impl Drop for CallBuffer {
    fn drop(&mut self) {
        if let Some(reflection) = binds::reflection() {
            // SAFETY: 该缓冲区由 `CallBuffer::new` 初始化。
            unsafe { (reflection.destroy_params)(self.function, self.words.as_mut_ptr()) };
        }
    }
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

    #[test]
    fn call_buffers_are_sixteen_byte_aligned() {
        let mut inline = CallWords::Inline(AlignedWords([0; 4]));
        assert_eq!(inline.as_mut_ptr() as usize % 16, 0);

        let mut heap = CallWords::Heap(vec![0u128; 2]);
        assert_eq!(heap.as_mut_ptr() as usize % 16, 0);
    }
}

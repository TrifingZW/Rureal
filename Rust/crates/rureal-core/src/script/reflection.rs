//! 反射 `UClass` 与 `UFunction` 包装。
//!
//! 这些包装不复制引擎反射数据：它们只是持有宿主对象指针，并按需查询名称、
//! 层级、默认对象与函数布局。所有调用都假定游戏线程。

use core::ffi::c_void;
use core::marker::PhantomData;
use std::ffi::CString;

use crate::binding::binds;
use crate::binding::engine::{FunctionLayout, ObjectPtr};
use crate::object::UObj;

/// 反射 `UClass` 的类型化视图。
///
/// `T` 仅作为标记，用于把类引用与对象句柄关联起来。
#[derive(Clone, Copy)]
pub struct UClass<T: ?Sized = ()> {
    object: ObjectPtr,
    marker: PhantomData<fn() -> T>,
}

impl<T: ?Sized> UClass<T> {
    /// 按对象路径解析类。
    pub fn from_path(path: &str) -> Option<Self> {
        let reflection = binds::reflection()?;
        let path = CString::new(path).ok()?;

        // SAFETY: 路径以 NUL 结尾，且在调用期间保持有效。
        let class = unsafe { (reflection.find_class)(path.as_ptr()) };
        (!class.is_null()).then(|| Self::from_object(unsafe { ObjectPtr::from_raw(class) }))
    }

    /// 包装一个类对象指针。
    pub fn from_object(object: ObjectPtr) -> Self {
        Self {
            object,
            marker: PhantomData,
        }
    }

    /// 按宿主对象 id 包装类。
    pub fn from_id(id: u64) -> Self {
        Self::from_object(ObjectPtr::from_id(id))
    }

    /// 底层类对象指针。
    pub fn object(&self) -> ObjectPtr {
        self.object
    }

    /// 底层对象 id；0 表示空。
    pub fn id(&self) -> u64 {
        self.object.id()
    }

    /// 类是否非空且存活。
    pub fn is_valid(&self) -> bool {
        self.object.is_valid()
    }

    /// 类短名。
    pub fn name(&self) -> Option<String> {
        self.object.name()
    }

    /// 类完整对象路径。
    pub fn path_name(&self) -> Option<String> {
        self.object.path_name()
    }

    /// 类是否为 `parent` 或其子类。
    pub fn is_child_of<U: ?Sized>(&self, parent: &UClass<U>) -> bool {
        let Some(reflection) = binds::reflection() else {
            return false;
        };
        let Some(parent_path) = parent.path_name().and_then(|path| CString::new(path).ok()) else {
            return false;
        };

        // SAFETY: 两个指针均为宿主拥有的存活类对象。
        unsafe { (reflection.is_class_child_of)(self.object.raw(), parent_path.as_ptr()) }
    }

    /// 类默认对象。
    pub fn default_object(&self) -> UObj<T> {
        let Some(reflection) = binds::reflection() else {
            return UObj::from_id(0);
        };
        if !self.is_valid() {
            return UObj::from_id(0);
        }

        // SAFETY: 类有效；宿主返回其 CDO。
        let default_object = unsafe { (reflection.get_class_default_object)(self.object.raw()) };
        UObj::from_id(unsafe { ObjectPtr::from_raw(default_object) }.id())
    }

    /// 创建该类的实例；仅在成功取得强引用时返回句柄。
    pub fn new_object(&self, outer: Option<ObjectPtr>, name: Option<&str>) -> Option<UObj<T>> {
        let path = self.path_name()?;
        let object = ObjectPtr::new_object(&path, outer, name)?;
        UObj::acquire(object.id())
    }

    /// 在世界中生成该类的 Actor。
    pub fn spawn_actor(
        &self,
        world_context: ObjectPtr,
        location: (f64, f64, f64),
        rotation: (f64, f64, f64),
        owner: Option<ObjectPtr>,
        instigator: Option<ObjectPtr>,
    ) -> Option<UObj<T>> {
        let reflection = binds::reflection()?;
        if !self.is_valid() {
            return None;
        }

        // SAFETY: 类与世界上下文均为调用方提供的引擎对象。
        let actor = unsafe {
            (reflection.spawn_actor)(
                self.object.raw(),
                world_context.raw(),
                location.0,
                location.1,
                location.2,
                rotation.0,
                rotation.1,
                rotation.2,
                owner.map_or(core::ptr::null_mut(), |value| value.raw()),
                instigator.map_or(core::ptr::null_mut(), |value| value.raw()),
            )
        };
        (!actor.is_null()).then(|| UObj::from_id(unsafe { ObjectPtr::from_raw(actor) }.id()))
    }

    /// 以 `owner` 为上下文创建该类的控件。
    pub fn create_widget(&self, owner: ObjectPtr) -> Option<UObj<T>> {
        let reflection = binds::reflection()?;
        if !self.is_valid() {
            return None;
        }

        // SAFETY: 类与所有者均为调用方提供的引擎对象。
        let widget = unsafe { (reflection.create_widget)(self.object.raw(), owner.raw()) };
        (!widget.is_null()).then(|| UObj::from_id(unsafe { ObjectPtr::from_raw(widget) }.id()))
    }
}

impl<T: ?Sized> Default for UClass<T> {
    fn default() -> Self {
        Self::from_object(ObjectPtr::null())
    }
}

impl<T: ?Sized> PartialEq for UClass<T> {
    fn eq(&self, other: &Self) -> bool {
        self.object.raw() == other.object.raw()
    }
}

impl<T: ?Sized> Eq for UClass<T> {}

impl<T: ?Sized> core::fmt::Debug for UClass<T> {
    fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(formatter, "UClass({:p})", self.object.raw())
    }
}

/// 反射 `UFunction` 的非拥有视图。
#[derive(Clone, Copy)]
pub struct UFunction {
    object: ObjectPtr,
}

impl UFunction {
    /// 在类上按名称查找函数。
    pub fn find<U: ?Sized>(class: UClass<U>, name: &str) -> Option<Self> {
        let reflection = binds::reflection()?;
        let name = CString::new(name).ok()?;

        // SAFETY: 类由调用方提供，名称以 NUL 结尾。
        let function = unsafe { (reflection.find_function)(class.object.raw(), name.as_ptr()) };
        (!function.is_null()).then(|| Self {
            object: unsafe { ObjectPtr::from_raw(function) },
        })
    }

    /// 包装原始函数指针。
    pub fn from_object(object: ObjectPtr) -> Self {
        Self {
            object,
        }
    }

    /// 底层函数对象指针。
    pub fn object(&self) -> ObjectPtr {
        self.object
    }

    /// 参数缓冲区总大小。
    pub fn parms_size(&self) -> i32 {
        let Some(reflection) = binds::reflection() else {
            return -1;
        };

        // SAFETY: 该指针由宿主解析。
        unsafe { (reflection.get_parms_size)(self.object.raw()) }
    }

    /// 单个具名参数的偏移；未找到时为 -1。
    pub fn param_offset(&self, name: &str) -> i32 {
        let Some(reflection) = binds::reflection() else {
            return -1;
        };
        let Ok(name) = CString::new(name) else {
            return -1;
        };

        // SAFETY: 与 `parms_size` 相同。
        unsafe { (reflection.get_property_offset)(self.object.raw(), name.as_ptr()) }
    }

    /// 为一次调用解析函数布局；`class` 必须声明该函数。
    pub fn layout<U: ?Sized>(
        &self,
        class: UClass<U>,
        param_names: &[&str],
    ) -> Option<FunctionLayout> {
        // SAFETY: 类与函数均由调用方提供的反射对象。
        unsafe { FunctionLayout::for_function(class.object.raw(), self.object.raw(), param_names) }
    }
}

impl Default for UFunction {
    fn default() -> Self {
        Self {
            object: ObjectPtr::null(),
        }
    }
}

impl PartialEq for UFunction {
    fn eq(&self, other: &Self) -> bool {
        self.object.raw() == other.object.raw()
    }
}

impl Eq for UFunction {}

impl core::fmt::Debug for UFunction {
    fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(formatter, "UFunction({:p})", self.object.raw())
    }
}

/// 按 UTF-8 路径加载类。
pub fn load_class<T: ?Sized>(path: &str) -> Option<UClass<T>> {
    ObjectPtr::load_class(path).map(UClass::from_object)
}

/// 按资产路径加载对象。
pub fn load_object<T: ?Sized>(path: &str) -> Option<UObj<T>> {
    ObjectPtr::load(path).map(|object| UObj::from_id(object.id()))
}

/// 将任意对象指针转换为函数视图。
///
/// # Safety
/// `raw` must be null or a live engine `UFunction` pointer.
pub unsafe fn function_from_raw(raw: *mut c_void) -> UFunction {
    // SAFETY: the caller guarantees `raw` is a live UFunction pointer.
    UFunction::from_object(unsafe { ObjectPtr::from_raw(raw) })
}

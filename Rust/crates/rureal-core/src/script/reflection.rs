//! 反射 `UClass` 与 `UFunction` 包装。
//!
//! 这些包装不复制引擎反射数据：它们只是持有宿主对象指针，并按需查询名称、
//! 层级、默认对象与函数布局。所有调用都假定游戏线程。

use core::ffi::c_void;
use core::marker::PhantomData;
use std::ffi::CString;

use crate::binding::binds;
use crate::binding::engine::{FunctionLayout, ObjectPtr};
use crate::error::{ScriptError, ScriptErrorCode, ScriptResult};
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
        unsafe { (reflection.is_class_child_of)(self.object.raw_ptr(), parent_path.as_ptr()) }
    }

    fn class_path_target(&self) -> String {
        self.path_name().unwrap_or_else(|| format!("class {}", self.id()))
    }

    /// 类默认对象；解析失败时返回带上下文的错误，不构造空句柄。
    pub fn default_object(&self) -> ScriptResult<UObj<T>> {
        let target = self.class_path_target();
        let reflection = binds::reflection().ok_or_else(|| {
            ScriptError::new(ScriptErrorCode::BindingsUnavailable)
                .with_context("reflection bindings unavailable")
                .with_target(target.clone(), "default_object")
        })?;
        if !self.is_valid() {
            return Err(ScriptError::new(ScriptErrorCode::NotFound)
                .with_context("class is not valid")
                .with_target(target, "default_object"));
        }

        // SAFETY: 类有效；宿主返回其 CDO。
        let default_object =
            unsafe { (reflection.get_class_default_object)(self.object.raw_ptr()) };
        if default_object.is_null() {
            return Err(ScriptError::new(ScriptErrorCode::NotFound)
                .with_context("class default object unavailable")
                .with_target(target, "default_object"));
        }
        let id = unsafe { ObjectPtr::from_raw(default_object) }.id();
        UObj::acquire(id).map_err(|error| error.with_target(target, "default_object"))
    }

    /// 创建该类的实例并持有强引用；失败返回带上下文的错误。
    pub fn new_object(
        &self,
        outer: Option<ObjectPtr>,
        name: Option<&str>,
    ) -> ScriptResult<UObj<T>> {
        let target = self.class_path_target();
        let path = self.path_name().ok_or_else(|| {
            ScriptError::new(ScriptErrorCode::NotFound)
                .with_context("class path unavailable")
                .with_target(target.clone(), "new_object")
        })?;
        let object = ObjectPtr::new_object(&path, outer, name).ok_or_else(|| {
            ScriptError::new(ScriptErrorCode::NotFound)
                .with_context("object creation failed")
                .with_target(target.clone(), "new_object")
        })?;
        UObj::acquire(object.id()).map_err(|error| error.with_target(target, "new_object"))
    }

    /// 在世界中生成该类的 Actor 并持有强引用；失败返回带上下文的错误。
    pub fn spawn_actor(
        &self,
        world_context: ObjectPtr,
        location: (f64, f64, f64),
        rotation: (f64, f64, f64),
        owner: Option<ObjectPtr>,
        instigator: Option<ObjectPtr>,
    ) -> ScriptResult<UObj<T>> {
        let target = self.class_path_target();
        let reflection = binds::reflection().ok_or_else(|| {
            ScriptError::new(ScriptErrorCode::BindingsUnavailable)
                .with_context("reflection bindings unavailable")
                .with_target(target.clone(), "spawn_actor")
        })?;
        if !self.is_valid() {
            return Err(ScriptError::new(ScriptErrorCode::NotFound)
                .with_context("class is not valid")
                .with_target(target, "spawn_actor"));
        }

        // SAFETY: 类与世界上下文均为调用方提供的引擎对象。
        let actor = unsafe {
            (reflection.spawn_actor)(
                self.object.raw_ptr(),
                world_context.raw_ptr(),
                location.0,
                location.1,
                location.2,
                rotation.0,
                rotation.1,
                rotation.2,
                owner.map_or(core::ptr::null_mut(), |value| value.raw_ptr()),
                instigator.map_or(core::ptr::null_mut(), |value| value.raw_ptr()),
            )
        };
        if actor.is_null() {
            return Err(ScriptError::new(ScriptErrorCode::InvocationFailed)
                .with_context("actor spawn failed")
                .with_target(target, "spawn_actor"));
        }
        let id = unsafe { ObjectPtr::from_raw(actor) }.id();
        UObj::acquire(id).map_err(|error| error.with_target(target, "spawn_actor"))
    }

    /// 以 `owner` 为上下文创建该类的控件并持有强引用；失败返回带上下文的错误。
    pub fn create_widget(&self, owner: ObjectPtr) -> ScriptResult<UObj<T>> {
        let target = self.class_path_target();
        let reflection = binds::reflection().ok_or_else(|| {
            ScriptError::new(ScriptErrorCode::BindingsUnavailable)
                .with_context("reflection bindings unavailable")
                .with_target(target.clone(), "create_widget")
        })?;
        if !self.is_valid() {
            return Err(ScriptError::new(ScriptErrorCode::NotFound)
                .with_context("class is not valid")
                .with_target(target, "create_widget"));
        }

        // SAFETY: 类与所有者均为调用方提供的引擎对象。
        let widget = unsafe { (reflection.create_widget)(self.object.raw_ptr(), owner.raw_ptr()) };
        if widget.is_null() {
            return Err(ScriptError::new(ScriptErrorCode::InvocationFailed)
                .with_context("widget creation failed")
                .with_target(target, "create_widget"));
        }
        let id = unsafe { ObjectPtr::from_raw(widget) }.id();
        UObj::acquire(id).map_err(|error| error.with_target(target, "create_widget"))
    }
}

impl<T: ?Sized> Default for UClass<T> {
    fn default() -> Self {
        Self::from_object(ObjectPtr::null())
    }
}

impl<T: ?Sized> PartialEq for UClass<T> {
    fn eq(&self, other: &Self) -> bool {
        self.object.raw_ptr() == other.object.raw_ptr()
    }
}

impl<T: ?Sized> Eq for UClass<T> {}

impl<T: ?Sized> core::fmt::Debug for UClass<T> {
    fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(formatter, "UClass({:p})", self.object.raw_ptr())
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
        let function = unsafe { (reflection.find_function)(class.object.raw_ptr(), name.as_ptr()) };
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
        unsafe { (reflection.get_parms_size)(self.object.raw_ptr()) }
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
        unsafe { (reflection.get_property_offset)(self.object.raw_ptr(), name.as_ptr()) }
    }

    /// 为一次调用解析函数布局；`class` 必须声明该函数。
    pub fn layout<U: ?Sized>(
        &self,
        class: UClass<U>,
        param_names: &[&str],
    ) -> Option<FunctionLayout> {
        // SAFETY: 类与函数均由调用方提供的反射对象。
        unsafe {
            FunctionLayout::for_function(class.object.raw_ptr(), self.object.raw_ptr(), param_names)
        }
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
        self.object.raw_ptr() == other.object.raw_ptr()
    }
}

impl Eq for UFunction {}

impl core::fmt::Debug for UFunction {
    fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(formatter, "UFunction({:p})", self.object.raw_ptr())
    }
}

/// 按 UTF-8 路径加载类并返回非拥有类视图。
///
/// 空路径、路径含 NUL、反射绑定不可用或宿主无法解析类时返回带上下文的错误；
/// 成功时返回的 [`UClass`] 不持有强引用。
pub fn load_class<T: ?Sized>(path: &str) -> ScriptResult<UClass<T>> {
    let target = format!("class path '{path}'");
    let object =
        ObjectPtr::try_load_class(path).map_err(|error| error.with_target(target, "load_class"))?;
    // SAFETY: 非空指针由宿主解析；`UClass` 仅保存非拥有视图，不取得强引用。
    Ok(UClass::from_object(object))
}

/// 按资产路径加载对象并返回拥有强引用且非空的句柄。
///
/// 路径无法解析或强引用获取失败时返回带上下文的错误，不使用非拥有 `UObj::from_id`。
pub fn load_object<T: ?Sized>(path: &str) -> ScriptResult<UObj<T>> {
    let target = format!("object path '{path}'");
    if path.is_empty() {
        return Err(ScriptError::new(ScriptErrorCode::InvalidArgument)
            .with_context("object path is empty")
            .with_target(target, "load_object"));
    }
    if path.as_bytes().contains(&0) {
        return Err(ScriptError::new(ScriptErrorCode::InvalidUtf8)
            .with_context("object path contains NUL")
            .with_target(target, "load_object"));
    }
    let object = ObjectPtr::try_load(path)
        .map_err(|error| error.with_target(target.clone(), "load_object"))?;
    UObj::acquire(object.id()).map_err(|error| error.with_target(target, "load_object"))
}

/// 将任意对象指针转换为函数视图。
///
/// # Safety
/// `raw` must be null or a live engine `UFunction` pointer.
pub unsafe fn function_from_raw(raw: *mut c_void) -> UFunction {
    // SAFETY: the caller guarantees `raw` is a live UFunction pointer.
    UFunction::from_object(unsafe { ObjectPtr::from_raw(raw) })
}

#[cfg(test)]
mod tests {
    use core::cell::Cell;
    use core::ffi::{c_char, c_void};
    use std::sync::LazyLock;

    use super::*;
    use crate::binds::{
        ReflectionBinds,
        delegate_test_support::with_reflection,
        reference_pool_test_support::{ReferencePoolOverride, with_reference_pool},
    };

    thread_local! {
        static LOADED_CLASS: Cell<usize> = const { Cell::new(0) };
        static LOADED_OBJECT: Cell<usize> = const { Cell::new(0) };
    }

    unsafe extern "C" fn mock_load_class(_: *const c_char) -> *mut c_void {
        LOADED_CLASS.with(|value| value.get() as *mut c_void)
    }

    unsafe extern "C" fn mock_load_object(_: *const c_char) -> *mut c_void {
        LOADED_OBJECT.with(|value| value.get() as *mut c_void)
    }

    unsafe extern "C" fn mock_get_object_id(raw: *const c_void) -> u64 {
        raw as usize as u64
    }

    static REFLECTION: LazyLock<ReflectionBinds> = LazyLock::new(|| {
        let mut reflection = ReflectionBinds::unused_for_test();
        reflection.load_class = mock_load_class;
        reflection.load_object = mock_load_object;
        reflection.get_object_id = mock_get_object_id;
        reflection
    });

    #[test]
    fn load_class_rejects_empty_and_nul_paths() {
        let empty = load_class::<()>("").unwrap_err();
        assert_eq!(empty.code(), ScriptErrorCode::InvalidArgument);
        let context = empty.context().expect("context");
        assert_eq!(context.message, "class path is empty");
        assert_eq!(context.target.as_deref(), Some("class path ''"));
        assert_eq!(context.member.as_deref(), Some("load_class"));

        let nul = load_class::<()>("bad\0path").unwrap_err();
        assert_eq!(nul.code(), ScriptErrorCode::InvalidUtf8);
        let context = nul.context().expect("context");
        assert_eq!(context.message, "class path contains NUL");
        assert_eq!(context.target.as_deref(), Some("class path 'bad\0path'"));
        assert_eq!(context.member.as_deref(), Some("load_class"));
    }

    #[test]
    fn load_class_reports_unavailable_bindings_and_unresolved_paths() {
        let unavailable = load_class::<()>("/Script/Engine.Actor").unwrap_err();
        assert_eq!(unavailable.code(), ScriptErrorCode::BindingsUnavailable);
        let context = unavailable.context().expect("context");
        assert_eq!(context.message, "reflection bindings unavailable");
        assert_eq!(context.target.as_deref(), Some("class path '/Script/Engine.Actor'"));
        assert_eq!(context.member.as_deref(), Some("load_class"));

        LOADED_CLASS.with(|value| value.set(0));
        let unresolved = with_reflection(&REFLECTION, || {
            load_class::<()>("/Script/Engine.DoesNotExist").unwrap_err()
        });
        assert_eq!(unresolved.code(), ScriptErrorCode::NotFound);
        let context = unresolved.context().expect("context");
        assert_eq!(context.message, "class path could not be resolved");
        assert_eq!(context.member.as_deref(), Some("load_class"));
    }

    #[test]
    fn load_object_reports_validation_unavailable_bindings_and_unresolved_paths() {
        let empty = load_object::<()>("").unwrap_err();
        assert_eq!(empty.code(), ScriptErrorCode::InvalidArgument);
        let context = empty.context().expect("context");
        assert_eq!(context.message, "object path is empty");
        assert_eq!(context.target.as_deref(), Some("object path ''"));
        assert_eq!(context.member.as_deref(), Some("load_object"));

        let nul = load_object::<()>("bad\0path").unwrap_err();
        assert_eq!(nul.code(), ScriptErrorCode::InvalidUtf8);
        let context = nul.context().expect("context");
        assert_eq!(context.message, "object path contains NUL");
        assert_eq!(context.target.as_deref(), Some("object path 'bad\0path'"));
        assert_eq!(context.member.as_deref(), Some("load_object"));

        let unavailable = load_object::<()>("/Game/Hero.Hero").unwrap_err();
        assert_eq!(unavailable.code(), ScriptErrorCode::BindingsUnavailable);
        let context = unavailable.context().expect("context");
        assert_eq!(context.message, "reflection bindings unavailable");
        assert_eq!(context.target.as_deref(), Some("object path '/Game/Hero.Hero'"));
        assert_eq!(context.member.as_deref(), Some("load_object"));

        LOADED_OBJECT.with(|value| value.set(0));
        let unresolved = with_reflection(&REFLECTION, || {
            load_object::<()>("/Game/Missing.Missing").unwrap_err()
        });
        assert_eq!(unresolved.code(), ScriptErrorCode::NotFound);
        let context = unresolved.context().expect("context");
        assert_eq!(context.message, "object path could not be resolved");
        assert_eq!(context.target.as_deref(), Some("object path '/Game/Missing.Missing'"));
        assert_eq!(context.member.as_deref(), Some("load_object"));
    }

    #[test]
    fn load_object_success_acquires_a_strong_reference() {
        LOADED_OBJECT.with(|value| value.set(42));
        let id = with_reflection(&REFLECTION, || {
            with_reference_pool(
                ReferencePoolOverride {
                    add_strong: |id| id == 42,
                    release_strong: |_| {},
                    is_object_alive: |_| true,
                },
                || {
                    let object = load_object::<()>("/Game/Hero.Hero").expect("object");
                    assert_eq!(object.id(), 42);
                    assert!(object.is_owned());
                    object.id()
                },
            )
        });
        LOADED_OBJECT.with(|value| value.set(0));
        assert_eq!(id, 42);
    }

    #[test]
    fn load_class_success_is_non_owning() {
        LOADED_CLASS.with(|value| value.set(42));
        let id = with_reflection(&REFLECTION, || {
            let class = load_class::<()>("/Script/Engine.Actor").expect("class");
            assert!(!class.object().is_null());
            assert_eq!(class.id(), 42);
            assert_eq!(class.object().id(), 42);
            class.id()
        });
        LOADED_CLASS.with(|value| value.set(0));
        assert_eq!(id, 42);
    }
}

//! 静态模块与类型分片注册表。
//!
//! 分片在宿主调用 `rureal_entry` 之前就落入平台链接段，与 gdext 所验证的
//! 自注册模式一致。注册表承载模块初始化、类、函数、枚举、结构体、接口、
//! 委派与关闭分片。

use std::sync::Mutex;

use crate::InitContext;

/// 一个静态注册的模块分片。
#[derive(Clone, Copy)]
pub struct ModuleShard {
    pub name: &'static str,
    pub init: fn(&mut InitContext),
}

static SHARDS: Mutex<Vec<ModuleShard>> = Mutex::new(Vec::new());

/// 记录一个分片；由链接段初始化器在 entry 运行前调用。
pub fn push(shard: ModuleShard) {
    match SHARDS.lock() {
        Ok(mut shards) => shards.push(shard),
        Err(poisoned) => poisoned.into_inner().push(shard),
    }
}

/// 按注册顺序返回所有已注册分片的快照。
pub fn collect() -> Vec<ModuleShard> {
    match SHARDS.lock() {
        Ok(shards) => shards.clone(),
        Err(poisoned) => poisoned.into_inner().clone(),
    }
}

/// 通过平台链接段注册一个模块分片。
///
/// 用法：`module_shard!(env!("CARGO_PKG_NAME"), init_fn);`
#[macro_export]
macro_rules! module_shard {
    ($name:expr, $init:path) => {
        const _: () = {
            static SHARD: $crate::registry::ModuleShard = $crate::registry::ModuleShard {
                name: $name,
                init: $init,
            };

            extern "C" fn __rureal_register_module_shard() {
                $crate::registry::push(SHARD);
            }

            #[used]
            #[cfg_attr(target_os = "windows", unsafe(link_section = ".CRT$XCU"))]
            #[cfg_attr(
                any(target_os = "linux", target_os = "android"),
                unsafe(link_section = ".init_array")
            )]
            #[cfg_attr(
                any(target_os = "macos", target_os = "ios"),
                unsafe(link_section = "__DATA,__mod_init_func")
            )]
            static __RUREAL_MODULE_SHARD: extern "C" fn() = __rureal_register_module_shard;
        };
    };
}

/// 一个静态注册的脚本类描述符。
#[derive(Clone, Copy)]
pub struct ClassShard {
    pub descriptor: &'static rureal_sys::RsScriptClassDescriptor,
}

// SAFETY: 描述符是由 #[uclass] 生成的不可变静态量；
// 它们仅在游戏线程上读取。
unsafe impl Send for ClassShard {}
unsafe impl Sync for ClassShard {}

/// 一个绑定到某个脚本类的静态注册脚本函数。
#[derive(Clone, Copy)]
pub struct FunctionShard {
    pub class_name: &'static str,
    pub descriptor: &'static rureal_sys::RsScriptFunctionDescriptor,
}

// SAFETY: 函数描述符是由 #[ufunction] 与 #[uapi] 生成的不可变静态量；
// 它们仅在游戏线程上读取。
unsafe impl Send for FunctionShard {}
unsafe impl Sync for FunctionShard {}

/// 一个静态注册的枚举描述符。
#[derive(Clone, Copy)]
pub struct EnumShard {
    pub descriptor: &'static rureal_sys::RsScriptEnumDescriptor,
}

/// 一个静态注册的结构体描述符。
#[derive(Clone, Copy)]
pub struct StructShard {
    pub descriptor: &'static rureal_sys::RsScriptStructDescriptor,
}

/// 一个静态注册的接口描述符。
#[derive(Clone, Copy)]
pub struct InterfaceShard {
    pub descriptor: &'static rureal_sys::RsScriptInterfaceDescriptor,
}

/// 一个静态注册的委派签名描述符。
#[derive(Clone, Copy)]
pub struct DelegateShard {
    pub descriptor: &'static rureal_sys::RsScriptDelegateDescriptor,
}

/// 使某个脚本类实现某个接口的 trait 实现。
#[derive(Clone, Copy)]
pub struct InterfaceImplShard {
    pub class_name: &'static str,
    pub interface_name: *const core::ffi::c_char,
}

/// 将某个多播委派属性绑定到 Rust 函数分片。
#[derive(Clone, Copy)]
pub struct DelegateImplShard {
    pub class_name: &'static str,
    pub property_name: *const core::ffi::c_char,
}

/// 一个静态注册的模块关闭钩子。
#[derive(Clone, Copy)]
pub struct ShutdownShard {
    pub name: &'static str,
    pub shutdown: fn(),
}

// SAFETY: 描述符是由宏生成的不可变静态量；它们仅在游戏线程上读取。
unsafe impl Send for EnumShard {}
unsafe impl Sync for EnumShard {}
unsafe impl Send for StructShard {}
unsafe impl Sync for StructShard {}
unsafe impl Send for InterfaceShard {}
unsafe impl Sync for InterfaceShard {}
unsafe impl Send for DelegateShard {}
unsafe impl Sync for DelegateShard {}
unsafe impl Send for InterfaceImplShard {}
unsafe impl Sync for InterfaceImplShard {}
unsafe impl Send for DelegateImplShard {}
unsafe impl Sync for DelegateImplShard {}
unsafe impl Send for ShutdownShard {}
unsafe impl Sync for ShutdownShard {}

#[derive(Clone, Copy)]
struct ClassRegistration {
    shard: ClassShard,
    name: Option<&'static core::ffi::CStr>,
    base: Option<&'static core::ffi::CStr>,
}

static CLASS_SHARDS: Mutex<Vec<ClassRegistration>> = Mutex::new(Vec::new());
static FUNCTION_SHARDS: Mutex<Vec<FunctionShard>> = Mutex::new(Vec::new());
static ENUM_SHARDS: Mutex<Vec<EnumShard>> = Mutex::new(Vec::new());
static STRUCT_SHARDS: Mutex<Vec<StructShard>> = Mutex::new(Vec::new());
static INTERFACE_SHARDS: Mutex<Vec<InterfaceShard>> = Mutex::new(Vec::new());
static INTERFACE_IMPL_SHARDS: Mutex<Vec<InterfaceImplShard>> = Mutex::new(Vec::new());
static DELEGATE_SHARDS: Mutex<Vec<DelegateShard>> = Mutex::new(Vec::new());
static DELEGATE_IMPL_SHARDS: Mutex<Vec<DelegateImplShard>> = Mutex::new(Vec::new());
static SHUTDOWN_SHARDS: Mutex<Vec<ShutdownShard>> = Mutex::new(Vec::new());

/// 记录一个类分片；由链接段初始化器在 entry 运行前调用。
pub fn push_class(shard: ClassShard) {
    // 手写旧分片仍按登记顺序交给宿主。安全的 collect_classes 不解引用裸指针。
    push_named_class(shard, None, None);
}

/// 由分片宏传入编译期解析的静态名称，不借用后续组装的函数表。
#[doc(hidden)]
pub fn push_named_class(
    shard: ClassShard,
    name: Option<&'static core::ffi::CStr>,
    base: Option<&'static core::ffi::CStr>,
) {
    CLASS_SHARDS.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).push(ClassRegistration {
        shard,
        name,
        base,
    });
}

/// 同库的父类必须先于派生类注册：热重载时引擎已就绪，宿主会立即编译，不能
/// 依赖链接段顺序。这里仅排序，不解析 UE 类型；循环和缺失依赖交给宿主拒绝，
/// 不能因拓扑排序失败而静默丢掉未注册的类。
pub fn collect_classes() -> Vec<ClassShard> {
    use std::collections::{BTreeSet, HashMap};

    let shards = CLASS_SHARDS.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).clone();
    if shards.len() < 2 {
        return shards.into_iter().map(|registration| registration.shard).collect();
    }
    let names: HashMap<_, _> = shards
        .iter()
        .enumerate()
        .filter_map(|(index, registration)| {
            Some((registration.name?.to_str().ok()?.to_ascii_lowercase(), index))
        })
        .collect();
    let mut children = vec![Vec::new(); shards.len()];
    let mut ready = BTreeSet::new();
    for (index, registration) in shards.iter().enumerate() {
        let base =
            registration.base.and_then(|name| name.to_str().ok()).map(str::to_ascii_lowercase);
        let parent = base.as_deref().and_then(|path| {
            let short = path.strip_prefix("/script/rurealgenerated.").unwrap_or(path);
            short.strip_suffix("_c").and_then(|stem| names.get(stem)).or_else(|| names.get(short))
        });
        if let Some(&parent) = parent {
            children[parent].push(index);
        } else {
            ready.insert(index);
        }
    }
    let mut emitted = vec![false; shards.len()];
    let mut ordered = Vec::with_capacity(shards.len());
    while let Some(index) = ready.pop_first() {
        ordered.push(shards[index].shard);
        emitted[index] = true;
        ready.extend(children[index].iter().copied());
    }
    for (index, registration) in shards.into_iter().enumerate() {
        if !emitted[index] {
            ordered.push(registration.shard);
        }
    }
    ordered
}

/// 记录一个函数分片；由链接段初始化器在 entry 运行前调用。
pub fn push_function(shard: FunctionShard) {
    match FUNCTION_SHARDS.lock() {
        Ok(mut shards) => shards.push(shard),
        Err(poisoned) => poisoned.into_inner().push(shard),
    }
}

/// 按注册顺序返回所有已注册函数分片的快照。
pub fn collect_functions() -> Vec<FunctionShard> {
    match FUNCTION_SHARDS.lock() {
        Ok(shards) => shards.clone(),
        Err(poisoned) => poisoned.into_inner().clone(),
    }
}

/// 按注册顺序返回为 `class_name` 注册的函数。
pub fn functions_for(class_name: &str) -> Vec<FunctionShard> {
    collect_functions().into_iter().filter(|shard| shard.class_name == class_name).collect()
}

/// 记录一个枚举分片。
pub fn push_enum(shard: EnumShard) {
    match ENUM_SHARDS.lock() {
        Ok(mut shards) => shards.push(shard),
        Err(poisoned) => poisoned.into_inner().push(shard),
    }
}

/// 返回所有已注册枚举分片的快照。
pub fn collect_enums() -> Vec<EnumShard> {
    match ENUM_SHARDS.lock() {
        Ok(shards) => shards.clone(),
        Err(poisoned) => poisoned.into_inner().clone(),
    }
}

/// 记录一个结构体分片。
pub fn push_struct(shard: StructShard) {
    match STRUCT_SHARDS.lock() {
        Ok(mut shards) => shards.push(shard),
        Err(poisoned) => poisoned.into_inner().push(shard),
    }
}

/// 返回所有已注册结构体分片的快照。
pub fn collect_structs() -> Vec<StructShard> {
    match STRUCT_SHARDS.lock() {
        Ok(shards) => shards.clone(),
        Err(poisoned) => poisoned.into_inner().clone(),
    }
}

/// 记录一个接口分片。
pub fn push_interface(shard: InterfaceShard) {
    match INTERFACE_SHARDS.lock() {
        Ok(mut shards) => shards.push(shard),
        Err(poisoned) => poisoned.into_inner().push(shard),
    }
}

/// 返回所有已注册接口分片的快照。
pub fn collect_interfaces() -> Vec<InterfaceShard> {
    match INTERFACE_SHARDS.lock() {
        Ok(shards) => shards.clone(),
        Err(poisoned) => poisoned.into_inner().clone(),
    }
}

/// 记录一个委派签分片。
pub fn push_delegate(shard: DelegateShard) {
    match DELEGATE_SHARDS.lock() {
        Ok(mut shards) => shards.push(shard),
        Err(poisoned) => poisoned.into_inner().push(shard),
    }
}

/// 返回所有已注册委派签分片的快照。
pub fn collect_delegates() -> Vec<DelegateShard> {
    match DELEGATE_SHARDS.lock() {
        Ok(shards) => shards.clone(),
        Err(poisoned) => poisoned.into_inner().clone(),
    }
}

/// 记录一个接口实现分片。
pub fn push_interface_impl(shard: InterfaceImplShard) {
    match INTERFACE_IMPL_SHARDS.lock() {
        Ok(mut shards) => shards.push(shard),
        Err(poisoned) => poisoned.into_inner().push(shard),
    }
}

/// 记录一个委派实现分片。
pub fn push_delegate_impl(shard: DelegateImplShard) {
    match DELEGATE_IMPL_SHARDS.lock() {
        Ok(mut shards) => shards.push(shard),
        Err(poisoned) => poisoned.into_inner().push(shard),
    }
}

/// 记录一个关闭钩子。
pub fn push_shutdown(shard: ShutdownShard) {
    match SHUTDOWN_SHARDS.lock() {
        Ok(mut shards) => shards.push(shard),
        Err(poisoned) => poisoned.into_inner().push(shard),
    }
}

/// 返回所有已注册关闭钩子的快照。
pub fn collect_shutdowns() -> Vec<ShutdownShard> {
    match SHUTDOWN_SHARDS.lock() {
        Ok(shards) => shards.clone(),
        Err(poisoned) => poisoned.into_inner().clone(),
    }
}

/// 返回所有已注册委派实现分片的快照。
pub fn collect_delegate_impls() -> Vec<DelegateImplShard> {
    match DELEGATE_IMPL_SHARDS.lock() {
        Ok(shards) => shards.clone(),
        Err(poisoned) => poisoned.into_inner().clone(),
    }
}

/// 返回所有已注册接口实现分片的快照。
pub fn collect_interface_impls() -> Vec<InterfaceImplShard> {
    match INTERFACE_IMPL_SHARDS.lock() {
        Ok(shards) => shards.clone(),
        Err(poisoned) => poisoned.into_inner().clone(),
    }
}

/// 通过平台链接段注册一个委派签名描述符。
///
/// 用法：`script_delegate_shard!(DESCRIPTOR_STATIC);`
#[macro_export]
macro_rules! script_delegate_shard {
    ($descriptor:path) => {
        const _: () = {
            extern "C" fn __rureal_register_delegate_shard() {
                $crate::registry::push_delegate($crate::registry::DelegateShard {
                    descriptor: &$descriptor,
                });
            }

            #[used]
            #[cfg_attr(target_os = "windows", unsafe(link_section = ".CRT$XCU"))]
            #[cfg_attr(
                any(target_os = "linux", target_os = "android"),
                unsafe(link_section = ".init_array")
            )]
            #[cfg_attr(
                any(target_os = "macos", target_os = "ios"),
                unsafe(link_section = "__DATA,__mod_init_func")
            )]
            static __RUREAL_DELEGATE_SHARD: extern "C" fn() = __rureal_register_delegate_shard;
        };
    };
}

/// 通过平台链接段注册一个脚本接口描述符。
///
/// 用法：`script_interface_shard!(DESCRIPTOR_STATIC);`
#[macro_export]
macro_rules! script_interface_shard {
    ($descriptor:path) => {
        const _: () = {
            extern "C" fn __rureal_register_interface_shard() {
                $crate::registry::push_interface($crate::registry::InterfaceShard {
                    descriptor: &$descriptor,
                });
            }

            #[used]
            #[cfg_attr(target_os = "windows", unsafe(link_section = ".CRT$XCU"))]
            #[cfg_attr(
                any(target_os = "linux", target_os = "android"),
                unsafe(link_section = ".init_array")
            )]
            #[cfg_attr(
                any(target_os = "macos", target_os = "ios"),
                unsafe(link_section = "__DATA,__mod_init_func")
            )]
            static __RUREAL_INTERFACE_SHARD: extern "C" fn() = __rureal_register_interface_shard;
        };
    };
}

/// 通过平台链接段注册一个模块关闭钩子。
///
/// 用法：`module_shutdown_shard!(SHUTDOWN_FN);`
#[macro_export]
macro_rules! module_shutdown_shard {
    ($shutdown:path) => {
        const _: () = {
            extern "C" fn __rureal_register_shutdown_shard() {
                $crate::registry::push_shutdown($crate::registry::ShutdownShard {
                    name: stringify!($shutdown),
                    shutdown: $shutdown,
                });
            }

            #[used]
            #[cfg_attr(target_os = "windows", unsafe(link_section = ".CRT$XCU"))]
            #[cfg_attr(
                any(target_os = "linux", target_os = "android"),
                unsafe(link_section = ".init_array")
            )]
            #[cfg_attr(
                any(target_os = "macos", target_os = "ios"),
                unsafe(link_section = "__DATA,__mod_init_func")
            )]
            static __RUREAL_SHUTDOWN_SHARD: extern "C" fn() = __rureal_register_shutdown_shard;
        };
    };
}

/// 将多播委派属性绑定到 Rust 函数分片。
///
/// 用法：`script_delegate_impl_shard!(CLASS_NAME, PROPERTY_NAME);`
#[macro_export]
macro_rules! script_delegate_impl_shard {
    ($class_name:expr, $property_name:expr) => {
        const _: () = {
            extern "C" fn __rureal_register_delegate_impl_shard() {
                $crate::registry::push_delegate_impl($crate::registry::DelegateImplShard {
                    class_name: $class_name,
                    property_name: $property_name,
                });
            }

            #[used]
            #[cfg_attr(target_os = "windows", unsafe(link_section = ".CRT$XCU"))]
            #[cfg_attr(
                any(target_os = "linux", target_os = "android"),
                unsafe(link_section = ".init_array")
            )]
            #[cfg_attr(
                any(target_os = "macos", target_os = "ios"),
                unsafe(link_section = "__DATA,__mod_init_func")
            )]
            static __RUREAL_DELEGATE_IMPL_SHARD: extern "C" fn() =
                __rureal_register_delegate_impl_shard;
        };
    };
}

/// 声明某个类实现了某个接口。
///
/// 用法：`script_interface_impl_shard!(CLASS_NAME, INTERFACE_NAME);`
#[macro_export]
macro_rules! script_interface_impl_shard {
    ($class_name:expr, $interface_name:expr) => {
        const _: () = {
            extern "C" fn __rureal_register_interface_impl_shard() {
                $crate::registry::push_interface_impl($crate::registry::InterfaceImplShard {
                    class_name: $class_name,
                    interface_name: $interface_name,
                });
            }

            #[used]
            #[cfg_attr(target_os = "windows", unsafe(link_section = ".CRT$XCU"))]
            #[cfg_attr(
                any(target_os = "linux", target_os = "android"),
                unsafe(link_section = ".init_array")
            )]
            #[cfg_attr(
                any(target_os = "macos", target_os = "ios"),
                unsafe(link_section = "__DATA,__mod_init_func")
            )]
            static __RUREAL_INTERFACE_IMPL_SHARD: extern "C" fn() =
                __rureal_register_interface_impl_shard;
        };
    };
}

/// 通过平台链接段注册一个脚本枚举描述符。
///
/// 用法：`script_enum_shard!(DESCRIPTOR_STATIC);`
#[macro_export]
macro_rules! script_enum_shard {
    ($descriptor:path) => {
        const _: () = {
            extern "C" fn __rureal_register_enum_shard() {
                $crate::registry::push_enum($crate::registry::EnumShard {
                    descriptor: &$descriptor,
                });
            }

            #[used]
            #[cfg_attr(target_os = "windows", unsafe(link_section = ".CRT$XCU"))]
            #[cfg_attr(
                any(target_os = "linux", target_os = "android"),
                unsafe(link_section = ".init_array")
            )]
            #[cfg_attr(
                any(target_os = "macos", target_os = "ios"),
                unsafe(link_section = "__DATA,__mod_init_func")
            )]
            static __RUREAL_ENUM_SHARD: extern "C" fn() = __rureal_register_enum_shard;
        };
    };
}

/// 通过平台链接段注册一个脚本结构体描述符。
///
/// 用法：`script_struct_shard!(DESCRIPTOR_STATIC);`
#[macro_export]
macro_rules! script_struct_shard {
    ($descriptor:path) => {
        const _: () = {
            extern "C" fn __rureal_register_struct_shard() {
                $crate::registry::push_struct($crate::registry::StructShard {
                    descriptor: &$descriptor,
                });
            }

            #[used]
            #[cfg_attr(target_os = "windows", unsafe(link_section = ".CRT$XCU"))]
            #[cfg_attr(
                any(target_os = "linux", target_os = "android"),
                unsafe(link_section = ".init_array")
            )]
            #[cfg_attr(
                any(target_os = "macos", target_os = "ios"),
                unsafe(link_section = "__DATA,__mod_init_func")
            )]
            static __RUREAL_STRUCT_SHARD: extern "C" fn() = __rureal_register_struct_shard;
        };
    };
}

/// 通过平台链接段注册一个脚本函数描述符。
///
/// 用法：`script_function_shard!(CLASS_NAME, DESCRIPTOR_STATIC);`
#[macro_export]
macro_rules! script_function_shard {
    ($class_name:expr, $descriptor:path) => {
        const _: () = {
            extern "C" fn __rureal_register_function_shard() {
                $crate::registry::push_function($crate::registry::FunctionShard {
                    class_name: $class_name,
                    descriptor: &$descriptor,
                });
            }

            #[used]
            #[cfg_attr(target_os = "windows", unsafe(link_section = ".CRT$XCU"))]
            #[cfg_attr(
                any(target_os = "linux", target_os = "android"),
                unsafe(link_section = ".init_array")
            )]
            #[cfg_attr(
                any(target_os = "macos", target_os = "ios"),
                unsafe(link_section = "__DATA,__mod_init_func")
            )]
            static __RUREAL_FUNCTION_SHARD: extern "C" fn() = __rureal_register_function_shard;
        };
    };
}

/// 与宿主 `ScriptClassFeatures::DeclaredInstanceState` 对应。不能从回调是否非空
/// 推断该能力：旧分片可能按对象 id 替换或移除整份状态。
#[doc(hidden)]
pub const DECLARED_INSTANCE_STATE: u64 = rureal_sys::SCRIPT_CLASS_FEATURE_DECLARED_INSTANCE_STATE;

/// 通过平台链接段注册一个脚本类描述符。
///
/// 用法：`script_class_shard!(DESCRIPTOR_STATIC);`。只有显式声明分层状态且提供
/// 成对回调的类才使用 `instance::insert` / `instance::remove` 的声明作用域。
/// 包装器持有原始静态声明的身份，不依赖装配后的描述符地址，不改变回调 ABI。
#[macro_export]
macro_rules! script_class_shard {
    ($descriptor:path) => {
        const _: () = {
            unsafe extern "C" fn __rureal_create_declared(id: u64) {
                // SAFETY: 宿主遵守静态分片生命周期及游戏线程契约。
                unsafe { $crate::instance::run_lifecycle(&$descriptor, id, true) };
            }

            unsafe extern "C" fn __rureal_destroy_declared(id: u64) {
                // SAFETY: 与创建使用相同的原始静态描述符。
                unsafe { $crate::instance::run_lifecycle(&$descriptor, id, false) };
            }

            static __RUREAL_DECLARED: ::core::option::Option<
                $crate::rureal_sys::RsScriptClassDescriptor,
            > = {
                let mut descriptor = $descriptor;
                if descriptor.feature_flags & $crate::registry::DECLARED_INSTANCE_STATE != 0
                    && descriptor.create_instance.is_some()
                    && descriptor.destroy_instance.is_some()
                {
                    descriptor.create_instance =
                        ::core::option::Option::Some(__rureal_create_declared);
                    descriptor.destroy_instance =
                        ::core::option::Option::Some(__rureal_destroy_declared);
                    ::core::option::Option::Some(descriptor)
                } else {
                    // 保留旧分片的身份；错误声明也原样交给宿主拒绝，不补齐回调或改写能力位。
                    ::core::option::Option::None
                }
            };

            // 此处的 CStr 必须能在静态初始化期间构成，绝不在排序时读取外部指针。
            static __RUREAL_NAMES: [::core::option::Option<&'static ::core::ffi::CStr>; 2] = {
                let descriptor = &$descriptor;
                let name = descriptor.class_name;
                let base = descriptor.base_class_path;
                // SAFETY: 宏生成静态 NUL 结尾字符串；空引用仍由宿主拒绝。
                unsafe {
                    [
                        if name.is_null() {
                            ::core::option::Option::None
                        } else {
                            ::core::option::Option::Some(::core::ffi::CStr::from_ptr(name))
                        },
                        if base.is_null() {
                            ::core::option::Option::None
                        } else {
                            ::core::option::Option::Some(::core::ffi::CStr::from_ptr(base))
                        },
                    ]
                }
            };

            extern "C" fn __rureal_register_class_shard() {
                $crate::registry::push_named_class(
                    $crate::registry::ClassShard {
                        descriptor: __RUREAL_DECLARED.as_ref().unwrap_or(&$descriptor),
                    },
                    __RUREAL_NAMES[0],
                    __RUREAL_NAMES[1],
                );
            }

            #[used]
            #[cfg_attr(target_os = "windows", unsafe(link_section = ".CRT$XCU"))]
            #[cfg_attr(
                any(target_os = "linux", target_os = "android"),
                unsafe(link_section = ".init_array")
            )]
            #[cfg_attr(
                any(target_os = "macos", target_os = "ios"),
                unsafe(link_section = "__DATA,__mod_init_func")
            )]
            static __RUREAL_CLASS_SHARD: extern "C" fn() = __rureal_register_class_shard;
        };
    };
}

//! 生成的代码与运行时共享的脚本类契约。
//!
//! `#[uclass]`、`#[ufunction]` 与 `#[uapi]` 会展开为本模块中各类 trait 的
//! 实现。宿主从不看到 Rust 类型，只会看到这些宏注册的描述符静态量。

use core::ffi::c_char;
use std::ffi::CString;
use std::ptr;

use rureal_sys as sys;

use crate::binds;
use crate::registry;
pub use crate::value::Path;

/// 脚本类的类型擦除创建与同步契约。
///
/// 生成的代码实现 `create`、`sync_from_host` 与 `sync_to_host`；
/// 脚本 crate 只需为 Rust 结构体实现 [`Default`]。
pub trait ScriptClass: Default + 'static {
    /// 导出到宿主的 UClass 名称。
    const NAME: &'static str;

    /// 为新构造的对象创建 Rust 部分。
    fn create(_object_id: u64) -> Self {
        Self::default()
    }

    /// 在调用前将引擎属性值拷贝到 Rust 字段。
    fn sync_from_host(&mut self, _object_id: u64) {}

    /// 在调用后将 Rust 字段值回写到对应的引擎属性。
    fn sync_to_host(&self, _object_id: u64) {}
}

struct BuiltClass {
    #[allow(dead_code)]
    functions: Vec<sys::RsScriptFunctionDescriptor>,
    #[allow(dead_code)]
    interfaces: Vec<*const c_char>,
    descriptor: sys::RsScriptClassDescriptor,
}

fn class_name(descriptor: &sys::RsScriptClassDescriptor) -> Option<&'static str> {
    let pointer = descriptor.class_name;
    if pointer.is_null() {
        return None;
    }

    // SAFETY: 描述符由宏生成的静态 C 字符串构建。
    unsafe { core::ffi::CStr::from_ptr(pointer) }.to_str().ok()
}

/// 为每个 `#[uclass]` 装配一个宿主描述符，并附加 `#[ufunction]` / `#[uapi]`
/// 为同名类注册的函数。
///
/// 按注册顺序返回描述符。它们在库卸载前保持有效。
pub(crate) fn build_class_descriptors() -> Vec<&'static sys::RsScriptClassDescriptor> {
    let shards = registry::collect_classes();
    let functions = registry::collect_functions();
    let interface_impls = registry::collect_interface_impls();
    let mut descriptors = Vec::new();

    for shard in shards {
        let Some(name) = class_name(shard.descriptor) else {
            crate::log_error("script class descriptor has no class name");
            continue;
        };

        let mut registered: Vec<sys::RsScriptFunctionDescriptor> = functions
            .iter()
            .filter(|function| function.class_name == name)
            .map(|function| *function.descriptor)
            .collect();

        let mut interfaces: Vec<*const c_char> = interface_impls
            .iter()
            .filter(|implementation| implementation.class_name == name)
            .map(|implementation| implementation.interface_name)
            .collect();

        let mut descriptor = *shard.descriptor;
        descriptor.functions = if registered.is_empty() {
            ptr::null()
        } else {
            registered.as_mut_ptr()
        };
        descriptor.function_count = registered.len() as i32;
        descriptor.interfaces = if interfaces.is_empty() {
            ptr::null()
        } else {
            interfaces.as_mut_ptr()
        };
        descriptor.interface_count = interfaces.len() as i32;

        // 按契约描述符的生命周期长于模块；此处故意泄漏，且数量受本库中
        // 脚本类数量限制。
        descriptors.push(
            &Box::leak(Box::new(BuiltClass {
                functions: registered,
                interfaces,
                descriptor,
            }))
            .descriptor,
        );
    }

    descriptors
}

/// 以 UScriptStruct 形式导出的 Rust 结构体的类型擦除同步契约。
pub trait StructSync {
    /// 将引擎结构体字段拷贝到 Rust 值。
    fn sync_from_host(&mut self, object_id: u64, property_name: &str);

    /// 将 Rust 字段回写到引擎结构体值。
    fn sync_to_host(&self, object_id: u64, property_name: &str);
}

/// 传给宿主映射/集合写入的类型擦除值。
#[repr(C)]
#[derive(Default)]
pub struct ScriptValue {
    pub kind: u32,
    pub pad: u32,
    pub number: f64,
    /// UTF-8 字符串指针；仅在宿主调用期间有效。
    pub string: *const core::ffi::c_char,
    pub object: u64,
}

impl ScriptValue {
    /// 数值。
    pub fn number(kind: u32, number: f64) -> Self {
        Self {
            kind,
            number,
            ..Self::default()
        }
    }

    /// 字符串值；其 C 字符串必须比宿主调用存活更久。
    pub fn string(kind: u32, string: *const core::ffi::c_char) -> Self {
        Self {
            kind,
            string,
            ..Self::default()
        }
    }

    /// 对象 id 值。
    pub fn object(id: u64) -> Self {
        Self::object_with_kind(sys::SCRIPT_TYPE_OBJECT, id)
    }

    /// 指定种类（kind）的对象或接口 id 值。
    pub fn object_with_kind(kind: u32, id: u64) -> Self {
        Self {
            kind,
            object: id,
            ..Self::default()
        }
    }
}

/// 调用脚本事件的原生父类实现。
pub fn invoke_parent(object_id: u64, function_name: &str) -> bool {
    let Some(reflection) = binds::reflection() else {
        return false;
    };
    let Ok(name) = CString::new(function_name) else {
        return false;
    };

    // SAFETY: 宿主会在父类上解析该函数。
    unsafe { (reflection.invoke_parent)(object_id, name.as_ptr()) }
}

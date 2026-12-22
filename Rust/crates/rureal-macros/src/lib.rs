//! Rureal 脚本 crate 的过程宏。
//!
//! `#[entry]` 集中管理链接面。`#[uclass]` 将 Rust 结构体编译为脚本类描述符；
//! `#[ufunction]` 与 `#[uapi]` 将可调用函数和引擎事件重写附加到该类上。

mod args;
mod emit;
mod macros;
mod metadata;
mod prelude;
mod property;
mod types;
mod util;

use proc_macro::TokenStream;

/// 标记库入口函数并生成 Rureal 的 C ABI 导出。
#[proc_macro_attribute]
pub fn entry(attributes: TokenStream, item: TokenStream) -> TokenStream {
    macros::entry::expand(attributes, item)
}

/// 将 Rust 结构体编译为脚本类描述符。
///
/// 标注 `#[uproperty]` 的字段会成为生成的 UClass 上的 `FProperty` 实例。
/// 名为 `base` 的字段接收拥有它的对象 id。`components` 创建默认子对象，
/// `override_components` 替换基类组件类，`meta(...)` 与蛇形快捷项写入编辑器元数据。
#[proc_macro_attribute]
pub fn uclass(attributes: TokenStream, item: TokenStream) -> TokenStream {
    macros::uclass::expand(attributes, item)
}

/// 将 `impl` 块导出为模块生命周期分片。
///
/// 类型必须实现 `Default`；`startup(&mut self)` 与 `shutdown(&mut self)`
/// 分别在模块加载和卸载时调用。
#[proc_macro_attribute]
pub fn umodule(attributes: TokenStream, item: TokenStream) -> TokenStream {
    macros::umodule::expand(attributes, item)
}

/// 将 Rust trait 导出为 Blueprint 多播委派签名。
///
/// Rust trait 本身不是值类型，因此该宏不生成 `ScriptTypeMeta`；委派属性或参数
/// 需要显式类型路径，或使用 `rureal-codegen` 生成的具名反射类型。
#[proc_macro_attribute]
pub fn udelegate(attributes: TokenStream, item: TokenStream) -> TokenStream {
    macros::ty::expand_udelegate(attributes, item)
}

/// 将 Rust trait 导出为 Blueprint 接口。
///
/// 标注 `#[uapi]` 的实现会成为实现该接口的脚本类上的接口函数。
///
/// Rust trait 本身不是值类型，因此该宏不生成 `ScriptTypeMeta`；`UInterface<T>`
/// 属性应提供显式 `object` 路径，或使用 `rureal-codegen` 生成的接口包装类型。
#[proc_macro_attribute]
pub fn uinterface(attributes: TokenStream, item: TokenStream) -> TokenStream {
    macros::ty::expand_uinterface(attributes, item)
}

/// 将无字段的 Rust 枚举导出为 UEnum，并生成 `ScriptTypeMeta`。
#[proc_macro_attribute]
pub fn uenum(attributes: TokenStream, item: TokenStream) -> TokenStream {
    macros::ty::expand_uenum(attributes, item)
}

/// 将 `#[repr(C)]` 的 Rust 结构体导出为 UScriptStruct。
///
/// 标注 `#[uproperty]` 的字段成为结构体属性；其 Rust 字节偏移会被记录，
/// 以便在注册时对比引擎与 Rust 的内存布局。
/// 此宏同时生成 `ScriptTypeMeta`，但不实现 `ScriptStructBlittable`；需要原始字节拷贝时，
/// 须审查其安全契约并显式实现。
#[proc_macro_attribute]
pub fn ustruct(attributes: TokenStream, item: TokenStream) -> TokenStream {
    macros::ty::expand_ustruct(attributes, item)
}

/// 将 `impl` 块中的所有方法标记为 Blueprint 可调用的脚本函数，
/// 并为每个方法生成宿主跳板。
///
/// 没有 `self` 接收者的方法会导出为静态函数；`returns = "..."` 为对象返回值
/// 指定精确类路径，`meta(...)` 与蛇形快捷项写入函数元数据。
#[proc_macro_attribute]
pub fn ufunction(attributes: TokenStream, item: TokenStream) -> TokenStream {
    macros::function::expand_ufunction(attributes, item)
}

/// 将引擎接口 trait 的实现映射到 Blueprint 事件。
///
/// `impl IActor for MyActor { fn begin_play(&mut self) { ... } }` 会导出
/// `ReceiveBeginPlay`；`tick` 导出 `ReceiveTick`，依此类推。未实现的方法
/// 保持引擎默认行为。
#[proc_macro_attribute]
pub fn uapi(attributes: TokenStream, item: TokenStream) -> TokenStream {
    macros::function::expand_uapi(attributes, item)
}

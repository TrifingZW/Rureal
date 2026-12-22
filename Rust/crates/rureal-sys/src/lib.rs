//! Unreal 宿主模块与 Rureal 动态库之间的 C ABI 契约 v2。
//!
//! [`RsHostTable`] 与 C++ 的 `FRsHostTable` 来自同一 `host_abi.inl` 清单。
//! 脚本回调别名与指针字段契约分别来自 `script_callbacks.inl` 和
//! `script_pointer_contracts.inl`；三者都不改变 ABI 6、class-abi 24 或 type-abi 9。
//! 宿主表布局或必需入口发生不兼容变化时，需递增 [`ABI_VERSION`]。

#![no_std]
#![deny(unsafe_op_in_unsafe_fn)]
mod codec;
mod descriptor;
mod host;
mod script;
pub mod type_rules;

#[cfg(feature = "syntax")]
extern crate std;

#[cfg(feature = "syntax")]
pub mod syntax;

pub use codec::*;
pub use descriptor::*;
pub use host::*;
pub use script::*;

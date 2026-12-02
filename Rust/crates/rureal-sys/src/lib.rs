//! Unreal 宿主模块与 Rureal 动态库之间的 C ABI 契约 v2。
//!
//! [`RsHostTable`] 的内存布局必须与
//! `Plugins/Rureal/Source/Rureal/Public/Interop/RsInterop.h` 中的 `FRsHostTable`
//! 完全一致。一旦布局或导出集合发生变化，双方需同步递增 [`ABI_VERSION`]。

#![no_std]
#![deny(unsafe_op_in_unsafe_fn)]
mod descriptor;
mod host;
mod script;

pub use descriptor::*;
pub use host::*;
pub use script::*;

//! 宿主绑定与类型化对象句柄。
//!
//! 此处包含扁平 C API 的解析，以及建立在其上的类型化引擎调用接口
//! 与基于引用池的 RAII 对象句柄。

pub(crate) mod binds;
pub mod engine;
pub mod extensions;
pub mod fastpath;
pub mod object;

//! 模块生命周期、调度、脚本实例与运行时自检。

pub mod api;
pub mod async_load;
pub mod async_task;
pub mod executor;
pub mod instance;
pub(crate) mod selftest;
pub mod static_vars;
pub(crate) mod storage;
pub mod timer;

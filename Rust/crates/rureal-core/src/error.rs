//! 统一的运行时错误模型。

use core::fmt;

/// Rureal 运行时错误。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RurealError {
    /// 宿主绑定尚未解析，通常因为模块入口未完成。
    BindingsUnavailable,
    /// 传入的字符串包含 NUL 字节。
    InvalidUtf8,
    /// 引擎对象、类或函数不存在。
    NotFound,
    /// 反射调用失败。
    InvocationFailed,
    /// 参数索引或偏移越界。
    InvalidArgument,
    /// 当前操作要求游戏线程。
    NotGameThread,
    /// 引擎不支持该反射类型。
    UnsupportedType,
    /// 宿主明确拒绝该操作。
    Rejected,
}

impl RurealError {
    /// 稳定的诊断文本。
    pub const fn as_str(&self) -> &'static str {
        match self {
            Self::BindingsUnavailable => "host bindings unavailable",
            Self::InvalidUtf8 => "invalid UTF-8 or embedded NUL",
            Self::NotFound => "engine object not found",
            Self::InvocationFailed => "reflection invocation failed",
            Self::InvalidArgument => "invalid argument",
            Self::NotGameThread => "operation requires the game thread",
            Self::UnsupportedType => "unsupported reflection type",
            Self::Rejected => "operation rejected by the host",
        }
    }
}

impl fmt::Display for RurealError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

impl std::error::Error for RurealError {}

/// 统一结果类型。
pub type RurealResult<T> = core::result::Result<T, RurealError>;

/// 在游戏线程上执行 `operation`，否则返回 [`RurealError::NotGameThread`]。
pub fn require_game_thread<T>(operation: impl FnOnce() -> T) -> RurealResult<T> {
    if crate::ObjectPtr::is_game_thread() {
        Ok(operation())
    } else {
        Err(RurealError::NotGameThread)
    }
}

//! 统一的运行时错误模型。

use core::fmt;

use rureal_sys as sys;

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

/// 错误分类与稳定诊断码。
///
/// 保留 [`RurealError`] 的既有分类，并增加类型契约与宿主结构化错误所需的分类。
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ScriptErrorCode {
    /// 宿主绑定尚未解析，通常因为模块入口未完成。
    BindingsUnavailable,
    /// 传入的字符串包含 NUL 字节。
    InvalidUtf8,
    /// 引擎对象、类或函数不存在。
    NotFound,
    /// 反射调用失败。
    InvocationFailed,
    /// 参数索引、偏移或方向不合法。
    InvalidArgument,
    /// 当前操作要求游戏线程。
    NotGameThread,
    /// 引擎不支持该反射类型。
    UnsupportedType,
    /// 宿主明确拒绝该操作。
    Rejected,
    /// 反射类型与期望类型不一致。
    TypeMismatch,
    /// 类成员或反射目标不存在。
    MissingMember,
    /// 值转换失败。
    ConversionFailed,
    /// 宿主上报的结构化错误码（对应 `ERROR_CODE_*`）。
    HostReported(i32),
}

/// 将已知宿主结构化错误码映射到稳定的宿主错误类别。
///
/// 未知错误码返回 `None`；调用方应优先使用宿主随错误提供的类别。
pub const fn category_for_host_code(code: i32) -> Option<i32> {
    match code {
        sys::ERROR_CODE_LAYOUT_REJECTED | sys::ERROR_CODE_FRAME_SLOT_REJECTED => {
            Some(sys::ERROR_CATEGORY_CALL)
        }
        _ => None,
    }
}

impl ScriptErrorCode {
    /// 稳定的诊断文本。
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::BindingsUnavailable => "host bindings unavailable",
            Self::InvalidUtf8 => "invalid UTF-8 or embedded NUL",
            Self::NotFound => "engine object not found",
            Self::InvocationFailed => "reflection invocation failed",
            Self::InvalidArgument => "invalid argument",
            Self::NotGameThread => "operation requires the game thread",
            Self::UnsupportedType => "unsupported reflection type",
            Self::Rejected => "operation rejected by the host",
            Self::TypeMismatch => "reflection type mismatch",
            Self::MissingMember => "reflection member not found",
            Self::ConversionFailed => "value conversion failed",
            Self::HostReported(_) => "host reported an error",
        }
    }

    /// 该错误码对应的宿主错误类别（对应 `ERROR_CATEGORY_*`）。
    ///
    /// [`Self::HostReported`] 本身不携带类别；类别由 [`ScriptError`] 的上下文
    /// 或 [`category_for_host_code`] 恢复。
    pub const fn category(self) -> Option<i32> {
        match self {
            Self::BindingsUnavailable => Some(sys::ERROR_CATEGORY_ABI),
            Self::UnsupportedType => Some(sys::ERROR_CATEGORY_REGISTRATION),
            Self::InvocationFailed | Self::InvalidArgument | Self::NotGameThread => {
                Some(sys::ERROR_CATEGORY_CALL)
            }
            Self::InvalidUtf8
            | Self::NotFound
            | Self::Rejected
            | Self::TypeMismatch
            | Self::MissingMember
            | Self::ConversionFailed => Some(sys::ERROR_CATEGORY_RUNTIME),
            Self::HostReported(_) => None,
        }
    }

    /// 宿主结构化错误码（对应 `ERROR_CODE_*`）；非宿主错误返回 `None`。
    pub const fn host_code(self) -> Option<i32> {
        match self {
            Self::HostReported(code) => Some(code),
            _ => None,
        }
    }
}

/// 仅在错误路径分配的诊断上下文。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ScriptErrorContext {
    /// 宿主错误分类（对应 `ERROR_CATEGORY_*`）。
    pub category: Option<i32>,
    /// 面向开发者的错误说明。
    pub message: String,
    /// 反射目标（例如 `/Script/Engine.Actor`）。
    pub target: Option<String>,
    /// 成员名称（属性、函数或字段）。
    pub member: Option<String>,
    /// 期望类型。
    pub expected: Option<String>,
    /// 实际类型。
    pub actual: Option<String>,
}

/// 对外统一错误：轻量错误码，可选诊断上下文仅在错误路径分配。
#[non_exhaustive]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScriptError {
    /// 稳定的错误分类。
    pub code: ScriptErrorCode,
    /// 错误发生时的诊断上下文。
    pub context: Option<Box<ScriptErrorContext>>,
}

impl ScriptError {
    /// 从错误码构造不带上下文的错误。
    pub const fn new(code: ScriptErrorCode) -> Self {
        Self {
            code,
            context: None,
        }
    }

    /// 返回错误码。
    pub const fn code(&self) -> ScriptErrorCode {
        self.code
    }

    /// 返回错误上下文。
    pub fn context(&self) -> Option<&ScriptErrorContext> {
        self.context.as_deref()
    }

    /// 在保留既有字段的前提下追加或替换错误说明。
    pub fn with_context(mut self, message: impl Into<String>) -> Self {
        let mut context = *self.context.take().unwrap_or_default();
        context.message = message.into();
        self.context = Some(Box::new(context));
        self
    }

    /// 设置反射目标与成员定位。
    pub fn with_target(mut self, target: impl Into<String>, member: impl Into<String>) -> Self {
        let mut context = *self.context.take().unwrap_or_default();
        context.target = Some(target.into());
        context.member = Some(member.into());
        self.context = Some(Box::new(context));
        self
    }

    /// 设置期望与实际类型，用于类型不匹配或转换错误。
    pub fn with_types(mut self, expected: impl Into<String>, actual: impl Into<String>) -> Self {
        let mut context = *self.context.take().unwrap_or_default();
        context.expected = Some(expected.into());
        context.actual = Some(actual.into());
        self.context = Some(Box::new(context));
        self
    }

    /// 设置宿主错误类别（对应 `ERROR_CATEGORY_*`）。
    pub fn with_category(mut self, category: i32) -> Self {
        let mut context = *self.context.take().unwrap_or_default();
        context.category = Some(category);
        self.context = Some(Box::new(context));
        self
    }

    /// 设置期望类型描述。
    pub fn with_expected(mut self, expected: impl Into<String>) -> Self {
        let mut context = *self.context.take().unwrap_or_default();
        context.expected = Some(expected.into());
        self.context = Some(Box::new(context));
        self
    }

    /// 仅在缺少对应字段时补全期望与实际类型描述。
    pub fn with_missing_types(
        mut self,
        expected: impl Into<String>,
        actual: impl Into<String>,
    ) -> Self {
        let mut context = *self.context.take().unwrap_or_default();
        if context.expected.is_none() {
            context.expected = Some(expected.into());
        }
        if context.actual.is_none() {
            context.actual = Some(actual.into());
        }
        self.context = Some(Box::new(context));
        self
    }

    /// 构造宿主上报的结构化错误，并记录类别与说明。
    pub fn from_host(category: i32, code: i32, message: impl Into<String>) -> Self {
        let context = ScriptErrorContext {
            category: Some(category),
            message: message.into(),
            ..ScriptErrorContext::default()
        };
        Self {
            code: ScriptErrorCode::HostReported(code),
            context: Some(Box::new(context)),
        }
    }

    /// 返回稳定的宿主错误类别（对应 `ERROR_CATEGORY_*`）。
    ///
    /// 优先使用错误上下文中保存的类别；否则从已知宿主错误码或错误码映射恢复。
    pub fn category(&self) -> Option<i32> {
        self.context()
            .and_then(|context| context.category)
            .or_else(|| self.code.host_code().and_then(category_for_host_code))
            .or_else(|| self.code.category())
    }

    /// 返回宿主结构化错误码（对应 `ERROR_CODE_*`）；非宿主错误返回 `None`。
    pub const fn host_code(&self) -> Option<i32> {
        self.code.host_code()
    }
}

fn write_context_key(
    formatter: &mut fmt::Formatter<'_>,
    open: &mut bool,
    key: &str,
) -> fmt::Result {
    formatter.write_str(if *open {
        ", "
    } else {
        " ("
    })?;
    *open = true;
    write!(formatter, "{key}=")
}

impl fmt::Display for ScriptError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some(code) = self.code.host_code() {
            write!(formatter, "{} ({code})", self.code.as_str())?;
        } else {
            formatter.write_str(self.code.as_str())?;
        }

        let Some(context) = self.context() else {
            return Ok(());
        };
        if !context.message.is_empty() {
            write!(formatter, ": {}", context.message)?;
        }

        let mut open = false;
        if let Some(category) = context.category {
            write_context_key(formatter, &mut open, "category")?;
            write!(formatter, "{category}")?;
        }
        if let Some(target) = &context.target {
            write_context_key(formatter, &mut open, "target")?;
            formatter.write_str(target)?;
        }
        if let Some(member) = &context.member {
            write_context_key(formatter, &mut open, "member")?;
            formatter.write_str(member)?;
        }
        if let Some(expected) = &context.expected {
            write_context_key(formatter, &mut open, "expected")?;
            formatter.write_str(expected)?;
        }
        if let Some(actual) = &context.actual {
            write_context_key(formatter, &mut open, "actual")?;
            formatter.write_str(actual)?;
        }
        if open {
            formatter.write_str(")")?;
        }
        Ok(())
    }
}

impl std::error::Error for ScriptError {}

/// 新类型契约 API 使用的统一结果类型。
pub type ScriptResult<T> = core::result::Result<T, ScriptError>;

impl From<ScriptErrorCode> for ScriptError {
    fn from(code: ScriptErrorCode) -> Self {
        Self::new(code)
    }
}

impl From<RurealError> for ScriptError {
    fn from(error: RurealError) -> Self {
        let code = match error {
            RurealError::BindingsUnavailable => ScriptErrorCode::BindingsUnavailable,
            RurealError::InvalidUtf8 => ScriptErrorCode::InvalidUtf8,
            RurealError::NotFound => ScriptErrorCode::NotFound,
            RurealError::InvocationFailed => ScriptErrorCode::InvocationFailed,
            RurealError::InvalidArgument => ScriptErrorCode::InvalidArgument,
            RurealError::NotGameThread => ScriptErrorCode::NotGameThread,
            RurealError::UnsupportedType => ScriptErrorCode::UnsupportedType,
            RurealError::Rejected => ScriptErrorCode::Rejected,
        };
        Self::new(code)
    }
}

impl From<ScriptError> for RurealError {
    fn from(error: ScriptError) -> Self {
        match error.code {
            ScriptErrorCode::BindingsUnavailable => Self::BindingsUnavailable,
            ScriptErrorCode::InvalidUtf8 => Self::InvalidUtf8,
            ScriptErrorCode::NotFound => Self::NotFound,
            ScriptErrorCode::InvocationFailed => Self::InvocationFailed,
            ScriptErrorCode::InvalidArgument
            | ScriptErrorCode::TypeMismatch
            | ScriptErrorCode::MissingMember
            | ScriptErrorCode::ConversionFailed => Self::InvalidArgument,
            ScriptErrorCode::NotGameThread => Self::NotGameThread,
            ScriptErrorCode::UnsupportedType => Self::UnsupportedType,
            ScriptErrorCode::Rejected | ScriptErrorCode::HostReported(_) => Self::Rejected,
        }
    }
}

/// 在游戏线程上执行 `operation`，否则返回 [`RurealError::NotGameThread`]。
pub fn require_game_thread<T>(operation: impl FnOnce() -> T) -> RurealResult<T> {
    if crate::ObjectPtr::is_game_thread() {
        Ok(operation())
    } else {
        Err(RurealError::NotGameThread)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy_errors_convert_to_script_error_codes() {
        for (legacy, expected) in [
            (RurealError::BindingsUnavailable, ScriptErrorCode::BindingsUnavailable),
            (RurealError::InvalidUtf8, ScriptErrorCode::InvalidUtf8),
            (RurealError::NotFound, ScriptErrorCode::NotFound),
            (RurealError::InvocationFailed, ScriptErrorCode::InvocationFailed),
            (RurealError::InvalidArgument, ScriptErrorCode::InvalidArgument),
            (RurealError::NotGameThread, ScriptErrorCode::NotGameThread),
            (RurealError::UnsupportedType, ScriptErrorCode::UnsupportedType),
            (RurealError::Rejected, ScriptErrorCode::Rejected),
        ] {
            assert_eq!(ScriptError::from(legacy).code(), expected);
        }
    }

    #[test]
    fn context_is_preserved_and_display_includes_code_and_fields() {
        let error = ScriptError::new(ScriptErrorCode::TypeMismatch)
            .with_context("expected int32")
            .with_target("/Script/Example.Actor", "Health")
            .with_types("Int32", "String");

        assert_eq!(error.code(), ScriptErrorCode::TypeMismatch);
        let context = error.context().expect("context");
        assert_eq!(context.message, "expected int32");
        assert_eq!(context.target.as_deref(), Some("/Script/Example.Actor"));
        assert_eq!(context.member.as_deref(), Some("Health"));
        assert_eq!(context.expected.as_deref(), Some("Int32"));
        assert_eq!(context.actual.as_deref(), Some("String"));
        assert_eq!(
            error.to_string(),
            "reflection type mismatch: expected int32 (target=/Script/Example.Actor, member=Health, expected=Int32, actual=String)"
        );
    }

    #[test]
    fn error_codes_map_to_host_categories_and_codes() {
        for (code, expected) in [
            (ScriptErrorCode::BindingsUnavailable, Some(sys::ERROR_CATEGORY_ABI)),
            (ScriptErrorCode::InvalidUtf8, Some(sys::ERROR_CATEGORY_RUNTIME)),
            (ScriptErrorCode::NotFound, Some(sys::ERROR_CATEGORY_RUNTIME)),
            (ScriptErrorCode::InvocationFailed, Some(sys::ERROR_CATEGORY_CALL)),
            (ScriptErrorCode::InvalidArgument, Some(sys::ERROR_CATEGORY_CALL)),
            (ScriptErrorCode::NotGameThread, Some(sys::ERROR_CATEGORY_CALL)),
            (ScriptErrorCode::UnsupportedType, Some(sys::ERROR_CATEGORY_REGISTRATION)),
            (ScriptErrorCode::Rejected, Some(sys::ERROR_CATEGORY_RUNTIME)),
            (ScriptErrorCode::TypeMismatch, Some(sys::ERROR_CATEGORY_RUNTIME)),
            (ScriptErrorCode::MissingMember, Some(sys::ERROR_CATEGORY_RUNTIME)),
            (ScriptErrorCode::ConversionFailed, Some(sys::ERROR_CATEGORY_RUNTIME)),
            (ScriptErrorCode::HostReported(101), None),
        ] {
            assert_eq!(code.category(), expected, "{code:?}");
            let expected_host_code = match code {
                ScriptErrorCode::HostReported(code) => Some(code),
                _ => None,
            };
            assert_eq!(code.host_code(), expected_host_code, "{code:?}");
        }

        assert_eq!(
            ScriptError::new(ScriptErrorCode::Rejected).category(),
            Some(sys::ERROR_CATEGORY_RUNTIME)
        );
        assert_eq!(ScriptError::new(ScriptErrorCode::InvocationFailed).host_code(), None);
        assert_eq!(
            ScriptErrorCode::HostReported(sys::ERROR_CODE_LAYOUT_REJECTED).host_code(),
            Some(sys::ERROR_CODE_LAYOUT_REJECTED)
        );
    }

    #[test]
    fn host_reported_errors_round_trip_constants() {
        let layout = ScriptError::from_host(
            sys::ERROR_CATEGORY_CALL,
            sys::ERROR_CODE_LAYOUT_REJECTED,
            "engine call layout rejected",
        );
        assert_eq!(layout.code(), ScriptErrorCode::HostReported(sys::ERROR_CODE_LAYOUT_REJECTED));
        assert_eq!(layout.category(), Some(sys::ERROR_CATEGORY_CALL));
        assert_eq!(layout.host_code(), Some(sys::ERROR_CODE_LAYOUT_REJECTED));
        assert_eq!(
            layout.context().map(|context| context.message.as_str()),
            Some("engine call layout rejected")
        );
        let display = layout.to_string();
        assert!(display.contains("host reported an error"));
        assert!(display.contains("100"));
        assert!(display.contains("engine call layout rejected"));
        assert!(display.contains("category=4"));

        let bare =
            ScriptError::new(ScriptErrorCode::HostReported(sys::ERROR_CODE_FRAME_SLOT_REJECTED));
        assert_eq!(bare.category(), Some(sys::ERROR_CATEGORY_CALL));
        assert_eq!(bare.host_code(), Some(sys::ERROR_CODE_FRAME_SLOT_REJECTED));

        let custom = ScriptError::from_host(sys::ERROR_CATEGORY_RUNTIME, 999, "custom");
        assert_eq!(custom.category(), Some(sys::ERROR_CATEGORY_RUNTIME));
        assert_eq!(custom.host_code(), Some(999));
        assert_eq!(category_for_host_code(999), None);
    }

    #[test]
    fn display_uses_only_existing_context_fields() {
        let bare = ScriptError::new(ScriptErrorCode::MissingMember);
        assert_eq!(bare.to_string(), "reflection member not found");

        let error = ScriptError::new(ScriptErrorCode::MissingMember)
            .with_target("A", "B")
            .with_types("i32", "String");
        let text = error.to_string();
        assert!(text.contains("reflection member not found"));
        assert!(text.contains("target=A"));
        assert!(text.contains("member=B"));
        assert!(text.contains("expected=i32"));
        assert!(text.contains("actual=String"));

        let partial = ScriptError {
            code: ScriptErrorCode::TypeMismatch,
            context: Some(Box::new(ScriptErrorContext {
                expected: Some("kept".to_owned()),
                ..ScriptErrorContext::default()
            })),
        };
        let filled = partial.with_missing_types("fallback-expected", "fallback-actual");
        let context = filled.context().expect("context");
        assert_eq!(context.expected.as_deref(), Some("kept"));
        assert_eq!(context.actual.as_deref(), Some("fallback-actual"));
    }

    #[test]
    fn script_errors_convert_back_to_legacy_categories() {
        assert_eq!(
            RurealError::from(ScriptError::new(ScriptErrorCode::MissingMember)),
            RurealError::InvalidArgument
        );
        assert_eq!(
            RurealError::from(ScriptError::new(ScriptErrorCode::HostReported(101))),
            RurealError::Rejected
        );
        assert_eq!(
            RurealError::from(ScriptError::new(ScriptErrorCode::NotGameThread)),
            RurealError::NotGameThread
        );
    }
}

use rureal_core::error::category_for_host_code;
use rureal_core::rureal_sys as sys;
use rureal_core::{ScriptError, ScriptErrorCode};

#[test]
fn script_error_codes_map_to_host_categories() {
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
    }

    assert_eq!(
        ScriptErrorCode::HostReported(sys::ERROR_CODE_LAYOUT_REJECTED).host_code(),
        Some(sys::ERROR_CODE_LAYOUT_REJECTED)
    );
    assert_eq!(ScriptErrorCode::TypeMismatch.host_code(), None);
}

#[test]
fn host_reported_errors_round_trip() {
    let error = ScriptError::from_host(
        sys::ERROR_CATEGORY_CALL,
        sys::ERROR_CODE_FRAME_SLOT_REJECTED,
        "engine call frame slot rejected",
    );

    assert_eq!(error.code(), ScriptErrorCode::HostReported(sys::ERROR_CODE_FRAME_SLOT_REJECTED));
    assert_eq!(error.category(), Some(sys::ERROR_CATEGORY_CALL));
    assert_eq!(error.host_code(), Some(sys::ERROR_CODE_FRAME_SLOT_REJECTED));
    assert_eq!(
        error.context().map(|context| context.message.as_str()),
        Some("engine call frame slot rejected")
    );
    assert_eq!(
        error.context().and_then(|context| context.category),
        Some(sys::ERROR_CATEGORY_CALL)
    );

    let inferred = ScriptError::new(ScriptErrorCode::HostReported(sys::ERROR_CODE_LAYOUT_REJECTED));
    assert_eq!(inferred.category(), Some(sys::ERROR_CATEGORY_CALL));
    assert_eq!(
        category_for_host_code(sys::ERROR_CODE_LAYOUT_REJECTED),
        Some(sys::ERROR_CATEGORY_CALL)
    );
    assert_eq!(category_for_host_code(999), None);
}

#[test]
fn display_includes_code_message_and_context() {
    let error = ScriptError::new(ScriptErrorCode::TypeMismatch)
        .with_context("expected int32")
        .with_target("/Script/Example.Actor", "Health")
        .with_types("int32", "string");
    let text = error.to_string();
    assert!(text.contains("reflection type mismatch"));
    assert!(text.contains("expected int32"));
    assert!(text.contains("target=/Script/Example.Actor"));
    assert!(text.contains("member=Health"));
    assert!(text.contains("expected=int32"));
    assert!(text.contains("actual=string"));

    assert_eq!(ScriptError::new(ScriptErrorCode::NotFound).to_string(), "engine object not found");
}

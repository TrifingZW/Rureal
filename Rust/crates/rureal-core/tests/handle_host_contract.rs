//! Host-independent contract checks for the keyed handle bindings.
//!
//! The host-assigned path is exercised by unit tests with an injected mock
//! binding table; this integration test pins the public no-host behavior that
//! every module observes before a host registers the keyed bindings.

use rureal_core::ScriptErrorCode;
use rureal_core::handle::{
    ClassHandle, DelegatePropertyHandle, FunctionHandle, HandleValue, PropertyHandle,
    PropertyPathHandle, ReflectionEpoch, StructFieldHandle,
};

#[test]
fn no_host_handles_report_bindings_unavailable() {
    assert_eq!(ReflectionEpoch::current(), None);

    let class = ClassHandle::resolve("/Script/Engine.Actor").unwrap_err();
    assert_eq!(class.code(), ScriptErrorCode::BindingsUnavailable);
    assert_eq!(
        class.context().and_then(|context| context.target.as_deref()),
        Some("/Script/Engine.Actor")
    );
    assert_eq!(class.context().and_then(|context| context.member.as_deref()), Some("<class>"));

    let function =
        FunctionHandle::resolve("/Script/Engine.Actor", "K2_GetActorLocation").unwrap_err();
    assert_eq!(function.code(), ScriptErrorCode::BindingsUnavailable);
    assert_eq!(
        function.context().and_then(|context| context.member.as_deref()),
        Some("K2_GetActorLocation")
    );

    let property = PropertyHandle::<i32>::resolve("/Script/Engine.Actor", "Health").unwrap_err();
    assert_eq!(property.code(), ScriptErrorCode::BindingsUnavailable);
    assert_eq!(property.context().and_then(|context| context.member.as_deref()), Some("Health"));

    let path = PropertyPathHandle::<i32>::resolve("/Script/Engine.Actor", "Health").unwrap_err();
    assert_eq!(path.code(), ScriptErrorCode::BindingsUnavailable);

    let delegate = DelegatePropertyHandle::resolve("/Script/Engine.Actor", "OnHealth").unwrap_err();
    assert_eq!(delegate.code(), ScriptErrorCode::BindingsUnavailable);

    let field = StructFieldHandle::<i32>::resolve("/Script/CoreUObject.Vector", "X").unwrap_err();
    assert_eq!(field.code(), ScriptErrorCode::BindingsUnavailable);
}

#[test]
fn handle_identifiers_are_validated_before_bindings() {
    let empty = ClassHandle::resolve("").unwrap_err();
    assert_eq!(empty.code(), ScriptErrorCode::InvalidArgument);
    assert_eq!(empty.context().and_then(|context| context.member.as_deref()), Some("<class>"));

    let nul = PropertyHandle::<i32>::resolve("/Script/Engine.Actor", "He\0alth").unwrap_err();
    assert_eq!(nul.code(), ScriptErrorCode::InvalidUtf8);

    let zero = <i32 as HandleValue>::write_property(0, "Health", &1).unwrap_err();
    assert_eq!(zero.code(), ScriptErrorCode::InvalidArgument);
    assert_eq!(zero.context().and_then(|context| context.target.as_deref()), Some("object 0"));
}

#[test]
fn epoch_types_remain_constructible_without_host() {
    assert!(!ReflectionEpoch::new(1).is_current());
    assert_eq!(ReflectionEpoch::new(42).raw(), 42);
}

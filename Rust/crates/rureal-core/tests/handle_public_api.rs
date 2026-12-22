use rureal_core::ScriptErrorCode;
use rureal_core::handle::{
    ClassHandle, FunctionHandle, HandleValue, ObjectId, PropertyHandle, PropertyKind,
    ReflectionEpoch, StructFieldHandle, TypeId,
};

#[test]
fn handles_require_bindings_without_a_host() {
    let class = ClassHandle::resolve("/Script/Engine.Actor").unwrap_err();
    assert_eq!(class.code(), ScriptErrorCode::BindingsUnavailable);
    let context = class.context().expect("context");
    assert_eq!(context.target.as_deref(), Some("/Script/Engine.Actor"));
    assert_eq!(context.member.as_deref(), Some("<class>"));

    let function = FunctionHandle::resolve("/Script/Engine.Actor", "Heal").unwrap_err();
    assert_eq!(function.code(), ScriptErrorCode::BindingsUnavailable);
    let context = function.context().expect("context");
    assert_eq!(context.target.as_deref(), Some("/Script/Engine.Actor"));
    assert_eq!(context.member.as_deref(), Some("Heal"));

    let property = PropertyHandle::<i32>::resolve("/Script/Engine.Actor", "Health").unwrap_err();
    assert_eq!(property.code(), ScriptErrorCode::BindingsUnavailable);
    let context = property.context().expect("context");
    assert_eq!(context.target.as_deref(), Some("/Script/Engine.Actor"));
    assert_eq!(context.member.as_deref(), Some("Health"));

    let field = StructFieldHandle::<i32>::resolve("Stats", "Count").unwrap_err();
    assert_eq!(field.code(), ScriptErrorCode::BindingsUnavailable);
    let context = field.context().expect("context");
    assert_eq!(context.target.as_deref(), Some("Stats"));
    assert_eq!(context.member.as_deref(), Some("Count"));
}

#[test]
fn handle_values_reject_invalid_arguments_without_a_host() {
    let zero = <i32 as HandleValue>::read_property(0, "Health").unwrap_err();
    assert_eq!(zero.code(), ScriptErrorCode::InvalidArgument);
    let context = zero.context().expect("context");
    assert_eq!(context.target.as_deref(), Some("object 0"));
    assert_eq!(context.member.as_deref(), Some("Health"));

    let nul = <i32 as HandleValue>::read_property(1, "He\0alth").unwrap_err();
    assert_eq!(nul.code(), ScriptErrorCode::InvalidUtf8);

    let struct_zero =
        <ObjectId as HandleValue>::read_struct_field(0, "Stats", "Count").unwrap_err();
    assert_eq!(struct_zero.code(), ScriptErrorCode::InvalidArgument);

    let no_bindings = <i32 as HandleValue>::read_property(1, "Health").unwrap_err();
    assert_eq!(no_bindings.code(), ScriptErrorCode::BindingsUnavailable);
}

#[test]
fn epoch_and_type_identity_types_are_constructible() {
    assert_eq!(ReflectionEpoch::current(), None);
    assert!(!ReflectionEpoch::new(1).is_current());
    assert_eq!(ReflectionEpoch::new(9).raw(), 9);

    let one = TypeId::new(1);
    let two = TypeId::new(2);
    assert!(one < two);
    assert_eq!(one.raw(), 1);

    assert!(ObjectId::default().is_null());
    assert_eq!(ObjectId::new(5).raw(), 5);
    assert_eq!(PropertyKind::Int32.script_type(), rureal_core::rureal_sys::SCRIPT_TYPE_INT32);
    assert_eq!(PropertyKind::Name.name(), "name");
}

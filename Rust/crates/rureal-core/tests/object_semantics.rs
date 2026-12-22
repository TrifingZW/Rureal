use rureal_core::ScriptErrorCode;
use rureal_core::object::{Base, UObj, UObjView};

#[test]
fn view_construction_identity_and_ordering_are_host_free() {
    let null = UObjView::<()>::new(0);
    assert!(null.is_null());
    assert_eq!(null.id(), 0);
    assert!(!null.is_valid());
    assert!(null.object().is_null());
    assert_eq!(null, UObjView::<()>::from_id(0));

    let view = UObjView::<()>::new(42);
    assert!(!view.is_null());
    assert_eq!(view.id(), 42);
    assert_eq!(view, UObjView::<()>::from_id(42));
    assert!(!view.is_valid());

    let copied = view;
    assert_eq!(copied, view);

    let mut views = [UObjView::<()>::new(2), UObjView::<()>::new(1)];
    views.sort();
    assert_eq!(views[0].id(), 1);
    assert_eq!(views[1].id(), 2);
}

#[test]
fn views_borrow_handles_and_bases() {
    let legacy = UObj::<()>::from_id(7);
    let from_method = legacy.view();
    let from_alias = legacy.as_view();
    let from_owned = UObjView::from_owned(&legacy);
    let from_conversion = UObjView::from(&legacy);
    assert_eq!(from_method.id(), 7);
    assert_eq!(from_alias, from_method);
    assert_eq!(from_owned, from_method);
    assert_eq!(from_conversion, from_method);

    let base = Base::<()>::new(9);
    let base_view = base.view();
    assert_eq!(base_view.id(), 9);
    assert_eq!(UObjView::from(&base), base_view);
    assert_eq!(base.object().id(), 9);
    assert!(!base.object().is_owned());
}

#[test]
fn acquire_reports_argument_and_binding_errors() {
    let zero = UObj::<()>::acquire(0).unwrap_err();
    assert_eq!(zero.code(), ScriptErrorCode::InvalidArgument);
    let context = zero.context().expect("context");
    assert_eq!(context.message, "object id is zero");
    assert_eq!(context.target.as_deref(), Some("object 0"));
    assert_eq!(context.member.as_deref(), Some("acquire"));

    let unavailable = UObj::<()>::acquire(11).unwrap_err();
    assert_eq!(unavailable.code(), ScriptErrorCode::BindingsUnavailable);
    let context = unavailable.context().expect("context");
    assert_eq!(context.target.as_deref(), Some("object 11"));
    assert_eq!(context.member.as_deref(), Some("acquire"));
}

#[test]
fn clone_and_into_owned_report_errors() {
    let legacy = UObj::<()>::from_id(5);
    let clone_error = legacy.try_clone().unwrap_err();
    assert_eq!(clone_error.code(), ScriptErrorCode::BindingsUnavailable);
    assert_eq!(clone_error.context().expect("context").member.as_deref(), Some("clone"));

    let owned_error = legacy.into_owned().unwrap_err();
    assert_eq!(owned_error.code(), ScriptErrorCode::BindingsUnavailable);
    assert_eq!(owned_error.context().expect("context").member.as_deref(), Some("into_owned"));

    let empty = UObj::<()>::from_id(0);
    let empty_clone = empty.try_clone().unwrap_err();
    assert_eq!(empty_clone.code(), ScriptErrorCode::InvalidArgument);
    assert_eq!(empty_clone.context().expect("context").member.as_deref(), Some("clone"));

    let empty_owned = empty.into_owned().unwrap_err();
    assert_eq!(empty_owned.code(), ScriptErrorCode::InvalidArgument);
    assert_eq!(empty_owned.context().expect("context").member.as_deref(), Some("into_owned"));
}

#[test]
fn view_upgrade_reports_argument_and_binding_errors() {
    let null_upgrade = UObjView::<()>::new(0).upgrade().unwrap_err();
    assert_eq!(null_upgrade.code(), ScriptErrorCode::InvalidArgument);
    assert_eq!(null_upgrade.context().expect("context").member.as_deref(), Some("upgrade"));

    let unavailable = UObjView::<()>::new(12).upgrade().unwrap_err();
    assert_eq!(unavailable.code(), ScriptErrorCode::BindingsUnavailable);
    let context = unavailable.context().expect("context");
    assert_eq!(context.target.as_deref(), Some("object 12"));
    assert_eq!(context.member.as_deref(), Some("upgrade"));
}

#[test]
fn explicit_legacy_from_id_is_non_owning_and_drop_is_safe() {
    let legacy = UObj::<()>::from_id(9);
    assert_eq!(legacy.id(), 9);
    assert!(!legacy.is_owned());
    assert!(!legacy.is_valid());
    drop(legacy);

    let empty = UObj::<()>::from_id(0);
    assert_eq!(empty.id(), 0);
    assert!(!empty.is_owned());
    assert!(!empty.is_valid());
    drop(empty);

    let base = Base::<()>::default();
    assert_eq!(base.id(), 0);
    assert_eq!(base.id(), Base::<()>::null().id());
    assert!(!base.is_valid());
}

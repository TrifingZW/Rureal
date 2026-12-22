use rureal_core::rureal_sys as sys;
use rureal_core::script::access;
use rureal_core::script::handle::HandleValue;
use rureal_core::script::property;
use rureal_core::script::value::{
    OwnedScriptValue, Path, RurealValue, SIDE_VALUE, ToOwnedScriptValue,
};
use rureal_core::{RsArray, RsMap, RsSet, ScriptErrorCode, ScriptResult, UInterface, UObj};

fn assert_error_code<T: core::fmt::Debug>(result: ScriptResult<T>, expected: ScriptErrorCode) {
    let error = result.expect_err("expected a ScriptError result");
    assert_eq!(error.code(), expected, "{error}");
}

#[test]
fn legacy_property_convert_preserves_defaults_without_bindings() {
    for name in ["Missing", "bad\0name"] {
        assert_eq!(property::get_i32(7, name), 0);
        assert_eq!(property::get_u32(7, name), 0);
        assert_eq!(property::get_f32(7, name), 0.0);
        assert_eq!(property::get_f64(7, name), 0.0);
        assert!(!property::get_bool(7, name));
        assert_eq!(property::get_u8(7, name), 0);
        assert_eq!(property::get_i16(7, name), 0);
        assert_eq!(property::get_u16(7, name), 0);
        assert_eq!(property::get_i64(7, name), 0);
        assert_eq!(property::get_u64(7, name), 0);
        assert_eq!(property::get_i8(7, name), 0);
        assert_eq!(property::get_string(7, name), "");
        assert_eq!(property::get_name(7, name), "");
        assert_eq!(property::get_text(7, name), "");
        assert_eq!(property::get_soft_path(7, name), "");
        assert_eq!(property::get_object(7, name), 0);
        assert!(!property::is_optional_set(7, name));
        assert!(!property::clear_optional(7, name));

        assert!(!property::set_i32(7, name, 1));
        assert!(!property::set_u32(7, name, 1));
        assert!(!property::set_f32(7, name, 1.0));
        assert!(!property::set_f64(7, name, 1.0));
        assert!(!property::set_bool(7, name, true));
        assert!(!property::set_u8(7, name, 1));
        assert!(!property::set_i16(7, name, 1));
        assert!(!property::set_u16(7, name, 1));
        assert!(!property::set_i64(7, name, 1));
        assert!(!property::set_u64(7, name, 1));
        assert!(!property::set_i8(7, name, 1));
        assert!(!property::set_string(7, name, "value"));
        assert!(!property::set_name(7, name, "value"));
        assert!(!property::set_text(7, name, "value"));
        assert!(!property::set_soft_path(7, name, "value"));
        assert!(!property::set_object(7, name, 9));
    }
}

#[test]
fn access_try_apis_fail_explicitly_without_bindings() {
    let path = Path::new("Items");
    let key = "Key".to_owned_script_value();
    let value = OwnedScriptValue::number(sys::SCRIPT_TYPE_INT32, 3.0);

    assert_eq!(
        access::try_get_element_number(7, &path, 0, sys::SCRIPT_TYPE_INT32, SIDE_VALUE),
        None
    );
    assert_eq!(access::try_get_element_bits(7, &path, 0, sys::SCRIPT_TYPE_INT32, SIDE_VALUE), None);
    assert_eq!(
        access::try_get_element_string(7, &path, 0, sys::SCRIPT_TYPE_STRING, SIDE_VALUE),
        None
    );
    assert_eq!(access::try_get_element_object(7, &path, 0, SIDE_VALUE), None);
    assert_eq!(access::try_is_optional_set(7, &path), None);

    assert!(!access::try_clear_optional(7, &path));
    assert!(!access::try_resize_array(7, &path, 4));
    assert!(!access::try_clear_container(7, &path));
    assert!(!access::try_set_element_bits(7, &path, 0, sys::SCRIPT_TYPE_INT32, SIDE_VALUE, 5));
    assert!(!access::try_set_element_number(7, &path, 0, sys::SCRIPT_TYPE_INT32, SIDE_VALUE, 5.0));
    assert!(!access::try_set_element_string(7, &path, 0, sys::SCRIPT_TYPE_STRING, SIDE_VALUE, "x"));
    assert!(!access::try_set_element_string(
        7,
        &path,
        0,
        sys::SCRIPT_TYPE_STRING,
        SIDE_VALUE,
        "bad\0value"
    ));
    assert!(!access::try_set_element_object(7, &path, 0, SIDE_VALUE, 9));
    assert!(!access::try_add_map_value(7, &path, &key, &value));
    assert!(!access::try_add_map_container(7, &path, &key, sys::SCRIPT_TYPE_ARRAY));
    assert!(!access::try_add_set_value(7, &path, &value));
}

#[test]
fn value_compatibility_paths_keep_defaults_and_checked_apis_remain_fallible() {
    let path = Path::new("Items");

    assert_eq!(<i32 as RurealValue>::read_property(7, &path), 0);
    assert_eq!(<f64 as RurealValue>::read_property(7, &path), 0.0);
    assert_eq!(<String as RurealValue>::read_property(7, &path), "");
    assert!(!<bool as RurealValue>::read_property(7, &path));
    assert_eq!(<UObj<()> as RurealValue>::read_property(7, &path).id(), 0);
    assert_eq!(<UInterface<()> as RurealValue>::read_property(7, &path).id(), 0);
    assert!(<RsArray<i32> as RurealValue>::read_property(7, &path).is_empty());
    assert!(<RsMap<i32, i32> as RurealValue>::read_property(7, &path).is_empty());
    assert!(<RsSet<i32> as RurealValue>::read_property(7, &path).is_empty());
    assert_eq!(<Option<i32> as RurealValue>::read_property(7, &path), None);

    assert_eq!(<i32 as RurealValue>::try_read_property(7, &path), None);
    assert_eq!(<String as RurealValue>::try_read_property(7, &path), None);
    assert_eq!(<RsArray<i32> as RurealValue>::try_read_property(7, &path), None);
    assert_eq!(<RsMap<i32, i32> as RurealValue>::try_read_property(7, &path), None);
    assert_eq!(<RsSet<i32> as RurealValue>::try_read_property(7, &path), None);
    assert_eq!(<Option<i32> as RurealValue>::try_read_property(7, &path), None);

    assert!(!0i32.try_write_property(7, &path));
    assert!(!String::new().try_write_property(7, &path));
    assert!(!RsArray::<i32>::new().try_write_property(7, &path));
    assert!(!RsMap::<i32, i32>::new().try_write_property(7, &path));
    assert!(!RsSet::<i32>::new().try_write_property(7, &path));

    <i32 as RurealValue>::write_property(&1, 7, &path);
    <String as RurealValue>::write_property(&String::from("x"), 7, &path);
    <RsArray<i32> as RurealValue>::write_property(&RsArray::from(vec![1]), 7, &path);
}

#[test]
fn fallible_handle_apis_return_explicit_error_codes_without_defaults() {
    assert_error_code(
        <i32 as HandleValue>::read_property(0, "Health"),
        ScriptErrorCode::InvalidArgument,
    );
    assert_error_code(
        <i32 as HandleValue>::read_property(7, "bad\0name"),
        ScriptErrorCode::InvalidUtf8,
    );
    assert_error_code(
        <i32 as HandleValue>::read_property(7, "Health"),
        ScriptErrorCode::BindingsUnavailable,
    );

    assert_error_code(
        <f32 as HandleValue>::read_property(7, "bad\0name"),
        ScriptErrorCode::InvalidUtf8,
    );
    assert_error_code(
        <f32 as HandleValue>::write_property(0, "Health", &1.0),
        ScriptErrorCode::InvalidArgument,
    );
    assert_error_code(
        <f32 as HandleValue>::write_property(7, "bad\0name", &1.0),
        ScriptErrorCode::InvalidUtf8,
    );
    assert_error_code(
        <f32 as HandleValue>::write_property(7, "Health", &1.0),
        ScriptErrorCode::BindingsUnavailable,
    );

    assert_error_code(
        <String as HandleValue>::read_property(7, "Name"),
        ScriptErrorCode::BindingsUnavailable,
    );
    assert_error_code(
        <String as HandleValue>::write_property(7, "Name", &"bad\0value".to_owned()),
        ScriptErrorCode::InvalidUtf8,
    );
    assert_error_code(
        <String as HandleValue>::write_property(7, "Name", &"value".to_owned()),
        ScriptErrorCode::BindingsUnavailable,
    );

    assert_error_code(
        <i32 as HandleValue>::read_struct_field(0, "Struct", "Field"),
        ScriptErrorCode::InvalidArgument,
    );
    assert_error_code(
        <i32 as HandleValue>::read_struct_field(7, "bad\0path", "Field"),
        ScriptErrorCode::InvalidUtf8,
    );
    assert_error_code(
        <i32 as HandleValue>::read_struct_field(7, "Struct", "Field"),
        ScriptErrorCode::BindingsUnavailable,
    );
    assert_error_code(
        <i64 as HandleValue>::write_property(7, "Health", &1),
        ScriptErrorCode::BindingsUnavailable,
    );
}

#[test]
fn legacy_compat_modules_and_deprecated_wrappers_are_removed() {
    fn declares_fn(source: &str, name: &str) -> bool {
        source.contains(&format!("fn {name}(")) || source.contains(&format!("fn {name}<"))
    }

    let convert_source = include_str!("../src/script/convert.rs");
    assert!(!convert_source.contains("mod legacy"));
    assert!(!convert_source.contains("#[deprecated"));
    for name in [
        "read_number",
        "write_number",
        "read_bits",
        "write_bits",
        "read_object",
        "write_object",
        "read_string",
        "write_string",
    ] {
        assert!(!declares_fn(convert_source, name), "convert.rs still declares {name}");
    }

    let access_source = include_str!("../src/script/access.rs");
    assert!(!access_source.contains("mod legacy"));
    assert!(!access_source.contains("#[deprecated"));
    for name in [
        "write_property_or_warn",
        "container_length",
        "resize_array",
        "clear_container",
        "is_optional_set",
        "clear_optional",
        "get_element_number",
        "get_element_bits",
        "set_element_bits",
        "set_element_number",
        "get_element_string",
        "set_element_string",
        "get_element_object",
        "set_element_object",
        "add_map_value",
        "add_map_container",
        "add_set_value",
    ] {
        assert!(!declares_fn(access_source, name), "access.rs still declares {name}");
    }
    for name in [
        "try_replace_property_value",
        "try_container_length",
        "checked_container_state",
        "try_get_element_bits",
        "try_get_element_number",
        "try_set_element_bits",
        "try_set_element_number",
        "try_get_element_string",
        "try_set_element_string",
        "try_get_element_object",
        "try_set_element_object",
        "try_resize_array",
        "try_clear_container",
        "try_is_optional_set",
        "try_clear_optional",
        "try_add_map_value",
        "try_add_map_container",
        "try_add_set_value",
    ] {
        assert!(declares_fn(access_source, name), "access.rs is missing {name}");
    }

    let script_source = include_str!("../src/script.rs");
    assert!(!script_source.contains("pub mod array"));
    assert!(
        !std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/src/script/array.rs")).exists()
    );
}

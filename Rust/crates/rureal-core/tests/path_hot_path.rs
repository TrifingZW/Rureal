//! `path-hot-path` 迁移审计：按名构造路径只允许位于显式动态边界与句柄内部存储。

use rureal_core::script::dynamic;

fn production_source(source: &str) -> &str {
    source.split_once("#[cfg(test)]").map_or(source, |(production, _)| production)
}

fn contains_path_constructor(source: &str) -> bool {
    let mut rest = source;
    while let Some(index) = rest.find("Path") {
        let before = rest[..index].chars().next_back();
        let after = rest[index + "Path".len()..].trim_start();
        let constructed = after.starts_with("::new") || after.starts_with(":: new");
        if constructed
            && !before.is_some_and(|character| character.is_alphanumeric() || character == '_')
        {
            return true;
        }
        rest = &rest[index + "Path".len()..];
    }
    false
}

#[test]
fn production_property_wrappers_do_not_construct_named_paths() {
    for (label, source) in [
        ("script/asset_path.rs", include_str!("../src/script/asset_path.rs")),
        ("script/gameplay_tag.rs", include_str!("../src/script/gameplay_tag.rs")),
        (
            "script/gameplay_tag_container.rs",
            include_str!("../src/script/gameplay_tag_container.rs"),
        ),
        ("script/guid.rs", include_str!("../src/script/guid.rs")),
        ("script/input_event.rs", include_str!("../src/script/input_event.rs")),
        ("script/instanced_struct.rs", include_str!("../src/script/instanced_struct.rs")),
        ("script/int_vector.rs", include_str!("../src/script/int_vector.rs")),
        ("script/key.rs", include_str!("../src/script/key.rs")),
        ("script/matrix.rs", include_str!("../src/script/matrix.rs")),
        ("script/primary_asset.rs", include_str!("../src/script/primary_asset.rs")),
        ("script/random_stream.rs", include_str!("../src/script/random_stream.rs")),
        ("script/soft_object_path.rs", include_str!("../src/script/soft_object_path.rs")),
        ("script/vector4.rs", include_str!("../src/script/vector4.rs")),
        ("script/types.rs", include_str!("../src/script/types.rs")),
        ("script/property.rs", include_str!("../src/script/property.rs")),
        ("engine/hit_result.rs", include_str!("../../rureal-engine/src/hit_result.rs")),
        ("engine/input.rs", include_str!("../../rureal-engine/src/input.rs")),
        ("engine/plane.rs", include_str!("../../rureal-engine/src/plane.rs")),
        ("engine/transform.rs", include_str!("../../rureal-engine/src/transform.rs")),
    ] {
        let production = production_source(source);
        assert!(
            !contains_path_constructor(production),
            "{label} constructs a named Path outside the dynamic boundary"
        );
    }
}

#[test]
fn named_path_construction_is_confined_to_dynamic_and_typed_handle_storage() {
    let dynamic_source = include_str!("../src/script/dynamic.rs");
    assert!(contains_path_constructor(dynamic_source));
    assert!(!dynamic_source.contains("#[cfg(test)]"));

    let handle_production = production_source(include_str!("../src/script/handle.rs"));
    assert_eq!(
        handle_production.matches("Path::new(property.as_ref())").count(),
        1,
        "typed handle internal path storage should be the only handle construction"
    );
}

#[test]
fn dynamic_boundary_keeps_default_reads_and_failed_writes_without_bindings() {
    assert_eq!(dynamic::read_property::<i32>(7, "Value"), 0);
    assert!(!dynamic::try_write_property::<i32>(7, "Value", &1));
    assert_eq!(dynamic::read_field::<i32>(7, "Struct", "Field"), 0);
    assert!(!dynamic::try_write_field::<i32>(7, "Struct", "Field", &1));
    assert_eq!(dynamic::try_is_optional_set(7, "Optional"), None);
    assert!(!dynamic::try_clear_optional(7, "Optional"));
    assert_eq!(dynamic::try_is_optional_set(7, "bad\0name"), None);
    assert!(!dynamic::try_clear_optional(7, "bad\0name"));
    let dynamic_path =
        dynamic::with_field_path("Struct", "Field", |path| format!("{:?}", path.name()));
    assert!(dynamic_path.contains("Struct"));
}

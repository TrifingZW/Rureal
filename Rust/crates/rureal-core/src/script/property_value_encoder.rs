//! Whole-property wire encoding for `ReplacePathValue`.

use std::ffi::CString;
use std::ptr;

use rureal_sys as sys;

use super::{
    OwnedScriptValue, RurealValue, ToOwnedScriptValue, is_complex_kind, is_integer_kind,
    is_object_kind,
};

const MAX_DEPTH: u8 = 32;
const MAX_NODES: usize = i32::MAX as usize;

fn is_text_leaf(kind: u32) -> bool {
    matches!(
        kind,
        sys::SCRIPT_TYPE_STRING
            | sys::SCRIPT_TYPE_UTF8_STRING
            | sys::SCRIPT_TYPE_NAME
            | sys::SCRIPT_TYPE_TEXT
    )
}

fn is_scalar_leaf(kind: u32) -> bool {
    is_integer_kind(kind)
        || is_object_kind(kind)
        || matches!(kind, sys::SCRIPT_TYPE_FLOAT | sys::SCRIPT_TYPE_DOUBLE)
}

fn is_weak_or_lazy_object_kind(kind: u32) -> bool {
    matches!(kind, sys::SCRIPT_TYPE_WEAK_OBJECT | sys::SCRIPT_TYPE_LAZY_OBJECT)
}

struct PropertyValueNode {
    value: OwnedScriptValue,
    field: Option<CString>,
    child_count: i32,
    subtree_size: i32,
}

/// Emits a single property value in preorder for the host's whole-value write.
#[doc(hidden)]
pub struct PropertyValueEncoder {
    nodes: Vec<PropertyValueNode>,
    parent: Option<usize>,
    field: Option<CString>,
    depth: u8,
    failed: bool,
}

impl PropertyValueEncoder {
    pub(in crate::script) fn new() -> Self {
        Self {
            nodes: Vec::new(),
            parent: None,
            field: None,
            depth: 0,
            failed: false,
        }
    }

    /// Emits one scalar. Text kinds require a valid owned UTF-8 C string, including for empty text.
    pub fn leaf(&mut self, value: OwnedScriptValue) -> bool {
        let valid = match value.string.as_ref() {
            Some(text) => is_text_leaf(value.kind) && text.to_str().is_ok(),
            None => is_scalar_leaf(value.kind) || is_weak_or_lazy_object_kind(value.kind),
        };
        if !valid {
            return self.reject();
        }
        self.emit(value, |_| true)
    }

    /// Emits a Struct, Map, Set, Array, or Optional node, followed by its children.
    /// Return `false` from the closure to reject the entire value.
    pub fn node(&mut self, kind: u32, children: impl FnOnce(&mut Self) -> bool) -> bool {
        if !is_complex_kind(kind) && kind != sys::SCRIPT_TYPE_OPTIONAL {
            return self.reject();
        }
        self.emit(OwnedScriptValue::number(kind, 0.0), children)
    }

    /// Emits exactly one named child of the current Struct. Use the reflected field name.
    pub fn field(&mut self, name: &str, encode: impl FnOnce(&mut Self) -> bool) -> bool {
        let Some(parent) = self.parent else {
            return self.reject();
        };
        if self.failed
            || self.nodes[parent].value.kind != sys::SCRIPT_TYPE_STRUCT
            || self.field.is_some()
            || name.is_empty()
        {
            return self.reject();
        }
        let Ok(name) = CString::new(name) else {
            return self.reject();
        };
        let before = self.nodes[parent].child_count;
        self.field = Some(name);
        let encoded = encode(self);
        let pending = self.field.take();
        if !encoded
            || self.failed
            || pending.is_some()
            || self.nodes[parent].child_count != before + 1
        {
            return self.reject();
        }
        true
    }

    /// Emits exactly one value of `T::KIND` using its whole-property encoder.
    pub fn value<T: RurealValue>(&mut self, value: &T) -> bool {
        self.encode_value(value, |_| false)
    }

    // Preserve older downstream Map/Set leaves. Never ask for a legacy payload
    // for unsupported kinds or branch nodes (Option's legacy form can flatten Some).
    // Weak/Lazy also require an explicit whole-value encoder.
    pub(super) fn value_or_leaf<T: RurealValue + ToOwnedScriptValue>(&mut self, value: &T) -> bool {
        self.encode_value(value, |encoder| {
            if !is_scalar_leaf(T::KIND) && !is_text_leaf(T::KIND) {
                return false;
            }
            let owned = value.to_owned_script_value();
            owned.kind == T::KIND && encoder.leaf(owned)
        })
    }

    fn encode_value<T: RurealValue>(
        &mut self,
        value: &T,
        fallback: impl FnOnce(&mut Self) -> bool,
    ) -> bool {
        if self.failed {
            return false;
        }
        let start = self.nodes.len();
        let encoded = value.encode_property_value(self)
            || (!self.failed && self.nodes.len() == start && fallback(self));
        if !encoded || self.failed || !self.is_one_value(start, T::KIND) {
            return self.reject();
        }
        true
    }

    /// The wire pointers borrow from the encoder, which must outlive the host call.
    pub(in crate::script) fn nodes(&self, kind: u32) -> Option<Vec<sys::RsPropertyValueNode>> {
        if self.failed || !self.is_one_value(0, kind) {
            return None;
        }
        Some(
            self.nodes
                .iter()
                .map(|node| sys::RsPropertyValueNode {
                    // Weak/Lazy are object payloads only on the whole-property path.
                    value: if is_weak_or_lazy_object_kind(node.value.kind) {
                        sys::RsScriptValue::object_with_kind(node.value.kind, node.value.object)
                    } else {
                        node.value.as_value()
                    },
                    field: node.field.as_ref().map_or(ptr::null(), |name| name.as_ptr()),
                    child_count: node.child_count,
                    subtree_size: node.subtree_size,
                })
                .collect(),
        )
    }

    fn is_one_value(&self, start: usize, kind: u32) -> bool {
        self.nodes.get(start).is_some_and(|node| {
            node.value.kind == kind && node.subtree_size as usize == self.nodes.len() - start
        })
    }

    fn reject(&mut self) -> bool {
        self.failed = true;
        false
    }

    fn emit(&mut self, value: OwnedScriptValue, children: impl FnOnce(&mut Self) -> bool) -> bool {
        let index = self.nodes.len();
        let parent = self.parent;
        if self.failed
            || self.depth >= MAX_DEPTH
            || index >= MAX_NODES
            || (parent.is_none() && index != 0)
            || (self.field.is_some()
                != parent.is_some_and(|p| self.nodes[p].value.kind == sys::SCRIPT_TYPE_STRUCT))
        {
            return self.reject();
        }

        let kind = value.kind;
        self.nodes.push(PropertyValueNode {
            value,
            field: self.field.take(),
            child_count: 0,
            subtree_size: 1,
        });
        self.parent = Some(index);
        self.depth += 1;
        let encoded = children(self);
        self.depth -= 1;
        self.parent = parent;

        let node = &mut self.nodes[index];
        let valid_count = match kind {
            sys::SCRIPT_TYPE_MAP => node.child_count % 2 == 0,
            sys::SCRIPT_TYPE_OPTIONAL => node.child_count <= 1,
            _ => true,
        };
        if !encoded || self.failed || !valid_count {
            return self.reject();
        }
        // Both the subtree size and each direct child count are bounded by MAX_NODES.
        self.nodes[index].subtree_size = (self.nodes.len() - index) as i32;
        if let Some(parent) = parent {
            self.nodes[parent].child_count += 1;
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use std::ffi::CStr;

    use super::*;
    use crate::script::value::Path;
    use crate::{
        FFieldPath, FKey, FKeyEvent, FMatrix44f, FName, FSoftObjectPath, FText, FTopLevelAssetPath,
        FUtf8String, FVector4, LazyObjectPtr, RsArray, RsMap, RsSet, SoftClassPtr, SoftObjectPtr,
        SubclassOf, WeakObjectPtr,
    };

    fn encode<T: RurealValue>(value: &T) -> PropertyValueEncoder {
        let mut encoder = PropertyValueEncoder::new();
        assert!(encoder.value(value));
        encoder
    }

    struct ExampleStruct {
        items: RsMap<FName, Option<RsArray<u64>>>,
        label: String,
    }

    impl RurealValue for ExampleStruct {
        const KIND: u32 = sys::SCRIPT_TYPE_STRUCT;

        fn read_property(_: u64, _: &Path) -> Self {
            unreachable!()
        }

        fn write_property(&self, _: u64, _: &Path) {
            unreachable!()
        }

        fn encode_property_value(&self, encoder: &mut PropertyValueEncoder) -> bool {
            encoder.node(Self::KIND, |encoder| {
                encoder.field("Items", |encoder| encoder.value(&self.items))
                    && encoder.field("Label", |encoder| encoder.value(&self.label))
            })
        }
    }

    #[test]
    fn nested_values_encode_in_preorder_with_owned_field_and_leaf_strings() {
        let mut array = RsArray::new();
        array.push(u64::MAX);
        let mut items = RsMap::new();
        items.insert(FName::new("键"), Some(array));
        let mut encoder = PropertyValueEncoder::new();
        assert!(encoder.value(&ExampleStruct {
            items,
            label: String::from("🦀")
        }));
        let nodes = encoder.nodes(ExampleStruct::KIND).unwrap();
        let shape: Vec<_> =
            nodes.iter().map(|n| (n.value.kind, n.child_count, n.subtree_size)).collect();
        assert_eq!(
            shape,
            [
                (sys::SCRIPT_TYPE_STRUCT, 2, 7),
                (sys::SCRIPT_TYPE_MAP, 2, 5),
                (sys::SCRIPT_TYPE_NAME, 0, 1),
                (sys::SCRIPT_TYPE_OPTIONAL, 1, 3),
                (sys::SCRIPT_TYPE_ARRAY, 1, 2),
                (sys::SCRIPT_TYPE_UINT64, 0, 1),
                (sys::SCRIPT_TYPE_STRING, 0, 1),
            ]
        );
        for i in [0, 2, 3, 4, 5] {
            assert!(nodes[i].field.is_null());
        }
        assert_eq!(nodes[5].value.bits, u64::MAX);
        for (raw, expected) in [
            (nodes[1].field, "Items"),
            (nodes[2].value.string, "键"),
            (nodes[6].field, "Label"),
            (nodes[6].value.string, "🦀"),
        ] {
            assert!(!raw.is_null());
            // SAFETY: The encoder still owns the NUL-terminated buffers.
            assert_eq!(unsafe { CStr::from_ptr(raw) }.to_str().unwrap(), expected);
        }
    }

    #[test]
    fn core_leaves_keep_exact_kinds_and_text_identity() {
        let text = FText::localizable("菜单", "Play", "Play 🦀");
        let optional = encode(&Some(text.clone()));
        let nodes = optional.nodes(sys::SCRIPT_TYPE_OPTIONAL).unwrap();
        assert_eq!(nodes[0].child_count, 1);
        assert_eq!(nodes[1].value.kind, sys::SCRIPT_TYPE_TEXT);
        let payload = nodes[1].value.string;
        assert!(!payload.is_null());
        // SAFETY: The encoder keeps the text payload alive for the duration of the read.
        let wire = unsafe { CStr::from_ptr(payload) }.to_str().unwrap();
        assert_eq!(FText::try_from_wire(wire), Some(text));

        let class = encode(&SubclassOf::<()>::from_id(u64::MAX));
        let nodes = class.nodes(sys::SCRIPT_TYPE_CLASS).unwrap();
        assert_eq!(nodes[0].value.object, u64::MAX);

        let mut names = RsArray::new();
        names.push(FName::new("键"));
        let array = encode(&names);
        let nodes = array.nodes(sys::SCRIPT_TYPE_ARRAY).unwrap();
        assert_eq!(nodes[1].value.kind, sys::SCRIPT_TYPE_NAME);

        let mut utf8 = PropertyValueEncoder::new();
        assert!(!utf8.value(&FUtf8String::new("bad\0utf8")));
        let mut name = PropertyValueEncoder::new();
        assert!(!name.value(&FName::new("bad\0name")));
        let mut text = PropertyValueEncoder::new();
        assert!(!text.value(&Some(FText::localizable("ns", "bad\0key", "source"))));
        let mut invalid_utf8 = PropertyValueEncoder::new();
        assert!(
            !invalid_utf8.leaf(OwnedScriptValue::text(
                sys::SCRIPT_TYPE_STRING,
                CString::new(vec![0xff]).ok(),
            ))
        );
    }

    #[test]
    fn weak_and_lazy_nodes_keep_exact_kinds_and_raw_object_ids() {
        fn check<T: RurealValue>(value: T, kind: u32, id: u64) {
            let optional = encode(&Some(value));
            let nodes = optional.nodes(sys::SCRIPT_TYPE_OPTIONAL).unwrap();
            assert_eq!(nodes.len(), 2);
            assert_eq!(nodes[0].child_count, 1);
            let node = &nodes[1];
            assert_eq!(node.value.kind, kind);
            assert_eq!(node.value.object, id);
            assert_eq!(node.value.bits, 0);
            assert!(node.value.string.is_null());
            assert_eq!(node.child_count, 0);
            assert_eq!(node.subtree_size, 1);
            assert!(node.field.is_null());
        }

        for id in [0, 0xfedc_ba98_7654_3211] {
            check(WeakObjectPtr::<()>::from_id(id), sys::SCRIPT_TYPE_WEAK_OBJECT, id);
            check(LazyObjectPtr::<()>::from_id(id), sys::SCRIPT_TYPE_LAZY_OBJECT, id);
        }
    }

    #[test]
    fn weak_and_lazy_nodes_require_explicit_encoding() {
        struct LegacyRef<const KIND: u32>;

        impl<const KIND: u32> RurealValue for LegacyRef<KIND> {
            const KIND: u32 = KIND;

            fn read_property(_: u64, _: &Path) -> Self {
                unreachable!()
            }
            fn write_property(&self, _: u64, _: &Path) {
                unreachable!()
            }
        }

        impl<const KIND: u32> ToOwnedScriptValue for LegacyRef<KIND> {
            fn to_owned_script_value(&self) -> OwnedScriptValue {
                unreachable!("Weak/Lazy must not use the legacy fallback")
            }
        }

        assert!(
            !PropertyValueEncoder::new()
                .value_or_leaf(&LegacyRef::<{ sys::SCRIPT_TYPE_WEAK_OBJECT }>)
        );
        assert!(
            !PropertyValueEncoder::new()
                .value_or_leaf(&LegacyRef::<{ sys::SCRIPT_TYPE_LAZY_OBJECT }>)
        );
    }

    #[test]
    fn handwritten_structs_use_reflected_names_and_scalar_widths() {
        let value = encode(&FVector4::new(1.0, 2.0, 3.0, 4.0));
        let nodes = value.nodes(sys::SCRIPT_TYPE_STRUCT).unwrap();
        assert_eq!(nodes[0].child_count, 4);
        for (i, (node, name)) in nodes[1..].iter().zip([c"X", c"Y", c"Z", c"W"]).enumerate() {
            assert_eq!(node.value.kind, sys::SCRIPT_TYPE_DOUBLE);
            assert_eq!(node.value.number, (i + 1) as f64);
            assert!(!node.field.is_null());
            // SAFETY: The field name is NUL-terminated and owned by the encoder.
            assert_eq!(unsafe { CStr::from_ptr(node.field) }, name);
        }

        let matrix = encode(&FMatrix44f::IDENTITY);
        let nodes = matrix.nodes(sys::SCRIPT_TYPE_STRUCT).unwrap();
        assert_eq!(nodes[0].subtree_size, 21);
        assert_eq!(nodes[1].child_count, 4);
        assert!(!nodes[1].field.is_null());
        // SAFETY: The field name is NUL-terminated and owned by the encoder.
        assert_eq!(unsafe { CStr::from_ptr(nodes[1].field) }, c"XPlane");
        assert_eq!(nodes[2].value.kind, sys::SCRIPT_TYPE_FLOAT);
        assert_eq!(nodes[2].value.number, 1.0);

        let path = encode(&FSoftObjectPath::from_asset_path(
            FTopLevelAssetPath::new("/Game/Test", "Test"),
            "Child",
        ));
        let nodes = path.nodes(sys::SCRIPT_TYPE_STRUCT).unwrap();
        assert_eq!(nodes[1].subtree_size, 3);
        assert_eq!(nodes[4].value.kind, sys::SCRIPT_TYPE_UTF8_STRING);
    }

    #[test]
    fn legacy_leaf_fallback_requires_exact_kind_and_valid_payload() {
        struct LegacyName(OwnedScriptValue);
        impl RurealValue for LegacyName {
            const KIND: u32 = sys::SCRIPT_TYPE_NAME;

            fn read_property(_: u64, _: &Path) -> Self {
                unreachable!()
            }
            fn write_property(&self, _: u64, _: &Path) {
                unreachable!()
            }
        }
        impl ToOwnedScriptValue for LegacyName {
            fn to_owned_script_value(&self) -> OwnedScriptValue {
                OwnedScriptValue::text(self.0.kind, self.0.string.clone())
            }
        }

        let mut valid = PropertyValueEncoder::new();
        let name = LegacyName(FName::new("键").to_owned_script_value());
        assert!(valid.value_or_leaf(&name));
        assert!(valid.nodes(LegacyName::KIND).is_some());

        for payload in [
            FName::new("bad\0name").to_owned_script_value(),
            "not a Name".to_owned_script_value(),
            OwnedScriptValue::default(),
        ] {
            let mut invalid = PropertyValueEncoder::new();
            assert!(!invalid.value_or_leaf(&LegacyName(payload)));
            assert!(invalid.nodes(LegacyName::KIND).is_none());
        }
    }

    #[test]
    fn unsupported_kinds_cannot_use_legacy_owned_payloads() {
        fn rejects<T: RurealValue + ToOwnedScriptValue>(value: T) {
            let mut encoder = PropertyValueEncoder::new();
            assert!(!encoder.value_or_leaf(&value));
            assert!(encoder.nodes(T::KIND).is_none());
        }
        rejects(SoftObjectPtr::<()>::new("/Game/Test.Test"));
        rejects(SoftClassPtr::<()>::new("/Game/Test.Test_C"));
        rejects(FFieldPath::new("Test.Field"));

        let mut key = PropertyValueEncoder::new();
        assert!(!key.value(&FKey::default()));
        let mut event = PropertyValueEncoder::new();
        assert!(!event.value(&FKeyEvent::default()));
    }

    #[test]
    fn unset_optional_is_empty_and_set_elements_keep_exact_bits() {
        let mut unset = PropertyValueEncoder::new();
        assert!(unset.value(&None::<i64>));
        let nodes = unset.nodes(sys::SCRIPT_TYPE_OPTIONAL).unwrap();
        assert_eq!(nodes.len(), 1);
        assert_eq!(nodes[0].child_count, 0);
        assert_eq!(nodes[0].subtree_size, 1);
        assert!(nodes[0].field.is_null());

        let mut set = RsSet::new();
        set.insert(i64::MIN);
        set.insert(-1_i64);
        let mut encoder = PropertyValueEncoder::new();
        assert!(encoder.value(&set));
        let nodes = encoder.nodes(sys::SCRIPT_TYPE_SET).unwrap();
        assert_eq!(nodes[0].child_count, 2);
        assert_eq!(nodes[0].subtree_size, 3);
        let mut bits: Vec<_> = nodes[1..]
            .iter()
            .map(|n| {
                assert!(n.field.is_null());
                assert_eq!(n.value.kind, sys::SCRIPT_TYPE_INT64);
                n.value.bits
            })
            .collect();
        bits.sort_unstable();
        assert_eq!(bits, [i64::MIN as u64, u64::MAX]);
    }

    #[test]
    fn depth_limit_includes_root_and_leaf() {
        fn emit_levels(encoder: &mut PropertyValueEncoder, levels: u8) -> bool {
            if levels == 1 {
                encoder.value(&false)
            } else {
                encoder.node(sys::SCRIPT_TYPE_ARRAY, |encoder| emit_levels(encoder, levels - 1))
            }
        }
        let mut deepest = PropertyValueEncoder::new();
        assert!(emit_levels(&mut deepest, 32));
        assert_eq!(deepest.nodes(sys::SCRIPT_TYPE_ARRAY).unwrap().len(), 32);

        let mut too_deep = PropertyValueEncoder::new();
        assert!(!emit_levels(&mut too_deep, 33));
        assert!(too_deep.nodes(sys::SCRIPT_TYPE_ARRAY).is_none());
    }

    #[test]
    fn rejects_nuls_and_invalid_child_layouts() {
        let mut text = PropertyValueEncoder::new();
        assert!(!text.value(&String::from("bad\0text")));
        assert!(text.nodes(sys::SCRIPT_TYPE_STRING).is_none());

        // A failed field cannot be ignored to submit a sparse Struct instead.
        for name in ["bad\0name", ""] {
            let mut field = PropertyValueEncoder::new();
            assert!(!field.node(sys::SCRIPT_TYPE_STRUCT, |encoder| {
                assert!(!encoder.field(name, |encoder| encoder.value(&true)));
                true
            }));
            assert!(field.nodes(sys::SCRIPT_TYPE_STRUCT).is_none());
        }

        let mut missing_field = PropertyValueEncoder::new();
        assert!(!missing_field.node(sys::SCRIPT_TYPE_STRUCT, |encoder| encoder.value(&true)));
        let mut empty_field = PropertyValueEncoder::new();
        assert!(
            !empty_field.node(sys::SCRIPT_TYPE_STRUCT, |encoder| encoder.field("Field", |_| true))
        );
        let mut odd_map = PropertyValueEncoder::new();
        assert!(!odd_map.node(sys::SCRIPT_TYPE_MAP, |encoder| encoder.value(&true)));
        let mut two_optional_children = PropertyValueEncoder::new();
        assert!(!two_optional_children.node(sys::SCRIPT_TYPE_OPTIONAL, |encoder| {
            encoder.value(&true) && encoder.value(&false)
        }));
    }

    #[test]
    fn complex_placeholders_and_void_are_not_leaves() {
        struct NoEncoder;

        impl RurealValue for NoEncoder {
            const KIND: u32 = sys::SCRIPT_TYPE_STRUCT;

            fn read_property(_: u64, _: &Path) -> Self {
                unreachable!()
            }
            fn write_property(&self, _: u64, _: &Path) {
                unreachable!()
            }
        }

        impl ToOwnedScriptValue for NoEncoder {
            fn to_owned_script_value(&self) -> OwnedScriptValue {
                unreachable!()
            }
        }

        let mut encoder = PropertyValueEncoder::new();
        assert!(!encoder.value_or_leaf(&NoEncoder));
        assert!(encoder.nodes(NoEncoder::KIND).is_none());
        assert!(!NoEncoder.try_write_property(0, &Path::new("Property")));

        let mut encoder = PropertyValueEncoder::new();
        assert!(!encoder.leaf(OwnedScriptValue::default()));
    }

    #[test]
    fn success_without_a_node_of_the_expected_kind_is_rejected() {
        struct WrongValue(bool);

        impl RurealValue for WrongValue {
            const KIND: u32 = sys::SCRIPT_TYPE_UINT64;

            fn read_property(_: u64, _: &Path) -> Self {
                unreachable!()
            }
            fn write_property(&self, _: u64, _: &Path) {
                unreachable!()
            }
            fn encode_property_value(&self, encoder: &mut PropertyValueEncoder) -> bool {
                !self.0 || encoder.value(&true)
            }
        }

        for emit_wrong_kind in [false, true] {
            let mut encoder = PropertyValueEncoder::new();
            assert!(!encoder.value(&WrongValue(emit_wrong_kind)));
            assert!(encoder.nodes(WrongValue::KIND).is_none());
        }
    }
}

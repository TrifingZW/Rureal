//! Shared reflection type classes. Layout, ownership and codecs remain consumer-specific.

struct TypeRule {
    kind: TypeKind,
    tag: u32,
    constant: &'static str,
    reflection: &'static str,
    aliases: &'static str,
    traits: u16,
}

include!(concat!(env!("OUT_DIR"), "/type_capabilities.rs"));
include!(concat!(env!("OUT_DIR"), "/script_types.rs"));

impl TypeKind {
    pub fn from_reflection_name(name: &str) -> Option<Self> {
        ROWS.iter().find(|row| !name.is_empty() && row.reflection == name).map(|row| row.kind)
    }

    pub fn from_rust_name(name: &str) -> Option<Self> {
        ROWS.iter()
            .find(|row| !name.is_empty() && row.aliases.split('|').any(|alias| alias == name))
            .map(|row| row.kind)
    }

    pub fn from_wire_tag(tag: u32) -> Option<Self> {
        ROWS.iter().find(|row| row.tag == tag).map(|row| row.kind)
    }

    pub fn wire_constant(self) -> &'static str {
        self.row().constant
    }

    pub fn reflection_name(self) -> &'static str {
        self.row().reflection
    }

    pub fn has_generated_element_tag(self) -> bool {
        self.has_capability(TYPE_CAPABILITY_GENERATED_ELEMENT_TAG)
    }

    pub fn needs_type_tree(self) -> bool {
        self.has_capability(TYPE_CAPABILITY_TYPE_TREE)
    }

    pub fn is_script_call_slot(self) -> bool {
        self.has_capability(TYPE_CAPABILITY_SCRIPT_CALL)
    }

    pub fn is_flat_signature_slot(self) -> bool {
        self.has_capability(TYPE_CAPABILITY_FLAT_SIGNATURE)
    }

    pub fn is_optional_payload(self) -> bool {
        self.has_capability(TYPE_CAPABILITY_OPTIONAL_PAYLOAD)
    }

    /// Whether the whole-property protocol can represent this semantic class.
    pub fn supports_property_replacement(self) -> bool {
        self.has_capability(TYPE_CAPABILITY_PROPERTY_REPLACEMENT)
    }

    /// Whether this class can be a Map key or Set element during replacement.
    /// The concrete UE property must still provide compatible equality and hashing.
    pub fn supports_property_replacement_hash(self) -> bool {
        self.has_capability(TYPE_CAPABILITY_PROPERTY_REPLACEMENT_HASH)
    }

    /// Whether the owned forward frame can detach this class as a top-level scalar leaf.
    pub fn is_detachable_frame_leaf(self) -> bool {
        self.has_capability(TYPE_CAPABILITY_DETACHABLE_FRAME_LEAF)
    }

    /// Whether a top-level owned forward frame slot may hold this struct.
    /// The host must still verify that the reflected struct is present.
    pub fn is_forward_frame_struct(self) -> bool {
        self.has_capability(TYPE_CAPABILITY_FORWARD_FRAME_STRUCT)
    }

    /// Whether a top-level owned forward frame slot may hold this object/class/interface
    /// reference. Containers and nested slots never admit references.
    pub fn is_forward_frame_reference(self) -> bool {
        self.has_capability(TYPE_CAPABILITY_FORWARD_FRAME_REFERENCE)
    }

    /// Whether a top-level owned forward frame slot may hold this enum.
    /// The host must still verify the integer underlying storage.
    pub fn is_forward_frame_enum(self) -> bool {
        self.has_capability(TYPE_CAPABILITY_FORWARD_FRAME_ENUM)
    }

    /// Whether this class names a container that the owned forward frame supports.
    pub fn is_forward_frame_container(self) -> bool {
        self.has_capability(TYPE_CAPABILITY_FORWARD_FRAME_CONTAINER)
    }

    /// Whether a generated forward container codec can marshal this class as a leaf.
    /// This is narrower than [`Self::is_detachable_frame_leaf`]; for example uint32
    /// has a top-level slot codec but no generated container element codec.
    pub fn is_forward_frame_container_element(self) -> bool {
        self.has_capability(TYPE_CAPABILITY_FORWARD_FRAME_CONTAINER_ELEMENT)
    }

    pub fn is_map_key(self) -> bool {
        // Other keys may require UE to resolve a property and check its hash support.
        self != Self::Optional
    }

    fn row(self) -> &'static TypeRule {
        ROWS.iter().find(|row| row.kind == self).expect("generated type rule")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replacement_permissions_distinguish_values_from_hash_positions() {
        for kind in
            [TypeKind::Text, TypeKind::Interface, TypeKind::Array, TypeKind::Map, TypeKind::Set]
        {
            assert!(kind.supports_property_replacement(), "{kind:?}");
            assert!(!kind.supports_property_replacement_hash(), "{kind:?}");
        }
        for kind in
            [TypeKind::SoftClass, TypeKind::SoftObject, TypeKind::FieldPath, TypeKind::Delegate]
        {
            assert!(!kind.supports_property_replacement(), "{kind:?}");
            assert!(!kind.supports_property_replacement_hash(), "{kind:?}");
        }
        for kind in [TypeKind::Name, TypeKind::UInt64, TypeKind::Optional, TypeKind::WeakObject] {
            assert!(kind.supports_property_replacement(), "{kind:?}");
            assert!(kind.supports_property_replacement_hash(), "{kind:?}");
        }
    }

    #[test]
    fn detachable_scalar_leaves_are_distinct_from_reverse_call_and_element_tags() {
        for kind in [TypeKind::String, TypeKind::Bool, TypeKind::UInt64, TypeKind::UInt32] {
            assert!(kind.is_detachable_frame_leaf(), "{kind:?}");
        }
        for kind in [TypeKind::Object, TypeKind::Class, TypeKind::Interface, TypeKind::Enum] {
            assert!(!kind.is_detachable_frame_leaf(), "{kind:?}");
            assert!(kind.is_script_call_slot(), "{kind:?}");
            assert!(kind.has_generated_element_tag(), "{kind:?}");
        }
    }

    #[test]
    fn forward_frame_slot_traits_are_one_shared_rule() {
        for kind in [
            TypeKind::Int8,
            TypeKind::Int16,
            TypeKind::Int32,
            TypeKind::Int64,
            TypeKind::UInt8,
            TypeKind::UInt16,
            TypeKind::UInt64,
            TypeKind::Float,
            TypeKind::Double,
            TypeKind::Bool,
            TypeKind::String,
            TypeKind::Name,
            TypeKind::Utf8String,
        ] {
            assert!(kind.is_detachable_frame_leaf(), "{kind:?}");
            assert!(kind.is_forward_frame_container_element(), "{kind:?}");
        }
        // A top-level uint32 slot exists, but no generated container element codec does.
        assert!(TypeKind::UInt32.is_detachable_frame_leaf());
        assert!(!TypeKind::UInt32.is_forward_frame_container_element());

        for kind in [TypeKind::Object, TypeKind::Class, TypeKind::Interface] {
            assert!(kind.is_forward_frame_reference(), "{kind:?}");
            assert!(!kind.is_detachable_frame_leaf(), "{kind:?}");
            assert!(!kind.is_forward_frame_container_element(), "{kind:?}");
        }
        assert!(TypeKind::Struct.is_forward_frame_struct());
        assert!(TypeKind::Enum.is_forward_frame_enum());
        for kind in [TypeKind::Array, TypeKind::Map, TypeKind::Set] {
            assert!(kind.is_forward_frame_container(), "{kind:?}");
            assert!(!kind.is_detachable_frame_leaf(), "{kind:?}");
            assert!(!kind.is_forward_frame_container_element(), "{kind:?}");
        }
        // Optional, text, soft/lazy/weak references, delegates and field paths have no
        // owned forward frame admission bit at all.
        for kind in [
            TypeKind::Optional,
            TypeKind::Text,
            TypeKind::SoftObject,
            TypeKind::SoftClass,
            TypeKind::WeakObject,
            TypeKind::LazyObject,
            TypeKind::FieldPath,
            TypeKind::Delegate,
            TypeKind::DelegateSingle,
        ] {
            assert!(
                !kind.is_detachable_frame_leaf()
                    && !kind.is_forward_frame_struct()
                    && !kind.is_forward_frame_reference()
                    && !kind.is_forward_frame_enum()
                    && !kind.is_forward_frame_container()
                    && !kind.is_forward_frame_container_element(),
                "{kind:?}"
            );
        }
    }

    #[test]
    fn a_type_is_classified_the_same_across_spellings() {
        assert_eq!(TypeKind::from_reflection_name("uint32"), TypeKind::from_rust_name("u32"));
        assert_eq!(TypeKind::from_wire_tag(wire_tags::SCRIPT_TYPE_UINT32), Some(TypeKind::UInt32));
        assert!(!TypeKind::Optional.is_map_key());
    }
}

// Shared by the UHT exporter, Rust type rules and UE reflection code.
// Kind, Rust constant, wire tag, reflection spelling, Rust aliases, traits.
// Traits: bit 1 is reserved; 2 = type tree, 4 = script call slot,
// 8 = flat interface/delegate slot, 16 = owned Optional call payload,
// 32 = generated element wire tag, 64 = UHT mirror filter field.
// 256 = whole-property replacement, 512 = candidate for its hash positions.
// Hash candidates still require hash support from the actual UE property.
// 1024 = top-level scalar leaf that can be detached into an owned forward frame.
// 2048 = top-level struct slot; 4096 = top-level object/class/interface reference;
// 8192 = top-level enum slot. These frame-slot bits require owning-frame depth zero.
// 16384 = container kind (Array/Map/Set) whose leaves may be detached.
// 32768 = scalar leaf with a generated owned forward container element codec.
// Frame bits do not grant a Rust container codec or reverse script-call admission.
RUREAL_SCRIPT_TYPE(Int32, SCRIPT_TYPE_INT32, 1, "int32", "i32", 34684)
RUREAL_SCRIPT_TYPE(Float, SCRIPT_TYPE_FLOAT, 2, "float", "f32", 34684)
RUREAL_SCRIPT_TYPE(Double, SCRIPT_TYPE_DOUBLE, 3, "double", "f64", 34684)
RUREAL_SCRIPT_TYPE(Bool, SCRIPT_TYPE_BOOL, 4, "bool", "bool", 34620)
RUREAL_SCRIPT_TYPE(UInt8, SCRIPT_TYPE_UINT8, 5, "uint8", "u8", 34684)
RUREAL_SCRIPT_TYPE(String, SCRIPT_TYPE_STRING, 6, "string", "String|str", 34620)
RUREAL_SCRIPT_TYPE(Name, SCRIPT_TYPE_NAME, 7, "name", "FName", 34620)
RUREAL_SCRIPT_TYPE(Object, SCRIPT_TYPE_OBJECT, 8, "object", "UObj", 4924)
RUREAL_SCRIPT_TYPE(Struct, SCRIPT_TYPE_STRUCT, 9, "struct", "", 2828)
RUREAL_SCRIPT_TYPE(Delegate, SCRIPT_TYPE_DELEGATE, 10, "delegate", "", 0)
RUREAL_SCRIPT_TYPE(Array, SCRIPT_TYPE_ARRAY, 11, "array", "RsArray", 16646)
RUREAL_SCRIPT_TYPE(Map, SCRIPT_TYPE_MAP, 12, "map", "RsMap", 16646)
RUREAL_SCRIPT_TYPE(Set, SCRIPT_TYPE_SET, 13, "set", "RsSet", 16646)
RUREAL_SCRIPT_TYPE(Interface, SCRIPT_TYPE_INTERFACE, 14, "interface", "UInterface", 4412)
RUREAL_SCRIPT_TYPE(Enum, SCRIPT_TYPE_ENUM, 15, "enum", "", 9020)
RUREAL_SCRIPT_TYPE(Class, SCRIPT_TYPE_CLASS, 16, "class", "SubclassOf", 4924)
RUREAL_SCRIPT_TYPE(Text, SCRIPT_TYPE_TEXT, 17, "text", "FText", 316)
RUREAL_SCRIPT_TYPE(SoftObject, SCRIPT_TYPE_SOFT_OBJECT, 18, "soft_object", "SoftObjectPtr", 60)
RUREAL_SCRIPT_TYPE(SoftClass, SCRIPT_TYPE_SOFT_CLASS, 19, "soft_class", "SoftClassPtr", 60)
RUREAL_SCRIPT_TYPE(Optional, SCRIPT_TYPE_OPTIONAL, 20, "optional", "Option|Optional", 774)
RUREAL_SCRIPT_TYPE(DelegateSingle, SCRIPT_TYPE_DELEGATE_SINGLE, 21, "", "", 0)
RUREAL_SCRIPT_TYPE(Int64, SCRIPT_TYPE_INT64, 22, "int64", "i64", 34684)
RUREAL_SCRIPT_TYPE(UInt64, SCRIPT_TYPE_UINT64, 23, "uint64", "u64", 34684)
RUREAL_SCRIPT_TYPE(Int16, SCRIPT_TYPE_INT16, 24, "int16", "i16", 34684)
RUREAL_SCRIPT_TYPE(UInt16, SCRIPT_TYPE_UINT16, 25, "uint16", "u16", 34684)
RUREAL_SCRIPT_TYPE(Int8, SCRIPT_TYPE_INT8, 26, "int8", "i8", 34684)
RUREAL_SCRIPT_TYPE(WeakObject, SCRIPT_TYPE_WEAK_OBJECT, 27, "weak_object", "WeakObjectPtr", 828)
RUREAL_SCRIPT_TYPE(Utf8String, SCRIPT_TYPE_UTF8_STRING, 28, "utf8_string", "FUtf8String", 34620)
RUREAL_SCRIPT_TYPE(LazyObject, SCRIPT_TYPE_LAZY_OBJECT, 29, "lazy_object", "LazyObjectPtr", 828)
RUREAL_SCRIPT_TYPE(FieldPath, SCRIPT_TYPE_FIELD_PATH, 30, "field_path", "FFieldPath", 40)
RUREAL_SCRIPT_TYPE(UInt32, SCRIPT_TYPE_UINT32, 31, "uint32", "u32", 1852)

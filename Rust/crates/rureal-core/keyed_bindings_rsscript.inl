// Shared by Bind_RsScript.cpp and rureal-core/build.rs. No include guard.
// These registrations must all resolve before Rust entry performs any registration.
RUREAL_REQUIRED_REGISTRATION(Bind_RsScript, RegisterScriptClass, "Bind_RsScript_RegisterScriptClass_v1_bool_classdescriptor_c64", register_script_class, Bool, ClassDescriptor)
RUREAL_REQUIRED_REGISTRATION(Bind_RsScript, RegisterScriptEnum, "Bind_RsScript_RegisterScriptEnum_v1_bool_enumdescriptor_c64", register_script_enum, Bool, EnumDescriptor)
RUREAL_REQUIRED_REGISTRATION(Bind_RsScript, RegisterScriptStruct, "Bind_RsScript_RegisterScriptStruct_v1_bool_structdescriptor_c64", register_script_struct, Bool, StructDescriptor)
RUREAL_REQUIRED_REGISTRATION(Bind_RsScript, RegisterScriptInterface, "Bind_RsScript_RegisterScriptInterface_v1_bool_interfacedescriptor_c64", register_script_interface, Bool, InterfaceDescriptor)
RUREAL_REQUIRED_REGISTRATION(Bind_RsScript, RegisterScriptDelegate, "Bind_RsScript_RegisterScriptDelegate_v1_bool_delegatedescriptor_c64", register_script_delegate, Bool, DelegateDescriptor)
RUREAL_REQUIRED_REGISTRATION(Bind_RsScript, RegisterScriptDelegateImpl, "Bind_RsScript_RegisterScriptDelegateImpl_v1_bool_utf8_utf8_c64", register_script_delegate_impl, Bool, Utf8, Utf8)
// ClassV2 and extensions are selected separately by the entry path.
RUREAL_KEYED_BINDING(Bind_RsScript, RegisterScriptClassV2, "Bind_RsScript_RegisterScriptClassV2_v2_bool_classdescriptor_ptr_payloadcallback_c64", Bool, ClassDescriptor, Ptr, PayloadCallback)
RUREAL_KEYED_BINDING(Bind_RsScript, RegisterScriptExtensions, "Bind_RsScript_RegisterScriptExtensions_v1_bool_extension_i32_c64", Bool, Extension, I32)
RUREAL_KEYED_BINDING(Bind_RsScript, RegisterScriptExtensionsV2, "Bind_RsScript_RegisterScriptExtensionsV2_v2_bool_extension_i32_c64", Bool, Extension, I32)
// Non-kind reflection helpers retained for the legacy compatibility surface.
RUREAL_KEYED_BINDING(Bind_RsScript, GetReflectionGeneration, "Bind_RsScript_GetReflectionGeneration_v1_u64_c64", U64)
RUREAL_KEYED_BINDING(Bind_RsScript, InvokeParent, "Bind_RsScript_InvokeParent_v1_bool_u64_utf8_c64", Bool, U64, Utf8)

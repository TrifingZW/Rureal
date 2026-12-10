// Shared pointer-field contract for the script descriptor schema. No include guard.
// Expanded by RsInterop.h for compile-time pointer checks and runtime
// nullability/pairing validation, and by rureal-sys/build.rs for generated Rust
// docs, layout checks, and the SCRIPT_POINTER_CONTRACTS table. Every
// pointer-reached field in script_descriptors.inl must have exactly one row here;
// non-pointer fields must not. The row never changes size, alignment, offset, or
// wire order.
//
//   RUREAL_SCRIPT_POINTER_CONTRACTS_BEGIN(Rust struct, native struct)
//   RUREAL_SCRIPT_POINTER_CONTRACT(
//       Rust struct, native struct, Rust field, native field,
//       nullability, borrow, ownership, release,
//       pairing Rust field, pairing native field)
//   RUREAL_SCRIPT_POINTER_CONTRACTS_END()
//
// nullability: Nullable | NonNull | CountPaired | Paired
//   NonNull requires a non-null pointer. CountPaired requires a non-negative
//   pairing count and a non-null pointer whenever the count is positive. A zero
//   count is never read and may be paired with a non-null pointer, matching the
//   borrowed-table rule. Paired requires the named pointer field to carry the
//   same presence state as the pairing pointer.
// borrow: Registration | Call | HostCall | ModuleLifetime
//   How long the pointee stays readable after the pointer is handed over.
// ownership: Module | Host
//   Which side owns the memory reachable through the pointer.
// release: HostMustNotFree
//   The receiving side must not free the pointee; it never transfers ownership.
// pairing: None, or the Rust and native fields that carry the paired count/presence.
//
// These rows are the single source for generated Rust metadata, C++ compile-time
// pointer checks, and C++ runtime validation. A non-null check cannot prove that
// the pointee is readable, correctly sized, correctly aligned, or correctly
// borrowed; registration and call paths still enforce the data they read.
RUREAL_SCRIPT_POINTER_CONTRACTS_BEGIN(RsScriptMetadataEntry, FRsScriptMetadataEntry)
RUREAL_SCRIPT_POINTER_CONTRACT(RsScriptMetadataEntry, FRsScriptMetadataEntry, key, Key, Nullable, Registration, Module, HostMustNotFree, None, None)
RUREAL_SCRIPT_POINTER_CONTRACT(RsScriptMetadataEntry, FRsScriptMetadataEntry, value, Value, Nullable, Registration, Module, HostMustNotFree, None, None)
RUREAL_SCRIPT_POINTER_CONTRACTS_END()
RUREAL_SCRIPT_POINTER_CONTRACTS_BEGIN(RsScriptTypeDescriptor, FRsScriptTypeDescriptor)
RUREAL_SCRIPT_POINTER_CONTRACT(RsScriptTypeDescriptor, FRsScriptTypeDescriptor, type_path, TypePath, Nullable, Registration, Module, HostMustNotFree, None, None)
RUREAL_SCRIPT_POINTER_CONTRACT(RsScriptTypeDescriptor, FRsScriptTypeDescriptor, inner, Inner, Nullable, Registration, Module, HostMustNotFree, None, None)
RUREAL_SCRIPT_POINTER_CONTRACT(RsScriptTypeDescriptor, FRsScriptTypeDescriptor, key, Key, Nullable, Registration, Module, HostMustNotFree, None, None)
RUREAL_SCRIPT_POINTER_CONTRACTS_END()
RUREAL_SCRIPT_POINTER_CONTRACTS_BEGIN(RsScriptAccessPath, FRsScriptAccessPath)
RUREAL_SCRIPT_POINTER_CONTRACT(RsScriptAccessPath, FRsScriptAccessPath, property, Property, NonNull, Registration, Module, HostMustNotFree, None, None)
RUREAL_SCRIPT_POINTER_CONTRACT(RsScriptAccessPath, FRsScriptAccessPath, segments, Segments, CountPaired, Call, Module, HostMustNotFree, segment_count, SegmentCount)
RUREAL_SCRIPT_POINTER_CONTRACT(RsScriptAccessPath, FRsScriptAccessPath, field, Field, Nullable, Registration, Module, HostMustNotFree, None, None)
RUREAL_SCRIPT_POINTER_CONTRACTS_END()
RUREAL_SCRIPT_POINTER_CONTRACTS_BEGIN(RsScriptValue, FRsScriptValue)
RUREAL_SCRIPT_POINTER_CONTRACT(RsScriptValue, FRsScriptValue, string, String, Nullable, HostCall, Module, HostMustNotFree, None, None)
RUREAL_SCRIPT_POINTER_CONTRACTS_END()
RUREAL_SCRIPT_POINTER_CONTRACTS_BEGIN(RsPropertyValueNode, FRsPropertyValueNode)
RUREAL_SCRIPT_POINTER_CONTRACT(RsPropertyValueNode, FRsPropertyValueNode, field, Field, Nullable, Call, Module, HostMustNotFree, None, None)
RUREAL_SCRIPT_POINTER_CONTRACTS_END()
RUREAL_SCRIPT_POINTER_CONTRACTS_BEGIN(RsScriptParamDescriptor, FRsScriptParamDescriptor)
RUREAL_SCRIPT_POINTER_CONTRACT(RsScriptParamDescriptor, FRsScriptParamDescriptor, name, Name, NonNull, Registration, Module, HostMustNotFree, None, None)
RUREAL_SCRIPT_POINTER_CONTRACT(RsScriptParamDescriptor, FRsScriptParamDescriptor, type_path, TypePath, Nullable, Registration, Module, HostMustNotFree, None, None)
RUREAL_SCRIPT_POINTER_CONTRACT(RsScriptParamDescriptor, FRsScriptParamDescriptor, type_tree, TypeTree, Nullable, Registration, Module, HostMustNotFree, None, None)
RUREAL_SCRIPT_POINTER_CONTRACT(RsScriptParamDescriptor, FRsScriptParamDescriptor, metadata, Metadata, CountPaired, Registration, Module, HostMustNotFree, metadata_count, MetadataCount)
RUREAL_SCRIPT_POINTER_CONTRACTS_END()
RUREAL_SCRIPT_POINTER_CONTRACTS_BEGIN(RsScriptFunctionDescriptor, FRsScriptFunctionDescriptor)
RUREAL_SCRIPT_POINTER_CONTRACT(RsScriptFunctionDescriptor, FRsScriptFunctionDescriptor, name, Name, NonNull, Registration, Module, HostMustNotFree, None, None)
RUREAL_SCRIPT_POINTER_CONTRACT(RsScriptFunctionDescriptor, FRsScriptFunctionDescriptor, params, Params, CountPaired, Registration, Module, HostMustNotFree, param_count, ParamCount)
RUREAL_SCRIPT_POINTER_CONTRACT(RsScriptFunctionDescriptor, FRsScriptFunctionDescriptor, invoke, Invoke, Nullable, ModuleLifetime, Module, HostMustNotFree, None, None)
RUREAL_SCRIPT_POINTER_CONTRACT(RsScriptFunctionDescriptor, FRsScriptFunctionDescriptor, validate, Validate, Nullable, ModuleLifetime, Module, HostMustNotFree, None, None)
RUREAL_SCRIPT_POINTER_CONTRACT(RsScriptFunctionDescriptor, FRsScriptFunctionDescriptor, metadata, Metadata, CountPaired, Registration, Module, HostMustNotFree, metadata_count, MetadataCount)
RUREAL_SCRIPT_POINTER_CONTRACTS_END()
RUREAL_SCRIPT_POINTER_CONTRACTS_BEGIN(RsScriptPropertyDescriptor, FRsScriptPropertyDescriptor)
RUREAL_SCRIPT_POINTER_CONTRACT(RsScriptPropertyDescriptor, FRsScriptPropertyDescriptor, name, Name, NonNull, Registration, Module, HostMustNotFree, None, None)
RUREAL_SCRIPT_POINTER_CONTRACT(RsScriptPropertyDescriptor, FRsScriptPropertyDescriptor, type_path, TypePath, Nullable, Registration, Module, HostMustNotFree, None, None)
RUREAL_SCRIPT_POINTER_CONTRACT(RsScriptPropertyDescriptor, FRsScriptPropertyDescriptor, default_string, DefaultString, Nullable, Registration, Module, HostMustNotFree, None, None)
RUREAL_SCRIPT_POINTER_CONTRACT(RsScriptPropertyDescriptor, FRsScriptPropertyDescriptor, inner_type_path, InnerTypePath, Nullable, Registration, Module, HostMustNotFree, None, None)
RUREAL_SCRIPT_POINTER_CONTRACT(RsScriptPropertyDescriptor, FRsScriptPropertyDescriptor, key_type_path, KeyTypePath, Nullable, Registration, Module, HostMustNotFree, None, None)
RUREAL_SCRIPT_POINTER_CONTRACT(RsScriptPropertyDescriptor, FRsScriptPropertyDescriptor, value_type_path, ValueTypePath, Nullable, Registration, Module, HostMustNotFree, None, None)
RUREAL_SCRIPT_POINTER_CONTRACT(RsScriptPropertyDescriptor, FRsScriptPropertyDescriptor, type_tree, TypeTree, Nullable, Registration, Module, HostMustNotFree, None, None)
RUREAL_SCRIPT_POINTER_CONTRACT(RsScriptPropertyDescriptor, FRsScriptPropertyDescriptor, rep_notify, RepNotify, Nullable, Registration, Module, HostMustNotFree, None, None)
RUREAL_SCRIPT_POINTER_CONTRACT(RsScriptPropertyDescriptor, FRsScriptPropertyDescriptor, getter, Getter, Nullable, Registration, Module, HostMustNotFree, None, None)
RUREAL_SCRIPT_POINTER_CONTRACT(RsScriptPropertyDescriptor, FRsScriptPropertyDescriptor, setter, Setter, Nullable, Registration, Module, HostMustNotFree, None, None)
RUREAL_SCRIPT_POINTER_CONTRACT(RsScriptPropertyDescriptor, FRsScriptPropertyDescriptor, lifetime_condition, LifetimeCondition, Nullable, Registration, Module, HostMustNotFree, None, None)
RUREAL_SCRIPT_POINTER_CONTRACT(RsScriptPropertyDescriptor, FRsScriptPropertyDescriptor, metadata, Metadata, CountPaired, Registration, Module, HostMustNotFree, metadata_count, MetadataCount)
RUREAL_SCRIPT_POINTER_CONTRACTS_END()
RUREAL_SCRIPT_POINTER_CONTRACTS_BEGIN(RsScriptComponentDescriptor, FRsScriptComponentDescriptor)
RUREAL_SCRIPT_POINTER_CONTRACT(RsScriptComponentDescriptor, FRsScriptComponentDescriptor, name, Name, NonNull, Registration, Module, HostMustNotFree, None, None)
RUREAL_SCRIPT_POINTER_CONTRACT(RsScriptComponentDescriptor, FRsScriptComponentDescriptor, class_path, ClassPath, NonNull, Registration, Module, HostMustNotFree, None, None)
RUREAL_SCRIPT_POINTER_CONTRACT(RsScriptComponentDescriptor, FRsScriptComponentDescriptor, attachment_component, AttachmentComponent, Nullable, Registration, Module, HostMustNotFree, None, None)
RUREAL_SCRIPT_POINTER_CONTRACT(RsScriptComponentDescriptor, FRsScriptComponentDescriptor, attachment_socket, AttachmentSocket, Nullable, Registration, Module, HostMustNotFree, None, None)
RUREAL_SCRIPT_POINTER_CONTRACT(RsScriptComponentDescriptor, FRsScriptComponentDescriptor, metadata, Metadata, CountPaired, Registration, Module, HostMustNotFree, metadata_count, MetadataCount)
RUREAL_SCRIPT_POINTER_CONTRACTS_END()
RUREAL_SCRIPT_POINTER_CONTRACTS_BEGIN(RsScriptEnumValueDescriptor, FRsScriptEnumValueDescriptor)
RUREAL_SCRIPT_POINTER_CONTRACT(RsScriptEnumValueDescriptor, FRsScriptEnumValueDescriptor, name, Name, NonNull, Registration, Module, HostMustNotFree, None, None)
RUREAL_SCRIPT_POINTER_CONTRACT(RsScriptEnumValueDescriptor, FRsScriptEnumValueDescriptor, metadata, Metadata, CountPaired, Registration, Module, HostMustNotFree, metadata_count, MetadataCount)
RUREAL_SCRIPT_POINTER_CONTRACTS_END()
RUREAL_SCRIPT_POINTER_CONTRACTS_BEGIN(RsScriptStructFieldDescriptor, FRsScriptStructFieldDescriptor)
RUREAL_SCRIPT_POINTER_CONTRACT(RsScriptStructFieldDescriptor, FRsScriptStructFieldDescriptor, name, Name, NonNull, Registration, Module, HostMustNotFree, None, None)
RUREAL_SCRIPT_POINTER_CONTRACT(RsScriptStructFieldDescriptor, FRsScriptStructFieldDescriptor, type_path, TypePath, Nullable, Registration, Module, HostMustNotFree, None, None)
RUREAL_SCRIPT_POINTER_CONTRACT(RsScriptStructFieldDescriptor, FRsScriptStructFieldDescriptor, default_string, DefaultString, Nullable, Registration, Module, HostMustNotFree, None, None)
RUREAL_SCRIPT_POINTER_CONTRACT(RsScriptStructFieldDescriptor, FRsScriptStructFieldDescriptor, type_tree, TypeTree, Nullable, Registration, Module, HostMustNotFree, None, None)
RUREAL_SCRIPT_POINTER_CONTRACT(RsScriptStructFieldDescriptor, FRsScriptStructFieldDescriptor, metadata, Metadata, CountPaired, Registration, Module, HostMustNotFree, metadata_count, MetadataCount)
RUREAL_SCRIPT_POINTER_CONTRACTS_END()
RUREAL_SCRIPT_POINTER_CONTRACTS_BEGIN(RsScriptCallContext, FRsScriptCallContext)
RUREAL_SCRIPT_POINTER_CONTRACT(RsScriptCallContext, FRsScriptCallContext, params, Params, Nullable, Call, Host, HostMustNotFree, None, None)
RUREAL_SCRIPT_POINTER_CONTRACT(RsScriptCallContext, FRsScriptCallContext, param_offsets, ParamOffsets, Nullable, Call, Host, HostMustNotFree, None, None)
RUREAL_SCRIPT_POINTER_CONTRACT(RsScriptCallContext, FRsScriptCallContext, return_address, ReturnAddress, Nullable, Call, Host, HostMustNotFree, None, None)
RUREAL_SCRIPT_POINTER_CONTRACT(RsScriptCallContext, FRsScriptCallContext, function, Function, Nullable, Call, Host, HostMustNotFree, None, None)
RUREAL_SCRIPT_POINTER_CONTRACTS_END()
RUREAL_SCRIPT_POINTER_CONTRACTS_BEGIN(RsScriptExtension, FRsScriptExtension)
RUREAL_SCRIPT_POINTER_CONTRACT(RsScriptExtension, FRsScriptExtension, owner_path, OwnerPath, NonNull, Registration, Module, HostMustNotFree, None, None)
RUREAL_SCRIPT_POINTER_CONTRACT(RsScriptExtension, FRsScriptExtension, data, Data, NonNull, Registration, Module, HostMustNotFree, None, None)
RUREAL_SCRIPT_POINTER_CONTRACTS_END()
RUREAL_SCRIPT_POINTER_CONTRACTS_BEGIN(RsModuleInfoExtension, FRsModuleInfoExtension)
RUREAL_SCRIPT_POINTER_CONTRACT(RsModuleInfoExtension, FRsModuleInfoExtension, module_name, ModuleName, NonNull, Registration, Module, HostMustNotFree, None, None)
RUREAL_SCRIPT_POINTER_CONTRACT(RsModuleInfoExtension, FRsModuleInfoExtension, module_version, ModuleVersion, Nullable, Registration, Module, HostMustNotFree, None, None)
RUREAL_SCRIPT_POINTER_CONTRACTS_END()
RUREAL_SCRIPT_POINTER_CONTRACTS_BEGIN(RsScriptClassDescriptor, FRsScriptClassDescriptor)
RUREAL_SCRIPT_POINTER_CONTRACT(RsScriptClassDescriptor, FRsScriptClassDescriptor, class_name, ClassName, NonNull, Registration, Module, HostMustNotFree, None, None)
RUREAL_SCRIPT_POINTER_CONTRACT(RsScriptClassDescriptor, FRsScriptClassDescriptor, base_class_path, BaseClassPath, Nullable, Registration, Module, HostMustNotFree, None, None)
RUREAL_SCRIPT_POINTER_CONTRACT(RsScriptClassDescriptor, FRsScriptClassDescriptor, functions, Functions, CountPaired, Registration, Module, HostMustNotFree, function_count, FunctionCount)
RUREAL_SCRIPT_POINTER_CONTRACT(RsScriptClassDescriptor, FRsScriptClassDescriptor, properties, Properties, CountPaired, Registration, Module, HostMustNotFree, property_count, PropertyCount)
RUREAL_SCRIPT_POINTER_CONTRACT(RsScriptClassDescriptor, FRsScriptClassDescriptor, components, Components, CountPaired, Registration, Module, HostMustNotFree, component_count, ComponentCount)
RUREAL_SCRIPT_POINTER_CONTRACT(RsScriptClassDescriptor, FRsScriptClassDescriptor, create_instance, CreateInstance, Paired, ModuleLifetime, Module, HostMustNotFree, destroy_instance, DestroyInstance)
RUREAL_SCRIPT_POINTER_CONTRACT(RsScriptClassDescriptor, FRsScriptClassDescriptor, destroy_instance, DestroyInstance, Paired, ModuleLifetime, Module, HostMustNotFree, create_instance, CreateInstance)
RUREAL_SCRIPT_POINTER_CONTRACT(RsScriptClassDescriptor, FRsScriptClassDescriptor, interfaces, Interfaces, CountPaired, Registration, Module, HostMustNotFree, interface_count, InterfaceCount)
RUREAL_SCRIPT_POINTER_CONTRACT(RsScriptClassDescriptor, FRsScriptClassDescriptor, get_custom_replication_state, GetCustomReplicationState, Nullable, ModuleLifetime, Module, HostMustNotFree, None, None)
RUREAL_SCRIPT_POINTER_CONTRACT(RsScriptClassDescriptor, FRsScriptClassDescriptor, metadata, Metadata, CountPaired, Registration, Module, HostMustNotFree, metadata_count, MetadataCount)
RUREAL_SCRIPT_POINTER_CONTRACT(RsScriptClassDescriptor, FRsScriptClassDescriptor, config_name, ConfigName, Nullable, Registration, Module, HostMustNotFree, None, None)
RUREAL_SCRIPT_POINTER_CONTRACT(RsScriptClassDescriptor, FRsScriptClassDescriptor, module_name, ModuleName, Nullable, Registration, Module, HostMustNotFree, None, None)
RUREAL_SCRIPT_POINTER_CONTRACT(RsScriptClassDescriptor, FRsScriptClassDescriptor, module_version, ModuleVersion, Nullable, Registration, Module, HostMustNotFree, None, None)
RUREAL_SCRIPT_POINTER_CONTRACTS_END()
RUREAL_SCRIPT_POINTER_CONTRACTS_BEGIN(RsScriptDelegateDescriptor, FRsScriptDelegateDescriptor)
RUREAL_SCRIPT_POINTER_CONTRACT(RsScriptDelegateDescriptor, FRsScriptDelegateDescriptor, name, Name, NonNull, Registration, Module, HostMustNotFree, None, None)
RUREAL_SCRIPT_POINTER_CONTRACT(RsScriptDelegateDescriptor, FRsScriptDelegateDescriptor, path, Path, Nullable, Registration, Module, HostMustNotFree, None, None)
RUREAL_SCRIPT_POINTER_CONTRACT(RsScriptDelegateDescriptor, FRsScriptDelegateDescriptor, params, Params, CountPaired, Registration, Module, HostMustNotFree, param_count, ParamCount)
RUREAL_SCRIPT_POINTER_CONTRACT(RsScriptDelegateDescriptor, FRsScriptDelegateDescriptor, metadata, Metadata, CountPaired, Registration, Module, HostMustNotFree, metadata_count, MetadataCount)
RUREAL_SCRIPT_POINTER_CONTRACTS_END()
RUREAL_SCRIPT_POINTER_CONTRACTS_BEGIN(RsScriptInterfaceDescriptor, FRsScriptInterfaceDescriptor)
RUREAL_SCRIPT_POINTER_CONTRACT(RsScriptInterfaceDescriptor, FRsScriptInterfaceDescriptor, name, Name, NonNull, Registration, Module, HostMustNotFree, None, None)
RUREAL_SCRIPT_POINTER_CONTRACT(RsScriptInterfaceDescriptor, FRsScriptInterfaceDescriptor, path, Path, Nullable, Registration, Module, HostMustNotFree, None, None)
RUREAL_SCRIPT_POINTER_CONTRACT(RsScriptInterfaceDescriptor, FRsScriptInterfaceDescriptor, functions, Functions, CountPaired, Registration, Module, HostMustNotFree, function_count, FunctionCount)
RUREAL_SCRIPT_POINTER_CONTRACT(RsScriptInterfaceDescriptor, FRsScriptInterfaceDescriptor, metadata, Metadata, CountPaired, Registration, Module, HostMustNotFree, metadata_count, MetadataCount)
RUREAL_SCRIPT_POINTER_CONTRACTS_END()
RUREAL_SCRIPT_POINTER_CONTRACTS_BEGIN(RsScriptEnumDescriptor, FRsScriptEnumDescriptor)
RUREAL_SCRIPT_POINTER_CONTRACT(RsScriptEnumDescriptor, FRsScriptEnumDescriptor, name, Name, NonNull, Registration, Module, HostMustNotFree, None, None)
RUREAL_SCRIPT_POINTER_CONTRACT(RsScriptEnumDescriptor, FRsScriptEnumDescriptor, path, Path, Nullable, Registration, Module, HostMustNotFree, None, None)
RUREAL_SCRIPT_POINTER_CONTRACT(RsScriptEnumDescriptor, FRsScriptEnumDescriptor, values, Values, CountPaired, Registration, Module, HostMustNotFree, value_count, ValueCount)
RUREAL_SCRIPT_POINTER_CONTRACT(RsScriptEnumDescriptor, FRsScriptEnumDescriptor, metadata, Metadata, CountPaired, Registration, Module, HostMustNotFree, metadata_count, MetadataCount)
RUREAL_SCRIPT_POINTER_CONTRACTS_END()
RUREAL_SCRIPT_POINTER_CONTRACTS_BEGIN(RsScriptStructDescriptor, FRsScriptStructDescriptor)
RUREAL_SCRIPT_POINTER_CONTRACT(RsScriptStructDescriptor, FRsScriptStructDescriptor, name, Name, NonNull, Registration, Module, HostMustNotFree, None, None)
RUREAL_SCRIPT_POINTER_CONTRACT(RsScriptStructDescriptor, FRsScriptStructDescriptor, path, Path, Nullable, Registration, Module, HostMustNotFree, None, None)
RUREAL_SCRIPT_POINTER_CONTRACT(RsScriptStructDescriptor, FRsScriptStructDescriptor, fields, Fields, CountPaired, Registration, Module, HostMustNotFree, field_count, FieldCount)
RUREAL_SCRIPT_POINTER_CONTRACT(RsScriptStructDescriptor, FRsScriptStructDescriptor, metadata, Metadata, CountPaired, Registration, Module, HostMustNotFree, metadata_count, MetadataCount)
RUREAL_SCRIPT_POINTER_CONTRACTS_END()

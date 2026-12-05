#include "Runtime/RsRuntimeHost.h"

#include "Internal/RsRuntimeInternal.h"
#include "Rureal.h"

#include "UObject/Class.h"
#include "UObject/ObjectMacros.h"
#include "UObject/Package.h"
#include "UObject/ScriptDelegates.h"
#include "UObject/UObjectGlobals.h"
#include "UObject/UnrealType.h"

using Rureal::Internal::ApplyScriptEnumValueMetadata;
using Rureal::Internal::ApplyScriptMetadata;
using Rureal::Internal::ApplyScriptPropertyFlags;
using Rureal::Internal::ApplyScriptPropertyMetadata;
using Rureal::Internal::ApplyScriptTypeMetadata;
using Rureal::Internal::CreateScriptProperty;
using Rureal::Internal::CreateScriptPropertyFromType;
using Rureal::Internal::GetScriptPackage;
using Rureal::Internal::NotifyScriptTypeRegistered;
using Rureal::Internal::ResolveEnumPath;
using Rureal::Internal::ResolveStructPath;
using Rureal::Internal::TypeTreeContainsContainer;

namespace
{
	/** 脚本类型使用与其原生对应物相同的 UE 家族前缀。 */
	bool HasScriptTypePrefix(const FString& Name, TCHAR Expected)
	{
		return Name.Len() > 1 && Name[0] == Expected;
	}

	/** 可选的描述符路径必须指向相同的类型名称。 */
	bool ValidateScriptTypePath(const ANSICHAR* Path, const FString& Name)
	{
		if (Path == nullptr)
		{
			return true;
		}

		const FString ObjectPath(UTF8_TO_TCHAR(Path));
		int32 Separator = INDEX_NONE;
		if (ObjectPath.IsEmpty() || !ObjectPath.FindLastChar(TEXT('.'), Separator))
		{
			return false;
		}

		return ObjectPath.Mid(Separator + 1).Equals(Name, ESearchCase::CaseSensitive);
	}

	/** 字段的 Rust 内存表示是否与引擎属性逐字节兼容。 */
	bool IsByteCompatibleFieldKind(uint32 Kind)
	{
		switch (static_cast<Rureal::Interop::EScriptTypeKind>(Kind))
		{
		case Rureal::Interop::EScriptTypeKind::Int32:
		case Rureal::Interop::EScriptTypeKind::Float:
		case Rureal::Interop::EScriptTypeKind::Double:
		case Rureal::Interop::EScriptTypeKind::UInt8:
		case Rureal::Interop::EScriptTypeKind::Int64:
		case Rureal::Interop::EScriptTypeKind::UInt64:
		case Rureal::Interop::EScriptTypeKind::Int16:
		case Rureal::Interop::EScriptTypeKind::UInt16:
		case Rureal::Interop::EScriptTypeKind::Int8:
		case Rureal::Interop::EScriptTypeKind::Object:
		case Rureal::Interop::EScriptTypeKind::Interface:
		case Rureal::Interop::EScriptTypeKind::Class:
			return true;
		default:
			// 字符串、名称、文本、软引用、容器、枚举与嵌套结构体在 Rust 侧没有
			// 与引擎存储逐字节对应的表示，只能通过按名称访问的同步路径读写。
			return false;
		}
	}

	/** 在重建之前释放脚本结构体已生成的成员。 */
	void PurgeScriptStruct(UStruct* Struct)
	{
		if (Struct == nullptr)
		{
			return;
		}

		Struct->PropertyLink = nullptr;
		Struct->DestructorLink = nullptr;
		Struct->ChildProperties = nullptr;
		Struct->Children = nullptr;
		Struct->PropertiesSize = 0;
		Struct->RefLink = nullptr;
		Struct->SetSuperStruct(nullptr);
		Struct->DestroyChildPropertiesAndResetPropertyLinks();
		Struct->Script.Empty();
		Struct->MinAlignment = 0;
		Struct->ScriptAndPropertyObjectReferences.Empty();
	}
}

URsClass* FRurealRuntimeHost::FindScriptClass(const FName& ClassName) const
{
	URsClass* const* Found = ScriptClasses.Find(ClassName);
	return Found != nullptr ? *Found : nullptr;
}

bool FRurealRuntimeHost::RegisterScriptEnum(const Rureal::Interop::FRsScriptEnumDescriptor* Descriptor)
{
	if (Descriptor == nullptr
		|| Descriptor->AbiVersion != Rureal::Interop::ScriptTypeAbiVersion
		|| Descriptor->Size != static_cast<int32>(sizeof(Rureal::Interop::FRsScriptEnumDescriptor)))
	{
		UE_LOG(LogRureal, Error, TEXT("Script enum rejected: descriptor ABI/size mismatch."));
		return false;
	}

	const FString EnumName = Descriptor->Name != nullptr ? FString(UTF8_TO_TCHAR(Descriptor->Name)) : FString();
	if (EnumName.IsEmpty())
	{
		UE_LOG(LogRureal, Error, TEXT("Script enum rejected: empty name."));
		return false;
	}

	if (FindScriptEnum(FName(*EnumName)) != nullptr)
	{
		UE_LOG(LogRureal, Error, TEXT("Script enum rejected: duplicate registration for '%s'."), *EnumName);
		return false;
	}
	if (!HasScriptTypePrefix(EnumName, TEXT('E')))
	{
		UE_LOG(LogRureal, Error, TEXT("Script enum rejected: '%s' must start with 'E'."), *EnumName);
		return false;
	}
	if (!ValidateScriptTypePath(Descriptor->Path, EnumName))
	{
		UE_LOG(LogRureal, Error, TEXT("Script enum rejected: path does not match '%s'."), *EnumName);
		return false;
	}

	UPackage* Package = GetScriptPackage();
	URsEnum* ExistingEnum = FindObject<URsEnum>(Package, *EnumName);
	URsEnum* NewEnum = NewObject<URsEnum>(Package, URsEnum::StaticClass(), FName(*EnumName), RF_Public);
	if (ExistingEnum != nullptr && ExistingEnum == NewEnum)
	{
		// 热重载会复用对象；重建前先清除用户定义状态。
		NewEnum->DisplayNameMap.Reset();
	}

	TArray<TPair<FName, int64>> Entries;
	const int32 ValueCount = Descriptor->ValueCount > 0 ? Descriptor->ValueCount : 0;
	if (ValueCount > 0 && Descriptor->Values == nullptr)
	{
		UE_LOG(LogRureal, Error, TEXT("Script enum '%s': value table is null."), *EnumName);
		NewEnum->MarkAsGarbage();
		return false;
	}

	TMap<FName, FText> DisplayNames;
	for (int32 Index = 0; Index < ValueCount; ++Index)
	{
		const Rureal::Interop::FRsScriptEnumValueDescriptor& Value = Descriptor->Values[Index];
		if (Value.Name == nullptr)
		{
			continue;
		}

		const FString ShortName(UTF8_TO_TCHAR(Value.Name));
		const FName FullName(*FString::Printf(TEXT("%s::%s"), *EnumName, *ShortName));
		Entries.Emplace(FullName, Value.Value);
		DisplayNames.Add(FullName, FText::FromString(ShortName));
	}

	#if WITH_EDITORONLY_DATA
	NewEnum->UniqueNameIndex = static_cast<uint32>(Entries.Num());
	#endif
	NewEnum->SetEnums(
		Entries,
		UEnum::ECppForm::EnumClass,
		UEnum::EUnderlyingType::int64,
		EEnumFlags::None,
		UEnum::EAddMaxKeyIfMissing::Yes);
	NewEnum->DisplayNameMap = MoveTemp(DisplayNames);
	for (int32 Index = 0; Index < ValueCount; ++Index)
	{
		const Rureal::Interop::FRsScriptEnumValueDescriptor& Value = Descriptor->Values[Index];
		ApplyScriptEnumValueMetadata(NewEnum, Index, Value.Metadata, Value.MetadataCount);
	}
	NewEnum->CppType = EnumName;
	ApplyScriptTypeMetadata(
		NewEnum,
		EnumName,
		TEXT("Rureal"),
		FString::Printf(TEXT("Rust enum '%s'."), *EnumName),
		true);
	ApplyScriptMetadata(NewEnum, Descriptor->Metadata, Descriptor->MetadataCount);
	NotifyScriptTypeRegistered(NewEnum, ENotifyRegistrationType::NRT_Enum);
	NewEnum->AddToRoot();
	ScriptEnums.Add(FName(*EnumName), NewEnum);

	UE_LOG(LogRureal, Log, TEXT("Script enum registered: %s (%d value(s))."), *EnumName, Entries.Num());
	return true;
}

bool FRurealRuntimeHost::RegisterScriptStruct(const Rureal::Interop::FRsScriptStructDescriptor* Descriptor)
{
	if (Descriptor == nullptr
		|| Descriptor->AbiVersion != Rureal::Interop::ScriptTypeAbiVersion
		|| Descriptor->Size != static_cast<int32>(sizeof(Rureal::Interop::FRsScriptStructDescriptor)))
	{
		UE_LOG(LogRureal, Error, TEXT("Script struct rejected: descriptor ABI/size mismatch."));
		return false;
	}

	const FString StructName = Descriptor->Name != nullptr ? FString(UTF8_TO_TCHAR(Descriptor->Name)) : FString();
	if (StructName.IsEmpty())
	{
		UE_LOG(LogRureal, Error, TEXT("Script struct rejected: empty name."));
		return false;
	}

	if (FindScriptStruct(FName(*StructName)) != nullptr)
	{
		UE_LOG(LogRureal, Error, TEXT("Script struct rejected: duplicate registration for '%s'."), *StructName);
		return false;
	}
	if (!HasScriptTypePrefix(StructName, TEXT('F')))
	{
		UE_LOG(LogRureal, Error, TEXT("Script struct rejected: '%s' must start with 'F'."), *StructName);
		return false;
	}
	if (!ValidateScriptTypePath(Descriptor->Path, StructName))
	{
		UE_LOG(LogRureal, Error, TEXT("Script struct rejected: path does not match '%s'."), *StructName);
		return false;
	}

	const int32 DependencyCount = Descriptor->Fields != nullptr && Descriptor->FieldCount > 0
		? Descriptor->FieldCount
		: 0;
	for (int32 Index = 0; Index < DependencyCount; ++Index)
	{
		const Rureal::Interop::FRsScriptStructFieldDescriptor& Field = Descriptor->Fields[Index];
		if (Field.Kind != static_cast<uint32>(Rureal::Interop::EScriptTypeKind::Struct) || Field.TypePath == nullptr)
		{
			continue;
		}

		FString DependencyPath(UTF8_TO_TCHAR(Field.TypePath));
		int32 Separator = INDEX_NONE;
		if (DependencyPath.FindLastChar(TEXT('.'), Separator))
		{
			DependencyPath = DependencyPath.Mid(Separator + 1);
		}

		if (FindScriptStruct(FName(*DependencyPath)) == nullptr)
		{
			return false;
		}
	}

	UPackage* Package = GetScriptPackage();
	URsScriptStruct* ExistingStruct = FindObject<URsScriptStruct>(Package, *StructName);
	URsScriptStruct* NewStruct = NewObject<URsScriptStruct>(Package, URsScriptStruct::StaticClass(), FName(*StructName), RF_Public);
	if (ExistingStruct != nullptr && ExistingStruct == NewStruct && NewStruct->GetStructureSize() > 0)
	{
#if WITH_EDITOR
		// 在依赖字段重建（reinstance）期间保留旧布局。
		NewStruct->PrepareForRecompile();
#endif
		PurgeScriptStruct(NewStruct);
	}
#if WITH_EDITORONLY_DATA
	NewStruct->ErrorMessage.Empty();
	NewStruct->PrimaryStruct = nullptr;
	NewStruct->EditorData = nullptr;
#endif
	NewStruct->Status = UDSS_UpToDate;
	if (!NewStruct->Guid.IsValid())
	{
		NewStruct->Guid = FGuid::NewGuid();
	}

	const int32 FieldCount = Descriptor->FieldCount > 0 ? Descriptor->FieldCount : 0;
	if (FieldCount > 0 && Descriptor->Fields == nullptr)
	{
		UE_LOG(LogRureal, Error, TEXT("Script struct '%s': field table is null."), *StructName);
		NewStruct->MarkAsGarbage();
		return false;
	}

	TArray<FProperty*> Properties;
	for (int32 Index = 0; Index < FieldCount; ++Index)
	{
		const Rureal::Interop::FRsScriptStructFieldDescriptor& Field = Descriptor->Fields[Index];
		const FString FieldName = Field.Name != nullptr ? FString(UTF8_TO_TCHAR(Field.Name)) : FString();
		if (FieldName.IsEmpty())
		{
			continue;
		}

		FProperty* Property = CreateScriptPropertyFromType(NewStruct, FName(*FieldName), Field.TypeTree);
		if (Property == nullptr)
		{
			UE_LOG(LogRureal, Error, TEXT("Script struct '%s': field '%s' has unsupported type %u."), *StructName, *FieldName, Field.Kind);
			continue;
		}

		ApplyScriptPropertyFlags(Property, Field.Flags);
		ApplyScriptPropertyMetadata(
			Property,
			FString::Printf(TEXT("Rureal|%s"), *StructName),
			FString::Printf(TEXT("Rust struct field '%s' on '%s'."), *FieldName, *StructName));
		ApplyScriptMetadata(Property, Field.Metadata, Field.MetadataCount);
		Properties.Add(Property);
	}

	for (int32 PropertyIndex = Properties.Num() - 1; PropertyIndex >= 0; --PropertyIndex)
	{
		NewStruct->AddCppProperty(Properties[PropertyIndex]);
	}

	TMap<FName, double> NumericDefaults;
	TMap<FName, FString> StringDefaults;
	for (int32 Index = 0; Index < FieldCount; ++Index)
	{
		const Rureal::Interop::FRsScriptStructFieldDescriptor& Field = Descriptor->Fields[Index];
		if (Field.Name == nullptr)
		{
			continue;
		}

		const FName FieldName(UTF8_TO_TCHAR(Field.Name));
		switch (static_cast<Rureal::Interop::EScriptTypeKind>(Field.Kind))
		{
		case Rureal::Interop::EScriptTypeKind::Int32:
		case Rureal::Interop::EScriptTypeKind::Float:
		case Rureal::Interop::EScriptTypeKind::Double:
		case Rureal::Interop::EScriptTypeKind::Bool:
		case Rureal::Interop::EScriptTypeKind::UInt8:
		case Rureal::Interop::EScriptTypeKind::Int64:
		case Rureal::Interop::EScriptTypeKind::UInt64:
		case Rureal::Interop::EScriptTypeKind::Int16:
		case Rureal::Interop::EScriptTypeKind::UInt16:
		case Rureal::Interop::EScriptTypeKind::Int8:
			NumericDefaults.Add(FieldName, Field.DefaultValue);
			break;
		case Rureal::Interop::EScriptTypeKind::String:
			if (Field.DefaultString != nullptr)
			{
				StringDefaults.Add(FieldName, FString(UTF8_TO_TCHAR(Field.DefaultString)));
			}
			break;
		default:
			break;
		}
	}
	NewStruct->SetFieldDefaults(NumericDefaults, StringDefaults);

	NewStruct->Bind();
	NewStruct->StaticLink(true);
	NewStruct->InitializeScriptStruct();

	const bool bHasContainerFields = [&Descriptor, FieldCount]()
	{
		for (int32 Index = 0; Index < FieldCount; ++Index)
		{
			if (TypeTreeContainsContainer(Descriptor->Fields[Index].TypeTree))
			{
				return true;
			}
		}
		return false;
	}();

	const bool bByteCompatibleLayout = !bHasContainerFields
		&& [&Descriptor, FieldCount]()
		{
			for (int32 Index = 0; Index < FieldCount; ++Index)
			{
				if (!IsByteCompatibleFieldKind(Descriptor->Fields[Index].Kind))
				{
					return false;
				}
			}
			return true;
		}();

	if (bByteCompatibleLayout && NewStruct->GetPropertiesSize() != Descriptor->StructSize)
	{
		UE_LOG(LogRureal, Warning,
			TEXT("Script struct '%s': engine layout is %d bytes, Rust layout is %d bytes; use #[repr(C)] and matching field types."),
			*StructName, NewStruct->GetPropertiesSize(), Descriptor->StructSize);
	}

	if (bByteCompatibleLayout)
	{
		for (int32 Index = 0; Index < FieldCount; ++Index)
		{
			const Rureal::Interop::FRsScriptStructFieldDescriptor& Field = Descriptor->Fields[Index];
			if (Field.Name == nullptr)
			{
				continue;
			}

			const FString FieldName(UTF8_TO_TCHAR(Field.Name));
			FProperty* Property = FindFProperty<FProperty>(NewStruct, FName(*FieldName));
			if (Property == nullptr)
			{
				continue;
			}

			if (Property->GetOffset_ForInternal() != Field.Offset)
			{
				UE_LOG(LogRureal, Warning,
					TEXT("Script struct '%s': field '%s' is at engine offset %d but Rust offset %d."),
					*StructName, *FieldName, Property->GetOffset_ForInternal(), Field.Offset);
			}
		}
	}

	ApplyScriptTypeMetadata(
		NewStruct,
		StructName,
		TEXT("Rureal"),
		FString::Printf(TEXT("Rust struct '%s'."), *StructName),
		true);
	ApplyScriptMetadata(NewStruct, Descriptor->Metadata, Descriptor->MetadataCount);
	NotifyScriptTypeRegistered(NewStruct, ENotifyRegistrationType::NRT_Struct);
	NewStruct->AddToRoot();
	ScriptStructs.Add(FName(*StructName), NewStruct);

	UE_LOG(LogRureal, Log, TEXT("Script struct registered: %s (%d field(s), %d bytes)."), *StructName, Properties.Num(), NewStruct->GetPropertiesSize());
	return true;
}

bool FRurealRuntimeHost::RegisterScriptInterface(const Rureal::Interop::FRsScriptInterfaceDescriptor* Descriptor)
{
	if (Descriptor == nullptr
		|| Descriptor->AbiVersion != Rureal::Interop::ScriptTypeAbiVersion
		|| Descriptor->Size != static_cast<int32>(sizeof(Rureal::Interop::FRsScriptInterfaceDescriptor)))
	{
		UE_LOG(LogRureal, Error, TEXT("Script interface rejected: descriptor ABI/size mismatch."));
		return false;
	}

	const FString InterfaceName = Descriptor->Name != nullptr ? FString(UTF8_TO_TCHAR(Descriptor->Name)) : FString();
	if (InterfaceName.IsEmpty())
	{
		UE_LOG(LogRureal, Error, TEXT("Script interface rejected: empty name."));
		return false;
	}

	if (FindScriptInterface(FName(*InterfaceName)) != nullptr)
	{
		UE_LOG(LogRureal, Error, TEXT("Script interface rejected: duplicate registration for '%s'."), *InterfaceName);
		return false;
	}
	if (!HasScriptTypePrefix(InterfaceName, TEXT('I')))
	{
		UE_LOG(LogRureal, Error, TEXT("Script interface rejected: '%s' must start with 'I'."), *InterfaceName);
		return false;
	}
	if (!ValidateScriptTypePath(Descriptor->Path, InterfaceName))
	{
		UE_LOG(LogRureal, Error, TEXT("Script interface rejected: path does not match '%s'."), *InterfaceName);
		return false;
	}

	UPackage* Package = GetScriptPackage();
	const FName InterfaceFName(*InterfaceName);
	UClass* ExistingInterface = FindObject<UClass>(Package, *InterfaceName);
	URsInterface* NewInterface = NewObject<URsInterface>(Package, URsInterface::StaticClass(), InterfaceFName, RF_Public);
	if (ExistingInterface != nullptr && ExistingInterface == NewInterface)
	{
		NewInterface->PurgeClass(true);
	}
	NewInterface->SetSuperStruct(UInterface::StaticClass());
	NewInterface->ClassFlags |= CLASS_Interface;
	NewInterface->ClassConstructor = UInterface::StaticClass()->ClassConstructor;
#if WITH_EDITORONLY_DATA
	if ((Descriptor->Flags & static_cast<uint32>(Rureal::Interop::EScriptInterfaceFlags::CannotImplementInBlueprint)) != 0)
	{
		NewInterface->SetMetaData(TEXT("CannotImplementInterfaceInBlueprint"), TEXT("true"));
	}
#endif

	const int32 FunctionCount = Descriptor->FunctionCount > 0 ? Descriptor->FunctionCount : 0;
	if (FunctionCount > 0 && Descriptor->Functions == nullptr)
	{
		UE_LOG(LogRureal, Error, TEXT("Script interface '%s': function table is null."), *InterfaceName);
		NewInterface->MarkAsGarbage();
		return false;
	}

	const uint32 OutFlag = static_cast<uint32>(Rureal::Interop::EScriptParamFlags::Out);
	const uint32 ReturnFlag = static_cast<uint32>(Rureal::Interop::EScriptParamFlags::Return);
	const uint32 ReferenceFlag = static_cast<uint32>(Rureal::Interop::EScriptParamFlags::Reference);

	for (int32 Index = 0; Index < FunctionCount; ++Index)
	{
		const Rureal::Interop::FRsScriptFunctionDescriptor& FunctionDescriptor = Descriptor->Functions[Index];
		const FString FunctionName = FunctionDescriptor.Name != nullptr ? FString(UTF8_TO_TCHAR(FunctionDescriptor.Name)) : FString();
		if (FunctionName.IsEmpty())
		{
			continue;
		}

		UFunction* NewFunction = NewObject<UFunction>(NewInterface, UFunction::StaticClass(), FName(*FunctionName), RF_Public | RF_Transient);
		NewFunction->FunctionFlags = FUNC_Public | FUNC_BlueprintCallable | FUNC_BlueprintEvent;
		ApplyScriptTypeMetadata(
			NewFunction,
			FString(),
			FString::Printf(TEXT("Rureal|%s"), *InterfaceName),
			FString::Printf(TEXT("Rust interface function '%s' on '%s'."), *FunctionName, *InterfaceName),
			false);
		ApplyScriptMetadata(NewFunction, FunctionDescriptor.Metadata, FunctionDescriptor.MetadataCount);

		const int32 ParamCount = FunctionDescriptor.ParamCount > 0 ? FunctionDescriptor.ParamCount : 0;
		TArray<FProperty*> Parameters;
		bool bHasOutParams = false;
		for (int32 ParamIndex = 0; ParamIndex < ParamCount; ++ParamIndex)
		{
			const Rureal::Interop::FRsScriptParamDescriptor& ParamDescriptor = FunctionDescriptor.Params[ParamIndex];
			const FString ParamName = ParamDescriptor.Name != nullptr ? FString(UTF8_TO_TCHAR(ParamDescriptor.Name)) : FString();
			if (ParamName.IsEmpty())
			{
				continue;
			}

			FProperty* ParamProperty = ParamDescriptor.TypeTree != nullptr
				? CreateScriptPropertyFromType(NewFunction, FName(*ParamName), ParamDescriptor.TypeTree)
				: CreateScriptProperty(NewFunction, FName(*ParamName), ParamDescriptor.Kind, ParamDescriptor.TypePath);
			if (ParamProperty == nullptr)
			{
				continue;
			}

			ParamProperty->PropertyFlags |= CPF_Parm;
			ApplyScriptMetadata(ParamProperty, ParamDescriptor.Metadata, ParamDescriptor.MetadataCount);
			if ((ParamDescriptor.Flags & ReturnFlag) != 0)
			{
				ParamProperty->PropertyFlags |= CPF_OutParm | CPF_ReturnParm;
				bHasOutParams = true;
			}
			else if ((ParamDescriptor.Flags & OutFlag) != 0)
			{
				ParamProperty->PropertyFlags |= CPF_OutParm;
				if ((ParamDescriptor.Flags & ReferenceFlag) != 0)
				{
					ParamProperty->PropertyFlags |= CPF_ReferenceParm;
				}
				bHasOutParams = true;
			}
			Parameters.Add(ParamProperty);
		}

		for (int32 ParameterIndex = Parameters.Num() - 1; ParameterIndex >= 0; --ParameterIndex)
		{
			NewFunction->AddCppProperty(Parameters[ParameterIndex]);
		}
		if (bHasOutParams)
		{
			NewFunction->FunctionFlags |= FUNC_HasOutParms;
		}

		NewFunction->Next = NewInterface->Children;
		NewInterface->Children = NewFunction;
		NewFunction->StaticLink(true);
		NewInterface->AddFunctionToFunctionMap(NewFunction, NewFunction->GetFName());
		NotifyScriptTypeRegistered(NewFunction, ENotifyRegistrationType::NRT_Struct);
	}

	NewInterface->StaticLink(true);
	NewInterface->Bind();
	NewInterface->AssembleReferenceTokenStream();
	(void)NewInterface->GetDefaultObject();
	ApplyScriptTypeMetadata(
		NewInterface,
		InterfaceName,
		TEXT("Rureal"),
		FString::Printf(TEXT("Rust interface '%s'."), *InterfaceName),
		true);
	ApplyScriptMetadata(NewInterface, Descriptor->Metadata, Descriptor->MetadataCount);
	NotifyScriptTypeRegistered(NewInterface, ENotifyRegistrationType::NRT_Class);
	NewInterface->AddToRoot();
	ScriptInterfaces.Add(FName(*InterfaceName), NewInterface);

	UE_LOG(LogRureal, Log, TEXT("Script interface registered: %s (%d function(s))."), *InterfaceName, FunctionCount);
	return true;
}

bool FRurealRuntimeHost::RegisterScriptDelegate(const Rureal::Interop::FRsScriptDelegateDescriptor* Descriptor)
{
	if (Descriptor == nullptr
		|| Descriptor->AbiVersion != Rureal::Interop::ScriptTypeAbiVersion
		|| Descriptor->Size != static_cast<int32>(sizeof(Rureal::Interop::FRsScriptDelegateDescriptor)))
	{
		UE_LOG(LogRureal, Error, TEXT("Script delegate rejected: descriptor ABI/size mismatch."));
		return false;
	}

	const FString DelegateName = Descriptor->Name != nullptr ? FString(UTF8_TO_TCHAR(Descriptor->Name)) : FString();
	if (DelegateName.IsEmpty())
	{
		UE_LOG(LogRureal, Error, TEXT("Script delegate rejected: empty name."));
		return false;
	}

	if (FindScriptDelegate(FName(*DelegateName)) != nullptr)
	{
		UE_LOG(LogRureal, Error, TEXT("Script delegate rejected: duplicate registration for '%s'."), *DelegateName);
		return false;
	}
	if (!HasScriptTypePrefix(DelegateName, TEXT('F')))
	{
		UE_LOG(LogRureal, Error, TEXT("Script delegate rejected: '%s' must start with 'F'."), *DelegateName);
		return false;
	}
	if (!ValidateScriptTypePath(Descriptor->Path, DelegateName))
	{
		UE_LOG(LogRureal, Error, TEXT("Script delegate rejected: path does not match '%s'."), *DelegateName);
		return false;
	}

	UPackage* Package = GetScriptPackage();
	UFunction* ExistingSignature = FindObject<UFunction>(Package, *DelegateName);
	UFunction* Signature = NewObject<UFunction>(Package, FName(*DelegateName), RF_Public);
	if (ExistingSignature != nullptr && ExistingSignature == Signature)
	{
		// 热重载会复用签名对象；重建前先清除参数。
		PurgeScriptStruct(Signature);
	}
	Signature->FunctionFlags = FUNC_Public | FUNC_Delegate | FUNC_MulticastDelegate;

	const int32 ParamCount = Descriptor->ParamCount > 0 ? Descriptor->ParamCount : 0;
	if (ParamCount > 0 && Descriptor->Params == nullptr)
	{
		UE_LOG(LogRureal, Error, TEXT("Script delegate '%s': parameter table is null."), *DelegateName);
		Signature->MarkAsGarbage();
		return false;
	}

	TArray<FProperty*> Parameters;
	for (int32 Index = 0; Index < ParamCount; ++Index)
	{
		const Rureal::Interop::FRsScriptParamDescriptor& Param = Descriptor->Params[Index];
		const FString ParamName = Param.Name != nullptr ? FString(UTF8_TO_TCHAR(Param.Name)) : FString();
		if (ParamName.IsEmpty())
		{
			continue;
		}

		FProperty* Property = Param.TypeTree != nullptr
			? CreateScriptPropertyFromType(Signature, FName(*ParamName), Param.TypeTree)
			: CreateScriptProperty(Signature, FName(*ParamName), Param.Kind, Param.TypePath);
		if (Property == nullptr)
		{
			UE_LOG(LogRureal, Error, TEXT("Script delegate '%s': parameter '%s' has unsupported type %u."), *DelegateName, *ParamName, Param.Kind);
			continue;
		}

		Property->PropertyFlags |= CPF_Parm;
		ApplyScriptMetadata(Property, Param.Metadata, Param.MetadataCount);
		Parameters.Add(Property);
	}

	for (int32 ParameterIndex = Parameters.Num() - 1; ParameterIndex >= 0; --ParameterIndex)
	{
		Signature->AddCppProperty(Parameters[ParameterIndex]);
	}
	Signature->StaticLink(true);
	ApplyScriptTypeMetadata(
		Signature,
		DelegateName,
		TEXT("Rureal"),
		FString::Printf(TEXT("Rust delegate signature '%s'."), *DelegateName),
		false);
	ApplyScriptMetadata(Signature, Descriptor->Metadata, Descriptor->MetadataCount);
	NotifyScriptTypeRegistered(Signature, ENotifyRegistrationType::NRT_Struct);
	Signature->AddToRoot();
	ScriptDelegates.Add(FName(*DelegateName), Signature);

	UE_LOG(LogRureal, Log, TEXT("Script delegate registered: %s (%d parameter(s))."), *DelegateName, Parameters.Num());
	return true;
}

bool FRurealRuntimeHost::RegisterScriptDelegateImpl(const ANSICHAR* ClassName, const ANSICHAR* PropertyName)
{
	if (ClassName == nullptr || PropertyName == nullptr)
	{
		return false;
	}

	const FName ScriptClassName(UTF8_TO_TCHAR(ClassName));
	const FName DelegatePropertyName(UTF8_TO_TCHAR(PropertyName));
	TArray<FName>& Properties = DelegateImpls.FindOrAdd(ScriptClassName);
	if (!Properties.Contains(DelegatePropertyName))
	{
		Properties.Add(DelegatePropertyName);
	}

	if (URsClass* const* ScriptClass = ScriptClasses.Find(ScriptClassName); ScriptClass != nullptr && *ScriptClass != nullptr)
	{
		for (const TPair<uint64, TWeakObjectPtr<UObject>>& Pair : ScriptObjects)
		{
			if (UObject* Object = Pair.Value.Get(); Object != nullptr && Object->IsA(*ScriptClass))
			{
				BindDelegatesForObject(Object, *ScriptClass);
			}
		}
	}

	UE_LOG(LogRureal, Log, TEXT("Script delegate implementation registered: %s::%s."), *ScriptClassName.ToString(), *DelegatePropertyName.ToString());
	return true;
}

bool FRurealRuntimeHost::RegisterScriptExtensions(const Rureal::Interop::FRsScriptExtension* Extensions, int32 Count)
{
	if (Count < 0 || (Count > 0 && Extensions == nullptr))
	{
		UE_LOG(LogRureal, Error, TEXT("Script extensions rejected: invalid table."));
		return false;
	}

	for (int32 Index = 0; Index < Count; ++Index)
	{
		const Rureal::Interop::FRsScriptExtension& Extension = Extensions[Index];
		if (Extension.Size < static_cast<int32>(sizeof(Rureal::Interop::FRsScriptExtension))
			|| Extension.DataSize < 0
			|| Extension.OwnerPath == nullptr
			|| Extension.Data == nullptr
			|| Extension.Scope < static_cast<uint32>(Rureal::Interop::EScriptExtensionScope::Module)
			|| Extension.Scope > static_cast<uint32>(Rureal::Interop::EScriptExtensionScope::Property)
			|| Extension.Kind == 0)
		{
			UE_LOG(LogRureal, Error, TEXT("Script extension rejected: malformed record at index %d."), Index);
			return false;
		}

		if (Extension.Scope == static_cast<uint32>(Rureal::Interop::EScriptExtensionScope::Module)
			&& Extension.Kind == Rureal::Interop::ScriptExtensionKinds::ModuleInfo)
		{
			if (Extension.DataSize < static_cast<int32>(sizeof(Rureal::Interop::FRsModuleInfoExtension)))
			{
				UE_LOG(LogRureal, Error, TEXT("Script module-info extension rejected: payload too small."));
				return false;
			}
			const Rureal::Interop::FRsModuleInfoExtension* Info = static_cast<const Rureal::Interop::FRsModuleInfoExtension*>(Extension.Data);
			if (Info->SchemaVersion != 1 || Info->ModuleName == nullptr)
			{
				UE_LOG(LogRureal, Error, TEXT("Script module-info extension rejected: unsupported schema or missing name."));
				return false;
			}
		}
	}

	for (int32 Index = 0; Index < Count; ++Index)
	{
		const Rureal::Interop::FRsScriptExtension& Extension = Extensions[Index];
		ScriptExtensions.Add(Extension);

		if (Extension.Scope == static_cast<uint32>(Rureal::Interop::EScriptExtensionScope::Module)
			&& Extension.Kind == Rureal::Interop::ScriptExtensionKinds::ModuleInfo)
		{
			const Rureal::Interop::FRsModuleInfoExtension* Info = static_cast<const Rureal::Interop::FRsModuleInfoExtension*>(Extension.Data);
			UE_LOG(LogRureal, Log, TEXT("Script module info: %s version %s."),
				UTF8_TO_TCHAR(Info->ModuleName),
				Info->ModuleVersion != nullptr ? UTF8_TO_TCHAR(Info->ModuleVersion) : TEXT("<unknown>"));
		}
	}

	return true;
}

void FRurealRuntimeHost::EnsureScriptDelegates(UObject* Object)
{
	if (Object == nullptr)
	{
		return;
	}

	for (UClass* Class = Object->GetClass(); Class != nullptr; Class = Class->GetSuperClass())
	{
		FRsCompiledScriptClass* const* Compiled = CompiledClasses.Find(Class);
		if (Compiled != nullptr && *Compiled != nullptr)
		{
			BindDelegatesForObject(Object, (*Compiled)->Class);
			return;
		}
	}
}

void FRurealRuntimeHost::BindDelegatesForObject(UObject* Object, UClass* ScriptClass)
{
	if (Object == nullptr || ScriptClass == nullptr)
	{
		return;
	}

	const URsClass* RsScriptClass = Cast<URsClass>(ScriptClass);
	const FName ScriptName = RsScriptClass != nullptr
		? RsScriptClass->GetScriptClassName()
		: ScriptClass->GetFName();
	const TArray<FName>* Properties = DelegateImpls.Find(ScriptName);
	if (Properties == nullptr)
	{
		return;
	}

	for (const FName& PropertyName : *Properties)
	{
		FProperty* Property = FindFProperty<FProperty>(ScriptClass, PropertyName);
		UFunction* Function = ScriptClass->FindFunctionByName(PropertyName);
		if (Property == nullptr || Function == nullptr)
		{
			UE_LOG(LogRureal, Warning, TEXT("Script delegate '%s': missing property or function."), *PropertyName.ToString());
			continue;
		}

		FScriptDelegate ScriptDelegate;
		ScriptDelegate.BindUFunction(Object, PropertyName);
		uint8* Data = Property->ContainerPtrToValuePtr<uint8>(Object);

		if (FMulticastDelegateProperty* Multicast = CastField<FMulticastDelegateProperty>(Property))
		{
			const FMulticastScriptDelegate* Existing = Multicast->GetMulticastDelegate(Data);
			if (Existing != nullptr && Existing->Contains(ScriptDelegate))
			{
				continue;
			}

			Multicast->AddDelegate(ScriptDelegate, nullptr, Data);
			continue;
		}

		if (FDelegateProperty* Single = CastField<FDelegateProperty>(Property))
		{
			const FScriptDelegate* Existing = Single->GetPropertyValuePtr(Data);
			if (Existing == nullptr || !Existing->IsBound())
			{
				Single->SetPropertyValue(Data, ScriptDelegate);
			}
		}
	}
}

UFunction* FRurealRuntimeHost::FindScriptDelegate(const FName& DelegateName) const
{
	UFunction* const* Found = ScriptDelegates.Find(DelegateName);
	return Found != nullptr ? *Found : nullptr;
}

UClass* FRurealRuntimeHost::FindScriptInterface(const FName& InterfaceName) const
{
	UClass* const* Found = ScriptInterfaces.Find(InterfaceName);
	return Found != nullptr ? *Found : nullptr;
}

void FRurealRuntimeHost::RememberInterfaceProperty(FInterfaceProperty* Property, UClass* InterfaceClass)
{
	if (Property != nullptr && InterfaceClass != nullptr)
	{
		InterfaceProperties.Add(Property, InterfaceClass);
	}
}

UClass* FRurealRuntimeHost::FindInterfacePropertyClass(const FInterfaceProperty* Property) const
{
	const TWeakObjectPtr<UClass>* Found = InterfaceProperties.Find(const_cast<FInterfaceProperty*>(Property));
	return Found != nullptr ? Found->Get() : nullptr;
}

UEnum* FRurealRuntimeHost::FindScriptEnum(const FName& EnumName) const
{
	UEnum* const* Found = ScriptEnums.Find(EnumName);
	return Found != nullptr ? *Found : nullptr;
}

UScriptStruct* FRurealRuntimeHost::FindScriptStruct(const FName& StructName) const
{
	UScriptStruct* const* Found = ScriptStructs.Find(StructName);
	return Found != nullptr ? *Found : nullptr;
}

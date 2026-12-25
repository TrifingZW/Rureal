#include "Runtime/RsRuntimeHost.h"

#include "Binds/RsScriptAccess.h"
#include "Internal/RsRuntimeInternal.h"
#include "Runtime/RsDescriptorValidation.h"
#include "Runtime/RsObjectId.h"
#include "Types/RsFunction.h"
#include "Types/RsHandleRegistry.h"
#include "Rureal.h"

#include "UObject/Class.h"
#include "UObject/ObjectMacros.h"
#include "UObject/Package.h"
#include "UObject/ScriptDelegates.h"
#include "UObject/UObjectGlobals.h"
#include "UObject/Interface.h"
#include "UObject/UnrealType.h"

#include <cstddef>
#include <cstring>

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
using Rureal::Internal::ScriptDelegateHandlerName;
using Rureal::Internal::TypeTreeContainsContainer;
using Rureal::Internal::ValidateBorrowedTable;
using Rureal::Internal::ValidateScriptMetadataTable;
using Rureal::Internal::ERsMemberHandleKind;
using Rureal::Internal::ERsTypeHandleKind;
using Rureal::Internal::FRsHandleRegistry;
using Rureal::Internal::FRsMemberHandle;
using Rureal::Internal::FRsTypeHandle;
using Rureal::Internal::GetRsHandleRegistry;

static_assert(
	Rureal::Interop::TScriptPointerContracts<Rureal::Interop::FRsScriptExtension>::Num == 2,
	"extension pointer contract rows changed");
static_assert(
	Rureal::Interop::TScriptPointerContracts<Rureal::Interop::FRsModuleInfoExtension>::Num == 2,
	"module-info pointer contract rows changed");

namespace
{
	template <typename TDescriptor>
	bool ValidateScriptTypeDescriptorHeader(const TDescriptor* Descriptor)
	{
		Rureal::Interop::FRsScriptDescriptorHeader Header;
		return Rureal::Interop::TryReadScriptDescriptorHeader(Descriptor, Header);
	}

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
		if (ObjectPath.IsEmpty() || ObjectPath[0] != TEXT('/') || !ObjectPath.FindLastChar(TEXT('.'), Separator))
		{
			return false;
		}
		for (int32 Index = 0; Index < ObjectPath.Len(); ++Index)
		{
			if (FChar::IsControl(ObjectPath[Index]) || FChar::IsWhitespace(ObjectPath[Index]))
			{
				return false;
			}
		}
		return Separator > 0 && !ObjectPath.Left(Separator).IsEmpty()
			&& ObjectPath.Mid(Separator + 1).Equals(Name, ESearchCase::CaseSensitive);
	}

	/**
	 * 逐字节兼容字段在 Rust 侧的存储大小与对齐。
	 *
	 * 只有 Rust 原始数值类型才在引擎中有完全相同的字节表示。对象、接口与类
	 * 在 Rust 侧是宿主 id 句柄，字符串、名称、文本、软引用、容器、枚举与嵌套
	 * 结构体也各自使用不同的存储，因此它们都属于仅按字段名同步的类型。
	 */
	bool GetByteCompatibleFieldExtent(uint32 Kind, int32& OutSize, int32& OutAlignment)
	{
		switch (static_cast<Rureal::Interop::EScriptTypeKind>(Kind))
		{
		case Rureal::Interop::EScriptTypeKind::Int8:
		case Rureal::Interop::EScriptTypeKind::UInt8:
			OutSize = 1;
			OutAlignment = 1;
			return true;
		case Rureal::Interop::EScriptTypeKind::Int16:
		case Rureal::Interop::EScriptTypeKind::UInt16:
			OutSize = 2;
			OutAlignment = 2;
			return true;
		case Rureal::Interop::EScriptTypeKind::Int32:
		case Rureal::Interop::EScriptTypeKind::UInt32:
		case Rureal::Interop::EScriptTypeKind::Float:
			OutSize = 4;
			OutAlignment = 4;
			return true;
		case Rureal::Interop::EScriptTypeKind::Int64:
		case Rureal::Interop::EScriptTypeKind::UInt64:
		case Rureal::Interop::EScriptTypeKind::Double:
			OutSize = 8;
			OutAlignment = 8;
			return true;
		default:
			return false;
		}
	}

	/** 字段的 Rust 内存表示是否与引擎属性逐字节兼容。 */
	bool IsByteCompatibleFieldKind(uint32 Kind)
	{
		int32 Size = 0;
		int32 Alignment = 0;
		return GetByteCompatibleFieldExtent(Kind, Size, Alignment);
	}

	/**
	 * 校验描述符自身的 Rust 布局声明；不接触任何引擎结构体。
	 *
	 * 只有逐字节兼容的布局才约束偏移：其余结构体按字段名同步，其 Rust 存储
	 * （String、Vec 等）本来就不对应引擎表示。非法尺寸、对齐、越界或重叠的
	 * 偏移在任何结构体变更之前就被拒绝。
	 */
	bool ValidateScriptStructLayoutClaim(
		const Rureal::Interop::FRsScriptStructDescriptor& Descriptor,
		int32 FieldCount,
		bool bByteCompatibleLayout,
		const FString& StructName)
	{
		const int32 StructSize = Descriptor.StructSize;
		const int32 StructAlign = Descriptor.StructAlign;
		if (StructSize < 0 || StructAlign < 0)
		{
			UE_LOG(LogRureal, Error,
				TEXT("Script struct '%s': invalid Rust layout (size %d, alignment %d)."),
				*StructName, StructSize, StructAlign);
			return false;
		}

		// 旧描述符与仅按字段同步的结构体可以省略整个镜像布局声明。
		if (StructSize == 0 && StructAlign == 0)
		{
			return true;
		}

		if (StructAlign <= 0 || !FMath::IsPowerOfTwo(StructAlign))
		{
			UE_LOG(LogRureal, Error,
				TEXT("Script struct '%s': Rust alignment %d is not a positive power of two."),
				*StructName, StructAlign);
			return false;
		}
		if (StructSize % StructAlign != 0)
		{
			UE_LOG(LogRureal, Error,
				TEXT("Script struct '%s': Rust size %d is not a multiple of its %d-byte alignment."),
				*StructName, StructSize, StructAlign);
			return false;
		}

		if (!bByteCompatibleLayout)
		{
			return true;
		}
		if (FieldCount > 0 && StructSize <= 0)
		{
			UE_LOG(LogRureal, Error,
				TEXT("Script struct '%s': Rust layout claims %d field(s) but no storage."),
				*StructName, FieldCount);
			return false;
		}

		TArray<TPair<int32, int32>> Ranges;
		Ranges.Reserve(FieldCount);
		for (int32 Index = 0; Index < FieldCount; ++Index)
		{
			const Rureal::Interop::FRsScriptStructFieldDescriptor& Field = Descriptor.Fields[Index];
			int32 FieldSize = 0;
			int32 FieldAlignment = 0;
			if (!GetByteCompatibleFieldExtent(Field.Kind, FieldSize, FieldAlignment))
			{
				continue;
			}

			const FString FieldName = Field.Name != nullptr ? FString(UTF8_TO_TCHAR(Field.Name)) : FString();
			if (Field.Offset < 0 || Field.Offset % FieldAlignment != 0)
			{
				UE_LOG(LogRureal, Error,
					TEXT("Script struct '%s' field %d ('%s'): Rust offset %d is not aligned to %d bytes."),
					*StructName, Index, *FieldName, Field.Offset, FieldAlignment);
				return false;
			}
			if (static_cast<int64>(Field.Offset) + FieldSize > StructSize)
			{
				UE_LOG(LogRureal, Error,
					TEXT("Script struct '%s' field %d ('%s'): Rust offset %d with %d byte(s) exceeds the %d-byte Rust struct."),
					*StructName, Index, *FieldName, Field.Offset, FieldSize, StructSize);
				return false;
			}
			Ranges.Emplace(Field.Offset, Field.Offset + FieldSize);
		}

		Ranges.Sort([](const TPair<int32, int32>& Left, const TPair<int32, int32>& Right)
		{
			return Left.Key < Right.Key;
		});
		for (int32 Index = 1; Index < Ranges.Num(); ++Index)
		{
			if (Ranges[Index].Key < Ranges[Index - 1].Value)
			{
				UE_LOG(LogRureal, Error,
					TEXT("Script struct '%s': Rust field ranges overlap at offset %d."),
					*StructName, Ranges[Index].Key);
				return false;
			}
		}
		return true;
	}

	/**
	 * 比较链接后的引擎布局与描述符声明的 Rust 镜像布局。
	 *
	 * 仅在声明了镜像布局且所有字段逐字节兼容时调用；仅按字段同步的结构体
	 * 不能套用逐字节契约。
	 */
	bool ValidateScriptStructLayout(
		const URsScriptStruct& Struct,
		const Rureal::Interop::FRsScriptStructDescriptor& Descriptor,
		const TArray<FProperty*>& Properties,
		const FString& StructName)
	{
		const int32 ActualSize = Struct.GetStructureSize();
		const int32 ActualAlignment = Struct.GetMinAlignment();
		bool bValid = true;

		if (ActualSize != Descriptor.StructSize)
		{
			UE_LOG(LogRureal, Error,
				TEXT("Script struct '%s': engine layout is %d byte(s) but the Rust mirror is %d byte(s); use #[repr(C)] with matching field types."),
				*StructName, ActualSize, Descriptor.StructSize);
			bValid = false;
		}
		if (ActualAlignment != Descriptor.StructAlign)
		{
			UE_LOG(LogRureal, Error,
				TEXT("Script struct '%s': engine alignment is %d but the Rust mirror alignment is %d."),
				*StructName, ActualAlignment, Descriptor.StructAlign);
			bValid = false;
		}

		for (int32 Index = 0; Index < Descriptor.FieldCount; ++Index)
		{
			const Rureal::Interop::FRsScriptStructFieldDescriptor& Field = Descriptor.Fields[Index];
			const FString FieldName = Field.Name != nullptr ? FString(UTF8_TO_TCHAR(Field.Name)) : FString();
			if (!Properties.IsValidIndex(Index) || Properties[Index] == nullptr)
			{
				UE_LOG(LogRureal, Error,
					TEXT("Script struct '%s': field %d ('%s') has no linked engine property."),
					*StructName, Index, *FieldName);
				bValid = false;
				continue;
			}

			const FProperty* Property = Properties[Index];
			if (Property->GetOffset_ForInternal() != Field.Offset)
			{
				UE_LOG(LogRureal, Error,
					TEXT("Script struct '%s': field '%s' is at engine offset %d but the Rust mirror offset is %d."),
					*StructName, *FieldName, Property->GetOffset_ForInternal(), Field.Offset);
				bValid = false;
			}

			int32 FieldSize = 0;
			int32 FieldAlignment = 0;
			if (GetByteCompatibleFieldExtent(Field.Kind, FieldSize, FieldAlignment)
				&& (Property->GetSize() != FieldSize || Property->GetMinAlignment() != FieldAlignment))
			{
				UE_LOG(LogRureal, Error,
					TEXT("Script struct '%s': field '%s' stores %d byte(s) at alignment %d but the Rust mirror field stores %d byte(s) at alignment %d."),
					*StructName, *FieldName, Property->GetSize(), Property->GetMinAlignment(), FieldSize, FieldAlignment);
				bValid = false;
			}
		}
		return bValid;
	}

	/** 在重建之前释放脚本结构体已生成的成员。 */
	void PurgeScriptStruct(UStruct* Struct)
	{
		if (Struct == nullptr)
		{
			return;
		}

		Struct->DestroyChildPropertiesAndResetPropertyLinks();
		Struct->PropertyLink = nullptr;
		Struct->DestructorLink = nullptr;
		Struct->ChildProperties = nullptr;
		Struct->Children = nullptr;
		Struct->PropertiesSize = 0;
		Struct->RefLink = nullptr;
		Struct->SetSuperStruct(nullptr);
		Struct->Script.Empty();
		Struct->MinAlignment = 0;
		Struct->ScriptAndPropertyObjectReferences.Empty();
	}

	// Leave referenced layouts intact, but stop ordinary UE path/short-name lookup
	// from rediscovering an object that is no longer in the host registry.
	void QuarantineFailedType(UField* Field)
	{
		const FString OriginalPath = Field->GetPathName();
		if (UEnum* Enum = Cast<UEnum>(Field))
		{
			Enum->RemoveNamesFromPrimaryList();
		}
		UPackage* TransientPackage = GetTransientPackage();
		const FString QuarantineName = MakeUniqueObjectName(
			TransientPackage, Field->GetClass(), FName(TEXT("RurealFailedEntry"))).ToString();
		// The user-defined enum rename hook rebuilds its enumerators. Quarantine must preserve them.
		if (!Field->UObject::Rename(*QuarantineName, TransientPackage, REN_DontCreateRedirectors | REN_NonTransactional | REN_DoNotDirty))
		{
			UE_LOG(LogRureal, Error, TEXT("Failed to quarantine reflected type '%s'; UE lookups may still find it."), *OriginalPath);
			return;
		}
		Field->ClearFlags(RF_Public | RF_Standalone);
		Field->SetFlags(RF_Transient);
		// Do not unroot/mark garbage: classes, Blueprints, and C++ may already
		// reference these fields. Keep the quarantined generation until exit.
	}

	/** Pre-validates a member before any UE object is created or mutated. */
	bool CanCreateReferencedProperty(
		const ANSICHAR* Name,
		uint32 Kind,
		const ANSICHAR* TypePath,
		const Rureal::Interop::FRsScriptTypeDescriptor* TypeTree,
		const FString& Context)
	{
		const FString PropertyName = Name != nullptr ? FString(UTF8_TO_TCHAR(Name)) : FString();
		if (PropertyName.IsEmpty())
		{
			UE_LOG(LogRureal, Error, TEXT("%s: empty member name."), *Context);
			return false;
		}

		if (Rureal::Interop::ScriptTypeRules::TraitsFor(Kind) == 0
			|| (TypeTree != nullptr && TypeTree->Kind != Kind))
		{
			UE_LOG(LogRureal, Error, TEXT("%s: member '%s' has unsupported type %u or a mismatched type tree."),
				*Context, *PropertyName, Kind);
			return false;
		}
		const FString MemberLabel = FString::Printf(TEXT("member '%s'"), *PropertyName);
		if (!Rureal::Internal::DescriptorValidation::ValidateFlatTypeDescriptor(
			Kind, TypePath, 0, nullptr, 0, nullptr, 0, nullptr, TypeTree, Context, *MemberLabel, false))
		{
			return false;
		}

		FProperty* Temp = TypeTree != nullptr
			? CreateScriptPropertyFromType(GetTransientPackage(), FName(*PropertyName), TypeTree)
			: CreateScriptProperty(GetTransientPackage(), FName(*PropertyName), Kind, TypePath);
		if (Temp == nullptr)
		{
			UE_LOG(LogRureal, Error, TEXT("%s: member '%s' has unsupported type %u."), *Context, *PropertyName, Kind);
			return false;
		}
		delete Temp;
		return true;
	}
}

bool FRurealRuntimeHost::CanRegisterAncillaryTypes() const
{
	return IsInGameThread() && !bRollingBackEntry;
}

void FRurealRuntimeHost::NotifyAncillaryTypeRegistered(UField* Field, ENotifyRegistrationType Type)
{
	if (EntryReflection != nullptr)
	{
		// NotifyRegistrationEvent can publish to the async loader's script import
		// store, which is independent of the UObject name hash.
		EntryReflection->LoaderNotifications.Emplace(Field, Type);
	}
	else
	{
		NotifyScriptTypeRegistered(Field, Type);
	}
}

void FRurealRuntimeHost::PublishEntryReflection(FEntryReflection& Reflection)
{
	for (const auto& Notification : Reflection.LoaderNotifications)
	{
		NotifyScriptTypeRegistered(Notification.Key, Notification.Value);
	}
	for (const auto& Pair : Reflection.DelegateImpls)
	{
		TArray<FName>& Properties = DelegateImpls.FindOrAdd(Pair.Key);
		for (const FName PropertyName : Pair.Value)
		{
			Properties.AddUnique(PropertyName);
		}
		RefreshScriptDelegateBindings(Pair.Key);
	}
	for (URsClass* Class : Reflection.ScriptClassPublications)
	{
		PublishScriptClass(Class);
	}
}

void FRurealRuntimeHost::RollbackEntryReflection(const FEntryReflection& Reflection)
{
	InterfaceProperties = Reflection.PreviousInterfaceProperties;
	for (int32 Index = Reflection.Types.Num() - 1; Index >= 0; --Index)
	{
		const FEntryReflection::FType& Entry = Reflection.Types[Index];
		UField* Field = Entry.Field;
		const FName Name = Entry.Name;
		Rureal::Internal::GetRsHandleRegistry(this).RemoveTypesByReflectionObject(Field);
		if (Entry.bReused)
		{
			// Hot reload rebuilds in place. Neither the old layout nor any loader
			// import registered by a previous generation can be restored here.
			UE_LOG(LogRureal, Warning, TEXT("Failed entry rebuilt '%s' in place; old UE references and loader imports may still reach it."), *Field->GetPathName());
		}
		if (Cast<UEnum>(Field) != nullptr)
		{
			ScriptEnums.Remove(Name);
		}
		else if (Cast<UScriptStruct>(Field) != nullptr)
		{
			ScriptStructs.Remove(Name);
		}
		else if (Cast<UClass>(Field) != nullptr)
		{
			ScriptInterfaces.Remove(Name);
		}
		else
		{
			check(Field->IsA<UFunction>());
			ScriptDelegates.Remove(Name);
		}
		QuarantineFailedType(Field);
	}
}

URsClass* FRurealRuntimeHost::FindScriptClass(const FName& ClassName) const
{
	URsClass* const* Found = ScriptClasses.Find(ClassName);
	return Found != nullptr ? *Found : nullptr;
}

bool FRurealRuntimeHost::RegisterScriptEnum(const Rureal::Interop::FRsScriptEnumDescriptor* Descriptor)
{
	if (!CanRegisterAncillaryTypes())
	{
		return false;
	}
	if (!ValidateScriptTypeDescriptorHeader(Descriptor))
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

	const FString Context = FString::Printf(TEXT("Script enum '%s'"), *EnumName);
	const FString CanonicalPath = Descriptor->Path != nullptr && Descriptor->Path[0] != '\0'
		? FString(UTF8_TO_TCHAR(Descriptor->Path))
		: FString::Printf(TEXT("/Script/RurealGenerated.%s"), *EnumName);
	{
		FRsTypeHandle ExistingHandle;
		if (GetRsHandleRegistry(this).FindTypeByPath(CanonicalPath, ExistingHandle))
		{
			UE_LOG(LogRureal, Error, TEXT("Script enum '%s' rejected: duplicate canonical type path '%s' conflicts with '%s' (module '%s')."),
				*EnumName, *CanonicalPath, *ExistingHandle.ShortName, *ExistingHandle.ModuleName);
			return false;
		}
	}
	if (!ValidateScriptMetadataTable(Descriptor->Metadata, Descriptor->MetadataCount, Context))
	{
		return false;
	}

	const int32 ValueCount = Descriptor->ValueCount;
	if (ValueCount <= 0 || Descriptor->Values == nullptr)
	{
		UE_LOG(LogRureal, Error, TEXT("Script enum '%s': missing value table."), *EnumName);
		return false;
	}
	TSet<FName> EnumValueNames;
	TSet<int64> EnumValues;
	for (int32 Index = 0; Index < ValueCount; ++Index)
	{
		const auto& Value = Descriptor->Values[Index];
		const FString ValueContext = FString::Printf(TEXT("%s value %d"), *Context, Index);
		if (!ValidateScriptMetadataTable(Value.Metadata, Value.MetadataCount, ValueContext))
		{
			return false;
		}
		if (Value.Name == nullptr || Value.Name[0] == '\0' || Value.Value < 0 || Value.Value > MAX_uint8)
		{
			UE_LOG(LogRureal, Error, TEXT("Script enum '%s': invalid name or Blueprint byte discriminant (0..=255) at index %d."), *EnumName, Index);
			return false;
		}

		const FName ValueName(UTF8_TO_TCHAR(Value.Name));
		if (ValueName.IsNone() || EnumValueNames.Contains(ValueName) || EnumValues.Contains(Value.Value))
		{
			UE_LOG(LogRureal, Error, TEXT("Script enum '%s': duplicate value name or discriminant at index %d."), *EnumName, Index);
			return false;
		}
		EnumValueNames.Add(ValueName);
		EnumValues.Add(Value.Value);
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
	TMap<FName, FText> DisplayNames;
	for (int32 Index = 0; Index < ValueCount; ++Index)
	{
		const Rureal::Interop::FRsScriptEnumValueDescriptor& Value = Descriptor->Values[Index];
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
		UEnum::EUnderlyingType::uint8,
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
	FRsTypeHandle TypeHandle;
	FString HandleError;
	if (!GetRsHandleRegistry(this).RegisterType(CanonicalPath, EnumName, ERsTypeHandleKind::Enum, NewEnum, TypeHandle, HandleError))
	{
		UE_LOG(LogRureal, Error, TEXT("Script enum '%s' rejected: %s"), *EnumName, *HandleError);
		QuarantineFailedType(NewEnum);
		return false;
	}
	for (int32 Index = 0; Index < ValueCount; ++Index)
	{
		const ANSICHAR* ValueName = Descriptor->Values[Index].Name;
		FRsMemberHandle MemberHandle;
		if (!GetRsHandleRegistry(this).RegisterMember(TypeHandle.TypeId, FString(UTF8_TO_TCHAR(ValueName)),
			ERsMemberHandleKind::Field, MemberHandle, HandleError))
		{
			UE_LOG(LogRureal, Error, TEXT("Script enum '%s' rejected: %s"), *EnumName, *HandleError);
			GetRsHandleRegistry(this).RemoveType(TypeHandle.TypeId);
			QuarantineFailedType(NewEnum);
			return false;
		}
	}
	NotifyAncillaryTypeRegistered(NewEnum, ENotifyRegistrationType::NRT_Enum);
	NewEnum->AddToRoot();
	ScriptEnums.Add(FName(*EnumName), NewEnum);
	if (EntryReflection != nullptr)
	{
		EntryReflection->Types.Add({FName(*EnumName), NewEnum, ExistingEnum == NewEnum});
	}

	UE_LOG(LogRureal, Log, TEXT("Script enum registered: %s (%d value(s))."), *EnumName, Entries.Num());
	return true;
}

bool FRurealRuntimeHost::RegisterScriptStruct(const Rureal::Interop::FRsScriptStructDescriptor* Descriptor)
{
	if (!CanRegisterAncillaryTypes())
	{
		return false;
	}
	if (!ValidateScriptTypeDescriptorHeader(Descriptor))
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

	const FString Context = FString::Printf(TEXT("Script struct '%s'"), *StructName);
	if (!ValidateBorrowedTable(Descriptor->FieldCount, Descriptor->Fields, Context, TEXT("field table"))
		|| !ValidateScriptMetadataTable(Descriptor->Metadata, Descriptor->MetadataCount, Context))
	{
		return false;
	}
	const int32 FieldCount = Descriptor->FieldCount;

	// Reject incomplete descriptors before retiring frames or mutating the struct.
	TSet<FName> FieldNames;
	for (int32 Index = 0; Index < FieldCount; ++Index)
	{
		const Rureal::Interop::FRsScriptStructFieldDescriptor& Field = Descriptor->Fields[Index];
		const FString FieldContext = FString::Printf(TEXT("%s field %d"), *Context, Index);
		if (!ValidateScriptMetadataTable(Field.Metadata, Field.MetadataCount, FieldContext))
		{
			return false;
		}
		const FString FieldName = Field.Name != nullptr ? FString(UTF8_TO_TCHAR(Field.Name)) : FString();
		const FName FieldKey(*FieldName);
		if (FieldName.IsEmpty() || FieldKey.IsNone() || FieldNames.Contains(FieldKey))
		{
			UE_LOG(LogRureal, Error, TEXT("Script struct '%s': empty or duplicate field name at index %d."), *StructName, Index);
			return false;
		}
		if (Rureal::Internal::HasUnsupportedWideIntegerDefault(Field.Kind, Field.DefaultValue, Field.DefaultString))
		{
			UE_LOG(LogRureal, Error,
				TEXT("Script struct '%s': field '%s' has an unsupported i64/u64 default; omit it for implicit zero."),
				*StructName, *FieldName);
			return false;
		}
		FieldNames.Add(FieldKey);
	}
	for (int32 Index = 0; Index < FieldCount; ++Index)
	{
		const Rureal::Interop::FRsScriptStructFieldDescriptor& Field = Descriptor->Fields[Index];
		if (!CanCreateReferencedProperty(
			Field.Name, Field.Kind, Field.TypePath, Field.TypeTree,
			FString::Printf(TEXT("Script struct '%s' field %d"), *StructName, Index)))
		{
			return false;
		}
	}

	const FString CanonicalPath = Descriptor->Path != nullptr && Descriptor->Path[0] != '\0'
		? FString(UTF8_TO_TCHAR(Descriptor->Path))
		: FString::Printf(TEXT("/Script/RurealGenerated.%s"), *StructName);
	{
		FRsTypeHandle ExistingHandle;
		if (GetRsHandleRegistry(this).FindTypeByPath(CanonicalPath, ExistingHandle))
		{
			UE_LOG(LogRureal, Error, TEXT("Script struct '%s' rejected: duplicate canonical type path '%s' conflicts with '%s' (module '%s')."),
				*StructName, *CanonicalPath, *ExistingHandle.ShortName, *ExistingHandle.ModuleName);
			return false;
		}
	}

	// 逐字节镜像契约只有在描述符声明了布局、且所有字段在 Rust 侧与引擎属性具有
	// 相同表示时才适用；其余结构体按字段名同步。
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

	const bool bHasMirrorLayout = Descriptor->StructSize > 0 || Descriptor->StructAlign > 0;
	if (!ValidateScriptStructLayoutClaim(*Descriptor, FieldCount, bByteCompatibleLayout, StructName))
	{
		return false;
	}

	// Rebuilding a struct in place can change the layout that an owned frame's
	// detached field describes. Retire those frames before touching the struct.
	Rureal::Script::ResetScriptPropertyCache();

	for (int32 Index = 0; Index < FieldCount; ++Index)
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

	// 在任何结构体变更之前建好整张属性表：任一字段失败都会删除本代已分配的属性，
	// 并保留先前已注册的布局不变。
	TArray<FProperty*> Properties;
	Properties.Reserve(FieldCount);
	for (int32 Index = 0; Index < FieldCount; ++Index)
	{
		const Rureal::Interop::FRsScriptStructFieldDescriptor& Field = Descriptor->Fields[Index];
		const FString FieldName = Field.Name != nullptr ? FString(UTF8_TO_TCHAR(Field.Name)) : FString();
		if (FieldName.IsEmpty())
		{
			continue;
		}

		FProperty* Property = Field.TypeTree != nullptr
			? CreateScriptPropertyFromType(NewStruct, FName(*FieldName), Field.TypeTree)
			: CreateScriptProperty(NewStruct, FName(*FieldName), Field.Kind, Field.TypePath);
		if (Property == nullptr)
		{
			UE_LOG(LogRureal, Error, TEXT("Script struct '%s': field '%s' has unsupported type %u."), *StructName, *FieldName, Field.Kind);
			for (FProperty* Created : Properties)
			{
				delete Created;
			}
			return false;
		}

		Properties.Add(Property);

		ApplyScriptPropertyFlags(Property, Field.Flags);
		ApplyScriptPropertyMetadata(
			Property,
			FString::Printf(TEXT("Rureal|%s"), *StructName),
			FString::Printf(TEXT("Rust struct field '%s' on '%s'."), *FieldName, *StructName));
		ApplyScriptMetadata(Property, Field.Metadata, Field.MetadataCount);
	}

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
		case Rureal::Interop::EScriptTypeKind::UInt32:
		case Rureal::Interop::EScriptTypeKind::Float:
		case Rureal::Interop::EScriptTypeKind::Double:
		case Rureal::Interop::EScriptTypeKind::Bool:
		case Rureal::Interop::EScriptTypeKind::UInt8:
		case Rureal::Interop::EScriptTypeKind::Int16:
		case Rureal::Interop::EScriptTypeKind::UInt16:
		case Rureal::Interop::EScriptTypeKind::Int8:
		case Rureal::Interop::EScriptTypeKind::Enum:
			NumericDefaults.Add(FieldName, Field.DefaultValue);
			break;
		case Rureal::Interop::EScriptTypeKind::String:
		case Rureal::Interop::EScriptTypeKind::Name:
		case Rureal::Interop::EScriptTypeKind::Text:
		case Rureal::Interop::EScriptTypeKind::Utf8String:
		case Rureal::Interop::EScriptTypeKind::SoftObject:
		case Rureal::Interop::EScriptTypeKind::SoftClass:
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

	// 引擎按属性链接结果计算大小、对齐与偏移；镜像必须与 Rust 声明完全一致，
	// 否则按字节拷贝会读写错误的内存。
	if (bHasMirrorLayout && bByteCompatibleLayout
		&& !ValidateScriptStructLayout(*NewStruct, *Descriptor, Properties, StructName))
	{
		// 不把不匹配的属性链留在名字下：清空结构体并从宿主注册表移除。
		PurgeScriptStruct(NewStruct);
		NewStruct->Bind();
		NewStruct->StaticLink(true);
		NewStruct->InitializeScriptStruct();
		if (UScriptStruct** Registered = ScriptStructs.Find(FName(*StructName));
			Registered != nullptr && *Registered == NewStruct)
		{
			ScriptStructs.Remove(FName(*StructName));
		}
		return false;
	}

	NewStruct->InitializeScriptStruct();

	ApplyScriptTypeMetadata(
		NewStruct,
		StructName,
		TEXT("Rureal"),
		FString::Printf(TEXT("Rust struct '%s'."), *StructName),
		true);
	ApplyScriptMetadata(NewStruct, Descriptor->Metadata, Descriptor->MetadataCount);
	FRsTypeHandle TypeHandle;
	FString HandleError;
	if (!GetRsHandleRegistry(this).RegisterType(CanonicalPath, StructName, ERsTypeHandleKind::Struct, NewStruct, TypeHandle, HandleError))
	{
		UE_LOG(LogRureal, Error, TEXT("Script struct '%s' rejected: %s"), *StructName, *HandleError);
		QuarantineFailedType(NewStruct);
		return false;
	}
	for (int32 Index = 0; Index < FieldCount; ++Index)
	{
		const ANSICHAR* FieldName = Descriptor->Fields[Index].Name;
		FRsMemberHandle MemberHandle;
		if (FieldName == nullptr || FieldName[0] == '\0'
			|| !GetRsHandleRegistry(this).RegisterMember(TypeHandle.TypeId, FString(UTF8_TO_TCHAR(FieldName)),
				ERsMemberHandleKind::Field, MemberHandle, HandleError))
		{
			UE_LOG(LogRureal, Error, TEXT("Script struct '%s' rejected: %s"), *StructName, *HandleError);
			GetRsHandleRegistry(this).RemoveType(TypeHandle.TypeId);
			QuarantineFailedType(NewStruct);
			return false;
		}
	}
	NotifyAncillaryTypeRegistered(NewStruct, ENotifyRegistrationType::NRT_Struct);
	NewStruct->AddToRoot();
	ScriptStructs.Add(FName(*StructName), NewStruct);
	if (EntryReflection != nullptr)
	{
		EntryReflection->Types.Add({FName(*StructName), NewStruct, ExistingStruct == NewStruct});
	}

	UE_LOG(LogRureal, Log, TEXT("Script struct registered: %s (%d field(s), %d bytes)."), *StructName, Properties.Num(), NewStruct->GetStructureSize());
	return true;
}

bool FRurealRuntimeHost::RegisterScriptInterface(const Rureal::Interop::FRsScriptInterfaceDescriptor* Descriptor)
{
	if (!CanRegisterAncillaryTypes())
	{
		return false;
	}
	if (!ValidateScriptTypeDescriptorHeader(Descriptor))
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

	if ((Descriptor->Flags & ~Rureal::Internal::DescriptorValidation::KnownInterfaceFlags) != 0)
	{
		UE_LOG(LogRureal, Error, TEXT("Script interface '%s': unknown interface flags 0x%x (expected mask 0x%x)."),
			*InterfaceName, Descriptor->Flags, Rureal::Internal::DescriptorValidation::KnownInterfaceFlags);
		return false;
	}
	const FString Context = FString::Printf(TEXT("Script interface '%s'"), *InterfaceName);
	const FString CanonicalPath = Descriptor->Path != nullptr && Descriptor->Path[0] != '\0'
		? FString(UTF8_TO_TCHAR(Descriptor->Path))
		: FString::Printf(TEXT("/Script/RurealGenerated.%s"), *InterfaceName);
	{
		FRsTypeHandle ExistingHandle;
		if (GetRsHandleRegistry(this).FindTypeByPath(CanonicalPath, ExistingHandle))
		{
			UE_LOG(LogRureal, Error, TEXT("Script interface '%s' rejected: duplicate canonical type path '%s' conflicts with '%s' (module '%s')."),
				*InterfaceName, *CanonicalPath, *ExistingHandle.ShortName, *ExistingHandle.ModuleName);
			return false;
		}
	}
	if (!ValidateBorrowedTable(Descriptor->FunctionCount, Descriptor->Functions, Context, TEXT("function table"))
		|| !ValidateScriptMetadataTable(Descriptor->Metadata, Descriptor->MetadataCount, Context))
	{
		return false;
	}
	const int32 FunctionCount = Descriptor->FunctionCount;
	TSet<FName> InterfaceFunctionNames;
	for (int32 Index = 0; Index < FunctionCount; ++Index)
	{
		const Rureal::Interop::FRsScriptFunctionDescriptor& Function = Descriptor->Functions[Index];
		const FString FunctionName = Function.Name != nullptr ? FString(UTF8_TO_TCHAR(Function.Name)) : FString();
		const FName FunctionKey(*FunctionName);
		if (FunctionName.IsEmpty() || FunctionKey.IsNone() || InterfaceFunctionNames.Contains(FunctionKey))
		{
			UE_LOG(LogRureal, Error, TEXT("Script interface '%s': empty or duplicate function name at index %d."), *InterfaceName, Index);
			return false;
		}
		InterfaceFunctionNames.Add(FunctionKey);

		const FString FunctionContext = FString::Printf(TEXT("%s function '%s'"), *Context, *FunctionName);
		if ((Function.Flags & ~Rureal::Internal::DescriptorValidation::KnownFunctionFlags) != 0)
		{
			UE_LOG(LogRureal, Error, TEXT("%s: unknown function flags 0x%x (expected mask 0x%x)."),
				*FunctionContext, Function.Flags, Rureal::Internal::DescriptorValidation::KnownFunctionFlags);
			return false;
		}
		if (!ValidateBorrowedTable(Function.ParamCount, Function.Params, FunctionContext, TEXT("parameter table"))
			|| !ValidateScriptMetadataTable(Function.Metadata, Function.MetadataCount, FunctionContext))
		{
			return false;
		}
		constexpr uint32 WithValidationFlag =
			static_cast<uint32>(Rureal::Interop::EScriptFunctionFlags::WithValidation);
		if (((Function.Flags & WithValidationFlag) != 0) != (Function.Validate != nullptr))
		{
			UE_LOG(LogRureal, Error, TEXT("%s: the validation callback must be present exactly when WithValidation is declared."),
				*FunctionContext);
			return false;
		}

		const int32 ParamCount = Function.ParamCount;
		if (ParamCount < 0 || (ParamCount > 0 && Function.Params == nullptr))
		{
			UE_LOG(LogRureal, Error, TEXT("Script interface '%s': invalid parameter table for function '%s'."), *InterfaceName, *FunctionName);
			return false;
		}

		TSet<FName> ParamNames;
		bool bHasReturn = false;
		for (int32 ParamIndex = 0; ParamIndex < ParamCount; ++ParamIndex)
		{
			const Rureal::Interop::FRsScriptParamDescriptor& Param = Function.Params[ParamIndex];
			const FString ParamName = Param.Name != nullptr ? FString(UTF8_TO_TCHAR(Param.Name)) : FString();
			const FName ParamKey(*ParamName);
			const bool bReturn = (Param.Flags & static_cast<uint32>(Rureal::Interop::EScriptParamFlags::Return)) != 0;
			if (!Rureal::Internal::DescriptorValidation::IsValidParamDirectionFlags(Param.Flags))
			{
				UE_LOG(LogRureal, Error, TEXT("%s: invalid direction flags 0x%x at parameter index %d."),
					*FunctionContext, Param.Flags, ParamIndex);
				return false;
			}
			if (ParamName.IsEmpty() || ParamKey.IsNone() || ParamNames.Contains(ParamKey) || (bReturn && bHasReturn))
			{
				UE_LOG(LogRureal, Error, TEXT("Script interface '%s' function '%s': invalid or duplicate parameter at index %d."),
					*InterfaceName, *FunctionName, ParamIndex);
				return false;
			}
			ParamNames.Add(ParamKey);
			bHasReturn |= bReturn;
			const FString ParamContext = FString::Printf(TEXT("%s parameter %d"), *FunctionContext, ParamIndex);
			if (!ValidateScriptMetadataTable(Param.Metadata, Param.MetadataCount, ParamContext))
			{
				return false;
			}
			if ((Rureal::Interop::ScriptTypeRules::TraitsFor(Param.Kind) & Rureal::Interop::ScriptTypeRules::FlatSignature) == 0)
			{
				UE_LOG(LogRureal, Error, TEXT("Script interface '%s' function '%s': unsupported signature type %u."),
					*InterfaceName, *FunctionName, Param.Kind);
				return false;
			}
			if (!CanCreateReferencedProperty(Param.Name, Param.Kind, Param.TypePath, Param.TypeTree,
				FString::Printf(TEXT("Script interface '%s' function '%s'"), *InterfaceName, *FunctionName)))
			{
				return false;
			}
		}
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

	const uint32 OutFlag = static_cast<uint32>(Rureal::Interop::EScriptParamFlags::Out);
	const uint32 ReturnFlag = static_cast<uint32>(Rureal::Interop::EScriptParamFlags::Return);
	const uint32 ReferenceFlag = static_cast<uint32>(Rureal::Interop::EScriptParamFlags::Reference);
	const uint32 ConstFlag = static_cast<uint32>(Rureal::Interop::EScriptParamFlags::Const);

	for (int32 Index = 0; Index < FunctionCount; ++Index)
	{
		const Rureal::Interop::FRsScriptFunctionDescriptor& FunctionDescriptor = Descriptor->Functions[Index];
		const FString FunctionName = FunctionDescriptor.Name != nullptr ? FString(UTF8_TO_TCHAR(FunctionDescriptor.Name)) : FString();
		if (FunctionName.IsEmpty())
		{
			NewInterface->PurgeClass(true);
			QuarantineFailedType(NewInterface);
			return false;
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
				NewInterface->PurgeClass(true);
				QuarantineFailedType(NewInterface);
				return false;
			}

			FProperty* ParamProperty = ParamDescriptor.TypeTree != nullptr
				? CreateScriptPropertyFromType(NewFunction, FName(*ParamName), ParamDescriptor.TypeTree)
				: CreateScriptProperty(NewFunction, FName(*ParamName), ParamDescriptor.Kind, ParamDescriptor.TypePath);
			if (ParamProperty == nullptr)
			{
				UE_LOG(LogRureal, Error,
					TEXT("Script interface '%s' function '%s': failed to create parameter '%s' property."),
					*InterfaceName, *FunctionName, *ParamName);
				NewInterface->PurgeClass(true);
				QuarantineFailedType(NewInterface);
				return false;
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
			else if ((ParamDescriptor.Flags & ConstFlag) != 0)
			{
				ParamProperty->PropertyFlags |= CPF_ConstParm;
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
		NotifyAncillaryTypeRegistered(NewFunction, ENotifyRegistrationType::NRT_Struct);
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
	FRsTypeHandle TypeHandle;
	FString HandleError;
	if (!GetRsHandleRegistry(this).RegisterType(CanonicalPath, InterfaceName, ERsTypeHandleKind::Interface, NewInterface, TypeHandle, HandleError))
	{
		UE_LOG(LogRureal, Error, TEXT("Script interface '%s' rejected: %s"), *InterfaceName, *HandleError);
		NewInterface->PurgeClass(true);
		QuarantineFailedType(NewInterface);
		return false;
	}
	for (int32 Index = 0; Index < FunctionCount; ++Index)
	{
		const ANSICHAR* FunctionName = Descriptor->Functions[Index].Name;
		FRsMemberHandle MemberHandle;
		if (FunctionName == nullptr || FunctionName[0] == '\0'
			|| !GetRsHandleRegistry(this).RegisterMember(TypeHandle.TypeId, FString(UTF8_TO_TCHAR(FunctionName)),
				ERsMemberHandleKind::Function, MemberHandle, HandleError))
		{
			UE_LOG(LogRureal, Error, TEXT("Script interface '%s' rejected: %s"), *InterfaceName, *HandleError);
			GetRsHandleRegistry(this).RemoveType(TypeHandle.TypeId);
			NewInterface->PurgeClass(true);
			QuarantineFailedType(NewInterface);
			return false;
		}
	}
	NotifyAncillaryTypeRegistered(NewInterface, ENotifyRegistrationType::NRT_Class);
	NewInterface->AddToRoot();
	ScriptInterfaces.Add(FName(*InterfaceName), NewInterface);
	if (EntryReflection != nullptr)
	{
		EntryReflection->Types.Add({InterfaceFName, NewInterface, ExistingInterface == NewInterface});
	}

	UE_LOG(LogRureal, Log, TEXT("Script interface registered: %s (%d function(s))."), *InterfaceName, FunctionCount);
	return true;
}

bool FRurealRuntimeHost::RegisterScriptDelegate(const Rureal::Interop::FRsScriptDelegateDescriptor* Descriptor)
{
	if (!CanRegisterAncillaryTypes())
	{
		return false;
	}
	if (!ValidateScriptTypeDescriptorHeader(Descriptor))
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

	const FString Context = FString::Printf(TEXT("Script delegate '%s'"), *DelegateName);
	const FString CanonicalPath = Descriptor->Path != nullptr && Descriptor->Path[0] != '\0'
		? FString(UTF8_TO_TCHAR(Descriptor->Path))
		: FString::Printf(TEXT("/Script/RurealGenerated.%s"), *DelegateName);
	{
		FRsTypeHandle ExistingHandle;
		if (GetRsHandleRegistry(this).FindTypeByPath(CanonicalPath, ExistingHandle))
		{
			UE_LOG(LogRureal, Error, TEXT("Script delegate '%s' rejected: duplicate canonical type path '%s' conflicts with '%s' (module '%s')."),
				*DelegateName, *CanonicalPath, *ExistingHandle.ShortName, *ExistingHandle.ModuleName);
			return false;
		}
	}
	if (!ValidateBorrowedTable(Descriptor->ParamCount, Descriptor->Params, Context, TEXT("parameter table"))
		|| !ValidateScriptMetadataTable(Descriptor->Metadata, Descriptor->MetadataCount, Context))
	{
		return false;
	}
	const int32 ParamCount = Descriptor->ParamCount;
	if (ParamCount > MAX_uint8)
	{
		UE_LOG(LogRureal, Error, TEXT("%s: too many reflected parameter slots (%d)."), *Context, ParamCount);
		return false;
	}

	using Rureal::Interop::EScriptParamFlags;
	constexpr uint32 ReturnFlag = static_cast<uint32>(EScriptParamFlags::Return);
	constexpr uint32 OutFlag = static_cast<uint32>(EScriptParamFlags::Out);
	constexpr uint32 ReferenceFlag = static_cast<uint32>(EScriptParamFlags::Reference);
	constexpr uint32 ConstFlag = static_cast<uint32>(EScriptParamFlags::Const);
	TSet<FName> ParamNames;
	bool bHasReturn = false;
	bool bHasOutParams = false;
	for (int32 Index = 0; Index < ParamCount; ++Index)
	{
		const Rureal::Interop::FRsScriptParamDescriptor& Param = Descriptor->Params[Index];
		const FString ParamName = Param.Name != nullptr ? FString(UTF8_TO_TCHAR(Param.Name)) : FString();
		const FName ParamKey(*ParamName);
		// 描述符区分值、只读输入、纯 out、inout 和返回；不能将未知组合降级为输入。
		if (Param.Flags != 0 && Param.Flags != ConstFlag && Param.Flags != OutFlag
			&& Param.Flags != (OutFlag | ReferenceFlag) && Param.Flags != ReturnFlag)
		{
			UE_LOG(LogRureal, Error, TEXT("%s: invalid direction flags 0x%x at slot %d."), *Context, Param.Flags, Index);
			return false;
		}
		const bool bReturn = (Param.Flags & ReturnFlag) != 0;
		bHasOutParams |= (Param.Flags & (OutFlag | ReturnFlag)) != 0;
		if (ParamName.IsEmpty() || ParamKey.IsNone() || ParamNames.Contains(ParamKey) || (bReturn && bHasReturn))
		{
			UE_LOG(LogRureal, Error, TEXT("Script delegate '%s': invalid or duplicate parameter at index %d."), *DelegateName, Index);
			return false;
		}
		ParamNames.Add(ParamKey);
		bHasReturn |= bReturn;
		const FString ParamContext = FString::Printf(TEXT("%s parameter %d"), *Context, Index);
		if (!ValidateScriptMetadataTable(Param.Metadata, Param.MetadataCount, ParamContext))
		{
			return false;
		}
		if ((Rureal::Interop::ScriptTypeRules::TraitsFor(Param.Kind) & Rureal::Interop::ScriptTypeRules::FlatSignature) == 0)
		{
			UE_LOG(LogRureal, Error, TEXT("Script delegate '%s': unsupported signature type %u."), *DelegateName, Param.Kind);
			return false;
		}
		if (!CanCreateReferencedProperty(Param.Name, Param.Kind, Param.TypePath, Param.TypeTree,
			FString::Printf(TEXT("Script delegate '%s'"), *DelegateName)))
		{
			return false;
		}
	}

	// UHT 的委托签名 UFunction 使用去掉前缀 F 的引擎名加 __DelegateSignature；
	// 蓝图 FMemberReference 依赖该后缀把包级签名解析回所属包。
	const FString SignatureName = DelegateName.RightChop(1) + HEADER_GENERATED_DELEGATE_SIGNATURE_SUFFIX;
	UPackage* Package = GetScriptPackage();
	UFunction* ExistingSignature = FindObject<UFunction>(Package, *SignatureName);
	UFunction* Signature = NewObject<UFunction>(Package, FName(*SignatureName), RF_Public);
	if (ExistingSignature != nullptr && ExistingSignature == Signature)
	{
		// 热重载会复用签名对象；重建前先清除参数。
		PurgeScriptStruct(Signature);
	}
	Signature->FunctionFlags = FUNC_Public | FUNC_Delegate;
	// 描述符没有单播/多播位。带写回的签名只允许单播，不能把多个监听者的输出混在一起。
	Signature->FunctionFlags |= bHasOutParams ? FUNC_HasOutParms : FUNC_MulticastDelegate;

	TArray<TUniquePtr<FProperty>> Parameters;
	for (int32 Index = 0; Index < ParamCount; ++Index)
	{
		const Rureal::Interop::FRsScriptParamDescriptor& Param = Descriptor->Params[Index];
		const FName ParamName(UTF8_TO_TCHAR(Param.Name));
		TUniquePtr<FProperty> Property(Param.TypeTree != nullptr
			? CreateScriptPropertyFromType(Signature, ParamName, Param.TypeTree)
			: CreateScriptProperty(Signature, ParamName, Param.Kind, Param.TypePath));
		if (!Property)
		{
			UE_LOG(LogRureal, Error, TEXT("%s: cannot create parameter '%s'."), *Context, *ParamName.ToString());
			QuarantineFailedType(Signature);
			return false;
		}

		Property->SetPropertyFlags(CPF_Parm);
		if ((Param.Flags & ReturnFlag) != 0)
		{
			Property->SetPropertyFlags(CPF_OutParm | CPF_ReturnParm);
		}
		else if ((Param.Flags & OutFlag) != 0)
		{
			Property->SetPropertyFlags(CPF_OutParm);
			if ((Param.Flags & ReferenceFlag) != 0)
			{
				Property->SetPropertyFlags(CPF_ReferenceParm);
			}
		}
		else if ((Param.Flags & ConstFlag) != 0)
		{
			Property->SetPropertyFlags(CPF_ConstParm);
		}
		ApplyScriptMetadata(Property.Get(), Param.Metadata, Param.MetadataCount);
		Parameters.Add(MoveTemp(Property));
	}

	for (int32 ParameterIndex = Parameters.Num() - 1; ParameterIndex >= 0; --ParameterIndex)
	{
		Signature->AddCppProperty(Parameters[ParameterIndex].Release());
	}
	Signature->StaticLink(true);
	if (Signature->NumParms != ParamCount || bHasReturn != (Signature->GetReturnProperty() != nullptr))
	{
		UE_LOG(LogRureal, Error, TEXT("%s: linked delegate signature lost a parameter or return slot."), *Context);
		QuarantineFailedType(Signature);
		return false;
	}
	ApplyScriptTypeMetadata(
		Signature,
		DelegateName,
		TEXT("Rureal"),
		FString::Printf(TEXT("Rust delegate signature '%s'."), *DelegateName),
		false);
	ApplyScriptMetadata(Signature, Descriptor->Metadata, Descriptor->MetadataCount);
	FRsTypeHandle TypeHandle;
	FString HandleError;
	if (!GetRsHandleRegistry(this).RegisterType(CanonicalPath, DelegateName, ERsTypeHandleKind::Delegate, Signature, TypeHandle, HandleError))
	{
		UE_LOG(LogRureal, Error, TEXT("Script delegate '%s' rejected: %s"), *DelegateName, *HandleError);
		QuarantineFailedType(Signature);
		return false;
	}
	NotifyAncillaryTypeRegistered(Signature, ENotifyRegistrationType::NRT_Struct);
	Signature->AddToRoot();
	ScriptDelegates.Add(FName(*DelegateName), Signature);
	if (EntryReflection != nullptr)
	{
		EntryReflection->Types.Add({FName(*DelegateName), Signature, ExistingSignature == Signature});
	}

	UE_LOG(LogRureal, Log, TEXT("Script delegate registered: %s (%d parameter(s))."), *DelegateName, Parameters.Num());
	return true;
}

bool FRurealRuntimeHost::RegisterScriptDelegateImpl(const ANSICHAR* ClassName, const ANSICHAR* PropertyName)
{
	if (!CanRegisterAncillaryTypes() || ClassName == nullptr || PropertyName == nullptr)
	{
		return false;
	}

	const FName ScriptClassName(UTF8_TO_TCHAR(ClassName));
	const FName DelegatePropertyName(UTF8_TO_TCHAR(PropertyName));
	if (ScriptClassName.IsNone() || DelegatePropertyName.IsNone())
	{
		return false;
	}
	if (EntryReflection != nullptr)
	{
		EntryReflection->DelegateImpls.FindOrAdd(ScriptClassName).AddUnique(DelegatePropertyName);
		return true;
	}

	DelegateImpls.FindOrAdd(ScriptClassName).AddUnique(DelegatePropertyName);
	RefreshScriptDelegateBindings(ScriptClassName);
	UE_LOG(LogRureal, Log, TEXT("Script delegate implementation registered: %s::%s."), *ScriptClassName.ToString(), *DelegatePropertyName.ToString());
	return true;
}

void FRurealRuntimeHost::RefreshScriptDelegateBindings(const FName& ScriptClassName)
{
	const FRsCompiledScriptClass* Declaration = CompiledClasses.FindRef(FindScriptClass(ScriptClassName));
	if (Declaration == nullptr)
	{
		return; // 类仍在等待依赖，实例提交时再绑定。
	}
	for (const auto& Pair : ScriptObjects)
	{
		UObject* Object = Pair.Value.Get();
		for (UClass* It = Object != nullptr ? Object->GetClass() : nullptr; It != nullptr; It = It->GetSuperClass())
		{
			// PIE 副本共享声明，但不一定是规范 UClass 的 IsA；只能用副本自己的属性布局。
			if (CompiledClasses.FindRef(It) == Declaration)
			{
				EnsureScriptDelegates(Object);
				break;
			}
		}
	}
}

bool FRurealRuntimeHost::RegisterScriptExtensions(const Rureal::Interop::FRsScriptExtension* Extensions, int32 Count)
{
	using namespace Rureal::Interop;

	if (!CanRegisterAncillaryTypes() || Count < 0 || (Count > 0 && Extensions == nullptr))
	{
		UE_LOG(LogRureal, Error, TEXT("Script extensions rejected: invalid table."));
		return false;
	}

	const auto IsModuleInfo = [](const FRsScriptExtension& Extension)
	{
		return Extension.Scope == static_cast<uint32>(EScriptExtensionScope::Module)
			&& Extension.Kind == ScriptExtensionKinds::ModuleInfo;
	};

	// Keep v1's validation order: reject a malformed batch before reading any strings.
	for (int32 Index = 0; Index < Count; ++Index)
	{
		const FRsScriptExtension& Extension = Extensions[Index];
		FRsScriptPointerViolation Violation;
		if (Extension.Size < static_cast<int32>(sizeof(FRsScriptExtension))
			|| Extension.DataSize < 0
			|| Extension.Scope < static_cast<uint32>(EScriptExtensionScope::Module)
			|| Extension.Scope > static_cast<uint32>(EScriptExtensionScope::Property)
			|| Extension.Kind == 0
			|| !Rureal::Interop::ValidateScriptPointerContracts(Extension, Violation))
		{
			UE_LOG(LogRureal, Error, TEXT("Script extension rejected: malformed record at index %d."), Index);
			return false;
		}

		if (IsModuleInfo(Extension))
		{
			if (Extension.DataSize < static_cast<int32>(sizeof(FRsModuleInfoExtension)))
			{
				UE_LOG(LogRureal, Error, TEXT("Script module-info extension rejected: payload too small."));
				return false;
			}

			// The v1 payload may be unaligned. Copy only the known layout for
			// contract validation; never read the declared tail.
			FRsModuleInfoExtension Info{};
			std::memcpy(&Info, Extension.Data, sizeof(Info));
			if (Info.SchemaVersion != 1
				|| !Rureal::Interop::ValidateScriptPointerContracts(Info, Violation)
				|| Info.ModuleName == nullptr || Info.ModuleName[0] == '\0')
			{
				UE_LOG(LogRureal, Error, TEXT("Script module-info extension rejected: unsupported schema or missing name."));
				return false;
			}
		}
	}

	TArray<FRegisteredScriptExtension> Pending;
	Pending.Reserve(Count);
	for (int32 Index = 0; Index < Count; ++Index)
	{
		const FRsScriptExtension& Extension = Extensions[Index];
		FRegisteredScriptExtension& Record = Pending.AddDefaulted_GetRef();
		Record.Scope = Extension.Scope;
		Record.Kind = Extension.Kind;
		Record.DataSize = Extension.DataSize;
		Record.OwnerPath = UTF8_TO_TCHAR(Extension.OwnerPath);

		// Unknown payloads are neither read nor retained.
		if (IsModuleInfo(Extension))
		{
			const uint8* Data = static_cast<const uint8*>(Extension.Data);
			const ANSICHAR* ModuleName;
			const ANSICHAR* ModuleVersion;
			std::memcpy(&ModuleName, Data + offsetof(FRsModuleInfoExtension, ModuleName), sizeof(ModuleName));
			std::memcpy(&ModuleVersion, Data + offsetof(FRsModuleInfoExtension, ModuleVersion), sizeof(ModuleVersion));
			Record.ModuleInfo.Emplace();
			FRegisteredScriptExtension::FModuleInfo& Info = Record.ModuleInfo.GetValue();
			Info.Name = UTF8_TO_TCHAR(ModuleName);
			if (ModuleVersion != nullptr)
			{
				Info.Version.Emplace(UTF8_TO_TCHAR(ModuleVersion));
			}
		}
	}

	const int32 First = ScriptExtensions.Num();
	ScriptExtensions.Append(MoveTemp(Pending));
	const int32 End = ScriptExtensions.Num();
	for (int32 Index = First; Index < End; ++Index)
	{
		const FRegisteredScriptExtension& Record = ScriptExtensions[Index];
		if (Record.ModuleInfo.IsSet())
		{
			const FRegisteredScriptExtension::FModuleInfo& Info = Record.ModuleInfo.GetValue();
			UE_LOG(LogRureal, Log, TEXT("Script module info: %s version %s."), *Info.Name, Info.GetVersionForDiagnostics());
		}
	}

	return true;
}

void FRurealRuntimeHost::EnsureScriptDelegates(UObject* Object)
{
	BindDeclaredScriptDelegates(Object);
}

void FRurealRuntimeHost::BindDelegatesForObject(UObject* Object, UClass* ScriptClass)
{
	if (!IsInGameThread() || bRollingBackEntry || !IsValid(Object) || !IsValid(ScriptClass)
		|| !Object->IsA(ScriptClass) || FindScriptObject(Rureal::Interop::MakeObjectId(Object)) != Object)
	{
		return;
	}
	const FRsCompiledScriptClass* Declaration = CompiledClasses.FindRef(ScriptClass);
	if (Declaration == nullptr || !IsValid(Declaration->Class))
	{
		return;
	}
	const TArray<FName>* Properties = DelegateImpls.Find(Declaration->Class->GetScriptClassName());
	if (Properties == nullptr)
	{
		return;
	}

	for (const FName& PropertyName : *Properties)
	{
		FProperty* Property = FindFProperty<FProperty>(ScriptClass, PropertyName);
		// BindUFunction 最终在接收者上按名称分派；处理函数与委托属性分开命名，
		// 避免 Blueprint 编译拒绝同类的属性/函数同名。
		const FName HandlerName = ScriptDelegateHandlerName(PropertyName);
		UFunction* Function = Object->FindFunction(HandlerName);
		FName BoundFunctionName = HandlerName;
		if (Function == nullptr)
		{
			Function = Object->FindFunction(PropertyName);
			BoundFunctionName = PropertyName;
		}
		FMulticastDelegateProperty* Multicast = CastField<FMulticastDelegateProperty>(Property);
		FDelegateProperty* Single = CastField<FDelegateProperty>(Property);
		UFunction* Signature = nullptr;
		if (Multicast != nullptr)
		{
			Signature = Multicast->SignatureFunction;
		}
		else if (Single != nullptr)
		{
			Signature = Single->SignatureFunction;
		}
		const URsFunction* Handler = Cast<URsFunction>(Function);
		if (!IsValid(Signature) || !IsValid(Function) || Property == nullptr || Property->ArrayDim != 1
			|| FindFProperty<FProperty>(Object->GetClass(), PropertyName) != Property
			|| (Multicast != nullptr && !Signature->HasAnyFunctionFlags(FUNC_MulticastDelegate))
			|| Function->HasAnyFunctionFlags(FUNC_Static | FUNC_Delegate)
			|| !URsFunction::MatchesReflectedSignature(Signature, Function)
			|| (Handler != nullptr && !CanDispatchScriptFunction(Handler, Object)))
		{
			UE_LOG(LogRureal, Warning, TEXT("Script delegate '%s': missing or incompatible target on '%s'."),
				*PropertyName.ToString(), *Object->GetClass()->GetName());
			continue;
		}

		FScriptDelegate ScriptDelegate;
		ScriptDelegate.BindUFunction(Object, BoundFunctionName);
		if (!ScriptDelegate.IsBound())
		{
			continue;
		}
		uint8* Data = Property->ContainerPtrToValuePtr<uint8>(Object);

		if (Multicast != nullptr)
		{
			const FMulticastScriptDelegate* Existing = Multicast->GetMulticastDelegate(Data);
			if (Existing != nullptr && Existing->Contains(ScriptDelegate))
			{
				continue;
			}

			Multicast->AddDelegate(ScriptDelegate, nullptr, Data);
			continue;
		}

		if (Single != nullptr)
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
	if (CanRegisterAncillaryTypes() && Property != nullptr && InterfaceClass != nullptr)
	{
		InterfaceProperties.Add(Property, InterfaceClass);
	}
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

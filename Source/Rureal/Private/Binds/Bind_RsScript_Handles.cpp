#include "Binds/RsScriptAccess.h"
#include "Internal/RsRuntimeAccess.h"
#include "Internal/RsRuntimeInternal.h"
#include "RsKeyedBinding.h"
#include "Runtime/RsRuntimeHost.h"
#include "Types/RsHandleRegistry.h"

#include "Containers/StringConv.h"
#include "UObject/Class.h"
#include "UObject/Object.h"
#include "UObject/ObjectMacros.h"
#include "UObject/UnrealType.h"

DECLARE_RUREAL_BINDER_CONTINUATION(Bind_RsScript)
{
using namespace Rureal::Internal;

namespace
{
	void SetHandleError(int32* OutErrorCode, ERsHandleErrorCode Code)
	{
		if (OutErrorCode != nullptr)
		{
			*OutErrorCode = static_cast<int32>(Code);
		}
	}

	bool ParseTypeKind(int32 KindValue, ERsTypeHandleKind& OutKind)
	{
		if (KindValue < static_cast<int32>(ERsTypeHandleKind::Class)
			|| KindValue > static_cast<int32>(ERsTypeHandleKind::Delegate))
		{
			return false;
		}
		OutKind = static_cast<ERsTypeHandleKind>(KindValue);
		return true;
	}

	bool ParseMemberKind(int32 KindValue, ERsMemberHandleKind& OutKind)
	{
		if (KindValue < static_cast<int32>(ERsMemberHandleKind::Property)
			|| KindValue > static_cast<int32>(ERsMemberHandleKind::Component))
		{
			return false;
		}
		OutKind = static_cast<ERsMemberHandleKind>(KindValue);
		return true;
	}

	FString ExtractShortName(const FString& CanonicalPath)
	{
		FString ShortName = CanonicalPath;
		int32 Separator = INDEX_NONE;
		if (ShortName.FindLastChar(TEXT('.'), Separator))
		{
			ShortName = ShortName.Mid(Separator + 1);
		}
		else if (ShortName.FindLastChar(TEXT('/'), Separator))
		{
			ShortName = ShortName.Mid(Separator + 1);
		}
		ShortName.RemoveFromEnd(TEXT("_C"));
		return ShortName;
	}

	UClass* LookupClass(FRurealRuntimeHost* Host, const ANSICHAR* Path, const FString& ShortName)
	{
		UClass* Class = ResolveClassPath(Path);
		if (Class == nullptr && Host != nullptr && !ShortName.IsEmpty())
		{
			Class = Host->FindScriptClass(FName(*ShortName));
		}
		return Class;
	}

	UScriptStruct* LookupStruct(FRurealRuntimeHost* Host, const ANSICHAR* Path, const FString& ShortName)
	{
		UScriptStruct* Struct = ResolveStructPath(Path);
		if (Struct == nullptr && Host != nullptr && !ShortName.IsEmpty())
		{
			Struct = Host->FindScriptStruct(FName(*ShortName));
		}
		return Struct;
	}

	UEnum* LookupEnum(FRurealRuntimeHost* Host, const ANSICHAR* Path, const FString& ShortName)
	{
		UEnum* Enum = ResolveEnumPath(Path);
		if (Enum == nullptr && Host != nullptr && !ShortName.IsEmpty())
		{
			Enum = Host->FindScriptEnum(FName(*ShortName));
		}
		return Enum;
	}

	UClass* LookupInterface(FRurealRuntimeHost* Host, const ANSICHAR* Path, const FString& ShortName)
	{
		UClass* Interface = Host != nullptr && !ShortName.IsEmpty()
			? Host->FindScriptInterface(FName(*ShortName)) : nullptr;
		if (Interface == nullptr)
		{
			Interface = ResolveClassPath(Path);
		}
		if (Interface != nullptr && Interface->HasAnyClassFlags(CLASS_Interface))
		{
			return Interface;
		}
		return nullptr;
	}

	UFunction* LookupDelegate(FRurealRuntimeHost* Host, const FString& ShortName)
	{
		return Host != nullptr && !ShortName.IsEmpty()
			? Host->FindScriptDelegate(FName(*ShortName)) : nullptr;
	}

	/**
	 * Resolve a reflection object for a concrete kind. Returns false when the
	 * reflection object does not exist or does not match the requested kind.
	 */
	bool ResolveReflectionObject(
		FRurealRuntimeHost* Host,
		const ANSICHAR* Path,
		const FString& ShortName,
		ERsTypeHandleKind Kind,
		UObject*& OutObject,
		bool& bOutKindMismatch)
	{
		OutObject = nullptr;
		bOutKindMismatch = false;
		switch (Kind)
		{
		case ERsTypeHandleKind::Class:
		{
			UClass* Class = LookupClass(Host, Path, ShortName);
			if (Class != nullptr && Class->HasAnyClassFlags(CLASS_Interface))
			{
				bOutKindMismatch = true;
				return false;
			}
			OutObject = Class;
			return Class != nullptr;
		}
		case ERsTypeHandleKind::Struct:
			OutObject = LookupStruct(Host, Path, ShortName);
			return OutObject != nullptr;
		case ERsTypeHandleKind::Enum:
			OutObject = LookupEnum(Host, Path, ShortName);
			return OutObject != nullptr;
		case ERsTypeHandleKind::Interface:
		{
			UClass* Interface = LookupInterface(Host, Path, ShortName);
			if (Interface == nullptr)
			{
				UClass* Class = LookupClass(Host, Path, ShortName);
				if (Class != nullptr && !Class->HasAnyClassFlags(CLASS_Interface))
				{
					bOutKindMismatch = true;
				}
				return false;
			}
			OutObject = Interface;
			return true;
		}
		case ERsTypeHandleKind::Delegate:
			OutObject = LookupDelegate(Host, ShortName);
			return OutObject != nullptr;
		default:
			return false;
		}
	}

	/** Infer a kind for callers that do not provide a kind hint. */
	bool InferReflectionObject(
		FRurealRuntimeHost* Host,
		const ANSICHAR* Path,
		const FString& ShortName,
		UObject*& OutObject,
		ERsTypeHandleKind& OutKind)
	{
		OutObject = nullptr;
		bool bKindMismatch = false;
		if (ResolveReflectionObject(Host, Path, ShortName, ERsTypeHandleKind::Enum, OutObject, bKindMismatch))
		{
			OutKind = ERsTypeHandleKind::Enum;
			return true;
		}
		if (ResolveReflectionObject(Host, Path, ShortName, ERsTypeHandleKind::Delegate, OutObject, bKindMismatch))
		{
			OutKind = ERsTypeHandleKind::Delegate;
			return true;
		}
		if (ResolveReflectionObject(Host, Path, ShortName, ERsTypeHandleKind::Struct, OutObject, bKindMismatch))
		{
			OutKind = ERsTypeHandleKind::Struct;
			return true;
		}
		if (ResolveReflectionObject(Host, Path, ShortName, ERsTypeHandleKind::Interface, OutObject, bKindMismatch))
		{
			OutKind = ERsTypeHandleKind::Interface;
			return true;
		}
		if (ResolveReflectionObject(Host, Path, ShortName, ERsTypeHandleKind::Class, OutObject, bKindMismatch))
		{
			OutKind = ERsTypeHandleKind::Class;
			return true;
		}
		return false;
	}

	bool ResolveClassMember(UClass* Class, const FString& Name, ERsMemberHandleKind Kind)
	{
		if (Class == nullptr)
		{
			return false;
		}
		const FName MemberName(*Name);
		switch (Kind)
		{
		case ERsMemberHandleKind::Function:
			return Class->FindFunctionByName(MemberName) != nullptr;
		case ERsMemberHandleKind::Property:
			return FindFProperty<FProperty>(Class, MemberName) != nullptr;
		case ERsMemberHandleKind::Component:
		{
			if (FindFProperty<FProperty>(Class, MemberName) != nullptr)
			{
				return true;
			}
			UObject* DefaultObject = Class->GetDefaultObject(/*bCreateIfNeeded=*/false);
			return DefaultObject != nullptr && DefaultObject->GetDefaultSubobjectByName(MemberName) != nullptr;
		}
		default:
			return false;
		}
	}

	bool ResolveEnumMember(UEnum* Enum, const FString& Name)
	{
		if (Enum == nullptr)
		{
			return false;
		}
		const FString Prefix = Enum->GetName() + TEXT("::");
		for (int32 Index = 0; Index < Enum->NumEnums(); ++Index)
		{
			const FString FullName = Enum->GetNameStringByIndex(Index);
			if (FullName.Equals(Name, ESearchCase::IgnoreCase)
				|| FullName.Equals(Prefix + Name, ESearchCase::IgnoreCase))
			{
				return true;
			}
		}
		return false;
	}

	bool ResolveReflectionMember(
		const FRsTypeHandle& Type,
		const FString& Name,
		ERsMemberHandleKind Kind,
		bool& bOutKindMismatch)
	{
		bOutKindMismatch = false;
		UObject* Object = Type.ReflectionObject.Get();
		if (Object == nullptr || Name.IsEmpty())
		{
			return false;
		}
		switch (Type.Kind)
		{
		case ERsTypeHandleKind::Class:
		{
			if (Kind != ERsMemberHandleKind::Property
				&& Kind != ERsMemberHandleKind::Function
				&& Kind != ERsMemberHandleKind::Component)
			{
				bOutKindMismatch = true;
				return false;
			}
			return ResolveClassMember(Cast<UClass>(Object), Name, Kind);
		}
		case ERsTypeHandleKind::Interface:
		{
			if (Kind != ERsMemberHandleKind::Property && Kind != ERsMemberHandleKind::Function)
			{
				bOutKindMismatch = true;
				return false;
			}
			return ResolveClassMember(Cast<UClass>(Object), Name, Kind);
		}
		case ERsTypeHandleKind::Struct:
		{
			if (Kind != ERsMemberHandleKind::Field)
			{
				bOutKindMismatch = true;
				return false;
			}
			UScriptStruct* Struct = Cast<UScriptStruct>(Object);
			return Struct != nullptr && FindFProperty<FProperty>(Struct, FName(*Name)) != nullptr;
		}
		case ERsTypeHandleKind::Enum:
		{
			if (Kind != ERsMemberHandleKind::Field)
			{
				bOutKindMismatch = true;
				return false;
			}
			return ResolveEnumMember(Cast<UEnum>(Object), Name);
		}
		case ERsTypeHandleKind::Delegate:
			return false;
		default:
			return false;
		}
	}
}

uint64 GetHandleRegistryEpoch()
{
	if (!IsInGameThread())
	{
		return 0;
	}
	FRurealRuntimeHost* Host = RsGetRuntimeHost();
	if (Host == nullptr)
	{
		return 0;
	}
	return GetRsHandleRegistry(Host).GetReflectionEpoch();
}

bool ResolveTypeHandle(
	const ANSICHAR* CanonicalPath,
	int32 KindHint,
	uint32* OutTypeId,
	uint64* OutEpoch,
	int32* OutKind,
	int32* OutErrorCode)
{
	if (OutTypeId == nullptr || OutEpoch == nullptr || OutKind == nullptr || OutErrorCode == nullptr)
	{
		return false;
	}
	*OutTypeId = 0;
	*OutEpoch = 0;
	*OutKind = -1;
	SetHandleError(OutErrorCode, ERsHandleErrorCode::InvalidArgument);

	if (CanonicalPath == nullptr || CanonicalPath[0] == '\0' || KindHint < -1
		|| KindHint > static_cast<int32>(ERsTypeHandleKind::Delegate))
	{
		return false;
	}
	if (!IsInGameThread())
	{
		SetHandleError(OutErrorCode, ERsHandleErrorCode::NotGameThread);
		return false;
	}
	FRurealRuntimeHost* Host = RsGetRuntimeHost();
	if (Host == nullptr)
	{
		SetHandleError(OutErrorCode, ERsHandleErrorCode::HostUnavailable);
		return false;
	}

	FRsHandleRegistry& Registry = GetRsHandleRegistry(Host);
	const FString PathString(UTF8_TO_TCHAR(CanonicalPath));
	if (PathString.IsEmpty())
	{
		return false;
	}

	bool bHasKindHint = KindHint >= 0;
	ERsTypeHandleKind HintedKind = ERsTypeHandleKind::Class;
	if (bHasKindHint && !ParseTypeKind(KindHint, HintedKind))
	{
		return false;
	}

	FRsTypeHandle Existing;
	if (Registry.FindTypeByPath(PathString, Existing))
	{
		if (bHasKindHint && Existing.Kind != HintedKind)
		{
			SetHandleError(OutErrorCode, ERsHandleErrorCode::KindMismatch);
			return false;
		}
		*OutTypeId = Existing.TypeId;
		*OutEpoch = Existing.ReflectionEpoch;
		*OutKind = static_cast<int32>(Existing.Kind);
		SetHandleError(OutErrorCode, ERsHandleErrorCode::Ok);
		return true;
	}

	const FString ShortName = ExtractShortName(PathString);
	UObject* ReflectionObject = nullptr;
	ERsTypeHandleKind ResolvedKind = bHasKindHint ? HintedKind : ERsTypeHandleKind::Class;
	bool bKindMismatch = false;
	bool bResolved = false;
	if (bHasKindHint)
	{
		bResolved = ResolveReflectionObject(
			Host, CanonicalPath, ShortName, HintedKind, ReflectionObject, bKindMismatch);
	}
	else
	{
		bResolved = InferReflectionObject(Host, CanonicalPath, ShortName, ReflectionObject, ResolvedKind);
	}
	if (!bResolved)
	{
		SetHandleError(OutErrorCode, bKindMismatch
			? ERsHandleErrorCode::KindMismatch : ERsHandleErrorCode::NotFound);
		return false;
	}

	const FString RegistryShortName = ShortName.IsEmpty()
		? ReflectionObject->GetName() : ShortName;
	FRsTypeHandle TypeHandle;
	FString HandleError;
	if (!Registry.RegisterType(PathString, RegistryShortName, ResolvedKind,
		ReflectionObject, TypeHandle, HandleError))
	{
		const bool bDuplicate = HandleError.Contains(TEXT("duplicate canonical type path"), ESearchCase::IgnoreCase);
		SetHandleError(OutErrorCode, bDuplicate
			? ERsHandleErrorCode::DuplicateConflict : ERsHandleErrorCode::RegistrationFailed);
		return false;
	}
	*OutTypeId = TypeHandle.TypeId;
	*OutEpoch = TypeHandle.ReflectionEpoch;
	*OutKind = static_cast<int32>(TypeHandle.Kind);
	SetHandleError(OutErrorCode, ERsHandleErrorCode::Ok);
	return true;
}

bool ResolveMemberHandle(
	uint32 TypeId,
	uint64 Epoch,
	const ANSICHAR* Name,
	int32 MemberKind,
	uint32* OutMemberId,
	uint64* OutEpoch,
	int32* OutErrorCode)
{
	if (OutMemberId == nullptr || OutEpoch == nullptr || OutErrorCode == nullptr)
	{
		return false;
	}
	*OutMemberId = 0;
	*OutEpoch = 0;
	SetHandleError(OutErrorCode, ERsHandleErrorCode::InvalidArgument);

	if (TypeId == 0 || Epoch == 0 || Name == nullptr || Name[0] == '\0')
	{
		return false;
	}
	ERsMemberHandleKind Kind = ERsMemberHandleKind::Property;
	if (!ParseMemberKind(MemberKind, Kind))
	{
		return false;
	}
	if (!IsInGameThread())
	{
		SetHandleError(OutErrorCode, ERsHandleErrorCode::NotGameThread);
		return false;
	}
	FRurealRuntimeHost* Host = RsGetRuntimeHost();
	if (Host == nullptr)
	{
		SetHandleError(OutErrorCode, ERsHandleErrorCode::HostUnavailable);
		return false;
	}

	FRsHandleRegistry& Registry = GetRsHandleRegistry(Host);
	FRsTypeHandle Type;
	if (!Registry.FindTypeById(TypeId, Type))
	{
		SetHandleError(OutErrorCode, ERsHandleErrorCode::MissingHandle);
		return false;
	}
	if (Epoch != Registry.GetReflectionEpoch())
	{
		SetHandleError(OutErrorCode, ERsHandleErrorCode::StaleEpoch);
		return false;
	}

	const FString NameString(UTF8_TO_TCHAR(Name));
	if (NameString.IsEmpty())
	{
		return false;
	}

	FRsMemberHandle Existing;
	if (Registry.FindMemberByName(TypeId, NameString, Kind, Existing))
	{
		*OutMemberId = Existing.MemberId;
		*OutEpoch = Existing.ReflectionEpoch;
		SetHandleError(OutErrorCode, ERsHandleErrorCode::Ok);
		return true;
	}

	bool bKindMismatch = false;
	if (!ResolveReflectionMember(Type, NameString, Kind, bKindMismatch))
	{
		SetHandleError(OutErrorCode, bKindMismatch
			? ERsHandleErrorCode::KindMismatch : ERsHandleErrorCode::NotFound);
		return false;
	}

	FRsMemberHandle Member;
	FString HandleError;
	if (!Registry.RegisterMember(TypeId, NameString, Kind, Member, HandleError))
	{
		const bool bDuplicate = HandleError.Contains(TEXT("duplicate member"), ESearchCase::IgnoreCase);
		SetHandleError(OutErrorCode, bDuplicate
			? ERsHandleErrorCode::DuplicateConflict : ERsHandleErrorCode::RegistrationFailed);
		return false;
	}
	*OutMemberId = Member.MemberId;
	*OutEpoch = Member.ReflectionEpoch;
	SetHandleError(OutErrorCode, ERsHandleErrorCode::Ok);
	return true;
}

int32 ValidateTypeHandle(uint32 TypeId, uint64 Epoch)
{
	if (TypeId == 0 || Epoch == 0)
	{
		return static_cast<int32>(ERsHandleErrorCode::InvalidArgument);
	}
	if (!IsInGameThread())
	{
		return static_cast<int32>(ERsHandleErrorCode::NotGameThread);
	}
	FRurealRuntimeHost* Host = RsGetRuntimeHost();
	if (Host == nullptr)
	{
		return static_cast<int32>(ERsHandleErrorCode::HostUnavailable);
	}
	const FRsHandleRegistry& Registry = GetRsHandleRegistry(Host);
	FRsTypeHandle Type;
	if (!Registry.FindTypeById(TypeId, Type))
	{
		return static_cast<int32>(ERsHandleErrorCode::MissingHandle);
	}
	if (Epoch != Registry.GetReflectionEpoch())
	{
		return static_cast<int32>(ERsHandleErrorCode::StaleEpoch);
	}
	return static_cast<int32>(ERsHandleErrorCode::Ok);
}

int32 ValidateMemberHandle(uint32 TypeId, uint32 MemberId, uint64 Epoch)
{
	if (TypeId == 0 || MemberId == 0 || Epoch == 0)
	{
		return static_cast<int32>(ERsHandleErrorCode::InvalidArgument);
	}
	if (!IsInGameThread())
	{
		return static_cast<int32>(ERsHandleErrorCode::NotGameThread);
	}
	FRurealRuntimeHost* Host = RsGetRuntimeHost();
	if (Host == nullptr)
	{
		return static_cast<int32>(ERsHandleErrorCode::HostUnavailable);
	}
	const FRsHandleRegistry& Registry = GetRsHandleRegistry(Host);
	FRsTypeHandle Type;
	if (!Registry.FindTypeById(TypeId, Type))
	{
		return static_cast<int32>(ERsHandleErrorCode::MissingHandle);
	}
	FRsMemberHandle Member;
	if (!Registry.FindMemberById(MemberId, Member) || Member.TypeId != TypeId)
	{
		return static_cast<int32>(ERsHandleErrorCode::MissingHandle);
	}
	if (Epoch != Registry.GetReflectionEpoch() || Epoch != Member.ReflectionEpoch)
	{
		return static_cast<int32>(ERsHandleErrorCode::StaleEpoch);
	}
	return static_cast<int32>(ERsHandleErrorCode::Ok);
}

#include "../../../../Rust/crates/rureal-core/keyed_bindings_rsscript_handles.inl"
}

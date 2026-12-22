#include "Binds/RsScriptAccess.h"
#include "Runtime/RsObjectId.h"
#include "RsKeyedBinding.h"
#include "Types/RsValueCodecBuilder.h"

#include "Internal/RsRuntimeAccess.h"
#include "Rureal.h"
#include "Runtime/RsRuntimeHost.h"

#include "UObject/Class.h"
#include "UObject/GarbageCollection.h"
#include "UObject/Object.h"
#include "UObject/ObjectMacros.h"
#include "UObject/UnrealType.h"

DECLARE_RUREAL_BINDER_CONTINUATION(Bind_RsScript)
{
using namespace Rureal::Script;
namespace ValueCodecNs = Rureal::Interop::ValueCodec;
// Legacy container exports keep their symbols/signatures and delegate to generic value codec primitives.

	static bool CanAccessContainerStorage()
	{
		return IsInGameThread() && !IsGarbageCollecting() && !IsIncrementalReachabilityAnalysisPending();
	}

	FMapProperty* FindMapProperty(UObject* Object, const ANSICHAR* PropertyName, bool bForWrite = false)
	{
		if (!CanAccessContainerStorage())
		{
			return nullptr;
		}
		FProperty* Property = FindScriptProperty(Object, PropertyName);
		return CanAccessPropertyStorage(Property, bForWrite) ? CastField<FMapProperty>(Property) : nullptr;
	}

	FSetProperty* FindSetProperty(UObject* Object, const ANSICHAR* PropertyName, bool bForWrite = false)
	{
		if (!CanAccessContainerStorage())
		{
			return nullptr;
		}
		FProperty* Property = FindScriptProperty(Object, PropertyName);
		return CanAccessPropertyStorage(Property, bForWrite) ? CastField<FSetProperty>(Property) : nullptr;
	}

















	// Legacy wire-value insertion path; container storage remains owned by UE reflection.

	// Legacy wire-value insertion path; container storage remains owned by UE reflection.
	namespace
	{
		enum class EReflectionContainerMode : uint32
		{
			Number = 1,
			Bits = 2,
			Text = 3,
			Object = 4,
		};

		enum class EReflectionContainerOp : uint32
		{
			Length = 0,
			Resize = 1,
			Clear = 2,
			AddMap = 3,
			AddSet = 4,
		};
	}

	bool ValueCodecReflectionContainerElementRead(
		uint64 ObjectId,
		const ANSICHAR* PropertyName,
		int32 Index,
		uint32 Access,
		uint32 Kind,
		uint32 Mode,
		Rureal::Interop::ValueCodec::FRsValuePayload* Out,
		Rureal::Interop::ValueCodec::FRsValueError* Error)
	{
		if (Error == nullptr || Out == nullptr)
		{
			return false;
		}
		Error->Clear();
		ANSICHAR* OutText = Out->OutText;
		const int32 Capacity = Out->Capacity;
		Out->Clear();
		Out->OutText = OutText;
		Out->Capacity = Capacity;

		UObject* Object = ResolveObject(ObjectId);
		const auto CellMode = static_cast<EReflectionContainerMode>(Mode);

		if (Access == 1 || Access == 2)
		{
			FMapProperty* Map = FindMapProperty(Object, PropertyName, false);
			if (!CanAccessContainerStorage() || Object == nullptr || Map == nullptr)
			{
				if (CellMode == EReflectionContainerMode::Number)
				{
					Out->Number = ValueCodecNs::LegacyBridge::ReadNumber(nullptr, nullptr, Kind);
					return false;
				}
				if (CellMode == EReflectionContainerMode::Text)
				{
					Out->TextLength = -1;
				}
				return false;
			}
			FScriptMapHelper Helper(Map, Map->ContainerPtrToValuePtr<void>(Object));
			const int32 Internal = Helper.FindInternalIndex(Index);
			FProperty* Property = Access == 1 ? Helper.GetKeyProperty() : Helper.GetValueProperty();
			uint8* Data = Internal != INDEX_NONE
				? (Access == 1 ? Helper.GetKeyPtr(Internal) : Helper.GetValuePtr(Internal)) : nullptr;
			switch (CellMode)
			{
			case EReflectionContainerMode::Number:
				Out->Number = ValueCodecNs::LegacyBridge::ReadNumber(Property, Data, Kind);
				return true;
			case EReflectionContainerMode::Bits:
				if (Internal == INDEX_NONE || Property == nullptr || Data == nullptr)
				{
					return false;
				}
				Out->Bits = ValueCodecNs::LegacyBridge::ReadBits(Property, Data, Kind);
				return true;
			case EReflectionContainerMode::Text:
				if (Internal == INDEX_NONE || Property == nullptr || Data == nullptr)
				{
					Out->TextLength = -1;
					return false;
				}
				Out->TextLength = ValueCodecNs::LegacyBridge::ReadString(Property, Data, Out->OutText, Out->Capacity);
				return Out->TextLength >= 0;
			case EReflectionContainerMode::Object:
			{
				if (Internal == INDEX_NONE)
				{
					Out->ObjectId = 0;
					return false;
				}
				FObjectPropertyBase* ObjectProperty = CastField<FObjectPropertyBase>(Property);
				if (ObjectProperty == nullptr || Data == nullptr)
				{
					Out->ObjectId = 0;
					return false;
				}
				Out->ObjectId = ValueCodecNs::LegacyBridge::ReadObjectId(ObjectProperty, Data);
				return true;
			}
			default:
				return false;
			}
		}

		if (Access == 3)
		{
			FSetProperty* Set = FindSetProperty(Object, PropertyName, false);
			if (!CanAccessContainerStorage() || Object == nullptr || Set == nullptr)
			{
				if (CellMode == EReflectionContainerMode::Number)
				{
					Out->Number = ValueCodecNs::LegacyBridge::ReadNumber(nullptr, nullptr, Kind);
					return false;
				}
				if (CellMode == EReflectionContainerMode::Text)
				{
					Out->TextLength = -1;
				}
				return false;
			}
			FScriptSetHelper Helper(Set, Set->ContainerPtrToValuePtr<void>(Object));
			const int32 Internal = Helper.FindInternalIndex(Index);
			FProperty* Property = Helper.GetElementProperty();
			uint8* Data = Internal == INDEX_NONE ? nullptr : Helper.GetElementPtr(Internal);
			switch (CellMode)
			{
			case EReflectionContainerMode::Number:
				Out->Number = ValueCodecNs::LegacyBridge::ReadNumber(Property, Data, Kind);
				return true;
			case EReflectionContainerMode::Bits:
				if (Internal == INDEX_NONE || Property == nullptr || Data == nullptr)
				{
					return false;
				}
				Out->Bits = ValueCodecNs::LegacyBridge::ReadBits(Property, Data, Kind);
				return true;
			case EReflectionContainerMode::Text:
				if (Internal == INDEX_NONE || Property == nullptr || Data == nullptr)
				{
					Out->TextLength = -1;
					return false;
				}
				Out->TextLength = ValueCodecNs::LegacyBridge::ReadString(Property, Data, Out->OutText, Out->Capacity);
				return Out->TextLength >= 0;
			case EReflectionContainerMode::Object:
			{
				if (Internal == INDEX_NONE)
				{
					Out->ObjectId = 0;
					return false;
				}
				FObjectPropertyBase* ObjectProperty = CastField<FObjectPropertyBase>(Property);
				if (ObjectProperty == nullptr || Data == nullptr)
				{
					Out->ObjectId = 0;
					return false;
				}
				Out->ObjectId = ValueCodecNs::LegacyBridge::ReadObjectId(ObjectProperty, Data);
				return true;
			}
			default:
				return false;
			}
		}

		return false;
	}

	bool ValueCodecReflectionContainerOp(
		uint64 ObjectId,
		const ANSICHAR* PropertyName,
		uint32 Op,
		uint32 Access,
		int32 Length,
		const Rureal::Interop::FRsScriptValue* Key,
		const Rureal::Interop::FRsScriptValue* Value,
		int32* OutCount,
		Rureal::Interop::ValueCodec::FRsValueError* Error)
	{
		if (Error == nullptr)
		{
			return false;
		}
		Error->Clear();
		if (OutCount != nullptr)
		{
			*OutCount = Op == static_cast<uint32>(EReflectionContainerOp::Length) ? -1 : 0;
		}
		UObject* Object = ResolveObject(ObjectId);
		const auto ContainerOp = static_cast<EReflectionContainerOp>(Op);

		if (ContainerOp == EReflectionContainerOp::Length)
		{
			if (Access == 1)
			{
				FMapProperty* Map = FindMapProperty(Object, PropertyName, false);
				if (!CanAccessContainerStorage() || Object == nullptr || Map == nullptr)
				{
					if (OutCount != nullptr) *OutCount = -1;
					return false;
				}
				int32 Count = 0;
				const bool bOk = ValueCodecNs::LegacyBridge::ContainerLength(
					Map, Map->ContainerPtrToValuePtr<uint8>(Object), Count);
				if (OutCount != nullptr) *OutCount = bOk ? Count : -1;
				return bOk;
			}
			if (Access == 3)
			{
				FSetProperty* Set = FindSetProperty(Object, PropertyName, false);
				if (!CanAccessContainerStorage() || Object == nullptr || Set == nullptr)
				{
					if (OutCount != nullptr) *OutCount = -1;
					return false;
				}
				int32 Count = 0;
				const bool bOk = ValueCodecNs::LegacyBridge::ContainerLength(
					Set, Set->ContainerPtrToValuePtr<uint8>(Object), Count);
				if (OutCount != nullptr) *OutCount = bOk ? Count : -1;
				return bOk;
			}
			return false;
		}

		if (ContainerOp == EReflectionContainerOp::Clear)
		{
			if (Access == 1)
			{
				FMapProperty* Map = FindMapProperty(Object, PropertyName, true);
				if (!CanAccessContainerStorage() || Object == nullptr || Map == nullptr)
				{
					return false;
				}
				return ValueCodecNs::LegacyBridge::ContainerClear(
					Map, Map->ContainerPtrToValuePtr<uint8>(Object));
			}
			if (Access == 3)
			{
				FSetProperty* Set = FindSetProperty(Object, PropertyName, true);
				if (!CanAccessContainerStorage() || Object == nullptr || Set == nullptr)
				{
					return false;
				}
				return ValueCodecNs::LegacyBridge::ContainerClear(
					Set, Set->ContainerPtrToValuePtr<uint8>(Object));
			}
			return false;
		}

		if (ContainerOp == EReflectionContainerOp::AddMap)
		{
			FMapProperty* Map = FindMapProperty(Object, PropertyName, true);
			if (!CanAccessContainerStorage() || Object == nullptr || Map == nullptr
				|| Key == nullptr || Value == nullptr)
			{
				return false;
			}
			FScriptMapHelper Helper(Map, Map->ContainerPtrToValuePtr<void>(Object));
			FProperty* KeyProperty = Helper.GetKeyProperty();
			FProperty* ValueProperty = Helper.GetValueProperty();
			if (KeyProperty == nullptr || ValueProperty == nullptr)
			{
				return false;
			}
			void* KeyData = KeyProperty->AllocateAndInitializeValue();
			void* ValueData = ValueProperty->AllocateAndInitializeValue();
			uint8* KeyBytes = static_cast<uint8*>(KeyData);
			uint8* ValueBytes = static_cast<uint8*>(ValueData);
			const bool bApplied = ApplyScriptValue(KeyProperty, KeyBytes, *Key)
				&& ApplyScriptValue(ValueProperty, ValueBytes, *Value);
			if (bApplied)
			{
				Helper.AddPair(KeyBytes, ValueBytes);
			}
			KeyProperty->DestroyAndFreeValue(KeyData);
			ValueProperty->DestroyAndFreeValue(ValueData);
			return bApplied;
		}

		if (ContainerOp == EReflectionContainerOp::AddSet)
		{
			FSetProperty* Set = FindSetProperty(Object, PropertyName, true);
			if (!CanAccessContainerStorage() || Object == nullptr || Set == nullptr || Value == nullptr)
			{
				return false;
			}
			FScriptSetHelper Helper(Set, Set->ContainerPtrToValuePtr<void>(Object));
			FProperty* ElementProperty = Helper.GetElementProperty();
			if (ElementProperty == nullptr)
			{
				return false;
			}
			void* ElementData = ElementProperty->AllocateAndInitializeValue();
			uint8* ElementBytes = static_cast<uint8*>(ElementData);
			const bool bApplied = ApplyScriptValue(ElementProperty, ElementBytes, *Value);
			if (bApplied)
			{
				Helper.AddElement(ElementBytes);
			}
			ElementProperty->DestroyAndFreeValue(ElementData);
			return bApplied;
		}

		return false;
	}

#include "../../../../Rust/crates/rureal-core/keyed_bindings_rsscript_containercells.inl"
}

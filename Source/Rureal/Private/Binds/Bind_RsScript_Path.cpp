#include "Binds/RsScriptAccess.h"
#include "Runtime/RsObjectId.h"
#include "RsBindsRegistry.h"

#include "Internal/RsRuntimeAccess.h"
#include "Rureal.h"
#include "Runtime/RsRuntimeHost.h"

#include "UObject/Class.h"
#include "UObject/Object.h"
#include "UObject/ObjectMacros.h"
#include "UObject/PropertyOptional.h"
#include "UObject/UnrealType.h"

DECLARE_RUREAL_BINDER_CONTINUATION(Bind_RsScript)
{
using namespace Rureal::Script;

	int32 GetPathContainerLength(uint64 ObjectId, const Rureal::Interop::FRsScriptAccessPath* Path)
	{
		UObject* Object = ResolveObject(ObjectId);
		FProperty* Property = nullptr;
		uint8* Data = nullptr;
		if (!ResolveAccessPath(Object, Path, Property, Data))
		{
			return -1;
		}

		if (FArrayProperty* Array = CastField<FArrayProperty>(Property))
		{
			return FScriptArrayHelper(Array, Data).Num();
		}
		if (FSetProperty* Set = CastField<FSetProperty>(Property))
		{
			return FScriptSetHelper(Set, Data).Num();
		}
		if (FMapProperty* Map = CastField<FMapProperty>(Property))
		{
			return FScriptMapHelper(Map, Data).Num();
		}

		return -1;
	}

	bool ResizePathArray(uint64 ObjectId, const Rureal::Interop::FRsScriptAccessPath* Path, int32 Length)
	{
		UObject* Object = ResolveObject(ObjectId);
		FProperty* Property = nullptr;
		uint8* Data = nullptr;
		if (!ResolveAccessPath(Object, Path, Property, Data, true) || Length < 0)
		{
			return false;
		}

		FArrayProperty* Array = CastField<FArrayProperty>(Property);
		if (Array == nullptr)
		{
			return false;
		}

		FScriptArrayHelper(Array, Data).Resize(Length);
		return true;
	}

	bool ClearPathContainer(uint64 ObjectId, const Rureal::Interop::FRsScriptAccessPath* Path)
	{
		UObject* Object = ResolveObject(ObjectId);
		FProperty* Property = nullptr;
		uint8* Data = nullptr;
		if (!ResolveAccessPath(Object, Path, Property, Data, true))
		{
			return false;
		}

		if (FArrayProperty* Array = CastField<FArrayProperty>(Property))
		{
			FScriptArrayHelper(Array, Data).EmptyValues();
			return true;
		}
		if (FSetProperty* Set = CastField<FSetProperty>(Property))
		{
			FScriptSetHelper(Set, Data).EmptyElements();
			return true;
		}
		if (FMapProperty* Map = CastField<FMapProperty>(Property))
		{
			FScriptMapHelper(Map, Data).EmptyValues();
			return true;
		}

		return false;
	}

	bool SelectPathElement(
		FProperty* ContainerProperty,
		uint8* ContainerData,
		int32 Index,
		uint32 Side,
		FProperty*& OutProperty,
		uint8*& OutData)
	{
		if (FArrayProperty* Array = CastField<FArrayProperty>(ContainerProperty))
		{
			FScriptArrayHelper Helper(Array, ContainerData);
			if (!Helper.IsValidIndex(Index) || Array->Inner == nullptr)
			{
				return false;
			}

			OutProperty = Array->Inner;
			OutData = Helper.GetRawPtr(Index);
			return true;
		}

		if (FSetProperty* Set = CastField<FSetProperty>(ContainerProperty))
		{
			FScriptSetHelper Helper(Set, ContainerData);
			const int32 Internal = Helper.FindInternalIndex(Index);
			if (Internal == INDEX_NONE || Set->ElementProp == nullptr)
			{
				return false;
			}

			OutProperty = Set->ElementProp;
			OutData = Helper.GetElementPtr(Internal);
			return true;
		}

		if (FMapProperty* Map = CastField<FMapProperty>(ContainerProperty))
		{
			FScriptMapHelper Helper(Map, ContainerData);
			const int32 Internal = Helper.FindInternalIndex(Index);
			if (Internal == INDEX_NONE)
			{
				return false;
			}

			if (Side == Rureal::Interop::PathSide::Key)
			{
				OutProperty = Map->KeyProp;
				OutData = Helper.GetKeyPtr(Internal);
			}
			else
			{
				OutProperty = Map->ValueProp;
				OutData = Helper.GetValuePtr(Internal);
			}
			return OutProperty != nullptr;
		}

		// 标量属性访问会忽略元素选择器。
		OutProperty = ContainerProperty;
		OutData = ContainerData;
		return true;
	}

	double GetPathElementNumber(
		uint64 ObjectId,
		const Rureal::Interop::FRsScriptAccessPath* Path,
		int32 Index,
		uint32 Kind,
		uint32 Side)
	{
		UObject* Object = ResolveObject(ObjectId);
		FProperty* Property = nullptr;
		uint8* Data = nullptr;
		if (!ResolveAccessPath(Object, Path, Property, Data)
			|| !SelectPathElement(Property, Data, Index, Side, Property, Data))
		{
			return 0.0;
		}

		return GetValueNumber(Property, Data, Kind);
	}

	bool SetPathElementNumber(
		uint64 ObjectId,
		const Rureal::Interop::FRsScriptAccessPath* Path,
		int32 Index,
		uint32 Kind,
		uint32 Side,
		double Value)
	{
		UObject* Object = ResolveObject(ObjectId);
		FProperty* Property = nullptr;
		uint8* Data = nullptr;
		if (!ResolveAccessPath(Object, Path, Property, Data, true)
			|| !SelectPathElement(Property, Data, Index, Side, Property, Data))
		{
			return false;
		}

		if (CastField<FSetProperty>(Property) != nullptr)
		{
			return false;
		}
		if (CastField<FMapProperty>(Property) != nullptr && Side == Rureal::Interop::PathSide::Key)
		{
			return false;
		}

		return SetValueNumber(Property, Data, Kind, Value);
	}

	int32 GetPathElementString(
		uint64 ObjectId,
		const Rureal::Interop::FRsScriptAccessPath* Path,
		int32 Index,
		uint32 Kind,
		uint32 Side,
		ANSICHAR* Out,
		int32 Capacity)
	{
		UObject* Object = ResolveObject(ObjectId);
		FProperty* Property = nullptr;
		uint8* Data = nullptr;
		if ((Kind != static_cast<uint32>(Rureal::Interop::EScriptTypeKind::String)
				&& Kind != static_cast<uint32>(Rureal::Interop::EScriptTypeKind::Name)
				&& Kind != static_cast<uint32>(Rureal::Interop::EScriptTypeKind::Text)
				&& Kind != static_cast<uint32>(Rureal::Interop::EScriptTypeKind::Utf8String)
				&& Kind != static_cast<uint32>(Rureal::Interop::EScriptTypeKind::FieldPath)
				&& Kind != static_cast<uint32>(Rureal::Interop::EScriptTypeKind::SoftObject)
				&& Kind != static_cast<uint32>(Rureal::Interop::EScriptTypeKind::SoftClass))
			|| !ResolveAccessPath(Object, Path, Property, Data)
			|| !SelectPathElement(Property, Data, Index, Side, Property, Data))
		{
			return -1;
		}

		return GetValueString(Property, Data, Out, Capacity);
	}

	bool SetPathElementString(
		uint64 ObjectId,
		const Rureal::Interop::FRsScriptAccessPath* Path,
		int32 Index,
		uint32 Kind,
		uint32 Side,
		const ANSICHAR* Value)
	{
		UObject* Object = ResolveObject(ObjectId);
		FProperty* Property = nullptr;
		uint8* Data = nullptr;
		if ((Kind != static_cast<uint32>(Rureal::Interop::EScriptTypeKind::String)
				&& Kind != static_cast<uint32>(Rureal::Interop::EScriptTypeKind::Name)
				&& Kind != static_cast<uint32>(Rureal::Interop::EScriptTypeKind::Text)
				&& Kind != static_cast<uint32>(Rureal::Interop::EScriptTypeKind::Utf8String)
				&& Kind != static_cast<uint32>(Rureal::Interop::EScriptTypeKind::FieldPath)
				&& Kind != static_cast<uint32>(Rureal::Interop::EScriptTypeKind::SoftObject)
				&& Kind != static_cast<uint32>(Rureal::Interop::EScriptTypeKind::SoftClass))
			|| !ResolveAccessPath(Object, Path, Property, Data, true)
			|| !SelectPathElement(Property, Data, Index, Side, Property, Data))
		{
			return false;
		}

		if (CastField<FSetProperty>(Property) != nullptr)
		{
			return false;
		}
		if (CastField<FMapProperty>(Property) != nullptr && Side == Rureal::Interop::PathSide::Key)
		{
			return false;
		}

		return SetValueString(Property, Data, Value);
	}

	uint64 GetPathElementObject(
		uint64 ObjectId,
		const Rureal::Interop::FRsScriptAccessPath* Path,
		int32 Index,
		uint32 Side)
	{
		UObject* Object = ResolveObject(ObjectId);
		FProperty* Property = nullptr;
		uint8* Data = nullptr;
		if (!ResolveAccessPath(Object, Path, Property, Data)
			|| !SelectPathElement(Property, Data, Index, Side, Property, Data))
		{
			return 0;
		}

		UObject* Value = GetObjectFromValue(Property, Data);
		return Value != nullptr ? Rureal::Interop::MakeObjectId(Value) : 0;
	}

	bool SetPathElementObject(
		uint64 ObjectId,
		const Rureal::Interop::FRsScriptAccessPath* Path,
		int32 Index,
		uint32 Side,
		uint64 Value)
	{
		UObject* Object = ResolveObject(ObjectId);
		FProperty* Property = nullptr;
		uint8* Data = nullptr;
		if (!ResolveAccessPath(Object, Path, Property, Data, true)
			|| !SelectPathElement(Property, Data, Index, Side, Property, Data))
		{
			return false;
		}

		if (CastField<FSetProperty>(Property) != nullptr)
		{
			return false;
		}
		if (CastField<FMapProperty>(Property) != nullptr && Side == Rureal::Interop::PathSide::Key)
		{
			return false;
		}

		return SetObjectOnValue(Property, Data, ResolveObject(Value));
	}

	bool IsPathOptionalSet(uint64 ObjectId, const Rureal::Interop::FRsScriptAccessPath* Path)
	{
		UObject* Object = ResolveObject(ObjectId);
		FProperty* Property = nullptr;
		uint8* Data = nullptr;
		if (!ResolveAccessPath(Object, Path, Property, Data, false, false))
		{
			return false;
		}

		if (FOptionalProperty* Optional = CastField<FOptionalProperty>(Property))
		{
			return Optional->IsSet(Data);
		}

		return false;
	}

	bool ClearPathOptional(uint64 ObjectId, const Rureal::Interop::FRsScriptAccessPath* Path)
	{
		UObject* Object = ResolveObject(ObjectId);
		FProperty* Property = nullptr;
		uint8* Data = nullptr;
		if (!ResolveAccessPath(Object, Path, Property, Data, false, false))
		{
			return false;
		}

		if (FOptionalProperty* Optional = CastField<FOptionalProperty>(Property))
		{
			Optional->MarkUnset(Data);
			return true;
		}

		return false;
	}

	UFunction* FindInterfaceFunction(UObject* Object, const FName& FunctionName)
	{
		if (Object == nullptr || Object->GetClass() == nullptr)
		{
			return nullptr;
		}

		if (UFunction* Function = Object->GetClass()->FindFunctionByName(FunctionName))
		{
			return Function;
		}

		for (UClass* Current = Object->GetClass(); Current != nullptr; Current = Current->GetSuperClass())
		{
			for (const FImplementedInterface& Interface : Current->Interfaces)
			{
				if (Interface.Class != nullptr)
				{
					if (UFunction* Function = Interface.Class->FindFunctionByName(FunctionName))
					{
						return Function;
					}
				}
			}
		}

		return nullptr;
	}

	bool CallInterfaceFunction(
		uint64 ObjectId,
		const ANSICHAR* FunctionName,
		const Rureal::Interop::FRsScriptValue* Args,
		int32 ArgCount,
		Rureal::Interop::FRsScriptValue* OutResult)
	{
		UObject* Object = ResolveObject(ObjectId);
		if (Object == nullptr || FunctionName == nullptr || ArgCount < 0 || (ArgCount > 0 && Args == nullptr))
		{
			return false;
		}

		UFunction* Function = FindInterfaceFunction(Object, FName(UTF8_TO_TCHAR(FunctionName)));
		if (Function == nullptr)
		{
			return false;
		}

		int32 ExpectedArgCount = 0;
		for (TFieldIterator<FProperty> It(Function); It && (It->PropertyFlags & CPF_Parm); ++It)
		{
			if ((It->PropertyFlags & CPF_ReturnParm) == 0)
			{
				++ExpectedArgCount;
			}
		}
		if (ArgCount != ExpectedArgCount)
		{
			return false;
		}

		const int32 ParmsSize = FMath::Max(static_cast<int32>(Function->ParmsSize), 1);
		uint8* Params = static_cast<uint8*>(FMemory::Malloc(ParmsSize, 16));
		FMemory::Memzero(Params, ParmsSize);

		uint8 ParamsLeft = Function->NumParms;
		for (TFieldIterator<FProperty> It(Function); It && ParamsLeft; ++It, --ParamsLeft)
		{
			It->InitializeValue_InContainer(Params);
		}

		int32 ArgIndex = 0;
		ParamsLeft = Function->NumParms;
		for (TFieldIterator<FProperty> It(Function); It && ParamsLeft; ++It, --ParamsLeft)
		{
			if ((It->PropertyFlags & CPF_ReturnParm) != 0)
			{
				continue;
			}
			if (ArgIndex >= ArgCount)
			{
				break;
			}

			ApplyScriptValue(*It, It->ContainerPtrToValuePtr<uint8>(Params), &Args[ArgIndex]);
			++ArgIndex;
		}

		Object->ProcessEvent(Function, Params);

		if (OutResult != nullptr)
		{
			if (FProperty* ReturnProperty = FindFProperty<FProperty>(Function, TEXT("ReturnValue")))
			{
				FillScriptValue(ReturnProperty, ReturnProperty->ContainerPtrToValuePtr<uint8>(Params), OutResult);
			}
		}

		ParamsLeft = Function->NumParms;
		for (TFieldIterator<FProperty> It(Function); It && ParamsLeft; ++It, --ParamsLeft)
		{
			It->DestroyValue_InContainer(Params);
		}
		FMemory::Free(Params);
		return true;
	}

	bool AddPathMapValue(
		uint64 ObjectId,
		const Rureal::Interop::FRsScriptAccessPath* Path,
		const Rureal::Interop::FRsScriptValue* Key,
		const Rureal::Interop::FRsScriptValue* Value)
	{
		UObject* Object = ResolveObject(ObjectId);
		FProperty* Property = nullptr;
		uint8* Data = nullptr;
		if (!ResolveAccessPath(Object, Path, Property, Data, true) || Key == nullptr || Value == nullptr)
		{
			return false;
		}

		FMapProperty* Map = CastField<FMapProperty>(Property);
		if (Map == nullptr || Map->KeyProp == nullptr || Map->ValueProp == nullptr)
		{
			return false;
		}

		void* KeyData = Map->KeyProp->AllocateAndInitializeValue();
		void* ValueData = Map->ValueProp->AllocateAndInitializeValue();
		const bool bApplied = ApplyScriptValue(Map->KeyProp, static_cast<uint8*>(KeyData), Key)
			&& ApplyScriptValue(Map->ValueProp, static_cast<uint8*>(ValueData), Value);
		if (bApplied)
		{
			FScriptMapHelper(Map, Data).AddPair(KeyData, ValueData);
		}

		Map->KeyProp->DestroyAndFreeValue(KeyData);
		Map->ValueProp->DestroyAndFreeValue(ValueData);
		return bApplied;
	}

	bool AddPathMapContainer(
		uint64 ObjectId,
		const Rureal::Interop::FRsScriptAccessPath* Path,
		const Rureal::Interop::FRsScriptValue* Key,
		uint32 ValueKind)
	{
		UObject* Object = ResolveObject(ObjectId);
		FProperty* Property = nullptr;
		uint8* Data = nullptr;
		if (!ResolveAccessPath(Object, Path, Property, Data, true) || Key == nullptr)
		{
			return false;
		}

		FMapProperty* Map = CastField<FMapProperty>(Property);
		if (Map == nullptr || Map->KeyProp == nullptr || Map->ValueProp == nullptr)
		{
			return false;
		}

		const bool bExpectedKind = (ValueKind == static_cast<uint32>(Rureal::Interop::EScriptTypeKind::Array)
				&& CastField<FArrayProperty>(Map->ValueProp) != nullptr)
			|| (ValueKind == static_cast<uint32>(Rureal::Interop::EScriptTypeKind::Set)
				&& CastField<FSetProperty>(Map->ValueProp) != nullptr)
			|| (ValueKind == static_cast<uint32>(Rureal::Interop::EScriptTypeKind::Map)
				&& CastField<FMapProperty>(Map->ValueProp) != nullptr)
			|| (ValueKind == static_cast<uint32>(Rureal::Interop::EScriptTypeKind::Struct)
				&& CastField<FStructProperty>(Map->ValueProp) != nullptr);
		if (!bExpectedKind)
		{
			return false;
		}

		void* KeyData = Map->KeyProp->AllocateAndInitializeValue();
		void* ValueData = Map->ValueProp->AllocateAndInitializeValue();
		const bool bApplied = ApplyScriptValue(Map->KeyProp, static_cast<uint8*>(KeyData), Key);
		if (bApplied)
		{
			FScriptMapHelper(Map, Data).AddPair(KeyData, ValueData);
		}

		Map->KeyProp->DestroyAndFreeValue(KeyData);
		Map->ValueProp->DestroyAndFreeValue(ValueData);
		return bApplied;
	}

	bool AddPathSetValue(
		uint64 ObjectId,
		const Rureal::Interop::FRsScriptAccessPath* Path,
		const Rureal::Interop::FRsScriptValue* Value)
	{
		UObject* Object = ResolveObject(ObjectId);
		FProperty* Property = nullptr;
		uint8* Data = nullptr;
		if (!ResolveAccessPath(Object, Path, Property, Data, true) || Value == nullptr)
		{
			return false;
		}

		FSetProperty* Set = CastField<FSetProperty>(Property);
		if (Set == nullptr || Set->ElementProp == nullptr)
		{
			return false;
		}

		void* ElementData = Set->ElementProp->AllocateAndInitializeValue();
		const bool bApplied = ApplyScriptValue(Set->ElementProp, static_cast<uint8*>(ElementData), Value);
		if (bApplied)
		{
			FScriptSetHelper(Set, Data).AddElement(ElementData);
		}

		Set->ElementProp->DestroyAndFreeValue(ElementData);
		return bApplied;
	}
	BIND_RUREAL_FUNCTION(GetPathContainerLength)
	BIND_RUREAL_FUNCTION(ResizePathArray)
	BIND_RUREAL_FUNCTION(ClearPathContainer)
	BIND_RUREAL_FUNCTION(GetPathElementNumber)
	BIND_RUREAL_FUNCTION(SetPathElementNumber)
	BIND_RUREAL_FUNCTION(GetPathElementString)
	BIND_RUREAL_FUNCTION(SetPathElementString)
	BIND_RUREAL_FUNCTION(GetPathElementObject)
	BIND_RUREAL_FUNCTION(SetPathElementObject)
	BIND_RUREAL_FUNCTION(AddPathMapValue)
	BIND_RUREAL_FUNCTION(AddPathMapContainer)
	BIND_RUREAL_FUNCTION(AddPathSetValue)
	BIND_RUREAL_FUNCTION(IsPathOptionalSet)
	BIND_RUREAL_FUNCTION(ClearPathOptional)
	BIND_RUREAL_FUNCTION(CallInterfaceFunction)
}

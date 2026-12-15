#include "Binds/RsScriptAccess.h"
#include "Runtime/RsObjectId.h"
#include "RsKeyedBinding.h"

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

	FProperty* FindStructField(
		UObject* Object,
		const ANSICHAR* PropertyPath,
		const ANSICHAR* FieldName,
		uint8** OutData,
		bool bForWrite,
		bool bKeepOptionalWrapper = false,
		bool bDeferOptionalTextWrite = false)
	{
		if (!IsInGameThread() || Object == nullptr || PropertyPath == nullptr || FieldName == nullptr)
		{
			return nullptr;
		}

		FString Path = UTF8_TO_TCHAR(PropertyPath);
		TArray<FString> Segments;
		Path.ParseIntoArray(Segments, TEXT("."), true);
		if (Segments.IsEmpty())
		{
			return nullptr;
		}

		FProperty* TopProperty = FindFProperty<FProperty>(Object->GetClass(), FName(*Segments[0]));
		FStructProperty* TopStruct = CastField<FStructProperty>(TopProperty);
		if (!CanAccessPropertyStorage(TopStruct, bForWrite) || TopStruct->Struct == nullptr)
		{
			return nullptr;
		}

		void* StructData = TopStruct->ContainerPtrToValuePtr<void>(Object);
		UScriptStruct* Struct = TopStruct->Struct;
		for (int32 Index = 1; Index < Segments.Num(); ++Index)
		{
			FStructProperty* InnerProperty = FindFProperty<FStructProperty>(Struct, FName(*Segments[Index]));
			if (!CanAccessPropertyStorage(InnerProperty, bForWrite) || InnerProperty->Struct == nullptr)
			{
				return nullptr;
			}

			StructData = InnerProperty->ContainerPtrToValuePtr<void>(StructData);
			Struct = InnerProperty->Struct;
		}

		FProperty* Field = FindFProperty<FProperty>(Struct, FName(UTF8_TO_TCHAR(FieldName)));
		if (!CanAccessPropertyStorage(Field, bForWrite))
		{
			return nullptr;
		}

		uint8* Data = Field->ContainerPtrToValuePtr<uint8>(StructData);
		if (FOptionalProperty* Optional = CastField<FOptionalProperty>(Field);
			Optional != nullptr && !bKeepOptionalWrapper && !(bDeferOptionalTextWrite && IsOptionalTextProperty(Optional)))
		{
			if (bForWrite)
			{
				// Keep the wrapper: the leaf writer stages the payload and publishes Some
				// only after validation and conversion succeed.
			}
			else
			{
				if (!Optional->IsSet(Data))
				{
					return nullptr;
				}

				Data = const_cast<uint8*>(static_cast<const uint8*>(Optional->GetValuePointerForRead(Data)));
				Field = Optional->GetValueProperty();
				if (Field == nullptr)
				{
					return nullptr;
				}
			}
		}

		*OutData = Data;
		return Field;
	}

	double GetStructFieldNumber(uint64 ObjectId, const ANSICHAR* PropertyName, const ANSICHAR* FieldName, uint32 Kind)
	{
		uint8* Data = nullptr;
		FProperty* Property = FindStructField(ResolveObject(ObjectId), PropertyName, FieldName, &Data, false, /*bKeepOptionalWrapper=*/true);
		return GetValueNumber(Property, Data, Kind);
	}

	bool SetStructFieldNumber(uint64 ObjectId, const ANSICHAR* PropertyName, const ANSICHAR* FieldName, uint32 Kind, double Value)
	{
		uint8* Data = nullptr;
		FProperty* Property = FindStructField(ResolveObject(ObjectId), PropertyName, FieldName, &Data, true, /*bKeepOptionalWrapper=*/true);
		if (Property == nullptr || Data == nullptr)
		{
			return false;
		}

		return SetValueNumber(Property, Data, Kind, Value);
	}

	uint64 GetStructFieldBits(uint64 ObjectId, const ANSICHAR* PropertyName, const ANSICHAR* FieldName, uint32 Kind)
	{
		uint8* Data = nullptr;
		FProperty* Property = FindStructField(ResolveObject(ObjectId), PropertyName, FieldName, &Data, false);
		if (Property == nullptr || Data == nullptr)
		{
			return 0;
		}

		return GetValueBits(Property, Data, Kind);
	}

	bool GetStructFieldBitsChecked(uint64 ObjectId, const ANSICHAR* PropertyName, const ANSICHAR* FieldName, uint32 Kind, uint64* OutValue)
	{
		if (OutValue == nullptr)
		{
			return false;
		}

		uint8* Data = nullptr;
		FProperty* Property = FindStructField(ResolveObject(ObjectId), PropertyName, FieldName, &Data, false);
		if (Property == nullptr || Data == nullptr)
		{
			return false;
		}

		return TryGetValueBits(Property, Data, Kind, *OutValue);
	}

	bool SetStructFieldBits(uint64 ObjectId, const ANSICHAR* PropertyName, const ANSICHAR* FieldName, uint32 Kind, uint64 Value)
	{
		uint8* Data = nullptr;
		FProperty* Property = FindStructField(ResolveObject(ObjectId), PropertyName, FieldName, &Data, true, /*bKeepOptionalWrapper=*/true);
		if (Property == nullptr || Data == nullptr)
		{
			return false;
		}

		return SetValueBits(Property, Data, Kind, Value);
	}

	int32 GetStructFieldString(uint64 ObjectId, const ANSICHAR* PropertyName, const ANSICHAR* FieldName, ANSICHAR* Out, int32 Capacity)
	{
		uint8* Data = nullptr;
		FProperty* Property = FindStructField(ResolveObject(ObjectId), PropertyName, FieldName, &Data, false);
		if (Property == nullptr || Data == nullptr)
		{
			return -1;
		}

		return GetValueString(Property, Data, Out, Capacity);
	}

	bool SetStructFieldString(uint64 ObjectId, const ANSICHAR* PropertyName, const ANSICHAR* FieldName, const ANSICHAR* Value)
	{
		if (Value == nullptr)
		{
			return false;
		}

		uint8* Data = nullptr;
		FProperty* Property = FindStructField(
			ResolveObject(ObjectId), PropertyName, FieldName, &Data, true, /*bKeepOptionalWrapper=*/true);
		if (Property == nullptr || Data == nullptr)
		{
			return false;
		}

		return SetValueString(Property, Data, Value);
	}

	uint64 GetStructFieldObject(uint64 ObjectId, const ANSICHAR* PropertyName, const ANSICHAR* FieldName)
	{
		uint8* Data = nullptr;
		FProperty* Property = FindStructField(ResolveObject(ObjectId), PropertyName, FieldName, &Data, false);
		if (Property == nullptr || Data == nullptr)
		{
			return 0;
		}

		UObject* Value = GetObjectFromValue(Property, Data);
		return Value != nullptr ? Rureal::Interop::MakeObjectId(Value) : 0;
	}

	bool SetStructFieldObject(uint64 ObjectId, const ANSICHAR* PropertyName, const ANSICHAR* FieldName, uint64 Value)
	{
		uint8* Data = nullptr;
		FProperty* Property = FindStructField(
			ResolveObject(ObjectId), PropertyName, FieldName, &Data, true, /*bKeepOptionalWrapper=*/true);
		if (Property == nullptr || Data == nullptr)
		{
			return false;
		}

		return SetObjectIdOnValue(Property, Data, Value);
	}
#include "../../../../Rust/crates/rureal-core/keyed_bindings_rsscript_structs.inl"
#include "../../../../Rust/crates/rureal-core/reflection_bindings_structs.inl"
}

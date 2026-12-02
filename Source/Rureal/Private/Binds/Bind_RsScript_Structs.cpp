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

	FProperty* FindStructField(
		UObject* Object,
		const ANSICHAR* PropertyPath,
		const ANSICHAR* FieldName,
		uint8** OutData,
		bool bForWrite)
	{
		if (Object == nullptr || PropertyPath == nullptr || FieldName == nullptr)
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
		if (TopStruct == nullptr || TopStruct->Struct == nullptr)
		{
			return nullptr;
		}

		void* StructData = TopStruct->ContainerPtrToValuePtr<void>(Object);
		UScriptStruct* Struct = TopStruct->Struct;
		for (int32 Index = 1; Index < Segments.Num(); ++Index)
		{
			FStructProperty* InnerProperty = FindFProperty<FStructProperty>(Struct, FName(*Segments[Index]));
			if (InnerProperty == nullptr || InnerProperty->Struct == nullptr)
			{
				return nullptr;
			}

			StructData = InnerProperty->ContainerPtrToValuePtr<void>(StructData);
			Struct = InnerProperty->Struct;
		}

		FProperty* Field = FindFProperty<FProperty>(Struct, FName(UTF8_TO_TCHAR(FieldName)));
		if (Field == nullptr)
		{
			return nullptr;
		}

		uint8* Data = Field->ContainerPtrToValuePtr<uint8>(StructData);
		if (FOptionalProperty* Optional = CastField<FOptionalProperty>(Field))
		{
			if (bForWrite)
			{
				Data = static_cast<uint8*>(Optional->MarkSetAndGetInitializedValuePointerToReplace(Data));
			}
			else if (!Optional->IsSet(Data))
			{
				return nullptr;
			}

			Field = Optional->GetValueProperty();
			if (Field == nullptr)
			{
				return nullptr;
			}
		}

		*OutData = Data;
		return Field;
	}

	double GetStructFieldNumber(uint64 ObjectId, const ANSICHAR* PropertyName, const ANSICHAR* FieldName, uint32 Kind)
	{
		uint8* Data = nullptr;
		FProperty* Property = FindStructField(ResolveObject(ObjectId), PropertyName, FieldName, &Data, false);
		if (Property == nullptr || Data == nullptr)
		{
			return 0.0;
		}

		return GetValueNumber(Property, Data, Kind);
	}

	bool SetStructFieldNumber(uint64 ObjectId, const ANSICHAR* PropertyName, const ANSICHAR* FieldName, uint32 Kind, double Value)
	{
		uint8* Data = nullptr;
		FProperty* Property = FindStructField(ResolveObject(ObjectId), PropertyName, FieldName, &Data, true);
		if (Property == nullptr || Data == nullptr)
		{
			return false;
		}

		return SetValueNumber(Property, Data, Kind, Value);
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
		uint8* Data = nullptr;
		FProperty* Property = FindStructField(ResolveObject(ObjectId), PropertyName, FieldName, &Data, true);
		if (Property == nullptr || Data == nullptr || Value == nullptr)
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
		FProperty* Property = FindStructField(ResolveObject(ObjectId), PropertyName, FieldName, &Data, true);
		if (Property == nullptr || Data == nullptr)
		{
			return false;
		}

		return SetObjectOnValue(Property, Data, ResolveObject(Value));
	}
	BIND_RUREAL_FUNCTION(GetStructFieldNumber)
	BIND_RUREAL_FUNCTION(SetStructFieldNumber)
	BIND_RUREAL_FUNCTION(GetStructFieldString)
	BIND_RUREAL_FUNCTION(SetStructFieldString)
	BIND_RUREAL_FUNCTION(GetStructFieldObject)
	BIND_RUREAL_FUNCTION(SetStructFieldObject)
}

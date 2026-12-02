#include "Binds/RsScriptAccess.h"
#include "Runtime/RsObjectId.h"

#include "Internal/RsRuntimeAccess.h"
#include "Rureal.h"
#include "Containers/Utf8String.h"
#include "Runtime/RsRuntimeHost.h"

#include "UObject/Class.h"
#include "UObject/Object.h"
#include "UObject/ObjectMacros.h"
#include "UObject/FieldPathProperty.h"
#include "UObject/PropertyOptional.h"
#include "UObject/ScriptInterface.h"
#include "UObject/UnrealType.h"
#include "UObject/UObjectGlobals.h"

namespace Rureal::Script
{
	namespace
	{
		/** 游戏线程上的属性查找缓存，以类与属性名作为键。 */
		TMap<TWeakObjectPtr<UClass>, TMap<FName, FProperty*>> GPropertyCache;
	}

	UObject* ResolveObject(uint64 ObjectId)
	{
		FRurealRuntimeHost* Host = RsGetRuntimeHost();
		return Host != nullptr ? Host->ResolveObjectId(ObjectId) : nullptr;
	}

	FProperty* FindScriptProperty(UObject* Object, const ANSICHAR* PropertyName)
	{
		if (Object == nullptr || PropertyName == nullptr)
		{
			return nullptr;
		}

		UClass* Class = Object->GetClass();
		const FName Name(UTF8_TO_TCHAR(PropertyName));
		TMap<FName, FProperty*>& ClassCache = GPropertyCache.FindOrAdd(Class);
		if (FProperty** Cached = ClassCache.Find(Name))
		{
			return *Cached;
		}

		FProperty* Property = FindFProperty<FProperty>(Class, Name);
		ClassCache.Add(Name, Property);
		return Property;
	}

	void ResetScriptPropertyCache()
	{
		GPropertyCache.Empty();
	}

	int32 WriteUtf8(const FString& Value, ANSICHAR* Out, int32 Capacity)
	{
		FTCHARToUTF8 Utf8(*Value);
		const int32 Length = Utf8.Length();

		if (Out != nullptr && Capacity > Length)
		{
			FMemory::Memcpy(Out, Utf8.Get(), Length);
			Out[Length] = '\0';
		}

		return Length;
	}

	bool ResolvePropertyPath(UObject* Object, const FString& Path, FProperty*& OutProperty, uint8*& OutData)
	{
		if (Object == nullptr)
		{
			return false;
		}

		TArray<FString> Segments;
		Path.ParseIntoArray(Segments, TEXT("."), true);
		if (Segments.IsEmpty())
		{
			return false;
		}

		FProperty* Property = FindFProperty<FProperty>(Object->GetClass(), FName(*Segments[0]));
		if (Property == nullptr)
		{
			return false;
		}

		uint8* Data = Property->ContainerPtrToValuePtr<uint8>(Object);
		for (int32 Index = 1; Index < Segments.Num(); ++Index)
		{
			FStructProperty* StructProperty = CastField<FStructProperty>(Property);
			if (StructProperty == nullptr || StructProperty->Struct == nullptr)
			{
				return false;
			}

			Property = FindFProperty<FProperty>(StructProperty->Struct, FName(*Segments[Index]));
			if (Property == nullptr)
			{
				return false;
			}

			Data = Property->ContainerPtrToValuePtr<uint8>(Data);
		}

		OutProperty = Property;
		OutData = Data;
		return true;
	}

	bool ResolveAccessPath(
		UObject* Object,
		const Rureal::Interop::FRsScriptAccessPath* Path,
		FProperty*& OutProperty,
		uint8*& OutData,
		bool bForWrite,
		bool bResolveOptional)
	{
		if (Object == nullptr || Path == nullptr || Path->Property == nullptr || Path->SegmentCount < 0)
		{
			return false;
		}

		if (Path->SegmentCount > 0 && Path->Segments == nullptr)
		{
			return false;
		}

		FProperty* Property = nullptr;
		uint8* Data = nullptr;
		if (!ResolvePropertyPath(Object, FString(UTF8_TO_TCHAR(Path->Property)), Property, Data))
		{
			return false;
		}

		for (int32 Index = 0; Index < Path->SegmentCount; ++Index)
		{
			const Rureal::Interop::FRsScriptPathSegment& Segment = Path->Segments[Index];
			if (Segment.Index < 0)
			{
				return false;
			}

			switch (static_cast<Rureal::Interop::EScriptTypeKind>(Segment.Kind))
			{
			case Rureal::Interop::EScriptTypeKind::Array:
			{
				FArrayProperty* Array = CastField<FArrayProperty>(Property);
				if (Array == nullptr || Array->Inner == nullptr)
				{
					return false;
				}

				FScriptArrayHelper Helper(Array, Data);
				if (!Helper.IsValidIndex(Segment.Index))
				{
					return false;
				}

				Data = Helper.GetRawPtr(Segment.Index);
				Property = Array->Inner;
				break;
			}
			case Rureal::Interop::EScriptTypeKind::Set:
			{
				FSetProperty* Set = CastField<FSetProperty>(Property);
				if (Set == nullptr || Set->ElementProp == nullptr)
				{
					return false;
				}

				FScriptSetHelper Helper(Set, Data);
				const int32 Internal = Helper.FindInternalIndex(Segment.Index);
				if (Internal == INDEX_NONE)
				{
					return false;
				}

				Data = Helper.GetElementPtr(Internal);
				Property = Set->ElementProp;
				break;
			}
			case Rureal::Interop::EScriptTypeKind::Map:
			{
				FMapProperty* Map = CastField<FMapProperty>(Property);
				if (Map == nullptr || Map->ValueProp == nullptr)
				{
					return false;
				}

				FScriptMapHelper Helper(Map, Data);
				const int32 Internal = Helper.FindInternalIndex(Segment.Index);
				if (Internal == INDEX_NONE)
				{
					return false;
				}

				if (Segment.Side == Rureal::Interop::PathSide::Key)
				{
					Data = Helper.GetKeyPtr(Internal);
					Property = Map->KeyProp;
				}
				else
				{
					Data = Helper.GetValuePtr(Internal);
					Property = Map->ValueProp;
				}
				break;
			}
			default:
				return false;
			}
		}

		if (Path->Field != nullptr)
		{
			TArray<FString> Fields;
			FString(UTF8_TO_TCHAR(Path->Field)).ParseIntoArray(Fields, TEXT("."), true);
			for (const FString& FieldName : Fields)
			{
				FStructProperty* StructProperty = CastField<FStructProperty>(Property);
				if (StructProperty == nullptr || StructProperty->Struct == nullptr)
				{
					return false;
				}

				FProperty* Field = FindFProperty<FProperty>(StructProperty->Struct, FName(*FieldName));
				if (Field == nullptr)
				{
					return false;
				}

				Data = Field->ContainerPtrToValuePtr<uint8>(Data);
				Property = Field;
			}
		}

		OutProperty = Property;
		OutData = Data;

		if (bResolveOptional)
		{
			if (FOptionalProperty* Optional = CastField<FOptionalProperty>(Property))
			{
				if (bForWrite)
				{
					Data = static_cast<uint8*>(Optional->MarkSetAndGetInitializedValuePointerToReplace(Data));
				}
				else if (!Optional->IsSet(Data))
				{
					return false;
				}

				Property = Optional->GetValueProperty();
				if (Property == nullptr)
				{
					return false;
				}

				OutProperty = Property;
				OutData = Data;
			}
		}

		return true;
	}

	double GetValueNumber(FProperty* Property, uint8* Data, uint32 Kind)
	{
		if (Property == nullptr || Data == nullptr)
		{
			return 0.0;
		}

		if (FOptionalProperty* Optional = CastField<FOptionalProperty>(Property))
		{
			if (!Optional->IsSet(Data))
			{
				return 0.0;
			}

			return GetValueNumber(Optional->GetValueProperty(), Data, Kind);
		}

		const Rureal::Interop::EScriptTypeKind TypeKind = static_cast<Rureal::Interop::EScriptTypeKind>(Kind);

		// 枚举属性通过底层数值属性读写，UENUM 的存储宽度由反射决定。
		if (TypeKind == Rureal::Interop::EScriptTypeKind::Int32
			|| TypeKind == Rureal::Interop::EScriptTypeKind::UInt8
			|| TypeKind == Rureal::Interop::EScriptTypeKind::Enum)
		{
			if (FEnumProperty* EnumProperty = CastField<FEnumProperty>(Property))
			{
				if (FNumericProperty* Underlying = EnumProperty->GetUnderlyingProperty())
				{
					return static_cast<double>(Underlying->GetSignedIntPropertyValue(Data));
				}
			}
		}

		switch (TypeKind)
		{
		case Rureal::Interop::EScriptTypeKind::Int32:
			if (FIntProperty* IntProperty = CastField<FIntProperty>(Property))
			{
				return static_cast<double>(IntProperty->GetPropertyValue(Data));
			}
			break;
		case Rureal::Interop::EScriptTypeKind::Float:
			if (FFloatProperty* FloatProperty = CastField<FFloatProperty>(Property))
			{
				return static_cast<double>(FloatProperty->GetPropertyValue(Data));
			}
			break;
		case Rureal::Interop::EScriptTypeKind::Double:
			if (FDoubleProperty* DoubleProperty = CastField<FDoubleProperty>(Property))
			{
				return DoubleProperty->GetPropertyValue(Data);
			}
			break;
		case Rureal::Interop::EScriptTypeKind::Bool:
			if (FBoolProperty* BoolProperty = CastField<FBoolProperty>(Property))
			{
				return BoolProperty->GetPropertyValue(Data) ? 1.0 : 0.0;
			}
			break;
		case Rureal::Interop::EScriptTypeKind::UInt8:
			if (FByteProperty* ByteProperty = CastField<FByteProperty>(Property))
			{
				return static_cast<double>(ByteProperty->GetPropertyValue(Data));
			}
			break;
		case Rureal::Interop::EScriptTypeKind::Int16:
			if (FInt16Property* Int16Property = CastField<FInt16Property>(Property))
			{
				return static_cast<double>(Int16Property->GetPropertyValue(Data));
			}
			break;
		case Rureal::Interop::EScriptTypeKind::UInt16:
			if (FUInt16Property* UInt16Property = CastField<FUInt16Property>(Property))
			{
				return static_cast<double>(UInt16Property->GetPropertyValue(Data));
			}
			break;
		case Rureal::Interop::EScriptTypeKind::Int64:
			if (FInt64Property* Int64Property = CastField<FInt64Property>(Property))
			{
				return static_cast<double>(Int64Property->GetPropertyValue(Data));
			}
			break;
		case Rureal::Interop::EScriptTypeKind::UInt64:
			if (FUInt64Property* UInt64Property = CastField<FUInt64Property>(Property))
			{
				return static_cast<double>(UInt64Property->GetPropertyValue(Data));
			}
			break;
		case Rureal::Interop::EScriptTypeKind::Int8:
			if (FInt8Property* Int8Property = CastField<FInt8Property>(Property))
			{
				return static_cast<double>(Int8Property->GetPropertyValue(Data));
			}
			break;
		case Rureal::Interop::EScriptTypeKind::Enum:
			if (FEnumProperty* EnumProperty = CastField<FEnumProperty>(Property))
			{
				if (FNumericProperty* Underlying = EnumProperty->GetUnderlyingProperty())
				{
					return static_cast<double>(Underlying->GetSignedIntPropertyValue(Data));
				}
			}
			break;
		default:
			break;
		}

		return 0.0;
	}

	bool SetValueNumber(FProperty* Property, uint8* Data, uint32 Kind, double Value)
	{
		if (Property == nullptr || Data == nullptr)
		{
			return false;
		}

		if (FOptionalProperty* Optional = CastField<FOptionalProperty>(Property))
		{
			Data = static_cast<uint8*>(Optional->MarkSetAndGetInitializedValuePointerToReplace(Data));
			return SetValueNumber(Optional->GetValueProperty(), Data, Kind, Value);
		}

		const Rureal::Interop::EScriptTypeKind TypeKind = static_cast<Rureal::Interop::EScriptTypeKind>(Kind);

		// 枚举属性通过底层数值属性写入，UENUM 的存储宽度由反射决定。
		if (TypeKind == Rureal::Interop::EScriptTypeKind::Int32
			|| TypeKind == Rureal::Interop::EScriptTypeKind::UInt8
			|| TypeKind == Rureal::Interop::EScriptTypeKind::Enum)
		{
			if (FEnumProperty* EnumProperty = CastField<FEnumProperty>(Property))
			{
				if (FNumericProperty* Underlying = EnumProperty->GetUnderlyingProperty())
				{
					Underlying->SetIntPropertyValue(Data, static_cast<int64>(Value));
					return true;
				}
			}
		}

		switch (TypeKind)
		{
		case Rureal::Interop::EScriptTypeKind::Int32:
			if (FIntProperty* IntProperty = CastField<FIntProperty>(Property))
			{
				IntProperty->SetPropertyValue(Data, static_cast<int32>(Value));
				return true;
			}
			break;
		case Rureal::Interop::EScriptTypeKind::Float:
			if (FFloatProperty* FloatProperty = CastField<FFloatProperty>(Property))
			{
				FloatProperty->SetPropertyValue(Data, static_cast<float>(Value));
				return true;
			}
			break;
		case Rureal::Interop::EScriptTypeKind::Double:
			if (FDoubleProperty* DoubleProperty = CastField<FDoubleProperty>(Property))
			{
				DoubleProperty->SetPropertyValue(Data, Value);
				return true;
			}
			break;
		case Rureal::Interop::EScriptTypeKind::Bool:
			if (FBoolProperty* BoolProperty = CastField<FBoolProperty>(Property))
			{
				BoolProperty->SetPropertyValue(Data, Value != 0.0);
				return true;
			}
			break;
		case Rureal::Interop::EScriptTypeKind::UInt8:
			if (FByteProperty* ByteProperty = CastField<FByteProperty>(Property))
			{
				ByteProperty->SetPropertyValue(Data, static_cast<uint8>(Value));
				return true;
			}
			break;
		case Rureal::Interop::EScriptTypeKind::Int16:
			if (FInt16Property* Int16Property = CastField<FInt16Property>(Property))
			{
				Int16Property->SetPropertyValue(Data, static_cast<int16>(Value));
				return true;
			}
			break;
		case Rureal::Interop::EScriptTypeKind::UInt16:
			if (FUInt16Property* UInt16Property = CastField<FUInt16Property>(Property))
			{
				UInt16Property->SetPropertyValue(Data, static_cast<uint16>(Value));
				return true;
			}
			break;
		case Rureal::Interop::EScriptTypeKind::Int64:
			if (FInt64Property* Int64Property = CastField<FInt64Property>(Property))
			{
				Int64Property->SetPropertyValue(Data, static_cast<int64>(Value));
				return true;
			}
			break;
		case Rureal::Interop::EScriptTypeKind::UInt64:
			if (FUInt64Property* UInt64Property = CastField<FUInt64Property>(Property))
			{
				UInt64Property->SetPropertyValue(Data, static_cast<uint64>(Value));
				return true;
			}
			break;
		case Rureal::Interop::EScriptTypeKind::Int8:
			if (FInt8Property* Int8Property = CastField<FInt8Property>(Property))
			{
				Int8Property->SetPropertyValue(Data, static_cast<int8>(Value));
				return true;
			}
			break;
		case Rureal::Interop::EScriptTypeKind::Enum:
			if (FEnumProperty* EnumProperty = CastField<FEnumProperty>(Property))
			{
				if (FNumericProperty* Underlying = EnumProperty->GetUnderlyingProperty())
				{
					Underlying->SetIntPropertyValue(Data, static_cast<int64>(Value));
					return true;
				}
			}
			break;
		default:
			break;
		}

		return false;
	}

	int32 GetValueString(FProperty* Property, uint8* Data, ANSICHAR* Out, int32 Capacity)
	{
		if (Property == nullptr || Data == nullptr)
		{
			return -1;
		}

		if (FOptionalProperty* Optional = CastField<FOptionalProperty>(Property))
		{
			if (!Optional->IsSet(Data))
			{
				return 0;
			}

			return GetValueString(Optional->GetValueProperty(), Data, Out, Capacity);
		}

		if (FStrProperty* StringProperty = CastField<FStrProperty>(Property))
		{
			return WriteUtf8(StringProperty->GetPropertyValue(Data), Out, Capacity);
		}
		if (FNameProperty* NameProperty = CastField<FNameProperty>(Property))
		{
			return WriteUtf8(NameProperty->GetPropertyValue(Data).ToString(), Out, Capacity);
		}
		if (FTextProperty* TextProperty = CastField<FTextProperty>(Property))
		{
			return WriteUtf8(TextProperty->GetPropertyValue(Data).ToString(), Out, Capacity);
		}
		if (FUtf8StrProperty* Utf8Property = CastField<FUtf8StrProperty>(Property))
		{
			const FString Value(UTF8_TO_TCHAR(Utf8Property->GetPropertyValue(Data).GetCharArray().GetData()));
			return WriteUtf8(Value, Out, Capacity);
		}
		if (FFieldPathProperty* FieldPathProperty = CastField<FFieldPathProperty>(Property))
		{
			return WriteUtf8(FieldPathProperty->GetPropertyValue(Data).ToString(), Out, Capacity);
		}
		if (FSoftObjectProperty* SoftProperty = CastField<FSoftObjectProperty>(Property))
		{
			return WriteUtf8(SoftProperty->GetPropertyValue(Data).ToString(), Out, Capacity);
		}

		return -1;
	}

	bool SetValueString(FProperty* Property, uint8* Data, const ANSICHAR* Value)
	{
		if (Property == nullptr || Data == nullptr || Value == nullptr)
		{
			return false;
		}

		if (FOptionalProperty* Optional = CastField<FOptionalProperty>(Property))
		{
			Data = static_cast<uint8*>(Optional->MarkSetAndGetInitializedValuePointerToReplace(Data));
			return SetValueString(Optional->GetValueProperty(), Data, Value);
		}

		if (FStrProperty* StringProperty = CastField<FStrProperty>(Property))
		{
			StringProperty->SetPropertyValue(Data, FString(UTF8_TO_TCHAR(Value)));
			return true;
		}
		if (FNameProperty* NameProperty = CastField<FNameProperty>(Property))
		{
			NameProperty->SetPropertyValue(Data, FName(UTF8_TO_TCHAR(Value)));
			return true;
		}
		if (FTextProperty* TextProperty = CastField<FTextProperty>(Property))
		{
			TextProperty->SetPropertyValue(Data, FText::FromString(FString(UTF8_TO_TCHAR(Value))));
			return true;
		}
		if (FUtf8StrProperty* Utf8Property = CastField<FUtf8StrProperty>(Property))
		{
			Utf8Property->SetPropertyValue(Data, FUtf8String(reinterpret_cast<const UTF8CHAR*>(Value)));
			return true;
		}
		if (FFieldPathProperty* FieldPathProperty = CastField<FFieldPathProperty>(Property))
		{
			FFieldPath Path;
			Path.Generate(*FString(UTF8_TO_TCHAR(Value)));
			FieldPathProperty->SetPropertyValue(Data, Path);
			return true;
		}
		if (FSoftObjectProperty* SoftProperty = CastField<FSoftObjectProperty>(Property))
		{
			SoftProperty->SetPropertyValue(Data, FSoftObjectPtr(FSoftObjectPath(FString(UTF8_TO_TCHAR(Value)))));
			return true;
		}

		return false;
	}

	UObject* GetObjectFromValue(FProperty* Property, uint8* Data)
	{
		if (Property == nullptr || Data == nullptr)
		{
			return nullptr;
		}

		if (FOptionalProperty* Optional = CastField<FOptionalProperty>(Property))
		{
			if (!Optional->IsSet(Data))
			{
				return nullptr;
			}

			return GetObjectFromValue(Optional->GetValueProperty(), Data);
		}

		if (FObjectPropertyBase* ObjectProperty = CastField<FObjectPropertyBase>(Property))
		{
			return ObjectProperty->GetObjectPropertyValue(Data);
		}

		if (FInterfaceProperty* InterfaceProperty = CastField<FInterfaceProperty>(Property))
		{
			return InterfaceProperty->GetPropertyValue(Data).GetObject();
		}

		return nullptr;
	}

	bool SetObjectOnValue(FProperty* Property, uint8* Data, UObject* Value)
	{
		if (Property == nullptr || Data == nullptr)
		{
			return false;
		}

		if (FOptionalProperty* Optional = CastField<FOptionalProperty>(Property))
		{
			Data = static_cast<uint8*>(Optional->MarkSetAndGetInitializedValuePointerToReplace(Data));
			return SetObjectOnValue(Optional->GetValueProperty(), Data, Value);
		}

		if (FObjectPropertyBase* ObjectProperty = CastField<FObjectPropertyBase>(Property))
		{
			ObjectProperty->SetObjectPropertyValue(Data, Value);
			return true;
		}

		if (FInterfaceProperty* InterfaceProperty = CastField<FInterfaceProperty>(Property))
		{
			FScriptInterface Interface;
			Interface.SetObject(Value);

			UClass* InterfaceClass = nullptr;
			if (FRurealRuntimeHost* Host = RsGetRuntimeHost())
			{
				InterfaceClass = Host->FindInterfacePropertyClass(InterfaceProperty);
			}

			if (Value != nullptr && InterfaceClass != nullptr)
			{
				Interface.SetInterface(InterfaceClass->HasAnyClassFlags(CLASS_Native)
					? Value->GetInterfaceAddress(InterfaceClass)
					: static_cast<void*>(Value));
			}

			InterfaceProperty->SetPropertyValue(Data, Interface);
			return true;
		}

		return false;
	}

	bool ApplyScriptValue(FProperty* Property, uint8* Data, const Rureal::Interop::FRsScriptValue& Value)
	{
		if (Property == nullptr || Data == nullptr)
		{
			return false;
		}

		if (FOptionalProperty* Optional = CastField<FOptionalProperty>(Property))
		{
			if (Value.Kind == static_cast<uint32>(Rureal::Interop::EScriptTypeKind::Optional))
			{
				Optional->MarkUnset(Data);
				return true;
			}

			Data = static_cast<uint8*>(Optional->MarkSetAndGetInitializedValuePointerToReplace(Data));
			return ApplyScriptValue(Optional->GetValueProperty(), Data, Value);
		}

		switch (static_cast<Rureal::Interop::EScriptTypeKind>(Value.Kind))
		{
		case Rureal::Interop::EScriptTypeKind::Int32:
			if (FIntProperty* Inner = CastField<FIntProperty>(Property))
			{
				Inner->SetPropertyValue(Data, static_cast<int32>(Value.Number));
				return true;
			}
			break;
		case Rureal::Interop::EScriptTypeKind::Float:
			if (FFloatProperty* Inner = CastField<FFloatProperty>(Property))
			{
				Inner->SetPropertyValue(Data, static_cast<float>(Value.Number));
				return true;
			}
			break;
		case Rureal::Interop::EScriptTypeKind::Double:
			if (FDoubleProperty* Inner = CastField<FDoubleProperty>(Property))
			{
				Inner->SetPropertyValue(Data, Value.Number);
				return true;
			}
			break;
		case Rureal::Interop::EScriptTypeKind::Bool:
			if (FBoolProperty* Inner = CastField<FBoolProperty>(Property))
			{
				Inner->SetPropertyValue(Data, Value.Number != 0.0);
				return true;
			}
			break;
		case Rureal::Interop::EScriptTypeKind::UInt8:
			if (FByteProperty* Inner = CastField<FByteProperty>(Property))
			{
				Inner->SetPropertyValue(Data, static_cast<uint8>(Value.Number));
				return true;
			}
			break;
		case Rureal::Interop::EScriptTypeKind::Int16:
			if (FInt16Property* Inner = CastField<FInt16Property>(Property))
			{
				Inner->SetPropertyValue(Data, static_cast<int16>(Value.Number));
				return true;
			}
			break;
		case Rureal::Interop::EScriptTypeKind::UInt16:
			if (FUInt16Property* Inner = CastField<FUInt16Property>(Property))
			{
				Inner->SetPropertyValue(Data, static_cast<uint16>(Value.Number));
				return true;
			}
			break;
		case Rureal::Interop::EScriptTypeKind::Int64:
			if (FInt64Property* Inner = CastField<FInt64Property>(Property))
			{
				Inner->SetPropertyValue(Data, static_cast<int64>(Value.Number));
				return true;
			}
			break;
		case Rureal::Interop::EScriptTypeKind::UInt64:
			if (FUInt64Property* Inner = CastField<FUInt64Property>(Property))
			{
				Inner->SetPropertyValue(Data, static_cast<uint64>(Value.Number));
				return true;
			}
			break;
		case Rureal::Interop::EScriptTypeKind::Int8:
			if (FInt8Property* Inner = CastField<FInt8Property>(Property))
			{
				Inner->SetPropertyValue(Data, static_cast<int8>(Value.Number));
				return true;
			}
			break;
		case Rureal::Interop::EScriptTypeKind::String:
			if (FStrProperty* Inner = CastField<FStrProperty>(Property); Inner != nullptr && Value.String != nullptr)
			{
				Inner->SetPropertyValue(Data, FString(UTF8_TO_TCHAR(Value.String)));
				return true;
			}
			break;
		case Rureal::Interop::EScriptTypeKind::Utf8String:
			if (FUtf8StrProperty* Inner = CastField<FUtf8StrProperty>(Property); Inner != nullptr && Value.String != nullptr)
			{
				Inner->SetPropertyValue(Data, FUtf8String(reinterpret_cast<const UTF8CHAR*>(Value.String)));
				return true;
			}
			break;
		case Rureal::Interop::EScriptTypeKind::Name:
			if (FNameProperty* Inner = CastField<FNameProperty>(Property); Inner != nullptr && Value.String != nullptr)
			{
				Inner->SetPropertyValue(Data, FName(UTF8_TO_TCHAR(Value.String)));
				return true;
			}
			break;
		case Rureal::Interop::EScriptTypeKind::Text:
			if (FTextProperty* Inner = CastField<FTextProperty>(Property); Inner != nullptr && Value.String != nullptr)
			{
				Inner->SetPropertyValue(Data, FText::FromString(FString(UTF8_TO_TCHAR(Value.String))));
				return true;
			}
			break;
		case Rureal::Interop::EScriptTypeKind::SoftObject:
		case Rureal::Interop::EScriptTypeKind::SoftClass:
			if (FSoftObjectProperty* Inner = CastField<FSoftObjectProperty>(Property); Inner != nullptr && Value.String != nullptr)
			{
				Inner->SetPropertyValue(Data, FSoftObjectPtr(FSoftObjectPath(FString(UTF8_TO_TCHAR(Value.String)))));
				return true;
			}
			break;
		case Rureal::Interop::EScriptTypeKind::Object:
			if (FObjectPropertyBase* Inner = CastField<FObjectPropertyBase>(Property))
			{
				Inner->SetObjectPropertyValue(Data, ResolveObject(Value.Object));
				return true;
			}
			break;
		case Rureal::Interop::EScriptTypeKind::Interface:
			if (CastField<FInterfaceProperty>(Property) != nullptr)
			{
				return SetObjectOnValue(Property, Data, ResolveObject(Value.Object));
			}
			break;
		case Rureal::Interop::EScriptTypeKind::Class:
			if (FClassProperty* Inner = CastField<FClassProperty>(Property))
			{
				Inner->SetObjectPropertyValue(Data, ResolveObject(Value.Object));
				return true;
			}
			break;
		default:
			break;
		}

		return false;
	}

	bool ApplyScriptValue(FProperty* Property, uint8* Data, const Rureal::Interop::FRsScriptValue* Value)
	{
		if (Property == nullptr || Data == nullptr || Value == nullptr)
		{
			return false;
		}

		if (FOptionalProperty* Optional = CastField<FOptionalProperty>(Property))
		{
			if (Value->Kind == static_cast<uint32>(Rureal::Interop::EScriptTypeKind::Optional))
			{
				Optional->MarkUnset(Data);
				return true;
			}

			Data = static_cast<uint8*>(Optional->MarkSetAndGetInitializedValuePointerToReplace(Data));
			return ApplyScriptValue(Optional->GetValueProperty(), Data, Value);
		}

		switch (static_cast<Rureal::Interop::EScriptTypeKind>(Value->Kind))
		{
		case Rureal::Interop::EScriptTypeKind::String:
			return SetValueString(Property, Data, Value->String);
		case Rureal::Interop::EScriptTypeKind::Utf8String:
			return SetValueString(Property, Data, Value->String);
		case Rureal::Interop::EScriptTypeKind::Name:
			if (FNameProperty* NameProperty = CastField<FNameProperty>(Property); NameProperty != nullptr && Value->String != nullptr)
			{
				NameProperty->SetPropertyValue(Data, FName(UTF8_TO_TCHAR(Value->String)));
				return true;
			}
			return false;
		case Rureal::Interop::EScriptTypeKind::Text:
			if (FTextProperty* TextProperty = CastField<FTextProperty>(Property); TextProperty != nullptr && Value->String != nullptr)
			{
				TextProperty->SetPropertyValue(Data, FText::FromString(FString(UTF8_TO_TCHAR(Value->String))));
				return true;
			}
			return false;
		case Rureal::Interop::EScriptTypeKind::SoftObject:
		case Rureal::Interop::EScriptTypeKind::SoftClass:
			if (FSoftObjectProperty* SoftProperty = CastField<FSoftObjectProperty>(Property); SoftProperty != nullptr && Value->String != nullptr)
			{
				SoftProperty->SetPropertyValue(Data, FSoftObjectPtr(FSoftObjectPath(FString(UTF8_TO_TCHAR(Value->String)))));
				return true;
			}
			return false;
		case Rureal::Interop::EScriptTypeKind::Object:
		case Rureal::Interop::EScriptTypeKind::Interface:
		case Rureal::Interop::EScriptTypeKind::Class:
			return SetObjectOnValue(Property, Data, ResolveObject(Value->Object));
		default:
			return SetValueNumber(Property, Data, Value->Kind, Value->Number);
		}
	}

	void FillScriptValue(FProperty* Property, uint8* Data, Rureal::Interop::FRsScriptValue* Out)
	{
		if (Property == nullptr || Data == nullptr || Out == nullptr)
		{
			return;
		}

		if (FOptionalProperty* Optional = CastField<FOptionalProperty>(Property))
		{
			if (!Optional->IsSet(Data))
			{
				Out->Kind = static_cast<uint32>(Rureal::Interop::EScriptTypeKind::Optional);
				Out->Number = 0.0;
				Out->String = nullptr;
				Out->Object = 0;
				return;
			}

			FillScriptValue(Optional->GetValueProperty(), Data, Out);
			return;
		}

		Out->Kind = static_cast<uint32>(Rureal::Interop::EScriptTypeKind::Int32);
		Out->Number = 0.0;
		Out->String = nullptr;
		Out->Object = 0;

		if (FObjectPropertyBase* ObjectProperty = CastField<FObjectPropertyBase>(Property))
		{
			Out->Kind = static_cast<uint32>(Rureal::Interop::EScriptTypeKind::Object);
			UObject* Value = ObjectProperty->GetObjectPropertyValue(Data);
			Out->Object = Value != nullptr ? Rureal::Interop::MakeObjectId(Value) : 0;
			return;
		}
		if (FInterfaceProperty* InterfaceProperty = CastField<FInterfaceProperty>(Property))
		{
			Out->Kind = static_cast<uint32>(Rureal::Interop::EScriptTypeKind::Interface);
			UObject* Value = InterfaceProperty->GetPropertyValue(Data).GetObject();
			Out->Object = Value != nullptr ? Rureal::Interop::MakeObjectId(Value) : 0;
			return;
		}
		if (FIntProperty* IntProperty = CastField<FIntProperty>(Property))
		{
			Out->Kind = static_cast<uint32>(Rureal::Interop::EScriptTypeKind::Int32);
			Out->Number = static_cast<double>(IntProperty->GetPropertyValue(Data));
			return;
		}
		if (FFloatProperty* FloatProperty = CastField<FFloatProperty>(Property))
		{
			Out->Kind = static_cast<uint32>(Rureal::Interop::EScriptTypeKind::Float);
			Out->Number = static_cast<double>(FloatProperty->GetPropertyValue(Data));
			return;
		}
		if (FDoubleProperty* DoubleProperty = CastField<FDoubleProperty>(Property))
		{
			Out->Kind = static_cast<uint32>(Rureal::Interop::EScriptTypeKind::Double);
			Out->Number = DoubleProperty->GetPropertyValue(Data);
			return;
		}
		if (FBoolProperty* BoolProperty = CastField<FBoolProperty>(Property))
		{
			Out->Kind = static_cast<uint32>(Rureal::Interop::EScriptTypeKind::Bool);
			Out->Number = BoolProperty->GetPropertyValue(Data) ? 1.0 : 0.0;
			return;
		}
		if (FByteProperty* ByteProperty = CastField<FByteProperty>(Property))
		{
			Out->Kind = static_cast<uint32>(Rureal::Interop::EScriptTypeKind::UInt8);
			Out->Number = static_cast<double>(ByteProperty->GetPropertyValue(Data));
			return;
		}
		if (FInt16Property* Int16Property = CastField<FInt16Property>(Property))
		{
			Out->Kind = static_cast<uint32>(Rureal::Interop::EScriptTypeKind::Int16);
			Out->Number = static_cast<double>(Int16Property->GetPropertyValue(Data));
			return;
		}
		if (FUInt16Property* UInt16Property = CastField<FUInt16Property>(Property))
		{
			Out->Kind = static_cast<uint32>(Rureal::Interop::EScriptTypeKind::UInt16);
			Out->Number = static_cast<double>(UInt16Property->GetPropertyValue(Data));
			return;
		}
		if (FInt64Property* Int64Property = CastField<FInt64Property>(Property))
		{
			Out->Kind = static_cast<uint32>(Rureal::Interop::EScriptTypeKind::Int64);
			Out->Number = static_cast<double>(Int64Property->GetPropertyValue(Data));
			return;
		}
		if (FUInt64Property* UInt64Property = CastField<FUInt64Property>(Property))
		{
			Out->Kind = static_cast<uint32>(Rureal::Interop::EScriptTypeKind::UInt64);
			Out->Number = static_cast<double>(UInt64Property->GetPropertyValue(Data));
			return;
		}
		if (FInt8Property* Int8Property = CastField<FInt8Property>(Property))
		{
			Out->Kind = static_cast<uint32>(Rureal::Interop::EScriptTypeKind::Int8);
			Out->Number = static_cast<double>(Int8Property->GetPropertyValue(Data));
			return;
		}
		if (FEnumProperty* EnumProperty = CastField<FEnumProperty>(Property))
		{
			Out->Kind = static_cast<uint32>(Rureal::Interop::EScriptTypeKind::Enum);
			if (FNumericProperty* Underlying = EnumProperty->GetUnderlyingProperty())
			{
				Out->Number = static_cast<double>(Underlying->GetSignedIntPropertyValue(Data));
			}
		}
	}
}

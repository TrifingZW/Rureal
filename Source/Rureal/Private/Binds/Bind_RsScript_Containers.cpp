#include "Binds/RsScriptAccess.h"
#include "Runtime/RsObjectId.h"
#include "RsKeyedBinding.h"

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

	static bool CanAccessContainerStorage()
	{
		return IsInGameThread() && !IsGarbageCollecting() && !IsIncrementalReachabilityAnalysisPending();
	}

	FArrayProperty* FindArrayProperty(UObject* Object, const ANSICHAR* PropertyName, bool bForWrite = false)
	{
		if (!CanAccessContainerStorage())
		{
			return nullptr;
		}
		FProperty* Property = FindScriptProperty(Object, PropertyName);
		return CanAccessPropertyStorage(Property, bForWrite) ? CastField<FArrayProperty>(Property) : nullptr;
	}

	int32 GetArrayLength(uint64 ObjectId, const ANSICHAR* PropertyName)
	{
		UObject* Object = ResolveObject(ObjectId);
		FArrayProperty* Array = FindArrayProperty(Object, PropertyName);
		if (!CanAccessContainerStorage() || Object == nullptr || Array == nullptr)
		{
			return -1;
		}

		FScriptArrayHelper Helper(Array, Array->ContainerPtrToValuePtr<void>(Object));
		return Helper.Num();
	}

	bool ResizeArray(uint64 ObjectId, const ANSICHAR* PropertyName, int32 Length)
	{
		UObject* Object = ResolveObject(ObjectId);
		FArrayProperty* Array = FindArrayProperty(Object, PropertyName, true);
		if (!CanAccessContainerStorage() || Object == nullptr || Array == nullptr || Length < 0)
		{
			return false;
		}

		FScriptArrayHelper Helper(Array, Array->ContainerPtrToValuePtr<void>(Object));
		Helper.Resize(Length);
		return true;
	}

	double GetArrayNumber(uint64 ObjectId, const ANSICHAR* PropertyName, int32 Index, uint32 Kind)
	{
		UObject* Object = ResolveObject(ObjectId);
		FArrayProperty* Array = FindArrayProperty(Object, PropertyName);
		if (!CanAccessContainerStorage() || Object == nullptr || Array == nullptr || Array->Inner == nullptr)
		{
			return GetValueNumber(nullptr, nullptr, Kind);
		}

		FScriptArrayHelper Helper(Array, Array->ContainerPtrToValuePtr<void>(Object));
		return GetValueNumber(Array->Inner, Helper.IsValidIndex(Index) ? Helper.GetRawPtr(Index) : nullptr, Kind);
	}

	bool SetArrayNumber(uint64 ObjectId, const ANSICHAR* PropertyName, int32 Index, uint32 Kind, double Value)
	{
		UObject* Object = ResolveObject(ObjectId);
		FArrayProperty* Array = FindArrayProperty(Object, PropertyName, true);
		if (!CanAccessContainerStorage() || Object == nullptr || Array == nullptr || Array->Inner == nullptr)
		{
			return false;
		}

		FScriptArrayHelper Helper(Array, Array->ContainerPtrToValuePtr<void>(Object));
		if (!Helper.IsValidIndex(Index))
		{
			return false;
		}

		return SetValueNumber(Array->Inner, Helper.GetRawPtr(Index), Kind, Value);
	}

	int32 GetArrayString(uint64 ObjectId, const ANSICHAR* PropertyName, int32 Index, ANSICHAR* Out, int32 Capacity)
	{
		UObject* Object = ResolveObject(ObjectId);
		FArrayProperty* Array = FindArrayProperty(Object, PropertyName);
		if (!CanAccessContainerStorage() || Object == nullptr || Array == nullptr || Array->Inner == nullptr)
		{
			return -1;
		}

		FScriptArrayHelper Helper(Array, Array->ContainerPtrToValuePtr<void>(Object));
		if (!Helper.IsValidIndex(Index))
		{
			return -1;
		}

		return GetValueString(Array->Inner, Helper.GetRawPtr(Index), Out, Capacity);
	}

	bool SetArrayString(uint64 ObjectId, const ANSICHAR* PropertyName, int32 Index, const ANSICHAR* Value)
	{
		UObject* Object = ResolveObject(ObjectId);
		FArrayProperty* Array = FindArrayProperty(Object, PropertyName, true);
		if (!CanAccessContainerStorage() || Object == nullptr || Array == nullptr || Array->Inner == nullptr)
		{
			return false;
		}

		FScriptArrayHelper Helper(Array, Array->ContainerPtrToValuePtr<void>(Object));
		if (!Helper.IsValidIndex(Index))
		{
			return false;
		}

		return SetValueString(Array->Inner, Helper.GetRawPtr(Index), Value);
	}

	uint64 GetArrayObject(uint64 ObjectId, const ANSICHAR* PropertyName, int32 Index)
	{
		UObject* Object = ResolveObject(ObjectId);
		FArrayProperty* Array = FindArrayProperty(Object, PropertyName);
		FObjectPropertyBase* Inner = Array != nullptr ? CastField<FObjectPropertyBase>(Array->Inner) : nullptr;
		if (!CanAccessContainerStorage() || Object == nullptr || Array == nullptr || Inner == nullptr)
		{
			return 0;
		}

		FScriptArrayHelper Helper(Array, Array->ContainerPtrToValuePtr<void>(Object));
		if (!Helper.IsValidIndex(Index))
		{
			return 0;
		}

		UObject* Value = Inner->GetObjectPropertyValue_InContainer(Helper.GetRawPtr(Index));
		return Value != nullptr ? Rureal::Interop::MakeObjectId(Value) : 0;
	}

	bool SetArrayObject(uint64 ObjectId, const ANSICHAR* PropertyName, int32 Index, uint64 Value)
	{
		UObject* Object = ResolveObject(ObjectId);
		FArrayProperty* Array = FindArrayProperty(Object, PropertyName, true);
		FObjectPropertyBase* Inner = Array != nullptr ? CastField<FObjectPropertyBase>(Array->Inner) : nullptr;
		if (!CanAccessContainerStorage() || Object == nullptr || Array == nullptr || Inner == nullptr)
		{
			return false;
		}

		FScriptArrayHelper Helper(Array, Array->ContainerPtrToValuePtr<void>(Object));
		if (!Helper.IsValidIndex(Index))
		{
			return false;
		}

		return SetObjectIdOnValue(Inner, Helper.GetRawPtr(Index), Value);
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

	int32 GetMapLength(uint64 ObjectId, const ANSICHAR* PropertyName)
	{
		UObject* Object = ResolveObject(ObjectId);
		FMapProperty* Map = FindMapProperty(Object, PropertyName);
		if (!CanAccessContainerStorage() || Object == nullptr || Map == nullptr)
		{
			return -1;
		}

		FScriptMapHelper Helper(Map, Map->ContainerPtrToValuePtr<void>(Object));
		return Helper.Num();
	}

	double GetMapNumber(uint64 ObjectId, const ANSICHAR* PropertyName, int32 Index, uint32 Kind, bool bKey)
	{
		UObject* Object = ResolveObject(ObjectId);
		FMapProperty* Map = FindMapProperty(Object, PropertyName);
		if (!CanAccessContainerStorage() || Object == nullptr || Map == nullptr)
		{
			return GetValueNumber(nullptr, nullptr, Kind);
		}

		FScriptMapHelper Helper(Map, Map->ContainerPtrToValuePtr<void>(Object));
		const int32 Internal = Helper.FindInternalIndex(Index);
		FProperty* Property = bKey ? Helper.GetKeyProperty() : Helper.GetValueProperty();
		const uint8* Data = Internal != INDEX_NONE
			? (bKey ? Helper.GetKeyPtr(Internal) : Helper.GetValuePtr(Internal)) : nullptr;
		return GetValueNumber(Property, Data, Kind);
	}

	double GetMapKeyNumber(uint64 ObjectId, const ANSICHAR* PropertyName, int32 Index, uint32 Kind)
	{
		return GetMapNumber(ObjectId, PropertyName, Index, Kind, true);
	}

	double GetMapValueNumber(uint64 ObjectId, const ANSICHAR* PropertyName, int32 Index, uint32 Kind)
	{
		return GetMapNumber(ObjectId, PropertyName, Index, Kind, false);
	}

	int32 GetMapString(uint64 ObjectId, const ANSICHAR* PropertyName, int32 Index, ANSICHAR* Out, int32 Capacity, bool bKey)
	{
		UObject* Object = ResolveObject(ObjectId);
		FMapProperty* Map = FindMapProperty(Object, PropertyName);
		if (!CanAccessContainerStorage() || Object == nullptr || Map == nullptr)
		{
			return -1;
		}

		FScriptMapHelper Helper(Map, Map->ContainerPtrToValuePtr<void>(Object));
		const int32 Internal = Helper.FindInternalIndex(Index);
		if (Internal == INDEX_NONE)
		{
			return -1;
		}

		FProperty* Property = bKey ? Helper.GetKeyProperty() : Helper.GetValueProperty();
		uint8* Data = bKey ? Helper.GetKeyPtr(Internal) : Helper.GetValuePtr(Internal);
		if (Property == nullptr || Data == nullptr)
		{
			return -1;
		}

		return GetValueString(Property, Data, Out, Capacity);
	}

	int32 GetMapKeyString(uint64 ObjectId, const ANSICHAR* PropertyName, int32 Index, ANSICHAR* Out, int32 Capacity)
	{
		return GetMapString(ObjectId, PropertyName, Index, Out, Capacity, true);
	}

	int32 GetMapValueString(uint64 ObjectId, const ANSICHAR* PropertyName, int32 Index, ANSICHAR* Out, int32 Capacity)
	{
		return GetMapString(ObjectId, PropertyName, Index, Out, Capacity, false);
	}

	uint64 GetMapObject(uint64 ObjectId, const ANSICHAR* PropertyName, int32 Index, bool bKey)
	{
		UObject* Object = ResolveObject(ObjectId);
		FMapProperty* Map = FindMapProperty(Object, PropertyName);
		if (!CanAccessContainerStorage() || Object == nullptr || Map == nullptr)
		{
			return 0;
		}

		FScriptMapHelper Helper(Map, Map->ContainerPtrToValuePtr<void>(Object));
		const int32 Internal = Helper.FindInternalIndex(Index);
		if (Internal == INDEX_NONE)
		{
			return 0;
		}

		FObjectPropertyBase* ObjectProperty = CastField<FObjectPropertyBase>(bKey ? Helper.GetKeyProperty() : Helper.GetValueProperty());
		uint8* Data = bKey ? Helper.GetKeyPtr(Internal) : Helper.GetValuePtr(Internal);
		if (ObjectProperty == nullptr || Data == nullptr)
		{
			return 0;
		}

		UObject* Value = ObjectProperty->GetObjectPropertyValue(Data);
		return Value != nullptr ? Rureal::Interop::MakeObjectId(Value) : 0;
	}

	uint64 GetMapKeyObject(uint64 ObjectId, const ANSICHAR* PropertyName, int32 Index)
	{
		return GetMapObject(ObjectId, PropertyName, Index, true);
	}

	uint64 GetMapValueObject(uint64 ObjectId, const ANSICHAR* PropertyName, int32 Index)
	{
		return GetMapObject(ObjectId, PropertyName, Index, false);
	}

	int32 GetSetLength(uint64 ObjectId, const ANSICHAR* PropertyName)
	{
		UObject* Object = ResolveObject(ObjectId);
		FSetProperty* Set = FindSetProperty(Object, PropertyName);
		if (!CanAccessContainerStorage() || Object == nullptr || Set == nullptr)
		{
			return -1;
		}

		FScriptSetHelper Helper(Set, Set->ContainerPtrToValuePtr<void>(Object));
		return Helper.Num();
	}

	double GetSetElementNumber(uint64 ObjectId, const ANSICHAR* PropertyName, int32 Index, uint32 Kind)
	{
		UObject* Object = ResolveObject(ObjectId);
		FSetProperty* Set = FindSetProperty(Object, PropertyName);
		if (!CanAccessContainerStorage() || Object == nullptr || Set == nullptr)
		{
			return GetValueNumber(nullptr, nullptr, Kind);
		}

		FScriptSetHelper Helper(Set, Set->ContainerPtrToValuePtr<void>(Object));
		const int32 Internal = Helper.FindInternalIndex(Index);
		return GetValueNumber(Helper.GetElementProperty(), Internal == INDEX_NONE ? nullptr : Helper.GetElementPtr(Internal), Kind);
	}

	int32 GetSetElementString(uint64 ObjectId, const ANSICHAR* PropertyName, int32 Index, ANSICHAR* Out, int32 Capacity)
	{
		UObject* Object = ResolveObject(ObjectId);
		FSetProperty* Set = FindSetProperty(Object, PropertyName);
		if (!CanAccessContainerStorage() || Object == nullptr || Set == nullptr)
		{
			return -1;
		}

		FScriptSetHelper Helper(Set, Set->ContainerPtrToValuePtr<void>(Object));
		const int32 Internal = Helper.FindInternalIndex(Index);
		if (Internal == INDEX_NONE)
		{
			return -1;
		}

		FProperty* Property = Helper.GetElementProperty();
		uint8* Data = Helper.GetElementPtr(Internal);
		if (Property == nullptr || Data == nullptr)
		{
			return -1;
		}

		return GetValueString(Property, Data, Out, Capacity);
	}

	uint64 GetSetElementObject(uint64 ObjectId, const ANSICHAR* PropertyName, int32 Index)
	{
		UObject* Object = ResolveObject(ObjectId);
		FSetProperty* Set = FindSetProperty(Object, PropertyName);
		if (!CanAccessContainerStorage() || Object == nullptr || Set == nullptr)
		{
			return 0;
		}

		FScriptSetHelper Helper(Set, Set->ContainerPtrToValuePtr<void>(Object));
		const int32 Internal = Helper.FindInternalIndex(Index);
		if (Internal == INDEX_NONE)
		{
			return 0;
		}

		FObjectPropertyBase* ObjectProperty = CastField<FObjectPropertyBase>(Helper.GetElementProperty());
		uint8* Data = Helper.GetElementPtr(Internal);
		if (ObjectProperty == nullptr || Data == nullptr)
		{
			return 0;
		}

		UObject* Value = ObjectProperty->GetObjectPropertyValue(Data);
		return Value != nullptr ? Rureal::Interop::MakeObjectId(Value) : 0;
	}

	bool ClearMap(uint64 ObjectId, const ANSICHAR* PropertyName)
	{
		UObject* Object = ResolveObject(ObjectId);
		FMapProperty* Map = FindMapProperty(Object, PropertyName, true);
		if (!CanAccessContainerStorage() || Object == nullptr || Map == nullptr)
		{
			return false;
		}

		FScriptMapHelper Helper(Map, Map->ContainerPtrToValuePtr<void>(Object));
		Helper.EmptyValues();
		return true;
	}

	bool ClearSet(uint64 ObjectId, const ANSICHAR* PropertyName)
	{
		UObject* Object = ResolveObject(ObjectId);
		FSetProperty* Set = FindSetProperty(Object, PropertyName, true);
		if (!CanAccessContainerStorage() || Object == nullptr || Set == nullptr)
		{
			return false;
		}

		FScriptSetHelper Helper(Set, Set->ContainerPtrToValuePtr<void>(Object));
		Helper.EmptyElements();
		return true;
	}

	bool AddMapValue(uint64 ObjectId, const ANSICHAR* PropertyName, const Rureal::Interop::FRsScriptValue* KeyValue, const Rureal::Interop::FRsScriptValue* ValueValue)
	{
		UObject* Object = ResolveObject(ObjectId);
		FMapProperty* Map = FindMapProperty(Object, PropertyName, true);
		if (!CanAccessContainerStorage() || Object == nullptr || Map == nullptr
			|| KeyValue == nullptr || ValueValue == nullptr)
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

		const bool bApplied = ApplyScriptValue(KeyProperty, KeyBytes, *KeyValue)
			&& ApplyScriptValue(ValueProperty, ValueBytes, *ValueValue);
		if (bApplied)
		{
			Helper.AddPair(KeyBytes, ValueBytes);
		}

		KeyProperty->DestroyAndFreeValue(KeyData);
		ValueProperty->DestroyAndFreeValue(ValueData);
		return bApplied;
	}

	bool AddSetValue(uint64 ObjectId, const ANSICHAR* PropertyName, const Rureal::Interop::FRsScriptValue* Value)
	{
		UObject* Object = ResolveObject(ObjectId);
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
#include "../../../../Rust/crates/rureal-core/keyed_bindings_rsscript_containers.inl"
}

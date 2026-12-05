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
#include "UObject/ScriptDelegates.h"
#include "UObject/ScriptInterface.h"
#include "UObject/UnrealType.h"
#include "UObject/UObjectGlobals.h"

DECLARE_RUREAL_BINDER_CONTINUATION(Bind_RsScript)
{
using namespace Rureal::Script;

	bool ResolveParamMapEntry(
		uint8* Params,
		UFunction* Function,
		int32 ParamIndex,
		int32 EntryIndex,
		bool bKey,
		FProperty*& OutProperty,
		uint8*& OutData);

	bool ResolveParamSetElement(
		uint8* Params,
		UFunction* Function,
		int32 ParamIndex,
		int32 EntryIndex,
		FProperty*& OutProperty,
		uint8*& OutData);

	namespace
	{
		/** 解析 optional 的内部属性；optional 未设置时返回空。 */
		FProperty* ResolveOptionalValueProperty(FProperty* Property, uint8*& Data)
		{
			if (FOptionalProperty* Optional = CastField<FOptionalProperty>(Property))
			{
				if (!Optional->IsSet(Data))
				{
					return nullptr;
				}

				return Optional->GetValueProperty();
			}

			return Property;
		}

		/** 将 optional 标记为已设置并返回其内部属性。 */
		FProperty* MarkOptionalValueProperty(FProperty* Property, uint8*& Data)
		{
			if (FOptionalProperty* Optional = CastField<FOptionalProperty>(Property))
			{
				Data = static_cast<uint8*>(Optional->MarkSetAndGetInitializedValuePointerToReplace(Data));
				return Optional->GetValueProperty();
			}

			return Property;
		}

		/** 解析单个非返回值函数参数对应的属性。 */
		FProperty* FindParamProperty(UFunction* Function, int32 Index)
		{
			if (Function == nullptr || Index < 0)
			{
				return nullptr;
			}

			int32 Current = 0;
			for (TFieldIterator<FProperty> It(Function); It && (It->PropertyFlags & CPF_Parm); ++It)
			{
				if ((It->PropertyFlags & CPF_ReturnParm) != 0)
				{
					continue;
				}

				if (Current == Index)
				{
					return *It;
				}

				++Current;
			}

			return nullptr;
		}

		/** 解析一个数组参数存储槽。 */
		FArrayProperty* FindArrayParam(uint8* Params, UFunction* Function, int32 Index, uint8*& OutData)
		{
			FProperty* Property = FindParamProperty(Function, Index);
			FArrayProperty* ArrayProperty = CastField<FArrayProperty>(Property);
			if (ArrayProperty == nullptr || Params == nullptr)
			{
				return nullptr;
			}

			OutData = Property->ContainerPtrToValuePtr<uint8>(Params);
			return ArrayProperty;
		}

		/** 解析 optional 参数的内部属性及其值地址。 */
		FProperty* OptionalParamValueProperty(
			UFunction* Function,
			int32 Index,
			uint8* Params,
			bool bCreate,
			uint8*& OutData)
		{
			FProperty* Property = FindParamProperty(Function, Index);
			FOptionalProperty* Optional = CastField<FOptionalProperty>(Property);
			if (Optional == nullptr || Params == nullptr)
			{
				return nullptr;
			}

			uint8* Data = Property->ContainerPtrToValuePtr<uint8>(Params);
			if (bCreate)
			{
				Data = static_cast<uint8*>(Optional->MarkSetAndGetInitializedValuePointerToReplace(Data));
			}
			else if (!Optional->IsSet(Data))
			{
				return nullptr;
			}

			OutData = Data;
			return Optional->GetValueProperty();
		}

		/** 解析返回值属性。 */
		FProperty* FindReturnProperty(UFunction* Function)
		{
			if (Function == nullptr)
			{
				return nullptr;
			}

			for (TFieldIterator<FProperty> It(Function); It && (It->PropertyFlags & CPF_Parm); ++It)
			{
				if ((It->PropertyFlags & CPF_ReturnParm) != 0)
				{
					return *It;
				}
			}

			return nullptr;
		}

		/** 解析 optional 返回值的内部属性及其值地址。 */
		FProperty* OptionalReturnValueProperty(
			UFunction* Function,
			uint8* ReturnAddress,
			bool bCreate,
			uint8*& OutData)
		{
			FProperty* Property = FindReturnProperty(Function);
			FOptionalProperty* Optional = CastField<FOptionalProperty>(Property);
			if (Optional == nullptr || ReturnAddress == nullptr)
			{
				return nullptr;
			}

			uint8* Data = ReturnAddress;
			if (bCreate)
			{
				Data = static_cast<uint8*>(Optional->MarkSetAndGetInitializedValuePointerToReplace(Data));
			}
			else if (!Optional->IsSet(Data))
			{
				return nullptr;
			}

			OutData = Data;
			return Optional->GetValueProperty();
		}
	}

	bool IsParamOptionalSet(uint8* Params, UFunction* Function, int32 Index)
	{
		FProperty* Property = FindParamProperty(Function, Index);
		FOptionalProperty* Optional = CastField<FOptionalProperty>(Property);
		if (Optional == nullptr || Params == nullptr)
		{
			return false;
		}

		return Optional->IsSet(Property->ContainerPtrToValuePtr<uint8>(Params));
	}

	bool ClearParamOptional(uint8* Params, UFunction* Function, int32 Index)
	{
		FProperty* Property = FindParamProperty(Function, Index);
		FOptionalProperty* Optional = CastField<FOptionalProperty>(Property);
		if (Optional == nullptr || Params == nullptr)
		{
			return false;
		}

		Optional->MarkUnset(Property->ContainerPtrToValuePtr<uint8>(Params));
		return true;
	}

	double GetParamOptionalNumber(uint8* Params, UFunction* Function, int32 Index, uint32 Kind)
	{
		uint8* Data = nullptr;
		FProperty* Property = OptionalParamValueProperty(Function, Index, Params, false, Data);
		return GetValueNumber(Property, Data, Kind);
	}

	bool SetParamOptionalNumber(uint8* Params, UFunction* Function, int32 Index, uint32 Kind, double Value)
	{
		uint8* Data = nullptr;
		FProperty* Property = OptionalParamValueProperty(Function, Index, Params, true, Data);
		return SetValueNumber(Property, Data, Kind, Value);
	}

	int32 GetParamOptionalString(uint8* Params, UFunction* Function, int32 Index, ANSICHAR* Out, int32 Capacity)
	{
		uint8* Data = nullptr;
		FProperty* Property = OptionalParamValueProperty(Function, Index, Params, false, Data);
		return GetValueString(Property, Data, Out, Capacity);
	}

	bool SetParamOptionalString(uint8* Params, UFunction* Function, int32 Index, const ANSICHAR* Value)
	{
		uint8* Data = nullptr;
		FProperty* Property = OptionalParamValueProperty(Function, Index, Params, true, Data);
		return SetValueString(Property, Data, Value);
	}

	uint64 GetParamOptionalObject(uint8* Params, UFunction* Function, int32 Index)
	{
		uint8* Data = nullptr;
		FProperty* Property = OptionalParamValueProperty(Function, Index, Params, false, Data);
		UObject* Object = GetObjectFromValue(Property, Data);
		return Object != nullptr ? Rureal::Interop::MakeObjectId(Object) : 0;
	}

	bool SetParamOptionalObject(uint8* Params, UFunction* Function, int32 Index, uint64 ObjectId)
	{
		uint8* Data = nullptr;
		FProperty* Property = OptionalParamValueProperty(Function, Index, Params, true, Data);
		FRurealRuntimeHost* Host = RsGetRuntimeHost();
		UObject* Object = Host != nullptr ? Host->ResolveObjectId(ObjectId) : nullptr;
		return SetObjectOnValue(Property, Data, Object);
	}

	bool ClearReturnOptional(uint8* ReturnAddress, UFunction* Function)
	{
		FProperty* Property = FindReturnProperty(Function);
		FOptionalProperty* Optional = CastField<FOptionalProperty>(Property);
		if (Optional == nullptr || ReturnAddress == nullptr)
		{
			return false;
		}

		Optional->MarkUnset(ReturnAddress);
		return true;
	}

	bool SetReturnOptionalNumber(uint8* ReturnAddress, UFunction* Function, uint32 Kind, double Value)
	{
		uint8* Data = nullptr;
		FProperty* Property = OptionalReturnValueProperty(Function, ReturnAddress, true, Data);
		return SetValueNumber(Property, Data, Kind, Value);
	}

	bool SetReturnOptionalString(uint8* ReturnAddress, UFunction* Function, const ANSICHAR* Value)
	{
		uint8* Data = nullptr;
		FProperty* Property = OptionalReturnValueProperty(Function, ReturnAddress, true, Data);
		return SetValueString(Property, Data, Value);
	}

	bool SetReturnOptionalObject(uint8* ReturnAddress, UFunction* Function, uint64 ObjectId)
	{
		uint8* Data = nullptr;
		FProperty* Property = OptionalReturnValueProperty(Function, ReturnAddress, true, Data);
		FRurealRuntimeHost* Host = RsGetRuntimeHost();
		UObject* Object = Host != nullptr ? Host->ResolveObjectId(ObjectId) : nullptr;
		return SetObjectOnValue(Property, Data, Object);
	}

	int32 GetReturnArrayLength(uint8* ReturnAddress, UFunction* Function)
	{
		FArrayProperty* Array = CastField<FArrayProperty>(FindReturnProperty(Function));
		if (Array == nullptr || ReturnAddress == nullptr)
		{
			return 0;
		}

		return FScriptArrayHelper(Array, ReturnAddress).Num();
	}

	double GetReturnArrayNumber(uint8* ReturnAddress, UFunction* Function, int32 EntryIndex, uint32 Kind)
	{
		FArrayProperty* Array = CastField<FArrayProperty>(FindReturnProperty(Function));
		if (Array == nullptr || ReturnAddress == nullptr || Array->Inner == nullptr)
		{
			return 0.0;
		}

		FScriptArrayHelper Helper(Array, ReturnAddress);
		return Helper.IsValidIndex(EntryIndex)
			? GetValueNumber(Array->Inner, Helper.GetRawPtr(EntryIndex), Kind)
			: 0.0;
	}

	int32 GetReturnArrayString(uint8* ReturnAddress, UFunction* Function, int32 EntryIndex, ANSICHAR* Out, int32 Capacity)
	{
		FArrayProperty* Array = CastField<FArrayProperty>(FindReturnProperty(Function));
		if (Array == nullptr || ReturnAddress == nullptr || Array->Inner == nullptr)
		{
			return -1;
		}

		FScriptArrayHelper Helper(Array, ReturnAddress);
		return Helper.IsValidIndex(EntryIndex)
			? GetValueString(Array->Inner, Helper.GetRawPtr(EntryIndex), Out, Capacity)
			: -1;
	}

	uint64 GetReturnArrayObject(uint8* ReturnAddress, UFunction* Function, int32 EntryIndex)
	{
		FArrayProperty* Array = CastField<FArrayProperty>(FindReturnProperty(Function));
		if (Array == nullptr || ReturnAddress == nullptr || Array->Inner == nullptr)
		{
			return 0;
		}

		FScriptArrayHelper Helper(Array, ReturnAddress);
		if (!Helper.IsValidIndex(EntryIndex))
		{
			return 0;
		}

		UObject* Value = GetObjectFromValue(Array->Inner, Helper.GetRawPtr(EntryIndex));
		return Value != nullptr ? Rureal::Interop::MakeObjectId(Value) : 0;
	}

	int32 GetReturnMapLength(uint8* ReturnAddress, UFunction* Function)
	{
		FMapProperty* Map = CastField<FMapProperty>(FindReturnProperty(Function));
		if (Map == nullptr || ReturnAddress == nullptr)
		{
			return 0;
		}

		return FScriptMapHelper(Map, ReturnAddress).Num();
	}

	double GetReturnMapNumber(uint8* ReturnAddress, UFunction* Function, int32 EntryIndex, uint32 Kind, bool bKey)
	{
		FMapProperty* Map = CastField<FMapProperty>(FindReturnProperty(Function));
		if (Map == nullptr || ReturnAddress == nullptr)
		{
			return 0.0;
		}

		FScriptMapHelper Helper(Map, ReturnAddress);
		const int32 Internal = Helper.FindInternalIndex(EntryIndex);
		if (Internal == INDEX_NONE)
		{
			return 0.0;
		}

		FProperty* Property = bKey ? Helper.GetKeyProperty() : Helper.GetValueProperty();
		uint8* Data = bKey ? Helper.GetKeyPtr(Internal) : Helper.GetValuePtr(Internal);
		return GetValueNumber(Property, Data, Kind);
	}

	int32 GetReturnMapString(uint8* ReturnAddress, UFunction* Function, int32 EntryIndex, ANSICHAR* Out, int32 Capacity, bool bKey)
	{
		FMapProperty* Map = CastField<FMapProperty>(FindReturnProperty(Function));
		if (Map == nullptr || ReturnAddress == nullptr)
		{
			return -1;
		}

		FScriptMapHelper Helper(Map, ReturnAddress);
		const int32 Internal = Helper.FindInternalIndex(EntryIndex);
		if (Internal == INDEX_NONE)
		{
			return -1;
		}

		FProperty* Property = bKey ? Helper.GetKeyProperty() : Helper.GetValueProperty();
		uint8* Data = bKey ? Helper.GetKeyPtr(Internal) : Helper.GetValuePtr(Internal);
		return GetValueString(Property, Data, Out, Capacity);
	}

	uint64 GetReturnMapObject(uint8* ReturnAddress, UFunction* Function, int32 EntryIndex, bool bKey)
	{
		FMapProperty* Map = CastField<FMapProperty>(FindReturnProperty(Function));
		if (Map == nullptr || ReturnAddress == nullptr)
		{
			return 0;
		}

		FScriptMapHelper Helper(Map, ReturnAddress);
		const int32 Internal = Helper.FindInternalIndex(EntryIndex);
		if (Internal == INDEX_NONE)
		{
			return 0;
		}

		FProperty* Property = bKey ? Helper.GetKeyProperty() : Helper.GetValueProperty();
		uint8* Data = bKey ? Helper.GetKeyPtr(Internal) : Helper.GetValuePtr(Internal);
		UObject* Value = GetObjectFromValue(Property, Data);
		return Value != nullptr ? Rureal::Interop::MakeObjectId(Value) : 0;
	}

	int32 GetReturnSetLength(uint8* ReturnAddress, UFunction* Function)
	{
		FSetProperty* Set = CastField<FSetProperty>(FindReturnProperty(Function));
		if (Set == nullptr || ReturnAddress == nullptr)
		{
			return 0;
		}

		return FScriptSetHelper(Set, ReturnAddress).Num();
	}

	double GetReturnSetElementNumber(uint8* ReturnAddress, UFunction* Function, int32 EntryIndex, uint32 Kind)
	{
		FSetProperty* Set = CastField<FSetProperty>(FindReturnProperty(Function));
		if (Set == nullptr || ReturnAddress == nullptr)
		{
			return 0.0;
		}

		FScriptSetHelper Helper(Set, ReturnAddress);
		const int32 Internal = Helper.FindInternalIndex(EntryIndex);
		if (Internal == INDEX_NONE)
		{
			return 0.0;
		}

		return GetValueNumber(Helper.GetElementProperty(), Helper.GetElementPtr(Internal), Kind);
	}

	int32 GetReturnSetElementString(uint8* ReturnAddress, UFunction* Function, int32 EntryIndex, ANSICHAR* Out, int32 Capacity)
	{
		FSetProperty* Set = CastField<FSetProperty>(FindReturnProperty(Function));
		if (Set == nullptr || ReturnAddress == nullptr)
		{
			return -1;
		}

		FScriptSetHelper Helper(Set, ReturnAddress);
		const int32 Internal = Helper.FindInternalIndex(EntryIndex);
		if (Internal == INDEX_NONE)
		{
			return -1;
		}

		return GetValueString(Helper.GetElementProperty(), Helper.GetElementPtr(Internal), Out, Capacity);
	}

	uint64 GetReturnSetElementObject(uint8* ReturnAddress, UFunction* Function, int32 EntryIndex)
	{
		FSetProperty* Set = CastField<FSetProperty>(FindReturnProperty(Function));
		if (Set == nullptr || ReturnAddress == nullptr)
		{
			return 0;
		}

		FScriptSetHelper Helper(Set, ReturnAddress);
		const int32 Internal = Helper.FindInternalIndex(EntryIndex);
		if (Internal == INDEX_NONE)
		{
			return 0;
		}

		UObject* Value = GetObjectFromValue(Helper.GetElementProperty(), Helper.GetElementPtr(Internal));
		return Value != nullptr ? Rureal::Interop::MakeObjectId(Value) : 0;
	}

	bool GetArrayRawData(
		uint64 ObjectId,
		const ANSICHAR* PropertyName,
		void** OutData,
		int32* OutCount,
		int32* OutStride)
	{
		if (OutData == nullptr || OutCount == nullptr || OutStride == nullptr)
		{
			return false;
		}

		*OutData = nullptr;
		*OutCount = 0;
		*OutStride = 0;

		UObject* Object = ResolveObject(ObjectId);
		FProperty* Property = FindScriptProperty(Object, PropertyName);
		FArrayProperty* ArrayProperty = CastField<FArrayProperty>(Property);
		if (ArrayProperty == nullptr || ArrayProperty->Inner == nullptr || Object == nullptr)
		{
			return false;
		}

		void* ArrayData = ArrayProperty->ContainerPtrToValuePtr<void>(Object);
		FScriptArrayHelper Helper(ArrayProperty, ArrayData);
		*OutCount = Helper.Num();
		*OutStride = ArrayProperty->Inner->GetElementSize();
		*OutData = Helper.GetRawPtr();
		return true;
	}

	bool IsParamArrayOptionalSet(uint8* Params, void* FunctionPtr, int32 ParamIndex, int32 ElementIndex)
	{
		uint8* Data = nullptr;
		FArrayProperty* Array = FindArrayParam(Params, static_cast<UFunction*>(FunctionPtr), ParamIndex, Data);
		if (Array == nullptr)
		{
			return false;
		}

		FOptionalProperty* Optional = CastField<FOptionalProperty>(Array->Inner);
		if (Optional == nullptr)
		{
			return false;
		}

		FScriptArrayHelper Helper(Array, Data);
		return Helper.IsValidIndex(ElementIndex) && Optional->IsSet(Helper.GetRawPtr(ElementIndex));
	}

	bool ClearParamArrayOptional(uint8* Params, void* FunctionPtr, int32 ParamIndex, int32 ElementIndex)
	{
		uint8* Data = nullptr;
		FArrayProperty* Array = FindArrayParam(Params, static_cast<UFunction*>(FunctionPtr), ParamIndex, Data);
		if (Array == nullptr)
		{
			return false;
		}

		FOptionalProperty* Optional = CastField<FOptionalProperty>(Array->Inner);
		if (Optional == nullptr)
		{
			return false;
		}

		FScriptArrayHelper Helper(Array, Data);
		if (!Helper.IsValidIndex(ElementIndex))
		{
			return false;
		}

		Optional->MarkUnset(Helper.GetRawPtr(ElementIndex));
		return true;
	}

	bool IsParamMapValueOptionalSet(uint8* Params, void* FunctionPtr, int32 ParamIndex, int32 EntryIndex)
	{
		FProperty* Property = nullptr;
		uint8* Data = nullptr;
		if (!ResolveParamMapEntry(Params, static_cast<UFunction*>(FunctionPtr), ParamIndex, EntryIndex, false, Property, Data))
		{
			return false;
		}

		FOptionalProperty* Optional = CastField<FOptionalProperty>(Property);
		return Optional != nullptr && Optional->IsSet(Data);
	}

	bool ClearParamMapValueOptional(uint8* Params, void* FunctionPtr, int32 ParamIndex, int32 EntryIndex)
	{
		FProperty* Property = nullptr;
		uint8* Data = nullptr;
		if (!ResolveParamMapEntry(Params, static_cast<UFunction*>(FunctionPtr), ParamIndex, EntryIndex, false, Property, Data))
		{
			return false;
		}

		FOptionalProperty* Optional = CastField<FOptionalProperty>(Property);
		if (Optional == nullptr)
		{
			return false;
		}

		Optional->MarkUnset(Data);
		return true;
	}

	bool IsParamSetElementOptionalSet(uint8* Params, void* FunctionPtr, int32 ParamIndex, int32 EntryIndex)
	{
		FProperty* Property = nullptr;
		uint8* Data = nullptr;
		if (!ResolveParamSetElement(Params, static_cast<UFunction*>(FunctionPtr), ParamIndex, EntryIndex, Property, Data))
		{
			return false;
		}

		FOptionalProperty* Optional = CastField<FOptionalProperty>(Property);
		return Optional != nullptr && Optional->IsSet(Data);
	}

	bool ClearParamSetElementOptional(uint8* Params, void* FunctionPtr, int32 ParamIndex, int32 EntryIndex)
	{
		FProperty* Property = nullptr;
		uint8* Data = nullptr;
		if (!ResolveParamSetElement(Params, static_cast<UFunction*>(FunctionPtr), ParamIndex, EntryIndex, Property, Data))
		{
			return false;
		}

		FOptionalProperty* Optional = CastField<FOptionalProperty>(Property);
		if (Optional == nullptr)
		{
			return false;
		}

		Optional->MarkUnset(Data);
		return true;
	}

	bool RegisterScriptClass(const Rureal::Interop::FRsScriptClassDescriptor* Descriptor)
	{
		FRurealRuntimeHost* Host = RsGetRuntimeHost();
		return Host != nullptr && Host->RegisterScriptClass(Descriptor);
	}

	bool RegisterScriptExtensions(const Rureal::Interop::FRsScriptExtension* Extensions, int32 Count)
	{
		FRurealRuntimeHost* Host = RsGetRuntimeHost();
		return Host != nullptr && Host->RegisterScriptExtensions(Extensions, Count);
	}

	bool RegisterScriptEnum(const Rureal::Interop::FRsScriptEnumDescriptor* Descriptor)
	{
		FRurealRuntimeHost* Host = RsGetRuntimeHost();
		return Host != nullptr && Host->RegisterScriptEnum(Descriptor);
	}

	bool RegisterScriptStruct(const Rureal::Interop::FRsScriptStructDescriptor* Descriptor)
	{
		FRurealRuntimeHost* Host = RsGetRuntimeHost();
		return Host != nullptr && Host->RegisterScriptStruct(Descriptor);
	}

	bool RegisterScriptInterface(const Rureal::Interop::FRsScriptInterfaceDescriptor* Descriptor)
	{
		FRurealRuntimeHost* Host = RsGetRuntimeHost();
		return Host != nullptr && Host->RegisterScriptInterface(Descriptor);
	}

	bool RegisterScriptDelegate(const Rureal::Interop::FRsScriptDelegateDescriptor* Descriptor)
	{
		FRurealRuntimeHost* Host = RsGetRuntimeHost();
		return Host != nullptr && Host->RegisterScriptDelegate(Descriptor);
	}

	bool RegisterScriptDelegateImpl(const ANSICHAR* ClassName, const ANSICHAR* PropertyName)
	{
		FRurealRuntimeHost* Host = RsGetRuntimeHost();
		return Host != nullptr && Host->RegisterScriptDelegateImpl(ClassName, PropertyName);
	}

	UFunction* FindDelegate(uint64 ObjectId, const ANSICHAR* PropertyName)
	{
		UObject* Object = ResolveObject(ObjectId);
		FProperty* Property = FindScriptProperty(Object, PropertyName);
		if (FMulticastDelegateProperty* Multicast = CastField<FMulticastDelegateProperty>(Property))
		{
			return Multicast->SignatureFunction;
		}
		if (FDelegateProperty* Single = CastField<FDelegateProperty>(Property))
		{
			return Single->SignatureFunction;
		}
		return nullptr;
	}

	int32 GetParamOffsetByIndex(UFunction* Function, int32 Index)
	{
		if (Function == nullptr || Index < 0)
		{
			return -1;
		}

		int32 Current = 0;
		for (TFieldIterator<FProperty> It(Function); It && (It->PropertyFlags & CPF_Parm); ++It, ++Current)
		{
			if (Current == Index)
			{
				return It->GetOffset_ForInternal();
			}
		}

		return -1;
	}

	bool BroadcastDelegate(uint64 ObjectId, const ANSICHAR* PropertyName, uint8* Params)
	{
		UObject* Object = ResolveObject(ObjectId);
		FProperty* Property = FindScriptProperty(Object, PropertyName);
		if (Object == nullptr || Property == nullptr)
		{
			return false;
		}

		uint8* Data = Property->ContainerPtrToValuePtr<uint8>(Object);
		if (FMulticastDelegateProperty* Multicast = CastField<FMulticastDelegateProperty>(Property))
		{
			const FMulticastScriptDelegate* Delegate = Multicast->GetMulticastDelegate(Data);
			if (Delegate == nullptr || !Delegate->IsBound())
			{
				return false;
			}

			Delegate->ProcessDelegate<UObject>(Params);
			return true;
		}

		if (FDelegateProperty* Single = CastField<FDelegateProperty>(Property))
		{
			const FScriptDelegate* Delegate = Single->GetPropertyValuePtr(Data);
			if (Delegate == nullptr || !Delegate->IsBound())
			{
				return false;
			}

			Delegate->ProcessDelegate<UObject>(Params);
			return true;
		}

		return false;
	}

	FScriptDelegate MakeScriptDelegate(uint64 TargetId, const ANSICHAR* FunctionName)
	{
		FScriptDelegate Delegate;
		if (FunctionName == nullptr)
		{
			return Delegate;
		}

		UObject* Target = ResolveObject(TargetId);
		if (Target != nullptr)
		{
			Delegate.BindUFunction(Target, FName(UTF8_TO_TCHAR(FunctionName)));
		}
		return Delegate;
	}

	bool AddDelegate(uint64 ObjectId, const ANSICHAR* PropertyName, uint64 TargetId, const ANSICHAR* FunctionName)
	{
		UObject* Object = ResolveObject(ObjectId);
		FProperty* Property = FindScriptProperty(Object, PropertyName);
		if (Object == nullptr || Property == nullptr)
		{
			return false;
		}

		const FScriptDelegate Delegate = MakeScriptDelegate(TargetId, FunctionName);
		if (!Delegate.IsBound())
		{
			return false;
		}

		uint8* Data = Property->ContainerPtrToValuePtr<uint8>(Object);
		if (FMulticastDelegateProperty* Multicast = CastField<FMulticastDelegateProperty>(Property))
		{
			if (const FMulticastScriptDelegate* ConstValue = Multicast->GetMulticastDelegate(Data))
			{
				const_cast<FMulticastScriptDelegate*>(ConstValue)->AddUnique(Delegate);
				return true;
			}
		}
		else if (FDelegateProperty* Single = CastField<FDelegateProperty>(Property))
		{
			*Single->GetPropertyValuePtr(Data) = Delegate;
			return true;
		}

		return false;
	}

	bool RemoveDelegate(uint64 ObjectId, const ANSICHAR* PropertyName, uint64 TargetId, const ANSICHAR* FunctionName)
	{
		UObject* Object = ResolveObject(ObjectId);
		FProperty* Property = FindScriptProperty(Object, PropertyName);
		if (Object == nullptr || Property == nullptr)
		{
			return false;
		}

		const FScriptDelegate Delegate = MakeScriptDelegate(TargetId, FunctionName);
		uint8* Data = Property->ContainerPtrToValuePtr<uint8>(Object);
		if (FMulticastDelegateProperty* Multicast = CastField<FMulticastDelegateProperty>(Property))
		{
			if (const FMulticastScriptDelegate* ConstValue = Multicast->GetMulticastDelegate(Data))
			{
				const_cast<FMulticastScriptDelegate*>(ConstValue)->Remove(Delegate);
				return true;
			}
		}
		else if (FDelegateProperty* Single = CastField<FDelegateProperty>(Property))
		{
			FScriptDelegate* Value = Single->GetPropertyValuePtr(Data);
			*Value = FScriptDelegate();
			return true;
		}

		return false;
	}

	bool ContainsDelegate(uint64 ObjectId, const ANSICHAR* PropertyName, uint64 TargetId, const ANSICHAR* FunctionName)
	{
		UObject* Object = ResolveObject(ObjectId);
		FProperty* Property = FindScriptProperty(Object, PropertyName);
		if (Object == nullptr || Property == nullptr)
		{
			return false;
		}

		const FScriptDelegate Delegate = MakeScriptDelegate(TargetId, FunctionName);
		uint8* Data = Property->ContainerPtrToValuePtr<uint8>(Object);
		if (FMulticastDelegateProperty* Multicast = CastField<FMulticastDelegateProperty>(Property))
		{
			if (const FMulticastScriptDelegate* Value = Multicast->GetMulticastDelegate(Data))
			{
				return Value->Contains(Delegate);
			}
		}
		else if (FDelegateProperty* Single = CastField<FDelegateProperty>(Property))
		{
			return *Single->GetPropertyValuePtr(Data) == Delegate;
		}

		return false;
	}

	double GetPropertyNumber(uint64 ObjectId, const ANSICHAR* PropertyName, uint32 Kind)
	{
		UObject* Object = ResolveObject(ObjectId);
		FProperty* Property = FindScriptProperty(Object, PropertyName);
		if (Object == nullptr || Property == nullptr)
		{
			return 0.0;
		}

		uint8* Data = Property->ContainerPtrToValuePtr<uint8>(Object);
		FProperty* ValueProperty = ResolveOptionalValueProperty(Property, Data);
		if (ValueProperty == nullptr)
		{
			return 0.0;
		}

		return GetValueNumber(ValueProperty, Data, Kind);
	}

	bool SetPropertyNumber(uint64 ObjectId, const ANSICHAR* PropertyName, uint32 Kind, double Value)
	{
		UObject* Object = ResolveObject(ObjectId);
		FProperty* Property = FindScriptProperty(Object, PropertyName);
		if (Object == nullptr || Property == nullptr)
		{
			return false;
		}

		uint8* Data = Property->ContainerPtrToValuePtr<uint8>(Object);
		FProperty* ValueProperty = MarkOptionalValueProperty(Property, Data);
		return SetValueNumber(ValueProperty, Data, Kind, Value);
	}

	int32 GetPropertyString(uint64 ObjectId, const ANSICHAR* PropertyName, ANSICHAR* Out, int32 Capacity)
	{
		UObject* Object = ResolveObject(ObjectId);
		FProperty* Property = FindScriptProperty(Object, PropertyName);
		if (Object == nullptr || Property == nullptr)
		{
			return -1;
		}

		uint8* Data = Property->ContainerPtrToValuePtr<uint8>(Object);
		FProperty* ValueProperty = ResolveOptionalValueProperty(Property, Data);
		if (ValueProperty == nullptr)
		{
			return 0;
		}

		return GetValueString(ValueProperty, Data, Out, Capacity);
	}

	bool SetPropertyString(uint64 ObjectId, const ANSICHAR* PropertyName, const ANSICHAR* Value)
	{
		UObject* Object = ResolveObject(ObjectId);
		FProperty* Property = FindScriptProperty(Object, PropertyName);
		if (Object == nullptr || Property == nullptr || Value == nullptr)
		{
			return false;
		}

		uint8* Data = Property->ContainerPtrToValuePtr<uint8>(Object);
		FProperty* ValueProperty = MarkOptionalValueProperty(Property, Data);
		return SetValueString(ValueProperty, Data, Value);
	}

	uint64 GetPropertyObject(uint64 ObjectId, const ANSICHAR* PropertyName)
	{
		UObject* Object = ResolveObject(ObjectId);
		FProperty* Property = FindScriptProperty(Object, PropertyName);
		if (Object == nullptr || Property == nullptr)
		{
			return 0;
		}

		uint8* Data = Property->ContainerPtrToValuePtr<uint8>(Object);
		FProperty* ValueProperty = ResolveOptionalValueProperty(Property, Data);
		if (ValueProperty == nullptr)
		{
			return 0;
		}

		UObject* Value = GetObjectFromValue(ValueProperty, Data);
		return Value != nullptr ? Rureal::Interop::MakeObjectId(Value) : 0;
	}

	bool SetPropertyObject(uint64 ObjectId, const ANSICHAR* PropertyName, uint64 Value)
	{
		UObject* Object = ResolveObject(ObjectId);
		FProperty* Property = FindScriptProperty(Object, PropertyName);
		if (Object == nullptr || Property == nullptr)
		{
			return false;
		}

		uint8* Data = Property->ContainerPtrToValuePtr<uint8>(Object);
		FProperty* ValueProperty = MarkOptionalValueProperty(Property, Data);
		return SetObjectOnValue(ValueProperty, Data, ResolveObject(Value));
	}

	bool IsPropertyOptionalSet(uint64 ObjectId, const ANSICHAR* PropertyName)
	{
		UObject* Object = ResolveObject(ObjectId);
		FProperty* Property = FindScriptProperty(Object, PropertyName);
		if (Object == nullptr || Property == nullptr)
		{
			return false;
		}

		if (FOptionalProperty* Optional = CastField<FOptionalProperty>(Property))
		{
			return Optional->IsSet(Property->ContainerPtrToValuePtr<uint8>(Object));
		}

		return true;
	}

	bool ClearPropertyOptional(uint64 ObjectId, const ANSICHAR* PropertyName)
	{
		UObject* Object = ResolveObject(ObjectId);
		FProperty* Property = FindScriptProperty(Object, PropertyName);
		if (Object == nullptr || Property == nullptr)
		{
			return false;
		}

		if (FOptionalProperty* Optional = CastField<FOptionalProperty>(Property))
		{
			Optional->MarkUnset(Property->ContainerPtrToValuePtr<uint8>(Object));
			return true;
		}

		return false;
	}

	int32 GetParamArrayLength(uint8* Params, void* FunctionPtr, int32 ParamIndex)
	{
		uint8* Data = nullptr;
		FArrayProperty* ArrayProperty = FindArrayParam(Params, static_cast<UFunction*>(FunctionPtr), ParamIndex, Data);
		if (ArrayProperty == nullptr)
		{
			return 0;
		}

		FScriptArrayHelper Helper(ArrayProperty, Data);
		return Helper.Num();
	}

	bool ResizeParamArray(uint8* Params, void* FunctionPtr, int32 ParamIndex, int32 NewLength)
	{
		uint8* Data = nullptr;
		FArrayProperty* ArrayProperty = FindArrayParam(Params, static_cast<UFunction*>(FunctionPtr), ParamIndex, Data);
		if (ArrayProperty == nullptr)
		{
			return false;
		}

		FScriptArrayHelper Helper(ArrayProperty, Data);
		Helper.Resize(FMath::Max(0, NewLength));
		return true;
	}

	double GetParamArrayNumber(uint8* Params, void* FunctionPtr, int32 ParamIndex, int32 ElementIndex, uint32 Kind)
	{
		uint8* Data = nullptr;
		FArrayProperty* ArrayProperty = FindArrayParam(Params, static_cast<UFunction*>(FunctionPtr), ParamIndex, Data);
		if (ArrayProperty == nullptr)
		{
			return 0.0;
		}

		FScriptArrayHelper Helper(ArrayProperty, Data);
		if (!Helper.IsValidIndex(ElementIndex))
		{
			return 0.0;
		}

		FProperty* Inner = ArrayProperty->Inner;
		uint8* Element = Helper.GetRawPtr(ElementIndex);
		return GetValueNumber(Inner, Element, Kind);
	}

	bool SetParamArrayNumber(uint8* Params, void* FunctionPtr, int32 ParamIndex, int32 ElementIndex, uint32 Kind, double Value)
	{
		uint8* Data = nullptr;
		FArrayProperty* ArrayProperty = FindArrayParam(Params, static_cast<UFunction*>(FunctionPtr), ParamIndex, Data);
		if (ArrayProperty == nullptr)
		{
			return false;
		}

		FScriptArrayHelper Helper(ArrayProperty, Data);
		if (!Helper.IsValidIndex(ElementIndex))
		{
			return false;
		}

		FProperty* Inner = ArrayProperty->Inner;
		uint8* Element = Helper.GetRawPtr(ElementIndex);
		return SetValueNumber(Inner, Element, Kind, Value);
	}

	int32 GetParamArrayString(uint8* Params, void* FunctionPtr, int32 ParamIndex, int32 ElementIndex, ANSICHAR* Out, int32 Capacity)
	{
		uint8* Data = nullptr;
		FArrayProperty* ArrayProperty = FindArrayParam(Params, static_cast<UFunction*>(FunctionPtr), ParamIndex, Data);
		if (ArrayProperty == nullptr)
		{
			return -1;
		}

		FScriptArrayHelper Helper(ArrayProperty, Data);
		if (!Helper.IsValidIndex(ElementIndex))
		{
			return -1;
		}

		FProperty* Inner = ArrayProperty->Inner;
		uint8* Element = Helper.GetRawPtr(ElementIndex);
		return GetValueString(Inner, Element, Out, Capacity);
	}

	bool SetParamArrayString(uint8* Params, void* FunctionPtr, int32 ParamIndex, int32 ElementIndex, const ANSICHAR* Value)
	{
		uint8* Data = nullptr;
		FArrayProperty* ArrayProperty = FindArrayParam(Params, static_cast<UFunction*>(FunctionPtr), ParamIndex, Data);
		if (ArrayProperty == nullptr || Value == nullptr)
		{
			return false;
		}

		FScriptArrayHelper Helper(ArrayProperty, Data);
		if (!Helper.IsValidIndex(ElementIndex))
		{
			return false;
		}

		FProperty* Inner = ArrayProperty->Inner;
		uint8* Element = Helper.GetRawPtr(ElementIndex);
		return SetValueString(Inner, Element, Value);
	}

	uint64 GetParamArrayObject(uint8* Params, void* FunctionPtr, int32 ParamIndex, int32 ElementIndex)
	{
		uint8* Data = nullptr;
		FArrayProperty* ArrayProperty = FindArrayParam(Params, static_cast<UFunction*>(FunctionPtr), ParamIndex, Data);
		if (ArrayProperty == nullptr)
		{
			return 0;
		}

		FScriptArrayHelper Helper(ArrayProperty, Data);
		if (!Helper.IsValidIndex(ElementIndex))
		{
			return 0;
		}

		UObject* Value = GetObjectFromValue(ArrayProperty->Inner, Helper.GetRawPtr(ElementIndex));
		return Value != nullptr ? Rureal::Interop::MakeObjectId(Value) : 0;
	}

	bool SetParamArrayObject(uint8* Params, void* FunctionPtr, int32 ParamIndex, int32 ElementIndex, uint64 Value)
	{
		uint8* Data = nullptr;
		FArrayProperty* ArrayProperty = FindArrayParam(Params, static_cast<UFunction*>(FunctionPtr), ParamIndex, Data);
		if (ArrayProperty == nullptr)
		{
			return false;
		}

		FScriptArrayHelper Helper(ArrayProperty, Data);
		if (!Helper.IsValidIndex(ElementIndex))
		{
			return false;
		}

		return SetObjectOnValue(ArrayProperty->Inner, Helper.GetRawPtr(ElementIndex), ResolveObject(Value));
	}

	bool ResolveParamMapEntry(
		uint8* Params,
		UFunction* Function,
		int32 ParamIndex,
		int32 EntryIndex,
		bool bKey,
		FProperty*& OutProperty,
		uint8*& OutData)
	{
		FProperty* Property = FindParamProperty(Function, ParamIndex);
		FMapProperty* Map = CastField<FMapProperty>(Property);
		if (Map == nullptr || Params == nullptr)
		{
			return false;
		}

		uint8* MapData = Property->ContainerPtrToValuePtr<uint8>(Params);
		FScriptMapHelper Helper(Map, MapData);
		const int32 Internal = Helper.FindInternalIndex(EntryIndex);
		if (Internal == INDEX_NONE)
		{
			return false;
		}

		OutProperty = bKey ? Helper.GetKeyProperty() : Helper.GetValueProperty();
		OutData = bKey ? Helper.GetKeyPtr(Internal) : Helper.GetValuePtr(Internal);
		return OutProperty != nullptr && OutData != nullptr;
	}

	bool ResolveParamSetElement(
		uint8* Params,
		UFunction* Function,
		int32 ParamIndex,
		int32 EntryIndex,
		FProperty*& OutProperty,
		uint8*& OutData)
	{
		FProperty* Property = FindParamProperty(Function, ParamIndex);
		FSetProperty* Set = CastField<FSetProperty>(Property);
		if (Set == nullptr || Params == nullptr)
		{
			return false;
		}

		uint8* SetData = Property->ContainerPtrToValuePtr<uint8>(Params);
		FScriptSetHelper Helper(Set, SetData);
		const int32 Internal = Helper.FindInternalIndex(EntryIndex);
		if (Internal == INDEX_NONE)
		{
			return false;
		}

		OutProperty = Helper.GetElementProperty();
		OutData = Helper.GetElementPtr(Internal);
		return OutProperty != nullptr && OutData != nullptr;
	}

	int32 GetParamMapLength(uint8* Params, void* FunctionPtr, int32 ParamIndex)
	{
		FProperty* Property = FindParamProperty(static_cast<UFunction*>(FunctionPtr), ParamIndex);
		FMapProperty* Map = CastField<FMapProperty>(Property);
		if (Map == nullptr || Params == nullptr)
		{
			return 0;
		}

		return FScriptMapHelper(Map, Property->ContainerPtrToValuePtr<uint8>(Params)).Num();
	}

	double GetParamMapNumber(uint8* Params, void* FunctionPtr, int32 ParamIndex, int32 EntryIndex, uint32 Kind, bool bKey)
	{
		FProperty* Property = nullptr;
		uint8* Data = nullptr;
		if (!ResolveParamMapEntry(Params, static_cast<UFunction*>(FunctionPtr), ParamIndex, EntryIndex, bKey, Property, Data))
		{
			return 0.0;
		}

		return GetValueNumber(Property, Data, Kind);
	}

	double GetParamMapKeyNumber(uint8* Params, void* FunctionPtr, int32 ParamIndex, int32 EntryIndex, uint32 Kind)
	{
		return GetParamMapNumber(Params, FunctionPtr, ParamIndex, EntryIndex, Kind, true);
	}

	double GetParamMapValueNumber(uint8* Params, void* FunctionPtr, int32 ParamIndex, int32 EntryIndex, uint32 Kind)
	{
		return GetParamMapNumber(Params, FunctionPtr, ParamIndex, EntryIndex, Kind, false);
	}

	int32 GetParamMapString(uint8* Params, void* FunctionPtr, int32 ParamIndex, int32 EntryIndex, ANSICHAR* Out, int32 Capacity, bool bKey)
	{
		FProperty* Property = nullptr;
		uint8* Data = nullptr;
		if (!ResolveParamMapEntry(Params, static_cast<UFunction*>(FunctionPtr), ParamIndex, EntryIndex, bKey, Property, Data))
		{
			return -1;
		}

		return GetValueString(Property, Data, Out, Capacity);
	}

	int32 GetParamMapKeyString(uint8* Params, void* FunctionPtr, int32 ParamIndex, int32 EntryIndex, ANSICHAR* Out, int32 Capacity)
	{
		return GetParamMapString(Params, FunctionPtr, ParamIndex, EntryIndex, Out, Capacity, true);
	}

	int32 GetParamMapValueString(uint8* Params, void* FunctionPtr, int32 ParamIndex, int32 EntryIndex, ANSICHAR* Out, int32 Capacity)
	{
		return GetParamMapString(Params, FunctionPtr, ParamIndex, EntryIndex, Out, Capacity, false);
	}

	uint64 GetParamMapObject(uint8* Params, void* FunctionPtr, int32 ParamIndex, int32 EntryIndex, bool bKey)
	{
		FProperty* Property = nullptr;
		uint8* Data = nullptr;
		if (!ResolveParamMapEntry(Params, static_cast<UFunction*>(FunctionPtr), ParamIndex, EntryIndex, bKey, Property, Data))
		{
			return 0;
		}

		UObject* Value = GetObjectFromValue(Property, Data);
		return Value != nullptr ? Rureal::Interop::MakeObjectId(Value) : 0;
	}

	uint64 GetParamMapKeyObject(uint8* Params, void* FunctionPtr, int32 ParamIndex, int32 EntryIndex)
	{
		return GetParamMapObject(Params, FunctionPtr, ParamIndex, EntryIndex, true);
	}

	uint64 GetParamMapValueObject(uint8* Params, void* FunctionPtr, int32 ParamIndex, int32 EntryIndex)
	{
		return GetParamMapObject(Params, FunctionPtr, ParamIndex, EntryIndex, false);
	}

	int32 GetParamSetLength(uint8* Params, void* FunctionPtr, int32 ParamIndex)
	{
		FProperty* Property = FindParamProperty(static_cast<UFunction*>(FunctionPtr), ParamIndex);
		FSetProperty* Set = CastField<FSetProperty>(Property);
		if (Set == nullptr || Params == nullptr)
		{
			return 0;
		}

		return FScriptSetHelper(Set, Property->ContainerPtrToValuePtr<uint8>(Params)).Num();
	}

	double GetParamSetElementNumber(uint8* Params, void* FunctionPtr, int32 ParamIndex, int32 EntryIndex, uint32 Kind)
	{
		FProperty* Property = nullptr;
		uint8* Data = nullptr;
		if (!ResolveParamSetElement(Params, static_cast<UFunction*>(FunctionPtr), ParamIndex, EntryIndex, Property, Data))
		{
			return 0.0;
		}

		return GetValueNumber(Property, Data, Kind);
	}

	int32 GetParamSetElementString(uint8* Params, void* FunctionPtr, int32 ParamIndex, int32 EntryIndex, ANSICHAR* Out, int32 Capacity)
	{
		FProperty* Property = nullptr;
		uint8* Data = nullptr;
		if (!ResolveParamSetElement(Params, static_cast<UFunction*>(FunctionPtr), ParamIndex, EntryIndex, Property, Data))
		{
			return -1;
		}

		return GetValueString(Property, Data, Out, Capacity);
	}

	uint64 GetParamSetElementObject(uint8* Params, void* FunctionPtr, int32 ParamIndex, int32 EntryIndex)
	{
		FProperty* Property = nullptr;
		uint8* Data = nullptr;
		if (!ResolveParamSetElement(Params, static_cast<UFunction*>(FunctionPtr), ParamIndex, EntryIndex, Property, Data))
		{
			return 0;
		}

		UObject* Value = GetObjectFromValue(Property, Data);
		return Value != nullptr ? Rureal::Interop::MakeObjectId(Value) : 0;
	}

	bool ClearParamMap(uint8* Params, void* FunctionPtr, int32 ParamIndex)
	{
		FProperty* Property = FindParamProperty(static_cast<UFunction*>(FunctionPtr), ParamIndex);
		FMapProperty* Map = CastField<FMapProperty>(Property);
		if (Map == nullptr || Params == nullptr)
		{
			return false;
		}

		FScriptMapHelper(Map, Property->ContainerPtrToValuePtr<uint8>(Params)).EmptyValues();
		return true;
	}

	bool ClearParamSet(uint8* Params, void* FunctionPtr, int32 ParamIndex)
	{
		FProperty* Property = FindParamProperty(static_cast<UFunction*>(FunctionPtr), ParamIndex);
		FSetProperty* Set = CastField<FSetProperty>(Property);
		if (Set == nullptr || Params == nullptr)
		{
			return false;
		}

		FScriptSetHelper(Set, Property->ContainerPtrToValuePtr<uint8>(Params)).EmptyElements();
		return true;
	}

	bool AddParamMapValue(uint8* Params, void* FunctionPtr, int32 ParamIndex, const Rureal::Interop::FRsScriptValue* Key, const Rureal::Interop::FRsScriptValue* Value)
	{
		FProperty* Property = FindParamProperty(static_cast<UFunction*>(FunctionPtr), ParamIndex);
		FMapProperty* Map = CastField<FMapProperty>(Property);
		if (Map == nullptr || Params == nullptr || Key == nullptr || Value == nullptr)
		{
			return false;
		}

		void* KeyData = Map->KeyProp->AllocateAndInitializeValue();
		void* ValueData = Map->ValueProp->AllocateAndInitializeValue();
		const bool bApplied = ApplyScriptValue(Map->KeyProp, static_cast<uint8*>(KeyData), Key)
			&& ApplyScriptValue(Map->ValueProp, static_cast<uint8*>(ValueData), Value);
		if (bApplied)
		{
			FScriptMapHelper(Map, Property->ContainerPtrToValuePtr<uint8>(Params)).AddPair(KeyData, ValueData);
		}

		Map->KeyProp->DestroyAndFreeValue(KeyData);
		Map->ValueProp->DestroyAndFreeValue(ValueData);
		return bApplied;
	}

	bool AddParamSetValue(uint8* Params, void* FunctionPtr, int32 ParamIndex, const Rureal::Interop::FRsScriptValue* Value)
	{
		FProperty* Property = FindParamProperty(static_cast<UFunction*>(FunctionPtr), ParamIndex);
		FSetProperty* Set = CastField<FSetProperty>(Property);
		if (Set == nullptr || Params == nullptr || Value == nullptr)
		{
			return false;
		}

		void* ElementData = Set->ElementProp->AllocateAndInitializeValue();
		const bool bApplied = ApplyScriptValue(Set->ElementProp, static_cast<uint8*>(ElementData), Value);
		if (bApplied)
		{
			FScriptSetHelper(Set, Property->ContainerPtrToValuePtr<uint8>(Params)).AddElement(ElementData);
		}

		Set->ElementProp->DestroyAndFreeValue(ElementData);
		return bApplied;
	}

	bool InvokeParent(uint64 ObjectId, const ANSICHAR* FunctionName)
	{
		UObject* Object = ResolveObject(ObjectId);
		if (Object == nullptr || FunctionName == nullptr)
		{
			return false;
		}

		UClass* ParentClass = Object->GetClass() != nullptr ? Object->GetClass()->GetSuperClass() : nullptr;
		if (ParentClass == nullptr)
		{
			return false;
		}

		UFunction* ParentFunction = ParentClass->FindFunctionByName(FName(UTF8_TO_TCHAR(FunctionName)));
		if (ParentFunction == nullptr)
		{
			UE_LOG(LogRureal, Warning, TEXT("Script parent call: function '%s' not found on %s."), UTF8_TO_TCHAR(FunctionName), *ParentClass->GetName());
			return false;
		}

		// 父类事件可能有参数；ProcessEvent 需要按反射布局初始化的缓冲区。
		const int32 ParmsSize = FMath::Max(static_cast<int32>(ParentFunction->ParmsSize), 1);
		uint8* Params = static_cast<uint8*>(FMemory::Malloc(ParmsSize, 16));
		FMemory::Memzero(Params, ParmsSize);

		uint8 ParamsLeft = ParentFunction->NumParms;
		for (TFieldIterator<FProperty> It(ParentFunction); It && ParamsLeft; ++It, --ParamsLeft)
		{
			It->InitializeValue_InContainer(Params);
		}

		Object->ProcessEvent(ParentFunction, Params);

		ParamsLeft = ParentFunction->NumParms;
		for (TFieldIterator<FProperty> It(ParentFunction); It && ParamsLeft; ++It, --ParamsLeft)
		{
			It->DestroyValue_InContainer(Params);
		}
		FMemory::Free(Params);
		return true;
	}
	BIND_RUREAL_FUNCTION(RegisterScriptClass)
	BIND_RUREAL_FUNCTION(RegisterScriptExtensions)
	BIND_RUREAL_FUNCTION(RegisterScriptEnum)
	BIND_RUREAL_FUNCTION(RegisterScriptStruct)
	BIND_RUREAL_FUNCTION(RegisterScriptInterface)
	BIND_RUREAL_FUNCTION(RegisterScriptDelegate)
	BIND_RUREAL_FUNCTION(RegisterScriptDelegateImpl)
	BIND_RUREAL_FUNCTION(FindDelegate)
	BIND_RUREAL_FUNCTION(GetParamOffsetByIndex)
	BIND_RUREAL_FUNCTION(IsParamArrayOptionalSet)
	BIND_RUREAL_FUNCTION(ClearParamArrayOptional)
	BIND_RUREAL_FUNCTION(IsParamMapValueOptionalSet)
	BIND_RUREAL_FUNCTION(ClearParamMapValueOptional)
	BIND_RUREAL_FUNCTION(IsParamSetElementOptionalSet)
	BIND_RUREAL_FUNCTION(ClearParamSetElementOptional)
	BIND_RUREAL_FUNCTION(GetArrayRawData)
	BIND_RUREAL_FUNCTION(IsParamOptionalSet)
	BIND_RUREAL_FUNCTION(ClearParamOptional)
	BIND_RUREAL_FUNCTION(GetParamOptionalNumber)
	BIND_RUREAL_FUNCTION(SetParamOptionalNumber)
	BIND_RUREAL_FUNCTION(GetParamOptionalString)
	BIND_RUREAL_FUNCTION(SetParamOptionalString)
	BIND_RUREAL_FUNCTION(GetParamOptionalObject)
	BIND_RUREAL_FUNCTION(SetParamOptionalObject)
	BIND_RUREAL_FUNCTION(ClearReturnOptional)
	BIND_RUREAL_FUNCTION(SetReturnOptionalNumber)
	BIND_RUREAL_FUNCTION(SetReturnOptionalString)
	BIND_RUREAL_FUNCTION(SetReturnOptionalObject)
	BIND_RUREAL_FUNCTION(GetReturnArrayLength)
	BIND_RUREAL_FUNCTION(GetReturnArrayNumber)
	BIND_RUREAL_FUNCTION(GetReturnArrayString)
	BIND_RUREAL_FUNCTION(GetReturnArrayObject)
	BIND_RUREAL_FUNCTION(GetReturnMapLength)
	BIND_RUREAL_FUNCTION(GetReturnMapNumber)
	BIND_RUREAL_FUNCTION(GetReturnMapString)
	BIND_RUREAL_FUNCTION(GetReturnMapObject)
	BIND_RUREAL_FUNCTION(GetReturnSetLength)
	BIND_RUREAL_FUNCTION(GetReturnSetElementNumber)
	BIND_RUREAL_FUNCTION(GetReturnSetElementString)
	BIND_RUREAL_FUNCTION(GetReturnSetElementObject)
	BIND_RUREAL_FUNCTION(BroadcastDelegate)
	BIND_RUREAL_FUNCTION(AddDelegate)
	BIND_RUREAL_FUNCTION(RemoveDelegate)
	BIND_RUREAL_FUNCTION(ContainsDelegate)
	BIND_RUREAL_FUNCTION(GetPropertyNumber)
	BIND_RUREAL_FUNCTION(SetPropertyNumber)
	BIND_RUREAL_FUNCTION(GetPropertyString)
	BIND_RUREAL_FUNCTION(SetPropertyString)
	BIND_RUREAL_FUNCTION(GetPropertyObject)
	BIND_RUREAL_FUNCTION(SetPropertyObject)
	BIND_RUREAL_FUNCTION(IsPropertyOptionalSet)
	BIND_RUREAL_FUNCTION(ClearPropertyOptional)
	BIND_RUREAL_FUNCTION(GetParamArrayLength)
	BIND_RUREAL_FUNCTION(ResizeParamArray)
	BIND_RUREAL_FUNCTION(GetParamArrayNumber)
	BIND_RUREAL_FUNCTION(SetParamArrayNumber)
	BIND_RUREAL_FUNCTION(GetParamArrayString)
	BIND_RUREAL_FUNCTION(SetParamArrayString)
	BIND_RUREAL_FUNCTION(GetParamArrayObject)
	BIND_RUREAL_FUNCTION(SetParamArrayObject)
	BIND_RUREAL_FUNCTION(GetParamMapLength)
	BIND_RUREAL_FUNCTION(GetParamMapKeyNumber)
	BIND_RUREAL_FUNCTION(GetParamMapValueNumber)
	BIND_RUREAL_FUNCTION(GetParamMapKeyString)
	BIND_RUREAL_FUNCTION(GetParamMapValueString)
	BIND_RUREAL_FUNCTION(GetParamMapKeyObject)
	BIND_RUREAL_FUNCTION(GetParamMapValueObject)
	BIND_RUREAL_FUNCTION(GetParamSetLength)
	BIND_RUREAL_FUNCTION(GetParamSetElementNumber)
	BIND_RUREAL_FUNCTION(GetParamSetElementString)
	BIND_RUREAL_FUNCTION(GetParamSetElementObject)
	BIND_RUREAL_FUNCTION(ClearParamMap)
	BIND_RUREAL_FUNCTION(ClearParamSet)
	BIND_RUREAL_FUNCTION(AddParamMapValue)
	BIND_RUREAL_FUNCTION(AddParamSetValue)
	BIND_RUREAL_FUNCTION(InvokeParent)
}

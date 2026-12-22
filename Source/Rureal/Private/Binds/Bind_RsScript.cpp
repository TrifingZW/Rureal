#include "Binds/RsScriptAccess.h"
#include "Runtime/RsObjectId.h"
#include "RsKeyedBinding.h"
#include "Types/RsValueCodecBuilder.h"
#include "Binds/RsBindTestSupport.h"

#include "Internal/RsRuntimeAccess.h"
#include "Rureal.h"
#include "Runtime/RsRuntimeHost.h"
#include "Types/RsFunction.h"

#include "Containers/Utf8String.h"
#include "UObject/Class.h"
#include "UObject/Object.h"
#include "UObject/ObjectMacros.h"
#include "UObject/PropertyOptional.h"
#include "UObject/ScriptDelegates.h"
#include "UObject/SparseDelegate.h"
#include "UObject/ScriptInterface.h"
#include "UObject/UnrealType.h"
#include "UObject/UObjectGlobals.h"

#include "GameFramework/Actor.h"

#include <limits>
#include <type_traits>

#if WITH_DEV_AUTOMATION_TESTS
#include "Async/Async.h"
#include "Components/SceneComponent.h"
#include "Engine/EngineTypes.h"
#include "Interfaces/Interface_AssetUserData.h"
#include "Kismet/KismetStringLibrary.h"
#include "Misc/AutomationTest.h"
#include "Types/RsEnum.h"
#include "UObject/StructOnScope.h"
#endif

DECLARE_RUREAL_BINDER(Bind_RsScript)
{
using namespace Rureal::Script;
namespace ValueCodecNs = Rureal::Interop::ValueCodec;
using EScalarKind = Rureal::Interop::EScriptTypeKind;
// Legacy per-kind exports keep their symbols/signatures and delegate to generic value codec primitives.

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

				Data = const_cast<uint8*>(static_cast<const uint8*>(Optional->GetValuePointerForRead(Data)));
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
			else
			{
				Data = const_cast<uint8*>(static_cast<const uint8*>(Optional->GetValuePointerForRead(Data)));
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
		bool IsWideOptionalValue(FOptionalProperty* Optional, uint32 Kind)
		{
			if (Optional == nullptr)
			{
				return false;
			}

			FProperty* Value = Optional->GetValueProperty();
			using EKind = Rureal::Interop::EScriptTypeKind;
			return (Kind == static_cast<uint32>(EKind::Int64) && CastField<FInt64Property>(Value) != nullptr)
				|| (Kind == static_cast<uint32>(EKind::UInt64) && CastField<FUInt64Property>(Value) != nullptr);
		}
	}



	// -1: invalid slot, 0: unset, 1: exact value written to OutBits.









































	bool RegisterScriptClass(const Rureal::Interop::FRsScriptClassDescriptor* Descriptor)
	{
		FRurealRuntimeHost* Host = RsGetRuntimeHost();
		return Host != nullptr && Host->RegisterScriptClass(Descriptor);
	}

	bool RegisterScriptClassV2(
		const Rureal::Interop::FRsScriptClassDescriptor* Descriptor, void* Owner, void (*Release)(void*))
	{
		FRurealRuntimeHost* Host = RsGetRuntimeHost();
		return Host != nullptr && Host->RegisterScriptClassV2(Descriptor, Owner, Release);
	}

	bool RegisterScriptExtensions(const Rureal::Interop::FRsScriptExtension* Extensions, int32 Count)
	{
		FRurealRuntimeHost* Host = RsGetRuntimeHost();
		return Host != nullptr && Host->RegisterScriptExtensions(Extensions, Count);
	}

	// V2 borrows the table, payloads, and nested strings only for this call;
	// the host synchronously copies the data it retains.
	bool RegisterScriptExtensionsV2(const Rureal::Interop::FRsScriptExtension* Extensions, int32 Count)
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



	/** Find a parameter property by its reflective offset; independent of iteration order. */
	FProperty* FindParamPropertyByOffset(UFunction* Function, int32 Offset)
	{
		if (Function == nullptr)
		{
			return nullptr;
		}

		for (TFieldIterator<FProperty> It(Function); It && It->HasAnyPropertyFlags(CPF_Parm); ++It)
		{
			if (It->GetOffset_ForInternal() == Offset)
			{
				return *It;
			}
		}
		return nullptr;
	}

	/** Classify an object-family property for reverse-call slot validation. */
	uint32 ClassifyObjectProperty(FProperty* Property)
	{
		using Rureal::Interop::EScriptTypeKind;
		if (CastField<FWeakObjectProperty>(Property) != nullptr)
		{
			return static_cast<uint32>(EScriptTypeKind::WeakObject);
		}
		if (CastField<FLazyObjectProperty>(Property) != nullptr)
		{
			return static_cast<uint32>(EScriptTypeKind::LazyObject);
		}
		if (CastField<FClassProperty>(Property) != nullptr)
		{
			return static_cast<uint32>(EScriptTypeKind::Class);
		}
		if (CastField<FInterfaceProperty>(Property) != nullptr)
		{
			return static_cast<uint32>(EScriptTypeKind::Interface);
		}
		if (CastField<FObjectProperty>(Property) != nullptr)
		{
			return static_cast<uint32>(EScriptTypeKind::Object);
		}
		return 0;
	}

	/** Weak and lazy references are declared as objects but converted by their own property. */
	bool IsCompatibleObjectKind(uint32 Declared, uint32 Actual)
	{
		using Rureal::Interop::EScriptTypeKind;
		return Declared == Actual
			|| (Declared == static_cast<uint32>(EScriptTypeKind::Object)
				&& (Actual == static_cast<uint32>(EScriptTypeKind::WeakObject)
					|| Actual == static_cast<uint32>(EScriptTypeKind::LazyObject)));
	}




	template <typename TDelegate>
	static bool ProcessBoundDelegate(UObject* Owner, UFunction* SignatureFunction, const TDelegate* Delegate, uint8* Params)
	{
		if (Delegate == nullptr || !Delegate->IsBound())
		{
			return false;
		}
		return Bind_UReflection::InvokeDelegateWithFrame(Owner, SignatureFunction, Params, [Delegate, Params](bool bOwned)
		{
			if (bOwned)
			{
				// Multicast dispatch touches its list again after calling listeners. A
				// callback can replace the object or the field backing that list.
				const TDelegate Snapshot(*Delegate);
				Snapshot.template ProcessDelegate<UObject>(Params);
			}
			else
			{
				Delegate->template ProcessDelegate<UObject>(Params);
			}
		});
	}

	bool BroadcastDelegateCore(uint64 ObjectId, const ANSICHAR* PropertyName, uint8* Params)
	{
		if (!IsInGameThread())
		{
			return false;
		}
		UObject* Object = ResolveObject(ObjectId);
		FProperty* Property = FindScriptProperty(Object, PropertyName);
		if (Object == nullptr || !CanAccessPropertyStorage(Property, false))
		{
			return false;
		}

		uint8* Data = Property->ContainerPtrToValuePtr<uint8>(Object);
		if (FMulticastSparseDelegateProperty* Sparse = CastField<FMulticastSparseDelegateProperty>(Property))
		{
			return ProcessBoundDelegate(
				Object,
				Sparse->SignatureFunction,
				FSparseDelegateStorage::GetMulticastDelegate(Object, Sparse->GetFName()),
				Params);
		}
		if (FMulticastDelegateProperty* Multicast = CastField<FMulticastDelegateProperty>(Property))
		{
			return ProcessBoundDelegate(Object, Multicast->SignatureFunction, Multicast->GetMulticastDelegate(Data), Params);
		}

		if (FDelegateProperty* Single = CastField<FDelegateProperty>(Property))
		{
			return ProcessBoundDelegate(Object, Single->SignatureFunction, Single->GetPropertyValuePtr(Data), Params);
		}

		return false;
	}

	UFunction* GetDelegateSignatureFunction(const FProperty* Property)
	{
		if (const FMulticastDelegateProperty* Multicast = CastField<FMulticastDelegateProperty>(Property))
		{
			return Multicast->SignatureFunction;
		}
		if (const FDelegateProperty* Single = CastField<FDelegateProperty>(Property))
		{
			return Single->SignatureFunction;
		}
		return nullptr;
	}

	/** A delegate dispatches through its signature, so the target must match it exactly. */
	bool CanBindDelegateTarget(const FProperty* Property, uint64 TargetId, const ANSICHAR* FunctionName)
	{
		UFunction* const Signature = GetDelegateSignatureFunction(Property);
		UObject* const Target = ResolveObject(TargetId);
		if (Signature == nullptr || !IsValid(Target) || FunctionName == nullptr || FunctionName[0] == '\0')
		{
			return false;
		}

		UFunction* const TargetFunction = Target->FindFunction(FName(UTF8_TO_TCHAR(FunctionName)));
		// 与发布键路径共用同一判定：返回、参数方向/顺序和实际偏移都必须一致。
		return TargetFunction != nullptr
			&& !TargetFunction->HasAnyFunctionFlags(FUNC_Static | FUNC_Delegate | FUNC_MulticastDelegate)
			&& URsFunction::MatchesReflectedSignature(Signature, TargetFunction);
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


	bool RemoveDelegateFromMulticast(FMulticastDelegateProperty* Multicast, uint8* Data, const FScriptDelegate& Delegate)
	{
		// 未解析的对象/函数对不能与空绑定比较相等。
		if (!Delegate.IsBound())
		{
			return false;
		}
		const FMulticastScriptDelegate* ConstValue = Multicast->GetMulticastDelegate(Data);
		if (ConstValue == nullptr || !ConstValue->Contains(Delegate))
		{
			return false;
		}
		const_cast<FMulticastScriptDelegate*>(ConstValue)->Remove(Delegate);
		return true;
	}

	/** Removal only succeeds for the exact object/function pair that is bound. */
	bool RemoveDelegateFromSingle(FDelegateProperty* Single, uint8* Data, const FScriptDelegate& Delegate)
	{
		FScriptDelegate* Value = Single->GetPropertyValuePtr(Data);
		if (!Delegate.IsBound() || Value == nullptr || !(*Value == Delegate))
		{
			return false;
		}
		*Value = FScriptDelegate();
		return true;
	}




	uint64 GetReflectionGeneration()
	{
		return Rureal::Script::GetReflectionGeneration();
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
		OutProperty = Map != nullptr ? (bKey ? Map->KeyProp : Map->ValueProp) : nullptr;
		if (OutProperty == nullptr || Params == nullptr)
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

		OutData = bKey ? Helper.GetKeyPtr(Internal) : Helper.GetValuePtr(Internal);
		return OutData != nullptr;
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
		OutProperty = Set != nullptr ? Set->ElementProp : nullptr;
		if (OutProperty == nullptr || Params == nullptr)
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

		OutData = Helper.GetElementPtr(Internal);
		return OutData != nullptr;
	}


	// -1: invalid slot or type, 0: valid but unset, 1: exact payload written to OutBits.

	// Validate the reflected enum type even for None. Only Some writes a payload.

	static bool IsExactObjectProperty(const FProperty* Property, Rureal::Interop::EScriptTypeKind Kind)
	{
		return ValueCodecNs::PropertyMatchesObjectKind(Property, Kind);
	}

	// The caller has already verified the exact property class and value storage.
	static int32 ReadExactObjectId(const FProperty* Property, const void* Value,
		Rureal::Interop::EScriptTypeKind ObjectKind, uint64& OutId)
	{
		return ValueCodecNs::LegacyBridge::ReadExactObject(Property, Value, ObjectKind, OutId);
	}

	// -1: invalid slot or unreadable value, 0: unset, 1: set (including a null object).
	// Only status 1 writes OutId. The result is an identity, not a GC reference.

	static bool IsExactTextProperty(const FProperty* Property, Rureal::Interop::EScriptTypeKind TextKind)
	{
		return ValueCodecNs::PropertyMatchesTextKind(Property, TextKind);
	}

	// Both callers check the exact property class before passing its initialized value here.
	static int32 CopyExactTextValue(const FProperty* Inner, const void* Value, Rureal::Interop::EScriptTypeKind TextKind,
		ANSICHAR* Out, int32 Capacity)
	{
		return ValueCodecNs::LegacyBridge::ReadExactText(Inner, Value, TextKind, Out, Capacity);
	}

	// -1 = invalid slot or copy failure, 0 = unset, 1 = set (including zero bytes).

#if WITH_DEV_AUTOMATION_TESTS
	IMPLEMENT_SIMPLE_AUTOMATION_TEST(FRsWideNumberWriteTest, "Rureal.Interop.WideNumberWrite",
		EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

	bool FRsWideNumberWriteTest::RunTest(const FString& Parameters)
	{
		using EKind = Rureal::Interop::EScriptTypeKind;
		constexpr uint32 SignedKind = static_cast<uint32>(EKind::Int64);
		constexpr uint32 UnsignedKind = static_cast<uint32>(EKind::UInt64);
		constexpr int64 Boundary = int64(1) << 53;
		constexpr uint64 UnsignedBits = MAX_uint64;

		UFunction* Function = NewObject<UFunction>(GetTransientPackage());
		auto* Param = new FOptionalProperty(Function, FName(TEXT("WideParam")));
		Param->SetValueProperty(new FInt64Property(Param, NAME_None));
		Param->SetPropertyFlags(CPF_Parm);
		Function->AddCppProperty(Param);
		auto* Return = new FOptionalProperty(Function, FName(TEXT("ReturnValue")));
		Return->SetValueProperty(new FUInt64Property(Return, NAME_None));
		Return->SetPropertyFlags(CPF_Parm | CPF_OutParm | CPF_ReturnParm);
		Function->AddCppProperty(Return);
		Function->StaticLink(true);

		FStructOnScope Frame(Function);
		uint8* Params = Frame.GetStructMemory();
		uint8* ParamData = Param->ContainerPtrToValuePtr<uint8>(Params);
		uint8* ReturnData = Return->ContainerPtrToValuePtr<uint8>(Params);
		for (const double Value : {0.0, 7.0, static_cast<double>(Boundary - 1), static_cast<double>(Boundary)})
		{
			TestFalse(TEXT("Number rejects an Optional signed wide integer"),
				RurealBindTestSupport::TestSetParamOptionalNumber(Params, Function, 0, SignedKind, Value));
			TestFalse(TEXT("Number rejects an Optional unsigned wide integer"),
				RurealBindTestSupport::TestSetReturnOptionalNumber(ReturnData, Function, UnsignedKind, Value));
		}
		TestFalse(TEXT("Rejected Number leaves the parameter unset"), Param->IsSet(ParamData));
		TestFalse(TEXT("Rejected Number leaves the return unset"), Return->IsSet(ReturnData));
		TestTrue(TEXT("Number rejects the wide selector even for an unset Optional"),
			FMath::IsNaN(RurealBindTestSupport::TestGetParamOptionalNumber(Params, Function, 0, SignedKind)));

		constexpr uint32 IntKind = static_cast<uint32>(EKind::Int32);
		TestTrue(TEXT("Number rejects the actual wide leaf even with a narrow selector and no payload"),
			FMath::IsNaN(RurealBindTestSupport::TestGetParamOptionalNumber(Params, Function, 0, IntKind)));
		TestFalse(TEXT("Number rejects the wrong kind for an Optional parameter"),
			RurealBindTestSupport::TestSetParamOptionalNumber(Params, Function, 0, IntKind, 7.0));
		TestFalse(TEXT("Wrong-kind Number leaves the parameter unset"), Param->IsSet(ParamData));
		TestFalse(TEXT("Shared Bits setter rejects the wrong kind for an Optional"),
			ValueCodecNs::LegacyBridge::WriteBits(Param, ParamData, IntKind, 7));
		TestFalse(TEXT("Wrong-kind Bits leaves the parameter unset"), Param->IsSet(ParamData));

		Rureal::Interop::FRsScriptValue TypedValue{};
		TypedValue.Kind = IntKind;
		TypedValue.Bits = 7;
		TestFalse(TEXT("Typed call writer rejects the wrong kind for an Optional"),
			ApplyScriptValue(Return, ReturnData, &TypedValue));
		TestFalse(TEXT("Rejected typed call write leaves the return unset"), Return->IsSet(ReturnData));
		TestFalse(TEXT("Typed container writer rejects the wrong kind for an Optional"),
			ApplyScriptValue(Return, ReturnData, TypedValue));
		TestFalse(TEXT("Rejected typed container write leaves the return unset"), Return->IsSet(ReturnData));

		uint64 Bits = UnsignedBits;
		TestEqual(TEXT("Exact Optional read distinguishes None from Some(0)"),
			RurealBindTestSupport::TestGetParamOptionalBits(Params, Function, 0, SignedKind, &Bits), 0);
		TestEqual(TEXT("Unset Optional read leaves the output alone"), Bits, UnsignedBits);
		const int64 SignedValues[] = {MIN_int64, -Boundary - 1, -Boundary + 1, 0, Boundary - 1, Boundary, Boundary + 1, MAX_int64};
		for (const int64 Value : SignedValues)
		{
			TestTrue(TEXT("Signed Bits accepts the exact value"),
				RurealBindTestSupport::TestSetParamOptionalBits(Params, Function, 0, SignedKind, static_cast<uint64>(Value)));
			TestTrue(TEXT("Number refuses even an exactly representable signed payload"),
				FMath::IsNaN(RurealBindTestSupport::TestGetParamOptionalNumber(Params, Function, 0, SignedKind)));
			TestFalse(TEXT("Number cannot overwrite a set signed Optional"),
				RurealBindTestSupport::TestSetParamOptionalNumber(Params, Function, 0, SignedKind, 7.0));
			TestEqual(TEXT("Exact read reports Some"), RurealBindTestSupport::TestGetParamOptionalBits(Params, Function, 0, SignedKind, &Bits), 1);
			TestEqual(TEXT("Rejected Number preserves signed Bits"), Bits, static_cast<uint64>(Value));
		}

		constexpr uint64 UnsignedBoundary = static_cast<uint64>(Boundary);
		const uint64 UnsignedValues[] = {0, UnsignedBoundary - 1, UnsignedBoundary, UnsignedBoundary + 1, UnsignedBits - 1, UnsignedBits};
		for (const uint64 Value : UnsignedValues)
		{
			TestTrue(TEXT("Unsigned Bits accepts the exact value"), RurealBindTestSupport::TestSetReturnOptionalBits(ReturnData, Function, UnsignedKind, Value));
			TestTrue(TEXT("Number refuses even an exactly representable unsigned payload"),
				FMath::IsNaN(ValueCodecNs::LegacyBridge::ReadNumber(Return, ReturnData, UnsignedKind)));
			TestFalse(TEXT("Number cannot overwrite a set unsigned Optional"),
				RurealBindTestSupport::TestSetReturnOptionalNumber(ReturnData, Function, UnsignedKind, 7.0));
			TestTrue(TEXT("Exact read reports the set return payload"), ValueCodecNs::LegacyBridge::TryReadBits(Return, ReturnData, UnsignedKind, Bits));
			TestEqual(TEXT("Rejected Number preserves unsigned Bits"), Bits, Value);
		}

		TypedValue.Kind = UnsignedKind;
		TypedValue.Bits = UnsignedBits;
		Return->MarkUnset(ReturnData);
		TestTrue(TEXT("Typed call writer sets an unset Optional"), ApplyScriptValue(Return, ReturnData, &TypedValue));
		TestEqual(TEXT("Typed call write preserves exact Bits"), ValueCodecNs::LegacyBridge::ReadBits(Return, ReturnData, UnsignedKind), UnsignedBits);
		Return->MarkUnset(ReturnData);
		TestTrue(TEXT("Typed container writer sets an unset Optional"), ApplyScriptValue(Return, ReturnData, TypedValue));
		TestEqual(TEXT("Typed container write preserves exact Bits"), ValueCodecNs::LegacyBridge::ReadBits(Return, ReturnData, UnsignedKind), UnsignedBits);
		return true;
	}

	IMPLEMENT_SIMPLE_AUTOMATION_TEST(FRsWideArrayNumberTest, "Rureal.Interop.WideArrayNumber",
		EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

	bool FRsWideArrayNumberTest::RunTest(const FString& Parameters)
	{
		using EKind = Rureal::Interop::EScriptTypeKind;
		constexpr uint32 WideKind = static_cast<uint32>(EKind::UInt64);
		constexpr uint32 DoubleKind = static_cast<uint32>(EKind::Double);
		constexpr uint32 FloatKind = static_cast<uint32>(EKind::Float);
		constexpr uint64 Boundary = uint64(1) << 53;

		UFunction* Function = NewObject<UFunction>(GetTransientPackage());
		auto* Param = new FArrayProperty(Function, TEXT("WideArray"));
		Param->AddCppProperty(new FUInt64Property(Param, NAME_None));
		Param->SetPropertyFlags(CPF_Parm);
		Function->AddCppProperty(Param);
		auto* Return = new FArrayProperty(Function, TEXT("ReturnValue"));
		Return->AddCppProperty(new FDoubleProperty(Return, NAME_None));
		Return->SetPropertyFlags(CPF_Parm | CPF_OutParm | CPF_ReturnParm);
		Function->AddCppProperty(Return);
		Function->StaticLink(true);

		FStructOnScope Frame(Function);
		uint8* Params = Frame.GetStructMemory();
		uint8* ReturnData = Return->ContainerPtrToValuePtr<uint8>(Params);
		if (!TestTrue(TEXT("Initialize the wide array"), RurealBindTestSupport::TestResizeParamArray(Params, Function, 0, 2))
			|| !TestTrue(TEXT("Initialize the double array"), RurealBindTestSupport::TestResizeReturnArray(ReturnData, Function, 2)))
		{
			return false;
		}
		TestTrue(TEXT("A missing entry does not hide the actual wide array leaf"),
			FMath::IsNaN(RurealBindTestSupport::TestGetParamArrayNumber(Params, Function, 0, 2, DoubleKind)));
		FScriptArrayHelper ParamElements(Param, Param->ContainerPtrToValuePtr<uint8>(Params));
		for (int32 Index = 0; Index < 2; ++Index)
		{
			const uint64 Value = Boundary + static_cast<uint64>(Index);
			TestTrue(TEXT("Array Bits writes adjacent wide integers exactly"), RurealBindTestSupport::TestSetParamArrayBits(Params, Function, 0, Index, WideKind, Value));
			TestTrue(TEXT("Number cannot read a wide array element as double"),
				FMath::IsNaN(RurealBindTestSupport::TestGetParamArrayNumber(Params, Function, 0, Index, DoubleKind)));
			TestFalse(TEXT("Number cannot overwrite a wide array element"), RurealBindTestSupport::TestSetParamArrayNumber(Params, Function, 0, Index, WideKind, 7.0));
			TestEqual(TEXT("Rejected Number preserves the element"), RurealBindTestSupport::TestGetParamArrayBits(Params, Function, 0, Index, WideKind), Value);
			Rureal::Interop::FRsScriptValue Erased{};
			TestTrue(TEXT("Erased read supports the wide leaf"), FillScriptValue(Param->Inner, ParamElements.GetRawPtr(Index), &Erased));
			TestEqual(TEXT("Erased read carries the exact payload"), Erased.Bits, Value);
			TestEqual(TEXT("Erased read does not populate Number"), Erased.Number, 0.0);
		}

		const double LargeDouble = static_cast<double>(Boundary) * 2.0;
		TestTrue(TEXT("Number still writes a native double above the integer boundary"), RurealBindTestSupport::TestSetReturnArrayNumber(ReturnData, Function, 0, DoubleKind, LargeDouble));
		TestFalse(TEXT("A wide selector cannot overwrite a native double"), RurealBindTestSupport::TestSetReturnArrayNumber(ReturnData, Function, 0, WideKind, 7.0));
		TestTrue(TEXT("A wide selector cannot read a native double"), FMath::IsNaN(RurealBindTestSupport::TestGetReturnArrayNumber(ReturnData, Function, 0, WideKind)));
		TestEqual(TEXT("Native double Number roundtrip"), RurealBindTestSupport::TestGetReturnArrayNumber(ReturnData, Function, 0, DoubleKind), LargeDouble);
		TestEqual(TEXT("Native zero remains a valid Number"), RurealBindTestSupport::TestGetReturnArrayNumber(ReturnData, Function, 1, DoubleKind), 0.0);
		TestTrue(TEXT("Native double accepts NaN"), RurealBindTestSupport::TestSetReturnArrayNumber(ReturnData, Function, 0, DoubleKind, std::numeric_limits<double>::quiet_NaN()));
		TestTrue(TEXT("Native double preserves NaN"), FMath::IsNaN(RurealBindTestSupport::TestGetReturnArrayNumber(ReturnData, Function, 0, DoubleKind)));

		TUniquePtr<FFloatProperty> Float(new FFloatProperty(Function, TEXT("FloatValue")));
		uint8* FloatData = static_cast<uint8*>(Float->AllocateAndInitializeValue());
		TestTrue(TEXT("Number still writes a native float"), ValueCodecNs::LegacyBridge::WriteNumber(Float.Get(), FloatData, FloatKind, 1.25));
		TestEqual(TEXT("Native float Number roundtrip"), ValueCodecNs::LegacyBridge::ReadNumber(Float.Get(), FloatData, FloatKind), 1.25);
		Float->DestroyAndFreeValue(FloatData);
		return true;
	}

	IMPLEMENT_SIMPLE_AUTOMATION_TEST(FRsNumericEnumWriteTest, "Rureal.Interop.NumericEnumWrite",
		EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

	bool FRsNumericEnumWriteTest::RunTest(const FString& Parameters)
	{
		using EKind = Rureal::Interop::EScriptTypeKind;
		constexpr uint32 EnumKind = static_cast<uint32>(EKind::Enum);
		constexpr uint32 IntKind = static_cast<uint32>(EKind::Int32);
		constexpr uint32 ByteKind = static_cast<uint32>(EKind::UInt8);
		constexpr int64 Declared = -7;
		constexpr int64 Unknown = 199;

		URsEnum* ScriptEnum = NewObject<URsEnum>(GetTransientPackage());
		const FName Entry(*FString::Printf(TEXT("%s::Declared"), *ScriptEnum->GetName()));
		const FName Zero(*FString::Printf(TEXT("%s::Zero"), *ScriptEnum->GetName()));
		TArray<TPair<FName, int64>> Entries{{Entry, Declared}, {Zero, 0}};
		if (!TestTrue(TEXT("Script enum fixture"), ScriptEnum->SetEnums(Entries, UEnum::ECppForm::EnumClass,
			UEnum::EUnderlyingType::int64, EEnumFlags::None, UEnum::EAddMaxKeyIfMissing::Yes)))
		{
			return false;
		}
		ScriptEnum->DisplayNameMap.Add(Entry, FText::FromString(TEXT("Declared")));
		ScriptEnum->DisplayNameMap.Add(Zero, FText::FromString(TEXT("Zero")));
		UEnum* NativeEnum = StaticEnum<ECollisionChannel>();
		if (!TestNotNull(TEXT("Engine enum fixture"), NativeEnum))
		{
			return false;
		}

		UFunction* Function = NewObject<UFunction>(GetTransientPackage());
		auto* Param = new FOptionalProperty(Function, TEXT("ScriptEnumParam"));
		auto* ParamEnum = new FEnumProperty(Param, NAME_None);
		ParamEnum->AddCppProperty(new FIntProperty(ParamEnum, NAME_None));
		ParamEnum->SetEnum(ScriptEnum);
		Param->SetValueProperty(ParamEnum);
		Param->SetPropertyFlags(CPF_Parm);
		Function->AddCppProperty(Param);
		auto* Return = new FOptionalProperty(Function, TEXT("ReturnValue"));
		auto* ReturnEnum = new FEnumProperty(Return, NAME_None);
		ReturnEnum->AddCppProperty(new FUInt64Property(ReturnEnum, NAME_None));
		ReturnEnum->SetEnum(NativeEnum);
		Return->SetValueProperty(ReturnEnum);
		Return->SetPropertyFlags(CPF_Parm | CPF_OutParm | CPF_ReturnParm);
		Function->AddCppProperty(Return);
		Function->StaticLink(true);

		FStructOnScope Frame(Function);
		uint8* Params = Frame.GetStructMemory();
		uint8* ParamData = Param->ContainerPtrToValuePtr<uint8>(Params);
		uint8* ReturnData = Return->ContainerPtrToValuePtr<uint8>(Params);
		TestFalse(TEXT("Legacy Int32 cannot write an unknown script variant"),
			RurealBindTestSupport::TestSetParamOptionalNumber(Params, Function, 0, IntKind, Unknown));
		for (const uint32 Kind : {EnumKind, IntKind, ByteKind})
		{
			TestFalse(TEXT("Number cannot write a wide-backed enum via any enum selector"),
				RurealBindTestSupport::TestSetReturnOptionalNumber(ReturnData, Function, Kind, Unknown));
			TestTrue(TEXT("Number sees wide enum storage even when unset or using a narrow selector"),
				FMath::IsNaN(ValueCodecNs::LegacyBridge::ReadNumber(Return, ReturnData, Kind)));
		}
		TestFalse(TEXT("Invalid engine writes leave the return unset"), Return->IsSet(ReturnData));

		Rureal::Interop::FRsScriptValue Value{};
		Value.Kind = EnumKind;
		Value.Bits = Unknown;
		TestFalse(TEXT("Erased call writer rejects unknown script variant"), ApplyScriptValue(Param, ParamData, &Value));
		TestFalse(TEXT("Erased container writer rejects unknown script variant"), ApplyScriptValue(Param, ParamData, Value));
		TestFalse(TEXT("Invalid script writes leave the parameter unset"), Param->IsSet(ParamData));
		Value.Bits = static_cast<uint64>(Declared);
		TestTrue(TEXT("Erased container writer accepts a declared signed variant"), ApplyScriptValue(Param, ParamData, Value));
		TestFalse(TEXT("Reject overflow that would narrow to the declared value"),
			ValueCodecNs::LegacyBridge::WriteBits(Param, ParamData, EnumKind, static_cast<uint32>(Declared)));
		TestTrue(TEXT("Fixture includes UE's generated MAX"), ScriptEnum->GetMaxEnumValue() > 0);
		TestFalse(TEXT("Reject UE's generated MAX, which is not a script variant"),
			ValueCodecNs::LegacyBridge::WriteBits(Param, ParamData, EnumKind, static_cast<uint64>(ScriptEnum->GetMaxEnumValue())));
		TestEqual(TEXT("Rejected writes preserve the declared value"), ValueCodecNs::LegacyBridge::ReadBits(Param, ParamData, EnumKind), Value.Bits);

		constexpr uint64 WideUnknown = 0xfedcba9876543210ull;
		Value.Bits = WideUnknown;
		TestTrue(TEXT("Native enum accepts a full-width unknown payload"), ApplyScriptValue(Return, ReturnData, &Value));
		TestEqual(TEXT("Native enum preserves the unknown payload"), ValueCodecNs::LegacyBridge::ReadBits(Return, ReturnData, EnumKind), WideUnknown);
		TestFalse(TEXT("Number cannot replace a set wide native enum with a safe integer"),
			RurealBindTestSupport::TestSetReturnOptionalNumber(ReturnData, Function, IntKind, Unknown));
		TestEqual(TEXT("Rejected Number preserves the wide native enum"), ValueCodecNs::LegacyBridge::ReadBits(Return, ReturnData, EnumKind), WideUnknown);

		UFunction* ByteFunction = NewObject<UFunction>(GetTransientPackage());
		auto* ByteEnum = new FByteProperty(ByteFunction, TEXT("ByteEnum"));
		ByteEnum->Enum = NativeEnum;
		ByteEnum->SetPropertyFlags(CPF_Parm);
		ByteFunction->AddCppProperty(ByteEnum);
		ByteFunction->StaticLink(true);
		FStructOnScope ByteFrame(ByteFunction);
		uint8* ByteData = ByteEnum->ContainerPtrToValuePtr<uint8>(ByteFrame.GetStructMemory());
		TestTrue(TEXT("Legacy byte selector preserves unknown engine bytes"), ValueCodecNs::LegacyBridge::WriteNumber(ByteEnum, ByteData, ByteKind, Unknown));
		TestEqual(TEXT("Number can read an unknown narrow native enum"), ValueCodecNs::LegacyBridge::ReadNumber(ByteEnum, ByteData, EnumKind), static_cast<double>(Unknown));
		TestFalse(TEXT("Narrow native enum rejects fractional Number"), ValueCodecNs::LegacyBridge::WriteNumber(ByteEnum, ByteData, EnumKind, 1.25));
		TestFalse(TEXT("Narrow native enum rejects nonfinite Number"),
			ValueCodecNs::LegacyBridge::WriteNumber(ByteEnum, ByteData, EnumKind, std::numeric_limits<double>::infinity()));
		TestFalse(TEXT("Byte enum rejects overflowing Bits"), ValueCodecNs::LegacyBridge::WriteBits(ByteEnum, ByteData, EnumKind, 256));
		TestFalse(TEXT("Byte enum rejects negative Number"), ValueCodecNs::LegacyBridge::WriteNumber(ByteEnum, ByteData, EnumKind, -1.0));
		TestEqual(TEXT("Rejected byte writes preserve the unknown value"), ByteEnum->GetPropertyValue(ByteData), static_cast<uint8>(Unknown));
		ByteEnum->Enum = nullptr;
		TestFalse(TEXT("Enum selector cannot write a plain byte"), ValueCodecNs::LegacyBridge::WriteBits(ByteEnum, ByteData, EnumKind, 0));
		return true;
	}

	IMPLEMENT_SIMPLE_AUTOMATION_TEST(FRsParamOptionalObjectCheckedTest, "Rureal.Interop.ParamOptionalObjectChecked",
		EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

	bool FRsParamOptionalObjectCheckedTest::RunTest(const FString& Parameters)
	{
		UFunction* Function = NewObject<UFunction>(GetTransientPackage());
		const auto MakeOptional = [Function](const TCHAR* Name, auto MakeInner)
		{
			auto* Optional = new FOptionalProperty(Function, FName(Name));
			Optional->SetPropertyFlags(CPF_Parm);
			Optional->SetValueProperty(MakeInner(Optional));
			Function->AddCppProperty(Optional);
			return Optional;
		};
		const auto MakeObject = [](FOptionalProperty* Owner)
		{
			auto* Inner = new FObjectProperty(Owner, NAME_None);
			Inner->PropertyClass = UObject::StaticClass();
			return Inner;
		};
		auto* ObjectSlot = MakeOptional(TEXT("Object"), MakeObject);
		auto* IntrusiveSlot = MakeOptional(TEXT("Intrusive"), [&](FOptionalProperty* Owner)
		{
			auto* Inner = MakeObject(Owner);
			Inner->SetPropertyFlags(CPF_NonNullable);
			return Inner;
		});
		auto* ClassSlot = MakeOptional(TEXT("Class"), [](FOptionalProperty* Owner)
		{
			auto* Inner = new FClassProperty(Owner, NAME_None);
			Inner->PropertyClass = UClass::StaticClass();
			Inner->SetMetaClass(UObject::StaticClass());
			return Inner;
		});
		auto* InterfaceSlot = MakeOptional(TEXT("Interface"), [](FOptionalProperty* Owner)
		{
			auto* Inner = new FInterfaceProperty(Owner, NAME_None);
			Inner->SetInterfaceClass(UInterface_AssetUserData::StaticClass());
			return Inner;
		});
		auto* WeakSlot = MakeOptional(TEXT("Weak"), [](FOptionalProperty* Owner)
		{
			auto* Inner = new FWeakObjectProperty(Owner, NAME_None);
			Inner->PropertyClass = UObject::StaticClass();
			return Inner;
		});
		auto* LazySlot = MakeOptional(TEXT("Lazy"), [](FOptionalProperty* Owner)
		{
			auto* Inner = new FLazyObjectProperty(Owner, NAME_None);
			Inner->PropertyClass = UObject::StaticClass();
			return Inner;
		});
		auto* SoftSlot = MakeOptional(TEXT("Soft"), [](FOptionalProperty* Owner)
		{
			auto* Inner = new FSoftObjectProperty(Owner, NAME_None);
			Inner->PropertyClass = UObject::StaticClass();
			return Inner;
		});
		auto* PlainSlot = new FObjectProperty(Function, FName(TEXT("Plain")));
		PlainSlot->PropertyClass = UObject::StaticClass();
		PlainSlot->SetPropertyFlags(CPF_Parm);
		Function->AddCppProperty(PlainSlot);
		Function->StaticLink(true);

		TMap<const FProperty*, int32> Indices;
		for (TFieldIterator<FProperty> It(Function); It; ++It)
		{
			const int32 Index = Indices.Num();
			Indices.Add(*It, Index);
		}
		FStructOnScope Frame(Function);
		uint8* Params = Frame.GetStructMemory();
		using EKind = Rureal::Interop::EScriptTypeKind;
		constexpr uint64 Unchanged = MAX_uint64;
		const auto CheckRead = [&](const FString& Label, const FProperty* Slot, EKind Kind, int32 Status, uint64 Id = MAX_uint64)
		{
			uint64 OutId = Unchanged;
			TestEqual(Label, RurealBindTestSupport::TestGetParamOptionalObjectChecked(Params, Function, Indices.FindChecked(Slot), static_cast<uint32>(Kind), &OutId), Status);
			TestEqual(Label + TEXT(": output"), OutId, Id);
		};
		const auto MarkSet = [Params](const FOptionalProperty* Slot)
		{
			return Slot->MarkSetAndGetInitializedValuePointerToReplace(Slot->ContainerPtrToValuePtr<uint8>(Params));
		};
		struct FSlot
		{
			FOptionalProperty* Property;
			EKind Kind;
		};
		const FSlot Slots[] = {{ObjectSlot, EKind::Object}, {ClassSlot, EKind::Class}, {InterfaceSlot, EKind::Interface},
			{WeakSlot, EKind::WeakObject}, {LazySlot, EKind::LazyObject}};
		for (const FSlot& Slot : Slots)
		{
			const FString Name = Slot.Property->GetName();
			TestFalse(Name + TEXT(": nullable storage is not intrusive"), Slot.Property->GetValueProperty()->HasIntrusiveUnsetOptionalState());
			CheckRead(Name + TEXT(": unset"), Slot.Property, Slot.Kind, 0);
			for (const FSlot& Other : Slots)
			{
				if (Other.Kind != Slot.Kind)
				{
					CheckRead(Name + TEXT(": wrong kind while unset"), Slot.Property, Other.Kind, -1);
				}
			}
			MarkSet(Slot.Property);
			CheckRead(Name + TEXT(": set null"), Slot.Property, Slot.Kind, 1, 0);
		}
		CheckRead(TEXT("Soft slot is not a hard reference"), SoftSlot, EKind::Object, -1);
		CheckRead(TEXT("Soft selector is not supported by the object reader"), SoftSlot, EKind::SoftObject, -1);
		CheckRead(TEXT("Plain object is not Optional"), PlainSlot, EKind::Object, -1);
		CheckRead(TEXT("Unknown selector"), ObjectSlot, static_cast<EKind>(MAX_uint32), -1);
		CheckRead(TEXT("Class is not Object even when set"), ClassSlot, EKind::Object, -1);

		UObject* Target = NewObject<USceneComponent>(GetTransientPackage());
		UClass* Class = USceneComponent::StaticClass();
		USceneComponent* InterfaceTarget = NewObject<USceneComponent>(GetTransientPackage());
		for (const FSlot& Slot : Slots)
		{
			void* Value = MarkSet(Slot.Property);
			UObject* Expected = Target;
			if (Slot.Kind == EKind::Interface)
			{
				Expected = InterfaceTarget;
				FScriptInterface Interface;
				Interface.SetObject(InterfaceTarget);
				// Exercise an object half with no native pointer, as for a Blueprint-only interface.
				CastFieldChecked<FInterfaceProperty>(Slot.Property->GetValueProperty())->SetPropertyValue(Value, Interface);
			}
			else
			{
				if (Slot.Kind == EKind::Class)
				{
					Expected = Class;
				}
				CastFieldChecked<FObjectPropertyBase>(Slot.Property->GetValueProperty())->SetObjectPropertyValue(Value, Expected);
			}
			CheckRead(Slot.Property->GetName() + TEXT(": live target"), Slot.Property, Slot.Kind, 1, Rureal::Interop::MakeObjectId(Expected));
		}

		TestTrue(TEXT("Non-nullable object storage is intrusive"), IntrusiveSlot->GetValueProperty()->HasIntrusiveUnsetOptionalState());
		CheckRead(TEXT("Intrusive null is None, not Some(0)"), IntrusiveSlot, EKind::Object, 0);
		CastFieldChecked<FObjectProperty>(IntrusiveSlot->GetValueProperty())->SetObjectPropertyValue(MarkSet(IntrusiveSlot), Target);
		CheckRead(TEXT("Intrusive live target"), IntrusiveSlot, EKind::Object, 1, Rureal::Interop::MakeObjectId(Target));
		IntrusiveSlot->MarkUnset(IntrusiveSlot->ContainerPtrToValuePtr<uint8>(Params));
		CheckRead(TEXT("Intrusive reset"), IntrusiveSlot, EKind::Object, 0);

		Target->MarkAsGarbage();
		CheckRead(TEXT("Invalid strong target fails"), ObjectSlot, EKind::Object, -1);
		CheckRead(TEXT("Stale weak is still Some(null)"), WeakSlot, EKind::WeakObject, 1, 0);
		CheckRead(TEXT("Stale lazy is still Some(null)"), LazySlot, EKind::LazyObject, 1, 0);
		Target->ClearGarbage();
		FLazyObjectPtr Pending;
		Pending = FUniqueObjectGuid(FGuid::NewGuid());
		CastFieldChecked<FLazyObjectProperty>(LazySlot->GetValueProperty())->SetPropertyValue(MarkSet(LazySlot), Pending);
		CheckRead(TEXT("Unresolved lazy GUID is not an object ID"), LazySlot, EKind::LazyObject, 1, 0);

		const int32 ObjectIndex = Indices.FindChecked(ObjectSlot);
		const uint32 ObjectKind = static_cast<uint32>(EKind::Object);
		uint64 OutId = Unchanged;
		TestEqual(TEXT("Null frame"), RurealBindTestSupport::TestGetParamOptionalObjectChecked(nullptr, Function, ObjectIndex, ObjectKind, &OutId), -1);
		TestEqual(TEXT("Null function"), RurealBindTestSupport::TestGetParamOptionalObjectChecked(Params, nullptr, ObjectIndex, ObjectKind, &OutId), -1);
		TestEqual(TEXT("Negative index"), RurealBindTestSupport::TestGetParamOptionalObjectChecked(Params, Function, INDEX_NONE, ObjectKind, &OutId), -1);
		TestEqual(TEXT("Missing parameter"), RurealBindTestSupport::TestGetParamOptionalObjectChecked(Params, Function, Indices.Num(), ObjectKind, &OutId), -1);
		TestEqual(TEXT("Null output"), RurealBindTestSupport::TestGetParamOptionalObjectChecked(Params, Function, ObjectIndex, ObjectKind, nullptr), -1);
		TestEqual(TEXT("Off game thread"), Async(EAsyncExecution::Thread, [&]()
		{
			return RurealBindTestSupport::TestGetParamOptionalObjectChecked(Params, Function, ObjectIndex, ObjectKind, &OutId);
		}).Get(), -1);
		TestEqual(TEXT("Invalid calls leave output untouched"), OutId, Unchanged);
		return true;
	}

	IMPLEMENT_SIMPLE_AUTOMATION_TEST(FRsParamOptionalTextCheckedTest, "Rureal.Interop.ParamOptionalTextChecked",
		EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

	bool FRsParamOptionalTextCheckedTest::RunTest(const FString& Parameters)
	{
		UFunction* Function = NewObject<UFunction>(GetTransientPackage());
		const auto MakeOptional = [Function](const TCHAR* Name)
		{
			auto* Optional = new FOptionalProperty(Function, FName(Name));
			Optional->SetPropertyFlags(CPF_Parm);
			Function->AddCppProperty(Optional);
			return Optional;
		};
		auto* String = MakeOptional(TEXT("String"));
		auto* StringValue = new FStrProperty(String, NAME_None);
		String->SetValueProperty(StringValue);
		auto* Name = MakeOptional(TEXT("Name"));
		auto* NameValue = new FNameProperty(Name, NAME_None);
		Name->SetValueProperty(NameValue);
		auto* Text = MakeOptional(TEXT("Text"));
		auto* TextValue = new FTextProperty(Text, NAME_None);
		Text->SetValueProperty(TextValue);
		auto* Utf8 = MakeOptional(TEXT("Utf8"));
		auto* Utf8Value = new FUtf8StrProperty(Utf8, NAME_None);
		Utf8->SetValueProperty(Utf8Value);
		auto* SoftObject = MakeOptional(TEXT("SoftObject"));
		auto* SoftObjectValue = new FSoftObjectProperty(SoftObject, NAME_None);
		SoftObjectValue->PropertyClass = UObject::StaticClass();
		SoftObject->SetValueProperty(SoftObjectValue);
		auto* SoftClass = MakeOptional(TEXT("SoftClass"));
		auto* SoftClassValue = new FSoftClassProperty(SoftClass, NAME_None);
		SoftClassValue->PropertyClass = UClass::StaticClass();
		SoftClassValue->SetMetaClass(UObject::StaticClass());
		SoftClass->SetValueProperty(SoftClassValue);
		auto* Plain = new FStrProperty(Function, FName(TEXT("Plain")));
		Plain->SetPropertyFlags(CPF_Parm);
		Function->AddCppProperty(Plain);
		Function->StaticLink(true);

		TMap<const FProperty*, int32> Indices;
		for (TFieldIterator<FProperty> It(Function); It; ++It)
		{
			const int32 Index = Indices.Num();
			Indices.Add(*It, Index);
		}
		FStructOnScope Frame(Function);
		uint8* Params = Frame.GetStructMemory();
		using EKind = Rureal::Interop::EScriptTypeKind;
		const auto Read = [&](const FProperty* Slot, EKind Kind, ANSICHAR* Out, int32 Capacity, int32* Length)
		{
			return RurealBindTestSupport::TestGetParamOptionalTextChecked(Params, Function, Indices.FindChecked(Slot), static_cast<uint32>(Kind), Out, Capacity, Length);
		};
		const auto CheckProbe = [&](const TCHAR* Label, const FProperty* Slot, EKind Kind, int32 Status, int32 ExpectedLength)
		{
			int32 Length = -42;
			TestEqual(Label, Read(Slot, Kind, nullptr, 0, &Length), Status);
			TestEqual(TEXT("Probe byte count (unchanged unless set)"), Length, ExpectedLength);
		};
		const auto Set = [Params](FOptionalProperty* Slot)
		{
			return Slot->MarkSetAndGetInitializedValuePointerToReplace(Slot->ContainerPtrToValuePtr<uint8>(Params));
		};

		CheckProbe(TEXT("Unset string"), String, EKind::String, 0, -42);
		CheckProbe(TEXT("Unset name"), Name, EKind::Name, 0, -42);
		CheckProbe(TEXT("Unset text"), Text, EKind::Text, 0, -42);
		CheckProbe(TEXT("Unset UTF-8 string"), Utf8, EKind::Utf8String, 0, -42);
		CheckProbe(TEXT("Unset soft object"), SoftObject, EKind::SoftObject, 0, -42);
		CheckProbe(TEXT("Unset soft class"), SoftClass, EKind::SoftClass, 0, -42);
		CheckProbe(TEXT("Wrong kind is rejected even when unset"), String, EKind::Name, -1, -42);
		CheckProbe(TEXT("Non-text kind"), String, EKind::Int32, -1, -42);
		CheckProbe(TEXT("Plain string is not Optional"), Plain, EKind::String, -1, -42);
		CheckProbe(TEXT("Soft class is not a soft object slot"), SoftClass, EKind::SoftObject, -1, -42);
		CheckProbe(TEXT("Soft object is not a soft class slot"), SoftObject, EKind::SoftClass, -1, -42);
		int32 InvalidLength = -42;
		const uint32 StringKind = static_cast<uint32>(EKind::String);
		const int32 StringIndex = Indices.FindChecked(String);
		TestEqual(TEXT("Null frame"), RurealBindTestSupport::TestGetParamOptionalTextChecked(nullptr, Function, StringIndex, StringKind, nullptr, 0, &InvalidLength), -1);
		TestEqual(TEXT("Null function"), RurealBindTestSupport::TestGetParamOptionalTextChecked(Params, nullptr, StringIndex, StringKind, nullptr, 0, &InvalidLength), -1);
		TestEqual(TEXT("Invalid index"), RurealBindTestSupport::TestGetParamOptionalTextChecked(Params, Function, INDEX_NONE, StringKind, nullptr, 0, &InvalidLength), -1);
		TestEqual(TEXT("Null length pointer"), Read(String, EKind::String, nullptr, 0, nullptr), -1);
		TestEqual(TEXT("Nonzero probe capacity"), Read(String, EKind::String, nullptr, 1, &InvalidLength), -1);
		TestEqual(TEXT("Invalid reads leave length unchanged"), InvalidLength, -42);

		StringValue->SetPropertyValue(Set(String), FString());
		CheckProbe(TEXT("Set empty string"), String, EKind::String, 1, 0);
		CheckProbe(TEXT("Wrong kind is rejected even when set"), String, EKind::Text, -1, -42);
		ANSICHAR Buffer[128] = {'!'};
		int32 Length = -42;
		TestEqual(TEXT("Copy empty string"), Read(String, EKind::String, Buffer, 1, &Length), 1);
		TestEqual(TEXT("Empty byte count"), Length, 0);
		TestTrue(TEXT("Empty copy writes a terminator"), Buffer[0] == '\0');

		const FString LegacyText(TEXT("legacy-optional-value"));
		StringValue->SetPropertyValue(Set(String), LegacyText);
		ANSICHAR LegacyBuffer[128] = {};
		TestEqual(TEXT("Legacy Optional string read length"),
			RurealBindTestSupport::TestGetParamOptionalString(Params, Function, StringIndex, LegacyBuffer, UE_ARRAY_COUNT(LegacyBuffer)),
			LegacyText.Len());
		TestEqual(TEXT("Legacy Optional string read value"),
			FString(UTF8_TO_TCHAR(LegacyBuffer)), LegacyText);

		NameValue->SetPropertyValue(Set(Name), NAME_None);
		TestEqual(TEXT("Copy set NAME_None"), Read(Name, EKind::Name, Buffer, UE_ARRAY_COUNT(Buffer), &Length), 1);
		TestEqual(TEXT("Name retains UE spelling"), FString(UTF8_TO_TCHAR(Buffer)), FName(NAME_None).ToString());

		TextValue->SetPropertyValue(Set(Text), FText::GetEmpty());
		int32 FrameSize = -1;
		if (!TestEqual(TEXT("Probe set empty text"), Read(Text, EKind::Text, nullptr, 0, &FrameSize), 1)
			|| !TestTrue(TEXT("Frame fits the fixture buffer"), FrameSize > 0 && FrameSize < UE_ARRAY_COUNT(Buffer)))
		{
			return false;
		}
		Length = -42;
		Buffer[0] = '!';
		TestEqual(TEXT("Capacity must include the terminator"), Read(Text, EKind::Text, Buffer, FrameSize, &Length), -1);
		TestEqual(TEXT("Failed copy leaves length unchanged"), Length, -42);
		TestTrue(TEXT("Failed copy leaves bytes unchanged"), Buffer[0] == '!');
		TestEqual(TEXT("Copy the empty text frame"), Read(Text, EKind::Text, Buffer, UE_ARRAY_COUNT(Buffer), &Length), 1);
		FText Decoded;
		TestTrue(TEXT("Empty text is valid RFT2"), TryDecodeTextWire(Buffer, Decoded) && Decoded.IsEmpty());

		FString BadSource(TEXT("axb"));
		BadSource.GetCharArray()[1] = '\0';
		TextValue->SetPropertyValue(Set(Text), FText::FromString(BadSource));
		CheckProbe(TEXT("RFT2 serialization failure is not unset or empty"), Text, EKind::Text, -1, -42);

		Utf8Value->SetPropertyValue(Set(Utf8), FUtf8String());
		CheckProbe(TEXT("Set empty UTF-8 string"), Utf8, EKind::Utf8String, 1, 0);
		const ANSICHAR InvalidUtf8[] = {static_cast<ANSICHAR>(0xff), '\0'};
		Utf8Value->SetPropertyValue(Set(Utf8), FUtf8String(reinterpret_cast<const UTF8CHAR*>(InvalidUtf8)));
		TestEqual(TEXT("UTF-8 bytes are copied without transcoding"), Read(Utf8, EKind::Utf8String, Buffer, UE_ARRAY_COUNT(Buffer), &Length), 1);
		TestEqual(TEXT("Raw UTF-8 byte count"), Length, 1);
		TestTrue(TEXT("Invalid UTF-8 is preserved for Rust to reject"), static_cast<uint8>(Buffer[0]) == 0xff && Buffer[1] == '\0');

		const FString ObjectPath(TEXT("/Game/Fixtures.Object"));
		const FString ClassPath(TEXT("/Game/Fixtures.Class_C"));
		SoftObjectValue->SetPropertyValue(Set(SoftObject), FSoftObjectPtr(FSoftObjectPath(ObjectPath)));
		SoftClassValue->SetPropertyValue(Set(SoftClass), FSoftObjectPtr(FSoftObjectPath(ClassPath)));
		TestEqual(TEXT("Copy unresolved soft object"), Read(SoftObject, EKind::SoftObject, Buffer, UE_ARRAY_COUNT(Buffer), &Length), 1);
		TestEqual(TEXT("Soft object path"), FString(UTF8_TO_TCHAR(Buffer)), ObjectPath);
		TestEqual(TEXT("Copy unresolved soft class"), Read(SoftClass, EKind::SoftClass, Buffer, UE_ARRAY_COUNT(Buffer), &Length), 1);
		TestEqual(TEXT("Soft class path"), FString(UTF8_TO_TCHAR(Buffer)), ClassPath);
		return true;
	}

	IMPLEMENT_SIMPLE_AUTOMATION_TEST(FRsParamOptionalScalarCheckedTest, "Rureal.Interop.ParamOptionalScalarChecked",
		EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

	bool FRsParamOptionalScalarCheckedTest::RunTest(const FString& Parameters)
	{
		UEnum* Enum = StaticEnum<ECollisionChannel>();
		if (!TestNotNull(TEXT("Enum metadata for the byte-enum fixture"), Enum))
		{
			return false;
		}

		UFunction* Function = NewObject<UFunction>(GetTransientPackage());
		const auto MakeOptional = [Function](const TCHAR* Name)
		{
			auto* Optional = new FOptionalProperty(Function, FName(Name));
			Optional->SetPropertyFlags(CPF_Parm);
			Function->AddCppProperty(Optional);
			return Optional;
		};
		auto* Int = MakeOptional(TEXT("Int"));
		auto* IntValue = new FIntProperty(Int, NAME_None);
		Int->SetValueProperty(IntValue);
		auto* Float = MakeOptional(TEXT("Float"));
		Float->SetValueProperty(new FFloatProperty(Float, NAME_None));
		auto* Double = MakeOptional(TEXT("Double"));
		Double->SetValueProperty(new FDoubleProperty(Double, NAME_None));
		auto* Bool = MakeOptional(TEXT("Bool"));
		auto* BoolValue = new FBoolProperty(Bool, NAME_None);
		BoolValue->SetBoolSize(sizeof(uint8), false, 0x04);
		Bool->SetValueProperty(BoolValue);
		auto* ByteEnum = MakeOptional(TEXT("ByteEnum"));
		auto* ByteValue = new FByteProperty(ByteEnum, NAME_None);
		ByteValue->Enum = Enum;
		ByteEnum->SetValueProperty(ByteValue);
		Function->StaticLink(true);

		TMap<const FProperty*, int32> Indices;
		for (TFieldIterator<FProperty> It(Function); It; ++It)
		{
			const int32 Index = Indices.Num();
			Indices.Add(*It, Index);
		}

		FStructOnScope Frame(Function);
		uint8* Params = Frame.GetStructMemory();
		using EKind = Rureal::Interop::EScriptTypeKind;
		constexpr uint64 Sentinel = 0x123456789abcdef0ull;
		const auto Check = [&](const TCHAR* Label, const FOptionalProperty* Slot, EKind Kind, int32 Status, uint64 Expected)
		{
			uint64 Bits = Sentinel;
			TestEqual(Label, RurealBindTestSupport::TestGetParamOptionalScalarChecked(Params, Function, Indices.FindChecked(Slot), static_cast<uint32>(Kind), &Bits), Status);
			TestEqual(TEXT("Payload (unchanged unless Some)"), Bits, Expected);
		};
		const auto Set = [Params](FOptionalProperty* Slot)
		{
			return Slot->MarkSetAndGetInitializedValuePointerToReplace(Slot->ContainerPtrToValuePtr<uint8>(Params));
		};

		Check(TEXT("Valid unset int"), Int, EKind::Int32, 0, Sentinel);
		Check(TEXT("Unset int is not float"), Int, EKind::Float, -1, Sentinel);
		Check(TEXT("Unset byte enum is not uint8"), ByteEnum, EKind::UInt8, -1, Sentinel);
		IntValue->SetPropertyValue(Set(Int), 0);
		Check(TEXT("Valid int zero"), Int, EKind::Int32, 1, 0);
		Check(TEXT("Set int is not float"), Int, EKind::Float, -1, Sentinel);
		Check(TEXT("Set int is not uint32"), Int, EKind::UInt32, -1, Sentinel);
		IntValue->SetPropertyValue(Set(Int), -7);
		Check(TEXT("Negative int is sign-extended"), Int, EKind::Int32, 1, static_cast<uint64>(-7));

		auto* BoolData = static_cast<uint8*>(Set(Bool));
		*BoolData = 0x80; // A neighboring bit must not be read as true.
		Check(TEXT("Unset bit in a set Optional"), Bool, EKind::Bool, 1, 0);
		BoolValue->SetPropertyValue(BoolData, true);
		Check(TEXT("Set bit in a set Optional"), Bool, EKind::Bool, 1, 1);
		Check(TEXT("Bitfield bool is not uint8"), Bool, EKind::UInt8, -1, Sentinel);

		for (uint32 Payload : {0u, 0x80000000u, 0x7f800000u, 0x7f800001u, 0x7fc12345u})
		{
			FMemory::Memcpy(Set(Float), &Payload, sizeof(Payload));
			Check(TEXT("Preserve float bits"), Float, EKind::Float, 1, Payload);
		}
		for (uint64 Payload : {0ull, 0x8000000000000000ull, 0x7ff0000000000000ull, 0x7ff0000000000001ull, 0x7ff80123456789abull})
		{
			FMemory::Memcpy(Set(Double), &Payload, sizeof(Payload));
			Check(TEXT("Preserve double bits"), Double, EKind::Double, 1, Payload);
		}
		return true;
	}

	IMPLEMENT_SIMPLE_AUTOMATION_TEST(FRsParamOptionalEnumCheckedTest, "Rureal.Interop.ParamOptionalEnumChecked",
		EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

	bool FRsParamOptionalEnumCheckedTest::RunTest(const FString& Parameters)
	{
		UEnum* Enum = StaticEnum<ECollisionChannel>();
		if (!TestNotNull(TEXT("Enum metadata for the fixture"), Enum))
		{
			return false;
		}

		UFunction* Function = NewObject<UFunction>(GetTransientPackage());
		const auto AddParam = [Function](FProperty* Property)
		{
			Property->SetPropertyFlags(CPF_Parm);
			Function->AddCppProperty(Property);
		};
		const auto MakeOptional = [Function](const TCHAR* Name)
		{
			return new FOptionalProperty(Function, FName(Name));
		};
		const auto AttachEnum = [Enum](FOptionalProperty* Optional, FEnumProperty* Value, FNumericProperty* Storage)
		{
			Value->AddCppProperty(Storage);
			Value->SetEnum(Enum);
			Optional->SetValueProperty(Value);
		};

		auto* Signed = MakeOptional(TEXT("Signed"));
		auto* SignedEnum = new FEnumProperty(Signed, NAME_None);
		auto* SignedStorage = new FIntProperty(SignedEnum, NAME_None);
		AttachEnum(Signed, SignedEnum, SignedStorage);
		auto* Byte = MakeOptional(TEXT("Byte"));
		auto* ByteEnum = new FEnumProperty(Byte, NAME_None);
		auto* ByteStorage = new FByteProperty(ByteEnum, NAME_None);
		AttachEnum(Byte, ByteEnum, ByteStorage);
		auto* Unsigned = MakeOptional(TEXT("Unsigned"));
		auto* UnsignedEnum = new FEnumProperty(Unsigned, NAME_None);
		AttachEnum(Unsigned, UnsignedEnum, new FUInt32Property(UnsignedEnum, NAME_None));
		auto* Wide = MakeOptional(TEXT("Wide"));
		auto* WideEnum = new FEnumProperty(Wide, NAME_None);
		AttachEnum(Wide, WideEnum, new FInt64Property(WideEnum, NAME_None));
		auto* OptionalInt = MakeOptional(TEXT("OptionalInt"));
		auto* IntStorage = new FIntProperty(OptionalInt, NAME_None);
		OptionalInt->SetValueProperty(IntStorage);
		auto* Plain = new FIntProperty(Function, TEXT("Plain"));
		AddParam(Signed);
		AddParam(Byte);
		AddParam(Unsigned);
		AddParam(Wide);
		AddParam(OptionalInt);
		AddParam(Plain);
		Function->StaticLink(true);

		TMap<const FProperty*, int32> Indices;
		for (TFieldIterator<FProperty> It(Function); It; ++It)
		{
			const int32 Index = Indices.Num();
			Indices.Add(*It, Index);
		}

		FStructOnScope Frame(Function);
		uint8* Params = Frame.GetStructMemory();
		uint8* Data = Signed->ContainerPtrToValuePtr<uint8>(Params);
		const int32 Index = Indices.FindChecked(Signed);
		constexpr uint64 Sentinel = 0x123456789abcdef0ull;
		uint64 Bits = Sentinel;
		TestEqual(TEXT("Valid unset enum"), RurealBindTestSupport::TestGetParamOptionalEnumChecked(Params, Function, Index, &Bits), 0);
		TestEqual(TEXT("Unset leaves Out untouched"), Bits, Sentinel);
		TestFalse(TEXT("Unset read leaves the Optional unset"), Signed->IsSet(Data));

		for (int32 Raw : {0, -7, MAX_int32})
		{
			SignedStorage->SetPropertyValue(Signed->MarkSetAndGetInitializedValuePointerToReplace(Data), Raw);
			Bits = Sentinel;
			TestEqual(TEXT("Set enum"), RurealBindTestSupport::TestGetParamOptionalEnumChecked(Params, Function, Index, &Bits), 1);
			TestEqual(TEXT("Read transports the exact signed payload even if not a known discriminant"),
				Bits, static_cast<uint64>(static_cast<int64>(Raw)));
		}

		uint8* ByteData = Byte->ContainerPtrToValuePtr<uint8>(Params);
		const int32 ByteIndex = Indices.FindChecked(Byte);
		Bits = Sentinel;
		TestEqual(TEXT("Valid unset byte enum"), RurealBindTestSupport::TestGetParamOptionalEnumChecked(Params, Function, ByteIndex, &Bits), 0);
		TestEqual(TEXT("Unset byte leaves Out untouched"), Bits, Sentinel);
		for (uint8 Raw : {uint8{0}, uint8{7}, uint8{MAX_uint8}})
		{
			ByteStorage->SetPropertyValue(Byte->MarkSetAndGetInitializedValuePointerToReplace(ByteData), Raw);
			Bits = Sentinel;
			TestEqual(TEXT("Set byte enum"), RurealBindTestSupport::TestGetParamOptionalEnumChecked(Params, Function, ByteIndex, &Bits), 1);
			TestEqual(TEXT("Read transports the exact byte payload"), Bits, static_cast<uint64>(Raw));
		}

		const auto Reject = [&](const TCHAR* Label, int32 BadIndex)
		{
			Bits = Sentinel;
			TestEqual(Label, RurealBindTestSupport::TestGetParamOptionalEnumChecked(Params, Function, BadIndex, &Bits), -1);
			TestEqual(TEXT("Failure leaves Out untouched"), Bits, Sentinel);
		};
		Reject(TEXT("Unset Optional<int32> is not an enum"), Indices.FindChecked(OptionalInt));
		IntStorage->SetPropertyValue(OptionalInt->MarkSetAndGetInitializedValuePointerToReplace(
			OptionalInt->ContainerPtrToValuePtr<uint8>(Params)), 0);
		Reject(TEXT("Set Optional<int32> zero is not an enum"), Indices.FindChecked(OptionalInt));
		Reject(TEXT("Unset enum with unsigned storage"), Indices.FindChecked(Unsigned));
		Reject(TEXT("Unset enum with wide storage"), Indices.FindChecked(Wide));
		Reject(TEXT("Non-optional parameter"), Indices.FindChecked(Plain));
		Reject(TEXT("Negative index"), -1);
		Reject(TEXT("Missing index"), Indices.Num());
		TestEqual(TEXT("Null frame"), RurealBindTestSupport::TestGetParamOptionalEnumChecked(nullptr, Function, Index, &Bits), -1);
		TestEqual(TEXT("Null function"), RurealBindTestSupport::TestGetParamOptionalEnumChecked(Params, nullptr, Index, &Bits), -1);
		TestEqual(TEXT("Null output"), RurealBindTestSupport::TestGetParamOptionalEnumChecked(Params, Function, Index, nullptr), -1);
		TestEqual(TEXT("Valid slot rejected off the game thread"), Async(EAsyncExecution::Thread, [&]()
		{
			return RurealBindTestSupport::TestGetParamOptionalEnumChecked(Params, Function, Index, &Bits);
		}).Get(), -1);
		TestEqual(TEXT("Invalid calls leave Out untouched"), Bits, Sentinel);
		return true;
	}


	IMPLEMENT_SIMPLE_AUTOMATION_TEST(FRsParamOptionalStateCheckedTest, "Rureal.Interop.ParamOptionalStateChecked",
		EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

	bool FRsParamOptionalStateCheckedTest::RunTest(const FString& Parameters)
	{
		UFunction* Function = NewObject<UFunction>(GetTransientPackage());
		const auto MakeOptional = [](FFieldVariant Owner, FName Name)
		{
			auto* Optional = new FOptionalProperty(Owner, Name);
			Optional->SetValueProperty(new FIntProperty(Optional, NAME_None));
			return Optional;
		};
		const auto AddParam = [Function](FProperty* Property)
		{
			Property->SetPropertyFlags(CPF_Parm);
			Function->AddCppProperty(Property);
		};

		auto* Top = MakeOptional(Function, FName(TEXT("Top")));
		auto* Array = new FArrayProperty(Function, TEXT("Array"));
		auto* ArrayElement = MakeOptional(Array, NAME_None);
		Array->AddCppProperty(ArrayElement);
		auto* Map = new FMapProperty(Function, TEXT("Map"));
		// An optional key makes the rejection independent of the slot's property type.
		auto* MapKey = MakeOptional(Map, NAME_None);
		MapKey->SetPropertyFlags(CPF_HasGetValueTypeHash);
		Map->AddCppProperty(MapKey);
		auto* MapValue = MakeOptional(Map, NAME_None);
		Map->AddCppProperty(MapValue);
		auto* Set = new FSetProperty(Function, TEXT("Set"));
		auto* SetElement = MakeOptional(Set, NAME_None);
		SetElement->SetPropertyFlags(CPF_HasGetValueTypeHash);
		Set->AddCppProperty(SetElement);
		auto* Plain = new FArrayProperty(Function, TEXT("Plain"));
		Plain->AddCppProperty(new FIntProperty(Plain, NAME_None));
		UEnum* Enum = StaticEnum<ECollisionEnabled::Type>();
		if (!TestNotNull(TEXT("Enum metadata for the byte-enum fixture"), Enum))
		{
			return false;
		}
		auto* ByteEnums = new FArrayProperty(Function, TEXT("ByteEnums"));
		auto* ByteEnum = new FByteProperty(ByteEnums, NAME_None);
		ByteEnum->Enum = Enum;
		ByteEnums->AddCppProperty(ByteEnum);
		auto* Floats = new FArrayProperty(Function, TEXT("Floats"));
		Floats->AddCppProperty(new FFloatProperty(Floats, NAME_None));
		auto* Doubles = new FArrayProperty(Function, TEXT("Doubles"));
		Doubles->AddCppProperty(new FDoubleProperty(Doubles, NAME_None));
		auto* Bools = new FArrayProperty(Function, TEXT("Bools"));
		auto* Bool = new FBoolProperty(Bools, NAME_None);
		Bool->SetBoolSize(sizeof(uint8), false, 0x04);
		Bools->AddCppProperty(Bool);
		AddParam(Top);
		AddParam(Array);
		AddParam(Map);
		AddParam(Set);
		AddParam(Plain);
		AddParam(ByteEnums);
		AddParam(Floats);
		AddParam(Doubles);
		AddParam(Bools);
		Function->StaticLink(true);

		// Resolve fixture indices in reflected order, independent of AddCppProperty insertion order.
		TMap<const FProperty*, int32> ParamIndices;
		for (TFieldIterator<FProperty> It(Function); It; ++It)
		{
			const int32 Index = ParamIndices.Num();
			ParamIndices.Add(*It, Index);
		}
		const int32 TopIndex = ParamIndices.FindChecked(Top);
		const int32 ArrayIndex = ParamIndices.FindChecked(Array);
		const int32 MapIndex = ParamIndices.FindChecked(Map);
		const int32 SetIndex = ParamIndices.FindChecked(Set);
		const int32 PlainIndex = ParamIndices.FindChecked(Plain);

		FStructOnScope Frame(Function);
		uint8* Params = Frame.GetStructMemory();
		FScriptArrayHelper ArrayHelper(Array, Array->ContainerPtrToValuePtr<uint8>(Params));
		FScriptMapHelper MapHelper(Map, Map->ContainerPtrToValuePtr<uint8>(Params));
		FScriptSetHelper SetHelper(Set, Set->ContainerPtrToValuePtr<uint8>(Params));
		FScriptArrayHelper PlainHelper(Plain, Plain->ContainerPtrToValuePtr<uint8>(Params));
		using EKind = Rureal::Interop::EScriptTypeKind;
		const auto CheckSchema = [&](int32 Index, uint32 Access, EKind Kind, bool bOptional)
		{
			return RurealBindTestSupport::TestCheckParamElementScalarSchema(Function, Index, static_cast<uint32>(Kind), Access, bOptional);
		};
		TestTrue(TEXT("Empty float array matches Float"), CheckSchema(ParamIndices.FindChecked(Floats), 0, EKind::Float, false));
		TestFalse(TEXT("Empty float array does not match Double"), CheckSchema(ParamIndices.FindChecked(Floats), 0, EKind::Double, false));
		TestTrue(TEXT("Empty byte-enum array matches Enum"), CheckSchema(ParamIndices.FindChecked(ByteEnums), 0, EKind::Enum, false));
		TestFalse(TEXT("Empty byte-enum array does not match UInt8"), CheckSchema(ParamIndices.FindChecked(ByteEnums), 0, EKind::UInt8, false));
		TestTrue(TEXT("Empty Optional map value matches Optional Int32"), CheckSchema(MapIndex, 2, EKind::Int32, true));
		TestTrue(TEXT("Empty Optional set matches Optional Int32"), CheckSchema(SetIndex, 3, EKind::Int32, true));
		TestFalse(TEXT("Empty Optional map key is not supported"), CheckSchema(MapIndex, 1, EKind::Int32, true));
		TestFalse(TEXT("Empty Optional set does not match plain Int32"), CheckSchema(SetIndex, 3, EKind::Int32, false));
		TestFalse(TEXT("Empty plain array does not match Optional Int32"), CheckSchema(PlainIndex, 0, EKind::Int32, true));
		TestFalse(TEXT("Scalar schema excludes text"), CheckSchema(PlainIndex, 0, EKind::String, false));
		TestFalse(TEXT("Array is not a set"), CheckSchema(PlainIndex, 3, EKind::Int32, false));
		ArrayHelper.AddValues(1);
		PlainHelper.AddValues(1);
		// Only logical-index reads are needed; the synthetic entries need no hash lookup.
		const int32 MapInternal = MapHelper.AddDefaultValue_Invalid_NeedsRehash();
		const int32 SetInternal = SetHelper.AddDefaultValue_Invalid_NeedsRehash();

		const auto CheckSlot = [&](const TCHAR* Label, int32 Index, int32 Entry, uint32 Access,
			FOptionalProperty* Optional, uint8* Data, int32 Payload)
		{
			TestEqual(FString(Label) + TEXT(": unset"), RurealBindTestSupport::TestGetParamOptionalStateChecked(Params, Function, Index, Entry, Access), 0);
			if (Access != 4)
			{
				TestTrue(FString(Label) + TEXT(": unset Optional matches Int32"), CheckSchema(Index, Access, EKind::Int32, true));
				TestFalse(FString(Label) + TEXT(": unset Optional does not match UInt32"), CheckSchema(Index, Access, EKind::UInt32, true));
			}
			TestFalse(FString(Label) + TEXT(": unset read did not mark the slot"), Optional->IsSet(Data));
			auto* Inner = CastFieldChecked<FIntProperty>(Optional->GetValueProperty());
			Inner->SetPropertyValue(Optional->MarkSetAndGetInitializedValuePointerToReplace(Data), Payload);
			TestEqual(FString(Label) + TEXT(": set"), RurealBindTestSupport::TestGetParamOptionalStateChecked(Params, Function, Index, Entry, Access), 1);
			if (TestTrue(FString(Label) + TEXT(": set read did not clear the slot"), Optional->IsSet(Data)))
			{
				TestEqual(FString(Label) + TEXT(": payload unchanged"), Inner->GetPropertyValue(Optional->GetValuePointerForRead(Data)), Payload);
			}
		};
		const auto CheckBits = [&](const TCHAR* Label, int32 Index, uint32 Access, EKind Kind, bool bSuccess, uint64 Expected = 0)
		{
			constexpr uint64 Sentinel = 0x1122334455667788ull;
			uint64 Bits = Sentinel;
			TestEqual(Label, RurealBindTestSupport::TestGetParamElementBitsCheckedV2(Params, Function, Index, 0, static_cast<uint32>(Kind), Access, &Bits), bSuccess);
			TestEqual(FString(Label) + TEXT(": bits"), Bits, bSuccess ? Expected : Sentinel);
		};
		CheckBits(TEXT("Unset array Optional has no payload"), ArrayIndex, 0, EKind::Int32, false);
		CheckSlot(TEXT("Top with zero payload"), TopIndex, INDEX_NONE, 4, Top, Top->ContainerPtrToValuePtr<uint8>(Params), 0);
		CheckSlot(TEXT("Array"), ArrayIndex, 0, 0, ArrayElement, ArrayHelper.GetRawPtr(0), 0);
		CheckSlot(TEXT("Map value"), MapIndex, 0, 2, MapValue, MapHelper.GetValuePtr(MapInternal), 23);
		CheckSlot(TEXT("Set"), SetIndex, 0, 3, SetElement, SetHelper.GetElementPtr(SetInternal), 41);
		CheckBits(TEXT("Plain zero"), PlainIndex, 0, EKind::Int32, true, 0);
		CheckBits(TEXT("Some zero"), ArrayIndex, 0, EKind::Int32, true, 0);
		CheckBits(TEXT("Some map value"), MapIndex, 2, EKind::Int32, true, 23);
		CheckBits(TEXT("Some set element"), SetIndex, 3, EKind::Int32, true, 41);
		CheckBits(TEXT("Signed is not unsigned"), PlainIndex, 0, EKind::UInt32, false);
		CheckBits(TEXT("Some int32 is not float"), ArrayIndex, 0, EKind::Float, false);
		CheckBits(TEXT("Some map int32 is not float"), MapIndex, 2, EKind::Float, false);
		CheckBits(TEXT("Some set int32 is not unsigned"), SetIndex, 3, EKind::UInt32, false);

		FScriptArrayHelper ByteEnumHelper(ByteEnums, ByteEnums->ContainerPtrToValuePtr<uint8>(Params));
		ByteEnumHelper.AddValues(1);
		const int32 ByteEnumIndex = ParamIndices.FindChecked(ByteEnums);
		CheckBits(TEXT("Byte enum is not uint8"), ByteEnumIndex, 0, EKind::UInt8, false);
		uint64 LegacyBits = 42;
		TestTrue(TEXT("The v1 key still reads a byte enum as uint8"), RurealBindTestSupport::TestGetParamElementBitsChecked(
			Params, Function, ByteEnumIndex, 0, static_cast<uint32>(EKind::UInt8), 0, &LegacyBits));
		TestEqual(TEXT("v1 byte-enum payload"), LegacyBits, uint64{0});

		const auto CheckFloatBits = [&](FArrayProperty* Property, EKind Kind, auto RawBits)
		{
			FScriptArrayHelper Helper(Property, Property->ContainerPtrToValuePtr<uint8>(Params));
			Helper.AddValues(1);
			const int32 Index = ParamIndices.FindChecked(Property);
			CheckBits(TEXT("Floating positive zero"), Index, 0, Kind, true, 0);
			FMemory::Memcpy(Helper.GetRawPtr(0), &RawBits, sizeof(RawBits));
			CheckBits(TEXT("Floating negative zero"), Index, 0, Kind, true, RawBits);
		};
		CheckFloatBits(Floats, EKind::Float, uint32{0x80000000u});
		CheckFloatBits(Doubles, EKind::Double, uint64{0x8000000000000000ull});
		CheckBits(TEXT("Double is not uint64"), ParamIndices.FindChecked(Doubles), 0, EKind::UInt64, false);

		FScriptArrayHelper BoolHelper(Bools, Bools->ContainerPtrToValuePtr<uint8>(Params));
		BoolHelper.AddValues(1);
		const int32 BoolIndex = ParamIndices.FindChecked(Bools);
		*BoolHelper.GetRawPtr(0) = 0x80;
		CheckBits(TEXT("Unrelated bool bit is not true"), BoolIndex, 0, EKind::Bool, true, 0);
		Bool->SetPropertyValue(BoolHelper.GetRawPtr(0), true);
		CheckBits(TEXT("Reflected bool bit is true"), BoolIndex, 0, EKind::Bool, true, 1);
		CheckBits(TEXT("Bool is not uint8"), BoolIndex, 0, EKind::UInt8, false);

		TestEqual(TEXT("Null frame"), RurealBindTestSupport::TestGetParamOptionalStateChecked(nullptr, Function, TopIndex, INDEX_NONE, 4), -1);
		TestEqual(TEXT("Null function"), RurealBindTestSupport::TestGetParamOptionalStateChecked(Params, nullptr, TopIndex, INDEX_NONE, 4), -1);
		TestEqual(TEXT("Negative parameter index"), RurealBindTestSupport::TestGetParamOptionalStateChecked(Params, Function, -1, INDEX_NONE, 4), -1);
		TestEqual(TEXT("Missing parameter"), RurealBindTestSupport::TestGetParamOptionalStateChecked(Params, Function, ParamIndices.Num(), INDEX_NONE, 4), -1);
		TestEqual(TEXT("Top-level access requires the sentinel"), RurealBindTestSupport::TestGetParamOptionalStateChecked(Params, Function, TopIndex, 0, 4), -1);
		TestEqual(TEXT("Array access rejects a negative index"), RurealBindTestSupport::TestGetParamOptionalStateChecked(Params, Function, ArrayIndex, -1, 0), -1);
		TestEqual(TEXT("Map access rejects a negative index"), RurealBindTestSupport::TestGetParamOptionalStateChecked(Params, Function, MapIndex, -1, 2), -1);
		TestEqual(TEXT("Set access rejects a negative index"), RurealBindTestSupport::TestGetParamOptionalStateChecked(Params, Function, SetIndex, -1, 3), -1);
		TestEqual(TEXT("Map keys are not supported"), RurealBindTestSupport::TestGetParamOptionalStateChecked(Params, Function, MapIndex, 0, 1), -1);
		TestEqual(TEXT("Unknown selector"), RurealBindTestSupport::TestGetParamOptionalStateChecked(Params, Function, TopIndex, 0, 5), -1);
		TestEqual(TEXT("Wrong container type"), RurealBindTestSupport::TestGetParamOptionalStateChecked(Params, Function, SetIndex, 0, 2), -1);
		TestEqual(TEXT("Non-optional top-level slot"), RurealBindTestSupport::TestGetParamOptionalStateChecked(Params, Function, ArrayIndex, INDEX_NONE, 4), -1);
		TestEqual(TEXT("Non-optional array element"), RurealBindTestSupport::TestGetParamOptionalStateChecked(Params, Function, PlainIndex, 0, 0), -1);
		TestEqual(TEXT("Array index out of range"), RurealBindTestSupport::TestGetParamOptionalStateChecked(Params, Function, ArrayIndex, 1, 0), -1);
		MapHelper.EmptyValues();
		SetHelper.EmptyElements();
		TestEqual(TEXT("Removed map entry"), RurealBindTestSupport::TestGetParamOptionalStateChecked(Params, Function, MapIndex, 0, 2), -1);
		TestEqual(TEXT("Removed set entry"), RurealBindTestSupport::TestGetParamOptionalStateChecked(Params, Function, SetIndex, 0, 3), -1);
		TestEqual(TEXT("Valid slot rejected off the game thread"), Async(EAsyncExecution::Thread, [=]()
		{
			return RurealBindTestSupport::TestGetParamOptionalStateChecked(Params, Function, TopIndex, INDEX_NONE, 4);
		}).Get(), -1);
		return true;
	}
#endif

	static bool ResolveParamElement(
		uint8* Params,
		void* FunctionPtr,
		int32 ParamIndex,
		int32 EntryIndex,
		uint32 Access,
		FProperty*& Property,
		uint8*& Data)
	{
		if (EntryIndex < 0)
		{
			return false;
		}

		UFunction* Function = static_cast<UFunction*>(FunctionPtr);
		switch (Access)
		{
		case 0: // Array
		{
			uint8* ArrayData = nullptr;
			FArrayProperty* Array = FindArrayParam(Params, Function, ParamIndex, ArrayData);
			if (Array == nullptr)
			{
				return false;
			}

			FScriptArrayHelper Helper(Array, ArrayData);
			if (!Helper.IsValidIndex(EntryIndex))
			{
				return false;
			}

			Property = Array->Inner;
			Data = Helper.GetRawPtr(EntryIndex);
			break;
		}
		case 1: // MapKey
		case 2: // MapValue
			if (!ResolveParamMapEntry(Params, Function, ParamIndex, EntryIndex, Access == 1, Property, Data))
			{
				return false;
			}
			break;
		case 3: // Set
			if (!ResolveParamSetElement(Params, Function, ParamIndex, EntryIndex, Property, Data))
			{
				return false;
			}
			break;
		default:
			return false;
		}

		return Property != nullptr && Data != nullptr;
	}

	// Resolve the reflected leaf without accessing container storage.
	static FProperty* FindParamElementSchema(const FProperty* Container, uint32 Access)
	{
		if (Container == nullptr || Container->ArrayDim != 1)
		{
			return nullptr;
		}

		switch (Access)
		{
		case 0: // Array
			if (const FArrayProperty* Array = CastField<FArrayProperty>(Container))
			{
				return Array->Inner;
			}
			break;
		case 1: // MapKey
		case 2: // MapValue
			if (const FMapProperty* Map = CastField<FMapProperty>(Container))
			{
				return Access == 1 ? Map->KeyProp : Map->ValueProp;
			}
			break;
		case 3: // Set
			if (const FSetProperty* Set = CastField<FSetProperty>(Container))
			{
				return Set->ElementProp;
			}
			break;
		default:
			break;
		}
		return nullptr;
	}

	// Resolve the exact Optional shape without inspecting a slot or accessing its payload.
	static const FProperty* FindParamElementSchemaLeaf(void* FunctionPtr, int32 ParamIndex, uint32 Access, bool bOptional)
	{
		if (!IsInGameThread() || FunctionPtr == nullptr || ParamIndex < 0 || (bOptional && Access == 1))
		{
			return nullptr;
		}
		const FProperty* Container = FindParamProperty(static_cast<UFunction*>(FunctionPtr), ParamIndex);
		const FProperty* Element = FindParamElementSchema(Container, Access);
		if (!bOptional)
		{
			return Element;
		}
		const FOptionalProperty* Optional = CastField<FOptionalProperty>(Element);
		return Optional != nullptr && Optional->ArrayDim == 1 ? Optional->GetValueProperty() : nullptr;
	}

	// EntryIndex == INDEX_NONE checks the schema (including empty containers) without reading a value.
	// Otherwise: -1 is failure, 0 is an unset Optional, 1 is a value (including a null reference).
	// Only status 1 writes OutId.

#if WITH_DEV_AUTOMATION_TESTS
	IMPLEMENT_SIMPLE_AUTOMATION_TEST(FRsParamElementObjectCheckedTest, "Rureal.Interop.ParamElementObjectChecked",
		EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

	bool FRsParamElementObjectCheckedTest::RunTest(const FString& Parameters)
	{
		(void)Parameters;
		using EKind = Rureal::Interop::EScriptTypeKind;
		UFunction* Function = NewObject<UFunction>(GetTransientPackage());
		auto* WeakArray = new FArrayProperty(Function, TEXT("WeakArray"));
		auto* Weak = new FWeakObjectProperty(WeakArray, NAME_None);
		Weak->PropertyClass = USceneComponent::StaticClass();
		WeakArray->AddCppProperty(Weak);
		WeakArray->SetPropertyFlags(CPF_Parm);
		Function->AddCppProperty(WeakArray);

		auto* LazyArray = new FArrayProperty(Function, TEXT("LazyArray"));
		auto* Lazy = new FLazyObjectProperty(LazyArray, NAME_None);
		Lazy->PropertyClass = USceneComponent::StaticClass();
		LazyArray->AddCppProperty(Lazy);
		LazyArray->SetPropertyFlags(CPF_Parm);
		Function->AddCppProperty(LazyArray);

		auto* ObjectSet = new FSetProperty(Function, TEXT("ObjectSet"));
		auto* Object = new FObjectProperty(ObjectSet, NAME_None);
		Object->PropertyClass = USceneComponent::StaticClass();
		Object->SetPropertyFlags(CPF_HasGetValueTypeHash);
		ObjectSet->AddCppProperty(Object);
		ObjectSet->SetPropertyFlags(CPF_Parm);
		Function->AddCppProperty(ObjectSet);
		Function->StaticLink(true);

		TMap<const FProperty*, int32> Indices;
		for (TFieldIterator<FProperty> It(Function); It; ++It)
		{
			const int32 Index = Indices.Num();
			Indices.Add(*It, Index);
		}
		FStructOnScope Frame(Function);
		uint8* Params = Frame.GetStructMemory();
		FScriptArrayHelper WeakValues(WeakArray, WeakArray->ContainerPtrToValuePtr<uint8>(Params));
		FScriptArrayHelper LazyValues(LazyArray, LazyArray->ContainerPtrToValuePtr<uint8>(Params));
		FScriptSetHelper Objects(ObjectSet, ObjectSet->ContainerPtrToValuePtr<uint8>(Params));
		USceneComponent* Target = NewObject<USceneComponent>();
		const uint64 TargetId = Rureal::Interop::MakeObjectId(Target);
		Weak->SetObjectPropertyValue(WeakValues.GetRawPtr(WeakValues.AddValue()), Target);
		Lazy->SetObjectPropertyValue(LazyValues.GetRawPtr(LazyValues.AddValue()), Target);
		Object->SetObjectPropertyValue(Objects.GetElementPtr(Objects.AddDefaultValue_Invalid_NeedsRehash()), Target);
		Objects.Rehash();

		const auto Check = [&](const TCHAR* Label, const FProperty* Container, int32 Entry, EKind Kind, uint32 Access,
			int32 Status, uint64 ExpectedId = MAX_uint64, bool bOptional = false)
		{
			uint64 Id = MAX_uint64;
			TestEqual(Label, RurealBindTestSupport::TestGetParamElementObjectChecked(Params, Function, Indices.FindChecked(Container), Entry,
				static_cast<uint32>(Kind), Access, bOptional, &Id), Status);
			TestEqual(FString(Label) + TEXT(": output ID"), Id, ExpectedId);
		};
		Check(TEXT("Live weak array entry"), WeakArray, 0, EKind::WeakObject, 0, 1, TargetId);
		Check(TEXT("Live lazy array entry"), LazyArray, 0, EKind::LazyObject, 0, 1, TargetId);
		Check(TEXT("Live object set entry"), ObjectSet, 0, EKind::Object, 3, 1, TargetId);
		Check(TEXT("Weak is not a strong object"), WeakArray, 0, EKind::Object, 0, -1);
		Check(TEXT("Plain entry is not Optional"), WeakArray, 0, EKind::WeakObject, 0, -1, MAX_uint64, true);
		Check(TEXT("Set cannot be read as a map"), ObjectSet, 0, EKind::Object, 2, -1);
		Check(TEXT("Array entry outside bounds"), WeakArray, 1, EKind::WeakObject, 0, -1);
		Check(TEXT("Set entry outside bounds"), ObjectSet, 1, EKind::Object, 3, -1);
		Check(TEXT("Soft selector not admitted by the ID reader"), ObjectSet, 0, EKind::SoftObject, 3, -1);
		Check(TEXT("Interface selector not admitted for reverse elements"), ObjectSet, 0, EKind::Interface, 3, -1);

		Target->MarkAsGarbage();
		Check(TEXT("Stale weak target reads as null"), WeakArray, 0, EKind::WeakObject, 0, 1, 0);
		Check(TEXT("Stale lazy target reads as null"), LazyArray, 0, EKind::LazyObject, 0, 1, 0);
		Check(TEXT("Invalid strong target is rejected"), ObjectSet, 0, EKind::Object, 3, -1);
		Target->ClearGarbage();
		FLazyObjectPtr Pending;
		Pending = FUniqueObjectGuid(FGuid::NewGuid());
		Lazy->SetPropertyValue(LazyValues.GetRawPtr(0), Pending);
		Check(TEXT("Unresolved lazy GUID reads as null"), LazyArray, 0, EKind::LazyObject, 0, 1, 0);
		return true;
	}
#endif


	// Returns the payload byte length (excluding NUL) or -1 without copying on failure.
	// Probe with (nullptr, 0); a copy requires room for the terminator even for empty text.


	static bool IsExactParamElementEnumProperty(const FProperty* Property)
	{
		return ValueCodecNs::PropertyMatchesEnumProperty(Property);
	}


#if WITH_DEV_AUTOMATION_TESTS
	IMPLEMENT_SIMPLE_AUTOMATION_TEST(FRsParamElementTextCheckedTest, "Rureal.Interop.ParamElementTextChecked",
		EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

	bool FRsParamElementTextCheckedTest::RunTest(const FString& Parameters)
	{
		using EKind = Rureal::Interop::EScriptTypeKind;
		UFunction* Function = NewObject<UFunction>(GetTransientPackage());
		auto* Map = new FMapProperty(Function, TEXT("Map"));
		auto* Key = new FStrProperty(Map, NAME_None);
		Key->SetPropertyFlags(CPF_HasGetValueTypeHash);
		Map->AddCppProperty(Key);
		auto* Optional = new FOptionalProperty(Map, NAME_None);
		auto* Inner = new FStrProperty(Optional, NAME_None);
		Optional->SetValueProperty(Inner);
		Map->AddCppProperty(Optional);
		Map->SetPropertyFlags(CPF_Parm);
		Function->AddCppProperty(Map);
		Function->StaticLink(true);

		FStructOnScope Frame(Function);
		uint8* Params = Frame.GetStructMemory();
		FScriptMapHelper Helper(Map, Map->ContainerPtrToValuePtr<uint8>(Params));
		const auto CheckSchema = [&](uint32 Access, EKind Kind, bool bOptional)
		{
			return RurealBindTestSupport::TestCheckParamElementTextSchema(Function, 0, static_cast<uint32>(Kind), Access, bOptional);
		};
		TestTrue(TEXT("Empty map has a string key schema"), CheckSchema(1, EKind::String, false));
		TestTrue(TEXT("Empty map has an Optional string value schema"), CheckSchema(2, EKind::String, true));
		TestFalse(TEXT("Empty map key is not a name"), CheckSchema(1, EKind::Name, false));
		TestFalse(TEXT("Empty map value still requires Optional"), CheckSchema(2, EKind::String, false));
		TestFalse(TEXT("Empty Optional string is not Optional FText"), CheckSchema(2, EKind::Text, true));
		TestFalse(TEXT("Optional map keys are unsupported"), CheckSchema(1, EKind::String, true));
		TestFalse(TEXT("Map schema is not an array schema"), CheckSchema(0, EKind::String, false));
		const int32 Internal = Helper.AddDefaultValue_Invalid_NeedsRehash();
		Key->SetPropertyValue(Helper.GetKeyPtr(Internal), FString(TEXT("key")));
		Helper.Rehash();
		const auto Read = [&](uint32 Access, EKind Kind, ANSICHAR* Out, int32 Capacity, int32 Entry = 0)
		{
			return RurealBindTestSupport::TestGetParamElementTextChecked(Params, Function, 0, Entry, static_cast<uint32>(Kind), Access, Out, Capacity);
		};
		ANSICHAR Buffer[4] = {'!', '!', '!', '!'};
		TestEqual(TEXT("Key length excludes terminator"), Read(1, EKind::String, nullptr, 0), 3);
		TestEqual(TEXT("Short copy rejected"), Read(1, EKind::String, Buffer, 3), -1);
		TestEqual(TEXT("Short copy leaves bytes untouched"), FMemory::Memcmp(Buffer, "!!!!", 4), 0);
		TestEqual(TEXT("String is not a name"), Read(1, EKind::Name, Buffer, 4), -1);
		TestEqual(TEXT("Map cannot be read as array"), Read(0, EKind::String, Buffer, 4), -1);
		TestEqual(TEXT("Missing logical entry"), Read(1, EKind::String, Buffer, 4, 1), -1);
		TestEqual(TEXT("Key copied"), Read(1, EKind::String, Buffer, 4), 3);
		TestEqual(TEXT("Terminated key bytes"), FMemory::Memcmp(Buffer, "key", 4), 0);
		uint8* Slot = Helper.GetValuePtr(Internal);
		TestEqual(TEXT("Nonempty map value is unset"), RurealBindTestSupport::TestGetParamOptionalStateChecked(Params, Function, 0, 0, 2), 0);
		TestTrue(TEXT("Unset Optional string matches its schema"), CheckSchema(2, EKind::String, true));
		TestFalse(TEXT("Unset Optional string is not Optional name"), CheckSchema(2, EKind::Name, true));
		TestFalse(TEXT("Unset Optional string is not plain string"), CheckSchema(2, EKind::String, false));
		TestEqual(TEXT("Unset Optional has no readable payload"), Read(2, EKind::String, Buffer, 4), -1);
		TestFalse(TEXT("Read did not set Optional"), Optional->IsSet(Slot));
		Inner->SetPropertyValue(Optional->MarkSetAndGetInitializedValuePointerToReplace(Slot), FString());
		TestEqual(TEXT("Some empty is a successful copy"), Read(2, EKind::String, Buffer, 1), 0);
		TestTrue(TEXT("Empty copy wrote terminator"), Buffer[0] == '\0');
		TestEqual(TEXT("Some string is not FText"), Read(2, EKind::Text, nullptr, 0), -1);
		return true;
	}
#endif

	// v1 keeps its legacy integer/enum behavior. Only v2 promises exact scalar kinds and IEEE bits.


	double GetParamMapNumber(uint8* Params, void* FunctionPtr, int32 ParamIndex, int32 EntryIndex, uint32 Kind, bool bKey)
	{
		FProperty* Property = nullptr;
		uint8* Data = nullptr;
		if (!ResolveParamMapEntry(Params, static_cast<UFunction*>(FunctionPtr), ParamIndex, EntryIndex, bKey, Property, Data))
		{
			return ValueCodecNs::LegacyBridge::ReadNumber(Property, nullptr, Kind);
		}

		return ValueCodecNs::LegacyBridge::ReadNumber(Property, Data, Kind);
	}



	uint64 GetParamMapBits(uint8* Params, void* FunctionPtr, int32 ParamIndex, int32 EntryIndex, uint32 Kind, bool bKey)
	{
		FProperty* Property = nullptr;
		uint8* Data = nullptr;
		if (!ResolveParamMapEntry(Params, static_cast<UFunction*>(FunctionPtr), ParamIndex, EntryIndex, bKey, Property, Data))
		{
			return 0;
		}

		return ValueCodecNs::LegacyBridge::ReadBits(Property, Data, Kind);
	}



	int32 GetParamMapString(uint8* Params, void* FunctionPtr, int32 ParamIndex, int32 EntryIndex, ANSICHAR* Out, int32 Capacity, bool bKey)
	{
		FProperty* Property = nullptr;
		uint8* Data = nullptr;
		if (!ResolveParamMapEntry(Params, static_cast<UFunction*>(FunctionPtr), ParamIndex, EntryIndex, bKey, Property, Data))
		{
			return -1;
		}

		return ValueCodecNs::LegacyBridge::ReadString(Property, Data, Out, Capacity);
	}



	uint64 GetParamMapObject(uint8* Params, void* FunctionPtr, int32 ParamIndex, int32 EntryIndex, bool bKey)
	{
		FProperty* Property = nullptr;
		uint8* Data = nullptr;
		if (!ResolveParamMapEntry(Params, static_cast<UFunction*>(FunctionPtr), ParamIndex, EntryIndex, bKey, Property, Data))
		{
			return 0;
		}

		return ValueCodecNs::LegacyBridge::ReadObjectId(Property, Data);
	}
















#if WITH_DEV_AUTOMATION_TESTS
	IMPLEMENT_SIMPLE_AUTOMATION_TEST(FRsEnumParamBindingTest, "Rureal.Interop.EnumParamBindings",
		EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

	bool FRsEnumParamBindingTest::RunTest(const FString& Parameters)
	{
		(void)Parameters;
		UEnum* NativeEnum = StaticEnum<EEndPlayReason::Type>();
		if (!TestNotNull(TEXT("Engine enum fixture"), NativeEnum))
		{
			return false;
		}

		UFunction* Function = NewObject<UFunction>(GetTransientPackage());
		auto* ByteParam = new FByteProperty(Function, TEXT("ByteReason"));
		ByteParam->Enum = NativeEnum;
		ByteParam->SetPropertyFlags(CPF_Parm);
		Function->AddCppProperty(ByteParam);
		auto* EnumParam = new FEnumProperty(Function, TEXT("EnumReason"));
		EnumParam->AddCppProperty(new FIntProperty(EnumParam, NAME_None));
		EnumParam->SetEnum(NativeEnum);
		EnumParam->SetPropertyFlags(CPF_Parm);
		Function->AddCppProperty(EnumParam);
		auto* PlainByte = new FByteProperty(Function, TEXT("PlainByte"));
		PlainByte->SetPropertyFlags(CPF_Parm);
		Function->AddCppProperty(PlainByte);
		auto* Return = new FByteProperty(Function, TEXT("ReturnValue"));
		Return->Enum = NativeEnum;
		Return->SetPropertyFlags(CPF_Parm | CPF_OutParm | CPF_ReturnParm);
		Function->AddCppProperty(Return);
		Function->StaticLink(true);

		TArray<FProperty*> Params;
		for (TFieldIterator<FProperty> It(Function, EFieldIteratorFlags::ExcludeSuper); It && It->HasAnyPropertyFlags(CPF_Parm); ++It)
		{
			if (!It->HasAnyPropertyFlags(CPF_ReturnParm))
			{
				Params.Add(*It);
			}
		}
		if (!TestEqual(TEXT("Three non-return parameters"), Params.Num(), 3))
		{
			return false;
		}

		FStructOnScope Frame(Function);
		uint8* FrameData = Frame.GetStructMemory();
		uint8* ByteData = ByteParam->ContainerPtrToValuePtr<uint8>(FrameData);
		uint8* EnumData = EnumParam->ContainerPtrToValuePtr<uint8>(FrameData);
		uint8* ReturnData = Return->ContainerPtrToValuePtr<uint8>(FrameData);
		const int32 ByteIndex = Params.Find(ByteParam);
		const int32 EnumIndex = Params.Find(EnumParam);
		const int32 PlainIndex = Params.Find(PlainByte);
		if (!TestTrue(TEXT("Fixture parameter indices resolve"),
			ByteIndex != INDEX_NONE && EnumIndex != INDEX_NONE && PlainIndex != INDEX_NONE))
		{
			return false;
		}

		ByteParam->SetPropertyValue(ByteData, static_cast<uint8>(4));
		uint64 Bits = 0;
		TestTrue(TEXT("Byte enum reads through its byte slot"),
			RurealBindTestSupport::TestGetParamEnumChecked(FrameData, Function, ByteIndex, &Bits));
		TestEqual(TEXT("Byte enum read payload"), Bits, uint64{4});
		TestTrue(TEXT("Byte enum writes within byte range"),
			RurealBindTestSupport::TestSetParamEnumChecked(FrameData, Function, ByteIndex, 2));
		TestEqual(TEXT("Byte enum write payload"), ByteParam->GetPropertyValue(ByteData), uint8{2});
		TestFalse(TEXT("Byte enum rejects overflow"),
			RurealBindTestSupport::TestSetParamEnumChecked(FrameData, Function, ByteIndex, 256));
		TestEqual(TEXT("Rejected byte enum write preserves storage"), ByteParam->GetPropertyValue(ByteData), uint8{2});

		EnumParam->GetUnderlyingProperty()->SetIntPropertyValue(EnumData, int64{3});
		Bits = 0;
		TestTrue(TEXT("FEnumProperty enum reads through its underlying storage"),
			RurealBindTestSupport::TestGetParamEnumChecked(FrameData, Function, EnumIndex, &Bits));
		TestEqual(TEXT("FEnumProperty enum read payload"), Bits, uint64{3});
		TestTrue(TEXT("FEnumProperty enum writes through its underlying storage"),
			RurealBindTestSupport::TestSetParamEnumChecked(FrameData, Function, EnumIndex, 1));
		TestFalse(TEXT("A plain byte is not an enum parameter"),
			RurealBindTestSupport::TestGetParamEnumChecked(FrameData, Function, PlainIndex, &Bits));
		TestFalse(TEXT("A plain byte rejects enum writes"),
			RurealBindTestSupport::TestSetParamEnumChecked(FrameData, Function, PlainIndex, 1));
		TestFalse(TEXT("A null output is rejected"),
			RurealBindTestSupport::TestGetParamEnumChecked(FrameData, Function, ByteIndex, nullptr));
		TestFalse(TEXT("A negative index is rejected"),
			RurealBindTestSupport::TestGetParamEnumChecked(FrameData, Function, -1, &Bits));
		TestFalse(TEXT("An out-of-range index is rejected"),
			RurealBindTestSupport::TestGetParamEnumChecked(FrameData, Function, Params.Num(), &Bits));
		TestFalse(TEXT("A null function is rejected"),
			RurealBindTestSupport::TestGetParamEnumChecked(FrameData, nullptr, ByteIndex, &Bits));
		TestFalse(TEXT("A null frame is rejected"),
			RurealBindTestSupport::TestGetParamEnumChecked(nullptr, Function, ByteIndex, &Bits));
		TestFalse(TEXT("An overloaded offset selector rejects the return slot"),
			RurealBindTestSupport::TestSetParamEnumByOffset(FrameData, Function, Return->GetOffset_ForInternal(), 1));
		TestTrue(TEXT("An offset selector writes an enum parameter"),
			RurealBindTestSupport::TestSetParamEnumByOffset(FrameData, Function, ByteParam->GetOffset_ForInternal(), 4));
		TestEqual(TEXT("Offset write payload"), ByteParam->GetPropertyValue(ByteData), uint8{4});

		TestTrue(TEXT("Enum return writes through its slot"),
			RurealBindTestSupport::TestSetReturnEnumChecked(ReturnData, Function, 4));
		TestEqual(TEXT("Enum return payload"), Return->GetPropertyValue(ReturnData), uint8{4});
		TestFalse(TEXT("Enum return rejects overflow"),
			RurealBindTestSupport::TestSetReturnEnumChecked(ReturnData, Function, 256));
		TestEqual(TEXT("Rejected return write preserves storage"), Return->GetPropertyValue(ReturnData), uint8{4});
		TestFalse(TEXT("Enum return requires a function"),
			RurealBindTestSupport::TestSetReturnEnumChecked(ReturnData, nullptr, 1));

		TestFalse(TEXT("Enum parameter reads reject off-game-thread calls"),
			Async(EAsyncExecution::Thread, [&]()
			{
				return RurealBindTestSupport::TestGetParamEnumChecked(FrameData, Function, ByteIndex, &Bits);
			}).Get());
		TestFalse(TEXT("Enum parameter writes reject off-game-thread calls"),
			Async(EAsyncExecution::Thread, [&]()
			{
				return RurealBindTestSupport::TestSetParamEnumChecked(FrameData, Function, ByteIndex, 1);
			}).Get());
		TestFalse(TEXT("Enum returns reject off-game-thread calls"),
			Async(EAsyncExecution::Thread, [&]()
			{
				return RurealBindTestSupport::TestSetReturnEnumChecked(ReturnData, Function, 1);
			}).Get());
		return true;
	}
#endif

	bool InvokeParent(uint64 ObjectId, const ANSICHAR* FunctionName)
	{
		// Super 必须从当前跳板的声明类向上查找，不能从最派生接收者重新开始。
		return URsFunction::InvokeParentById(ObjectId, FunctionName);
	}
	namespace
	{
		enum class EFrameCellTarget : uint32
		{
			Param = 0,
			Return = 1,
			ParamByOffset = 2,
		};

		enum class EFrameCellMode : uint32
		{
			Number = 1,
			Bits = 2,
			Text = 3,
			Object = 4,
			Presence = 7,
			OptionalBits = 16,
			OptionalScalar = 17,
			OptionalEnum = 18,
			OptionalObject = 19,
			OptionalText = 20,
			ElementBitsV1 = 21,
			ExactBits = 22,
			ElementObjectPlain = 23,
			ElementObjectOptional = 24,
			ElementText = 25,
			TopEnum = 26,
			ParamOffset = 27,
			OptionalPresenceUnchecked = 28,
		};

		enum class EFrameContainerOp : uint32
		{
			Length = 0,
			Resize = 1,
			Clear = 2,
			AddMap = 3,
			AddSet = 4,
		};

		enum class EFrameSchemaMode : uint32
		{
			Scalar = 0,
			Text = 1,
		};

		void ClearCellError(ValueCodecNs::FRsValueError* Error)
		{
			if (Error != nullptr)
			{
				Error->Clear();
			}
		}

		void PrepareReadPayload(ValueCodecNs::FRsValuePayload* Out, ANSICHAR*& OutText, int32& Capacity)
		{
			OutText = Out->OutText;
			Capacity = Out->Capacity;
			Out->Clear();
			Out->OutText = OutText;
			Out->Capacity = Capacity;
		}

		bool ResolveParamOptionalElement(
			uint8* Params,
			void* FunctionPtr,
			int32 ParamIndex,
			int32 EntryIndex,
			uint32 Access,
			FProperty*& OutProperty,
			uint8*& OutData)
		{
			if (!IsInGameThread() || Params == nullptr || FunctionPtr == nullptr || ParamIndex < 0
				|| (Access == 4 ? EntryIndex != INDEX_NONE : EntryIndex < 0))
			{
				return false;
			}
			UFunction* Function = static_cast<UFunction*>(FunctionPtr);
			switch (Access)
			{
			case 0:
			{
				uint8* ArrayData = nullptr;
				FArrayProperty* Array = FindArrayParam(Params, Function, ParamIndex, ArrayData);
				if (Array == nullptr)
				{
					return false;
				}
				FScriptArrayHelper Helper(Array, ArrayData);
				if (!Helper.IsValidIndex(EntryIndex))
				{
					return false;
				}
				OutProperty = Array->Inner;
				OutData = Helper.GetRawPtr(EntryIndex);
				break;
			}
			case 2:
				if (!ResolveParamMapEntry(Params, Function, ParamIndex, EntryIndex, false, OutProperty, OutData))
				{
					return false;
				}
				break;
			case 3:
				if (!ResolveParamSetElement(Params, Function, ParamIndex, EntryIndex, OutProperty, OutData))
				{
					return false;
				}
				break;
			case 4:
				OutProperty = FindParamProperty(Function, ParamIndex);
				OutData = OutProperty != nullptr ? OutProperty->ContainerPtrToValuePtr<uint8>(Params) : nullptr;
				break;
			default:
				return false;
			}
			return OutProperty != nullptr && OutData != nullptr;
		}

		bool ReadFrameParamElementNumber(
			uint8* Params, void* FunctionPtr, int32 ParamIndex, int32 EntryIndex, uint32 Access,
			uint32 Kind, ValueCodecNs::FRsValuePayload* Out)
		{
			UFunction* Function = static_cast<UFunction*>(FunctionPtr);
			switch (Access)
			{
			case 0:
			{
				uint8* Data = nullptr;
				FArrayProperty* Array = FindArrayParam(Params, Function, ParamIndex, Data);
				if (Array == nullptr)
				{
					Out->Number = ValueCodecNs::LegacyBridge::ReadNumber(nullptr, nullptr, Kind);
					return true;
				}
				FScriptArrayHelper Helper(Array, Data);
				Out->Number = ValueCodecNs::LegacyBridge::ReadNumber(
					Array->Inner, Helper.IsValidIndex(EntryIndex) ? Helper.GetRawPtr(EntryIndex) : nullptr, Kind);
				return true;
			}
			case 1:
			case 2:
			{
				FProperty* Property = nullptr;
				uint8* Data = nullptr;
				if (!ResolveParamMapEntry(Params, Function, ParamIndex, EntryIndex, Access == 1, Property, Data))
				{
					Out->Number = ValueCodecNs::LegacyBridge::ReadNumber(Property, nullptr, Kind);
					return true;
				}
				Out->Number = ValueCodecNs::LegacyBridge::ReadNumber(Property, Data, Kind);
				return true;
			}
			case 3:
			{
				FProperty* Property = nullptr;
				uint8* Data = nullptr;
				if (!ResolveParamSetElement(Params, Function, ParamIndex, EntryIndex, Property, Data))
				{
					Out->Number = ValueCodecNs::LegacyBridge::ReadNumber(Property, nullptr, Kind);
					return true;
				}
				Out->Number = ValueCodecNs::LegacyBridge::ReadNumber(Property, Data, Kind);
				return true;
			}
			default:
				Out->Number = ValueCodecNs::LegacyBridge::ReadNumber(nullptr, nullptr, Kind);
				return false;
			}
		}

		bool ReadFrameParamElementBits(
			uint8* Params, void* FunctionPtr, int32 ParamIndex, int32 EntryIndex, uint32 Access,
			uint32 Kind, ValueCodecNs::FRsValuePayload* Out)
		{
			UFunction* Function = static_cast<UFunction*>(FunctionPtr);
			switch (Access)
			{
			case 0:
			{
				uint8* Data = nullptr;
				FArrayProperty* Array = FindArrayParam(Params, Function, ParamIndex, Data);
				if (Array == nullptr)
				{
					return true;
				}
				FScriptArrayHelper Helper(Array, Data);
				if (!Helper.IsValidIndex(EntryIndex))
				{
					return true;
				}
				Out->Bits = ValueCodecNs::LegacyBridge::ReadBits(Array->Inner, Helper.GetRawPtr(EntryIndex), Kind);
				return true;
			}
			case 1:
			case 2:
			{
				FProperty* Property = nullptr;
				uint8* Data = nullptr;
				if (!ResolveParamMapEntry(Params, Function, ParamIndex, EntryIndex, Access == 1, Property, Data))
				{
					return true;
				}
				Out->Bits = ValueCodecNs::LegacyBridge::ReadBits(Property, Data, Kind);
				return true;
			}
			case 3:
			{
				FProperty* Property = nullptr;
				uint8* Data = nullptr;
				if (!ResolveParamSetElement(Params, Function, ParamIndex, EntryIndex, Property, Data))
				{
					return true;
				}
				Out->Bits = ValueCodecNs::LegacyBridge::ReadBits(Property, Data, Kind);
				return true;
			}
			default:
				return false;
			}
		}

		bool ReadFrameParamElementText(
			uint8* Params, void* FunctionPtr, int32 ParamIndex, int32 EntryIndex, uint32 Access,
			ValueCodecNs::FRsValuePayload* Out)
		{
			UFunction* Function = static_cast<UFunction*>(FunctionPtr);
			const auto ReadWith = [&](FProperty* Property, const uint8* Data)
			{
				if (Property == nullptr || Data == nullptr)
				{
					Out->TextLength = -1;
					return false;
				}
				Out->TextLength = ValueCodecNs::LegacyBridge::ReadString(
					Property, Data, Out->OutText, Out->Capacity);
				return Out->TextLength >= 0;
			};
			switch (Access)
			{
			case 0:
			{
				uint8* Data = nullptr;
				FArrayProperty* Array = FindArrayParam(Params, Function, ParamIndex, Data);
				if (Array == nullptr)
				{
					Out->TextLength = -1;
					return false;
				}
				FScriptArrayHelper Helper(Array, Data);
				if (!Helper.IsValidIndex(EntryIndex))
				{
					Out->TextLength = -1;
					return false;
				}
				return ReadWith(Array->Inner, Helper.GetRawPtr(EntryIndex));
			}
			case 1:
			case 2:
			{
				FProperty* Property = nullptr;
				uint8* Data = nullptr;
				if (!ResolveParamMapEntry(Params, Function, ParamIndex, EntryIndex, Access == 1, Property, Data))
				{
					Out->TextLength = -1;
					return false;
				}
				return ReadWith(Property, Data);
			}
			case 3:
			{
				FProperty* Property = nullptr;
				uint8* Data = nullptr;
				if (!ResolveParamSetElement(Params, Function, ParamIndex, EntryIndex, Property, Data))
				{
					Out->TextLength = -1;
					return false;
				}
				return ReadWith(Property, Data);
			}
			default:
				Out->TextLength = -1;
				return false;
			}
		}

		bool ReadFrameParamElementObject(
			uint8* Params, void* FunctionPtr, int32 ParamIndex, int32 EntryIndex, uint32 Access,
			ValueCodecNs::FRsValuePayload* Out)
		{
			UFunction* Function = static_cast<UFunction*>(FunctionPtr);
			switch (Access)
			{
			case 0:
			{
				uint8* Data = nullptr;
				FArrayProperty* Array = FindArrayParam(Params, Function, ParamIndex, Data);
				if (Array == nullptr)
				{
					Out->ObjectId = 0;
					return false;
				}
				FScriptArrayHelper Helper(Array, Data);
				if (!Helper.IsValidIndex(EntryIndex))
				{
					Out->ObjectId = 0;
					return false;
				}
				Out->ObjectId = ValueCodecNs::LegacyBridge::ReadObjectId(Array->Inner, Helper.GetRawPtr(EntryIndex));
				return true;
			}
			case 1:
			case 2:
			{
				FProperty* Property = nullptr;
				uint8* Data = nullptr;
				if (!ResolveParamMapEntry(Params, Function, ParamIndex, EntryIndex, Access == 1, Property, Data))
				{
					Out->ObjectId = 0;
					return false;
				}
				Out->ObjectId = ValueCodecNs::LegacyBridge::ReadObjectId(Property, Data);
				return true;
			}
			case 3:
			{
				FProperty* Property = nullptr;
				uint8* Data = nullptr;
				if (!ResolveParamSetElement(Params, Function, ParamIndex, EntryIndex, Property, Data))
				{
					Out->ObjectId = 0;
					return false;
				}
				Out->ObjectId = ValueCodecNs::LegacyBridge::ReadObjectId(Property, Data);
				return true;
			}
			default:
				Out->ObjectId = 0;
				return false;
			}
		}

		bool ReadFrameReturnElementNumber(
			uint8* ReturnAddress, void* FunctionPtr, int32 EntryIndex, uint32 Access,
			uint32 Kind, ValueCodecNs::FRsValuePayload* Out)
		{
			UFunction* Function = static_cast<UFunction*>(FunctionPtr);
			FProperty* ReturnProperty = FindReturnProperty(Function);
			switch (Access)
			{
			case 0:
			{
				FArrayProperty* Array = CastField<FArrayProperty>(ReturnProperty);
				FProperty* Inner = Array != nullptr ? Array->Inner : nullptr;
				if (ReturnAddress == nullptr || Inner == nullptr)
				{
					Out->Number = ValueCodecNs::LegacyBridge::ReadNumber(Inner, nullptr, Kind);
					return true;
				}
				FScriptArrayHelper Helper(Array, ReturnAddress);
				Out->Number = ValueCodecNs::LegacyBridge::ReadNumber(
					Inner, Helper.IsValidIndex(EntryIndex) ? Helper.GetRawPtr(EntryIndex) : nullptr, Kind);
				return true;
			}
			case 1:
			case 2:
			{
				FMapProperty* Map = CastField<FMapProperty>(ReturnProperty);
				FProperty* Property = Map != nullptr ? (Access == 1 ? Map->KeyProp : Map->ValueProp) : nullptr;
				if (Property == nullptr || ReturnAddress == nullptr)
				{
					Out->Number = ValueCodecNs::LegacyBridge::ReadNumber(Property, nullptr, Kind);
					return true;
				}
				FScriptMapHelper Helper(Map, ReturnAddress);
				const int32 Internal = Helper.FindInternalIndex(EntryIndex);
				const uint8* Data = Internal != INDEX_NONE
					? (Access == 1 ? Helper.GetKeyPtr(Internal) : Helper.GetValuePtr(Internal)) : nullptr;
				Out->Number = ValueCodecNs::LegacyBridge::ReadNumber(Property, Data, Kind);
				return true;
			}
			case 3:
			{
				FSetProperty* Set = CastField<FSetProperty>(ReturnProperty);
				FProperty* Property = Set != nullptr ? Set->ElementProp : nullptr;
				if (Property == nullptr || ReturnAddress == nullptr)
				{
					Out->Number = ValueCodecNs::LegacyBridge::ReadNumber(Property, nullptr, Kind);
					return true;
				}
				FScriptSetHelper Helper(Set, ReturnAddress);
				const int32 Internal = Helper.FindInternalIndex(EntryIndex);
				Out->Number = ValueCodecNs::LegacyBridge::ReadNumber(
					Property, Internal == INDEX_NONE ? nullptr : Helper.GetElementPtr(Internal), Kind);
				return true;
			}
			default:
				Out->Number = ValueCodecNs::LegacyBridge::ReadNumber(nullptr, nullptr, Kind);
				return false;
			}
		}

		bool ReadFrameReturnElementBits(
			uint8* ReturnAddress, void* FunctionPtr, int32 EntryIndex, uint32 Access,
			uint32 Kind, ValueCodecNs::FRsValuePayload* Out)
		{
			UFunction* Function = static_cast<UFunction*>(FunctionPtr);
			FProperty* ReturnProperty = FindReturnProperty(Function);
			switch (Access)
			{
			case 0:
			{
				FArrayProperty* Array = CastField<FArrayProperty>(ReturnProperty);
				if (Array == nullptr || ReturnAddress == nullptr || Array->Inner == nullptr)
				{
					return true;
				}
				FScriptArrayHelper Helper(Array, ReturnAddress);
				if (Helper.IsValidIndex(EntryIndex))
				{
					Out->Bits = ValueCodecNs::LegacyBridge::ReadBits(
						Array->Inner, Helper.GetRawPtr(EntryIndex), Kind);
				}
				return true;
			}
			case 1:
			case 2:
			{
				FMapProperty* Map = CastField<FMapProperty>(ReturnProperty);
				if (Map == nullptr || ReturnAddress == nullptr)
				{
					return true;
				}
				FScriptMapHelper Helper(Map, ReturnAddress);
				const int32 Internal = Helper.FindInternalIndex(EntryIndex);
				if (Internal == INDEX_NONE)
				{
					return true;
				}
				FProperty* Property = Access == 1 ? Helper.GetKeyProperty() : Helper.GetValueProperty();
				uint8* Data = Access == 1 ? Helper.GetKeyPtr(Internal) : Helper.GetValuePtr(Internal);
				Out->Bits = ValueCodecNs::LegacyBridge::ReadBits(Property, Data, Kind);
				return true;
			}
			case 3:
			{
				FSetProperty* Set = CastField<FSetProperty>(ReturnProperty);
				if (Set == nullptr || ReturnAddress == nullptr)
				{
					return true;
				}
				FScriptSetHelper Helper(Set, ReturnAddress);
				const int32 Internal = Helper.FindInternalIndex(EntryIndex);
				if (Internal == INDEX_NONE)
				{
					return true;
				}
				Out->Bits = ValueCodecNs::LegacyBridge::ReadBits(
					Helper.GetElementProperty(), Helper.GetElementPtr(Internal), Kind);
				return true;
			}
			default:
				return false;
			}
		}

		bool ReadFrameReturnElementText(
			uint8* ReturnAddress, void* FunctionPtr, int32 EntryIndex, uint32 Access,
			ValueCodecNs::FRsValuePayload* Out)
		{
			UFunction* Function = static_cast<UFunction*>(FunctionPtr);
			FProperty* ReturnProperty = FindReturnProperty(Function);
			switch (Access)
			{
			case 0:
			{
				FArrayProperty* Array = CastField<FArrayProperty>(ReturnProperty);
				if (Array == nullptr || ReturnAddress == nullptr || Array->Inner == nullptr)
				{
					Out->TextLength = -1;
					return false;
				}
				FScriptArrayHelper Helper(Array, ReturnAddress);
				if (!Helper.IsValidIndex(EntryIndex))
				{
					Out->TextLength = -1;
					return false;
				}
				Out->TextLength = ValueCodecNs::LegacyBridge::ReadString(
					Array->Inner, Helper.GetRawPtr(EntryIndex), Out->OutText, Out->Capacity);
				return Out->TextLength >= 0;
			}
			case 1:
			case 2:
			{
				FMapProperty* Map = CastField<FMapProperty>(ReturnProperty);
				if (Map == nullptr || ReturnAddress == nullptr)
				{
					Out->TextLength = -1;
					return false;
				}
				FScriptMapHelper Helper(Map, ReturnAddress);
				const int32 Internal = Helper.FindInternalIndex(EntryIndex);
				if (Internal == INDEX_NONE)
				{
					Out->TextLength = -1;
					return false;
				}
				FProperty* Property = Access == 1 ? Helper.GetKeyProperty() : Helper.GetValueProperty();
				uint8* Data = Access == 1 ? Helper.GetKeyPtr(Internal) : Helper.GetValuePtr(Internal);
				Out->TextLength = ValueCodecNs::LegacyBridge::ReadString(
					Property, Data, Out->OutText, Out->Capacity);
				return Out->TextLength >= 0;
			}
			case 3:
			{
				FSetProperty* Set = CastField<FSetProperty>(ReturnProperty);
				if (Set == nullptr || ReturnAddress == nullptr)
				{
					Out->TextLength = -1;
					return false;
				}
				FScriptSetHelper Helper(Set, ReturnAddress);
				const int32 Internal = Helper.FindInternalIndex(EntryIndex);
				if (Internal == INDEX_NONE)
				{
					Out->TextLength = -1;
					return false;
				}
				Out->TextLength = ValueCodecNs::LegacyBridge::ReadString(
					Helper.GetElementProperty(), Helper.GetElementPtr(Internal), Out->OutText, Out->Capacity);
				return Out->TextLength >= 0;
			}
			default:
				Out->TextLength = -1;
				return false;
			}
		}

		bool ReadFrameReturnElementObject(
			uint8* ReturnAddress, void* FunctionPtr, int32 EntryIndex, uint32 Access,
			ValueCodecNs::FRsValuePayload* Out)
		{
			UFunction* Function = static_cast<UFunction*>(FunctionPtr);
			FProperty* ReturnProperty = FindReturnProperty(Function);
			switch (Access)
			{
			case 0:
			{
				FArrayProperty* Array = CastField<FArrayProperty>(ReturnProperty);
				if (Array == nullptr || ReturnAddress == nullptr || Array->Inner == nullptr)
				{
					Out->ObjectId = 0;
					return false;
				}
				FScriptArrayHelper Helper(Array, ReturnAddress);
				if (!Helper.IsValidIndex(EntryIndex))
				{
					Out->ObjectId = 0;
					return false;
				}
				Out->ObjectId = ValueCodecNs::LegacyBridge::ReadObjectId(Array->Inner, Helper.GetRawPtr(EntryIndex));
				return true;
			}
			case 1:
			case 2:
			{
				FMapProperty* Map = CastField<FMapProperty>(ReturnProperty);
				if (Map == nullptr || ReturnAddress == nullptr)
				{
					Out->ObjectId = 0;
					return false;
				}
				FScriptMapHelper Helper(Map, ReturnAddress);
				const int32 Internal = Helper.FindInternalIndex(EntryIndex);
				if (Internal == INDEX_NONE)
				{
					Out->ObjectId = 0;
					return false;
				}
				FProperty* Property = Access == 1 ? Helper.GetKeyProperty() : Helper.GetValueProperty();
				uint8* Data = Access == 1 ? Helper.GetKeyPtr(Internal) : Helper.GetValuePtr(Internal);
				Out->ObjectId = ValueCodecNs::LegacyBridge::ReadObjectId(Property, Data);
				return true;
			}
			case 3:
			{
				FSetProperty* Set = CastField<FSetProperty>(ReturnProperty);
				if (Set == nullptr || ReturnAddress == nullptr)
				{
					Out->ObjectId = 0;
					return false;
				}
				FScriptSetHelper Helper(Set, ReturnAddress);
				const int32 Internal = Helper.FindInternalIndex(EntryIndex);
				if (Internal == INDEX_NONE)
				{
					Out->ObjectId = 0;
					return false;
				}
				Out->ObjectId = ValueCodecNs::LegacyBridge::ReadObjectId(
					Helper.GetElementProperty(), Helper.GetElementPtr(Internal));
				return true;
			}
			default:
				Out->ObjectId = 0;
				return false;
			}
		}
	}

	RUREAL_API bool ValueCodecFrameCellRead(
		uint8* Params,
		void* FunctionPtr,
		uint8* ReturnAddress,
		uint32 Target,
		int32 ParamIndex,
		int32 EntryIndex,
		uint32 Access,
		uint32 Kind,
		uint32 Mode,
		ValueCodecNs::FRsValuePayload* Out,
		ValueCodecNs::FRsValueError* Error)
	{
		if (Error == nullptr || Out == nullptr)
		{
			return false;
		}
		ClearCellError(Error);
		ANSICHAR* OutText = nullptr;
		int32 Capacity = 0;
		PrepareReadPayload(Out, OutText, Capacity);

		UFunction* Function = static_cast<UFunction*>(FunctionPtr);
		const EFrameCellTarget CellTarget = static_cast<EFrameCellTarget>(Target);
		const EFrameCellMode CellMode = static_cast<EFrameCellMode>(Mode);

		if (CellTarget == EFrameCellTarget::Param)
		{
			switch (CellMode)
			{
			case EFrameCellMode::ParamOffset:
			{
				if (Function == nullptr || ParamIndex < 0)
				{
					Out->Count = -1;
					return false;
				}
				int32 Current = 0;
				for (TFieldIterator<FProperty> It(Function); It && (It->PropertyFlags & CPF_Parm); ++It)
				{
					if ((It->PropertyFlags & CPF_ReturnParm) != 0)
					{
						continue;
					}
					if (Current == ParamIndex)
					{
						Out->Count = It->GetOffset_ForInternal();
						return true;
					}
					++Current;
				}
				Out->Count = -1;
				return false;
			}
			case EFrameCellMode::OptionalPresenceUnchecked:
			{
				FProperty* Property = FindParamProperty(Function, ParamIndex);
				FOptionalProperty* Optional = CastField<FOptionalProperty>(Property);
				if (Optional == nullptr || Params == nullptr)
				{
					return false;
				}
				Out->bIsSet = Optional->IsSet(Property->ContainerPtrToValuePtr<uint8>(Params));
				return true;
			}
			case EFrameCellMode::Presence:
			{
				FProperty* Property = nullptr;
				uint8* Data = nullptr;
				if (!ResolveParamOptionalElement(Params, FunctionPtr, ParamIndex, EntryIndex, Access, Property, Data))
				{
					return false;
				}
				const FOptionalProperty* Optional = CastField<FOptionalProperty>(Property);
				if (Optional == nullptr || Optional->ArrayDim != 1 || Data == nullptr)
				{
					return false;
				}
				Out->bIsSet = Optional->IsSet(Data);
				return true;
			}
			case EFrameCellMode::Number:
			{
				if (Access == 4)
				{
					FOptionalProperty* Optional = CastField<FOptionalProperty>(FindParamProperty(Function, ParamIndex));
					const uint8* Data = Optional != nullptr && Params != nullptr
						? Optional->ContainerPtrToValuePtr<uint8>(Params) : nullptr;
					Out->Number = ValueCodecNs::LegacyBridge::ReadNumber(Optional, Data, Kind);
					return true;
				}
				return ReadFrameParamElementNumber(Params, FunctionPtr, ParamIndex, EntryIndex, Access, Kind, Out);
			}
			case EFrameCellMode::Bits:
			{
				return ReadFrameParamElementBits(Params, FunctionPtr, ParamIndex, EntryIndex, Access, Kind, Out);
			}
			case EFrameCellMode::Text:
			{
				if (Access == 4)
				{
					uint8* Data = nullptr;
					FProperty* Property = OptionalParamValueProperty(Function, ParamIndex, Params, false, Data);
					Out->TextLength = ValueCodecNs::LegacyBridge::ReadString(
						Property, Data, Out->OutText, Out->Capacity);
					return Out->TextLength >= 0;
				}
				return ReadFrameParamElementText(Params, FunctionPtr, ParamIndex, EntryIndex, Access, Out);
			}
			case EFrameCellMode::Object:
			{
				if (Access == 4)
				{
					uint8* Data = nullptr;
					FProperty* Property = OptionalParamValueProperty(Function, ParamIndex, Params, false, Data);
					Out->ObjectId = ValueCodecNs::LegacyBridge::ReadObjectId(Property, Data);
					return Out->ObjectId != 0;
				}
				return ReadFrameParamElementObject(Params, FunctionPtr, ParamIndex, EntryIndex, Access, Out);
			}
			case EFrameCellMode::OptionalBits:
			{
				FOptionalProperty* Optional = CastField<FOptionalProperty>(FindParamProperty(Function, ParamIndex));
				if (Params == nullptr || !IsWideOptionalValue(Optional, Kind))
				{
					return false;
				}
				uint8* Data = Optional->ContainerPtrToValuePtr<uint8>(Params);
				if (!Optional->IsSet(Data))
				{
					Out->bIsSet = false;
					return true;
				}
				Out->Bits = ValueCodecNs::LegacyBridge::ReadBits(Optional, Data, Kind);
				Out->bIsSet = true;
				return true;
			}
			case EFrameCellMode::OptionalScalar:
			{
				if (!IsInGameThread() || Params == nullptr || FunctionPtr == nullptr || ParamIndex < 0)
				{
					return false;
				}
				const FOptionalProperty* Optional = CastField<FOptionalProperty>(FindParamProperty(Function, ParamIndex));
				if (Optional == nullptr || Optional->ArrayDim != 1)
				{
					return false;
				}
				const EScalarKind ScalarKind = static_cast<EScalarKind>(Kind);
				if (ScalarKind == EScalarKind::Int64 || ScalarKind == EScalarKind::UInt64)
				{
					return false;
				}
				FProperty* Inner = Optional->GetValueProperty();
				if (!ValueCodecNs::PropertyMatchesScalarKind(Inner, ScalarKind))
				{
					return false;
				}
				const uint8* Data = Optional->ContainerPtrToValuePtr<uint8>(Params);
				if (!Optional->IsSet(Data))
				{
					Out->bIsSet = false;
					return true;
				}
				uint64 Bits = 0;
				if (!ValueCodecNs::LegacyBridge::TryReadExactBits(
					Inner, ScalarKind, Optional->GetValuePointerForRead(Data), Bits))
				{
					return false;
				}
				Out->Bits = Bits;
				Out->bIsSet = true;
				return true;
			}
			case EFrameCellMode::OptionalEnum:
			{
				if (!IsInGameThread() || Params == nullptr || FunctionPtr == nullptr || ParamIndex < 0)
				{
					return false;
				}
				const FOptionalProperty* Optional = CastField<FOptionalProperty>(FindParamProperty(Function, ParamIndex));
				if (Optional == nullptr || Optional->ArrayDim != 1)
				{
					return false;
				}
				const FEnumProperty* Enum = CastField<FEnumProperty>(Optional->GetValueProperty());
				if (Enum == nullptr || Enum->ArrayDim != 1 || Enum->GetEnum() == nullptr)
				{
					return false;
				}
				const FNumericProperty* Storage = Enum->GetUnderlyingProperty();
				if (Storage == nullptr || Storage->ArrayDim != 1
					|| (!CastField<FByteProperty>(Storage) && !CastField<FIntProperty>(Storage)))
				{
					return false;
				}
				const uint8* Data = Optional->ContainerPtrToValuePtr<uint8>(Params);
				if (!Optional->IsSet(Data))
				{
					Out->bIsSet = false;
					return true;
				}
				const void* Value = Optional->GetValuePointerForRead(Data);
				const int64 Raw = CastField<FByteProperty>(Storage) != nullptr
					? static_cast<int64>(Storage->GetUnsignedIntPropertyValue(Value))
					: Storage->GetSignedIntPropertyValue(Value);
				Out->Bits = static_cast<uint64>(Raw);
				Out->bIsSet = true;
				return true;
			}
			case EFrameCellMode::OptionalObject:
			{
				if (!IsInGameThread() || Params == nullptr || FunctionPtr == nullptr || ParamIndex < 0)
				{
					return false;
				}
				const FOptionalProperty* Optional = CastField<FOptionalProperty>(FindParamProperty(Function, ParamIndex));
				const auto ObjectKind = static_cast<EScalarKind>(Kind);
				if (Optional == nullptr || Optional->ArrayDim != 1
					|| !IsExactObjectProperty(Optional->GetValueProperty(), ObjectKind))
				{
					return false;
				}
				const uint8* Data = Optional->ContainerPtrToValuePtr<uint8>(Params);
				const void* Value = Optional->GetValuePointerForReadIfSet(Data);
				if (Value == nullptr)
				{
					Out->bIsSet = false;
					return true;
				}
				uint64 Id = 0;
				if (ReadExactObjectId(Optional->GetValueProperty(), Value, ObjectKind, Id) != 1)
				{
					return false;
				}
				Out->ObjectId = Id;
				Out->bIsSet = true;
				return true;
			}
			case EFrameCellMode::OptionalText:
			{
				if (Params == nullptr || (OutText == nullptr ? Capacity != 0 : Capacity <= 0))
				{
					return false;
				}
				const auto TextKind = static_cast<EScalarKind>(Kind);
				const FOptionalProperty* Optional = CastField<FOptionalProperty>(FindParamProperty(Function, ParamIndex));
				if (Optional == nullptr || Optional->ArrayDim != 1
					|| !IsExactTextProperty(Optional->GetValueProperty(), TextKind))
				{
					return false;
				}
				const void* Value = Optional->GetValuePointerForReadIfSet(Optional->ContainerPtrToValuePtr<uint8>(Params));
				if (Value == nullptr)
				{
					Out->bIsSet = false;
					return true;
				}
				const int32 Length = CopyExactTextValue(
					Optional->GetValueProperty(), Value, TextKind, OutText, Capacity);
				if (Length < 0)
				{
					return false;
				}
				Out->TextLength = Length;
				Out->bIsSet = true;
				return true;
			}
			case EFrameCellMode::ElementBitsV1:
			{
				FProperty* Property = nullptr;
				uint8* Data = nullptr;
				if (!ResolveParamElement(Params, FunctionPtr, ParamIndex, EntryIndex, Access, Property, Data))
				{
					return false;
				}
				Property = ResolveOptionalValueProperty(Property, Data);
				if (Property == nullptr)
				{
					return false;
				}
				if (Kind == static_cast<uint32>(EScalarKind::Enum))
				{
					if (const FEnumProperty* Enum = CastField<FEnumProperty>(Property))
					{
						const FNumericProperty* Underlying = Enum->GetUnderlyingProperty();
						if (Enum->GetEnum() == nullptr || Underlying == nullptr
							|| Underlying->ArrayDim != 1 || !Underlying->IsInteger())
						{
							return false;
						}
					}
					else if (const FByteProperty* Byte = CastField<FByteProperty>(Property);
						Byte == nullptr || Byte->Enum == nullptr)
					{
						return false;
					}
				}
				uint64 Bits = 0;
				if (!ValueCodecNs::LegacyBridge::TryReadBits(Property, Data, Kind, Bits))
				{
					return false;
				}
				Out->Bits = Bits;
				return true;
			}
			case EFrameCellMode::ExactBits:
			{
				if (!IsInGameThread())
				{
					return false;
				}
				FProperty* Property = nullptr;
				uint8* Data = nullptr;
				if (!ResolveParamElement(Params, FunctionPtr, ParamIndex, EntryIndex, Access, Property, Data))
				{
					return false;
				}
				const void* Value = Data;
				if (FOptionalProperty* Optional = CastField<FOptionalProperty>(Property))
				{
					if (Optional->ArrayDim != 1 || Access == 1)
					{
						return false;
					}
					Value = Optional->GetValuePointerForReadIfSet(Data);
					if (Value == nullptr)
					{
						return false;
					}
					Property = Optional->GetValueProperty();
				}
				uint64 Bits = 0;
				if (!ValueCodecNs::LegacyBridge::TryReadExactBits(
					Property, static_cast<EScalarKind>(Kind), Value, Bits))
				{
					return false;
				}
				Out->Bits = Bits;
				return true;
			}
			case EFrameCellMode::ElementObjectPlain:
			case EFrameCellMode::ElementObjectOptional:
			{
				const bool bOptional = CellMode == EFrameCellMode::ElementObjectOptional;
				const auto ObjectKind = static_cast<EScalarKind>(Kind);
				if (!IsInGameThread() || Params == nullptr || FunctionPtr == nullptr || ParamIndex < 0
					|| EntryIndex < INDEX_NONE || (bOptional && Access == 1)
					|| (ObjectKind != EScalarKind::Object && ObjectKind != EScalarKind::Class
						&& ObjectKind != EScalarKind::WeakObject && ObjectKind != EScalarKind::LazyObject))
				{
					return false;
				}
				const FProperty* Container = FindParamProperty(Function, ParamIndex);
				if (Container == nullptr || Container->ArrayDim != 1)
				{
					return false;
				}
				FProperty* Element = nullptr;
				uint8* Data = nullptr;
				if (EntryIndex != INDEX_NONE)
				{
					if (!ResolveParamElement(Params, FunctionPtr, ParamIndex, EntryIndex, Access, Element, Data))
					{
						return false;
					}
				}
				else
				{
					Element = FindParamElementSchema(Container, Access);
				}
				const FOptionalProperty* Optional = bOptional ? CastField<FOptionalProperty>(Element) : nullptr;
				if (bOptional && (Optional == nullptr || Optional->ArrayDim != 1))
				{
					return false;
				}
				const FProperty* Leaf = Optional != nullptr ? Optional->GetValueProperty() : Element;
				if (!IsExactObjectProperty(Leaf, ObjectKind))
				{
					return false;
				}
				if (EntryIndex == INDEX_NONE)
				{
					Out->bIsSet = false;
					return true;
				}
				const void* Value = Optional != nullptr ? Optional->GetValuePointerForReadIfSet(Data) : Data;
				if (Value == nullptr)
				{
					Out->bIsSet = false;
					return true;
				}
				uint64 Id = 0;
				if (ReadExactObjectId(Leaf, Value, ObjectKind, Id) != 1)
				{
					return false;
				}
				Out->ObjectId = Id;
				Out->bIsSet = true;
				return true;
			}
			case EFrameCellMode::ElementText:
			{
				const auto TextKind = static_cast<EScalarKind>(Kind);
				if (!IsInGameThread() || Params == nullptr || FunctionPtr == nullptr || ParamIndex < 0
					|| TextKind == EScalarKind::Utf8String
					|| (OutText == nullptr ? Capacity != 0 : Capacity <= 0))
				{
					return false;
				}
				FProperty* Property = nullptr;
				uint8* Data = nullptr;
				if (!ResolveParamElement(Params, FunctionPtr, ParamIndex, EntryIndex, Access, Property, Data))
				{
					return false;
				}
				const void* Value = Data;
				if (FOptionalProperty* Optional = CastField<FOptionalProperty>(Property))
				{
					if (Access == 1 || Optional->ArrayDim != 1)
					{
						return false;
					}
					Property = Optional->GetValueProperty();
					Value = Optional->GetValuePointerForReadIfSet(Data);
				}
				if (Value == nullptr || !IsExactTextProperty(Property, TextKind))
				{
					return false;
				}
				const int32 Length = CopyExactTextValue(Property, Value, TextKind, OutText, Capacity);
				if (Length < 0)
				{
					return false;
				}
				Out->TextLength = Length;
				return true;
			}
			case EFrameCellMode::TopEnum:
			{
				if (!IsInGameThread() || Params == nullptr || FunctionPtr == nullptr || ParamIndex < 0)
				{
					return false;
				}
				FProperty* Property = FindParamProperty(Function, ParamIndex);
				if (!IsExactParamElementEnumProperty(Property))
				{
					return false;
				}
				uint64 Bits = 0;
				if (!ValueCodecNs::LegacyBridge::TryReadBits(
					Property, Property->ContainerPtrToValuePtr<uint8>(Params),
					static_cast<uint32>(EScalarKind::Enum), Bits))
				{
					return false;
				}
				Out->Bits = Bits;
				return true;
			}
			default:
				return false;
			}
		}

		if (CellTarget == EFrameCellTarget::ParamByOffset)
		{
			switch (CellMode)
			{
			case EFrameCellMode::Object:
			{
				FProperty* Property = FindParamPropertyByOffset(Function, ParamIndex);
				if (Params == nullptr || Property == nullptr
					|| !IsCompatibleObjectKind(Kind, ClassifyObjectProperty(Property)))
				{
					Out->ObjectId = 0;
					return false;
				}
				Out->ObjectId = ValueCodecNs::LegacyBridge::ReadObjectId(
					Property, Property->ContainerPtrToValuePtr<uint8>(Params));
				return true;
			}
			default:
				return false;
			}
		}

		if (CellTarget == EFrameCellTarget::Return)
		{
			if (CellMode == EFrameCellMode::Number)
			{
				if (Access == 4)
				{
					return false;
				}
				return ReadFrameReturnElementNumber(ReturnAddress, FunctionPtr, EntryIndex, Access, Kind, Out);
			}
			if (CellMode == EFrameCellMode::Bits)
			{
				return ReadFrameReturnElementBits(ReturnAddress, FunctionPtr, EntryIndex, Access, Kind, Out);
			}
			if (CellMode == EFrameCellMode::Text)
			{
				if (Access == 4)
				{
					return false;
				}
				return ReadFrameReturnElementText(ReturnAddress, FunctionPtr, EntryIndex, Access, Out);
			}
			if (CellMode == EFrameCellMode::Object)
			{
				if (Access == 4)
				{
					return false;
				}
				return ReadFrameReturnElementObject(ReturnAddress, FunctionPtr, EntryIndex, Access, Out);
			}
			return false;
		}

		return false;
	}

	RUREAL_API bool ValueCodecFrameCellWrite(
		uint8* Params,
		void* FunctionPtr,
		uint8* ReturnAddress,
		uint32 Target,
		int32 ParamIndex,
		int32 EntryIndex,
		uint32 Access,
		uint32 Kind,
		uint32 Mode,
		const ValueCodecNs::FRsValuePayload* Value,
		ValueCodecNs::FRsValueError* Error)
	{
		if (Error == nullptr || Value == nullptr)
		{
			return false;
		}
		ClearCellError(Error);

		UFunction* Function = static_cast<UFunction*>(FunctionPtr);
		const EFrameCellTarget CellTarget = static_cast<EFrameCellTarget>(Target);
		const EFrameCellMode CellMode = static_cast<EFrameCellMode>(Mode);

		if (CellTarget == EFrameCellTarget::Param)
		{
			switch (CellMode)
			{
			case EFrameCellMode::Number:
			{
				if (Access == 4)
				{
					FOptionalProperty* Optional = CastField<FOptionalProperty>(FindParamProperty(Function, ParamIndex));
					return Optional != nullptr && Params != nullptr
						&& ValueCodecNs::LegacyBridge::WriteNumber(
							Optional, Optional->ContainerPtrToValuePtr<uint8>(Params), Kind, Value->Number);
				}
				if (Access != 0)
				{
					return false;
				}
				uint8* Data = nullptr;
				FArrayProperty* Array = FindArrayParam(Params, Function, ParamIndex, Data);
				if (Array == nullptr)
				{
					return false;
				}
				FScriptArrayHelper Helper(Array, Data);
				if (!Helper.IsValidIndex(EntryIndex))
				{
					return false;
				}
				return ValueCodecNs::LegacyBridge::WriteNumber(
					Array->Inner, Helper.GetRawPtr(EntryIndex), Kind, Value->Number);
			}
			case EFrameCellMode::Bits:
			{
				if (Access != 0)
				{
					return false;
				}
				uint8* Data = nullptr;
				FArrayProperty* Array = FindArrayParam(Params, Function, ParamIndex, Data);
				if (Array == nullptr)
				{
					return false;
				}
				FScriptArrayHelper Helper(Array, Data);
				if (!Helper.IsValidIndex(EntryIndex))
				{
					return false;
				}
				return ValueCodecNs::LegacyBridge::WriteBits(
					Array->Inner, Helper.GetRawPtr(EntryIndex), Kind, Value->Bits);
			}
			case EFrameCellMode::Text:
			{
				if (Access == 4)
				{
					FOptionalProperty* Optional = CastField<FOptionalProperty>(FindParamProperty(Function, ParamIndex));
					return Optional != nullptr && Params != nullptr
						&& ValueCodecNs::LegacyBridge::WriteString(
							Optional, Optional->ContainerPtrToValuePtr<uint8>(Params), Value->Text);
				}
				if (Access != 0)
				{
					return false;
				}
				uint8* Data = nullptr;
				FArrayProperty* Array = FindArrayParam(Params, Function, ParamIndex, Data);
				if (Array == nullptr || Value->Text == nullptr)
				{
					return false;
				}
				FScriptArrayHelper Helper(Array, Data);
				if (!Helper.IsValidIndex(EntryIndex))
				{
					return false;
				}
				return ValueCodecNs::LegacyBridge::WriteString(
					Array->Inner, Helper.GetRawPtr(EntryIndex), Value->Text);
			}
			case EFrameCellMode::Object:
			{
				if (Access == 4)
				{
					FRurealRuntimeHost* Host = RsGetRuntimeHost();
					UObject* Object = Host != nullptr && Value->ObjectId != 0
						? Host->ResolveObjectId(Value->ObjectId) : nullptr;
					FProperty* Property = FindParamProperty(Function, ParamIndex);
					if (Params == nullptr || (Value->ObjectId != 0 && Object == nullptr)
						|| CastField<FOptionalProperty>(Property) == nullptr)
					{
						return false;
					}
					return SetObjectOnValue(Property, Property->ContainerPtrToValuePtr<uint8>(Params), Object);
				}
				if (Access != 0)
				{
					return false;
				}
				uint8* Data = nullptr;
				FArrayProperty* Array = FindArrayParam(Params, Function, ParamIndex, Data);
				if (Array == nullptr)
				{
					return false;
				}
				FScriptArrayHelper Helper(Array, Data);
				if (!Helper.IsValidIndex(EntryIndex))
				{
					return false;
				}
				return ValueCodecNs::LegacyBridge::WriteObjectId(
					Array->Inner, Helper.GetRawPtr(EntryIndex), Value->ObjectId);
			}
			case EFrameCellMode::Presence:
			{
				if (Access == 4)
				{
					FProperty* Property = FindParamProperty(Function, ParamIndex);
					FOptionalProperty* Optional = CastField<FOptionalProperty>(Property);
					if (Optional == nullptr || Params == nullptr)
					{
						return false;
					}
					Optional->MarkUnset(Property->ContainerPtrToValuePtr<uint8>(Params));
					return true;
				}
				if (Access == 0)
				{
					uint8* Data = nullptr;
					FArrayProperty* Array = FindArrayParam(Params, Function, ParamIndex, Data);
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
					if (!Helper.IsValidIndex(EntryIndex))
					{
						return false;
					}
					Optional->MarkUnset(Helper.GetRawPtr(EntryIndex));
					return true;
				}
				if (Access == 2)
				{
					FProperty* Property = nullptr;
					uint8* Data = nullptr;
					if (!ResolveParamMapEntry(Params, Function, ParamIndex, EntryIndex, false, Property, Data))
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
				if (Access == 3)
				{
					FProperty* Property = nullptr;
					uint8* Data = nullptr;
					if (!ResolveParamSetElement(Params, Function, ParamIndex, EntryIndex, Property, Data))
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
				return false;
			}
			case EFrameCellMode::OptionalBits:
			{
				if (Access != 4)
				{
					return false;
				}
				FOptionalProperty* Optional = CastField<FOptionalProperty>(FindParamProperty(Function, ParamIndex));
				return Params != nullptr && IsWideOptionalValue(Optional, Kind)
					&& ValueCodecNs::LegacyBridge::WriteBits(
						Optional, Optional->ContainerPtrToValuePtr<uint8>(Params), Kind, Value->Bits);
			}
			case EFrameCellMode::TopEnum:
			{
				if (!IsInGameThread() || Params == nullptr || FunctionPtr == nullptr || ParamIndex < 0)
				{
					return false;
				}
				FProperty* Property = FindParamProperty(Function, ParamIndex);
				if (!IsExactParamElementEnumProperty(Property))
				{
					return false;
				}
				return ValueCodecNs::LegacyBridge::WriteBits(
					Property, Property->ContainerPtrToValuePtr<uint8>(Params),
					static_cast<uint32>(EScalarKind::Enum), Value->Bits);
			}
			default:
				return false;
			}
		}

		if (CellTarget == EFrameCellTarget::ParamByOffset)
		{
			switch (CellMode)
			{
			case EFrameCellMode::Object:
			{
				if (!IsInGameThread())
				{
					return false;
				}
				FProperty* Property = FindParamPropertyByOffset(Function, ParamIndex);
				if (Params == nullptr || Property == nullptr
					|| !IsCompatibleObjectKind(Kind, ClassifyObjectProperty(Property)))
				{
					return false;
				}
				return ValueCodecNs::LegacyBridge::WriteObjectId(
					Property, Property->ContainerPtrToValuePtr<uint8>(Params), Value->ObjectId);
			}
			case EFrameCellMode::TopEnum:
			{
				if (!IsInGameThread() || Params == nullptr || FunctionPtr == nullptr)
				{
					return false;
				}
				FProperty* Property = FindParamPropertyByOffset(Function, ParamIndex);
				if (Property == nullptr || Property->HasAnyPropertyFlags(CPF_ReturnParm)
					|| !IsExactParamElementEnumProperty(Property))
				{
					return false;
				}
				return ValueCodecNs::LegacyBridge::WriteBits(
					Property, Property->ContainerPtrToValuePtr<uint8>(Params),
					static_cast<uint32>(EScalarKind::Enum), Value->Bits);
			}
			default:
				return false;
			}
		}

		if (CellTarget == EFrameCellTarget::Return)
		{
			switch (CellMode)
			{
			case EFrameCellMode::Number:
			{
				if (Access == 4)
				{
					FOptionalProperty* Optional = CastField<FOptionalProperty>(FindReturnProperty(Function));
					return Optional != nullptr
						&& ValueCodecNs::LegacyBridge::WriteNumber(
							Optional, ReturnAddress, Kind, Value->Number);
				}
				if (Access != 0)
				{
					return false;
				}
				FArrayProperty* Array = CastField<FArrayProperty>(FindReturnProperty(Function));
				if (Array == nullptr || ReturnAddress == nullptr || Array->Inner == nullptr)
				{
					return false;
				}
				FScriptArrayHelper Helper(Array, ReturnAddress);
				return Helper.IsValidIndex(EntryIndex)
					&& ValueCodecNs::LegacyBridge::WriteNumber(
						Array->Inner, Helper.GetRawPtr(EntryIndex), Kind, Value->Number);
			}
			case EFrameCellMode::Bits:
			{
				if (Access != 0)
				{
					return false;
				}
				FArrayProperty* Array = CastField<FArrayProperty>(FindReturnProperty(Function));
				if (Array == nullptr || ReturnAddress == nullptr || Array->Inner == nullptr)
				{
					return false;
				}
				FScriptArrayHelper Helper(Array, ReturnAddress);
				return Helper.IsValidIndex(EntryIndex)
					&& ValueCodecNs::LegacyBridge::WriteBits(
						Array->Inner, Helper.GetRawPtr(EntryIndex), Kind, Value->Bits);
			}
			case EFrameCellMode::Text:
			{
				if (Access == 4)
				{
					FOptionalProperty* Optional = CastField<FOptionalProperty>(FindReturnProperty(Function));
					return Optional != nullptr
						&& ValueCodecNs::LegacyBridge::WriteString(Optional, ReturnAddress, Value->Text);
				}
				if (Access != 0)
				{
					return false;
				}
				FArrayProperty* Array = CastField<FArrayProperty>(FindReturnProperty(Function));
				if (Array == nullptr || ReturnAddress == nullptr || Array->Inner == nullptr
					|| Value->Text == nullptr)
				{
					return false;
				}
				FScriptArrayHelper Helper(Array, ReturnAddress);
				return Helper.IsValidIndex(EntryIndex)
					&& ValueCodecNs::LegacyBridge::WriteString(
						Array->Inner, Helper.GetRawPtr(EntryIndex), Value->Text);
			}
			case EFrameCellMode::Object:
			{
				if (Access == 4)
				{
					FProperty* Property = FindReturnProperty(Function);
					if (CastField<FOptionalProperty>(Property) != nullptr)
					{
						FRurealRuntimeHost* Host = RsGetRuntimeHost();
						UObject* Object = Host != nullptr && Value->ObjectId != 0
							? Host->ResolveObjectId(Value->ObjectId) : nullptr;
						if (ReturnAddress == nullptr || (Value->ObjectId != 0 && Object == nullptr))
						{
							return false;
						}
						return SetObjectOnValue(Property, ReturnAddress, Object);
					}
					if (ReturnAddress == nullptr || Property == nullptr
						|| !IsCompatibleObjectKind(Kind, ClassifyObjectProperty(Property)))
					{
						return false;
					}
					return ValueCodecNs::LegacyBridge::WriteObjectId(Property, ReturnAddress, Value->ObjectId);
				}
				if (Access != 0)
				{
					return false;
				}
				FArrayProperty* Array = CastField<FArrayProperty>(FindReturnProperty(Function));
				if (Array == nullptr || ReturnAddress == nullptr || Array->Inner == nullptr)
				{
					return false;
				}
				FScriptArrayHelper Helper(Array, ReturnAddress);
				if (!Helper.IsValidIndex(EntryIndex))
				{
					return false;
				}
				return ValueCodecNs::LegacyBridge::WriteObjectId(
					Array->Inner, Helper.GetRawPtr(EntryIndex), Value->ObjectId);
			}
			case EFrameCellMode::Presence:
			{
				if (Access != 4)
				{
					return false;
				}
				FProperty* Property = FindReturnProperty(Function);
				FOptionalProperty* Optional = CastField<FOptionalProperty>(Property);
				if (Optional == nullptr || ReturnAddress == nullptr)
				{
					return false;
				}
				Optional->MarkUnset(ReturnAddress);
				return true;
			}
			case EFrameCellMode::OptionalBits:
			{
				if (Access != 4)
				{
					return false;
				}
				FOptionalProperty* Optional = CastField<FOptionalProperty>(FindReturnProperty(Function));
				return ReturnAddress != nullptr && IsWideOptionalValue(Optional, Kind)
					&& ValueCodecNs::LegacyBridge::WriteBits(Optional, ReturnAddress, Kind, Value->Bits);
			}
			case EFrameCellMode::TopEnum:
			{
				if (!IsInGameThread() || ReturnAddress == nullptr || FunctionPtr == nullptr)
				{
					return false;
				}
				FProperty* Property = FindReturnProperty(Function);
				if (!IsExactParamElementEnumProperty(Property))
				{
					return false;
				}
				return ValueCodecNs::LegacyBridge::WriteBits(
					Property, ReturnAddress, static_cast<uint32>(EScalarKind::Enum), Value->Bits);
			}
			default:
				return false;
			}
		}

		return false;
	}

	RUREAL_API bool ValueCodecFrameContainerOp(
		uint8* Params,
		void* FunctionPtr,
		uint8* ReturnAddress,
		uint32 Target,
		int32 ParamIndex,
		uint32 Op,
		uint32 Access,
		int32 Length,
		const Rureal::Interop::FRsScriptValue* Key,
		const Rureal::Interop::FRsScriptValue* Value,
		int32* OutCount,
		ValueCodecNs::FRsValueError* Error)
	{
		if (Error == nullptr)
		{
			return false;
		}
		ClearCellError(Error);
		if (OutCount != nullptr)
		{
			*OutCount = Op == static_cast<uint32>(EFrameContainerOp::Length) ? 0 : 0;
		}
		UFunction* Function = static_cast<UFunction*>(FunctionPtr);
		UFunction* ReturnFunction = Function;

		if (Target == 0)
		{
			if (Op == static_cast<uint32>(EFrameContainerOp::Length))
			{
				if (Access == 0)
				{
					uint8* Data = nullptr;
					FArrayProperty* Array = FindArrayParam(Params, Function, ParamIndex, Data);
					if (Array == nullptr)
					{
						if (OutCount != nullptr) *OutCount = 0;
						return false;
					}
					if (OutCount != nullptr) *OutCount = FScriptArrayHelper(Array, Data).Num();
					return true;
				}
				FProperty* Property = FindParamProperty(Function, ParamIndex);
				if (Access == 1 || Access == 2)
				{
					FMapProperty* Map = CastField<FMapProperty>(Property);
					if (Map == nullptr || Params == nullptr)
					{
						if (OutCount != nullptr) *OutCount = 0;
						return false;
					}
					if (OutCount != nullptr)
					{
						*OutCount = FScriptMapHelper(Map, Property->ContainerPtrToValuePtr<uint8>(Params)).Num();
					}
					return true;
				}
				if (Access == 3)
				{
					FSetProperty* Set = CastField<FSetProperty>(Property);
					if (Set == nullptr || Params == nullptr)
					{
						if (OutCount != nullptr) *OutCount = 0;
						return false;
					}
					if (OutCount != nullptr)
					{
						*OutCount = FScriptSetHelper(Set, Property->ContainerPtrToValuePtr<uint8>(Params)).Num();
					}
					return true;
				}
				if (OutCount != nullptr) *OutCount = 0;
				return false;
			}
			if (Op == static_cast<uint32>(EFrameContainerOp::Resize))
			{
				if (Access != 0)
				{
					return false;
				}
				uint8* Data = nullptr;
				FArrayProperty* Array = FindArrayParam(Params, Function, ParamIndex, Data);
				if (Array == nullptr)
				{
					return false;
				}
				FScriptArrayHelper(Array, Data).Resize(FMath::Max(0, Length));
				return true;
			}
			if (Op == static_cast<uint32>(EFrameContainerOp::Clear))
			{
				FProperty* Property = FindParamProperty(Function, ParamIndex);
				if (Access == 1 || Access == 2)
				{
					FMapProperty* Map = CastField<FMapProperty>(Property);
					if (Map == nullptr || Params == nullptr)
					{
						return false;
					}
					FScriptMapHelper(Map, Property->ContainerPtrToValuePtr<uint8>(Params)).EmptyValues();
					return true;
				}
				if (Access == 3)
				{
					FSetProperty* Set = CastField<FSetProperty>(Property);
					if (Set == nullptr || Params == nullptr)
					{
						return false;
					}
					FScriptSetHelper(Set, Property->ContainerPtrToValuePtr<uint8>(Params)).EmptyElements();
					return true;
				}
				return false;
			}
			if (Op == static_cast<uint32>(EFrameContainerOp::AddMap))
			{
				FProperty* Property = FindParamProperty(Function, ParamIndex);
				FMapProperty* Map = CastField<FMapProperty>(Property);
				if (Map == nullptr || Params == nullptr || Key == nullptr || Value == nullptr)
				{
					return false;
				}
				FScriptMapHelper Helper(Map, Property->ContainerPtrToValuePtr<uint8>(Params));
				if (Map->KeyProp == nullptr || Map->ValueProp == nullptr)
				{
					return false;
				}
				void* KeyData = Map->KeyProp->AllocateAndInitializeValue();
				void* ValueData = Map->ValueProp->AllocateAndInitializeValue();
				const bool bApplied = ApplyScriptValue(Map->KeyProp, static_cast<uint8*>(KeyData), Key)
					&& ApplyScriptValue(Map->ValueProp, static_cast<uint8*>(ValueData), Value);
				if (bApplied)
				{
					Helper.AddPair(KeyData, ValueData);
				}
				Map->KeyProp->DestroyAndFreeValue(KeyData);
				Map->ValueProp->DestroyAndFreeValue(ValueData);
				return bApplied;
			}
			if (Op == static_cast<uint32>(EFrameContainerOp::AddSet))
			{
				FProperty* Property = FindParamProperty(Function, ParamIndex);
				FSetProperty* Set = CastField<FSetProperty>(Property);
				if (Set == nullptr || Params == nullptr || Value == nullptr)
				{
					return false;
				}
				FScriptSetHelper Helper(Set, Property->ContainerPtrToValuePtr<uint8>(Params));
				if (Set->ElementProp == nullptr)
				{
					return false;
				}
				void* ElementData = Set->ElementProp->AllocateAndInitializeValue();
				const bool bApplied = ApplyScriptValue(Set->ElementProp, static_cast<uint8*>(ElementData), Value);
				if (bApplied)
				{
					Helper.AddElement(ElementData);
				}
				Set->ElementProp->DestroyAndFreeValue(ElementData);
				return bApplied;
			}
			return false;
		}

		if (Target == 1)
		{
			FProperty* ReturnProperty = FindReturnProperty(ReturnFunction);
			if (Op == static_cast<uint32>(EFrameContainerOp::Length))
			{
				if (Access == 0)
				{
					FArrayProperty* Array = CastField<FArrayProperty>(ReturnProperty);
					if (Array == nullptr || ReturnAddress == nullptr)
					{
						if (OutCount != nullptr) *OutCount = 0;
						return false;
					}
					if (OutCount != nullptr) *OutCount = FScriptArrayHelper(Array, ReturnAddress).Num();
					return true;
				}
				if (Access == 1 || Access == 2)
				{
					FMapProperty* Map = CastField<FMapProperty>(ReturnProperty);
					if (Map == nullptr || ReturnAddress == nullptr)
					{
						if (OutCount != nullptr) *OutCount = 0;
						return false;
					}
					if (OutCount != nullptr) *OutCount = FScriptMapHelper(Map, ReturnAddress).Num();
					return true;
				}
				if (Access == 3)
				{
					FSetProperty* Set = CastField<FSetProperty>(ReturnProperty);
					if (Set == nullptr || ReturnAddress == nullptr)
					{
						if (OutCount != nullptr) *OutCount = 0;
						return false;
					}
					if (OutCount != nullptr) *OutCount = FScriptSetHelper(Set, ReturnAddress).Num();
					return true;
				}
				if (OutCount != nullptr) *OutCount = 0;
				return false;
			}
			if (Op == static_cast<uint32>(EFrameContainerOp::Resize))
			{
				if (Access != 0)
				{
					return false;
				}
				FArrayProperty* Array = CastField<FArrayProperty>(ReturnProperty);
				if (Array == nullptr || ReturnAddress == nullptr || Array->Inner == nullptr || Length < 0)
				{
					return false;
				}
				FScriptArrayHelper(Array, ReturnAddress).Resize(Length);
				return true;
			}
			if (Op == static_cast<uint32>(EFrameContainerOp::Clear))
			{
				if (Access == 1 || Access == 2)
				{
					FMapProperty* Map = CastField<FMapProperty>(ReturnProperty);
					if (Map == nullptr || ReturnAddress == nullptr)
					{
						return false;
					}
					FScriptMapHelper(Map, ReturnAddress).EmptyValues();
					return true;
				}
				if (Access == 3)
				{
					FSetProperty* Set = CastField<FSetProperty>(ReturnProperty);
					if (Set == nullptr || ReturnAddress == nullptr)
					{
						return false;
					}
					FScriptSetHelper(Set, ReturnAddress).EmptyElements();
					return true;
				}
				return false;
			}
			if (Op == static_cast<uint32>(EFrameContainerOp::AddMap))
			{
				FMapProperty* Map = CastField<FMapProperty>(ReturnProperty);
				if (Map == nullptr || ReturnAddress == nullptr || Key == nullptr || Value == nullptr)
				{
					return false;
				}
				void* KeyData = Map->KeyProp->AllocateAndInitializeValue();
				void* ValueData = Map->ValueProp->AllocateAndInitializeValue();
				const bool bApplied = ApplyScriptValue(Map->KeyProp, static_cast<uint8*>(KeyData), Key)
					&& ApplyScriptValue(Map->ValueProp, static_cast<uint8*>(ValueData), Value);
				if (bApplied)
				{
					FScriptMapHelper(Map, ReturnAddress).AddPair(KeyData, ValueData);
				}
				Map->KeyProp->DestroyAndFreeValue(KeyData);
				Map->ValueProp->DestroyAndFreeValue(ValueData);
				return bApplied;
			}
			if (Op == static_cast<uint32>(EFrameContainerOp::AddSet))
			{
				FSetProperty* Set = CastField<FSetProperty>(ReturnProperty);
				if (Set == nullptr || ReturnAddress == nullptr || Value == nullptr)
				{
					return false;
				}
				void* ElementData = Set->ElementProp->AllocateAndInitializeValue();
				const bool bApplied = ApplyScriptValue(Set->ElementProp, static_cast<uint8*>(ElementData), Value);
				if (bApplied)
				{
					FScriptSetHelper(Set, ReturnAddress).AddElement(ElementData);
				}
				Set->ElementProp->DestroyAndFreeValue(ElementData);
				return bApplied;
			}
			return false;
		}

		return false;
	}

	RUREAL_API bool ValueCodecFrameElementSchema(
		void* FunctionPtr,
		int32 ParamIndex,
		uint32 Kind,
		uint32 Access,
		bool bOptional,
		uint32 Mode,
		ValueCodecNs::FRsValueError* Error)
	{
		ClearCellError(Error);
		const FProperty* Leaf = FindParamElementSchemaLeaf(FunctionPtr, ParamIndex, Access, bOptional);
		const auto SchemaMode = static_cast<EFrameSchemaMode>(Mode);
		if (SchemaMode == EFrameSchemaMode::Text)
		{
			const auto TextKind = static_cast<EScalarKind>(Kind);
			if (TextKind != EScalarKind::String && TextKind != EScalarKind::Name
				&& TextKind != EScalarKind::Text)
			{
				return false;
			}
			return IsExactTextProperty(Leaf, TextKind);
		}
		const auto ScalarKind = static_cast<EScalarKind>(Kind);
		if (ScalarKind == EScalarKind::Enum)
		{
			return IsExactParamElementEnumProperty(Leaf);
		}
		return ValueCodecNs::PropertyMatchesScalarKind(Leaf, ScalarKind);
	}

#include "../../../../Rust/crates/rureal-core/keyed_bindings_rsscript.inl"
#include "../../../../Rust/crates/rureal-core/keyed_bindings_rsscript_framecells.inl"
}

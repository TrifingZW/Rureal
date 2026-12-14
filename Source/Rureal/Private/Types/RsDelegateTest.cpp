#include "Types/RsDelegateTest.h"

#if WITH_DEV_AUTOMATION_TESTS
#include "GameFramework/Pawn.h"
#include "Interop/RsInterop.h"
#include "Kismet/KismetStringLibrary.h"
#include "Misc/App.h"
#include "Misc/AutomationTest.h"
#include "Misc/CommandLine.h"
#include "Misc/Parse.h"
#include "Runtime/RsObjectId.h"
#include "Runtime/RsRuntimeHost.h"
#include "Rureal.h"
#include "RsKeyedBinding.h"
#include "Types/RsClass.h"
#include "Types/RsFunction.h"
#include "UObject/Class.h"
#include "UObject/Package.h"
#include "UObject/Script.h"
#include "UObject/ScriptDelegates.h"
#include "UObject/StrongObjectPtr.h"
#include "UObject/StructOnScope.h"
#include "UObject/UnrealType.h"
#include "UObject/UObjectGlobals.h"

namespace Bind_UReflection
{
	int32 DescribeCallFrameV1(const void* Function, const ANSICHAR* const* Names, int32 Count, int32* Out);
	void* CreateOwnedCallFrameV1(const void* Function, int32 Size, int32 Alignment, uint64* OutId);
	void ReleaseOwnedCallFrameV1(uint64 Id);
	int32 OwnedCallFrameContainerMatchV1(uint64 Id, const void* Params, int32 Index, int32 Kind, int32 First, int32 Second);
}

namespace Bind_RsScript
{
	UFunction* FindDelegate(uint64 ObjectId, const ANSICHAR* PropertyName);
	bool AddDelegate(uint64 ObjectId, const ANSICHAR* PropertyName, uint64 TargetId, const ANSICHAR* FunctionName);
	bool BroadcastDelegate(uint64 ObjectId, const ANSICHAR* PropertyName, uint8* Params);
	bool ReplacePathValue(uint64 ObjectId, const Rureal::Interop::FRsScriptAccessPath* Path,
		const Rureal::Interop::FRsPropertyValueNode* Nodes, int32 NodeCount);
	bool ResizeParamArray(uint8* Params, void* Function, int32 ParamIndex, int32 Length);
	bool SetParamArrayString(uint8* Params, void* Function, int32 ParamIndex, int32 EntryIndex, const ANSICHAR* Value);
	int32 GetParamArrayLength(uint8* Params, void* Function, int32 ParamIndex);
	int32 GetParamSetLength(uint8* Params, void* Function, int32 ParamIndex);
	bool AddParamMapValue(uint8* Params, void* Function, int32 ParamIndex, const Rureal::Interop::FRsScriptValue* Key, const Rureal::Interop::FRsScriptValue* Value);
	int32 GetReturnMapLength(uint8* ReturnAddress, UFunction* Function);
	uint64 GetReturnMapBits(uint8* ReturnAddress, UFunction* Function, int32 EntryIndex, uint32 Kind, bool bKey);
	int32 GetReturnMapString(uint8* ReturnAddress, UFunction* Function, int32 EntryIndex, ANSICHAR* Out, int32 Capacity, bool bKey);
	bool AddParamSetValue(uint8* Params, void* Function, int32 ParamIndex, const Rureal::Interop::FRsScriptValue* Value);
	uint64 GetParamSetElementBits(uint8* Params, void* Function, int32 ParamIndex, int32 EntryIndex, uint32 Kind);
	int32 GetReturnArrayLength(uint8* ReturnAddress, UFunction* Function);
	int32 GetReturnArrayString(uint8* ReturnAddress, UFunction* Function, int32 EntryIndex, ANSICHAR* Out, int32 Capacity);
}
#endif

void URsDelegateTestListener::OnTest(int32 Value)
{
	++Count;
	LastValue = Value;
}

TArray<FString> URsDelegateTestListener::QueryContainers(
	const TArray<FString>& Input, TSet<int32>& Tags, TArray<FString>& OutLabels)
{
	++Count;
	LastValue = Input.Num();
	Tags.Add(Input.Num());
	OutLabels = Input;
	return Input;
}

TMap<int32, FString> URsDelegateTestListener::EchoMap(const TMap<int32, FString>& Input)
{
	++Count;
	LastValue = Input.Num();
	return Input;
}

TMap<int32, FString> URsDelegateTestListener::QueryMaps(const TMap<int32, FString>& Input,
	TMap<int32, FString>& InOutEntries, TMap<int32, FString>& OutEntries)
{
	++Count;
	LastValue = Input.Num();
	if (!Input.IsEmpty())
	{
		if (FString* Seed = InOutEntries.Find(7))
		{
			Seed->Append(TEXT("-updated"));
		}
		InOutEntries.Add(8, TEXT("added"));
		// Do not clear OutEntries: the caller's sentinel must not be marshalled in.
		OutEntries.Add(42, Input.FindRef(-17));
	}
	return Input;
}

void URsDelegateTestListener::OnLabels(const TArray<FString>& Labels)
{
	++Count;
	LastLabel = Labels.IsEmpty() ? FString() : Labels[0];
}

void URsDelegateTestListener::OnReferences(AActor* Object, TSubclassOf<AActor> Class,
	TScriptInterface<IRsReferenceDelegateInterface> Interface)
{
	++ReferenceCount;
	LastReferenceObject = Object;
	LastReferenceClass = Class.Get();
	LastReferenceInterface = Interface.GetObject();
}

void URsDelegateTestListener::OnReferencesConstRef(const AActor* const& Object,
	const TSubclassOf<AActor>& Class, const TScriptInterface<IRsReferenceDelegateInterface>& Interface)
{
	++ConstRefCount;
	LastReferenceObject = Object;
	LastReferenceClass = Class.Get();
	LastReferenceInterface = Interface.GetObject();
}

void URsDelegateTestListener::OnReferencesInOut(AActor*& Object, TSubclassOf<AActor>& Class,
	TScriptInterface<IRsReferenceDelegateInterface>& Interface)
{
	++InOutCount;
	LastInOutObject = Object;
	LastInOutClass = Class.Get();
	LastInOutInterface = Interface.GetObject();
	Object = ReplacementObject;
	Class = ReplacementClass;
	Interface = ReplacementInterface;
}

void URsDelegateTestListener::OnReferencesOut(AActor*& Object, TSubclassOf<AActor>& Class,
	TScriptInterface<IRsReferenceDelegateInterface>& Interface)
{
	++OutCount;
	bOutInputsEmpty = Object == nullptr && Class.Get() == nullptr && Interface.GetObject() == nullptr;
	Object = ReplacementObject;
	Class = ReplacementClass;
	Interface = ReplacementInterface;
}

void URsDelegateTestListener::OnMulticastReferences(AActor* Object, TSubclassOf<AActor> Class,
	TScriptInterface<IRsReferenceDelegateInterface> Interface)
{
	++MulticastReferenceCount;
	LastReferenceObject = Object;
	LastReferenceClass = Class.Get();
	LastReferenceInterface = Interface.GetObject();
}

void URsDelegateTestListener::OnMulticastConstRefReferences(const AActor* const& Object,
	const TSubclassOf<AActor>& Class, const TScriptInterface<IRsReferenceDelegateInterface>& Interface)
{
	++MulticastConstRefCount;
	LastReferenceObject = Object;
	LastReferenceClass = Class.Get();
	LastReferenceInterface = Interface.GetObject();
}

void URsDelegateTestListener::OnSparseReferences(AActor* Object, TSubclassOf<AActor> Class,
	TScriptInterface<IRsReferenceDelegateInterface> Interface)
{
	++SparseReferenceCount;
	LastReferenceObject = Object;
	LastReferenceClass = Class.Get();
	LastReferenceInterface = Interface.GetObject();
}

void URsDelegateTestListener::OnSparseConstRefReferences(const AActor* const& Object,
	const TSubclassOf<AActor>& Class, const TScriptInterface<IRsReferenceDelegateInterface>& Interface)
{
	++SparseConstRefCount;
	LastReferenceObject = Object;
	LastReferenceClass = Class.Get();
	LastReferenceInterface = Interface.GetObject();
}

void URsDelegateTestListener::OnWrongReferences(AActor* Object, TSubclassOf<AActor> Class,
	TScriptInterface<IRsOtherReferenceDelegateInterface> Interface)
{
	++WrongReferenceCount;
}

#if WITH_DEV_AUTOMATION_TESTS
int32 URsDelegateTestListener::GetFunctionCallspace(UFunction* Function, FFrame* Stack)
{
	if (RpcProbeFunction != nullptr && Function == RpcProbeFunction)
	{
		OnRpcProbeCallspace.ExecuteIfBound();
		return FunctionCallspace::Local;
	}
	return Super::GetFunctionCallspace(Function, Stack);
}

void URsDelegateTestListener::ProcessEvent(UFunction* Function, void* Params)
{
	if (RpcProbeFunction != nullptr && Function == RpcProbeFunction)
	{
		// A failing regression may reach this point with a stale Params pointer.
		++RpcProbeLocalDispatches;
		return;
	}
	Super::ProcessEvent(Function, Params);
}

bool URsDelegateTestListener::CallRemoteFunction(
	UFunction* Function, void* Params, FOutParmRec* OutParms, FFrame* Stack)
{
	if (RpcProbeFunction != nullptr && Function == RpcProbeFunction)
	{
		++RpcProbeRemoteDispatches;
		return false;
	}
	return Super::CallRemoteFunction(Function, Params, OutParms, Stack);
}

namespace
{
	constexpr ANSICHAR MapQuery[] = "MapQuery";

	TStrongObjectPtr<URsClass> CreateMapOwnerClass(UFunction* Signature)
	{
		// TMap's comma splits the dynamic delegate macro arguments. Link a property
		// on a transient class using the native listener's reflected parameter layout.
		UClass* const BaseClass = UObject::StaticClass();
		TStrongObjectPtr<URsClass> MapOwnerClass(NewObject<URsClass>(GetTransientPackage(), NAME_None, RF_Transient));
		MapOwnerClass->SetSuperStruct(BaseClass);
		MapOwnerClass->ClassFlags = CLASS_Transient;
		MapOwnerClass->ClassWithin = BaseClass->ClassWithin;
		FDelegateProperty* MapProperty = new FDelegateProperty(MapOwnerClass.Get(), FName(UTF8_TO_TCHAR(MapQuery)));
		MapProperty->SignatureFunction = Signature;
		MapOwnerClass->AddCppProperty(MapProperty);
		MapOwnerClass->Bind();
		MapOwnerClass->StaticLink(true);
		MapOwnerClass->AssembleReferenceTokenStream();
		// The post-construction property list is built from the class defaults.
		MapOwnerClass->GetDefaultObject();
		MapOwnerClass->UpdateCustomPropertyListForPostConstruction();
		return MapOwnerClass;
	}
}

IMPLEMENT_SIMPLE_AUTOMATION_TEST(FRsDelegateContainerFrameTest, "Rureal.Interop.DelegateContainerFrame",
	EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

bool FRsDelegateContainerFrameTest::RunTest(const FString& Parameters)
{
	using namespace Bind_RsScript;
	using namespace Bind_UReflection;
	URsDelegateTestListener* Owner = NewObject<URsDelegateTestListener>();
	const uint64 Id = Rureal::Interop::MakeObjectId(Owner);
	const ANSICHAR* Property = "ContainerQuery";
	UFunction* Signature = FindDelegate(Id, Property);
	int32 Shape[3] = {};
	if (!TestNotNull(TEXT("Resolve delegate signature"), Signature)
		|| !TestEqual(TEXT("Describe detachable frame"), DescribeCallFrameV1(Signature, nullptr, -1, Shape), 0)
		|| !TestTrue(TEXT("Bind native listener"), AddDelegate(Id, Property, Id, "QueryContainers")))
	{
		return false;
	}

	using Rureal::Interop::EScriptTypeKind;
	constexpr int32 Array = static_cast<int32>(EScriptTypeKind::Array);
	constexpr int32 Map = static_cast<int32>(EScriptTypeKind::Map);
	constexpr int32 Set = static_cast<int32>(EScriptTypeKind::Set);
	constexpr int32 String = static_cast<int32>(EScriptTypeKind::String);
	constexpr int32 Kind = static_cast<int32>(EScriptTypeKind::Int32);
	Rureal::Interop::FRsScriptValue Seed;
	Seed.Kind = Kind;
	Seed.Bits = 99;
	struct FFrameToken
	{
		uint64 Id = 0;
		~FFrameToken() { if (Id != 0) { ReleaseOwnedCallFrameV1(Id); } }
	};
	for (int32 Length : { 1, 0 })
	{
		FFrameToken Frame;
		uint8* Data = static_cast<uint8*>(CreateOwnedCallFrameV1(Signature, Shape[0], Shape[1], &Frame.Id));
		if (!TestNotNull(TEXT("Create initialized container frame"), Data)
			|| !TestTrue(TEXT("Resize input array"), ResizeParamArray(Data, Signature, 0, Length)))
		{
			return false;
		}
		if (Length > 0 && !TestTrue(TEXT("Write input string"), SetParamArrayString(Data, Signature, 0, 0, "sample")))
		{
			return false;
		}
		if (!TestTrue(TEXT("Seed InOut set"), AddParamSetValue(Data, Signature, 1, &Seed))
			|| !TestTrue(TEXT("Dispatch through the owned frame"), BroadcastDelegate(Id, Property, Data)))
		{
			return false;
		}
		TestEqual(TEXT("Listener saw the array length"), Owner->LastValue, Length);
		TestEqual(TEXT("Pure out array shape matches even when empty"),
			OwnedCallFrameContainerMatchV1(Frame.Id, Data, 2, Array, String, 0), 1);
		TestEqual(TEXT("Wrong container kind on pure out is rejected"),
			OwnedCallFrameContainerMatchV1(Frame.Id, Data, 2, Set, String, 0), 0);
		TestEqual(TEXT("Wrong array element on pure out is rejected"),
			OwnedCallFrameContainerMatchV1(Frame.Id, Data, 2, Array, Kind, 0), 0);
		TestEqual(TEXT("InOut set shape matches"),
			OwnedCallFrameContainerMatchV1(Frame.Id, Data, 1, Set, Kind, 0), 1);
		TestEqual(TEXT("Return array shape matches even when empty"),
			OwnedCallFrameContainerMatchV1(Frame.Id, Data, -1, Array, String, 0), 1);
		TestEqual(TEXT("Return is not a parameter index"),
			OwnedCallFrameContainerMatchV1(Frame.Id, Data, 3, Array, String, 0), 0);
		TestEqual(TEXT("Wrong return container kind is rejected"),
			OwnedCallFrameContainerMatchV1(Frame.Id, Data, -1, Map, Kind, String), 0);
		TestEqual(TEXT("Wrong return element kind is rejected"),
			OwnedCallFrameContainerMatchV1(Frame.Id, Data, -1, Array, Kind, 0), 0);
		TestEqual(TEXT("Pure out array length"), GetParamArrayLength(Data, Signature, 2), Length);
		const int32 SetLength = GetParamSetLength(Data, Signature, 1);
		TestEqual(TEXT("InOut set contains both entries"), SetLength, 2);
		TSet<uint64> Seen;
		for (int32 Index = 0; Index < SetLength; ++Index)
		{
			Seen.Add(GetParamSetElementBits(Data, Signature, 1, Index, Kind));
		}
		TestTrue(TEXT("InOut keeps its seed and publishes the listener's addition"),
			Seen.Contains(Seed.Bits) && Seen.Contains(uint64(Length)));
		if (!TestTrue(TEXT("Return offset is inside the frame"), Shape[2] >= 0 && Shape[2] < Shape[0]))
		{
			return false;
		}
		uint8* Return = Data + Shape[2];
		TestEqual(TEXT("Returned array length"), GetReturnArrayLength(Return, Signature), Length);
		if (Length > 0)
		{
			ANSICHAR Buffer[16] = {};
			TestEqual(TEXT("Returned string byte count"), GetReturnArrayString(Return, Signature, 0, Buffer, UE_ARRAY_COUNT(Buffer)), 6);
			TestEqual(TEXT("Returned string contents"), FString(UTF8_TO_TCHAR(Buffer)), FString(TEXT("sample")));
		}
	}
	TestEqual(TEXT("Listener was called once for each single-cast frame"), Owner->Count, 2);

	for (const ANSICHAR* Event : { "ContainerNotify", "SparseContainerNotify" })
	{
		Signature = FindDelegate(Id, Event);
		if (!TestNotNull(TEXT("Resolve multicast or sparse signature"), Signature)
			|| !TestEqual(TEXT("Describe notification frame"), DescribeCallFrameV1(Signature, nullptr, -1, Shape), 0)
			|| !TestTrue(TEXT("Bind notification listener"), AddDelegate(Id, Event, Id, "OnLabels")))
		{
			return false;
		}
		FFrameToken Frame;
		uint8* Data = static_cast<uint8*>(CreateOwnedCallFrameV1(Signature, Shape[0], Shape[1], &Frame.Id));
		Owner->LastLabel.Reset();
		const int32 Before = Owner->Count;
		if (!TestNotNull(TEXT("Create notification frame"), Data)
			|| !TestTrue(TEXT("Resize notification input"), ResizeParamArray(Data, Signature, 0, 1))
			|| !TestTrue(TEXT("Write notification input"), SetParamArrayString(Data, Signature, 0, 0, Event))
			|| !TestTrue(TEXT("Broadcast container input"), BroadcastDelegate(Id, Event, Data)))
		{
			return false;
		}
		TestEqual(TEXT("Notification listener saw the label"), Owner->LastLabel, FString(UTF8_TO_TCHAR(Event)));
		TestEqual(TEXT("Notification ran once"), Owner->Count, Before + 1);
	}

	const FName EchoMapName = GET_FUNCTION_NAME_CHECKED(URsDelegateTestListener, EchoMap);
	UFunction* const EchoMapFunction = Owner->FindFunction(EchoMapName);
	if (!TestNotNull(TEXT("Resolve reflected map function"), EchoMapFunction))
	{
		return false;
	}

	TStrongObjectPtr<URsClass> MapOwnerClass = CreateMapOwnerClass(EchoMapFunction);

	TStrongObjectPtr<UObject> MapOwner(NewObject<UObject>(GetTransientPackage(), MapOwnerClass.Get(), NAME_None, RF_Transient));
	const uint64 MapOwnerId = Rureal::Interop::MakeObjectId(MapOwner.Get());
	Signature = FindDelegate(MapOwnerId, MapQuery);
	if (!TestTrue(TEXT("Resolve map signature through the delegate property"), Signature == EchoMapFunction)
		|| !TestEqual(TEXT("Describe map frame"), DescribeCallFrameV1(Signature, nullptr, -1, Shape), 0)
		|| !TestTrue(TEXT("Map return offset is inside the frame"), Shape[2] >= 0 && Shape[2] < Shape[0])
		|| !TestTrue(TEXT("Bind map listener through the delegate property"), AddDelegate(MapOwnerId, MapQuery, Id, "EchoMap")))
	{
		return false;
	}
	FFrameToken Frame;
	uint8* Data = static_cast<uint8*>(CreateOwnedCallFrameV1(Signature, Shape[0], Shape[1], &Frame.Id));
	if (!TestNotNull(TEXT("Create owned map frame"), Data))
	{
		return false;
	}
	uint8* Return = Data + Shape[2];
	TestEqual(TEXT("Empty map input matches its shape"),
		OwnedCallFrameContainerMatchV1(Frame.Id, Data, 0, Map, Kind, String), 1);
	TestEqual(TEXT("Empty map return matches its shape"),
		OwnedCallFrameContainerMatchV1(Frame.Id, Data, -1, Map, Kind, String), 1);
	TestEqual(TEXT("Wrong map value type is rejected on an empty map"),
		OwnedCallFrameContainerMatchV1(Frame.Id, Data, -1, Map, Kind, Kind), 0);
	TestEqual(TEXT("Wrong map key type is rejected on an empty map"),
		OwnedCallFrameContainerMatchV1(Frame.Id, Data, -1, Map, String, String), 0);
	TestEqual(TEXT("Valid empty map has length zero"), GetReturnMapLength(Return, Signature), 0);
	Rureal::Interop::FRsScriptValue Label;
	Label.Kind = String;
	Label.String = "mapped";
	if (!TestTrue(TEXT("Write integer/string map entry"), AddParamMapValue(Data, Signature, 0, &Seed, &Label)))
	{
		return false;
	}
	const int32 BeforeMapDispatch = Owner->Count;
	if (!TestTrue(TEXT("Broadcast map delegate through the owned frame"), BroadcastDelegate(MapOwnerId, MapQuery, Data)))
	{
		return false;
	}
	TestEqual(TEXT("Map delegate dispatched exactly once"), Owner->Count, BeforeMapDispatch + 1);
	TestEqual(TEXT("Map delegate listener received the entry"), Owner->LastValue, 1);
	TestEqual(TEXT("Returned map contains the entry"), GetReturnMapLength(Return, Signature), 1);
	TestEqual(TEXT("Returned map key"), GetReturnMapBits(Return, Signature, 0, Kind, true), Seed.Bits);
	ANSICHAR Buffer[16] = {};
	TestEqual(TEXT("Returned map value byte count"), GetReturnMapString(Return, Signature, 0, Buffer, UE_ARRAY_COUNT(Buffer), false), 6);
	TestEqual(TEXT("Returned map value"), FString(UTF8_TO_TCHAR(Buffer)), FString(TEXT("mapped")));
	return true;
}

IMPLEMENT_SIMPLE_AUTOMATION_TEST(FRsGeneratedMapDelegateTest, "Rureal.Interop.GeneratedMapDelegate",
	EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

bool FRsGeneratedMapDelegateTest::RunTest(const FString& Parameters)
{
	URsClass* ScriptClass = FRurealModule::Get().GetRuntimeHost().FindScriptClass(TEXT("ATestRustActor"));
	if (!TestNotNull(TEXT("Load the project's rureal_template script fixture"), ScriptClass))
	{
		return false;
	}
	UFunction* Probe = ScriptClass->FindFunctionByName(TEXT("ProbeGeneratedMapDelegate"));
	if (!TestNotNull(TEXT("Find the compiled Rust Map delegate probe"), Probe)
		|| !TestTrue(TEXT("Probe is static"), Probe->HasAnyFunctionFlags(FUNC_Static)))
	{
		return false;
	}
	const FUInt64Property* OwnerParam = FindFProperty<FUInt64Property>(Probe, TEXT("OwnerId"));
	const FUInt64Property* ListenerParam = FindFProperty<FUInt64Property>(Probe, TEXT("ListenerId"));
	const FIntProperty* CaseParam = FindFProperty<FIntProperty>(Probe, TEXT("CaseIndex"));
	const FBoolProperty* Result = CastField<FBoolProperty>(Probe->GetReturnProperty());
	if (!TestNotNull(TEXT("OwnerId parameter"), OwnerParam)
		|| !TestNotNull(TEXT("ListenerId parameter"), ListenerParam)
		|| !TestNotNull(TEXT("CaseIndex parameter"), CaseParam)
		|| !TestNotNull(TEXT("Boolean probe result"), Result))
	{
		return false;
	}

	TStrongObjectPtr<URsDelegateTestListener> Listener(NewObject<URsDelegateTestListener>());
	UFunction* Signature = Listener->FindFunction(GET_FUNCTION_NAME_CHECKED(URsDelegateTestListener, QueryMaps));
	if (!TestNotNull(TEXT("Resolve reflected Map InOut and Out listener"), Signature))
	{
		return false;
	}
	TStrongObjectPtr<URsClass> MapOwnerClass = CreateMapOwnerClass(Signature);
	TStrongObjectPtr<UObject> MapOwner(NewObject<UObject>(GetTransientPackage(), MapOwnerClass.Get(), NAME_None, RF_Transient));
	const uint64 OwnerId = Rureal::Interop::MakeObjectId(MapOwner.Get());
	const uint64 ListenerId = Rureal::Interop::MakeObjectId(Listener.Get());
	UObject* ProbeObject = ScriptClass->GetDefaultObject();
	const auto InvokeProbe = [&](int32 CaseIndex)
	{
		FStructOnScope Frame(Probe);
		uint8* Data = Frame.GetStructMemory();
		OwnerParam->SetPropertyValue_InContainer(Data, OwnerId);
		ListenerParam->SetPropertyValue_InContainer(Data, ListenerId);
		CaseParam->SetPropertyValue_InContainer(Data, CaseIndex);
		ProbeObject->ProcessEvent(Probe, Data);
		return Result->GetPropertyValue_InContainer(Data);
	};

	if (!TestTrue(TEXT("Generated binding returns empty Map return, InOut, and Out slots"), InvokeProbe(0)))
	{
		return false;
	}
	TestEqual(TEXT("Empty map reached the listener once"), Listener->Count, 1);
	TestEqual(TEXT("Listener received an empty map"), Listener->LastValue, 0);
	if (!TestTrue(TEXT("Generated binding round-trips Map input and writes back distinct InOut and pure Out maps"), InvokeProbe(1)))
	{
		return false;
	}
	TestEqual(TEXT("Populated map reached the listener once"), Listener->Count, 2);
	TestEqual(TEXT("Listener received both entries"), Listener->LastValue, 2);

	TestTrue(TEXT("Generated unbind succeeds and execution reports no binding"), InvokeProbe(3));
	TestEqual(TEXT("Execution after unbind did not invoke the listener"), Listener->Count, 2);
	TestTrue(TEXT("Generated unbind succeeds again on the already empty slot"), InvokeProbe(3));
	TestEqual(TEXT("Execution after repeated unbind did not invoke the listener"), Listener->Count, 2);

	AddExpectedError(TEXT("delegate: return slot mismatch or unavailable codec for MapQuery"),
		EAutomationExpectedErrorFlags::Contains, 1);
	TestTrue(TEXT("Stale generated return type rejects an empty Map without changing InOut or Out"), InvokeProbe(2));
	TestEqual(TEXT("Rejected signature did not invoke the listener"), Listener->Count, 2);
	return true;
}

IMPLEMENT_SIMPLE_AUTOMATION_TEST(FRsGeneratedReferenceDelegateTest, "Rureal.Interop.GeneratedReferenceDelegate",
	EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

bool FRsGeneratedReferenceDelegateTest::RunTest(const FString& Parameters)
{
	URsClass* ScriptClass = FRurealModule::Get().GetRuntimeHost().FindScriptClass(TEXT("ATestRustActor"));
	if (!TestNotNull(TEXT("Load the project's rureal_template script fixture"), ScriptClass))
	{
		return false;
	}
	UFunction* Probe = ScriptClass->FindFunctionByName(TEXT("ProbeGeneratedReferenceDelegate"));
	if (!TestNotNull(TEXT("Find the compiled Rust reference delegate probe"), Probe)
		|| !TestTrue(TEXT("Probe is static"), Probe->HasAnyFunctionFlags(FUNC_Static)))
	{
		return false;
	}
	const FUInt64Property* OwnerParam = FindFProperty<FUInt64Property>(Probe, TEXT("OwnerId"));
	const FUInt64Property* ListenerParam = FindFProperty<FUInt64Property>(Probe, TEXT("ListenerId"));
	const FUInt64Property* ObjectParam = FindFProperty<FUInt64Property>(Probe, TEXT("ObjectId"));
	const FUInt64Property* ClassParam = FindFProperty<FUInt64Property>(Probe, TEXT("ClassId"));
	const FUInt64Property* InterfaceParam = FindFProperty<FUInt64Property>(Probe, TEXT("InterfaceId"));
	const FIntProperty* CaseParam = FindFProperty<FIntProperty>(Probe, TEXT("CaseIndex"));
	const FBoolProperty* Result = CastField<FBoolProperty>(Probe->GetReturnProperty());
	if (!TestNotNull(TEXT("OwnerId parameter"), OwnerParam)
		|| !TestNotNull(TEXT("ListenerId parameter"), ListenerParam)
		|| !TestNotNull(TEXT("ObjectId parameter"), ObjectParam)
		|| !TestNotNull(TEXT("ClassId parameter"), ClassParam)
		|| !TestNotNull(TEXT("InterfaceId parameter"), InterfaceParam)
		|| !TestNotNull(TEXT("CaseIndex parameter"), CaseParam)
		|| !TestNotNull(TEXT("Boolean probe result"), Result))
	{
		return false;
	}

	TStrongObjectPtr<URsReferenceDelegateTestOwner> Owner(NewObject<URsReferenceDelegateTestOwner>());
	TStrongObjectPtr<URsWrongReferenceDelegateTestOwner> WrongOwner(NewObject<URsWrongReferenceDelegateTestOwner>());
	TStrongObjectPtr<URsDelegateTestListener> Listener(NewObject<URsDelegateTestListener>());
	TStrongObjectPtr<URsReferenceDelegateTarget> InterfaceTarget(NewObject<URsReferenceDelegateTarget>());
	APawn* const ObjectValue = Cast<APawn>(APawn::StaticClass()->GetDefaultObject());
	UClass* const ClassValue = APawn::StaticClass();
	UObject* const InterfaceValue = InterfaceTarget.Get();
	const uint64 OwnerId = Rureal::Interop::MakeObjectId(Owner.Get());
	const uint64 WrongOwnerId = Rureal::Interop::MakeObjectId(WrongOwner.Get());
	const uint64 ListenerId = Rureal::Interop::MakeObjectId(Listener.Get());
	const uint64 ObjectId = Rureal::Interop::MakeObjectId(ObjectValue);
	const uint64 ClassId = Rureal::Interop::MakeObjectId(ClassValue);
	const uint64 InterfaceId = Rureal::Interop::MakeObjectId(InterfaceValue);
	UObject* ProbeObject = ScriptClass->GetDefaultObject();
	const auto InvokeProbe = [&](uint64 ProbeOwnerId, int32 CaseIndex)
	{
		FStructOnScope Frame(Probe);
		uint8* Data = Frame.GetStructMemory();
		OwnerParam->SetPropertyValue_InContainer(Data, ProbeOwnerId);
		ListenerParam->SetPropertyValue_InContainer(Data, ListenerId);
		ObjectParam->SetPropertyValue_InContainer(Data, ObjectId);
		ClassParam->SetPropertyValue_InContainer(Data, ClassId);
		InterfaceParam->SetPropertyValue_InContainer(Data, InterfaceId);
		CaseParam->SetPropertyValue_InContainer(Data, CaseIndex);
		ProbeObject->ProcessEvent(Probe, Data);
		return Result->GetPropertyValue_InContainer(Data);
	};

	if (!TestTrue(TEXT("Exact object, class, and interface slots pass pre-dispatch matching"), InvokeProbe(OwnerId, 0)))
	{
		return false;
	}
	TestEqual(TEXT("Exact slots invoked the listener once"), Listener->ReferenceCount, 1);
	TestTrue(TEXT("Listener received the object value"), Listener->LastReferenceObject == ObjectValue);
	TestTrue(TEXT("Listener received the class value"), Listener->LastReferenceClass == ClassValue);
	TestTrue(TEXT("Listener received the interface value"), Listener->LastReferenceInterface == InterfaceValue);

	TestFalse(TEXT("A stale object path is rejected before dispatch"), InvokeProbe(OwnerId, 1));
	TestEqual(TEXT("Rejected object path did not invoke the listener"), Listener->ReferenceCount, 1);
	TestFalse(TEXT("A stale class path is rejected before dispatch"), InvokeProbe(OwnerId, 2));
	TestEqual(TEXT("Rejected class path did not invoke the listener"), Listener->ReferenceCount, 1);
	TestFalse(TEXT("A stale interface path is rejected before dispatch"), InvokeProbe(OwnerId, 3));
	TestEqual(TEXT("Rejected interface path did not invoke the listener"), Listener->ReferenceCount, 1);
	TestFalse(TEXT("A wrong live slot kind is rejected before dispatch"), InvokeProbe(OwnerId, 5));
	TestEqual(TEXT("Rejected slot kind did not invoke the listener"), Listener->ReferenceCount, 1);
	TestTrue(TEXT("A wrong live interface slot is rejected before dispatch"), InvokeProbe(WrongOwnerId, 6));
	TestEqual(TEXT("Rejected live slot did not invoke the listener"), Listener->ReferenceCount, 1);
	TestEqual(TEXT("Rejected live slot did not invoke the wrong-signature listener"), Listener->WrongReferenceCount, 0);

	TestTrue(TEXT("Generated unbind clears the reference delegate and execution reports no binding"), InvokeProbe(OwnerId, 4));
	TestEqual(TEXT("Execution with no binding did not invoke the listener"), Listener->ReferenceCount, 1);
	return true;
}

IMPLEMENT_SIMPLE_AUTOMATION_TEST(FRsGeneratedReferenceDirectionDelegateTest,
	"Rureal.Interop.GeneratedReferenceDirectionDelegate",
	EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

bool FRsGeneratedReferenceDirectionDelegateTest::RunTest(const FString& Parameters)
{
	URsClass* ScriptClass = FRurealModule::Get().GetRuntimeHost().FindScriptClass(TEXT("ATestRustActor"));
	if (!TestNotNull(TEXT("Load the project's rureal_template script fixture"), ScriptClass))
	{
		return false;
	}
	UFunction* Probe = ScriptClass->FindFunctionByName(TEXT("ProbeGeneratedReferenceDirectionDelegate"));
	if (!TestNotNull(TEXT("Find the compiled Rust reference direction probe"), Probe)
		|| !TestTrue(TEXT("Probe is static"), Probe->HasAnyFunctionFlags(FUNC_Static)))
	{
		return false;
	}
	const FUInt64Property* OwnerParam = FindFProperty<FUInt64Property>(Probe, TEXT("OwnerId"));
	const FUInt64Property* ListenerParam = FindFProperty<FUInt64Property>(Probe, TEXT("ListenerId"));
	const FUInt64Property* MulticastOwnerParam = FindFProperty<FUInt64Property>(Probe, TEXT("MulticastOwnerId"));
	const FUInt64Property* SparseOwnerParam = FindFProperty<FUInt64Property>(Probe, TEXT("SparseOwnerId"));
	const FUInt64Property* ObjectParam = FindFProperty<FUInt64Property>(Probe, TEXT("ObjectId"));
	const FUInt64Property* ClassParam = FindFProperty<FUInt64Property>(Probe, TEXT("ClassId"));
	const FUInt64Property* InterfaceParam = FindFProperty<FUInt64Property>(Probe, TEXT("InterfaceId"));
	const FUInt64Property* ReplacementObjectParam = FindFProperty<FUInt64Property>(Probe, TEXT("ReplacementObjectId"));
	const FUInt64Property* ReplacementClassParam = FindFProperty<FUInt64Property>(Probe, TEXT("ReplacementClassId"));
	const FUInt64Property* ReplacementInterfaceParam = FindFProperty<FUInt64Property>(Probe, TEXT("ReplacementInterfaceId"));
	const FIntProperty* CaseParam = FindFProperty<FIntProperty>(Probe, TEXT("CaseIndex"));
	const FBoolProperty* Result = CastField<FBoolProperty>(Probe->GetReturnProperty());
	if (!TestNotNull(TEXT("OwnerId parameter"), OwnerParam)
		|| !TestNotNull(TEXT("ListenerId parameter"), ListenerParam)
		|| !TestNotNull(TEXT("MulticastOwnerId parameter"), MulticastOwnerParam)
		|| !TestNotNull(TEXT("SparseOwnerId parameter"), SparseOwnerParam)
		|| !TestNotNull(TEXT("ObjectId parameter"), ObjectParam)
		|| !TestNotNull(TEXT("ClassId parameter"), ClassParam)
		|| !TestNotNull(TEXT("InterfaceId parameter"), InterfaceParam)
		|| !TestNotNull(TEXT("ReplacementObjectId parameter"), ReplacementObjectParam)
		|| !TestNotNull(TEXT("ReplacementClassId parameter"), ReplacementClassParam)
		|| !TestNotNull(TEXT("ReplacementInterfaceId parameter"), ReplacementInterfaceParam)
		|| !TestNotNull(TEXT("CaseIndex parameter"), CaseParam)
		|| !TestNotNull(TEXT("Boolean probe result"), Result))
	{
		return false;
	}

	TStrongObjectPtr<URsReferenceDelegateTestOwner> Owner(NewObject<URsReferenceDelegateTestOwner>());
	TStrongObjectPtr<URsReferenceMulticastTestOwner> MulticastOwner(NewObject<URsReferenceMulticastTestOwner>());
	TStrongObjectPtr<URsReferenceSparseTestOwner> SparseOwner(NewObject<URsReferenceSparseTestOwner>());
	TStrongObjectPtr<URsDelegateTestListener> Listener(NewObject<URsDelegateTestListener>());
	TStrongObjectPtr<URsReferenceDelegateTarget> InterfaceTarget(NewObject<URsReferenceDelegateTarget>());
	TStrongObjectPtr<URsReferenceDelegateTarget> ReplacementInterfaceTarget(NewObject<URsReferenceDelegateTarget>());
	APawn* const ObjectValue = Cast<APawn>(APawn::StaticClass()->GetDefaultObject());
	AActor* const ReplacementObjectValue = Cast<AActor>(AActor::StaticClass()->GetDefaultObject());
	UClass* const ClassValue = APawn::StaticClass();
	UClass* const ReplacementClassValue = AActor::StaticClass();
	UObject* const InterfaceValue = InterfaceTarget.Get();
	UObject* const ReplacementInterfaceValue = ReplacementInterfaceTarget.Get();
	if (!TestNotNull(TEXT("Object value fixture"), ObjectValue)
		|| !TestNotNull(TEXT("Replacement object fixture"), ReplacementObjectValue))
	{
		return false;
	}

	Listener->ReplacementObject = ReplacementObjectValue;
	Listener->ReplacementClass = ReplacementClassValue;
	Listener->ReplacementInterface.SetObject(ReplacementInterfaceTarget.Get());
	Listener->ReplacementInterface.SetInterface(ReplacementInterfaceTarget.Get());

	const uint64 OwnerId = Rureal::Interop::MakeObjectId(Owner.Get());
	const uint64 MulticastOwnerId = Rureal::Interop::MakeObjectId(MulticastOwner.Get());
	const uint64 SparseOwnerId = Rureal::Interop::MakeObjectId(SparseOwner.Get());
	const uint64 ListenerId = Rureal::Interop::MakeObjectId(Listener.Get());
	const uint64 ObjectId = Rureal::Interop::MakeObjectId(ObjectValue);
	const uint64 ClassId = Rureal::Interop::MakeObjectId(ClassValue);
	const uint64 InterfaceId = Rureal::Interop::MakeObjectId(InterfaceValue);
	const uint64 ReplacementObjectId = Rureal::Interop::MakeObjectId(ReplacementObjectValue);
	const uint64 ReplacementClassId = Rureal::Interop::MakeObjectId(ReplacementClassValue);
	const uint64 ReplacementInterfaceId = Rureal::Interop::MakeObjectId(ReplacementInterfaceValue);
	UObject* ProbeObject = ScriptClass->GetDefaultObject();
	const auto InvokeProbe = [&](int32 CaseIndex)
	{
		FStructOnScope Frame(Probe);
		uint8* Data = Frame.GetStructMemory();
		OwnerParam->SetPropertyValue_InContainer(Data, OwnerId);
		ListenerParam->SetPropertyValue_InContainer(Data, ListenerId);
		MulticastOwnerParam->SetPropertyValue_InContainer(Data, MulticastOwnerId);
		SparseOwnerParam->SetPropertyValue_InContainer(Data, SparseOwnerId);
		ObjectParam->SetPropertyValue_InContainer(Data, ObjectId);
		ClassParam->SetPropertyValue_InContainer(Data, ClassId);
		InterfaceParam->SetPropertyValue_InContainer(Data, InterfaceId);
		ReplacementObjectParam->SetPropertyValue_InContainer(Data, ReplacementObjectId);
		ReplacementClassParam->SetPropertyValue_InContainer(Data, ReplacementClassId);
		ReplacementInterfaceParam->SetPropertyValue_InContainer(Data, ReplacementInterfaceId);
		CaseParam->SetPropertyValue_InContainer(Data, CaseIndex);
		ProbeObject->ProcessEvent(Probe, Data);
		return Result->GetPropertyValue_InContainer(Data);
	};

	if (!TestTrue(TEXT("Single-cast ConstRef slots dispatch with the caller's references"), InvokeProbe(0)))
	{
		return false;
	}
	TestEqual(TEXT("ConstRef listener ran once"), Listener->ConstRefCount, 1);
	TestTrue(TEXT("ConstRef received the object value"), Listener->LastReferenceObject == ObjectValue);
	TestTrue(TEXT("ConstRef received the class value"), Listener->LastReferenceClass == ClassValue);
	TestTrue(TEXT("ConstRef received the interface value"), Listener->LastReferenceInterface == InterfaceValue);

	if (!TestTrue(TEXT("Single-cast InOut slots publish the listener's replacements"), InvokeProbe(1)))
	{
		return false;
	}
	TestEqual(TEXT("InOut listener ran once"), Listener->InOutCount, 1);
	TestTrue(TEXT("InOut received the caller's object"), Listener->LastInOutObject == ObjectValue);
	TestTrue(TEXT("InOut received the caller's class"), Listener->LastInOutClass == ClassValue);
	TestTrue(TEXT("InOut received the caller's interface"), Listener->LastInOutInterface == InterfaceValue);

	if (!TestTrue(TEXT("Single-cast pure Out slots publish replacements without caller sentinels"), InvokeProbe(2)))
	{
		return false;
	}
	TestEqual(TEXT("Out listener ran once"), Listener->OutCount, 1);
	TestTrue(TEXT("Pure Out slots did not receive the caller's sentinels"), Listener->bOutInputsEmpty);

	if (!TestTrue(TEXT("Multicast In reference inputs dispatch"), InvokeProbe(3)))
	{
		return false;
	}
	TestEqual(TEXT("Multicast In listener ran once"), Listener->MulticastReferenceCount, 1);
	TestTrue(TEXT("Multicast In received the object value"), Listener->LastReferenceObject == ObjectValue);
	TestTrue(TEXT("Multicast In received the class value"), Listener->LastReferenceClass == ClassValue);
	TestTrue(TEXT("Multicast In received the interface value"), Listener->LastReferenceInterface == InterfaceValue);

	if (!TestTrue(TEXT("Multicast ConstRef reference inputs dispatch"), InvokeProbe(4)))
	{
		return false;
	}
	TestEqual(TEXT("Multicast ConstRef listener ran once"), Listener->MulticastConstRefCount, 1);
	TestTrue(TEXT("Multicast ConstRef received the object value"), Listener->LastReferenceObject == ObjectValue);
	TestTrue(TEXT("Multicast ConstRef received the class value"), Listener->LastReferenceClass == ClassValue);
	TestTrue(TEXT("Multicast ConstRef received the interface value"), Listener->LastReferenceInterface == InterfaceValue);

	if (!TestTrue(TEXT("Sparse In reference inputs dispatch"), InvokeProbe(5)))
	{
		return false;
	}
	TestEqual(TEXT("Sparse In listener ran once"), Listener->SparseReferenceCount, 1);
	TestTrue(TEXT("Sparse In received the object value"), Listener->LastReferenceObject == ObjectValue);
	TestTrue(TEXT("Sparse In received the class value"), Listener->LastReferenceClass == ClassValue);
	TestTrue(TEXT("Sparse In received the interface value"), Listener->LastReferenceInterface == InterfaceValue);

	if (!TestTrue(TEXT("Sparse ConstRef reference inputs dispatch"), InvokeProbe(6)))
	{
		return false;
	}
	TestEqual(TEXT("Sparse ConstRef listener ran once"), Listener->SparseConstRefCount, 1);
	TestTrue(TEXT("Sparse ConstRef received the object value"), Listener->LastReferenceObject == ObjectValue);
	TestTrue(TEXT("Sparse ConstRef received the class value"), Listener->LastReferenceClass == ClassValue);
	TestTrue(TEXT("Sparse ConstRef received the interface value"), Listener->LastReferenceInterface == InterfaceValue);

	AddExpectedError(TEXT("slot mismatch or unavailable codec for InOutQuery"),
		EAutomationExpectedErrorFlags::Contains, 1);
	TestTrue(TEXT("A stale InOut slot kind is rejected before dispatch"), InvokeProbe(7));
	TestEqual(TEXT("Rejected InOut slot kind did not invoke the listener"), Listener->InOutCount, 1);

	AddExpectedError(TEXT("slot mismatch or unavailable codec for OutQuery"),
		EAutomationExpectedErrorFlags::Contains, 1);
	TestTrue(TEXT("A stale Out slot path is rejected before dispatch"), InvokeProbe(8));
	TestEqual(TEXT("Rejected Out slot path did not invoke the listener"), Listener->OutCount, 1);

	AddExpectedError(TEXT("direction mismatch"), EAutomationExpectedErrorFlags::Contains, 1);
	AddExpectedError(TEXT("rejected signature layout or buffer for InValueNotify"),
		EAutomationExpectedErrorFlags::Contains, 1);
	TestTrue(TEXT("A stale multicast direction is rejected before dispatch"), InvokeProbe(9));
	TestEqual(TEXT("Rejected multicast direction did not invoke the listener"), Listener->MulticastReferenceCount, 1);

	AddExpectedError(TEXT("direction mismatch"), EAutomationExpectedErrorFlags::Contains, 1);
	AddExpectedError(TEXT("rejected signature layout or buffer for SparseReferenceNotify"),
		EAutomationExpectedErrorFlags::Contains, 1);
	TestTrue(TEXT("A stale sparse direction is rejected before dispatch"), InvokeProbe(10));
	TestEqual(TEXT("Rejected sparse direction did not invoke the listener"), Listener->SparseReferenceCount, 1);
	return true;
}

namespace
{
	using FKeyedDelegatePair = bool (RUREAL_KEYED_CC *)(uint64, const ANSICHAR*, uint64, const ANSICHAR*);
	using FKeyedDelegateBroadcast = bool (RUREAL_KEYED_CC *)(uint64, const ANSICHAR*, uint8*);

	template <typename T>
	T ResolveKeyedDelegateOperation(const ANSICHAR* Key)
	{
		return reinterpret_cast<T>(FRsBindsRegistry::GetBoundFunction("Bind_RsScript", Key,
			GetRurealFunctionSize(static_cast<T>(nullptr))));
	}

	/** The four published Bind_RsScript keys, resolved through the registry. */
	struct FKeyedDelegateApi
	{
		FKeyedDelegatePair Add = ResolveKeyedDelegateOperation<FKeyedDelegatePair>(
			"Bind_RsScript_AddDelegate_v1_bool_u64_utf8_u64_utf8_c64");
		FKeyedDelegatePair Remove = ResolveKeyedDelegateOperation<FKeyedDelegatePair>(
			"Bind_RsScript_RemoveDelegate_v1_bool_u64_utf8_u64_utf8_c64");
		FKeyedDelegatePair Contains = ResolveKeyedDelegateOperation<FKeyedDelegatePair>(
			"Bind_RsScript_ContainsDelegate_v1_bool_u64_utf8_u64_utf8_c64");
		FKeyedDelegateBroadcast Broadcast = ResolveKeyedDelegateOperation<FKeyedDelegateBroadcast>(
			"Bind_RsScript_BroadcastDelegate_v1_bool_u64_utf8_bytes_c64");
	};

	/** Transient class plus owner used to probe one reflected delegate signature. */
	struct FSignatureProbe
	{
		TStrongObjectPtr<URsClass> Class;
		TStrongObjectPtr<UObject> Owner;
		FDelegateProperty* Property = nullptr;
		uint64 OwnerId = 0;

		uint8* Data() const
		{
			return Property != nullptr ? Property->ContainerPtrToValuePtr<uint8>(Owner.Get()) : nullptr;
		}
	};

	/** Links a singlecast delegate property to an arbitrary reflected signature. */
	FSignatureProbe CreateSignatureProbe(UFunction* Signature, const TCHAR* PropertyName, bool bReadOnly = false)
	{
		UClass* const BaseClass = UObject::StaticClass();
		FSignatureProbe Probe;
		Probe.Class = TStrongObjectPtr<URsClass>(NewObject<URsClass>(GetTransientPackage(), NAME_None, RF_Transient));
		Probe.Class->SetSuperStruct(BaseClass);
		Probe.Class->ClassFlags = CLASS_Transient;
		Probe.Class->ClassWithin = BaseClass->ClassWithin;
		Probe.Property = new FDelegateProperty(Probe.Class.Get(), FName(PropertyName));
		Probe.Property->SignatureFunction = Signature;
		if (bReadOnly)
		{
			Probe.Property->SetPropertyFlags(CPF_BlueprintReadOnly);
		}
		Probe.Class->AddCppProperty(Probe.Property);
		Probe.Class->Bind();
		Probe.Class->StaticLink(true);
		Probe.Class->AssembleReferenceTokenStream();
		Probe.Class->GetDefaultObject();
		Probe.Class->UpdateCustomPropertyListForPostConstruction();
		Probe.Owner = TStrongObjectPtr<UObject>(
			NewObject<UObject>(GetTransientPackage(), Probe.Class.Get(), NAME_None, RF_Transient));
		Probe.OwnerId = Rureal::Interop::MakeObjectId(Probe.Owner.Get());
		return Probe;
	}
}

IMPLEMENT_SIMPLE_AUTOMATION_TEST(FRsNativeDelegateSignatureTest, "Rureal.Interop.NativeDelegateSignature",
	EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

/** Admission is decided by the property's reflected signature before any storage changes. */
bool FRsNativeDelegateSignatureTest::RunTest(const FString& Parameters)
{
	(void)Parameters;
	const FKeyedDelegateApi Api;
	if (!TestTrue(TEXT("Resolve the published Add operation"), Api.Add != nullptr)
		|| !TestTrue(TEXT("Resolve the published Remove operation"), Api.Remove != nullptr)
		|| !TestTrue(TEXT("Resolve the published Contains operation"), Api.Contains != nullptr))
	{
		return false;
	}

	UClass* const ActorClass = AActor::StaticClass();
	UObject* const ActorTarget = ActorClass->GetDefaultObject();
	UFunction* const Location = ActorClass->FindFunctionByName(TEXT("K2_GetActorLocation"));
	UFunction* const Rotation = ActorClass->FindFunctionByName(TEXT("K2_GetActorRotation"));
	if (!TestNotNull(TEXT("Actor location fixture"), Location)
		|| !TestNotNull(TEXT("Actor rotation fixture"), Rotation)
		|| !TestNotNull(TEXT("Actor binding target"), ActorTarget))
	{
		return false;
	}

	FSignatureProbe Probe = CreateSignatureProbe(Location, TEXT("SignatureFixture"));
	const uint64 TargetId = Rureal::Interop::MakeObjectId(ActorTarget);
	if (!TestTrue(TEXT("Probe owner and target have live ids"), Probe.OwnerId != 0 && TargetId != 0))
	{
		return false;
	}

	TestTrue(TEXT("A signature-compatible native function binds"),
		Api.Add(Probe.OwnerId, "SignatureFixture", TargetId, "K2_GetActorLocation"));
	TestTrue(TEXT("The admitted pair is present"),
		Api.Contains(Probe.OwnerId, "SignatureFixture", TargetId, "K2_GetActorLocation"));
	TestFalse(TEXT("An incompatible return type is rejected before binding"),
		Api.Add(Probe.OwnerId, "SignatureFixture", TargetId, "K2_GetActorRotation"));
	TestFalse(TEXT("An unknown target function is rejected"),
		Api.Add(Probe.OwnerId, "SignatureFixture", TargetId, "RurealMissingDelegateTarget"));
	TestFalse(TEXT("A zero target is rejected"),
		Api.Add(Probe.OwnerId, "SignatureFixture", 0, "K2_GetActorLocation"));
	TestFalse(TEXT("An id without a live serial does not identify a UObject target"),
		Api.Add(Probe.OwnerId, "SignatureFixture", TargetId & 0xffffffffull, "K2_GetActorLocation"));
	TestTrue(TEXT("Rejected binds kept the original pair"),
		Api.Contains(Probe.OwnerId, "SignatureFixture", TargetId, "K2_GetActorLocation"));

	// A static function whose reflected signature matches the property's is still rejected.
	UClass* const StringClass = UKismetStringLibrary::StaticClass();
	UObject* const StringTarget = StringClass->GetDefaultObject();
	UFunction* const Concat = StringClass->FindFunctionByName(
		GET_FUNCTION_NAME_CHECKED(UKismetStringLibrary, Concat_StrStr));
	if (!TestNotNull(TEXT("Static string fixture"), Concat)
		|| !TestNotNull(TEXT("Static string target"), StringTarget))
	{
		return false;
	}
	FSignatureProbe StaticProbe = CreateSignatureProbe(Concat, TEXT("StaticFixture"));
	TestFalse(TEXT("A static target function is rejected"),
		Api.Add(StaticProbe.OwnerId, "StaticFixture",
			Rureal::Interop::MakeObjectId(StringTarget), "Concat_StrStr"));

	// 参数形状相同但类型不同的目标同样必须在写入存储前被拒绝。
	const FMulticastDelegateProperty* const ContainerProperty = FindFProperty<FMulticastDelegateProperty>(
		URsDelegateTestListener::StaticClass(), TEXT("ContainerNotify"));
	TStrongObjectPtr<URsDelegateTestListener> ContainerTarget(NewObject<URsDelegateTestListener>());
	if (!TestNotNull(TEXT("Container signature fixture"), ContainerProperty)
		|| !TestNotNull(TEXT("Container signature function"), ContainerProperty->SignatureFunction.Get())
		|| !TestNotNull(TEXT("Container binding target"), ContainerTarget.Get()))
	{
		return false;
	}
	FSignatureProbe ContainerProbe = CreateSignatureProbe(
		ContainerProperty->SignatureFunction, TEXT("ContainerFixture"));
	const uint64 ContainerTargetId = Rureal::Interop::MakeObjectId(ContainerTarget.Get());
	TestTrue(TEXT("A parameter-compatible target binds"),
		Api.Add(ContainerProbe.OwnerId, "ContainerFixture", ContainerTargetId, "OnLabels"));
	TestFalse(TEXT("A different parameter type is rejected before binding"),
		Api.Add(ContainerProbe.OwnerId, "ContainerFixture", ContainerTargetId, "OnTest"));
	TestTrue(TEXT("The rejected parameter target kept the original pair"),
		Api.Contains(ContainerProbe.OwnerId, "ContainerFixture", ContainerTargetId, "OnLabels"));
	// 委托签名函数与属性共享参数帧，但没有可分派的函数体，不能成为绑定目标。
	TestFalse(TEXT("A delegate signature function is never a target"),
		URsFunction::MatchesReflectedSignature(
			ContainerProperty->SignatureFunction, ContainerProperty->SignatureFunction));
	TestTrue(TEXT("Removing the parameter-compatible pair succeeds"),
		Api.Remove(ContainerProbe.OwnerId, "ContainerFixture", ContainerTargetId, "OnLabels"));

	// A writable, non-delegate property has no bindable signature.
	TStrongObjectPtr<URsDelegateTestListener> Listener(NewObject<URsDelegateTestListener>());
	TestFalse(TEXT("A non-delegate property is rejected"),
		Api.Add(Rureal::Interop::MakeObjectId(Listener.Get()), "ReplacementObject", TargetId,
			"K2_GetActorLocation"));

	TestTrue(TEXT("Removing the exact admitted pair succeeds"),
		Api.Remove(Probe.OwnerId, "SignatureFixture", TargetId, "K2_GetActorLocation"));
	TestFalse(TEXT("The removed pair is no longer present"),
		Api.Contains(Probe.OwnerId, "SignatureFixture", TargetId, "K2_GetActorLocation"));
	return true;
}

IMPLEMENT_SIMPLE_AUTOMATION_TEST(FRsNativeDelegateRemovalTest, "Rureal.Interop.NativeDelegateRemoval",
	EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

/** Removal accepts only the exact bound pair, and the clear sentinel is singlecast-only. */
bool FRsNativeDelegateRemovalTest::RunTest(const FString& Parameters)
{
	(void)Parameters;
	const FKeyedDelegateApi Api;
	if (!TestTrue(TEXT("Resolve the published Add operation"), Api.Add != nullptr)
		|| !TestTrue(TEXT("Resolve the published Remove operation"), Api.Remove != nullptr)
		|| !TestTrue(TEXT("Resolve the published Contains operation"), Api.Contains != nullptr)
		|| !TestTrue(TEXT("Resolve the published Broadcast operation"), Api.Broadcast != nullptr))
	{
		return false;
	}

	TStrongObjectPtr<URsDelegateTestListener> First(NewObject<URsDelegateTestListener>());
	TStrongObjectPtr<URsDelegateTestListener> Second(NewObject<URsDelegateTestListener>());
	TStrongObjectPtr<URsReferenceDelegateTestOwner> SingleOwner(NewObject<URsReferenceDelegateTestOwner>());
	TStrongObjectPtr<URsReferenceMulticastTestOwner> MultiOwner(NewObject<URsReferenceMulticastTestOwner>());
	const uint64 FirstId = Rureal::Interop::MakeObjectId(First.Get());
	const uint64 SecondId = Rureal::Interop::MakeObjectId(Second.Get());
	const uint64 SingleId = Rureal::Interop::MakeObjectId(SingleOwner.Get());
	const uint64 MultiId = Rureal::Interop::MakeObjectId(MultiOwner.Get());

	const FDelegateProperty* SingleProperty = FindFProperty<FDelegateProperty>(
		URsReferenceDelegateTestOwner::StaticClass(), TEXT("ReferenceQuery"));
	const FMulticastDelegateProperty* MulticastProperty = FindFProperty<FMulticastDelegateProperty>(
		URsReferenceMulticastTestOwner::StaticClass(), TEXT("InValueNotify"));
	if (!TestNotNull(TEXT("Singlecast signature fixture"), SingleProperty)
		|| !TestNotNull(TEXT("Multicast signature fixture"), MulticastProperty)
		|| !TestNotNull(TEXT("Singlecast reflected signature"), SingleProperty->SignatureFunction.Get())
		|| !TestNotNull(TEXT("Multicast reflected signature"), MulticastProperty->SignatureFunction.Get()))
	{
		return false;
	}

	// Singlecast: only the exact object/function pair may be removed.
	if (!TestTrue(TEXT("Bind the singlecast pair"),
			Api.Add(SingleId, "ReferenceQuery", FirstId, "OnReferences"))
		|| !TestTrue(TEXT("Binding the same singlecast pair again is idempotent"),
			Api.Add(SingleId, "ReferenceQuery", FirstId, "OnReferences")))
	{
		return false;
	}
	FStructOnScope SingleFrame(SingleProperty->SignatureFunction);
	const int32 SingleBefore = First->ReferenceCount;
	if (!TestTrue(TEXT("Broadcast the singlecast pair"),
		Api.Broadcast(SingleId, "ReferenceQuery", SingleFrame.GetStructMemory())))
	{
		return false;
	}
	TestEqual(TEXT("Duplicate singlecast binding dispatched once"), First->ReferenceCount - SingleBefore, 1);
	TestFalse(TEXT("A compatible sibling function on the same object does not remove the pair"),
		Api.Remove(SingleId, "ReferenceQuery", FirstId, "OnMulticastReferences"));
	TestTrue(TEXT("The original singlecast pair survived the function mismatch"),
		Api.Contains(SingleId, "ReferenceQuery", FirstId, "OnReferences"));
	TestFalse(TEXT("The same function on another object does not remove the pair"),
		Api.Remove(SingleId, "ReferenceQuery", SecondId, "OnReferences"));
	TestTrue(TEXT("The original singlecast pair survived the object mismatch"),
		Api.Contains(SingleId, "ReferenceQuery", FirstId, "OnReferences"));
	TestFalse(TEXT("A zero target with a name is not the clear sentinel"),
		Api.Remove(SingleId, "ReferenceQuery", 0, "OnReferences"));
	TestFalse(TEXT("A null name is not the clear sentinel"),
		Api.Remove(SingleId, "ReferenceQuery", 0, nullptr));
	TestTrue(TEXT("Rejected sentinels preserved the singlecast pair"),
		Api.Contains(SingleId, "ReferenceQuery", FirstId, "OnReferences"));
	TestTrue(TEXT("Removing the exact singlecast pair succeeds"),
		Api.Remove(SingleId, "ReferenceQuery", FirstId, "OnReferences"));
	TestFalse(TEXT("The exact singlecast pair is gone"),
		Api.Contains(SingleId, "ReferenceQuery", FirstId, "OnReferences"));
	TestTrue(TEXT("The clear sentinel succeeds on an empty writable singlecast"),
		Api.Remove(SingleId, "ReferenceQuery", 0, ""));
	TestTrue(TEXT("The clear sentinel is idempotent on an empty singlecast"),
		Api.Remove(SingleId, "ReferenceQuery", 0, ""));
	TestFalse(TEXT("A non-delegate property rejects the clear sentinel"),
		Api.Remove(Rureal::Interop::MakeObjectId(First.Get()), "ReplacementObject", 0, ""));

	// A read-only singlecast must reject the sentinel even when it holds a binding.
	FSignatureProbe ReadOnlyProbe = CreateSignatureProbe(
		SingleProperty->SignatureFunction, TEXT("ReadOnlyFixture"), true);
	FScriptDelegate Seeded;
	Seeded.BindUFunction(First.Get(), GET_FUNCTION_NAME_CHECKED(URsDelegateTestListener, OnReferences));
	ReadOnlyProbe.Property->SetPropertyValue(ReadOnlyProbe.Data(), Seeded);
	TestTrue(TEXT("The read-only singlecast was seeded directly"),
		ReadOnlyProbe.Property->GetPropertyValuePtr(ReadOnlyProbe.Data())->IsBound());
	TestFalse(TEXT("The clear sentinel rejects a read-only singlecast"),
		Api.Remove(ReadOnlyProbe.OwnerId, "ReadOnlyFixture", 0, ""));
	TestTrue(TEXT("The read-only singlecast binding was preserved"),
		ReadOnlyProbe.Property->GetPropertyValuePtr(ReadOnlyProbe.Data())->IsBound());

	// Multicast: an exact pair removes one entry, and the clear sentinel is rejected.
	if (!TestTrue(TEXT("Bind the first multicast pair"),
			Api.Add(MultiId, "InValueNotify", FirstId, "OnReferences"))
		|| !TestTrue(TEXT("Binding the same multicast pair again is idempotent"),
			Api.Add(MultiId, "InValueNotify", FirstId, "OnReferences"))
		|| !TestTrue(TEXT("Bind a second multicast pair"),
			Api.Add(MultiId, "InValueNotify", SecondId, "OnReferences")))
	{
		return false;
	}
	FStructOnScope MultiFrame(MulticastProperty->SignatureFunction);
	const int32 MultiFirstBefore = First->ReferenceCount;
	const int32 MultiSecondBefore = Second->ReferenceCount;
	if (!TestTrue(TEXT("Broadcast the multicast pairs"),
		Api.Broadcast(MultiId, "InValueNotify", MultiFrame.GetStructMemory())))
	{
		return false;
	}
	TestEqual(TEXT("Duplicate multicast binding dispatched once"), First->ReferenceCount - MultiFirstBefore, 1);
	TestEqual(TEXT("The second multicast pair dispatched once"), Second->ReferenceCount - MultiSecondBefore, 1);
	TestFalse(TEXT("An absent compatible pair on the multicast list cannot be removed"),
		Api.Remove(MultiId, "InValueNotify", FirstId, "OnMulticastReferences"));
	TestTrue(TEXT("Both multicast pairs survived the absent removal"),
		Api.Contains(MultiId, "InValueNotify", FirstId, "OnReferences")
		&& Api.Contains(MultiId, "InValueNotify", SecondId, "OnReferences"));
	TestFalse(TEXT("The clear sentinel is rejected for a multicast delegate"),
		Api.Remove(MultiId, "InValueNotify", 0, ""));
	TestTrue(TEXT("The rejected sentinel preserved both multicast pairs"),
		Api.Contains(MultiId, "InValueNotify", FirstId, "OnReferences")
		&& Api.Contains(MultiId, "InValueNotify", SecondId, "OnReferences"));
	TestTrue(TEXT("Removing the exact multicast pair succeeds"),
		Api.Remove(MultiId, "InValueNotify", FirstId, "OnReferences"));
	TestFalse(TEXT("Only the removed multicast pair is gone"),
		Api.Contains(MultiId, "InValueNotify", FirstId, "OnReferences"));
	TestTrue(TEXT("The sibling multicast pair remains"),
		Api.Contains(MultiId, "InValueNotify", SecondId, "OnReferences"));
	TestFalse(TEXT("A second removal of the same multicast pair fails"),
		Api.Remove(MultiId, "InValueNotify", FirstId, "OnReferences"));
	TestTrue(TEXT("Removing the last multicast pair succeeds"),
		Api.Remove(MultiId, "InValueNotify", SecondId, "OnReferences"));

	// Sparse delegates share the exact-pair contract, but never the singlecast clear
	// sentinel: clearing sparse storage like one FScriptDelegate would corrupt it.
	TStrongObjectPtr<URsReferenceSparseTestOwner> SparseOwner(NewObject<URsReferenceSparseTestOwner>());
	const uint64 SparseId = Rureal::Interop::MakeObjectId(SparseOwner.Get());
	const FMulticastDelegateProperty* SparseProperty = FindFProperty<FMulticastDelegateProperty>(
		URsReferenceSparseTestOwner::StaticClass(), TEXT("SparseReferenceNotify"));
	if (!TestNotNull(TEXT("Sparse signature fixture"), SparseProperty)
		|| !TestNotNull(TEXT("Sparse reflected signature"), SparseProperty->SignatureFunction.Get()))
	{
		return false;
	}
	if (!TestTrue(TEXT("Bind the sparse pair"),
			Api.Add(SparseId, "SparseReferenceNotify", FirstId, "OnReferences"))
		|| !TestTrue(TEXT("Binding the same sparse pair again is idempotent"),
			Api.Add(SparseId, "SparseReferenceNotify", FirstId, "OnReferences"))
		|| !TestTrue(TEXT("Bind a second sparse pair"),
			Api.Add(SparseId, "SparseReferenceNotify", SecondId, "OnReferences")))
	{
		return false;
	}
	TestFalse(TEXT("An absent compatible pair on the sparse list cannot be removed"),
		Api.Remove(SparseId, "SparseReferenceNotify", FirstId, "OnMulticastReferences"));
	TestFalse(TEXT("The clear sentinel is rejected for a sparse delegate"),
		Api.Remove(SparseId, "SparseReferenceNotify", 0, ""));
	TestFalse(TEXT("A zero target with a name is not accepted for sparse either"),
		Api.Remove(SparseId, "SparseReferenceNotify", 0, "OnReferences"));
	TestTrue(TEXT("The rejected removals preserved both sparse pairs"),
		Api.Contains(SparseId, "SparseReferenceNotify", FirstId, "OnReferences")
		&& Api.Contains(SparseId, "SparseReferenceNotify", SecondId, "OnReferences"));
	TestTrue(TEXT("Removing the exact sparse pair succeeds"),
		Api.Remove(SparseId, "SparseReferenceNotify", FirstId, "OnReferences"));
	TestFalse(TEXT("Only the removed sparse pair is gone"),
		Api.Contains(SparseId, "SparseReferenceNotify", FirstId, "OnReferences"));
	TestTrue(TEXT("The sibling sparse pair remains"),
		Api.Contains(SparseId, "SparseReferenceNotify", SecondId, "OnReferences"));
	TestFalse(TEXT("A second removal of the same sparse pair fails"),
		Api.Remove(SparseId, "SparseReferenceNotify", FirstId, "OnReferences"));
	TestTrue(TEXT("Removing the last sparse pair succeeds"),
		Api.Remove(SparseId, "SparseReferenceNotify", SecondId, "OnReferences"));
	return true;
}

#if WITH_EDITOR && WITH_METADATA
IMPLEMENT_COMPLEX_AUTOMATION_TEST(FRsGeneratedMirrorReplacementTest, "Rureal.Interop.GeneratedMirrorReplacement",
	EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

/** Lists the opt-in integration test only in the project that stages its Rust probe. */
void FRsGeneratedMirrorReplacementTest::GetTests(TArray<FString>& OutBeautifiedNames, TArray<FString>& OutTestCommands) const
{
	if (FCString::Strcmp(FApp::GetProjectName(), TEXT("RurealTemplate")) == 0
		&& FParse::Param(FCommandLine::Get(), TEXT("RurealMirrorReplacementFixture")))
	{
		OutBeautifiedNames.Add(TEXT("RestrictedFields"));
		OutTestCommands.Add(TEXT("RestrictedFields"));
	}
}

/** Exercises the generated accessor and direct host validation against the same reflected objects. */
bool FRsGeneratedMirrorReplacementTest::RunTest(const FString& Parameters)
{
	(void)Parameters;
	UClass* OwnerClass = LoadClass<UObject>(nullptr, TEXT("/Script/RurealTemplate.RurealMirrorReplacementFixture"));
	if (!TestNotNull(TEXT("Load the project's native UHT fixture class"), OwnerClass))
	{
		return false;
	}
	TStrongObjectPtr<UObject> Owner(NewObject<UObject>(GetTransientPackage(), OwnerClass, NAME_None, RF_Transient));
	const auto* ReadOnlyStruct = FindFProperty<FStructProperty>(OwnerClass, TEXT("ReadOnlyStruct"));
	const auto* GuardedStruct = FindFProperty<FStructProperty>(OwnerClass, TEXT("ReplacementUnsupportedStruct"));
	if (!TestNotNull(TEXT("Find read-only field fixture"), ReadOnlyStruct)
		|| !TestNotNull(TEXT("Find guarded field fixture"), GuardedStruct))
	{
		return false;
	}
	const auto* Writable = FindFProperty<FIntProperty>(ReadOnlyStruct->Struct, TEXT("WritableValue"));
	const auto* ReadOnly = FindFProperty<FIntProperty>(ReadOnlyStruct->Struct, TEXT("ReadOnlyValue"));
	const auto* GuardedWritable = FindFProperty<FIntProperty>(GuardedStruct->Struct, TEXT("WritableValue"));
	const auto* Guarded = FindFProperty<FIntProperty>(GuardedStruct->Struct, TEXT("GuardedValue"));
	if (!TestNotNull(TEXT("Find writable read-only fixture sibling"), Writable)
		|| !TestNotNull(TEXT("Find native read-only field"), ReadOnly)
		|| !TestNotNull(TEXT("Find writable guarded fixture sibling"), GuardedWritable)
		|| !TestNotNull(TEXT("Find native guarded field"), Guarded))
	{
		return false;
	}
	TestTrue(TEXT("ReadOnlyValue has the UHT read-only flag"), ReadOnly->HasAnyPropertyFlags(CPF_BlueprintReadOnly));
	TestFalse(TEXT("GuardedValue is not BlueprintReadOnly"), Guarded->HasAnyPropertyFlags(CPF_BlueprintReadOnly));
	TestFalse(TEXT("The guard is metadata, not a native setter thunk"), Guarded->HasSetter());
	TestEqual(TEXT("UHT retained GuardedValue metadata"), Guarded->GetMetaData(TEXT("BlueprintSetter")), FString(TEXT("SetGuardedValue")));

	const auto SeedArray = [&](const TCHAR* Name, const FStructProperty* Struct, const FIntProperty* First,
		const FIntProperty* Second, int32 FirstValue, int32 SecondValue)
	{
		const auto* Array = FindFProperty<FArrayProperty>(OwnerClass, Name);
		const auto* Inner = Array != nullptr ? CastField<FStructProperty>(Array->Inner) : nullptr;
		if (!TestTrue(Name, Inner != nullptr && Inner->Struct == Struct->Struct))
		{
			return false;
		}
		FScriptArrayHelper Values(Array, Array->ContainerPtrToValuePtr<void>(Owner.Get()));
		uint8* Item = Values.GetRawPtr(Values.AddValue());
		First->SetPropertyValue_InContainer(Item, FirstValue);
		Second->SetPropertyValue_InContainer(Item, SecondValue);
		return true;
	};
	if (!SeedArray(TEXT("ReadOnlyArray"), ReadOnlyStruct, Writable, ReadOnly, 103, 204)
		|| !SeedArray(TEXT("ReplacementUnsupportedArray"), GuardedStruct, GuardedWritable, Guarded, 303, 404))
	{
		return false;
	}

	URsClass* ScriptClass = FRurealModule::Get().GetRuntimeHost().FindScriptClass(TEXT("ATestRustActor"));
	if (!TestNotNull(TEXT("Load the staged rureal_template script fixture"), ScriptClass))
	{
		return false;
	}
	UFunction* Probe = ScriptClass->FindFunctionByName(TEXT("ProbeGeneratedMirrorReplacement"));
	if (!TestNotNull(TEXT("Stage rureal_template with --editor --features mirror-replacement-fixture"), Probe)
		|| !TestTrue(TEXT("Mirror replacement probe is static"), Probe->HasAnyFunctionFlags(FUNC_Static)))
	{
		return false;
	}
	const auto* OwnerParam = FindFProperty<FUInt64Property>(Probe, TEXT("OwnerId"));
	const auto* UseTryParam = FindFProperty<FBoolProperty>(Probe, TEXT("UseTry"));
	const auto* Result = CastField<FBoolProperty>(Probe->GetReturnProperty());
	if (!TestNotNull(TEXT("OwnerId parameter"), OwnerParam)
		|| !TestNotNull(TEXT("UseTry parameter"), UseTryParam)
		|| !TestNotNull(TEXT("Boolean probe return"), Result))
	{
		return false;
	}

	const uint64 OwnerId = Rureal::Interop::MakeObjectId(Owner.Get());
	const void* ReadOnlyData = ReadOnlyStruct->ContainerPtrToValuePtr<void>(Owner.Get());
	const void* GuardedData = GuardedStruct->ContainerPtrToValuePtr<void>(Owner.Get());
	for (bool bUseTry : {true, false})
	{
		FStructOnScope Frame(Probe);
		uint8* Data = Frame.GetStructMemory();
		OwnerParam->SetPropertyValue_InContainer(Data, OwnerId);
		UseTryParam->SetPropertyValue_InContainer(Data, bUseTry);
		ScriptClass->GetDefaultObject()->ProcessEvent(Probe, Data);
		TestTrue(bUseTry ? TEXT("Generated try_set and getters") : TEXT("Generated set and getters"),
			Result->GetPropertyValue_InContainer(Data));
		TestEqual(TEXT("Generated setter changed native WritableValue"), Writable->GetPropertyValue_InContainer(ReadOnlyData), bUseTry ? 101 : 102);
		TestEqual(TEXT("Generated setter preserved native ReadOnlyValue"), ReadOnly->GetPropertyValue_InContainer(ReadOnlyData), 20);
	}

	using namespace Rureal::Interop;
	const auto Replace = [OwnerId](const ANSICHAR* Property, const ANSICHAR* Restricted)
	{
		FRsScriptAccessPath Path;
		Path.Property = Property;
		FRsPropertyValueNode Nodes[3]{};
		Nodes[0].Value.Kind = static_cast<uint32>(EScriptTypeKind::Struct);
		Nodes[0].ChildCount = Restricted != nullptr ? 2 : 1;
		Nodes[0].SubtreeSize = 1 + Nodes[0].ChildCount;
		Nodes[1].Field = "WritableValue";
		Nodes[2].Field = Restricted;
		const uint64 Sentinel = Restricted != nullptr ? 605 : 505;
		for (int32 Index = 1; Index < 3; ++Index)
		{
			Nodes[Index].Value.Kind = static_cast<uint32>(EScriptTypeKind::Int32);
			Nodes[Index].Value.Bits = Sentinel + Index;
		}
		return Bind_RsScript::ReplacePathValue(OwnerId, &Path, Nodes, Nodes[0].SubtreeSize);
	};
	// First prove the same payload shape reaches the host and can write both roots.
	TestTrue(TEXT("Raw sparse replacement accepts writable read-only sibling"), Replace("ReadOnlyStruct", nullptr));
	TestTrue(TEXT("Raw sparse replacement accepts writable guarded sibling"), Replace("ReplacementUnsupportedStruct", nullptr));
	TestEqual(TEXT("Raw read-only sibling write landed"), Writable->GetPropertyValue_InContainer(ReadOnlyData), 506);
	TestEqual(TEXT("Raw guarded sibling write landed"), GuardedWritable->GetPropertyValue_InContainer(GuardedData), 506);

	TestFalse(TEXT("Raw replacement rejects explicit ReadOnlyValue"), Replace("ReadOnlyStruct", "ReadOnlyValue"));
	TestFalse(TEXT("Raw replacement rejects explicit GuardedValue"), Replace("ReplacementUnsupportedStruct", "GuardedValue"));
	TestEqual(TEXT("Read-only failure rolls back writable sibling"), Writable->GetPropertyValue_InContainer(ReadOnlyData), 506);
	TestEqual(TEXT("Read-only failure preserves restricted field"), ReadOnly->GetPropertyValue_InContainer(ReadOnlyData), 20);
	TestEqual(TEXT("Guarded failure rolls back writable sibling"), GuardedWritable->GetPropertyValue_InContainer(GuardedData), 506);
	TestEqual(TEXT("Guarded failure preserves restricted field"), Guarded->GetPropertyValue_InContainer(GuardedData), 40);
	return true;
}
#endif
#endif

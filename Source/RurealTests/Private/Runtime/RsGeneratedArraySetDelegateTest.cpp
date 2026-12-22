#include "Misc/AutomationTest.h"
#include "RsTestFixture.h"

#if WITH_DEV_AUTOMATION_TESTS

#include "Interop/RsInterop.h"
#include "Runtime/RsObjectId.h"
#include "Runtime/RsRuntimeHost.h"
#include "Rureal.h"
#include "Types/RsClass.h"
#include "Types/RsDelegateTest.h"
#include "UObject/Class.h"
#include "UObject/StrongObjectPtr.h"
#include "UObject/StructOnScope.h"
#include "UObject/UnrealType.h"
#include "UObject/UObjectGlobals.h"

IMPLEMENT_SIMPLE_AUTOMATION_TEST(FRsGeneratedArraySetDelegateTest,
	"Rureal.Interop.GeneratedArraySetDelegate",
	EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

bool FRsGeneratedArraySetDelegateTest::RunTest(const FString& Parameters)
{
	(void)Parameters;
	URsClass* ScriptClass = FRurealModule::Get().GetRuntimeHost().FindScriptClass(TestFixtureActorName());
	if (!TestNotNull(TEXT("Load the staged test script fixture"), ScriptClass))
	{
		return false;
	}
	UFunction* Probe = ScriptClass->FindFunctionByName(TestFixtureFunctionName(ERsTestProbe::ProbeGeneratedArraySetDelegate));
	if (!TestNotNull(TEXT("Find the compiled Rust Array/Set delegate probe"), Probe)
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
	if (!TestNotNull(TEXT("Create the native ContainerQuery listener"), Listener.Get())
		|| !TestNotNull(TEXT("Native listener exposes the generated ContainerQuery property"),
			FindFProperty<FDelegateProperty>(URsDelegateTestListener::StaticClass(), TEXT("ContainerQuery")))
		|| !TestNotNull(TEXT("Resolve the native QueryContainers listener"),
			Listener->FindFunction(GET_FUNCTION_NAME_CHECKED(URsDelegateTestListener, QueryContainers))))
	{
		return false;
	}

	// The listener itself owns ContainerQuery, so the generated wrapper binds back to it.
	const uint64 ListenerId = Rureal::Interop::MakeObjectId(Listener.Get());
	UObject* ProbeObject = ScriptClass->GetDefaultObject();
	const auto InvokeProbe = [&](int32 CaseIndex)
	{
		FStructOnScope Frame(Probe);
		uint8* Data = Frame.GetStructMemory();
		OwnerParam->SetPropertyValue_InContainer(Data, ListenerId);
		ListenerParam->SetPropertyValue_InContainer(Data, ListenerId);
		CaseParam->SetPropertyValue_InContainer(Data, CaseIndex);
		ProbeObject->ProcessEvent(Probe, Data);
		return Result->GetPropertyValue_InContainer(Data);
	};

	if (!TestTrue(TEXT("Generated wrapper returns an empty Array, preserves the InOut Set seed, and replaces the Out Array"),
			InvokeProbe(0)))
	{
		return false;
	}
	TestEqual(TEXT("Empty Array input reached the listener once"), Listener->Count, 1);
	TestEqual(TEXT("Listener received an empty Array"), Listener->LastValue, 0);

	if (!TestTrue(TEXT("Generated wrapper round-trips a populated Array input and both output containers"),
			InvokeProbe(1)))
	{
		return false;
	}
	TestEqual(TEXT("Populated Array input reached the listener once"), Listener->Count, 2);
	TestEqual(TEXT("Listener received both Array elements"), Listener->LastValue, 2);

	AddExpectedError(TEXT("delegate: return slot mismatch or unavailable codec for ContainerQuery"),
		EAutomationExpectedErrorFlags::Contains, 1);
	if (!TestTrue(TEXT("Generated binding rejects a stale Array return without changing the caller"),
			InvokeProbe(2)))
	{
		return false;
	}
	TestEqual(TEXT("Rejected return signature did not invoke the listener"), Listener->Count, 2);

	if (!TestTrue(TEXT("Generated unbind clears the single-cast binding and execution reports no binding"),
			InvokeProbe(3)))
	{
		return false;
	}
	TestEqual(TEXT("Execution after unbind did not invoke the listener"), Listener->Count, 2);
	return true;
}

#endif

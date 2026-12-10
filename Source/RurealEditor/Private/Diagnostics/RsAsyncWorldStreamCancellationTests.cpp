#include "RsAsyncCancellationProbe.h"

#if WITH_DEV_AUTOMATION_TESTS

#include "Async/RurealAsyncActions.h"
#include "EdGraph/EdGraph.h"
#include "EdGraphSchema_K2.h"
#include "Engine/Blueprint.h"
#include "Engine/GameInstance.h"
#include "Engine/World.h"
#include "HAL/IConsoleManager.h"
#include "K2Node_CallFunction.h"
#include "K2Node_Event.h"
#include "Kismet2/BlueprintEditorUtils.h"
#include "Kismet2/KismetEditorUtilities.h"
#include "Misc/AutomationTest.h"
#include "Misc/ScopeExit.h"
#include "RsKeyedBinding.h"
#include "UObject/Package.h"
#include "UObject/StrongObjectPtr.h"

// M4-06 cross-scenario: a real K2 ReceiveCancel reentry fixture is cancelled after
// its streaming world is torn down. The direct cancellation and world-async-load
// fixtures cover each path alone; this one keeps both live in the same instance.
namespace
{
	constexpr ANSICHAR WorldStreamFixturePath[] = "/Engine/BasicShapes/Cube.Cube";

	using FRequestAsyncLoad = uint64 (RUREAL_KEYED_CC *)(UObject*, const ANSICHAR*,
		void (*)(void*, uint64, bool), Rureal::KeyedAbi::PayloadCallback, void*);
	using FCancelAsyncLoad = bool (RUREAL_KEYED_CC *)(uint64);

	template <typename T>
	T ResolveAsyncLoadBinding(const ANSICHAR* Key)
	{
		return reinterpret_cast<T>(FRsBindsRegistry::GetBoundFunction("Bind_UReflection", Key,
			GetRurealFunctionSize(static_cast<T>(nullptr))));
	}

	struct FWorldStreamProbe
	{
		static void OnComplete(void* Payload, uint64 ObjectId, bool bSucceeded)
		{
			FWorldStreamProbe& Probe = *static_cast<FWorldStreamProbe*>(Payload);
			++Probe.Completions;
			Probe.ObjectId = ObjectId;
			Probe.bSucceeded = bSucceeded;
		}

		static void OnDestroy(void* Payload)
		{
			++static_cast<FWorldStreamProbe*>(Payload)->Destructions;
		}

		int32 Completions = 0;
		int32 Destructions = 0;
		uint64 ObjectId = 0;
		bool bSucceeded = false;
	};

	// The destructor tears the world down before the probe storage dies so teardown
	// never dispatches against a finished test.
	struct FWorldStreamFixture
	{
		~FWorldStreamFixture()
		{
			if (World != nullptr)
			{
				World->DestroyWorld(false);
				World = nullptr;
			}
		}

		UWorld* World = nullptr;
		FWorldStreamProbe Probe;
		uint64 LoadId = 0;
	};
}

IMPLEMENT_SIMPLE_AUTOMATION_TEST(
	FRsAsyncWorldStreamCancellationTest,
	"Rureal.Async.WorldStreamCancellationReentry",
	EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

bool FRsAsyncWorldStreamCancellationTest::RunTest(const FString& Parameters)
{
	(void)Parameters;

	const FRequestAsyncLoad RequestLoad = ResolveAsyncLoadBinding<FRequestAsyncLoad>(
		"Bind_UReflection_RequestAsyncLoad_v1_u64_object_utf8_asyncloadcallback_payloadcallback_ptr_c64");
	const FCancelAsyncLoad CancelLoad = ResolveAsyncLoadBinding<FCancelAsyncLoad>(
		"Bind_UReflection_CancelAsyncLoad_v1_bool_u64_c64");
	if (!TestTrue(TEXT("The async load bindings are registered"),
		RequestLoad != nullptr && CancelLoad != nullptr))
	{
		return false;
	}

	// Build the same real K2 ReceiveCancel override as the direct cancellation
	// fixture, but run it against an action whose world stream is torn down first.
	UClass* ParentClass = URsAsyncCancellationProbe::StaticClass();
	const FName BlueprintName = MakeUniqueObjectName(
		GetTransientPackage(), UBlueprint::StaticClass(), TEXT("RsAsyncWorldStreamCancellationFixture"));
	TStrongObjectPtr<UBlueprint> Blueprint(FKismetEditorUtilities::CreateBlueprint(
		ParentClass, GetTransientPackage(), BlueprintName, BPTYPE_Normal));
	if (!TestNotNull(TEXT("Transient world-stream cancellation Blueprint exists"), Blueprint.Get()))
	{
		return false;
	}
	Blueprint->ClearFlags(RF_Standalone);
	Blueprint->SetFlags(RF_Transient);

	UEdGraph* Graph = FBlueprintEditorUtils::FindEventGraph(Blueprint.Get());
	if (!TestNotNull(TEXT("World-stream cancellation Blueprint has an event graph"), Graph))
	{
		return false;
	}

	const FName CancelEventName(TEXT("ReceiveCancel"));
	FGraphNodeCreator<UK2Node_Event> EventCreator(*Graph);
	UK2Node_Event* CancelEvent = EventCreator.CreateNode();
	CancelEvent->EventReference.SetExternalMember(CancelEventName, URurealCancellableAsyncAction::StaticClass());
	CancelEvent->bOverrideFunction = true;
	EventCreator.Finalize();

	UFunction* ProbeFunction = ParentClass->FindFunctionByName(
		GET_FUNCTION_NAME_CHECKED(URsAsyncCancellationProbe, RecordCancellationAndReenter));
	if (!TestNotNull(TEXT("World-stream cancellation probe function exists"), ProbeFunction))
	{
		return false;
	}
	FGraphNodeCreator<UK2Node_CallFunction> CallCreator(*Graph);
	UK2Node_CallFunction* Call = CallCreator.CreateNode();
	Call->SetFromFunction(ProbeFunction);
	CallCreator.Finalize();

	UEdGraphPin* Then = CancelEvent->FindPin(UEdGraphSchema_K2::PN_Then);
	UEdGraphPin* Execute = Call->FindPin(UEdGraphSchema_K2::PN_Execute);
	if (!TestTrue(TEXT("ReceiveCancel is wired to the reentry probe"),
		Then != nullptr && Execute != nullptr && Graph->GetSchema()->TryCreateConnection(Then, Execute)))
	{
		return false;
	}

	FKismetEditorUtilities::CompileBlueprint(Blueprint.Get());
	UClass* GeneratedClass = Blueprint->GeneratedClass;
	if (!TestTrue(TEXT("World-stream cancellation Blueprint compiled"), Blueprint->Status != BS_Error)
		|| !TestNotNull(TEXT("World-stream cancellation Blueprint generated a class"), GeneratedClass))
	{
		return false;
	}

	TStrongObjectPtr<UGameInstance> GameInstance(NewObject<UGameInstance>());
	TStrongObjectPtr<URsAsyncCancellationProbe> Action(
		NewObject<URsAsyncCancellationProbe>(GetTransientPackage(), GeneratedClass));
	Action->RegisterWithGameInstance(GameInstance.Get());
	if (!TestTrue(TEXT("The registered action can broadcast before cancellation"),
		Action->ShouldBroadcastDelegates()))
	{
		return false;
	}

	// Keep even a cached asset's completion delegate pending until after teardown.
	IConsoleVariable* DelegateDelay = IConsoleManager::Get().FindConsoleVariable(
		TEXT("s.StreamableDelegateDelayFrames"));
	if (!TestNotNull(TEXT("The streamable delegate delay setting exists"), DelegateDelay))
	{
		return false;
	}
	const int32 PreviousDelay = DelegateDelay->GetInt();
	if (PreviousDelay != 1)
	{
		DelegateDelay->SetWithCurrentPriority(1);
	}
	ON_SCOPE_EXIT
	{
		if (PreviousDelay != 1)
		{
			DelegateDelay->SetWithCurrentPriority(PreviousDelay);
		}
	};

	FWorldStreamFixture Fixture;
	Fixture.World = UWorld::CreateWorld(EWorldType::Game, false);
	if (!TestNotNull(TEXT("The streaming world was created"), Fixture.World))
	{
		return false;
	}

	Fixture.LoadId = RequestLoad(Fixture.World, WorldStreamFixturePath,
		FWorldStreamProbe::OnComplete, FWorldStreamProbe::OnDestroy, &Fixture.Probe);
	if (!TestTrue(TEXT("The streaming request returned an ID"), Fixture.LoadId != 0))
	{
		return false;
	}
	if (!TestEqual(TEXT("The stream has not completed before world teardown"), Fixture.Probe.Completions, 0)
		|| !TestEqual(TEXT("The pending stream still owns its payload"), Fixture.Probe.Destructions, 0))
	{
		return false;
	}

	// World cleanup must cancel the managed handle and release the payload once,
	// without ever running the completion callback.
	Fixture.World->DestroyWorld(false);
	Fixture.World = nullptr;
	TestEqual(TEXT("World teardown released the pending stream payload once"), Fixture.Probe.Destructions, 1);
	TestEqual(TEXT("World teardown did not complete the destroyed world's stream"), Fixture.Probe.Completions, 0);
	TestFalse(TEXT("The stream request is no longer cancellable after world teardown"),
		CancelLoad(Fixture.LoadId));

	// UE native cancellation runs before ReceiveCancel, and the K2 reentry stays
	// bounded even though the streaming world is already gone.
	Action->Cancel();
	TestEqual(TEXT("ReceiveCancel reentry dispatched exactly once"), Action->CancellationCount, 1);
	TestFalse(TEXT("ReceiveCancel ran after native cleanup disabled broadcasting"),
		Action->bBroadcastAllowedDuringCancellation);
	TestFalse(TEXT("The cancelled world-stream action is unregistered"), Action->IsRegistered());
	TestEqual(TEXT("Cancelling the action did not release the stream payload again"),
		Fixture.Probe.Destructions, 1);

	Action->Cancel();
	TestEqual(TEXT("Repeating Cancel after world teardown did not redispatch ReceiveCancel"),
		Action->CancellationCount, 1);
	return true;
}

#endif // WITH_DEV_AUTOMATION_TESTS

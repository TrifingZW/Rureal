#include "Misc/AutomationTest.h"
#include "RsTestFixture.h"

#if WITH_DEV_AUTOMATION_TESTS

#include "EdGraph/EdGraph.h"
#include "EdGraph/EdGraphPin.h"
#include "EdGraphSchema_K2.h"
#include "Engine/Blueprint.h"
#include "Engine/BlueprintGeneratedClass.h"
#include "Engine/Engine.h"
#include "Engine/World.h"
#include "GameFramework/Actor.h"
#include "K2Node_FunctionEntry.h"
#include "K2Node_FunctionResult.h"
#include "K2Node_Message.h"
#include "Kismet2/BlueprintEditorUtils.h"
#include "Kismet2/KismetEditorUtilities.h"
#include "Misc/Guid.h"
#include "Misc/ScopeExit.h"
#include "Runtime/RsRuntimeHost.h"
#include "Rureal.h"
#include "Types/RsClass.h"
#include "UObject/Package.h"
#include "UObject/StructOnScope.h"
#include "UObject/UnrealType.h"
#include "UObject/WeakObjectPtrTemplates.h"

namespace RurealK2InterfaceWorldIsolationTest
{

namespace
{
	bool LinkMessagePins(const UEdGraphSchema_K2& Schema, UEdGraphPin* Output, UEdGraphPin* Input)
	{
		return Output != nullptr && Input != nullptr && Schema.TryCreateConnection(Output, Input);
	}

	bool AddInterfaceMessageGraph(FAutomationTestBase& Test, UBlueprint* Blueprint, UFunction* InterfaceFunction,
		const FName FunctionName)
	{
		UEdGraph* Graph = FBlueprintEditorUtils::CreateNewGraph(
			Blueprint, FunctionName, UEdGraph::StaticClass(), UEdGraphSchema_K2::StaticClass());
		FBlueprintEditorUtils::AddFunctionGraph<UFunction>(Blueprint, Graph, true, nullptr);

		TArray<UK2Node_FunctionEntry*> Entries;
		Graph->GetNodesOfClass(Entries);
		if (!Test.TestEqual(TEXT("The message graph has one entry"), Entries.Num(), 1))
		{
			return false;
		}

		UK2Node_FunctionEntry* Entry = Entries[0];
		FEdGraphPinType TargetType;
		TargetType.PinCategory = UEdGraphSchema_K2::PC_Object;
		TargetType.PinSubCategoryObject = AActor::StaticClass();
		UEdGraphPin* TargetPin = Entry->CreateUserDefinedPin(TEXT("Target"), TargetType, EGPD_Output);

		FGraphNodeCreator<UK2Node_Message> MessageCreator(*Graph);
		UK2Node_Message* Message = MessageCreator.CreateNode();
		// Reference the interface declaration so K2 emits a real interface message.
		Message->FunctionReference.SetExternalMember(InterfaceFunction->GetFName(), InterfaceFunction->GetOuterUClass());
		MessageCreator.Finalize();

		FGraphNodeCreator<UK2Node_FunctionResult> ResultCreator(*Graph);
		UK2Node_FunctionResult* Result = ResultCreator.CreateNode();
		ResultCreator.Finalize();
		FEdGraphPinType ResultType;
		ResultType.PinCategory = UEdGraphSchema_K2::PC_Int;
		UEdGraphPin* ObservedPin = Result->CreateUserDefinedPin(TEXT("Observed"), ResultType, EGPD_Input);

		UEdGraphPin* ValuePin = Message->FindPin(TEXT("Value"), EGPD_Input);
		if (!Test.TestNotNull(TEXT("The message exposes the interface input"), ValuePin))
		{
			return false;
		}

		const UEdGraphSchema_K2& Schema = *GetDefault<UEdGraphSchema_K2>();
		Schema.TrySetDefaultValue(*ValuePin, TEXT("5"));
		return Test.TestTrue(TEXT("Entry executes the interface message"),
				LinkMessagePins(Schema, Entry->FindPin(UEdGraphSchema_K2::PN_Then), Message->GetExecPin()))
			&& Test.TestTrue(TEXT("Message targets the supplied actor"),
				LinkMessagePins(Schema, TargetPin, Message->FindPin(UEdGraphSchema_K2::PN_Self, EGPD_Input)))
			&& Test.TestTrue(TEXT("Both message paths continue to the Blueprint return"),
				LinkMessagePins(Schema, Message->GetThenPin(), Result->GetExecPin()))
			&& Test.TestTrue(TEXT("The Blueprint returns the message output"),
				LinkMessagePins(Schema, Message->FindPin(UEdGraphSchema_K2::PN_ReturnValue, EGPD_Output), ObservedPin));
	}

	AActor* SpawnIsolatedActor(FAutomationTestBase& Test, UWorld* World, UClass* Class, const TCHAR* Label)
	{
		FActorSpawnParameters SpawnParams;
		SpawnParams.ObjectFlags |= RF_Transient;
		SpawnParams.SpawnCollisionHandlingOverride = ESpawnActorCollisionHandlingMethod::AlwaysSpawn;
		AActor* Actor = World->SpawnActor<AActor>(Class, FTransform::Identity, SpawnParams);
		Test.TestNotNull(Label, Actor);
		return Actor;
	}

	/** One isolated world plus its engine context, destroyed before the test returns. */
	class FIsolatedEditorWorld final
	{
	public:
		explicit FIsolatedEditorWorld(UEngine* InEngine)
			: Engine(InEngine)
		{
		}

		~FIsolatedEditorWorld()
		{
			Destroy();
		}

		bool Create(FAutomationTestBase& Test, const TCHAR* Label)
		{
			World = UWorld::CreateWorld(EWorldType::Editor, false);
			if (!Test.TestNotNull(Label, World))
			{
				return false;
			}
			Engine->CreateNewWorldContext(EWorldType::Editor).SetCurrentWorld(World);
			bHasContext = true;
			return true;
		}

		void Destroy()
		{
			if (World == nullptr)
			{
				return;
			}
			World->DestroyWorld(true);
			if (bHasContext && Engine != nullptr)
			{
				Engine->DestroyWorldContext(World);
				bHasContext = false;
			}
			World = nullptr;
		}

		UEngine* Engine = nullptr;
		UWorld* World = nullptr;

	private:
		bool bHasContext = false;
	};
}

IMPLEMENT_SIMPLE_AUTOMATION_TEST(
	FRsK2InterfaceMessageWorldIsolationTest,
	"Rureal.Interop.K2InterfaceMessageWorldIsolation",
	EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

bool FRsK2InterfaceMessageWorldIsolationTest::RunTest(const FString& Parameters)
{
	(void)Parameters;
	UEngine* const Engine = GEngine;
	if (!TestNotNull(TEXT("The engine is available for isolated worlds"), Engine))
	{
		return false;
	}

	FRurealRuntimeHost& Host = FRurealModule::Get().GetRuntimeHost();
	URsClass* const ScriptClass = Host.FindScriptClass(TestFixtureActorName());
	UClass* const InterfaceClass = Host.FindScriptInterface(TestFixtureInterfaceName());
	if (!TestNotNull(TEXT("test fixture actor is registered"), ScriptClass)
		|| !TestNotNull(TEXT("test fixture interface is registered"), InterfaceClass))
	{
		return false;
	}

	UFunction* const Probe = InterfaceClass->FindFunctionByName(TestFixtureFunctionName(ERsTestProbe::ProbeValue));
	FIntProperty* const Counter = FindFProperty<FIntProperty>(ScriptClass, TEXT("counter"));
	if (!TestNotNull(TEXT("ProbeValue is declared on the test fixture interface"), Probe)
		|| !TestNotNull(TEXT("counter is reflected on the test fixture actor"), Counter))
	{
		return false;
	}

	const FName CallName(TEXT("RunInterfaceMessage"));
	const FString PackageName = FString::Printf(TEXT("/RurealTest/K2InterfaceMessageWorlds_%s"),
		*FGuid::NewGuid().ToString(EGuidFormats::Digits));
	UBlueprint* const Blueprint = FKismetEditorUtilities::CreateBlueprint(
		AActor::StaticClass(), CreatePackage(*PackageName), TEXT("BP_RurealInterfaceMessageWorlds"), BPTYPE_Normal,
		UBlueprint::StaticClass(), UBlueprintGeneratedClass::StaticClass());
	if (!TestNotNull(TEXT("The caller Blueprint is created"), Blueprint)
		|| !AddInterfaceMessageGraph(*this, Blueprint, Probe, CallName))
	{
		return false;
	}

	FKismetEditorUtilities::CompileBlueprint(Blueprint);
	if (!TestTrue(TEXT("The Blueprint message graph compiles"), Blueprint->Status != BS_Error)
		|| !TestNotNull(TEXT("The caller Blueprint has a generated class"), Blueprint->GeneratedClass.Get()))
	{
		return false;
	}

	UFunction* const Call = Blueprint->GeneratedClass->FindFunctionByName(CallName);
	if (!TestNotNull(TEXT("The compiled Blueprint entry point exists"), Call))
	{
		return false;
	}
	const FObjectProperty* const TargetParam = FindFProperty<FObjectProperty>(Call, TEXT("Target"));
	const FIntProperty* const ObservedParam = FindFProperty<FIntProperty>(Call, TEXT("Observed"));
	if (!TestNotNull(TEXT("The compiled function takes an actor target"), TargetParam)
		|| !TestNotNull(TEXT("The compiled function publishes the message result"), ObservedParam))
	{
		return false;
	}

	FIsolatedEditorWorld First(Engine);
	FIsolatedEditorWorld Second(Engine);
	if (!First.Create(*this, TEXT("The first isolated world is created"))
		|| !Second.Create(*this, TEXT("The second isolated world is created")))
	{
		return false;
	}

	TGuardValue<bool> AllowScriptExecution(GAllowActorScriptExecutionInEditor, true);
	AActor* const FirstCaller = SpawnIsolatedActor(*this, First.World, Blueprint->GeneratedClass,
		TEXT("The first world's caller spawns"));
	AActor* const FirstRustTarget = SpawnIsolatedActor(*this, First.World, ScriptClass,
		TEXT("The first world's Rust target spawns"));
	AActor* const FirstPlainTarget = SpawnIsolatedActor(*this, First.World, AActor::StaticClass(),
		TEXT("The first world's non-implementing target spawns"));
	AActor* const SecondCaller = SpawnIsolatedActor(*this, Second.World, Blueprint->GeneratedClass,
		TEXT("The second world's caller spawns"));
	AActor* const SecondRustTarget = SpawnIsolatedActor(*this, Second.World, ScriptClass,
		TEXT("The second world's Rust target spawns"));
	AActor* const SecondPlainTarget = SpawnIsolatedActor(*this, Second.World, AActor::StaticClass(),
		TEXT("The second world's non-implementing target spawns"));
	if (FirstCaller == nullptr || FirstRustTarget == nullptr || FirstPlainTarget == nullptr
		|| SecondCaller == nullptr || SecondRustTarget == nullptr || SecondPlainTarget == nullptr)
	{
		return false;
	}

	TestTrue(TEXT("The first caller and target belong to the first world"),
		FirstCaller->GetWorld() == First.World && FirstRustTarget->GetWorld() == First.World);
	TestTrue(TEXT("The second caller and target belong to the second world"),
		SecondCaller->GetWorld() == Second.World && SecondRustTarget->GetWorld() == Second.World);

	const auto InvokeMessage = [&](AActor* Caller, AActor* MessageTarget)
	{
		FStructOnScope CallParams(Call);
		uint8* const Data = CallParams.GetStructMemory();
		TargetParam->SetObjectPropertyValue_InContainer(Data, MessageTarget);
		ObservedParam->SetPropertyValue_InContainer(Data, INDEX_NONE);
		Caller->ProcessEvent(Call, Data);
		return ObservedParam->GetPropertyValue_InContainer(Data);
	};

	Counter->SetPropertyValue_InContainer(FirstRustTarget, 7);
	Counter->SetPropertyValue_InContainer(SecondRustTarget, 19);
	TestEqual(TEXT("The first world's message reaches its own Rust target"),
		InvokeMessage(FirstCaller, FirstRustTarget), 12);
	TestEqual(TEXT("The second world's message reaches its own Rust target"),
		InvokeMessage(SecondCaller, SecondRustTarget), 24);

	// The message follows the supplied target, not the caller's world.
	TestEqual(TEXT("The first world's caller reaches the second world's Rust target"),
		InvokeMessage(FirstCaller, SecondRustTarget), 24);
	TestEqual(TEXT("The second world's caller reaches the first world's Rust target"),
		InvokeMessage(SecondCaller, FirstRustTarget), 12);

	// A target that does not implement the interface publishes the Blueprint default
	// in its own world without borrowing the other world's implementation.
	TestEqual(TEXT("The first world's non-implementing target publishes the default"),
		InvokeMessage(FirstCaller, FirstPlainTarget), 0);
	TestEqual(TEXT("The second world's non-implementing target publishes the default"),
		InvokeMessage(SecondCaller, SecondPlainTarget), 0);

	// State is per target even when one compiled caller graph is reused across worlds.
	Counter->SetPropertyValue_InContainer(FirstRustTarget, 40);
	TestEqual(TEXT("Updating the first world's target changes only its response"),
		InvokeMessage(FirstCaller, FirstRustTarget), 45);
	TestEqual(TEXT("The second world's target keeps its own response"),
		InvokeMessage(SecondCaller, SecondRustTarget), 24);

	const TWeakObjectPtr<AActor> FirstCallerWeak(FirstCaller);
	const TWeakObjectPtr<AActor> FirstRustTargetWeak(FirstRustTarget);
	First.Destroy();
	TestTrue(TEXT("Destroying the first world detaches its caller from that world"),
		!FirstCallerWeak.IsValid() || FirstCallerWeak->GetWorld() != First.World);
	TestTrue(TEXT("Destroying the first world detaches its Rust target from that world"),
		!FirstRustTargetWeak.IsValid() || FirstRustTargetWeak->GetWorld() != First.World);

	// The surviving caller and target still dispatch through the same compiled graph.
	TestEqual(TEXT("The surviving world still dispatches to its Rust target"),
		InvokeMessage(SecondCaller, SecondRustTarget), 24);
	TestEqual(TEXT("The surviving world's non-implementing target still publishes the default"),
		InvokeMessage(SecondCaller, SecondPlainTarget), 0);
	return true;
}

} // namespace RurealK2InterfaceWorldIsolationTest
#endif // WITH_DEV_AUTOMATION_TESTS

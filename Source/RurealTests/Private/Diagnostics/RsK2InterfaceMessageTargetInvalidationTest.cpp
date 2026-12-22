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
#include "Runtime/RsRuntimeHost.h"
#include "Rureal.h"
#include "Types/RsClass.h"
#include "UObject/Package.h"
#include "UObject/StrongObjectPtr.h"
#include "UObject/StructOnScope.h"
#include "UObject/UObjectGlobals.h"
#include "UObject/UnrealType.h"
#include "UObject/WeakObjectPtrTemplates.h"

// M4-03 interface acceptance: the real K2 interface-message graph is compiled once and
// invoked through a live Rust target, then through the same target after it is retired
// and collected. The message node's interface cast must fall through to its default
// output instead of reviving the old Rust instance, a live sibling must keep answering,
// and a replacement target must work afterwards. This complements the world-isolation
// fixture, which never invalidates the message target.
namespace
{
	bool LinkInvalidationMessagePins(const UEdGraphSchema_K2& Schema, UEdGraphPin* Output, UEdGraphPin* Input)
	{
		return Output != nullptr && Input != nullptr && Schema.TryCreateConnection(Output, Input);
	}

	bool AddInvalidationMessageGraph(FAutomationTestBase& Test, UBlueprint* Blueprint, UFunction* InterfaceFunction,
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
				LinkInvalidationMessagePins(Schema, Entry->FindPin(UEdGraphSchema_K2::PN_Then), Message->GetExecPin()))
			&& Test.TestTrue(TEXT("Message targets the supplied actor"),
				LinkInvalidationMessagePins(Schema, TargetPin, Message->FindPin(UEdGraphSchema_K2::PN_Self, EGPD_Input)))
			&& Test.TestTrue(TEXT("Both message paths continue to the Blueprint return"),
				LinkInvalidationMessagePins(Schema, Message->GetThenPin(), Result->GetExecPin()))
			&& Test.TestTrue(TEXT("The Blueprint returns the message output"),
				LinkInvalidationMessagePins(Schema, Message->FindPin(UEdGraphSchema_K2::PN_ReturnValue, EGPD_Output), ObservedPin));
	}

	AActor* SpawnInvalidationActor(FAutomationTestBase& Test, UWorld* World, UClass* Class, const TCHAR* Label)
	{
		FActorSpawnParameters SpawnParams;
		SpawnParams.ObjectFlags |= RF_Transient;
		SpawnParams.SpawnCollisionHandlingOverride = ESpawnActorCollisionHandlingMethod::AlwaysSpawn;
		AActor* Actor = World->SpawnActor<AActor>(Class, FTransform::Identity, SpawnParams);
		Test.TestNotNull(Label, Actor);
		return Actor;
	}

	/** One isolated editor world plus its engine context, destroyed before the test returns. */
	class FInvalidationIsolatedWorld final
	{
	public:
		explicit FInvalidationIsolatedWorld(UEngine* InEngine)
			: Engine(InEngine)
		{
		}

		~FInvalidationIsolatedWorld()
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
	FRsK2InterfaceMessageTargetInvalidationTest,
	"Rureal.Interop.K2InterfaceMessageTargetInvalidation",
	EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

bool FRsK2InterfaceMessageTargetInvalidationTest::RunTest(const FString& Parameters)
{
	(void)Parameters;
	if (!TestTrue(TEXT("Interface target invalidation runs on the game thread"), IsInGameThread()))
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
	const FString PackageName = FString::Printf(TEXT("/RurealTest/K2InterfaceMessageInvalidation_%s"),
		*FGuid::NewGuid().ToString(EGuidFormats::Digits));
	TStrongObjectPtr<UBlueprint> Blueprint(FKismetEditorUtilities::CreateBlueprint(
		AActor::StaticClass(), CreatePackage(*PackageName), TEXT("BP_RurealInterfaceMessageInvalidation"), BPTYPE_Normal,
		UBlueprint::StaticClass(), UBlueprintGeneratedClass::StaticClass()));
	if (!TestNotNull(TEXT("The caller Blueprint is created"), Blueprint.Get())
		|| !AddInvalidationMessageGraph(*this, Blueprint.Get(), Probe, CallName))
	{
		return false;
	}

	FKismetEditorUtilities::CompileBlueprint(Blueprint.Get());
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

	UEngine* const Engine = GEngine;
	if (!TestNotNull(TEXT("The engine is available for an isolated world"), Engine))
	{
		return false;
	}
	FInvalidationIsolatedWorld World(Engine);
	if (!World.Create(*this, TEXT("The isolated world is created")))
	{
		return false;
	}

	TGuardValue<bool> AllowScriptExecution(GAllowActorScriptExecutionInEditor, true);
	AActor* const Caller = SpawnInvalidationActor(*this, World.World, Blueprint->GeneratedClass,
		TEXT("The Blueprint caller spawns"));
	AActor* const InvalidTarget = SpawnInvalidationActor(*this, World.World, ScriptClass,
		TEXT("The target that will be invalidated spawns"));
	AActor* const LiveTarget = SpawnInvalidationActor(*this, World.World, ScriptClass,
		TEXT("The live sibling target spawns"));
	if (Caller == nullptr || InvalidTarget == nullptr || LiveTarget == nullptr)
	{
		return false;
	}

	const auto InvokeMessage = [&](AActor* MessageTarget)
	{
		FStructOnScope CallParams(Call);
		uint8* const Data = CallParams.GetStructMemory();
		TargetParam->SetObjectPropertyValue_InContainer(Data, MessageTarget);
		ObservedParam->SetPropertyValue_InContainer(Data, INDEX_NONE);
		Caller->ProcessEvent(Call, Data);
		return ObservedParam->GetPropertyValue_InContainer(Data);
	};

	Counter->SetPropertyValue_InContainer(InvalidTarget, 7);
	Counter->SetPropertyValue_InContainer(LiveTarget, 5);
	TestEqual(TEXT("The message reaches the Rust target before invalidation"),
		InvokeMessage(InvalidTarget), 12);
	TestEqual(TEXT("The sibling target answers independently before invalidation"),
		InvokeMessage(LiveTarget), 10);

	// Retire the target exactly once; the sibling must stay alive through collection.
	const TWeakObjectPtr<AActor> InvalidWeak(InvalidTarget);
	InvalidTarget->Destroy();
	InvalidTarget->MarkAsGarbage();
	CollectGarbage(GARBAGE_COLLECTION_KEEPFLAGS);
	TestFalse(TEXT("The invalidated target no longer resolves"), InvalidWeak.IsValid());
	TestNull(TEXT("The invalidated target cannot yield a stale object"), InvalidWeak.Get());
	if (!TestTrue(TEXT("Collection did not take the caller or the live sibling"),
		IsValid(Caller) && IsValid(LiveTarget)))
	{
		return false;
	}

	// The message graph's interface cast fails for the now-null target, so the output
	// takes the default branch instead of reaching the retired Rust instance.
	TestEqual(TEXT("The invalidated target publishes the default result"),
		InvokeMessage(InvalidWeak.Get()), 0);

	Counter->SetPropertyValue_InContainer(LiveTarget, 11);
	TestEqual(TEXT("The live sibling keeps its own implementation after the other target is invalidated"),
		InvokeMessage(LiveTarget), 16);

	AActor* const Replacement = SpawnInvalidationActor(*this, World.World, ScriptClass,
		TEXT("A replacement target spawns after invalidation"));
	if (Replacement == nullptr)
	{
		return false;
	}
	TestTrue(TEXT("The replacement is a distinct live target"), Replacement != InvalidWeak.Get());

	Counter->SetPropertyValue_InContainer(Replacement, 3);
	TestEqual(TEXT("The replacement target answers after the original target is invalidated"),
		InvokeMessage(Replacement), 8);
	return true;
}

#endif // WITH_DEV_AUTOMATION_TESTS

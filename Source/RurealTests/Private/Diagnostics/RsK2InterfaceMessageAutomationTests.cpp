#include "Misc/AutomationTest.h"
#include "RsTestFixture.h"

#if WITH_DEV_AUTOMATION_TESTS

#include "EdGraph/EdGraph.h"
#include "EdGraph/EdGraphPin.h"
#include "EdGraphSchema_K2.h"
#include "Editor.h"
#include "Engine/Blueprint.h"
#include "Engine/BlueprintGeneratedClass.h"
#include "Engine/World.h"
#include "GameFramework/Actor.h"
#include "K2Node_FunctionEntry.h"
#include "K2Node_FunctionResult.h"
#include "K2Node_Message.h"
#include "Kismet2/BlueprintEditorUtils.h"
#include "Kismet2/KismetEditorUtilities.h"
#include "Misc/ScopeExit.h"
#include "Runtime/RsRuntimeHost.h"
#include "Rureal.h"
#include "Types/RsClass.h"
#include "UObject/Package.h"
#include "UObject/StructOnScope.h"
#include "UObject/UnrealType.h"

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
		UEdGraphPin* Target = Entry->CreateUserDefinedPin(TEXT("Target"), TargetType, EGPD_Output);

		FGraphNodeCreator<UK2Node_Message> MessageCreator(*Graph);
		UK2Node_Message* Message = MessageCreator.CreateNode();
		// Reference the interface declaration so K2 emits a message, not a direct Rust function call.
		Message->FunctionReference.SetExternalMember(InterfaceFunction->GetFName(), InterfaceFunction->GetOuterUClass());
		MessageCreator.Finalize();

		FGraphNodeCreator<UK2Node_FunctionResult> ResultCreator(*Graph);
		UK2Node_FunctionResult* Result = ResultCreator.CreateNode();
		ResultCreator.Finalize();
		FEdGraphPinType ResultType;
		ResultType.PinCategory = UEdGraphSchema_K2::PC_Int;
		UEdGraphPin* Observed = Result->CreateUserDefinedPin(TEXT("Observed"), ResultType, EGPD_Input);

		UEdGraphPin* Value = Message->FindPin(TEXT("Value"), EGPD_Input);
		if (!Test.TestNotNull(TEXT("The message exposes the interface input"), Value))
		{
			return false;
		}

		const UEdGraphSchema_K2& Schema = *GetDefault<UEdGraphSchema_K2>();
		Schema.TrySetDefaultValue(*Value, TEXT("5"));
		return Test.TestTrue(TEXT("Entry executes the interface message"),
				LinkMessagePins(Schema, Entry->FindPin(UEdGraphSchema_K2::PN_Then), Message->GetExecPin()))
			&& Test.TestTrue(TEXT("Message targets the supplied actor"),
				LinkMessagePins(Schema, Target, Message->FindPin(UEdGraphSchema_K2::PN_Self, EGPD_Input)))
			&& Test.TestTrue(TEXT("Both message paths continue to the Blueprint return"),
				LinkMessagePins(Schema, Message->GetThenPin(), Result->GetExecPin()))
			&& Test.TestTrue(TEXT("The Blueprint returns the message output"),
				LinkMessagePins(Schema, Message->FindPin(UEdGraphSchema_K2::PN_ReturnValue, EGPD_Output), Observed));
	}
}

IMPLEMENT_SIMPLE_AUTOMATION_TEST(
	FRsK2InterfaceMessageAutomationTest,
	"Rureal.Interop.K2InterfaceMessage",
	EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

bool FRsK2InterfaceMessageAutomationTest::RunTest(const FString& Parameters)
{
	(void)Parameters;
	FRurealRuntimeHost& Host = FRurealModule::Get().GetRuntimeHost();
	URsClass* ScriptClass = Host.FindScriptClass(TestFixtureActorName());
	UClass* InterfaceClass = Host.FindScriptInterface(TestFixtureInterfaceName());
	if (!TestNotNull(TEXT("test fixture actor is registered"), ScriptClass)
		|| !TestNotNull(TEXT("test fixture interface is registered"), InterfaceClass))
	{
		return false;
	}

	UFunction* Probe = InterfaceClass->FindFunctionByName(TestFixtureFunctionName(ERsTestProbe::ProbeValue));
	FIntProperty* Counter = FindFProperty<FIntProperty>(ScriptClass, TEXT("counter"));
	if (!TestNotNull(TEXT("ProbeValue is declared on the test fixture interface"), Probe)
		|| !TestNotNull(TEXT("counter is reflected"), Counter))
	{
		return false;
	}

	const FName CallName(TEXT("RunInterfaceMessage"));
	const FString PackageName = FString::Printf(TEXT("/RurealTest/K2InterfaceMessage_%s"),
		*FGuid::NewGuid().ToString(EGuidFormats::Digits));
	UBlueprint* Blueprint = FKismetEditorUtilities::CreateBlueprint(
		AActor::StaticClass(), CreatePackage(*PackageName), TEXT("BP_RurealInterfaceMessage"), BPTYPE_Normal,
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

	UFunction* Call = Blueprint->GeneratedClass->FindFunctionByName(CallName);
	if (!TestNotNull(TEXT("The compiled Blueprint entry point exists"), Call))
	{
		return false;
	}

	const FObjectProperty* Target = FindFProperty<FObjectProperty>(Call, TEXT("Target"));
	const FIntProperty* Observed = FindFProperty<FIntProperty>(Call, TEXT("Observed"));
	if (!TestNotNull(TEXT("The compiled function takes an actor target"), Target)
		|| !TestNotNull(TEXT("The compiled function publishes the message result"), Observed))
	{
		return false;
	}

	UWorld* World = GEditor != nullptr ? GEditor->GetEditorWorldContext().World() : nullptr;
	if (!TestNotNull(TEXT("The editor world is available"), World))
	{
		return false;
	}

	TGuardValue<bool> AllowScriptExecution(GAllowActorScriptExecutionInEditor, true);
	FActorSpawnParameters SpawnParams;
	SpawnParams.ObjectFlags |= RF_Transient;
	SpawnParams.SpawnCollisionHandlingOverride = ESpawnActorCollisionHandlingMethod::AlwaysSpawn;
	AActor* Caller = World->SpawnActor<AActor>(Blueprint->GeneratedClass, FTransform::Identity, SpawnParams);
	AActor* RustTarget = World->SpawnActor<AActor>(ScriptClass, FTransform::Identity, SpawnParams);
	AActor* PlainTarget = World->SpawnActor<AActor>(AActor::StaticClass(), FTransform::Identity, SpawnParams);
	ON_SCOPE_EXIT
	{
		for (AActor* Actor : {Caller, RustTarget, PlainTarget})
		{
			if (IsValid(Actor))
			{
				Actor->Destroy();
			}
		}
	};
	if (!TestNotNull(TEXT("The Blueprint caller spawns"), Caller)
		|| !TestNotNull(TEXT("The registered Rust actor spawns"), RustTarget)
		|| !TestNotNull(TEXT("The non-implementing actor spawns"), PlainTarget))
	{
		return false;
	}

	const auto InvokeMessage = [&](AActor* Actor)
	{
		FStructOnScope CallParams(Call);
		uint8* Data = CallParams.GetStructMemory();
		Target->SetObjectPropertyValue_InContainer(Data, Actor);
		Observed->SetPropertyValue_InContainer(Data, INDEX_NONE);
		Caller->ProcessEvent(Call, Data);
		return Observed->GetPropertyValue_InContainer(Data);
	};

	Counter->SetPropertyValue_InContainer(RustTarget, 7);
	TestEqual(TEXT("The message dispatches to the Rust implementation"), InvokeMessage(RustTarget), 12);
	Counter->SetPropertyValue_InContainer(RustTarget, 19);
	TestEqual(TEXT("The message sees the target's updated Rust state"), InvokeMessage(RustTarget), 24);
	TestEqual(TEXT("A non-implementing target publishes the default result"), InvokeMessage(PlainTarget), 0);
	return true;
}

#endif // WITH_DEV_AUTOMATION_TESTS

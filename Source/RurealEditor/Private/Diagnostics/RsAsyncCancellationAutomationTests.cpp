#include "RsAsyncCancellationProbe.h"

#include "Engine/CancellableAsyncAction.h"

void URsAsyncCancellationProbe::RecordCancellationAndReenter()
{
	++CancellationCount;
	bBroadcastAllowedDuringCancellation |= ShouldBroadcastDelegates();
	// Bound recursion so the old implementation fails the count assertion instead of hanging.
	if (CancellationCount == 1)
	{
		Cancel();
	}
}

#if WITH_DEV_AUTOMATION_TESTS

#include "EdGraph/EdGraph.h"
#include "EdGraphSchema_K2.h"
#include "Engine/Blueprint.h"
#include "Engine/GameInstance.h"
#include "K2Node_CallFunction.h"
#include "K2Node_Event.h"
#include "Kismet2/BlueprintEditorUtils.h"
#include "Kismet2/KismetEditorUtilities.h"
#include "Misc/AutomationTest.h"
#include "UObject/Package.h"
#include "UObject/StrongObjectPtr.h"

IMPLEMENT_SIMPLE_AUTOMATION_TEST(
	FRsAsyncCancellationAutomationTest,
	"Rureal.Async.CancellationReentry",
	EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

bool FRsAsyncCancellationAutomationTest::RunTest(const FString& Parameters)
{
	(void)Parameters;
	UClass* ParentClass = URsAsyncCancellationProbe::StaticClass();
	const FName BlueprintName = MakeUniqueObjectName(
		GetTransientPackage(), UBlueprint::StaticClass(), TEXT("RsAsyncCancellationFixture"));
	TStrongObjectPtr<UBlueprint> Blueprint(FKismetEditorUtilities::CreateBlueprint(
		ParentClass, GetTransientPackage(), BlueprintName, BPTYPE_Normal));
	if (!TestNotNull(TEXT("Transient cancellation Blueprint exists"), Blueprint.Get()))
	{
		return false;
	}
	Blueprint->ClearFlags(RF_Standalone);
	Blueprint->SetFlags(RF_Transient);

	UEdGraph* Graph = FBlueprintEditorUtils::FindEventGraph(Blueprint.Get());
	if (!TestNotNull(TEXT("Cancellation Blueprint has an event graph"), Graph))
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
	if (!TestNotNull(TEXT("Cancellation probe function exists"), ProbeFunction))
	{
		return false;
	}
	FGraphNodeCreator<UK2Node_CallFunction> CallCreator(*Graph);
	UK2Node_CallFunction* Call = CallCreator.CreateNode();
	Call->SetFromFunction(ProbeFunction);
	CallCreator.Finalize();

	UEdGraphPin* Then = CancelEvent->FindPin(UEdGraphSchema_K2::PN_Then);
	UEdGraphPin* Execute = Call->FindPin(UEdGraphSchema_K2::PN_Execute);
	if (!TestTrue(TEXT("ReceiveCancel is wired to the probe"),
		Then != nullptr && Execute != nullptr && Graph->GetSchema()->TryCreateConnection(Then, Execute)))
	{
		return false;
	}

	FKismetEditorUtilities::CompileBlueprint(Blueprint.Get());
	UClass* GeneratedClass = Blueprint->GeneratedClass;
	if (!TestTrue(TEXT("Cancellation Blueprint compiled"), Blueprint->Status != BS_Error)
		|| !TestNotNull(TEXT("Cancellation Blueprint generated a class"), GeneratedClass))
	{
		return false;
	}

	TStrongObjectPtr<UGameInstance> GameInstance(NewObject<UGameInstance>());
	TStrongObjectPtr<URsAsyncCancellationProbe> Action(
		NewObject<URsAsyncCancellationProbe>(GetTransientPackage(), GeneratedClass));
	Action->RegisterWithGameInstance(GameInstance.Get());
	TestTrue(TEXT("Registered action can broadcast before cancellation"), Action->ShouldBroadcastDelegates());

	Action->Cancel();
	TestEqual(TEXT("Re-entering Cancel did not dispatch ReceiveCancel again"), Action->CancellationCount, 1);
	TestFalse(TEXT("ReceiveCancel ran after engine cleanup disabled broadcasting"),
		Action->bBroadcastAllowedDuringCancellation);
	TestFalse(TEXT("Cancelled action is unregistered"), Action->IsRegistered());

	Action->Cancel();
	TestEqual(TEXT("Repeating Cancel did not dispatch ReceiveCancel again"), Action->CancellationCount, 1);
	return true;
}

#endif // WITH_DEV_AUTOMATION_TESTS

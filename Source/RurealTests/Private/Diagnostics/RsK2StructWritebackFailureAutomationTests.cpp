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
#include "Interop/RsInterop.h"
#include "K2Node_CallFunction.h"
#include "K2Node_FunctionEntry.h"
#include "K2Node_FunctionResult.h"
#include "Kismet2/BlueprintEditorUtils.h"
#include "Kismet2/KismetEditorUtilities.h"
#include "Misc/Guid.h"
#include "Misc/ScopeExit.h"
#include "Runtime/RsRuntimeHost.h"
#include "Rureal.h"
#include "Types/RsClass.h"
#include "Types/RsFunction.h"
#include "UObject/Package.h"
#include "UObject/StructOnScope.h"
#include "UObject/UnrealType.h"

namespace RurealK2StructWritebackTest
{

namespace
{
	URsClass* FixtureScriptClass(FAutomationTestBase& Test)
	{
		URsClass* ScriptClass = FRurealModule::Get().GetRuntimeHost().FindScriptClass(
			FName(TestFixtureActorName()));
		Test.TestNotNull(TEXT("test fixture actor is registered"), ScriptClass);
		return ScriptClass;
	}

	UBlueprint* CreateTransientBlueprint(
		FAutomationTestBase& Test,
		UClass* ParentClass,
		const FString& Prefix)
	{
		const FString PackageName = FString::Printf(
			TEXT("/RurealTest/%s_%s"),
			*Prefix,
			*FGuid::NewGuid().ToString(EGuidFormats::Digits));
		UPackage* Package = CreatePackage(*PackageName);
		UBlueprint* Blueprint = FKismetEditorUtilities::CreateBlueprint(
			ParentClass,
			Package,
			FName(*Prefix),
			BPTYPE_Normal,
			UBlueprint::StaticClass(),
			UBlueprintGeneratedClass::StaticClass());
		Test.TestNotNull(TEXT("transient Blueprint is created"), Blueprint);
		return Blueprint;
	}

	UK2Node_FunctionEntry* AddFunctionGraph(
		UBlueprint* Blueprint,
		const FName& FunctionName,
		UEdGraph*& OutGraph)
	{
		OutGraph = FBlueprintEditorUtils::CreateNewGraph(
			Blueprint,
			FunctionName,
			UEdGraph::StaticClass(),
			UEdGraphSchema_K2::StaticClass());
		if (OutGraph == nullptr)
		{
			return nullptr;
		}

		FBlueprintEditorUtils::AddFunctionGraph<UFunction>(Blueprint, OutGraph, true, nullptr);

		TArray<UK2Node_FunctionEntry*> Entries;
		OutGraph->GetNodesOfClass(Entries);
		return Entries.Num() > 0 ? Entries[0] : nullptr;
	}

	UK2Node_CallFunction* AddCall(UEdGraph* Graph, UFunction* Function)
	{
		FGraphNodeCreator<UK2Node_CallFunction> Creator(*Graph);
		UK2Node_CallFunction* Node = Creator.CreateNode();
		Node->SetFromFunction(Function);
		Creator.Finalize();
		return Node;
	}

	bool LinkPins(UEdGraph* Graph, UEdGraphPin* Output, UEdGraphPin* Input)
	{
		const UEdGraphSchema* Schema = Graph->GetSchema();
		return Output != nullptr && Input != nullptr && Schema != nullptr
			&& Schema->TryCreateConnection(Output, Input);
	}

	UClass* CompileBlueprint(FAutomationTestBase& Test, UBlueprint* Blueprint)
	{
		FKismetEditorUtilities::CompileBlueprint(Blueprint);
		if (Blueprint->Status == BS_Error)
		{
			Test.AddError(FString::Printf(
				TEXT("Blueprint '%s' failed to compile."),
				*Blueprint->GetName()));
			return nullptr;
		}
		UClass* GeneratedClass = Blueprint->GeneratedClass;
		Test.TestNotNull(TEXT("Blueprint produced a generated class"), GeneratedClass);
		return GeneratedClass;
	}

	AActor* SpawnActor(FAutomationTestBase& Test, UClass* Class)
	{
		UWorld* World = GEditor != nullptr ? GEditor->GetEditorWorldContext().World() : nullptr;
		if (!Test.TestNotNull(TEXT("editor world is available"), World))
		{
			return nullptr;
		}

		FActorSpawnParameters Parameters;
		Parameters.SpawnCollisionHandlingOverride = ESpawnActorCollisionHandlingMethod::AlwaysSpawn;
		AActor* Actor = World->SpawnActor<AActor>(Class, FTransform::Identity, Parameters);
		Test.TestNotNull(TEXT("Blueprint actor spawns"), Actor);
		return Actor;
	}

	int32 ReadCounter(UClass* Class, UObject* Object)
	{
		FIntProperty* Counter = FindFProperty<FIntProperty>(Class, TEXT("counter"));
		return Counter != nullptr && Object != nullptr
			? Counter->GetPropertyValue_InContainer(Object)
			: INDEX_NONE;
	}

	void WriteCounter(UClass* Class, UObject* Object, int32 Value)
	{
		if (FIntProperty* Counter = FindFProperty<FIntProperty>(Class, TEXT("counter")))
		{
			Counter->SetPropertyValue_InContainer(Object, Value);
		}
	}
}

// M4-02 K2 acceptance: compile a real Blueprint graph that calls
// ProbeStructPropertyWriteback through K2 and run it with ProcessEvent. The probe
// writes an atomic struct property (int32 followed by an FString array) and stages a
// pure out plus a return. A NUL in the staged second string must reject the whole
// write-back: the earlier scalar field, the string array, the pure out and the return
// all keep their caller/K2 defaults. This is distinct from K2MapReverseSlot (a mutable
// map reference) and K2ArrayReturn (container outputs). It does not cover Optional
// slots or a struct parameter's ref/out/return slot; those need a different fixture.
IMPLEMENT_SIMPLE_AUTOMATION_TEST(
	FRsK2StructWritebackFailureAutomationTest,
	"Rureal.Interop.K2StructWritebackFailure",
	EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

bool FRsK2StructWritebackFailureAutomationTest::RunTest(const FString& Parameters)
{
	(void)Parameters;
	if (!TestTrue(TEXT("The K2 struct write-back regression runs on the game thread"), IsInGameThread()))
	{
		return false;
	}

	URsClass* ScriptClass = FixtureScriptClass(*this);
	if (ScriptClass == nullptr)
	{
		return false;
	}
	URsFunction* Probe = Cast<URsFunction>(ScriptClass->FindFunctionByName(TestFixtureFunctionName(ERsTestProbe::ProbeStructPropertyWriteback)));
	UFunction* AddToCounter = ScriptClass->FindFunctionByName(TestFixtureFunctionName(ERsTestProbe::AddToCounter));
	if (!TestNotNull(TEXT("ProbeStructPropertyWriteback is generated"), Probe)
		|| !TestTrue(TEXT("The probe is a Blueprint-callable instance Rust binding"),
			Probe->HasAnyFunctionFlags(FUNC_BlueprintCallable)
			&& !Probe->HasAnyFunctionFlags(FUNC_Static)
			&& Probe->RustBinding != nullptr && Probe->RustBinding->Invoke != nullptr)
		|| !TestNotNull(TEXT("AddToCounter is generated"), AddToCounter))
	{
		return false;
	}

	const FBoolProperty* ProbeFail = FindFProperty<FBoolProperty>(Probe, TEXT("Fail"));
	const FBoolProperty* ProbeEmpty = FindFProperty<FBoolProperty>(Probe, TEXT("Empty"));
	const FIntProperty* ProbeOutput = FindFProperty<FIntProperty>(Probe, TEXT("Output"));
	const FIntProperty* ProbeReturn = CastField<FIntProperty>(Probe->GetReturnProperty());
	if (!TestNotNull(TEXT("Fail selects the per-field rejection"), ProbeFail)
		|| !TestNotNull(TEXT("Empty stays off for this regression"), ProbeEmpty)
		|| !TestTrue(TEXT("Output is a pure int32 out parameter"),
			ProbeOutput != nullptr
			&& ProbeOutput->HasAllPropertyFlags(CPF_Parm | CPF_OutParm)
			&& !ProbeOutput->HasAnyPropertyFlags(CPF_ReferenceParm | CPF_ConstParm | CPF_ReturnParm))
		|| !TestNotNull(TEXT("The probe returns int32"), ProbeReturn))
	{
		return false;
	}

	UBlueprint* Blueprint = CreateTransientBlueprint(*this, ScriptClass, TEXT("BP_RurealK2StructWriteback"));
	if (Blueprint == nullptr)
	{
		return false;
	}
	const FName FunctionName(TEXT("RunStructWritebackProbe"));
	const FName RejectName(TEXT("Reject"));
	const FName ObservedReturnName(TEXT("ObservedReturn"));
	const FName ObservedOutputName(TEXT("ObservedOutput"));
	const FName ReachedResultName(TEXT("ReachedResult"));

	UEdGraph* Graph = nullptr;
	UK2Node_FunctionEntry* Entry = AddFunctionGraph(Blueprint, FunctionName, Graph);
	if (!TestNotNull(TEXT("The Blueprint function has a K2 entry node"), Entry))
	{
		return false;
	}

	FEdGraphPinType BoolType;
	BoolType.PinCategory = UEdGraphSchema_K2::PC_Boolean;
	FEdGraphPinType IntType;
	IntType.PinCategory = UEdGraphSchema_K2::PC_Int;
	UEdGraphPin* Reject = Entry->CreateUserDefinedPin(RejectName, BoolType, EGPD_Output);
	UK2Node_CallFunction* ProbeCall = AddCall(Graph, Probe);
	UK2Node_CallFunction* FollowUp = AddCall(Graph, AddToCounter);
	FGraphNodeCreator<UK2Node_FunctionResult> ResultCreator(*Graph);
	UK2Node_FunctionResult* Result = ResultCreator.CreateNode();
	ResultCreator.Finalize();
	UEdGraphPin* ObservedReturn = Result->CreateUserDefinedPin(ObservedReturnName, IntType, EGPD_Input);
	UEdGraphPin* ObservedOutput = Result->CreateUserDefinedPin(ObservedOutputName, IntType, EGPD_Input);
	UEdGraphPin* ReachedResult = Result->CreateUserDefinedPin(ReachedResultName, BoolType, EGPD_Input);

	UEdGraphPin* FailInput = ProbeCall->FindPin(TEXT("Fail"), EGPD_Input);
	UEdGraphPin* EmptyInput = ProbeCall->FindPin(TEXT("Empty"), EGPD_Input);
	UEdGraphPin* OutputPin = ProbeCall->FindPin(TEXT("Output"), EGPD_Output);
	UEdGraphPin* ProbeReturnValue = ProbeCall->FindPin(UEdGraphSchema_K2::PN_ReturnValue, EGPD_Output);
	UEdGraphPin* Amount = FollowUp->FindPin(TEXT("Amount"), EGPD_Input);
	if (!TestNotNull(TEXT("The rejection entry pin is created"), Reject)
		|| !TestNotNull(TEXT("The probe exposes the Fail input"), FailInput)
		|| !TestNotNull(TEXT("The probe exposes the Empty input"), EmptyInput)
		|| !TestNotNull(TEXT("The probe exposes the pure out pin"), OutputPin)
		|| !TestNotNull(TEXT("The probe exposes its return pin"), ProbeReturnValue)
		|| !TestNotNull(TEXT("The result exposes the observed return"), ObservedReturn)
		|| !TestNotNull(TEXT("The result exposes the observed pure out"), ObservedOutput)
		|| !TestNotNull(TEXT("The result exposes a completion marker"), ReachedResult)
		|| !TestNotNull(TEXT("The follow-up call exposes Amount"), Amount))
	{
		return false;
	}
	const UEdGraphSchema_K2& Schema = *GetDefault<UEdGraphSchema_K2>();
	Schema.TrySetDefaultValue(*EmptyInput, TEXT("false"));
	Schema.TrySetDefaultValue(*ReachedResult, TEXT("true"));
	Schema.TrySetDefaultValue(*Amount, TEXT("7"));

	if (!TestTrue(TEXT("The Blueprint boolean input selects rejection"), LinkPins(Graph, Reject, FailInput))
		|| !TestTrue(TEXT("The pure out int feeds the Blueprint result"),
			LinkPins(Graph, OutputPin, ObservedOutput))
		|| !TestTrue(TEXT("The probe return feeds the Blueprint result"),
			LinkPins(Graph, ProbeReturnValue, ObservedReturn))
		|| !TestTrue(TEXT("The entry executes the Rust probe"),
			LinkPins(Graph, Entry->FindPin(UEdGraphSchema_K2::PN_Then), ProbeCall->GetExecPin()))
		|| !TestTrue(TEXT("The probe continues to the counter call"),
			LinkPins(Graph, ProbeCall->GetThenPin(), FollowUp->GetExecPin()))
		|| !TestTrue(TEXT("The counter call continues to the Blueprint result"),
			LinkPins(Graph, FollowUp->GetThenPin(), Result->GetExecPin())))
	{
		return false;
	}

	FBlueprintEditorUtils::MarkBlueprintAsStructurallyModified(Blueprint);
	UClass* GeneratedClass = CompileBlueprint(*this, Blueprint);
	if (GeneratedClass == nullptr)
	{
		return false;
	}
	UFunction* Call = GeneratedClass->FindFunctionByName(FunctionName);
	if (!TestTrue(TEXT("The Blueprint entry contains compiled K2 bytecode"),
		Call != nullptr && !Call->Script.IsEmpty()))
	{
		return false;
	}

	const FBoolProperty* RejectProperty = FindFProperty<FBoolProperty>(Call, RejectName);
	const FIntProperty* ObservedReturnProperty = FindFProperty<FIntProperty>(Call, ObservedReturnName);
	const FIntProperty* ObservedOutputProperty = FindFProperty<FIntProperty>(Call, ObservedOutputName);
	const FBoolProperty* ReachedResultProperty = FindFProperty<FBoolProperty>(Call, ReachedResultName);
	if (!TestTrue(TEXT("The Blueprint takes a by-value rejection input"),
			RejectProperty != nullptr && RejectProperty->HasAnyPropertyFlags(CPF_Parm)
			&& !RejectProperty->HasAnyPropertyFlags(CPF_OutParm))
		|| !TestTrue(TEXT("The Blueprint publishes the observed return"),
			ObservedReturnProperty != nullptr
			&& ObservedReturnProperty->HasAllPropertyFlags(CPF_Parm | CPF_OutParm))
		|| !TestTrue(TEXT("The Blueprint publishes the observed pure out"),
			ObservedOutputProperty != nullptr
			&& ObservedOutputProperty->HasAllPropertyFlags(CPF_Parm | CPF_OutParm))
		|| !TestTrue(TEXT("The Blueprint publishes a completion marker"),
			ReachedResultProperty != nullptr
			&& ReachedResultProperty->HasAllPropertyFlags(CPF_Parm | CPF_OutParm)))
	{
		return false;
	}

	TGuardValue<bool> AllowScriptExecution(GAllowActorScriptExecutionInEditor, true);
	AActor* Actor = SpawnActor(*this, GeneratedClass);
	if (Actor == nullptr)
	{
		return false;
	}
	ON_SCOPE_EXIT
	{
		Actor->Destroy();
	};

	FStructProperty* StructProperty = FindFProperty<FStructProperty>(Actor->GetClass(), TEXT("WritebackStruct"));
	UScriptStruct* Struct = StructProperty != nullptr ? StructProperty->Struct : nullptr;
	FIntProperty* Number = Struct != nullptr ? FindFProperty<FIntProperty>(Struct, TEXT("Number")) : nullptr;
	FArrayProperty* Strings = Struct != nullptr ? FindFProperty<FArrayProperty>(Struct, TEXT("Strings")) : nullptr;
	FStrProperty* StringElement = Strings != nullptr ? CastField<FStrProperty>(Strings->Inner) : nullptr;
	if (!TestTrue(TEXT("WritebackStruct reflects an int32 followed by an FString array"),
		StructProperty != nullptr && Number != nullptr && StringElement != nullptr))
	{
		return false;
	}

	uint8* StructData = StructProperty->ContainerPtrToValuePtr<uint8>(Actor);
	FScriptArrayHelper Array(Strings, Strings->ContainerPtrToValuePtr<uint8>(StructData));
	constexpr int32 OldNumber = -37;
	constexpr int32 InitialCounter = 10;
	constexpr int32 ExpectedReturn = 73;
	constexpr int32 ExpectedOutput = 0x5A5A;
	const TCHAR* const OldStrings[] = {TEXT("old-first"), TEXT("old-second"), TEXT("old-third")};
	const TCHAR* const NewStrings[] = {TEXT("first"), TEXT("second")};

	FRsRustFunctionBinding& Binding = *Probe->RustBinding;
	TGuardValue<int32> RestoreInvokeCount(Binding.InvokeCount, Binding.InvokeCount);
	for (const bool bReject : {false, true})
	{
		const FString Prefix = bReject ? TEXT("NUL rejection: ") : TEXT("Successful publication: ");
		FStructOnScope Frame(Call);
		uint8* Data = Frame.GetStructMemory();

		// Reseed the caller-owned struct before each call so the failure branch proves
		// that neither the scalar written before the bad element nor the array changed.
		Number->SetPropertyValue_InContainer(StructData, OldNumber);
		Array.EmptyValues();
		for (const TCHAR* Seed : OldStrings)
		{
			StringElement->SetPropertyValue(Array.GetRawPtr(Array.AddValue()), FString(Seed));
		}

		RejectProperty->SetPropertyValue_InContainer(Data, bReject);
		WriteCounter(GeneratedClass, Actor, InitialCounter);

		if (bReject)
		{
			AddExpectedErrorPlain(FString::Printf(TEXT("Rust script function '%s' failed with code %d."),
				*Probe->GetName(), static_cast<int32>(Rureal::Interop::EResult::InvalidArgument)),
				EAutomationExpectedErrorFlags::Contains, 1);
		}
		const int32 CallsBefore = Binding.InvokeCount;
		Actor->ProcessEvent(Call, Data);

		TestEqual(Prefix + TEXT("successful Rust invocations"), Binding.InvokeCount - CallsBefore, bReject ? 0 : 1);
		TestEqual(Prefix + TEXT("K2 executes the follow-up counter change"), ReadCounter(GeneratedClass, Actor), InitialCounter + 7);
		// Empty outputs alone would also match an invocation that never reached the result node.
		TestTrue(Prefix + TEXT("K2 executes the result node"), ReachedResultProperty->GetPropertyValue_InContainer(Data));
		// The pure out and return feed fresh K2 temporaries. A rejected struct write-back
		// must leave them at the zero default rather than publishing the staged values.
		TestEqual(Prefix + TEXT("the pure out stays unpublished"),
			ObservedOutputProperty->GetPropertyValue_InContainer(Data), bReject ? 0 : ExpectedOutput);
		TestEqual(Prefix + TEXT("the probe return stays unpublished"),
			ObservedReturnProperty->GetPropertyValue_InContainer(Data), bReject ? 0 : ExpectedReturn);

		TestEqual(Prefix + TEXT("the struct scalar field"),
			Number->GetPropertyValue_InContainer(StructData), bReject ? OldNumber : 17);
		const int32 ExpectedNum = static_cast<int32>(
			bReject ? UE_ARRAY_COUNT(OldStrings) : UE_ARRAY_COUNT(NewStrings));
		if (TestEqual(Prefix + TEXT("the struct string array length"), Array.Num(), ExpectedNum))
		{
			for (int32 Index = 0; Index < ExpectedNum; ++Index)
			{
				const TCHAR* Expected = bReject ? OldStrings[Index] : NewStrings[Index];
				TestEqual(Prefix + FString::Printf(TEXT("the struct string element %d"), Index),
					StringElement->GetPropertyValue(Array.GetRawPtr(Index)), FString(Expected));
			}
		}
	}
	return true;
}

} // namespace RurealK2StructWritebackTest
#endif

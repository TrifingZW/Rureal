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
#include "K2Node_VariableGet.h"
#include "Kismet2/BlueprintEditorUtils.h"
#include "Kismet2/KismetEditorUtilities.h"
#include "Misc/ScopeExit.h"
#include "Runtime/RsRuntimeHost.h"
#include "Rureal.h"
#include "Types/RsClass.h"
#include "Types/RsFunction.h"
#include "UObject/Package.h"
#include "UObject/StructOnScope.h"
#include "UObject/UnrealType.h"

namespace RurealK2MapReverseSlotTest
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

	UK2Node_VariableGet* AddSelfVariableGet(UEdGraph* Graph, const FName& PropertyName)
	{
		FGraphNodeCreator<UK2Node_VariableGet> Creator(*Graph);
		UK2Node_VariableGet* Node = Creator.CreateNode();
		Node->VariableReference.SetSelfMember(PropertyName);
		Creator.Finalize();
		return Node;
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

// M4-02 K2 acceptance: compile a real Blueprint graph that reads a
// TMap<FString, FString> member into ProbeStringMapWriteback's mutable reverse slot,
// then run it via ProcessEvent. Success publishes the whole map. A NUL in the staged
// second value must fail the write-back without changing the caller map or publishing
// the probe return. This fixture does not cover array/set/struct slots, pure out
// containers, or the empty/clear branch.
IMPLEMENT_SIMPLE_AUTOMATION_TEST(
	FRsK2MapReverseSlotAutomationTest,
	"Rureal.Interop.K2MapReverseSlot",
	EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

bool FRsK2MapReverseSlotAutomationTest::RunTest(const FString& Parameters)
{
	(void)Parameters;
	if (!TestTrue(TEXT("The K2 map reverse-slot regression runs on the game thread"), IsInGameThread()))
	{
		return false;
	}

	URsClass* ScriptClass = FixtureScriptClass(*this);
	if (ScriptClass == nullptr)
	{
		return false;
	}
	URsFunction* Probe = Cast<URsFunction>(ScriptClass->FindFunctionByName(TestFixtureFunctionName(ERsTestProbe::ProbeStringMapWriteback)));
	UFunction* AddToCounter = ScriptClass->FindFunctionByName(TestFixtureFunctionName(ERsTestProbe::AddToCounter));
	if (!TestNotNull(TEXT("ProbeStringMapWriteback is generated"), Probe)
		|| !TestTrue(TEXT("The probe is a Blueprint-callable instance Rust binding"),
			Probe->HasAnyFunctionFlags(FUNC_BlueprintCallable)
			&& !Probe->HasAnyFunctionFlags(FUNC_Static)
			&& Probe->RustBinding != nullptr && Probe->RustBinding->Invoke != nullptr)
		|| !TestNotNull(TEXT("AddToCounter is generated"), AddToCounter))
	{
		return false;
	}

	const FMapProperty* ProbeValues = FindFProperty<FMapProperty>(Probe, TEXT("Values"));
	const FStrProperty* ProbeKey = ProbeValues != nullptr ? CastField<FStrProperty>(ProbeValues->KeyProp) : nullptr;
	const FStrProperty* ProbeValue = ProbeValues != nullptr ? CastField<FStrProperty>(ProbeValues->ValueProp) : nullptr;
	const FBoolProperty* ProbeFail = FindFProperty<FBoolProperty>(Probe, TEXT("Fail"));
	const FBoolProperty* ProbeEmpty = FindFProperty<FBoolProperty>(Probe, TEXT("Empty"));
	const FIntProperty* ProbeReturn = CastField<FIntProperty>(Probe->GetReturnProperty());
	if (!TestTrue(TEXT("Values is a mutable TMap<FString, FString> reference slot"),
			ProbeValues != nullptr
			&& ProbeValues->HasAllPropertyFlags(CPF_Parm | CPF_OutParm | CPF_ReferenceParm)
			&& !ProbeValues->HasAnyPropertyFlags(CPF_ConstParm | CPF_ReturnParm)
			&& ProbeKey != nullptr && ProbeValue != nullptr)
		|| !TestNotNull(TEXT("Fail selects the per-element rejection"), ProbeFail)
		|| !TestNotNull(TEXT("Empty stays off for this regression"), ProbeEmpty)
		|| !TestNotNull(TEXT("The probe returns int32"), ProbeReturn))
	{
		return false;
	}

	UBlueprint* Blueprint = CreateTransientBlueprint(*this, ScriptClass, TEXT("BP_RurealK2MapReverseSlot"));
	if (Blueprint == nullptr)
	{
		return false;
	}
	const FName FunctionName(TEXT("RunMapReverseSlotProbe"));
	const FName CallerMapName(TEXT("CallerMap"));
	const FName RejectName(TEXT("RejectMapWriteback"));
	const FName ReachedResultName(TEXT("ReachedResult"));
	const FName ObservedReturnName(TEXT("ObservedReturn"));
	// The map member property is the persistent caller-owned slot. K2 registers a
	// variable read as passed by reference, which is the same path the scalar K2
	// reference-direction regression already covers.
	FEdGraphPinType MapType;
	MapType.PinCategory = UEdGraphSchema_K2::PC_String;
	MapType.ContainerType = EPinContainerType::Map;
	MapType.PinValueType.TerminalCategory = UEdGraphSchema_K2::PC_String;
	if (!TestTrue(TEXT("The transient Blueprint accepts a string map variable"),
		FBlueprintEditorUtils::AddMemberVariable(Blueprint, CallerMapName, MapType)))
	{
		return false;
	}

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
	UK2Node_VariableGet* CallerMapGet = AddSelfVariableGet(Graph, CallerMapName);
	UK2Node_CallFunction* ProbeCall = AddCall(Graph, Probe);
	UK2Node_CallFunction* FollowUp = AddCall(Graph, AddToCounter);
	FGraphNodeCreator<UK2Node_FunctionResult> ResultCreator(*Graph);
	UK2Node_FunctionResult* Result = ResultCreator.CreateNode();
	ResultCreator.Finalize();
	UEdGraphPin* ObservedReturn = Result->CreateUserDefinedPin(ObservedReturnName, IntType, EGPD_Input);
	UEdGraphPin* ReachedResult = Result->CreateUserDefinedPin(ReachedResultName, BoolType, EGPD_Input);

	UEdGraphPin* ValuesInput = ProbeCall->FindPin(TEXT("Values"), EGPD_Input);
	UEdGraphPin* FailInput = ProbeCall->FindPin(TEXT("Fail"), EGPD_Input);
	UEdGraphPin* EmptyInput = ProbeCall->FindPin(TEXT("Empty"), EGPD_Input);
	UEdGraphPin* ProbeReturnValue = ProbeCall->FindPin(UEdGraphSchema_K2::PN_ReturnValue, EGPD_Output);
	UEdGraphPin* Amount = FollowUp->FindPin(TEXT("Amount"), EGPD_Input);
	if (!TestNotNull(TEXT("The caller map variable read is created"), CallerMapGet)
		|| !TestNotNull(TEXT("The rejection entry pin is created"), Reject)
		|| !TestTrue(TEXT("Values is exposed as an input-only reference pin"),
			ValuesInput != nullptr && ValuesInput->PinType.bIsReference
			&& ProbeCall->FindPin(TEXT("Values"), EGPD_Output) == nullptr)
		|| !TestNotNull(TEXT("The probe exposes the Fail input"), FailInput)
		|| !TestNotNull(TEXT("The probe exposes the Empty input"), EmptyInput)
		|| !TestNotNull(TEXT("The probe exposes its return pin"), ProbeReturnValue)
		|| !TestNotNull(TEXT("The result exposes the observed return"), ObservedReturn)
		|| !TestNotNull(TEXT("The result exposes a completion marker"), ReachedResult)
		|| !TestNotNull(TEXT("The follow-up call exposes Amount"), Amount))
	{
		return false;
	}
	const UEdGraphSchema_K2& Schema = *GetDefault<UEdGraphSchema_K2>();
	Schema.TrySetDefaultValue(*EmptyInput, TEXT("false"));
	Schema.TrySetDefaultValue(*ReachedResult, TEXT("true"));
	Schema.TrySetDefaultValue(*Amount, TEXT("7"));

	if (!TestTrue(TEXT("The caller map variable feeds the writable reverse slot"),
			LinkPins(Graph, CallerMapGet->GetValuePin(), ValuesInput))
		|| !TestTrue(TEXT("The Blueprint boolean input selects rejection"), LinkPins(Graph, Reject, FailInput))
		|| !TestTrue(TEXT("The probe return feeds the Blueprint result"), LinkPins(Graph, ProbeReturnValue, ObservedReturn))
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

	FMapProperty* CallerMapProperty = FindFProperty<FMapProperty>(GeneratedClass, CallerMapName);
	const FBoolProperty* RejectProperty = FindFProperty<FBoolProperty>(Call, RejectName);
	const FIntProperty* ObservedReturnProperty = FindFProperty<FIntProperty>(Call, ObservedReturnName);
	const FBoolProperty* ReachedResultProperty = FindFProperty<FBoolProperty>(Call, ReachedResultName);
	const FStrProperty* CallerKey = CallerMapProperty != nullptr
		? CastField<FStrProperty>(CallerMapProperty->KeyProp)
		: nullptr;
	const FStrProperty* CallerValue = CallerMapProperty != nullptr
		? CastField<FStrProperty>(CallerMapProperty->ValueProp)
		: nullptr;
	if (!TestTrue(TEXT("The Blueprint exposes the caller-owned string map variable"),
			CallerMapProperty != nullptr && CallerKey != nullptr && CallerValue != nullptr
			&& CallerMapProperty->HasAnyPropertyFlags(CPF_BlueprintVisible))
		|| !TestTrue(TEXT("The Blueprint takes a by-value rejection input"),
			RejectProperty != nullptr && RejectProperty->HasAnyPropertyFlags(CPF_Parm)
			&& !RejectProperty->HasAnyPropertyFlags(CPF_OutParm))
		|| !TestTrue(TEXT("The Blueprint publishes the observed return"),
			ObservedReturnProperty != nullptr
			&& ObservedReturnProperty->HasAllPropertyFlags(CPF_Parm | CPF_OutParm))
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

	const FString SeedKey = TEXT("seed-\U0001f680");
	const FString SeedValue = TEXT("old-\u00e9");
	const FString KeptKey = TEXT("kept");
	const FString KeptValue = TEXT("unchanged");
	const FString EmptyKey;
	const FString EmptyValue;
	const FString UnicodeKey = TEXT("\u6587\U0001f680");
	const FString WrittenSeedValue = TEXT("old-\u00e9-\u6587\U0001f680");
	constexpr int32 InitialCounter = 10;
	constexpr int32 ExpectedReturn = 73;

	FRsRustFunctionBinding& Binding = *Probe->RustBinding;
	TGuardValue<int32> RestoreInvokeCount(Binding.InvokeCount, Binding.InvokeCount);
	for (const bool bReject : {false, true})
	{
		const FString Prefix = bReject ? TEXT("NUL rejection: ") : TEXT("Successful publication: ");
		FStructOnScope Frame(Call);
		uint8* Data = Frame.GetStructMemory();
		FScriptMapHelper SeedMap(CallerMapProperty, CallerMapProperty->ContainerPtrToValuePtr<uint8>(Actor));
		SeedMap.EmptyValues();
		SeedMap.AddPair(&SeedKey, &SeedValue);
		SeedMap.AddPair(&KeptKey, &KeptValue);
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
		TestTrue(Prefix + TEXT("K2 executes the result node"), ReachedResultProperty->GetPropertyValue_InContainer(Data));
		// The K2 return pin is a fresh temporary. A failed write-back must leave it at
		// the zero-initialized default rather than publishing the staged 73.
		TestEqual(Prefix + TEXT("the probe return stays unpublished"), ObservedReturnProperty->GetPropertyValue_InContainer(Data),
			bReject ? 0 : ExpectedReturn);
		FScriptMapHelper Map(CallerMapProperty, CallerMapProperty->ContainerPtrToValuePtr<uint8>(Actor));
		TestEqual(Prefix + TEXT("caller map size"), Map.Num(), bReject ? 2 : 3);
		if (bReject)
		{
			const int32 SeedIndex = Map.FindMapPairIndexFromHash(&SeedKey);
			if (TestTrue(Prefix + TEXT("the original seed key is still present"), SeedIndex != INDEX_NONE))
			{
				TestEqual(Prefix + TEXT("the original seed value is untouched"),
					CallerValue->GetPropertyValue(Map.GetValuePtr(SeedIndex)), SeedValue);
			}
			const int32 KeptIndex = Map.FindMapPairIndexFromHash(&KeptKey);
			if (TestTrue(Prefix + TEXT("the unrelated key is still present"), KeptIndex != INDEX_NONE))
			{
				TestEqual(Prefix + TEXT("the unrelated value is untouched"),
					CallerValue->GetPropertyValue(Map.GetValuePtr(KeptIndex)), KeptValue);
			}
			TestEqual(Prefix + TEXT("the empty-key element was not published"),
				Map.FindMapPairIndexFromHash(&EmptyKey), INDEX_NONE);
			TestEqual(Prefix + TEXT("the Unicode key was not published"),
				Map.FindMapPairIndexFromHash(&UnicodeKey), INDEX_NONE);
		}
		else
		{
			const int32 EmptyIndex = Map.FindMapPairIndexFromHash(&EmptyKey);
			if (TestTrue(Prefix + TEXT("the empty-key element is published"), EmptyIndex != INDEX_NONE))
			{
				TestEqual(Prefix + TEXT("the empty-key value is published"),
					CallerValue->GetPropertyValue(Map.GetValuePtr(EmptyIndex)), WrittenSeedValue);
			}
			const int32 UnicodeIndex = Map.FindMapPairIndexFromHash(&UnicodeKey);
			if (TestTrue(Prefix + TEXT("the Unicode key is published"), UnicodeIndex != INDEX_NONE))
			{
				TestEqual(Prefix + TEXT("the Unicode value is published"),
					CallerValue->GetPropertyValue(Map.GetValuePtr(UnicodeIndex)), EmptyValue);
			}
			const int32 KeptIndex = Map.FindMapPairIndexFromHash(&KeptKey);
			if (TestTrue(Prefix + TEXT("the unrelated key survives"), KeptIndex != INDEX_NONE))
			{
				TestEqual(Prefix + TEXT("the unrelated value survives"),
					CallerValue->GetPropertyValue(Map.GetValuePtr(KeptIndex)), KeptValue);
			}
			TestEqual(Prefix + TEXT("the moved seed key is removed"),
				Map.FindMapPairIndexFromHash(&SeedKey), INDEX_NONE);
		}
	}
	return true;
}

} // namespace RurealK2MapReverseSlotTest
#endif

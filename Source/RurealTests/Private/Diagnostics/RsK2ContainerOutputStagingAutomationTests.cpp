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
#include "Misc/Guid.h"
#include "Misc/ScopeExit.h"
#include "Runtime/RsRuntimeHost.h"
#include "Rureal.h"
#include "Types/RsClass.h"
#include "Types/RsFunction.h"
#include "UObject/Package.h"
#include "UObject/StructOnScope.h"
#include "UObject/UnrealType.h"

namespace
{
	URsClass* K2ContainerFixtureClass(FAutomationTestBase& Test)
	{
		URsClass* ScriptClass = FRurealModule::Get().GetRuntimeHost().FindScriptClass(
			FName(TestFixtureActorName()));
		Test.TestNotNull(TEXT("test fixture actor is registered"), ScriptClass);
		return ScriptClass;
	}

	UBlueprint* K2ContainerCreateBlueprint(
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

	UK2Node_FunctionEntry* K2ContainerAddFunctionGraph(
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

	UK2Node_VariableGet* K2ContainerAddSelfVariableGet(UEdGraph* Graph, const FName& PropertyName)
	{
		FGraphNodeCreator<UK2Node_VariableGet> Creator(*Graph);
		UK2Node_VariableGet* Node = Creator.CreateNode();
		Node->VariableReference.SetSelfMember(PropertyName);
		Creator.Finalize();
		return Node;
	}

	UK2Node_CallFunction* K2ContainerAddCall(UEdGraph* Graph, UFunction* Function)
	{
		FGraphNodeCreator<UK2Node_CallFunction> Creator(*Graph);
		UK2Node_CallFunction* Node = Creator.CreateNode();
		Node->SetFromFunction(Function);
		Creator.Finalize();
		return Node;
	}

	bool K2ContainerLinkPins(UEdGraph* Graph, UEdGraphPin* Output, UEdGraphPin* Input)
	{
		const UEdGraphSchema* Schema = Graph->GetSchema();
		return Output != nullptr && Input != nullptr && Schema != nullptr
			&& Schema->TryCreateConnection(Output, Input);
	}

	UClass* K2ContainerCompileBlueprint(FAutomationTestBase& Test, UBlueprint* Blueprint)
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

	AActor* K2ContainerSpawnActor(FAutomationTestBase& Test, UClass* Class)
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

	int32 K2ContainerReadCounter(UClass* Class, UObject* Object)
	{
		FIntProperty* Counter = FindFProperty<FIntProperty>(Class, TEXT("counter"));
		return Counter != nullptr && Object != nullptr
			? Counter->GetPropertyValue_InContainer(Object)
			: INDEX_NONE;
	}

	void K2ContainerWriteCounter(UClass* Class, UObject* Object, int32 Value)
	{
		if (FIntProperty* Counter = FindFProperty<FIntProperty>(Class, TEXT("counter")))
		{
			Counter->SetPropertyValue_InContainer(Object, Value);
		}
	}
}

// M4-02 K2 acceptance: compile a real Blueprint graph that feeds a caller-owned
// TMap<int32, FString> member into ProbeContainerOutputStaging's mutable reverse
// slot, consumes its pure TSet<FString> out and TArray<FString> return, then run
// the graph with ProcessEvent. Success must publish the map ref, the set out and
// the array return. A rejected second return element must leave the K2-owned map
// storage unchanged and leave the set/array result pins empty. This is the K2
// counterpart to GeneratedProcessEventContainerOutputStaging, which stages the
// same probe in a caller frame rather than through K2 member storage.
IMPLEMENT_SIMPLE_AUTOMATION_TEST(
	FRsK2ContainerOutputStagingAutomationTest,
	"Rureal.Interop.K2ContainerOutputStaging",
	EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

bool FRsK2ContainerOutputStagingAutomationTest::RunTest(const FString& Parameters)
{
	(void)Parameters;
	if (!TestTrue(TEXT("The K2 container staging regression runs on the game thread"), IsInGameThread()))
	{
		return false;
	}

	URsClass* ScriptClass = K2ContainerFixtureClass(*this);
	if (ScriptClass == nullptr)
	{
		return false;
	}
	URsFunction* Probe = Cast<URsFunction>(ScriptClass->FindFunctionByName(TestFixtureFunctionName(ERsTestProbe::ProbeContainerOutputStaging)));
	UFunction* AddToCounter = ScriptClass->FindFunctionByName(TestFixtureFunctionName(ERsTestProbe::AddToCounter));
	if (!TestNotNull(TEXT("ProbeContainerOutputStaging is generated"), Probe)
		|| !TestTrue(TEXT("The probe is a Blueprint-callable static Rust binding"),
			Probe->HasAllFunctionFlags(FUNC_Static | FUNC_BlueprintCallable)
			&& Probe->RustBinding != nullptr && Probe->RustBinding->Invoke != nullptr)
		|| !TestNotNull(TEXT("AddToCounter is generated"), AddToCounter))
	{
		return false;
	}

	const FMapProperty* ProbeValues = FindFProperty<FMapProperty>(Probe, TEXT("Values"));
	const FIntProperty* ProbeKey = ProbeValues != nullptr ? CastField<FIntProperty>(ProbeValues->KeyProp) : nullptr;
	const FStrProperty* ProbeValue = ProbeValues != nullptr ? CastField<FStrProperty>(ProbeValues->ValueProp) : nullptr;
	const FSetProperty* ProbeOutput = FindFProperty<FSetProperty>(Probe, TEXT("Output"));
	const FStrProperty* ProbeOutputElement = ProbeOutput != nullptr
		? CastField<FStrProperty>(ProbeOutput->ElementProp) : nullptr;
	const FBoolProperty* ProbeReject = FindFProperty<FBoolProperty>(Probe, TEXT("RejectReturn"));
	const FArrayProperty* ProbeReturn = CastField<FArrayProperty>(Probe->GetReturnProperty());
	const FStrProperty* ProbeReturnElement = ProbeReturn != nullptr
		? CastField<FStrProperty>(ProbeReturn->Inner) : nullptr;
	if (!TestTrue(TEXT("Values is a mutable TMap<int32, FString> reference slot"),
			ProbeValues != nullptr
			&& ProbeValues->HasAllPropertyFlags(CPF_Parm | CPF_OutParm | CPF_ReferenceParm)
			&& !ProbeValues->HasAnyPropertyFlags(CPF_ConstParm | CPF_ReturnParm)
			&& ProbeKey != nullptr && ProbeValue != nullptr)
		|| !TestTrue(TEXT("Output is a pure TSet<FString> out slot"),
			ProbeOutput != nullptr
			&& ProbeOutput->HasAllPropertyFlags(CPF_Parm | CPF_OutParm)
			&& !ProbeOutput->HasAnyPropertyFlags(CPF_ConstParm | CPF_ReferenceParm | CPF_ReturnParm)
			&& ProbeOutputElement != nullptr)
		|| !TestNotNull(TEXT("RejectReturn parameter"), ProbeReject)
		|| !TestTrue(TEXT("The return slot is a TArray<FString>"), ProbeReturnElement != nullptr))
	{
		return false;
	}

	UBlueprint* Blueprint = K2ContainerCreateBlueprint(*this, ScriptClass, TEXT("BP_RurealK2ContainerOutputStaging"));
	if (Blueprint == nullptr)
	{
		return false;
	}
	const FName FunctionName(TEXT("RunContainerOutputStagingProbe"));
	const FName CallerMapName(TEXT("CallerMap"));
	const FName RejectName(TEXT("RejectContainerReturn"));
	const FName ObservedSetName(TEXT("ObservedSetOut"));
	const FName ObservedArrayName(TEXT("ObservedArrayReturn"));
	const FName ReachedResultName(TEXT("ReachedResult"));

	FEdGraphPinType MapType;
	MapType.PinCategory = UEdGraphSchema_K2::PC_Int;
	MapType.ContainerType = EPinContainerType::Map;
	MapType.PinValueType.TerminalCategory = UEdGraphSchema_K2::PC_String;
	FEdGraphPinType SetType;
	SetType.PinCategory = UEdGraphSchema_K2::PC_String;
	SetType.ContainerType = EPinContainerType::Set;
	FEdGraphPinType ArrayType = SetType;
	ArrayType.ContainerType = EPinContainerType::Array;
	FEdGraphPinType BoolType;
	BoolType.PinCategory = UEdGraphSchema_K2::PC_Boolean;
	if (!TestTrue(TEXT("The transient Blueprint accepts an int/string map variable"),
		FBlueprintEditorUtils::AddMemberVariable(Blueprint, CallerMapName, MapType)))
	{
		return false;
	}

	UEdGraph* Graph = nullptr;
	UK2Node_FunctionEntry* Entry = K2ContainerAddFunctionGraph(Blueprint, FunctionName, Graph);
	if (!TestNotNull(TEXT("The Blueprint function has a K2 entry node"), Entry))
	{
		return false;
	}

	UEdGraphPin* Reject = Entry->CreateUserDefinedPin(RejectName, BoolType, EGPD_Output);
	UK2Node_VariableGet* CallerMapGet = K2ContainerAddSelfVariableGet(Graph, CallerMapName);
	UK2Node_CallFunction* ProbeCall = K2ContainerAddCall(Graph, Probe);
	UK2Node_CallFunction* FollowUp = K2ContainerAddCall(Graph, AddToCounter);
	FGraphNodeCreator<UK2Node_FunctionResult> ResultCreator(*Graph);
	UK2Node_FunctionResult* Result = ResultCreator.CreateNode();
	ResultCreator.Finalize();
	UEdGraphPin* ObservedSet = Result->CreateUserDefinedPin(ObservedSetName, SetType, EGPD_Input);
	UEdGraphPin* ObservedArray = Result->CreateUserDefinedPin(ObservedArrayName, ArrayType, EGPD_Input);
	UEdGraphPin* ReachedResult = Result->CreateUserDefinedPin(ReachedResultName, BoolType, EGPD_Input);

	UEdGraphPin* ValuesInput = ProbeCall->FindPin(TEXT("Values"), EGPD_Input);
	UEdGraphPin* OutputPin = ProbeCall->FindPin(TEXT("Output"), EGPD_Output);
	UEdGraphPin* RejectInput = ProbeCall->FindPin(TEXT("RejectReturn"), EGPD_Input);
	UEdGraphPin* ReturnPin = ProbeCall->FindPin(UEdGraphSchema_K2::PN_ReturnValue, EGPD_Output);
	UEdGraphPin* Amount = FollowUp->FindPin(TEXT("Amount"), EGPD_Input);
	if (!TestNotNull(TEXT("The caller map variable read is created"), CallerMapGet)
		|| !TestNotNull(TEXT("The rejection entry pin is created"), Reject)
		|| !TestTrue(TEXT("Values is exposed as an input-only reference pin"),
			ValuesInput != nullptr && ValuesInput->PinType.bIsReference
			&& ProbeCall->FindPin(TEXT("Values"), EGPD_Output) == nullptr)
		|| !TestNotNull(TEXT("The probe exposes the pure set out pin"), OutputPin)
		|| !TestNotNull(TEXT("The probe exposes the rejection input"), RejectInput)
		|| !TestNotNull(TEXT("The probe exposes its array return pin"), ReturnPin)
		|| !TestNotNull(TEXT("The result exposes the observed set out"), ObservedSet)
		|| !TestNotNull(TEXT("The result exposes the observed array return"), ObservedArray)
		|| !TestNotNull(TEXT("The result exposes a completion marker"), ReachedResult)
		|| !TestNotNull(TEXT("The follow-up call exposes Amount"), Amount))
	{
		return false;
	}
	const UEdGraphSchema_K2& Schema = *GetDefault<UEdGraphSchema_K2>();
	Schema.TrySetDefaultValue(*ReachedResult, TEXT("true"));
	Schema.TrySetDefaultValue(*Amount, TEXT("7"));

	if (!TestTrue(TEXT("The caller map feeds the writable reverse slot"),
			K2ContainerLinkPins(Graph, CallerMapGet->GetValuePin(), ValuesInput))
		|| !TestTrue(TEXT("The Blueprint boolean input selects rejection"),
			K2ContainerLinkPins(Graph, Reject, RejectInput))
		|| !TestTrue(TEXT("The pure set out feeds the Blueprint result"),
			K2ContainerLinkPins(Graph, OutputPin, ObservedSet))
		|| !TestTrue(TEXT("The array return feeds the Blueprint result"),
			K2ContainerLinkPins(Graph, ReturnPin, ObservedArray))
		|| !TestTrue(TEXT("The entry executes the Rust probe"),
			K2ContainerLinkPins(Graph, Entry->FindPin(UEdGraphSchema_K2::PN_Then), ProbeCall->GetExecPin()))
		|| !TestTrue(TEXT("The probe continues to the counter call"),
			K2ContainerLinkPins(Graph, ProbeCall->GetThenPin(), FollowUp->GetExecPin()))
		|| !TestTrue(TEXT("The counter call continues to the Blueprint result"),
			K2ContainerLinkPins(Graph, FollowUp->GetThenPin(), Result->GetExecPin())))
	{
		return false;
	}

	FBlueprintEditorUtils::MarkBlueprintAsStructurallyModified(Blueprint);
	UClass* GeneratedClass = K2ContainerCompileBlueprint(*this, Blueprint);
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
	const FIntProperty* CallerKey = CallerMapProperty != nullptr
		? CastField<FIntProperty>(CallerMapProperty->KeyProp) : nullptr;
	const FStrProperty* CallerValue = CallerMapProperty != nullptr
		? CastField<FStrProperty>(CallerMapProperty->ValueProp) : nullptr;
	const FBoolProperty* RejectProperty = FindFProperty<FBoolProperty>(Call, RejectName);
	const FSetProperty* ObservedSetProperty = FindFProperty<FSetProperty>(Call, ObservedSetName);
	const FStrProperty* ObservedSetElement = ObservedSetProperty != nullptr
		? CastField<FStrProperty>(ObservedSetProperty->ElementProp) : nullptr;
	const FArrayProperty* ObservedArrayProperty = FindFProperty<FArrayProperty>(Call, ObservedArrayName);
	const FStrProperty* ObservedArrayElement = ObservedArrayProperty != nullptr
		? CastField<FStrProperty>(ObservedArrayProperty->Inner) : nullptr;
	const FBoolProperty* ReachedResultProperty = FindFProperty<FBoolProperty>(Call, ReachedResultName);
	if (!TestTrue(TEXT("The Blueprint exposes the caller-owned int/string map variable"),
			CallerMapProperty != nullptr && CallerKey != nullptr && CallerValue != nullptr
			&& CallerMapProperty->HasAnyPropertyFlags(CPF_BlueprintVisible))
		|| !TestTrue(TEXT("The Blueprint takes a by-value rejection input"),
			RejectProperty != nullptr && RejectProperty->HasAnyPropertyFlags(CPF_Parm)
			&& !RejectProperty->HasAnyPropertyFlags(CPF_OutParm))
		|| !TestTrue(TEXT("The Blueprint publishes the observed set out"),
			ObservedSetProperty != nullptr && ObservedSetElement != nullptr
			&& ObservedSetProperty->HasAllPropertyFlags(CPF_Parm | CPF_OutParm))
		|| !TestTrue(TEXT("The Blueprint publishes the observed array return"),
			ObservedArrayProperty != nullptr && ObservedArrayElement != nullptr
			&& ObservedArrayProperty->HasAllPropertyFlags(CPF_Parm | CPF_OutParm))
		|| !TestTrue(TEXT("The Blueprint publishes a completion marker"),
			ReachedResultProperty != nullptr
			&& ReachedResultProperty->HasAllPropertyFlags(CPF_Parm | CPF_OutParm)))
	{
		return false;
	}

	TGuardValue<bool> AllowScriptExecution(GAllowActorScriptExecutionInEditor, true);
	AActor* Actor = K2ContainerSpawnActor(*this, GeneratedClass);
	if (Actor == nullptr)
	{
		return false;
	}
	ON_SCOPE_EXIT
	{
		Actor->Destroy();
	};

	struct FIntStringEntry
	{
		int32 Key;
		FString Value;
	};
	const FIntStringEntry CallerMap[] = {
		{1, FString(TEXT("caller-a"))},
		{2, FString(TEXT("caller-b"))},
	};
	const FIntStringEntry WrittenMap[] = {
		{1, FString(TEXT("caller-a-ref"))},
		{2, FString(TEXT("caller-b-ref"))},
		{99, FString(TEXT("added"))},
	};
	const FString WrittenSet[] = {FString(TEXT("out-first")), FString(TEXT("out-second"))};
	const FString WrittenReturn[] = {FString(TEXT("ret-first")), FString(TEXT("ret-second"))};

	constexpr int32 InitialCounter = 10;
	FRsRustFunctionBinding& Binding = *Probe->RustBinding;
	TGuardValue<int32> RestoreInvokeCount(Binding.InvokeCount, Binding.InvokeCount);
	for (const bool bReject : {false, true})
	{
		const FString Prefix = bReject ? TEXT("Rejected second return element: ") : TEXT("Successful return: ");
		FStructOnScope Frame(Call);
		uint8* Data = Frame.GetStructMemory();

		// Reseed the persistent caller-owned map before each call so the failure
		// branch proves K2 never published the staged replacement.
		FScriptMapHelper SeedMap(CallerMapProperty, CallerMapProperty->ContainerPtrToValuePtr<uint8>(Actor));
		SeedMap.EmptyValues();
		for (const FIntStringEntry& MapEntry : CallerMap)
		{
			SeedMap.AddPair(&MapEntry.Key, &MapEntry.Value);
		}
		RejectProperty->SetPropertyValue_InContainer(Data, bReject);
		K2ContainerWriteCounter(GeneratedClass, Actor, InitialCounter);

		if (bReject)
		{
			AddExpectedErrorPlain(FString::Printf(TEXT("Rust script function '%s' failed with code %d."),
				*Probe->GetName(), static_cast<int32>(Rureal::Interop::EResult::InvalidArgument)),
				EAutomationExpectedErrorFlags::Contains, 1);
		}
		const int32 CallsBefore = Binding.InvokeCount;
		Actor->ProcessEvent(Call, Data);

		TestEqual(Prefix + TEXT("successful Rust invocations"), Binding.InvokeCount - CallsBefore, bReject ? 0 : 1);
		TestEqual(Prefix + TEXT("K2 executes the follow-up counter change"),
			K2ContainerReadCounter(GeneratedClass, Actor), InitialCounter + 7);
		TestTrue(Prefix + TEXT("K2 executes the result node"),
			ReachedResultProperty->GetPropertyValue_InContainer(Data));

		// The member map is real K2 caller storage, not a staging frame. A failed
		// write-back must leave all of its entries and values untouched.
		FScriptMapHelper Map(CallerMapProperty, CallerMapProperty->ContainerPtrToValuePtr<uint8>(Actor));
		const FIntStringEntry* ExpectedMap = bReject ? CallerMap : WrittenMap;
		const int32 ExpectedNum = bReject ? UE_ARRAY_COUNT(CallerMap) : UE_ARRAY_COUNT(WrittenMap);
		TestEqual(Prefix + TEXT("caller map size"), Map.Num(), ExpectedNum);
		if (bReject)
		{
			TestEqual(Prefix + TEXT("the staged extra key is not published"),
				Map.FindMapPairIndexFromHash(&WrittenMap[2].Key), INDEX_NONE);
		}
		for (int32 Index = 0; Index < ExpectedNum; ++Index)
		{
			const FIntStringEntry& ExpectedEntry = ExpectedMap[Index];
			int32 Key = ExpectedEntry.Key;
			const int32 MapIndex = Map.FindMapPairIndexFromHash(&Key);
			const FString Label = Prefix + FString::Printf(TEXT("caller map key %d"), ExpectedEntry.Key);
			if (TestTrue(Label + TEXT(" exists"), MapIndex != INDEX_NONE))
			{
				TestEqual(Label + TEXT(" value"),
					CallerValue->GetPropertyValue(Map.GetValuePtr(MapIndex)), ExpectedEntry.Value);
			}
		}

		FScriptSetHelper ObservedSetHelper(ObservedSetProperty,
			ObservedSetProperty->ContainerPtrToValuePtr<uint8>(Data));
		FScriptArrayHelper ObservedArrayHelper(ObservedArrayProperty,
			ObservedArrayProperty->ContainerPtrToValuePtr<uint8>(Data));
		if (bReject)
		{
			TestEqual(Prefix + TEXT("the pure set out stays empty"), ObservedSetHelper.Num(), 0);
			TestEqual(Prefix + TEXT("the array return stays empty"), ObservedArrayHelper.Num(), 0);
		}
		else
		{
			if (TestEqual(Prefix + TEXT("the pure set out publishes both elements"),
				ObservedSetHelper.Num(), static_cast<int32>(UE_ARRAY_COUNT(WrittenSet))))
			{
				for (const FString& Element : WrittenSet)
				{
					FString Value = Element;
					TestTrue(Prefix + FString::Printf(TEXT("set element '%s' is published"), *Element),
						ObservedSetHelper.FindElementIndexFromHash(&Value) != INDEX_NONE);
				}
			}
			const int32 ExpectedReturnNum = static_cast<int32>(UE_ARRAY_COUNT(WrittenReturn));
			if (TestEqual(Prefix + TEXT("the array return publishes both elements"),
				ObservedArrayHelper.Num(), ExpectedReturnNum))
			{
				for (int32 Index = 0; Index < ExpectedReturnNum; ++Index)
				{
					TestEqual(Prefix + FString::Printf(TEXT("array return element %d"), Index),
						ObservedArrayElement->GetPropertyValue(ObservedArrayHelper.GetRawPtr(Index)),
						WrittenReturn[Index]);
				}
			}
		}
	}

	return true;
}

#endif

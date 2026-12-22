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

namespace RurealK2StructRefOutTest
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

// M4-02 K2 acceptance: compile a real Blueprint graph that exercises reverse
// non-trivial struct slots. AddPoints consumes two by-value test fixture structs
// arguments and returns a struct into a K2 result pin. TranslatePoint mutates a
// caller-owned struct through a mutable ref/out slot, and SumPoint subsequently
// reads that same caller-owned struct. Running the graph with ProcessEvent proves
// that K2 passes the actor's struct storage by reference, publishes the struct
// return to a result node, and keeps executing afterwards. This is distinct from
// K2MapReverseSlot (a mutable map reference) and K2StructWritebackFailure (a
// rejected struct-property write-back). It does not cover Optional Some/None
// slots, pure-out struct parameters, or container returns.
IMPLEMENT_SIMPLE_AUTOMATION_TEST(
	FRsK2StructRefOutReturnAutomationTest,
	"Rureal.Interop.K2StructRefOutReturn",
	EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

bool FRsK2StructRefOutReturnAutomationTest::RunTest(const FString& Parameters)
{
	(void)Parameters;
	if (!TestTrue(TEXT("The K2 struct ref/out/return regression runs on the game thread"), IsInGameThread()))
	{
		return false;
	}

	URsClass* ScriptClass = FixtureScriptClass(*this);
	if (ScriptClass == nullptr)
	{
		return false;
	}
	URsFunction* Translate = Cast<URsFunction>(ScriptClass->FindFunctionByName(TestFixtureFunctionName(ERsTestProbe::TranslatePoint)));
	URsFunction* Add = Cast<URsFunction>(ScriptClass->FindFunctionByName(TestFixtureFunctionName(ERsTestProbe::AddPoints)));
	URsFunction* Sum = Cast<URsFunction>(ScriptClass->FindFunctionByName(TestFixtureFunctionName(ERsTestProbe::SumPoint)));
	UFunction* AddToCounter = ScriptClass->FindFunctionByName(TestFixtureFunctionName(ERsTestProbe::AddToCounter));
	if (!TestNotNull(TEXT("TranslatePoint is generated"), Translate)
		|| !TestNotNull(TEXT("AddPoints is generated"), Add)
		|| !TestNotNull(TEXT("SumPoint is generated"), Sum)
		|| !TestNotNull(TEXT("AddToCounter is generated"), AddToCounter)
		|| !TestTrue(TEXT("All three struct probes are Blueprint-callable instance Rust bindings"),
			Translate->HasAnyFunctionFlags(FUNC_BlueprintCallable)
			&& !Translate->HasAnyFunctionFlags(FUNC_Static)
			&& Translate->RustBinding != nullptr && Translate->RustBinding->Invoke != nullptr
			&& Add->HasAnyFunctionFlags(FUNC_BlueprintCallable)
			&& !Add->HasAnyFunctionFlags(FUNC_Static)
			&& Add->RustBinding != nullptr && Add->RustBinding->Invoke != nullptr
			&& Sum->HasAnyFunctionFlags(FUNC_BlueprintCallable)
			&& !Sum->HasAnyFunctionFlags(FUNC_Static)
			&& Sum->RustBinding != nullptr && Sum->RustBinding->Invoke != nullptr))
	{
		return false;
	}

	const FStructProperty* TranslatePoint = FindFProperty<FStructProperty>(Translate, TEXT("Point"));
	const FStructProperty* TranslateDelta = FindFProperty<FStructProperty>(Translate, TEXT("Delta"));
	const FStructProperty* AddLeft = FindFProperty<FStructProperty>(Add, TEXT("Left"));
	const FStructProperty* AddRight = FindFProperty<FStructProperty>(Add, TEXT("Right"));
	const FStructProperty* AddReturn = CastField<FStructProperty>(Add->GetReturnProperty());
	const FStructProperty* SumPoint = FindFProperty<FStructProperty>(Sum, TEXT("Point"));
	UScriptStruct* PointStruct = nullptr;
	if (TranslatePoint != nullptr)
	{
		PointStruct = TranslatePoint->Struct;
	}
	if (!TestTrue(TEXT("Every slot uses the test fixture struct with the expected reflection direction"),
		PointStruct != nullptr
		&& TranslatePoint->HasAllPropertyFlags(CPF_Parm | CPF_OutParm | CPF_ReferenceParm)
		&& !TranslatePoint->HasAnyPropertyFlags(CPF_ConstParm | CPF_ReturnParm)
		&& AddLeft != nullptr && AddLeft->Struct == PointStruct
		&& AddRight != nullptr && AddRight->Struct == PointStruct
		&& AddReturn != nullptr && AddReturn->Struct == PointStruct
		&& AddLeft->HasAnyPropertyFlags(CPF_Parm)
		&& !AddLeft->HasAnyPropertyFlags(CPF_OutParm | CPF_ReferenceParm)
		&& AddRight->HasAnyPropertyFlags(CPF_Parm)
		&& !AddRight->HasAnyPropertyFlags(CPF_OutParm | CPF_ReferenceParm)
		&& SumPoint != nullptr && SumPoint->Struct == PointStruct
		&& SumPoint->HasAllPropertyFlags(CPF_Parm | CPF_ConstParm)
		&& !SumPoint->HasAnyPropertyFlags(CPF_OutParm | CPF_ReturnParm)))
	{
		return false;
	}

	FFloatProperty* PointX = FindFProperty<FFloatProperty>(PointStruct, TEXT("X"));
	FFloatProperty* PointY = FindFProperty<FFloatProperty>(PointStruct, TEXT("Y"));
	if (!TestNotNull(TEXT("test fixture struct exposes X"), PointX)
		|| !TestNotNull(TEXT("test fixture struct exposes Y"), PointY))
	{
		return false;
	}

	UBlueprint* Blueprint = CreateTransientBlueprint(*this, ScriptClass, TEXT("BP_RurealK2StructRefOutReturn"));
	if (Blueprint == nullptr)
	{
		return false;
	}
	const FName FunctionName(TEXT("RunStructRefOutReturnProbe"));
	const FName CallerPointName(TEXT("CallerPoint"));
	const FName RightPointName(TEXT("RightPoint"));
	const FName DeltaPointName(TEXT("DeltaPoint"));
	const FName ObservedSumName(TEXT("ObservedPointSum"));
	const FName ObservedTotalName(TEXT("ObservedPointTotal"));
	const FName ReachedResultName(TEXT("ReachedResult"));

	FEdGraphPinType PointType;
	PointType.PinCategory = UEdGraphSchema_K2::PC_Struct;
	PointType.PinSubCategoryObject = PointStruct;
	FEdGraphPinType FloatType;
	FloatType.PinCategory = UEdGraphSchema_K2::PC_Real;
	FloatType.PinSubCategory = UEdGraphSchema_K2::PC_Float;
	FEdGraphPinType BoolType;
	BoolType.PinCategory = UEdGraphSchema_K2::PC_Boolean;

	if (!TestTrue(TEXT("The transient Blueprint accepts the caller-owned struct variable"),
			FBlueprintEditorUtils::AddMemberVariable(Blueprint, CallerPointName, PointType))
		|| !TestTrue(TEXT("The transient Blueprint accepts the by-value struct variable"),
			FBlueprintEditorUtils::AddMemberVariable(Blueprint, RightPointName, PointType)))
	{
		return false;
	}
	const bool bHasTranslateDelta = TranslateDelta != nullptr;
	if (bHasTranslateDelta
		&& !TestTrue(TEXT("The transient Blueprint accepts the legacy delta struct variable"),
			FBlueprintEditorUtils::AddMemberVariable(Blueprint, DeltaPointName, PointType)))
	{
		return false;
	}

	UEdGraph* Graph = nullptr;
	UK2Node_FunctionEntry* Entry = AddFunctionGraph(Blueprint, FunctionName, Graph);
	if (!TestNotNull(TEXT("The Blueprint function has a K2 entry node"), Entry))
	{
		return false;
	}

	UK2Node_VariableGet* CallerPointForTranslate = AddSelfVariableGet(Graph, CallerPointName);
	UK2Node_VariableGet* CallerPointForAdd = AddSelfVariableGet(Graph, CallerPointName);
	UK2Node_VariableGet* RightPointGet = AddSelfVariableGet(Graph, RightPointName);
	UK2Node_CallFunction* TranslateCall = AddCall(Graph, Translate);
	UK2Node_CallFunction* AddCallNode = AddCall(Graph, Add);
	UK2Node_VariableGet* CallerPointForSum = AddSelfVariableGet(Graph, CallerPointName);
	UK2Node_CallFunction* SumCall = AddCall(Graph, Sum);
	UK2Node_CallFunction* FollowUp = AddCall(Graph, AddToCounter);
	FGraphNodeCreator<UK2Node_FunctionResult> ResultCreator(*Graph);
	UK2Node_FunctionResult* Result = ResultCreator.CreateNode();
	ResultCreator.Finalize();
	UEdGraphPin* ObservedSum = Result->CreateUserDefinedPin(ObservedSumName, PointType, EGPD_Input);
	UEdGraphPin* ObservedTotal = Result->CreateUserDefinedPin(ObservedTotalName, FloatType, EGPD_Input);
	UEdGraphPin* ReachedResult = Result->CreateUserDefinedPin(ReachedResultName, BoolType, EGPD_Input);

	// TranslatePoint currently reflects only Point. The smoke fixture historically
	// mentioned a Delta input, so tolerate that stale shape by supplying zero and
	// leaving the expected Source-translation assertion tied to the current source.
	UEdGraphPin* DeltaInput = TranslateCall->FindPin(TEXT("Delta"), EGPD_Input);
	UK2Node_VariableGet* DeltaPointGet = bHasTranslateDelta && DeltaInput != nullptr
		? AddSelfVariableGet(Graph, DeltaPointName)
		: nullptr;

	UEdGraphPin* TranslatePointInput = TranslateCall->FindPin(TEXT("Point"), EGPD_Input);
	UEdGraphPin* AddLeftInput = AddCallNode->FindPin(TEXT("Left"), EGPD_Input);
	UEdGraphPin* AddRightInput = AddCallNode->FindPin(TEXT("Right"), EGPD_Input);
	UEdGraphPin* SumPointInput = SumCall->FindPin(TEXT("Point"), EGPD_Input);
	UEdGraphPin* AddReturnValue = AddCallNode->FindPin(UEdGraphSchema_K2::PN_ReturnValue, EGPD_Output);
	UEdGraphPin* SumReturnValue = SumCall->FindPin(UEdGraphSchema_K2::PN_ReturnValue, EGPD_Output);
	UEdGraphPin* Amount = FollowUp->FindPin(TEXT("Amount"), EGPD_Input);
	if (!TestNotNull(TEXT("The caller struct variable read is created"), CallerPointForTranslate)
		|| !TestNotNull(TEXT("The caller struct variable read for AddPoints is created"), CallerPointForAdd)
		|| !TestNotNull(TEXT("The right struct variable read is created"), RightPointGet)
		|| !TestTrue(TEXT("TranslatePoint exposes an input-only reference struct pin"),
			TranslatePointInput != nullptr && TranslatePointInput->PinType.bIsReference
			&& TranslateCall->FindPin(TEXT("Point"), EGPD_Output) == nullptr)
		|| !TestNotNull(TEXT("AddPoints exposes the by-value Left struct pin"), AddLeftInput)
		|| !TestNotNull(TEXT("AddPoints exposes the by-value Right struct pin"), AddRightInput)
		|| !TestNotNull(TEXT("SumPoint exposes the const struct pin"), SumPointInput)
		|| !TestNotNull(TEXT("AddPoints exposes its struct return"), AddReturnValue)
		|| !TestNotNull(TEXT("SumPoint exposes its float return"), SumReturnValue)
		|| !TestNotNull(TEXT("The result exposes the observed struct sum"), ObservedSum)
		|| !TestNotNull(TEXT("The result exposes the observed float total"), ObservedTotal)
		|| !TestNotNull(TEXT("The result exposes a completion marker"), ReachedResult)
		|| !TestNotNull(TEXT("The follow-up call exposes Amount"), Amount)
		|| (DeltaInput != nullptr && !TestNotNull(TEXT("The legacy delta read is created"), DeltaPointGet)))
	{
		return false;
	}
	const UEdGraphSchema_K2& Schema = *GetDefault<UEdGraphSchema_K2>();
	Schema.TrySetDefaultValue(*ReachedResult, TEXT("true"));
	Schema.TrySetDefaultValue(*Amount, TEXT("7"));

	if (!TestTrue(TEXT("The caller struct variable feeds the mutable ref/out slot"),
			LinkPins(Graph, CallerPointForTranslate->GetValuePin(), TranslatePointInput))
		|| !TestTrue(TEXT("The mutated caller struct feeds the first by-value input"),
			LinkPins(Graph, CallerPointForAdd->GetValuePin(), AddLeftInput))
		|| !TestTrue(TEXT("The right struct variable feeds the by-value input"),
			LinkPins(Graph, RightPointGet->GetValuePin(), AddRightInput))
		|| !TestTrue(TEXT("The mutated caller struct feeds the const struct input"),
			LinkPins(Graph, CallerPointForSum->GetValuePin(), SumPointInput))
		|| !TestTrue(TEXT("The struct return feeds the Blueprint result"),
			LinkPins(Graph, AddReturnValue, ObservedSum))
		|| !TestTrue(TEXT("The float return feeds the Blueprint result"),
			LinkPins(Graph, SumReturnValue, ObservedTotal))
		|| (DeltaInput != nullptr && !TestTrue(TEXT("The legacy delta variable feeds its input"),
			LinkPins(Graph, DeltaPointGet->GetValuePin(), DeltaInput)))
		|| !TestTrue(TEXT("The entry executes the mutable struct call"),
			LinkPins(Graph, Entry->FindPin(UEdGraphSchema_K2::PN_Then), TranslateCall->GetExecPin()))
		|| !TestTrue(TEXT("The mutable struct call continues to AddPoints"),
			LinkPins(Graph, TranslateCall->GetThenPin(), AddCallNode->GetExecPin()))
		|| !TestTrue(TEXT("AddPoints continues to the const struct read"),
			LinkPins(Graph, AddCallNode->GetThenPin(), SumCall->GetExecPin()))
		|| !TestTrue(TEXT("The const struct read continues to the counter call"),
			LinkPins(Graph, SumCall->GetThenPin(), FollowUp->GetExecPin()))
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

	FStructProperty* CallerPointProperty = FindFProperty<FStructProperty>(GeneratedClass, CallerPointName);
	FStructProperty* RightPointProperty = FindFProperty<FStructProperty>(GeneratedClass, RightPointName);
	FStructProperty* ObservedSumProperty = FindFProperty<FStructProperty>(Call, ObservedSumName);
	FFloatProperty* ObservedTotalProperty = FindFProperty<FFloatProperty>(Call, ObservedTotalName);
	FBoolProperty* ReachedResultProperty = FindFProperty<FBoolProperty>(Call, ReachedResultName);
	if (!TestTrue(TEXT("The Blueprint exposes the caller-owned struct variable"),
			CallerPointProperty != nullptr && CallerPointProperty->Struct == PointStruct)
		|| !TestTrue(TEXT("The Blueprint exposes the by-value struct variable"),
			RightPointProperty != nullptr && RightPointProperty->Struct == PointStruct)
		|| !TestTrue(TEXT("The Blueprint publishes the struct return"),
			ObservedSumProperty != nullptr && ObservedSumProperty->Struct == PointStruct
			&& ObservedSumProperty->HasAllPropertyFlags(CPF_Parm | CPF_OutParm))
		|| !TestTrue(TEXT("The Blueprint publishes the float return"),
			ObservedTotalProperty != nullptr
			&& ObservedTotalProperty->HasAllPropertyFlags(CPF_Parm | CPF_OutParm))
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

	const auto SeedPoint = [&](FStructProperty* Property, float X, float Y) -> bool
	{
		if (Property == nullptr || Property->Struct != PointStruct)
		{
			return false;
		}
		uint8* Data = Property->ContainerPtrToValuePtr<uint8>(Actor);
		PointX->SetPropertyValue_InContainer(Data, X);
		PointY->SetPropertyValue_InContainer(Data, Y);
		return true;
	};
	if (!TestTrue(TEXT("The caller struct is seeded"), SeedPoint(CallerPointProperty, 1.0f, 2.0f))
		|| !TestTrue(TEXT("The by-value struct is seeded"), SeedPoint(RightPointProperty, 5.0f, 6.0f)))
	{
		return false;
	}
	if (DeltaPointGet != nullptr)
	{
		FStructProperty* DeltaPointProperty = FindFProperty<FStructProperty>(GeneratedClass, DeltaPointName);
		if (!TestTrue(TEXT("The legacy delta struct is seeded to zero"),
			SeedPoint(DeltaPointProperty, 0.0f, 0.0f)))
		{
			return false;
		}
	}

	constexpr int32 InitialCounter = 10;
	constexpr float ExpectedMutatedX = 2.0f;
	constexpr float ExpectedMutatedY = 1.0f;
	constexpr float ExpectedSumX = 7.0f;
	constexpr float ExpectedSumY = 7.0f;
	constexpr float ExpectedTotal = 3.0f;

	FRsRustFunctionBinding& TranslateBinding = *Translate->RustBinding;
	FRsRustFunctionBinding& AddBinding = *Add->RustBinding;
	FRsRustFunctionBinding& SumBinding = *Sum->RustBinding;
	TGuardValue<int32> RestoreTranslateCount(TranslateBinding.InvokeCount, TranslateBinding.InvokeCount);
	TGuardValue<int32> RestoreAddCount(AddBinding.InvokeCount, AddBinding.InvokeCount);
	TGuardValue<int32> RestoreSumCount(SumBinding.InvokeCount, SumBinding.InvokeCount);

	WriteCounter(GeneratedClass, Actor, InitialCounter);
	const int32 TranslateCallsBefore = TranslateBinding.InvokeCount;
	const int32 AddCallsBefore = AddBinding.InvokeCount;
	const int32 SumCallsBefore = SumBinding.InvokeCount;

	FStructOnScope Frame(Call);
	Actor->ProcessEvent(Call, Frame.GetStructMemory());
	uint8* Data = Frame.GetStructMemory();

	TestEqual(TEXT("TranslatePoint invoked once"), TranslateBinding.InvokeCount - TranslateCallsBefore, 1);
	TestEqual(TEXT("AddPoints invoked once"), AddBinding.InvokeCount - AddCallsBefore, 1);
	TestEqual(TEXT("SumPoint invoked once"), SumBinding.InvokeCount - SumCallsBefore, 1);
	TestEqual(TEXT("K2 executes the follow-up counter change"), ReadCounter(GeneratedClass, Actor), InitialCounter + 7);
	TestTrue(TEXT("K2 executes the result node"), ReachedResultProperty->GetPropertyValue_InContainer(Data));

	uint8* CallerPointData = CallerPointProperty->ContainerPtrToValuePtr<uint8>(Actor);
	TestEqual(TEXT("TranslatePoint writes back the caller struct X"),
		PointX->GetPropertyValue(PointX->ContainerPtrToValuePtr<uint8>(CallerPointData)), ExpectedMutatedX);
	TestEqual(TEXT("TranslatePoint writes back the caller struct Y"),
		PointY->GetPropertyValue(PointY->ContainerPtrToValuePtr<uint8>(CallerPointData)), ExpectedMutatedY);

	uint8* ObservedSumData = ObservedSumProperty->ContainerPtrToValuePtr<uint8>(Data);
	// AddPoints runs after TranslatePoint and consumes the mutated caller struct, so
	// (7,7) proves the by-value struct input read the write-back rather than the seed.
	TestEqual(TEXT("AddPoints publishes the struct return X"),
		PointX->GetPropertyValue(PointX->ContainerPtrToValuePtr<uint8>(ObservedSumData)), ExpectedSumX);
	TestEqual(TEXT("AddPoints publishes the struct return Y"),
		PointY->GetPropertyValue(PointY->ContainerPtrToValuePtr<uint8>(ObservedSumData)), ExpectedSumY);
	TestEqual(TEXT("SumPoint reads the caller-owned struct through its const input"),
		ObservedTotalProperty->GetPropertyValue_InContainer(Data), ExpectedTotal);
	return true;
}

} // namespace RurealK2StructRefOutTest
#endif

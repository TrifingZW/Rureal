#include "Misc/AutomationTest.h"
#include "RsTestFixture.h"

#include "EdGraph/EdGraph.h"
#include "EdGraph/EdGraphPin.h"
#include "EdGraph/EdGraphSchema.h"
#include "EdGraphSchema_K2.h"
#include "Editor.h"
#include "Engine/Blueprint.h"
#include "Engine/BlueprintGeneratedClass.h"
#include "Engine/World.h"
#include "GameFramework/Actor.h"
#include "Components/StaticMeshComponent.h"
#include "Interop/RsInterop.h"
#include "K2Node_CallFunction.h"
#include "K2Node_CustomEvent.h"
#include "K2Node_FunctionEntry.h"
#include "K2Node_FunctionResult.h"
#include "K2Node_VariableGet.h"
#include "Kismet2/BlueprintEditorUtils.h"
#include "Kismet2/CompilerResultsLog.h"
#include "Kismet2/KismetEditorUtilities.h"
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
	/** 返回脚本夹具类；未注册时让调用方失败。 */
	URsClass* FixtureScriptClass(FAutomationTestBase& Test)
	{
		URsClass* ScriptClass = FRurealModule::Get().GetRuntimeHost().FindScriptClass(
			FName(TestFixtureActorName()));
		Test.TestNotNull(TEXT("test fixture actor is registered"), ScriptClass);
		return ScriptClass;
	}

	/** 在瞬态包中创建蓝图，名称带随机后缀避免多次运行冲突。 */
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

	/** 创建一个新的 K2 函数图并返回蓝图函数入口节点。 */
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

	/** 添加无参数的自定义事件入口。 */
	UK2Node_CustomEvent* AddCustomEvent(UEdGraph* Graph, const TCHAR* Name)
	{
		FGraphNodeCreator<UK2Node_CustomEvent> Creator(*Graph);
		UK2Node_CustomEvent* Node = Creator.CreateNode();
		Node->CustomFunctionName = FName(Name);
		Node->bOverrideFunction = false;
		Node->bInternalEvent = false;
		Creator.Finalize();
		return Node;
	}

	/** 添加对指定 UFUNCTION 的调用节点。 */
	UK2Node_CallFunction* AddCall(UEdGraph* Graph, UFunction* Function)
	{
		FGraphNodeCreator<UK2Node_CallFunction> Creator(*Graph);
		UK2Node_CallFunction* Node = Creator.CreateNode();
		Node->SetFromFunction(Function);
		Creator.Finalize();
		return Node;
	}

	/** 添加读取当前蓝图类属性的节点。 */
	UK2Node_VariableGet* AddSelfVariableGet(UEdGraph* Graph, const FName& PropertyName)
	{
		FGraphNodeCreator<UK2Node_VariableGet> Creator(*Graph);
		UK2Node_VariableGet* Node = Creator.CreateNode();
		Node->VariableReference.SetSelfMember(PropertyName);
		Creator.Finalize();
		return Node;
	}

	bool LinkPins(UEdGraph* Graph, UEdGraphPin* Output, UEdGraphPin* Input)
	{
		const UEdGraphSchema* Schema = Graph->GetSchema();
		return Output != nullptr && Input != nullptr && Schema != nullptr
			&& Schema->TryCreateConnection(Output, Input);
	}

	/** 编译并返回生成类；失败时报告编译器消息。 */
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

	/** 在编辑器世界生成蓝图实例。 */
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

	uint32 ReadCounter32(UClass* Class, UObject* Object)
	{
		FUInt32Property* Counter = FindFProperty<FUInt32Property>(Class, TEXT("counter32"));
		return Counter != nullptr && Object != nullptr
			? Counter->GetPropertyValue_InContainer(Object)
			: 0;
	}

	void WriteCounter32(UClass* Class, UObject* Object, uint32 Value)
	{
		if (FUInt32Property* Counter = FindFProperty<FUInt32Property>(Class, TEXT("counter32")))
		{
			Counter->SetPropertyValue_InContainer(Object, Value);
		}
	}

	void WriteCounter(UClass* Class, UObject* Object, int32 Value)
	{
		if (FIntProperty* Counter = FindFProperty<FIntProperty>(Class, TEXT("counter")))
		{
			Counter->SetPropertyValue_InContainer(Object, Value);
		}
	}

	/** 记录 const-ref 反向参数进入和离开 Rust 跳板时的暂存值。 */
	struct FConstRefReverseProbe
	{
		int32 Offset = INDEX_NONE;
		Rureal::Interop::FScriptInvokeFn Original = nullptr;
		int32 StagingOnEnter = INDEX_NONE;
		int32 StagingOnReturn = INDEX_NONE;
		int32 Calls = 0;
	};

	FConstRefReverseProbe* ActiveConstRefReverseProbe = nullptr;

	int32 ObserveConstRefReverse(uint64 ObjectId, const Rureal::Interop::FRsScriptCallContext* Context)
	{
		FConstRefReverseProbe* Probe = ActiveConstRefReverseProbe;
		if (Probe == nullptr || Context == nullptr || Context->Params == nullptr
			|| Probe->Offset == INDEX_NONE)
		{
			return -1;
		}

		FMemory::Memcpy(&Probe->StagingOnEnter, Context->Params + Probe->Offset, sizeof(int32));
		++Probe->Calls;
		const int32 Result = Probe->Original != nullptr ? Probe->Original(ObjectId, Context) : 0;
		FMemory::Memcpy(&Probe->StagingOnReturn, Context->Params + Probe->Offset, sizeof(int32));
		return Result;
	}
}

IMPLEMENT_SIMPLE_AUTOMATION_TEST(
	FRsK2GraphAutomationTest,
	"Rureal.K2Graph",
	EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

bool FRsK2GraphAutomationTest::RunTest(const FString& Parameters)
{
	(void)Parameters;
	URsClass* ScriptClass = FixtureScriptClass(*this);
	UFunction* Ping = ScriptClass != nullptr ? ScriptClass->FindFunctionByName(TestFixtureFunctionName(ERsTestProbe::Ping)) : nullptr;
	UFunction* AddToCounter = ScriptClass != nullptr
		? ScriptClass->FindFunctionByName(TestFixtureFunctionName(ERsTestProbe::AddToCounter))
		: nullptr;
	UFunction* StaticProbe = ScriptClass != nullptr
		? ScriptClass->FindFunctionByName(TestFixtureFunctionName(ERsTestProbe::StaticMetadataProbe))
		: nullptr;
	UFunction* BumpI32 = ScriptClass != nullptr
		? ScriptClass->FindFunctionByName(TestFixtureFunctionName(ERsTestProbe::BumpI32))
		: nullptr;
	UFunction* DoubleValue = ScriptClass != nullptr
		? ScriptClass->FindFunctionByName(TestFixtureFunctionName(ERsTestProbe::DoubleValue))
		: nullptr;
	UFunction* WriteOutI32 = ScriptClass != nullptr
		? ScriptClass->FindFunctionByName(TestFixtureFunctionName(ERsTestProbe::WriteOutI32))
		: nullptr;
	UFunction* IsOutMarker = ScriptClass != nullptr
		? ScriptClass->FindFunctionByName(TestFixtureFunctionName(ERsTestProbe::IsOutMarkerI32))
		: nullptr;
	if (!TestNotNull(TEXT("Ping is generated"), Ping)
		|| !TestNotNull(TEXT("AddToCounter is generated"), AddToCounter)
		|| !TestNotNull(TEXT("StaticMetadataProbe is generated"), StaticProbe)
		|| !TestNotNull(TEXT("BumpI32 is generated"), BumpI32)
		|| !TestNotNull(TEXT("DoubleValue is generated"), DoubleValue)
		|| !TestNotNull(TEXT("WriteOutI32 is generated"), WriteOutI32)
		|| !TestNotNull(TEXT("IsOutMarkerI32 is generated"), IsOutMarker))
	{
		return false;
	}

	UBlueprint* Blueprint = CreateTransientBlueprint(*this, ScriptClass, TEXT("BP_RurealK2"));
	if (Blueprint == nullptr)
	{
		return false;
	}

	// 实例链：入口 → Ping(返回 1) → AddToCounter(Amount=Ping 返回值) → AddToCounter(Amount=1)。
	// 覆盖实例调用、独立返回槽、按值参数和后续节点。
	UEdGraph* InstanceGraph = nullptr;
	UK2Node_FunctionEntry* InstanceEntryNode = AddFunctionGraph(
		Blueprint, FName(TEXT("RurealK2Instance")), InstanceGraph);
	if (!TestNotNull(TEXT("instance function entry is created"), InstanceEntryNode)
		|| !TestNotNull(TEXT("instance function graph is created"), InstanceGraph))
	{
		return false;
	}

	UK2Node_CallFunction* PingCall = AddCall(InstanceGraph, Ping);
	UK2Node_CallFunction* AddCallNode = AddCall(InstanceGraph, AddToCounter);
	UK2Node_CallFunction* AddAgainNode = AddCall(InstanceGraph, AddToCounter);
	UEdGraphPin* PingReturn = PingCall->FindPin(TEXT("ReturnValue"), EGPD_Output);
	UEdGraphPin* FirstAmount = AddCallNode->FindPin(TEXT("Amount"), EGPD_Input);
	UEdGraphPin* SecondAmount = AddAgainNode->FindPin(TEXT("Amount"), EGPD_Input);
	if (SecondAmount != nullptr)
	{
		SecondAmount->DefaultValue = TEXT("1");
	}
	TestTrue(TEXT("entry links to Ping"), LinkPins(InstanceGraph, InstanceEntryNode->FindPin(UEdGraphSchema_K2::PN_Then), PingCall->GetExecPin()));
	TestTrue(TEXT("Ping links to first counter call"), LinkPins(InstanceGraph, PingCall->GetThenPin(), AddCallNode->GetExecPin()));
	TestTrue(TEXT("first counter call links to second"), LinkPins(InstanceGraph, AddCallNode->GetThenPin(), AddAgainNode->GetExecPin()));
	TestTrue(TEXT("Ping return feeds the first counter call"), LinkPins(InstanceGraph, PingReturn, FirstAmount));

	// 静态链：入口 → StaticMetadataProbe(35) → AddToCounter(Amount=返回值 42)。
	UEdGraph* StaticGraph = nullptr;
	UK2Node_FunctionEntry* StaticEntryNode = AddFunctionGraph(
		Blueprint, FName(TEXT("RurealK2Static")), StaticGraph);
	if (!TestNotNull(TEXT("static function entry is created"), StaticEntryNode)
		|| !TestNotNull(TEXT("static function graph is created"), StaticGraph))
	{
		return false;
	}

	UK2Node_CallFunction* StaticCall = AddCall(StaticGraph, StaticProbe);
	UK2Node_CallFunction* StaticAdd = AddCall(StaticGraph, AddToCounter);
	UEdGraphPin* StaticValue = StaticCall->FindPin(TEXT("Value"), EGPD_Input);
	if (StaticValue != nullptr)
	{
		StaticValue->DefaultValue = TEXT("35");
	}
	UEdGraphPin* StaticReturn = StaticCall->FindPin(TEXT("ReturnValue"), EGPD_Output);
	UEdGraphPin* StaticAmount = StaticAdd->FindPin(TEXT("Amount"), EGPD_Input);
	TestTrue(TEXT("static entry links to probe"), LinkPins(StaticGraph, StaticEntryNode->FindPin(UEdGraphSchema_K2::PN_Then), StaticCall->GetExecPin()));
	TestTrue(TEXT("static probe links to counter"), LinkPins(StaticGraph, StaticCall->GetThenPin(), StaticAdd->GetExecPin()));
	TestTrue(TEXT("static probe return feeds the counter"), LinkPins(StaticGraph, StaticReturn, StaticAmount));

	// 字面量链：入口 → AddToCounter(1) → AddToCounter(1)，不使用返回槽。
	UEdGraph* LiteralGraph = nullptr;
	UK2Node_FunctionEntry* LiteralEntryNode = AddFunctionGraph(
		Blueprint, FName(TEXT("RurealK2Literal")), LiteralGraph);
	if (!TestNotNull(TEXT("literal function entry is created"), LiteralEntryNode)
		|| !TestNotNull(TEXT("literal function graph is created"), LiteralGraph))
	{
		return false;
	}
	UK2Node_CallFunction* LiteralAddFirst = AddCall(LiteralGraph, AddToCounter);
	UK2Node_CallFunction* LiteralAddSecond = AddCall(LiteralGraph, AddToCounter);
	if (UEdGraphPin* Pin = LiteralAddFirst->FindPin(TEXT("Amount"), EGPD_Input))
	{
		Pin->DefaultValue = TEXT("1");
	}
	if (UEdGraphPin* Pin = LiteralAddSecond->FindPin(TEXT("Amount"), EGPD_Input))
	{
		Pin->DefaultValue = TEXT("1");
	}
	TestTrue(TEXT("literal entry links to first counter call"), LinkPins(LiteralGraph, LiteralEntryNode->FindPin(UEdGraphSchema_K2::PN_Then), LiteralAddFirst->GetExecPin()));
	TestTrue(TEXT("literal first call links to second"), LinkPins(LiteralGraph, LiteralAddFirst->GetThenPin(), LiteralAddSecond->GetExecPin()));

	UEdGraph* EventGraph = Blueprint->UbergraphPages.Num() > 0 ? Blueprint->UbergraphPages[0] : nullptr;
	if (!TestNotNull(TEXT("Blueprint has an ubergraph"), EventGraph))
	{
		return false;
	}
	UK2Node_CustomEvent* EventEntryNode = AddCustomEvent(EventGraph, TEXT("RurealK2Event"));
	UK2Node_CallFunction* EventAddFirst = AddCall(EventGraph, AddToCounter);
	UK2Node_CallFunction* EventAddSecond = AddCall(EventGraph, AddToCounter);
	if (UEdGraphPin* Pin = EventAddFirst->FindPin(TEXT("Amount"), EGPD_Input))
	{
		Pin->DefaultValue = TEXT("1");
	}
	if (UEdGraphPin* Pin = EventAddSecond->FindPin(TEXT("Amount"), EGPD_Input))
	{
		Pin->DefaultValue = TEXT("1");
	}
	TestTrue(TEXT("event links to first counter call"), LinkPins(EventGraph, EventEntryNode->FindPin(UEdGraphSchema_K2::PN_Then), EventAddFirst->GetExecPin()));
	TestTrue(TEXT("event first call links to second"), LinkPins(EventGraph, EventAddFirst->GetThenPin(), EventAddSecond->GetExecPin()));

	// 方向链：ref、const ref、纯 out 与下一节点。
	UEdGraph* DirectionGraph = nullptr;
	UK2Node_FunctionEntry* DirectionEntryNode = AddFunctionGraph(
		Blueprint, FName(TEXT("RurealK2Directions")), DirectionGraph);
	if (!TestNotNull(TEXT("direction function entry is created"), DirectionEntryNode)
		|| !TestNotNull(TEXT("direction function graph is created"), DirectionGraph))
	{
		return false;
	}
	UK2Node_CallFunction* DoubleCall = AddCall(DirectionGraph, DoubleValue);
	UK2Node_CallFunction* AddConstCall = AddCall(DirectionGraph, AddToCounter);
	UK2Node_CallFunction* OutCall = AddCall(DirectionGraph, WriteOutI32);
	UK2Node_CallFunction* MarkerCall = AddCall(DirectionGraph, IsOutMarker);
	UK2Node_CallFunction* AddMarkerCall = AddCall(DirectionGraph, AddToCounter);
	if (UEdGraphPin* Pin = DoubleCall->FindPin(TEXT("Value"), EGPD_Input))
	{
		Pin->DefaultValue = TEXT("21");
	}
	if (UEdGraphPin* Pin = AddConstCall->FindPin(TEXT("Amount"), EGPD_Input))
	{
		Pin->DefaultValue = TEXT("42");
	}
	if (UEdGraphPin* Pin = AddMarkerCall->FindPin(TEXT("Amount"), EGPD_Input))
	{
		Pin->DefaultValue = TEXT("1");
	}

	UEdGraphPin* DoubleReturn = DoubleCall->FindPin(TEXT("ReturnValue"), EGPD_Output);
	UEdGraphPin* AddConstAmount = AddConstCall->FindPin(TEXT("Amount"), EGPD_Input);
	UEdGraphPin* OutValue = OutCall->FindPin(TEXT("Value"), EGPD_Output);
	UEdGraphPin* MarkerValue = MarkerCall->FindPin(TEXT("Value"), EGPD_Input);
	UEdGraphPin* MarkerReturn = MarkerCall->FindPin(TEXT("ReturnValue"), EGPD_Output);
	UEdGraphPin* AddMarkerAmount = AddMarkerCall->FindPin(TEXT("Amount"), EGPD_Input);
	TestTrue(TEXT("entry links to double"), LinkPins(DirectionGraph, DirectionEntryNode->FindPin(UEdGraphSchema_K2::PN_Then), DoubleCall->GetExecPin()));
	TestTrue(TEXT("const-ref return feeds int counter"), LinkPins(DirectionGraph, DoubleReturn, AddConstAmount));
	TestTrue(TEXT("double links to add const"), LinkPins(DirectionGraph, DoubleCall->GetThenPin(), AddConstCall->GetExecPin()));
	TestTrue(TEXT("add const links to pure out"), LinkPins(DirectionGraph, AddConstCall->GetThenPin(), OutCall->GetExecPin()));
	TestTrue(TEXT("pure out links to marker"), LinkPins(DirectionGraph, OutCall->GetThenPin(), MarkerCall->GetExecPin()));
	TestTrue(TEXT("pure out feeds the marker"), LinkPins(DirectionGraph, OutValue, MarkerValue));
	TestTrue(TEXT("marker return feeds int counter"), LinkPins(DirectionGraph, MarkerReturn, AddMarkerAmount));
	TestTrue(TEXT("marker links to final counter"), LinkPins(DirectionGraph, MarkerCall->GetThenPin(), AddMarkerCall->GetExecPin()));

	FBlueprintEditorUtils::MarkBlueprintAsStructurallyModified(Blueprint);
	UClass* GeneratedClass = CompileBlueprint(*this, Blueprint);
	if (GeneratedClass == nullptr)
	{
		return false;
	}

	UFunction* InstanceEntry = GeneratedClass->FindFunctionByName(TestFixtureFunctionName(ERsTestProbe::RurealK2Instance));
	UFunction* StaticEntry = GeneratedClass->FindFunctionByName(TestFixtureFunctionName(ERsTestProbe::RurealK2Static));
	UFunction* LiteralEntry = GeneratedClass->FindFunctionByName(TestFixtureFunctionName(ERsTestProbe::RurealK2Literal));
	UFunction* EventEntry = GeneratedClass->FindFunctionByName(TestFixtureFunctionName(ERsTestProbe::RurealK2Event));
	UFunction* DirectionEntry = GeneratedClass->FindFunctionByName(TestFixtureFunctionName(ERsTestProbe::RurealK2Directions));
	if (!TestNotNull(TEXT("instance K2 function is compiled"), InstanceEntry)
		|| !TestNotNull(TEXT("static K2 function is compiled"), StaticEntry)
		|| !TestNotNull(TEXT("literal K2 function is compiled"), LiteralEntry)
		|| !TestNotNull(TEXT("custom event is compiled"), EventEntry)
		|| !TestNotNull(TEXT("direction K2 function is compiled"), DirectionEntry))
	{
		return false;
	}
	TestTrue(
		TEXT("K2 function carries compiled Blueprint bytecode"),
		InstanceEntry->Script.Num() > 0);

	if (FIntProperty* ChildCounter = FindFProperty<FIntProperty>(GeneratedClass, TEXT("counter")))
	{
		ChildCounter->SetPropertyValue_InContainer(GeneratedClass->GetDefaultObject(), 77);
	}



	AActor* Actor = SpawnActor(*this, GeneratedClass);
	if (Actor == nullptr)
	{
		return false;
	}

	TestNotNull(
		TEXT("Blueprint subclass inherits the script class's default component"),
		Actor->FindComponentByClass(UStaticMeshComponent::StaticClass()));
	TestEqual(
		TEXT("spawned instance inherits the Blueprint subclass's modified default"),
		ReadCounter(GeneratedClass, Actor),
		77);

	// 编辑器世界默认阻止 Actor 脚本执行；这里显式放行以验证真实 K2 路径。
	TGuardValue<bool> AllowScriptExecution(GAllowActorScriptExecutionInEditor, true);

	WriteCounter(GeneratedClass, Actor, 0);
	Actor->ProcessEvent(LiteralEntry, nullptr);
	TestEqual(
		TEXT("literal K2 graph executes two call nodes"),
		ReadCounter(GeneratedClass, Actor),
		2);

	WriteCounter(GeneratedClass, Actor, 0);
	Actor->ProcessEvent(InstanceEntry, nullptr);
	TestEqual(
		TEXT("instance K2 graph forwards Ping's return into two call nodes"),
		ReadCounter(GeneratedClass, Actor),
		2);

	WriteCounter(GeneratedClass, Actor, 0);
	Actor->ProcessEvent(EventEntry, nullptr);
	TestEqual(
		TEXT("custom event K2 graph executes two call nodes"),
		ReadCounter(GeneratedClass, Actor),
		2);

	WriteCounter(GeneratedClass, Actor, 0);
	Actor->ProcessEvent(StaticEntry, nullptr);
	TestEqual(
		TEXT("static K2 call returns 42 and reaches the following call node"),
		ReadCounter(GeneratedClass, Actor),
		42);

	WriteCounter(GeneratedClass, Actor, 0);
	WriteCounter32(GeneratedClass, Actor, 0);
	Actor->ProcessEvent(DirectionEntry, nullptr);
	TestEqual(
		TEXT("K2 const ref and pure out results reach the following nodes"),
		ReadCounter(GeneratedClass, Actor),
		43);
	TestEqual(
		TEXT("direction chain does not touch unrelated properties"),
		ReadCounter32(GeneratedClass, Actor),
		uint32(0));

	Actor->Destroy();
	return true;
}

IMPLEMENT_SIMPLE_AUTOMATION_TEST(
	FRsK2ReferenceDirectionAutomationTest,
	"Rureal.K2ReferenceDirection",
	EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

bool FRsK2ReferenceDirectionAutomationTest::RunTest(const FString& Parameters)
{
	(void)Parameters;
	URsClass* ScriptClass = FixtureScriptClass(*this);
	URsFunction* BumpI32 = ScriptClass != nullptr
		? Cast<URsFunction>(ScriptClass->FindFunctionByName(TestFixtureFunctionName(ERsTestProbe::BumpI32)))
		: nullptr;
	FIntProperty* BumpValue = BumpI32 != nullptr ? FindFProperty<FIntProperty>(BumpI32, TEXT("Value")) : nullptr;
	if (!TestNotNull(TEXT("BumpI32 is generated"), BumpI32)
		|| !TestTrue(TEXT("BumpI32 has a Rust invoke binding"),
			BumpI32->RustBinding != nullptr && BumpI32->RustBinding->Invoke != nullptr)
		|| !TestTrue(TEXT("BumpI32 exposes a mutable out reference"),
			BumpValue != nullptr
			&& BumpValue->HasAllPropertyFlags(CPF_Parm | CPF_OutParm | CPF_ReferenceParm)
			&& !BumpValue->HasAnyPropertyFlags(CPF_ConstParm)))
	{
		return false;
	}

	UBlueprint* Blueprint = CreateTransientBlueprint(*this, ScriptClass, TEXT("BP_RurealK2ReferenceDirection"));
	if (Blueprint == nullptr)
	{
		return false;
	}

	UEdGraph* Graph = nullptr;
	UK2Node_FunctionEntry* Entry = AddFunctionGraph(
		Blueprint, FName(TEXT("RurealK2ReferenceDirection")), Graph);
	if (!TestNotNull(TEXT("reference direction function entry is created"), Entry)
		|| !TestNotNull(TEXT("reference direction function graph is created"), Graph))
	{
		return false;
	}

	UK2Node_VariableGet* CounterGet = AddSelfVariableGet(Graph, TEXT("counter"));
	UK2Node_CallFunction* BumpCall = AddCall(Graph, BumpI32);
	UEdGraphPin* BumpInput = BumpCall->FindPin(TEXT("Value"), EGPD_Input);
	if (!TestNotNull(TEXT("counter variable read is created"), CounterGet)
		|| !TestTrue(TEXT("BumpI32 exposes an input-only reference pin"),
			BumpInput != nullptr && BumpInput->PinType.bIsReference
			&& BumpCall->FindPin(TEXT("Value"), EGPD_Output) == nullptr)
		|| !TestTrue(TEXT("the counter variable feeds the inout pin"),
			LinkPins(Graph, CounterGet->GetValuePin(), BumpInput))
		|| !TestTrue(TEXT("the entry executes BumpI32"),
			LinkPins(Graph, Entry->FindPin(UEdGraphSchema_K2::PN_Then), BumpCall->GetExecPin())))
	{
		return false;
	}

	UClass* GeneratedClass = CompileBlueprint(*this, Blueprint);
	if (GeneratedClass == nullptr)
	{
		return false;
	}
	UFunction* Call = GeneratedClass->FindFunctionByName(TestFixtureFunctionName(ERsTestProbe::RurealK2ReferenceDirection));
	if (!TestTrue(TEXT("the reference direction K2 function has compiled bytecode"),
		Call != nullptr && Call->Script.Num() > 0))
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

	constexpr int32 SeededCounter = 41;
	// The shared direction supplies copy-in and write-back: a mutable reference without
	// the caller value would bump 0 to 1, and a missing write-back would leave 41.
	WriteCounter(GeneratedClass, Actor, SeededCounter);
	Actor->ProcessEvent(Call, nullptr);
	TestEqual(
		TEXT("K2 copies the caller value into an inout slot and publishes the update"),
		ReadCounter(GeneratedClass, Actor),
		SeededCounter + 1);
	return true;
}

IMPLEMENT_SIMPLE_AUTOMATION_TEST(
	FRsK2ConstRefReverseAutomationTest,
	"Rureal.K2ConstRefReverse",
	EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

bool FRsK2ConstRefReverseAutomationTest::RunTest(const FString& Parameters)
{
	(void)Parameters;
	URsClass* ScriptClass = FixtureScriptClass(*this);
	URsFunction* BumpI32 = ScriptClass != nullptr
		? Cast<URsFunction>(ScriptClass->FindFunctionByName(TestFixtureFunctionName(ERsTestProbe::BumpI32)))
		: nullptr;
	UFunction* AddToCounter = ScriptClass != nullptr
		? ScriptClass->FindFunctionByName(TestFixtureFunctionName(ERsTestProbe::AddToCounter))
		: nullptr;
	FIntProperty* BumpValue = BumpI32 != nullptr ? FindFProperty<FIntProperty>(BumpI32, TEXT("Value")) : nullptr;
	if (!TestNotNull(TEXT("BumpI32 is generated"), BumpI32)
		|| !TestNotNull(TEXT("AddToCounter is generated"), AddToCounter)
		|| !TestTrue(TEXT("BumpI32 has a Rust invoke binding"),
			BumpI32->RustBinding != nullptr && BumpI32->RustBinding->Invoke != nullptr)
		|| !TestTrue(TEXT("BumpI32 starts as a mutable reference without const"),
			BumpValue != nullptr
			&& BumpValue->HasAllPropertyFlags(CPF_Parm | CPF_OutParm | CPF_ReferenceParm)
			&& !BumpValue->HasAnyPropertyFlags(CPF_ConstParm)))
	{
		return false;
	}

	// The Rust macro emits value, pure out, and mutable-reference slots only. Confirm
	// the reflected surface really cannot produce the const+Out/Reference combination
	// that the shared direction table maps to const_ref before synthesizing it below.
	int32 ReflectedConstRefParams = 0;
	for (TFieldIterator<UFunction> FunctionIt(ScriptClass, EFieldIteratorFlags::ExcludeSuper); FunctionIt; ++FunctionIt)
	{
		for (TFieldIterator<FProperty> ParamIt(*FunctionIt, EFieldIteratorFlags::ExcludeSuper); ParamIt; ++ParamIt)
		{
			if (ParamIt->HasAllPropertyFlags(CPF_Parm | CPF_ConstParm)
				&& ParamIt->HasAnyPropertyFlags(CPF_OutParm | CPF_ReferenceParm))
			{
				++ReflectedConstRefParams;
			}
		}
	}
	TestEqual(
		TEXT("no reflected Rust fixture function can produce a K2 const-ref parameter"),
		ReflectedConstRefParams,
		0);

	// Synthesize only the missing flag combination on a real UFunction whose Rust
	// binding stays intact; the production direction table is not changed.
	TGuardValue<EPropertyFlags> ConstRefFlags(
		BumpValue->PropertyFlags,
		BumpValue->PropertyFlags | CPF_ConstParm);
	TestTrue(TEXT("the test synthesizes Out+Reference+Const (the const-ref direction)"),
		BumpValue->HasAllPropertyFlags(CPF_Parm | CPF_OutParm | CPF_ReferenceParm | CPF_ConstParm));

	UBlueprint* Blueprint = CreateTransientBlueprint(*this, ScriptClass, TEXT("BP_RurealK2ConstRefReverse"));
	if (Blueprint == nullptr)
	{
		return false;
	}

	UEdGraph* Graph = nullptr;
	UK2Node_FunctionEntry* Entry = AddFunctionGraph(
		Blueprint, FName(TEXT("RurealK2ConstRefReverse")), Graph);
	if (!TestNotNull(TEXT("const-ref function entry is created"), Entry)
		|| !TestNotNull(TEXT("const-ref function graph is created"), Graph))
	{
		return false;
	}

	UK2Node_VariableGet* CounterGet = AddSelfVariableGet(Graph, TEXT("counter"));
	UK2Node_CallFunction* ConstRefCall = AddCall(Graph, BumpI32);
	UK2Node_CallFunction* FollowUp = AddCall(Graph, AddToCounter);
	UEdGraphPin* ConstRefInput = ConstRefCall->FindPin(TEXT("Value"), EGPD_Input);
	UEdGraphPin* FollowUpAmount = FollowUp->FindPin(TEXT("Amount"), EGPD_Input);
	if (FollowUpAmount != nullptr)
	{
		FollowUpAmount->DefaultValue = TEXT("10");
	}
	if (!TestNotNull(TEXT("counter variable read is created"), CounterGet)
		|| !TestTrue(TEXT("the const+out+ref slot is an input-only reference pin"),
			ConstRefInput != nullptr && ConstRefInput->PinType.bIsReference
			&& ConstRefCall->FindPin(TEXT("Value"), EGPD_Output) == nullptr)
		|| !TestTrue(TEXT("the counter variable feeds the const-ref slot"),
			LinkPins(Graph, CounterGet->GetValuePin(), ConstRefInput))
		|| !TestTrue(TEXT("the entry executes the const-ref call"),
			LinkPins(Graph, Entry->FindPin(UEdGraphSchema_K2::PN_Then), ConstRefCall->GetExecPin()))
		|| !TestTrue(TEXT("the const-ref call continues to the following node"),
			LinkPins(Graph, ConstRefCall->GetThenPin(), FollowUp->GetExecPin())))
	{
		return false;
	}

	UClass* GeneratedClass = CompileBlueprint(*this, Blueprint);
	if (GeneratedClass == nullptr)
	{
		return false;
	}
	UFunction* Call = GeneratedClass->FindFunctionByName(TestFixtureFunctionName(ERsTestProbe::RurealK2ConstRefReverse));
	if (!TestTrue(TEXT("the const-ref K2 function has compiled bytecode"),
		Call != nullptr && Call->Script.Num() > 0))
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

	constexpr int32 SeededCounter = 41;
	constexpr int32 FollowUpAmountValue = 10;
	FRsRustFunctionBinding& Binding = *BumpI32->RustBinding;
	TGuardValue<int32> RestoreInvokeCount(Binding.InvokeCount, Binding.InvokeCount);
	FConstRefReverseProbe Probe;
	Probe.Offset = BumpValue->GetOffset_ForInternal();
	Probe.Original = Binding.Invoke;
	TGuardValue<FConstRefReverseProbe*> RestoreProbe(ActiveConstRefReverseProbe, &Probe);
	TGuardValue<Rureal::Interop::FScriptInvokeFn> ReplaceInvoke(Binding.Invoke, &ObserveConstRefReverse);

	WriteCounter(GeneratedClass, Actor, SeededCounter);
	Actor->ProcessEvent(Call, nullptr);

	TestEqual(TEXT("the Rust callback runs once for the const-ref call"), Probe.Calls, 1);
	TestEqual(TEXT("K2 copies the caller value into the const-ref staging slot"),
		Probe.StagingOnEnter, SeededCounter);
	TestEqual(TEXT("the real Rust function mutates only the staging slot"),
		Probe.StagingOnReturn, SeededCounter + 1);
	// A write-back would publish 42 before the follow-up adds 10; const-ref must not.
	TestEqual(TEXT("const-ref staging is not written back and the following node still runs"),
		ReadCounter(GeneratedClass, Actor), SeededCounter + FollowUpAmountValue);
	return true;
}

#if WITH_DEV_AUTOMATION_TESTS

IMPLEMENT_SIMPLE_AUTOMATION_TEST(
	FRsK2ArrayReturnAutomationTest,
	"Rureal.Interop.K2ArrayReturn",
	EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

bool FRsK2ArrayReturnAutomationTest::RunTest(const FString& Parameters)
{
	(void)Parameters;
	if (!TestTrue(TEXT("The K2 regression runs on the game thread"), IsInGameThread()))
	{
		return false;
	}

	URsClass* ScriptClass = FixtureScriptClass(*this);
	if (ScriptClass == nullptr)
	{
		return false;
	}
	URsFunction* Probe = Cast<URsFunction>(ScriptClass->FindFunctionByName(TestFixtureFunctionName(ERsTestProbe::ProbeArrayReturnStaging)));
	UFunction* AddToCounter = ScriptClass->FindFunctionByName(TestFixtureFunctionName(ERsTestProbe::AddToCounter));
	if (!TestNotNull(TEXT("ProbeArrayReturnStaging is generated"), Probe)
		|| !TestTrue(TEXT("The probe has a generated static Rust callback"),
			Probe->HasAllFunctionFlags(FUNC_Static | FUNC_BlueprintCallable)
			&& Probe->RustBinding != nullptr && Probe->RustBinding->Invoke != nullptr)
		|| !TestNotNull(TEXT("AddToCounter is generated"), AddToCounter))
	{
		return false;
	}

	UBlueprint* Blueprint = CreateTransientBlueprint(*this, ScriptClass, TEXT("BP_RurealK2ArrayReturn"));
	if (Blueprint == nullptr)
	{
		return false;
	}
	const FName FunctionName(TEXT("RunArrayReturnProbe"));
	const FName SeedName(TEXT("Seed"));
	const FName RejectName(TEXT("RejectArrayReturn"));
	const FName OutputName(TEXT("ObservedOutput"));
	const FName ArrayName(TEXT("ObservedArray"));
	const FName ReachedResultName(TEXT("ReachedResult"));
	UEdGraph* Graph = nullptr;
	UK2Node_FunctionEntry* Entry = AddFunctionGraph(Blueprint, FunctionName, Graph);
	if (!TestNotNull(TEXT("The Blueprint function has a K2 entry node"), Entry))
	{
		return false;
	}

	FEdGraphPinType StringType;
	StringType.PinCategory = UEdGraphSchema_K2::PC_String;
	FEdGraphPinType ArrayType = StringType;
	ArrayType.ContainerType = EPinContainerType::Array;
	FEdGraphPinType BoolType;
	BoolType.PinCategory = UEdGraphSchema_K2::PC_Boolean;
	UEdGraphPin* Seed = Entry->CreateUserDefinedPin(SeedName, StringType, EGPD_Output);
	UEdGraphPin* Reject = Entry->CreateUserDefinedPin(RejectName, BoolType, EGPD_Output);
	UK2Node_CallFunction* ProbeCall = AddCall(Graph, Probe);
	UK2Node_CallFunction* FollowUp = AddCall(Graph, AddToCounter);
	FGraphNodeCreator<UK2Node_FunctionResult> ResultCreator(*Graph);
	UK2Node_FunctionResult* Result = ResultCreator.CreateNode();
	ResultCreator.Finalize();
	UEdGraphPin* ObservedOutput = Result->CreateUserDefinedPin(OutputName, StringType, EGPD_Input);
	UEdGraphPin* ObservedArray = Result->CreateUserDefinedPin(ArrayName, ArrayType, EGPD_Input);
	UEdGraphPin* ReachedResult = Result->CreateUserDefinedPin(ReachedResultName, BoolType, EGPD_Input);

	// K2 presents Value as a reference input, not as a separate output pin.
	UEdGraphPin* RefInput = ProbeCall->FindPin(TEXT("Value"), EGPD_Input);
	UEdGraphPin* RejectReturn = ProbeCall->FindPin(TEXT("RejectReturn"), EGPD_Input);
	UEdGraphPin* Amount = FollowUp->FindPin(TEXT("Amount"), EGPD_Input);
	if (!TestTrue(TEXT("Value is exposed as an input-only reference pin"),
			RefInput != nullptr && RefInput->PinType.bIsReference && ProbeCall->FindPin(TEXT("Value"), EGPD_Output) == nullptr)
		|| !TestNotNull(TEXT("The probe exposes the RejectReturn input"), RejectReturn)
		|| !TestNotNull(TEXT("The result exposes a completion marker"), ReachedResult)
		|| !TestNotNull(TEXT("The follow-up call exposes Amount"), Amount))
	{
		return false;
	}
	const UEdGraphSchema_K2& Schema = *GetDefault<UEdGraphSchema_K2>();
	Schema.TrySetDefaultValue(*ReachedResult, TEXT("true"));
	Schema.TrySetDefaultValue(*Amount, TEXT("7"));

	if (!TestTrue(TEXT("The Blueprint string input supplies the probe reference"), LinkPins(Graph, Seed, RefInput))
		|| !TestTrue(TEXT("The Blueprint boolean input selects rejection"), LinkPins(Graph, Reject, RejectReturn))
		|| !TestTrue(TEXT("The pure out string feeds the Blueprint result"),
			LinkPins(Graph, ProbeCall->FindPin(TEXT("Output"), EGPD_Output), ObservedOutput))
		|| !TestTrue(TEXT("The returned string array feeds the Blueprint result"),
			LinkPins(Graph, ProbeCall->FindPin(UEdGraphSchema_K2::PN_ReturnValue, EGPD_Output), ObservedArray))
		|| !TestTrue(TEXT("The entry executes the Rust probe"),
			LinkPins(Graph, Entry->FindPin(UEdGraphSchema_K2::PN_Then), ProbeCall->GetExecPin()))
		|| !TestTrue(TEXT("The probe continues to the counter call"),
			LinkPins(Graph, ProbeCall->GetThenPin(), FollowUp->GetExecPin()))
		|| !TestTrue(TEXT("The counter call continues to the Blueprint result"),
			LinkPins(Graph, FollowUp->GetThenPin(), Result->GetExecPin())))
	{
		return false;
	}

	UClass* GeneratedClass = CompileBlueprint(*this, Blueprint);
	if (GeneratedClass == nullptr)
	{
		return false;
	}
	UFunction* Call = GeneratedClass->FindFunctionByName(FunctionName);
	if (!TestTrue(TEXT("The Blueprint entry contains compiled K2 bytecode"), Call != nullptr && !Call->Script.IsEmpty()))
	{
		return false;
	}

	const FStrProperty* SeedProperty = FindFProperty<FStrProperty>(Call, SeedName);
	const FBoolProperty* RejectProperty = FindFProperty<FBoolProperty>(Call, RejectName);
	const FBoolProperty* ReachedResultProperty = FindFProperty<FBoolProperty>(Call, ReachedResultName);
	const FStrProperty* OutputProperty = FindFProperty<FStrProperty>(Call, OutputName);
	const FArrayProperty* ArrayProperty = FindFProperty<FArrayProperty>(Call, ArrayName);
	const FStrProperty* Element = ArrayProperty != nullptr ? CastField<FStrProperty>(ArrayProperty->Inner) : nullptr;
	if (!TestNotNull(TEXT("The Blueprint takes a string input"), SeedProperty)
		|| !TestTrue(TEXT("The Blueprint takes a boolean rejection input"),
			RejectProperty != nullptr && RejectProperty->HasAnyPropertyFlags(CPF_Parm)
			&& !RejectProperty->HasAnyPropertyFlags(CPF_OutParm))
		|| !TestTrue(TEXT("The Blueprint publishes a completion marker"),
			ReachedResultProperty != nullptr && ReachedResultProperty->HasAllPropertyFlags(CPF_Parm | CPF_OutParm))
		|| !TestTrue(TEXT("The Blueprint publishes a string output"),
			OutputProperty != nullptr && OutputProperty->HasAllPropertyFlags(CPF_Parm | CPF_OutParm))
		|| !TestTrue(TEXT("The Blueprint publishes a string array output"),
			Element != nullptr && ArrayProperty->HasAllPropertyFlags(CPF_Parm | CPF_OutParm)))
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

	constexpr int32 InitialCounter = 10;
	FRsRustFunctionBinding& Binding = *Probe->RustBinding;
	TGuardValue<int32> RestoreInvokeCount(Binding.InvokeCount, Binding.InvokeCount);
	for (const bool bRejectReturn : {false, true})
	{
		const FString Prefix = bRejectReturn ? TEXT("Rejected second return element: ") : TEXT("Successful return: ");
		FStructOnScope Frame(Call);
		uint8* Data = Frame.GetStructMemory();
		SeedProperty->SetPropertyValue_InContainer(Data, FString(TEXT("k2-seed")));
		RejectProperty->SetPropertyValue_InContainer(Data, bRejectReturn);
		WriteCounter(GeneratedClass, Actor, InitialCounter);

		if (bRejectReturn)
		{
			AddExpectedErrorPlain(FString::Printf(TEXT("Rust script function '%s' failed with code %d."),
				*Probe->GetName(), static_cast<int32>(Rureal::Interop::EResult::InvalidArgument)),
				EAutomationExpectedErrorFlags::Contains, 1);
		}
		const int32 CallsBefore = Binding.InvokeCount;
		Actor->ProcessEvent(Call, Data);

		TestEqual(Prefix + TEXT("successful Rust invocations"), Binding.InvokeCount - CallsBefore, bRejectReturn ? 0 : 1);
		TestEqual(Prefix + TEXT("K2 executes the follow-up counter change"), ReadCounter(GeneratedClass, Actor), InitialCounter + 7);
		// Empty outputs alone would also match an invocation that never reached the result node.
		TestTrue(Prefix + TEXT("K2 executes the result node"), ReachedResultProperty->GetPropertyValue_InContainer(Data));
		FScriptArrayHelper Array(ArrayProperty, ArrayProperty->ContainerPtrToValuePtr<uint8>(Data));
		if (bRejectReturn)
		{
			// The linked pins read fresh K2 temporaries, not caller-seeded ProcessEvent output slots.
			TestTrue(Prefix + TEXT("the pure out pin stays empty"), OutputProperty->GetPropertyValue_InContainer(Data).IsEmpty());
			TestEqual(Prefix + TEXT("the return pin has no staged elements"), Array.Num(), 0);
		}
		else
		{
			TestEqual(Prefix + TEXT("the Blueprint caller sees the pure out string"),
				OutputProperty->GetPropertyValue_InContainer(Data), FString(TEXT("written-out")));
			if (TestEqual(Prefix + TEXT("the Blueprint caller sees both returned elements"), Array.Num(), 2))
			{
				TestEqual(TEXT("First returned element"), Element->GetPropertyValue(Array.GetRawPtr(0)), FString(TEXT("first")));
				TestEqual(TEXT("Second returned element"), Element->GetPropertyValue(Array.GetRawPtr(1)), FString(TEXT("second")));
			}
		}
	}
	return true;
}

#endif

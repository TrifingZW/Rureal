#include "Misc/AutomationTest.h"

#if WITH_DEV_AUTOMATION_TESTS && WITH_EDITOR

#include "Async/RurealAsyncActions.h"
#include "EdGraph/EdGraph.h"
#include "EdGraph/EdGraphPin.h"
#include "EdGraphSchema_K2.h"
#include "Engine/Blueprint.h"
#include "Engine/BlueprintGeneratedClass.h"
#include "Engine/Engine.h"
#include "Engine/World.h"
#include "GameFramework/Actor.h"
#include "K2Node_CustomEvent.h"
#include "K2Node_RsAsyncAction.h"
#include "Kismet2/BlueprintEditorUtils.h"
#include "Kismet2/CompilerResultsLog.h"
#include "Kismet2/KismetEditorUtilities.h"
#include "Misc/ScopeExit.h"
#include "Rureal.h"
#include "Runtime/RsObjectId.h"
#include "Runtime/RsRuntimeHost.h"
#include "UObject/Package.h"
#include "UObject/StrongObjectPtr.h"
#include "UObject/StructOnScope.h"
#include "UObject/UnrealType.h"

namespace
{
	using namespace Rureal::Interop;

	struct FSelfFactoryProbe
	{
		TArray<uint64> Contexts;
		TArray<uint64> Created;
		TArray<uint64> Activated;
	};

	FSelfFactoryProbe* SelfProbe = nullptr;

	int32 InvokeSelfFactory(uint64, const FRsScriptCallContext* Frame)
	{
		if (!SelfProbe || !Frame || !Frame->Function || !Frame->Params || !Frame->ReturnAddress)
		{
			return -1;
		}
		const auto* Function = static_cast<const UFunction*>(Frame->Function);
		const auto* Target = FindFProperty<FObjectProperty>(Function, TEXT("ContextObject"));
		const auto* Result = CastField<FObjectProperty>(Function->GetReturnProperty());
		if (!Target || !Result || !Result->PropertyClass || !Result->PropertyClass->IsChildOf(URurealAsyncActionBase::StaticClass()))
		{
			return -1;
		}
		SelfProbe->Contexts.Add(MakeObjectId(Target->GetObjectPropertyValue_InContainer(Frame->Params)));
		auto* Action = NewObject<URurealAsyncActionBase>(GetTransientPackage(), Result->PropertyClass, NAME_None, RF_Transient);
		if (!IsValid(Action)) { return -1; }
		SelfProbe->Created.Add(MakeObjectId(Action));
		Result->SetObjectPropertyValue(Frame->ReturnAddress, Action);
		return 0;
	}

	int32 InvokeSelfActivate(uint64 Id, const FRsScriptCallContext*)
	{
		if (SelfProbe) { SelfProbe->Activated.Add(Id); }
		return 0;
	}

	UFunction* RegisterSelfFactory(FRurealRuntimeHost& Host)
	{
		const FString Suffix = FGuid::NewGuid().ToString(EGuidFormats::Digits);
		const FString ClassName = TEXT("URurealSelfAction") + Suffix;
		const FTCHARToUTF8 ClassUtf8(*ClassName);
		const FTCHARToUTF8 ReturnPath(*(TEXT("/Script/RurealGenerated.") + ClassName + TEXT("_C")));
		const FTCHARToUTF8 BasePath(*URurealAsyncActionBase::StaticClass()->GetPathName());
		const FTCHARToUTF8 SignatureName(*(TEXT("FRurealSelfFinished") + Suffix));
		FRsScriptDelegateDescriptor Signature = {};
		Signature.AbiVersion = ScriptTypeAbiVersion;
		Signature.Size = sizeof(Signature);
		Signature.Name = SignatureName.Get();
		if (!Host.RegisterScriptDelegate(&Signature))
		{
			return nullptr;
		}
		FRsScriptPropertyDescriptor Finished = {};
		Finished.Name = "OnFinished";
		Finished.Kind = static_cast<uint32>(EScriptTypeKind::Delegate);
		Finished.Flags = static_cast<uint32>(EScriptPropertyFlags::BlueprintAssignable);
		Finished.TypePath = SignatureName.Get();
		FRsScriptParamDescriptor Params[2] = {};
		Params[0].Name = "ContextObject";
		Params[0].Kind = static_cast<uint32>(EScriptTypeKind::Object);
		Params[0].TypePath = "/Script/CoreUObject.Object";
		Params[1].Name = "ReturnValue";
		Params[1].Kind = static_cast<uint32>(EScriptTypeKind::Object);
		Params[1].TypePath = ReturnPath.Get();
		Params[1].Flags = static_cast<uint32>(EScriptParamFlags::Return);
		const FRsScriptMetadataEntry Metadata{"DefaultToSelf", "ContextObject"};
		FRsScriptFunctionDescriptor Functions[2] = {};
		Functions[0].Name = "CreateForSelf";
		Functions[0].Flags = static_cast<uint32>(EScriptFunctionFlags::Static)
			| static_cast<uint32>(EScriptFunctionFlags::Callable) | static_cast<uint32>(EScriptFunctionFlags::BlueprintInternalUseOnly);
		Functions[0].Params = Params;
		Functions[0].ParamCount = UE_ARRAY_COUNT(Params);
		Functions[0].Metadata = &Metadata;
		Functions[0].MetadataCount = 1;
		Functions[0].Invoke = &InvokeSelfFactory;
		Functions[1].Name = "ReceiveActivate";
		Functions[1].Flags = static_cast<uint32>(EScriptFunctionFlags::Event);
		Functions[1].Invoke = &InvokeSelfActivate;
		FRsScriptClassDescriptor Descriptor = {};
		Descriptor.AbiVersion = ScriptAbiVersion;
		Descriptor.Size = sizeof(Descriptor);
		Descriptor.ClassName = ClassUtf8.Get();
		Descriptor.BaseClassPath = BasePath.Get();
		Descriptor.Functions = Functions;
		Descriptor.FunctionCount = UE_ARRAY_COUNT(Functions);
		Descriptor.Properties = &Finished;
		Descriptor.PropertyCount = 1;
		if (!Host.RegisterScriptClass(&Descriptor))
		{
			return nullptr;
		}
		URsClass* Class = Host.FindScriptClass(FName(*ClassName));
		return Class ? Class->FindFunctionByName(TEXT("CreateForSelf")) : nullptr;
	}

	bool AddSelfEvent(UEdGraph& Graph, UFunction* Factory, FName Name, bool bExplicit)
	{
		FGraphNodeCreator<UK2Node_CustomEvent> EntryCreator(Graph);
		auto* Entry = EntryCreator.CreateNode();
		Entry->CustomFunctionName = Name;
		Entry->bOverrideFunction = false;
		Entry->bInternalEvent = false;
		EntryCreator.Finalize();
		FGraphNodeCreator<URsK2NodeAsyncAction> ActionCreator(Graph);
		auto* Action = ActionCreator.CreateNode();
		URsK2NodeAsyncAction::ConfigureNode(Action, false, MakeWeakObjectPtr(Factory));
		ActionCreator.Finalize();
		FGraphNodeCreator<UK2Node_CustomEvent> FinishedCreator(Graph);
		auto* Finished = FinishedCreator.CreateNode();
		Finished->CustomFunctionName = FName(*(Name.ToString() + TEXT("Finished")));
		Finished->bOverrideFunction = false;
		Finished->bInternalEvent = false;
		FinishedCreator.Finalize();
		auto* Context = Action->FindPin(TEXT("ContextObject"), EGPD_Input);
		auto* Then = Entry->FindPin(UEdGraphSchema_K2::PN_Then, EGPD_Output);
		auto* Execute = Action->FindPin(UEdGraphSchema_K2::PN_Execute, EGPD_Input);
		auto* FinishedPin = Action->FindPin(TEXT("OnFinished"));
		auto* FinishedEventPin = Finished->FindPin(UK2Node_CustomEvent::DelegateOutputName);
		const auto* Schema = Graph.GetSchema();
		if (!Context || !Then || !Execute || !FinishedPin || !FinishedEventPin || !Schema
			|| !Schema->TryCreateConnection(Then, Execute)
			|| !Schema->TryCreateConnection(FinishedPin, FinishedEventPin))
		{
			return false;
		}
		if (!bExplicit)
		{
			return Context->LinkedTo.IsEmpty() && !Context->DefaultObject;
		}
		FEdGraphPinType Type;
		Type.PinCategory = UEdGraphSchema_K2::PC_Object;
		Type.PinSubCategoryObject = UObject::StaticClass();
		UEdGraphPin* Input = Entry->CreateUserDefinedPin(TEXT("OverrideObject"), Type, EGPD_Output);
		return Input && Schema->TryCreateConnection(Input, Context);
	}
}

IMPLEMENT_SIMPLE_AUTOMATION_TEST(FRsAsyncDefaultToSelfTest, "Rureal.Async.DefaultToSelf",
	EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

bool FRsAsyncDefaultToSelfTest::RunTest(const FString& Parameters)
{
	if (!TestTrue(TEXT("K2 runs on the game thread after startup"), IsInGameThread() && GIsRunning))
	{
		return false;
	}
	UFunction* Factory = RegisterSelfFactory(FRurealModule::Get().GetRuntimeHost());
	if (!TestTrue(TEXT("The script descriptor declares the exact DefaultToSelf parameter"),
		Factory && Factory->GetMetaData(FBlueprintMetadata::MD_DefaultToSelf) == TEXT("ContextObject")))
	{
		return false;
	}
	const FName BlueprintName = MakeUniqueObjectName(GetTransientPackage(), UBlueprint::StaticClass(), TEXT("BP_RurealAsyncSelf"));
	const TStrongObjectPtr<UBlueprint> KeepBlueprint(FKismetEditorUtilities::CreateBlueprint(
		AActor::StaticClass(), GetTransientPackage(), BlueprintName, BPTYPE_Normal));
	UBlueprint* Blueprint = KeepBlueprint.Get();
	if (!TestNotNull(TEXT("A transient caller Blueprint exists"), Blueprint))
	{
		return false;
	}
	Blueprint->ClearFlags(RF_Standalone);
	Blueprint->SetFlags(RF_Transient);
	UEdGraph* Graph = FBlueprintEditorUtils::FindEventGraph(Blueprint);
	if (!TestTrue(TEXT("Unlinked and explicitly linked async nodes share the same factory"), Graph
		&& AddSelfEvent(*Graph, Factory, TEXT("UseSelf"), false) && AddSelfEvent(*Graph, Factory, TEXT("UseOverride"), true)))
	{
		return false;
	}
	FBlueprintEditorUtils::MarkBlueprintAsStructurallyModified(Blueprint);
	FKismetEditorUtilities::CompileBlueprint(Blueprint, EBlueprintCompileOptions::SkipSave);
	if (!TestTrue(TEXT("The async event graph compiles"), Blueprint->Status != BS_Error && Blueprint->GeneratedClass))
	{
		return false;
	}
	UFunction* UseSelf = Blueprint->GeneratedClass->FindFunctionByName(TEXT("UseSelf"));
	UFunction* UseOverride = Blueprint->GeneratedClass->FindFunctionByName(TEXT("UseOverride"));
	const auto* Input = UseOverride ? FindFProperty<FObjectProperty>(UseOverride, TEXT("OverrideObject")) : nullptr;
	if (!TestTrue(TEXT("Both events and the explicit context slot exist"), UseSelf && Input))
	{
		return false;
	}
	{
		UWorld* World = UWorld::CreateWorld(EWorldType::Game, false);
		if (!TestNotNull(TEXT("The event graph has an isolated world"), World))
		{
			return false;
		}
		ON_SCOPE_EXIT { World->DestroyWorld(false); };
		TGuardValue<bool> AllowScriptExecution(GAllowActorScriptExecutionInEditor, true);
		FActorSpawnParameters Spawn;
		Spawn.ObjectFlags |= RF_Transient;
		Spawn.SpawnCollisionHandlingOverride = ESpawnActorCollisionHandlingMethod::AlwaysSpawn;
		AActor* Caller = World->SpawnActor<AActor>(Blueprint->GeneratedClass, FTransform::Identity, Spawn);
		if (!TestNotNull(TEXT("The Blueprint caller exists"), Caller))
		{
			return false;
		}
		FSelfFactoryProbe Probe;
		TGuardValue<FSelfFactoryProbe*> Capture(SelfProbe, &Probe);
		Caller->ProcessEvent(UseSelf, nullptr);
		FStructOnScope Frame(UseOverride);
		Input->SetObjectPropertyValue_InContainer(Frame.GetStructMemory(), World);
		Caller->ProcessEvent(UseOverride, Frame.GetStructMemory());
		TestTrue(TEXT("Only the unconnected factory input receives the calling instance"), Probe.Contexts.Num() == 2
			&& Probe.Contexts[0] == Rureal::Interop::MakeObjectId(Caller) && Probe.Contexts[1] == Rureal::Interop::MakeObjectId(World));
		TestTrue(TEXT("Both returned proxies were activated once in order"), Probe.Created.Num() == 2
			&& Probe.Created[0] != Probe.Created[1] && Probe.Created == Probe.Activated);
	}

	// 只修改本夹具的唯一工厂；UE 的默认展开对不存在的参数调用 FindPinChecked。
	Factory->SetMetaData(FBlueprintMetadata::MD_DefaultToSelf, TEXT("MissingInput"));
	ON_SCOPE_EXIT { Factory->SetMetaData(FBlueprintMetadata::MD_DefaultToSelf, TEXT("ContextObject")); };
	FCompilerResultsLog Errors;
	Errors.SetSilentMode(true);
	FKismetEditorUtilities::CompileBlueprint(Blueprint, EBlueprintCompileOptions::SkipSave, &Errors);
	TestTrue(TEXT("Unknown DefaultToSelf is a localized compiler diagnostic, not a checked lookup"),
		Blueprint->Status == BS_Error && Errors.NumErrors > 0 && Errors.Messages.ContainsByPredicate([](const auto& Message)
		{
			return Message->ToText().ToString().Contains(TEXT("DefaultToSelf 'MissingInput'"));
		}));
	return true;
}

#endif // WITH_DEV_AUTOMATION_TESTS && WITH_EDITOR

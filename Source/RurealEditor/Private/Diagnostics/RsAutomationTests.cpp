#include "Misc/AutomationTest.h"

#include "Assets/RsAssetTypeActions.h"
#include "Async/RurealAsyncActions.h"
#include "Commands/RsEditorCommands.h"
#include "Engine/Blueprint.h"
#include "Engine/BlueprintGeneratedClass.h"
#include "Engine/SimpleConstructionScript.h"
#include "Engine/UserDefinedEnum.h"
#include "GameFramework/Character.h"
#include "HAL/UnrealMemory.h"
#include "Navigation/RsSourceCodeNavigation.h"
#include "ToolMenus.h"
#include "Interop/RsInterop.h"
#include "Rureal.h"
#include "RsBindsRegistry.h"
#include "Runtime/RsRuntimeHost.h"
#include "StructUtils/UserDefinedStruct.h"
#include "Types/RsClass.h"
#include "UObject/PropertyOptional.h"
#include "UObject/UnrealType.h"

IMPLEMENT_SIMPLE_AUTOMATION_TEST(
	FRsScriptTypeAutomationTest,
	"Rureal.ScriptTypes",
	EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

bool FRsScriptTypeAutomationTest::RunTest(const FString& Parameters)
{
	(void)Parameters;

	FRurealRuntimeHost& Host = FRurealModule::Get().GetRuntimeHost();

	UEnum* Enum = Host.FindScriptEnum(FName(TEXT("ETestRustColor")));
	TestNotNull(TEXT("ETestRustColor is registered"), Enum);
	TestTrue(TEXT("ETestRustColor is a user-defined enum"), Enum != nullptr && Enum->IsA<UUserDefinedEnum>());
	if (Enum != nullptr)
	{
		TestEqual(
			TEXT("ETestRustColor.Red exposes its metadata display name"),
			Enum->GetDisplayNameTextByValue(0).ToString(),
			FString(TEXT("Red")));
	}

	UScriptStruct* Struct = Host.FindScriptStruct(FName(TEXT("FTestRustPoint")));
	TestNotNull(TEXT("FTestRustPoint is registered"), Struct);
	TestTrue(TEXT("FTestRustPoint is a user-defined struct"), Struct != nullptr && Struct->IsA<UUserDefinedStruct>());

	URsClass* ScriptClass = Host.FindScriptClass(FName(TEXT("ATestRustActor")));
	TestNotNull(TEXT("ATestRustActor is registered"), ScriptClass);
	if (ScriptClass != nullptr)
	{
		UFunction* AddPoints = ScriptClass->FindFunctionByName(TEXT("AddPoints"));
		TestNotNull(TEXT("AddPoints is generated"), AddPoints);
		if (AddPoints != nullptr)
		{
			FStructProperty* Left = FindFProperty<FStructProperty>(AddPoints, TEXT("Left"));
			FStructProperty* Right = FindFProperty<FStructProperty>(AddPoints, TEXT("Right"));
			FStructProperty* Return = FindFProperty<FStructProperty>(AddPoints, TEXT("ReturnValue"));
			TestTrue(TEXT("AddPoints takes two struct parameters"), Left != nullptr && Right != nullptr);
			TestTrue(TEXT("AddPoints returns a struct"), Return != nullptr);
		}

		UFunction* TranslatePoint = ScriptClass->FindFunctionByName(TEXT("TranslatePoint"));
		TestNotNull(TEXT("TranslatePoint is generated"), TranslatePoint);
		if (TranslatePoint != nullptr)
		{
			FStructProperty* Point = FindFProperty<FStructProperty>(TranslatePoint, TEXT("Point"));
			TestTrue(
				TEXT("TranslatePoint exposes an out struct parameter"),
				Point != nullptr && Point->HasAnyPropertyFlags(CPF_OutParm | CPF_ReferenceParm));
		}

		UFunction* EchoColor = ScriptClass->FindFunctionByName(TEXT("EchoColor"));
		TestNotNull(TEXT("EchoColor is generated"), EchoColor);
		if (EchoColor != nullptr)
		{
			FEnumProperty* Color = FindFProperty<FEnumProperty>(EchoColor, TEXT("Color"));
			FEnumProperty* Return = FindFProperty<FEnumProperty>(EchoColor, TEXT("ReturnValue"));
			TestTrue(TEXT("EchoColor takes an enum parameter"), Color != nullptr);
			TestTrue(TEXT("EchoColor returns an enum"), Return != nullptr);
			TestTrue(
				TEXT("EchoColor parameter resolves to ETestRustColor"),
				Color != nullptr && Color->GetEnum() == Enum);
		}

		FOptionalProperty* OptionalColorProperty = FindFProperty<FOptionalProperty>(ScriptClass, TEXT("OptionalColor"));
		TestNotNull(TEXT("OptionalColor property is generated"), OptionalColorProperty);
		TestTrue(
			TEXT("OptionalColor wraps an enum"),
			OptionalColorProperty != nullptr && OptionalColorProperty->GetValueProperty()->IsA<FEnumProperty>());

		UFunction* OptionalRoundtrip = ScriptClass->FindFunctionByName(TEXT("OptionalColorRoundtrip"));
		TestNotNull(TEXT("OptionalColorRoundtrip is generated"), OptionalRoundtrip);
		if (OptionalRoundtrip != nullptr)
		{
			FOptionalProperty* Value = FindFProperty<FOptionalProperty>(OptionalRoundtrip, TEXT("Value"));
			TestNotNull(TEXT("OptionalColorRoundtrip takes an optional parameter"), Value);
			TestTrue(
				TEXT("OptionalColorRoundtrip inner property is an enum"),
				Value != nullptr && Value->GetValueProperty()->IsA<FEnumProperty>());
		}
	}

	return true;
}

IMPLEMENT_SIMPLE_AUTOMATION_TEST(
	FRsDescriptorValidationAutomationTest,
	"Rureal.DescriptorValidation",
	EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

bool FRsDescriptorValidationAutomationTest::RunTest(const FString& Parameters)
{
	(void)Parameters;

	FRurealRuntimeHost& Host = FRurealModule::Get().GetRuntimeHost();

	Rureal::Interop::FRsScriptClassDescriptor InvalidTable;
	InvalidTable.AbiVersion = Rureal::Interop::ScriptAbiVersion;
	InvalidTable.Size = sizeof(Rureal::Interop::FRsScriptClassDescriptor);
	InvalidTable.ClassName = "AInvalidScriptClass";
	InvalidTable.BaseClassPath = "/Script/Engine.Actor";
	InvalidTable.FunctionCount = 1;
	InvalidTable.Functions = nullptr;
	AddExpectedError(TEXT("function table is null"), EAutomationExpectedErrorFlags::Contains, 1);
	TestFalse(TEXT("A null function table rejects the class"), Host.RegisterScriptClass(&InvalidTable));
	TestNull(TEXT("Rejected class is not registered"), Host.FindScriptClass(FName(TEXT("AInvalidScriptClass"))));

	Rureal::Interop::FRsScriptClassDescriptor BadPrefix;
	BadPrefix.AbiVersion = Rureal::Interop::ScriptAbiVersion;
	BadPrefix.Size = sizeof(Rureal::Interop::FRsScriptClassDescriptor);
	BadPrefix.ClassName = "MissingPrefix";
	BadPrefix.BaseClassPath = "/Script/Engine.Actor";
	AddExpectedError(TEXT("must start with 'A' or 'U'"), EAutomationExpectedErrorFlags::Contains, 1);
	TestFalse(TEXT("Class names require the A/U prefix"), Host.RegisterScriptClass(&BadPrefix));

	Rureal::Interop::FRsScriptEnumDescriptor DuplicateEnum;
	DuplicateEnum.AbiVersion = Rureal::Interop::ScriptTypeAbiVersion;
	DuplicateEnum.Size = sizeof(Rureal::Interop::FRsScriptEnumDescriptor);
	DuplicateEnum.Name = "ETestRustColor";
	DuplicateEnum.Path = "/Script/RurealGenerated.ETestRustColor";
	AddExpectedError(TEXT("duplicate registration for 'ETestRustColor'"), EAutomationExpectedErrorFlags::Contains, 1);
	TestFalse(TEXT("Duplicate enum registers are rejected"), Host.RegisterScriptEnum(&DuplicateEnum));

	Rureal::Interop::FRsScriptEnumDescriptor BadPath;
	BadPath.AbiVersion = Rureal::Interop::ScriptTypeAbiVersion;
	BadPath.Size = sizeof(Rureal::Interop::FRsScriptEnumDescriptor);
	BadPath.Name = "ETestRustPath";
	BadPath.Path = "/Script/RurealGenerated.ENotMatching";
	AddExpectedError(TEXT("path does not match 'ETestRustPath'"), EAutomationExpectedErrorFlags::Contains, 1);
	TestFalse(TEXT("Enum paths must match the declared name"), Host.RegisterScriptEnum(&BadPath));

	return true;
}

IMPLEMENT_SIMPLE_AUTOMATION_TEST(
	FRsEngineExtensionsAutomationTest,
	"Rureal.EngineExtensions",
	EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

bool FRsEngineExtensionsAutomationTest::RunTest(const FString& Parameters)
{
	(void)Parameters;

	FRurealRuntimeHost& Host = FRurealModule::Get().GetRuntimeHost();

	TestNotNull(
		TEXT("AssetManager binder is registered"),
		FRsBindsRegistry::GetBoundFunction("Bind_URurealAssetManager", "GetAssetManager", 0));
	TestNotNull(
		TEXT("DataTable binder is registered"),
		FRsBindsRegistry::GetBoundFunction("Bind_URurealDataTable", "GetRowNames", 20));
	TestNotNull(
		TEXT("Subsystem binder is registered"),
		FRsBindsRegistry::GetBoundFunction("Bind_URurealSubsystem", "GetWorldSubsystem", 16));
	TestNotNull(
		TEXT("Input binder is registered"),
		FRsBindsRegistry::GetBoundFunction("Bind_URurealInput", "BindEnhancedAction", 44));
	TestNotNull(
		TEXT("GameplayTag binder is registered"),
		FRsBindsRegistry::GetBoundFunction("Bind_URurealGameplayTags", "AddTag", 28));
	TestNotNull(
		TEXT("StringTable binder is registered"),
		FRsBindsRegistry::GetBoundFunction("Bind_URurealStringTable", "GetKeys", 20));
	TestNotNull(
		TEXT("InstancedStruct binder is registered"),
		FRsBindsRegistry::GetBoundFunction("Bind_URurealInstancedStruct", "GetSize", 16));
	TestNotNull(
		TEXT("CoreUObject binder is registered"),
		FRsBindsRegistry::GetBoundFunction("Bind_URurealCoreUObject", "MatrixFromRotator", 32));
	TestNotNull(
		TEXT("World lifecycle binder is registered"),
		FRsBindsRegistry::GetBoundFunction("Bind_URurealWorldLifecycle", "RegisterWorldCleanup", 8));
	TestNotNull(
		TEXT("Gameplay binder is registered"),
		FRsBindsRegistry::GetBoundFunction("Bind_URurealGameplay", "CreateWidget", 24));
	TestNotNull(
		TEXT("Gameplay replication binder is registered"),
		FRsBindsRegistry::GetBoundFunction("Bind_URurealGameplay", "SetActorReplicates", 9));
	TestNotNull(
		TEXT("Gameplay mount point binder is registered"),
		FRsBindsRegistry::GetBoundFunction("Bind_URurealGameplay", "MountPointExists", 8));

	TestNotNull(
		TEXT("Engine subsystem base class exists"),
		FindObject<UClass>(nullptr, TEXT("/Script/Rureal.RurealEngineSubsystem")));
	TestNotNull(
		TEXT("GameInstance subsystem base class exists"),
		FindObject<UClass>(nullptr, TEXT("/Script/Rureal.RurealGameInstanceSubsystem")));
	TestNotNull(
		TEXT("LocalPlayer subsystem base class exists"),
		FindObject<UClass>(nullptr, TEXT("/Script/Rureal.RurealLocalPlayerSubsystem")));
	TestNotNull(
		TEXT("World subsystem base class exists"),
		FindObject<UClass>(nullptr, TEXT("/Script/Rureal.RurealWorldSubsystem")));
	TestNotNull(
		TEXT("Async action base class exists"),
		FindObject<UClass>(nullptr, TEXT("/Script/Rureal.RurealAsyncActionBase")));
	TestNotNull(
		TEXT("Cancellable async action base class exists"),
		FindObject<UClass>(nullptr, TEXT("/Script/Rureal.RurealCancellableAsyncAction")));

	TestNotNull(
		TEXT("FMatrix is reflected"),
		FindObject<UScriptStruct>(nullptr, TEXT("/Script/CoreUObject.Matrix")));
	TestNotNull(
		TEXT("FVector4 is reflected"),
		FindObject<UScriptStruct>(nullptr, TEXT("/Script/CoreUObject.Vector4")));
	TestNotNull(
		TEXT("FSoftObjectPath is reflected"),
		FindObject<UScriptStruct>(nullptr, TEXT("/Script/CoreUObject.SoftObjectPath")));
	TestNotNull(
		TEXT("FInputActionValue is reflected"),
		FindObject<UScriptStruct>(nullptr, TEXT("/Script/EnhancedInput.InputActionValue")));
	TestNotNull(
		TEXT("FHitResult is reflected"),
		FindObject<UScriptStruct>(nullptr, TEXT("/Script/Engine.HitResult")));
	TestNotNull(
		TEXT("FLatentActionInfo is reflected"),
		FindObject<UScriptStruct>(nullptr, TEXT("/Script/Engine.LatentActionInfo")));

	const int32 EngineSelfTestFailures = Host.RunSelfTestOnAllModules(
		static_cast<uint32>(Rureal::Interop::SelfTest::EngineCalls),
		0);
	TestEqual(
		TEXT("Engine call self-tests pass in every loaded module"),
		EngineSelfTestFailures,
		0);

	return true;
}

IMPLEMENT_SIMPLE_AUTOMATION_TEST(
	FRsSpecializedBasesAutomationTest,
	"Rureal.SpecializedBases",
	EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

bool FRsSpecializedBasesAutomationTest::RunTest(const FString& Parameters)
{
	(void)Parameters;

	TestNotNull(
		TEXT("CheatManager extension base exists"),
		FindObject<UClass>(nullptr, TEXT("/Script/Rureal.RurealCheatManagerExtension")));
	TestNotNull(
		TEXT("PrimaryDataAsset base exists"),
		FindObject<UClass>(nullptr, TEXT("/Script/Rureal.RurealPrimaryDataAsset")));
	TestNotNull(
		TEXT("DeveloperSettings base exists"),
		FindObject<UClass>(nullptr, TEXT("/Script/Rureal.RurealDeveloperSettings")));
	TestNotNull(
		TEXT("ReplicatedObject base exists"),
		FindObject<UClass>(nullptr, TEXT("/Script/Rureal.RurealReplicatedObject")));
	TestNotNull(
		TEXT("EditorSubsystem base exists"),
		FindObject<UClass>(nullptr, TEXT("/Script/RurealEditor.RurealEditorSubsystem")));

	return true;
}

IMPLEMENT_SIMPLE_AUTOMATION_TEST(
	FRsAsyncActionAutomationTest,
	"Rureal.AsyncActions",
	EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

bool FRsAsyncActionAutomationTest::RunTest(const FString& Parameters)
{
	(void)Parameters;

	UClass* AsyncClass = FindFirstObject<UClass>(
		TEXT("UTestRustAsyncCounter_C"),
		EFindFirstObjectOptions::NativeFirst);
	if (!TestNotNull(TEXT("Script async action is registered"), AsyncClass))
	{
		return false;
	}

	TestTrue(
		TEXT("Script async action derives from the Rureal async base"),
		AsyncClass->IsChildOf(URurealAsyncActionBase::StaticClass()));
	TestTrue(
		TEXT("Script async action requests a dedicated K2 node"),
		AsyncClass->HasMetaData(TEXT("HasDedicatedAsyncNode")));
	TestNotNull(
		TEXT("Script async action exposes a delegate output"),
		FindFProperty<FMulticastDelegateProperty>(AsyncClass, TEXT("OnFinished")));

	UFunction* Create = AsyncClass->FindFunctionByName(TEXT("Create"));
	if (TestNotNull(TEXT("Async factory function is generated"), Create))
	{
		TestTrue(TEXT("Async factory is static"), Create->HasAnyFunctionFlags(FUNC_Static));
		const FObjectProperty* Return = CastField<FObjectProperty>(Create->GetReturnProperty());
		TestTrue(
			TEXT("Async factory returns the script async class"),
			Return != nullptr && Return->PropertyClass != nullptr
				&& Return->PropertyClass->IsChildOf(URurealAsyncActionBase::StaticClass()));
	}

	return true;
}

IMPLEMENT_SIMPLE_AUTOMATION_TEST(
	FRsComponentOverrideAutomationTest,
	"Rureal.ComponentOverrides",
	EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

bool FRsComponentOverrideAutomationTest::RunTest(const FString& Parameters)
{
	(void)Parameters;

	UClass* OverrideClass = FindFirstObject<UClass>(
		TEXT("ATestRustComponentOverride_C"),
		EFindFirstObjectOptions::NativeFirst);
	if (!TestNotNull(TEXT("Override probe class is registered"), OverrideClass))
	{
		return false;
	}

	TestTrue(
		TEXT("Override probe derives from Character"),
		OverrideClass->IsChildOf(ACharacter::StaticClass()));

	UBlueprint* OwningBlueprint = Cast<UBlueprint>(OverrideClass->ClassGeneratedBy);
	if (TestNotNull(TEXT("Override probe owns a Blueprint"), OwningBlueprint))
	{
		TestTrue(
			TEXT("Override components do not create construction script nodes"),
			OwningBlueprint->SimpleConstructionScript == nullptr
				|| OwningBlueprint->SimpleConstructionScript->GetAllNodes().IsEmpty());

		const FBPComponentClassOverride* Override = OwningBlueprint->ComponentClassOverrides.FindByPredicate(
			[](const FBPComponentClassOverride& Candidate)
			{
				return Candidate.ComponentClass != nullptr
					&& Candidate.ComponentClass->GetName() == TEXT("SkeletalMeshComponent");
			});
		TestTrue(
			TEXT("Mesh override points at the requested component class"),
			Override != nullptr);
	}

	return true;
}

IMPLEMENT_SIMPLE_AUTOMATION_TEST(
	FRsEditorIntegrationAutomationTest,
	"Rureal.EditorIntegration",
	EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

bool FRsEditorIntegrationAutomationTest::RunTest(const FString& Parameters)
{
	(void)Parameters;

	TestTrue(
		TEXT("Editor commands are registered"),
		FRsEditorCommands::Get().CompileAndReload.IsValid()
			&& FRsEditorCommands::Get().CreateRustType.IsValid()
			&& FRsEditorCommands::Get().OpenRustWorkspace.IsValid());

	TestNotNull(
		TEXT("Rureal toolbar menu exists"),
		UToolMenus::TryGet() != nullptr
			? UToolMenus::Get()->FindMenu(TEXT("LevelEditor.LevelEditorToolBar.PlayToolBar"))
			: nullptr);

	TestNotNull(
		TEXT("Async action K2 node is registered"),
		FindObject<UClass>(nullptr, TEXT("/Script/RurealAsyncBlueprint.RsK2NodeAsyncAction")));
	TestNotNull(
		TEXT("Cancellable async action K2 node is registered"),
		FindObject<UClass>(nullptr, TEXT("/Script/RurealAsyncBlueprint.RsK2NodeCancellableAsyncAction")));

	FRurealRuntimeHost& Host = FRurealModule::Get().GetRuntimeHost();
	URsClass* ScriptClass = Host.FindScriptClass(FName(TEXT("ATestRustActor")));
	if (TestNotNull(TEXT("Script class is registered"), ScriptClass))
	{
		TestTrue(
			TEXT("Script classes resolve through the navigation helper"),
			FRsSourceCodeNavigation::ResolveScriptClass(ScriptClass)
				== static_cast<const UClass*>(ScriptClass));

		FString SourceFile;
		int32 SourceLine = 0;
		TestTrue(
			TEXT("Script class source is indexed"),
			FRsSourceCodeNavigation::FindClassSource(ScriptClass, SourceFile, SourceLine));
		TestTrue(TEXT("Script source is a Rust file"), SourceFile.EndsWith(TEXT(".rs")));
		TestTrue(TEXT("Script source line is valid"), SourceLine > 0);
	}

	FRsAssetTypeActions_Blueprint AssetAction;
	TestEqual(TEXT("Rust Class asset name"), AssetAction.GetName().ToString(), FString(TEXT("Rust Class")));
	TestTrue(
		TEXT("Rust Class only supports the Edit opened method"),
		AssetAction.SupportsOpenedMethod(EAssetTypeActivationOpenedMethod::Edit)
			&& !AssetAction.SupportsOpenedMethod(EAssetTypeActivationOpenedMethod::View));

	return true;
}

IMPLEMENT_SIMPLE_AUTOMATION_TEST(
	FRsScriptMetadataAutomationTest,
	"Rureal.ScriptMetadata",
	EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

bool FRsScriptMetadataAutomationTest::RunTest(const FString& Parameters)
{
	(void)Parameters;

	FRurealRuntimeHost& Host = FRurealModule::Get().GetRuntimeHost();
	URsClass* ScriptClass = Host.FindScriptClass(FName(TEXT("ATestRustActor")));
	if (!TestNotNull(TEXT("ATestRustActor is registered"), ScriptClass))
	{
		return false;
	}

	TestEqual(
		TEXT("Class metadata is applied"),
		ScriptClass->GetMetaData(TEXT("ShortToolTip")),
		FString(TEXT("Rust actor used by the Rureal smoke tests.")));
	TestEqual(
		TEXT("Class config name is applied"),
		ScriptClass->ClassConfigName.ToString(),
		FString(TEXT("RurealTest")));

	if (UFunction* AddToCounter = ScriptClass->FindFunctionByName(TEXT("AddToCounter")))
	{
		TestEqual(
			TEXT("Function parameter default metadata is applied"),
			AddToCounter->GetMetaData(TEXT("CPP_Default_Amount")),
			FString(TEXT("1")));
	}

	FIntProperty* Counter = FindFProperty<FIntProperty>(ScriptClass, TEXT("Counter"));
	if (TestNotNull(TEXT("Counter is reflected"), Counter))
	{
		TestEqual(TEXT("Property category"), Counter->GetMetaData(TEXT("Category")), FString(TEXT("Gameplay")));
		TestEqual(TEXT("Property display name"), Counter->GetMetaData(TEXT("DisplayName")), FString(TEXT("Counter")));
		TestEqual(TEXT("Property clamp"), Counter->GetMetaData(TEXT("ClampMin")), FString(TEXT("0")));
		TestEqual(TEXT("Property keywords"), Counter->GetMetaData(TEXT("Keywords")), FString(TEXT("counter,score")));
	}

	UFunction* StaticProbe = ScriptClass->FindFunctionByName(TEXT("StaticMetadataProbe"));
	if (TestNotNull(TEXT("StaticMetadataProbe is generated"), StaticProbe))
	{
		TestTrue(
			TEXT("StaticMetadataProbe is static"),
			StaticProbe->HasAnyFunctionFlags(FUNC_Static));
		TestTrue(
			TEXT("Doc comments become tool tips"),
			StaticProbe->GetMetaData(TEXT("ToolTip")).Contains(TEXT("静态 Blueprint 函数探针")));

		const int32 ParamsSize = FMath::Max<int32>(1, StaticProbe->ParmsSize);
		uint8* Params = static_cast<uint8*>(FMemory_Alloca(ParamsSize));
		StaticProbe->InitializeStruct(Params);

		FIntProperty* ValueParam = FindFProperty<FIntProperty>(StaticProbe, TEXT("Value"));
		FIntProperty* ReturnProperty = FindFProperty<FIntProperty>(StaticProbe, TEXT("ReturnValue"));
		if (ValueParam != nullptr && ReturnProperty != nullptr)
		{
			ValueParam->SetPropertyValue_InContainer(Params, 35);
			ScriptClass->GetDefaultObject()->ProcessEvent(StaticProbe, Params);
			TestEqual(
				TEXT("Static script functions dispatch through the Rust shard"),
				ReturnProperty->GetPropertyValue_InContainer(Params),
				42);
		}

		StaticProbe->DestroyStruct(Params);
	}

	return true;
}

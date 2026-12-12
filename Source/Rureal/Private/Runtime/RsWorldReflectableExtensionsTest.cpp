#include "Misc/AutomationTest.h"

#if WITH_DEV_AUTOMATION_TESTS

#include "Async/RurealAsyncActions.h"
#include "Engine/DeveloperSettings.h"
#include "Extensions/CheatManager/RurealCheatManagerExtension.h"
#include "Extensions/DataAssets/RurealPrimaryDataAsset.h"
#include "Extensions/DeveloperSettings/RurealDeveloperSettings.h"
#include "Extensions/DeveloperSettings/RsSettingsLifecycle.h"
#include "Extensions/Replication/RurealReplicatedObject.h"
#include "GameFramework/CheatManager.h"
#include "Interop/RsInterop.h"
#include "Misc/Guid.h"
#include "Misc/ScopeExit.h"
#include "RsKeyedBinding.h"
#include "Rureal.h"
#include "Runtime/RsRuntimeHost.h"
#include "Subsystems/RurealSubsystems.h"
#include "UObject/Package.h"
#include "UObject/StrongObjectPtr.h"
#include "UObject/UObjectGlobals.h"
#include "UObject/UnrealType.h"

namespace RurealWorldReflectableExtensionsTest
{

// M4-06: 公开可反射扩展的逐项对照（可自动化的部分）。
// 不重复 DataTable、委托、CDO/SCS 等已有回归；这里聚焦开发者设置、主数据
// 资产、Gameplay Tags 以及其余扩展基类的反射表面和拒绝路径。
namespace
{
	using Rureal::Interop::EScriptPropertyFlags;
	using Rureal::Interop::EScriptTypeKind;
	using Rureal::Interop::FRsScriptClassDescriptor;
	using Rureal::Interop::FRsScriptPropertyDescriptor;

	using FGetWorldSubsystem = UObject* (RUREAL_KEYED_CC *)(uint64, const ANSICHAR*);
	using FAddGameplayTag = int32 (RUREAL_KEYED_CC *)(const ANSICHAR*, const ANSICHAR*, ANSICHAR*, int32);
	using FIsGameplayTagValid = bool (RUREAL_KEYED_CC *)(const ANSICHAR*);
	using FIsRegisteredTable = bool (RUREAL_KEYED_CC *)(const ANSICHAR*);
	using FGetStringTableKeys = int32 (RUREAL_KEYED_CC *)(const ANSICHAR*, ANSICHAR*, int32);
	using FDoesPrimaryAssetExist = bool (RUREAL_KEYED_CC *)(const ANSICHAR*, const ANSICHAR*);
	using FDoesDataTableRowExist = bool (RUREAL_KEYED_CC *)(uint64, const ANSICHAR*);
	using FGetDataTableRowNames = int32 (RUREAL_KEYED_CC *)(uint64, ANSICHAR*, int32);

	template <typename T>
	T ResolveBinding(const ANSICHAR* Binder, const ANSICHAR* Key)
	{
		return reinterpret_cast<T>(FRsBindsRegistry::GetBoundFunction(Binder, Key,
			GetRurealFunctionSize(static_cast<T>(nullptr))));
	}

	struct FClassFixture
	{
		explicit FClassFixture(const FString& InClassName, const FString& BasePath)
			: ClassNameUtf8(*InClassName)
			, BasePathUtf8(*BasePath)
		{
			Descriptor.AbiVersion = Rureal::Interop::ScriptAbiVersion;
			Descriptor.Size = sizeof(Descriptor);
			Descriptor.ClassName = ClassNameUtf8.Get();
			Descriptor.BaseClassPath = BasePathUtf8.Get();
			Descriptor.ConfigName = "Game";
		}

		void AddProperty(const ANSICHAR* Name, EScriptTypeKind Kind, uint32 Flags = 0, double DefaultValue = 0.0)
		{
			FRsScriptPropertyDescriptor Property;
			Property.Name = Name;
			Property.Kind = static_cast<uint32>(Kind);
			Property.Flags = Flags;
			Property.DefaultValue = DefaultValue;
			Properties.Add(Property);
		}

		void Finish()
		{
			Descriptor.Properties = Properties.GetData();
			Descriptor.PropertyCount = Properties.Num();
		}

		FRsScriptClassDescriptor Descriptor = {};
		TArray<FRsScriptPropertyDescriptor> Properties;
		FTCHARToUTF8 ClassNameUtf8;
		FTCHARToUTF8 BasePathUtf8;
	};

	bool HasReflectedEvent(UClass* Class, const TCHAR* FunctionName, uint32 ExpectedInvokeFlags)
	{
		UFunction* Function = Class != nullptr ? Class->FindFunctionByName(FunctionName) : nullptr;
		return Function != nullptr
			&& (Function->FunctionFlags & ExpectedInvokeFlags) == ExpectedInvokeFlags;
	}
}

IMPLEMENT_SIMPLE_AUTOMATION_TEST(
	FRsReflectableExtensionMatrixTest,
	"Rureal.Runtime.ReflectableExtensionMatrix",
	EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

bool FRsReflectableExtensionMatrixTest::RunTest(const FString& Parameters)
{
	(void)Parameters;
	FRurealRuntimeHost& Host = FRurealModule::Get().GetRuntimeHost();

	// 1. Reflected surface of every "derive from this base" extension.
	UClass* const DataAssetBase = URurealPrimaryDataAsset::StaticClass();
	UClass* const SettingsBase = URurealDeveloperSettings::StaticClass();
	UClass* const ReplicatedBase = URurealReplicatedObject::StaticClass();
	UClass* const CheatExtensionBase = URurealCheatManagerExtension::StaticClass();

	TestTrue(TEXT("The primary data asset base derives from UPrimaryDataAsset"),
		DataAssetBase->IsChildOf(UPrimaryDataAsset::StaticClass()));
	TestNotNull(TEXT("The primary data asset base reflects AssetName"),
		FindFProperty<FNameProperty>(DataAssetBase, TEXT("AssetName")));
	TestTrue(TEXT("The developer settings base derives from UDeveloperSettings"),
		SettingsBase->IsChildOf(UDeveloperSettings::StaticClass()));
	TestTrue(TEXT("The replicated object base derives from UObject"),
		ReplicatedBase->IsChildOf(UObject::StaticClass()));
	TestNotNull(TEXT("The replicated object base reflects ReplicationState"),
		FindFProperty<FProperty>(ReplicatedBase, TEXT("ReplicationState")));
	TestNotNull(TEXT("The replicated object base reflects DestroyObject"),
		ReplicatedBase->FindFunctionByName(TEXT("DestroyObject")));
	TestNotNull(TEXT("The replicated object base reflects GetOwningActor"),
		ReplicatedBase->FindFunctionByName(TEXT("GetOwningActor")));
	TestTrue(TEXT("The cheat manager extension base derives from UCheatManagerExtension"),
		CheatExtensionBase->IsChildOf(UCheatManagerExtension::StaticClass()));

	struct FSubsystemSurface
	{
		const TCHAR* Label;
		UClass* Class;
	};
	const FSubsystemSurface SubsystemBases[] =
	{
		{TEXT("engine subsystem"), URurealEngineSubsystem::StaticClass()},
		{TEXT("game instance subsystem"), URurealGameInstanceSubsystem::StaticClass()},
		{TEXT("local player subsystem"), URurealLocalPlayerSubsystem::StaticClass()},
		{TEXT("world subsystem"), URurealWorldSubsystem::StaticClass()},
	};
	for (const FSubsystemSurface& Surface : SubsystemBases)
	{
		TestTrue(*FString::Printf(TEXT("The %s base is abstract"), Surface.Label),
			Surface.Class->HasAnyClassFlags(CLASS_Abstract));
		TestNotNull(*FString::Printf(TEXT("The %s base reflects ReceiveInitialize"), Surface.Label),
			Surface.Class->FindFunctionByName(TEXT("ReceiveInitialize")));
		TestNotNull(*FString::Printf(TEXT("The %s base reflects ReceiveDeinitialize"), Surface.Label),
			Surface.Class->FindFunctionByName(TEXT("ReceiveDeinitialize")));
		TestNotNull(*FString::Printf(TEXT("The %s base reflects ReceiveTick"), Surface.Label),
			Surface.Class->FindFunctionByName(TEXT("ReceiveTick")));
		TestNotNull(*FString::Printf(TEXT("The %s base reflects bIsTickable"), Surface.Label),
			FindFProperty<FBoolProperty>(Surface.Class, TEXT("bIsTickable")));
	}

	constexpr uint32 ImplementableEvent = FUNC_BlueprintEvent | FUNC_Event;
	TestTrue(TEXT("The async action base reflects the ReceiveActivate event"),
		HasReflectedEvent(URurealAsyncActionBase::StaticClass(), TEXT("ReceiveActivate"), ImplementableEvent));
	TestTrue(TEXT("The cancellable async base reflects the ReceiveActivate event"),
		HasReflectedEvent(URurealCancellableAsyncAction::StaticClass(), TEXT("ReceiveActivate"), ImplementableEvent));
	TestTrue(TEXT("The cancellable async base reflects the ReceiveCancel event"),
		HasReflectedEvent(URurealCancellableAsyncAction::StaticClass(), TEXT("ReceiveCancel"), ImplementableEvent));

	// 2. A script data asset keeps the class-level PrimaryAssetId contract and the
	//    reflected AssetName property.
	const FString DataAssetClassName = FString::Printf(TEXT("URurealDataAssetProbe%s"),
		*FGuid::NewGuid().ToString(EGuidFormats::Digits));
	FClassFixture DataAssetFixture(DataAssetClassName, DataAssetBase->GetPathName());
	DataAssetFixture.Finish();
	if (!TestTrue(TEXT("A script primary data asset class registers"),
		Host.RegisterScriptClass(&DataAssetFixture.Descriptor)))
	{
		return false;
	}
	URsClass* const DataAssetClass = Host.FindScriptClass(FName(*DataAssetClassName));
	if (!TestNotNull(TEXT("The script primary data asset class is published"), DataAssetClass)
		|| !TestTrue(TEXT("The script primary data asset is concrete and derives from the base"),
			DataAssetClass->IsChildOf(URurealPrimaryDataAsset::StaticClass())
			&& !DataAssetClass->HasAnyClassFlags(CLASS_Abstract)))
	{
		return false;
	}

	FNameProperty* const AssetNameProperty = FindFProperty<FNameProperty>(DataAssetClass, TEXT("AssetName"));
	if (!TestNotNull(TEXT("The script data asset inherits the reflected AssetName property"), AssetNameProperty))
	{
		return false;
	}
	UObject* const DataAssetDefault = DataAssetClass->GetDefaultObject();
	const FName FixtureAssetName(TEXT("RurealM406Asset"));
	AssetNameProperty->SetPropertyValue_InContainer(DataAssetDefault, FixtureAssetName);
	UPrimaryDataAsset* const TypedDefault = Cast<UPrimaryDataAsset>(DataAssetDefault);
	if (!TestNotNull(TEXT("The script data asset default object is a primary data asset"), TypedDefault))
	{
		return false;
	}
	const FPrimaryAssetId DefaultId = TypedDefault->GetPrimaryAssetId();
	TestEqual(TEXT("The data asset type comes from the reflected AssetName"),
		DefaultId.PrimaryAssetType.ToString(), FixtureAssetName.ToString());
	TestEqual(TEXT("The data asset name is the script class default object name"),
		DefaultId.PrimaryAssetName, DataAssetDefault->GetFName());

	TStrongObjectPtr<URurealPrimaryDataAsset> DataAssetInstance(
		NewObject<URurealPrimaryDataAsset>(GetTransientPackage(), DataAssetClass));
	if (TestNotNull(TEXT("The script data asset can be instantiated"), DataAssetInstance.Get()))
	{
		AssetNameProperty->SetPropertyValue_InContainer(DataAssetInstance.Get(), FixtureAssetName);
		TestEqual(TEXT("An instance returns the same reflected primary asset type"),
			DataAssetInstance->GetPrimaryAssetId().PrimaryAssetType.ToString(), FixtureAssetName.ToString());
	}

	// 3. A script developer settings class is concrete, keeps its own config name,
	//    and does not opt into engine auto-registration.
	const FString SettingsClassName = FString::Printf(TEXT("URurealSettingsProbe%s"),
		*FGuid::NewGuid().ToString(EGuidFormats::Digits));
	FClassFixture SettingsFixture(SettingsClassName, SettingsBase->GetPathName());
	SettingsFixture.AddProperty("ProbeValue", EScriptTypeKind::Int32,
		static_cast<uint32>(EScriptPropertyFlags::Edit), 7.0);
	SettingsFixture.Finish();
	if (!TestTrue(TEXT("A script developer settings class registers"),
		Host.RegisterScriptClass(&SettingsFixture.Descriptor)))
	{
		return false;
	}
	URsClass* const SettingsClass = Host.FindScriptClass(FName(*SettingsClassName));
	ON_SCOPE_EXIT { Rureal::Extensions::UnregisterScriptExtensions(SettingsClass); };
	if (!TestNotNull(TEXT("The script developer settings class is published"), SettingsClass)
		|| !TestTrue(TEXT("The script developer settings class is concrete"),
			SettingsClass->IsChildOf(URurealDeveloperSettings::StaticClass())
			&& !SettingsClass->HasAnyClassFlags(CLASS_Abstract)))
	{
		return false;
	}

	UDeveloperSettings* const SettingsDefault = Cast<UDeveloperSettings>(SettingsClass->GetDefaultObject());
	FIntProperty* const ProbeValue = FindFProperty<FIntProperty>(SettingsClass, TEXT("ProbeValue"));
	if (!TestNotNull(TEXT("The script developer settings default object is a developer settings object"),
			SettingsDefault)
		|| !TestNotNull(TEXT("The declared settings property is reflected"), ProbeValue))
	{
		return false;
	}
	TestEqual(TEXT("The declared settings default value reached the CDO"),
		ProbeValue->GetPropertyValue_InContainer(SettingsDefault), 7);
	TestEqual(TEXT("The settings section name defaults to the script class name"),
		SettingsDefault->GetSectionName(), SettingsClass->GetFName());
	TestEqual(TEXT("The script settings class keeps the declared config name"),
		SettingsClass->ClassConfigName, FName(TEXT("Game")));
#if WITH_EDITOR
	TestFalse(TEXT("Script developer settings do not auto-register an engine page"),
		SettingsDefault->SupportsAutoRegistration());
#endif

	// 4. Gameplay Tags runtime extension: a new tag becomes valid and round-trips
	//    its normalized name; duplicate registration is idempotent and null input is
	//    rejected without touching the manager.
	const FAddGameplayTag AddTag = ResolveBinding<FAddGameplayTag>("Bind_URurealGameplayTags",
		"Bind_URurealGameplayTags_AddTag_v1_i32_utf8_utf8_utf8out_i32_c64");
	const FIsGameplayTagValid IsTagValid = ResolveBinding<FIsGameplayTagValid>("Bind_URurealGameplayTags",
		"Bind_URurealGameplayTags_IsTagValid_v1_bool_utf8_c64");
	if (!TestTrue(TEXT("The gameplay tag bindings are registered"),
		AddTag != nullptr && IsTagValid != nullptr))
	{
		return false;
	}

	const FString TagName = FString::Printf(TEXT("Rureal.Tests.M406.%s"),
		*FGuid::NewGuid().ToString(EGuidFormats::Digits));
	const FTCHARToUTF8 TagNameUtf8(*TagName);
	const FTCHARToUTF8 CommentUtf8(TEXT("M4-06 reflectable extension matrix"));
	ANSICHAR TagOutput[256] = {};
	TestFalse(TEXT("The gameplay tag is invalid before registration"), IsTagValid(TagNameUtf8.Get()));
	const int32 FirstLength = AddTag(TagNameUtf8.Get(), CommentUtf8.Get(), TagOutput,
		static_cast<int32>(UE_ARRAY_COUNT(TagOutput)));
	TestTrue(TEXT("Registering the gameplay tag returns a name"), FirstLength > 0);
	TestTrue(TEXT("The registered gameplay tag round-trips its name"),
		FString(UTF8_TO_TCHAR(TagOutput)).Equals(TagName, ESearchCase::IgnoreCase));
	TestTrue(TEXT("The gameplay tag is valid after registration"), IsTagValid(TagNameUtf8.Get()));
	const int32 SecondLength = AddTag(TagNameUtf8.Get(), CommentUtf8.Get(), TagOutput,
		static_cast<int32>(UE_ARRAY_COUNT(TagOutput)));
	TestEqual(TEXT("Re-registering the same gameplay tag is idempotent"), SecondLength, FirstLength);
	TestEqual(TEXT("A null gameplay tag name is rejected"), AddTag(nullptr, nullptr, TagOutput, 0), -1);

	// 5. Extension accessors reject missing lookups instead of returning fabricated
	//    objects. Positive DataTable/subsystem cases live in their own fixtures.
	const FGetWorldSubsystem GetWorldSubsystem = ResolveBinding<FGetWorldSubsystem>("Bind_URurealSubsystem",
		"Bind_URurealSubsystem_GetWorldSubsystem_v1_object_u64_utf8_c64");
	const FIsRegisteredTable IsRegisteredTable = ResolveBinding<FIsRegisteredTable>("Bind_URurealStringTable",
		"Bind_URurealStringTable_IsRegisteredTable_v1_bool_utf8_c64");
	const FGetStringTableKeys GetStringTableKeys = ResolveBinding<FGetStringTableKeys>("Bind_URurealStringTable",
		"Bind_URurealStringTable_GetKeys_v1_i32_utf8_utf8out_i32_c64");
	const FDoesPrimaryAssetExist DoesPrimaryAssetExist = ResolveBinding<FDoesPrimaryAssetExist>(
		"Bind_URurealAssetManager",
		"Bind_URurealAssetManager_DoesPrimaryAssetExist_v1_bool_utf8_utf8_c64");
	const FDoesDataTableRowExist DoesDataTableRowExist = ResolveBinding<FDoesDataTableRowExist>(
		"Bind_URurealDataTable", "Bind_URurealDataTable_DoesRowExist_v1_bool_u64_utf8_c64");
	const FGetDataTableRowNames GetDataTableRowNames = ResolveBinding<FGetDataTableRowNames>(
		"Bind_URurealDataTable", "Bind_URurealDataTable_GetRowNames_v1_i32_u64_utf8out_i32_c64");
	if (!TestTrue(TEXT("The extension lookup bindings are registered"),
		GetWorldSubsystem != nullptr && IsRegisteredTable != nullptr
			&& GetStringTableKeys != nullptr
			&& DoesPrimaryAssetExist != nullptr && DoesDataTableRowExist != nullptr
			&& GetDataTableRowNames != nullptr))
	{
		return false;
	}

	constexpr ANSICHAR MissingExtensionPath[] = "/Script/Rureal.NoSuchExtensionFixture";
	TestNull(TEXT("An unknown world subsystem class resolves to null"),
		GetWorldSubsystem(0, MissingExtensionPath));

	const FString MissingTable = FString::Printf(TEXT("RurealM406MissingTable%s"),
		*FGuid::NewGuid().ToString(EGuidFormats::Digits));
	const FTCHARToUTF8 MissingTableUtf8(*MissingTable);
	ANSICHAR TableOutput[64] = {};
	TestFalse(TEXT("An unregistered string table is not reported as registered"),
		IsRegisteredTable(MissingTableUtf8.Get()));
	TestEqual(TEXT("An unregistered string table reports no keys"),
		GetStringTableKeys(MissingTableUtf8.Get(), TableOutput,
			static_cast<int32>(UE_ARRAY_COUNT(TableOutput))), -1);
	TestFalse(TEXT("An unknown primary asset type does not exist"),
		DoesPrimaryAssetExist("RurealM406NoSuchType", "NoSuchAsset"));
	TestFalse(TEXT("A null data table has no rows"), DoesDataTableRowExist(0, "Missing"));
	TestEqual(TEXT("A null data table reports no row names"),
		GetDataTableRowNames(0, TableOutput, static_cast<int32>(UE_ARRAY_COUNT(TableOutput))), -1);
	return true;
}

} // namespace RurealWorldReflectableExtensionsTest
#endif // WITH_DEV_AUTOMATION_TESTS

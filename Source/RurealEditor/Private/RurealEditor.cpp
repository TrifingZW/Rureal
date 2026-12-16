#include "RurealEditor.h"

#include "Rureal.h"

#include "Assets/RsAssetTypeAction_ReadOnly.h"
#include "Assets/RsAssetTypeActions.h"
#include "Commands/RsEditorCommands.h"
#include "Commands/RsEditorToolbar.h"
#include "Compiler/RsBlueprintCompiler.h"
#include "Compiler/RsCompilerContext.h"
#include "Customization/RsBlueprintEditorCustomization.h"
#include "Customization/RsSubobjectEditorCustomization.h"
#include "Diagnostics/RsBenchmark.h"
#include "Diagnostics/RsBlueprintSmoke.h"
#include "Diagnostics/RsPIESmoke.h"
#include "Extensions/RsSettingsRegistration.h"
#include "HotReload/RsHotReload.h"
#include "Navigation/RsSourceCodeNavigation.h"
#include "RsPaths.h"
#include "Runtime/RsRuntimeHost.h"
#include "Settings/RsRurealEditorSettings.h"
#include "Types/RsBlueprint.h"
#include "Types/RsEnum.h"
#include "Types/RsScriptStruct.h"
#include "Engine/Blueprint.h"
#include "Engine/BlueprintGeneratedClass.h"
#include "Engine/InheritableComponentHandler.h"
#include "Engine/SCS_Node.h"
#include "Engine/SimpleConstructionScript.h"
#include "FileHelpers.h"
#include "Misc/PackageName.h"
#include "UObject/SavePackage.h"
#include "Templates/RsPluginTemplateDescription.h"
#include "Wizard/RsModuleWizard.h"
#include "Wizard/RsTypeWizard.h"

#include "Editor.h"
#include "AssetToolsModule.h"
#include "HAL/IConsoleManager.h"
#include "HAL/PlatformProcess.h"
#include "Interfaces/IPluginManager.h"
#include "IPluginBrowser.h"
#include "ISettingsModule.h"
#include "BlueprintActionDatabase.h"
#include "BlueprintEditorModule.h"
#include "KismetCompiler.h"
#include "KismetCompilerModule.h"
#include "LevelEditor.h"
#include "Misc/CoreDelegates.h"
#include "Misc/Paths.h"
#include "SClassViewer.h"
#include "SourceCodeNavigation.h"
#include "ToolMenu.h"
#include "ToolMenuSection.h"
#include "ToolMenus.h"

DEFINE_LOG_CATEGORY(LogRurealEditor);

namespace
{
	void OpenRustWorkspaceFolder()
	{
		const FString RustDir = FPaths::Combine(FPaths::ProjectDir(), TEXT("Rust"));
		FPlatformProcess::ExploreFolder(
			*(FPaths::DirectoryExists(RustDir) ? RustDir : RsPaths::GetPluginRustDir()));
	}


	void OpenRurealSettings()
	{
		if (ISettingsModule* Settings = FModuleManager::GetModulePtr<ISettingsModule>(TEXT("Settings")))
		{
			if (const URsRurealEditorSettings* Defaults = GetDefault<URsRurealEditorSettings>())
			{
				Settings->ShowViewer(Defaults->GetContainerName(), Defaults->GetCategoryName(), Defaults->GetSectionName());
			}
		}
	}

	void OpenRurealDocumentation()
	{
		FString ReadmePath;
		if (const TSharedPtr<IPlugin> Plugin = IPluginManager::Get().FindPlugin(TEXT("Rureal")))
		{
			ReadmePath = FPaths::Combine(Plugin->GetBaseDir(), TEXT("README.md"));
		}

		if (ReadmePath.IsEmpty() || !FPaths::FileExists(ReadmePath))
		{
			ReadmePath = FPaths::Combine(
				FPaths::ProjectPluginsDir(),
				TEXT("Rureal"),
				TEXT("README.md"));
		}

		if (FPaths::FileExists(ReadmePath))
		{
			FPlatformProcess::LaunchFileInDefaultExternalApplication(*ReadmePath);
		}
		else
		{
			UE_LOG(LogRurealEditor, Warning, TEXT("Rureal README not found."));
		}
	}
}

static void RurealMigrateScsOverride()
{
	UBlueprint* Blueprint = LoadObject<UBlueprint>(nullptr, TEXT("/Game/BP_Test.BP_Test"));
	UBlueprintGeneratedClass* Child = Blueprint != nullptr
		? Cast<UBlueprintGeneratedClass>(Blueprint->GeneratedClass) : nullptr;
	UBlueprintGeneratedClass* Parent = Child != nullptr
		? Cast<UBlueprintGeneratedClass>(Child->GetSuperClass()) : nullptr;
	USimpleConstructionScript* ParentScs = Parent != nullptr ? Parent->SimpleConstructionScript : nullptr;
	if (Blueprint == nullptr || Child == nullptr || ParentScs == nullptr)
	{
		UE_LOG(LogRurealEditor, Error, TEXT("rureal.MigrateScsOverride: missing BP_Test, generated class, or parent SCS."));
		return;
	}

	USCS_Node* MeshNode = nullptr;
	for (USCS_Node* Node : ParentScs->GetAllNodes())
	{
		if (Node != nullptr && Node->GetVariableName() == TEXT("mesh"))
		{
			MeshNode = Node;
			break;
		}
	}
	UInheritableComponentHandler* Handler = Child->GetInheritableComponentHandler(false);
	if (MeshNode == nullptr || Handler == nullptr)
	{
		UE_LOG(LogRurealEditor, Error, TEXT("rureal.MigrateScsOverride: mesh SCS node or child override handler not found."));
		return;
	}

	int32 Rewritten = 0;
	for (auto It = Handler->CreateRecordIterator(); It; ++It)
	{
		if (It->ComponentKey.GetComponentOwner() == Parent)
		{
			It->ComponentKey = FComponentKey(MeshNode);
			++Rewritten;
		}
	}
	if (Rewritten == 0)
	{
		UActorComponent* Template = Handler->CreateOverridenComponentTemplate(FComponentKey(MeshNode));
		if (Template != nullptr)
		{
			++Rewritten;
		}
	}
	Handler->Modify();
	Blueprint->Modify();
	UPackage* Package = Blueprint->GetOutermost();
	Package->MarkPackageDirty();
	const FString Filename = FPackageName::LongPackageNameToFilename(
		Package->GetName(), FPackageName::GetAssetPackageExtension());
	FSavePackageArgs SaveArgs;
	SaveArgs.TopLevelFlags = RF_Public | RF_Standalone;
	const bool bSaved = UPackage::SavePackage(Package, Blueprint, *Filename, SaveArgs);
	UE_LOG(LogRurealEditor, Display, TEXT("rureal.MigrateScsOverride: rewritten=%d saved=%d stable=%s"),
		Rewritten, bSaved ? 1 : 0, *MeshNode->VariableGuid.ToString(EGuidFormats::DigitsLower));
}

void FRurealEditorModule::StartupModule()
{
	ConsoleCommands.Emplace(MakeUnique<FAutoConsoleCommand>(
		TEXT("rureal.MigrateScsOverride"),
		TEXT("Rewrites /Game/BP_Test inherited SCS component keys to the current parent node identity and saves the asset."),
		FConsoleCommandDelegate::CreateStatic(&RurealMigrateScsOverride)));

	ConsoleCommands.Emplace(MakeUnique<FAutoConsoleCommand>(
		TEXT("rureal.TestBlueprintSubclass"),
		TEXT("Creates, compiles and exercises a Blueprint subclass of the Rust test actor, then exits."),
		FConsoleCommandDelegate::CreateStatic(&RurealRunBlueprintSubclassSmokeTest)));

	ConsoleCommands.Emplace(MakeUnique<FAutoConsoleCommand>(
		TEXT("rureal.TestOwnedBlueprintCompiler"),
		TEXT("Compiles the Rust class owner Blueprint and verifies the generated class survives intact, then exits."),
		FConsoleCommandDelegate::CreateStatic(&RurealRunOwnedBlueprintCompilerSmokeTest)));

	ConsoleCommands.Emplace(MakeUnique<FAutoConsoleCommand>(
		TEXT("rureal.TestMetadata"),
		TEXT("Verifies default editor metadata on generated script types and members, then exits."),
		FConsoleCommandDelegate::CreateStatic(&RurealRunMetadataSmokeTest)));

	ConsoleCommands.Emplace(MakeUnique<FAutoConsoleCommand>(
		TEXT("rureal.HotReload"),
		TEXT("Unloads, re-stages and reloads Rust modules, then recompiles Blueprint subclasses. PIE or live script instances refuse the request."),
		FConsoleCommandDelegate::CreateStatic(&RurealRequestHotReload)));

	ConsoleCommands.Emplace(MakeUnique<FAutoConsoleCommand>(
		TEXT("rureal.RecompileBlueprints"),
		TEXT("Recompiles Blueprint subclasses of registered script classes."),
		FConsoleCommandDelegate::CreateLambda([]() { RurealRecompileBlueprints(false); })));

	ConsoleCommands.Emplace(MakeUnique<FAutoConsoleCommand>(
		TEXT("rureal.StressHotReload"),
		TEXT("Runs 20 hot reload rounds and logs module/instance counters."),
		FConsoleCommandDelegate::CreateStatic(&RurealStressHotReload)));

	ConsoleCommands.Emplace(MakeUnique<FAutoConsoleCommand>(
		TEXT("rureal.BenchmarkScriptStacks"),
		TEXT("Measures cold layout resolution and hot dispatch for available native, Rust, UnrealSharp and Blueprint fixtures. Writes Saved/Rureal/Benchmark.md (Markdown) and Saved/Rureal/Benchmark.tsv (TSV)."),
		FConsoleCommandDelegate::CreateStatic(&RurealRunStackBenchmark)));

	ConsoleCommands.Emplace(MakeUnique<FAutoConsoleCommand>(
		TEXT("rureal.TestPIE"),
		TEXT("Dedicated -unattended -NoWrite -ExecCmds=\"rureal.TestPIE\" only: validates actor and subsystem dispatch through PIE shutdown, then exits."),
		FConsoleCommandDelegate::CreateStatic(&RurealRunPIESmokeTest)));

	ConsoleCommands.Emplace(MakeUnique<FAutoConsoleCommand>(
		TEXT("rureal.CreatePersistentBlueprint"),
		TEXT("Creates and saves a Blueprint subclass asset for the persistence probe."),
		FConsoleCommandDelegate::CreateStatic(&RurealCreatePersistentBlueprint)));

	ConsoleCommands.Emplace(MakeUnique<FAutoConsoleCommand>(
		TEXT("rureal.VerifyPersistentBlueprint"),
		TEXT("Loads the saved Blueprint subclass and validates its script parent."),
		FConsoleCommandDelegate::CreateStatic(&RurealVerifyPersistentBlueprint)));

	ConsoleCommands.Emplace(MakeUnique<FAutoConsoleCommand>(
		TEXT("rureal.GenerateBindings"),
		TEXT("Regenerates Rust engine bindings from the UHT reflection JSON."),
		FConsoleCommandDelegate::CreateLambda([]() { RurealGenerateBindings(); })));

	ConsoleCommands.Emplace(MakeUnique<FAutoConsoleCommand>(
		TEXT("rureal.OpenRustWorkspace"),
		TEXT("Opens the project Rust workspace in the platform file browser."),
		FConsoleCommandDelegate::CreateStatic(&OpenRustWorkspaceFolder)));

	RegisterAssetTypeActions();

	FKismetCompilerContext::RegisterCompilerForBP(
		URsBlueprint::StaticClass(),
		[](UBlueprint* InBlueprint, FCompilerResultsLog& InMessageLog, const FKismetCompilerOptions& InCompileOptions)
		{
			return MakeShared<FRsCompilerContext>(
				CastChecked<URsBlueprint>(InBlueprint),
				InMessageLog,
				InCompileOptions);
		});

	BlueprintCompiler = MakeUnique<FRsBlueprintCompiler>();
	if (IKismetCompilerInterface* KismetCompilerModule =
		FModuleManager::GetModulePtr<IKismetCompilerInterface>(TEXT("KismetCompiler")))
	{
		KismetCompilerModule->GetCompilers().Add(BlueprintCompiler.Get());
	}

	SourceCodeNavigation = MakeShared<FRsSourceCodeNavigation>();
	FSourceCodeNavigation::AddNavigationHandler(SourceCodeNavigation.Get());

	RegisterCommands();
	RegisterToolbar();
	RegisterPluginTemplates();

	if (FRurealModule* RurealModule = FModuleManager::GetModulePtr<FRurealModule>(TEXT("Rureal")))
	{
		Rureal::Settings::Startup(RurealModule->GetRuntimeHost());
		ActionDatabaseRefreshHandle = RurealModule->GetRuntimeHost().OnScriptClassRegistered.AddLambda(
			[](UClass* RegisteredClass)
			{
				if (RegisteredClass != nullptr)
				{
					FBlueprintActionDatabase::Get().RefreshClassActions(RegisteredClass);
					SClassViewer::RequestPopulateClassHierarchy();
					RurealRefreshPlacementMode();
				}
			});
	}

	if (GEditor != nullptr && !IsRunningCommandlet())
	{
		RegisterEditorCustomizations();
	}
	else
	{
		PostEngineInitHandle = FCoreDelegates::GetOnPostEngineInit().AddRaw(
			this,
			&FRurealEditorModule::RegisterEditorCustomizations);
	}

	UToolMenus::RegisterStartupCallback(FSimpleMulticastDelegate::FDelegate::CreateLambda([]()
	{
		const FToolMenuOwnerScoped OwnerScoped(FName(TEXT("RurealEditor")));
		UToolMenu* ToolsMenu = UToolMenus::Get()->ExtendMenu(TEXT("LevelEditor.MainMenu.Tools"));
		FToolMenuSection& Section = ToolsMenu->FindOrAddSection(
			"Rureal",
			FText::FromString(TEXT("Rureal")));

		Section.AddMenuEntry(
			"RurealCompileAndReload",
			FText::FromString(TEXT("Compile and Reload Rust")),
			FText::FromString(TEXT("Rebuilds the Rust module with cargo and reloads script types.")),
			FSlateIcon(),
			FUIAction(FExecuteAction::CreateLambda([]() { RurealRequestHotReload(); })));

		Section.AddMenuEntry(
			"RurealCreateModule",
			FText::FromString(TEXT("Create Rust Module...")),
			FText::FromString(TEXT("Creates a new Rust script module in the project Rust directory.")),
			FSlateIcon(),
			FUIAction(FExecuteAction::CreateLambda([]()
			{
				FRsModuleWizard::Open([](const FString&)
				{
					RurealRequestHotReload();
				});
			})));

		Section.AddMenuEntry(
			"RurealCreateType",
			FText::FromString(TEXT("Create Rust Type...")),
			FText::FromString(TEXT("Creates a Rust script type in an existing module.")),
			FSlateIcon(),
			FUIAction(FExecuteAction::CreateLambda([]()
			{
				FRsTypeWizard::Open([](const FString&)
				{
					RurealRequestHotReload();
				});
			})));

		Section.AddMenuEntry(
			"RurealGenerateBindings",
			FText::FromString(TEXT("Regenerate Engine Bindings")),
			FText::FromString(TEXT("Runs cargo xtask generate for the engine reflection JSON.")),
			FSlateIcon(),
			FUIAction(FExecuteAction::CreateLambda([]() { RurealGenerateBindings(); })));

		Section.AddMenuEntry(
			"RurealOpenWorkspace",
			FText::FromString(TEXT("Open Rust Workspace")),
			FText::FromString(TEXT("Opens the project or plugin Rust directory.")),
			FSlateIcon(),
			FUIAction(FExecuteAction::CreateStatic(&OpenRustWorkspaceFolder)));

		Section.AddMenuEntry(
			"RurealOpenSettings",
			FText::FromString(TEXT("Open Rureal Settings")),
			FText::FromString(TEXT("Opens the Rureal editor settings.")),
			FSlateIcon(),
			FUIAction(FExecuteAction::CreateStatic(&OpenRurealSettings)));

		Section.AddMenuEntry(
			"RurealOpenDocumentation",
			FText::FromString(TEXT("Open Rureal Documentation")),
			FText::FromString(TEXT("Opens the local Rureal README.")),
			FSlateIcon(),
			FUIAction(FExecuteAction::CreateStatic(&OpenRurealDocumentation)));
	}));
}

void FRurealEditorModule::ShutdownModule()
{
	RurealDetachPIESmokeTest();
	Rureal::Settings::Shutdown();
	if (PostEngineInitHandle.IsValid())
	{
		FCoreDelegates::GetOnPostEngineInit().Remove(PostEngineInitHandle);
		PostEngineInitHandle.Reset();
	}

	if (ActionDatabaseRefreshHandle.IsValid())
	{
		if (FRurealModule* RurealModule = FModuleManager::GetModulePtr<FRurealModule>(TEXT("Rureal")))
		{
			RurealModule->GetRuntimeHost().OnScriptClassRegistered.Remove(ActionDatabaseRefreshHandle);
		}
		ActionDatabaseRefreshHandle.Reset();
	}

	if (SubobjectEditorCustomization.IsValid())
	{
		if (FBlueprintEditorModule* BlueprintEditorModule =
			FModuleManager::GetModulePtr<FBlueprintEditorModule>(TEXT("Kismet")))
		{
			BlueprintEditorModule->RemoveCustomization(SubobjectEditorCustomization);
		}
	}
	BlueprintEditorCustomization.Reset();
	SubobjectEditorCustomization.Reset();

	if (SourceCodeNavigation.IsValid())
	{
		FSourceCodeNavigation::RemoveNavigationHandler(SourceCodeNavigation.Get());
		SourceCodeNavigation.Reset();
	}

	FRsEditorToolbar::Unregister();
	FRsEditorCommands::Unregister();
	EditorCommandList.Reset();
	UnregisterPluginTemplates();

	if (BlueprintCompiler.IsValid())
	{
		if (IKismetCompilerInterface* KismetCompilerModule =
			FModuleManager::GetModulePtr<IKismetCompilerInterface>(TEXT("KismetCompiler")))
		{
			KismetCompilerModule->GetCompilers().Remove(BlueprintCompiler.Get());
		}
		BlueprintCompiler.Reset();
	}

	UnregisterAssetTypeActions();

	if (UToolMenus* ToolMenus = UToolMenus::TryGet())
	{
		ToolMenus->UnregisterOwnerByName(FName(TEXT("RurealEditor")));
	}

	ConsoleCommands.Reset();
}

void FRurealEditorModule::RegisterCommands()
{
	FRsEditorCommands::Register();

	const FRsEditorCommands& Commands = FRsEditorCommands::Get();
	EditorCommandList = MakeShared<FUICommandList>();
	EditorCommandList->MapAction(
		Commands.CompileAndReload,
		FExecuteAction::CreateRaw(this, &FRurealEditorModule::OnCompileAndReload));

	EditorCommandList->MapAction(
		Commands.CreateRustModule,
		FExecuteAction::CreateRaw(this, &FRurealEditorModule::OnCreateRustModule));
	EditorCommandList->MapAction(
		Commands.CreateRustType,
		FExecuteAction::CreateRaw(this, &FRurealEditorModule::OnCreateRustType));
	EditorCommandList->MapAction(
		Commands.GenerateBindings,
		FExecuteAction::CreateRaw(this, &FRurealEditorModule::OnGenerateBindings));
	EditorCommandList->MapAction(
		Commands.OpenRustWorkspace,
		FExecuteAction::CreateRaw(this, &FRurealEditorModule::OnOpenRustWorkspace));
	EditorCommandList->MapAction(
		Commands.OpenSettings,
		FExecuteAction::CreateRaw(this, &FRurealEditorModule::OnOpenSettings));
	EditorCommandList->MapAction(
		Commands.OpenDocumentation,
		FExecuteAction::CreateRaw(this, &FRurealEditorModule::OnOpenDocumentation));

	FLevelEditorModule& LevelEditorModule = FModuleManager::LoadModuleChecked<FLevelEditorModule>(TEXT("LevelEditor"));
	LevelEditorModule.GetGlobalLevelEditorActions()->Append(EditorCommandList.ToSharedRef());
}

void FRurealEditorModule::RegisterToolbar()
{
	FRsEditorToolbar::Register(EditorCommandList.ToSharedRef());
}

void FRurealEditorModule::RegisterPluginTemplates()
{
	const TSharedPtr<IPlugin> Plugin = IPluginManager::Get().FindPlugin(TEXT("Rureal"));
	if (!Plugin.IsValid())
	{
		return;
	}

	const FString PluginBaseDir = FPaths::ConvertRelativePathToFull(Plugin->GetBaseDir());
	IPluginBrowser& PluginBrowser = IPluginBrowser::Get();

	TSharedRef<FRsPluginTemplateDescription> BlankTemplate = MakeShared<FRsPluginTemplateDescription>(
		FText::FromString(TEXT("C++/Rust Joint")),
		FText::FromString(TEXT("Create a plugin with a minimal C++ module and a Rureal script module.")),
		FPaths::Combine(PluginBaseDir, TEXT("Templates"), TEXT("Blank")),
		true,
		EHostType::Runtime);
	TSharedRef<FRsPluginTemplateDescription> RustOnlyTemplate = MakeShared<FRsPluginTemplateDescription>(
		FText::FromString(TEXT("Rust Only")),
		FText::FromString(TEXT("Create a content-only plugin driven by a Rureal script module.")),
		FPaths::Combine(PluginBaseDir, TEXT("Templates"), TEXT("RustOnly")),
		true,
		EHostType::Runtime);

	PluginBrowser.RegisterPluginTemplate(BlankTemplate);
	PluginBrowser.RegisterPluginTemplate(RustOnlyTemplate);
	PluginTemplates.Add(BlankTemplate);
	PluginTemplates.Add(RustOnlyTemplate);
}

void FRurealEditorModule::UnregisterPluginTemplates()
{
	if (!FModuleManager::Get().IsModuleLoaded(TEXT("PluginBrowser")))
	{
		PluginTemplates.Reset();
		return;
	}

	IPluginBrowser& PluginBrowser = IPluginBrowser::Get();
	for (const TSharedRef<FPluginTemplateDescription>& Template : PluginTemplates)
	{
		PluginBrowser.UnregisterPluginTemplate(Template);
	}
	PluginTemplates.Reset();
}

void FRurealEditorModule::RegisterEditorCustomizations()
{
	if (GEditor == nullptr || IsRunningCommandlet() || SubobjectEditorCustomization.IsValid())
	{
		return;
	}

	SubobjectEditorCustomization = MakeShared<FRsSubobjectEditorCustomization>();
	FBlueprintEditorModule& BlueprintEditorModule =
		FModuleManager::LoadModuleChecked<FBlueprintEditorModule>(TEXT("Kismet"));
	BlueprintEditorModule.AddCustomization(SubobjectEditorCustomization);

	BlueprintEditorCustomization = MakeUnique<FRsBlueprintEditorCustomization>();
}

void FRurealEditorModule::RegisterAssetTypeActions()
{
	FAssetToolsModule& AssetToolsModule =
		FModuleManager::LoadModuleChecked<FAssetToolsModule>(TEXT("AssetTools"));

	AssetTypeActions.Add(MakeShared<FRsAssetTypeActions_Blueprint>());
	AssetTypeActions.Add(MakeShared<FRsAssetTypeAction_ReadOnly>(
		URsEnum::StaticClass(),
		FText::FromString(TEXT("Rust Enum"))));
	AssetTypeActions.Add(MakeShared<FRsAssetTypeAction_ReadOnly>(
		URsScriptStruct::StaticClass(),
		FText::FromString(TEXT("Rust Struct"))));

	for (const TSharedPtr<IAssetTypeActions>& Action : AssetTypeActions)
	{
		AssetToolsModule.Get().RegisterAssetTypeActions(Action.ToSharedRef());
	}
}

void FRurealEditorModule::UnregisterAssetTypeActions()
{
	if (!FModuleManager::Get().IsModuleLoaded(TEXT("AssetTools")))
	{
		AssetTypeActions.Reset();
		return;
	}

	FAssetToolsModule& AssetToolsModule =
		FModuleManager::GetModuleChecked<FAssetToolsModule>(TEXT("AssetTools"));
	for (const TSharedPtr<IAssetTypeActions>& Action : AssetTypeActions)
	{
		AssetToolsModule.Get().UnregisterAssetTypeActions(Action.ToSharedRef());
	}
	AssetTypeActions.Reset();
}

void FRurealEditorModule::OnCompileAndReload()
{
	RurealRequestHotReload();
}

void FRurealEditorModule::OnCreateRustModule()
{
	FRsModuleWizard::Open([](const FString&)
	{
		RurealRequestHotReload();
	});
}

void FRurealEditorModule::OnCreateRustType()
{
	FRsTypeWizard::Open([](const FString&)
	{
		RurealRequestHotReload();
	});
}

void FRurealEditorModule::OnGenerateBindings()
{
	RurealGenerateBindings();
}

void FRurealEditorModule::OnOpenRustWorkspace()
{
	OpenRustWorkspaceFolder();
}

void FRurealEditorModule::OnOpenSettings()
{
	OpenRurealSettings();
}

void FRurealEditorModule::OnOpenDocumentation()
{
	OpenRurealDocumentation();
}

FRurealEditorModule::~FRurealEditorModule() = default;

IMPLEMENT_MODULE(FRurealEditorModule, RurealEditor)

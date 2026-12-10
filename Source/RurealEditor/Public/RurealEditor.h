#pragma once

#include "CoreMinimal.h"
#include "Modules/ModuleManager.h"

DECLARE_LOG_CATEGORY_EXTERN(LogRurealEditor, Log, All);

class FAutoConsoleCommand;
class FRsBlueprintCompiler;
class FRsBlueprintEditorCustomization;
class FRsSourceCodeNavigation;
class FRsSubobjectEditorCustomization;
class FUICommandList;
class IAssetTypeActions;
struct FPluginTemplateDescription;

/** Rureal 编辑器模块。注册导航、定制、命令、资产操作与诊断。 */
class FRurealEditorModule : public IModuleInterface
{
public:
	virtual ~FRurealEditorModule() override;

	virtual void StartupModule() override;
	virtual void ShutdownModule() override;

private:
	void RegisterCommands();
	void RegisterToolbar();
	void RegisterEditorCustomizations();
	void RegisterPluginTemplates();
	void UnregisterPluginTemplates();
	void RegisterAssetTypeActions();
	void UnregisterAssetTypeActions();

	void OnCompileAndReload();
	void OnCreateRustProject();
	void OnCreateRustType();
	void OnGenerateBindings();
	void OnOpenRustWorkspace();
	void OnOpenSettings();
	void OnOpenDocumentation();

	TArray<TUniquePtr<FAutoConsoleCommand>> ConsoleCommands;
	TArray<TSharedPtr<IAssetTypeActions>> AssetTypeActions;
	TUniquePtr<FRsBlueprintCompiler> BlueprintCompiler;

	TSharedPtr<FRsSourceCodeNavigation> SourceCodeNavigation;
	TSharedPtr<FRsSubobjectEditorCustomization> SubobjectEditorCustomization;
	TUniquePtr<FRsBlueprintEditorCustomization> BlueprintEditorCustomization;
	TSharedPtr<FUICommandList> EditorCommandList;
	TArray<TSharedRef<FPluginTemplateDescription>> PluginTemplates;

	FDelegateHandle PostEngineInitHandle;
	FDelegateHandle ActionDatabaseRefreshHandle;
};

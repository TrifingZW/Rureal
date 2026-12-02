#include "Commands/RsEditorToolbar.h"

#include "Commands/RsEditorCommands.h"
#include "Framework/MultiBox/MultiBoxBuilder.h"
#include "LevelEditor.h"
#include "Styling/AppStyle.h"
#include "ToolMenu.h"
#include "ToolMenuSection.h"
#include "ToolMenus.h"

#define LOCTEXT_NAMESPACE "FRsEditorToolbar"

namespace
{
	const FName RurealToolbarOwner(TEXT("RurealEditorToolbar"));

	TSharedRef<SWidget> BuildRurealToolbarMenu(const TSharedRef<FUICommandList>& CommandList)
	{
		const FRsEditorCommands& Commands = FRsEditorCommands::Get();
		FMenuBuilder MenuBuilder(true, CommandList);

		MenuBuilder.BeginSection("RurealBuild", LOCTEXT("BuildSection", "Build"));
		MenuBuilder.AddMenuEntry(
			Commands.CompileAndReload,
			NAME_None,
			TAttribute<FText>(),
			TAttribute<FText>(),
			FSlateIcon(FAppStyle::GetAppStyleSetName(), "LevelEditor.Recompile"));
		MenuBuilder.EndSection();

		MenuBuilder.BeginSection("RurealProject", LOCTEXT("ProjectSection", "Project"));
		MenuBuilder.AddMenuEntry(
			Commands.CreateRustProject,
			NAME_None,
			TAttribute<FText>(),
			TAttribute<FText>(),
			FSlateIcon(FAppStyle::GetAppStyleSetName(), "Icons.Plus"));
		MenuBuilder.EndSection();

		MenuBuilder.BeginSection("RurealCode", LOCTEXT("CodeSection", "Code"));
		MenuBuilder.AddMenuEntry(
			Commands.CreateRustType,
			NAME_None,
			TAttribute<FText>(),
			TAttribute<FText>(),
			FSlateIcon(FAppStyle::GetAppStyleSetName(), "Icons.Plus"));
		MenuBuilder.AddMenuEntry(
			Commands.OpenRustWorkspace,
			NAME_None,
			TAttribute<FText>(),
			TAttribute<FText>(),
			FSlateIcon(FAppStyle::GetAppStyleSetName(), "Icons.FolderOpen"));
		MenuBuilder.AddMenuEntry(
			Commands.GenerateBindings,
			NAME_None,
			TAttribute<FText>(),
			TAttribute<FText>(),
			FSlateIcon(FAppStyle::GetAppStyleSetName(), "LevelEditor.Recompile"));
		MenuBuilder.EndSection();

		MenuBuilder.BeginSection("RurealPlugin", LOCTEXT("PluginSection", "Plugin"));
		MenuBuilder.AddMenuEntry(
			Commands.OpenSettings,
			NAME_None,
			TAttribute<FText>(),
			TAttribute<FText>(),
			FSlateIcon(FAppStyle::GetAppStyleSetName(), "EditorPreferences.TabIcon"));
		MenuBuilder.AddMenuEntry(
			Commands.OpenDocumentation,
			NAME_None,
			TAttribute<FText>(),
			TAttribute<FText>(),
			FSlateIcon(FAppStyle::GetAppStyleSetName(), "MainFrame.DocumentationHome"));
		MenuBuilder.EndSection();

		return MenuBuilder.MakeWidget();
	}
}

void FRsEditorToolbar::Register(const TSharedRef<FUICommandList>& InCommandList)
{
	UToolMenus* Menus = UToolMenus::TryGet();
	if (Menus == nullptr)
	{
		return;
	}

	const FToolMenuOwnerScoped OwnerScoped(RurealToolbarOwner);
	UToolMenu* Toolbar = Menus->ExtendMenu(TEXT("LevelEditor.LevelEditorToolBar.PlayToolBar"));
	FToolMenuSection& Section = Toolbar->FindOrAddSection("PluginTools");

	const TSharedRef<FUICommandList> CommandList = InCommandList;
	FToolMenuEntry Entry = FToolMenuEntry::InitComboButton(
		"Rureal",
		FUIAction(),
		FOnGetContent::CreateLambda([CommandList]() { return BuildRurealToolbarMenu(CommandList); }),
		LOCTEXT("RurealLabel", "Rureal"),
		LOCTEXT("RurealTooltip", "Rureal build, code and plugin actions."),
		TAttribute<FSlateIcon>::CreateLambda([]()
		{
			return FSlateIcon(FAppStyle::GetAppStyleSetName(), "LevelEditor.Recompile");
		}));

	Section.AddEntry(Entry);
}

void FRsEditorToolbar::Unregister()
{
	if (UToolMenus* Menus = UToolMenus::TryGet())
	{
		Menus->UnregisterOwnerByName(RurealToolbarOwner);
	}
}

#undef LOCTEXT_NAMESPACE

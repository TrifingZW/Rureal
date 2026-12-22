#include "Commands/RsEditorCommands.h"

#include "Styling/AppStyle.h"

#define LOCTEXT_NAMESPACE "FRsEditorCommands"

UE_DEFINE_TCOMMANDS(FRsEditorCommands)

FRsEditorCommands::FRsEditorCommands()
	: TCommands<FRsEditorCommands>(
		TEXT("RurealEditorCommands"),
		NSLOCTEXT("Contexts", "RurealEditor", "Rureal"),
		NAME_None,
		FAppStyle::GetAppStyleSetName())
{
}

void FRsEditorCommands::RegisterCommands()
{
	UI_COMMAND(
		CompileAndReload,
		"Compile and Reload Rust",
		"Rebuilds the Rust modules with cargo and reloads script types.",
		EUserInterfaceActionType::Button,
		FInputChord(EKeys::F5, EModifierKey::Control | EModifierKey::Alt));

	UI_COMMAND(
		CreateRustModule,
		"Create Rust Module",
		"Creates a new Rust script module in the project Rust directory.",
		EUserInterfaceActionType::Button,
		FInputChord());

	UI_COMMAND(
		CreateRustType,
		"Create Rust Type",
		"Creates a new Rust script type in an existing module.",
		EUserInterfaceActionType::Button,
		FInputChord());

	UI_COMMAND(
		GenerateBindings,
		"Regenerate Engine Bindings",
		"Runs cargo xtask generate for the engine reflection JSON.",
		EUserInterfaceActionType::Button,
		FInputChord(EKeys::F9, EModifierKey::Control | EModifierKey::Alt));

	UI_COMMAND(
		OpenRustWorkspace,
		"Open Rust Workspace",
		"Opens the project or plugin Rust directory.",
		EUserInterfaceActionType::Button,
		FInputChord());

	UI_COMMAND(
		OpenSettings,
		"Open Rureal Settings",
		"Opens the Rureal editor settings.",
		EUserInterfaceActionType::Button,
		FInputChord());

	UI_COMMAND(
		OpenDocumentation,
		"Open Rureal Documentation",
		"Opens the local Rureal README.",
		EUserInterfaceActionType::Button,
		FInputChord());
}

#undef LOCTEXT_NAMESPACE

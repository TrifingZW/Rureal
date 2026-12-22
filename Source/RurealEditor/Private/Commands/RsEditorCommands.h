#pragma once

#include "CoreMinimal.h"
#include "Framework/Commands/Commands.h"

class FRsEditorCommands;
UE_DECLARE_TCOMMANDS(class FRsEditorCommands, RUREALEDITOR_API)

/** Rureal 的编辑器命令集合。 */
class RUREALEDITOR_API FRsEditorCommands : public TCommands<FRsEditorCommands>
{
public:
	FRsEditorCommands();

	virtual void RegisterCommands() override;

	TSharedPtr<FUICommandInfo> CompileAndReload;
	TSharedPtr<FUICommandInfo> CreateRustModule;
	TSharedPtr<FUICommandInfo> CreateRustType;
	TSharedPtr<FUICommandInfo> GenerateBindings;
	TSharedPtr<FUICommandInfo> OpenRustWorkspace;
	TSharedPtr<FUICommandInfo> OpenSettings;
	TSharedPtr<FUICommandInfo> OpenDocumentation;
};

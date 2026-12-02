#pragma once

#include "CoreMinimal.h"
#include "Framework/Commands/Commands.h"

/** Rureal 的编辑器命令集合。 */
class FRsEditorCommands : public TCommands<FRsEditorCommands>
{
public:
	FRsEditorCommands();

	virtual void RegisterCommands() override;

	TSharedPtr<FUICommandInfo> CompileAndReload;
	TSharedPtr<FUICommandInfo> CreateRustProject;
	TSharedPtr<FUICommandInfo> CreateRustType;
	TSharedPtr<FUICommandInfo> GenerateBindings;
	TSharedPtr<FUICommandInfo> OpenRustWorkspace;
	TSharedPtr<FUICommandInfo> OpenSettings;
	TSharedPtr<FUICommandInfo> OpenDocumentation;
};

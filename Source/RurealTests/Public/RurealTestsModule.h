#pragma once

#include "CoreMinimal.h"
#include "Modules/ModuleManager.h"

class FAutoConsoleCommand;

DECLARE_LOG_CATEGORY_EXTERN(LogRurealTests, Log, All);

/** Editor-only module owning Rureal fixture-dependent automation and smoke commands. */
class FRurealTestsModule : public IModuleInterface
{
public:
	virtual void StartupModule() override;
	virtual void ShutdownModule() override;

private:
	TArray<TUniquePtr<FAutoConsoleCommand>> ConsoleCommands;
};

#pragma once

#include "CoreMinimal.h"
#include "HAL/IConsoleManager.h"
#include "Modules/ModuleManager.h"

DECLARE_LOG_CATEGORY_EXTERN(LogRureal, Log, All);

class FRurealRuntimeHost;

/** Rureal 运行时模块。持有运行时宿主与控制台诊断命令。 */
class RUREAL_API FRurealModule : public IModuleInterface
{
public:
	FRurealModule() = default;
	FRurealModule(const FRurealModule&) = delete;
	FRurealModule& operator=(const FRurealModule&) = delete;

	virtual ~FRurealModule() override;

	virtual void StartupModule() override;
	virtual void ShutdownModule() override;
	virtual bool SupportsDynamicReloading() override { return false; }

	/** 按需加载模块并返回其实例。 */
	static FRurealModule& Get();

	/** 本模块持有的运行时宿主。 */
	FRurealRuntimeHost& GetRuntimeHost();

private:
	void RegisterConsoleCommands();

	static void ConsoleStatus();
	static void ConsoleDumpScriptTypes();
	static void ConsoleDumpBoundFunctions();
	static void ConsoleDumpModules();
	static void ConsoleDumpCapabilities();
	static void ConsoleTestTasks();
	static void ConsoleTestFastPath();
	static void ConsoleTestPanic();
	static void ConsoleTestGc();
	static void ConsoleTestReentrancy();
	static void ConsoleTestStrings();
	static void ConsoleTestEngineCalls();
	static void ConsoleTestScriptTypes();
	static void ConsoleSpawnScriptActor();
	static void ConsoleReload();

	FRurealRuntimeHost* RuntimeHost = nullptr;
	TArray<TUniquePtr<FAutoConsoleCommand>> ConsoleCommands;
};

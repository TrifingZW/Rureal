#include "Misc/AutomationTest.h"

#if WITH_DEV_AUTOMATION_TESTS && WITH_EDITOR && PLATFORM_WINDOWS && PLATFORM_64BITS

#include "HAL/PlatformProcess.h"
#include "Misc/CommandLine.h"
#include "Misc/Parse.h"
#include "Misc/Paths.h"
#include "Rureal.h"
#include "Runtime/RsRuntimeHost.h"
#include "Types/RsFunction.h"
#include "UObject/StrongObjectPtr.h"
#include "Windows/WindowsHWrapper.h"

namespace
{
	constexpr TCHAR ScriptModuleUnloadCase[] = TEXT("Shutdown");
	constexpr TCHAR ScriptModuleUnloadFixtureName[] = TEXT("rureal_callback_unload_fixture");

	bool IsScriptModuleUnloadFixtureLaunch(const FString& TestPath)
	{
		const TCHAR* CommandLine = FCommandLine::GetOriginal();
		FString ExecCommands;
		FString TestExit;
		if (!FParse::Param(CommandLine, TEXT("RurealScriptModuleUnloadFixture"))
			|| !FParse::Param(CommandLine, TEXT("unattended"))
			|| !FParse::Param(CommandLine, TEXT("nullrhi"))
			|| !FParse::Value(CommandLine, TEXT("ExecCmds="), ExecCommands)
			|| ExecCommands != FString::Printf(TEXT("Automation RunTests %s.%s"), *TestPath, ScriptModuleUnloadCase)
			|| !FParse::Value(CommandLine, TEXT("TestExit="), TestExit)
			|| TestExit != TEXT("Automation Test Queue Empty"))
		{
			return false;
		}

		const FString ProjectFile = FPaths::ConvertRelativePathToFull(FPaths::GetProjectFilePath());
		const FString TempDir = FPlatformProcess::UserTempDir();
		return !TempDir.IsEmpty()
			&& FPaths::GetCleanFilename(ProjectFile) == TEXT("RurealScriptModuleUnloadFixture.uproject")
			&& FPaths::IsUnderDirectory(ProjectFile, TempDir)
			&& FPaths::FileExists(ProjectFile);
	}
}

IMPLEMENT_COMPLEX_AUTOMATION_TEST(FRsScriptModuleUnloadTest, "Rureal.Isolated.ScriptModuleUnload",
	EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

void FRsScriptModuleUnloadTest::GetTests(TArray<FString>& OutBeautifiedNames, TArray<FString>& OutTestCommands) const
{
	if (IsScriptModuleUnloadFixtureLaunch(GetBeautifiedTestName()))
	{
		OutBeautifiedNames.Add(ScriptModuleUnloadCase);
		OutTestCommands.Add(ScriptModuleUnloadCase);
	}
}

bool FRsScriptModuleUnloadTest::RunTest(const FString& Parameters)
{
	static bool bStarted = false;
	if (!TestTrue(TEXT("Script module unload requires a fresh, exclusively opted-in fixture launch on the game thread"),
		IsInGameThread() && !bStarted && Parameters == ScriptModuleUnloadCase
		&& IsScriptModuleUnloadFixtureLaunch(GetBeautifiedTestName())))
	{
		return false;
	}
	bStarted = true;

	FRurealRuntimeHost& Host = FRurealModule::Get().GetRuntimeHost();
	const FString ExpectedRuntime = FPaths::ConvertRelativePathToFull(FPaths::Combine(FPaths::ProjectDir(), TEXT("Binaries/Rust/Win64")));
	const FString LibraryPath = FPaths::Combine(ExpectedRuntime, TEXT("rureal_callback_unload_fixture.dll"));
	if (!TestTrue(TEXT("Normal startup found and loaded only the staged fixture manifest and DLL"),
		FPaths::IsSamePath(Host.GetRuntimeRootDir(), ExpectedRuntime)
		&& Host.GetManifests().Num() == 1 && Host.GetManifests()[0].Name == ScriptModuleUnloadFixtureName
		&& Host.GetNumLoadedModules() == 1 && Host.GetLoadedModules()[0].Name == ScriptModuleUnloadFixtureName
		&& FPaths::IsSamePath(Host.GetLoadedModules()[0].LibraryPath, LibraryPath)
		&& Host.GetNonUnloadableModules().IsEmpty() && Host.GetNumLiveScriptInstances() == 0))
	{
		return false;
	}

	// Use a full native path and do not take a DLL reference that would interfere with shutdown.
	FString NativeLibraryPath = LibraryPath;
	NativeLibraryPath.ReplaceInline(TEXT("/"), TEXT("\\"));
	{
		HMODULE LoadedImage = nullptr;
		if (!TestTrue(TEXT("Windows identifies the staged image as the same DLL held by the host"),
			::GetModuleHandleExW(GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT, *NativeLibraryPath, &LoadedImage)
			&& LoadedImage == Host.GetLoadedModules()[0].Handle))
		{
			return false;
		}
	}

	const FName ClassName(TEXT("URurealCallbackUnloadFixture"));
	const FName FunctionName(TEXT("Ping"));
	// Keep reflection alive so destruction or GC cannot masquerade as clearing a live function's binding.
	const TStrongObjectPtr<URsClass> ScriptClass(Host.FindScriptClass(ClassName));
	if (!TestNotNull(TEXT("The fixture class is published in the host registry"), ScriptClass.Get()))
	{
		return false;
	}
	const TStrongObjectPtr<URsFunction> ScriptFunction(Cast<URsFunction>(ScriptClass->FindFunctionByName(FunctionName)));
	if (!TestTrue(TEXT("The reflected fixture function has a Rust invocation binding before shutdown"),
		ScriptFunction.Get() != nullptr && ScriptFunction->RustBinding != nullptr && ScriptFunction->RustBinding->Invoke != nullptr))
	{
		return false;
	}

	if (!TestTrue(TEXT("The host completes normal shutdown"), Host.Shutdown()))
	{
		return false;
	}

	const bool bClassCleared = TestNull(TEXT("The outgoing class is no longer in the host registry"), Host.FindScriptClass(ClassName));
	const bool bBindingCleared = TestNull(TEXT("The retained function no longer has a Rust binding"), ScriptFunction->RustBinding);
	const bool bModulesCleared = TestEqual(TEXT("The host no longer tracks loaded modules"), Host.GetNumLoadedModules(), 0);
	const bool bManifestsCleared = TestTrue(TEXT("The host no longer tracks discovered manifests"), Host.GetManifests().IsEmpty());

	HMODULE RemainingImage = nullptr;
	if (::GetModuleHandleExW(GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT, *NativeLibraryPath, &RemainingImage))
	{
		AddError(TEXT("Windows still reports the fixture DLL loaded after host shutdown."));
		return false;
	}
	const uint32 LoaderError = ::GetLastError();
	if (LoaderError != ERROR_MOD_NOT_FOUND)
	{
		AddError(FString::Printf(TEXT("Windows could not confirm fixture DLL unload (loader error %u)."), LoaderError));
		return false;
	}

	UE_LOG(LogRureal, Display, TEXT("Script module unload fixture: Windows loader confirmed DLL absent."));
	return bClassCleared && bBindingCleared && bModulesCleared && bManifestsCleared;
}

#endif // WITH_DEV_AUTOMATION_TESTS && WITH_EDITOR && PLATFORM_WINDOWS && PLATFORM_64BITS

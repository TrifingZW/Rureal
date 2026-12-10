#include "Misc/AutomationTest.h"

#if WITH_DEV_AUTOMATION_TESTS && WITH_EDITOR

#include "HAL/PlatformProcess.h"
#include "Internal/RsRuntimeAccess.h"
#include "Interop/RsInterop.h"
#include "Misc/CommandLine.h"
#include "Misc/Parse.h"
#include "Misc/Paths.h"
#include "Misc/ScopeExit.h"
#include "RsKeyedBinding.h"
#include "Runtime/RsRuntimeHost.h"
#include "UObject/Class.h"
#include "UObject/Package.h"
#include "UObject/StrongObjectPtr.h"
#include "UObject/UObjectGlobals.h"
#include "UObject/UnrealType.h"

namespace
{
	constexpr TCHAR OwnedFrameShutdownCase[] = TEXT("IdleArray");

	bool IsOwnedFrameShutdownFixtureLaunch(const FString& TestPath)
	{
		// Require a disposable project and an exclusive startup test, not an editor console invocation.
		const TCHAR* CommandLine = FCommandLine::GetOriginal();
		FString ExecCommands;
		FString TestExit;
		if (!FParse::Param(CommandLine, TEXT("RurealOwnedFrameShutdownFixture"))
			|| !FParse::Param(CommandLine, TEXT("unattended"))
			|| !FParse::Param(CommandLine, TEXT("nullrhi"))
			|| !FParse::Value(CommandLine, TEXT("ExecCmds="), ExecCommands)
			|| ExecCommands != FString::Printf(TEXT("Automation RunTests %s.%s"), *TestPath, OwnedFrameShutdownCase)
			|| !FParse::Value(CommandLine, TEXT("TestExit="), TestExit)
			|| TestExit != TEXT("Automation Test Queue Empty"))
		{
			return false;
		}

		const FString ProjectFile = FPaths::ConvertRelativePathToFull(FPaths::GetProjectFilePath());
		const FString TempDir = FPlatformProcess::UserTempDir();
		return !TempDir.IsEmpty()
			&& FPaths::GetCleanFilename(ProjectFile) == TEXT("RurealOwnedFrameShutdownFixture.uproject")
			&& FPaths::IsUnderDirectory(ProjectFile, TempDir)
			&& FPaths::FileExists(ProjectFile);
	}

	template <typename TFunction>
	TFunction FindOwnedFrameShutdownBinding(const ANSICHAR* Key)
	{
		return reinterpret_cast<TFunction>(FRsBindsRegistry::GetBoundFunction(
			"Bind_UReflection", Key, GetRurealFunctionSize(static_cast<TFunction>(nullptr))));
	}
}

IMPLEMENT_COMPLEX_AUTOMATION_TEST(FRsOwnedContainerFrameShutdownTest, "Rureal.Isolated.OwnedContainerFrameShutdown",
	EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

void FRsOwnedContainerFrameShutdownTest::GetTests(TArray<FString>& OutBeautifiedNames, TArray<FString>& OutTestCommands) const
{
	if (IsOwnedFrameShutdownFixtureLaunch(GetBeautifiedTestName()))
	{
		OutBeautifiedNames.Add(OwnedFrameShutdownCase);
		OutTestCommands.Add(OwnedFrameShutdownCase);
	}
}

bool FRsOwnedContainerFrameShutdownTest::RunTest(const FString& Parameters)
{
	static bool bStarted = false;
	if (!TestTrue(TEXT("Shutdown requires a fresh, exclusively opted-in fixture launch on the game thread"),
		IsInGameThread() && !bStarted && Parameters == OwnedFrameShutdownCase
		&& IsOwnedFrameShutdownFixtureLaunch(GetBeautifiedTestName())))
	{
		return false;
	}

	FRurealRuntimeHost* const Host = RsGetRuntimeHost();
	if (!TestTrue(TEXT("The fixture host has no staged Rust runtime, loaded modules, script instances, or pending tasks"),
		Host != nullptr && !Host->GetRuntimeRootDir().IsEmpty() && !FPaths::DirectoryExists(Host->GetRuntimeRootDir())
		&& Host->GetNumLoadedModules() == 0 && Host->GetNumScriptInstances() == 0
		&& Rureal::Interop::GetPendingTaskCount() == 0 && Rureal::Interop::GetRunningBackgroundTaskCount() == 0))
	{
		return false;
	}
	bStarted = true;

	using FDescribe = int32 (RUREAL_KEYED_CC *)(const void*, const ANSICHAR* const*, int32, int32*);
	using FCreate = void* (RUREAL_KEYED_CC *)(const void*, int32, int32, uint64*);
	using FRelease = void (RUREAL_KEYED_CC *)(uint64);
	using FLive = int32 (RUREAL_KEYED_CC *)(uint64, const void*, const void*);
	const auto Describe = FindOwnedFrameShutdownBinding<FDescribe>("DescribeCallFrameV1_i32_ptr_utf8ptrarray_i32_i32ptr_c64");
	const auto Create = FindOwnedFrameShutdownBinding<FCreate>("CreateOwnedCallFrameV1_ptr_ptr_i32_i32_u64ptr_c64");
	const auto Release = FindOwnedFrameShutdownBinding<FRelease>("ReleaseOwnedCallFrameV1_void_u64_c64");
	const auto Live = FindOwnedFrameShutdownBinding<FLive>("OwnedCallFrameLiveV1_i32_u64_ptr_ptr_c64");
	if (!TestTrue(TEXT("The owned frame bindings are registered"),
		Describe != nullptr && Create != nullptr && Release != nullptr && Live != nullptr))
	{
		return false;
	}

	// Keep the reflected function alive across teardown so staleness cannot explain retirement.
	TStrongObjectPtr<UFunction> Function(NewObject<UFunction>(GetTransientPackage()));
	auto* Values = new FArrayProperty(Function.Get(), TEXT("Values"));
	Values->AddCppProperty(new FIntProperty(Values, NAME_None));
	Values->SetPropertyFlags(CPF_Parm);
	Function->AddCppProperty(Values);
	Function->StaticLink(true);

	const ANSICHAR* Names[] = {"Values"};
	int32 Layout[4] = {};
	if (!TestEqual(TEXT("Describe the array parameter"), Describe(Function.Get(), Names, UE_ARRAY_COUNT(Names), Layout), 0))
	{
		return false;
	}

	uint64 FrameId = 0;
	ON_SCOPE_EXIT
	{
		if (FrameId != 0)
		{
			Release(FrameId);
		}
	};
	{
		const void* Params = Create(Function.Get(), Layout[0], Layout[1], &FrameId);
		if (!TestNotNull(TEXT("Create an owned array frame"), Params)
			|| !TestEqual(TEXT("The idle frame is live before shutdown"), Live(FrameId, Params, Function.Get()), 1))
		{
			return false;
		}
	}

	if (!TestTrue(TEXT("The isolated runtime host shuts down with an idle frame"), Host->Shutdown()))
	{
		return false;
	}

	constexpr int32 FramesDisabled = -2; // forward_frame_abi.inl
	constexpr int32 UnknownId = -5;
	if (!TestEqual(TEXT("Shutdown closes frame acceptance"), Live(FrameId, nullptr, nullptr), FramesDisabled))
	{
		return false;
	}
	// The closed gate masks registry lookup. Reopen via host initialization to prove ID removal.
	if (!TestTrue(TEXT("The empty fixture host restarts"), Host->Initialize()))
	{
		return false;
	}
	return TestEqual(TEXT("Shutdown removed the idle frame ID"), Live(FrameId, nullptr, nullptr), UnknownId);
}

#endif // WITH_DEV_AUTOMATION_TESTS && WITH_EDITOR

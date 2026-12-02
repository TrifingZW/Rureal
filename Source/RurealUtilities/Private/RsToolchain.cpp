#include "RsToolchain.h"

#include "HAL/PlatformMisc.h"
#include "Misc/Paths.h"

namespace
{
	bool FindInCargoBin(const TCHAR* ExecutableFileName, FString& OutPath)
	{
#if PLATFORM_WINDOWS
		const FString Home = FPlatformMisc::GetEnvironmentVariable(TEXT("USERPROFILE"));
#else
		const FString Home = FPlatformMisc::GetEnvironmentVariable(TEXT("HOME"));
#endif
		if (Home.IsEmpty())
		{
			return false;
		}

		const FString Candidate = FPaths::Combine(Home, TEXT(".cargo"), TEXT("bin"), ExecutableFileName);
		if (!FPaths::FileExists(Candidate))
		{
			return false;
		}

		OutPath = FPaths::ConvertRelativePathToFull(Candidate);
		return true;
	}
}

const FRsToolchainStatus& RsToolchain::Detect()
{
	static FRsToolchainStatus Status;
	static bool bDetected = false;

	if (bDetected)
	{
		return Status;
	}
	bDetected = true;

#if PLATFORM_WINDOWS
	Status.bCargoFound = FindInCargoBin(TEXT("cargo.exe"), Status.CargoPath);
	Status.bRustcFound = FindInCargoBin(TEXT("rustc.exe"), Status.RustcPath);
#else
	Status.bCargoFound = FindInCargoBin(TEXT("cargo"), Status.CargoPath);
	Status.bRustcFound = FindInCargoBin(TEXT("rustc"), Status.RustcPath);
#endif

	return Status;
}

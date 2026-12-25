#include "RsToolchain.h"

#include "HAL/PlatformMisc.h"
#include "Misc/Paths.h"

namespace
{
	bool ProbeExecutable(const FString& Directory, const TCHAR* ExecutableFileName, FString& OutPath)
	{
		if (Directory.IsEmpty())
		{
			return false;
		}

		const FString Candidate = FPaths::ConvertRelativePathToFull(
			FPaths::Combine(Directory, ExecutableFileName));
		if (!FPaths::FileExists(Candidate))
		{
			return false;
		}

		OutPath = Candidate;
		return true;
	}

	bool FindTool(const TCHAR* ExecutableFileName, FString& OutPath)
	{
		const FString CargoHome = FPlatformMisc::GetEnvironmentVariable(TEXT("CARGO_HOME")).TrimQuotes();
		if (ProbeExecutable(FPaths::Combine(CargoHome, TEXT("bin")), ExecutableFileName, OutPath))
		{
			return true;
		}

#if PLATFORM_WINDOWS
		const FString Home = FPlatformMisc::GetEnvironmentVariable(TEXT("USERPROFILE")).TrimQuotes();
#else
		const FString Home = FPlatformMisc::GetEnvironmentVariable(TEXT("HOME")).TrimQuotes();
#endif
		if (ProbeExecutable(
				FPaths::Combine(Home, TEXT(".cargo"), TEXT("bin")), ExecutableFileName, OutPath))
		{
			return true;
		}

		const FString PathValue = FPlatformMisc::GetEnvironmentVariable(TEXT("PATH"));
		TArray<FString> Directories;
		PathValue.ParseIntoArray(Directories, FPlatformMisc::GetPathVarDelimiter(), true);
		for (const FString& Directory : Directories)
		{
			const FString Entry = Directory.TrimQuotes();
			if (ProbeExecutable(Entry, ExecutableFileName, OutPath))
			{
				return true;
			}
		}

		return false;
	}
}

FRsToolchainStatus RsToolchain::Detect()
{
	FRsToolchainStatus Status;
#if PLATFORM_WINDOWS
	Status.bCargoFound = FindTool(TEXT("cargo.exe"), Status.CargoPath);
	Status.bRustcFound = FindTool(TEXT("rustc.exe"), Status.RustcPath);
#else
	Status.bCargoFound = FindTool(TEXT("cargo"), Status.CargoPath);
	Status.bRustcFound = FindTool(TEXT("rustc"), Status.RustcPath);
#endif
	return Status;
}

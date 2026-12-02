#include "RsPaths.h"

#include "HAL/PlatformProcess.h"
#include "Misc/Paths.h"

namespace
{
	const TCHAR* ManagedManifestExtension = TEXT("RurealLoad.json");
}

FString RsPaths::GetRuntimeRootDir()
{
	return FPaths::ConvertRelativePathToFull(FPaths::Combine(
		FPaths::ProjectDir(),
		TEXT("Binaries"),
		TEXT("Rust"),
		FPlatformProcess::GetBinariesSubdirectory()));
}

FString RsPaths::GetProjectRustDir()
{
	return FPaths::ConvertRelativePathToFull(FPaths::Combine(FPaths::ProjectDir(), TEXT("Rust")));
}

FString RsPaths::GetPluginRustDir()
{
	return FPaths::ConvertRelativePathToFull(FPaths::Combine(FPaths::ProjectPluginsDir(), TEXT("Rureal"), TEXT("Rust")));
}

const TCHAR* RsPaths::GetManifestExtension()
{
	return ManagedManifestExtension;
}

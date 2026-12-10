#include "RsPaths.h"

#include "HAL/PlatformProcess.h"
#include "Misc/App.h"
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

FString RsPaths::GetRuntimeConfigurationName()
{
	switch (FApp::GetBuildConfiguration())
	{
	case EBuildConfiguration::Debug:
		return TEXT("Debug");
	case EBuildConfiguration::DebugGame:
		return TEXT("DebugGame");
	case EBuildConfiguration::Shipping:
		return TEXT("Shipping");
	case EBuildConfiguration::Test:
		return TEXT("Test");
	case EBuildConfiguration::Development:
		return TEXT("Development");
	default:
		return TEXT("Unknown");
	}
}

FString RsPaths::GetRuntimeTargetTypeName()
{
	switch (FApp::GetBuildTargetType())
	{
	case EBuildTargetType::Editor:
		return TEXT("Editor");
	case EBuildTargetType::Client:
		return TEXT("Client");
	case EBuildTargetType::Server:
		return TEXT("Server");
	case EBuildTargetType::Program:
		return TEXT("Program");
	case EBuildTargetType::Game:
		return TEXT("Game");
	default:
		return TEXT("Unknown");
	}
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

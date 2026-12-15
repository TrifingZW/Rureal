#include "RsPaths.h"

#include "HAL/PlatformProcess.h"
#include "Interfaces/IPluginManager.h"
#include "Misc/App.h"
#include "Misc/Paths.h"

namespace
{
	const TCHAR* ManagedManifestExtension = TEXT("RurealLoad.json");
}

FString RsPaths::GetRuntimeRootDir()
{
	// LinuxArm64 已有独立的 UE 平台目录。只对共享平台名的 ARM64 目标再分层。
	const FString Platform = GetRuntimePlatformName();
	const FString Architecture = GetRuntimeArchitectureName();
	FString Directory = FPaths::Combine(FPaths::ProjectDir(), TEXT("Binaries"), TEXT("Rust"), Platform);
	if (Architecture == TEXT("arm64") && (Platform == TEXT("Win64") || Platform == TEXT("Mac")))
	{
		Directory /= Architecture;
	}
	return FPaths::ConvertRelativePathToFull(Directory);
}

FString RsPaths::GetRuntimePlatformName()
{
	return FPlatformProcess::GetBinariesSubdirectory();
}

FString RsPaths::GetRuntimeArchitectureName()
{
#if PLATFORM_WINDOWS_ARM64EC
	// 与 xtask 的单架构白名单一致，不能因 x64 兼容宏而选择 x86_64 库。
	return TEXT("Unknown");
#elif PLATFORM_64BITS && PLATFORM_CPU_ARM_FAMILY
	return TEXT("arm64");
#elif PLATFORM_64BITS && PLATFORM_CPU_X86_FAMILY
	return TEXT("x86_64");
#else
	return TEXT("Unknown");
#endif
}

FString RsPaths::GetRuntimeConfigurationName()
{
	// Development 引擎也能以 DebugGame 加载项目模块，不能只看 UE_BUILD_DEVELOPMENT。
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
	// PIE、Cook commandlet 和 -server 不会把 Editor 二进制变成独立 Client/Server。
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
	if (const TSharedPtr<IPlugin> Plugin = IPluginManager::Get().FindPlugin(TEXT("Rureal")))
	{
		return FPaths::ConvertRelativePathToFull(FPaths::Combine(Plugin->GetBaseDir(), TEXT("Rust")));
	}
	return FPaths::ConvertRelativePathToFull(FPaths::Combine(FPaths::ProjectPluginsDir(), TEXT("Rureal"), TEXT("Rust")));
}

const TCHAR* RsPaths::GetManifestExtension()
{
	return ManagedManifestExtension;
}

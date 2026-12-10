#pragma once

#include "CoreMinimal.h"

/** Rureal Rust 产物的目录约定。 */
namespace RsPaths
{
	/** `<Project>/Binaries/Rust/<Platform>/` */
	RUREALUTILITIES_API FString GetRuntimeRootDir();

	/** 当前可执行文件的构建配置名（Development/Shipping/...）。 */
	RUREALUTILITIES_API FString GetRuntimeConfigurationName();

	/** 当前可执行文件的目标类型名（Editor/Game/Client/Server）。 */
	RUREALUTILITIES_API FString GetRuntimeTargetTypeName();

	/** `<Project>/Rust/` */
	RUREALUTILITIES_API FString GetProjectRustDir();

	/** `<Project>/Plugins/Rureal/Rust/`（插件自身的 cargo 工作区）。 */
	RUREALUTILITIES_API FString GetPluginRustDir();

	/** 清单文件扩展名，不含前导点或通配符。 */
	RUREALUTILITIES_API const TCHAR* GetManifestExtension();
}

#pragma once

#include "CoreMinimal.h"

/** Rureal Rust 产物的目录约定。 */
namespace RsPaths
{
	/** `<Project>/Binaries/Rust/<Platform>/` */
	RUREALUTILITIES_API FString GetRuntimeRootDir();

	/** `<Project>/Rust/` */
	RUREALUTILITIES_API FString GetProjectRustDir();

	/** `<Project>/Plugins/Rureal/Rust/`（插件自身的 cargo 工作区）。 */
	RUREALUTILITIES_API FString GetPluginRustDir();

	/** 清单文件扩展名，不含前导点或通配符。 */
	RUREALUTILITIES_API const TCHAR* GetManifestExtension();
}

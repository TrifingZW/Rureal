#pragma once

#include "CoreMinimal.h"

/** 本地探测到的 Rust 工具链状态。 */
struct FRsToolchainStatus
{
	bool bCargoFound = false;
	FString CargoPath;
	bool bRustcFound = false;
	FString RustcPath;
};

/** 用于诊断与编辑器提示的 Rust 工具链探测。 */
namespace RsToolchain
{
	/** 按当前环境探测 Rust 工具链（`CARGO_HOME`、默认 cargo 目录与 `PATH`）。 */
	RUREALUTILITIES_API FRsToolchainStatus Detect();
}

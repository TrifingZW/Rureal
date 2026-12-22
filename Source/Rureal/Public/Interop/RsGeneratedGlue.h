#pragma once

#include "CoreMinimal.h"

namespace Rureal::Generated
{
	/** 编译本次目标时是否包含生成的 C++ 胶水聚合文件。 */
	RUREAL_API bool HasGeneratedGlue() noexcept;

	/** 生成的完整输入集 ABI 指纹；无生成胶水时返回空字符串。 */
	RUREAL_API const char* GetGeneratedAbiFingerprint() noexcept;
}

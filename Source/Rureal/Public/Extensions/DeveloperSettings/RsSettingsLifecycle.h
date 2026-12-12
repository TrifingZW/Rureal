#pragma once

#include "CoreMinimal.h"

namespace Rureal::Extensions
{
	/** 仅在宿主已承诺关闭、旧 CDO 仍可用时调用；不重新打开关闭期的脚本分派入口。 */
	RUREAL_API void UnregisterScriptExtensions(UClass* Class);
}

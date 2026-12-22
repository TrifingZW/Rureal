#pragma once

class FRurealRuntimeHost;

/** 由 Rureal 模块持有的宿主实例；模块生命周期之外为空。 */
RUREAL_API FRurealRuntimeHost* RsGetRuntimeHost();

/** 执行一次同步的完整 GC；`ForceGarbageCollection` 只会安排延迟执行。 */
void RsCollectGarbageNow();

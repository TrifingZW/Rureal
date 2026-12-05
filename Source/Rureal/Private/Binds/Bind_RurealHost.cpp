#include "RsBindsRegistry.h"

#include "Interop/RsInterop.h"

/** 宿主能力查询与诊断入口；不属于 ABI 3 的必需绑定，旧模块可以忽略。 */
DECLARE_RUREAL_BINDER(Bind_RurealHost)
{
	int32 GetAbiVersion()
	{
		return Rureal::Interop::AbiVersion;
	}

	uint64 GetCapabilities()
	{
		return Rureal::Interop::GetHostCapabilities();
	}

	int32 GetPendingTaskCount()
	{
		return Rureal::Interop::GetPendingTaskCount();
	}

	int32 GetRunningBackgroundTaskCount()
	{
		return Rureal::Interop::GetRunningBackgroundTaskCount();
	}

	BIND_RUREAL_FUNCTION(GetAbiVersion)
	BIND_RUREAL_FUNCTION(GetCapabilities)
	BIND_RUREAL_FUNCTION(GetPendingTaskCount)
	BIND_RUREAL_FUNCTION(GetRunningBackgroundTaskCount)
}

namespace Rureal::Interop
{
	uint64 GetHostCapabilities()
	{
		return Capabilities::All;
	}
}

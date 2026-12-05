#include "RsBindsRegistry.h"

#include "Interop/RsInterop.h"
#include "Internal/RsRuntimeInternal.h"

/** 宿主能力查询与诊断入口；不属于 ABI 3 的必需绑定，旧模块可以忽略。 */
DECLARE_RUREAL_BINDER(Bind_RurealHost)
{
	const TCHAR* CategoryName(int32 Category)
	{
		switch (static_cast<Rureal::Interop::EScriptErrorCategory>(Category))
		{
		case Rureal::Interop::EScriptErrorCategory::Runtime:
			return TEXT("runtime");
		case Rureal::Interop::EScriptErrorCategory::Abi:
			return TEXT("abi");
		case Rureal::Interop::EScriptErrorCategory::Registration:
			return TEXT("registration");
		case Rureal::Interop::EScriptErrorCategory::Call:
			return TEXT("call");
		case Rureal::Interop::EScriptErrorCategory::Task:
			return TEXT("task");
		case Rureal::Interop::EScriptErrorCategory::Module:
			return TEXT("module");
		case Rureal::Interop::EScriptErrorCategory::Panic:
			return TEXT("panic");
		default:
			return TEXT("unknown");
		}
	}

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

	void ReportErrorV2(
		const ANSICHAR* CrateName,
		int32 Code,
		int32 Category,
		const ANSICHAR* Message,
		const ANSICHAR* Context)
	{
		const FString MessageText = Message != nullptr ? FString(UTF8_TO_TCHAR(Message)) : FString();
		const FString ContextText = Context != nullptr && *Context != '\0'
			? FString::Printf(TEXT(" | %s"), UTF8_TO_TCHAR(Context))
			: FString();
		const FString Text = FString::Printf(
			TEXT("[%s] %s%s"),
			CategoryName(Category),
			*MessageText,
			*ContextText);
		FTCHARToUTF8 Utf8(*Text);
		Rureal::Internal::HostErrorCallback(CrateName, Utf8.Get(), Code);
	}

	BIND_RUREAL_FUNCTION(GetAbiVersion)
	BIND_RUREAL_FUNCTION(GetCapabilities)
	BIND_RUREAL_FUNCTION(GetPendingTaskCount)
	BIND_RUREAL_FUNCTION(GetRunningBackgroundTaskCount)
	BIND_RUREAL_FUNCTION(ReportErrorV2)
}

namespace Rureal::Interop
{
	uint64 GetHostCapabilities()
	{
		return Capabilities::All;
	}
}

#include "RsBindsRegistry.h"

#include "Rureal.h"
#include "Internal/RsRuntimeAccess.h"
#include "Runtime/RsReferencePool.h"
#include "Runtime/RsRuntimeHost.h"

#include "UObject/Object.h"

namespace
{
	void RurealReferenceSizeProbe(const FString& Value, int32 Count)
	{
		(void)Value;
		(void)Count;
	}

	static_assert(
		GetRurealFunctionSize(&RurealReferenceSizeProbe) == sizeof(void*) + sizeof(int32),
		"Rureal Binds must count reference parameters as pointers.");

	int32 WriteUtf8Result(const FString& Value, ANSICHAR* Out, int32 OutCapacity)
	{
		if (Out == nullptr || OutCapacity <= 0)
		{
			return -1;
		}

		FTCHARToUTF8 Utf8(*Value);
		const int32 Length = Utf8.Length();
		if (Length >= OutCapacity)
		{
			return -1;
		}

		FMemory::Memcpy(Out, Utf8.Get(), Length);
		Out[Length] = '\0';
		return Length;
	}
}

DECLARE_RUREAL_BINDER(Bind_RurealTest)
{
	/**
	 * 在调用进行中销毁对象，用于模拟定时器或延迟回调在脚本句柄仍被使用时
	 * 取走其所属对象的场景。
	 */
	bool DestroyObject(uint64 ObjectId)
	{
		FRurealRuntimeHost* Host = RsGetRuntimeHost();
		if (Host == nullptr)
		{
			return false;
		}

		UObject* Object = Host->GetReferencePool().FindObject(ObjectId);
		if (Object == nullptr)
		{
			UE_LOG(LogRureal, Warning, TEXT("Test destroy: object %llu not found."), ObjectId);
			return false;
		}

		UE_LOG(LogRureal, Verbose, TEXT("Test destroy: marking '%s' garbage."), *Object->GetName());
		Object->MarkAsGarbage();

		UE_LOG(LogRureal, Verbose, TEXT("Test destroy: forcing garbage collection."));
		RsCollectGarbageNow();
		UE_LOG(LogRureal, Verbose, TEXT("Test destroy: garbage collection finished."));

		return true;
	}

	int32 RoundTripFName(const ANSICHAR* In, ANSICHAR* Out, int32 OutCapacity)
	{
		if (In == nullptr)
		{
			return -1;
		}

		const FName Name(UTF8_TO_TCHAR(In));
		return WriteUtf8Result(Name.ToString(), Out, OutCapacity);
	}

	int32 RoundTripString(const ANSICHAR* In, ANSICHAR* Out, int32 OutCapacity)
	{
		if (In == nullptr)
		{
			return -1;
		}

		const FString Value(UTF8_TO_TCHAR(In));
		return WriteUtf8Result(Value, Out, OutCapacity);
	}

	BIND_RUREAL_FUNCTION(DestroyObject)
	BIND_RUREAL_FUNCTION(RoundTripFName)
	BIND_RUREAL_FUNCTION(RoundTripString)
}

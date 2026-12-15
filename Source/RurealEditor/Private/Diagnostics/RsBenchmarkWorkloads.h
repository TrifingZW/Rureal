#pragma once

#include "CoreMinimal.h"

class AActor;
class UBlueprint;

namespace Rureal::Benchmark
{
	constexpr int32 Iterations = 1000;
	constexpr int32 Warmup = 200;
	constexpr int32 SampleCount = 11;
	constexpr int32 Input = 7;
	constexpr int32 OutMarker = 0x5A5A;
	constexpr int32 BatchSize = 64;
	constexpr const TCHAR* StringInputs[] = {
		TEXT("rureal-fstring-ascii"),
		TEXT("rureal-fstring-\u6587\U0001F680"),
	};

	enum class EImplementation : uint8
	{
		Native,
		Rust,
		UnrealSharp,
		Blueprint,
		FastPath,
	};

	enum class EWorkload : uint8
	{
		Noop,
		Int32Identity,
		Int32Ref,
		Int32Out,
		StringIdentity,
		StringOut,
		Mixed,
		Matrix,
		Strings,
		Batch,
	};

	/** 只有整组语义检查成功才发布计时。冷解析只采一次，不把重复缓存命中混入。 */
	struct FResult
	{
		const TCHAR* Reason = nullptr;
		double ResolutionNs = 0;
		TArray<double> HotSamples;

		static FResult NotRun(const TCHAR* Why)
		{
			return {Why, 0, {}};
		}
	};

	FResult Measure(AActor* Actor, EImplementation Implementation, EWorkload Workload, FName FunctionName);

	/** 只有 K2 无法等价表达的负载返回具体原因；bBlueprint=true 的负载返回 nullptr。 */
	const TCHAR* BlueprintUnavailableReason(EWorkload Workload);

	/** 只生成瞬态 K2 图；声明类/字节码和槽位仍须经过 Measure 的统一核验。 */
	UBlueprint* CreateBlueprintFixture();
}

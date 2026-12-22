#pragma once

#include "CoreTypes.h"

/** Private, game-thread-only observations. No binding registration or exported ABI. */
namespace Bind_UReflection::FrameReuse
{
	inline constexpr int32 MaxPlans = 32;
	inline constexpr int32 MaxSlots = 16;
	inline constexpr int32 MaxBytes = 256;
	inline constexpr int32 MaxAlignment = 16;

	/** Use deltas around the workload. Plan and allocation counters only run
	 * while enabled. Neither bEnabled nor a plan hit proves actual frame reuse. */
	struct FSnapshot
	{
		uint64 PlanBuilds = 0;
		uint64 PlanHits = 0;
		uint64 NewFrames = 0;
		uint64 ReusedFrames = 0;
#if WITH_DEV_AUTOMATION_TESTS
		uint64 DestroyedStrings = 0;
#endif
		int32 Plans = 0;
		int32 Parked = 0;
		bool bEnabled = false;
	};

	[[nodiscard]] RUREAL_API FSnapshot Snapshot();

#if WITH_DEV_AUTOMATION_TESTS
	/** Only between calls on an idle host. Drops cold storage, never resets frame IDs. */
	[[nodiscard]] RUREAL_API bool SetModeForTest(bool bEnabled);
#endif
}

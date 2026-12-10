#include "Misc/AutomationTest.h"

#if WITH_DEV_AUTOMATION_TESTS

#include "Engine/World.h"
#include "HAL/PlatformTime.h"
#include "RsKeyedBinding.h"
#include "TimerManager.h"

namespace
{
	using FSetWorldTimer = uint64 (RUREAL_KEYED_CC *)(UObject*, Rureal::KeyedAbi::PayloadCallback,
		Rureal::KeyedAbi::PayloadCallback, void*, float, bool);
	using FClearWorldTimer = bool (RUREAL_KEYED_CC *)(UObject*, uint64);

	template <typename T>
	T ResolveTimerBinding(const ANSICHAR* Key)
	{
		return reinterpret_cast<T>(FRsBindsRegistry::GetBoundFunction("Bind_UReflection", Key,
			GetRurealFunctionSize(static_cast<T>(nullptr))));
	}

	struct FWorldCleanupTimerProbe
	{
		static void OnTimer(void* Payload) { ++static_cast<FWorldCleanupTimerProbe*>(Payload)->Calls; }
		static void OnDestroy(void* Payload) { ++static_cast<FWorldCleanupTimerProbe*>(Payload)->Destructions; }

		int32 Calls = 0;
		int32 Destructions = 0;
	};

	// A missed cleanup must not leave the runtime holding a pointer into a finished test.
	FWorldCleanupTimerProbe GFirstWorldTimerProbe;
	FWorldCleanupTimerProbe GSecondWorldTimerProbe;

	class FExerciseWorldTimerCleanup final : public IAutomationLatentCommand
	{
	public:
		FExerciseWorldTimerCleanup(FAutomationTestBase& InTest, FSetWorldTimer InSetTimer, FClearWorldTimer InClearTimer)
			: Test(InTest), SetTimer(InSetTimer), ClearTimer(InClearTimer)
		{
		}

		~FExerciseWorldTimerCleanup() override
		{
			DestroyTestWorld(FirstWorld);
			DestroyTestWorld(SecondWorld);
		}

		bool Update() override
		{
			if (SecondWorld == nullptr)
			{
				return !Start();
			}

			// Without an engine world context, tick the survivor's timer manager here. UE
			// promotes pending timers at the end of a tick and only ticks once per frame.
			SecondWorld->GetTimerManager().Tick(1.25f);
			if (GSecondWorldTimerProbe.Calls == SecondBefore.Calls && FPlatformTime::Seconds() < Deadline)
			{
				return false;
			}

			Test.TestEqual(TEXT("The surviving world's looping timer fired once"),
				GSecondWorldTimerProbe.Calls - SecondBefore.Calls, 1);
			Test.TestEqual(TEXT("The looping timer retained its payload after firing"),
				GSecondWorldTimerProbe.Destructions - SecondBefore.Destructions, 0);
			DestroyTestWorld(SecondWorld);
			Test.TestEqual(TEXT("Destroying the surviving world released its timer payload once"),
				GSecondWorldTimerProbe.Destructions - SecondBefore.Destructions, 1);
			Test.TestEqual(TEXT("The first world's timer never fired"),
				GFirstWorldTimerProbe.Calls - FirstBefore.Calls, 0);
			Test.TestEqual(TEXT("The first world's payload was not released again"),
				GFirstWorldTimerProbe.Destructions - FirstBefore.Destructions, 1);
			return true;
		}

	private:
		static void DestroyTestWorld(UWorld*& World)
		{
			if (World != nullptr)
			{
				World->DestroyWorld(false);
				World = nullptr;
			}
		}

		bool Start()
		{
			FirstWorld = UWorld::CreateWorld(EWorldType::Game, false);
			SecondWorld = UWorld::CreateWorld(EWorldType::Game, false);
			if (!Test.TestNotNull(TEXT("The first transient world was created"), FirstWorld)
				|| !Test.TestNotNull(TEXT("The second transient world was created"), SecondWorld)
				|| !Test.TestTrue(TEXT("The worlds have separate timer managers"),
					&FirstWorld->GetTimerManager() != &SecondWorld->GetTimerManager()))
			{
				return false;
			}

			FirstBefore = GFirstWorldTimerProbe;
			SecondBefore = GSecondWorldTimerProbe;
			const uint64 FirstId = SetTimer(FirstWorld, FWorldCleanupTimerProbe::OnTimer,
				FWorldCleanupTimerProbe::OnDestroy, &GFirstWorldTimerProbe, 1.0f, true);
			const uint64 SecondId = SetTimer(SecondWorld, FWorldCleanupTimerProbe::OnTimer,
				FWorldCleanupTimerProbe::OnDestroy, &GSecondWorldTimerProbe, 1.0f, true);
			const bool bFirstRegistered = Test.TestTrue(TEXT("The first world registered a timer"), FirstId != 0);
			const bool bSecondRegistered = Test.TestTrue(TEXT("The second world registered a timer"), SecondId != 0);
			if (!bFirstRegistered || !bSecondRegistered)
			{
				return false;
			}

			Test.TestFalse(TEXT("The second world cannot clear the first world's timer"), ClearTimer(SecondWorld, FirstId));
			Test.TestEqual(TEXT("The first world's payload was not released before teardown"),
				GFirstWorldTimerProbe.Destructions - FirstBefore.Destructions, 0);
			Test.TestEqual(TEXT("The surviving world's timer has not fired before teardown"),
				GSecondWorldTimerProbe.Calls - SecondBefore.Calls, 0);
			DestroyTestWorld(FirstWorld);
			Test.TestEqual(TEXT("Destroying the first world released its timer payload once"),
				GFirstWorldTimerProbe.Destructions - FirstBefore.Destructions, 1);
			Test.TestEqual(TEXT("Destroying the first world left the other payload alone"),
				GSecondWorldTimerProbe.Destructions - SecondBefore.Destructions, 0);
			Deadline = FPlatformTime::Seconds() + 5.0;
			return true;
		}

		FAutomationTestBase& Test;
		FSetWorldTimer SetTimer;
		FClearWorldTimer ClearTimer;
		UWorld* FirstWorld = nullptr;
		UWorld* SecondWorld = nullptr;
		FWorldCleanupTimerProbe FirstBefore;
		FWorldCleanupTimerProbe SecondBefore;
		double Deadline = 0.0;
	};
}

IMPLEMENT_SIMPLE_AUTOMATION_TEST(FRsWorldTimerCleanupTest, "Rureal.Runtime.WorldTimerCleanupIsolation",
	EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

bool FRsWorldTimerCleanupTest::RunTest(const FString& Parameters)
{
	(void)Parameters;
	const FSetWorldTimer SetTimer = ResolveTimerBinding<FSetWorldTimer>(
		"Bind_UReflection_SetWorldTimer_v1_u64_object_payloadcallback_payloadcallback_ptr_f32_bool_c64");
	const FClearWorldTimer ClearTimer = ResolveTimerBinding<FClearWorldTimer>(
		"Bind_UReflection_ClearWorldTimer_v1_bool_object_u64_c64");
	if (!TestTrue(TEXT("The world timer bindings are registered"), SetTimer != nullptr && ClearTimer != nullptr))
	{
		return false;
	}

	ADD_LATENT_AUTOMATION_COMMAND(FExerciseWorldTimerCleanup(*this, SetTimer, ClearTimer));
	return true;
}

#endif // WITH_DEV_AUTOMATION_TESTS

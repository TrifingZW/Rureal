#include "Runtime/RsRuntimeHost.h"

#if WITH_DEV_AUTOMATION_TESTS

#include "HAL/PlatformTime.h"
#include "Async/Async.h"
#include "Misc/AutomationTest.h"
#include "Runtime/RsAsyncTaskTracker.h"

#include <atomic>

namespace
{
	struct FEntryTaskProbe
	{
		std::atomic<int32> Runs{0};
		std::atomic<int32> Destroys{0};
		std::atomic<bool> bRanOnGameThread{false};
		std::atomic<bool> bDestroyedOnGameThread{false};
	};

	// Keep payloads valid even if a regression lets work run after the test times out.
	FEntryTaskProbe GCommittedGameTask;
	FEntryTaskProbe GCommittedBackgroundTask;
	FEntryTaskProbe GCommittedWorkerTask;
	FEntryTaskProbe GFailedGameTask;
	FEntryTaskProbe GFailedBackgroundTask;
	FEntryTaskProbe GFailedWorkerTask;

	void RunEntryTaskProbe(void* Payload)
	{
		FEntryTaskProbe& Probe = *static_cast<FEntryTaskProbe*>(Payload);
		Probe.bRanOnGameThread.store(IsInGameThread());
		++Probe.Runs;
	}

	void DestroyEntryTaskProbe(void* Payload)
	{
		FEntryTaskProbe& Probe = *static_cast<FEntryTaskProbe*>(Payload);
		Probe.bDestroyedOnGameThread.store(IsInGameThread());
		++Probe.Destroys;
	}

	struct FEntryTaskSnapshot
	{
		explicit FEntryTaskSnapshot(FEntryTaskProbe& InProbe)
			: Probe(InProbe), Runs(Probe.Runs.load()), Destroys(Probe.Destroys.load())
		{
		}

		int32 RunDelta() const { return Probe.Runs.load() - Runs; }
		int32 DestroyDelta() const { return Probe.Destroys.load() - Destroys; }

		FEntryTaskProbe& Probe;
		int32 Runs;
		int32 Destroys;
	};

	bool CheckFailedEntryTaskProbes(FAutomationTestBase& Test, const FEntryTaskSnapshot& Game,
		const FEntryTaskSnapshot& Background, const FEntryTaskSnapshot& Worker)
	{
		Test.TestEqual(TEXT("Failed game-thread callback never ran"), Game.RunDelta(), 0);
		Test.TestEqual(TEXT("Failed background callback never ran"), Background.RunDelta(), 0);
		Test.TestEqual(TEXT("Failed worker-submitted callback never ran"), Worker.RunDelta(), 0);
		Test.TestTrue(TEXT("Failed game-thread payload destroyed once on game thread"),
			Game.DestroyDelta() == 1 && Game.Probe.bDestroyedOnGameThread.load());
		Test.TestTrue(TEXT("Failed background payload destroyed once on game thread"),
			Background.DestroyDelta() == 1 && Background.Probe.bDestroyedOnGameThread.load());
		Test.TestTrue(TEXT("Failed worker-submitted payload destroyed once"),
			Worker.DestroyDelta() == 1 && Worker.Probe.bDestroyedOnGameThread.load());
		return true;
	}

	class FCheckEntryTaskProbes final : public IAutomationLatentCommand
	{
	public:
		FCheckEntryTaskProbes(FAutomationTestBase& InTest, const FEntryTaskSnapshot& InCommittedGame,
			const FEntryTaskSnapshot& InCommittedBackground, const FEntryTaskSnapshot& InCommittedWorker,
			const FEntryTaskSnapshot& InFailedGame, const FEntryTaskSnapshot& InFailedBackground,
			const FEntryTaskSnapshot& InFailedWorker)
			: Test(InTest), CommittedGame(InCommittedGame), CommittedBackground(InCommittedBackground),
			  CommittedWorker(InCommittedWorker), FailedGame(InFailedGame),
			  FailedBackground(InFailedBackground), FailedWorker(InFailedWorker)
		{
		}

		bool Update() override
		{
			if ((CommittedGame.RunDelta() == 0 || CommittedBackground.RunDelta() == 0
					|| CommittedWorker.RunDelta() == 0)
				&& FPlatformTime::Seconds() < Deadline)
			{
				return false;
			}

			Test.TestEqual(TEXT("Committed game-thread callback ran once"), CommittedGame.RunDelta(), 1);
			Test.TestEqual(TEXT("Committed background callback ran once"), CommittedBackground.RunDelta(), 1);
			Test.TestEqual(TEXT("Committed worker-submitted callback ran once"), CommittedWorker.RunDelta(), 1);
			Test.TestTrue(TEXT("Committed game task kept its thread"), CommittedGame.Probe.bRanOnGameThread.load());
			Test.TestFalse(TEXT("Committed background task kept its thread"), CommittedBackground.Probe.bRanOnGameThread.load());
			Test.TestTrue(TEXT("Committed worker-submitted task kept its thread"), CommittedWorker.Probe.bRanOnGameThread.load());
			Test.TestEqual(TEXT("Committed game-thread payload was not canceled"), CommittedGame.DestroyDelta(), 0);
			Test.TestEqual(TEXT("Committed background payload was not canceled"), CommittedBackground.DestroyDelta(), 0);
			Test.TestEqual(TEXT("Committed worker-submitted payload was not canceled"), CommittedWorker.DestroyDelta(), 0);
			return CheckFailedEntryTaskProbes(Test, FailedGame, FailedBackground, FailedWorker);
		}

	private:
		FAutomationTestBase& Test;
		FEntryTaskSnapshot CommittedGame;
		FEntryTaskSnapshot CommittedBackground;
		FEntryTaskSnapshot CommittedWorker;
		FEntryTaskSnapshot FailedGame;
		FEntryTaskSnapshot FailedBackground;
		FEntryTaskSnapshot FailedWorker;
		double Deadline = FPlatformTime::Seconds() + 5.0;
	};
}

IMPLEMENT_SIMPLE_AUTOMATION_TEST(FRsFailedEntryTasksTest, "Rureal.Runtime.FailedEntryTasks",
	EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

bool FRsFailedEntryTasksTest::RunTest(const FString& Parameters)
{
	using Rureal::Interop::EResult;
	constexpr int32 Ok = static_cast<int32>(EResult::Ok);
	constexpr int32 Failure = static_cast<int32>(EResult::RegistrationFailed);
	const FEntryTaskSnapshot CommittedGame(GCommittedGameTask);
	const FEntryTaskSnapshot CommittedBackground(GCommittedBackgroundTask);
	const FEntryTaskSnapshot CommittedWorker(GCommittedWorkerTask);
	const FEntryTaskSnapshot FailedGame(GFailedGameTask);
	const FEntryTaskSnapshot FailedBackground(GFailedBackgroundTask);
	const FEntryTaskSnapshot FailedWorker(GFailedWorkerTask);
	FRsAsyncTaskTracker& Tracker = FRsAsyncTaskTracker::Get();
	FRurealRuntimeHost Host;
	constexpr uint64 CommittedToken = 0x52555245414C5441ULL;
	constexpr uint64 FailedToken = 0x52555245414C5442ULL;
	const auto Submit = [&](const FEntryTaskSnapshot& Game, const FEntryTaskSnapshot& Background)
	{
		TestTrue(TEXT("Entry game-thread task accepted"),
			Tracker.ScheduleGameThread(RunEntryTaskProbe, DestroyEntryTaskProbe, &Game.Probe));
		TestTrue(TEXT("Entry background task accepted"),
			Tracker.ScheduleBackground(RunEntryTaskProbe, DestroyEntryTaskProbe, &Background.Probe));
		TestEqual(TEXT("Game-thread task stays staged inside entry"), Game.RunDelta(), 0);
		TestEqual(TEXT("Background task stays staged inside entry"), Background.RunDelta(), 0);
	};
	// A worker thread cannot be part of the entry stack; the token is the only
	// attribution. Queue game-thread work so failure cancellation is deterministic.
	const auto SubmitFromWorker = [&](uint64 Token, const FEntryTaskSnapshot& Worker)
	{
		std::atomic<bool> bAccepted{false};
		Async(EAsyncExecution::Thread, [&]
		{
			bAccepted.store(Tracker.ScheduleGameThreadForToken(
				RunEntryTaskProbe, DestroyEntryTaskProbe, &Worker.Probe, Token));
		}).Wait();
		TestTrue(TEXT("Worker-thread token task accepted"), bAccepted.load());
	};

	TestEqual(TEXT("First owner committed"), Host.RunModuleEntry([&]
	{
		Submit(CommittedGame, CommittedBackground);
		SubmitFromWorker(CommittedToken, CommittedWorker);
		return Ok;
	}, nullptr, nullptr, CommittedToken), Ok);
	TestEqual(TEXT("Second owner rolled back"), Host.RunModuleEntry([&]
	{
		Submit(FailedGame, FailedBackground);
		SubmitFromWorker(FailedToken, FailedWorker);
		return Failure;
	}, nullptr, nullptr, FailedToken), Failure);

	CheckFailedEntryTaskProbes(*this, FailedGame, FailedBackground, FailedWorker);
	ADD_LATENT_AUTOMATION_COMMAND(FCheckEntryTaskProbes(*this, CommittedGame, CommittedBackground,
		CommittedWorker, FailedGame, FailedBackground, FailedWorker));
	return true;
}

#endif // WITH_DEV_AUTOMATION_TESTS

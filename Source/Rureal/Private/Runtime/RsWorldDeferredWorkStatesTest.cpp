#include "Misc/AutomationTest.h"

#if WITH_DEV_AUTOMATION_TESTS

#include "Engine/AssetManager.h"
#include "Engine/StreamableManager.h"
#include "Engine/World.h"
#include "HAL/IConsoleManager.h"
#include "HAL/PlatformTime.h"
#include "Misc/ScopeExit.h"
#include "RsKeyedBinding.h"
#include "Runtime/RsObjectId.h"
#include "TimerManager.h"
#include "UObject/SoftObjectPath.h"

namespace RurealWorldDeferredWorkStatesTest
{

// M4-06: 延时/计时器与异步加载的完整结果状态。
// 计时器覆盖一次性成功、循环触发、显式取消与拒绝；异步加载覆盖主机拒绝、
// 显式取消后不再完成，以及成功完成后的载荷释放。跨 World 清除、自取消和
// World 销毁已有独立回归，这里不重复。
namespace
{
	constexpr ANSICHAR DeferredAssetPath[] = "/Engine/BasicShapes/Cube.Cube";

	using FSetWorldTimer = uint64 (RUREAL_KEYED_CC *)(UObject*, Rureal::KeyedAbi::PayloadCallback,
		Rureal::KeyedAbi::PayloadCallback, void*, float, bool);
	using FClearWorldTimer = bool (RUREAL_KEYED_CC *)(UObject*, uint64);
	using FRequestAsyncLoad = uint64 (RUREAL_KEYED_CC *)(UObject*, const ANSICHAR*,
		void (*)(void*, uint64, bool), Rureal::KeyedAbi::PayloadCallback, void*);
	using FCancelAsyncLoad = bool (RUREAL_KEYED_CC *)(uint64);

	template <typename T>
	T ResolveBinding(const ANSICHAR* Binder, const ANSICHAR* Key)
	{
		return reinterpret_cast<T>(FRsBindsRegistry::GetBoundFunction(Binder, Key,
			GetRurealFunctionSize(static_cast<T>(nullptr))));
	}

	struct FDeferredTimerProbe
	{
		static void OnTimer(void* Payload) { ++static_cast<FDeferredTimerProbe*>(Payload)->Calls; }
		static void OnDestroy(void* Payload) { ++static_cast<FDeferredTimerProbe*>(Payload)->Destructions; }

		int32 Calls = 0;
		int32 Destructions = 0;
	};

	struct FDeferredLoadProbe
	{
		static void OnComplete(void* Payload, uint64 ObjectId, bool bSucceeded)
		{
			FDeferredLoadProbe& Probe = *static_cast<FDeferredLoadProbe*>(Payload);
			++Probe.Completions;
			Probe.ObjectId = ObjectId;
			Probe.bSucceeded = bSucceeded;
		}

		static void OnDestroy(void* Payload)
		{
			FDeferredLoadProbe& Probe = *static_cast<FDeferredLoadProbe*>(Payload);
			++Probe.Destructions;
			Probe.CompletionsAtDestroy = Probe.Completions;
		}

		int32 Completions = 0;
		int32 Destructions = 0;
		int32 CompletionsAtDestroy = 0;
		uint64 ObjectId = 0;
		bool bSucceeded = false;
	};

	class FExerciseTimerStates final : public IAutomationLatentCommand
	{
	public:
		FExerciseTimerStates(FAutomationTestBase& InTest, FSetWorldTimer InSetTimer, FClearWorldTimer InClearTimer)
			: Test(InTest), SetTimer(InSetTimer), ClearTimer(InClearTimer)
		{
		}

		~FExerciseTimerStates() override
		{
			DestroyWorld();
		}

		bool Update() override
		{
			if (World == nullptr)
			{
				return !Start();
			}
			if (GFrameCounter == StartFrame)
			{
				return false;
			}

			if (FPlatformTime::Seconds() >= Deadline)
			{
				Test.AddError(TEXT("Timer state matrix did not advance before the deadline."));
				DestroyWorld();
				return true;
			}

			switch (Step)
			{
			case 0:
			{
				// One manager tick per frame; UE refuses a second tick in the same frame.
				World->GetTimerManager().Tick(5.0f);
				if (OneShot.Calls == OneShotBefore.Calls && Looping.Calls == LoopingBefore.Calls)
				{
					return false;
				}
				Test.TestTrue(TEXT("The one-shot timer fired at least once"),
					OneShot.Calls - OneShotBefore.Calls > 0);
				Test.TestEqual(TEXT("The one-shot timer released its payload after firing"),
					OneShot.Destructions - OneShotBefore.Destructions, 1);
				Test.TestTrue(TEXT("The looping timer fired at least once"),
					Looping.Calls - LoopingBefore.Calls > 0);
				Test.TestEqual(TEXT("The looping timer keeps its payload across a fire"),
					Looping.Destructions - LoopingBefore.Destructions, 0);
				ClearTimer(World, OneShotId);
				Test.TestTrue(TEXT("The looping timer cancels explicitly"),
					ClearTimer(World, LoopingId));
				Test.TestEqual(TEXT("Explicit cancel released the looping payload immediately"),
					Looping.Destructions - LoopingBefore.Destructions, 1);
				Test.TestFalse(TEXT("A second cancel of the looping timer is rejected"),
					ClearTimer(World, LoopingId));

				// A rejected registration never takes ownership of the payload.
				RejectedId = SetTimer(nullptr, FDeferredTimerProbe::OnTimer,
					FDeferredTimerProbe::OnDestroy, &Rejected, 1.0f, false);
				Test.TestEqual(TEXT("A timer without a world context is rejected"),
					static_cast<int64>(RejectedId), int64(0));
				Test.TestEqual(TEXT("The rejected timer never fired"), Rejected.Calls, 0);
				Test.TestEqual(TEXT("The rejected timer payload stayed with the caller"),
					Rejected.Destructions, 0);
				OneShotBefore = OneShot;
				LoopingBefore = Looping;
				++Step;
				return false;
			}
			case 1:
			{
				World->GetTimerManager().Tick(5.0f);
				Test.TestEqual(TEXT("The cancelled looping timer did not fire again"),
					Looping.Calls - LoopingBefore.Calls, 0);
				Test.TestEqual(TEXT("The one-shot timer did not fire again"),
					OneShot.Calls - OneShotBefore.Calls, 0);
				Test.TestEqual(TEXT("No payload was released a second time"),
					OneShot.Destructions - OneShotBefore.Destructions
						+ Looping.Destructions - LoopingBefore.Destructions, 0);
				DestroyWorld();
				return true;
			}
			default:
				return true;
			}
		}

	private:
		bool Start()
		{
			World = UWorld::CreateWorld(EWorldType::Game, false);
			if (!Test.TestNotNull(TEXT("The timer state world was created"), World))
			{
				return false;
			}

			OneShotBefore = OneShot;
			LoopingBefore = Looping;
			OneShotId = SetTimer(World, FDeferredTimerProbe::OnTimer,
				FDeferredTimerProbe::OnDestroy, &OneShot, 1.0f, false);
			LoopingId = SetTimer(World, FDeferredTimerProbe::OnTimer,
				FDeferredTimerProbe::OnDestroy, &Looping, 1.0f, true);
			if (!Test.TestTrue(TEXT("The one-shot timer registered"), OneShotId != 0)
				|| !Test.TestTrue(TEXT("The looping timer registered"), LoopingId != 0))
			{
				return false;
			}
			Test.TestEqual(TEXT("The one-shot timer has not fired before the tick"), OneShot.Calls, 0);
			Test.TestEqual(TEXT("The looping timer has not fired before the tick"), Looping.Calls, 0);
			Deadline = FPlatformTime::Seconds() + 5.0;
			StartFrame = GFrameCounter;
			Step = 0;
			return true;
		}

		void DestroyWorld()
		{
			if (World != nullptr)
			{
				World->DestroyWorld(false);
				World = nullptr;
			}
		}

		FAutomationTestBase& Test;
		FSetWorldTimer SetTimer;
		FClearWorldTimer ClearTimer;
		UWorld* World = nullptr;
		FDeferredTimerProbe OneShot;
		FDeferredTimerProbe Looping;
		FDeferredTimerProbe Rejected;
		FDeferredTimerProbe OneShotBefore;
		FDeferredTimerProbe LoopingBefore;
		uint64 OneShotId = 0;
		uint64 LoopingId = 0;
		uint64 RejectedId = 0;
		double Deadline = 0.0;
		uint64 StartFrame = 0;
		int32 Step = 0;
	};

	class FExerciseAsyncLoadOutcomes final : public IAutomationLatentCommand
	{
	public:
		FExerciseAsyncLoadOutcomes(FAutomationTestBase& InTest, FRequestAsyncLoad InRequestLoad,
			FCancelAsyncLoad InCancelLoad)
			: Test(InTest), RequestLoad(InRequestLoad), CancelLoad(InCancelLoad)
		{
		}

		~FExerciseAsyncLoadOutcomes() override
		{
			CleanUp();
		}

		bool Update() override
		{
			if (World == nullptr)
			{
				return !Start();
			}

			if (!bCancelVerified)
			{
				Test.TestEqual(TEXT("The cancelled request never completed"),
					Cancelled.Probe.Completions, 0);
				Test.TestEqual(TEXT("The cancelled request released its payload once"),
					Cancelled.Probe.Destructions, 1);
				bCancelVerified = true;

				TArray<TSharedRef<FStreamableHandle>> ExistingHandles;
				UAssetManager::Get().GetStreamableManager().GetActiveHandles(
					AssetPath, ExistingHandles, true);
				Success.Id = RequestLoad(World, DeferredAssetPath, FDeferredLoadProbe::OnComplete,
					FDeferredLoadProbe::OnDestroy, &Success.Probe);
				if (!Test.TestTrue(TEXT("The success request returned a request ID"), Success.Id != 0))
				{
					AddDeadline();
					return false;
				}
				Success.Handle = CaptureStartedHandle(AssetPath, ExistingHandles);
				if (!Test.TestTrue(TEXT("The success request started one managed handle"),
					Success.Handle.IsValid()))
				{
					AddDeadline();
					return false;
				}
				Test.TestEqual(TEXT("The success request has not completed immediately"),
					Success.Probe.Completions, 0);
				return false;
			}

			if (Success.Probe.Destructions == 0 && FPlatformTime::Seconds() < Deadline)
			{
				return false;
			}

			if (Success.Probe.Destructions == 0)
			{
				Test.AddError(TEXT("The successful async load did not complete before the deadline."));
				return true;
			}

			Test.TestEqual(TEXT("The successful request completed once"), Success.Probe.Completions, 1);
			Test.TestTrue(TEXT("The successful request reported success"), Success.Probe.bSucceeded);
			const UObject* const ExpectedAsset = AssetPath.ResolveObject();
			if (Test.TestNotNull(TEXT("The requested asset is loaded"), ExpectedAsset))
			{
				Test.TestEqual(TEXT("Completion returned the requested asset ID"),
					Success.Probe.ObjectId, Rureal::Interop::MakeObjectId(ExpectedAsset));
			}
			Test.TestEqual(TEXT("The successful request released its payload once"),
				Success.Probe.Destructions, 1);
			Test.TestEqual(TEXT("The successful request released its payload after completion"),
				Success.Probe.CompletionsAtDestroy, 1);
			Test.TestFalse(TEXT("A completed request is no longer cancellable"),
				CancelLoad(Success.Id));
			Test.TestEqual(TEXT("The cancelled request still never completed"),
				Cancelled.Probe.Completions, 0);
			Test.TestEqual(TEXT("The cancelled payload was not released again"),
				Cancelled.Probe.Destructions, 1);
			return true;
		}

	private:
		bool Start()
		{
			World = UWorld::CreateWorld(EWorldType::Game, false);
			if (!Test.TestNotNull(TEXT("The async outcome world was created"), World))
			{
				return false;
			}

			IConsoleVariable* DelegateDelay = IConsoleManager::Get().FindConsoleVariable(
				TEXT("s.StreamableDelegateDelayFrames"));
			if (!Test.TestNotNull(TEXT("The streamable delegate delay setting exists"), DelegateDelay))
			{
				return false;
			}
			PreviousDelay = DelegateDelay->GetInt();
			if (PreviousDelay != 1)
			{
				DelegateDelay->SetWithCurrentPriority(1);
			}

			// A missing world context is rejected while the host still consumes the payload.
			Rejected.Id = RequestLoad(nullptr, DeferredAssetPath, FDeferredLoadProbe::OnComplete,
				FDeferredLoadProbe::OnDestroy, &Rejected.Probe);
			Test.TestEqual(TEXT("A request without a world context is rejected"),
				static_cast<int64>(Rejected.Id), int64(0));
			Test.TestEqual(TEXT("The rejected request never completed"), Rejected.Probe.Completions, 0);
			Test.TestEqual(TEXT("The rejected request released its payload immediately"),
				Rejected.Probe.Destructions, 1);

			// Start a real request and cancel it before the deferred completion can run.
			TArray<TSharedRef<FStreamableHandle>> ExistingHandles;
			UAssetManager::Get().GetStreamableManager().GetActiveHandles(AssetPath, ExistingHandles, true);
			Cancelled.Id = RequestLoad(World, DeferredAssetPath, FDeferredLoadProbe::OnComplete,
				FDeferredLoadProbe::OnDestroy, &Cancelled.Probe);
			if (!Test.TestTrue(TEXT("The cancellable request returned an ID"), Cancelled.Id != 0))
			{
				return false;
			}
			Cancelled.Handle = CaptureStartedHandle(AssetPath, ExistingHandles);
			if (!Test.TestTrue(TEXT("The cancellable request started one managed handle"),
					Cancelled.Handle.IsValid())
				|| !Test.TestTrue(TEXT("The request can be cancelled before completion"),
					CancelLoad(Cancelled.Id)))
			{
				return false;
			}
			Test.TestTrue(TEXT("Cancelling the request cancelled its underlying handle"),
				Cancelled.Handle->WasCanceled());
			Test.TestEqual(TEXT("Cancelling released the payload once"), Cancelled.Probe.Destructions, 1);
			Test.TestEqual(TEXT("Cancelling did not complete the request"), Cancelled.Probe.Completions, 0);
			Test.TestFalse(TEXT("The cancelled request is no longer registered"), CancelLoad(Cancelled.Id));

			AddDeadline();
			return true;
		}

		TSharedPtr<FStreamableHandle> CaptureStartedHandle(const FSoftObjectPath& Path,
			const TArray<TSharedRef<FStreamableHandle>>& ExistingHandles)
		{
			FStreamableManager& Manager = UAssetManager::Get().GetStreamableManager();
			TArray<TSharedRef<FStreamableHandle>> ActiveHandles;
			Manager.GetActiveHandles(Path, ActiveHandles, true);
			ActiveHandles.RemoveAll([&ExistingHandles](const TSharedRef<FStreamableHandle>& Handle)
			{
				return ExistingHandles.Contains(Handle);
			});
			if (!Test.TestEqual(TEXT("The request started exactly one managed handle"),
				ActiveHandles.Num(), 1))
			{
				return nullptr;
			}
			return ActiveHandles[0];
		}

		void AddDeadline()
		{
			Deadline = FPlatformTime::Seconds() + 5.0;
		}

		void CleanUp()
		{
			if (World != nullptr)
			{
				World->DestroyWorld(false);
				World = nullptr;
			}
			if (Cancelled.Id != 0)
			{
				CancelLoad(Cancelled.Id);
				Cancelled.Id = 0;
			}
			if (Success.Id != 0)
			{
				CancelLoad(Success.Id);
				Success.Id = 0;
			}
			if (Cancelled.Handle.IsValid())
			{
				Cancelled.Handle->ReleaseHandle();
				Cancelled.Handle.Reset();
			}
			if (Rejected.Handle.IsValid())
			{
				Rejected.Handle->ReleaseHandle();
				Rejected.Handle.Reset();
			}
			if (Success.Handle.IsValid())
			{
				Success.Handle->ReleaseHandle();
				Success.Handle.Reset();
			}

			if (PreviousDelay >= 0)
			{
				if (IConsoleVariable* DelegateDelay = IConsoleManager::Get().FindConsoleVariable(
					TEXT("s.StreamableDelegateDelayFrames")))
				{
					DelegateDelay->SetWithCurrentPriority(PreviousDelay);
				}
				PreviousDelay = -1;
			}
		}

		struct FLoadCase
		{
			uint64 Id = 0;
			FDeferredLoadProbe Probe;
			TSharedPtr<FStreamableHandle> Handle;
		};

		FAutomationTestBase& Test;
		FRequestAsyncLoad RequestLoad;
		FCancelAsyncLoad CancelLoad;
		const FSoftObjectPath AssetPath{UTF8_TO_TCHAR(DeferredAssetPath)};
		UWorld* World = nullptr;
		FLoadCase Rejected;
		FLoadCase Cancelled;
		FLoadCase Success;
		double Deadline = 0.0;
		int32 PreviousDelay = -1;
		bool bCancelVerified = false;
	};
}

IMPLEMENT_SIMPLE_AUTOMATION_TEST(
	FRsTimerStateMatrixTest,
	"Rureal.Runtime.TimerStateMatrix",
	EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

bool FRsTimerStateMatrixTest::RunTest(const FString& Parameters)
{
	(void)Parameters;
	const FSetWorldTimer SetTimer = ResolveBinding<FSetWorldTimer>("Bind_UReflection",
		"Bind_UReflection_SetWorldTimer_v1_u64_object_payloadcallback_payloadcallback_ptr_f32_bool_c64");
	const FClearWorldTimer ClearTimer = ResolveBinding<FClearWorldTimer>("Bind_UReflection",
		"Bind_UReflection_ClearWorldTimer_v1_bool_object_u64_c64");
	if (!TestTrue(TEXT("The world timer bindings are registered"), SetTimer != nullptr && ClearTimer != nullptr))
	{
		return false;
	}

	ADD_LATENT_AUTOMATION_COMMAND(FExerciseTimerStates(*this, SetTimer, ClearTimer));
	return true;
}

IMPLEMENT_SIMPLE_AUTOMATION_TEST(
	FRsAsyncLoadOutcomeStatesTest,
	"Rureal.Runtime.AsyncLoadOutcomeStates",
	EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

bool FRsAsyncLoadOutcomeStatesTest::RunTest(const FString& Parameters)
{
	(void)Parameters;
	const FRequestAsyncLoad RequestLoad = ResolveBinding<FRequestAsyncLoad>("Bind_UReflection",
		"Bind_UReflection_RequestAsyncLoad_v1_u64_object_utf8_asyncloadcallback_payloadcallback_ptr_c64");
	const FCancelAsyncLoad CancelLoad = ResolveBinding<FCancelAsyncLoad>("Bind_UReflection",
		"Bind_UReflection_CancelAsyncLoad_v1_bool_u64_c64");
	if (!TestTrue(TEXT("The async load bindings are registered"),
		RequestLoad != nullptr && CancelLoad != nullptr))
	{
		return false;
	}

	ADD_LATENT_AUTOMATION_COMMAND(FExerciseAsyncLoadOutcomes(*this, RequestLoad, CancelLoad));
	return true;
}

} // namespace RurealWorldDeferredWorkStatesTest
#endif // WITH_DEV_AUTOMATION_TESTS

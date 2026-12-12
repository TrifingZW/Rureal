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
#include "UObject/SoftObjectPath.h"

namespace RurealWorldAsyncLoadCleanupTest
{

namespace
{
	constexpr ANSICHAR AsyncLoadFixturePath[] = "/Engine/BasicShapes/Cube.Cube";

	using FRequestAsyncLoad = uint64 (RUREAL_KEYED_CC *)(UObject*, const ANSICHAR*,
		void (*)(void*, uint64, bool), Rureal::KeyedAbi::PayloadCallback, void*);
	using FCancelAsyncLoad = bool (RUREAL_KEYED_CC *)(uint64);

	template <typename T>
	T ResolveAsyncLoadBinding(const ANSICHAR* Key)
	{
		return reinterpret_cast<T>(FRsBindsRegistry::GetBoundFunction("Bind_UReflection", Key,
			GetRurealFunctionSize(static_cast<T>(nullptr))));
	}

	struct FWorldAsyncLoadProbe
	{
		static void OnComplete(void* Payload, uint64 ObjectId, bool bSucceeded)
		{
			FWorldAsyncLoadProbe& Probe = *static_cast<FWorldAsyncLoadProbe*>(Payload);
			++Probe.Completions;
			Probe.ObjectId = ObjectId;
			Probe.bSucceeded = bSucceeded;
		}

		static void OnDestroy(void* Payload)
		{
			FWorldAsyncLoadProbe& Probe = *static_cast<FWorldAsyncLoadProbe*>(Payload);
			++Probe.Destructions;
			Probe.CompletionsAtDestroy = Probe.Completions;
		}

		int32 Completions = 0;
		int32 Destructions = 0;
		int32 CompletionsAtDestroy = 0;
		uint64 ObjectId = 0;
		bool bSucceeded = false;
	};

	struct FWorldAsyncLoadCase
	{
		void DestroyWorld()
		{
			if (World != nullptr)
			{
				World->DestroyWorld(false);
				World = nullptr;
			}
		}

		void CleanUp(FCancelAsyncLoad CancelLoad)
		{
			if (Id != 0)
			{
				CancelLoad(Id);
			}
			DestroyWorld();
			if (Handle.IsValid())
			{
				// The production request uses a manager-owned handle, including on success.
				Handle->ReleaseHandle();
			}
		}

		UWorld* World = nullptr;
		uint64 Id = 0;
		FWorldAsyncLoadProbe Probe;
		TSharedPtr<FStreamableHandle> Handle;
	};

	class FExerciseWorldAsyncLoadCleanup final : public IAutomationLatentCommand
	{
	public:
		FExerciseWorldAsyncLoadCleanup(FAutomationTestBase& InTest, FRequestAsyncLoad InRequestLoad,
			FCancelAsyncLoad InCancelLoad)
			: Test(InTest), RequestLoad(InRequestLoad), CancelLoad(InCancelLoad)
		{
		}

		~FExerciseWorldAsyncLoadCleanup() override
		{
			Destroyed.CleanUp(CancelLoad);
			Survivor.CleanUp(CancelLoad);
		}

		bool Update() override
		{
			if (Deadline == 0.0)
			{
				return !Start();
			}

			if (Survivor.Probe.Destructions == 0 && FPlatformTime::Seconds() < Deadline)
			{
				return false;
			}

			Test.TestEqual(TEXT("The surviving request completed once"), Survivor.Probe.Completions, 1);
			Test.TestTrue(TEXT("The surviving request completed successfully"), Survivor.Probe.bSucceeded);
			const UObject* ExpectedAsset = AssetPath.ResolveObject();
			if (Test.TestNotNull(TEXT("The requested asset is loaded"), ExpectedAsset))
			{
				Test.TestEqual(TEXT("Completion returned the requested asset ID"),
					Survivor.Probe.ObjectId, Rureal::Interop::MakeObjectId(ExpectedAsset));
			}
			Test.TestEqual(TEXT("The surviving request released its payload once"), Survivor.Probe.Destructions, 1);
			Test.TestEqual(TEXT("The surviving request released its payload after completion"),
				Survivor.Probe.CompletionsAtDestroy, 1);
			Test.TestFalse(TEXT("The completed request is no longer cancellable"), CancelLoad(Survivor.Id));
			Test.TestEqual(TEXT("The cancelled request never completed"), Destroyed.Probe.Completions, 0);
			Test.TestEqual(TEXT("The cancelled payload was not released again"), Destroyed.Probe.Destructions, 1);
			return true;
		}

	private:
		bool RequestPendingLoad(FWorldAsyncLoadCase& Load)
		{
			FStreamableManager& Manager = UAssetManager::Get().GetStreamableManager();
			TArray<TSharedRef<FStreamableHandle>> ExistingHandles;
			Manager.GetActiveHandles(AssetPath, ExistingHandles, true);

			Load.Id = RequestLoad(Load.World, AsyncLoadFixturePath, FWorldAsyncLoadProbe::OnComplete,
				FWorldAsyncLoadProbe::OnDestroy, &Load.Probe);
			if (!Test.TestTrue(TEXT("The async load binding returned a request ID"), Load.Id != 0))
			{
				return false;
			}

			// Diff only the handles added by this request; the editor may already use this asset.
			TArray<TSharedRef<FStreamableHandle>> ActiveHandles;
			Manager.GetActiveHandles(AssetPath, ActiveHandles, true);
			ActiveHandles.RemoveAll([&ExistingHandles](const TSharedRef<FStreamableHandle>& Handle)
			{
				return ExistingHandles.Contains(Handle);
			});
			if (!Test.TestEqual(TEXT("The binding started one managed streamable handle"), ActiveHandles.Num(), 1))
			{
				return false;
			}
			Load.Handle = ActiveHandles[0];
			return Test.TestEqual(TEXT("The request has not completed before teardown"), Load.Probe.Completions, 0)
				&& Test.TestEqual(TEXT("The pending request still owns its payload"), Load.Probe.Destructions, 0);
		}

		bool Start()
		{
			Destroyed.World = UWorld::CreateWorld(EWorldType::Game, false);
			Survivor.World = UWorld::CreateWorld(EWorldType::Game, false);
			if (!Test.TestNotNull(TEXT("The world to tear down was created"), Destroyed.World)
				|| !Test.TestNotNull(TEXT("The surviving world was created"), Survivor.World))
			{
				return false;
			}

			IConsoleVariable* DelegateDelay = IConsoleManager::Get().FindConsoleVariable(
				TEXT("s.StreamableDelegateDelayFrames"));
			if (!Test.TestNotNull(TEXT("The streamable delegate delay setting exists"), DelegateDelay))
			{
				return false;
			}

			// Keep even a cached asset's completion delegate pending until after teardown.
			const int32 PreviousDelay = DelegateDelay->GetInt();
			if (PreviousDelay != 1)
			{
				DelegateDelay->SetWithCurrentPriority(1);
			}
			ON_SCOPE_EXIT
			{
				if (PreviousDelay != 1)
				{
					DelegateDelay->SetWithCurrentPriority(PreviousDelay);
				}
			};

			if (!RequestPendingLoad(Destroyed) || !RequestPendingLoad(Survivor))
			{
				return false;
			}

			Destroyed.DestroyWorld();
			Test.TestTrue(TEXT("World teardown cancelled the underlying streamable handle"), Destroyed.Handle->WasCanceled());
			Test.TestEqual(TEXT("World teardown released the cancelled payload once"), Destroyed.Probe.Destructions, 1);
			Test.TestFalse(TEXT("The cancelled request is no longer registered"), CancelLoad(Destroyed.Id));
			Test.TestFalse(TEXT("World teardown did not cancel the surviving handle"), Survivor.Handle->WasCanceled());
			Test.TestEqual(TEXT("World teardown left the surviving payload alone"), Survivor.Probe.Destructions, 0);
			Deadline = FPlatformTime::Seconds() + 5.0;
			return true;
		}

		FAutomationTestBase& Test;
		FRequestAsyncLoad RequestLoad;
		FCancelAsyncLoad CancelLoad;
		const FSoftObjectPath AssetPath{UTF8_TO_TCHAR(AsyncLoadFixturePath)};
		FWorldAsyncLoadCase Destroyed;
		FWorldAsyncLoadCase Survivor;
		double Deadline = 0.0;
	};
}

IMPLEMENT_SIMPLE_AUTOMATION_TEST(FRsWorldAsyncLoadCleanupTest, "Rureal.Runtime.WorldAsyncLoadCleanupIsolation",
	EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

bool FRsWorldAsyncLoadCleanupTest::RunTest(const FString& Parameters)
{
	(void)Parameters;
	const FRequestAsyncLoad RequestLoad = ResolveAsyncLoadBinding<FRequestAsyncLoad>(
		"Bind_UReflection_RequestAsyncLoad_v1_u64_object_utf8_asyncloadcallback_payloadcallback_ptr_c64");
	const FCancelAsyncLoad CancelLoad = ResolveAsyncLoadBinding<FCancelAsyncLoad>(
		"Bind_UReflection_CancelAsyncLoad_v1_bool_u64_c64");
	if (!TestTrue(TEXT("The async load bindings are registered"), RequestLoad != nullptr && CancelLoad != nullptr))
	{
		return false;
	}

	ADD_LATENT_AUTOMATION_COMMAND(FExerciseWorldAsyncLoadCleanup(*this, RequestLoad, CancelLoad));
	return true;
}

} // namespace RurealWorldAsyncLoadCleanupTest
#endif // WITH_DEV_AUTOMATION_TESTS

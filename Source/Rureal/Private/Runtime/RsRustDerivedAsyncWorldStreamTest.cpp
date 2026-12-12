#include "Misc/AutomationTest.h"

#if WITH_DEV_AUTOMATION_TESTS && WITH_EDITOR

#include "Async/RurealAsyncActions.h"
#include "Engine/AssetManager.h"
#include "Engine/Engine.h"
#include "Engine/GameInstance.h"
#include "Engine/StreamableManager.h"
#include "Engine/World.h"
#include "HAL/IConsoleManager.h"
#include "HAL/PlatformTime.h"
#include "Interop/RsInterop.h"
#include "Misc/Guid.h"
#include "Misc/ScopeExit.h"
#include "Rureal.h"
#include "RsKeyedBinding.h"
#include "Runtime/RsObjectId.h"
#include "Runtime/RsRuntimeHost.h"
#include "Types/RsClass.h"
#include "Types/RsFunction.h"
#include "UObject/Package.h"
#include "UObject/SoftObjectPath.h"
#include "UObject/StrongObjectPtr.h"

namespace RurealRustDerivedWorldStreamTest
{

// M4-06 cross-scenario: a Rust-derived cancellable async action starts real asset
// streams from inside ReceiveActivate, one bound to a world that is destroyed while
// the stream is pending and one that survives. The existing Rust-derived fixture
// covers dispatch alone; the world-stream fixtures cover Blueprint and raw bindings.
// This one keeps the production Rust descriptor path, a real streamed asset, world
// teardown, and cancellation on the same instance.
namespace
{
	constexpr ANSICHAR RustDerivedStreamAssetPath[] = "/Engine/BasicShapes/Cube.Cube";

	using Rureal::Interop::EScriptFunctionFlags;
	using Rureal::Interop::FRsScriptCallContext;
	using Rureal::Interop::FRsScriptClassDescriptor;
	using Rureal::Interop::FRsScriptFunctionDescriptor;

	using FRequestAsyncLoad = uint64 (RUREAL_KEYED_CC *)(UObject*, const ANSICHAR*,
		void (*)(void*, uint64, bool), Rureal::KeyedAbi::PayloadCallback, void*);
	using FCancelAsyncLoad = bool (RUREAL_KEYED_CC *)(uint64);

	template <typename T>
	T ResolveAsyncLoadBinding(const ANSICHAR* Key)
	{
		return reinterpret_cast<T>(FRsBindsRegistry::GetBoundFunction("Bind_UReflection", Key,
			GetRurealFunctionSize(static_cast<T>(nullptr))));
	}

	struct FRustDerivedLoadObservation
	{
		static void OnComplete(void* Payload, uint64 ObjectId, bool bSucceeded)
		{
			FRustDerivedLoadObservation& Observation = *static_cast<FRustDerivedLoadObservation*>(Payload);
			++Observation.Completions;
			Observation.ObjectId = ObjectId;
			Observation.bSucceeded = bSucceeded;
		}

		static void OnDestroy(void* Payload)
		{
			FRustDerivedLoadObservation& Observation = *static_cast<FRustDerivedLoadObservation*>(Payload);
			++Observation.Destructions;
			Observation.CompletionsAtDestroy = Observation.Completions;
		}

		int32 Completions = 0;
		int32 Destructions = 0;
		int32 CompletionsAtDestroy = 0;
		uint64 ObjectId = 0;
		bool bSucceeded = false;
	};

	struct FRustDerivedStreamProbe
	{
		FRustDerivedLoadObservation Doomed;
		FRustDerivedLoadObservation Survivor;
		FRequestAsyncLoad RequestLoad = nullptr;
		UWorld* DoomedWorld = nullptr;
		UWorld* SurvivorWorld = nullptr;
		uint64 DoomedLoadId = 0;
		uint64 SurvivorLoadId = 0;
		int32 Activations = 0;
		int32 Cancellations = 0;
		bool bResolvedActivate = false;
		bool bResolvedCancel = false;
		bool bActiveDuringActivate = false;
		bool bRegisteredDuringActivate = false;
		bool bRegisteredDuringCancel = false;
		bool bBroadcastDuringCancel = false;
		bool bReenteredCancel = false;
	};

	// The script events run synchronously from Activate/Cancel; each call installs a local
	// guard so the probe stays alive across any reentrant dispatch during that call.
	FRustDerivedStreamProbe* ActiveRustDerivedStreamProbe = nullptr;

	URurealCancellableAsyncAction* ResolveRustDerivedStreamAction(uint64 ObjectId)
	{
		return Cast<URurealCancellableAsyncAction>(
			FRurealModule::Get().GetRuntimeHost().ResolveObjectId(ObjectId));
	}

	int32 InvokeRustAsyncActivate(uint64 ObjectId, const FRsScriptCallContext* Context)
	{
		(void)Context;
		FRustDerivedStreamProbe* Probe = ActiveRustDerivedStreamProbe;
		if (Probe == nullptr)
		{
			return 0;
		}

		++Probe->Activations;
		if (URurealCancellableAsyncAction* Action = ResolveRustDerivedStreamAction(ObjectId))
		{
			Probe->bResolvedActivate = true;
			Probe->bActiveDuringActivate |= Action->IsActive();
			Probe->bRegisteredDuringActivate |= Action->IsRegistered();
		}

		// The generated Rust trampoline would call the async-load binding here. Both
		// requests stay owned by the worlds, not by the action, so teardown order is
		// observable independently.
		if (Probe->RequestLoad != nullptr && Probe->DoomedWorld != nullptr
			&& Probe->SurvivorWorld != nullptr)
		{
			Probe->DoomedLoadId = Probe->RequestLoad(Probe->DoomedWorld, RustDerivedStreamAssetPath,
				&FRustDerivedLoadObservation::OnComplete, &FRustDerivedLoadObservation::OnDestroy,
				&Probe->Doomed);
			Probe->SurvivorLoadId = Probe->RequestLoad(Probe->SurvivorWorld, RustDerivedStreamAssetPath,
				&FRustDerivedLoadObservation::OnComplete, &FRustDerivedLoadObservation::OnDestroy,
				&Probe->Survivor);
		}
		return 0;
	}

	int32 InvokeRustAsyncCancel(uint64 ObjectId, const FRsScriptCallContext* Context)
	{
		(void)Context;
		FRustDerivedStreamProbe* Probe = ActiveRustDerivedStreamProbe;
		if (Probe == nullptr)
		{
			return 0;
		}

		++Probe->Cancellations;
		if (URurealCancellableAsyncAction* Action = ResolveRustDerivedStreamAction(ObjectId))
		{
			Probe->bResolvedCancel = true;
			// URurealCancellableAsyncAction::Cancel marks cancellation, runs the native
			// cleanup, and only then dispatches this event.
			Probe->bRegisteredDuringCancel |= Action->IsRegistered();
			Probe->bBroadcastDuringCancel |= Action->ShouldBroadcastDelegates();
			if (!Probe->bReenteredCancel)
			{
				Probe->bReenteredCancel = true;
				Action->Cancel();
			}
		}
		return 0;
	}

	/** Owns the UTF-8 strings and function table borrowed by the class descriptor. */
	struct FRustDerivedStreamFixture
	{
		FRustDerivedStreamFixture(const FString& InClassName, const FString& BasePath)
			: ClassNameUtf8(*InClassName)
			, BasePathUtf8(*BasePath)
		{
			const uint32 EventFlag = static_cast<uint32>(EScriptFunctionFlags::Event);

			Functions[0].Name = "ReceiveActivate";
			Functions[0].Flags = EventFlag;
			Functions[0].Invoke = &InvokeRustAsyncActivate;

			Functions[1].Name = "ReceiveCancel";
			Functions[1].Flags = EventFlag;
			Functions[1].Invoke = &InvokeRustAsyncCancel;

			Descriptor.AbiVersion = Rureal::Interop::ScriptAbiVersion;
			Descriptor.Size = sizeof(Descriptor);
			Descriptor.ClassName = ClassNameUtf8.Get();
			Descriptor.BaseClassPath = BasePathUtf8.Get();
			Descriptor.Functions = Functions;
			Descriptor.FunctionCount = static_cast<int32>(UE_ARRAY_COUNT(Functions));
		}

		FRsScriptFunctionDescriptor Functions[2] = {};
		FRsScriptClassDescriptor Descriptor = {};
		FTCHARToUTF8 ClassNameUtf8;
		FTCHARToUTF8 BasePathUtf8;
	};

	class FExerciseRustDerivedWorldStreamDestroy final : public IAutomationLatentCommand
	{
	public:
		FExerciseRustDerivedWorldStreamDestroy(FAutomationTestBase& InTest,
			FRequestAsyncLoad InRequestLoad, FCancelAsyncLoad InCancelLoad)
			: Test(InTest)
			, CancelLoad(InCancelLoad)
			, ClassName(FString::Printf(TEXT("URustDerivedWorldStream%s"),
				*FGuid::NewGuid().ToString(EGuidFormats::Digits)))
			, Fixture(ClassName, URurealCancellableAsyncAction::StaticClass()->GetPathName())
		{
			Probe.RequestLoad = InRequestLoad;
		}

		~FExerciseRustDerivedWorldStreamDestroy() override
		{
			Cleanup();
		}

		bool Update() override
		{
			if (!bStarted)
			{
				return !Start();
			}

			if (!bFinished)
			{
				if (Probe.Survivor.Destructions == 0 && FPlatformTime::Seconds() < Deadline)
				{
					return false;
				}
				Finish();
			}
			return true;
		}

	private:
		bool Start()
		{
			bStarted = true;
			if (!Test.TestTrue(TEXT("Rust-derived world-stream dispatch runs on the game thread"),
				IsInGameThread()))
			{
				return false;
			}

			FRurealRuntimeHost& Host = FRurealModule::Get().GetRuntimeHost();
			if (!Test.TestTrue(TEXT("The host registers a Rust-derived cancellable async class"),
				Host.RegisterScriptClass(&Fixture.Descriptor)))
			{
				return false;
			}

			URsClass* const ScriptClass = Host.FindScriptClass(FName(*ClassName));
			if (!Test.TestNotNull(TEXT("The Rust-derived world-stream class is published"), ScriptClass)
				|| !Test.TestTrue(TEXT("The class derives from the cancellable async base and is concrete"),
					ScriptClass->IsChildOf(URurealCancellableAsyncAction::StaticClass())
					&& !ScriptClass->HasAnyClassFlags(CLASS_Abstract)))
			{
				return false;
			}

			URsFunction* const ActivateFunction = Cast<URsFunction>(
				ScriptClass->FindFunctionByName(TEXT("ReceiveActivate")));
			URsFunction* const CancelFunction = Cast<URsFunction>(
				ScriptClass->FindFunctionByName(TEXT("ReceiveCancel")));
			if (!Test.TestNotNull(TEXT("The Rust override of ReceiveActivate is published"), ActivateFunction)
				|| !Test.TestNotNull(TEXT("The Rust override of ReceiveCancel is published"), CancelFunction))
			{
				return false;
			}

			const uint32 NativeEvent = FUNC_Native | FUNC_BlueprintEvent;
			Test.TestTrue(TEXT("ReceiveActivate is a native script override"),
				(ActivateFunction->FunctionFlags & NativeEvent) == NativeEvent
				&& ActivateFunction->RustBinding != nullptr
				&& ActivateFunction->RustBinding->Invoke == &InvokeRustAsyncActivate);
			Test.TestTrue(TEXT("ReceiveCancel is a native script override"),
				(CancelFunction->FunctionFlags & NativeEvent) == NativeEvent
				&& CancelFunction->RustBinding != nullptr
				&& CancelFunction->RustBinding->Invoke == &InvokeRustAsyncCancel);

			Probe.DoomedWorld = UWorld::CreateWorld(EWorldType::Game, false);
			Probe.SurvivorWorld = UWorld::CreateWorld(EWorldType::Game, false);
			if (!Test.TestNotNull(TEXT("The world to tear down was created"), Probe.DoomedWorld)
				|| !Test.TestNotNull(TEXT("The surviving world was created"), Probe.SurvivorWorld))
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

			GameInstance.Reset(NewObject<UGameInstance>());
			Action.Reset(NewObject<URurealCancellableAsyncAction>(GetTransientPackage(), ScriptClass));
			if (!Test.TestNotNull(TEXT("The Rust-derived async instance exists"), Action.Get()))
			{
				return false;
			}

			Action->RegisterWithGameInstanceForTest(GameInstance.Get());
			if (!Test.TestTrue(TEXT("The registered Rust-derived action can broadcast"),
				Action->ShouldBroadcastDelegates())
				|| !Test.TestTrue(TEXT("The registered Rust-derived action is registered"),
					Action->IsRegistered()))
			{
				return false;
			}

			{
				TGuardValue<FRustDerivedStreamProbe*> SetProbe(ActiveRustDerivedStreamProbe, &Probe);
				TGuardValue<bool> AllowScriptExecution(GAllowActorScriptExecutionInEditor, true);
				Action->Activate();
			}
			Test.TestEqual(TEXT("ReceiveActivate dispatched exactly once"), Probe.Activations, 1);
			Test.TestTrue(TEXT("The script callback received the live action id"), Probe.bResolvedActivate);
			Test.TestTrue(TEXT("The script callback observed native activation first"),
				Probe.bActiveDuringActivate);
			Test.TestTrue(TEXT("Activation kept the action registered"), Probe.bRegisteredDuringActivate);

			if (!Test.TestTrue(TEXT("The Rust-derived activation requested the doomed-world stream"),
					Probe.DoomedLoadId != 0)
				|| !Test.TestTrue(TEXT("The Rust-derived activation requested the surviving stream"),
					Probe.SurvivorLoadId != 0))
			{
				return false;
			}
			if (!Test.TestEqual(TEXT("The doomed-world stream has not completed before teardown"),
					Probe.Doomed.Completions, 0)
				|| !Test.TestEqual(TEXT("The doomed-world stream still owns its payload"),
					Probe.Doomed.Destructions, 0)
				|| !Test.TestEqual(TEXT("The surviving stream has not completed before teardown"),
					Probe.Survivor.Completions, 0)
				|| !Test.TestEqual(TEXT("The surviving stream still owns its payload"),
					Probe.Survivor.Destructions, 0))
			{
				return false;
			}

			// World cleanup must cancel only the stream bound to the destroyed world and
			// release that payload exactly once without running the completion callback.
			Probe.DoomedWorld->DestroyWorld(false);
			Probe.DoomedWorld = nullptr;
			Test.TestEqual(TEXT("World teardown released the Rust-derived stream payload once"),
				Probe.Doomed.Destructions, 1);
			Test.TestEqual(TEXT("World teardown did not complete the destroyed world's stream"),
				Probe.Doomed.Completions, 0);
			Test.TestFalse(TEXT("The destroyed world's stream is no longer cancellable"),
				CancelLoad(Probe.DoomedLoadId));
			Test.TestEqual(TEXT("World teardown left the surviving stream payload pending"),
				Probe.Survivor.Destructions, 0);
			Test.TestEqual(TEXT("World teardown left the surviving stream pending"),
				Probe.Survivor.Completions, 0);

			Deadline = FPlatformTime::Seconds() + 5.0;
			return true;
		}

		void Finish()
		{
			bFinished = true;
			FRurealRuntimeHost& Host = FRurealModule::Get().GetRuntimeHost();

			if (Probe.Survivor.Destructions == 0)
			{
				Test.AddError(TEXT("The surviving Rust-derived stream did not complete before the deadline."));
			}
			else
			{
				Test.TestEqual(TEXT("The surviving stream completed once"), Probe.Survivor.Completions, 1);
				Test.TestTrue(TEXT("The surviving stream completed successfully"), Probe.Survivor.bSucceeded);
				const UObject* const ExpectedAsset =
					FSoftObjectPath(UTF8_TO_TCHAR(RustDerivedStreamAssetPath)).ResolveObject();
				if (Test.TestNotNull(TEXT("The requested streamed asset is loaded"), ExpectedAsset))
				{
					Test.TestEqual(TEXT("Completion returned the real streamed asset ID"),
						Probe.Survivor.ObjectId, Rureal::Interop::MakeObjectId(ExpectedAsset));
				}
				Test.TestEqual(TEXT("The surviving stream released its payload once"),
					Probe.Survivor.Destructions, 1);
				Test.TestEqual(TEXT("The surviving stream released its payload after completion"),
					Probe.Survivor.CompletionsAtDestroy, 1);
				Test.TestFalse(TEXT("The completed stream is no longer cancellable"),
					CancelLoad(Probe.SurvivorLoadId));
			}

			Test.TestEqual(TEXT("The destroyed world's stream never completed"), Probe.Doomed.Completions, 0);
			Test.TestEqual(TEXT("The destroyed world's payload was not released again"),
				Probe.Doomed.Destructions, 1);

			// Cancel the same Rust-derived instance after both stream crossings. Native
			// cleanup must still run before ReceiveCancel and must not touch either payload.
			if (Action.IsValid())
			{
				{
					TGuardValue<FRustDerivedStreamProbe*> SetProbe(ActiveRustDerivedStreamProbe, &Probe);
					TGuardValue<bool> AllowScriptExecution(GAllowActorScriptExecutionInEditor, true);
					Action->Cancel();
				}
				Test.TestEqual(TEXT("ReceiveCancel dispatched exactly once"), Probe.Cancellations, 1);
				Test.TestTrue(TEXT("The cancellation callback received the live action id"),
					Probe.bResolvedCancel);
				Test.TestFalse(TEXT("Native cleanup unregistered before ReceiveCancel"),
					Probe.bRegisteredDuringCancel);
				Test.TestFalse(TEXT("Native cleanup disabled broadcasting before ReceiveCancel"),
					Probe.bBroadcastDuringCancel);
				Test.TestTrue(TEXT("ReceiveCancel reentered Cancel on the same instance"),
					Probe.bReenteredCancel);
				Test.TestFalse(TEXT("The cancelled action is unregistered"), Action->IsRegistered());
				Test.TestFalse(TEXT("The cancelled action is inactive"), Action->IsActive());
				Test.TestEqual(TEXT("Cancelling after world teardown did not release the doomed payload again"),
					Probe.Doomed.Destructions, 1);
				if (Probe.Survivor.Destructions != 0)
				{
					Test.TestEqual(TEXT("Cancelling did not release the survivor payload again"),
						Probe.Survivor.Destructions, 1);
				}

				{
					TGuardValue<FRustDerivedStreamProbe*> SetProbe(ActiveRustDerivedStreamProbe, &Probe);
					TGuardValue<bool> AllowScriptExecution(GAllowActorScriptExecutionInEditor, true);
					Action->Cancel();
				}
				Test.TestEqual(TEXT("Repeating Cancel after stream crossings did not redispatch ReceiveCancel"),
					Probe.Cancellations, 1);
				Test.TestEqual(TEXT("ReceiveActivate binding recorded one successful invoke"),
					Host.GetFunctionInvokeCount(FName(*ClassName), FName(TEXT("ReceiveActivate"))), 1);
				Test.TestEqual(TEXT("ReceiveCancel binding recorded one successful invoke"),
					Host.GetFunctionInvokeCount(FName(*ClassName), FName(TEXT("ReceiveCancel"))), 1);
			}

			Cleanup();
		}

		void Cleanup()
		{
			if (Action.IsValid())
			{
				if (Action->IsRegistered())
				{
					Action->Cancel();
				}
				Action.Reset();
			}
			GameInstance.Reset();

			if (Probe.DoomedWorld != nullptr)
			{
				Probe.DoomedWorld->DestroyWorld(false);
				Probe.DoomedWorld = nullptr;
			}
			if (Probe.SurvivorWorld != nullptr)
			{
				Probe.SurvivorWorld->DestroyWorld(false);
				Probe.SurvivorWorld = nullptr;
			}
			if (Probe.DoomedLoadId != 0)
			{
				CancelLoad(Probe.DoomedLoadId);
				Probe.DoomedLoadId = 0;
			}
			if (Probe.SurvivorLoadId != 0)
			{
				CancelLoad(Probe.SurvivorLoadId);
				Probe.SurvivorLoadId = 0;
			}

		}

		FAutomationTestBase& Test;
		FCancelAsyncLoad CancelLoad;
		const FString ClassName;
		FRustDerivedStreamFixture Fixture;
		FRustDerivedStreamProbe Probe;
		TStrongObjectPtr<UGameInstance> GameInstance;
		TStrongObjectPtr<URurealCancellableAsyncAction> Action;
		double Deadline = 0.0;
		bool bStarted = false;
		bool bFinished = false;
	};
}

IMPLEMENT_SIMPLE_AUTOMATION_TEST(
	FRsRustDerivedAsyncWorldStreamTest,
	"Rureal.Async.RustDerivedWorldStreamDestroy",
	EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

bool FRsRustDerivedAsyncWorldStreamTest::RunTest(const FString& Parameters)
{
	(void)Parameters;
	const FRequestAsyncLoad RequestLoad = ResolveAsyncLoadBinding<FRequestAsyncLoad>(
		"Bind_UReflection_RequestAsyncLoad_v1_u64_object_utf8_asyncloadcallback_payloadcallback_ptr_c64");
	const FCancelAsyncLoad CancelLoad = ResolveAsyncLoadBinding<FCancelAsyncLoad>(
		"Bind_UReflection_CancelAsyncLoad_v1_bool_u64_c64");
	if (!TestTrue(TEXT("The async load bindings are registered"),
		RequestLoad != nullptr && CancelLoad != nullptr))
	{
		return false;
	}

	ADD_LATENT_AUTOMATION_COMMAND(FExerciseRustDerivedWorldStreamDestroy(*this, RequestLoad, CancelLoad));
	return true;
}

} // namespace RurealRustDerivedWorldStreamTest
#endif // WITH_DEV_AUTOMATION_TESTS && WITH_EDITOR

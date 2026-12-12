#include "Misc/AutomationTest.h"

#if WITH_DEV_AUTOMATION_TESTS && WITH_EDITOR

#include "Async/RurealAsyncActions.h"
#include "Engine/Engine.h"
#include "Engine/GameInstance.h"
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

namespace RurealSecondPieIsolationTest
{

// M4-06 cross-scenario: a Rust-derived cancellable async action starts a real
// world-scoped stream from ReceiveActivate. A second PIE world appears and is torn
// down while the first action is still in flight; the first action, its stream, and
// its cancellation must remain isolated to the first PIE world. The existing
// Rust-derived fixtures cover dispatch and Game-world teardown; the multi-PIE
// fixture covers world selection without a script-derived action.
namespace
{
	constexpr ANSICHAR SecondPieStreamAssetPath[] = "/Engine/BasicShapes/Cube.Cube";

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

	struct FPieIsolationLoadObservation
	{
		static void OnComplete(void* Payload, uint64 ObjectId, bool bSucceeded)
		{
			FPieIsolationLoadObservation& Observation = *static_cast<FPieIsolationLoadObservation*>(Payload);
			++Observation.Completions;
			Observation.ObjectId = ObjectId;
			Observation.bSucceeded = bSucceeded;
		}

		static void OnDestroy(void* Payload)
		{
			FPieIsolationLoadObservation& Observation = *static_cast<FPieIsolationLoadObservation*>(Payload);
			++Observation.Destructions;
			Observation.CompletionsAtDestroy = Observation.Completions;
		}

		int32 Completions = 0;
		int32 Destructions = 0;
		int32 CompletionsAtDestroy = 0;
		uint64 ObjectId = 0;
		bool bSucceeded = false;
	};

	struct FRustDerivedPieActionContext
	{
		UWorld* World = nullptr;
		FRequestAsyncLoad RequestLoad = nullptr;
		uint64 LoadId = 0;
		FPieIsolationLoadObservation Observation;
		TStrongObjectPtr<UGameInstance> GameInstance;
		TStrongObjectPtr<URurealCancellableAsyncAction> Action;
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

	// The script events run synchronously from Activate/Cancel; each call installs a
	// local guard so the addressed context is the only one that observes the callback.
	FRustDerivedPieActionContext* ActiveSecondPieContext = nullptr;

	URurealCancellableAsyncAction* ResolveRustDerivedPieAction(uint64 ObjectId)
	{
		return Cast<URurealCancellableAsyncAction>(
			FRurealModule::Get().GetRuntimeHost().ResolveObjectId(ObjectId));
	}

	int32 InvokeRustAsyncActivate(uint64 ObjectId, const FRsScriptCallContext* Context)
	{
		(void)Context;
		FRustDerivedPieActionContext* Probe = ActiveSecondPieContext;
		if (Probe == nullptr)
		{
			return 0;
		}

		++Probe->Activations;
		if (URurealCancellableAsyncAction* Action = ResolveRustDerivedPieAction(ObjectId))
		{
			Probe->bResolvedActivate = true;
			Probe->bActiveDuringActivate |= Action->IsActive();
			Probe->bRegisteredDuringActivate |= Action->IsRegistered();
		}

		// The generated Rust trampoline would start an async load through the world
		// context registered for this action. The request is owned by the world, not
		// by the action, so world teardown and action cancellation stay independent.
		if (Probe->RequestLoad != nullptr && Probe->World != nullptr)
		{
			Probe->LoadId = Probe->RequestLoad(Probe->World, SecondPieStreamAssetPath,
				&FPieIsolationLoadObservation::OnComplete,
				&FPieIsolationLoadObservation::OnDestroy,
				&Probe->Observation);
		}
		return 0;
	}

	int32 InvokeRustAsyncCancel(uint64 ObjectId, const FRsScriptCallContext* Context)
	{
		(void)Context;
		FRustDerivedPieActionContext* Probe = ActiveSecondPieContext;
		if (Probe == nullptr)
		{
			return 0;
		}

		++Probe->Cancellations;
		if (URurealCancellableAsyncAction* Action = ResolveRustDerivedPieAction(ObjectId))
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
	struct FRustDerivedSecondPieFixture
	{
		FRustDerivedSecondPieFixture(const FString& InClassName, const FString& BasePath)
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

	UWorld* CreatePieWorld(FAutomationTestBase& Test, const TCHAR* Label)
	{
		UWorld* World = UWorld::CreateWorld(EWorldType::Game, false);
		if (!Test.TestNotNull(FString::Printf(TEXT("The %s PIE world was created"), Label), World))
		{
			return nullptr;
		}

		GEngine->CreateNewWorldContext(EWorldType::Game).SetCurrentWorld(World);
		return World;
	}

	void DestroyPieWorld(UWorld*& World)
	{
		if (World == nullptr)
		{
			return;
		}

		World->DestroyWorld(false);
		if (GEngine != nullptr)
		{
			GEngine->DestroyWorldContext(World);
		}
		World = nullptr;
	}

	class FExerciseRustDerivedSecondPieIsolation final : public IAutomationLatentCommand
	{
	public:
		FExerciseRustDerivedSecondPieIsolation(FAutomationTestBase& InTest,
			FRequestAsyncLoad InRequestLoad, FCancelAsyncLoad InCancelLoad)
			: Test(InTest)
			, CancelLoad(InCancelLoad)
			, ClassName(FString::Printf(TEXT("URustDerivedSecondPie%s"),
				*FGuid::NewGuid().ToString(EGuidFormats::Digits)))
			, Fixture(ClassName, URurealCancellableAsyncAction::StaticClass()->GetPathName())
		{
			First.RequestLoad = InRequestLoad;
			Second.RequestLoad = InRequestLoad;
		}

		~FExerciseRustDerivedSecondPieIsolation() override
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
				if (First.Observation.Completions == 0 && FPlatformTime::Seconds() < Deadline)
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
			if (!Test.TestTrue(TEXT("Rust-derived second-PIE dispatch runs on the game thread"),
					IsInGameThread())
				|| !Test.TestNotNull(TEXT("The engine is available for PIE world contexts"), GEngine))
			{
				return false;
			}

			// Additional live game or PIE contexts would make "the second PIE world" ambiguous.
			bool bHasGameOrPieWorld = false;
			for (const FWorldContext& Context : GEngine->GetWorldContexts())
			{
				if (Context.World() != nullptr
					&& (Context.WorldType == EWorldType::Game || Context.WorldType == EWorldType::PIE))
				{
					bHasGameOrPieWorld = true;
					break;
				}
			}
			if (!Test.TestFalse(TEXT("No game or PIE world exists before the fixture starts"),
				bHasGameOrPieWorld))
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
			if (!Test.TestNotNull(TEXT("The Rust-derived second-PIE class is published"), ScriptClass)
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

			IConsoleVariable* DelegateDelay = IConsoleManager::Get().FindConsoleVariable(
				TEXT("s.StreamableDelegateDelayFrames"));
			if (!Test.TestNotNull(TEXT("The streamable delegate delay setting exists"), DelegateDelay))
			{
				return false;
			}

			// Keep even a cached asset's completion delegate pending until after the
			// second PIE world has come and gone.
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

			First.World = CreatePieWorld(Test, TEXT("first"));
			if (First.World == nullptr)
			{
				return false;
			}

			First.GameInstance.Reset(NewObject<UGameInstance>(First.World));
			if (!Test.TestNotNull(TEXT("The first PIE world has a game instance"),
				First.GameInstance.Get()))
			{
				return false;
			}
			First.World->SetGameInstance(First.GameInstance.Get());
			First.Action.Reset(NewObject<URurealCancellableAsyncAction>(
				GetTransientPackage(), ScriptClass));
			if (!Test.TestNotNull(TEXT("The first Rust-derived async instance exists"),
				First.Action.Get()))
			{
				return false;
			}

			First.Action->RegisterWithGameInstanceForTest(First.GameInstance.Get());
			if (!Test.TestTrue(TEXT("The first registered action can broadcast"),
					First.Action->ShouldBroadcastDelegates())
				|| !Test.TestTrue(TEXT("The first registered action is registered"),
					First.Action->IsRegistered()))
			{
				return false;
			}

			{
				TGuardValue<FRustDerivedPieActionContext*> SetProbe(ActiveSecondPieContext, &First);
				TGuardValue<bool> AllowScriptExecution(GAllowActorScriptExecutionInEditor, true);
				First.Action->Activate();
			}

			Test.TestEqual(TEXT("The first ReceiveActivate dispatched exactly once"),
				First.Activations, 1);
			Test.TestTrue(TEXT("The first script callback received its live action id"),
				First.bResolvedActivate);
			Test.TestTrue(TEXT("The first script callback observed native activation first"),
				First.bActiveDuringActivate);
			Test.TestTrue(TEXT("The first activation kept the action registered"),
				First.bRegisteredDuringActivate);
			Test.TestTrue(TEXT("The first action is active after Activate"), First.Action->IsActive());
			if (!Test.TestTrue(TEXT("The first activation requested a real async load"),
					First.LoadId != 0)
				|| !Test.TestEqual(TEXT("The first stream has not completed before the second world exists"),
					First.Observation.Completions, 0)
				|| !Test.TestEqual(TEXT("The first stream still owns its payload"),
					First.Observation.Destructions, 0))
			{
				return false;
			}

			const uint64 FirstLoadId = First.LoadId;

			// Create the second PIE world while the first Rust-derived action is in
			// flight. Creating the isolation boundary must not move or cancel it.
			Second.World = CreatePieWorld(Test, TEXT("second"));
			if (Second.World == nullptr)
			{
				return false;
			}

			Test.TestEqual(TEXT("Creating the second PIE world did not replace the first stream"),
				First.LoadId, FirstLoadId);
			Test.TestEqual(TEXT("Creating the second PIE world did not complete the first stream"),
				First.Observation.Completions, 0);
			Test.TestEqual(TEXT("Creating the second PIE world did not release the first payload"),
				First.Observation.Destructions, 0);
			Test.TestTrue(TEXT("Creating the second PIE world did not unregister the first action"),
				First.Action->IsRegistered());
			Test.TestTrue(TEXT("Creating the second PIE world did not deactivate the first action"),
				First.Action->IsActive());

			Second.GameInstance.Reset(NewObject<UGameInstance>(Second.World));
			if (!Test.TestNotNull(TEXT("The second PIE world has a game instance"),
				Second.GameInstance.Get()))
			{
				return false;
			}
			Second.World->SetGameInstance(Second.GameInstance.Get());
			Second.Action.Reset(NewObject<URurealCancellableAsyncAction>(
				GetTransientPackage(), ScriptClass));
			if (!Test.TestNotNull(TEXT("The second Rust-derived async instance exists"),
				Second.Action.Get()))
			{
				return false;
			}

			Second.Action->RegisterWithGameInstanceForTest(Second.GameInstance.Get());
			if (!Test.TestTrue(TEXT("The second registered action can broadcast"),
					Second.Action->ShouldBroadcastDelegates())
				|| !Test.TestTrue(TEXT("The second registered action is registered"),
					Second.Action->IsRegistered()))
			{
				return false;
			}

			{
				TGuardValue<FRustDerivedPieActionContext*> SetProbe(ActiveSecondPieContext, &Second);
				TGuardValue<bool> AllowScriptExecution(GAllowActorScriptExecutionInEditor, true);
				Second.Action->Activate();
			}

			Test.TestEqual(TEXT("The second ReceiveActivate dispatched exactly once"),
				Second.Activations, 1);
			Test.TestTrue(TEXT("The second script callback received its live action id"),
				Second.bResolvedActivate);
			Test.TestTrue(TEXT("The second action is active after Activate"),
				Second.Action->IsActive());
			if (!Test.TestTrue(TEXT("The second activation requested a real async load"),
					Second.LoadId != 0)
				|| !Test.TestEqual(TEXT("The second stream is pending before teardown"),
					Second.Observation.Completions, 0)
				|| !Test.TestEqual(TEXT("The second stream still owns its payload"),
					Second.Observation.Destructions, 0)
				|| !Test.TestEqual(TEXT("The first stream is still pending with two PIE worlds"),
					First.Observation.Completions, 0)
				|| !Test.TestEqual(TEXT("The first stream still owns its payload with two PIE worlds"),
					First.Observation.Destructions, 0))
			{
				return false;
			}

			// Tear down only the second PIE world. Its world-owned stream must be
			// cancelled and released, while the first action and its stream survive.
			DestroyPieWorld(Second.World);
			Test.TestEqual(TEXT("The second PIE world's teardown released its stream payload once"),
				Second.Observation.Destructions, 1);
			Test.TestEqual(TEXT("The second PIE world's teardown did not complete its stream"),
				Second.Observation.Completions, 0);
			Test.TestFalse(TEXT("The second world's stream is no longer cancellable"),
				CancelLoad(Second.LoadId));
			Test.TestEqual(TEXT("The first stream survived the second PIE world teardown"),
				First.Observation.Completions, 0);
			Test.TestEqual(TEXT("The first payload survived the second PIE world teardown"),
				First.Observation.Destructions, 0);
			Test.TestEqual(TEXT("The second PIE world teardown did not move the first stream"),
				First.LoadId, FirstLoadId);
			Test.TestTrue(TEXT("The first action remains registered across the second world teardown"),
				First.Action->IsRegistered());
			Test.TestTrue(TEXT("The first action remains active across the second world teardown"),
				First.Action->IsActive());

			// Cancelling the second action after its world is gone must dispatch only
			// that instance's ReceiveCancel and must not touch the first action.
			{
				TGuardValue<FRustDerivedPieActionContext*> SetProbe(ActiveSecondPieContext, &Second);
				TGuardValue<bool> AllowScriptExecution(GAllowActorScriptExecutionInEditor, true);
				Second.Action->Cancel();
			}

			Test.TestEqual(TEXT("The second ReceiveCancel dispatched exactly once"),
				Second.Cancellations, 1);
			Test.TestTrue(TEXT("The second cancellation callback received its live action id"),
				Second.bResolvedCancel);
			Test.TestFalse(TEXT("Native cleanup unregistered the second action before ReceiveCancel"),
				Second.bRegisteredDuringCancel);
			Test.TestFalse(TEXT("Native cleanup disabled the second action's broadcasting"),
				Second.bBroadcastDuringCancel);
			Test.TestTrue(TEXT("The second ReceiveCancel reentered Cancel on the same instance"),
				Second.bReenteredCancel);
			Test.TestFalse(TEXT("The second action is unregistered"), Second.Action->IsRegistered());
			Test.TestFalse(TEXT("The second action is inactive"), Second.Action->IsActive());
			Test.TestEqual(TEXT("Cancelling the second action did not dispatch the first ReceiveCancel"),
				First.Cancellations, 0);
			Test.TestTrue(TEXT("Cancelling the second action left the first action active"),
				First.Action->IsActive());
			Test.TestEqual(TEXT("Cancelling the second action left the first payload alone"),
				First.Observation.Destructions, 0);

			Deadline = FPlatformTime::Seconds() + 5.0;
			return true;
		}

		void Finish()
		{
			bFinished = true;
			FRurealRuntimeHost& Host = FRurealModule::Get().GetRuntimeHost();

			if (First.Observation.Destructions == 0)
			{
				Test.AddError(TEXT("The first Rust-derived stream did not complete before the deadline."));
			}
			else
			{
				Test.TestEqual(TEXT("The first stream completed once"),
					First.Observation.Completions, 1);
				Test.TestTrue(TEXT("The first stream completed successfully"),
					First.Observation.bSucceeded);
				const UObject* const ExpectedAsset =
					FSoftObjectPath(UTF8_TO_TCHAR(SecondPieStreamAssetPath)).ResolveObject();
				if (Test.TestNotNull(TEXT("The requested streamed asset is loaded"), ExpectedAsset))
				{
					Test.TestEqual(TEXT("The first stream returned the real streamed asset ID"),
						First.Observation.ObjectId,
						Rureal::Interop::MakeObjectId(ExpectedAsset));
				}
				Test.TestEqual(TEXT("The first stream released its payload once"),
					First.Observation.Destructions, 1);
				Test.TestEqual(TEXT("The first stream released its payload after completion"),
					First.Observation.CompletionsAtDestroy, 1);
				Test.TestFalse(TEXT("The completed first stream is no longer cancellable"),
					CancelLoad(First.LoadId));
			}

			Test.TestEqual(TEXT("The second world's stream never completed"),
				Second.Observation.Completions, 0);
			Test.TestEqual(TEXT("The second world's payload was not released again"),
				Second.Observation.Destructions, 1);

			if (First.Action.IsValid())
			{
				{
					TGuardValue<FRustDerivedPieActionContext*> SetProbe(ActiveSecondPieContext, &First);
					TGuardValue<bool> AllowScriptExecution(GAllowActorScriptExecutionInEditor, true);
					First.Action->Cancel();
				}

				Test.TestEqual(TEXT("The first ReceiveCancel dispatched exactly once"),
					First.Cancellations, 1);
				Test.TestTrue(TEXT("The first cancellation callback received its live action id"),
					First.bResolvedCancel);
				Test.TestFalse(TEXT("Native cleanup unregistered the first action before ReceiveCancel"),
					First.bRegisteredDuringCancel);
				Test.TestFalse(TEXT("Native cleanup disabled the first action's broadcasting"),
					First.bBroadcastDuringCancel);
				Test.TestTrue(TEXT("The first ReceiveCancel reentered Cancel on the same instance"),
					First.bReenteredCancel);
				Test.TestFalse(TEXT("The first action is unregistered"), First.Action->IsRegistered());
				Test.TestFalse(TEXT("The first action is inactive"), First.Action->IsActive());
				Test.TestEqual(TEXT("Cancelling the first action did not release the payload again"),
					First.Observation.Destructions, 1);

				{
					TGuardValue<FRustDerivedPieActionContext*> SetProbe(ActiveSecondPieContext, &First);
					TGuardValue<bool> AllowScriptExecution(GAllowActorScriptExecutionInEditor, true);
					First.Action->Cancel();
				}
				Test.TestEqual(TEXT("Repeating Cancel on the first action did not redispatch ReceiveCancel"),
					First.Cancellations, 1);
				Test.TestEqual(TEXT("ReceiveActivate binding recorded two successful invokes"),
					Host.GetFunctionInvokeCount(FName(*ClassName), FName(TEXT("ReceiveActivate"))), 2);
				Test.TestEqual(TEXT("ReceiveCancel binding recorded two successful invokes"),
					Host.GetFunctionInvokeCount(FName(*ClassName), FName(TEXT("ReceiveCancel"))), 2);
			}

			Cleanup();
		}

		void Cleanup()
		{
			CancelAction(First);
			CancelAction(Second);

			if (First.LoadId != 0)
			{
				CancelLoad(First.LoadId);
				First.LoadId = 0;
			}
			if (Second.LoadId != 0)
			{
				CancelLoad(Second.LoadId);
				Second.LoadId = 0;
			}

			DestroyPieWorld(Second.World);
			DestroyPieWorld(First.World);

			First.Action.Reset();
			Second.Action.Reset();
			First.GameInstance.Reset();
			Second.GameInstance.Reset();
		}

		static void CancelAction(FRustDerivedPieActionContext& Context)
		{
			if (Context.Action.IsValid() && Context.Action->IsRegistered())
			{
				Context.Action->Cancel();
			}
		}

		FAutomationTestBase& Test;
		FCancelAsyncLoad CancelLoad;
		const FString ClassName;
		FRustDerivedSecondPieFixture Fixture;
		FRustDerivedPieActionContext First;
		FRustDerivedPieActionContext Second;
		double Deadline = 0.0;
		bool bStarted = false;
		bool bFinished = false;
	};
}

IMPLEMENT_SIMPLE_AUTOMATION_TEST(
	FRsRustDerivedAsyncSecondPieIsolationTest,
	"Rureal.Async.RustDerivedSecondPIEIsolation",
	EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

bool FRsRustDerivedAsyncSecondPieIsolationTest::RunTest(const FString& Parameters)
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

	ADD_LATENT_AUTOMATION_COMMAND(FExerciseRustDerivedSecondPieIsolation(*this,
		RequestLoad, CancelLoad));
	return true;
}

} // namespace RurealSecondPieIsolationTest
#endif // WITH_DEV_AUTOMATION_TESTS && WITH_EDITOR

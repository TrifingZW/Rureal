#include "Misc/AutomationTest.h"

#if WITH_DEV_AUTOMATION_TESTS && WITH_EDITOR

#include "Async/RurealAsyncActions.h"
#include "Engine/Engine.h"
#include "Engine/GameInstance.h"
#include "Interop/RsInterop.h"
#include "Misc/Guid.h"
#include "Rureal.h"
#include "Runtime/RsRuntimeHost.h"
#include "Types/RsClass.h"
#include "Types/RsFunction.h"
#include "UObject/Package.h"
#include "UObject/StrongObjectPtr.h"

namespace RurealRustDerivedAsyncActionTest
{

// M4-06 cross-scenario: a Rust script class (the production descriptor path) derives
// from the cancellable async base and overrides ReceiveActivate/ReceiveCancel. The K2
// cancellation fixtures cover a Blueprint override; this one covers the Rust-derived
// class, including native cleanup ordering and reentry on the same instance.
namespace
{
	using Rureal::Interop::EScriptFunctionFlags;
	using Rureal::Interop::FRsScriptCallContext;
	using Rureal::Interop::FRsScriptClassDescriptor;
	using Rureal::Interop::FRsScriptFunctionDescriptor;

	struct FRustDerivedAsyncProbe
	{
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

	// The callbacks are invoked synchronously by Activate/Cancel; the guard installed by
	// the test keeps the probe alive across any late dispatch during fixture teardown.
	FRustDerivedAsyncProbe* ActiveRustDerivedAsyncProbe = nullptr;

	URurealCancellableAsyncAction* ResolveRustDerivedAsyncAction(uint64 ObjectId)
	{
		return Cast<URurealCancellableAsyncAction>(
			FRurealModule::Get().GetRuntimeHost().ResolveObjectId(ObjectId));
	}

	int32 InvokeRustAsyncActivate(uint64 ObjectId, const FRsScriptCallContext* Context)
	{
		(void)Context;
		FRustDerivedAsyncProbe* Probe = ActiveRustDerivedAsyncProbe;
		if (Probe == nullptr)
		{
			return 0;
		}

		++Probe->Activations;
		if (URurealCancellableAsyncAction* Action = ResolveRustDerivedAsyncAction(ObjectId))
		{
			Probe->bResolvedActivate = true;
			Probe->bActiveDuringActivate |= Action->IsActive();
			Probe->bRegisteredDuringActivate |= Action->IsRegistered();
		}
		return 0;
	}

	int32 InvokeRustAsyncCancel(uint64 ObjectId, const FRsScriptCallContext* Context)
	{
		(void)Context;
		FRustDerivedAsyncProbe* Probe = ActiveRustDerivedAsyncProbe;
		if (Probe == nullptr)
		{
			return 0;
		}

		++Probe->Cancellations;
		if (URurealCancellableAsyncAction* Action = ResolveRustDerivedAsyncAction(ObjectId))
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
	struct FRustDerivedAsyncFixture
	{
		FRustDerivedAsyncFixture(const FString& ClassName, const FString& BasePath)
			: ClassNameUtf8(*ClassName)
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
}

IMPLEMENT_SIMPLE_AUTOMATION_TEST(
	FRsRustDerivedAsyncActionTest,
	"Rureal.Async.RustDerivedCancellableAction",
	EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

bool FRsRustDerivedAsyncActionTest::RunTest(const FString& Parameters)
{
	(void)Parameters;
	if (!TestTrue(TEXT("Rust-derived async dispatch runs on the game thread"), IsInGameThread()))
	{
		return false;
	}

	FRurealRuntimeHost& Host = FRurealModule::Get().GetRuntimeHost();
	const FString ClassName = FString::Printf(TEXT("URustDerivedAsync%s"),
		*FGuid::NewGuid().ToString(EGuidFormats::Digits));
	const FString BasePath = URurealCancellableAsyncAction::StaticClass()->GetPathName();

	FRustDerivedAsyncFixture Fixture(ClassName, BasePath);
	if (!TestTrue(TEXT("The host registers a Rust-derived cancellable async class"),
		Host.RegisterScriptClass(&Fixture.Descriptor)))
	{
		return false;
	}

	URsClass* const ScriptClass = Host.FindScriptClass(FName(*ClassName));
	if (!TestNotNull(TEXT("The Rust-derived async class is published"), ScriptClass)
		|| !TestTrue(TEXT("The class derives from the cancellable async base and is concrete"),
			ScriptClass->IsChildOf(URurealCancellableAsyncAction::StaticClass())
			&& !ScriptClass->HasAnyClassFlags(CLASS_Abstract)))
	{
		return false;
	}

	URsFunction* const ActivateFunction = Cast<URsFunction>(ScriptClass->FindFunctionByName(TEXT("ReceiveActivate")));
	URsFunction* const CancelFunction = Cast<URsFunction>(ScriptClass->FindFunctionByName(TEXT("ReceiveCancel")));
	if (!TestNotNull(TEXT("The Rust override of ReceiveActivate is published"), ActivateFunction)
		|| !TestNotNull(TEXT("The Rust override of ReceiveCancel is published"), CancelFunction))
	{
		return false;
	}

	// Production Rust events become native trampolines; their invoke callback is the
	// same address the test would receive from a generated module.
	const uint32 NativeEvent = FUNC_Native | FUNC_BlueprintEvent;
	TestTrue(TEXT("ReceiveActivate is a native script override"),
		(ActivateFunction->FunctionFlags & NativeEvent) == NativeEvent
		&& ActivateFunction->RustBinding != nullptr
		&& ActivateFunction->RustBinding->Invoke == &InvokeRustAsyncActivate);
	TestTrue(TEXT("ReceiveCancel is a native script override"),
		(CancelFunction->FunctionFlags & NativeEvent) == NativeEvent
		&& CancelFunction->RustBinding != nullptr
		&& CancelFunction->RustBinding->Invoke == &InvokeRustAsyncCancel);

	// Keep the probe alive longer than the action and game instance it observes.
	FRustDerivedAsyncProbe Probe;
	TGuardValue<FRustDerivedAsyncProbe*> SetProbe(ActiveRustDerivedAsyncProbe, &Probe);
	TGuardValue<bool> AllowScriptExecution(GAllowActorScriptExecutionInEditor, true);

	TStrongObjectPtr<UGameInstance> GameInstance(NewObject<UGameInstance>());
	TStrongObjectPtr<URurealCancellableAsyncAction> Action(
		NewObject<URurealCancellableAsyncAction>(GetTransientPackage(), ScriptClass));
	if (!TestNotNull(TEXT("The Rust-derived async instance exists"), Action.Get()))
	{
		return false;
	}

	// The native Rust helper registers through the base pointer in production.
	Action->RegisterWithGameInstanceForTest(GameInstance.Get());
	if (!TestTrue(TEXT("The registered Rust-derived action can broadcast"),
		Action->ShouldBroadcastDelegates())
		|| !TestTrue(TEXT("The registered Rust-derived action is registered"),
			Action->IsRegistered()))
	{
		return false;
	}

	Action->Activate();
	TestEqual(TEXT("ReceiveActivate dispatched exactly once"), Probe.Activations, 1);
	TestTrue(TEXT("The script callback received the live action id"), Probe.bResolvedActivate);
	TestTrue(TEXT("The script callback observed native activation first"),
		Probe.bActiveDuringActivate);
	TestTrue(TEXT("Activation kept the action registered"), Probe.bRegisteredDuringActivate);
	TestTrue(TEXT("The action is active after Activate"), Action->IsActive());
	TestEqual(TEXT("ReceiveActivate binding recorded one successful invoke"),
		Host.GetFunctionInvokeCount(FName(*ClassName), FName(TEXT("ReceiveActivate"))), 1);

	Action->Cancel();
	TestEqual(TEXT("ReceiveCancel dispatched exactly once"), Probe.Cancellations, 1);
	TestTrue(TEXT("The cancellation callback received the live action id"), Probe.bResolvedCancel);
	TestFalse(TEXT("Native cleanup unregistered before ReceiveCancel"), Probe.bRegisteredDuringCancel);
	TestFalse(TEXT("Native cleanup disabled broadcasting before ReceiveCancel"),
		Probe.bBroadcastDuringCancel);
	TestTrue(TEXT("ReceiveCancel reentered Cancel on the same instance"), Probe.bReenteredCancel);
	TestFalse(TEXT("The cancelled action is unregistered"), Action->IsRegistered());
	TestFalse(TEXT("The cancelled action is inactive"), Action->IsActive());
	TestEqual(TEXT("ReceiveCancel binding recorded one successful invoke"),
		Host.GetFunctionInvokeCount(FName(*ClassName), FName(TEXT("ReceiveCancel"))), 1);

	Action->Cancel();
	TestEqual(TEXT("Repeating Cancel after reentry did not redispatch ReceiveCancel"),
		Probe.Cancellations, 1);
	return true;
}

} // namespace RurealRustDerivedAsyncActionTest
#endif // WITH_DEV_AUTOMATION_TESTS && WITH_EDITOR

#include "Misc/AutomationTest.h"

#if WITH_DEV_AUTOMATION_TESTS && WITH_EDITOR

#include "Async/RurealAsyncActions.h"
#include "Containers/StringConv.h"
#include "CoreGlobals.h"
#include "Engine/GameInstance.h"
#include "Interop/RsInterop.h"
#include "Misc/Guid.h"
#include "Rureal.h"
#include "Runtime/RsObjectId.h"
#include "Runtime/RsRuntimeHost.h"
#include "Types/RsClass.h"
#include "UObject/Package.h"
#include "UObject/StrongObjectPtr.h"

// M4-06: the cancellation guard is per async-action instance. A second live instance must
// receive its own first ReceiveCancel even though another instance was already cancelled.
namespace RurealAsyncCancellationIsolationTest
{
	using namespace Rureal::Interop;

	struct FPerInstanceProbe
	{
		TMap<uint64, int32> Activations;
		TMap<uint64, int32> Cancellations;
		TSet<uint64> Reentered;
		TSet<uint64> BroadcastDuringCancel;
		TSet<uint64> RegisteredDuringCancel;
	};

	// The registered class outlives the test; callbacks only write while a probe is installed.
	FPerInstanceProbe* ActiveProbe = nullptr;

	URurealCancellableAsyncAction* ResolveAction(uint64 ObjectId)
	{
		return Cast<URurealCancellableAsyncAction>(
			FRurealModule::Get().GetRuntimeHost().ResolveObjectId(ObjectId));
	}

	int32 InvokeActivate(uint64 ObjectId, const FRsScriptCallContext*)
	{
		if (ActiveProbe != nullptr)
		{
			++ActiveProbe->Activations.FindOrAdd(ObjectId);
		}
		return 0;
	}

	int32 InvokeCancel(uint64 ObjectId, const FRsScriptCallContext*)
	{
		if (ActiveProbe == nullptr)
		{
			return 0;
		}
		++ActiveProbe->Cancellations.FindOrAdd(ObjectId);
		if (URurealCancellableAsyncAction* Action = ResolveAction(ObjectId))
		{
			if (Action->ShouldBroadcastDelegates())
			{
				ActiveProbe->BroadcastDuringCancel.Add(ObjectId);
			}
			if (Action->IsRegistered())
			{
				ActiveProbe->RegisteredDuringCancel.Add(ObjectId);
			}
			if (!ActiveProbe->Reentered.Contains(ObjectId))
			{
				ActiveProbe->Reentered.Add(ObjectId);
				Action->Cancel();
			}
		}
		return 0;
	}

	/** Owns the strings and function table borrowed by the registration descriptor. */
	struct FAsyncFixture
	{
		FTCHARToUTF8 ClassNameUtf8;
		FTCHARToUTF8 BasePathUtf8;
		FRsScriptFunctionDescriptor Functions[2] = {};
		FRsScriptClassDescriptor Descriptor = {};

		FAsyncFixture(const FString& ClassName, const FString& BasePath)
			: ClassNameUtf8(*ClassName)
			, BasePathUtf8(*BasePath)
		{
			const uint32 EventFlag = static_cast<uint32>(EScriptFunctionFlags::Event);
			Functions[0].Name = "ReceiveActivate";
			Functions[0].Flags = EventFlag;
			Functions[0].Invoke = &InvokeActivate;
			Functions[1].Name = "ReceiveCancel";
			Functions[1].Flags = EventFlag;
			Functions[1].Invoke = &InvokeCancel;

			Descriptor.AbiVersion = ScriptAbiVersion;
			Descriptor.Size = sizeof(Descriptor);
			Descriptor.ClassName = ClassNameUtf8.Get();
			Descriptor.BaseClassPath = BasePathUtf8.Get();
			Descriptor.Functions = Functions;
			Descriptor.FunctionCount = static_cast<int32>(UE_ARRAY_COUNT(Functions));
		}
	};
}

IMPLEMENT_SIMPLE_AUTOMATION_TEST(
	FRsAsyncCancellationIsolationTest,
	"Rureal.Async.CancellablePerInstance",
	EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

bool FRsAsyncCancellationIsolationTest::RunTest(const FString& Parameters)
{
	(void)Parameters;
	using namespace RurealAsyncCancellationIsolationTest;

	if (!TestTrue(TEXT("Per-instance cancellation runs on the game thread"), IsInGameThread()))
	{
		return false;
	}

	FRurealRuntimeHost& Host = FRurealModule::Get().GetRuntimeHost();
	const FString ClassName = FString::Printf(TEXT("URsAsyncPerInstance%s"),
		*FGuid::NewGuid().ToString(EGuidFormats::Digits));
	FAsyncFixture Fixture(ClassName, URurealCancellableAsyncAction::StaticClass()->GetPathName());
	if (!TestTrue(TEXT("The host registers the cancellable script class"),
		Host.RegisterScriptClass(&Fixture.Descriptor)))
	{
		return false;
	}
	URsClass* const ScriptClass = Host.FindScriptClass(FName(*ClassName));
	if (!TestNotNull(TEXT("The cancellable script class is published"), ScriptClass)
		|| !TestTrue(TEXT("The script class derives from the cancellable async base"),
			ScriptClass->IsChildOf(URurealCancellableAsyncAction::StaticClass())))
	{
		return false;
	}

	FPerInstanceProbe Probe;
	TGuardValue<FPerInstanceProbe*> Capture(ActiveProbe, &Probe);
	TGuardValue<bool> AllowScriptExecution(GAllowActorScriptExecutionInEditor, true);

	TStrongObjectPtr<UGameInstance> GameInstance(NewObject<UGameInstance>());
	TStrongObjectPtr<URurealCancellableAsyncAction> First(
		NewObject<URurealCancellableAsyncAction>(GetTransientPackage(), ScriptClass));
	TStrongObjectPtr<URurealCancellableAsyncAction> Second(
		NewObject<URurealCancellableAsyncAction>(GetTransientPackage(), ScriptClass));
	if (!TestTrue(TEXT("Two independent cancellable instances exist"),
		First.IsValid() && Second.IsValid() && First.Get() != Second.Get() && GameInstance.IsValid()))
	{
		return false;
	}

	First->RegisterWithGameInstanceForTest(GameInstance.Get());
	Second->RegisterWithGameInstanceForTest(GameInstance.Get());
	TestTrue(TEXT("Both instances registered with the same game instance"),
		First->IsRegistered() && Second->IsRegistered() && First->ShouldBroadcastDelegates()
			&& Second->ShouldBroadcastDelegates());
	First->Activate();
	Second->Activate();
	TestEqual(TEXT("Each instance activated its script event once"), Probe.Activations.Num(), 2);
	const uint64 FirstId = Rureal::Interop::MakeObjectId(First.Get());
	const uint64 SecondId = Rureal::Interop::MakeObjectId(Second.Get());
	TestTrue(TEXT("Each script activation used its own object id"),
		Probe.Activations.FindRef(FirstId) == 1 && Probe.Activations.FindRef(SecondId) == 1
			&& FirstId != SecondId);

	// Cancel the first instance twice before the second instance is cancelled. Its reentrant
	// Cancel must be suppressed, but the untouched second instance must still dispatch once.
	First->Cancel();
	First->Cancel();
	TestEqual(TEXT("The first instance dispatched ReceiveCancel exactly once"), Probe.Cancellations.FindRef(FirstId), 1);
	TestTrue(TEXT("The first instance reentered Cancel during its own ReceiveCancel"), Probe.Reentered.Contains(FirstId));
	TestFalse(TEXT("The first instance was unregistered before ReceiveCancel"),
		Probe.RegisteredDuringCancel.Contains(FirstId));
	TestFalse(TEXT("The first instance had broadcasting disabled before ReceiveCancel"),
		Probe.BroadcastDuringCancel.Contains(FirstId));
	TestFalse(TEXT("The first instance is unregistered after cancellation"), First->IsRegistered());
	TestFalse(TEXT("The first instance is inactive after cancellation"), First->IsActive());
	TestTrue(TEXT("Cancelling the first instance did not touch the second"),
		Second->IsRegistered() && Second->IsActive() && !Probe.Cancellations.Contains(SecondId));

	Second->Cancel();
	Second->Cancel();
	TestEqual(TEXT("The second instance dispatched ReceiveCancel exactly once"), Probe.Cancellations.FindRef(SecondId), 1);
	TestEqual(TEXT("Cancelling the second instance did not redispatch the first"),
		Probe.Cancellations.FindRef(FirstId), 1);
	TestTrue(TEXT("The second instance reentered Cancel during its own ReceiveCancel"), Probe.Reentered.Contains(SecondId));
	TestFalse(TEXT("The second instance was unregistered before ReceiveCancel"),
		Probe.RegisteredDuringCancel.Contains(SecondId));
	TestFalse(TEXT("The second instance had broadcasting disabled before ReceiveCancel"),
		Probe.BroadcastDuringCancel.Contains(SecondId));
	TestFalse(TEXT("The second instance is unregistered after cancellation"), Second->IsRegistered());
	TestFalse(TEXT("The second instance is inactive after cancellation"), Second->IsActive());
	TestEqual(TEXT("Two instances produced exactly two cancellations"), Probe.Cancellations.Num(), 2);
	TestEqual(TEXT("The script ReceiveCancel binding recorded exactly two successful invokes"),
		Host.GetFunctionInvokeCount(FName(*ClassName), FName(TEXT("ReceiveCancel"))), 2);
	return true;
}

#endif // WITH_DEV_AUTOMATION_TESTS && WITH_EDITOR

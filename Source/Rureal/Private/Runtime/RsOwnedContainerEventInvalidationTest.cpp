#include "Misc/AutomationTest.h"

#if WITH_DEV_AUTOMATION_TESTS && WITH_EDITOR

#include "Binds/RsScriptAccess.h"
#include "Components/SceneComponent.h"
#include "Interop/RsInterop.h"
#include "Misc/ScopeExit.h"
#include "RsKeyedBinding.h"
#include "Templates/Function.h"
#include "UObject/Class.h"
#include "UObject/Script.h"
#include "UObject/Stack.h"
#include "UObject/StrongObjectPtr.h"
#include "UObject/UObjectGlobals.h"
#include "UObject/UnrealType.h"

namespace
{
	template <typename TFunction>
	TFunction FindOwnedContainerEventBinding(const ANSICHAR* Key)
	{
		return reinterpret_cast<TFunction>(FRsBindsRegistry::GetBoundFunction(
			"Bind_UReflection", Key, GetRurealFunctionSize(static_cast<TFunction>(nullptr))));
	}
}

IMPLEMENT_SIMPLE_AUTOMATION_TEST(FRsOwnedContainerEventInvalidationTest, "Rureal.Interop.OwnedContainerEventInvalidation",
	EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

bool FRsOwnedContainerEventInvalidationTest::RunTest(const FString& Parameters)
{
	(void)Parameters;
	if (!TestTrue(TEXT("Owned event frames run on the game thread"), IsInGameThread()))
	{
		return false;
	}

	using FDescribe = int32 (RUREAL_KEYED_CC *)(const void*, const ANSICHAR* const*, int32, int32*);
	using FCreate = void* (RUREAL_KEYED_CC *)(const void*, int32, int32, uint64*);
	using FRelease = void (RUREAL_KEYED_CC *)(uint64);
	using FLive = int32 (RUREAL_KEYED_CC *)(uint64, const void*, const void*);
	using FMatch = int32 (RUREAL_KEYED_CC *)(uint64, const void*, int32, int32, int32, int32);
	using FInvokeEvent = bool (RUREAL_KEYED_CC *)(UObject*, UFunction*, uint8*, uint8*);
	const auto Describe = FindOwnedContainerEventBinding<FDescribe>("DescribeCallFrameV1_i32_ptr_utf8ptrarray_i32_i32ptr_c64");
	const auto Create = FindOwnedContainerEventBinding<FCreate>("CreateOwnedCallFrameV1_ptr_ptr_i32_i32_u64ptr_c64");
	const auto Release = FindOwnedContainerEventBinding<FRelease>("ReleaseOwnedCallFrameV1_void_u64_c64");
	const auto Live = FindOwnedContainerEventBinding<FLive>("OwnedCallFrameLiveV1_i32_u64_ptr_ptr_c64");
	const auto Match = FindOwnedContainerEventBinding<FMatch>("OwnedCallFrameContainerMatchV1_i32_u64_ptr_i32_i32_i32_i32_c64");
	const auto InvokeEvent = FindOwnedContainerEventBinding<FInvokeEvent>("Bind_UReflection_InvokeEvent_v1_ptr_ptr_u8ptr_u8ptr");
	if (!TestTrue(TEXT("The typed owned-frame and event bindings are registered"),
		Describe != nullptr && Create != nullptr && Release != nullptr && Live != nullptr && Match != nullptr && InvokeEvent != nullptr))
	{
		return false;
	}

	TStrongObjectPtr<USceneComponent> Receiver(NewObject<USceneComponent>());
	TStrongObjectPtr<UFunction> Function(NewObject<UFunction>(Receiver->GetClass(), NAME_None, RF_Transient));
	Function->FunctionFlags = FUNC_Native | FUNC_Event | FUNC_Public | FUNC_HasOutParms;
	auto* Labels = new FArrayProperty(Function.Get(), TEXT("Labels"));
	auto* Element = new FStrProperty(Labels, NAME_None);
	Labels->AddCppProperty(Element);
	Labels->SetPropertyFlags(CPF_Parm | CPF_OutParm | CPF_ReferenceParm);
	Function->AddCppProperty(Labels);
	Function->StaticLink(true);

	using FNativeProbe = TFunctionRef<void(UObject*, FFrame&)>;
	static FNativeProbe* ActiveProbe = nullptr;
	Function->SetNativeFunc([](UObject* Context, FFrame& Stack, RESULT_DECL)
	{
		(void)Z_Param__Result;
		if (ActiveProbe != nullptr)
		{
			(*ActiveProbe)(Context, Stack);
		}
	});

	const ANSICHAR* Names[] = {"Labels"};
	int32 Layout[4] = {};
	if (!TestEqual(TEXT("Describe one in/out array parameter"), Describe(Function.Get(), Names, UE_ARRAY_COUNT(Names), Layout), 0)
		|| !TestEqual(TEXT("The event has no return slot"), Layout[2], -1)
		|| !TestEqual(TEXT("The described slot is the reflected array"), Layout[3], Labels->GetOffset_ForInternal()))
	{
		return false;
	}

	using Rureal::Interop::EScriptTypeKind;
	const auto MatchLabels = [Match](uint64 Id, const void* Params)
	{
		return Match(Id, Params, 0, static_cast<int32>(EScriptTypeKind::Array), static_cast<int32>(EScriptTypeKind::String), 0);
	};
	constexpr int32 UnknownId = -5; // forward_frame_abi.inl
	constexpr int32 Retired = -7;
	constexpr int32 Invoking = -8;
	const FString Input(TEXT("caller label"));
	const FString Output(TEXT("native event label"));
	TGuardValue<bool> AllowScriptExecution(GAllowActorScriptExecutionInEditor, true);

	const auto RunDispatch = [&](bool bInvalidate)
	{
		uint64 FrameId = 0;
		uint8* const Params = static_cast<uint8*>(Create(Function.Get(), Layout[0], Layout[1], &FrameId));
		ON_SCOPE_EXIT
		{
			if (FrameId != 0)
			{
				Release(FrameId);
			}
		};
		if (!TestNotNull(TEXT("Allocate the owned event frame"), Params)
			|| !TestEqual(TEXT("The idle frame matches Array<String>"), MatchLabels(FrameId, Params), 1))
		{
			return false;
		}
		{
			FScriptArrayHelper Array(Labels, Labels->ContainerPtrToValuePtr<void>(Params));
			Element->SetPropertyValue(Array.GetRawPtr(Array.AddValue()), Input);
		}

		const uint64 Generation = Rureal::Script::GetReflectionGeneration();
		int32 NativeCalls = 0;
		const auto OnNativeEvent = [&](UObject* Context, FFrame& Stack)
		{
			++NativeCalls;
			if (!TestTrue(TEXT("The native thunk received the event and receiver"), Context == Receiver.Get() && Stack.Node == Function.Get())
				|| !TestEqual(TEXT("ProcessEvent is using a pinned owned frame"), Live(FrameId, Params, Function.Get()), Invoking))
			{
				return;
			}
			{
				const FOutParmRec* Out = Stack.OutParms;
				if (!TestTrue(TEXT("The native in/out parameter aliases the owned array slot"), Out != nullptr
					&& Out->Property == Labels && Out->PropAddr == Labels->ContainerPtrToValuePtr<uint8>(Params)))
				{
					return;
				}
				FScriptArrayHelper Array(Labels, Out->PropAddr);
				if (!TestEqual(TEXT("The native thunk sees one array element"), Array.Num(), 1)
					|| !TestEqual(TEXT("The native thunk receives the caller's label"), Element->GetPropertyValue(Array.GetRawPtr(0)), Input))
				{
					return;
				}
				Element->SetPropertyValue(Array.GetRawPtr(0), Output);
			}
			if (bInvalidate)
			{
				Rureal::Script::BumpReflectionGeneration();
				// The checked queries compare identity only; do not read the retired array.
				TestEqual(TEXT("The retired frame remains registered inside the native thunk"), Live(FrameId, Params, Function.Get()), Retired);
				TestEqual(TEXT("The retired array slot is no longer publishable"), MatchLabels(FrameId, Params), 0);
			}
		};
		FNativeProbe Probe(OnNativeEvent);
		bool bCanPublish = false;
		{
			TGuardValue<FNativeProbe*> ProbeScope(ActiveProbe, &Probe);
			bCanPublish = InvokeEvent(Receiver.Get(), Function.Get(), Params, nullptr);
		}
		TestEqual(TEXT("ProcessEvent reached the native thunk exactly once"), NativeCalls, 1);
		if (bInvalidate)
		{
			TestFalse(TEXT("InvokeEvent refuses publication after reentrant invalidation"), bCanPublish);
			TestTrue(TEXT("The native thunk advanced the reflection generation"), Rureal::Script::GetReflectionGeneration() != Generation);
			return TestEqual(TEXT("The retired frame ID is gone after dispatch unwinds"), Live(FrameId, nullptr, Function.Get()), UnknownId);
		}

		if (!TestTrue(TEXT("A fresh frame dispatches successfully without invalidation"), bCanPublish)
			|| !TestEqual(TEXT("The control array slot is still readable"), MatchLabels(FrameId, Params), 1))
		{
			return false;
		}
		FScriptArrayHelper Array(Labels, Labels->ContainerPtrToValuePtr<void>(Params));
		return TestEqual(TEXT("The control array still has one element"), Array.Num(), 1)
			&& TestEqual(TEXT("The control dispatch publishes the native label"), Element->GetPropertyValue(Array.GetRawPtr(0)), Output);
	};

	return RunDispatch(true) && RunDispatch(false);
}

#endif // WITH_DEV_AUTOMATION_TESTS && WITH_EDITOR

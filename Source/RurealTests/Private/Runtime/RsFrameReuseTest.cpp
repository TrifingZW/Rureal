#include "Misc/AutomationTest.h"

#if WITH_DEV_AUTOMATION_TESTS && WITH_EDITOR

#include "Async/Async.h"
#include "Binds/RsFrameReuse.h"
#include "Binds/RsScriptAccess.h"
#include "GameFramework/Actor.h"
#include "Misc/ScopeExit.h"
#include "RsKeyedBinding.h"
#include "Types/RsDelegateTest.h"
#include "UObject/Class.h"
#include "UObject/GarbageCollection.h"
#include "UObject/Package.h"
#include "UObject/StrongObjectPtr.h"
#include "UObject/UObjectGlobals.h"
#include "UObject/UnrealType.h"

namespace RsFrameReuseTest
{
	using namespace Bind_UReflection::FrameReuse;

	template <typename T>
	T Resolve(const ANSICHAR* Key)
	{
		return reinterpret_cast<T>(FRsBindsRegistry::GetBoundFunction(
			"Bind_UReflection", Key, GetRurealFunctionSize(static_cast<T>(nullptr))));
	}

	/** Exercise the published V1 entry points, not a test-only allocation path. */
	struct FBindings
	{
		using FDescribe = int32 (RUREAL_KEYED_CC *)(const void*, const ANSICHAR* const*, int32, int32*);
		using FCreate = void* (RUREAL_KEYED_CC *)(const void*, int32, int32, uint64*);
		using FRelease = void (RUREAL_KEYED_CC *)(uint64);
		using FLive = int32 (RUREAL_KEYED_CC *)(uint64, const void*, const void*);
		using FWidth = int32 (RUREAL_KEYED_CC *)(uint64, const void*, int32, int32);
		using FInvoke = bool (RUREAL_KEYED_CC *)(UObject*, UFunction*, uint8*, uint8*);

		FDescribe Describe = Resolve<FDescribe>("DescribeCallFrameV1_i32_ptr_utf8ptrarray_i32_i32ptr_c64");
		FCreate Create = Resolve<FCreate>("CreateOwnedCallFrameV1_ptr_ptr_i32_i32_u64ptr_c64");
		FRelease Release = Resolve<FRelease>("ReleaseOwnedCallFrameV1_void_u64_c64");
		FLive Live = Resolve<FLive>("OwnedCallFrameLiveV1_i32_u64_ptr_ptr_c64");
		FWidth Width = Resolve<FWidth>("OwnedCallFrameSlotWidthV1_i32_u64_ptr_i32_i32_c64");
		FInvoke Invoke = Resolve<FInvoke>("Bind_UReflection_InvokeFunction_v1_bool_object_function_bytes_bytes_c64");
		FInvoke Rpc = Resolve<FInvoke>("Bind_UReflection_InvokeRpc_v1_ptr_ptr_u8ptr_u8ptr");

		bool Ready() const { return Describe && Create && Release && Live && Width && Invoke && Rpc; }
	};

	struct FLease
	{
		FLease(const FBindings& InApi, UFunction* Function, const int32* Shape)
			: Api(InApi)
		{
			Data = static_cast<uint8*>(Api.Create(Function, Shape[0], Shape[1], &Id));
		}
		FLease(const FLease&) = delete;
		FLease& operator=(const FLease&) = delete;
		~FLease() { Api.Release(Id); }

		const FBindings& Api;
		uint64 Id = 0;
		uint8* Data = nullptr;
	};

	// Frozen V1 reasons and kinds from forward_frame_abi.inl.
	constexpr int32 UnknownId = -5;
	constexpr int32 Retired = -7;
	constexpr int32 Invoking = -8;
	constexpr int32 I32 = 5;
	constexpr int32 F32 = 9;
}

IMPLEMENT_SIMPLE_AUTOMATION_TEST(FRsFrameReuseNativeTest, "Rureal.Interop.FrameReuse.Native",
	EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

bool FRsFrameReuseNativeTest::RunTest(const FString& Parameters)
{
	using namespace RsFrameReuseTest;
	(void)Parameters;
	if (!TestTrue(TEXT("Game thread"), IsInGameThread()))
	{
		return false;
	}
	const FBindings Api;
	const bool bInitial = Snapshot().bEnabled;
	if (!TestTrue(TEXT("V1 bindings and idle host"), Api.Ready() && SetModeForTest(false)))
	{
		return false;
	}
	ON_SCOPE_EXIT { TestTrue(TEXT("Restore initial frame policy"), SetModeForTest(bInitial)); };

	TStrongObjectPtr<URsDelegateTestListener> Target(NewObject<URsDelegateTestListener>());
	UFunction* Function = Target->FindFunction(GET_FUNCTION_NAME_CHECKED(URsDelegateTestListener, OnTest));
	if (!TestNotNull(TEXT("Native OnTest"), Function))
	{
		return false;
	}
	const ANSICHAR* Names[] = {"Value"};
	const ANSICHAR* Wrong[] = {"Other"};
	uint64 LastId = 0;
	for (const bool bEnabled : {false, true})
	{
		if (!TestTrue(TEXT("Switch only while idle"), SetModeForTest(bEnabled)))
		{
			return false;
		}
		const FSnapshot Before = Snapshot();
		int32 Shape[4] = {};
		if (!TestEqual(TEXT("Describe the native input"), Api.Describe(Function, Names, 1, Shape), 0)
			|| !TestTrue(TEXT("Single aligned int32"), Shape[0] == 4 && Shape[1] > 0 && Shape[2] == -1 && Shape[3] == 0))
		{
			return false;
		}
		int32 Unchanged[4] = {11, 12, 13, 14};
		TestEqual(TEXT("Plan hit still checks the requested name"), Api.Describe(Function, Wrong, 1, Unchanged), -3);
		TestTrue(TEXT("Failure writes no header or offsets"), Unchanged[0] == 11 && Unchanged[1] == 12
			&& Unchanged[2] == 13 && Unchanged[3] == 14);
		uint64 Rejected = 42;
		TestTrue(TEXT("Wrong alignment cannot check out storage"),
			Api.Create(Function, Shape[0], Shape[1] * 2, &Rejected) == nullptr && Rejected == 0);

		const int32 CountBefore = Target->Count;
		uint8* Parked = nullptr;
		for (int32 Pass = 0; Pass < 2; ++Pass)
		{
			FLease Frame(Api, Function, Shape);
			if (!TestTrue(TEXT("Live, aligned frame and strictly increasing token"), Frame.Data && Frame.Id > LastId
				&& reinterpret_cast<UPTRINT>(Frame.Data) % Shape[1] == 0 && Api.Live(Frame.Id, Frame.Data, Function) == 1)
				|| !TestEqual(TEXT("Matching slot"), Api.Width(Frame.Id, Frame.Data, 0, I32), 4))
			{
				return false;
			}
			TestFalse(TEXT("Cannot change policy with a checked-out frame"), SetModeForTest(!bEnabled));
			TestTrue(TEXT("Same-width mismatch"), Api.Width(Frame.Id, Frame.Data, 0, F32) < 0);
			if (Pass == 1 && bEnabled)
			{
				TestTrue(TEXT("Reissued the parked allocation"), Frame.Data == Parked);
			}
			Api.Release(LastId);
			TestEqual(TEXT("Old token cannot authorize the reissued address"), Api.Live(LastId, Frame.Data, Function), UnknownId);
			int32 Value = -1;
			FMemory::Memcpy(&Value, Frame.Data, sizeof(Value));
			TestEqual(TEXT("No previous input survived checkout"), Value, 0);
			Value = 100 + Pass;
			FMemory::Memcpy(Frame.Data, &Value, sizeof(Value));
			TestTrue(TEXT("Native dispatch"), Api.Invoke(Target.Get(), Function, Frame.Data, nullptr));
			TestEqual(TEXT("Real native result"), Target->LastValue, Value);
			LastId = Frame.Id;
			if (bEnabled)
			{
				Parked = Frame.Data;
			}
		}
		const FSnapshot After = Snapshot();
		TestEqual(TEXT("Only opted-in storage stays parked"), After.Parked, bEnabled ? 1 : 0);
		TestEqual(TEXT("Actual reuse, not allocator address coincidence"), After.ReusedFrames - Before.ReusedFrames,
			bEnabled ? uint64(1) : uint64(0));
		if (bEnabled)
		{
			TestTrue(TEXT("Only the first successful lookup built a plan"), After.PlanBuilds == Before.PlanBuilds + 1
				&& After.PlanHits > Before.PlanHits && After.NewFrames == Before.NewFrames + 1);
			if (After.Parked == 1)
			{
				TestFalse(TEXT("Parked storage is not caller-owned legacy memory"), Api.Invoke(Target.Get(), Function, Parked, nullptr));
			}
		}
		TestEqual(TEXT("Exactly two native dispatches"), Target->Count, CountBefore + 2);
	}
	return true;
}

IMPLEMENT_SIMPLE_AUTOMATION_TEST(FRsFrameReuseReentryTest, "Rureal.Interop.FrameReuse.Reentry",
	EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

bool FRsFrameReuseReentryTest::RunTest(const FString& Parameters)
{
	using namespace RsFrameReuseTest;
	(void)Parameters;
	if (!TestTrue(TEXT("Game thread"), IsInGameThread()))
	{
		return false;
	}
	const FBindings Api;
	const bool bInitial = Snapshot().bEnabled;
	if (!TestTrue(TEXT("V1 bindings and idle host"), Api.Ready() && SetModeForTest(true)))
	{
		return false;
	}
	ON_SCOPE_EXIT { TestTrue(TEXT("Restore initial frame policy"), SetModeForTest(bInitial)); };

	TStrongObjectPtr<URsDelegateTestListener> Target(NewObject<URsDelegateTestListener>());
	TStrongObjectPtr<UFunction> Function(NewObject<UFunction>(Target->GetClass()));
	Function->FunctionFlags = FUNC_Native | FUNC_Net | FUNC_NetServer;
	auto* Input = new FStrProperty(Function.Get(), TEXT("Input"));
	Input->SetPropertyFlags(CPF_Parm);
	Function->AddCppProperty(Input);
	Function->StaticLink(true);
	Target->RpcProbeFunction = Function.Get();
	ON_SCOPE_EXIT
	{
		Target->OnRpcProbeCallspace.Unbind();
		Target->RpcProbeFunction = nullptr;
	};
	int32 Shape[3] = {};
	if (!TestEqual(TEXT("Describe RPC"), Api.Describe(Function.Get(), nullptr, -1, Shape), 0))
	{
		return false;
	}
	const FSnapshot Cold = Snapshot();
	{
		FLease First(Api, Function.Get(), Shape);
		if (!TestNotNull(TEXT("Warm the string plan"), First.Data))
		{
			return false;
		}
		Input->SetPropertyValue_InContainer(First.Data, FString::ChrN(200, TEXT('X')));
		TestTrue(TEXT("Control RPC reaches local dispatch"), Api.Rpc(Target.Get(), Function.Get(), First.Data, nullptr));
	}
	TestEqual(TEXT("Release destroys the initialized string before parking"), Snapshot().DestroyedStrings, Cold.DestroyedStrings + 1);
	FLease Outer(Api, Function.Get(), Shape);
	if (!TestNotNull(TEXT("Second RPC"), Outer.Data)
		|| !TestEqual(TEXT("Reused string storage"), Snapshot().ReusedFrames, Cold.ReusedFrames + 1)
		|| !TestTrue(TEXT("UE reinitialized the string"), Input->GetPropertyValue_InContainer(Outer.Data).IsEmpty()))
	{
		return false;
	}
	const FString Sentinel(TEXT("保持外层字符串"));
	Input->SetPropertyValue_InContainer(Outer.Data, Sentinel);
	int32 Probes = 0;
	Target->OnRpcProbeCallspace.BindLambda([&]
	{
		if (++Probes != 1)
		{
			return;
		}
		TestTrue(TEXT("Unload is blocked"), Bind_UReflection::IsOwnedCallFrameBusy());
		TestEqual(TEXT("In-flight frame is not writable"), Api.Live(Outer.Id, Outer.Data, Function.Get()), Invoking);
		TestFalse(TEXT("Recursive use of the same frame is refused"), Api.Rpc(Target.Get(), Function.Get(), Outer.Data, nullptr));
		{
			FLease Nested(Api, Function.Get(), Shape);
			TestTrue(TEXT("Nested frame has separate storage and token"), Nested.Data && Nested.Data != Outer.Data && Nested.Id > Outer.Id);
		}
		TestEqual(TEXT("Only nested storage is idle"), Snapshot().Parked, 1);
		Rureal::Script::BumpReflectionGeneration();
		TestTrue(TEXT("Invalidation flushes spares and plans"), Snapshot().Parked == 0 && Snapshot().Plans == 0);
		Api.Release(Outer.Id);
		if (TestEqual(TEXT("Pinned retirement"), Api.Live(Outer.Id, Outer.Data, Function.Get()), Retired)
			&& TestEqual(TEXT("No early destruction"), Snapshot().DestroyedStrings, Cold.DestroyedStrings + 2))
		{
			TestEqual(TEXT("Pinned value survives until unwind"), Input->GetPropertyValue_InContainer(Outer.Data), Sentinel);
		}
	});
	TestFalse(TEXT("Invalidated RPC cannot publish"), Api.Rpc(Target.Get(), Function.Get(), Outer.Data, nullptr));
	TestEqual(TEXT("Only one callspace lookup"), Probes, 1);
	TestEqual(TEXT("No second local dispatch"), Target->RpcProbeLocalDispatches, 1);
	TestEqual(TEXT("No remote dispatch"), Target->RpcProbeRemoteDispatches, 0);
	TestEqual(TEXT("Exactly one final destruction"), Snapshot().DestroyedStrings, Cold.DestroyedStrings + 3);
	TestEqual(TEXT("Retired ID unregistered"), Api.Live(Outer.Id, nullptr, Function.Get()), UnknownId);
	TestFalse(TEXT("No remaining operation"), Bind_UReflection::IsOwnedCallFrameBusy());
	FLease Fresh(Api, Function.Get(), Shape);
	Api.Release(Outer.Id);
	return TestTrue(TEXT("No old-generation spare or token can leak into the next call"), Fresh.Data && Fresh.Id > Outer.Id
		&& Api.Live(Fresh.Id, Fresh.Data, Function.Get()) == 1 && Snapshot().ReusedFrames == Cold.ReusedFrames + 1);
}

IMPLEMENT_SIMPLE_AUTOMATION_TEST(FRsFrameReuseBoundsTest, "Rureal.Interop.FrameReuse.Bounds",
	EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

bool FRsFrameReuseBoundsTest::RunTest(const FString& Parameters)
{
	using namespace RsFrameReuseTest;
	(void)Parameters;
	if (!TestTrue(TEXT("Game thread"), IsInGameThread()))
	{
		return false;
	}
	const FBindings Api;
	const bool bInitial = Snapshot().bEnabled;
	if (!TestTrue(TEXT("V1 bindings and idle host"), Api.Ready() && SetModeForTest(true)))
	{
		return false;
	}
	ON_SCOPE_EXIT { TestTrue(TEXT("Restore initial frame policy"), SetModeForTest(bInitial)); };

	UFunction* Empty = AActor::StaticClass()->FindFunctionByName(TestFixtureFunctionName(ERsTestProbe::K2_DestroyActor));
	int32 Zero[3] = {};
	if (!TestTrue(TEXT("Empty signature"), Empty && Api.Describe(Empty, nullptr, 0, Zero) == 0 && Zero[0] == 0 && Zero[1] > 0))
	{
		return false;
	}
	const FSnapshot Before = Snapshot();
	for (int32 Pass = 0; Pass < 2; ++Pass)
	{
		FLease A(Api, Empty, Zero);
		FLease B(Api, Empty, Zero);
		if (!TestTrue(TEXT("Distinct non-null zero-argument sentinels"), A.Data && B.Data && A.Data != B.Data
			&& B.Id > A.Id && Api.Live(A.Id, A.Data, Empty) == 1 && Api.Live(B.Id, B.Data, Empty) == 1))
		{
			return false;
		}
		TestTrue(TEXT("Aligned zero-argument sentinel"), reinterpret_cast<UPTRINT>(A.Data) % Zero[1] == 0);
		TestTrue(TEXT("Zero-argument storage is reset"), A.Data[0] == 0 && B.Data[0] == 0);
		A.Data[0] = B.Data[0] = 0x7e;
	}
	TestEqual(TEXT("At most one spare per plan"), Snapshot().Parked, 1);
	TestEqual(TEXT("Only one second-pass checkout can hit"), Snapshot().ReusedFrames, Before.ReusedFrames + 1);
	{
		// Keep the signature alive so neither weak-pointer expiry nor a new
		// address can explain the retirement. Leave one spare alongside the lease.
		TStrongObjectPtr<UFunction> Pin(Empty);
		FLease Live(Api, Empty, Zero);
		{
			FLease Spare(Api, Empty, Zero);
			if (!TestTrue(TEXT("Two leases before GC"), Live.Data && Spare.Data && Live.Id < Spare.Id))
			{
				return false;
			}
		}
		const auto Worker = [Api, Empty, Id = Live.Id, Address = Live.Data, Alignment = Zero[1]]
		{
			// Identity only: no reflection or UObject reads from the worker.
			uint64 RejectedId = 19;
			int32 Untouched[3] = {11, 12, 13};
			return Api.Live(Id, Address, Empty) == -1 && Api.Width(Id, Address, 0, I32) == -1
				&& Api.Describe(Empty, nullptr, 0, Untouched) == -2 && Untouched[0] == 11
				&& Api.Create(Empty, 0, Alignment, &RejectedId) == nullptr && RejectedId == 0;
		};
		TestTrue(TEXT("Worker cannot inspect, create or consume a spare"), Async(EAsyncExecution::Thread, Worker).Get());
		TestTrue(TEXT("Game thread still owns both allocations"), Snapshot().Parked == 1 && Api.Live(Live.Id, Live.Data, Empty) == 1);
		const uint64 PreGcGeneration = Rureal::Script::GetReflectionGeneration();
		const uint64 Hits = Snapshot().ReusedFrames;
		CollectGarbage(GARBAGE_COLLECTION_KEEPFLAGS, true);
		TestTrue(TEXT("GC purged the plan and the spare"), Rureal::Script::GetReflectionGeneration() != PreGcGeneration
			&& Snapshot().Plans == 0 && Snapshot().Parked == 0);
		TestEqual(TEXT("GC unregistered the live token"), Api.Live(Live.Id, nullptr, Empty), UnknownId);
		if (!TestEqual(TEXT("Re-describe after GC"), Api.Describe(Empty, nullptr, 0, Zero), 0))
		{
			return false;
		}
		FLease PostGc(Api, Empty, Zero);
		Api.Release(Live.Id);
		TestTrue(TEXT("Cold post-GC checkout with a new ID"), PostGc.Data && PostGc.Id > Live.Id
			&& Api.Live(PostGc.Id, PostGc.Data, Empty) == 1 && Snapshot().ReusedFrames == Hits);
	}

	// A real linked, oversized frame uses normal UE construction and destruction.
	TStrongObjectPtr<UFunction> Large(NewObject<UFunction>(GetTransientPackage()));
	for (int32 Index = 0; Index <= MaxBytes / int32(sizeof(int64)); ++Index)
	{
		auto* Property = new FInt64Property(Large.Get(), FName(*FString::Printf(TEXT("Arg%d"), Index)));
		Property->SetPropertyFlags(CPF_Parm);
		Large->AddCppProperty(Property);
	}
	Large->StaticLink(true);
	int32 Shape[3] = {};
	if (!TestTrue(TEXT("Large frame still describes"), Api.Describe(Large.Get(), nullptr, -1, Shape) == 0
		&& Shape[0] > MaxBytes && Shape[1] > 0))
	{
		return false;
	}
	const FSnapshot Fallback = Snapshot();
	for (int32 Pass = 0; Pass < 2; ++Pass)
	{
		FLease Frame(Api, Large.Get(), Shape);
		if (!TestTrue(TEXT("Large frame keeps its alignment and full size"), Frame.Data
			&& Api.Live(Frame.Id, Frame.Data, Large.Get()) == 1 && reinterpret_cast<UPTRINT>(Frame.Data) % Shape[1] == 0))
		{
			return false;
		}
		TestEqual(TEXT("Trailing bytes cleared"), Frame.Data[Shape[0] - 1], uint8(0));
		Frame.Data[Shape[0] - 1] = 0x77;
	}
	TestTrue(TEXT("No large spare"), Snapshot().Parked == Fallback.Parked
		&& Snapshot().NewFrames == Fallback.NewFrames + 2 && Snapshot().ReusedFrames == Fallback.ReusedFrames);

	// A container can have a small header, but its elements and detached
	// descriptors still belong to exactly one call. Exercise UE's native thunk.
	TStrongObjectPtr<URsDelegateTestListener> Target(NewObject<URsDelegateTestListener>());
	UFunction* Labels = Target->FindFunction(GET_FUNCTION_NAME_CHECKED(URsDelegateTestListener, OnLabels));
	const ANSICHAR* Names[] = {"Labels"};
	int32 ArrayShape[4] = {};
	if (!TestTrue(TEXT("Describe the array"), Labels && Api.Describe(Labels, Names, 1, ArrayShape) == 0))
	{
		return false;
	}
	auto* Array = FindFProperty<FArrayProperty>(Labels, TEXT("Labels"));
	auto* Element = Array ? CastField<FStrProperty>(Array->Inner) : nullptr;
	if (!TestTrue(TEXT("Expected FString leaf"), Element && Array->GetOffset_ForInternal() == ArrayShape[3]))
	{
		return false;
	}
	const FSnapshot BeforeArray = Snapshot();
	for (int32 Pass = 0; Pass < 2; ++Pass)
	{
		FLease Frame(Api, Labels, ArrayShape);
		if (!TestNotNull(TEXT("Array storage"), Frame.Data))
		{
			return false;
		}
		const FString Label = Pass == 0 ? TEXT("first") : TEXT("第二个");
		{
			FScriptArrayHelper Helper(Array, Frame.Data + ArrayShape[3]);
			if (!TestEqual(TEXT("No surviving elements"), Helper.Num(), 0))
			{
				return false;
			}
			const int32 Index = Helper.AddValue();
			Element->SetPropertyValue(Helper.GetRawPtr(Index), Label);
		}
		TestTrue(TEXT("Dispatch array to real receiver"), Api.Invoke(Target.Get(), Labels, Frame.Data, nullptr));
		TestEqual(TEXT("Receiver got the owned copy"), Target->LastLabel, Label);
	}
	TestTrue(TEXT("No detached container retained"), Snapshot().Parked == BeforeArray.Parked
		&& Snapshot().NewFrames == BeforeArray.NewFrames + 2 && Snapshot().ReusedFrames == BeforeArray.ReusedFrames);

	// Change only the signature flags, not the address, name, size or alignment.
	TStrongObjectPtr<UFunction> Mutable(NewObject<UFunction>(GetTransientPackage()));
	auto* Value = new FIntProperty(Mutable.Get(), TEXT("Value"));
	Value->SetPropertyFlags(CPF_Parm);
	Mutable->AddCppProperty(Value);
	Mutable->StaticLink(true);
	if (!TestEqual(TEXT("Describe before relink"), Api.Describe(Mutable.Get(), nullptr, -1, Shape), 0))
	{
		return false;
	}
	FLease Old(Api, Mutable.Get(), Shape);
	if (!TestNotNull(TEXT("Checked out before drift"), Old.Data))
	{
		return false;
	}
	const uint64 Generation = Rureal::Script::GetReflectionGeneration();
	Value->SetPropertyFlags(CPF_ConstParm);
	int32 Rejected[3] = {1, 2, 3};
	TestEqual(TEXT("Fail the request that detected same-size drift"), Api.Describe(Mutable.Get(), nullptr, -1, Rejected), -2);
	TestTrue(TEXT("No partially published layout"), Rejected[0] == 1 && Rejected[1] == 2 && Rejected[2] == 3);
	TestTrue(TEXT("Both sides must resolve again"), Rureal::Script::GetReflectionGeneration() != Generation
		&& Snapshot().Plans == 0 && Snapshot().Parked == 0);
	TestEqual(TEXT("Old token cannot use a new plan"), Api.Live(Old.Id, nullptr, Mutable.Get()), UnknownId);
	if (!TestEqual(TEXT("Cold description after drift"), Api.Describe(Mutable.Get(), nullptr, -1, Shape), 0))
	{
		return false;
	}
	FLease Fresh(Api, Mutable.Get(), Shape);
	return TestTrue(TEXT("The new plan is usable with its own token"), Fresh.Data && Fresh.Id > Old.Id
		&& Api.Live(Fresh.Id, Fresh.Data, Mutable.Get()) == 1);
}

IMPLEMENT_SIMPLE_AUTOMATION_TEST(FRsFrameReusePlanLimitsTest, "Rureal.Interop.FrameReuse.PlanLimits",
	EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

bool FRsFrameReusePlanLimitsTest::RunTest(const FString& Parameters)
{
	using namespace RsFrameReuseTest;
	(void)Parameters;
	if (!TestTrue(TEXT("Game thread"), IsInGameThread()))
	{
		return false;
	}
	const FBindings Api;
	const bool bInitial = Snapshot().bEnabled;
	if (!TestTrue(TEXT("V1 bindings and idle host"), Api.Ready() && SetModeForTest(true)))
	{
		return false;
	}
	ON_SCOPE_EXIT { TestTrue(TEXT("Restore initial frame policy"), SetModeForTest(bInitial)); };

	// Flush plans inherited from earlier fixtures so both limits are isolated.
	Rureal::Script::BumpReflectionGeneration();
	if (!TestEqual(TEXT("No plans before the limit checks"), Snapshot().Plans, 0))
	{
		return false;
	}

	// More slots than the cache admits: describe and run, but never park or cache.
	{
		TStrongObjectPtr<UFunction> Wide(NewObject<UFunction>(GetTransientPackage()));
		for (int32 Index = 0; Index <= MaxSlots; ++Index)
		{
			auto* Property = new FInt64Property(Wide.Get(), FName(*FString::Printf(TEXT("Arg%d"), Index)));
			Property->SetPropertyFlags(CPF_Parm);
			Wide->AddCppProperty(Property);
		}
		Wide->StaticLink(true);
		int32 Shape[3] = {};
		if (!TestEqual(TEXT("Wide signature still describes"), Api.Describe(Wide.Get(), nullptr, -1, Shape), 0))
		{
			return false;
		}
		const FSnapshot Before = Snapshot();
		for (int32 Pass = 0; Pass < 2; ++Pass)
		{
			FLease Frame(Api, Wide.Get(), Shape);
			if (!TestNotNull(TEXT("Wide frame storage"), Frame.Data))
			{
				return false;
			}
		}
		TestTrue(TEXT("Slot limit falls back without a plan or spare"),
			Snapshot().Plans == Before.Plans && Snapshot().Parked == Before.Parked
			&& Snapshot().NewFrames == Before.NewFrames + 2
			&& Snapshot().ReusedFrames == Before.ReusedFrames);
	}

	// Fill the plan cache with exact, parkable signatures.
	TArray<TStrongObjectPtr<UFunction>> Pinned;
	for (int32 Index = 0; Index < MaxPlans; ++Index)
	{
		TStrongObjectPtr<UFunction> Function(NewObject<UFunction>(GetTransientPackage()));
		auto* Property = new FIntProperty(Function.Get(), TEXT("Value"));
		Property->SetPropertyFlags(CPF_Parm);
		Function->AddCppProperty(Property);
		Function->StaticLink(true);
		int32 Shape[3] = {};
		if (!TestEqual(TEXT("Fill signature describes"), Api.Describe(Function.Get(), nullptr, -1, Shape), 0))
		{
			return false;
		}
		Pinned.Add(MoveTemp(Function));
	}
	if (!TestEqual(TEXT("Plan cache is full, not over capacity"), Snapshot().Plans, MaxPlans))
	{
		return false;
	}

	// One more distinct signature must keep working through the generic path.
	TStrongObjectPtr<UFunction> Overflow(NewObject<UFunction>(GetTransientPackage()));
	auto* OverflowValue = new FIntProperty(Overflow.Get(), TEXT("Value"));
	OverflowValue->SetPropertyFlags(CPF_Parm);
	Overflow->AddCppProperty(OverflowValue);
	Overflow->StaticLink(true);
	int32 Shape[3] = {};
	if (!TestEqual(TEXT("Overflow signature describes"), Api.Describe(Overflow.Get(), nullptr, -1, Shape), 0))
	{
		return false;
	}
	const FSnapshot Full = Snapshot();
	for (int32 Pass = 0; Pass < 2; ++Pass)
	{
		FLease Frame(Api, Overflow.Get(), Shape);
		if (!TestNotNull(TEXT("Overflow frame storage"), Frame.Data))
		{
			return false;
		}
	}
	TestTrue(TEXT("Overflow uses generic frames without evicting a plan"),
		Snapshot().Plans == MaxPlans && Snapshot().Parked == Full.Parked
		&& Snapshot().NewFrames == Full.NewFrames + 2
		&& Snapshot().ReusedFrames == Full.ReusedFrames);

	// Leave no global plan behind for later fixtures.
	Pinned.Reset();
	Rureal::Script::BumpReflectionGeneration();
	return TestTrue(TEXT("Plan cache flushes after the limit checks"),
		Snapshot().Plans == 0 && Snapshot().Parked == 0);
}

#endif // WITH_DEV_AUTOMATION_TESTS && WITH_EDITOR

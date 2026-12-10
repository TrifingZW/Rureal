#include "Misc/AutomationTest.h"

#if WITH_DEV_AUTOMATION_TESTS

#include "Engine/EngineTypes.h"
#include "Engine/World.h"
#include "Misc/CommandLine.h"
#include "Misc/Parse.h"
#include "Misc/ScopeExit.h"
#include "RsKeyedBinding.h"
#include "Runtime/RsObjectId.h"
#include "Types/RsDelegateTest.h"
#include "UObject/Package.h"
#include "UObject/StrongObjectPtr.h"
#include "UObject/StructOnScope.h"
#include "UObject/UObjectGlobals.h"
#include "UObject/UnrealType.h"

// M4-03 delegate lifecycle across two ends. The enabled case drives two independent
// endpoint object graphs step by step and asserts that every bind, unbind, expiry and
// broadcast is scoped to the end that performed it. The cross-process half - real
// replication, RPC delivery and per-endpoint receipts - needs the M4-05 network
// fixture and stays as a disabled skeleton below.
namespace
{
	constexpr ANSICHAR LifecycleProperty[] = "ContainerNotify";
	constexpr ANSICHAR LifecycleFunction[] = "OnLabels";

	using FLifecyclePair = bool (RUREAL_KEYED_CC *)(uint64, const ANSICHAR*, uint64, const ANSICHAR*);
	using FLifecycleBroadcast = bool (RUREAL_KEYED_CC *)(uint64, const ANSICHAR*, uint8*);

	template <typename T>
	T ResolveLifecycleOperation(const ANSICHAR* Key)
	{
		return reinterpret_cast<T>(FRsBindsRegistry::GetBoundFunction("Bind_RsScript", Key,
			GetRurealFunctionSize(static_cast<T>(nullptr))));
	}

	struct FLifecycleApi
	{
		FLifecyclePair Add = ResolveLifecycleOperation<FLifecyclePair>(
			"Bind_RsScript_AddDelegate_v1_bool_u64_utf8_u64_utf8_c64");
		FLifecyclePair Remove = ResolveLifecycleOperation<FLifecyclePair>(
			"Bind_RsScript_RemoveDelegate_v1_bool_u64_utf8_u64_utf8_c64");
		FLifecyclePair Contains = ResolveLifecycleOperation<FLifecyclePair>(
			"Bind_RsScript_ContainsDelegate_v1_bool_u64_utf8_u64_utf8_c64");
		FLifecycleBroadcast Broadcast = ResolveLifecycleOperation<FLifecycleBroadcast>(
			"Bind_RsScript_BroadcastDelegate_v1_bool_u64_utf8_bytes_c64");

		bool IsComplete() const
		{
			return Add != nullptr && Remove != nullptr && Contains != nullptr && Broadcast != nullptr;
		}
	};

	UFunction* FindLifecycleSignature()
	{
		FProperty* const Property = FindFProperty<FProperty>(
			URsDelegateTestListener::StaticClass(), FName(UTF8_TO_TCHAR(LifecycleProperty)));
		const FMulticastDelegateProperty* const Multicast = CastField<FMulticastDelegateProperty>(Property);
		return Multicast != nullptr ? Multicast->SignatureFunction : nullptr;
	}

	/**
	 * One network end. Every object lives in `World`, which keeps the two ends apart
	 * without relying on process-local object ids being distinct.
	 */
	struct FDelegateEndpoint
	{
		FDelegateEndpoint(UWorld* InWorld, const FString& InLabel)
			: World(InWorld)
			, Label(InLabel)
			, Owner(NewObject<URsDelegateTestListener>(InWorld))
			, First(NewObject<URsDelegateTestListener>(InWorld))
			, Second(NewObject<URsDelegateTestListener>(InWorld))
		{
		}

		uint64 OwnerId() const { return Rureal::Interop::MakeObjectId(Owner.Get()); }
		uint64 FirstId() const { return Rureal::Interop::MakeObjectId(First.Get()); }
		uint64 SecondId() const { return Rureal::Interop::MakeObjectId(Second.Get()); }

		/** Dispatches through the published key; the signature has one array input. */
		bool Broadcast(FAutomationTestBase& Test, const FLifecycleApi& Api, UFunction* Signature) const
		{
			if (!Test.TestNotNull(Label + TEXT(": delegate signature"), Signature))
			{
				return false;
			}
			FStructOnScope Frame(Signature);
			return Api.Broadcast(OwnerId(), LifecycleProperty, Frame.GetStructMemory());
		}

		UWorld* World = nullptr;
		FString Label;
		TStrongObjectPtr<URsDelegateTestListener> Owner;
		TStrongObjectPtr<URsDelegateTestListener> First;
		TStrongObjectPtr<URsDelegateTestListener> Second;
	};

	struct FEndpointCounts
	{
		int32 First = 0;
		int32 Second = 0;
	};

	FEndpointCounts SnapshotCounts(const FDelegateEndpoint& Endpoint)
	{
		return FEndpointCounts{Endpoint.First->Count, Endpoint.Second->Count};
	}
}

IMPLEMENT_SIMPLE_AUTOMATION_TEST(FRsNativeDelegateEndpointLifecycleTest,
	"Rureal.Interop.NativeDelegateEndpointLifecycle",
	EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

bool FRsNativeDelegateEndpointLifecycleTest::RunTest(const FString& Parameters)
{
	(void)Parameters;
	if (!TestTrue(TEXT("The endpoint lifecycle runs on the game thread"), IsInGameThread()))
	{
		return false;
	}

	const FLifecycleApi Api;
	if (!TestTrue(TEXT("The published delegate bindings are registered"), Api.IsComplete()))
	{
		return false;
	}
	UFunction* const Signature = FindLifecycleSignature();
	if (!TestNotNull(TEXT("The multicast delegate signature is available"), Signature))
	{
		return false;
	}

	// Two worlds model the two ends; nothing below is shared between them except the
	// published bind keys.
	UWorld* const FirstWorld = UWorld::CreateWorld(EWorldType::Game, false);
	UWorld* const SecondWorld = UWorld::CreateWorld(EWorldType::Game, false);
	ON_SCOPE_EXIT
	{
		if (FirstWorld != nullptr)
		{
			FirstWorld->DestroyWorld(false);
		}
		if (SecondWorld != nullptr)
		{
			SecondWorld->DestroyWorld(false);
		}
	};
	if (!TestNotNull(TEXT("The first endpoint world was created"), FirstWorld)
		|| !TestNotNull(TEXT("The second endpoint world was created"), SecondWorld))
	{
		return false;
	}

	FDelegateEndpoint First(FirstWorld, TEXT("first end"));
	FDelegateEndpoint Second(SecondWorld, TEXT("second end"));
	if (!TestNotNull(TEXT("The first end's owner exists"), First.Owner.Get())
		|| !TestTrue(TEXT("The first end's listeners exist"),
			First.First.Get() != nullptr && First.Second.Get() != nullptr)
		|| !TestNotNull(TEXT("The second end's owner exists"), Second.Owner.Get())
		|| !TestTrue(TEXT("The second end's listeners exist"),
			Second.First.Get() != nullptr && Second.Second.Get() != nullptr))
	{
		return false;
	}

	// Step 1: each end binds its own target. The order is interleaved so a stray
	// process-global list would be visible in the next step.
	if (!TestTrue(TEXT("The first end binds its first target"),
			Api.Add(First.OwnerId(), LifecycleProperty, First.FirstId(), LifecycleFunction))
		|| !TestTrue(TEXT("The second end binds its first target"),
			Api.Add(Second.OwnerId(), LifecycleProperty, Second.FirstId(), LifecycleFunction)))
	{
		return false;
	}

	// Step 2: a broadcast on one end must not reach the other end's listener.
	{
		const FEndpointCounts FirstBefore = SnapshotCounts(First);
		const FEndpointCounts SecondBefore = SnapshotCounts(Second);
		if (!TestTrue(TEXT("The first end dispatches"), First.Broadcast(*this, Api, Signature)))
		{
			return false;
		}
		const FEndpointCounts FirstAfter = SnapshotCounts(First);
		const FEndpointCounts SecondAfterFirst = SnapshotCounts(Second);
		TestEqual(TEXT("The first end's first listener was called once"),
			FirstAfter.First, FirstBefore.First + 1);
		TestEqual(TEXT("The first end's second listener stayed idle"),
			FirstAfter.Second, FirstBefore.Second);
		TestEqual(TEXT("The first end's dispatch did not reach the second end"),
			SecondAfterFirst.First, SecondBefore.First);

		if (!TestTrue(TEXT("The second end dispatches"), Second.Broadcast(*this, Api, Signature)))
		{
			return false;
		}
		const FEndpointCounts SecondAfter = SnapshotCounts(Second);
		TestEqual(TEXT("The second end's listener was called by its own broadcast"),
			SecondAfter.First, SecondAfterFirst.First + 1);
		TestEqual(TEXT("The second end's second listener stayed idle"),
			SecondAfter.Second, SecondAfterFirst.Second);
		TestEqual(TEXT("The second end's dispatch did not reach the first end"),
			First.First->Count, FirstAfter.First);
	}

	// Step 3: a repeated bind from a replayed message is idempotent on that end only.
	if (!TestTrue(TEXT("Repeating the first end's bind succeeds"),
			Api.Add(First.OwnerId(), LifecycleProperty, First.FirstId(), LifecycleFunction))
		|| !TestTrue(TEXT("The first end still contains the pair"),
			Api.Contains(First.OwnerId(), LifecycleProperty, First.FirstId(), LifecycleFunction)))
	{
		return false;
	}
	{
		const FEndpointCounts FirstBefore = SnapshotCounts(First);
		if (!TestTrue(TEXT("The first end dispatches after the repeated bind"),
			First.Broadcast(*this, Api, Signature)))
		{
			return false;
		}
		TestEqual(TEXT("A repeated bind produced one callback, not two"),
			First.First->Count, FirstBefore.First + 1);
	}

	// Step 4: binding a second target on both ends keeps each list independent.
	if (!TestTrue(TEXT("The first end binds its second target"),
			Api.Add(First.OwnerId(), LifecycleProperty, First.SecondId(), LifecycleFunction))
		|| !TestTrue(TEXT("The second end binds its second target"),
			Api.Add(Second.OwnerId(), LifecycleProperty, Second.SecondId(), LifecycleFunction)))
	{
		return false;
	}

	// Step 5: removing on one end leaves the other end's pair untouched.
	if (!TestTrue(TEXT("The first end removes its first target"),
			Api.Remove(First.OwnerId(), LifecycleProperty, First.FirstId(), LifecycleFunction)))
	{
		return false;
	}
	TestFalse(TEXT("The first end no longer contains the removed pair"),
		Api.Contains(First.OwnerId(), LifecycleProperty, First.FirstId(), LifecycleFunction));
	TestTrue(TEXT("The second end still contains its own pair"),
		Api.Contains(Second.OwnerId(), LifecycleProperty, Second.FirstId(), LifecycleFunction));
	{
		const FEndpointCounts FirstBefore = SnapshotCounts(First);
		const FEndpointCounts SecondBefore = SnapshotCounts(Second);
		if (!TestTrue(TEXT("The first end dispatches after the removal"),
			First.Broadcast(*this, Api, Signature)))
		{
			return false;
		}
		TestEqual(TEXT("The removed listener was not called again"),
			First.First->Count, FirstBefore.First);
		TestEqual(TEXT("The surviving listener was called once"),
			First.Second->Count, FirstBefore.Second + 1);
		TestEqual(TEXT("The removal did not reach the second end"),
			Second.First->Count, SecondBefore.First);

		if (!TestTrue(TEXT("The second end dispatches after the first end's removal"),
			Second.Broadcast(*this, Api, Signature)))
		{
			return false;
		}
		TestEqual(TEXT("The second end still delivers to its first listener"),
			Second.First->Count, SecondBefore.First + 1);
		TestEqual(TEXT("The second end delivered to its second listener"),
			Second.Second->Count, SecondBefore.Second + 1);
	}

	// Step 6: an expired target is refused rather than dispatched, and a stale removal
	// cannot clear the replacement on the same end.
	{
		TStrongObjectPtr<URsDelegateTestListener> Expiring(
			NewObject<URsDelegateTestListener>(FirstWorld));
		const uint64 ExpiringId = Rureal::Interop::MakeObjectId(Expiring.Get());
		if (!TestTrue(TEXT("The first end binds an expiring target"),
			Api.Add(First.OwnerId(), LifecycleProperty, ExpiringId, LifecycleFunction)))
		{
			return false;
		}
		const int32 SecondBefore = First.Second->Count;
		const FEndpointCounts SecondEndBefore = SnapshotCounts(Second);
		Expiring->MarkAsGarbage();
		Expiring.Reset();
		TestFalse(TEXT("An invalidated target is not a member"),
			Api.Contains(First.OwnerId(), LifecycleProperty, ExpiringId, LifecycleFunction));
		TestFalse(TEXT("An invalidated target cannot be removed as a live pair"),
			Api.Remove(First.OwnerId(), LifecycleProperty, ExpiringId, LifecycleFunction));
		if (!TestTrue(TEXT("The first end dispatches with an expired target"),
			First.Broadcast(*this, Api, Signature)))
		{
			return false;
		}
		TestEqual(TEXT("The surviving listener still ran once"),
			First.Second->Count, SecondBefore + 1);
		TestEqual(TEXT("The expired target did not reach the second end"),
			Second.First->Count, SecondEndBefore.First);

		TestTrue(TEXT("The first end rebinds the second target"),
			Api.Add(First.OwnerId(), LifecycleProperty, First.SecondId(), LifecycleFunction));
		TestFalse(TEXT("A stale removal cannot clear the replacement"),
			Api.Remove(First.OwnerId(), LifecycleProperty, ExpiringId, LifecycleFunction));
		TestTrue(TEXT("The replacement is still bound"),
			Api.Contains(First.OwnerId(), LifecycleProperty, First.SecondId(), LifecycleFunction));
	}

	// Step 7: tearing down one end must not disturb the other end's list. The first
	// end's objects are released and collected while the second end stays live.
	First.Owner.Reset();
	First.First.Reset();
	First.Second.Reset();
	CollectGarbage(GARBAGE_COLLECTION_KEEPFLAGS);
	{
		const FEndpointCounts SecondBefore = SnapshotCounts(Second);
		if (!TestTrue(TEXT("The second end dispatches after the first end's teardown"),
			Second.Broadcast(*this, Api, Signature)))
		{
			return false;
		}
		TestEqual(TEXT("The second end still delivers after the first end was destroyed"),
			Second.First->Count, SecondBefore.First + 1);
		TestEqual(TEXT("The second end still delivers to its second listener"),
			Second.Second->Count, SecondBefore.Second + 1);
		TestTrue(TEXT("The second end still contains its own pairs"),
			Api.Contains(Second.OwnerId(), LifecycleProperty, Second.FirstId(), LifecycleFunction)
			&& Api.Contains(Second.OwnerId(), LifecycleProperty, Second.SecondId(), LifecycleFunction));
	}

	return true;
}

// ---------------------------------------------------------------------------------
// M4-03 / M4-05 handoff: the cross-process half of the delegate lifecycle.
//
// This test is intentionally `Disabled`: it cannot pass in a single process, because
// the acceptance requires a dedicated server and a client launched with the same
// `-RurealNetworkFixture=<run ID>` token and one explicit
// `-RurealDelegateLifecycleRole=Server|Client` each. Enable it only from the fixture
// launcher, after the run token and role are parsed, and after the endpoint world
// comes from the fixture (not from a world this test creates).
//
// Required per-endpoint assertions, in delivery order:
//   1. The script instance created by replication exists before the first bind, i.e.
//      the owner resolved from the replicated actor still has its Rust part.
//   2. Binding the same object/function pair twice (a replayed message) delivers
//      exactly one callback on that end.
//   3. An unbind performed on the server does not remove or rebind the client's pair,
//      and a client-side unbind does not affect the server.
//   4. Removal order is independent of binding order on each end, and a removal of an
//      already-released target fails with the original pair preserved.
//   5. Every broadcast count and bind/remove result is written to that endpoint's
//      receipt together with the owner and target object ids, so the launcher can
//      compare both ends without trusting a single log stream.
//
// The bind keys, the signature and the listener fixture below are the same ones the
// enabled in-process case uses, so enabling this skeleton exercises the same host
// path once the fixture supplies the endpoint.
// ---------------------------------------------------------------------------------
IMPLEMENT_SIMPLE_AUTOMATION_TEST(FRsNativeDelegateDualEndSkeletonTest,
	"Rureal.Interop.NativeDelegateDualEndNetwork.Skeleton",
	EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter
		| EAutomationTestFlags::Disabled)

bool FRsNativeDelegateDualEndSkeletonTest::RunTest(const FString& Parameters)
{
	(void)Parameters;
	FString Role;
	FString RunId;
	if (!TestTrue(TEXT("The dual-end skeleton requires -RurealDelegateLifecycleRole=Server|Client"),
			FParse::Value(FCommandLine::Get(), TEXT("RurealDelegateLifecycleRole="), Role))
		|| !TestTrue(TEXT("The dual-end skeleton requires -RurealNetworkFixture=<run ID>"),
			FParse::Value(FCommandLine::Get(), TEXT("RurealNetworkFixture="), RunId))
		|| !TestTrue(TEXT("The dual-end skeleton requires the Server or Client role"),
			Role == TEXT("Server") || Role == TEXT("Client")))
	{
		return false;
	}

	const FLifecycleApi Api;
	if (!TestTrue(TEXT("The published delegate bindings are registered"), Api.IsComplete()))
	{
		return false;
	}
	UFunction* const Signature = FindLifecycleSignature();
	if (!TestNotNull(TEXT("The multicast delegate signature is available"), Signature))
	{
		return false;
	}

	// M4-05 replaces this world with the fixture world of the running endpoint. A local
	// world keeps the skeleton compilable and makes the sequencing reviewable.
	UWorld* const World = UWorld::CreateWorld(EWorldType::Game, false);
	ON_SCOPE_EXIT
	{
		if (World != nullptr)
		{
			World->DestroyWorld(false);
		}
	};
	if (!TestNotNull(TEXT("The skeleton endpoint world was created"), World))
	{
		return false;
	}

	FDelegateEndpoint Endpoint(World, Role);
	if (!TestNotNull(TEXT("The endpoint owner exists"), Endpoint.Owner.Get())
		|| !TestTrue(TEXT("The endpoint listeners exist"),
			Endpoint.First.Get() != nullptr && Endpoint.Second.Get() != nullptr))
	{
		return false;
	}

	if (!TestTrue(TEXT("The endpoint binds the first target"),
			Api.Add(Endpoint.OwnerId(), LifecycleProperty, Endpoint.FirstId(), LifecycleFunction))
		|| !TestTrue(TEXT("The replayed bind is idempotent"),
			Api.Add(Endpoint.OwnerId(), LifecycleProperty, Endpoint.FirstId(), LifecycleFunction)))
	{
		return false;
	}
	const int32 FirstBefore = Endpoint.First->Count;
	if (!TestTrue(TEXT("The endpoint dispatches the replicated signal"),
		Endpoint.Broadcast(*this, Api, Signature)))
	{
		return false;
	}
	TestEqual(TEXT("The endpoint delivered exactly one callback"), Endpoint.First->Count, FirstBefore + 1);

	if (!TestTrue(TEXT("The endpoint binds the second target"),
			Api.Add(Endpoint.OwnerId(), LifecycleProperty, Endpoint.SecondId(), LifecycleFunction))
		|| !TestTrue(TEXT("The endpoint removes the first target before the second"),
			Api.Remove(Endpoint.OwnerId(), LifecycleProperty, Endpoint.FirstId(), LifecycleFunction)))
	{
		return false;
	}
	TestFalse(TEXT("The removed pair is gone on this endpoint"),
		Api.Contains(Endpoint.OwnerId(), LifecycleProperty, Endpoint.FirstId(), LifecycleFunction));
	TestTrue(TEXT("The surviving pair is still bound on this endpoint"),
		Api.Contains(Endpoint.OwnerId(), LifecycleProperty, Endpoint.SecondId(), LifecycleFunction));

	// The launcher owns the cross-end checks: it compares this endpoint's receipt
	// against the peer's. A single process must never claim that verification.
	AddInfo(FString::Printf(
		TEXT("Dual-end skeleton role %s, run %s: endpoint-local sequencing only. The peer comparison, RPC delivery and receipt binding are verified by the M4-05 launcher."),
		*Role, *RunId));
	return true;
}

#endif // WITH_DEV_AUTOMATION_TESTS

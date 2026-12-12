#include "Misc/AutomationTest.h"

#if WITH_DEV_AUTOMATION_TESTS

#include "Engine/World.h"
#include "Misc/ScopeExit.h"
#include "RsKeyedBinding.h"
#include "Runtime/RsObjectId.h"
#include "Types/RsDelegateTest.h"
#include "UObject/Package.h"
#include "UObject/StrongObjectPtr.h"
#include "UObject/StructOnScope.h"
#include "UObject/UObjectGlobals.h"
#include "UObject/UnrealType.h"

// M4-03 delegate acceptance: duplicate binding, unbind order and invalid targets
// across two independent worlds, using only the published Bind_RsScript keys.
namespace
{
	constexpr ANSICHAR MulticastProperty[] = "ContainerNotify";
	constexpr ANSICHAR SparseProperty[] = "SparseContainerNotify";
	constexpr ANSICHAR SingleProperty[] = "ReferenceQuery";
	constexpr ANSICHAR ListenerFunction[] = "OnLabels";
	constexpr ANSICHAR ReferenceFunction[] = "OnReferences";

	using FDelegatePair = bool (RUREAL_KEYED_CC *)(uint64, const ANSICHAR*, uint64, const ANSICHAR*);
	using FDelegateBroadcast = bool (RUREAL_KEYED_CC *)(uint64, const ANSICHAR*, uint8*);

	template <typename T>
	T ResolveDelegateOperation(const ANSICHAR* Key)
	{
		return reinterpret_cast<T>(FRsBindsRegistry::GetBoundFunction("Bind_RsScript", Key,
			GetRurealFunctionSize(static_cast<T>(nullptr))));
	}

	struct FDelegateApi
	{
		FDelegatePair Add = ResolveDelegateOperation<FDelegatePair>(
			"Bind_RsScript_AddDelegate_v1_bool_u64_utf8_u64_utf8_c64");
		FDelegatePair Remove = ResolveDelegateOperation<FDelegatePair>(
			"Bind_RsScript_RemoveDelegate_v1_bool_u64_utf8_u64_utf8_c64");
		FDelegatePair Contains = ResolveDelegateOperation<FDelegatePair>(
			"Bind_RsScript_ContainsDelegate_v1_bool_u64_utf8_u64_utf8_c64");
		FDelegateBroadcast Broadcast = ResolveDelegateOperation<FDelegateBroadcast>(
			"Bind_RsScript_BroadcastDelegate_v1_bool_u64_utf8_bytes_c64");
	};

	UFunction* FindDelegateSignature(UClass* OwnerClass, const ANSICHAR* PropertyName)
	{
		FProperty* Property = FindFProperty<FProperty>(OwnerClass, FName(UTF8_TO_TCHAR(PropertyName)));
		if (FMulticastDelegateProperty* Multicast = CastField<FMulticastDelegateProperty>(Property))
		{
			return Multicast->SignatureFunction;
		}
		if (FDelegateProperty* Single = CastField<FDelegateProperty>(Property))
		{
			return Single->SignatureFunction;
		}
		return nullptr;
	}

	bool BroadcastEmptyArguments(FAutomationTestBase& Test, const FDelegateApi& Api,
		uint64 OwnerId, const ANSICHAR* PropertyName, UFunction* Signature, const FString& Prefix)
	{
		if (!Test.TestNotNull(Prefix + TEXT(": delegate signature"), Signature))
		{
			return false;
		}
		// The signature has no data-bearing inputs for these fixtures; a zeroed frame
		// is the empty array / null reference the native listener expects.
		FStructOnScope Frame(Signature);
		return Api.Broadcast(OwnerId, PropertyName, Frame.GetStructMemory());
	}

	struct FWorldDelegateFixture
	{
		explicit FWorldDelegateFixture(UWorld* InWorld)
			: World(InWorld)
			, MulticastOwner(NewObject<URsDelegateTestListener>(World))
			, MulticastFirst(NewObject<URsDelegateTestListener>(World))
			, MulticastSecond(NewObject<URsDelegateTestListener>(World))
			, MulticastExpiring(NewObject<URsDelegateTestListener>(World))
			, SparseOwner(NewObject<URsDelegateTestListener>(World))
			, SparseFirst(NewObject<URsDelegateTestListener>(World))
			, SparseSecond(NewObject<URsDelegateTestListener>(World))
			, SparseExpiring(NewObject<URsDelegateTestListener>(World))
			, SingleOwner(NewObject<URsReferenceDelegateTestOwner>(World))
			, SingleFirst(NewObject<URsDelegateTestListener>(World))
			, SingleSecond(NewObject<URsDelegateTestListener>(World))
			, SingleExpiring(NewObject<URsDelegateTestListener>(World))
		{
		}

		UWorld* World = nullptr;
		TStrongObjectPtr<URsDelegateTestListener> MulticastOwner;
		TStrongObjectPtr<URsDelegateTestListener> MulticastFirst;
		TStrongObjectPtr<URsDelegateTestListener> MulticastSecond;
		TStrongObjectPtr<URsDelegateTestListener> MulticastExpiring;
		TStrongObjectPtr<URsDelegateTestListener> SparseOwner;
		TStrongObjectPtr<URsDelegateTestListener> SparseFirst;
		TStrongObjectPtr<URsDelegateTestListener> SparseSecond;
		TStrongObjectPtr<URsDelegateTestListener> SparseExpiring;
		TStrongObjectPtr<URsReferenceDelegateTestOwner> SingleOwner;
		TStrongObjectPtr<URsDelegateTestListener> SingleFirst;
		TStrongObjectPtr<URsDelegateTestListener> SingleSecond;
		TStrongObjectPtr<URsDelegateTestListener> SingleExpiring;
	};

	// Covers duplicate add/remove order on an inline or sparse multicast delegate.
	bool CheckMulticastScenario(FAutomationTestBase& Test, const FDelegateApi& Api,
		URsDelegateTestListener* Owner, URsDelegateTestListener* First, URsDelegateTestListener* Second,
		TStrongObjectPtr<URsDelegateTestListener>& Expiring, const ANSICHAR* Property,
		UFunction* Signature, const FString& Prefix)
	{
		const uint64 OwnerId = Rureal::Interop::MakeObjectId(Owner);
		const uint64 FirstId = Rureal::Interop::MakeObjectId(First);
		const uint64 SecondId = Rureal::Interop::MakeObjectId(Second);
		if (!Test.TestNotNull(Prefix + TEXT(": expiring target"), Expiring.Get()))
		{
			return false;
		}
		const uint64 ExpiringId = Rureal::Interop::MakeObjectId(Expiring.Get());
		const auto Broadcast = [&]()
		{
			return BroadcastEmptyArguments(Test, Api, OwnerId, Property, Signature, Prefix);
		};

		if (!Test.TestTrue(Prefix + TEXT(": bind the first target"),
			Api.Add(OwnerId, Property, FirstId, ListenerFunction))
			|| !Test.TestTrue(Prefix + TEXT(": duplicate binding is idempotent"),
				Api.Add(OwnerId, Property, FirstId, ListenerFunction)))
		{
			return false;
		}
		int32 FirstBefore = First->Count;
		int32 SecondBefore = Second->Count;
		if (!Test.TestTrue(Prefix + TEXT(": broadcast the duplicate pair"), Broadcast()))
		{
			return false;
		}
		Test.TestEqual(Prefix + TEXT(": duplicate binding delivered one callback"),
			First->Count - FirstBefore, 1);
		Test.TestEqual(Prefix + TEXT(": the unbound target was not called"),
			Second->Count - SecondBefore, 0);

		if (!Test.TestTrue(Prefix + TEXT(": bind a sibling target"),
			Api.Add(OwnerId, Property, SecondId, ListenerFunction)))
		{
			return false;
		}
		FirstBefore = First->Count;
		SecondBefore = Second->Count;
		if (!Test.TestTrue(Prefix + TEXT(": broadcast both targets"), Broadcast()))
		{
			return false;
		}
		Test.TestEqual(Prefix + TEXT(": the first target ran once"), First->Count - FirstBefore, 1);
		Test.TestEqual(Prefix + TEXT(": the sibling target ran once"), Second->Count - SecondBefore, 1);

		if (!Test.TestTrue(Prefix + TEXT(": remove the first pair"),
			Api.Remove(OwnerId, Property, FirstId, ListenerFunction)))
		{
			return false;
		}
		Test.TestFalse(Prefix + TEXT(": the removed pair is no longer present"),
			Api.Contains(OwnerId, Property, FirstId, ListenerFunction));
		Test.TestFalse(Prefix + TEXT(": removing the same pair twice fails"),
			Api.Remove(OwnerId, Property, FirstId, ListenerFunction));
		FirstBefore = First->Count;
		SecondBefore = Second->Count;
		if (!Test.TestTrue(Prefix + TEXT(": broadcast after the first removal"), Broadcast()))
		{
			return false;
		}
		Test.TestEqual(Prefix + TEXT(": the removed target did not run"),
			First->Count - FirstBefore, 0);
		Test.TestEqual(Prefix + TEXT(": the sibling target still ran"),
			Second->Count - SecondBefore, 1);

		if (!Test.TestTrue(Prefix + TEXT(": remove the sibling pair"),
			Api.Remove(OwnerId, Property, SecondId, ListenerFunction)))
		{
			return false;
		}
		Test.TestFalse(Prefix + TEXT(": an empty list does not broadcast"), Broadcast());

		// Remove in the opposite order: one removal must consume the duplicate add.
		if (!Test.TestTrue(Prefix + TEXT(": rebind the first pair"),
			Api.Add(OwnerId, Property, FirstId, ListenerFunction))
			|| !Test.TestTrue(Prefix + TEXT(": duplicate the first pair"),
				Api.Add(OwnerId, Property, FirstId, ListenerFunction))
			|| !Test.TestTrue(Prefix + TEXT(": bind the sibling pair"),
				Api.Add(OwnerId, Property, SecondId, ListenerFunction))
			|| !Test.TestTrue(Prefix + TEXT(": remove the sibling first"),
				Api.Remove(OwnerId, Property, SecondId, ListenerFunction)))
		{
			return false;
		}
		FirstBefore = First->Count;
		SecondBefore = Second->Count;
		if (!Test.TestTrue(Prefix + TEXT(": broadcast after reverse-order removal"), Broadcast()))
		{
			return false;
		}
		Test.TestEqual(Prefix + TEXT(": the duplicate pair still has one entry"),
			First->Count - FirstBefore, 1);
		Test.TestEqual(Prefix + TEXT(": the removed sibling did not run"),
			Second->Count - SecondBefore, 0);
		Test.TestTrue(Prefix + TEXT(": one removal consumes the duplicate pair"),
			Api.Remove(OwnerId, Property, FirstId, ListenerFunction));
		Test.TestFalse(Prefix + TEXT(": the duplicate pair is gone after one removal"),
			Api.Remove(OwnerId, Property, FirstId, ListenerFunction));
		Test.TestFalse(Prefix + TEXT(": the list is empty again"), Broadcast());

		// Invalid targets must be rejected without disturbing the current list.
		if (!Test.TestTrue(Prefix + TEXT(": bind the expiring target"),
			Api.Add(OwnerId, Property, ExpiringId, ListenerFunction)))
		{
			return false;
		}
		Test.TestFalse(Prefix + TEXT(": an unknown function cannot bind"),
			Api.Add(OwnerId, Property, FirstId, "RurealMissingDelegateTarget"));
		Test.TestFalse(Prefix + TEXT(": an incompatible signature cannot bind"),
			Api.Add(OwnerId, Property, FirstId, ReferenceFunction));
		Test.TestFalse(Prefix + TEXT(": a zero target cannot bind"),
			Api.Add(OwnerId, Property, 0, ListenerFunction));
		Test.TestFalse(Prefix + TEXT(": a zero target is not a clear request"),
			Api.Remove(OwnerId, Property, 0, ListenerFunction));
		Test.TestTrue(Prefix + TEXT(": rejected binds left the list intact"),
			Api.Contains(OwnerId, Property, ExpiringId, ListenerFunction));
		const int32 ExpiringBefore = Expiring->Count;
		if (!Test.TestTrue(Prefix + TEXT(": broadcast the expiring target"), Broadcast()))
		{
			return false;
		}
		Test.TestEqual(Prefix + TEXT(": the expiring target ran once"),
			Expiring->Count - ExpiringBefore, 1);

		Expiring->MarkAsGarbage();
		Expiring.Reset();
		// The expiring object is unreachable now; the cross-world phase collects it
		// once so the collected-slot serial path is still exercised.
		Test.TestFalse(Prefix + TEXT(": an invalidated target is not a member"),
			Api.Contains(OwnerId, Property, ExpiringId, ListenerFunction));
		Test.TestFalse(Prefix + TEXT(": an invalidated target cannot be removed"),
			Api.Remove(OwnerId, Property, ExpiringId, ListenerFunction));
		Test.TestFalse(Prefix + TEXT(": an invalidated target cannot be rebound"),
			Api.Add(OwnerId, Property, ExpiringId, ListenerFunction));
		Test.TestFalse(Prefix + TEXT(": a list with only an invalidated target does not broadcast"),
			Broadcast());

		// A stale removal must not clear a live replacement.
		if (!Test.TestTrue(Prefix + TEXT(": rebind a live replacement"),
			Api.Add(OwnerId, Property, SecondId, ListenerFunction)))
		{
			return false;
		}
		Test.TestFalse(Prefix + TEXT(": stale removal cannot clear the replacement"),
			Api.Remove(OwnerId, Property, ExpiringId, ListenerFunction));
		Test.TestTrue(Prefix + TEXT(": the live replacement is still bound"),
			Api.Contains(OwnerId, Property, SecondId, ListenerFunction));
		SecondBefore = Second->Count;
		if (!Test.TestTrue(Prefix + TEXT(": broadcast the live replacement"), Broadcast()))
		{
			return false;
		}
		Test.TestEqual(Prefix + TEXT(": only the live replacement ran"),
			Second->Count - SecondBefore, 1);
		Test.TestTrue(Prefix + TEXT(": clear the live replacement"),
			Api.Remove(OwnerId, Property, SecondId, ListenerFunction));
		return Test.TestFalse(Prefix + TEXT(": the list is empty after cleanup"), Broadcast());
	}

	// Covers singlecast replacement and exact-pair removal semantics.
	bool CheckSinglecastScenario(FAutomationTestBase& Test, const FDelegateApi& Api,
		URsReferenceDelegateTestOwner* Owner, URsDelegateTestListener* First, URsDelegateTestListener* Second,
		TStrongObjectPtr<URsDelegateTestListener>& Expiring, UFunction* Signature, const FString& Prefix)
	{
		const uint64 OwnerId = Rureal::Interop::MakeObjectId(Owner);
		const uint64 FirstId = Rureal::Interop::MakeObjectId(First);
		const uint64 SecondId = Rureal::Interop::MakeObjectId(Second);
		if (!Test.TestNotNull(Prefix + TEXT(": expiring target"), Expiring.Get()))
		{
			return false;
		}
		const uint64 ExpiringId = Rureal::Interop::MakeObjectId(Expiring.Get());
		const auto Broadcast = [&]()
		{
			return BroadcastEmptyArguments(Test, Api, OwnerId, SingleProperty, Signature, Prefix);
		};

		if (!Test.TestTrue(Prefix + TEXT(": bind the first target"),
			Api.Add(OwnerId, SingleProperty, FirstId, ReferenceFunction))
			|| !Test.TestTrue(Prefix + TEXT(": duplicate binding replaces the same pair"),
				Api.Add(OwnerId, SingleProperty, FirstId, ReferenceFunction)))
		{
			return false;
		}
		Test.TestFalse(Prefix + TEXT(": the clear sentinel must have a non-null empty name"),
			Api.Remove(OwnerId, SingleProperty, 0, nullptr));
		Test.TestFalse(Prefix + TEXT(": a name with no target is not a clear request"),
			Api.Remove(OwnerId, SingleProperty, 0, ReferenceFunction));
		Test.TestFalse(Prefix + TEXT(": same object and compatible but different method cannot unbind"),
			Api.Remove(OwnerId, SingleProperty, FirstId, "OnMulticastReferences"));
		Test.TestFalse(Prefix + TEXT(": same slot types with out direction cannot replace an input binding"),
			Api.Add(OwnerId, SingleProperty, SecondId, "OnReferencesOut"));
		Test.TestFalse(Prefix + TEXT(": same slot types with inout direction cannot replace an input binding"),
			Api.Add(OwnerId, SingleProperty, SecondId, "OnReferencesInOut"));
		Test.TestFalse(Prefix + TEXT(": an interface mismatch cannot replace the pair"),
			Api.Add(OwnerId, SingleProperty, SecondId, "OnWrongReferences"));
		Test.TestTrue(Prefix + TEXT(": the singlecast pair is present"),
			Api.Contains(OwnerId, SingleProperty, FirstId, ReferenceFunction));
		int32 FirstBefore = First->ReferenceCount;
		if (!Test.TestTrue(Prefix + TEXT(": broadcast the singlecast pair"), Broadcast()))
		{
			return false;
		}
		Test.TestEqual(Prefix + TEXT(": duplicate binding delivered one callback"),
			First->ReferenceCount - FirstBefore, 1);

		if (!Test.TestTrue(Prefix + TEXT(": bind a replacement target"),
			Api.Add(OwnerId, SingleProperty, SecondId, ReferenceFunction)))
		{
			return false;
		}
		Test.TestFalse(Prefix + TEXT(": replacement displaced the first pair"),
			Api.Contains(OwnerId, SingleProperty, FirstId, ReferenceFunction));
		Test.TestTrue(Prefix + TEXT(": the replacement is bound"),
			Api.Contains(OwnerId, SingleProperty, SecondId, ReferenceFunction));
		FirstBefore = First->ReferenceCount;
		const int32 SecondBefore = Second->ReferenceCount;
		if (!Test.TestTrue(Prefix + TEXT(": broadcast the replacement"), Broadcast()))
		{
			return false;
		}
		Test.TestEqual(Prefix + TEXT(": the displaced target did not run"),
			First->ReferenceCount - FirstBefore, 0);
		Test.TestEqual(Prefix + TEXT(": the replacement ran once"),
			Second->ReferenceCount - SecondBefore, 1);

		Test.TestFalse(Prefix + TEXT(": removing a displaced pair fails"),
			Api.Remove(OwnerId, SingleProperty, FirstId, ReferenceFunction));
		Test.TestTrue(Prefix + TEXT(": removing the bound pair succeeds"),
			Api.Remove(OwnerId, SingleProperty, SecondId, ReferenceFunction));
		Test.TestFalse(Prefix + TEXT(": an empty singlecast does not broadcast"), Broadcast());

		// Invalid targets must be rejected without disturbing the binding.
		if (!Test.TestTrue(Prefix + TEXT(": bind the expiring target"),
			Api.Add(OwnerId, SingleProperty, ExpiringId, ReferenceFunction)))
		{
			return false;
		}
		Test.TestFalse(Prefix + TEXT(": an unknown function cannot bind"),
			Api.Add(OwnerId, SingleProperty, FirstId, "RurealMissingDelegateTarget"));
		Test.TestFalse(Prefix + TEXT(": an incompatible signature cannot bind"),
			Api.Add(OwnerId, SingleProperty, FirstId, ListenerFunction));
		Test.TestFalse(Prefix + TEXT(": a zero target cannot bind"),
			Api.Add(OwnerId, SingleProperty, 0, ReferenceFunction));
		Test.TestTrue(Prefix + TEXT(": rejected binds left the singlecast intact"),
			Api.Contains(OwnerId, SingleProperty, ExpiringId, ReferenceFunction));
		const int32 ExpiringBefore = Expiring->ReferenceCount;
		if (!Test.TestTrue(Prefix + TEXT(": broadcast the expiring target"), Broadcast()))
		{
			return false;
		}
		Test.TestEqual(Prefix + TEXT(": the expiring target ran once"),
			Expiring->ReferenceCount - ExpiringBefore, 1);

		Expiring->MarkAsGarbage();
		Expiring.Reset();
		// The expiring object is unreachable now; the cross-world phase collects it
		// once so the collected-slot serial path is still exercised.
		Test.TestFalse(Prefix + TEXT(": an invalidated target is not a member"),
			Api.Contains(OwnerId, SingleProperty, ExpiringId, ReferenceFunction));
		Test.TestFalse(Prefix + TEXT(": an invalidated target cannot be removed"),
			Api.Remove(OwnerId, SingleProperty, ExpiringId, ReferenceFunction));
		Test.TestFalse(Prefix + TEXT(": an invalidated target cannot be rebound"),
			Api.Add(OwnerId, SingleProperty, ExpiringId, ReferenceFunction));
		Test.TestFalse(Prefix + TEXT(": an empty singlecast after invalidation does not broadcast"),
			Broadcast());

		if (!Test.TestTrue(Prefix + TEXT(": rebind a live replacement"),
			Api.Add(OwnerId, SingleProperty, SecondId, ReferenceFunction)))
		{
			return false;
		}
		Test.TestFalse(Prefix + TEXT(": stale removal cannot clear the replacement"),
			Api.Remove(OwnerId, SingleProperty, ExpiringId, ReferenceFunction));
		Test.TestTrue(Prefix + TEXT(": the live replacement is still bound"),
			Api.Contains(OwnerId, SingleProperty, SecondId, ReferenceFunction));
		const int32 ReplacementBefore = Second->ReferenceCount;
		if (!Test.TestTrue(Prefix + TEXT(": broadcast after the stale removal"), Broadcast()))
		{
			return false;
		}
		Test.TestEqual(Prefix + TEXT(": only the live replacement ran"),
			Second->ReferenceCount - ReplacementBefore, 1);

		// Generated unbind_* sends (0, ""); it clears a live singlecast and is idempotent.
		Test.TestTrue(Prefix + TEXT(": the generated clear sentinel unbinds"),
			Api.Remove(OwnerId, SingleProperty, 0, ""));
		Test.TestFalse(Prefix + TEXT(": the cleared pair is gone"),
			Api.Contains(OwnerId, SingleProperty, SecondId, ReferenceFunction));
		Test.TestTrue(Prefix + TEXT(": clearing an empty singlecast also succeeds"),
			Api.Remove(OwnerId, SingleProperty, 0, ""));
		return Test.TestFalse(Prefix + TEXT(": the cleared singlecast does not broadcast"), Broadcast());
	}
}

IMPLEMENT_SIMPLE_AUTOMATION_TEST(FRsNativeDelegateWorldIsolationTest,
	"Rureal.Interop.NativeDelegateWorldIsolation",
	EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

bool FRsNativeDelegateWorldIsolationTest::RunTest(const FString& Parameters)
{
	(void)Parameters;
	if (!TestTrue(TEXT("Delegate world isolation runs on the game thread"), IsInGameThread()))
	{
		return false;
	}
	const FDelegateApi Api;
	if (!TestTrue(TEXT("The published delegate bindings are registered"),
		Api.Add != nullptr && Api.Remove != nullptr && Api.Contains != nullptr && Api.Broadcast != nullptr))
	{
		return false;
	}

	UFunction* const InlineSignature = FindDelegateSignature(
		URsDelegateTestListener::StaticClass(), MulticastProperty);
	UFunction* const SparseSignature = FindDelegateSignature(
		URsDelegateTestListener::StaticClass(), SparseProperty);
	UFunction* const SingleSignature = FindDelegateSignature(
		URsReferenceDelegateTestOwner::StaticClass(), SingleProperty);
	if (!TestNotNull(TEXT("Inline multicast delegate signature"), InlineSignature)
		|| !TestNotNull(TEXT("Sparse multicast delegate signature"), SparseSignature)
		|| !TestNotNull(TEXT("Singlecast delegate signature"), SingleSignature))
	{
		return false;
	}

	// Two independent transient worlds keep every probe explicitly associated with
	// one world, so list changes in one cannot be mistaken for global delegate state.
	UWorld* FirstWorld = UWorld::CreateWorld(EWorldType::Game, false);
	UWorld* SecondWorld = UWorld::CreateWorld(EWorldType::Game, false);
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
	if (!TestNotNull(TEXT("The first isolated world was created"), FirstWorld)
		|| !TestNotNull(TEXT("The second isolated world was created"), SecondWorld))
	{
		return false;
	}

	TUniquePtr<FWorldDelegateFixture> First = MakeUnique<FWorldDelegateFixture>(FirstWorld);
	TUniquePtr<FWorldDelegateFixture> Second = MakeUnique<FWorldDelegateFixture>(SecondWorld);
	TestTrue(TEXT("The first world's owner resolves to the first world"),
		First->MulticastOwner->GetWorld() == FirstWorld);
	TestTrue(TEXT("The second world's owner resolves to the second world"),
		Second->MulticastOwner->GetWorld() == SecondWorld);

	const FString FirstLabel(TEXT("first world"));
	const FString SecondLabel(TEXT("second world"));
	if (!CheckMulticastScenario(*this, Api, First->MulticastOwner.Get(), First->MulticastFirst.Get(),
			First->MulticastSecond.Get(), First->MulticastExpiring, MulticastProperty,
			InlineSignature, FirstLabel + TEXT(": inline multicast"))
		|| !CheckMulticastScenario(*this, Api, Second->MulticastOwner.Get(), Second->MulticastFirst.Get(),
			Second->MulticastSecond.Get(), Second->MulticastExpiring, MulticastProperty,
			InlineSignature, SecondLabel + TEXT(": inline multicast"))
		|| !CheckMulticastScenario(*this, Api, First->SparseOwner.Get(), First->SparseFirst.Get(),
			First->SparseSecond.Get(), First->SparseExpiring, SparseProperty,
			SparseSignature, FirstLabel + TEXT(": sparse multicast"))
		|| !CheckMulticastScenario(*this, Api, Second->SparseOwner.Get(), Second->SparseFirst.Get(),
			Second->SparseSecond.Get(), Second->SparseExpiring, SparseProperty,
			SparseSignature, SecondLabel + TEXT(": sparse multicast"))
		|| !CheckSinglecastScenario(*this, Api, First->SingleOwner.Get(), First->SingleFirst.Get(),
			First->SingleSecond.Get(), First->SingleExpiring,
			SingleSignature, FirstLabel + TEXT(": singlecast"))
		|| !CheckSinglecastScenario(*this, Api, Second->SingleOwner.Get(), Second->SingleFirst.Get(),
			Second->SingleSecond.Get(), Second->SingleExpiring,
			SingleSignature, SecondLabel + TEXT(": singlecast")))
	{
		return false;
	}

	// 只改变相同 UE 类型的参数方向。普通 IsSignatureCompatibleWith 可能忽略这些标记。
	TStrongObjectPtr<URsReferenceMulticastTestOwner> DirectionOwner(NewObject<URsReferenceMulticastTestOwner>(FirstWorld));
	const uint64 DirectionOwnerId = Rureal::Interop::MakeObjectId(DirectionOwner.Get());
	const uint64 DirectionTarget = Rureal::Interop::MakeObjectId(First->MulticastFirst.Get());
	TestTrue(TEXT("Input-only multicast signature accepts the matching handler"),
		Api.Add(DirectionOwnerId, "InValueNotify", DirectionTarget, "OnMulticastReferences"));
	if (!TestFalse(TEXT("Multicast rejects the same slot types with out direction"),
		Api.Add(DirectionOwnerId, "InValueNotify", DirectionTarget, "OnReferencesOut"))
		|| !TestFalse(TEXT("Multicast rejects the same slot types with const-reference direction"),
			Api.Add(DirectionOwnerId, "InValueNotify", DirectionTarget, "OnMulticastConstRefReferences")))
	{
		return false;
	}
	TestFalse(TEXT("Compatible but different method cannot remove the multicast pair"),
		Api.Remove(DirectionOwnerId, "InValueNotify", DirectionTarget, "OnReferences"));
	TestTrue(TEXT("Rejected mutations preserve exactly the original multicast callback"),
		BroadcastEmptyArguments(*this, Api, DirectionOwnerId, "InValueNotify",
			FindDelegateSignature(DirectionOwner->GetClass(), "InValueNotify"), FirstLabel));
	TestEqual(TEXT("Only the correct direction ran"), First->MulticastFirst->MulticastReferenceCount, 1);
	TestEqual(TEXT("No const-reference callback"), First->MulticastFirst->MulticastConstRefCount, 0);
	TestEqual(TEXT("No out callback"), First->MulticastFirst->OutCount, 0);
	TestTrue(TEXT("Matching multicast removal"), Api.Remove(DirectionOwnerId, "InValueNotify", DirectionTarget, "OnMulticastReferences"));

	// Each owner has its own list; cross-owner contains/broadcast must miss.
	const uint64 FirstOwnerId = Rureal::Interop::MakeObjectId(First->MulticastOwner.Get());
	const uint64 SecondOwnerId = Rureal::Interop::MakeObjectId(Second->MulticastOwner.Get());
	const uint64 FirstTargetId = Rureal::Interop::MakeObjectId(First->MulticastFirst.Get());
	const uint64 SecondTargetId = Rureal::Interop::MakeObjectId(Second->MulticastFirst.Get());
	if (!TestTrue(TEXT("Bind a target in the first world"),
			Api.Add(FirstOwnerId, MulticastProperty, FirstTargetId, ListenerFunction))
		|| !TestTrue(TEXT("Bind a target in the second world"),
			Api.Add(SecondOwnerId, MulticastProperty, SecondTargetId, ListenerFunction)))
	{
		return false;
	}
	TestFalse(TEXT("An explicit cross-world multicast subscription is refused"),
		Api.Add(FirstOwnerId, MulticastProperty, SecondTargetId, ListenerFunction));
	TestFalse(TEXT("Cross-world removal is refused without changing either list"),
		Api.Remove(SecondOwnerId, MulticastProperty, FirstTargetId, ListenerFunction));
	TestFalse(TEXT("A legacy index-only target cannot remove a live full-id pair"),
		Api.Remove(FirstOwnerId, MulticastProperty, static_cast<uint32>(FirstTargetId), ListenerFunction));
	TestFalse(TEXT("A legacy index-only owner cannot mutate the live list"),
		Api.Remove(static_cast<uint32>(FirstOwnerId), MulticastProperty, FirstTargetId, ListenerFunction));
	TestFalse(TEXT("The first world's owner does not see the second world's target"),
		Api.Contains(FirstOwnerId, MulticastProperty, SecondTargetId, ListenerFunction));
	TestFalse(TEXT("The second world's owner does not see the first world's target"),
		Api.Contains(SecondOwnerId, MulticastProperty, FirstTargetId, ListenerFunction));

	int32 FirstBefore = First->MulticastFirst->Count;
	int32 SecondBefore = Second->MulticastFirst->Count;
	const auto BroadcastFirst = [&]()
	{
		return BroadcastEmptyArguments(*this, Api, FirstOwnerId, MulticastProperty,
			InlineSignature, FirstLabel);
	};
	const auto BroadcastSecond = [&]()
	{
		return BroadcastEmptyArguments(*this, Api, SecondOwnerId, MulticastProperty,
			InlineSignature, SecondLabel);
	};
	if (!TestTrue(TEXT("Broadcast the first world's list"), BroadcastFirst())
		|| !TestTrue(TEXT("Broadcast the second world's list"), BroadcastSecond()))
	{
		return false;
	}
	TestEqual(TEXT("The first world's target ran once"),
		First->MulticastFirst->Count - FirstBefore, 1);
	TestEqual(TEXT("The second world's target ran once"),
		Second->MulticastFirst->Count - SecondBefore, 1);

	// Invalidating a target in one world must not disturb the other world's list.
	// This is also the single full collection point, so the earlier marked targets
	// exercise the collected-slot serial path here.
	First->MulticastFirst->MarkAsGarbage();
	First->MulticastFirst.Reset();
	CollectGarbage(GARBAGE_COLLECTION_KEEPFLAGS);
	TestFalse(TEXT("The invalidated target leaves the first world's list"),
		Api.Contains(FirstOwnerId, MulticastProperty, FirstTargetId, ListenerFunction));
	TestTrue(TEXT("The second world's list still contains its target"),
		Api.Contains(SecondOwnerId, MulticastProperty, SecondTargetId, ListenerFunction));
	TestFalse(TEXT("The first world's list no longer broadcasts"), BroadcastFirst());
	SecondBefore = Second->MulticastFirst->Count;
	if (!TestTrue(TEXT("The second world's list still broadcasts"), BroadcastSecond()))
	{
		return false;
	}
	TestEqual(TEXT("The second world's target ran again"),
		Second->MulticastFirst->Count - SecondBefore, 1);

	// Tearing down one world must not disturb the surviving world's delegate list.
	const uint64 FirstSingleOwner = Rureal::Interop::MakeObjectId(First->SingleOwner.Get());
	const uint64 FirstSingleTarget = Rureal::Interop::MakeObjectId(First->SingleFirst.Get());
	TestTrue(TEXT("Singlecast owner binds before world teardown"),
		Api.Add(FirstSingleOwner, SingleProperty, FirstSingleTarget, ReferenceFunction));
	TestFalse(TEXT("A target from another world cannot replace the singlecast"),
		Api.Add(FirstSingleOwner, SingleProperty, Rureal::Interop::MakeObjectId(Second->SingleFirst.Get()), ReferenceFunction));
	TestTrue(TEXT("The local singlecast remains bound"),
		Api.Contains(FirstSingleOwner, SingleProperty, FirstSingleTarget, ReferenceFunction));
	First->SingleOwner->MarkAsGarbage();
	First->SingleOwner.Reset();
	TestFalse(TEXT("Dead owner cannot receive a clear sentinel"), Api.Remove(FirstSingleOwner, SingleProperty, 0, ""));
	TestFalse(TEXT("Dead owner cannot broadcast to a surviving listener"), BroadcastEmptyArguments(
		*this, Api, FirstSingleOwner, SingleProperty, SingleSignature, FirstLabel));
	FirstWorld->DestroyWorld(false);
	FirstWorld = nullptr;
	const int32 SurvivingBefore = Second->MulticastFirst->Count;
	if (!TestTrue(TEXT("The surviving world broadcasts after the other world is destroyed"),
		BroadcastSecond()))
	{
		return false;
	}
	TestEqual(TEXT("The surviving world's target ran after teardown"),
		Second->MulticastFirst->Count - SurvivingBefore, 1);
	return true;
}

#endif // WITH_DEV_AUTOMATION_TESTS

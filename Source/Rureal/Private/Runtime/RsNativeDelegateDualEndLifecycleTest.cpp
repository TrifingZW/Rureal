#include "Runtime/RsScriptInheritanceDelegateEndpoint.h"

#if WITH_DEV_AUTOMATION_TESTS

#include "Engine/World.h"
#include "GameFramework/Actor.h"
#include "HAL/PlatformProcess.h"
#include "Internal/RsRuntimeAccess.h"
#include "Misc/AutomationTest.h"
#include "Misc/CommandLine.h"
#include "Misc/Guid.h"
#include "Misc/Parse.h"
#include "Misc/ScopeExit.h"
#include "RsKeyedBinding.h"
#include "Runtime/RsObjectId.h"
#include "Runtime/RsRuntimeHost.h"
#include "Types/RsDelegateTest.h"
#include "UObject/StrongObjectPtr.h"
#include "UObject/StructOnScope.h"
#include "UObject/UObjectGlobals.h"
#include "UObject/UnrealType.h"

namespace
{
	constexpr ANSICHAR LifecycleProperty[] = "ContainerNotify";
	constexpr ANSICHAR LifecycleFunction[] = "OnLabels";
	constexpr ANSICHAR LifecycleSingle[] = "ReferenceQuery";
	constexpr ANSICHAR LifecycleQuery[] = "OnReferences";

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
}

/** 每个阶段都经过发布的绑定键，不调用测试对象的原生委托捷径。 */
struct FRsScriptInheritanceDelegateEndpoint::FState
{
	FState(UObject* InScope, bool bInServer)
		: Scope(InScope)
		, bServer(bInServer)
		, Owner(NewObject<URsDelegateTestListener>(InScope))
		, Single(NewObject<URsReferenceDelegateTestOwner>(InScope))
		, First(NewObject<URsDelegateTestListener>(InScope))
		, Second(NewObject<URsDelegateTestListener>(InScope))
		, OwnerId(Rureal::Interop::MakeObjectId(Owner.Get()))
		, SingleId(Rureal::Interop::MakeObjectId(Single.Get()))
		, A(Rureal::Interop::MakeObjectId(First.Get()))
		, B(Rureal::Interop::MakeObjectId(Second.Get()))
	{
	}

	TWeakObjectPtr<UObject> Scope;
	bool bServer;
	int32 NextPhase = 0;
	TStrongObjectPtr<URsDelegateTestListener> Owner;
	TStrongObjectPtr<URsReferenceDelegateTestOwner> Single;
	TStrongObjectPtr<URsDelegateTestListener> First;
	TStrongObjectPtr<URsDelegateTestListener> Second;
	const uint64 OwnerId;
	const uint64 SingleId;
	const uint64 A;
	const uint64 B;
	uint64 Expired = 0;

	bool Run(int32 Phase, FString& Receipt)
	{
		const FLifecycleApi Api;
		const auto* MultiProperty = FindFProperty<FMulticastDelegateProperty>(
			URsDelegateTestListener::StaticClass(), TEXT("ContainerNotify"));
		const auto* SingleProperty = FindFProperty<FDelegateProperty>(
			URsReferenceDelegateTestOwner::StaticClass(), TEXT("ReferenceQuery"));
		if (!Api.IsComplete() || MultiProperty == nullptr || SingleProperty == nullptr
			|| !IsValid(MultiProperty->SignatureFunction) || !IsValid(SingleProperty->SignatureFunction)
			|| !IsValid(Owner.Get()) || !IsValid(Single.Get()) || !IsValid(First.Get()) || !IsValid(Second.Get())
			|| OwnerId == 0 || SingleId == 0 || A == 0 || B == 0 || A == B)
		{
			Receipt += TEXT(" missing-input");
			return false;
		}
		Receipt += FString::Printf(TEXT(" owner=%llu single=%llu a=%llu b=%llu"), OwnerId, SingleId, A, B);
		bool bPassed = true;
		const auto Expect = [&](const TCHAR* Operation, bool Actual, bool Expected = true)
		{
			Receipt += FString::Printf(TEXT(" %s=%d"), Operation, Actual ? 1 : 0);
			bPassed &= Actual == Expected;
		};
		const auto Broadcast = [&](uint64 Id, const ANSICHAR* Name, UFunction* Signature)
		{
			FStructOnScope Frame(Signature);
			return Api.Broadcast(Id, Name, Frame.GetStructMemory());
		};
		const int32 BeforeA = First->Count;
		const int32 BeforeB = Second->Count;
		const int32 BeforeSingleA = First->ReferenceCount;
		const int32 BeforeSingleB = Second->ReferenceCount;
		const uint64 Removed = bServer ? A : B;
		const uint64 Survivor = bServer ? B : A;

		if (Phase == 0)
		{
			Expect(TEXT("addA"), Api.Add(OwnerId, LifecycleProperty, A, LifecycleFunction));
			Expect(TEXT("replayA"), Api.Add(OwnerId, LifecycleProperty, A, LifecycleFunction));
			Expect(TEXT("addB"), Api.Add(OwnerId, LifecycleProperty, B, LifecycleFunction));
			Expect(TEXT("singleA"), Api.Add(SingleId, LifecycleSingle, A, LifecycleQuery));
			Expect(TEXT("replaySingle"), Api.Add(SingleId, LifecycleSingle, A, LifecycleQuery));
			Expect(TEXT("unknown"), Api.Add(OwnerId, LifecycleProperty, A, "MissingHandler"), false);
			Expect(TEXT("wrongReturn"), Api.Add(OwnerId, LifecycleProperty, A, "QueryContainers"), false);
			Expect(TEXT("zero"), Api.Add(OwnerId, LifecycleProperty, 0, LifecycleFunction), false);
			Expect(TEXT("wrongPair"), Api.Remove(SingleId, LifecycleSingle, A, "OnMulticastReferences"), false);
			Expect(TEXT("wrongDirection"), Api.Add(SingleId, LifecycleSingle, B, "OnReferencesInOut"), false);
			Expect(TEXT("multiClear"), Api.Remove(OwnerId, LifecycleProperty, 0, ""), false);
			Expect(TEXT("nullClear"), Api.Remove(SingleId, LifecycleSingle, 0, nullptr), false);
			if (!bPassed)
			{
				return false; // 错误签名若意外被接受，不得拿合法签名的缓冲区调用它。
			}
		}
		// Server 先删 A，Client 下一轮才删 B。未操作的一端必须继续收到原始订阅。
		if ((Phase == 1 && bServer) || (Phase == 2 && !bServer))
		{
			Expect(TEXT("remove"), Api.Remove(OwnerId, LifecycleProperty, Removed, LifecycleFunction));
			Expect(TEXT("repeatRemove"), Api.Remove(OwnerId, LifecycleProperty, Removed, LifecycleFunction), false);
			Expect(TEXT("replace"), Api.Add(SingleId, LifecycleSingle, B, LifecycleQuery));
			Expect(TEXT("displaced"), Api.Remove(SingleId, LifecycleSingle, A, LifecycleQuery), false);
		}
		if (Phase == 3)
		{
			TStrongObjectPtr<URsDelegateTestListener> Expiring(NewObject<URsDelegateTestListener>(Scope.Get()));
			if (!IsValid(Expiring.Get()))
			{
				return false;
			}
			Expired = Rureal::Interop::MakeObjectId(Expiring.Get());
			Receipt += FString::Printf(TEXT(" expired=%llu"), Expired);
			Expect(TEXT("temporary"), Api.Add(OwnerId, LifecycleProperty, Expired, LifecycleFunction));
			Expect(TEXT("temporarySingle"), Api.Add(SingleId, LifecycleSingle, Expired, LifecycleQuery));
			Expiring->MarkAsGarbage();
			Expiring.Reset();
			Expect(TEXT("deadContains"), Api.Contains(OwnerId, LifecycleProperty, Expired, LifecycleFunction), false);
			Expect(TEXT("deadAdd"), Api.Add(OwnerId, LifecycleProperty, Expired, LifecycleFunction), false);
			Expect(TEXT("deadRemove"), Api.Remove(OwnerId, LifecycleProperty, Expired, LifecycleFunction), false);
			Expect(TEXT("deadSingle"), Broadcast(SingleId, LifecycleSingle, SingleProperty->SignatureFunction), false);
			Expect(TEXT("recover"), Api.Add(SingleId, LifecycleSingle, B, LifecycleQuery));
			Expect(TEXT("staleSingle"), Api.Remove(SingleId, LifecycleSingle, Expired, LifecycleQuery), false);
		}
		if (Phase == 4)
		{
			Expect(TEXT("lateRemove"), Api.Remove(OwnerId, LifecycleProperty, Expired, LifecycleFunction), false);
			Expect(TEXT("survived"), Api.Contains(OwnerId, LifecycleProperty, Survivor, LifecycleFunction));
			Expect(TEXT("last"), Api.Remove(OwnerId, LifecycleProperty, Survivor, LifecycleFunction));
			Expect(TEXT("clear"), Api.Remove(SingleId, LifecycleSingle, 0, ""));
			Expect(TEXT("repeatClear"), Api.Remove(SingleId, LifecycleSingle, 0, ""));
		}
		if (Phase == 5)
		{
			Expect(TEXT("rearm"), Api.Add(OwnerId, LifecycleProperty, A, LifecycleFunction));
			Expect(TEXT("rearmSingle"), Api.Add(SingleId, LifecycleSingle, B, LifecycleQuery));
			Owner->MarkAsGarbage();
			Single->MarkAsGarbage();
			Owner.Reset();
			Single.Reset();
			Expect(TEXT("deadOwnerAdd"), Api.Add(OwnerId, LifecycleProperty, A, LifecycleFunction), false);
			Expect(TEXT("deadOwnerRemove"), Api.Remove(OwnerId, LifecycleProperty, A, LifecycleFunction), false);
			Expect(TEXT("deadOwnerClear"), Api.Remove(SingleId, LifecycleSingle, 0, ""), false);
		}

		const bool bActive = Phase < 4;
		const bool bChanged = Phase >= (bServer ? 1 : 2);
		const bool bA = bActive && (!bChanged || !bServer);
		const bool bB = bActive && (!bChanged || bServer);
		const bool bSingleA = bActive && !bChanged;
		const bool bSingleB = bActive && bChanged;
		Expect(TEXT("hasA"), Api.Contains(OwnerId, LifecycleProperty, A, LifecycleFunction), bA);
		Expect(TEXT("hasB"), Api.Contains(OwnerId, LifecycleProperty, B, LifecycleFunction), bB);
		Expect(TEXT("hasSingleA"), Api.Contains(SingleId, LifecycleSingle, A, LifecycleQuery), bSingleA);
		Expect(TEXT("hasSingleB"), Api.Contains(SingleId, LifecycleSingle, B, LifecycleQuery), bSingleB);
		Expect(TEXT("broadcast"), Broadcast(OwnerId, LifecycleProperty, MultiProperty->SignatureFunction), bActive);
		Expect(TEXT("query"), Broadcast(SingleId, LifecycleSingle, SingleProperty->SignatureFunction), bActive);
		const int32 DeltaA = First->Count - BeforeA;
		const int32 DeltaB = Second->Count - BeforeB;
		const int32 DeltaSingleA = First->ReferenceCount - BeforeSingleA;
		const int32 DeltaSingleB = Second->ReferenceCount - BeforeSingleB;
		Receipt += FString::Printf(TEXT(" delta=%d,%d,%d,%d"), DeltaA, DeltaB, DeltaSingleA, DeltaSingleB);
		return bPassed && DeltaA == int32(bA) && DeltaB == int32(bB)
			&& DeltaSingleA == int32(bSingleA) && DeltaSingleB == int32(bSingleB)
			&& First->InOutCount == 0 && Second->InOutCount == 0;
	}
};

FRsScriptInheritanceDelegateEndpoint::FRsScriptInheritanceDelegateEndpoint() = default;
FRsScriptInheritanceDelegateEndpoint::~FRsScriptInheritanceDelegateEndpoint() = default;

bool FRsScriptInheritanceDelegateEndpoint::Advance(AActor* ReplicatedActor, int32 Phase, FString& OutReceipt)
{
	OutReceipt.Reset();
	FString RunId;
	FGuid Run;
	if (!IsInGameThread() || !IsValid(ReplicatedActor) || ReplicatedActor->IsActorBeingDestroyed()
		|| !ReplicatedActor->GetIsReplicated() || ReplicatedActor->IsTemplate()
		|| !FParse::Value(FCommandLine::Get(), TEXT("RurealNetworkFixture="), RunId)
		|| !FGuid::ParseExact(RunId, EGuidFormats::Digits, Run) || !Run.IsValid())
	{
		return false;
	}
	UWorld* World = ReplicatedActor->GetWorld();
	const FRurealRuntimeHost* Host = RsGetRuntimeHost();
	if (!IsValid(World) || World->bIsTearingDown || World->GetNetDriver() == nullptr
		|| Host == nullptr || !Host->HasScriptInstanceState(ReplicatedActor))
	{
		return false;
	}
	const bool bServer = World->GetNetMode() == NM_DedicatedServer;
	if ((!bServer && World->GetNetMode() != NM_Client) || bServer != ReplicatedActor->HasAuthority())
	{
		return false;
	}
	FString Detail;
	const TWeakObjectPtr<AActor> Receiver(ReplicatedActor);
	const uint64 ReceiverId = Rureal::Interop::MakeObjectId(ReplicatedActor);
	const FString ActorName = ReplicatedActor->GetName();
	const bool bPassed = AdvanceLocal(ReplicatedActor, bServer, Phase, Detail)
		&& Receiver.IsValid() && Host->HasScriptInstanceState(Receiver.Get())
		&& Receiver->GetWorld() == World && !Receiver->IsActorBeingDestroyed();
	OutReceipt = FString::Printf(TEXT("run=%s pid=%u role=%s actor=%s id=%llu phase=%d passed=%d%s"),
		*RunId, FPlatformProcess::GetCurrentProcessId(), bServer ? TEXT("Server") : TEXT("Client"),
		*ActorName, ReceiverId, Phase, bPassed ? 1 : 0, *Detail);
	return bPassed;
}

bool FRsScriptInheritanceDelegateEndpoint::AdvanceLocal(UObject* Scope, bool bServer, int32 Phase, FString& OutReceipt)
{
	OutReceipt.Reset();
	if (!IsInGameThread() || !IsValid(Scope) || Phase < 0 || Phase >= PhaseCount)
	{
		return false;
	}
	if (Phase == 0 && !State)
	{
		State = MakeUnique<FState>(Scope, bServer);
	}
	if (!State || State->Scope.Get() != Scope || State->bServer != bServer || State->NextPhase != Phase)
	{
		return false;
	}
	State->NextPhase = INDEX_NONE; // 失败或同步重入不可重放半完成阶段。
	if (!State->Run(Phase, OutReceipt))
	{
		return false;
	}
	State->NextPhase = Phase + 1;
	return true;
}

IMPLEMENT_SIMPLE_AUTOMATION_TEST(FRsNativeDelegateEndpointLifecycleTest,
	"Rureal.Interop.NativeDelegateEndpointLifecycle",
	EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

bool FRsNativeDelegateEndpointLifecycleTest::RunTest(const FString& Parameters)
{
	if (!TestTrue(TEXT("Game thread"), IsInGameThread()))
	{
		return false;
	}
	UWorld* ServerWorld = UWorld::CreateWorld(EWorldType::Game, false);
	UWorld* ClientWorld = UWorld::CreateWorld(EWorldType::Game, false);
	ON_SCOPE_EXIT
	{
		if (ServerWorld != nullptr) { ServerWorld->DestroyWorld(false); }
		if (ClientWorld != nullptr) { ClientWorld->DestroyWorld(false); }
	};
	if (!TestNotNull(TEXT("First world"), ServerWorld) || !TestNotNull(TEXT("Second world"), ClientWorld))
	{
		return false;
	}
	// 与联网入口共享完整阶段，但不伪造网络角色、复制实例或对端回执。
	FRsScriptInheritanceDelegateEndpoint Server;
	FRsScriptInheritanceDelegateEndpoint Client;
	FString Receipt;
	TestFalse(TEXT("No network evidence without a replicated actor"), Server.Advance(nullptr, 0, Receipt));
	TestFalse(TEXT("Cannot skip the initial bind"), Client.AdvanceLocal(ClientWorld, false, 1, Receipt));
	for (int32 Phase = 0; Phase < FRsScriptInheritanceDelegateEndpoint::PhaseCount; ++Phase)
	{
		const int32 PeerBefore = Phase == 0 ? 0 : Client.State->First->Count + Client.State->Second->Count;
		const bool bServerPassed = Server.AdvanceLocal(ServerWorld, true, Phase, Receipt);
		if (!TestTrue(FString::Printf(TEXT("First end phase %d:%s"), Phase, *Receipt), bServerPassed))
		{
			return false;
		}
		if (Phase != 0)
		{
			TestEqual(TEXT("No cross-end delivery"), Client.State->First->Count + Client.State->Second->Count, PeerBefore);
		}
		const bool bClientPassed = Client.AdvanceLocal(ClientWorld, false, Phase, Receipt);
		if (!TestTrue(FString::Printf(TEXT("Second end phase %d:%s"), Phase, *Receipt), bClientPassed))
		{
			return false;
		}
		if (Phase == 0)
		{
			TestFalse(TEXT("Different role cannot take over a sequence"), Client.AdvanceLocal(ClientWorld, true, 1, Receipt));
			TestFalse(TEXT("Different scope cannot take over a sequence"), Client.AdvanceLocal(ServerWorld, false, 1, Receipt));
			TestFalse(TEXT("An acknowledged phase cannot run twice"), Server.AdvanceLocal(ServerWorld, true, 0, Receipt));
		}
		if (Phase == 3)
		{
			CollectGarbage(GARBAGE_COLLECTION_KEEPFLAGS);
		}
	}
	TestFalse(TEXT("No successful phase beyond teardown"), Server.AdvanceLocal(ServerWorld, true,
		FRsScriptInheritanceDelegateEndpoint::PhaseCount, Receipt));
	return true;
}

#endif // WITH_DEV_AUTOMATION_TESTS

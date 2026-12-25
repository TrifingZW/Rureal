// Development-only. Each run selects exactly one scenario. Pair every server endpoint
// with its owning client by run, scenario, replicated probe number and step; never by
// process-local UObject id.
#include "Extensions/Replication/RsReplicationActor.h"

#if WITH_DEV_AUTOMATION_TESTS

#include "Components/ActorComponent.h"
#include "Components/SceneComponent.h"
#include "Containers/Ticker.h"
#include "Engine/Engine.h"
#include "Engine/NetConnection.h"
#include "Engine/NetDriver.h"
#include "Engine/World.h"
#include "EngineUtils.h"
#include "Extensions/Replication/RsReplicationTestObject.h"
#include "GameFramework/PlayerController.h"
#include "HAL/IConsoleManager.h"
#include "HAL/PlatformMisc.h"
#include "HAL/PlatformProcess.h"
#include "HAL/PlatformTime.h"
#include "Internal/RsRuntimeAccess.h"
#include "Misc/App.h"
#include "Misc/CommandLine.h"
#include "Misc/Guid.h"
#include "Misc/Parse.h"
#include "Net/Core/Connection/NetCloseResult.h"
#include "Runtime/RsObjectId.h"
#include "Runtime/RsRuntimeHost.h"
#include "Rureal.h"
#include "TimerManager.h"
#include "Types/RsClass.h"
#include "UObject/StructOnScope.h"
#include "UObject/UObjectIterator.h"
#include "UObject/UnrealType.h"

namespace Rureal::ReplicationFixture
{
	enum class EScenario : uint8
	{
		Delivery,
		Validation,
		Conditions,
		Loss,
		Disconnect,
		ComponentSubobjects,
		DeclaredRpc,
	};

	static const TCHAR* ScenarioName(EScenario Scenario)
	{
		switch (Scenario)
		{
		case EScenario::Delivery:
			return TEXT("Delivery");
		case EScenario::Validation:
			return TEXT("Validation");
		case EScenario::Conditions:
			return TEXT("Conditions");
		case EScenario::Loss:
			return TEXT("Loss");
		case EScenario::Disconnect:
			return TEXT("Disconnect");
		case EScenario::ComponentSubobjects:
			return TEXT("ComponentSubobjects");
		case EScenario::DeclaredRpc:
			return TEXT("DeclaredRpc");
		}
		return TEXT("Unknown");
	}

	static bool ParseScenario(const FString& Text, EScenario& Out)
	{
		for (const EScenario Candidate : {EScenario::Delivery, EScenario::Validation, EScenario::Conditions,
			EScenario::Loss, EScenario::Disconnect, EScenario::ComponentSubobjects, EScenario::DeclaredRpc})
		{
			if (Text.Equals(ScenarioName(Candidate), ESearchCase::IgnoreCase))
			{
				Out = Candidate;
				return true;
			}
		}
		return false;
	}

	static int32 LastStep(EScenario Scenario)
	{
		return Scenario == EScenario::Conditions ? 5 : 2;
	}

	/** Worlds with a live fixture run; entries are removed as soon as the run finishes. */
	static TSet<TWeakObjectPtr<UWorld>> ActiveRuns;

	/** 通过反射设置 protected 的注册子对象列表开关，避免把测试夹具耦合到原生访问级别。 */
	static bool EnableRegisteredSubObjectList(UObject& Object)
	{
		FBoolProperty* const Flag = FindFProperty<FBoolProperty>(Object.GetClass(),
			TEXT("bReplicateUsingRegisteredSubObjectList"));
		if (Flag == nullptr)
		{
			return false;
		}
		Flag->SetPropertyValue_InContainer(&Object, true);
		return true;
	}

	static FString ReadText(const AActor& Actor, FName Name)
	{
		const FStrProperty* Field = FindFProperty<FStrProperty>(Actor.GetClass(), Name);
		return Field != nullptr ? Field->GetPropertyValue_InContainer(&Actor) : FString();
	}

	static int32 Read(const AActor& Actor, FName Name)
	{
		const FIntProperty* Field = FindFProperty<FIntProperty>(Actor.GetClass(), Name);
		return Field != nullptr ? Field->GetPropertyValue_InContainer(&Actor) : INDEX_NONE;
	}

	static bool Write(AActor& Actor, FName Name, int32 Value)
	{
		FIntProperty* Field = FindFProperty<FIntProperty>(Actor.GetClass(), Name);
		if (Field == nullptr)
		{
			return false;
		}
		Field->SetPropertyValue_InContainer(&Actor, Value);
		return true;
	}

	// Only the ordinary static Rust driver enters through this frame. The driver must
	// resolve and encode the actual RPC via the generated typed wrapper and InvokeRpc.
	static bool Drive(AActor& Actor, FName Name, int32 Code, const FString* Detail = nullptr)
	{
		UFunction* Driver = Actor.FindFunction(Name);
		if (!IsValid(Driver) || !Driver->HasAllFunctionFlags(FUNC_Native | FUNC_Static)
			|| Driver->HasAnyFunctionFlags(FUNC_Net) || Driver->NumParms != (Detail ? 4 : 3))
		{
			return false;
		}
		const FObjectProperty* Target = FindFProperty<FObjectProperty>(Driver, TEXT("Target"));
		const FIntProperty* Input = FindFProperty<FIntProperty>(Driver, TEXT("Code"));
		const FBoolProperty* Result = CastField<FBoolProperty>(Driver->GetReturnProperty());
		if (Target == nullptr || Input == nullptr || Result == nullptr || !Actor.IsA(Target->PropertyClass))
		{
			return false;
		}
		FStructOnScope Frame(Driver);
		uint8* Params = Frame.GetStructMemory();
		Target->SetObjectPropertyValue_InContainer(Params, &Actor);
		Input->SetPropertyValue_InContainer(Params, Code);
		if (Detail != nullptr)
		{
			const FStrProperty* Text = FindFProperty<FStrProperty>(Driver, TEXT("Detail"));
			if (!Text)
			{
				return false;
			}
			Text->SetPropertyValue_InContainer(Params, *Detail);
		}
		Actor.ProcessEvent(Driver, Params);
		return Result->GetPropertyValue_InContainer(Params);
	}

	static bool SetRound(AActor& Actor, int32 Id, int32 Round, int32 OwnerToken = 0)
	{
		const int32 Mask = Round == 3 ? 0 : (Id == Round ? 1 : 2);
		const int32 Base = Id * 1000 + Round * 10;
		const int32 Owner = Id * 100 + (OwnerToken > 0 ? OwnerToken : Round);
		if (!Write(Actor, TEXT("ActiveBits"), Mask) || !Write(Actor, TEXT("ProbeId"), Id)
			|| !Write(Actor, TEXT("FirstValue"), Base + 1) || !Write(Actor, TEXT("SecondValue"), Base + 2)
			|| !Write(Actor, TEXT("OwnerValue"), Owner) || !Write(Actor, TEXT("RoundNumber"), Round))
		{
			return false;
		}
		Actor.ForceNetUpdate();
		return true;
	}

	static int32 FirstValue(int32 Id, int32 Round)
	{
		return Round >= Id ? Id * 1000 + Id * 10 + 1 : 0;
	}

	static int32 SecondValue(int32 Id, int32 Round)
	{
		return Round >= 3 - Id ? Id * 1000 + (3 - Id) * 10 + 2 : 0;
	}

	static int32 SeenOwnerValue(int32 Id, int32 Round, int32 ViewerId, int32 OwnerToken = 0)
	{
		const int32 Value = Id * 100 + (OwnerToken > 0 ? OwnerToken : Round);
		return ViewerId == 0 || ViewerId == Id ? Value : 0;
	}

	static bool ServerSnapshotMatches(const AActor& Actor, int32 Id, int32 Round, int32 OwnerToken = 0)
	{
		return Read(Actor, TEXT("RoundNumber")) == Round
			&& Read(Actor, TEXT("FirstValue")) == Id * 1000 + Round * 10 + 1
			&& Read(Actor, TEXT("SecondValue")) == Id * 1000 + Round * 10 + 2
			&& Read(Actor, TEXT("OwnerValue")) == Id * 100 + (OwnerToken > 0 ? OwnerToken : Round);
	}

	static bool SnapshotValuesMatch(const AActor& Actor, int32 Id, int32 Round, int32 ViewerId, int32 OwnerToken = 0)
	{
		return Read(Actor, TEXT("RoundNumber")) == Round
			&& Read(Actor, TEXT("FirstValue")) == FirstValue(Id, Round)
			&& Read(Actor, TEXT("SecondValue")) == SecondValue(Id, Round)
			&& Read(Actor, TEXT("OwnerValue")) == SeenOwnerValue(Id, Round, ViewerId, OwnerToken);
	}

	static bool SnapshotMatches(const AActor& Actor, int32 Id, int32 Round, int32 ViewerId, int32 OwnerToken = 0)
	{
		// First is visible only in round Id; Second only in the opposite round. Round
		// three changes both values with neither active, so the last received values and
		// notification counts must be retained.
		const int32 First = FirstValue(Id, Round);
		const int32 Second = SecondValue(Id, Round);
		return SnapshotValuesMatch(Actor, Id, Round, ViewerId, OwnerToken)
			&& Read(Actor, TEXT("FirstNotifies")) == (First != 0 ? 1 : 0)
			&& Read(Actor, TEXT("SecondNotifies")) == (Second != 0 ? 1 : 0);
	}

	static bool DeliveryMatches(const AActor& Actor, int32 Id, int32 Count, bool bOwner, int32 Code)
	{
		return Read(Actor, TEXT("ClientCount")) == (bOwner ? Count : 0)
			&& Read(Actor, TEXT("ClientPayload")) == (bOwner ? Code : 0)
			&& Read(Actor, TEXT("MulticastCount")) == Count
			&& Read(Actor, TEXT("MulticastPayload")) == Code;
	}

	static FString ExtractCheck(const FString& Detail)
	{
		const int32 Start = Detail.Find(TEXT("check="), ESearchCase::CaseSensitive);
		const int32 End = Detail.Find(TEXT(" delta="), ESearchCase::CaseSensitive, ESearchDir::FromEnd);
		if (Start == INDEX_NONE || End <= Start)
		{
			return FString();
		}
		return Detail.Mid(Start + 6, End - Start - 6);
	}

	static FString DeliveryCheck(int32 OwnerId, const TCHAR* Prefix, const TCHAR* Extra = TEXT(""))
	{
		return FString::Printf(TEXT("%s;c1=%d;c2=%d;m1=1;m2=1;p1=101;p2=201%s"),
			Prefix, OwnerId == 1 ? 1 : 0, OwnerId == 2 ? 1 : 0, Extra);
	}

	static FString ConditionsCheck(int32 Round, int32 ViewerId, int32 OwnerToken, const TCHAR* Prefix = TEXT("conditions"))
	{
		const int32 First1 = FirstValue(1, Round);
		const int32 Second1 = SecondValue(1, Round);
		const int32 First2 = FirstValue(2, Round);
		const int32 Second2 = SecondValue(2, Round);
		return FString::Printf(
			TEXT("%s;round=%d;f1=%d;s1=%d;n1=%d;f2=%d;s2=%d;n2=%d;o1=%d;o2=%d"),
			Prefix, Round, First1, Second1, First1 != 0 ? 1 : 0, First2, Second2, Second2 != 0 ? 1 : 0,
			SeenOwnerValue(1, Round, ViewerId, OwnerToken), SeenOwnerValue(2, Round, ViewerId, OwnerToken));
	}

	struct FRun
	{
		FString RunId;
		EScenario Scenario = EScenario::Delivery;
		bool bAutomated = false;
		bool bFinished = false;
		TWeakObjectPtr<URsClass> Class;
		TWeakObjectPtr<AActor> Actors[2];
		FTimerHandle Timer;
		double Deadline = FPlatformTime::Seconds() + 180.0;
		bool bServer = false;
		int32 OwnerId = 0;
		// Steps are scenario-local. Step one is the readiness receipt; every later step
		// verifies exactly one action prepared by the server.
		int32 Ticket = 1;
		int32 Checks = 0;
		bool bLossWindow = false;
		double LossEnd = 0.0;
		bool bInvalidReceiptSent = false;
		bool bRejectedConnectionCaptured = false;
		TWeakObjectPtr<UNetConnection> FailedConnection;
		TWeakObjectPtr<UNetConnection> ClosedConnection;
		FString DisconnectReason;
		double DisconnectNotBefore = 0.0;

		int32 Steps() const { return LastStep(Scenario); }

		FString ReceiptDetail(const AActor& Actor, int32 Step, const FString& Check) const
		{
			return FString::Printf(
				TEXT("run=%s pid=%u role=Client actor=%s id=%llu phase=%d passed=1 check=%s delta=0,0,0,0"),
				*RunId, FPlatformProcess::GetCurrentProcessId(), *Actor.GetName(),
				Rureal::Interop::MakeObjectId(&Actor), Step - 1, *Check);
		}

		bool SendReceipt(AActor& Actor, int32 Step, const FString& Check, FString& OutDetail)
		{
			OutDetail = ReceiptDetail(Actor, Step, Check);
			return Drive(Actor, TEXT("SendReceipt"), OwnerId * 100 + Step, &OutDetail);
		}

		void Finish(UWorld& World, const TCHAR* Failure, const FString& Extra = FString())
		{
			if (bFinished)
			{
				return;
			}
			bFinished = true;
			const TCHAR* Role = bServer ? TEXT("server") : TEXT("client");
			if (Failure == nullptr)
			{
				UE_LOG(LogRureal, Log,
					TEXT("RsReplicationFixture PASS role=%s scenario=%s checks=%d run=%s pid=%u%s"),
					Role, ScenarioName(Scenario), Checks, *RunId, FPlatformProcess::GetCurrentProcessId(),
					*Extra);
			}
			else
			{
				UE_LOG(LogRureal, Error,
					TEXT("RsReplicationFixture FAIL role=%s scenario=%s step=%d reason=%s"),
					Role, ScenarioName(Scenario), Ticket, Failure);
			}
			for (const TWeakObjectPtr<AActor>& Weak : Actors)
			{
				if (AActor* Actor = Weak.Get())
				{
					if (Failure != nullptr)
					{
						UE_LOG(LogRureal, Error,
							TEXT("scenario=%s probe=%d round=%d first=%d/%d second=%d/%d ownerValue=%d client=%d/%d multicast=%d/%d receipt=%d/%d"),
							ScenarioName(Scenario), Read(*Actor, TEXT("ProbeId")), Read(*Actor, TEXT("RoundNumber")),
							Read(*Actor, TEXT("FirstValue")), Read(*Actor, TEXT("FirstNotifies")),
							Read(*Actor, TEXT("SecondValue")), Read(*Actor, TEXT("SecondNotifies")),
							Read(*Actor, TEXT("OwnerValue")),
							Read(*Actor, TEXT("ClientCount")), Read(*Actor, TEXT("ClientPayload")),
							Read(*Actor, TEXT("MulticastCount")), Read(*Actor, TEXT("MulticastPayload")),
							Read(*Actor, TEXT("ReceiptCount")), Read(*Actor, TEXT("ReceiptPayload")));
					}
					if (bServer)
					{
						Actor->Destroy();
					}
				}
			}
			// Clearing an executing timer can synchronously release its last shared run.
			FTimerHandle Handle = Timer;
			World.GetTimerManager().ClearTimer(Handle);
			ActiveRuns.Empty();
			// Drop host weak handles while the object array is still alive; a later
			// module-unload destructor must not touch teardown state.
			Actors[0].Reset();
			Actors[1].Reset();
			FailedConnection.Reset();
			ClosedConnection.Reset();
			Class.Reset();
			if (bAutomated)
			{
				FPlatformMisc::RequestExitWithStatus(false, Failure == nullptr ? 0 : 1);
			}
		}

		bool EnsureActors(UWorld& World)
		{
			if (!Actors[0].IsExplicitlyNull())
			{
				return true;
			}
			TArray<APlayerController*, TInlineAllocator<2>> Owners;
			for (auto It = World.GetPlayerControllerIterator(); It; ++It)
			{
				APlayerController* PC = It->Get();
				if (IsValid(PC) && PC->GetNetConnection() != nullptr)
				{
					Owners.Add(PC);
				}
			}
			if (Owners.Num() < 2)
			{
				return false;
			}
			if (Owners.Num() != 2 || Owners[0]->GetNetConnection() == Owners[1]->GetNetConnection())
			{
				Finish(World, TEXT("expected two distinct remote connections"));
				return false;
			}
			for (int32 Index = 0; Index < 2; ++Index)
			{
				FActorSpawnParameters Spawn;
				Spawn.Owner = Owners[Index];
				Spawn.SpawnCollisionHandlingOverride = ESpawnActorCollisionHandlingMethod::AlwaysSpawn;
				AActor* Actor = World.SpawnActor<AActor>(Class.Get(), FTransform::Identity, Spawn);
				Actors[Index] = Actor;
				const FStrProperty* RunField = FindFProperty<FStrProperty>(Class.Get(), TEXT("FixtureRun"));
				if (!IsValid(Actor) || !RunField || !Actor->GetIsReplicated())
				{
					Finish(World, TEXT("spawn/initialize replicated probe"));
					return false;
				}
				RunField->SetPropertyValue_InContainer(Actor, RunId);
				Actor->bAlwaysRelevant = true;
				if (!SetRound(*Actor, Index + 1, 1))
				{
					Finish(World, TEXT("initialize replicated probe fields"));
					return false;
				}
				if (Scenario == EScenario::ComponentSubobjects && !AttachSubobject(World, *Actor, Index + 1, 1))
				{
					return false;
				}
			}
			return true;
		}

		bool AttachSubobject(UWorld& World, AActor& Actor, int32 Id, int32 Token)
		{
			USceneComponent* Component = NewObject<USceneComponent>(&Actor, TEXT("FixtureComponent"));
			if (!IsValid(Component))
			{
				Finish(World, TEXT("create component host"));
				return false;
			}
			if (!EnableRegisteredSubObjectList(Actor) || !EnableRegisteredSubObjectList(*Component))
			{
				Finish(World, TEXT("enable registered subobject lists"));
				return false;
			}
			Component->SetIsReplicated(true);
			Component->RegisterComponent();
			if (!Component->IsRegistered())
			{
				Finish(World, TEXT("register component host"));
				return false;
			}
			URsReplicationTestObject* Subobject = NewObject<URsReplicationTestObject>(Component, TEXT("FixtureSubobject"));
			if (!IsValid(Subobject))
			{
				Finish(World, TEXT("create replicated subobject"));
				return false;
			}
			Subobject->ProbeValue = Id * 100 + Token;
			Actor.AddActorComponentReplicatedSubObject(Component, Subobject);
			if (!Component->GetIsReplicated() || !Actor.IsActorComponentReplicatedSubObjectRegistered(Component, Subobject))
			{
				Finish(World, TEXT("component did not register its replicated subobject"));
				return false;
			}
			Actor.ForceNetUpdate();
			return true;
		}

		static URsReplicationTestObject* FindSubobject(AActor& Actor)
		{
			for (TObjectIterator<URsReplicationTestObject> It; It; ++It)
			{
				if (IsValid(*It) && It->GetTypedOuter<AActor>() == &Actor)
				{
					return *It;
				}
			}
			return nullptr;
		}

		FString ExpectedCheck(int32 ViewerId, int32 Step) const
		{
			switch (Scenario)
			{
			case EScenario::Delivery:
				if (Step == 1)
				{
					return FString::Printf(TEXT("delivery;ready;owner=%d;c1=0;c2=0;m1=0;m2=0"), ViewerId);
				}
				return DeliveryCheck(ViewerId, TEXT("delivery"));
			case EScenario::Loss:
				if (Step == 1)
				{
					return FString::Printf(TEXT("loss;ready;owner=%d;c1=0;c2=0;m1=0;m2=0"), ViewerId);
				}
				return DeliveryCheck(ViewerId, TEXT("loss"), TEXT(";pktloss=1"));
			case EScenario::DeclaredRpc:
				if (Step == 1)
				{
					return FString::Printf(
						TEXT("declared;ready;owner=%d;rpc=ReceiveOwner;reliable=1;input_only=1;c1=0;c2=0;m1=0;m2=0"),
						ViewerId);
				}
				return FString::Printf(
					TEXT("declared;rpc=ReceiveOwner;reliable=1;input_only=1;c1=%d;c2=%d;m1=1;m2=1;p1=101;p2=201"),
					ViewerId == 1 ? 1 : 0, ViewerId == 2 ? 1 : 0);
			case EScenario::Validation:
				return Step == 1
					? FString::Printf(TEXT("validation;ready;owner=%d;invalid=%s;valid=1"), ViewerId,
						ViewerId == 1 ? TEXT("sent") : TEXT("none"))
					: FString(TEXT("validation;survivor=1;c2=1;m2=1;p2=201"));
			case EScenario::Conditions:
			{
				const int32 Round = FMath::Min((Step + 1) / 2, 3);
				const int32 OwnerToken = Step == 4 ? 9 : 0;
				return ConditionsCheck(Round, ViewerId, OwnerToken,
					Step == 1 ? TEXT("conditions;ready") : TEXT("conditions"));
			}
			case EScenario::ComponentSubobjects:
			{
				const int32 Token = Step == 1 ? 1 : 2;
				return FString::Printf(TEXT("subobject;step=%d;owner=%d;sub1=%d;sub2=%d"),
					Step, ViewerId, 100 + Token, 200 + Token);
			}
			case EScenario::Disconnect:
				return Step == 1
					? FString::Printf(TEXT("disconnect;ready;owner=%d"), ViewerId)
					: FString(TEXT("disconnect;survivor=1;owner=1;c=0"));
			}
			return FString();
		}

		bool VerifyStep(UWorld& World, int32 Step, FString& OutCheck)
		{
			if (Scenario == EScenario::Disconnect && Step > 1)
			{
				if (!Actors[OwnerId - 1].IsValid())
				{
					Finish(World, TEXT("surviving endpoint disappeared"));
					return false;
				}
				OutCheck = ExpectedCheck(OwnerId, Step);
				return Read(*Actors[OwnerId - 1].Get(), TEXT("ClientCount")) == 0;
			}
			if (Scenario == EScenario::Validation && Step > 1)
			{
				// UE closes the connection that carried the rejected receipt, so only the
				// surviving owner still sees a fully replicated probe to verify.
				AActor* Survivor = Actors[1].Get();
				if (OwnerId != 2 || Survivor == nullptr || !Survivor->HasLocalNetOwner())
				{
					Finish(World, TEXT("lost the surviving validation probe"));
					return false;
				}
				OutCheck = ExpectedCheck(2, Step);
				return DeliveryMatches(*Survivor, 2, 1, true, 201);
			}
			AActor* First = Actors[0].Get();
			AActor* Second = Actors[1].Get();
			if (First == nullptr || Second == nullptr || First->HasLocalNetOwner() == Second->HasLocalNetOwner())
			{
				Finish(World, TEXT("lost actor or changed ownership"));
				return false;
			}
			const int32 Owned = First->HasLocalNetOwner() ? 1 : 2;
			if (OwnerId == 0)
			{
				OwnerId = Owned;
			}
			if (OwnerId != Owned)
			{
				Finish(World, TEXT("ownership changed"));
				return false;
			}
			AActor* ActorsById[2] = {First, Second};
			for (int32 Id = 1; Id <= 2; ++Id)
			{
				AActor* Actor = ActorsById[Id - 1];
				if (Actor == nullptr || Actor->HasLocalNetOwner() != (Id == OwnerId))
				{
					Finish(World, TEXT("lost actor or changed ownership"));
					return false;
				}
			}

			OutCheck = ExpectedCheck(OwnerId, Step);
			switch (Scenario)
			{
			case EScenario::Delivery:
			case EScenario::Loss:
			case EScenario::DeclaredRpc:
			{
				if (Step == 1)
				{
					return Read(*First, TEXT("ClientCount")) == 0 && Read(*First, TEXT("MulticastCount")) == 0
						&& Read(*Second, TEXT("ClientCount")) == 0 && Read(*Second, TEXT("MulticastCount")) == 0;
				}
				const bool bFirstOwner = OwnerId == 1;
				return DeliveryMatches(*First, 1, 1, bFirstOwner, 101)
					&& DeliveryMatches(*Second, 2, 1, !bFirstOwner, 201);
			}
			case EScenario::Validation:
				// Step two is handled above on the surviving owner only.
				return Step == 1;
			case EScenario::Conditions:
			{
				const int32 Round = FMath::Min((Step + 1) / 2, 3);
				const int32 OwnerToken = Step == 4 ? 9 : 0;
				return Read(*First, TEXT("ReceiptCount")) == 0 && Read(*Second, TEXT("ReceiptCount")) == 0
					&& SnapshotMatches(*First, 1, Round, OwnerId, OwnerToken)
					&& SnapshotMatches(*Second, 2, Round, OwnerId, OwnerToken);
			}
			case EScenario::ComponentSubobjects:
			{
				URsReplicationTestObject* FirstSub = FindSubobject(*First);
				URsReplicationTestObject* SecondSub = FindSubobject(*Second);
				const int32 Token = Step == 1 ? 1 : 2;
				return FirstSub != nullptr && SecondSub != nullptr
					&& FirstSub->ProbeValue == 100 + Token && SecondSub->ProbeValue == 200 + Token;
			}
			case EScenario::Disconnect:
			{
				if (Step == 1)
				{
					return true;
				}
				const int32 Code = Read(*First, TEXT("ClientCount")) + Read(*Second, TEXT("ClientCount"));
				return Code == 0;
			}
			}
			return false;
		}

		bool PrepareStep(UWorld& World, int32 Step)
		{
			for (int32 Index = 0; Index < 2; ++Index)
			{
				AActor* Actor = Actors[Index].Get();
				if (Actor == nullptr)
				{
					Finish(World, TEXT("lost actor before preparing the next step"));
					return false;
				}
			}
			switch (Scenario)
			{
			case EScenario::Delivery:
			case EScenario::DeclaredRpc:
			case EScenario::Loss:
				for (int32 Index = 0; Index < 2; ++Index)
				{
					AActor* Actor = Actors[Index].Get();
					if (!Drive(*Actor, TEXT("SendRound"), (Index + 1) * 100 + 1))
					{
						Finish(World, TEXT("typed RPC dispatch rejected"));
						return false;
					}
				}
				return true;
			case EScenario::Validation:
				// The rejected connection is already gone; only the survivor receives the
				// step-two owner-only Client RPC and multicast round.
				return Drive(*Actors[1].Get(), TEXT("SendRound"), 201);
			case EScenario::Conditions:
			{
				const int32 Round = FMath::Min((Step + 1) / 2, 3);
				for (int32 Index = 0; Index < 2; ++Index)
				{
					if (Step == 4)
					{
						if (!Write(*Actors[Index].Get(), TEXT("OwnerValue"), (Index + 1) * 100 + 9))
						{
							Finish(World, TEXT("owner-only update rejected"));
							return false;
						}
						Actors[Index]->ForceNetUpdate();
					}
					else if (!SetRound(*Actors[Index].Get(), Index + 1, Round))
					{
						Finish(World, TEXT("custom condition round rejected"));
						return false;
					}
				}
				return true;
			}
			case EScenario::ComponentSubobjects:
				for (int32 Index = 0; Index < 2; ++Index)
				{
					URsReplicationTestObject* Subobject = FindSubobject(*Actors[Index].Get());
					if (Subobject == nullptr)
					{
						Finish(World, TEXT("lost component subobject"));
						return false;
					}
					Subobject->ProbeValue = (Index + 1) * 100 + Step;
					Actors[Index]->ForceNetUpdate();
				}
				return true;
			case EScenario::Disconnect:
				return true;
			}
			return false;
		}

		FString ServerLocalCheck(int32 Id, int32 Step)
		{
			AActor* Actor = Actors[Id - 1].Get();
			if (Actor == nullptr)
			{
				return FString();
			}
			switch (Scenario)
			{
			case EScenario::Delivery:
				return Step == 1
					? FString(TEXT("delivery;ready;c1=0;c2=0;m1=0;m2=0"))
					: FString(TEXT("delivery;c1=0;c2=0;m1=1;m2=1;p1=101;p2=201"));
			case EScenario::DeclaredRpc:
				return Step == 1
					? FString(TEXT("declared;ready;rpc=ReceiveOwner;reliable=1;input_only=1;c1=0;c2=0;m1=0;m2=0"))
					: FString(TEXT("declared;rpc=ReceiveOwner;reliable=1;input_only=1;c1=0;c2=0;m1=1;m2=1;p1=101;p2=201"));
			case EScenario::Loss:
				return Step == 1
					? FString(TEXT("loss;ready;c1=0;c2=0;m1=0;m2=0"))
					: FString(TEXT("loss;reset=1;c1=0;c2=0;m1=1;m2=1;p1=101;p2=201"));
			case EScenario::Validation:
				return Step == 1
					? FString::Printf(TEXT("validation;probe=%d;receipts=1;payload=%d;invalid=0"), Id, Id * 100 + 1)
					: FString::Printf(
						TEXT("validation;probe=%d;receipts=2;payload=202;client=0;multicast=1;mcastPayload=201;invalid=0"), Id);
			case EScenario::Conditions:
				return FString::Printf(TEXT("conditions;probe=%d;round=%d;first=%d;second=%d;owner=%d"),
					Id, Read(*Actor, TEXT("RoundNumber")), Read(*Actor, TEXT("FirstValue")),
					Read(*Actor, TEXT("SecondValue")), Read(*Actor, TEXT("OwnerValue")));
			case EScenario::ComponentSubobjects:
			{
				const URsReplicationTestObject* Subobject = FindSubobject(*Actor);
				return FString::Printf(TEXT("subobject;probe=%d;value=%d"),
					Id, Subobject != nullptr ? Subobject->ProbeValue : 0);
			}
			case EScenario::Disconnect:
				return FString::Printf(TEXT("disconnect;probe=%d;receipts=%d"),
					Id, Read(*Actor, TEXT("ReceiptCount")));
			}
			return FString();
		}

		bool ValidateClientReceipt(UWorld& World, AActor& Actor, int32 Id, int32 Step, const FString& Expected)
		{
			const int32 Count = Read(Actor, TEXT("ReceiptCount"));
			if (Count > Step)
			{
				Finish(World, TEXT("more receipts arrived than the scenario permits"));
				return false;
			}
			if (Count != Step)
			{
				return false;
			}
			if (Read(Actor, TEXT("ReceiptPayload")) != Id * 100 + Step)
			{
				return false;
			}
			const FString Observed = ExtractCheck(ReadText(Actor, TEXT("ReceiptDetail")));
			if (!Observed.Equals(Expected, ESearchCase::CaseSensitive))
			{
				UE_LOG(LogRureal, Error, TEXT("RsReplicationFixture client check mismatch probe=%d step=%d expected=%s observed=%s"),
					Id, Step, *Expected, *Observed);
				Finish(World, TEXT("client receipt does not match the scenario expectation"));
				return false;
			}
			UE_LOG(LogRureal, Log, TEXT("RsReplicationFixture REMOTE probe=%d step=%d detail=%s"),
				Id, Step, *ReadText(Actor, TEXT("ReceiptDetail")));
			return true;
		}

		void ServerDeliveryLike(UWorld& World)
		{
			for (int32 Index = 0; Index < 2; ++Index)
			{
				AActor* Actor = Actors[Index].Get();
				// A client exits immediately after PASS; later steps validate receipts
				// already received, so a retired connection is not an ownership error.
				if (Actor == nullptr || (Ticket == 1 && Actor->GetNetConnection() == nullptr))
				{
					return Finish(World, TEXT("lost actor or owner"));
				}
				if (Read(*Actor, TEXT("ReceiptCount")) < Ticket)
				{
					return;
				}
			}
			for (int32 Index = 0; Index < 2; ++Index)
			{
				AActor* Actor = Actors[Index].Get();
				const bool bOwner = false;
				const int32 Code = Ticket > 1 ? (Index + 1) * 100 + 1 : 0;
				const FString Expected = ExpectedCheck(Index + 1, Ticket);
				if (!ValidateClientReceipt(World, *Actor, Index + 1, Ticket, Expected))
				{
					return;
				}
				if (!DeliveryMatches(*Actor, Index + 1, Ticket - 1, bOwner, Code))
				{
					return Finish(World, TEXT("server-local delivery count mismatch"));
				}
				++Checks;
				UE_LOG(LogRureal, Log, TEXT("RsReplicationFixture LOCAL role=server probe=%d step=%d check=%s"),
					Index + 1, Ticket, *ServerLocalCheck(Index + 1, Ticket));
			}
			if (Ticket == Steps())
			{
				return Finish(World, nullptr);
			}
			for (int32 Index = 0; Index < 2; ++Index)
			{
				AActor* Actor = Actors[Index].Get();
				if (!Write(*Actor, TEXT("ConfirmedTicket"), Ticket))
				{
					return Finish(World, TEXT("cannot publish step confirmation"));
				}
				Actor->ForceNetUpdate();
			}
			++Ticket;
			if (Scenario == EScenario::Loss && Ticket == 2)
			{
				StartLossWindow(World);
				if (bFinished)
				{
					return;
				}
			}
			if (!PrepareStep(World, Ticket))
			{
				return;
			}
		}

		void StartLossWindow(UWorld& World)
		{
#if DO_ENABLE_NET_TEST
			UNetDriver* Driver = World.GetNetDriver();
			if (Driver == nullptr)
			{
				return Finish(World, TEXT("loss scenario lost the net driver"));
			}
			FPacketSimulationSettings Settings;
			Settings.PktLoss = 100;
			Driver->SetPacketSimulationSettings(Settings);
			bLossWindow = true;
			LossEnd = FPlatformTime::Seconds() + 1.5;
			UE_LOG(LogRureal, Log, TEXT("RsReplicationFixture LOCAL role=server probe=0 step=2 check=loss;window=1;pktloss=100"));
#else
			Finish(World, TEXT("loss scenario requires DO_ENABLE_NET_TEST"));
#endif
		}

		void ServerValidation(UWorld& World)
		{
			if (Ticket == 1)
			{
				// Capture the rejected connection while it is still open; the invalid RPC
				// arrives only after the step-one confirmation is published.
				if (!bRejectedConnectionCaptured && Actors[0].IsValid())
				{
					if (UNetConnection* Connection = Actors[0]->GetNetConnection())
					{
						FailedConnection = Connection;
						bRejectedConnectionCaptured = true;
					}
				}
				for (int32 Index = 0; Index < 2; ++Index)
				{
					AActor* Actor = Actors[Index].Get();
					if (Actor == nullptr)
					{
						return Finish(World, TEXT("lost actor"));
					}
					const int32 Count = Read(*Actor, TEXT("ReceiptCount"));
					if (Count < 1)
					{
						return;
					}
					if (Count > 1)
					{
						return Finish(World, TEXT("invalid WithValidation input entered the receiver"));
					}
				}
				for (int32 Index = 0; Index < 2; ++Index)
				{
					AActor* Actor = Actors[Index].Get();
					if (!ValidateClientReceipt(World, *Actor, Index + 1, 1, ExpectedCheck(Index + 1, 1)))
					{
						return;
					}
					++Checks;
					UE_LOG(LogRureal, Log, TEXT("RsReplicationFixture LOCAL role=server probe=%d step=1 check=%s"),
						Index + 1, *ServerLocalCheck(Index + 1, 1));
				}
				for (int32 Index = 0; Index < 2; ++Index)
				{
					AActor* Actor = Actors[Index].Get();
					if (!Write(*Actor, TEXT("ConfirmedTicket"), 1))
					{
						return Finish(World, TEXT("cannot publish step confirmation"));
					}
					Actor->ForceNetUpdate();
				}
				++Ticket;
				if (!PrepareStep(World, Ticket))
				{
					return;
				}
				return;
			}

			// A rejected WithValidation RPC makes UE close its connection. Never wait
			// for another receipt on it: its single count and the closure are the evidence.
			AActor* Rejected = Actors[0].Get();
			if (Rejected != nullptr && Read(*Rejected, TEXT("ReceiptCount")) != 1)
			{
				return Finish(World, TEXT("invalid WithValidation input entered the receiver"));
			}
			if (!bRejectedConnectionCaptured)
			{
				return Finish(World, TEXT("lost the rejected connection reference"));
			}
			if (FailedConnection.IsValid() && FailedConnection->GetConnectionState() != USOCK_Closed)
			{
				return;
			}
			AActor* Survivor = Actors[1].Get();
			if (Survivor == nullptr)
			{
				return Finish(World, TEXT("lost the surviving endpoint"));
			}
			if (Read(*Survivor, TEXT("ReceiptCount")) < 2)
			{
				return;
			}
			if (!ValidateClientReceipt(World, *Survivor, 2, 2, ExpectedCheck(2, 2)))
			{
				return;
			}
			if (!DeliveryMatches(*Survivor, 2, 1, false, 201))
			{
				return Finish(World, TEXT("server-local delivery count mismatch"));
			}
			if (Rejected != nullptr && (Read(*Rejected, TEXT("ClientCount")) != 0
				|| Read(*Rejected, TEXT("MulticastCount")) != 0))
			{
				return Finish(World, TEXT("non-owner probe received delivery state"));
			}
			++Checks;
			UE_LOG(LogRureal, Log, TEXT("RsReplicationFixture LOCAL role=server probe=2 step=2 check=%s"),
				*ServerLocalCheck(2, 2));
			++Checks;
			UE_LOG(LogRureal, Log,
				TEXT("RsReplicationFixture LOCAL role=server probe=0 step=2 check=validation;rejected=1;invalid_receipts=1;survivor=1"));
			Finish(World, nullptr, TEXT(" rejected=1 invalid_receipts=1 survivor=1"));
		}

		void ServerConditions(UWorld& World)
		{
			for (int32 Index = 0; Index < 2; ++Index)
			{
				AActor* Actor = Actors[Index].Get();
				if (Actor == nullptr || (Ticket == 1 && Actor->GetNetConnection() == nullptr))
				{
					return Finish(World, TEXT("lost actor or owner"));
				}
				if (Read(*Actor, TEXT("ReceiptCount")) < Ticket)
				{
					return;
				}
			}
			for (int32 Index = 0; Index < 2; ++Index)
			{
				AActor* Actor = Actors[Index].Get();
				const int32 Round = FMath::Min((Ticket + 1) / 2, 3);
				const int32 OwnerToken = Ticket == 4 ? 9 : 0;
				const FString Expected = Ticket == 1
					? ConditionsCheck(Round, Index + 1, OwnerToken, TEXT("conditions;ready"))
					: ConditionsCheck(Round, Index + 1, OwnerToken);
				if (!ValidateClientReceipt(World, *Actor, Index + 1, Ticket, Expected))
				{
					return;
				}
				if (!ServerSnapshotMatches(*Actor, Index + 1, Round, OwnerToken))
				{
					return Finish(World, TEXT("server snapshot diverged from the expected condition state"));
				}
				++Checks;
				UE_LOG(LogRureal, Log, TEXT("RsReplicationFixture LOCAL role=server probe=%d step=%d check=%s"),
					Index + 1, Ticket, *ServerLocalCheck(Index + 1, Ticket));
			}
			if (Ticket == Steps())
			{
				return Finish(World, nullptr);
			}
			for (int32 Index = 0; Index < 2; ++Index)
			{
				AActor* Actor = Actors[Index].Get();
				if (!Write(*Actor, TEXT("ConfirmedTicket"), Ticket))
				{
					return Finish(World, TEXT("cannot publish step confirmation"));
				}
				Actor->ForceNetUpdate();
			}
			++Ticket;
			if (!PrepareStep(World, Ticket))
			{
				return;
			}
		}

		void ServerSubobjects(UWorld& World)
		{
			for (int32 Index = 0; Index < 2; ++Index)
			{
				AActor* Actor = Actors[Index].Get();
				if (Actor == nullptr || (Ticket == 1 && Actor->GetNetConnection() == nullptr))
				{
					return Finish(World, TEXT("lost actor or owner"));
				}
				if (Read(*Actor, TEXT("ReceiptCount")) < Ticket)
				{
					return;
				}
			}
			for (int32 Index = 0; Index < 2; ++Index)
			{
				AActor* Actor = Actors[Index].Get();
				URsReplicationTestObject* Subobject = FindSubobject(*Actor);
				const int32 Token = Ticket == 1 ? 1 : 2;
				const FString Expected = FString::Printf(TEXT("subobject;step=%d;owner=%d;sub1=%d;sub2=%d"),
					Ticket, Index + 1, 100 + Token, 200 + Token);
				if (Subobject == nullptr || Subobject->ProbeValue != (Index + 1) * 100 + Token
					|| !ValidateClientReceipt(World, *Actor, Index + 1, Ticket, Expected))
				{
					return;
				}
				++Checks;
				UE_LOG(LogRureal, Log, TEXT("RsReplicationFixture LOCAL role=server probe=%d step=%d check=%s"),
					Index + 1, Ticket, *ServerLocalCheck(Index + 1, Ticket));
			}
			if (Ticket == Steps())
			{
				return Finish(World, nullptr);
			}
			for (int32 Index = 0; Index < 2; ++Index)
			{
				AActor* Actor = Actors[Index].Get();
				if (!Write(*Actor, TEXT("ConfirmedTicket"), Ticket))
				{
					return Finish(World, TEXT("cannot publish step confirmation"));
				}
				Actor->ForceNetUpdate();
			}
			++Ticket;
			if (!PrepareStep(World, Ticket))
			{
				return;
			}
		}

		void ServerDisconnect(UWorld& World)
		{
			if (Ticket == 1)
			{
				for (int32 Index = 0; Index < 2; ++Index)
				{
					AActor* Actor = Actors[Index].Get();
					if (Actor == nullptr || Actor->GetNetConnection() == nullptr)
					{
						return Finish(World, TEXT("lost actor or owner"));
					}
					if (Read(*Actor, TEXT("ReceiptCount")) < 1)
					{
						return;
					}
				}
				for (int32 Index = 0; Index < 2; ++Index)
				{
					AActor* Actor = Actors[Index].Get();
					const FString Expected = FString::Printf(TEXT("disconnect;ready;owner=%d"), Index + 1);
					if (!ValidateClientReceipt(World, *Actor, Index + 1, 1, Expected))
					{
						return;
					}
					++Checks;
					UE_LOG(LogRureal, Log, TEXT("RsReplicationFixture LOCAL role=server probe=%d step=1 check=%s"),
						Index + 1, *ServerLocalCheck(Index + 1, 1));
				}
				AActor* Survivor = Actors[0].Get();
				if (Survivor == nullptr || !Write(*Survivor, TEXT("ConfirmedTicket"), 1))
				{
					return Finish(World, TEXT("cannot confirm the surviving endpoint"));
				}
				Survivor->ForceNetUpdate();
				UNetConnection* Connection = Actors[1]->GetNetConnection();
				if (Connection == nullptr)
				{
					return Finish(World, TEXT("second endpoint has no connection to close"));
				}
				DisconnectReason = FString::Printf(TEXT("RUREAL_DISCONNECT_%s"), *RunId);
				ClosedConnection = Connection;
				Connection->Close(UE::Net::FNetCloseResult(ENetCloseResult::Extended, DisconnectReason));
				DisconnectNotBefore = FPlatformTime::Seconds() + 0.75;
				++Checks;
				UE_LOG(LogRureal, Log,
					TEXT("RsReplicationFixture LOCAL role=server probe=2 step=2 check=disconnect;closed=1;remaining=1;reason=%s"),
					*DisconnectReason);
				Ticket = 2;
				return;
			}

			if (ClosedConnection.IsValid() && ClosedConnection->GetConnectionState() != USOCK_Closed)
			{
				return;
			}
			if (FPlatformTime::Seconds() < DisconnectNotBefore)
			{
				return;
			}
			// The surviving client exits after its own checks, so a live PlayerController
			// count is not stable here. Its final paired receipt is the evidence.
			AActor* Survivor = Actors[0].Get();
			if (Survivor == nullptr || Read(*Survivor, TEXT("ReceiptCount")) < 2)
			{
				return;
			}
			const FString Expected = ExpectedCheck(1, 2);
			if (!ValidateClientReceipt(World, *Survivor, 1, 2, Expected))
			{
				return;
			}
			++Checks;
			UE_LOG(LogRureal, Log,
				TEXT("RsReplicationFixture LOCAL role=server probe=1 step=2 check=disconnect;survivor=1;remaining=1"));
			Finish(World, nullptr, FString::Printf(TEXT(" closed=1 remaining=1 reason=%s"), *DisconnectReason));
		}

		void Server(UWorld& World)
		{
			if (bFinished)
			{
				return;
			}
			if (!EnsureActors(World))
			{
				return;
			}
			if (bLossWindow)
			{
				if (FPlatformTime::Seconds() < LossEnd)
				{
					return;
				}
#if DO_ENABLE_NET_TEST
				if (UNetDriver* Driver = World.GetNetDriver())
				{
					Driver->SetPacketSimulationSettings(FPacketSimulationSettings{});
				}
#endif
				bLossWindow = false;
				UE_LOG(LogRureal, Log, TEXT("RsReplicationFixture LOCAL role=server probe=0 step=3 check=loss;reset=1;pktloss=0"));
			}
			switch (Scenario)
			{
			case EScenario::Delivery:
				return ServerDeliveryLike(World);
			case EScenario::DeclaredRpc:
				return ServerDeliveryLike(World);
			case EScenario::Loss:
				return ServerDeliveryLike(World);
			case EScenario::Validation:
				return ServerValidation(World);
			case EScenario::Conditions:
				return ServerConditions(World);
			case EScenario::ComponentSubobjects:
				return ServerSubobjects(World);
			case EScenario::Disconnect:
				return ServerDisconnect(World);
			}
		}

		void Client(UWorld& World)
		{
			if (bFinished)
			{
				return;
			}
			if (OwnerId == 0)
			{
				for (TActorIterator<ARsReplicationActor> It(&World); It; ++It)
				{
					// Ignore a previous run whose final destruction has not arrived yet.
					if (It->GetClass() == Class.Get() && Read(**It, TEXT("RoundNumber")) >= 1
						&& ReadText(**It, TEXT("FixtureRun")).Equals(RunId, ESearchCase::CaseSensitive))
					{
						const int32 Id = Read(**It, TEXT("ProbeId"));
						if (Id == 1 || Id == 2)
						{
							if (Actors[Id - 1].IsValid() && Actors[Id - 1].Get() != *It)
							{
								return Finish(World, TEXT("duplicate probe identity"));
							}
							Actors[Id - 1] = *It;
						}
					}
				}
				if (!Actors[0].IsValid() || !Actors[1].IsValid()
					|| Actors[0]->HasLocalNetOwner() == Actors[1]->HasLocalNetOwner())
				{
					return;
				}
				OwnerId = Actors[0]->HasLocalNetOwner() ? 1 : 2;
			}

			if (Scenario == EScenario::Disconnect && Ticket > 1)
			{
				UNetDriver* Driver = World.GetNetDriver();
				const bool bLost = Driver == nullptr || Driver->ServerConnection == nullptr
					|| Driver->ServerConnection->GetConnectionState() == USOCK_Closed;
				if (bLost)
				{
					++Checks;
					Finish(World, nullptr, FString::Printf(TEXT(" disconnected=1 reason=RUREAL_DISCONNECT_%s"), *RunId));
					return;
				}
			}

			if (Scenario == EScenario::Validation && OwnerId == 1 && Ticket > 1)
			{
				// Send exactly one receipt that the validator rejects, then stay silent on
				// this connection: UE closes it and the clean owner keeps its own.
				if (!bInvalidReceiptSent)
				{
					AActor* Actor = Actors[0].Get();
					if (Actor == nullptr)
					{
						return Finish(World, TEXT("lost the rejected validation probe"));
					}
					if (Read(*Actor, TEXT("ConfirmedTicket")) != 1)
					{
						return;
					}
					const FString Invalid = ReceiptDetail(*Actor, Ticket, TEXT("validation;ready;invalid=1"));
					if (!Drive(*Actor, TEXT("SendReceipt"), OwnerId * 100 + 99, &Invalid))
					{
						return Finish(World, TEXT("host rejected the invalid probe dispatch"));
					}
					bInvalidReceiptSent = true;
				}
				// The probe disappears with the closing connection; either signal proves UE
				// retired this connection after the rejected receipt.
				UNetDriver* Driver = World.GetNetDriver();
				const bool bLost = Actors[0].Get() == nullptr || Driver == nullptr || Driver->ServerConnection == nullptr
					|| Driver->ServerConnection->GetConnectionState() == USOCK_Closed;
				if (!bLost)
				{
					return;
				}
				++Checks;
				UE_LOG(LogRureal, Log,
					TEXT("RsReplicationFixture LOCAL role=client probe=%d step=%d check=validation;disconnected=1;reason=validation"),
					OwnerId, Ticket);
				Finish(World, nullptr, TEXT(" disconnected=1 reason=validation"));
				return;
			}

			for (int32 Id = 1; Id <= 2; ++Id)
			{
				if (Scenario == EScenario::Validation && Id != OwnerId)
				{
					// Once UE closes the rejected connection its probe may be torn down and
					// its owner-only confirmation stops being a stable gate. Step one already
					// verifies both probes and their ownership before anything is rejected.
					continue;
				}
				AActor* Actor = Actors[Id - 1].Get();
				if (Actor == nullptr || Actor->HasLocalNetOwner() != (Id == OwnerId))
				{
					return Finish(World, TEXT("lost actor or changed ownership"));
				}
				if (Read(*Actor, TEXT("ConfirmedTicket")) != (Id == OwnerId ? Ticket - 1 : 0))
				{
					return;
				}
			}

			FString Check;
			if (!VerifyStep(World, Ticket, Check))
			{
				return;
			}
			++Checks;
			UE_LOG(LogRureal, Log, TEXT("RsReplicationFixture LOCAL role=client probe=%d step=%d check=%s"),
				OwnerId, Ticket, *Check);
			FString Detail;
			if (!SendReceipt(*Actors[OwnerId - 1].Get(), Ticket, Check, Detail))
			{
				return Finish(World, TEXT("typed Server RPC rejected"));
			}
			UE_LOG(LogRureal, Log, TEXT("RsReplicationFixture RECEIPT role=client probe=%d step=%d detail=%s"),
				OwnerId, Ticket, *Detail);
			if (++Ticket > Steps())
			{
				Finish(World, nullptr);
			}
		}
	};

	static bool MatchesRpc(const URsClass& Class, FName Name, EFunctionFlags Expected)
	{
		const UFunction* Function = Class.FindFunctionByName(Name, EIncludeSuperFlag::ExcludeSuper);
		constexpr EFunctionFlags Mask = FUNC_NetServer | FUNC_NetClient | FUNC_NetMulticast | FUNC_NetValidate;
		if (!IsValid(Function) || !Function->HasAllFunctionFlags(FUNC_Native | FUNC_Net | FUNC_NetReliable)
			|| Function->HasAnyFunctionFlags(FUNC_Static) || (Function->FunctionFlags & Mask) != Expected)
		{
			return false;
		}
		for (const FProperty* Field : TFieldRange<FProperty>(Function, EFieldIteratorFlags::ExcludeSuper))
		{
			if (Field->HasAnyPropertyFlags(CPF_ReturnParm | CPF_OutParm | CPF_ReferenceParm))
			{
				return false;
			}
		}
		return true;
	}

	static void StartConnected(UWorld* World, const FString& RunId, EScenario Scenario, bool bAutomated)
	{
		FRurealRuntimeHost* Host = RsGetRuntimeHost();
		URsClass* Class = Host != nullptr ? Host->FindScriptClass(TEXT("ARsReplicationFixture")) : nullptr;
		if (!IsValid(World) || !World->IsGameWorld() || !World->HasBegunPlay() || World->bIsTearingDown
			|| World->GetNetDriver() == nullptr
			|| (World->GetNetMode() != NM_DedicatedServer && World->GetNetMode() != NM_Client)
			|| !IsValid(Class) || !Class->IsChildOf(ARsReplicationActor::StaticClass()))
		{
			UE_LOG(LogRureal, Error, TEXT("RsReplicationFixture FAIL scenario=%s reason=need connected game world and staged replication_network.rs"),
				ScenarioName(Scenario));
			if (bAutomated)
			{
				FPlatformMisc::RequestExitWithStatus(false, 1);
			}
			return;
		}
		if (!MatchesRpc(*Class, TEXT("ReceiveOwner"), FUNC_NetClient)
			|| !MatchesRpc(*Class, TEXT("Everyone"), FUNC_NetMulticast)
			|| !MatchesRpc(*Class, TEXT("Receipt"), FUNC_NetServer | FUNC_NetValidate))
		{
			UE_LOG(LogRureal, Error, TEXT("RsReplicationFixture FAIL scenario=%s reason=unexpected RPC direction, reliability, validation or outputs"),
				ScenarioName(Scenario));
			if (bAutomated)
			{
				FPlatformMisc::RequestExitWithStatus(false, 1);
			}
			return;
		}
		if (Scenario == EScenario::ComponentSubobjects)
		{
			const UClass* SubobjectClass = URsReplicationTestObject::StaticClass();
			if (SubobjectClass == nullptr || SubobjectClass->HasAnyClassFlags(CLASS_Abstract))
			{
				UE_LOG(LogRureal, Error, TEXT("RsReplicationFixture FAIL scenario=ComponentSubobjects reason=missing concrete replicated subobject class"));
				if (bAutomated)
				{
					FPlatformMisc::RequestExitWithStatus(false, 1);
				}
				return;
			}
		}
		for (auto It = ActiveRuns.CreateIterator(); It; ++It)
		{
			if (!It->IsValid())
			{
				It.RemoveCurrent();
			}
		}
		const TWeakObjectPtr<UWorld> WeakWorld(World);
		if (ActiveRuns.Contains(WeakWorld))
		{
			return;
		}
		TSharedRef<FRun> Run = MakeShared<FRun>();
		Run->RunId = RunId;
		Run->Scenario = Scenario;
		Run->bAutomated = bAutomated;
		Run->Class = Class;
		Run->bServer = World->GetNetMode() == NM_DedicatedServer;
		ActiveRuns.Add(WeakWorld);
		if (!Run->bServer && bAutomated && GEngine != nullptr
			&& (Scenario == EScenario::Disconnect || Scenario == EScenario::Validation))
		{
			const TSharedRef<FRun> State = Run;
			GEngine->NetworkFailureEvent.AddLambda([State](UWorld*, UNetDriver*, ENetworkFailure::Type, const FString&)
			{
				if (State->Scenario == EScenario::Validation && (State->OwnerId != 1 || !State->bInvalidReceiptSent))
				{
					return;
				}
				if (State->bFinished || State->Ticket <= 1)
				{
					return;
				}
				State->bFinished = true;
				++State->Checks;
				if (State->Scenario == EScenario::Validation)
				{
					UE_LOG(LogRureal, Log,
						TEXT("RsReplicationFixture LOCAL role=client probe=%d step=%d check=validation;disconnected=1;reason=validation"),
						State->OwnerId, State->Ticket);
					UE_LOG(LogRureal, Log,
						TEXT("RsReplicationFixture PASS role=client scenario=Validation checks=%d run=%s pid=%u disconnected=1 reason=validation"),
						State->Checks, *State->RunId, FPlatformProcess::GetCurrentProcessId());
				}
				else
				{
					UE_LOG(LogRureal, Log,
						TEXT("RsReplicationFixture PASS role=client scenario=Disconnect checks=%d run=%s pid=%u disconnected=1 reason=RUREAL_DISCONNECT_%s"),
						State->Checks, *State->RunId, FPlatformProcess::GetCurrentProcessId(), *State->RunId);
				}
				FPlatformMisc::RequestExit(false);
			});
		}
		World->GetTimerManager().SetTimer(Run->Timer, FTimerDelegate::CreateWeakLambda(World, [WeakWorld, State = Run]()
		{
			// Keep the run alive if Finish clears the timer during the callback.
			const TSharedRef<FRun> Active = State;
			if (UWorld* Current = WeakWorld.Get())
			{
				const bool bExpectedDisconnect = !Active->bServer && Active->Ticket > 1
					&& (Active->Scenario == EScenario::Disconnect
						|| (Active->Scenario == EScenario::Validation && Active->OwnerId == 1));
				if (((!bExpectedDisconnect && Current->bIsTearingDown) || (!Current->GetNetDriver() && !bExpectedDisconnect)
					|| !Active->Class.IsValid()
					|| FPlatformTime::Seconds() >= Active->Deadline))
				{
					Active->Finish(*Current, TEXT("timeout waiting for exact values/counts or class retired"));
				}
				else if (Active->bServer)
				{
					Active->Server(*Current);
				}
				else
				{
					Active->Client(*Current);
				}
			}
		}), 0.05f, true);
		UE_LOG(LogRureal, Log, TEXT("RsReplicationFixture READY role=%s scenario=%s run=%s pid=%u"),
			Run->bServer ? TEXT("server") : TEXT("client"), ScenarioName(Scenario), *RunId,
			FPlatformProcess::GetCurrentProcessId());
	}

	// ExecCmds may run while a client still has its standalone entry world. Wait
	// across travel without keeping that world alive or picking a PIE context.
	static void Start(UWorld* World)
	{
		FString RunId;
		FGuid Parsed;
		FString ScenarioText;
		EScenario Scenario = EScenario::Delivery;
		const TCHAR* Args = FCommandLine::Get();
		if (!IsInGameThread() || !FParse::Value(Args, TEXT("RurealNetworkFixture="), RunId)
			|| !FGuid::ParseExact(RunId, EGuidFormats::Digits, Parsed) || !Parsed.IsValid())
		{
			UE_LOG(LogRureal, Error, TEXT("RsReplicationFixture FAIL reason=expected -RurealNetworkFixture=<32 hex digits>"));
			if (FParse::Param(Args, TEXT("RurealReplicationAuto")))
			{
				FPlatformMisc::RequestExitWithStatus(false, 1);
			}
			return;
		}
		if (!FParse::Value(Args, TEXT("RurealNetworkScenario="), ScenarioText)
			|| !ParseScenario(ScenarioText, Scenario))
		{
			UE_LOG(LogRureal, Error, TEXT("RsReplicationFixture FAIL reason=unknown network scenario '%s'"), *ScenarioText);
			if (FParse::Param(Args, TEXT("RurealReplicationAuto")))
			{
				FPlatformMisc::RequestExitWithStatus(false, 1);
			}
			return;
		}
		if (!FParse::Param(Args, TEXT("RurealReplicationAuto")))
		{
			return StartConnected(World, RunId, Scenario, false);
		}
		const bool bServer = FParse::Param(Args, TEXT("server"));
		if (GIsEditor || bServer == FParse::Param(Args, TEXT("game"))
			|| FCString::Strcmp(FApp::GetProjectName(), TEXT("RurealReplicationFixture")) != 0)
		{
			UE_LOG(LogRureal, Error, TEXT("RsReplicationFixture FAIL reason=automated mode requires an isolated game or server"));
			FPlatformMisc::RequestExitWithStatus(false, 1);
			return;
		}
		static bool bStarted = false;
		if (bStarted)
		{
			return;
		}
		bStarted = true;
		const double Deadline = FPlatformTime::Seconds() + 120.0;
		FTSTicker::GetCoreTicker().AddTicker(FTickerDelegate::CreateLambda([RunId, Scenario, bServer, Deadline](float)
		{
			if (FPlatformTime::Seconds() >= Deadline)
			{
				UE_LOG(LogRureal, Error, TEXT("RsReplicationFixture FAIL run=%s scenario=%s reason=network world timeout"),
					*RunId, ScenarioName(Scenario));
				FPlatformMisc::RequestExitWithStatus(false, 1);
				return false;
			}
			if (GEngine != nullptr)
			{
				for (const FWorldContext& Context : GEngine->GetWorldContexts())
				{
					UWorld* Candidate = Context.World();
					if (Context.WorldType == EWorldType::Game && IsValid(Candidate) && !Candidate->bIsTearingDown
						&& Candidate->HasBegunPlay() && Candidate->GetNetDriver() != nullptr
						&& Candidate->GetNetMode() == (bServer ? NM_DedicatedServer : NM_Client))
					{
						StartConnected(Candidate, RunId, Scenario, true);
						return false;
					}
				}
			}
			return true;
		}), 0.1f);
	}

	static FAutoConsoleCommandWithWorld Command(TEXT("rureal.ReplicationFixture"),
		TEXT("Run one staged replication scenario with -RurealNetworkFixture=<GUID digits> -RurealNetworkScenario=<name>."),
		FConsoleCommandWithWorldDelegate::CreateStatic(&Start));
}

#endif // WITH_DEV_AUTOMATION_TESTS

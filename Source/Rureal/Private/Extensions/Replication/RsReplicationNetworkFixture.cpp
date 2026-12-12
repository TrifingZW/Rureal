// Development-only. Pair each server endpoint with its owning client by run,
// replicated probe number and ticket, never by process-local UObject id.
#include "Extensions/Replication/RsReplicationActor.h"

#if WITH_DEV_AUTOMATION_TESTS

#include "Containers/Ticker.h"
#include "Engine/Engine.h"
#include "Engine/World.h"
#include "EngineUtils.h"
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
#include "Misc/Paths.h"
#include "Runtime/RsRuntimeHost.h"
#include "Runtime/RsScriptInheritanceDelegateEndpoint.h"
#include "Rureal.h"
#include "TimerManager.h"
#include "Types/RsClass.h"
#include "UObject/StructOnScope.h"
#include "UObject/UnrealType.h"

namespace Rureal::ReplicationFixture
{
	constexpr int32 Tickets = FRsScriptInheritanceDelegateEndpoint::PhaseCount;
	static_assert(Tickets == 3 * 2, "One snapshot and one delivery ticket per round");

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

	static bool SetRound(AActor& Actor, int32 Id, int32 Round)
	{
		const int32 Mask = Round == 3 ? 0 : (Id == Round ? 1 : 2);
		const int32 Base = Id * 1000 + Round * 10;
		if (!Write(Actor, TEXT("ActiveBits"), Mask) || !Write(Actor, TEXT("ProbeId"), Id)
			|| !Write(Actor, TEXT("FirstValue"), Base + 1) || !Write(Actor, TEXT("SecondValue"), Base + 2)
			|| !Write(Actor, TEXT("OwnerValue"), Id * 100 + Round) || !Write(Actor, TEXT("RoundNumber"), Round))
		{
			return false;
		}
		Actor.ForceNetUpdate();
		return true;
	}

	static bool SnapshotMatches(const AActor& Actor, int32 Id, int32 Round, bool bOwner)
	{
		// First is visible only in round Id; Second only in the opposite round.
		// Round three changes both values with neither active. Previously received
		// values must be retained and no further RepNotify may run.
		const int32 First = Round >= Id ? Id * 1000 + Id * 10 + 1 : 0;
		const int32 Second = Round >= 3 - Id ? Id * 1000 + (3 - Id) * 10 + 2 : 0;
		return Read(Actor, TEXT("RoundNumber")) == Round
			&& Read(Actor, TEXT("FirstValue")) == First && Read(Actor, TEXT("SecondValue")) == Second
			&& Read(Actor, TEXT("FirstNotifies")) == (First != 0 ? 1 : 0)
			&& Read(Actor, TEXT("SecondNotifies")) == (Second != 0 ? 1 : 0)
			&& Read(Actor, TEXT("OwnerValue")) == (bOwner ? Id * 100 + Round : 0)
			&& Read(Actor, TEXT("ActiveBits")) == 0 && Read(Actor, TEXT("ReceiptCount")) == 0;
	}

	static bool DeliveryMatches(const AActor& Actor, int32 Id, int32 Count, bool bOwner)
	{
		const int32 Code = Count > 0 ? Id * 100 + Count : 0;
		return Read(Actor, TEXT("ClientCount")) == (bOwner ? Count : 0)
			&& Read(Actor, TEXT("ClientPayload")) == (bOwner ? Code : 0)
			&& Read(Actor, TEXT("MulticastCount")) == Count
			&& Read(Actor, TEXT("MulticastPayload")) == Code;
	}

	struct FRun
	{
		FString RunId;
		FRsScriptInheritanceDelegateEndpoint Endpoints[2];
		bool bAutomated = false;
		bool bFinished = false;
		TWeakObjectPtr<URsClass> Class;
		TWeakObjectPtr<AActor> Actors[2];
		FTimerHandle Timer;
		double Deadline = FPlatformTime::Seconds() + 180.0;
		bool bServer = false;
		int32 OwnerId = 0;
		// Odd: both clients observed both property snapshots. Even: both observed
		// all expected RPCs. Never advance on a delay or on server-local delivery.
		int32 Ticket = 1;

		bool Advance(AActor& Actor, int32 Probe, FString& Receipt)
		{
			if (Read(Actor, TEXT("ProbeId")) != Probe || ReadText(Actor, TEXT("FixtureRun")) != RunId
				|| !Endpoints[Probe - 1].Advance(&Actor, Ticket - 1, Receipt))
			{
				UE_LOG(LogRureal, Error, TEXT("RsReplicationFixture endpoint rejected probe=%d ticket=%d %s"),
					Probe, Ticket, *Receipt);
				return false;
			}
			UE_LOG(LogRureal, Log, TEXT("RsReplicationFixture LOCAL probe=%d ticket=%d %s"), Probe, Ticket, *Receipt);
			return true;
		}

		void Finish(UWorld& World, const TCHAR* Failure)
		{
			if (bFinished)
			{
				return;
			}
			bFinished = true;
			const TCHAR* Role = bServer ? TEXT("server") : TEXT("client");
			if (Failure == nullptr)
			{
				UE_LOG(LogRureal, Log, TEXT("RsReplicationFixture PASS role=%s owner=%d rounds=3 receipts=6 run=%s pid=%u"),
					Role, OwnerId, *RunId, FPlatformProcess::GetCurrentProcessId());
			}
			else
			{
				UE_LOG(LogRureal, Error, TEXT("RsReplicationFixture FAIL role=%s owner=%d ticket=%d reason=%s"),
					Role, OwnerId, Ticket, Failure);
			}
			for (const TWeakObjectPtr<AActor>& Weak : Actors)
			{
				if (AActor* Actor = Weak.Get())
				{
					if (Failure != nullptr)
					{
						UE_LOG(LogRureal, Error, TEXT("probe=%d round=%d first=%d/%d second=%d/%d ownerValue=%d client=%d/%d multicast=%d/%d receipt=%d/%d"),
							Read(*Actor, TEXT("ProbeId")), Read(*Actor, TEXT("RoundNumber")),
							Read(*Actor, TEXT("FirstValue")), Read(*Actor, TEXT("FirstNotifies")),
							Read(*Actor, TEXT("SecondValue")), Read(*Actor, TEXT("SecondNotifies")), Read(*Actor, TEXT("OwnerValue")),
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
			if (bAutomated)
			{
				FPlatformMisc::RequestExit(false);
			}
		}

		void Server(UWorld& World)
		{
			// Keep the actors alive for final owner confirmation. Only the isolated
			// runner writes this release marker after both client processes finish.
			if (Ticket > Tickets)
			{
				if (FPaths::FileExists(FPaths::Combine(FPaths::ProjectDir(), RunId + TEXT(".release"))))
				{
					Finish(World, nullptr);
				}
				return;
			}
			if (Actors[0].IsExplicitlyNull())
			{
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
					return;
				}
				if (Owners.Num() != 2 || Owners[0]->GetNetConnection() == Owners[1]->GetNetConnection())
				{
					return Finish(World, TEXT("expected two distinct remote connections"));
				}
				for (int32 Index = 0; Index < 2; ++Index)
				{
					FActorSpawnParameters Spawn;
					Spawn.Owner = Owners[Index];
					Spawn.SpawnCollisionHandlingOverride = ESpawnActorCollisionHandlingMethod::AlwaysSpawn;
					AActor* Actor = World.SpawnActor<AActor>(Class.Get(), FTransform::Identity, Spawn);
					Actors[Index] = Actor;
					const FStrProperty* RunField = FindFProperty<FStrProperty>(Class.Get(), TEXT("FixtureRun"));
					if (!IsValid(Actor) || !RunField || !Actor->GetIsReplicated() || !SetRound(*Actor, Index + 1, 1))
					{
						return Finish(World, TEXT("spawn/initialize replicated probe"));
					}
					RunField->SetPropertyValue_InContainer(Actor, RunId);
					Actor->bAlwaysRelevant = true;
				}
			}
			for (int32 Index = 0; Index < 2; ++Index)
			{
				AActor* Actor = Actors[Index].Get();
				if (Actor == nullptr || Actor->GetNetConnection() == nullptr)
				{
					return Finish(World, TEXT("lost actor or owner"));
				}
				if (Read(*Actor, TEXT("ReceiptCount")) < Ticket)
				{
					return;
				}
				if (Read(*Actor, TEXT("ReceiptCount")) != Ticket
					|| Read(*Actor, TEXT("ReceiptPayload")) != (Index + 1) * 100 + Ticket
					|| !DeliveryMatches(*Actor, Index + 1, Ticket / 2, false))
				{
					return Finish(World, TEXT("wrong server receipt or local dispatch"));
				}
			}
			// Both Server RPCs have arrived. Only now advance the corresponding server
			// endpoints, once per ticket; an early client cannot replay either side.
			for (int32 Index = 0; Index < 2; ++Index)
			{
				AActor* Actor = Actors[Index].Get();
				FString Local;
				if (!Actor || !Advance(*Actor, Index + 1, Local))
				{
					return Finish(World, TEXT("server delegate phase"));
				}
				const FString Remote = ReadText(*Actor, TEXT("ReceiptDetail"));
				if (!Remote.StartsWith(FString::Printf(TEXT("run=%s pid="), *RunId), ESearchCase::CaseSensitive)
					|| !Remote.Contains(TEXT(" role=Client actor="), ESearchCase::CaseSensitive)
					|| !Remote.Contains(FString::Printf(TEXT(" phase=%d passed=1 "), Ticket - 1)))
				{
					return Finish(World, TEXT("missing or mismatched client receipt"));
				}
				UE_LOG(LogRureal, Log, TEXT("RsReplicationFixture REMOTE probe=%d ticket=%d %s"), Index + 1, Ticket, *Remote);
			}
			for (int32 Index = 0; Index < 2; ++Index)
			{
				AActor* Actor = Actors[Index].Get();
				if (!Actor || !Write(*Actor, TEXT("ConfirmedTicket"), Ticket))
				{
					return Finish(World, TEXT("cannot publish ticket"));
				}
				Actor->ForceNetUpdate();
				if (Ticket == Tickets)
				{
					continue;
				}
				const int32 Round = Ticket / 2 + 1;
				if (!(Ticket % 2 != 0
					? Drive(*Actor, TEXT("SendRound"), (Index + 1) * 100 + Round)
					: SetRound(*Actor, Index + 1, Round)))
				{
					return Finish(World, TEXT("Rust dispatch or property update rejected"));
				}
			}
			if (++Ticket > Tickets && !bAutomated)
			{
				Finish(World, nullptr);
			}
		}

		void Client(UWorld& World)
		{
			if (OwnerId == 0)
			{
				for (TActorIterator<ARsReplicationActor> It(&World); It; ++It)
				{
					// Ignore a previous run whose final destruction has not arrived yet.
					if (It->GetClass() == Class.Get() && Read(**It, TEXT("RoundNumber")) == 1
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
			for (int32 Id = 1; Id <= 2; ++Id)
			{
				AActor* Actor = Actors[Id - 1].Get();
				if (Actor == nullptr || Actor->HasLocalNetOwner() != (Id == OwnerId))
				{
					return Finish(World, TEXT("lost actor or changed ownership"));
				}
				const int32 Current = FMath::Min(Ticket, Tickets);
				if (Read(*Actor, TEXT("ConfirmedTicket")) != (Id == OwnerId ? Ticket - 1 : 0)
					|| !SnapshotMatches(*Actor, Id, (Current + 1) / 2, Id == OwnerId)
					|| !DeliveryMatches(*Actor, Id, Current / 2, Id == OwnerId))
				{
					return;
				}
			}
			if (Ticket > Tickets)
			{
				return Finish(World, nullptr);
			}
			FString Receipt;
			AActor* Owned = Actors[OwnerId - 1].Get();
			if (!Owned || !Advance(*Owned, OwnerId, Receipt))
			{
				return Finish(World, TEXT("client delegate phase"));
			}
			if (!Drive(*Owned, TEXT("SendReceipt"), OwnerId * 100 + Ticket, &Receipt))
			{
				return Finish(World, TEXT("typed Server RPC rejected"));
			}
			if (++Ticket > Tickets && !bAutomated)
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

	static void StartConnected(UWorld* World, const FString& RunId, bool bAutomated)
	{
		FRurealRuntimeHost* Host = RsGetRuntimeHost();
		URsClass* Class = Host != nullptr ? Host->FindScriptClass(TEXT("ARsReplicationFixture")) : nullptr;
		if (!IsValid(World) || !World->IsGameWorld() || !World->HasBegunPlay() || World->bIsTearingDown
			|| World->GetNetDriver() == nullptr
			|| (World->GetNetMode() != NM_DedicatedServer && World->GetNetMode() != NM_Client)
			|| !IsValid(Class) || !Class->IsChildOf(ARsReplicationActor::StaticClass()))
		{
			UE_LOG(LogRureal, Error, TEXT("RsReplicationFixture FAIL reason=need connected game world and staged replication_network.rs"));
			return;
		}
		if (!MatchesRpc(*Class, TEXT("ReceiveOwner"), FUNC_NetClient)
			|| !MatchesRpc(*Class, TEXT("Everyone"), FUNC_NetMulticast)
			|| !MatchesRpc(*Class, TEXT("Receipt"), FUNC_NetServer | FUNC_NetValidate))
		{
			UE_LOG(LogRureal, Error, TEXT("RsReplicationFixture FAIL reason=unexpected RPC direction, reliability, validation or outputs"));
			return;
		}
		static TMap<TWeakObjectPtr<UWorld>, TWeakPtr<FRun>> Runs;
		for (auto It = Runs.CreateIterator(); It; ++It)
		{
			if (!It.Key().IsValid() || !It.Value().IsValid())
			{
				It.RemoveCurrent();
			}
		}
		const TWeakObjectPtr<UWorld> WeakWorld(World);
		if (Runs.Contains(WeakWorld))
		{
			return;
		}
		TSharedRef<FRun> Run = MakeShared<FRun>();
		Run->RunId = RunId;
		Run->bAutomated = bAutomated;
		Run->Class = Class;
		Run->bServer = World->GetNetMode() == NM_DedicatedServer;
		Runs.Add(WeakWorld, Run);
		World->GetTimerManager().SetTimer(Run->Timer, FTimerDelegate::CreateWeakLambda(World, [WeakWorld, State = Run]()
		{
			// Keep the run alive if Finish clears the timer during the callback.
			const TSharedRef<FRun> Active = State;
			if (UWorld* Current = WeakWorld.Get())
			{
				if (Current->bIsTearingDown || !Current->GetNetDriver() || !Active->Class.IsValid()
					|| FPlatformTime::Seconds() >= Active->Deadline)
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
		UE_LOG(LogRureal, Log, TEXT("RsReplicationFixture READY role=%s run=%s pid=%u"),
			Run->bServer ? TEXT("server") : TEXT("client"), *RunId, FPlatformProcess::GetCurrentProcessId());
	}

	// ExecCmds may run while a client still has its standalone entry world. Wait
	// across travel without keeping that world alive or picking a PIE context.
	static void Start(UWorld* World)
	{
		FString RunId;
		FGuid Parsed;
		const TCHAR* Args = FCommandLine::Get();
		if (!IsInGameThread() || !FParse::Value(Args, TEXT("RurealNetworkFixture="), RunId)
			|| !FGuid::ParseExact(RunId, EGuidFormats::Digits, Parsed) || !Parsed.IsValid())
		{
			UE_LOG(LogRureal, Error, TEXT("RsReplicationFixture FAIL reason=expected -RurealNetworkFixture=<32 hex digits>"));
			return;
		}
		if (!FParse::Param(Args, TEXT("RurealReplicationAuto")))
		{
			return StartConnected(World, RunId, false);
		}
		const bool bServer = FParse::Param(Args, TEXT("server"));
		if (GIsEditor || bServer == FParse::Param(Args, TEXT("game"))
			|| FCString::Strcmp(FApp::GetProjectName(), TEXT("RurealReplicationFixture")) != 0)
		{
			UE_LOG(LogRureal, Error, TEXT("RsReplicationFixture FAIL reason=automated mode requires an isolated game or server"));
			return;
		}
		static bool bStarted = false;
		if (bStarted)
		{
			return;
		}
		bStarted = true;
		const double Deadline = FPlatformTime::Seconds() + 120.0;
		FTSTicker::GetCoreTicker().AddTicker(FTickerDelegate::CreateLambda([RunId, bServer, Deadline](float)
		{
			if (FPlatformTime::Seconds() >= Deadline)
			{
				UE_LOG(LogRureal, Error, TEXT("RsReplicationFixture FAIL run=%s reason=network world timeout"), *RunId);
				FPlatformMisc::RequestExit(false);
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
						StartConnected(Candidate, RunId, true);
						return false;
					}
				}
			}
			return true;
		}), 0.1f);
	}

	static FAutoConsoleCommandWithWorld Command(TEXT("rureal.ReplicationFixture"),
		TEXT("Run staged replication and delegate probes with -RurealNetworkFixture=<GUID digits>."),
		FConsoleCommandWithWorldDelegate::CreateStatic(&Start));
}

#endif // WITH_DEV_AUTOMATION_TESTS

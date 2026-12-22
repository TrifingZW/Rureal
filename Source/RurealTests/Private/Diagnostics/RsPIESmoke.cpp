#include "Diagnostics/RsPIESmoke.h"
#include "RurealTestsModule.h"
#include "RsTestFixture.h"

#include "Containers/Ticker.h"
#include "Diagnostics/RsPieLifecycle.h"
#include "Editor.h"
#include "Editor/EditorEngine.h"
#include "Engine/World.h"
#include "GameFramework/Actor.h"
#include "HAL/PlatformMisc.h"
#include "HAL/PlatformTime.h"
#include "Misc/CommandLine.h"
#include "Misc/Parse.h"
#include "PlayInEditorDataTypes.h"
#include "Rureal.h"
#include "RurealEditor.h"
#include "Runtime/RsObjectId.h"
#include "Runtime/RsRuntimeHost.h"
#include "Settings/LevelEditorPlaySettings.h"
#include "UObject/GarbageCollection.h"

namespace
{
	// 不能由 PlayWorld 的 Tick 驱动：最后一个检查点在 EndPIE、World 清理和 ShutdownPIE 之后。
	class FRsPIESmoke final
	{
	public:
		void Start()
		{
			FRurealRuntimeHost& Host = FRurealModule::Get().GetRuntimeHost();
			if (!Host.FindScriptClass(TestFixtureActorName()) || !Lifecycle.Prepare(Host))
			{
				Finish(false, TEXT("script actor or subsystem publication unavailable"));
				return;
			}

			StartedHandle = FEditorDelegates::PostPIEStarted.AddLambda([this](bool bSimulating)
			{
				bStarted = !bSimulating;
			});
			EndHandle = FEditorDelegates::EndPIE.AddLambda([this](bool bSimulating)
			{
				bEndObserved = !bSimulating && bRequestedEnd;
			});
			CleanupHandle = FWorldDelegates::OnWorldCleanup.AddLambda([this](UWorld* World, bool, bool)
			{
				if (WorldId && Rureal::Interop::MakeObjectId(World) == WorldId)
				{
					bCleaned = bEndObserved;
				}
			});
			ShutdownHandle = FEditorDelegates::ShutdownPIE.AddLambda([this](bool bSimulating)
			{
				bShutdown = !bSimulating && bEndObserved && bCleaned;
			});
			Deadline = FPlatformTime::Seconds() + 60.0;
			// 使用临时副本，避免写用户的联机/多客户端 PIE 偏好或启动额外服务器。
			auto* Play = DuplicateObject<ULevelEditorPlaySettings>(GetMutableDefault<ULevelEditorPlaySettings>(), GetTransientPackage());
			if (!IsValid(Play))
			{
				Finish(false, TEXT("could not create private play settings"));
				return;
			}
			Play->SetPlayNetMode(PIE_Standalone);
			Play->SetRunUnderOneProcess(true);
			Play->SetPlayNumberOfClients(1);
			Play->bLaunchSeparateServer = false;
			FRequestPlaySessionParams Params;
			Params.EditorPlaySettings = Play;
			Params.bAllowOnlineSubsystem = false;
			Ticker = FTSTicker::GetCoreTicker().AddTicker(FTickerDelegate::CreateRaw(this, &FRsPIESmoke::Tick));
			GEditor->RequestPlaySession(Params);
			UE_LOG(LogRurealTests, Log, TEXT("PIE smoke: session requested."));
		}

		void Detach()
		{
			if (Ticker.IsValid())
			{
				FTSTicker::RemoveTicker(Ticker);
				Ticker.Reset();
			}
			FEditorDelegates::PostPIEStarted.Remove(StartedHandle);
			FEditorDelegates::EndPIE.Remove(EndHandle);
			FEditorDelegates::ShutdownPIE.Remove(ShutdownHandle);
			FWorldDelegates::OnWorldCleanup.Remove(CleanupHandle);
			if (!bReleased && GIsRunning && IsInGameThread() && !IsGarbageCollecting())
			{
				bReleased = true;
				Lifecycle.Release();
			}
		}

	private:
		bool Tick(float)
		{
			const double Now = FPlatformTime::Seconds();
			if (!GEditor || Now >= Deadline)
			{
				if (GEditor && GEditor->IsPlaySessionRequestQueued())
				{
					GEditor->CancelRequestPlaySession();
				}
				if (GEditor && GEditor->PlayWorld && !bRequestedEnd)
				{
					RequestEnd(false);
					return true;
				}
				return Finish(false, TEXT("editor unavailable or timed out waiting for PIE lifecycle"));
			}
			if (bRequestedEnd)
			{
				if (GEditor->PlayWorld || GEditor->IsPlaySessionInProgress())
				{
					return true;
				}
				const bool bBalanced = Lifecycle.VerifyShutdown();
				return Finish(bDispatch && bShutdown && bBalanced, TEXT("PIE dispatch, cleanup or deinitialization"));
			}
			UWorld* World = GEditor->PlayWorld;
			if (!bStarted || !IsValid(World) || !World->HasBegunPlay())
			{
				return true;
			}
			if (!WorldId)
			{
				WorldId = Rureal::Interop::MakeObjectId(World);
				if (!Lifecycle.Observe(FRurealModule::Get().GetRuntimeHost(), World) || !SpawnActor(World))
				{
					RequestEnd(false);
					return true;
				}
				DispatchStart = Now;
			}
			else if (Now - DispatchStart > 2.5)
			{
				RequestEnd(Actor.IsValid() && Actor->GetWorld() == World
					&& WorldId == Rureal::Interop::MakeObjectId(World) && ValidateDispatch());
			}
			return true;
		}

		bool SpawnActor(UWorld* World)
		{
			const auto& Host = FRurealModule::Get().GetRuntimeHost();
			URsClass* Class = Host.FindScriptClass(TestFixtureActorName());
			if (!Class || !Class->IsChildOf(AActor::StaticClass()))
			{
				return false;
			}
			BeginBaseline = Host.GetFunctionInvokeCount(TestFixtureActorName(), TestFixtureFunctionName(ERsTestProbe::ReceiveBeginPlay));
			TickBaseline = Host.GetFunctionInvokeCount(TestFixtureActorName(), TestFixtureFunctionName(ERsTestProbe::ReceiveTick));
			// PIE lifecycle probes are created before the test actor; count only the
			// script instance this spawn adds, which is what the smoke contract checks.
			InstancesBaseline = Host.GetNumScriptInstances();
			// Enable the tick function on the class default object before spawning:
			// RegisterActorTickFunctions reads these flags during spawn/finish-spawning.
			if (AActor* Defaults = Cast<AActor>(Class->GetDefaultObject()))
			{
				Defaults->PrimaryActorTick.bCanEverTick = true;
				Defaults->PrimaryActorTick.bStartWithTickEnabled = true;
			}
			FActorSpawnParameters Params;
			Params.SpawnCollisionHandlingOverride = ESpawnActorCollisionHandlingMethod::AlwaysSpawn;
			AActor* Spawned = World->SpawnActor<AActor>(Class, FTransform::Identity, Params);
			if (Spawned != nullptr)
			{
				// The smoke asserts ReceiveTick dispatch; a plain Actor does not tick by default.
				Spawned->PrimaryActorTick.bCanEverTick = true;
				Spawned->PrimaryActorTick.bStartWithTickEnabled = true;
				Spawned->SetActorTickEnabled(true);
				// Spawn records bTickFunctionsRegistered even when the CDO had tick disabled;
				// toggle it so the primary tick function is actually registered now.
				Spawned->RegisterAllActorTickFunctions(false, false);
				Spawned->RegisterAllActorTickFunctions(true, false);
			}
			Actor = Spawned;
			return Actor.IsValid();
		}

		bool ValidateDispatch() const
		{
			const auto& Host = FRurealModule::Get().GetRuntimeHost();
			const int32 BeginPlay = Host.GetFunctionInvokeCount(TestFixtureActorName(), TestFixtureFunctionName(ERsTestProbe::ReceiveBeginPlay)) - BeginBaseline;
			const int32 TickCount = Host.GetFunctionInvokeCount(TestFixtureActorName(), TestFixtureFunctionName(ERsTestProbe::ReceiveTick)) - TickBaseline;
			const int32 Instances = Host.GetNumScriptInstances() - InstancesBaseline;
			UE_LOG(LogRurealTests, Log, TEXT("PIE smoke: instances=%d beginPlay=%d tick=%d."), Instances, BeginPlay, TickCount);
			return Host.FindScriptObject(Rureal::Interop::MakeObjectId(Actor.Get())) == Actor.Get() && Instances == 1
				&& BeginPlay > 0 && TickCount > 0;
		}

		void RequestEnd(bool bSuccess)
		{
			bRequestedEnd = true;
			bDispatch = bSuccess;
			Deadline = FPlatformTime::Seconds() + 30.0;
			GEditor->RequestEndPlayMap();
		}

		bool Finish(bool bSuccess, const TCHAR* Reason)
		{
			// 当前 ticker 返回 false 后由 UE 移除，不在回调内等待自己结束。
			Ticker.Reset();
			Detach();
			if (bSuccess)
			{
				UE_LOG(LogRurealTests, Log, TEXT("PIE smoke: PASSED."));
			}
			else
			{
				UE_LOG(LogRurealTests, Error, TEXT("PIE smoke: FAILED (%s)."), Reason);
			}
			FPlatformMisc::RequestExitWithStatus(false, bSuccess ? 0 : 1);
			return false;
		}

		FRsPieLifecycle Lifecycle;
		FTSTicker::FDelegateHandle Ticker;
		FDelegateHandle StartedHandle, EndHandle, CleanupHandle, ShutdownHandle;
		TWeakObjectPtr<AActor> Actor;
		uint64 WorldId = 0;
		double Deadline = 0.0;
		double DispatchStart = 0.0;
		int32 BeginBaseline = 0;
		int32 TickBaseline = 0;
		int32 InstancesBaseline = 0;
		bool bReleased = false;
		bool bStarted = false;
		bool bRequestedEnd = false;
		bool bEndObserved = false;
		bool bCleaned = false;
		bool bShutdown = false;
		bool bDispatch = false;
	};

	TUniquePtr<FRsPIESmoke> GPIESmoke;
}

void RurealRunPIESmokeTest()
{
	const TCHAR* CommandLine = FCommandLine::GetOriginal();
	FString Commands;
	if (!IsInGameThread() || !GEditor || IsRunningCommandlet() || GPIESmoke || GEditor->IsPlaySessionInProgress()
		|| GEditor->PlayWorld || !FParse::Param(CommandLine, TEXT("unattended"))
		|| !FParse::Value(CommandLine, TEXT("ExecCmds="), Commands) || Commands != TEXT("rureal.TestPIE"))
	{
		UE_LOG(LogRurealTests, Error, TEXT("PIE smoke requires a fresh editor with -unattended -NoWrite -ExecCmds=\"rureal.TestPIE\" and no active session."));
		return;
	}
	// 即使请求使用临时 PlaySettings，UE 的 EndPlayMap 仍会保存窗口位置到用户 ini。
	if (!FParse::Param(FCommandLine::Get(), TEXT("NoWrite")))
	{
		UE_LOG(LogRurealTests, Error, TEXT("PIE smoke: FAILED (dedicated launch requires -NoWrite to protect editor settings)."));
		FPlatformMisc::RequestExitWithStatus(false, 1);
		return;
	}
	GPIESmoke = MakeUnique<FRsPIESmoke>();
	GPIESmoke->Start();
}

void RurealDetachPIESmokeTest()
{
	if (GPIESmoke)
	{
		GPIESmoke->Detach();
		GPIESmoke.Reset();
	}
}

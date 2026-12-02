#include "Diagnostics/RsPIESmoke.h"

#include "RurealEditor.h"

#include "Rureal.h"
#include "Runtime/RsRuntimeHost.h"
#include "Types/RsClass.h"

#include "Editor.h"
#include "Engine/World.h"
#include "GameFramework/Actor.h"
#include "HAL/PlatformMisc.h"
#include "HAL/PlatformTime.h"
#include "PlayInEditorDataTypes.h"
#include "Tickable.h"

namespace
{
	enum class EPIESmokeState
	{
		WaitingForPlayWorld,
		WaitingForDispatch,
	};

	class FRsPIESmoke final : public FTickableGameObject
	{
	public:
		virtual void Tick(float DeltaTime) override
		{
			if (GEditor == nullptr)
			{
				Finish(false, TEXT("GEditor unavailable"));
				return;
			}

			const double Now = FPlatformTime::Seconds();
			switch (State)
			{
			case EPIESmokeState::WaitingForPlayWorld:
				if (Now - StartTime > 30.0)
				{
					Finish(false, TEXT("PIE did not start within 30 seconds"));
					return;
				}
				if (GEditor->PlayWorld == nullptr)
				{
					return;
				}
				if (!SpawnActor())
				{
					Finish(false, TEXT("failed to spawn script actor in PIE"));
					return;
				}
				State = EPIESmokeState::WaitingForDispatch;
				DispatchStart = Now;
				break;

			case EPIESmokeState::WaitingForDispatch:
				if (Now - DispatchStart > 2.5)
				{
					Finish(ValidateDispatch(), TEXT("PIE dispatch"));
				}
				break;
			}
		}

		virtual bool IsTickable() const override
		{
			return !bFinished;
		}

		virtual TStatId GetStatId() const override
		{
			RETURN_QUICK_DECLARE_CYCLE_STAT(FRsPIESmoke, STATGROUP_Tickables);
		}

		void Start()
		{
			if (GEditor == nullptr)
			{
				UE_LOG(LogRurealEditor, Error, TEXT("PIE smoke: GEditor unavailable."));
				FPlatformMisc::RequestExit(true);
				return;
			}

			const FRurealRuntimeHost& Host = FRurealModule::Get().GetRuntimeHost();
			if (Host.FindScriptClass(TEXT("ATestRustActor")) == nullptr)
			{
				UE_LOG(LogRurealEditor, Error, TEXT("PIE smoke: ATestRustActor is not registered."));
				FPlatformMisc::RequestExit(true);
				return;
			}

			StartTime = FPlatformTime::Seconds();
			State = EPIESmokeState::WaitingForPlayWorld;

			FRequestPlaySessionParams Params;
			GEditor->RequestPlaySession(Params);
			UE_LOG(LogRurealEditor, Log, TEXT("PIE smoke: session requested."));
		}

	private:
		bool SpawnActor()
		{
			URsClass* ScriptClass = FRurealModule::Get().GetRuntimeHost().FindScriptClass(TEXT("ATestRustActor"));
			if (GEditor->PlayWorld == nullptr || ScriptClass == nullptr)
			{
				return false;
			}

			FActorSpawnParameters SpawnParameters;
			SpawnParameters.SpawnCollisionHandlingOverride = ESpawnActorCollisionHandlingMethod::AlwaysSpawn;
			Actor = GEditor->PlayWorld->SpawnActor<AActor>(ScriptClass, FTransform::Identity, SpawnParameters);
			return Actor.IsValid();
		}

		bool ValidateDispatch() const
		{
			const FRurealRuntimeHost& Host = FRurealModule::Get().GetRuntimeHost();
			const int32 Instances = Host.GetNumScriptInstances();
			const int32 BeginPlay = Host.GetFunctionInvokeCount(TEXT("ATestRustActor"), TEXT("ReceiveBeginPlay"));
			const int32 TickCount = Host.GetFunctionInvokeCount(TEXT("ATestRustActor"), TEXT("ReceiveTick"));
			UE_LOG(LogRurealEditor, Log, TEXT("PIE smoke: instances=%d beginPlay=%d tick=%d."), Instances, BeginPlay, TickCount);
			return Instances > 0 && BeginPlay > 0 && TickCount > 0;
		}

		void Finish(bool bInSuccess, const TCHAR* InReason)
		{
			if (bFinished)
			{
				return;
			}

			bFinished = true;
			if (bInSuccess)
			{
				UE_LOG(LogRurealEditor, Log, TEXT("PIE smoke: PASSED."));
			}
			else
			{
				UE_LOG(LogRurealEditor, Error, TEXT("PIE smoke: FAILED (%s)."), InReason != nullptr ? InReason : TEXT("unknown"));
			}

			if (Actor.IsValid())
			{
				Actor->Destroy();
				Actor.Reset();
			}
			if (GEditor != nullptr)
			{
				GEditor->RequestEndPlayMap();
			}

			FPlatformMisc::RequestExit(true);
		}

		EPIESmokeState State = EPIESmokeState::WaitingForPlayWorld;
		double StartTime = 0.0;
		double DispatchStart = 0.0;
		TWeakObjectPtr<AActor> Actor;
		bool bFinished = false;
	};

	TUniquePtr<FRsPIESmoke> GPIESmoke;
}

void RurealRunPIESmokeTest()
{
	GPIESmoke = MakeUnique<FRsPIESmoke>();
	GPIESmoke->Start();
}

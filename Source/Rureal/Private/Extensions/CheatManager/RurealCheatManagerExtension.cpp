#include "Extensions/CheatManager/RurealCheatManagerExtension.h"

#include "Engine/Blueprint.h"
#include "Engine/World.h"
#include "GameFramework/PlayerController.h"
#include "Internal/RsRuntimeAccess.h"
#include "Runtime/RsRuntimeHost.h"
#include "Types/RsClass.h"
#include "UObject/GarbageCollection.h"
#include "UObject/UObjectIterator.h"

void URurealCheatManagerExtension::PostCDOContruct()
{
	Super::PostCDOContruct();
	if (!IsInGameThread() || GetClass() == StaticClass() || GetClass()->GetDefaultObject(false) != this)
	{
		return;
	}

	if (Cast<URsClass>(GetClass()) == nullptr)
	{
		// 原生类和普通蓝图没有脚本发布事件。跳过蓝图骨架及脚本类的临时派生类。
#if WITH_EDITORONLY_DATA
		if (const auto* Blueprint = Cast<UBlueprint>(GetClass()->ClassGeneratedBy); Blueprint && Blueprint->GeneratedClass != GetClass())
		{
			return;
		}
#endif
		for (UClass* Parent = GetClass()->GetSuperClass(); Parent; Parent = Parent->GetSuperClass())
		{
			if (Cast<URsClass>(Parent) != nullptr) { return; }
		}
		RegisterExtension();
		return;
	}

	// 在构造函数中订阅会让现存管理器在描述符提交前重入 NewObject。
	// 监听器归原生基类所有，失败入口不留下指向临时 CDO 的回调。
	FRurealRuntimeHost* Host = RsGetRuntimeHost();
	if (Host != nullptr && !Host->OnScriptClassRegistered.IsBoundToObject(StaticClass()))
	{
		Host->OnScriptClassRegistered.AddWeakLambda(StaticClass(), [](UClass* Class)
		{
			if (IsValid(Class) && Class->IsChildOf(URurealCheatManagerExtension::StaticClass()))
			{
				if (auto* Defaults = Cast<URurealCheatManagerExtension>(Class->GetDefaultObject(false)); IsValid(Defaults))
				{
					Defaults->RegisterExtension();
				}
			}
		});
	}
}

bool URurealCheatManagerExtension::CanRegisterExtension() const
{
	UClass* Class = GetClass();
	if (!HasAnyFlags(RF_ClassDefaultObject) || HasAnyFlags(RF_BeginDestroyed | RF_FinishDestroyed)
		|| !IsValid(Class) || Class->HasAnyClassFlags(CLASS_Abstract | CLASS_Deprecated | CLASS_NewerVersionExists)
		|| Class->GetDefaultObject(false) != this)
	{
		return false;
	}
	if (const URsClass* ScriptClass = Cast<URsClass>(Class))
	{
		const FRurealRuntimeHost* Host = RsGetRuntimeHost();
		return Host != nullptr && Host->CanScheduleScriptCallbacks()
			&& Host->FindScriptClass(ScriptClass->GetScriptClassName()) == ScriptClass;
	}
	return true;
}

void URurealCheatManagerExtension::RegisterExtension()
{
	if (!UE_WITH_CHEAT_MANAGER || !IsInGameThread() || IsGarbageCollecting()
		|| bListening || bRegistering || bUnregistering || !CanRegisterExtension())
	{
		return;
	}

	TGuardValue<bool> Registering(bRegistering, true);
	bListening = true;
	ManagerCreatedHandle = UCheatManager::RegisterForOnCheatManagerCreated(
		FOnCheatManagerCreated::FDelegate::CreateUObject(this, &ThisClass::OnCheatManagerCreated));
	// The engine broadcasts only to future managers. Replay managers created before the
	// script class was published; OnCheatManagerCreated revalidates world and ownership.
	for (TObjectIterator<UCheatManager> It; It; ++It)
	{
		OnCheatManagerCreated(*It);
	}
	// AddedToCheatManager 可在同步回放期间注销，此时句柄还没返回。
	if (!bListening)
	{
		UCheatManager::UnregisterFromOnCheatManagerCreated(ManagerCreatedHandle);
		ManagerCreatedHandle.Reset();
	}
}

void URurealCheatManagerExtension::OnCheatManagerCreated(UCheatManager* Manager)
{
	if (!IsInGameThread() || !bListening || !CanRegisterExtension() || !IsValid(Manager) || Manager->IsTemplate())
	{
		return;
	}
	const auto* Player = Manager->GetPlayerController();
	const UWorld* World = IsValid(Player) ? Player->GetWorld() : nullptr;
	if (!IsValid(World) || !World->IsGameWorld() || !World->IsInitialized() || World->bIsTearingDown
		|| World->IsBeingCleanedUp() || Player->IsActorBeingDestroyed() || Manager->FindCheatManagerExtension(GetClass()))
	{
		return;
	}

	OwnedExtensions.RemoveAllSwap([](const auto& Weak) { return !Weak.IsValid(); });
	auto* Extension = NewObject<URurealCheatManagerExtension>(Manager, GetClass(), NAME_None, RF_Transient);
	if (IsValid(Extension) && bListening && CanRegisterExtension() && IsValid(Manager)
		&& !Manager->FindCheatManagerExtension(GetClass()))
	{
		OwnedExtensions.Add(Extension);
		Manager->AddCheatManagerExtension(Extension);
	}
}

void URurealCheatManagerExtension::UnregisterExtension()
{
	if (!IsInGameThread() || bUnregistering || !HasAnyFlags(RF_ClassDefaultObject) || IsGarbageCollecting())
	{
		return;
	}

	TGuardValue<bool> Unregistering(bUnregistering, true);
	bListening = false;
	if (ManagerCreatedHandle.IsValid())
	{
		UCheatManager::UnregisterFromOnCheatManagerCreated(ManagerCreatedHandle);
		ManagerCreatedHandle.Reset();
	}
	for (const TWeakObjectPtr<URurealCheatManagerExtension>& Weak : OwnedExtensions)
	{
		if (URurealCheatManagerExtension* Extension = Weak.Get())
		{
			UCheatManager* Manager = Cast<UCheatManager>(Extension->GetOuter());
			if (IsValid(Manager))
			{
				Manager->RemoveCheatManagerExtension(Extension);
			}
		}
	}
	OwnedExtensions.Reset();
}

void URurealCheatManagerExtension::BeginDestroy()
{
	// GC 期间不得触发 RemovedFromCheatManager 等蓝图事件。正常撤销由宿主在拆除绑定前完成。
	if (ManagerCreatedHandle.IsValid() && IsInGameThread())
	{
		UCheatManager::UnregisterFromOnCheatManagerCreated(ManagerCreatedHandle);
		ManagerCreatedHandle.Reset();
	}
	Super::BeginDestroy();
}

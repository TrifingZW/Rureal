#include "Diagnostics/RsPieLifecycle.h"
#include "RurealTestsModule.h"

#include "Async/RurealAsyncActions.h"
#include "Engine/Engine.h"
#include "Engine/GameInstance.h"
#include "Engine/LocalPlayer.h"
#include "Engine/World.h"
#include "RsKeyedBinding.h"
#include "RurealEditor.h"
#include "Runtime/RsObjectId.h"
#include "Runtime/RsRuntimeHost.h"
#include "Subsystems/RurealSubsystems.h"
#include "Subsystems/SubsystemCollection.h"
#include "UObject/Package.h"

namespace
{
	using namespace Rureal::Interop;

	struct FPieDispatch
	{
		int32 Initialized = 0;
		int32 Begun = 0;
		int32 Deinitialized = 0;
		bool bOutOfOrder = false;
	};

	// 外部激活会同时触发 Editor World，不能以全局事件次数代替 PIE 实例身份。
	TMap<uint64, FPieDispatch> PieDispatches;
	bool bCapturePieDispatches = false;

	int32 PieInitialize(uint64 Id, const FRsScriptCallContext*)
	{
		if (bCapturePieDispatches)
		{
			FPieDispatch& Record = PieDispatches.FindOrAdd(Id);
			Record.bOutOfOrder |= Record.Deinitialized != 0;
			++Record.Initialized;
		}
		return 0;
	}

	int32 PieBeginPlay(uint64 Id, const FRsScriptCallContext*)
	{
		if (bCapturePieDispatches)
		{
			FPieDispatch& Record = PieDispatches.FindOrAdd(Id);
			Record.bOutOfOrder |= Record.Initialized != 1 || Record.Deinitialized != 0;
			++Record.Begun;
		}
		return 0;
	}

	int32 PieDeinitialize(uint64 Id, const FRsScriptCallContext*)
	{
		if (bCapturePieDispatches)
		{
			FPieDispatch& Record = PieDispatches.FindOrAdd(Id);
			Record.bOutOfOrder |= Record.Initialized != 1;
			++Record.Deinitialized;
		}
		return 0;
	}

	template <typename T>
	T ResolvePieBinding(const ANSICHAR* Binder, const ANSICHAR* Key)
	{
		return reinterpret_cast<T>(FRsBindsRegistry::GetBoundFunction(Binder, Key,
			GetRurealFunctionSize(static_cast<T>(nullptr))));
	}

	using FPieGetWorld = UObject* (RUREAL_KEYED_CC *)();
	using FPieGetSubsystem = UObject* (RUREAL_KEYED_CC *)(uint64, const ANSICHAR*);
	using FPieSetTimer = uint64 (RUREAL_KEYED_CC *)(UObject*, Rureal::KeyedAbi::PayloadCallback,
		Rureal::KeyedAbi::PayloadCallback, void*, float, bool);
	using FPieClearTimer = bool (RUREAL_KEYED_CC *)(UObject*, uint64);

	bool MatchPieSubsystem(const ANSICHAR* Key, UObject* Context, USubsystem* Expected)
	{
		const auto Lookup = ResolvePieBinding<FPieGetSubsystem>("Bind_URurealSubsystem", Key);
		const FTCHARToUTF8 Path(*Expected->GetClass()->GetPathName());
		return Lookup && Lookup(MakeObjectId(Context), Path.Get()) == Expected;
	}

	// 由 GameInstance 持有动作。计时器载荷负责在 World 清理时取消，不依赖 GC 调用 Cancel。
	struct FPieTimerProbe
	{
		TWeakObjectPtr<UWorld> World;
		TWeakObjectPtr<URurealCancellableAsyncAction> Action;
		uint64 ActionId = 0;
		uint64 TimerId = 0;
		int32 Fired = 0;
		int32 Released = 0;
		int32 Canceled = 0;
		bool bUnregistered = false;
		bool bReleasedByCleanup = false;

		static void Fire(void* Data) { ++static_cast<FPieTimerProbe*>(Data)->Fired; }
		static void Release(void* Data)
		{
			auto& Probe = *static_cast<FPieTimerProbe*>(Data);
			++Probe.Released;
			Probe.TimerId = 0;
			Probe.bReleasedByCleanup = Probe.World.IsValid() && Probe.World->IsBeingCleanedUp();
			if (auto* Pending = Probe.Action.Get())
			{
				Pending->Cancel();
			}
		}
	};
	FPieTimerProbe PieTimer;

	int32 PieCancel(uint64 Id, const FRsScriptCallContext*)
	{
		if (bCapturePieDispatches && Id == PieTimer.ActionId && PieTimer.Action.IsValid())
		{
			++PieTimer.Canceled;
			PieTimer.bUnregistered = !PieTimer.Action->IsRegistered() && !PieTimer.Action->ShouldBroadcastDelegates();
		}
		return 0;
	}

	bool StartPieTimer(FRurealRuntimeHost& Host, UWorld* World)
	{
		const auto SetTimer = ResolvePieBinding<FPieSetTimer>("Bind_UReflection",
			"Bind_UReflection_SetWorldTimer_v1_u64_object_payloadcallback_payloadcallback_ptr_f32_bool_c64");
		FRsScriptFunctionDescriptor Cancel = {};
		Cancel.Name = "ReceiveCancel";
		Cancel.Flags = static_cast<uint32>(EScriptFunctionFlags::Event);
		Cancel.Invoke = &PieCancel;
		FRsScriptClassDescriptor Descriptor = {};
		Descriptor.AbiVersion = ScriptAbiVersion;
		Descriptor.Size = sizeof(Descriptor);
		Descriptor.ClassName = "URurealPieSmokeAction";
		Descriptor.BaseClassPath = "/Script/Rureal.RurealCancellableAsyncAction";
		Descriptor.Functions = &Cancel;
		Descriptor.FunctionCount = 1;
		if (!SetTimer || !Host.RegisterScriptClass(&Descriptor))
		{
			return false;
		}
		URsClass* Class = Host.FindScriptClass(TEXT("URurealPieSmokeAction"));
		if (!Class || !Class->IsChildOf(URurealCancellableAsyncAction::StaticClass()))
		{
			return false;
		}
		auto* Action = NewObject<URurealCancellableAsyncAction>(GetTransientPackage(), Class, NAME_None, RF_Transient);
		if (!IsValid(Action))
		{
			return false;
		}
		PieTimer.World = World;
		PieTimer.Action = Action;
		PieTimer.ActionId = MakeObjectId(Action);
		Action->RegisterWithGameInstance(static_cast<const UObject*>(World));
		Action->Activate();
		PieTimer.TimerId = SetTimer(World, &FPieTimerProbe::Fire, &FPieTimerProbe::Release, &PieTimer, 3600.f, false);
		return Action->IsRegistered() && PieTimer.TimerId != 0;
	}

	UClass* RegisterPieSubsystem(FRurealRuntimeHost& Host, const ANSICHAR* Name, UClass* Base)
	{
		if (Host.FindScriptClass(FName(UTF8_TO_TCHAR(Name))))
		{
			return nullptr;
		}
		const FTCHARToUTF8 BasePath(*Base->GetPathName());
		FRsScriptFunctionDescriptor Functions[3] = {};
		Functions[0].Name = "ReceiveInitialize";
		Functions[0].Invoke = &PieInitialize;
		Functions[1].Name = "ReceiveDeinitialize";
		Functions[1].Invoke = &PieDeinitialize;
		Functions[2].Name = "ReceiveWorldBeginPlay";
		Functions[2].Invoke = &PieBeginPlay;
		for (auto& Function : Functions)
		{
			Function.Flags = static_cast<uint32>(EScriptFunctionFlags::Event);
		}
		FRsScriptClassDescriptor Descriptor = {};
		Descriptor.AbiVersion = ScriptAbiVersion;
		Descriptor.Size = sizeof(Descriptor);
		Descriptor.ClassName = Name;
		Descriptor.BaseClassPath = BasePath.Get();
		Descriptor.Functions = Functions;
		Descriptor.FunctionCount = Base == URurealWorldSubsystem::StaticClass() ? 3 : 2;
		return Host.RegisterScriptClass(&Descriptor) ? Host.FindScriptClass(FName(UTF8_TO_TCHAR(Name))) : nullptr;
	}

	bool VerifyPieDispatch(const TCHAR* Label, uint64 Id, bool bWorld, bool bEnded)
	{
		const FPieDispatch Record = PieDispatches.FindRef(Id);
		UE_LOG(LogRurealTests, Display, TEXT("PIE smoke: %s id=%llu initialize=%d begin=%d deinitialize=%d outOfOrder=%d."),
			Label, Id, Record.Initialized, Record.Begun, Record.Deinitialized, Record.bOutOfOrder);
		return Id != 0 && !Record.bOutOfOrder && Record.Initialized == 1
			&& Record.Begun == (bWorld ? 1 : 0) && Record.Deinitialized == (bEnded ? 1 : 0);
	}
}

bool FRsPieLifecycle::Prepare(FRurealRuntimeHost& Host)
{
	if (!IsInGameThread() || bCapturePieDispatches || !GIsRunning || !Host.CanScheduleScriptCallbacks())
	{
		return false;
	}
	PieDispatches.Reset();
	bCapturePieDispatches = true;
	WorldClass = RegisterPieSubsystem(Host, "URurealPieSmokeWorldSubsystem", URurealWorldSubsystem::StaticClass());
	GameInstanceClass = RegisterPieSubsystem(Host, "URurealPieSmokeGameInstanceSubsystem", URurealGameInstanceSubsystem::StaticClass());
	PlayerClass = RegisterPieSubsystem(Host, "URurealPieSmokePlayerSubsystem", URurealLocalPlayerSubsystem::StaticClass());
	return WorldClass.IsValid() && GameInstanceClass.IsValid() && PlayerClass.IsValid();
}

bool FRsPieLifecycle::Observe(FRurealRuntimeHost& Host, UWorld* World)
{
	const FWorldContext* Context = GEngine && World ? GEngine->GetWorldContextFromWorld(World) : nullptr;
	UGameInstance* Game = World ? World->GetGameInstance() : nullptr;
	ULocalPlayer* Player = Game ? Game->GetFirstGamePlayer() : nullptr;
	if (!Context || Context->WorldType != EWorldType::PIE || Context->PIEInstance == INDEX_NONE
		|| !Player || Game->GetWorld() != World || Player->GetWorld() != World
		|| !WorldClass.IsValid() || !GameInstanceClass.IsValid() || !PlayerClass.IsValid())
	{
		return false;
	}
	auto* WorldSubsystem = World->GetSubsystemBase(TSubclassOf<UWorldSubsystem>(WorldClass.Get()));
	auto* GameSubsystem = Game->GetSubsystemBase(TSubclassOf<UGameInstanceSubsystem>(GameInstanceClass.Get()));
	auto* PlayerSubsystem = Player->GetSubsystemBase(TSubclassOf<ULocalPlayerSubsystem>(PlayerClass.Get()));
	if (!IsValid(WorldSubsystem) || WorldSubsystem->GetOuter() != World || WorldSubsystem->GetClass() != WorldClass.Get()
		|| !IsValid(GameSubsystem) || GameSubsystem->GetOuter() != Game || GameSubsystem->GetClass() != GameInstanceClass.Get()
		|| !IsValid(PlayerSubsystem) || PlayerSubsystem->GetOuter() != Player || PlayerSubsystem->GetClass() != PlayerClass.Get())
	{
		return false;
	}
	const auto GetCurrentWorld = ResolvePieBinding<FPieGetWorld>("Bind_URurealWorldLifecycle",
		"Bind_URurealWorldLifecycle_GetCurrentWorld_v1_object_c64");
	if (!GetCurrentWorld || GetCurrentWorld() != World
		|| !MatchPieSubsystem("Bind_URurealSubsystem_GetWorldSubsystem_v1_object_u64_utf8_c64", Player, WorldSubsystem)
		|| !MatchPieSubsystem("Bind_URurealSubsystem_GetGameInstanceSubsystem_v1_object_u64_utf8_c64", World, GameSubsystem)
		|| !MatchPieSubsystem("Bind_URurealSubsystem_GetLocalPlayerSubsystem_v1_object_u64_utf8_c64", Player, PlayerSubsystem))
	{
		UE_LOG(LogRurealTests, Error, TEXT("PIE smoke: public world or subsystem lookup differs from UE collections."));
		return false;
	}
	WorldSubsystemId = Rureal::Interop::MakeObjectId(WorldSubsystem);
	GameInstanceSubsystemId = Rureal::Interop::MakeObjectId(GameSubsystem);
	PlayerSubsystemId = Rureal::Interop::MakeObjectId(PlayerSubsystem);
	UE_LOG(LogRurealTests, Display, TEXT("PIE smoke: PIE instance=%d world=%s."), Context->PIEInstance, *World->GetPathName());
	return VerifyPieDispatch(TEXT("World"), WorldSubsystemId, true, false)
		&& VerifyPieDispatch(TEXT("GameInstance"), GameInstanceSubsystemId, false, false)
		&& VerifyPieDispatch(TEXT("LocalPlayer"), PlayerSubsystemId, false, false)
		&& StartPieTimer(Host, World);
}

bool FRsPieLifecycle::VerifyShutdown() const
{
	// 先核对引擎的自然反激活，再显式清理残留的 Editor World 实例。
	const bool bWorld = VerifyPieDispatch(TEXT("World"), WorldSubsystemId, true, true);
	const bool bGame = VerifyPieDispatch(TEXT("GameInstance"), GameInstanceSubsystemId, false, true);
	const bool bPlayer = VerifyPieDispatch(TEXT("LocalPlayer"), PlayerSubsystemId, false, true);
	const auto GetCurrentWorld = ResolvePieBinding<FPieGetWorld>("Bind_URurealWorldLifecycle",
		"Bind_URurealWorldLifecycle_GetCurrentWorld_v1_object_c64");
	UE_LOG(LogRurealTests, Display, TEXT("PIE smoke: timer fired=%d released=%d cancel=%d unregistered=%d."),
		PieTimer.Fired, PieTimer.Released, PieTimer.Canceled, PieTimer.bUnregistered);
	return bWorld && bGame && bPlayer && GetCurrentWorld && !GetCurrentWorld()
		&& PieTimer.Fired == 0 && PieTimer.Released == 1 && PieTimer.bReleasedByCleanup
		&& PieTimer.Canceled == 1 && PieTimer.bUnregistered;
}

void FRsPieLifecycle::Release()
{
	bCapturePieDispatches = false;
	PieDispatches.Reset();
	if (PieTimer.TimerId && PieTimer.World.IsValid())
	{
		if (const auto ClearTimer = ResolvePieBinding<FPieClearTimer>("Bind_UReflection",
			"Bind_UReflection_ClearWorldTimer_v1_bool_object_u64_c64"))
		{
			ClearTimer(PieTimer.World.Get(), PieTimer.TimerId);
		}
	}
	if (PieTimer.Action.IsValid() && PieTimer.Action->IsRegistered())
	{
		PieTimer.Action->Cancel();
	}
	for (auto* Class : {PlayerClass.Get(), GameInstanceClass.Get(), WorldClass.Get()})
	{
		if (Class)
		{
			FSubsystemCollectionBase::DeactivateExternalSubsystem(Class);
		}
	}
	PlayerClass.Reset();
	GameInstanceClass.Reset();
	WorldClass.Reset();
}

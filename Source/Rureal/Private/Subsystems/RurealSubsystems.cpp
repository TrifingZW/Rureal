#include "Subsystems/RurealSubsystems.h"

#include "GameFramework/PlayerController.h"

void URurealEngineSubsystem::Initialize(FSubsystemCollectionBase& Collection)
{
	Super::Initialize(Collection);
	ReceiveInitialize();
}

void URurealEngineSubsystem::Deinitialize()
{
	ReceiveDeinitialize();
	Super::Deinitialize();
}

void URurealEngineSubsystem::Tick(float DeltaTime)
{
	ReceiveTick(DeltaTime);
}

ETickableTickType URurealEngineSubsystem::GetTickableTickType() const
{
	return bIsTickable ? ETickableTickType::Conditional : ETickableTickType::Never;
}

bool URurealEngineSubsystem::IsTickable() const
{
	return bIsTickable && !IsTemplate();
}

TStatId URurealEngineSubsystem::GetStatId() const
{
	RETURN_QUICK_DECLARE_CYCLE_STAT(URurealEngineSubsystem, STATGROUP_Tickables);
}

void URurealGameInstanceSubsystem::Initialize(FSubsystemCollectionBase& Collection)
{
	Super::Initialize(Collection);
	ReceiveInitialize();
}

void URurealGameInstanceSubsystem::Deinitialize()
{
	ReceiveDeinitialize();
	Super::Deinitialize();
}

void URurealGameInstanceSubsystem::Tick(float DeltaTime)
{
	ReceiveTick(DeltaTime);
}

ETickableTickType URurealGameInstanceSubsystem::GetTickableTickType() const
{
	return bIsTickable ? ETickableTickType::Conditional : ETickableTickType::Never;
}

bool URurealGameInstanceSubsystem::IsTickable() const
{
	return bIsTickable && !IsTemplate();
}

TStatId URurealGameInstanceSubsystem::GetStatId() const
{
	RETURN_QUICK_DECLARE_CYCLE_STAT(URurealGameInstanceSubsystem, STATGROUP_Tickables);
}

void URurealLocalPlayerSubsystem::Initialize(FSubsystemCollectionBase& Collection)
{
	Super::Initialize(Collection);
	ReceiveInitialize();
}

void URurealLocalPlayerSubsystem::Deinitialize()
{
	ReceiveDeinitialize();
	Super::Deinitialize();
}

void URurealLocalPlayerSubsystem::Tick(float DeltaTime)
{
	ReceiveTick(DeltaTime);
}

void URurealLocalPlayerSubsystem::PlayerControllerChanged(APlayerController* NewPlayerController)
{
	Super::PlayerControllerChanged(NewPlayerController);
	ReceivePlayerControllerChanged(NewPlayerController);
}

ETickableTickType URurealLocalPlayerSubsystem::GetTickableTickType() const
{
	return bIsTickable ? ETickableTickType::Conditional : ETickableTickType::Never;
}

bool URurealLocalPlayerSubsystem::IsTickable() const
{
	return bIsTickable && !IsTemplate();
}

TStatId URurealLocalPlayerSubsystem::GetStatId() const
{
	RETURN_QUICK_DECLARE_CYCLE_STAT(URurealLocalPlayerSubsystem, STATGROUP_Tickables);
}

void URurealWorldSubsystem::Initialize(FSubsystemCollectionBase& Collection)
{
	Super::Initialize(Collection);
	ReceiveInitialize();
}

void URurealWorldSubsystem::Deinitialize()
{
	ReceiveDeinitialize();
	Super::Deinitialize();
}

void URurealWorldSubsystem::OnWorldBeginPlay(UWorld& InWorld)
{
	Super::OnWorldBeginPlay(InWorld);
	ReceiveWorldBeginPlay();
}

void URurealWorldSubsystem::OnWorldComponentsUpdated(UWorld& World)
{
	Super::OnWorldComponentsUpdated(World);
	ReceiveWorldComponentsUpdated();
}

bool URurealWorldSubsystem::DoesSupportWorldType(const EWorldType::Type WorldType) const
{
	// 脚本世界子系统只随玩法世界（Game/PIE）激活；编辑器世界没有玩法生命周期，
	// 保持其实例存活会阻止模块卸载与热重载。
	return WorldType == EWorldType::Game || WorldType == EWorldType::PIE;
}

void URurealWorldSubsystem::Tick(float DeltaTime)
{
	ReceiveTick(DeltaTime);
}

	ETickableTickType URurealWorldSubsystem::GetTickableTickType() const
	{
		return bIsTickable ? ETickableTickType::Conditional : ETickableTickType::Never;
	}

	bool URurealWorldSubsystem::IsTickable() const
	{
		return bIsTickable && !IsTemplate();
	}

	TStatId URurealWorldSubsystem::GetStatId() const
	{
		RETURN_QUICK_DECLARE_CYCLE_STAT(URurealWorldSubsystem, STATGROUP_Tickables);
	}

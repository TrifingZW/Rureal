#pragma once

#include "CoreMinimal.h"
#include "Subsystems/EngineSubsystem.h"
#include "Subsystems/GameInstanceSubsystem.h"
#include "Subsystems/LocalPlayerSubsystem.h"
#include "Subsystems/WorldSubsystem.h"
#include "Tickable.h"
#include "RurealSubsystems.generated.h"

/**
 * 供 Rust 脚本类派生的引擎子系统基类。
 *
 * 基类把引擎生命周期转发到 Blueprint 事件，脚本类通过 `#[uapi]` 实现
 * `IEngineSubsystem` 即可接收回调。
 */
UCLASS(Blueprintable, BlueprintType, Abstract)
class RUREAL_API URurealEngineSubsystem : public UEngineSubsystem, public FTickableGameObject
{
	GENERATED_BODY()

public:
	virtual void Initialize(FSubsystemCollectionBase& Collection) override;
	virtual void Deinitialize() override;
	virtual void Tick(float DeltaTime) override;
	virtual ETickableTickType GetTickableTickType() const override;
	virtual bool IsTickable() const override;
	virtual TStatId GetStatId() const override;

	/** 是否参与每帧 Tick。 */
	UPROPERTY(EditAnywhere, Category = "Rureal|Subsystem")
	bool bIsTickable = true;

protected:
	UFUNCTION(BlueprintImplementableEvent, meta = (ScriptName = "ReceiveInitialize"))
	void ReceiveInitialize();

	UFUNCTION(BlueprintImplementableEvent, meta = (ScriptName = "ReceiveDeinitialize"))
	void ReceiveDeinitialize();

	UFUNCTION(BlueprintImplementableEvent, meta = (ScriptName = "ReceiveTick"))
	void ReceiveTick(float DeltaSeconds);
};

/** 供 Rust 脚本类派生的 GameInstance 子系统基类。 */
UCLASS(Blueprintable, BlueprintType, Abstract)
class RUREAL_API URurealGameInstanceSubsystem : public UGameInstanceSubsystem, public FTickableGameObject
{
	GENERATED_BODY()

public:
	virtual void Initialize(FSubsystemCollectionBase& Collection) override;
	virtual void Deinitialize() override;
	virtual void Tick(float DeltaTime) override;
	virtual ETickableTickType GetTickableTickType() const override;
	virtual bool IsTickable() const override;
	virtual TStatId GetStatId() const override;

	/** 是否参与每帧 Tick。 */
	UPROPERTY(EditAnywhere, Category = "Rureal|Subsystem")
	bool bIsTickable = true;

protected:
	UFUNCTION(BlueprintImplementableEvent, meta = (ScriptName = "ReceiveInitialize"))
	void ReceiveInitialize();

	UFUNCTION(BlueprintImplementableEvent, meta = (ScriptName = "ReceiveDeinitialize"))
	void ReceiveDeinitialize();

	UFUNCTION(BlueprintImplementableEvent, meta = (ScriptName = "ReceiveTick"))
	void ReceiveTick(float DeltaSeconds);
};

/** 供 Rust 脚本类派生的本地玩家子系统基类。 */
UCLASS(Blueprintable, BlueprintType, Abstract)
class RUREAL_API URurealLocalPlayerSubsystem : public ULocalPlayerSubsystem, public FTickableGameObject
{
	GENERATED_BODY()

public:
	virtual void Initialize(FSubsystemCollectionBase& Collection) override;
	virtual void Deinitialize() override;
	virtual void Tick(float DeltaTime) override;
	virtual void PlayerControllerChanged(APlayerController* NewPlayerController) override;
	virtual ETickableTickType GetTickableTickType() const override;
	virtual bool IsTickable() const override;
	virtual TStatId GetStatId() const override;

	/** 是否参与每帧 Tick。 */
	UPROPERTY(EditAnywhere, Category = "Rureal|Subsystem")
	bool bIsTickable = true;

protected:
	UFUNCTION(BlueprintImplementableEvent, meta = (ScriptName = "ReceiveInitialize"))
	void ReceiveInitialize();

	UFUNCTION(BlueprintImplementableEvent, meta = (ScriptName = "ReceiveDeinitialize"))
	void ReceiveDeinitialize();

	UFUNCTION(BlueprintImplementableEvent, meta = (ScriptName = "ReceiveTick"))
	void ReceiveTick(float DeltaSeconds);

	UFUNCTION(BlueprintImplementableEvent, meta = (ScriptName = "ReceivePlayerControllerChanged"))
	void ReceivePlayerControllerChanged(APlayerController* NewPlayerController);
};

/** 供 Rust 脚本类派生的世界子系统基类。 */
UCLASS(Blueprintable, BlueprintType, Abstract)
class RUREAL_API URurealWorldSubsystem : public UTickableWorldSubsystem
{
	GENERATED_BODY()

public:
	virtual void Initialize(FSubsystemCollectionBase& Collection) override;
	virtual void Deinitialize() override;
	virtual void OnWorldBeginPlay(UWorld& InWorld) override;
	virtual void OnWorldComponentsUpdated(UWorld& World) override;
	virtual bool DoesSupportWorldType(const EWorldType::Type WorldType) const override;
	virtual void Tick(float DeltaTime) override;
	virtual ETickableTickType GetTickableTickType() const override;
	virtual bool IsTickable() const override;
	virtual TStatId GetStatId() const override;

	/** 是否参与每帧 Tick。 */
	UPROPERTY(EditAnywhere, Category = "Rureal|Subsystem")
	bool bIsTickable = true;

protected:
	UFUNCTION(BlueprintImplementableEvent, meta = (ScriptName = "ReceiveInitialize"))
	void ReceiveInitialize();

	UFUNCTION(BlueprintImplementableEvent, meta = (ScriptName = "ReceiveDeinitialize"))
	void ReceiveDeinitialize();

	UFUNCTION(BlueprintImplementableEvent, meta = (ScriptName = "ReceiveTick"))
	void ReceiveTick(float DeltaSeconds);

	UFUNCTION(BlueprintImplementableEvent, meta = (ScriptName = "ReceiveWorldBeginPlay"))
	void ReceiveWorldBeginPlay();

	UFUNCTION(BlueprintImplementableEvent, meta = (ScriptName = "ReceiveWorldComponentsUpdated"))
	void ReceiveWorldComponentsUpdated();
};

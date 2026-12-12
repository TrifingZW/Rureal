#pragma once

#include "CoreMinimal.h"
#include "Engine/CancellableAsyncAction.h"
#include "Kismet/BlueprintAsyncActionBase.h"
#include "RurealAsyncActions.generated.h"

DECLARE_DYNAMIC_MULTICAST_DELEGATE_OneParam(FRurealAsyncFinished, int32, Value);

/** 供 Rust 脚本类派生的 Blueprint 异步动作基类。 */
UCLASS(Blueprintable, BlueprintType, Abstract)
class RUREAL_API URurealAsyncActionBase : public UBlueprintAsyncActionBase
{
	GENERATED_BODY()

public:
	virtual void Activate() override;

	UPROPERTY(BlueprintAssignable)
	FRurealAsyncFinished OnFinished;

protected:
	UFUNCTION(BlueprintImplementableEvent, meta = (ScriptName = "ReceiveActivate"))
	void ReceiveActivate();
};

/** 供 Rust 脚本类派生的可取消异步动作基类。 */
UCLASS(Blueprintable, BlueprintType, Abstract)
class RUREAL_API URurealCancellableAsyncAction : public UCancellableAsyncAction
{
	GENERATED_BODY()

public:
	virtual void Activate() override;
	virtual void Cancel() override;

#if WITH_DEV_AUTOMATION_TESTS
	void RegisterWithGameInstanceForTest(UGameInstance* GameInstance)
	{
		RegisterWithGameInstance(GameInstance);
	}
#endif

protected:
	UFUNCTION(BlueprintImplementableEvent, meta = (ScriptName = "ReceiveActivate"))
	void ReceiveActivate();

	UFUNCTION(BlueprintImplementableEvent, meta = (ScriptName = "ReceiveCancel"))
	void ReceiveCancel();

private:
	bool bHasCancelled = false;

#if WITH_DEV_AUTOMATION_TESTS
	friend class FRsRustDerivedAsyncActionTest;
	friend class FRsRustDerivedAsyncWorldStreamTest;
#endif
};

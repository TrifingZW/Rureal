#pragma once

#include "CoreMinimal.h"
#include "UObject/Object.h"
#include "RurealReplicatedObject.generated.h"

/** 复制对象状态。 */
UENUM(BlueprintType)
enum class ERurealReplicationState : uint8
{
	/** 该对象参与复制。 */
	Replicates,
	/** 该对象不参与复制。 */
	DoNotReplicate,
};

/** 供 Rust 脚本类派生的可复制 UObject 基类。 */
UCLASS(Blueprintable, BlueprintType, Abstract, meta = (DisplayName = "Replicated UObject"))
class RUREAL_API URurealReplicatedObject : public UObject
{
	GENERATED_BODY()

public:
	virtual UWorld* GetWorld() const override;
	virtual void GetLifetimeReplicatedProps(TArray<FLifetimeProperty>& OutLifetimeProps) const override;
	virtual bool IsSupportedForNetworking() const override;
	virtual int32 GetFunctionCallspace(UFunction* Function, FFrame* Stack) override;
	virtual bool CallRemoteFunction(
		UFunction* Function,
		void* Parms,
		struct FOutParmRec* OutParms,
		FFrame* Stack) override;

	/** 标记为垃圾并等待 GC 回收；应在服务器执行。 */
	UFUNCTION(meta = (ScriptMethod))
	void DestroyObject();

	/** 返回拥有该对象的 Actor。 */
	UFUNCTION(meta = (ScriptMethod))
	AActor* GetOwningActor() const;

	/** 该对象是否参与复制。 */
	UPROPERTY(EditAnywhere, Category = "Rureal|Replication")
	ERurealReplicationState ReplicationState = ERurealReplicationState::Replicates;
};

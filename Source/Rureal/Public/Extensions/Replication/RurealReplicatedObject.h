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

	/** 先从所属 Actor/组件的已复制子对象表移除，再标记为垃圾并等待 GC 回收；应在服务器执行。 */
	UFUNCTION(meta = (ScriptMethod))
	void DestroyObject();

	/** 请求所属 Actor 通知远端销毁该已登记子对象，并移除本端登记；仅服务器有效。 */
	UFUNCTION(meta = (ScriptMethod))
	bool DestroyOnRemotePeers();

	/** 请求所属 Actor 通知远端释放对该已登记子对象的所有权，停止后续复制但保留最后状态；仅服务器有效。 */
	UFUNCTION(meta = (ScriptMethod))
	bool TearOffOnRemotePeers();

	/** 返回拥有该对象的 Actor。 */
	UFUNCTION(meta = (ScriptMethod))
	AActor* GetOwningActor() const;

	/** 该对象是否参与复制。 */
	UPROPERTY(EditAnywhere, Category = "Rureal|Replication")
	ERurealReplicationState ReplicationState = ERurealReplicationState::Replicates;
};

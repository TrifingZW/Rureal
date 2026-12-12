#pragma once

#include "CoreMinimal.h"
#include "GameFramework/Actor.h"
#include "RsReplicationActor.generated.h"

/**
 * Rust 的逐实例 Custom 条件适配器。脚本须显式指定 base = "/Script/Rureal.RsReplicationActor"
 * 和 custom_replication。条件作用于整个实例，不得用于按连接筛选接收方。
 */
UCLASS(Abstract, Blueprintable)
class RUREAL_API ARsReplicationActor : public AActor
{
	GENERATED_BODY()

public:
	ARsReplicationActor();

	/** 脚本镜像写入不经过蓝图标脏节点，因此这些槽位需按值轮询。 */
	virtual void GetLifetimeReplicatedProps(TArray<FLifetimeProperty>& OutLifetimeProps) const override;

	/** 首个复制跟踪器创建时即设置条件，防止默认 active 造成首帧泄漏。 */
	virtual void GetReplicatedCustomConditionState(FCustomPropertyConditionState& OutActiveState) const override;

	/** 每次发送前刷新已存在的跟踪器，不覆盖 Actor 本身的复制条件。 */
	virtual void PreReplication(IRepChangedPropertyTracker& ChangedPropertyTracker) override;
};

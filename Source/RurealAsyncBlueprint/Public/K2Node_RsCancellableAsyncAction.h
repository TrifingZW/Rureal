#pragma once

#include "CoreMinimal.h"
#include "K2Node_RsAsyncAction.h"
#include "K2Node_RsCancellableAsyncAction.generated.h"

/** 为可取消 Rust 异步动作生成专用蓝图节点。 */
UCLASS()
class URsK2NodeCancellableAsyncAction : public URsK2NodeAsyncAction
{
	GENERATED_BODY()

public:
	URsK2NodeCancellableAsyncAction();
};

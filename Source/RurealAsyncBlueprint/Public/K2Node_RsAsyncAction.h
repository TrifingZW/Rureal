#pragma once

#include "CoreMinimal.h"
#include "K2Node_BaseAsyncTask.h"
#include "K2Node_RsAsyncAction.generated.h"

class FBlueprintActionDatabaseRegistrar;
class UEdGraph;
class UEdGraphNode;
class UFunction;
class UBlueprintNodeSpawner;

/** 为 Rust 脚本异步动作生成蓝图动作节点。 */
UCLASS()
class URsK2NodeAsyncAction : public UK2Node_BaseAsyncTask
{
	GENERATED_BODY()

public:
	URsK2NodeAsyncAction();

	virtual void GetMenuActions(FBlueprintActionDatabaseRegistrar& ActionRegistrar) const override;
	virtual void ExpandNode(class FKismetCompilerContext& CompilerContext, UEdGraph* SourceGraph) override;

	/** 将工厂函数与返回类绑定到节点。 */
	static void ConfigureNode(UEdGraphNode* NewNode, bool bIsTemplateNode, TWeakObjectPtr<UFunction> Function);
};

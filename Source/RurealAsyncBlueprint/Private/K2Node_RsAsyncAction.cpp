#include "K2Node_RsAsyncAction.h"

#include "Async/RurealAsyncActions.h"
#include "BlueprintActionDatabaseRegistrar.h"
#include "BlueprintFunctionNodeSpawner.h"
#include "BlueprintNodeSpawner.h"
#include "EdGraph/EdGraph.h"
#include "Engine/BlueprintGeneratedClass.h"
#include "K2Node_CallFunction.h"
#include "KismetCompiler.h"
#include "Types/RsClass.h"
#include "UObject/UnrealType.h"

namespace
{
	bool IsFactoryMethod(const UFunction* Function, const UClass* TargetType)
	{
		if (Function == nullptr || TargetType == nullptr)
		{
			return false;
		}
		if (!Function->HasAnyFunctionFlags(FUNC_Static))
		{
			return false;
		}

		const UClass* OwnerClass = Function->GetOwnerClass();
		if (OwnerClass == nullptr || OwnerClass->HasAnyClassFlags(CLASS_Deprecated | CLASS_NewerVersionExists))
		{
			return false;
		}

		const FObjectProperty* ReturnProperty = CastField<FObjectProperty>(Function->GetReturnProperty());
		return ReturnProperty != nullptr
			&& ReturnProperty->PropertyClass != nullptr
			&& ReturnProperty->PropertyClass->IsChildOf(TargetType);
	}
}

URsK2NodeAsyncAction::URsK2NodeAsyncAction()
{
	ProxyActivateFunctionName = GET_FUNCTION_NAME_CHECKED(URurealAsyncActionBase, Activate);
	ProxyFactoryClass = URurealAsyncActionBase::StaticClass();
	ProxyClass = URurealAsyncActionBase::StaticClass();
}

void URsK2NodeAsyncAction::ConfigureNode(
	UEdGraphNode* NewNode,
	bool bIsTemplateNode,
	TWeakObjectPtr<UFunction> Function)
{
	(void)bIsTemplateNode;
	URsK2NodeAsyncAction* AsyncNode = Cast<URsK2NodeAsyncAction>(NewNode);
	if (AsyncNode == nullptr || !Function.IsValid())
	{
		return;
	}

	UFunction* FactoryFunction = Function.Get();
	const FObjectProperty* ReturnProperty = CastFieldChecked<FObjectProperty>(FactoryFunction->GetReturnProperty());
	AsyncNode->ProxyFactoryFunctionName = FactoryFunction->GetFName();
	AsyncNode->ProxyFactoryClass = FactoryFunction->GetOuterUClass();
	AsyncNode->ProxyClass = ReturnProperty->PropertyClass;
}

void URsK2NodeAsyncAction::GetMenuActions(FBlueprintActionDatabaseRegistrar& ActionRegistrar) const
{
	for (TObjectIterator<URsClass> ClassIt; ClassIt; ++ClassIt)
	{
		URsClass* ScriptClass = *ClassIt;
		if (ScriptClass == nullptr
			|| ScriptClass->HasAnyClassFlags(CLASS_Abstract | CLASS_NewerVersionExists)
			|| !ScriptClass->IsChildOf(ProxyFactoryClass))
		{
			continue;
		}

		for (TFieldIterator<UFunction> FunctionIt(ScriptClass, EFieldIteratorFlags::ExcludeSuper); FunctionIt; ++FunctionIt)
		{
			UFunction* Function = *FunctionIt;
			if (!IsFactoryMethod(Function, ScriptClass))
			{
				continue;
			}

			UBlueprintNodeSpawner* Spawner = UBlueprintFunctionNodeSpawner::Create(Function);
			if (Spawner == nullptr)
			{
				continue;
			}

			Spawner->NodeClass = GetClass();
			const TWeakObjectPtr<UFunction> FunctionPtr = MakeWeakObjectPtr(Function);
			Spawner->CustomizeNodeDelegate =
				UBlueprintNodeSpawner::FCustomizeNodeDelegate::CreateStatic(
					&URsK2NodeAsyncAction::ConfigureNode,
					FunctionPtr);
			ActionRegistrar.AddBlueprintAction(ScriptClass, Spawner);
		}
	}
}

void URsK2NodeAsyncAction::ExpandNode(FKismetCompilerContext& CompilerContext, UEdGraph* SourceGraph)
{
	if (ProxyClass == nullptr || ProxyClass->bLayoutChanging)
	{
		// 异步类正在热重载时不要编译节点；重载后会重新生成。
		return;
	}

	Super::ExpandNode(CompilerContext, SourceGraph);
}

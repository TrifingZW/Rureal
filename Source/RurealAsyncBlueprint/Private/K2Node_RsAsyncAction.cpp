#include "K2Node_RsAsyncAction.h"

#include "Async/RurealAsyncActions.h"
#include "BlueprintActionDatabaseRegistrar.h"
#include "BlueprintFunctionNodeSpawner.h"
#include "BlueprintNodeSpawner.h"
#include "EdGraph/EdGraph.h"
#include "EdGraph/EdGraphPin.h"
#include "EdGraphSchema_K2.h"
#include "Engine/BlueprintGeneratedClass.h"
#include "K2Node_Self.h"
#include "Kismet2/CompilerResultsLog.h"
#include "KismetCompiler.h"
#include "Types/RsClass.h"
#include "UObject/UObjectIterator.h"
#include "UObject/UnrealType.h"

namespace
{
	bool IsFactoryMethod(const UFunction* Function, const UClass* TargetType)
	{
		if (!IsValid(Function) || !IsValid(TargetType))
		{
			return false;
		}
		if (!Function->HasAnyFunctionFlags(FUNC_Static) || Function->HasAnyFunctionFlags(FUNC_BlueprintPure))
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
	const FObjectProperty* ReturnProperty = CastField<FObjectProperty>(FactoryFunction->GetReturnProperty());
	if (!ReturnProperty || !ReturnProperty->PropertyClass || !FactoryFunction->HasAnyFunctionFlags(FUNC_Static))
	{
		return;
	}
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
	if (!IsValid(ProxyClass.Get()) || ProxyClass->bLayoutChanging)
	{
		// 异步类正在热重载时不要编译节点；重载后会重新生成。
		return;
	}

	// UE 5.8 的 BaseAsyncTask 仅显式展开接口类型，并对元数据中的参数名使用
	// FindPinChecked。脚本元数据来自外部描述符，错误声明应报告编译错误而非断言。
	const UFunction* Factory = GetFactoryFunction();
	if (!SourceGraph || !IsFactoryMethod(Factory, ProxyClass))
	{
		CompilerContext.MessageLog.Error(TEXT("@@: missing or incompatible async factory; expected a static, impure proxy factory."), this);
		BreakAllNodeLinks();
		return;
	}
	if (Factory->HasMetaData(FBlueprintMetadata::MD_DefaultToSelf))
	{
		const FString& Target = Factory->GetMetaData(FBlueprintMetadata::MD_DefaultToSelf);
		const FName ParamName = Target.Len() < NAME_SIZE ? FName(*Target, FNAME_Find) : NAME_None;
		const FProperty* Param = ParamName.IsNone() ? nullptr : FindFProperty<FProperty>(Factory, ParamName);
		UEdGraphPin* Pin = Param ? FindPin(ParamName, EGPD_Input) : nullptr;
		if (!Param || !Param->HasAnyPropertyFlags(CPF_Parm) || Param->HasAnyPropertyFlags(CPF_ReturnParm)
			|| (Param->HasAnyPropertyFlags(CPF_OutParm) && !Param->HasAnyPropertyFlags(CPF_ConstParm))
			|| !Pin || Pin->bOrphanedPin || Pin->PinType.IsContainer()
			|| (Pin->PinType.PinCategory != UEdGraphSchema_K2::PC_Object && Pin->PinType.PinCategory != UEdGraphSchema_K2::PC_Interface))
		{
			CompilerContext.MessageLog.Error(*FString::Printf(
				TEXT("@@: DefaultToSelf '%s' must name an object or interface input of %s."),
				*Target.Left(NAME_SIZE).Replace(TEXT("@"), TEXT("?")), *Factory->GetName()), this);
			BreakAllNodeLinks();
			return;
		}

		// 只在编译器的图副本上连线；显式连接和指定的对象默认值优先。
		if (Pin->LinkedTo.IsEmpty() && !Pin->DefaultObject && Pin->PinType.PinCategory == UEdGraphSchema_K2::PC_Object)
		{
			UK2Node_Self* Self = CompilerContext.SpawnIntermediateNode<UK2Node_Self>(this, SourceGraph);
			Self->AllocateDefaultPins();
			UEdGraphPin* Output = Self->FindPin(UEdGraphSchema_K2::PN_Self, EGPD_Output);
			if (!Output || !CompilerContext.GetSchema()->TryCreateConnection(Output, Pin))
			{
				CompilerContext.MessageLog.Error(*FString::Printf(
					TEXT("@@: Self is not compatible with DefaultToSelf input '%s'."), *Target), this);
				BreakAllNodeLinks();
				return;
			}
		}
	}
	Super::ExpandNode(CompilerContext, SourceGraph);
}

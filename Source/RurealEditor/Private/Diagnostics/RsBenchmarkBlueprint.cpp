#include "Diagnostics/RsBenchmarkWorkloads.h"
#include "Diagnostics/RsBenchmarkNativeActor.h"

#include "EdGraph/EdGraph.h"
#include "EdGraph/EdGraphPin.h"
#include "EdGraphSchema_K2.h"
#include "Engine/Blueprint.h"
#include "K2Node_FunctionEntry.h"
#include "K2Node_FunctionResult.h"
#include "Kismet2/BlueprintEditorUtils.h"
#include "Kismet2/KismetEditorUtilities.h"
#include "UObject/Package.h"
#include "UObject/StrongObjectPtr.h"

namespace Rureal::Benchmark
{
	namespace
	{
		/** 不调用原生对照或转发到脚本；所有图只有函数入口、数据连线和返回节点。 */
		bool AddGraph(UBlueprint* Blueprint, FName Name, EWorkload Workload)
		{
			UEdGraph* Graph = FBlueprintEditorUtils::CreateNewGraph(
				Blueprint, Name, UEdGraph::StaticClass(), UEdGraphSchema_K2::StaticClass());
			if (!Graph)
			{
				return false;
			}
			if (Workload == EWorkload::Int32Identity || Workload == EWorkload::StringIdentity)
			{
				// 仅从父事件继承签名。自建名为 ReturnValue 的引脚可能只是纯 out。
				FBlueprintEditorUtils::AddFunctionGraph<UClass>(Blueprint, Graph, false, ARsBenchmarkBlueprintBase::StaticClass());
			}
			else
			{
				FBlueprintEditorUtils::AddFunctionGraph<UFunction>(Blueprint, Graph, true, nullptr);
			}

			TArray<UK2Node_FunctionEntry*> Entries;
			TArray<UK2Node_FunctionResult*> Results;
			Graph->GetNodesOfClass(Entries);
			Graph->GetNodesOfClass(Results);
			if (Entries.Num() != 1 || Results.Num() > 1)
			{
				return false;
			}
			UK2Node_FunctionEntry* Entry = Entries[0];
			UK2Node_FunctionResult* Result = Results.IsEmpty() ? nullptr : Results[0];
			if (!Result)
			{
				FGraphNodeCreator<UK2Node_FunctionResult> Creator(*Graph);
				Result = Creator.CreateNode();
				Creator.Finalize();
			}

			const UEdGraphSchema_K2& Schema = *GetDefault<UEdGraphSchema_K2>();
			const auto Connect = [&Schema](UEdGraphPin* From, UEdGraphPin* To)
			{
				return From && To && (From->LinkedTo.Contains(To) || Schema.TryCreateConnection(From, To));
			};
			if (!Connect(Entry->FindPin(UEdGraphSchema_K2::PN_Then), Result->GetExecPin()))
			{
				return false;
			}
			FEdGraphPinType Type;
			switch (Workload)
			{
			case EWorkload::Noop:
				return true;
			case EWorkload::Int32Identity:
				return Connect(Entry->FindPin(TEXT("Value"), EGPD_Output),
					Result->FindPin(UEdGraphSchema_K2::PN_ReturnValue, EGPD_Input));
			case EWorkload::StringIdentity:
				return Connect(Entry->FindPin(TEXT("Value"), EGPD_Output),
					Result->FindPin(UEdGraphSchema_K2::PN_ReturnValue, EGPD_Input));
			case EWorkload::Int32Out:
			{
				Type.PinCategory = UEdGraphSchema_K2::PC_Int;
				UEdGraphPin* Out = Result->CreateUserDefinedPin(TEXT("Value"), Type, EGPD_Input);
				if (!Out)
				{
					return false;
				}
				Schema.TrySetDefaultValue(*Out, FString::FromInt(OutMarker));
				return true;
			}
			case EWorkload::StringOut:
			{
				Type.PinCategory = UEdGraphSchema_K2::PC_String;
				UEdGraphPin* Value = Entry->CreateUserDefinedPin(TEXT("Value"), Type, EGPD_Output);
				return Connect(Value, Result->CreateUserDefinedPin(TEXT("Output"), Type, EGPD_Input));
			}
			default:
				return false;
			}
		}
	}

	UBlueprint* CreateBlueprintFixture()
	{
		UClass* Parent = ARsBenchmarkBlueprintBase::StaticClass();
		const FName Name = MakeUniqueObjectName(GetTransientPackage(), UBlueprint::StaticClass(), TEXT("BP_RurealBenchmark"));
		TStrongObjectPtr<UBlueprint> Blueprint(FKismetEditorUtilities::CreateBlueprint(
			Parent, GetTransientPackage(), Name, BPTYPE_Normal));
		if (!Blueprint.Get()
			|| !AddGraph(Blueprint.Get(), GET_FUNCTION_NAME_CHECKED(ARsBenchmarkBlueprintBase, BenchmarkValue), EWorkload::Int32Identity)
			|| !AddGraph(Blueprint.Get(), GET_FUNCTION_NAME_CHECKED(ARsBenchmarkBlueprintBase, BenchmarkString), EWorkload::StringIdentity)
			|| !AddGraph(Blueprint.Get(), GET_FUNCTION_NAME_CHECKED(ARsBenchmarkNativeActor, BenchmarkNoop), EWorkload::Noop)
			|| !AddGraph(Blueprint.Get(), GET_FUNCTION_NAME_CHECKED(ARsBenchmarkNativeActor, WriteOutI32), EWorkload::Int32Out)
			|| !AddGraph(Blueprint.Get(), GET_FUNCTION_NAME_CHECKED(ARsBenchmarkNativeActor, BenchmarkStringOut), EWorkload::StringOut))
		{
			return nullptr;
		}
		FKismetEditorUtilities::CompileBlueprint(Blueprint.Get());
		return Blueprint->Status != BS_Error && Blueprint->GeneratedClass ? Blueprint.Get() : nullptr;
	}
}

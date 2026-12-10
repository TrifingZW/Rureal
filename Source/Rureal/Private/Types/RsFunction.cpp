#include "Types/RsFunction.h"
#include "Runtime/RsObjectId.h"

#include "Binds/RsScriptAccess.h"
#include "Internal/RsRuntimeInternal.h"
#include "Internal/RsRuntimeAccess.h"
#include "Runtime/RsRuntimeHost.h"
#include "Rureal.h"

#include "Blueprint/BlueprintExceptionInfo.h"
#include "HAL/UnrealMemory.h"
#include "UObject/Script.h"
#include "UObject/CoreNet.h"
#include "UObject/Stack.h"
#include "UObject/UnrealType.h"

using Rureal::Internal::ClearPendingScriptException;
using Rureal::Internal::ConsumePendingScriptException;

namespace
{
	enum class EUeParamDirection : uint8
	{
		Direction_in,
		Direction_out,
		Direction_inout,
		Direction_const_ref,
	};

	// The UHT exporter and Rust snapshot parser include this same table, so every
	// reverse path classifies the eight Out/Reference/Const combinations identically.
	constexpr EUeParamDirection GetReverseParamDirection(bool bOut, bool bReference, bool bConst)
	{
		constexpr EUeParamDirection Directions[] = {
#define RUREAL_UE_PARAM_DIRECTION(Index, Name) EUeParamDirection::Direction_##Name,
#include "../../../../Rust/crates/rureal-sys/ue_param_directions.inl"
#undef RUREAL_UE_PARAM_DIRECTION
		};
		static_assert(UE_ARRAY_COUNT(Directions) == 8);
		return Directions[(bOut ? 1 : 0) | (bReference ? 2 : 0) | (bConst ? 4 : 0)];
	}
}

void URsFunction::Bind()
{
	SetNativeFunc(NumParms == 0 ? &URsFunction::InvokeRust : &URsFunction::InvokeRust_Params);
	#if UE_BLUEPRINT_EVENTGRAPH_FASTCALLS
	EventGraphFunction = nullptr;
	EventGraphCallOffset = INDEX_NONE;
	#endif
}

void URsFunction::InvokeRust(UObject* ObjectToInvokeOn, FFrame& Stack, RESULT_DECL)
{
	// 蓝图调用时参数流以 EX_EndFunctionParms 结束；原生跳板必须消费它。
	if (Stack.Code != nullptr)
	{
		++Stack.Code;
	}
	DispatchRust(ObjectToInvokeOn, Stack, Stack.Locals, static_cast<uint8*>(Z_Param__Result));
}

void URsFunction::InvokeRust_Params(UObject* ObjectToInvokeOn, FFrame& Stack, RESULT_DECL)
{
	URsFunction* Function = Cast<URsFunction>(Stack.CurrentNativeFunction);
	if (Function == nullptr)
	{
		return;
	}
	struct FOutgoingParameter
	{
		FProperty* Property;
		uint8* CallerStorage;
	};

	TArray<FOutgoingParameter, TInlineAllocator<8>> Outgoing;
	uint8* const CallerLocals = Stack.Locals;
	const bool bCalledFromBlueprint = Stack.Code != nullptr;
	if (!bCalledFromBlueprint && CallerLocals == nullptr)
	{
		return;
	}

	// Always marshal into UE-initialized storage. In a native call the original
	// locals can also be the caller's output buffer, so they cannot be scratch space.
	const int32 ParamsSize = FMath::Max<int32>(1, Function->PropertiesSize);
	const int32 ParamsAlignment = FMath::Max<int32>(1, Function->GetMinAlignment());
	uint8* const ArgumentBuffer = static_cast<uint8*>(FMemory::Malloc(ParamsSize, ParamsAlignment));
	FMemory::Memzero(ArgumentBuffer, ParamsSize);
	Function->InitializeStruct(ArgumentBuffer);

	for (TFieldIterator<FProperty> It(Function, EFieldIteratorFlags::ExcludeSuper); It; ++It)
	{
		FProperty* Parameter = *It;
		if (!Parameter->HasAnyPropertyFlags(CPF_Parm) || Parameter->HasAnyPropertyFlags(CPF_ReturnParm))
		{
			continue;
		}

		uint8* const LocalValue = Parameter->ContainerPtrToValuePtr<uint8>(ArgumentBuffer);
		const bool bOut = Parameter->HasAnyPropertyFlags(CPF_OutParm);
		const bool bReference = Parameter->HasAnyPropertyFlags(CPF_ReferenceParm);
		const bool bConst = Parameter->HasAnyPropertyFlags(CPF_ConstParm);
		// K2 stepping and native write-back both follow the shared logical direction
		// instead of combining the raw Out/Reference/Const flags independently.
		const EUeParamDirection Direction = GetReverseParamDirection(bOut, bReference, bConst);
		const bool bPureOut = Direction == EUeParamDirection::Direction_out;
		const bool bReferenceInput = Direction == EUeParamDirection::Direction_inout
			|| Direction == EUeParamDirection::Direction_const_ref;
		// Only a non-const OutParm writes back; a const_ref or a ReferenceParm-only
		// slot never publishes the staging value, even when it was used as an input.
		const bool bWriteBack = bOut && Direction != EUeParamDirection::Direction_const_ref;
		uint8* CallerStorage = nullptr;
		if (bCalledFromBlueprint)
		{
			Stack.MostRecentPropertyAddress = nullptr;
			Stack.MostRecentPropertyContainer = nullptr;
			if (bPureOut)
			{
				// The K2 VM evaluates out arguments with a null destination; copying the
				// caller's old value into staging would leak input into a pure out slot.
				Stack.Step(Stack.Object, nullptr);
			}
			else
			{
				Stack.StepCompiledIn(LocalValue, Parameter->GetClass());
			}
			CallerStorage = Stack.MostRecentPropertyAddress;
			if (bReferenceInput && CallerStorage != nullptr && CallerStorage != LocalValue)
			{
				Parameter->CopyCompleteValue(LocalValue, CallerStorage);
			}
		}
		else
		{
			CallerStorage = Parameter->ContainerPtrToValuePtr<uint8>(CallerLocals);
			if (bOut)
			{
				for (FOutParmRec* Out = Stack.OutParms; Out != nullptr; Out = Out->NextOutParm)
				{
					if (Out->Property == Parameter && Out->PropAddr != nullptr)
					{
						CallerStorage = Out->PropAddr;
						break;
					}
				}
			}
			// Logical direction controls copy-in; storage routing and write-back eligibility
			// still follow the actual OutParm/const flags.
			if (!bPureOut)
			{
				Parameter->CopyCompleteValue(LocalValue, CallerStorage);
			}
		}

		if (bWriteBack && CallerStorage != nullptr && CallerStorage != LocalValue)
		{
			Outgoing.Add({Parameter, CallerStorage});
		}
	}

	if (bCalledFromBlueprint)
	{
		// P_FINISH: resume execution at the opcode after the argument list.
		++Stack.Code;
	}

	FProperty* const ReturnProperty = Function->GetReturnProperty();
	uint8* const LocalReturn = ReturnProperty != nullptr
		? ReturnProperty->ContainerPtrToValuePtr<uint8>(ArgumentBuffer)
		: nullptr;
	Stack.Locals = ArgumentBuffer;
	// A Rust body can reinstance classes, recompile blueprints, run GC or change the
	// module lifecycle. The Rust thunk also rejects its own writeback, but the host
	// must not publish stale staging into caller storage if the generation moved.
	const uint64 ReflectionGeneration = Rureal::Script::GetReflectionGeneration();
	const bool bSucceeded = DispatchRust(ObjectToInvokeOn, Stack, ArgumentBuffer, LocalReturn);
	Stack.Locals = CallerLocals;
	if (bSucceeded && ReflectionGeneration == Rureal::Script::GetReflectionGeneration())
	{
		for (const FOutgoingParameter& Output : Outgoing)
		{
			Output.Property->CopyCompleteValue(Output.CallerStorage, Output.Property->ContainerPtrToValuePtr<uint8>(ArgumentBuffer));
		}
		if (LocalReturn != nullptr && Z_Param__Result != nullptr)
		{
			ReturnProperty->CopyCompleteValue(Z_Param__Result, LocalReturn);
		}
	}
	else if (bSucceeded)
	{
		UE_LOG(LogRureal, Verbose,
			TEXT("URsFunction thunk '%s': skipped writeback after in-flight reflection invalidation."),
			*Function->GetName());
	}
	Function->DestroyStruct(ArgumentBuffer);
	FMemory::Free(ArgumentBuffer);
}

bool URsFunction::DispatchRust(UObject* ObjectToInvokeOn, FFrame& Stack, uint8* Params, uint8* ReturnAddress)
{
	URsFunction* Function = Cast<URsFunction>(Stack.CurrentNativeFunction);
	if (Function == nullptr)
	{
		Function = Cast<URsFunction>(Stack.Node);
	}
	if (Function->RustBinding == nullptr || Function->RustBinding->Invoke == nullptr)
	{
		return false;
	}

	const bool bStaticFunction = (Function->FunctionFlags & FUNC_Static) != 0;
	if (ObjectToInvokeOn == nullptr && !bStaticFunction)
	{
		return false;
	}

	FRsRustFunctionBinding& Binding = *Function->RustBinding;
	if (Binding.ParamOffsets.Contains(-1))
	{
		UE_LOG(LogRureal, Error, TEXT("URsFunction thunk '%s': unresolved parameter offset in Rust frame."), *Function->GetName());
		return false;
	}

	UE_LOG(LogRureal, Verbose, TEXT("URsFunction thunk: %s on %s"),
		*Function->GetName(),
		ObjectToInvokeOn != nullptr ? *ObjectToInvokeOn->GetName() : TEXT("<static>"));

	Rureal::Interop::FRsScriptCallContext Context;
	Context.Params = Params;
	Context.ParamOffsets = Binding.ParamOffsets.GetData();
	Context.ReturnAddress = ReturnAddress;
	Context.Function = Function;

	if (FRurealRuntimeHost* Host = RsGetRuntimeHost())
	{
		if (ObjectToInvokeOn != nullptr)
		{
			Host->EnsureScriptDelegates(ObjectToInvokeOn);
		}
	}

	ClearPendingScriptException();
	const uint64 ObjectId = ObjectToInvokeOn != nullptr
		? Rureal::Interop::MakeObjectId(ObjectToInvokeOn)
		: 0;

	if ((Function->FunctionFlags & FUNC_NetValidate) != 0 && Binding.Validate != nullptr)
	{
		const int32 Validated = Binding.Validate(ObjectId, &Context);
		if (Validated != 0)
		{
			const FString Reason = FString::Printf(
				TEXT("Rureal RPC '%s' failed validation."),
				*Function->GetName());
			RPC_ValidateFailed(*Reason);
			return false;
		}
	}

	const int32 Result = Binding.Invoke(ObjectId, &Context);
	if (Result == 0)
	{
		++Binding.InvokeCount;
		return true;
	}

	FString ExceptionMessage;
	if (!ConsumePendingScriptException(ExceptionMessage))
	{
		ExceptionMessage = FString::Printf(
			TEXT("Rust script function '%s' failed with code %d."),
			*Function->GetName(),
			Result);
	}

	const FBlueprintExceptionInfo ExceptionInfo(
		EBlueprintExceptionType::UserRaisedError,
		FText::FromString(ExceptionMessage));
	UObject* ExceptionTarget = ObjectToInvokeOn;
	if (ExceptionTarget == nullptr && Function->GetOwnerClass() != nullptr)
	{
		ExceptionTarget = Function->GetOwnerClass()->GetDefaultObject();
	}
	if (ExceptionTarget != nullptr)
	{
		FBlueprintCoreDelegates::ThrowScriptException(ExceptionTarget, Stack, ExceptionInfo);
	}
	return false;
}

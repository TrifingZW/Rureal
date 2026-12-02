#include "Types/RsFunction.h"
#include "Runtime/RsObjectId.h"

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

void URsFunction::Bind()
{
	SetNativeFunc(NumParms == 0 ? &URsFunction::InvokeRust : &URsFunction::InvokeRust_Params);
}

void URsFunction::InvokeRust(UObject* ObjectToInvokeOn, FFrame& Stack, RESULT_DECL)
{
	DispatchRust(ObjectToInvokeOn, Stack, Stack.Locals, static_cast<uint8*>(Z_Param__Result));
}

void URsFunction::InvokeRust_Params(UObject* ObjectToInvokeOn, FFrame& Stack, RESULT_DECL)
{
	URsFunction* Function = Cast<URsFunction>(Stack.Node);
	if (Function == nullptr || Function->RustBinding == nullptr || Function->RustBinding->Invoke == nullptr)
	{
		return;
	}

	FOutParmRec* OutParameters = nullptr;
	FOutParmRec** LastOut = &OutParameters;
	uint8* ArgumentBuffer = Stack.Locals;
	uint8* LocalsCache = Stack.Locals;
	const bool bCalledFromBlueprint = Stack.Code != nullptr;

	if (bCalledFromBlueprint)
	{
		ArgumentBuffer = static_cast<uint8*>(FMemory_Alloca(FMath::Max<int32>(1, Function->GetStructureSize())));
		Function->InitializeStruct(ArgumentBuffer);

		for (TFieldIterator<FProperty> It(Function, EFieldIteratorFlags::ExcludeSuper); It; ++It)
		{
			FProperty* Parameter = *It;
			if ((Parameter->PropertyFlags & CPF_Parm) == 0)
			{
				continue;
			}

			const EPropertyFlags ParameterFlags = Parameter->PropertyFlags;
			if (ParameterFlags & CPF_ReturnParm)
			{
				continue;
			}

			Stack.MostRecentPropertyAddress = nullptr;
			Stack.MostRecentPropertyContainer = nullptr;

			uint8* LocalValue = Parameter->ContainerPtrToValuePtr<uint8>(ArgumentBuffer);
			Stack.StepCompiledIn(LocalValue, Parameter->GetClass());

			uint8* ValueAddress = LocalValue;
			if ((ParameterFlags & CPF_OutParm) != 0 && Stack.MostRecentPropertyAddress != nullptr)
			{
				ValueAddress = Stack.MostRecentPropertyAddress;
			}

			constexpr EPropertyFlags RelevantFlags = CPF_Parm | CPF_ReturnParm | CPF_OutParm | CPF_ConstParm;
			constexpr EPropertyFlags WantedFlags = CPF_Parm | CPF_OutParm;
			if ((ParameterFlags & RelevantFlags) == WantedFlags)
			{
				FOutParmRec* OutParameter = static_cast<FOutParmRec*>(FMemory_Alloca(sizeof(FOutParmRec)));
				OutParameter->Property = Parameter;
				OutParameter->PropAddr = ValueAddress;
				OutParameter->NextOutParm = nullptr;
				*LastOut = OutParameter;
				LastOut = &OutParameter->NextOutParm;
			}

			if (ValueAddress != LocalValue)
			{
				Parameter->CopyCompleteValue(LocalValue, ValueAddress);
			}
		}

		Stack.Locals = ArgumentBuffer;
	}
	else
	{
		OutParameters = Stack.OutParms;
		if (ArgumentBuffer == nullptr)
		{
			return;
		}

		constexpr EPropertyFlags PlainValueFlags = CPF_IsPlainOldData | CPF_NoDestructor;
		for (FOutParmRec* OutParameter = OutParameters; OutParameter != nullptr; OutParameter = OutParameter->NextOutParm)
		{
			FProperty* Property = OutParameter->Property;
			if (Property->HasAnyPropertyFlags(CPF_ReturnParm | CPF_ConstParm) || Property->HasAllPropertyFlags(PlainValueFlags))
			{
				continue;
			}

			if (Property->IsA<FObjectProperty>()
				&& Property->HasAnyPropertyFlags(CPF_NoDestructor)
				&& !Property->HasAnyPropertyFlags(CPF_TObjectPtr))
			{
				continue;
			}

			uint8* LocalValue = Property->ContainerPtrToValuePtr<uint8>(ArgumentBuffer);
			if (OutParameter->PropAddr != LocalValue)
			{
				Property->InitializeValue(LocalValue);
				if (Property->HasAnyPropertyFlags(CPF_ReferenceParm))
				{
					Property->CopyCompleteValue(LocalValue, OutParameter->PropAddr);
				}
			}
		}
	}

	DispatchRust(ObjectToInvokeOn, Stack, ArgumentBuffer, static_cast<uint8*>(Z_Param__Result));

	for (FOutParmRec* OutParameter = OutParameters; OutParameter != nullptr; OutParameter = OutParameter->NextOutParm)
	{
		if (OutParameter->Property->HasAnyPropertyFlags(CPF_ReturnParm | CPF_ConstParm))
		{
			continue;
		}

		uint8* ValueAddress = OutParameter->Property->ContainerPtrToValuePtr<uint8>(ArgumentBuffer);
		if (OutParameter->PropAddr != ValueAddress)
		{
			OutParameter->Property->CopyCompleteValue(OutParameter->PropAddr, ValueAddress);
			if (!bCalledFromBlueprint)
			{
				OutParameter->Property->DestroyValue(ValueAddress);
			}
		}
	}

	if (bCalledFromBlueprint)
	{
		Function->DestroyStruct(ArgumentBuffer);
	}

	Stack.Locals = LocalsCache;
}

void URsFunction::DispatchRust(UObject* ObjectToInvokeOn, FFrame& Stack, uint8* Params, uint8* ReturnAddress)
{
	URsFunction* Function = Cast<URsFunction>(Stack.Node);
	if (Function == nullptr || Function->RustBinding == nullptr || Function->RustBinding->Invoke == nullptr)
	{
		return;
	}

	const bool bStaticFunction = (Function->FunctionFlags & FUNC_Static) != 0;
	if (ObjectToInvokeOn == nullptr && !bStaticFunction)
	{
		return;
	}

	FRsRustFunctionBinding& Binding = *Function->RustBinding;
	++Binding.InvokeCount;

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
			return;
		}
	}

	const int32 Result = Binding.Invoke(ObjectId, &Context);
	if (Result == 0)
	{
		return;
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
}

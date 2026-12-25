#include "Types/RsFunction.h"
#include "Runtime/RsObjectId.h"
#include "Types/RsClass.h"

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

#include "Misc/ScopeExit.h"

using Rureal::Internal::ConsumePendingScriptException;


namespace
{
	// ProcessEvent 不返回跳板结果。嵌套的显式 Super 调用只允许当前声明、当前
	// 接收者消费结果，不以计数器变化或实际接收者的最派生类猜测调用目标。
	struct FRsActiveDispatch
	{
		TWeakObjectPtr<UObject> Receiver;
		TWeakObjectPtr<URsFunction> Declaration;
		URsFunction* AwaitedParent = nullptr;
		bool bParentSucceeded = false;
	};
	thread_local FRsActiveDispatch* ActiveRustDispatch = nullptr;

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

bool URsFunction::MatchesReflectedSignature(const UFunction* Signature, const UFunction* Target)
{
	if (!IsValid(Signature) || !IsValid(Target) || Signature->NumParms != Target->NumParms
		|| Signature->ParmsSize != Target->ParmsSize || !Signature->IsSignatureCompatibleWith(Target))
	{
		return false;
	}
	// 委托签名函数共享同一参数帧，但没有可分派的函数体；绑定或覆盖它会再次进入
	// 委托声明本身，因此任何目标匹配都必须排除它，而不只依赖各调用点的准入集合。
	if (Target->HasAnyFunctionFlags(FUNC_Delegate | FUNC_MulticastDelegate))
	{
		return false;
	}
	// UE 的一般兼容性允许忽略部分标记。这里共享同一参数帧，必须额外核对
	// 返回、纯 out、inout 和 const ref 的方向以及实际偏移，不比较参数名称。
	constexpr EPropertyFlags Direction = CPF_ReturnParm | CPF_OutParm | CPF_ReferenceParm | CPF_ConstParm;
	TFieldIterator<FProperty> Expected(Signature, EFieldIteratorFlags::ExcludeSuper);
	TFieldIterator<FProperty> Actual(Target, EFieldIteratorFlags::ExcludeSuper);
	for (int32 Index = 0; Index < Signature->NumParms; ++Index, ++Expected, ++Actual)
	{
		if (!Expected || !Actual || !Expected->HasAnyPropertyFlags(CPF_Parm) || !Actual->HasAnyPropertyFlags(CPF_Parm)
			|| (Expected->PropertyFlags & Direction) != (Actual->PropertyFlags & Direction)
			|| Expected->ArrayDim != Actual->ArrayDim || Expected->GetSize() != Actual->GetSize()
			|| Expected->GetOffset_ForInternal() != Actual->GetOffset_ForInternal() || !Expected->SameType(*Actual))
		{
			return false;
		}
		if (const FBoolProperty* ExpectedBool = CastField<FBoolProperty>(*Expected))
		{
			const FBoolProperty* ActualBool = CastField<FBoolProperty>(*Actual);
			// 脚本调用只支持原生 bool；位域即使字节偏移一致也未必是同一个位。
			if (!ExpectedBool->IsNativeBool() || ActualBool == nullptr || !ActualBool->IsNativeBool())
			{
				return false;
			}
		}
	}
	return true;
}

bool URsFunction::InvokeParentById(uint64 ObjectId, const ANSICHAR* FunctionName)
{
	if (!IsInGameThread() || ObjectId == 0 || FunctionName == nullptr || FunctionName[0] == '\0'
		|| ActiveRustDispatch == nullptr || !ActiveRustDispatch->Receiver.IsValid()
		|| Rureal::Interop::MakeObjectId(ActiveRustDispatch->Receiver.Get()) != ObjectId)
	{
		return false;
	}
	return InvokeParent(ActiveRustDispatch->Receiver.Get(), FName(UTF8_TO_TCHAR(FunctionName), FNAME_Find));
}

bool URsFunction::InvokeParent(UObject* Receiver, FName FunctionName)
{
	FRsActiveDispatch* Current = ActiveRustDispatch;
	FRurealRuntimeHost* Host = IsInGameThread() ? RsGetRuntimeHost() : nullptr;
	if (Host == nullptr || Current == nullptr || Current->Receiver.Get() != Receiver || Receiver == nullptr
		|| !Current->Declaration.IsValid() || FunctionName.IsNone() || Current->Declaration->HasAnyFunctionFlags(FUNC_Static)
		|| !Host->CanDispatchScriptFunction(Current->Declaration.Get(), Receiver))
	{
		return false;
	}
	// 始终从当前跳板的声明类向上查找；同名目标只能是已记录的 Super，
	// 不能借同名更远祖先或重新从最派生接收者开始绕过覆盖关系。
	UClass* Owner = Current->Declaration->GetOwnerClass();
	UClass* Super = Owner != nullptr ? Owner->GetSuperClass() : nullptr;
	if (Super == nullptr)
	{
		return false;
	}
	UFunction* Parent = Super->FindFunctionByName(FunctionName);
	// 网络与委托标志位彼此独立：只检查 FUNC_Net/FUNC_Delegate 会放过
	// NetServer、NetClient、NetMulticast、NetReliable、NetValidate 以及多播委托签名。
	// 这里与 CompileScriptClass 的准入集合保持一致，确保无参入口不会成为
	// 绕过完整调用帧或 RPC/委托路径的通道。
	constexpr EFunctionFlags RejectedTargetFlags = FUNC_Static | FUNC_Private | FUNC_Delegate | FUNC_MulticastDelegate
		| FUNC_Net | FUNC_NetServer | FUNC_NetClient | FUNC_NetMulticast
		| FUNC_NetReliable | FUNC_NetValidate | FUNC_NetRequest | FUNC_NetResponse;
	if (!IsValid(Parent) || Parent->NumParms != 0 || Parent->ParmsSize != 0
		|| Parent->HasAnyFunctionFlags(RejectedTargetFlags)
		|| !Parent->HasAnyFunctionFlags(FUNC_Native) || Parent->GetOwnerClass() == nullptr
		|| !Receiver->IsA(Parent->GetOwnerClass())
		|| (FunctionName == Current->Declaration->GetFName() && Parent != Current->Declaration->GetSuperFunction()))
	{
		return false;
	}
	URsFunction* ScriptParent = Cast<URsFunction>(Parent);
	if (ScriptParent == nullptr)
	{
		// 这里只允许已反射的显式原生事件桥；不能把普通 C++ 虚函数当成脚本父方法。
		if (!Parent->HasAnyFunctionFlags(FUNC_BlueprintEvent))
		{
			return false;
		}
		Receiver->ProcessEvent(Parent, nullptr);
		return Current->Receiver.IsValid() && Current->Declaration.IsValid();
	}
	if (!Host->CanDispatchScriptFunction(ScriptParent, Receiver))
	{
		return false;
	}
	TGuardValue<URsFunction*> Awaited(Current->AwaitedParent, ScriptParent);
	TGuardValue<bool> Result(Current->bParentSucceeded, false);
	Receiver->ProcessEvent(ScriptParent, nullptr);
	return Current->bParentSucceeded && Current->Receiver.IsValid() && Current->Declaration.IsValid();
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
	bool bSucceeded = false;
	ON_SCOPE_EXIT
	{
		if (!bSucceeded)
		{
			Rureal::Internal::ReportScriptFailure();
		}
	};
	if (!IsInGameThread())
	{
		return false;
	}
	URsFunction* Function = Stack.CurrentNativeFunction != nullptr
		? Cast<URsFunction>(Stack.CurrentNativeFunction) : Cast<URsFunction>(Stack.Node);
	if (!IsValid(Function) || Function->RustBinding == nullptr || !IsValid(Function->GetOwnerClass()))
	{
		return false;
	}
	const bool bStaticFunction = Function->HasAnyFunctionFlags(FUNC_Static);
	const bool bManaged = Cast<URsClass>(Function->GetOwnerClass()) != nullptr;
	FRurealRuntimeHost* Host = RsGetRuntimeHost();
	if ((!bStaticFunction && (!IsValid(ObjectToInvokeOn) || !ObjectToInvokeOn->IsA(Function->GetOwnerClass())))
		|| (ObjectToInvokeOn != nullptr && !IsValid(ObjectToInvokeOn))
		|| (bManaged && (Host == nullptr || !Host->CanDispatchScriptFunction(Function, ObjectToInvokeOn)))
		|| Function->RustBinding->Invoke == nullptr)
	{
		return false;
	}
	// 包含直接注册的原生桥和校验阶段，不仅依靠 Rust 函数内部的 CallGuard。
	TOptional<TGuardValue<bool>> Transition;
	if (Host != nullptr)
	{
		Transition.Emplace(Host->bLifecycleTransition, true);
	}
	FRsActiveDispatch* Caller = ActiveRustDispatch;
	FRsActiveDispatch Current{TWeakObjectPtr<UObject>(ObjectToInvokeOn), TWeakObjectPtr<URsFunction>(Function)};
	TGuardValue<FRsActiveDispatch*> Scope(ActiveRustDispatch, &Current);

	FRsRustFunctionBinding& Binding = *Function->RustBinding;
	if (Binding.ParamOffsets.Contains(-1))
	{
		UE_LOG(LogRureal, Error, TEXT("URsFunction thunk '%s': unresolved parameter offset in Rust frame."), *Function->GetName());
		return false;
	}

	UE_LOG(LogRureal, Verbose, TEXT("URsFunction thunk: %s on %s"),
		*Function->GetName(),
		ObjectToInvokeOn != nullptr ? *ObjectToInvokeOn->GetName() : TEXT("<static>"));

	Rureal::Interop::FRsScriptCallContext Context{};
	Context.Params = Params;
	Context.ParamOffsets = Binding.ParamOffsets.GetData();
	Context.ReturnAddress = ReturnAddress;
	Context.Function = Function;

	if (bManaged && !bStaticFunction)
	{
		Host->BindDeclaredScriptDelegates(ObjectToInvokeOn);
	}

	const uint64 ExceptionToken = Rureal::Internal::BeginPendingScriptExceptionScope();
	ON_SCOPE_EXIT { Rureal::Internal::EndPendingScriptExceptionScope(ExceptionToken); };
	const uint64 ObjectId = ObjectToInvokeOn != nullptr
		? Rureal::Interop::MakeObjectId(ObjectToInvokeOn)
		: 0;

	const auto StillCallable = [&]()
	{
		return Current.Declaration.IsValid() && Function->RustBinding == &Binding
			&& (ObjectToInvokeOn == nullptr || Current.Receiver.IsValid())
			&& (!bManaged || Host->CanDispatchScriptFunction(Function, ObjectToInvokeOn));
	};
	if (Function->HasAnyFunctionFlags(FUNC_NetValidate))
	{
		const uint64 Generation = Rureal::Script::GetReflectionGeneration();
		if (Binding.Validate == nullptr)
		{
			return false;
		}
		const int32 Validated = Binding.Validate(ObjectId, &Context);
		if (!StillCallable() || Generation != Rureal::Script::GetReflectionGeneration())
		{
			return false;
		}
		if (Validated != 0)
		{
			// UE stores the pointer, not a copy. Use process-lifetime storage so
			// the published diagnostic never points at a reallocated FString buffer.
			static TCHAR LastRpcFailureReason[512] = {};
			const FString Message = FString::Printf(
				TEXT("Rureal RPC '%s' failed validation."),
				*Function->GetName());
			FCString::Strncpy(LastRpcFailureReason, *Message, UE_ARRAY_COUNT(LastRpcFailureReason));
			LastRpcFailureReason[UE_ARRAY_COUNT(LastRpcFailureReason) - 1] = TEXT('\0');
			RPC_ValidateFailed(LastRpcFailureReason);
			return false;
		}
	}

	const int32 Result = Binding.Invoke(ObjectId, &Context);
	if (!StillCallable())
	{
		return false;
	}
	if (Result == 0)
	{
		++Binding.InvokeCount;
		if (Caller != nullptr && Caller->Receiver.Get() == ObjectToInvokeOn && Caller->AwaitedParent == Function)
		{
			Caller->bParentSucceeded = true;
		}
		bSucceeded = true;
		return true;
	}

	FString ExceptionMessage;
	if (!ConsumePendingScriptException(ExceptionToken, ExceptionMessage, /*bIncludeUnscoped=*/true))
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
	if (ExceptionTarget != nullptr && !Rureal::Internal::HasScriptFailureScope())
	{
		FBlueprintCoreDelegates::ThrowScriptException(ExceptionTarget, Stack, ExceptionInfo);
	}
	return false;
}

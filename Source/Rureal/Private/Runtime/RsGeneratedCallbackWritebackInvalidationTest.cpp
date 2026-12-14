#include "Misc/AutomationTest.h"

#if WITH_DEV_AUTOMATION_TESTS && WITH_EDITOR

#include "Binds/RsScriptAccess.h"
#include "Components/SceneComponent.h"
#include "Types/RsFunction.h"
#include "UObject/Script.h"
#include "UObject/StructOnScope.h"
#include "UObject/UnrealType.h"

namespace
{
	constexpr int32 WritebackCallerOutput = -31;
	constexpr int32 WritebackCallerReturn = -47;
	constexpr int32 RustOutput = 101;
	constexpr int32 RustReturn = 102;

	struct FWritebackProbe
	{
		bool bInvalidate = false;
		int32 BodyCalls = 0;
	};

	FWritebackProbe* ActiveWritebackProbe = nullptr;

	/**
	 * Stand-in for a generated Rust thunk: it stages its result in the host frame,
	 * optionally retires that frame by advancing the reflection generation, and
	 * reports success like a normal invocation.
	 */
	int32 InvokeWritebackProbe(uint64, const Rureal::Interop::FRsScriptCallContext* Context)
	{
		FWritebackProbe& Probe = *ActiveWritebackProbe;
		++Probe.BodyCalls;
		*reinterpret_cast<int32*>(Context->Params + Context->ParamOffsets[0]) = RustOutput;
		*reinterpret_cast<int32*>(Context->ReturnAddress) = RustReturn;
		if (Probe.bInvalidate)
		{
			Rureal::Script::BumpReflectionGeneration();
		}
		return 0;
	}
}

IMPLEMENT_SIMPLE_AUTOMATION_TEST(FRsGeneratedCallbackWritebackInvalidationTest,
	"Rureal.Interop.GeneratedCallbackWritebackInvalidation",
	EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

bool FRsGeneratedCallbackWritebackInvalidationTest::RunTest(const FString& Parameters)
{
	(void)Parameters;
	if (!TestTrue(TEXT("Generated callback writeback runs on the game thread"), IsInGameThread()))
	{
		return false;
	}

	USceneComponent* Receiver = NewObject<USceneComponent>();
	UClass* OwnerClass = Receiver->GetClass();
	const FName FunctionName = MakeUniqueObjectName(
		OwnerClass, URsFunction::StaticClass(), TEXT("GeneratedCallbackWritebackProbe"));
	URsFunction* Function = NewObject<URsFunction>(OwnerClass, FunctionName, RF_Transient);
	Function->FunctionFlags = FUNC_Native | FUNC_Public | FUNC_HasOutParms;

	auto* Return = new FIntProperty(Function, TEXT("ReturnValue"));
	Return->SetPropertyFlags(CPF_Parm | CPF_OutParm | CPF_ReturnParm);
	Function->AddCppProperty(Return);
	auto* Output = new FIntProperty(Function, TEXT("Output"));
	Output->SetPropertyFlags(CPF_Parm | CPF_OutParm);
	Function->AddCppProperty(Output);
	Function->StaticLink(true);
	Function->Bind();
	if (!TestTrue(TEXT("The fixture has an out parameter and a distinct return slot"),
		Function->NumParms == 2 && Function->GetReturnProperty() == Return))
	{
		return false;
	}

	FRsRustFunctionBinding Binding;
	Binding.FunctionName = FunctionName;
	Binding.Invoke = &InvokeWritebackProbe;
	Binding.ParamOffsets = {Output->GetOffset_ForInternal()};
	TGuardValue<FRsRustFunctionBinding*> InstallBinding(Function->RustBinding, &Binding);
	TGuardValue<bool> AllowScriptExecution(GAllowActorScriptExecutionInEditor, true);

	const auto Run = [&](const TCHAR* Label, bool bInvalidate, bool bExpectPublished)
	{
		FStructOnScope Frame(Function);
		uint8* Params = Frame.GetStructMemory();
		Output->SetPropertyValue_InContainer(Params, WritebackCallerOutput);
		Return->SetPropertyValue_InContainer(Params, WritebackCallerReturn);

		FWritebackProbe Probe;
		Probe.bInvalidate = bInvalidate;
		const uint64 Generation = Rureal::Script::GetReflectionGeneration();
		const int32 CallsBefore = Binding.InvokeCount;
		{
			TGuardValue<FWritebackProbe*> SetProbe(ActiveWritebackProbe, &Probe);
			Receiver->ProcessEvent(Function, Params);
		}

		const FString Prefix = FString(Label) + TEXT(": ");
		TestEqual(Prefix + TEXT("body calls"), Probe.BodyCalls, 1);
		TestEqual(Prefix + TEXT("successful invokes"), Binding.InvokeCount - CallsBefore, 1);
		TestTrue(Prefix + TEXT("generation moved only when requested"),
			(Rureal::Script::GetReflectionGeneration() != Generation) == bInvalidate);
		TestEqual(Prefix + TEXT("caller out parameter"), Output->GetPropertyValue_InContainer(Params),
			bExpectPublished ? RustOutput : WritebackCallerOutput);
		TestEqual(Prefix + TEXT("caller return"), Return->GetPropertyValue_InContainer(Params),
			bExpectPublished ? RustReturn : WritebackCallerReturn);
	};

	// Stable generation keeps the existing contract: staged outputs are published.
	Run(TEXT("Stable generation"), false, true);
	// In-flight invalidation must not copy the now-stale staging into caller storage.
	Run(TEXT("In-flight invalidation"), true, false);
	return true;
}

#endif // WITH_DEV_AUTOMATION_TESTS && WITH_EDITOR

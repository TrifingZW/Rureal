#include "Misc/AutomationTest.h"
#include "RsTestFixture.h"

#if WITH_DEV_AUTOMATION_TESTS && WITH_EDITOR

#include "Interop/RsInterop.h"
#include "Runtime/RsRuntimeHost.h"
#include "Rureal.h"
#include "Types/RsClass.h"
#include "Types/RsFunction.h"
#include "UObject/Script.h"
#include "UObject/StructOnScope.h"
#include "UObject/UnrealType.h"

IMPLEMENT_SIMPLE_AUTOMATION_TEST(FRsGeneratedProcessEventWideSetReturnTest,
	"Rureal.Interop.GeneratedProcessEventWideSetReturn",
	EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

bool FRsGeneratedProcessEventWideSetReturnTest::RunTest(const FString& Parameters)
{
	(void)Parameters;
	if (!TestTrue(TEXT("ProcessEvent runs on the game thread"), IsInGameThread()))
	{
		return false;
	}

	URsClass* ScriptClass = FRurealModule::Get().GetRuntimeHost().FindScriptClass(TestFixtureActorName());
	if (!TestNotNull(TEXT("Load the staged test script fixture"), ScriptClass))
	{
		return false;
	}
	URsFunction* Probe = Cast<URsFunction>(ScriptClass->FindFunctionByName(TestFixtureFunctionName(ERsTestProbe::ProbeWideSetReturn)));
	if (!TestNotNull(TEXT("Find the compiled Rust set return probe"), Probe)
		|| !TestTrue(TEXT("The probe has a generated static Rust binding"),
			Probe->HasAnyFunctionFlags(FUNC_Static) && Probe->RustBinding != nullptr && Probe->RustBinding->Invoke != nullptr))
	{
		return false;
	}

	const auto* Value = FindFProperty<FStrProperty>(Probe, TEXT("Value"));
	const auto* Output = FindFProperty<FStrProperty>(Probe, TEXT("Output"));
	const auto* Empty = FindFProperty<FBoolProperty>(Probe, TEXT("Empty"));
	const auto* Return = CastField<FSetProperty>(Probe->GetReturnProperty());
	if (!TestTrue(TEXT("Value is a mutable FString ref"), Value != nullptr
			&& Value->HasAllPropertyFlags(CPF_Parm | CPF_OutParm | CPF_ReferenceParm)
			&& !Value->HasAnyPropertyFlags(CPF_ConstParm | CPF_ReturnParm))
		|| !TestTrue(TEXT("Output is a pure FString out"), Output != nullptr
			&& Output->HasAllPropertyFlags(CPF_Parm | CPF_OutParm)
			&& !Output->HasAnyPropertyFlags(CPF_ConstParm | CPF_ReferenceParm | CPF_ReturnParm))
		|| !TestNotNull(TEXT("Empty parameter"), Empty)
		|| !TestTrue(TEXT("The return slot is a TSet<uint64>"),
			Return != nullptr && CastField<FUInt64Property>(Return->ElementProp) != nullptr))
	{
		return false;
	}

	UObject* Receiver = ScriptClass->GetDefaultObject();
	if (!TestNotNull(TEXT("Static probe receiver"), Receiver))
	{
		return false;
	}

	const FString CallerValue(TEXT("caller-ref"));
	const FString CallerOutput(TEXT("caller-out"));
	constexpr uint64 CallerReturn[] = {11, 22, 33};
	// These adjacent integers alias when converted to double.
	constexpr uint64 WrittenReturn[] = {MAX_uint64 - 1, MAX_uint64};
	FRsRustFunctionBinding& Binding = *Probe->RustBinding;
	TGuardValue<int32> RestoreInvokeCount(Binding.InvokeCount, Binding.InvokeCount);
	TGuardValue<bool> AllowScriptExecution(GAllowActorScriptExecutionInEditor, true);

	for (const bool bEmpty : {false, true})
	{
		const FString Prefix = bEmpty ? TEXT("Empty return: ") : TEXT("Wide return: ");
		FStructOnScope Frame(Probe);
		uint8* Params = Frame.GetStructMemory();
		Value->SetPropertyValue_InContainer(Params, CallerValue);
		Output->SetPropertyValue_InContainer(Params, CallerOutput);
		Empty->SetPropertyValue_InContainer(Params, bEmpty);
		FScriptSetHelper Set(Return, Return->ContainerPtrToValuePtr<uint8>(Params));
		for (const uint64& Seed : CallerReturn)
		{
			Set.AddElement(&Seed);
		}

		const int32 CallsBefore = Binding.InvokeCount;
		Receiver->ProcessEvent(Probe, Params);

		TestEqual(Prefix + TEXT("successful invoke count"), Binding.InvokeCount - CallsBefore, 1);
		TestEqual(Prefix + TEXT("mutable ref"), Value->GetPropertyValue_InContainer(Params), FString(TEXT("caller-ref-updated")));
		TestEqual(Prefix + TEXT("pure out"), Output->GetPropertyValue_InContainer(Params), FString(TEXT("written-out")));
		const int32 ExpectedNum = bEmpty ? 0 : UE_ARRAY_COUNT(WrittenReturn);
		TestEqual(Prefix + TEXT("return set size"), Set.Num(), ExpectedNum);
		if (!bEmpty)
		{
			for (int32 Index = 0; Index < ExpectedNum; ++Index)
			{
				TestTrue(Prefix + FString::Printf(TEXT("exact return element %d exists"), Index),
					Set.FindElementIndexFromHash(&WrittenReturn[Index]) != INDEX_NONE);
			}
		}
	}

	return true;
}

#endif

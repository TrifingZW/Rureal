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

IMPLEMENT_SIMPLE_AUTOMATION_TEST(FRsGeneratedProcessEventArrayReturnStagingTest,
	"Rureal.Interop.GeneratedProcessEventArrayReturnStaging",
	EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

bool FRsGeneratedProcessEventArrayReturnStagingTest::RunTest(const FString& Parameters)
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
	URsFunction* Probe = Cast<URsFunction>(ScriptClass->FindFunctionByName(TestFixtureFunctionName(ERsTestProbe::ProbeArrayReturnStaging)));
	if (!TestNotNull(TEXT("Find the compiled Rust array return probe"), Probe)
		|| !TestTrue(TEXT("The probe has a generated static Rust binding"),
			Probe->HasAnyFunctionFlags(FUNC_Static) && Probe->RustBinding != nullptr && Probe->RustBinding->Invoke != nullptr))
	{
		return false;
	}

	const auto* Value = FindFProperty<FStrProperty>(Probe, TEXT("Value"));
	const auto* Output = FindFProperty<FStrProperty>(Probe, TEXT("Output"));
	const auto* RejectReturn = FindFProperty<FBoolProperty>(Probe, TEXT("RejectReturn"));
	const auto* Return = CastField<FArrayProperty>(Probe->GetReturnProperty());
	const auto* Element = Return != nullptr ? CastField<FStrProperty>(Return->Inner) : nullptr;
	if (!TestTrue(TEXT("Value is a mutable FString ref"), Value != nullptr
			&& Value->HasAllPropertyFlags(CPF_Parm | CPF_OutParm | CPF_ReferenceParm)
			&& !Value->HasAnyPropertyFlags(CPF_ConstParm | CPF_ReturnParm))
		|| !TestTrue(TEXT("Output is a pure FString out"), Output != nullptr
			&& Output->HasAllPropertyFlags(CPF_Parm | CPF_OutParm)
			&& !Output->HasAnyPropertyFlags(CPF_ConstParm | CPF_ReferenceParm | CPF_ReturnParm))
		|| !TestNotNull(TEXT("RejectReturn parameter"), RejectReturn)
		|| !TestNotNull(TEXT("The return slot is an FString array"), Element))
	{
		return false;
	}

	const FString CallerValue(TEXT("caller-ref"));
	const FString SeedOutput(TEXT("caller-out"));
	const TCHAR* const SeedReturn[] = {TEXT("caller-first"), TEXT("caller-second"), TEXT("caller-third")};
	const TCHAR* const WrittenReturn[] = {TEXT("first"), TEXT("second")};
	UObject* Receiver = ScriptClass->GetDefaultObject();
	FRsRustFunctionBinding& Binding = *Probe->RustBinding;
	TGuardValue<int32> RestoreInvokeCount(Binding.InvokeCount, Binding.InvokeCount);
	TGuardValue<bool> AllowScriptExecution(GAllowActorScriptExecutionInEditor, true);

	for (const bool bRejectReturn : {false, true})
	{
		const FString Prefix = bRejectReturn ? TEXT("Rejected second return element: ") : TEXT("Successful return: ");
		FStructOnScope Frame(Probe);
		uint8* Params = Frame.GetStructMemory();
		Value->SetPropertyValue_InContainer(Params, CallerValue);
		Output->SetPropertyValue_InContainer(Params, SeedOutput);
		RejectReturn->SetPropertyValue_InContainer(Params, bRejectReturn);
		FScriptArrayHelper Array(Return, Return->ContainerPtrToValuePtr<uint8>(Params));
		for (const TCHAR* Seed : SeedReturn)
		{
			Element->SetPropertyValue(Array.GetRawPtr(Array.AddValue()), FString(Seed));
		}

		if (bRejectReturn)
		{
			AddExpectedError(FString::Printf(TEXT("Rust script function '%s' failed with code %d."), *Probe->GetName(),
				static_cast<int32>(Rureal::Interop::EResult::InvalidArgument)), EAutomationExpectedErrorFlags::Contains, 1);
		}
		const int32 CallsBefore = Binding.InvokeCount;
		Receiver->ProcessEvent(Probe, Params);

		TestEqual(Prefix + TEXT("successful invoke count"), Binding.InvokeCount - CallsBefore, bRejectReturn ? 0 : 1);
		TestEqual(Prefix + TEXT("mutable ref"), Value->GetPropertyValue_InContainer(Params),
			bRejectReturn ? CallerValue : FString(TEXT("caller-ref-updated")));
		TestEqual(Prefix + TEXT("pure out"), Output->GetPropertyValue_InContainer(Params),
			bRejectReturn ? SeedOutput : FString(TEXT("written-out")));
		const int32 ExpectedNum = bRejectReturn ? UE_ARRAY_COUNT(SeedReturn) : UE_ARRAY_COUNT(WrittenReturn);
		if (TestEqual(Prefix + TEXT("return length"), Array.Num(), ExpectedNum))
		{
			const TCHAR* const* Expected = bRejectReturn ? SeedReturn : WrittenReturn;
			for (int32 Index = 0; Index < ExpectedNum; ++Index)
			{
				TestEqual(Prefix + FString::Printf(TEXT("return element %d"), Index),
					Element->GetPropertyValue(Array.GetRawPtr(Index)), FString(Expected[Index]));
			}
		}
	}

	return true;
}

#endif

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

IMPLEMENT_SIMPLE_AUTOMATION_TEST(FRsGeneratedProcessEventMapReturnStagingTest,
	"Rureal.Interop.GeneratedProcessEventMapReturnStaging",
	EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

bool FRsGeneratedProcessEventMapReturnStagingTest::RunTest(const FString& Parameters)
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
	URsFunction* Probe = Cast<URsFunction>(ScriptClass->FindFunctionByName(TestFixtureFunctionName(ERsTestProbe::ProbeMapReturnStaging)));
	if (!TestNotNull(TEXT("Find the compiled Rust map return probe"), Probe)
		|| !TestTrue(TEXT("The probe has a generated static Rust binding"),
			Probe->HasAnyFunctionFlags(FUNC_Static) && Probe->RustBinding != nullptr && Probe->RustBinding->Invoke != nullptr))
	{
		return false;
	}

	const auto* Value = FindFProperty<FStrProperty>(Probe, TEXT("Value"));
	const auto* Output = FindFProperty<FStrProperty>(Probe, TEXT("Output"));
	const auto* RejectReturn = FindFProperty<FBoolProperty>(Probe, TEXT("RejectReturn"));
	const auto* Return = CastField<FMapProperty>(Probe->GetReturnProperty());
	const auto* MapValue = Return != nullptr ? CastField<FStrProperty>(Return->ValueProp) : nullptr;
	if (!TestTrue(TEXT("Value is a mutable FString ref"), Value != nullptr
			&& Value->HasAllPropertyFlags(CPF_Parm | CPF_OutParm | CPF_ReferenceParm)
			&& !Value->HasAnyPropertyFlags(CPF_ConstParm | CPF_ReturnParm))
		|| !TestTrue(TEXT("Output is a pure FString out"), Output != nullptr
			&& Output->HasAllPropertyFlags(CPF_Parm | CPF_OutParm)
			&& !Output->HasAnyPropertyFlags(CPF_ConstParm | CPF_ReferenceParm | CPF_ReturnParm))
		|| !TestNotNull(TEXT("RejectReturn parameter"), RejectReturn)
		|| !TestTrue(TEXT("The return slot is a TMap<int32, FString>"),
			MapValue != nullptr && CastField<FIntProperty>(Return->KeyProp) != nullptr))
	{
		return false;
	}

	UObject* Receiver = ScriptClass->GetDefaultObject();
	if (!TestNotNull(TEXT("Static probe receiver"), Receiver))
	{
		return false;
	}

	struct FMapEntry
	{
		int32 Key;
		FString Value;
	};
	const FString CallerValue(TEXT("caller-ref"));
	const FString CallerOutput(TEXT("caller-out"));
	const FMapEntry CallerReturn[] = {
		{11, FString(TEXT("caller-shared"))},
		{33, FString(TEXT("caller-stale"))},
		{44, FString(TEXT("caller-extra"))},
	};
	const FMapEntry WrittenReturn[] = {{11, FString(TEXT("first"))}, {22, FString(TEXT("second"))}};
	FRsRustFunctionBinding& Binding = *Probe->RustBinding;
	TGuardValue<int32> RestoreInvokeCount(Binding.InvokeCount, Binding.InvokeCount);
	TGuardValue<bool> AllowScriptExecution(GAllowActorScriptExecutionInEditor, true);

	for (const bool bRejectReturn : {false, true})
	{
		const FString Prefix = bRejectReturn ? TEXT("Rejected second return pair: ") : TEXT("Successful return: ");
		FStructOnScope Frame(Probe);
		uint8* Params = Frame.GetStructMemory();
		Value->SetPropertyValue_InContainer(Params, CallerValue);
		Output->SetPropertyValue_InContainer(Params, CallerOutput);
		RejectReturn->SetPropertyValue_InContainer(Params, bRejectReturn);
		FScriptMapHelper Map(Return, Return->ContainerPtrToValuePtr<uint8>(Params));
		for (const FMapEntry& Entry : CallerReturn)
		{
			Map.AddPair(&Entry.Key, &Entry.Value);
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
			bRejectReturn ? CallerOutput : FString(TEXT("written-out")));

		const int32 ExpectedNum = bRejectReturn ? UE_ARRAY_COUNT(CallerReturn) : UE_ARRAY_COUNT(WrittenReturn);
		const FMapEntry* Expected = bRejectReturn ? CallerReturn : WrittenReturn;
		TestEqual(Prefix + TEXT("return map size"), Map.Num(), ExpectedNum);
		for (int32 EntryIndex = 0; EntryIndex < ExpectedNum; ++EntryIndex)
		{
			const FMapEntry& Entry = Expected[EntryIndex];
			const int32 MapIndex = Map.FindMapPairIndexFromHash(&Entry.Key);
			const FString Label = Prefix + FString::Printf(TEXT("return key %d"), Entry.Key);
			if (TestTrue(Label + TEXT(" exists"), MapIndex != INDEX_NONE))
			{
				TestEqual(Label + TEXT(" value"), MapValue->GetPropertyValue(Map.GetValuePtr(MapIndex)), Entry.Value);
			}
		}
	}

	return true;
}

#endif

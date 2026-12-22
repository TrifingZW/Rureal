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

IMPLEMENT_SIMPLE_AUTOMATION_TEST(FRsGeneratedProcessEventContainerOutputStagingTest,
	"Rureal.Interop.GeneratedProcessEventContainerOutputStaging",
	EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

bool FRsGeneratedProcessEventContainerOutputStagingTest::RunTest(const FString& Parameters)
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
	URsFunction* Probe = Cast<URsFunction>(ScriptClass->FindFunctionByName(TestFixtureFunctionName(ERsTestProbe::ProbeContainerOutputStaging)));
	if (!TestNotNull(TEXT("Find the compiled Rust container output probe"), Probe)
		|| !TestTrue(TEXT("The probe has a generated static Rust binding"),
			Probe->HasAnyFunctionFlags(FUNC_Static) && Probe->RustBinding != nullptr && Probe->RustBinding->Invoke != nullptr))
	{
		return false;
	}

	const auto* Values = FindFProperty<FMapProperty>(Probe, TEXT("Values"));
	const auto* ValuesKey = Values != nullptr ? CastField<FIntProperty>(Values->KeyProp) : nullptr;
	const auto* ValuesValue = Values != nullptr ? CastField<FStrProperty>(Values->ValueProp) : nullptr;
	const auto* Output = FindFProperty<FSetProperty>(Probe, TEXT("Output"));
	const auto* OutputElement = Output != nullptr ? CastField<FStrProperty>(Output->ElementProp) : nullptr;
	const auto* RejectReturn = FindFProperty<FBoolProperty>(Probe, TEXT("RejectReturn"));
	const auto* Return = CastField<FArrayProperty>(Probe->GetReturnProperty());
	const auto* ReturnElement = Return != nullptr ? CastField<FStrProperty>(Return->Inner) : nullptr;
	if (!TestTrue(TEXT("Values is a mutable TMap<int32, FString> ref"), Values != nullptr
			&& Values->HasAllPropertyFlags(CPF_Parm | CPF_OutParm | CPF_ReferenceParm)
			&& !Values->HasAnyPropertyFlags(CPF_ConstParm | CPF_ReturnParm)
			&& ValuesKey != nullptr && ValuesValue != nullptr)
		|| !TestTrue(TEXT("Output is a pure TSet<FString> out"), Output != nullptr
			&& Output->HasAllPropertyFlags(CPF_Parm | CPF_OutParm)
			&& !Output->HasAnyPropertyFlags(CPF_ConstParm | CPF_ReferenceParm | CPF_ReturnParm)
			&& OutputElement != nullptr)
		|| !TestNotNull(TEXT("RejectReturn parameter"), RejectReturn)
		|| !TestTrue(TEXT("The return slot is a TArray<FString>"), ReturnElement != nullptr))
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
	const FMapEntry CallerMap[] = {
		{1, FString(TEXT("caller-a"))},
		{2, FString(TEXT("caller-b"))},
	};
	const FMapEntry WrittenMap[] = {
		{1, FString(TEXT("caller-a-ref"))},
		{2, FString(TEXT("caller-b-ref"))},
		{99, FString(TEXT("added"))},
	};
	const FString CallerOutput[] = {FString(TEXT("caller-out-a")), FString(TEXT("caller-out-b"))};
	const FString WrittenOutput[] = {FString(TEXT("out-first")), FString(TEXT("out-second"))};
	const TCHAR* const CallerReturn[] = {TEXT("caller-ret-a"), TEXT("caller-ret-b"), TEXT("caller-ret-c")};
	const TCHAR* const WrittenReturn[] = {TEXT("ret-first"), TEXT("ret-second")};

	FRsRustFunctionBinding& Binding = *Probe->RustBinding;
	TGuardValue<int32> RestoreInvokeCount(Binding.InvokeCount, Binding.InvokeCount);
	TGuardValue<bool> AllowScriptExecution(GAllowActorScriptExecutionInEditor, true);

	for (const bool bRejectReturn : {false, true})
	{
		const FString Prefix = bRejectReturn ? TEXT("Rejected second return element: ") : TEXT("Successful return: ");
		FStructOnScope Frame(Probe);
		uint8* Params = Frame.GetStructMemory();

		FScriptMapHelper Map(Values, Values->ContainerPtrToValuePtr<uint8>(Params));
		for (const FMapEntry& Entry : CallerMap)
		{
			Map.AddPair(&Entry.Key, &Entry.Value);
		}

		FScriptSetHelper Set(Output, Output->ContainerPtrToValuePtr<uint8>(Params));
		for (const FString& Element : CallerOutput)
		{
			Set.AddElement(&Element);
		}

		FScriptArrayHelper Array(Return, Return->ContainerPtrToValuePtr<uint8>(Params));
		for (const TCHAR* Seed : CallerReturn)
		{
			ReturnElement->SetPropertyValue(Array.GetRawPtr(Array.AddValue()), FString(Seed));
		}
		RejectReturn->SetPropertyValue_InContainer(Params, bRejectReturn);

		if (bRejectReturn)
		{
			AddExpectedError(FString::Printf(TEXT("Rust script function '%s' failed with code %d."), *Probe->GetName(),
				static_cast<int32>(Rureal::Interop::EResult::InvalidArgument)), EAutomationExpectedErrorFlags::Contains, 1);
		}
		const int32 CallsBefore = Binding.InvokeCount;
		Receiver->ProcessEvent(Probe, Params);

		TestEqual(Prefix + TEXT("successful invoke count"), Binding.InvokeCount - CallsBefore, bRejectReturn ? 0 : 1);

		// The mutable map ref is the in/out channel.
		const FMapEntry* ExpectedMap = bRejectReturn ? CallerMap : WrittenMap;
		const int32 ExpectedMapNum = bRejectReturn ? UE_ARRAY_COUNT(CallerMap) : UE_ARRAY_COUNT(WrittenMap);
		TestEqual(Prefix + TEXT("map ref size"), Map.Num(), ExpectedMapNum);
		for (int32 EntryIndex = 0; EntryIndex < ExpectedMapNum; ++EntryIndex)
		{
			const FMapEntry& Entry = ExpectedMap[EntryIndex];
			const int32 MapIndex = Map.FindMapPairIndexFromHash(&Entry.Key);
			const FString Label = Prefix + FString::Printf(TEXT("map key %d"), Entry.Key);
			if (TestTrue(Label + TEXT(" exists"), MapIndex != INDEX_NONE))
			{
				TestEqual(Label + TEXT(" value"), ValuesValue->GetPropertyValue(Map.GetValuePtr(MapIndex)), Entry.Value);
			}
		}

		// The pure container out is replaced only on success.
		const FString* ExpectedSet = bRejectReturn ? CallerOutput : WrittenOutput;
		const FString* UnexpectedSet = bRejectReturn ? WrittenOutput : CallerOutput;
		const int32 ExpectedSetNum = bRejectReturn ? UE_ARRAY_COUNT(CallerOutput) : UE_ARRAY_COUNT(WrittenOutput);
		const int32 UnexpectedSetNum = bRejectReturn ? UE_ARRAY_COUNT(WrittenOutput) : UE_ARRAY_COUNT(CallerOutput);
		TestEqual(Prefix + TEXT("set out size"), Set.Num(), ExpectedSetNum);
		for (int32 Index = 0; Index < ExpectedSetNum; ++Index)
		{
			TestTrue(Prefix + FString::Printf(TEXT("set out element %d exists"), Index),
				Set.FindElementIndexFromHash(&ExpectedSet[Index]) != INDEX_NONE);
		}
		for (int32 Index = 0; Index < UnexpectedSetNum; ++Index)
		{
			TestEqual(Prefix + FString::Printf(TEXT("other set element %d absent"), Index),
				Set.FindElementIndexFromHash(&UnexpectedSet[Index]), INDEX_NONE);
		}

		// The array return slot is replaced only on success.
		const int32 ExpectedNum = bRejectReturn ? UE_ARRAY_COUNT(CallerReturn) : UE_ARRAY_COUNT(WrittenReturn);
		if (TestEqual(Prefix + TEXT("return length"), Array.Num(), ExpectedNum))
		{
			const TCHAR* const* Expected = bRejectReturn ? CallerReturn : WrittenReturn;
			for (int32 Index = 0; Index < ExpectedNum; ++Index)
			{
				TestEqual(Prefix + FString::Printf(TEXT("return element %d"), Index),
					ReturnElement->GetPropertyValue(Array.GetRawPtr(Index)), FString(Expected[Index]));
			}
		}
	}

	return true;
}

#endif

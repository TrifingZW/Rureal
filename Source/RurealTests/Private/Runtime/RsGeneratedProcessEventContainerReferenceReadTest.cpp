#include "Misc/AutomationTest.h"
#include "RsTestFixture.h"

#if WITH_DEV_AUTOMATION_TESTS && WITH_EDITOR

#include "Components/SceneComponent.h"
#include "Interop/RsInterop.h"
#include "Runtime/RsObjectId.h"
#include "Runtime/RsRuntimeHost.h"
#include "Rureal.h"
#include "Types/RsClass.h"
#include "Types/RsFunction.h"
#include "UObject/PropertyOptional.h"
#include "UObject/Script.h"
#include "UObject/StrongObjectPtr.h"
#include "UObject/StructOnScope.h"
#include "UObject/UnrealType.h"

IMPLEMENT_SIMPLE_AUTOMATION_TEST(FRsGeneratedProcessEventContainerReferenceReadTest,
	"Rureal.Interop.GeneratedProcessEventContainerReferenceRead",
	EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

bool FRsGeneratedProcessEventContainerReferenceReadTest::RunTest(const FString& Parameters)
{
	(void)Parameters;
	URsClass* ScriptClass = FRurealModule::Get().GetRuntimeHost().FindScriptClass(TestFixtureActorName());
	if (!TestNotNull(TEXT("Load the staged test script fixture"), ScriptClass))
	{
		return false;
	}
	URsFunction* Probe = Cast<URsFunction>(ScriptClass->FindFunctionByName(TestFixtureFunctionName(ERsTestProbe::ProbeContainerReferenceRead)));
	if (!TestNotNull(TEXT("Find the compiled Rust container reference probe"), Probe)
		|| !TestTrue(TEXT("The probe has a generated static Rust binding"),
			Probe->HasAnyFunctionFlags(FUNC_Static) && Probe->RustBinding != nullptr && Probe->RustBinding->Invoke != nullptr))
	{
		return false;
	}

	const auto* ValuesProperty = FindFProperty<FMapProperty>(Probe, TEXT("Values"));
	const auto* KeyProperty = ValuesProperty != nullptr ? CastField<FClassProperty>(ValuesProperty->KeyProp) : nullptr;
	const auto* OptionalProperty = ValuesProperty != nullptr ? CastField<FOptionalProperty>(ValuesProperty->ValueProp) : nullptr;
	const auto* ObjectProperty = OptionalProperty != nullptr ? CastField<FObjectProperty>(OptionalProperty->GetValueProperty()) : nullptr;
	const auto* RejectReturn = FindFProperty<FBoolProperty>(Probe, TEXT("RejectReturn"));
	const auto* ClassId = FindFProperty<FUInt64Property>(Probe, TEXT("ClassId"));
	const auto* ObjectId = FindFProperty<FUInt64Property>(Probe, TEXT("ObjectId"));
	const auto* Return = CastField<FStrProperty>(Probe->GetReturnProperty());
	if (!TestTrue(TEXT("Values is a reflected map from class to optional object"), KeyProperty != nullptr && ObjectProperty != nullptr)
		|| !TestNotNull(TEXT("RejectReturn parameter"), RejectReturn)
		|| !TestTrue(TEXT("ClassId and ObjectId are out parameters"), ClassId != nullptr && ObjectId != nullptr
			&& ClassId->HasAnyPropertyFlags(CPF_OutParm) && ObjectId->HasAnyPropertyFlags(CPF_OutParm))
		|| !TestNotNull(TEXT("The probe has a distinct FString return slot"), Return))
	{
		return false;
	}

	TStrongObjectPtr<USceneComponent> Target(NewObject<USceneComponent>());
	UClass* KeyClass = USceneComponent::StaticClass();
	const uint64 ExpectedClassId = Rureal::Interop::MakeObjectId(KeyClass);
	const uint64 ExpectedObjectId = Rureal::Interop::MakeObjectId(Target.Get());
	if (!TestTrue(TEXT("The reflected key and value have distinct non-null IDs"),
		ExpectedClassId != 0 && ExpectedObjectId != 0 && ExpectedClassId != ExpectedObjectId))
	{
		return false;
	}

	constexpr uint64 CallerClassId = MAX_uint64 - 1;
	constexpr uint64 CallerObjectId = MAX_uint64 - 2;
	constexpr uint64 AbsentObjectId = MAX_uint64;
	const FString CallerReturn(TEXT("caller sentinel"));
	UObject* Receiver = ScriptClass->GetDefaultObject();
	TGuardValue<bool> AllowScriptExecution(GAllowActorScriptExecutionInEditor, true);

	const auto Run = [&](const TCHAR* Label, bool bHasEntry, bool bSet, UObject* Object, bool bRejectReturn,
		uint64 ExpectedOutputObjectId, const TCHAR* ExpectedReturn)
	{
		const FString Prefix = FString(Label) + TEXT(": ");
		FStructOnScope Frame(Probe);
		uint8* Params = Frame.GetStructMemory();
		FScriptMapHelper Values(ValuesProperty, ValuesProperty->ContainerPtrToValuePtr<uint8>(Params));
		if (bHasEntry)
		{
			const int32 Entry = Values.AddDefaultValue_Invalid_NeedsRehash();
			KeyProperty->SetObjectPropertyValue(Values.GetKeyPtr(Entry), KeyClass);
			if (bSet)
			{
				void* Value = OptionalProperty->MarkSetAndGetInitializedValuePointerToReplace(Values.GetValuePtr(Entry));
				ObjectProperty->SetObjectPropertyValue(Value, Object);
			}
			Values.Rehash();
		}
		RejectReturn->SetPropertyValue_InContainer(Params, bRejectReturn);
		ClassId->SetPropertyValue_InContainer(Params, CallerClassId);
		ObjectId->SetPropertyValue_InContainer(Params, CallerObjectId);
		Return->SetPropertyValue_InContainer(Params, CallerReturn);

		const int32 CallsBefore = Probe->RustBinding->InvokeCount;
		if (bRejectReturn)
		{
			AddExpectedError(FString::Printf(TEXT("Rust script function '%s' failed with code %d."), *Probe->GetName(),
				static_cast<int32>(Rureal::Interop::EResult::InvalidArgument)), EAutomationExpectedErrorFlags::Contains, 1);
		}
		Receiver->ProcessEvent(Probe, Params);

		TestEqual(Prefix + TEXT("successful invokes"), Probe->RustBinding->InvokeCount - CallsBefore, bRejectReturn ? 0 : 1);
		TestEqual(Prefix + TEXT("class ID out"), ClassId->GetPropertyValue_InContainer(Params),
			bRejectReturn ? CallerClassId : (bHasEntry ? ExpectedClassId : uint64{0}));
		TestEqual(Prefix + TEXT("object ID out"), ObjectId->GetPropertyValue_InContainer(Params),
			bRejectReturn ? CallerObjectId : ExpectedOutputObjectId);
		TestEqual(Prefix + TEXT("return"), Return->GetPropertyValue_InContainer(Params),
			bRejectReturn ? CallerReturn : FString(ExpectedReturn));
	};

	Run(TEXT("Live object"), true, true, Target.Get(), false, ExpectedObjectId, TEXT("live"));
	Run(TEXT("Rejected return"), true, true, Target.Get(), true, ExpectedObjectId, TEXT("live"));
	Run(TEXT("Set null"), true, true, nullptr, false, 0, TEXT("null"));
	Run(TEXT("Unset value"), true, false, nullptr, false, AbsentObjectId, TEXT("unset"));
	Run(TEXT("Empty map"), false, false, nullptr, false, AbsentObjectId, TEXT("empty"));
	return true;
}

#endif

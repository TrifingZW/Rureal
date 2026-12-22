#include "Misc/AutomationTest.h"
#include "RsTestFixture.h"

#if WITH_DEV_AUTOMATION_TESTS && WITH_EDITOR

#include "Misc/App.h"
#include "Misc/CommandLine.h"
#include "Misc/Parse.h"
#include "Runtime/RsRuntimeHost.h"
#include "Runtime/RsObjectId.h"
#include "Rureal.h"
#include "Types/RsClass.h"
#include "UObject/EnumProperty.h"
#include "UObject/Script.h"
#include "UObject/StrongObjectPtr.h"
#include "UObject/StructOnScope.h"
#include "UObject/UnrealType.h"
#include "UObject/UObjectGlobals.h"

IMPLEMENT_SIMPLE_AUTOMATION_TEST(FRsGeneratedMirrorGetterTest,
	"Rureal.Interop.GeneratedMirrorGetter",
	EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

/**
 * Verifies the generated engine-mirror getters for an enum leaf and an enum array against
 * a real UHT fixture. The staged Rust probe owns the checks; this test only seeds native
 * storage and invokes it.
 */
bool FRsGeneratedMirrorGetterTest::RunTest(const FString& Parameters)
{
	(void)Parameters;
	if (FCString::Strcmp(FApp::GetProjectName(), TEXT("RurealTemplate")) != 0
		|| !FParse::Param(FCommandLine::Get(), TEXT("RurealMirrorReplacementFixture")))
	{
		// Opt-in project fixture; other targets and unstaged builds simply pass.
		return true;
	}
	if (!TestTrue(TEXT("Reflected property reads run on the game thread"), IsInGameThread()))
	{
		return false;
	}

	UClass* OwnerClass = FindObject<UClass>(nullptr,
		TEXT("/Script/RurealTemplate.RurealMirrorReplacementFixture"));
	if (!TestNotNull(TEXT("Load the project's native UHT enum fixture class"), OwnerClass))
	{
		return false;
	}

	const auto* Value = FindFProperty<FEnumProperty>(OwnerClass, TEXT("MirrorValue"));
	const auto* Values = FindFProperty<FArrayProperty>(OwnerClass, TEXT("MirrorValues"));
	const auto* Inner = Values != nullptr ? CastField<FEnumProperty>(Values->Inner) : nullptr;
	if (!TestTrue(TEXT("Fixture has a real reflected enum leaf and array"),
		Value != nullptr && Inner != nullptr && Value->GetEnum() == Inner->GetEnum()))
	{
		return false;
	}

	URsClass* ScriptClass = FRurealModule::Get().GetRuntimeHost().FindScriptClass(TestFixtureActorName());
	if (!TestNotNull(TEXT("Load the staged test script fixture"), ScriptClass))
	{
		return false;
	}
	UFunction* Probe = ScriptClass->FindFunctionByName(TestFixtureFunctionName(ERsTestProbe::ProbeGeneratedEnumGetters));
	const auto* OwnerParam = Probe != nullptr ? FindFProperty<FUInt64Property>(Probe, TEXT("OwnerId")) : nullptr;
	const auto* OtherParam = Probe != nullptr ? FindFProperty<FUInt64Property>(Probe, TEXT("OtherId")) : nullptr;
	const auto* ModeParam = Probe != nullptr ? FindFProperty<FIntProperty>(Probe, TEXT("Mode")) : nullptr;
	const auto* Result = Probe != nullptr ? CastField<FBoolProperty>(Probe->GetReturnProperty()) : nullptr;
	if (!TestTrue(TEXT("Stage the test fixture with the mirror replacement feature"),
		Probe != nullptr && Probe->HasAnyFunctionFlags(FUNC_Static)
		&& OwnerParam != nullptr && OtherParam != nullptr && ModeParam != nullptr && Result != nullptr))
	{
		return false;
	}

	TStrongObjectPtr<UObject> Owner(OwnerClass->GetDefaultObject());
	// The transient package is a real UObject without the fixture properties, so the checked read must fail.
	TStrongObjectPtr<UObject> Other(GetTransientPackage());
	if (!TestNotNull(TEXT("Create the enum fixture instance"), Owner.Get())
		|| !TestNotNull(TEXT("Create an unrelated object"), Other.Get()))
	{
		return false;
	}

	const auto SetRaw = [](const FEnumProperty* Property, void* Data, int64 Raw)
	{
		Property->GetUnderlyingProperty()->SetIntPropertyValue(Data, Raw);
	};
	const auto GetRaw = [](const FEnumProperty* Property, const void* Data)
	{
		return Property->GetUnderlyingProperty()->GetSignedIntPropertyValue(Data);
	};

	uint8* ValueData = Value->ContainerPtrToValuePtr<uint8>(Owner.Get());
	FScriptArrayHelper ArrayHelper(Values, Values->ContainerPtrToValuePtr<uint8>(Owner.Get()));

	const uint64 OwnerId = Rureal::Interop::MakeObjectId(Owner.Get());
	const uint64 OtherId = Rureal::Interop::MakeObjectId(Other.Get());
	const auto Invoke = [&](int32 Mode)
	{
		FStructOnScope Frame(Probe);
		uint8* Data = Frame.GetStructMemory();
		OwnerParam->SetPropertyValue_InContainer(Data, OwnerId);
		OtherParam->SetPropertyValue_InContainer(Data, OtherId);
		ModeParam->SetPropertyValue_InContainer(Data, Mode);
		ScriptClass->GetDefaultObject()->ProcessEvent(Probe, Data);
		return Result->GetPropertyValue_InContainer(Data);
	};

	constexpr int64 Zero = 0;
	constexpr int64 Unknown = 127;
	SetRaw(Value, ValueData, Zero);
	ArrayHelper.EmptyValues();
	TestTrue(TEXT("Legal zero and an empty enum array read successfully"), Invoke(0));

	SetRaw(Value, ValueData, Unknown);
	uint8* Added = ArrayHelper.GetRawPtr(ArrayHelper.AddValue());
	SetRaw(Inner, Added, Unknown);
	TestTrue(TEXT("Unknown raw native enum values remain readable"), Invoke(1));
	TestEqual(TEXT("Unknown leaf stays in host storage"), GetRaw(Value, ValueData), Unknown);
	TestEqual(TEXT("Unknown array element stays in host storage"), GetRaw(Inner, Added), Unknown);

	// Restore a valid zero so a matching property would return Some(Zero); the missing
	// object read must still reject rather than substitute that default.
	SetRaw(Value, ValueData, Zero);
	ArrayHelper.EmptyValues();
	TestTrue(TEXT("Failed reads reject instead of substituting defaults"), Invoke(2));
	return true;
}

#endif

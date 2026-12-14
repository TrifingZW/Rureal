#include "Runtime/RsRuntimeHost.h"

#if WITH_DEV_AUTOMATION_TESTS

#include "Misc/AutomationTest.h"
#include "Misc/Guid.h"
#include "Net/Core/PropertyConditions/PropertyConditions.h"
#include "Net/Core/PropertyConditions/RepChangedPropertyTracker.h"
#include "Rureal.h"
#include "Types/RsClass.h"
#include "UObject/Package.h"
#include "UObject/StrongObjectPtr.h"
#include "UObject/UnrealType.h"

IMPLEMENT_SIMPLE_AUTOMATION_TEST(FRsReplicationLifetimeConditionsTest,
	"Rureal.Replication.LifetimeConditions",
	EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

namespace
{
	struct FLifetimeCase
	{
		const ANSICHAR* Name;
		const ANSICHAR* Condition;
		ELifetimeCondition Expected;
	};
}

bool FRsReplicationLifetimeConditionsTest::RunTest(const FString& Parameters)
{
	(void)Parameters;
	using namespace Rureal::Interop;
	FRurealRuntimeHost& Host = FRurealModule::Get().GetRuntimeHost();
	const FString Suffix = FGuid::NewGuid().ToString(EGuidFormats::Digits);
	constexpr uint32 Int32Kind = static_cast<uint32>(EScriptTypeKind::Int32);
	constexpr uint32 Replicated = static_cast<uint32>(EScriptPropertyFlags::Replicated);

	const FLifetimeCase Cases[] = {
		{"Default", nullptr, COND_None},
		{"InitialOnly", "InitialOnly", COND_InitialOnly},
		{"OwnerOnly", "OwnerOnly", COND_OwnerOnly},
		{"SkipOwner", "SkipOwner", COND_SkipOwner},
		{"SimulatedOnly", "SimulatedOnly", COND_SimulatedOnly},
		{"AutonomousOnly", "AutonomousOnly", COND_AutonomousOnly},
		{"SimulatedOrPhysics", "SimulatedOrPhysics", COND_SimulatedOrPhysics},
		{"InitialOrOwner", "InitialOrOwner", COND_InitialOrOwner},
		{"ReplayOrOwner", "ReplayOrOwner", COND_ReplayOrOwner},
		{"ReplayOnly", "ReplayOnly", COND_ReplayOnly},
		{"SimulatedOnlyNoReplay", "SimulatedOnlyNoReplay", COND_SimulatedOnlyNoReplay},
		{"SimulatedOrPhysicsNoReplay", "SimulatedOrPhysicsNoReplay", COND_SimulatedOrPhysicsNoReplay},
		{"SkipReplay", "COND_SkipReplay", COND_SkipReplay},
		{"Dynamic", "Dynamic", COND_Dynamic},
		{"Never", "Never", COND_Never},
	};
	FRsScriptPropertyDescriptor Properties[UE_ARRAY_COUNT(Cases)] = {};
	const int32 CaseCount = static_cast<int32>(UE_ARRAY_COUNT(Cases));
	for (int32 Index = 0; Index < CaseCount; ++Index)
	{
		Properties[Index].Name = Cases[Index].Name;
		Properties[Index].Kind = Int32Kind;
		Properties[Index].Flags = Replicated;
		Properties[Index].LifetimeCondition = Cases[Index].Condition;
	}
	const FString Name = FString::Printf(TEXT("URsReplicationLifetime%s"), *Suffix);
	FTCHARToUTF8 NameUtf8(*Name);
	FTCHARToUTF8 BaseUtf8(TEXT("/Script/CoreUObject.Object"));
	FRsScriptClassDescriptor Descriptor{};
	Descriptor.AbiVersion = ScriptAbiVersion;
	Descriptor.Size = sizeof(Descriptor);
	Descriptor.ClassName = NameUtf8.Get();
	Descriptor.BaseClassPath = BaseUtf8.Get();
	Descriptor.Properties = Properties;
	Descriptor.PropertyCount = UE_ARRAY_COUNT(Properties);
	if (!TestTrue(TEXT("Every non-custom lifetime condition registers"), Host.RegisterScriptClass(&Descriptor)))
	{
		return false;
	}
	URsClass* const Class = Host.FindScriptClass(FName(*Name));
	if (!TestNotNull(TEXT("Lifetime class"), Class))
	{
		return false;
	}

	TArray<FLifetimeProperty> Lifetime;
	Class->GetLifetimeBlueprintReplicationList(Lifetime);
	const auto HasSlot = [&Lifetime](const FProperty* Field, ELifetimeCondition Condition)
	{
		return Lifetime.ContainsByPredicate([=](const FLifetimeProperty& Slot)
		{
			return Slot.RepIndex == Field->RepIndex && Slot.Condition == Condition;
		});
	};
	for (const FLifetimeCase& Case : Cases)
	{
		const FIntProperty* const Field = FindFProperty<FIntProperty>(Class,
			FName(ANSI_TO_TCHAR(Case.Name)));
		if (!TestNotNull(ANSI_TO_TCHAR(Case.Name), Field))
		{
			return false;
		}
		TestEqual(ANSI_TO_TCHAR(Case.Name), static_cast<int32>(Field->GetBlueprintReplicationCondition()),
			static_cast<int32>(Case.Expected));
		TestTrue(TEXT("Lifetime list carries the declared condition"), HasSlot(Field, Case.Expected));
	}

	// Two objects of the same class keep independent dynamic conditions; this is
	// per-instance state, not a class default.
	const FProperty* const Dynamic = FindFProperty<FProperty>(Class, TEXT("Dynamic"));
	if (!TestNotNull(TEXT("Dynamic field"), Dynamic))
	{
		return false;
	}
	TStrongObjectPtr<UObject> First(NewObject<UObject>(GetTransientPackage(), Class));
	TStrongObjectPtr<UObject> Second(NewObject<UObject>(GetTransientPackage(), Class));
	auto& Manager = UE::Net::Private::FNetPropertyConditionManager::Get();
	const auto FirstTracker = Manager.FindOrCreatePropertyTracker(FObjectKey(First.Get()));
	const auto SecondTracker = Manager.FindOrCreatePropertyTracker(FObjectKey(Second.Get()));
	if (!TestTrue(TEXT("Distinct trackers"), FirstTracker.IsValid() && SecondTracker.IsValid()
		&& FirstTracker != SecondTracker))
	{
		return false;
	}
	Manager.SetPropertyDynamicCondition(First.Get(), Dynamic->RepIndex, COND_OwnerOnly);
	Manager.SetPropertyDynamicCondition(Second.Get(), Dynamic->RepIndex, COND_SkipOwner);
	TestEqual(TEXT("First instance dynamic condition"),
		static_cast<int32>(FirstTracker->GetDynamicCondition(Dynamic->RepIndex)),
		static_cast<int32>(COND_OwnerOnly));
	TestEqual(TEXT("Second instance dynamic condition"),
		static_cast<int32>(SecondTracker->GetDynamicCondition(Dynamic->RepIndex)),
		static_cast<int32>(COND_SkipOwner));

	const FString BadName = FString::Printf(TEXT("URsReplicationBadLifetime%s"), *Suffix);
	FTCHARToUTF8 BadNameUtf8(*BadName);
	FRsScriptPropertyDescriptor BadProperty{};
	BadProperty.Name = "Value";
	BadProperty.Kind = Int32Kind;
	BadProperty.Flags = Replicated;
	BadProperty.LifetimeCondition = "COND_Missing";
	FRsScriptClassDescriptor BadDescriptor{};
	BadDescriptor.AbiVersion = ScriptAbiVersion;
	BadDescriptor.Size = sizeof(BadDescriptor);
	BadDescriptor.ClassName = BadNameUtf8.Get();
	BadDescriptor.BaseClassPath = BaseUtf8.Get();
	BadDescriptor.Properties = &BadProperty;
	BadDescriptor.PropertyCount = 1;
	AddExpectedError(TEXT("declares unknown lifetime condition"), EAutomationExpectedErrorFlags::Contains, 1);
	TestFalse(TEXT("Unknown lifetime conditions are rejected"), Host.RegisterScriptClass(&BadDescriptor));
	TestNull(TEXT("Rejected lifetime class is not published"), Host.FindScriptClass(FName(*BadName)));
	return true;
}

#endif // WITH_DEV_AUTOMATION_TESTS

#include "Runtime/RsRuntimeHost.h"

#if WITH_DEV_AUTOMATION_TESTS

#include "Misc/AutomationTest.h"
#include "Misc/Guid.h"
#include "Misc/ScopeExit.h"
#include "Engine/UserDefinedEnum.h"
#include "Types/RsClass.h"
#include "UObject/Class.h"
#include "UObject/EnumProperty.h"
#include "UObject/UObjectGlobals.h"
#include "UObject/UnrealType.h"

#include <limits>

IMPLEMENT_SIMPLE_AUTOMATION_TEST(FRsScriptEnumDefaultsTest, "Rureal.Runtime.ScriptEnumDefaults",
	EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

bool FRsScriptEnumDefaultsTest::RunTest(const FString& Parameters)
{
	(void)Parameters;
	using namespace Rureal::Interop;

	FRurealRuntimeHost Host;
	ON_SCOPE_EXIT { Host.ShutdownScriptClasses(); };
	Host.bEngineReady = true;
	const FString Suffix = FGuid::NewGuid().ToString(EGuidFormats::Digits);
	const FString EnumName = TEXT("ERsDefault") + Suffix;
	const FString LateEnumName = TEXT("ERsLateDefault") + Suffix;
	const FTCHARToUTF8 EnumPath(*(TEXT("/Script/RurealGenerated.") + EnumName));
	const FTCHARToUTF8 LateEnumPath(*(TEXT("/Script/RurealGenerated.") + LateEnumName));
	const FRsScriptEnumValueDescriptor Values[] = {{"Ready", 3}, {"Declared", 7}};
	auto RegisterEnum = [&](const FString& Name)
	{
		const FTCHARToUTF8 NameUtf8(*Name);
		FRsScriptEnumDescriptor Descriptor;
		Descriptor.AbiVersion = ScriptTypeAbiVersion;
		Descriptor.Size = sizeof(Descriptor);
		Descriptor.Name = NameUtf8.Get();
		Descriptor.Values = Values;
		Descriptor.ValueCount = UE_ARRAY_COUNT(Values);
		return Host.RegisterScriptEnum(&Descriptor);
	};
	if (!TestTrue(TEXT("Register an enum with no zero variant"), RegisterEnum(EnumName)))
	{
		return false;
	}
	const UEnum* Enum = Host.FindScriptEnum(FName(*EnumName));
	if (!TestNotNull(TEXT("Registered enum"), Enum))
	{
		return false;
	}
	const int64 GeneratedMax = Enum->GetMaxEnumValue();
	if (!TestTrue(TEXT("Fixture has a generated MAX but no zero variant"), GeneratedMax > 7 && !Enum->IsValidEnumValue(0)))
	{
		return false;
	}
	const UUserDefinedEnum* UserEnum = Cast<UUserDefinedEnum>(Enum);
	const FText* ReadyDisplay = UserEnum != nullptr
		? UserEnum->DisplayNameMap.Find(FName(*(EnumName + TEXT("::Ready")))) : nullptr;
	if (!TestTrue(TEXT("Enum entry displays its short variant name"),
		ReadyDisplay != nullptr && ReadyDisplay->ToString() == TEXT("Ready")))
	{
		return false;
	}

	FRsScriptTypeDescriptor EnumType;
	EnumType.Kind = static_cast<uint32>(EScriptTypeKind::Enum);
	EnumType.TypePath = EnumPath.Get();
	FRsScriptPropertyDescriptor Omitted;
	Omitted.Name = "Omitted";
	Omitted.Kind = EnumType.Kind;
	Omitted.TypeTree = &EnumType;
	FRsScriptPropertyDescriptor Declared = Omitted;
	Declared.Name = "Declared";
	Declared.DefaultValue = 7;
	FRsScriptClassDescriptor Class;
	Class.AbiVersion = ScriptAbiVersion;
	Class.Size = sizeof(Class);
	Class.BaseClassPath = "/Script/Engine.Actor";

	int32 Publications = 0;
	const FDelegateHandle Handle = Host.OnScriptClassRegistered.AddLambda([&Publications](UClass*) { ++Publications; });
	ON_SCOPE_EXIT { Host.OnScriptClassRegistered.Remove(Handle); };
	const auto TestUnpublished = [&](const FString& Name)
	{
		TestNull(TEXT("Rejected class is not registered"), Host.FindScriptClass(FName(*Name)));
		const FString Path = TEXT("/Script/RurealGenerated.") + Name + TEXT("_C");
		TestNull(TEXT("Rejected class never acquires a UE class object"), FindObject<UClass>(nullptr, *Path));
	};

	const auto Reject = [&](const TCHAR* Label, double Value, const ANSICHAR* String = nullptr)
	{
		const FString Name = TEXT("ARsRejectDefault") + FGuid::NewGuid().ToString(EGuidFormats::Digits);
		const FTCHARToUTF8 NameUtf8(*Name);
		FRsScriptPropertyDescriptor Property = Declared;
		Property.DefaultValue = Value;
		Property.DefaultString = String;
		Class.ClassName = NameUtf8.Get();
		Class.Properties = &Property;
		Class.PropertyCount = 1;

		AddExpectedError(TEXT("property 'Declared' has an invalid enum default"), EAutomationExpectedErrorFlags::Contains, 1);
		TestFalse(Label, Host.RegisterScriptClass(&Class));
		TestUnpublished(Name);
	};
	Reject(TEXT("Reject an unknown discriminant"), 2.0);
	Reject(TEXT("Reject UE's generated MAX"), static_cast<double>(GeneratedMax));
	Reject(TEXT("Reject a fraction that truncates to a variant"), 7.5);
	Reject(TEXT("Reject overflow that narrows to a variant"), 263.0);
	Reject(TEXT("Reject NaN"), std::numeric_limits<double>::quiet_NaN());
	Reject(TEXT("Reject infinity"), std::numeric_limits<double>::infinity());
	Reject(TEXT("Reject a string even when the numeric payload is zero"), 0.0, "Ready");

	// An unresolved enum is allowed at queue time, but not allowed to bypass compilation checks.
	{
		const FString Name = TEXT("ARsLateDefault") + Suffix;
		const FTCHARToUTF8 NameUtf8(*Name);
		FRsScriptPropertyDescriptor Late = Declared;
		Late.TypeTree = nullptr;
		Late.TypePath = LateEnumPath.Get();
		Late.DefaultValue = 7.5;
		Class.ClassName = NameUtf8.Get();
		Class.Properties = &Late;
		Host.bEngineReady = false;
		AddExpectedError(TEXT("property 'Declared' has an invalid enum default"), EAutomationExpectedErrorFlags::Contains, 1);
		if (!TestFalse(TEXT("Reject a fractional payload before its enum exists"), Host.RegisterScriptClass(&Class)))
		{
			return false;
		}
		Late.DefaultValue = 2.0;
		TestTrue(TEXT("Queue a descriptor before its enum exists"), Host.RegisterScriptClass(&Class));
		TestTrue(TEXT("Register the late enum"), RegisterEnum(LateEnumName));
		Host.bEngineReady = true;
		AddExpectedError(TEXT("property 'Declared' has an invalid enum default"), EAutomationExpectedErrorFlags::Contains, 1);
		AddExpectedError(TEXT("after dependency resolution"), EAutomationExpectedErrorFlags::Contains, 1);
		TestFalse(TEXT("Compilation rejects the unknown late enum default"), Host.ProcessPendingScriptClasses());
		TestUnpublished(Name);
	}
	TestEqual(TEXT("Invalid defaults did not broadcast class registration"), Publications, 0);

	const FString ValidName = TEXT("ARsValidDefault") + Suffix;
	const FTCHARToUTF8 ValidNameUtf8(*ValidName);
	const FRsScriptPropertyDescriptor Properties[] = {Omitted, Declared};
	Class.ClassName = ValidNameUtf8.Get();
	Class.Properties = Properties;
	Class.PropertyCount = UE_ARRAY_COUNT(Properties);
	if (!TestTrue(TEXT("Register a class with omitted and declared defaults"), Host.RegisterScriptClass(&Class)))
	{
		return false;
	}
	TestEqual(TEXT("The valid class was published once"), Publications, 1);
	URsClass* Registered = Host.FindScriptClass(FName(*ValidName));
	if (TestNotNull(TEXT("Registered class"), Registered))
	{
		UObject* CDO = Registered->GetDefaultObject(false);
		const FEnumProperty* OmittedProperty = FindFProperty<FEnumProperty>(Registered, TEXT("Omitted"));
		const FEnumProperty* DeclaredProperty = FindFProperty<FEnumProperty>(Registered, TEXT("Declared"));
		if (TestNotNull(TEXT("Class default object"), CDO)
			&& TestNotNull(TEXT("Omitted enum property"), OmittedProperty)
			&& TestNotNull(TEXT("Declared enum property"), DeclaredProperty))
		{
			const uint8* OmittedData = OmittedProperty->ContainerPtrToValuePtr<uint8>(CDO);
			const uint8* DeclaredData = DeclaredProperty->ContainerPtrToValuePtr<uint8>(CDO);
			TestEqual(TEXT("Omitted default retains zero even without a zero variant"),
				OmittedProperty->GetUnderlyingProperty()->GetUnsignedIntPropertyValue(OmittedData), uint64(0));
			TestEqual(TEXT("Declared byte default is written to the CDO"),
				DeclaredProperty->GetUnderlyingProperty()->GetUnsignedIntPropertyValue(DeclaredData), uint64(7));
		}
	}
	return true;
}

#endif

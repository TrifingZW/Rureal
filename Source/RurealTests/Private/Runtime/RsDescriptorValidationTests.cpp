#include "Runtime/RsRuntimeHost.h"
#include "RsTestFixture.h"

#include "Engine/MemberReference.h"
#include "Misc/AutomationTest.h"
#include "Misc/Guid.h"
#include "Rureal.h"
#include "Types/RsClass.h"
#include "UObject/Package.h"
#include "UObject/UnrealType.h"

#if WITH_DEV_AUTOMATION_TESTS

IMPLEMENT_SIMPLE_AUTOMATION_TEST(
	FRsDescriptorValidationTest,
	"Rureal.DescriptorRejections",
	EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

IMPLEMENT_SIMPLE_AUTOMATION_TEST(
	FRsDescriptorHeaderValidationTest,
	"Rureal.DescriptorHeaderRejections",
	EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

IMPLEMENT_SIMPLE_AUTOMATION_TEST(
	FRsDescriptorPayloadValidationTest,
	"Rureal.DescriptorPayloadRejections",
	EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

IMPLEMENT_SIMPLE_AUTOMATION_TEST(
	FRsDescriptorFunctionTableValidationTest,
	"Rureal.DescriptorFunctionTableRejections",
	EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

IMPLEMENT_SIMPLE_AUTOMATION_TEST(
	FRsScriptDelegateSignatureReferenceTest,
	"Rureal.Runtime.ScriptDelegateSignatureReference",
	EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

namespace
{
	int32 RsDummyInvoke(uint64, const Rureal::Interop::FRsScriptCallContext*)
	{
		return 0;
	}

	int32 RsDummyValidate(uint64, const Rureal::Interop::FRsScriptCallContext*)
	{
		return 0;
	}

	void RsDummyInstance(uint64)
	{
	}

	template <typename TDescriptor>
	void TestScriptTypeDescriptorHeader(
		FAutomationTestBase& Test, FRurealRuntimeHost& Host, const TCHAR* TypeName,
		bool (FRurealRuntimeHost::*Register)(const TDescriptor*))
	{
		using Rureal::Interop::ScriptTypeAbiVersion;
		constexpr int32 HeaderSize = 8;
		// This input has no descriptor body, even though its ABI version is current.
		alignas(TDescriptor) const int32 ShortHeader[] = {ScriptTypeAbiVersion, HeaderSize};
		static_assert(sizeof(ShortHeader) == HeaderSize);

		TDescriptor WrongVersion{};
		WrongVersion.AbiVersion = ScriptTypeAbiVersion + 1;
		WrongVersion.Size = static_cast<int32>(sizeof(TDescriptor));

		Test.AddExpectedError(FString::Printf(TEXT("Script %s rejected: descriptor ABI/size mismatch."), TypeName),
			EAutomationExpectedErrorFlags::Contains, 2);
		Test.TestFalse(FString::Printf(TEXT("%s rejects an 8-byte header without a body"), TypeName),
			(Host.*Register)(reinterpret_cast<const TDescriptor*>(ShortHeader)));
		Test.TestFalse(FString::Printf(TEXT("%s rejects a full-size descriptor with the wrong ABI version"), TypeName),
			(Host.*Register)(&WrongVersion));
	}
}

bool FRsDescriptorHeaderValidationTest::RunTest(const FString& Parameters)
{
	(void)Parameters;
	FRurealRuntimeHost& Host = FRurealModule::Get().GetRuntimeHost();
	TestScriptTypeDescriptorHeader(*this, Host, TEXT("enum"), &FRurealRuntimeHost::RegisterScriptEnum);
	TestScriptTypeDescriptorHeader(*this, Host, TEXT("struct"), &FRurealRuntimeHost::RegisterScriptStruct);
	TestScriptTypeDescriptorHeader(*this, Host, TEXT("interface"), &FRurealRuntimeHost::RegisterScriptInterface);
	TestScriptTypeDescriptorHeader(*this, Host, TEXT("delegate"), &FRurealRuntimeHost::RegisterScriptDelegate);
	return true;
}

bool FRsDescriptorValidationTest::RunTest(const FString& Parameters)
{
	(void)Parameters;
	FRurealRuntimeHost& Host = FRurealModule::Get().GetRuntimeHost();
	const FString Suffix = FGuid::NewGuid().ToString(EGuidFormats::Digits);
	const uint32 Int32Kind = static_cast<uint32>(Rureal::Interop::EScriptTypeKind::Int32);

	{
		const FString Name = FString::Printf(TEXT("ERsOutOfRange%s"), *Suffix);
		FTCHARToUTF8 NameUtf8(*Name);
		const Rureal::Interop::FRsScriptEnumValueDescriptor Values[] = {
			{"First", static_cast<int64>(MAX_uint8) + 1, nullptr, 0},
		};
		Rureal::Interop::FRsScriptEnumDescriptor Descriptor;
		Descriptor.AbiVersion = Rureal::Interop::ScriptTypeAbiVersion;
		Descriptor.Size = sizeof(Descriptor);
		Descriptor.Name = NameUtf8.Get();
		Descriptor.Values = Values;
		Descriptor.ValueCount = UE_ARRAY_COUNT(Values);

		AddExpectedError(TEXT("invalid name or Blueprint byte discriminant"), EAutomationExpectedErrorFlags::Contains, 1);
		TestFalse(TEXT("out-of-range enum discriminants are rejected"), Host.RegisterScriptEnum(&Descriptor));
		TestNull(TEXT("rejected out-of-range enum is not registered"), Host.FindScriptEnum(FName(*Name)));
	}

	{
		const FString Name = FString::Printf(TEXT("ERsDupEnum%s"), *Suffix);
		FTCHARToUTF8 NameUtf8(*Name);
		const Rureal::Interop::FRsScriptEnumValueDescriptor Values[] = {
			{"First", 1, nullptr, 0},
			{"Second", 1, nullptr, 0},
		};
		Rureal::Interop::FRsScriptEnumDescriptor Descriptor;
		Descriptor.AbiVersion = Rureal::Interop::ScriptTypeAbiVersion;
		Descriptor.Size = sizeof(Descriptor);
		Descriptor.Name = NameUtf8.Get();
		Descriptor.Values = Values;
		Descriptor.ValueCount = UE_ARRAY_COUNT(Values);

		AddExpectedError(TEXT("duplicate value name or discriminant"), EAutomationExpectedErrorFlags::Contains, 1);
		TestFalse(TEXT("duplicate enum discriminants are rejected"), Host.RegisterScriptEnum(&Descriptor));
		TestNull(TEXT("rejected enum is not registered"), Host.FindScriptEnum(FName(*Name)));
	}

	{
		const FString Name = FString::Printf(TEXT("FRsDupStruct%s"), *Suffix);
		FTCHARToUTF8 NameUtf8(*Name);
		Rureal::Interop::FRsScriptStructFieldDescriptor Fields[2];
		Fields[0].Name = "Value";
		Fields[0].Kind = Int32Kind;
		Fields[1].Name = "Value";
		Fields[1].Kind = Int32Kind;
		Rureal::Interop::FRsScriptStructDescriptor Descriptor;
		Descriptor.AbiVersion = Rureal::Interop::ScriptTypeAbiVersion;
		Descriptor.Size = sizeof(Descriptor);
		Descriptor.Name = NameUtf8.Get();
		Descriptor.Fields = Fields;
		Descriptor.FieldCount = UE_ARRAY_COUNT(Fields);

		AddExpectedError(TEXT("empty or duplicate field name"), EAutomationExpectedErrorFlags::Contains, 1);
		TestFalse(TEXT("duplicate struct fields are rejected"), Host.RegisterScriptStruct(&Descriptor));
		TestNull(TEXT("rejected struct is not registered"), Host.FindScriptStruct(FName(*Name)));
	}

	{
		const FString Name = FString::Printf(TEXT("FRsBadStruct%s"), *Suffix);
		FTCHARToUTF8 NameUtf8(*Name);
		Rureal::Interop::FRsScriptStructFieldDescriptor Fields[1];
		Fields[0].Name = "Value";
		Fields[0].Kind = 0xFFFF;
		Rureal::Interop::FRsScriptStructDescriptor Descriptor;
		Descriptor.AbiVersion = Rureal::Interop::ScriptTypeAbiVersion;
		Descriptor.Size = sizeof(Descriptor);
		Descriptor.Name = NameUtf8.Get();
		Descriptor.Fields = Fields;
		Descriptor.FieldCount = UE_ARRAY_COUNT(Fields);

		AddExpectedError(FString::Printf(TEXT("Script struct '%s' field 0: member 'Value' has unsupported type"), *Name), EAutomationExpectedErrorFlags::Contains, 1);
		TestFalse(TEXT("unsupported struct fields are rejected before mutation"), Host.RegisterScriptStruct(&Descriptor));
		TestNull(TEXT("unsupported struct is not registered"), Host.FindScriptStruct(FName(*Name)));
	}

	{
		const FString Name = FString::Printf(TEXT("FRsMismatchedTypeTree%s"), *Suffix);
		FTCHARToUTF8 NameUtf8(*Name);
		Rureal::Interop::FRsScriptTypeDescriptor Tree;
		Tree.Kind = static_cast<uint32>(Rureal::Interop::EScriptTypeKind::Float);
		Rureal::Interop::FRsScriptStructFieldDescriptor Field;
		Field.Name = "Value";
		Field.Kind = Int32Kind;
		Field.TypeTree = &Tree;
		Rureal::Interop::FRsScriptStructDescriptor Descriptor;
		Descriptor.AbiVersion = Rureal::Interop::ScriptTypeAbiVersion;
		Descriptor.Size = sizeof(Descriptor);
		Descriptor.Name = NameUtf8.Get();
		Descriptor.Fields = &Field;
		Descriptor.FieldCount = 1;

		AddExpectedError(FString::Printf(TEXT("Script struct '%s' field 0: member 'Value' has unsupported type %u or a mismatched type tree"), *Name, Field.Kind), EAutomationExpectedErrorFlags::Contains, 1);
		TestFalse(TEXT("the field tag must agree with the type tree"), Host.RegisterScriptStruct(&Descriptor));
		TestNull(TEXT("rejected struct is not registered"), Host.FindScriptStruct(FName(*Name)));
	}

	{
		const FString Name = FString::Printf(TEXT("IRsDupInterface%s"), *Suffix);
		FTCHARToUTF8 NameUtf8(*Name);
		Rureal::Interop::FRsScriptFunctionDescriptor Functions[2];
		Functions[0].Name = "Probe";
		Functions[1].Name = "Probe";
		Rureal::Interop::FRsScriptInterfaceDescriptor Descriptor;
		Descriptor.AbiVersion = Rureal::Interop::ScriptTypeAbiVersion;
		Descriptor.Size = sizeof(Descriptor);
		Descriptor.Name = NameUtf8.Get();
		Descriptor.Functions = Functions;
		Descriptor.FunctionCount = UE_ARRAY_COUNT(Functions);

		AddExpectedError(TEXT("empty or duplicate function name"), EAutomationExpectedErrorFlags::Contains, 1);
		TestFalse(TEXT("duplicate interface functions are rejected"), Host.RegisterScriptInterface(&Descriptor));
		TestNull(TEXT("rejected interface is not registered"), Host.FindScriptInterface(FName(*Name)));
	}

	{
		const FString Name = FString::Printf(TEXT("FRsDupDelegate%s"), *Suffix);
		FTCHARToUTF8 NameUtf8(*Name);
		Rureal::Interop::FRsScriptParamDescriptor Params[2];
		Params[0].Name = "Value";
		Params[0].Kind = Int32Kind;
		Params[1].Name = "Value";
		Params[1].Kind = Int32Kind;
		Rureal::Interop::FRsScriptDelegateDescriptor Descriptor;
		Descriptor.AbiVersion = Rureal::Interop::ScriptTypeAbiVersion;
		Descriptor.Size = sizeof(Descriptor);
		Descriptor.Name = NameUtf8.Get();
		Descriptor.Params = Params;
		Descriptor.ParamCount = UE_ARRAY_COUNT(Params);

		AddExpectedError(TEXT("invalid or duplicate parameter"), EAutomationExpectedErrorFlags::Contains, 1);
		TestFalse(TEXT("duplicate delegate parameters are rejected"), Host.RegisterScriptDelegate(&Descriptor));
		TestNull(TEXT("rejected delegate is not registered"), Host.FindScriptDelegate(FName(*Name)));
	}

	{
		const FString Name = FString::Printf(TEXT("ABadAccessor%s"), *Suffix);
		FTCHARToUTF8 NameUtf8(*Name);
		const FString BasePath(TEXT("/Script/Engine.Actor"));
		FTCHARToUTF8 BaseUtf8(*BasePath);
		Rureal::Interop::FRsScriptPropertyDescriptor Property;
		Property.Name = "Value";
		Property.Kind = Int32Kind;
		Property.Getter = "MissingGetter";
		Rureal::Interop::FRsScriptClassDescriptor Descriptor;
		Descriptor.AbiVersion = Rureal::Interop::ScriptAbiVersion;
		Descriptor.Size = sizeof(Descriptor);
		Descriptor.ClassName = NameUtf8.Get();
		Descriptor.BaseClassPath = BaseUtf8.Get();
		Descriptor.Properties = &Property;
		Descriptor.PropertyCount = 1;

		AddExpectedError(TEXT("is not a registered function"), EAutomationExpectedErrorFlags::Contains, 1);
		TestFalse(TEXT("a missing property getter rejects the class"), Host.RegisterScriptClass(&Descriptor));
		TestNull(TEXT("the rejected class is not registered"), Host.FindScriptClass(FName(*Name)));
	}

	{
		const FString Name = FString::Printf(TEXT("ARsBadSetterType%s"), *Suffix);
		FTCHARToUTF8 NameUtf8(*Name);
		const FString BasePath(TEXT("/Script/Engine.Actor"));
		FTCHARToUTF8 BaseUtf8(*BasePath);
		Rureal::Interop::FRsScriptParamDescriptor Param;
		Param.Name = "NewValue";
		Param.Kind = static_cast<uint32>(Rureal::Interop::EScriptTypeKind::Float);
		Rureal::Interop::FRsScriptFunctionDescriptor Function;
		Function.Name = "SetProbeValue";
		Function.Params = &Param;
		Function.ParamCount = 1;
		Function.Invoke = &RsDummyInvoke;
		Rureal::Interop::FRsScriptPropertyDescriptor Property;
		Property.Name = "ProbeValue";
		Property.Kind = Int32Kind;
		Property.Setter = Function.Name;
		Rureal::Interop::FRsScriptClassDescriptor Descriptor;
		Descriptor.AbiVersion = Rureal::Interop::ScriptAbiVersion;
		Descriptor.Size = sizeof(Descriptor);
		Descriptor.ClassName = NameUtf8.Get();
		Descriptor.BaseClassPath = BaseUtf8.Get();
		Descriptor.Functions = &Function;
		Descriptor.FunctionCount = 1;
		Descriptor.Properties = &Property;
		Descriptor.PropertyCount = 1;

		AddExpectedError(TEXT("property 'ProbeValue': setter 'SetProbeValue' must take exactly one property-typed parameter."),
			EAutomationExpectedErrorFlags::Contains, 1);
		TestFalse(TEXT("a setter taking a float for an int32 property rejects the class"),
			Host.RegisterScriptClass(&Descriptor));
		TestNull(TEXT("the class with the mismatched setter is not registered"), Host.FindScriptClass(FName(*Name)));
	}

	{
		const FString Name = FString::Printf(TEXT("ARsFieldNotify%s"), *Suffix);
		FTCHARToUTF8 NameUtf8(*Name);
		const FString BasePath(TEXT("/Script/Engine.Actor"));
		FTCHARToUTF8 BaseUtf8(*BasePath);
		Rureal::Interop::FRsScriptPropertyDescriptor Property;
		Property.Name = "Value";
		Property.Kind = Int32Kind;
		Property.Flags = static_cast<uint32>(Rureal::Interop::EScriptPropertyFlags::FieldNotify);
		Rureal::Interop::FRsScriptClassDescriptor Descriptor;
		Descriptor.AbiVersion = Rureal::Interop::ScriptAbiVersion;
		Descriptor.Size = sizeof(Descriptor);
		Descriptor.ClassName = NameUtf8.Get();
		Descriptor.BaseClassPath = BaseUtf8.Get();
		Descriptor.Properties = &Property;
		Descriptor.PropertyCount = 1;

		AddExpectedError(TEXT("requests FieldNotify"), EAutomationExpectedErrorFlags::Contains, 1);
		TestFalse(TEXT("FieldNotify properties on dynamic script classes are rejected"),
			Host.RegisterScriptClass(&Descriptor));
		TestNull(TEXT("the FieldNotify class is not registered"), Host.FindScriptClass(FName(*Name)));
	}

	{
		const FString Name = FString::Printf(TEXT("ARsDupFunction%s"), *Suffix);
		FTCHARToUTF8 NameUtf8(*Name);
		const FString BasePath(TEXT("/Script/Engine.Actor"));
		FTCHARToUTF8 BaseUtf8(*BasePath);
		Rureal::Interop::FRsScriptFunctionDescriptor Functions[2];
		Functions[0].Name = "Probe";
		Functions[0].Invoke = &RsDummyInvoke;
		Functions[1].Name = "Probe";
		Functions[1].Invoke = &RsDummyInvoke;
		Rureal::Interop::FRsScriptClassDescriptor Descriptor;
		Descriptor.AbiVersion = Rureal::Interop::ScriptAbiVersion;
		Descriptor.Size = sizeof(Descriptor);
		Descriptor.ClassName = NameUtf8.Get();
		Descriptor.BaseClassPath = BaseUtf8.Get();
		Descriptor.Functions = Functions;
		Descriptor.FunctionCount = UE_ARRAY_COUNT(Functions);

		AddExpectedError(TEXT("invalid or duplicate function"), EAutomationExpectedErrorFlags::Contains, 1);
		TestFalse(TEXT("duplicate class functions are rejected"), Host.RegisterScriptClass(&Descriptor));
		TestNull(TEXT("the class with duplicate functions is not registered"), Host.FindScriptClass(FName(*Name)));
	}

	{
		const FString Name = FString::Printf(TEXT("ARsEmptyFunction%s"), *Suffix);
		FTCHARToUTF8 NameUtf8(*Name);
		const FString BasePath(TEXT("/Script/Engine.Actor"));
		FTCHARToUTF8 BaseUtf8(*BasePath);
		Rureal::Interop::FRsScriptFunctionDescriptor Function;
		Function.Invoke = &RsDummyInvoke;
		Rureal::Interop::FRsScriptClassDescriptor Descriptor;
		Descriptor.AbiVersion = Rureal::Interop::ScriptAbiVersion;
		Descriptor.Size = sizeof(Descriptor);
		Descriptor.ClassName = NameUtf8.Get();
		Descriptor.BaseClassPath = BaseUtf8.Get();
		Descriptor.Functions = &Function;
		Descriptor.FunctionCount = 1;

		AddExpectedError(TEXT("invalid or duplicate function"), EAutomationExpectedErrorFlags::Contains, 1);
		TestFalse(TEXT("empty class function names are rejected"), Host.RegisterScriptClass(&Descriptor));
		TestNull(TEXT("the class with an empty function is not registered"), Host.FindScriptClass(FName(*Name)));
	}

	{
		const FString Name = FString::Printf(TEXT("ARsDupParam%s"), *Suffix);
		FTCHARToUTF8 NameUtf8(*Name);
		const FString BasePath(TEXT("/Script/Engine.Actor"));
		FTCHARToUTF8 BaseUtf8(*BasePath);
		Rureal::Interop::FRsScriptParamDescriptor Params[2];
		Params[0].Name = "Value";
		Params[0].Kind = Int32Kind;
		Params[1].Name = "Value";
		Params[1].Kind = Int32Kind;
		Rureal::Interop::FRsScriptFunctionDescriptor Function;
		Function.Name = "Probe";
		Function.Params = Params;
		Function.ParamCount = UE_ARRAY_COUNT(Params);
		Function.Invoke = &RsDummyInvoke;
		Rureal::Interop::FRsScriptClassDescriptor Descriptor;
		Descriptor.AbiVersion = Rureal::Interop::ScriptAbiVersion;
		Descriptor.Size = sizeof(Descriptor);
		Descriptor.ClassName = NameUtf8.Get();
		Descriptor.BaseClassPath = BaseUtf8.Get();
		Descriptor.Functions = &Function;
		Descriptor.FunctionCount = 1;

		AddExpectedError(TEXT("invalid or duplicate parameter"), EAutomationExpectedErrorFlags::Contains, 1);
		TestFalse(TEXT("duplicate class function parameters are rejected"), Host.RegisterScriptClass(&Descriptor));
		TestNull(TEXT("the class with duplicate parameters is not registered"), Host.FindScriptClass(FName(*Name)));
	}

	{
		const FString Name = FString::Printf(TEXT("ARsDupProperty%s"), *Suffix);
		FTCHARToUTF8 NameUtf8(*Name);
		const FString BasePath(TEXT("/Script/Engine.Actor"));
		FTCHARToUTF8 BaseUtf8(*BasePath);
		Rureal::Interop::FRsScriptPropertyDescriptor Properties[2];
		Properties[0].Name = "Value";
		Properties[0].Kind = Int32Kind;
		Properties[1].Name = "Value";
		Properties[1].Kind = Int32Kind;
		Rureal::Interop::FRsScriptClassDescriptor Descriptor;
		Descriptor.AbiVersion = Rureal::Interop::ScriptAbiVersion;
		Descriptor.Size = sizeof(Descriptor);
		Descriptor.ClassName = NameUtf8.Get();
		Descriptor.BaseClassPath = BaseUtf8.Get();
		Descriptor.Properties = Properties;
		Descriptor.PropertyCount = UE_ARRAY_COUNT(Properties);

		AddExpectedError(TEXT("invalid or duplicate property"), EAutomationExpectedErrorFlags::Contains, 1);
		TestFalse(TEXT("duplicate class properties are rejected"), Host.RegisterScriptClass(&Descriptor));
		TestNull(TEXT("the class with duplicate properties is not registered"), Host.FindScriptClass(FName(*Name)));
	}

	{
		const FString Name = FString::Printf(TEXT("ARsBadProperty%s"), *Suffix);
		FTCHARToUTF8 NameUtf8(*Name);
		const FString BasePath(TEXT("/Script/Engine.Actor"));
		FTCHARToUTF8 BaseUtf8(*BasePath);
		Rureal::Interop::FRsScriptPropertyDescriptor Property;
		Property.Name = "Value";
		Property.Kind = 0xFFFF;
		Rureal::Interop::FRsScriptClassDescriptor Descriptor;
		Descriptor.AbiVersion = Rureal::Interop::ScriptAbiVersion;
		Descriptor.Size = sizeof(Descriptor);
		Descriptor.ClassName = NameUtf8.Get();
		Descriptor.BaseClassPath = BaseUtf8.Get();
		Descriptor.Properties = &Property;
		Descriptor.PropertyCount = 1;

		AddExpectedError(TEXT("unsupported declared type"), EAutomationExpectedErrorFlags::Contains, 1);
		TestFalse(TEXT("unsupported class property types are rejected"), Host.RegisterScriptClass(&Descriptor));
		TestNull(TEXT("the class with an unsupported property is not registered"), Host.FindScriptClass(FName(*Name)));
	}

	{
		UClass* const ScriptBase = Host.FindScriptClass(FName(TestFixtureActorName()));
		if (ScriptBase != nullptr)
		{
			const FString Name = FString::Printf(TEXT("AChildOfScript%s"), *Suffix);
			FTCHARToUTF8 NameUtf8(*Name);
			const FString BasePath = ScriptBase->GetPathName();
			FTCHARToUTF8 BaseUtf8(*BasePath);
			Rureal::Interop::FRsScriptClassDescriptor Descriptor;
			Descriptor.AbiVersion = Rureal::Interop::ScriptAbiVersion;
			Descriptor.Size = sizeof(Descriptor);
			Descriptor.ClassName = NameUtf8.Get();
			Descriptor.BaseClassPath = BaseUtf8.Get();

			AddExpectedError(TEXT("deriving from script class"), EAutomationExpectedErrorFlags::Contains, 1);
			TestFalse(TEXT("script-on-script inheritance is rejected until dispatch supports it"),
				Host.RegisterScriptClass(&Descriptor));
			TestNull(TEXT("the rejected derived class is not registered"), Host.FindScriptClass(FName(*Name)));
		}
	}

	return true;
}

bool FRsScriptDelegateSignatureReferenceTest::RunTest(const FString& Parameters)
{
	(void)Parameters;
	using namespace Rureal::Interop;
	FRurealRuntimeHost& Host = FRurealModule::Get().GetRuntimeHost();
	const FString Name = FString::Printf(TEXT("FRsBlueprintSignal%s"), *FGuid::NewGuid().ToString(EGuidFormats::Digits));
	const FString Path = FString::Printf(TEXT("/Script/RurealGenerated.%s"), *Name);
	const FTCHARToUTF8 NameUtf8(*Name);
	const FTCHARToUTF8 PathUtf8(*Path);
	FRsScriptParamDescriptor Param{};
	Param.Name = "Value";
	Param.Kind = static_cast<uint32>(EScriptTypeKind::Int32);
	FRsScriptDelegateDescriptor Descriptor{};
	Descriptor.AbiVersion = ScriptTypeAbiVersion;
	Descriptor.Size = sizeof(Descriptor);
	Descriptor.Name = NameUtf8.Get();
	Descriptor.Path = PathUtf8.Get();
	Descriptor.Params = &Param;
	Descriptor.ParamCount = 1;
	if (!TestTrue(TEXT("A script delegate registers"), Host.RegisterScriptDelegate(&Descriptor)))
	{
		return false;
	}
	UFunction* Signature = Host.FindScriptDelegate(FName(*Name));
	const FString ExpectedName = Name.RightChop(1) + HEADER_GENERATED_DELEGATE_SIGNATURE_SUFFIX;
	if (!TestTrue(TEXT("The delegate signature keeps UHT's generated name and package outer"),
		Signature != nullptr && Signature->GetName() == ExpectedName
		&& Cast<UPackage>(Signature->GetOuter()) != nullptr))
	{
		return false;
	}
	FSimpleMemberReference Reference;
	FMemberReference::FillSimpleMemberReference<UFunction>(Signature, Reference);
	TestTrue(TEXT("The blueprint pin reference resolves to the signature"),
		FMemberReference::ResolveSimpleMemberReference<UFunction>(Reference) == Signature);
	return true;
}

bool FRsDescriptorPayloadValidationTest::RunTest(const FString& Parameters)
{
	(void)Parameters;
	FRurealRuntimeHost& Host = FRurealModule::Get().GetRuntimeHost();
	const FString Suffix = FGuid::NewGuid().ToString(EGuidFormats::Digits);
	const uint32 Int32Kind = static_cast<uint32>(Rureal::Interop::EScriptTypeKind::Int32);

	{
		const FString Name = FString::Printf(TEXT("ERsValueMetaPair%s"), *Suffix);
		FTCHARToUTF8 NameUtf8(*Name);
		Rureal::Interop::FRsScriptEnumValueDescriptor Value;
		Value.Name = "First";
		Value.Value = 1;
		Value.MetadataCount = 1;
		Rureal::Interop::FRsScriptEnumDescriptor Descriptor;
		Descriptor.AbiVersion = Rureal::Interop::ScriptTypeAbiVersion;
		Descriptor.Size = sizeof(Descriptor);
		Descriptor.Name = NameUtf8.Get();
		Descriptor.Values = &Value;
		Descriptor.ValueCount = 1;

		AddExpectedError(TEXT("invalid metadata table"), EAutomationExpectedErrorFlags::Contains, 1);
		TestFalse(TEXT("an enum value metadata count without a table is rejected"),
			Host.RegisterScriptEnum(&Descriptor));
		TestNull(TEXT("the rejected enum is not registered"), Host.FindScriptEnum(FName(*Name)));
	}

	{
		const FString Name = FString::Printf(TEXT("ERsMetaPair%s"), *Suffix);
		FTCHARToUTF8 NameUtf8(*Name);
		Rureal::Interop::FRsScriptEnumValueDescriptor Value;
		Value.Name = "First";
		Value.Value = 1;
		Rureal::Interop::FRsScriptEnumDescriptor Descriptor;
		Descriptor.AbiVersion = Rureal::Interop::ScriptTypeAbiVersion;
		Descriptor.Size = sizeof(Descriptor);
		Descriptor.Name = NameUtf8.Get();
		Descriptor.Values = &Value;
		Descriptor.ValueCount = 1;
		Descriptor.MetadataCount = 1;

		AddExpectedError(TEXT("invalid metadata table"), EAutomationExpectedErrorFlags::Contains, 1);
		TestFalse(TEXT("an enum metadata count without a table is rejected"),
			Host.RegisterScriptEnum(&Descriptor));
		TestNull(TEXT("the rejected enum is not registered"), Host.FindScriptEnum(FName(*Name)));
	}

	{
		const FString Name = FString::Printf(TEXT("FRsNegativeFields%s"), *Suffix);
		FTCHARToUTF8 NameUtf8(*Name);
		Rureal::Interop::FRsScriptStructDescriptor Descriptor;
		Descriptor.AbiVersion = Rureal::Interop::ScriptTypeAbiVersion;
		Descriptor.Size = sizeof(Descriptor);
		Descriptor.Name = NameUtf8.Get();
		Descriptor.FieldCount = -1;

		AddExpectedError(TEXT("invalid field table"), EAutomationExpectedErrorFlags::Contains, 1);
		TestFalse(TEXT("a negative struct field count is rejected"),
			Host.RegisterScriptStruct(&Descriptor));
		TestNull(TEXT("the rejected struct is not registered"), Host.FindScriptStruct(FName(*Name)));
	}

	{
		const FString Name = FString::Printf(TEXT("FRsFieldMetaPair%s"), *Suffix);
		FTCHARToUTF8 NameUtf8(*Name);
		Rureal::Interop::FRsScriptStructFieldDescriptor Field;
		Field.Name = "Value";
		Field.Kind = Int32Kind;
		Field.MetadataCount = 1;
		Rureal::Interop::FRsScriptStructDescriptor Descriptor;
		Descriptor.AbiVersion = Rureal::Interop::ScriptTypeAbiVersion;
		Descriptor.Size = sizeof(Descriptor);
		Descriptor.Name = NameUtf8.Get();
		Descriptor.Fields = &Field;
		Descriptor.FieldCount = 1;

		AddExpectedError(TEXT("invalid metadata table"), EAutomationExpectedErrorFlags::Contains, 1);
		TestFalse(TEXT("a struct field metadata count without a table is rejected"),
			Host.RegisterScriptStruct(&Descriptor));
		TestNull(TEXT("the rejected struct is not registered"), Host.FindScriptStruct(FName(*Name)));
	}

	{
		const FString Name = FString::Printf(TEXT("IRsNegativeFunctions%s"), *Suffix);
		FTCHARToUTF8 NameUtf8(*Name);
		Rureal::Interop::FRsScriptInterfaceDescriptor Descriptor;
		Descriptor.AbiVersion = Rureal::Interop::ScriptTypeAbiVersion;
		Descriptor.Size = sizeof(Descriptor);
		Descriptor.Name = NameUtf8.Get();
		Descriptor.FunctionCount = -1;

		AddExpectedError(TEXT("invalid function table"), EAutomationExpectedErrorFlags::Contains, 1);
		TestFalse(TEXT("a negative interface function count is rejected"),
			Host.RegisterScriptInterface(&Descriptor));
		TestNull(TEXT("the rejected interface is not registered"), Host.FindScriptInterface(FName(*Name)));
	}

	{
		const FString Name = FString::Printf(TEXT("FRsDelegateParamPair%s"), *Suffix);
		FTCHARToUTF8 NameUtf8(*Name);
		Rureal::Interop::FRsScriptDelegateDescriptor Descriptor;
		Descriptor.AbiVersion = Rureal::Interop::ScriptTypeAbiVersion;
		Descriptor.Size = sizeof(Descriptor);
		Descriptor.Name = NameUtf8.Get();
		Descriptor.ParamCount = 1;

		AddExpectedError(TEXT("invalid parameter table"), EAutomationExpectedErrorFlags::Contains, 1);
		TestFalse(TEXT("a delegate parameter count without a table is rejected"),
			Host.RegisterScriptDelegate(&Descriptor));
		TestNull(TEXT("the rejected delegate is not registered"), Host.FindScriptDelegate(FName(*Name)));
	}

	{
		const FString Name = FString::Printf(TEXT("FRsDelegateMetaPair%s"), *Suffix);
		FTCHARToUTF8 NameUtf8(*Name);
		Rureal::Interop::FRsScriptParamDescriptor Param;
		Param.Name = "Value";
		Param.Kind = Int32Kind;
		Param.MetadataCount = 1;
		Rureal::Interop::FRsScriptDelegateDescriptor Descriptor;
		Descriptor.AbiVersion = Rureal::Interop::ScriptTypeAbiVersion;
		Descriptor.Size = sizeof(Descriptor);
		Descriptor.Name = NameUtf8.Get();
		Descriptor.Params = &Param;
		Descriptor.ParamCount = 1;

		AddExpectedError(TEXT("invalid metadata table"), EAutomationExpectedErrorFlags::Contains, 1);
		TestFalse(TEXT("a delegate parameter metadata count without a table is rejected"),
			Host.RegisterScriptDelegate(&Descriptor));
		TestNull(TEXT("the rejected delegate is not registered"), Host.FindScriptDelegate(FName(*Name)));
	}

	{
		const FString Name = FString::Printf(TEXT("ARsFunctionPair%s"), *Suffix);
		FTCHARToUTF8 NameUtf8(*Name);
		const FString BasePath(TEXT("/Script/Engine.Actor"));
		FTCHARToUTF8 BaseUtf8(*BasePath);
		Rureal::Interop::FRsScriptClassDescriptor Descriptor;
		Descriptor.AbiVersion = Rureal::Interop::ScriptAbiVersion;
		Descriptor.Size = sizeof(Descriptor);
		Descriptor.ClassName = NameUtf8.Get();
		Descriptor.BaseClassPath = BaseUtf8.Get();
		Descriptor.FunctionCount = 1;

		AddExpectedError(TEXT("invalid function table"), EAutomationExpectedErrorFlags::Contains, 1);
		TestFalse(TEXT("a class function count without a table is rejected"),
			Host.RegisterScriptClass(&Descriptor));
		TestNull(TEXT("the rejected class is not registered"), Host.FindScriptClass(FName(*Name)));
	}

	{
		const FString Name = FString::Printf(TEXT("ARsInterfacePair%s"), *Suffix);
		FTCHARToUTF8 NameUtf8(*Name);
		const FString BasePath(TEXT("/Script/Engine.Actor"));
		FTCHARToUTF8 BaseUtf8(*BasePath);
		Rureal::Interop::FRsScriptClassDescriptor Descriptor;
		Descriptor.AbiVersion = Rureal::Interop::ScriptAbiVersion;
		Descriptor.Size = sizeof(Descriptor);
		Descriptor.ClassName = NameUtf8.Get();
		Descriptor.BaseClassPath = BaseUtf8.Get();
		Descriptor.InterfaceCount = 1;

		AddExpectedError(TEXT("invalid interface table"), EAutomationExpectedErrorFlags::Contains, 1);
		TestFalse(TEXT("a class interface count without a table is rejected"),
			Host.RegisterScriptClass(&Descriptor));
		TestNull(TEXT("the rejected class is not registered"), Host.FindScriptClass(FName(*Name)));
	}

	{
		const FString Name = FString::Printf(TEXT("ARsParamPair%s"), *Suffix);
		FTCHARToUTF8 NameUtf8(*Name);
		const FString BasePath(TEXT("/Script/Engine.Actor"));
		FTCHARToUTF8 BaseUtf8(*BasePath);
		Rureal::Interop::FRsScriptFunctionDescriptor Function;
		Function.Name = "Probe";
		Function.Invoke = &RsDummyInvoke;
		Function.ParamCount = 1;
		Rureal::Interop::FRsScriptClassDescriptor Descriptor;
		Descriptor.AbiVersion = Rureal::Interop::ScriptAbiVersion;
		Descriptor.Size = sizeof(Descriptor);
		Descriptor.ClassName = NameUtf8.Get();
		Descriptor.BaseClassPath = BaseUtf8.Get();
		Descriptor.Functions = &Function;
		Descriptor.FunctionCount = 1;

		AddExpectedError(TEXT("invalid parameter table"), EAutomationExpectedErrorFlags::Contains, 1);
		TestFalse(TEXT("a class function parameter count without a table is rejected"),
			Host.RegisterScriptClass(&Descriptor));
		TestNull(TEXT("the rejected class is not registered"), Host.FindScriptClass(FName(*Name)));
	}

	{
		const FString Name = FString::Printf(TEXT("ARsValidationPair%s"), *Suffix);
		FTCHARToUTF8 NameUtf8(*Name);
		const FString BasePath(TEXT("/Script/Engine.Actor"));
		FTCHARToUTF8 BaseUtf8(*BasePath);
		Rureal::Interop::FRsScriptFunctionDescriptor Function;
		Function.Name = "Probe";
		Function.Invoke = &RsDummyInvoke;
		Function.Validate = &RsDummyValidate;
		Rureal::Interop::FRsScriptClassDescriptor Descriptor;
		Descriptor.AbiVersion = Rureal::Interop::ScriptAbiVersion;
		Descriptor.Size = sizeof(Descriptor);
		Descriptor.ClassName = NameUtf8.Get();
		Descriptor.BaseClassPath = BaseUtf8.Get();
		Descriptor.Functions = &Function;
		Descriptor.FunctionCount = 1;

		AddExpectedError(TEXT("validation callback must be present exactly when WithValidation is declared"),
			EAutomationExpectedErrorFlags::Contains, 1);
		TestFalse(TEXT("a validation callback without the WithValidation flag is rejected"),
			Host.RegisterScriptClass(&Descriptor));
		TestNull(TEXT("the rejected class is not registered"), Host.FindScriptClass(FName(*Name)));
	}

	{
		const FString Name = FString::Printf(TEXT("ARsInstancePair%s"), *Suffix);
		FTCHARToUTF8 NameUtf8(*Name);
		const FString BasePath(TEXT("/Script/Engine.Actor"));
		FTCHARToUTF8 BaseUtf8(*BasePath);
		Rureal::Interop::FRsScriptClassDescriptor Descriptor;
		Descriptor.AbiVersion = Rureal::Interop::ScriptAbiVersion;
		Descriptor.Size = sizeof(Descriptor);
		Descriptor.ClassName = NameUtf8.Get();
		Descriptor.BaseClassPath = BaseUtf8.Get();
		Descriptor.CreateInstance = &RsDummyInstance;

		AddExpectedError(TEXT("create and destroy instance callbacks must be provided together"),
			EAutomationExpectedErrorFlags::Contains, 1);
		TestFalse(TEXT("a create callback without a destroy callback is rejected"),
			Host.RegisterScriptClass(&Descriptor));
		TestNull(TEXT("the rejected class is not registered"), Host.FindScriptClass(FName(*Name)));
	}

	{
		const FString Name = FString::Printf(TEXT("ARsClassMetaPair%s"), *Suffix);
		FTCHARToUTF8 NameUtf8(*Name);
		const FString BasePath(TEXT("/Script/Engine.Actor"));
		FTCHARToUTF8 BaseUtf8(*BasePath);
		Rureal::Interop::FRsScriptClassDescriptor Descriptor;
		Descriptor.AbiVersion = Rureal::Interop::ScriptAbiVersion;
		Descriptor.Size = sizeof(Descriptor);
		Descriptor.ClassName = NameUtf8.Get();
		Descriptor.BaseClassPath = BaseUtf8.Get();
		Descriptor.MetadataCount = 1;

		AddExpectedError(TEXT("invalid metadata table"), EAutomationExpectedErrorFlags::Contains, 1);
		TestFalse(TEXT("a class metadata count without a table is rejected"),
			Host.RegisterScriptClass(&Descriptor));
		TestNull(TEXT("the rejected class is not registered"), Host.FindScriptClass(FName(*Name)));
	}

	{
		const FString Name = FString::Printf(TEXT("ARsPropertyMetaPair%s"), *Suffix);
		FTCHARToUTF8 NameUtf8(*Name);
		const FString BasePath(TEXT("/Script/Engine.Actor"));
		FTCHARToUTF8 BaseUtf8(*BasePath);
		Rureal::Interop::FRsScriptPropertyDescriptor Property;
		Property.Name = "Value";
		Property.Kind = Int32Kind;
		Property.MetadataCount = 1;
		Rureal::Interop::FRsScriptClassDescriptor Descriptor;
		Descriptor.AbiVersion = Rureal::Interop::ScriptAbiVersion;
		Descriptor.Size = sizeof(Descriptor);
		Descriptor.ClassName = NameUtf8.Get();
		Descriptor.BaseClassPath = BaseUtf8.Get();
		Descriptor.Properties = &Property;
		Descriptor.PropertyCount = 1;

		AddExpectedError(TEXT("invalid metadata table"), EAutomationExpectedErrorFlags::Contains, 1);
		TestFalse(TEXT("a class property metadata count without a table is rejected"),
			Host.RegisterScriptClass(&Descriptor));
		TestNull(TEXT("the rejected class is not registered"), Host.FindScriptClass(FName(*Name)));
	}

	{
		const FString Name = FString::Printf(TEXT("ARsComponentMetaPair%s"), *Suffix);
		FTCHARToUTF8 NameUtf8(*Name);
		const FString BasePath(TEXT("/Script/Engine.Actor"));
		FTCHARToUTF8 BaseUtf8(*BasePath);
		Rureal::Interop::FRsScriptComponentDescriptor Component;
		Component.Name = "Mesh";
		Component.MetadataCount = 1;
		Rureal::Interop::FRsScriptClassDescriptor Descriptor;
		Descriptor.AbiVersion = Rureal::Interop::ScriptAbiVersion;
		Descriptor.Size = sizeof(Descriptor);
		Descriptor.ClassName = NameUtf8.Get();
		Descriptor.BaseClassPath = BaseUtf8.Get();
		Descriptor.Components = &Component;
		Descriptor.ComponentCount = 1;

		AddExpectedError(TEXT("invalid metadata table"), EAutomationExpectedErrorFlags::Contains, 1);
		TestFalse(TEXT("a class component metadata count without a table is rejected"),
			Host.RegisterScriptClass(&Descriptor));
		TestNull(TEXT("the rejected class is not registered"), Host.FindScriptClass(FName(*Name)));
	}

	return true;
}

// M4-02 acceptance: duplicate or incomplete function descriptors are rejected
// before a usable class exists, and the rejection leaves no half-built class that
// would block a later valid registration under the same name.
bool FRsDescriptorFunctionTableValidationTest::RunTest(const FString& Parameters)
{
	(void)Parameters;
	FRurealRuntimeHost& Host = FRurealModule::Get().GetRuntimeHost();
	const FString Suffix = FGuid::NewGuid().ToString(EGuidFormats::Digits);
	const uint32 Int32Kind = static_cast<uint32>(Rureal::Interop::EScriptTypeKind::Int32);
	const uint32 FloatKind = static_cast<uint32>(Rureal::Interop::EScriptTypeKind::Float);
	const FString BasePath(TEXT("/Script/Engine.Actor"));

	// A negative function count is an incomplete table, not an empty class.
	{
		const FString Name = FString::Printf(TEXT("ARsNegativeFunctionTable%s"), *Suffix);
		FTCHARToUTF8 NameUtf8(*Name);
		FTCHARToUTF8 BaseUtf8(*BasePath);
		Rureal::Interop::FRsScriptClassDescriptor Descriptor;
		Descriptor.AbiVersion = Rureal::Interop::ScriptAbiVersion;
		Descriptor.Size = sizeof(Descriptor);
		Descriptor.ClassName = NameUtf8.Get();
		Descriptor.BaseClassPath = BaseUtf8.Get();
		Descriptor.FunctionCount = -1;

		AddExpectedError(TEXT("invalid function table"), EAutomationExpectedErrorFlags::Contains, 1);
		TestFalse(TEXT("a class with a negative function count is rejected"),
			Host.RegisterScriptClass(&Descriptor));
		TestNull(TEXT("the negative-count class is not registered"), Host.FindScriptClass(FName(*Name)));
	}

	// Duplicate function names follow UE FName semantics, which ignore case.
	{
		const FString Name = FString::Printf(TEXT("ARsCaseDuplicateFunction%s"), *Suffix);
		FTCHARToUTF8 NameUtf8(*Name);
		FTCHARToUTF8 BaseUtf8(*BasePath);
		Rureal::Interop::FRsScriptFunctionDescriptor Functions[2];
		Functions[0].Name = "Probe";
		Functions[0].Invoke = &RsDummyInvoke;
		Functions[1].Name = "probe";
		Functions[1].Invoke = &RsDummyInvoke;
		Rureal::Interop::FRsScriptClassDescriptor Descriptor;
		Descriptor.AbiVersion = Rureal::Interop::ScriptAbiVersion;
		Descriptor.Size = sizeof(Descriptor);
		Descriptor.ClassName = NameUtf8.Get();
		Descriptor.BaseClassPath = BaseUtf8.Get();
		Descriptor.Functions = Functions;
		Descriptor.FunctionCount = UE_ARRAY_COUNT(Functions);

		AddExpectedError(TEXT("invalid or duplicate function"), EAutomationExpectedErrorFlags::Contains, 1);
		TestFalse(TEXT("function names that differ only in case are rejected as duplicates"),
			Host.RegisterScriptClass(&Descriptor));
		TestNull(TEXT("the case-duplicate class is not registered"), Host.FindScriptClass(FName(*Name)));

		// Retrying the rejected name with a valid table must not observe the
		// discarded class or either of the duplicate functions.
		Descriptor.FunctionCount = 1;
		TestTrue(TEXT("a valid table reuses the rejected class name"),
			Host.RegisterScriptClass(&Descriptor));
		URsClass* const Rebuilt = Host.FindScriptClass(FName(*Name));
		if (TestNotNull(TEXT("the repaired class is registered"), Rebuilt))
		{
			int32 FunctionCount = 0;
			for (TFieldIterator<UFunction> It(Rebuilt, EFieldIteratorFlags::ExcludeSuper); It; ++It)
			{
				++FunctionCount;
			}
			TestEqual(TEXT("the repaired class publishes only the valid function"), FunctionCount, 1);
			TestNotNull(TEXT("the repaired class exposes the valid function"),
				Rebuilt->FindFunctionByName(TestFixtureFunctionName(ERsTestProbe::Probe)));
		}
	}

	// Parameter names are also matched with UE name semantics.
	{
		const FString Name = FString::Printf(TEXT("ARsCaseDuplicateParam%s"), *Suffix);
		FTCHARToUTF8 NameUtf8(*Name);
		FTCHARToUTF8 BaseUtf8(*BasePath);
		Rureal::Interop::FRsScriptParamDescriptor Params[2];
		Params[0].Name = "Value";
		Params[0].Kind = Int32Kind;
		Params[1].Name = "value";
		Params[1].Kind = Int32Kind;
		Rureal::Interop::FRsScriptFunctionDescriptor Function;
		Function.Name = "Probe";
		Function.Params = Params;
		Function.ParamCount = UE_ARRAY_COUNT(Params);
		Function.Invoke = &RsDummyInvoke;
		Rureal::Interop::FRsScriptClassDescriptor Descriptor;
		Descriptor.AbiVersion = Rureal::Interop::ScriptAbiVersion;
		Descriptor.Size = sizeof(Descriptor);
		Descriptor.ClassName = NameUtf8.Get();
		Descriptor.BaseClassPath = BaseUtf8.Get();
		Descriptor.Functions = &Function;
		Descriptor.FunctionCount = 1;

		AddExpectedError(TEXT("invalid or duplicate parameter at index 1"),
			EAutomationExpectedErrorFlags::Contains, 1);
		TestFalse(TEXT("parameter names that differ only in case are rejected as duplicates"),
			Host.RegisterScriptClass(&Descriptor));
		TestNull(TEXT("the case-duplicate parameter class is not registered"),
			Host.FindScriptClass(FName(*Name)));
	}

	// A function may declare at most one return slot.
	{
		const FString Name = FString::Printf(TEXT("ARsDuplicateReturnSlot%s"), *Suffix);
		FTCHARToUTF8 NameUtf8(*Name);
		FTCHARToUTF8 BaseUtf8(*BasePath);
		Rureal::Interop::FRsScriptParamDescriptor Params[2];
		Params[0].Name = "First";
		Params[0].Kind = Int32Kind;
		Params[0].Flags = static_cast<uint32>(Rureal::Interop::EScriptParamFlags::Return);
		Params[1].Name = "Second";
		Params[1].Kind = Int32Kind;
		Params[1].Flags = static_cast<uint32>(Rureal::Interop::EScriptParamFlags::Return);
		Rureal::Interop::FRsScriptFunctionDescriptor Function;
		Function.Name = "Probe";
		Function.Params = Params;
		Function.ParamCount = UE_ARRAY_COUNT(Params);
		Function.Invoke = &RsDummyInvoke;
		Rureal::Interop::FRsScriptClassDescriptor Descriptor;
		Descriptor.AbiVersion = Rureal::Interop::ScriptAbiVersion;
		Descriptor.Size = sizeof(Descriptor);
		Descriptor.ClassName = NameUtf8.Get();
		Descriptor.BaseClassPath = BaseUtf8.Get();
		Descriptor.Functions = &Function;
		Descriptor.FunctionCount = 1;

		AddExpectedError(TEXT("invalid or duplicate parameter at index 1"),
			EAutomationExpectedErrorFlags::Contains, 1);
		TestFalse(TEXT("a function with two return slots is rejected"),
			Host.RegisterScriptClass(&Descriptor));
		TestNull(TEXT("the duplicate-return class is not registered"),
			Host.FindScriptClass(FName(*Name)));
	}

	// The return slot's declared type tree must agree with its kind.
	{
		const FString Name = FString::Printf(TEXT("ARsReturnTypeTreeMismatch%s"), *Suffix);
		FTCHARToUTF8 NameUtf8(*Name);
		FTCHARToUTF8 BaseUtf8(*BasePath);
		Rureal::Interop::FRsScriptTypeDescriptor Tree;
		Tree.Kind = FloatKind;
		Rureal::Interop::FRsScriptParamDescriptor Param;
		Param.Name = "Result";
		Param.Kind = Int32Kind;
		Param.TypeTree = &Tree;
		Param.Flags = static_cast<uint32>(Rureal::Interop::EScriptParamFlags::Return);
		Rureal::Interop::FRsScriptFunctionDescriptor Function;
		Function.Name = "Probe";
		Function.Params = &Param;
		Function.ParamCount = 1;
		Function.Invoke = &RsDummyInvoke;
		Rureal::Interop::FRsScriptClassDescriptor Descriptor;
		Descriptor.AbiVersion = Rureal::Interop::ScriptAbiVersion;
		Descriptor.Size = sizeof(Descriptor);
		Descriptor.ClassName = NameUtf8.Get();
		Descriptor.BaseClassPath = BaseUtf8.Get();
		Descriptor.Functions = &Function;
		Descriptor.FunctionCount = 1;

		AddExpectedError(TEXT("mismatched type tree at parameter index 0"),
			EAutomationExpectedErrorFlags::Contains, 1);
		TestFalse(TEXT("a return slot whose type tree disagrees with its kind is rejected"),
			Host.RegisterScriptClass(&Descriptor));
		TestNull(TEXT("the mismatched-return class is not registered"),
			Host.FindScriptClass(FName(*Name)));
	}

	// Regular function parameters use the same type-tree admission as returns.
	{
		const FString Name = FString::Printf(TEXT("ARsParamTypeTreeMismatch%s"), *Suffix);
		FTCHARToUTF8 NameUtf8(*Name);
		FTCHARToUTF8 BaseUtf8(*BasePath);
		Rureal::Interop::FRsScriptTypeDescriptor Tree;
		Tree.Kind = FloatKind;
		Rureal::Interop::FRsScriptParamDescriptor Param;
		Param.Name = "Value";
		Param.Kind = Int32Kind;
		Param.TypeTree = &Tree;
		Rureal::Interop::FRsScriptFunctionDescriptor Function;
		Function.Name = "Probe";
		Function.Params = &Param;
		Function.ParamCount = 1;
		Function.Invoke = &RsDummyInvoke;
		Rureal::Interop::FRsScriptClassDescriptor Descriptor;
		Descriptor.AbiVersion = Rureal::Interop::ScriptAbiVersion;
		Descriptor.Size = sizeof(Descriptor);
		Descriptor.ClassName = NameUtf8.Get();
		Descriptor.BaseClassPath = BaseUtf8.Get();
		Descriptor.Functions = &Function;
		Descriptor.FunctionCount = 1;

		AddExpectedError(TEXT("mismatched type tree at parameter index 0"),
			EAutomationExpectedErrorFlags::Contains, 1);
		TestFalse(TEXT("an input slot whose type tree disagrees with its kind is rejected"),
			Host.RegisterScriptClass(&Descriptor));
		TestNull(TEXT("the mismatched-parameter class is not registered"),
			Host.FindScriptClass(FName(*Name)));
	}

	return true;
}

#endif // WITH_DEV_AUTOMATION_TESTS

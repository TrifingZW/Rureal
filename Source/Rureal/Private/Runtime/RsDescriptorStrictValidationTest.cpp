#include "Runtime/RsRuntimeHost.h"

#include "Misc/AutomationTest.h"
#include "Misc/Guid.h"
#include "Rureal.h"
#include "Templates/Function.h"

#if WITH_DEV_AUTOMATION_TESTS

IMPLEMENT_SIMPLE_AUTOMATION_TEST(
	FRsDescriptorStrictValidationTest,
	"Rureal.DescriptorStrictRejections",
	EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

namespace
{
	constexpr uint32 StrictInt32Kind = static_cast<uint32>(Rureal::Interop::EScriptTypeKind::Int32);

	int32 StrictDummyInvoke(uint64, const Rureal::Interop::FRsScriptCallContext*)
	{
		return 0;
	}
}

bool FRsDescriptorStrictValidationTest::RunTest(const FString& Parameters)
{
	(void)Parameters;
	using namespace Rureal::Interop;
	FRurealRuntimeHost& Host = FRurealModule::Get().GetRuntimeHost();
	const FString Suffix = FGuid::NewGuid().ToString(EGuidFormats::Digits);
	constexpr const ANSICHAR* ActorBase = "/Script/Engine.Actor";

	const auto RejectClass = [&](const TCHAR* Label, const TCHAR* Diagnostic,
		TFunctionRef<void(FRsScriptClassDescriptor&, const FString&)> Setup)
	{
		const FString Name = FString::Printf(TEXT("ARsStrict%s%s"), Label, *Suffix);
		const FTCHARToUTF8 NameUtf8(*Name);
		FRsScriptClassDescriptor Descriptor{};
		Descriptor.AbiVersion = ScriptAbiVersion;
		Descriptor.Size = sizeof(Descriptor);
		Descriptor.ClassName = NameUtf8.Get();
		Descriptor.BaseClassPath = ActorBase;
		Setup(Descriptor, Name);
		AddExpectedError(Diagnostic, EAutomationExpectedErrorFlags::Contains, 1);
		TestFalse(Label, Host.RegisterScriptClass(&Descriptor));
		TestNull(*FString::Printf(TEXT("%s: class not registered"), Label), Host.FindScriptClass(FName(*Name)));
	};

	RejectClass(TEXT("UnknownClassFlags"), TEXT("unknown class flags"),
		[](FRsScriptClassDescriptor& Descriptor, const FString&)
		{
			Descriptor.ClassFlags = 1u << 21;
		});
	RejectClass(TEXT("UnknownFeatureFlags"), TEXT("unknown class feature flags"),
		[](FRsScriptClassDescriptor& Descriptor, const FString&)
		{
			Descriptor.FeatureFlags = 1ull << 2;
		});
	RejectClass(TEXT("ModuleInfoMissingName"), TEXT("ModuleInfo feature requires a non-empty ModuleName"),
		[](FRsScriptClassDescriptor& Descriptor, const FString&)
		{
			Descriptor.FeatureFlags = ScriptClassFeatures::ModuleInfo;
		});
	RejectClass(TEXT("UnknownFunctionFlags"), TEXT("unknown function flags"),
		[](FRsScriptClassDescriptor& Descriptor, const FString&)
		{
			static FRsScriptFunctionDescriptor Function;
			Function = {};
			Function.Name = "Probe";
			Function.Flags = 1u << 17;
			Function.Invoke = &StrictDummyInvoke;
			Descriptor.Functions = &Function;
			Descriptor.FunctionCount = 1;
		});
	RejectClass(TEXT("InvalidDirection"), TEXT("invalid direction flags"),
		[](FRsScriptClassDescriptor& Descriptor, const FString&)
		{
			static FRsScriptParamDescriptor Param;
			static FRsScriptFunctionDescriptor Function;
			Param = {};
			Param.Name = "Value";
			Param.Kind = StrictInt32Kind;
			Param.Flags = static_cast<uint32>(EScriptParamFlags::Reference);
			Function = {};
			Function.Name = "Probe";
			Function.Params = &Param;
			Function.ParamCount = 1;
			Function.Invoke = &StrictDummyInvoke;
			Descriptor.Functions = &Function;
			Descriptor.FunctionCount = 1;
		});
	RejectClass(TEXT("DuplicateComponent"), TEXT("invalid or duplicate component declaration"),
		[](FRsScriptClassDescriptor& Descriptor, const FString&)
		{
			static FRsScriptComponentDescriptor Components[2] = {};
			Components[0] = {"Part", "/Script/Engine.SceneComponent"};
			Components[1] = {"part", "/Script/Engine.SceneComponent"};
			Descriptor.Components = Components;
			Descriptor.ComponentCount = UE_ARRAY_COUNT(Components);
		});
	RejectClass(TEXT("DuplicateInterface"), TEXT("unresolved or duplicate interface"),
		[](FRsScriptClassDescriptor& Descriptor, const FString&)
		{
			static const ANSICHAR* Interfaces[] = {"IStrictProbe", "istrictprobe"};
			Descriptor.Interfaces = Interfaces;
			Descriptor.InterfaceCount = UE_ARRAY_COUNT(Interfaces);
		});
	RejectClass(TEXT("FlatContainer"), TEXT("invalid flat element kind"),
		[](FRsScriptClassDescriptor& Descriptor, const FString&)
		{
			static FRsScriptPropertyDescriptor Property;
			Property = {};
			Property.Name = "Items";
			Property.Kind = static_cast<uint32>(EScriptTypeKind::Array);
			Property.InnerKind = 0;
			Descriptor.Properties = &Property;
			Descriptor.PropertyCount = 1;
		});

	{
		const FString Name = FString::Printf(TEXT("FRsStrictTree%s"), *Suffix);
		const FTCHARToUTF8 NameUtf8(*Name);
		FRsScriptTypeDescriptor Chain[18] = {};
		for (int32 Index = 0; Index < 17; ++Index)
		{
			Chain[Index].Kind = static_cast<uint32>(EScriptTypeKind::Array);
			Chain[Index].Inner = &Chain[Index + 1];
		}
		Chain[17].Kind = StrictInt32Kind;
		FRsScriptStructFieldDescriptor Field{};
		Field.Name = "Value";
		Field.Kind = static_cast<uint32>(EScriptTypeKind::Array);
		Field.TypeTree = &Chain[0];
		FRsScriptStructDescriptor Descriptor{};
		Descriptor.AbiVersion = ScriptTypeAbiVersion;
		Descriptor.Size = sizeof(Descriptor);
		Descriptor.Name = NameUtf8.Get();
		Descriptor.Fields = &Field;
		Descriptor.FieldCount = 1;
		AddExpectedError(TEXT("exceeds maximum depth"), EAutomationExpectedErrorFlags::Contains, 1);
		TestFalse(TEXT("deep type tree rejected"), Host.RegisterScriptStruct(&Descriptor));
		TestNull(TEXT("deep type tree struct not registered"), Host.FindScriptStruct(FName(*Name)));
	}

	{
		const FString Name = FString::Printf(TEXT("ERsStrictMeta%s"), *Suffix);
		const FTCHARToUTF8 NameUtf8(*Name);
		const FRsScriptEnumValueDescriptor Values[] = {{"First", 1, nullptr, 0}};
		const FRsScriptMetadataEntry Metadata{nullptr, "value"};
		FRsScriptEnumDescriptor Descriptor{};
		Descriptor.AbiVersion = ScriptTypeAbiVersion;
		Descriptor.Size = sizeof(Descriptor);
		Descriptor.Name = NameUtf8.Get();
		Descriptor.Values = Values;
		Descriptor.ValueCount = UE_ARRAY_COUNT(Values);
		Descriptor.Metadata = &Metadata;
		Descriptor.MetadataCount = 1;
		AddExpectedError(TEXT("metadata entry 0 has a null or empty key"), EAutomationExpectedErrorFlags::Contains, 1);
		TestFalse(TEXT("null metadata key rejected"), Host.RegisterScriptEnum(&Descriptor));
		TestNull(TEXT("metadata-rejected enum not registered"), Host.FindScriptEnum(FName(*Name)));
	}

	{
		const FString Name = FString::Printf(TEXT("IRsStrictFlags%s"), *Suffix);
		const FTCHARToUTF8 NameUtf8(*Name);
		FRsScriptInterfaceDescriptor Descriptor{};
		Descriptor.AbiVersion = ScriptTypeAbiVersion;
		Descriptor.Size = sizeof(Descriptor);
		Descriptor.Name = NameUtf8.Get();
		Descriptor.Flags = 1u << 1;
		AddExpectedError(TEXT("unknown interface flags"), EAutomationExpectedErrorFlags::Contains, 1);
		TestFalse(TEXT("unknown interface flags rejected"), Host.RegisterScriptInterface(&Descriptor));
		TestNull(TEXT("flagged interface not registered"), Host.FindScriptInterface(FName(*Name)));
	}

	return true;
}

#endif // WITH_DEV_AUTOMATION_TESTS

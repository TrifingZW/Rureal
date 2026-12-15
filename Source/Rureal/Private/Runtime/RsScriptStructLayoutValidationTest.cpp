#include "Runtime/RsRuntimeHost.h"

#include "Internal/RsRuntimeInternal.h"
#include "Misc/AutomationTest.h"
#include "Misc/Guid.h"
#include "Rureal.h"
#include "Types/RsScriptStruct.h"
#include "UObject/Package.h"
#include "UObject/UObjectGlobals.h"
#include "UObject/UnrealType.h"

#if WITH_DEV_AUTOMATION_TESTS

IMPLEMENT_SIMPLE_AUTOMATION_TEST(
	FRsScriptStructLayoutValidationTest,
	"Rureal.ScriptStructLayoutValidation",
	EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

namespace
{
	constexpr uint32 RsLayoutInt32Kind =
		static_cast<uint32>(Rureal::Interop::EScriptTypeKind::Int32);
	constexpr uint32 RsLayoutUInt8Kind =
		static_cast<uint32>(Rureal::Interop::EScriptTypeKind::UInt8);
	constexpr uint32 RsLayoutStringKind =
		static_cast<uint32>(Rureal::Interop::EScriptTypeKind::String);

	void InitStructDescriptor(
		Rureal::Interop::FRsScriptStructDescriptor& Descriptor,
		const FTCHARToUTF8& NameUtf8,
		Rureal::Interop::FRsScriptStructFieldDescriptor* Fields,
		int32 FieldCount,
		int32 StructSize,
		int32 StructAlign)
	{
		Descriptor = Rureal::Interop::FRsScriptStructDescriptor{};
		Descriptor.AbiVersion = Rureal::Interop::ScriptTypeAbiVersion;
		Descriptor.Size = sizeof(Descriptor);
		Descriptor.Name = NameUtf8.Get();
		Descriptor.StructSize = StructSize;
		Descriptor.StructAlign = StructAlign;
		Descriptor.Fields = Fields;
		Descriptor.FieldCount = FieldCount;
	}

	/** A rejected struct must not keep a half-linked property chain under its name. */
	void TestNoPartialProperties(
		FAutomationTestBase& Test, UPackage* ScriptPackage, const FString& Name)
	{
		URsScriptStruct* Rejected = FindObject<URsScriptStruct>(ScriptPackage, *Name);
		if (!Test.TestNotNull(*FString::Printf(TEXT("'%s' evaluated before rejection"), *Name), Rejected))
		{
			return;
		}
		Test.TestNull(*FString::Printf(TEXT("'%s' keeps no child properties"), *Name),
			Rejected->ChildProperties);
		Test.TestEqual(*FString::Printf(TEXT("'%s' keeps no property storage"), *Name),
			Rejected->GetStructureSize(), 0);
		Test.TestEqual(*FString::Printf(TEXT("'%s' is relinked as an empty struct"), *Name),
			Rejected->GetMinAlignment(), 1);
	}
}

bool FRsScriptStructLayoutValidationTest::RunTest(const FString& Parameters)
{
	(void)Parameters;
	FRurealRuntimeHost& Host = FRurealModule::Get().GetRuntimeHost();
	const FString Suffix = FGuid::NewGuid().ToString(EGuidFormats::Digits);
	UPackage* ScriptPackage = Rureal::Internal::GetScriptPackage();

	// A repr(C) mirror that matches the engine layout still registers.
	{
		const FString Name = FString::Printf(TEXT("FRsLayoutExact%s"), *Suffix);
		FTCHARToUTF8 NameUtf8(*Name);
		Rureal::Interop::FRsScriptStructFieldDescriptor Fields[1];
		Fields[0].Name = "Value";
		Fields[0].Kind = RsLayoutInt32Kind;
		Fields[0].Offset = 0;

		Rureal::Interop::FRsScriptStructDescriptor Descriptor;
		InitStructDescriptor(Descriptor, NameUtf8, Fields, UE_ARRAY_COUNT(Fields), 4, 4);

		TestTrue(TEXT("an exact mirror registers"), Host.RegisterScriptStruct(&Descriptor));
		UScriptStruct* Struct = Host.FindScriptStruct(FName(*Name));
		if (TestNotNull(TEXT("the exact mirror is registered"), Struct))
		{
			TestEqual(TEXT("the exact mirror keeps the engine size"), Struct->GetStructureSize(), 4);
			TestEqual(TEXT("the exact mirror keeps the engine alignment"), Struct->GetMinAlignment(), 4);
		}
	}

	// Leading and interior padding is allowed as long as offsets and size agree.
	{
		const FString Name = FString::Printf(TEXT("FRsLayoutPadded%s"), *Suffix);
		FTCHARToUTF8 NameUtf8(*Name);
		Rureal::Interop::FRsScriptStructFieldDescriptor Fields[2];
		Fields[0].Name = "Small";
		Fields[0].Kind = RsLayoutUInt8Kind;
		Fields[0].Offset = 0;
		Fields[1].Name = "Large";
		Fields[1].Kind = RsLayoutInt32Kind;
		Fields[1].Offset = 4;

		Rureal::Interop::FRsScriptStructDescriptor Descriptor;
		InitStructDescriptor(Descriptor, NameUtf8, Fields, UE_ARRAY_COUNT(Fields), 8, 4);

		TestTrue(TEXT("a padded repr(C) mirror registers"), Host.RegisterScriptStruct(&Descriptor));
		UScriptStruct* Struct = Host.FindScriptStruct(FName(*Name));
		if (TestNotNull(TEXT("the padded mirror is registered"), Struct))
		{
			TestEqual(TEXT("padding keeps the engine size"), Struct->GetStructureSize(), 8);
			TestEqual(TEXT("padding keeps the engine alignment"), Struct->GetMinAlignment(), 4);
			FProperty* Small = Struct->FindPropertyByName(FName(TEXT("Small")));
			FProperty* Large = Struct->FindPropertyByName(FName(TEXT("Large")));
			if (TestNotNull(TEXT("the first padded field exists"), Small)
				&& TestNotNull(TEXT("the second padded field exists"), Large))
			{
				TestEqual(TEXT("the first padded field stays at its Rust offset"),
					Small->GetOffset_ForInternal(), 0);
				TestEqual(TEXT("the second padded field stays at its Rust offset"),
					Large->GetOffset_ForInternal(), 4);
			}
		}
	}

	// Descriptors without a mirror layout keep the legacy field-level behaviour.
	{
		const FString Name = FString::Printf(TEXT("FRsLayoutUnclaimed%s"), *Suffix);
		FTCHARToUTF8 NameUtf8(*Name);
		Rureal::Interop::FRsScriptStructFieldDescriptor Fields[1];
		Fields[0].Name = "Value";
		Fields[0].Kind = RsLayoutInt32Kind;
		Fields[0].Offset = 0;

		Rureal::Interop::FRsScriptStructDescriptor Descriptor;
		InitStructDescriptor(Descriptor, NameUtf8, Fields, UE_ARRAY_COUNT(Fields), 0, 0);

		TestTrue(TEXT("a descriptor without a layout claim registers"), Host.RegisterScriptStruct(&Descriptor));
		UScriptStruct* Struct = Host.FindScriptStruct(FName(*Name));
		if (TestNotNull(TEXT("the unclaimed struct is registered"), Struct))
		{
			TestEqual(TEXT("the unclaimed struct uses the engine layout"), Struct->GetStructureSize(), 4);
		}
	}

	// Field-level-only structs sync by name; their Rust storage intentionally differs
	// from the engine representation, so the mirror layout is not enforced even when
	// a numeric field has a mismatched offset.
	{
		const FString Name = FString::Printf(TEXT("FRsLayoutFieldLevel%s"), *Suffix);
		FTCHARToUTF8 NameUtf8(*Name);
		Rureal::Interop::FRsScriptStructFieldDescriptor Fields[2];
		Fields[0].Name = "Value";
		Fields[0].Kind = RsLayoutInt32Kind;
		Fields[0].Offset = 8;
		Fields[1].Name = "Title";
		Fields[1].Kind = RsLayoutStringKind;
		Fields[1].Offset = 0;

		Rureal::Interop::FRsScriptStructDescriptor Descriptor;
		InitStructDescriptor(Descriptor, NameUtf8, Fields, UE_ARRAY_COUNT(Fields), 16, 8);

		TestTrue(TEXT("a field-level-only struct ignores the Rust mirror layout"),
			Host.RegisterScriptStruct(&Descriptor));
		UScriptStruct* Struct = Host.FindScriptStruct(FName(*Name));
		if (TestNotNull(TEXT("the field-level-only struct is registered"), Struct))
		{
			TestNotNull(TEXT("the field-level-only struct keeps its numeric property"),
				Struct->FindPropertyByName(FName(TEXT("Value"))));
			TestNotNull(TEXT("the field-level-only struct keeps its string property"),
				Struct->FindPropertyByName(FName(TEXT("Title"))));
		}
	}

	// A self-contradictory descriptor is rejected before any engine object exists.
	{
		const FString Name = FString::Printf(TEXT("FRsLayoutBadClaim%s"), *Suffix);
		FTCHARToUTF8 NameUtf8(*Name);
		Rureal::Interop::FRsScriptStructFieldDescriptor Fields[1];
		Fields[0].Name = "Value";
		Fields[0].Kind = RsLayoutInt32Kind;
		Fields[0].Offset = 0;

		Rureal::Interop::FRsScriptStructDescriptor Descriptor;
		InitStructDescriptor(Descriptor, NameUtf8, Fields, UE_ARRAY_COUNT(Fields), 4, 8);

		AddExpectedError(TEXT("is not a multiple of its"), EAutomationExpectedErrorFlags::Contains, 1);
		TestFalse(TEXT("an inconsistent Rust layout is rejected"), Host.RegisterScriptStruct(&Descriptor));
		TestNull(TEXT("the inconsistent struct is not registered"), Host.FindScriptStruct(FName(*Name)));
		TestNull(TEXT("the inconsistent struct never allocates an engine object"),
			FindObject<URsScriptStruct>(ScriptPackage, *Name));
	}

	// Overlapping Rust field ranges cannot describe a real repr(C) struct.
	{
		const FString Name = FString::Printf(TEXT("FRsLayoutOverlap%s"), *Suffix);
		FTCHARToUTF8 NameUtf8(*Name);
		Rureal::Interop::FRsScriptStructFieldDescriptor Fields[2];
		Fields[0].Name = "First";
		Fields[0].Kind = RsLayoutInt32Kind;
		Fields[0].Offset = 0;
		Fields[1].Name = "Second";
		Fields[1].Kind = RsLayoutInt32Kind;
		Fields[1].Offset = 0;

		Rureal::Interop::FRsScriptStructDescriptor Descriptor;
		InitStructDescriptor(Descriptor, NameUtf8, Fields, UE_ARRAY_COUNT(Fields), 8, 4);

		AddExpectedError(TEXT("Rust field ranges overlap"), EAutomationExpectedErrorFlags::Contains, 1);
		TestFalse(TEXT("overlapping Rust fields are rejected"), Host.RegisterScriptStruct(&Descriptor));
		TestNull(TEXT("the overlapping struct is not registered"), Host.FindScriptStruct(FName(*Name)));
	}

	// A size mismatch after linking rejects the struct and drops the property chain.
	{
		const FString Name = FString::Printf(TEXT("FRsLayoutBadSize%s"), *Suffix);
		FTCHARToUTF8 NameUtf8(*Name);
		Rureal::Interop::FRsScriptStructFieldDescriptor Fields[1];
		Fields[0].Name = "Value";
		Fields[0].Kind = RsLayoutInt32Kind;
		Fields[0].Offset = 0;

		Rureal::Interop::FRsScriptStructDescriptor Descriptor;
		InitStructDescriptor(Descriptor, NameUtf8, Fields, UE_ARRAY_COUNT(Fields), 8, 4);

		AddExpectedError(TEXT("engine layout is"), EAutomationExpectedErrorFlags::Contains, 1);
		TestFalse(TEXT("a Rust size mismatch is rejected"), Host.RegisterScriptStruct(&Descriptor));
		TestNull(TEXT("the size-mismatched struct is not registered"), Host.FindScriptStruct(FName(*Name)));
		TestNoPartialProperties(*this, ScriptPackage, Name);
	}

	// A Rust alignment mismatch is rejected even when sizes happen to agree.
	{
		const FString Name = FString::Printf(TEXT("FRsLayoutBadAlign%s"), *Suffix);
		FTCHARToUTF8 NameUtf8(*Name);
		Rureal::Interop::FRsScriptStructFieldDescriptor Fields[2];
		Fields[0].Name = "First";
		Fields[0].Kind = RsLayoutInt32Kind;
		Fields[0].Offset = 0;
		Fields[1].Name = "Second";
		Fields[1].Kind = RsLayoutInt32Kind;
		Fields[1].Offset = 4;

		Rureal::Interop::FRsScriptStructDescriptor Descriptor;
		InitStructDescriptor(Descriptor, NameUtf8, Fields, UE_ARRAY_COUNT(Fields), 8, 8);

		AddExpectedError(TEXT("engine alignment is"), EAutomationExpectedErrorFlags::Contains, 1);
		TestFalse(TEXT("a Rust alignment mismatch is rejected"), Host.RegisterScriptStruct(&Descriptor));
		TestNull(TEXT("the misaligned struct is not registered"), Host.FindScriptStruct(FName(*Name)));
		TestNoPartialProperties(*this, ScriptPackage, Name);
	}

	// Field offsets must match the offsets the engine assigned after linking.
	{
		const FString Name = FString::Printf(TEXT("FRsLayoutBadOffset%s"), *Suffix);
		FTCHARToUTF8 NameUtf8(*Name);
		Rureal::Interop::FRsScriptStructFieldDescriptor Fields[1];
		Fields[0].Name = "Value";
		Fields[0].Kind = RsLayoutInt32Kind;
		Fields[0].Offset = 4;

		Rureal::Interop::FRsScriptStructDescriptor Descriptor;
		InitStructDescriptor(Descriptor, NameUtf8, Fields, UE_ARRAY_COUNT(Fields), 8, 4);

		AddExpectedError(TEXT("engine layout is"), EAutomationExpectedErrorFlags::Contains, 1);
		AddExpectedError(TEXT("Rust mirror offset"), EAutomationExpectedErrorFlags::Contains, 1);
		TestFalse(TEXT("a Rust field offset mismatch is rejected"), Host.RegisterScriptStruct(&Descriptor));
		TestNull(TEXT("the offset-mismatched struct is not registered"), Host.FindScriptStruct(FName(*Name)));
		TestNoPartialProperties(*this, ScriptPackage, Name);
	}

	return true;
}

#endif // WITH_DEV_AUTOMATION_TESTS

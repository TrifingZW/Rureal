#include "Misc/AutomationTest.h"

#if WITH_DEV_AUTOMATION_TESTS && WITH_EDITOR

#include "Interop/RsInterop.h"
#include "Runtime/RsObjectId.h"
#include "Runtime/RsRuntimeHost.h"
#include "Rureal.h"
#include "Types/RsClass.h"
#include "Types/RsFunction.h"
#include "UObject/EnumProperty.h"
#include "UObject/PropertyOptional.h"
#include "UObject/Script.h"
#include "UObject/StrongObjectPtr.h"
#include "UObject/StructOnScope.h"
#include "UObject/UObjectGlobals.h"
#include "UObject/UnrealType.h"

namespace Bind_RsScript
{
	int32 GetPathContainerStateChecked(uint64 ObjectId, const Rureal::Interop::FRsScriptAccessPath* Path,
		const Rureal::Interop::FRsScriptTypeDescriptor* Expected);
}

IMPLEMENT_SIMPLE_AUTOMATION_TEST(FRsScriptEnumPropertyContainersTest,
	"Rureal.Runtime.ScriptEnumPropertyContainers",
	EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

bool FRsScriptEnumPropertyContainersTest::RunTest(const FString& Parameters)
{
	(void)Parameters;
	if (!TestTrue(TEXT("Reflected property reads run on the game thread"), IsInGameThread()))
	{
		return false;
	}
	FRurealRuntimeHost& Host = FRurealModule::Get().GetRuntimeHost();
	URsClass* Fixture = Host.FindScriptClass(TEXT("UEnumPropertyFixture"));
	const UEnum* Color = Host.FindScriptEnum(FName(TEXT("ETestRustColor")));
	constexpr int32 Zero = 0;
	constexpr int32 Unknown = 127;
	constexpr int32 ReturnSeed = -42;
	if (!TestNotNull(TEXT("Load the staged rureal_template enum property fixture"), Fixture)
		|| !TestTrue(TEXT("The script enum declares zero but not the injected discriminant"),
			Color != nullptr && Color->IsValidEnumValue(Zero) && !Color->IsValidEnumValue(Unknown)))
	{
		return false;
	}

	URsFunction* Read = Cast<URsFunction>(Fixture->FindFunctionByName(TEXT("ReadEnumProperties")));
	URsFunction* Count = Cast<URsFunction>(Fixture->FindFunctionByName(TEXT("EnumPropertyBodyCalls")));
	const auto* ReadReturn = Read != nullptr ? CastField<FIntProperty>(Read->GetReturnProperty()) : nullptr;
	const auto* CountReturn = Count != nullptr ? CastField<FUInt32Property>(Count->GetReturnProperty()) : nullptr;
	if (!TestTrue(TEXT("Find the generated instance reader and static body counter"),
		ReadReturn != nullptr && !Read->HasAnyFunctionFlags(FUNC_Static) && Read->RustBinding != nullptr
		&& Read->RustBinding->Invoke != nullptr && CountReturn != nullptr && Count->HasAnyFunctionFlags(FUNC_Static)
		&& Count->RustBinding != nullptr && Count->RustBinding->Invoke != nullptr))
	{
		return false;
	}

	const auto EnumStorage = [Color](const FProperty* Property) -> const FIntProperty*
	{
		const auto* Enum = CastField<FEnumProperty>(Property);
		return Enum != nullptr && Enum->GetEnum() == Color ? CastField<FIntProperty>(Enum->GetUnderlyingProperty()) : nullptr;
	};
	const auto* Items = FindFProperty<FArrayProperty>(Fixture, TEXT("Items"));
	const auto* ByColor = FindFProperty<FMapProperty>(Fixture, TEXT("ByColor"));
	const auto* ColorsById = FindFProperty<FMapProperty>(Fixture, TEXT("ColorsById"));
	const auto* Colors = FindFProperty<FSetProperty>(Fixture, TEXT("Colors"));
	const auto* Optional = FindFProperty<FOptionalProperty>(Fixture, TEXT("OptionalColor"));
	const auto* Fields = FindFProperty<FStructProperty>(Fixture, TEXT("Fields"));
	const auto* OptionalFields = FindFProperty<FOptionalProperty>(Fixture, TEXT("OptionalFields"));
	const auto* OptionalFieldsInner = OptionalFields != nullptr
		? CastField<FStructProperty>(OptionalFields->GetValueProperty()) : nullptr;
	const auto* Values = Fields != nullptr && Fields->Struct != nullptr
			? FindFProperty<FArrayProperty>(Fields->Struct, TEXT("Values")) : nullptr;
	const auto* ItemsStorage = Items != nullptr ? EnumStorage(Items->Inner) : nullptr;
	const auto* ValuesStorage = Values != nullptr ? EnumStorage(Values->Inner) : nullptr;
	const auto* OptionalStorage = Optional != nullptr ? EnumStorage(Optional->GetValueProperty()) : nullptr;
	if (!TestTrue(TEXT("Fixture has real reflected enum containers with signed 32-bit storage"),
		ItemsStorage != nullptr && ValuesStorage != nullptr && OptionalStorage != nullptr
		&& OptionalFieldsInner != nullptr && OptionalFieldsInner->Struct == Fields->Struct
		&& ByColor != nullptr && EnumStorage(ByColor->KeyProp) != nullptr && CastField<FIntProperty>(ByColor->ValueProp) != nullptr
		&& ColorsById != nullptr && CastField<FIntProperty>(ColorsById->KeyProp) != nullptr && EnumStorage(ColorsById->ValueProp) != nullptr
		&& Colors != nullptr && EnumStorage(Colors->ElementProp) != nullptr))
	{
		return false;
	}

	TStrongObjectPtr<UObject> Receiver(NewObject<UObject>(GetTransientPackage(), Fixture));
	if (!TestNotNull(TEXT("Create a script instance"), Receiver.Get()))
	{
		return false;
	}
	TGuardValue<bool> AllowScriptExecution(GAllowActorScriptExecutionInEditor, true);
	TGuardValue<int32> RestoreReadInvokes(Read->RustBinding->InvokeCount, Read->RustBinding->InvokeCount);
	TGuardValue<int32> RestoreCountInvokes(Count->RustBinding->InvokeCount, Count->RustBinding->InvokeCount);
	FScriptArrayHelper Array(Items, Items->ContainerPtrToValuePtr<uint8>(Receiver.Get()));
	FScriptMapHelper Keys(ByColor, ByColor->ContainerPtrToValuePtr<uint8>(Receiver.Get()));
	FScriptMapHelper MapValues(ColorsById, ColorsById->ContainerPtrToValuePtr<uint8>(Receiver.Get()));
	FScriptSetHelper Set(Colors, Colors->ContainerPtrToValuePtr<uint8>(Receiver.Get()));
	uint8* FieldsData = Fields->ContainerPtrToValuePtr<uint8>(Receiver.Get());
	FScriptArrayHelper Nested(Values, Values->ContainerPtrToValuePtr<uint8>(FieldsData));
	uint8* OptionalData = Optional->ContainerPtrToValuePtr<uint8>(Receiver.Get());

	const auto ReadBodyCount = [&]
	{
		FStructOnScope Frame(Count);
		const int32 Before = Count->RustBinding->InvokeCount;
		Receiver->ProcessEvent(Count, Frame.GetStructMemory());
		TestEqual(TEXT("Static body counter succeeded"), Count->RustBinding->InvokeCount - Before, 1);
		return CountReturn->GetPropertyValue_InContainer(Frame.GetStructMemory());
	};
	const auto Run = [&](const TCHAR* Label, int32 Expected)
	{
		const bool bReject = Expected == ReturnSeed;
		const FString Prefix = FString(Label) + TEXT(": ");
		const uint32 BodyBefore = ReadBodyCount();
		const int32 InvokesBefore = Read->RustBinding->InvokeCount;
		FStructOnScope Frame(Read);
		ReadReturn->SetPropertyValue_InContainer(Frame.GetStructMemory(), ReturnSeed);
		if (bReject)
		{
			AddExpectedError(FString::Printf(TEXT("Rust script function '%s' failed with code %d."), *Read->GetName(),
				static_cast<int32>(Rureal::Interop::EResult::InvalidArgument)), EAutomationExpectedErrorFlags::Contains, 1);
		}
		Receiver->ProcessEvent(Read, Frame.GetStructMemory());
		TestEqual(Prefix + TEXT("successful invocations"), Read->RustBinding->InvokeCount - InvokesBefore, bReject ? 0 : 1);
		TestEqual(Prefix + TEXT("body entries"), ReadBodyCount() - BodyBefore, bReject ? 0u : 1u);
		TestEqual(Prefix + TEXT("caller return slot"), ReadReturn->GetPropertyValue_InContainer(Frame.GetStructMemory()), Expected);
	};

	using namespace Rureal::Interop;
	const uint64 ObjectId = MakeObjectId(Receiver.Get());
	const auto Probe = [ObjectId](const ANSICHAR* Name, const FRsScriptTypeDescriptor& Expected)
	{
		FRsScriptAccessPath Path;
		Path.Property = Name;
		return Bind_RsScript::GetPathContainerStateChecked(ObjectId, &Path, &Expected);
	};
	const FRsScriptTypeDescriptor ColorSchema{static_cast<uint32>(EScriptTypeKind::Enum), 0, "ETestRustColor"};
	const FRsScriptTypeDescriptor OtherColorSchema{static_cast<uint32>(EScriptTypeKind::Enum), 0, "ERurealAbsentEnum"};
	const FRsScriptTypeDescriptor ArraySchema{static_cast<uint32>(EScriptTypeKind::Array), 0, nullptr, &ColorSchema};
	const FRsScriptTypeDescriptor WrongArraySchema{static_cast<uint32>(EScriptTypeKind::Array), 0, nullptr, &OtherColorSchema};
	const FRsScriptTypeDescriptor OptionalSchema{static_cast<uint32>(EScriptTypeKind::Optional), 0, nullptr, &ColorSchema};
	const FRsScriptTypeDescriptor WrongOptionalSchema{static_cast<uint32>(EScriptTypeKind::Optional), 0, nullptr, &OtherColorSchema};
	TestEqual(TEXT("Empty array with the expected enum"), Probe("Items", ArraySchema), 0);
	TestEqual(TEXT("Empty set cannot be read as an array"), Probe("Colors", ArraySchema), -1);
	TestEqual(TEXT("Empty array with the wrong enum"), Probe("Items", WrongArraySchema), -1);
	TestEqual(TEXT("Unset optional with the expected enum"), Probe("OptionalColor", OptionalSchema), 0);
	TestEqual(TEXT("Unset optional with the wrong enum"), Probe("OptionalColor", WrongOptionalSchema), -1);
	TestEqual(TEXT("Missing optional path is not unset"), Probe("MissingColor", OptionalSchema), -1);

	Run(TEXT("Legitimate empty containers and unset optionals"), 0);
	uint8* OptionalFieldsData = OptionalFields->ContainerPtrToValuePtr<uint8>(Receiver.Get());
	OptionalFields->MarkSetAndGetInitializedValuePointerToReplace(OptionalFieldsData);
	Run(TEXT("Set optional struct with a legitimate empty enum array"), 2);
	OptionalFields->MarkUnset(OptionalFieldsData);

	for (FProperty* Leaf : {Items->Inner, ByColor->KeyProp, ColorsById->ValueProp, Colors->ElementProp,
			Values->Inner, Optional->GetValueProperty()})
	{
		// No elements are read and the optional is unset. Rejection must come from its declaration.
		TGuardValue<int32> RejectLeaf(Leaf->ArrayDim, 2);
		Run(*FString::Printf(TEXT("Unreadable empty or unset schema (%s)"), *Leaf->GetName()), ReturnSeed);
	}
	ItemsStorage->SetPropertyValue(Array.GetRawPtr(Array.AddValue()), Zero);
	ValuesStorage->SetPropertyValue(Nested.GetRawPtr(Nested.AddValue()), Zero);
	const int32 KeyValue = 11;
	const int32 ValueKey = 22;
	Keys.AddPair(&Zero, &KeyValue);
	MapValues.AddPair(&ValueKey, &Zero);
	Set.AddElement(&Zero);
	void* OptionalValue = Optional->MarkSetAndGetInitializedValuePointerToReplace(OptionalData);
	OptionalStorage->SetPropertyValue(OptionalValue, Zero);
	Run(TEXT("Legitimate zero in every enum leaf"), 1);

	OptionalStorage->SetPropertyValue(OptionalValue, Unknown);
	Run(TEXT("Unknown optional enum value"), ReturnSeed);
	OptionalStorage->SetPropertyValue(OptionalValue, Zero);

	ItemsStorage->SetPropertyValue(Array.GetRawPtr(Array.AddValue()), Unknown);
	Run(TEXT("Unknown array element after a legal element"), ReturnSeed);
	TestEqual(TEXT("Rejected array element remains in host storage"), ItemsStorage->GetPropertyValue(Array.GetRawPtr(1)), Unknown);
	Array.RemoveValues(1, 1);

	Keys.AddPair(&Unknown, &KeyValue);
	Run(TEXT("Unknown map key"), ReturnSeed);
	Keys.EmptyValues();
	Keys.AddPair(&Zero, &KeyValue);

	const int32 SecondKey = 33;
	MapValues.AddPair(&SecondKey, &Unknown);
	Run(TEXT("Unknown map value"), ReturnSeed);
	MapValues.EmptyValues();
	MapValues.AddPair(&ValueKey, &Zero);

	Set.AddElement(&Unknown);
	Run(TEXT("Unknown set element"), ReturnSeed);
	Set.EmptyElements();
	Set.AddElement(&Zero);

	ValuesStorage->SetPropertyValue(Nested.GetRawPtr(0), Unknown);
	Run(TEXT("Unknown struct field array element"), ReturnSeed);
	ValuesStorage->SetPropertyValue(Nested.GetRawPtr(0), Zero);

	{
		// The legacy length still resolves; the checked schema rejects ArrayDim != 1.
		TGuardValue<int32> RejectLeaf(Items->Inner->ArrayDim, 2);
		Run(TEXT("Unreadable leaf with zero still in storage"), ReturnSeed);
	}
	Run(TEXT("Successful read after restoring the leaf"), 1);
	return true;
}

#endif

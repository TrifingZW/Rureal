#include "Misc/AutomationTest.h"

#if WITH_DEV_AUTOMATION_TESTS && WITH_EDITOR

#include "GameFramework/FloatingPawnMovement.h"
#include "GameFramework/MovementComponent.h"
#include "GameFramework/NavMovementInterface.h"
#include "RsKeyedBinding.h"
#include "UObject/Class.h"
#include "UObject/Package.h"
#include "UObject/StrongObjectPtr.h"
#include "UObject/StructOnScope.h"
#include "UObject/UObjectGlobals.h"
#include "UObject/UnrealType.h"

IMPLEMENT_SIMPLE_AUTOMATION_TEST(FRsNativeInterfaceInvocationTest, "Rureal.Interop.NativeInterfaceInvocation",
	EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

bool FRsNativeInterfaceInvocationTest::RunTest(const FString& Parameters)
{
	(void)Parameters;
	using FInvoke = bool (RUREAL_KEYED_CC *)(UObject*, UFunction*, uint8*, uint8*);
	const auto Invoke = reinterpret_cast<FInvoke>(FRsBindsRegistry::GetBoundFunction("Bind_UReflection",
		"Bind_UReflection_InvokeFunction_v1_bool_object_function_bytes_bytes_c64",
		GetRurealFunctionSize(static_cast<FInvoke>(nullptr))));
	if (!TestTrue(TEXT("The direct native binding is registered"), Invoke != nullptr))
	{
		return false;
	}

	UClass* const InterfaceClass = UNavMovementInterface::StaticClass();
	UClass* const MovementClass = UMovementComponent::StaticClass();
	UFunction* const InterfaceFunction = InterfaceClass->FindFunctionByName(
		GET_FUNCTION_NAME_CHECKED(INavMovementInterface, GetMaxSpeedForNavMovement));
	UFunction* const ClassFunction = MovementClass->FindFunctionByName(
		GET_FUNCTION_NAME_CHECKED(UMovementComponent, GetMaxSpeed));
	if (!TestTrue(TEXT("Use the real native UFunction declared on the interface"), InterfaceFunction != nullptr
		&& InterfaceFunction->GetOuterUClass() == InterfaceClass && InterfaceFunction->HasAnyFunctionFlags(FUNC_Native))
		|| !TestTrue(TEXT("Use the ordinary UFunction declared on the movement superclass"), ClassFunction != nullptr
			&& ClassFunction->GetOuterUClass() == MovementClass))
	{
		return false;
	}

	TStrongObjectPtr<UFloatingPawnMovement> Target(NewObject<UFloatingPawnMovement>(GetTransientPackage()));
	UObject* const Unrelated = GetTransientPackage();
	const void* const InterfaceAddress = Target->GetNativeInterfaceAddress(InterfaceClass);
	if (!TestTrue(TEXT("The implementer has an adjusted C++ interface receiver but is not a subclass of the UInterface"),
		InterfaceAddress != nullptr && InterfaceAddress != static_cast<UObject*>(Target.Get())
		&& Target->GetInterfaceAddress(InterfaceClass) == InterfaceAddress && !Target->IsA(InterfaceClass)))
	{
		return false;
	}

	constexpr float ExpectedSpeed = 731.25f;
	constexpr float Unwritten = -1.0f;
	Target->MaxSpeed = ExpectedSpeed;
	for (UFunction* Function : {InterfaceFunction, ClassFunction})
	{
		const FString Name = Function->GetName();
		const FFloatProperty* ReturnProperty = CastField<FFloatProperty>(Function->GetReturnProperty());
		if (!TestNotNull(Name + TEXT(": float return property"), ReturnProperty))
		{
			return false;
		}

		FStructOnScope Frame(Function);
		uint8* const Params = Frame.GetStructMemory();
		uint8* const ReturnAddress = ReturnProperty->ContainerPtrToValuePtr<uint8>(Params);
		ReturnProperty->SetPropertyValue(ReturnAddress, Unwritten);

		TestFalse(Name + TEXT(": reject an unrelated receiver"), Invoke(Unrelated, Function, Params, ReturnAddress));
		TestFalse(Name + TEXT(": reject a missing return address"), Invoke(Target.Get(), Function, Params, nullptr));
		TestEqual(Name + TEXT(": rejected calls leave the return slot untouched"),
			ReturnProperty->GetPropertyValue(ReturnAddress), Unwritten);
		TestTrue(Name + TEXT(": invoke on the native receiver"), Invoke(Target.Get(), Function, Params, ReturnAddress));
		TestEqual(Name + TEXT(": the native thunk reads the instance's speed"),
			ReturnProperty->GetPropertyValue(ReturnAddress), ExpectedSpeed);
	}
	return true;
}

#endif // WITH_DEV_AUTOMATION_TESTS && WITH_EDITOR

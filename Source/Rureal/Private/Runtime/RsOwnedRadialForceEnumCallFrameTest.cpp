#include "Misc/AutomationTest.h"

#if WITH_DEV_AUTOMATION_TESTS && WITH_EDITOR

#include "Engine/EngineTypes.h"
#include "Misc/ScopeExit.h"
#include "PhysicsEngine/RadialForceComponent.h"
#include "RsKeyedBinding.h"
#include "UObject/Class.h"
#include "UObject/Package.h"
#include "UObject/StrongObjectPtr.h"
#include "UObject/UObjectGlobals.h"
#include "UObject/UnrealType.h"

namespace
{
	template <typename TFunction>
	TFunction FindRadialForceFrameBinding(const ANSICHAR* Key)
	{
		return reinterpret_cast<TFunction>(FRsBindsRegistry::GetBoundFunction(
			"Bind_UReflection", Key, GetRurealFunctionSize(static_cast<TFunction>(nullptr))));
	}
}

IMPLEMENT_SIMPLE_AUTOMATION_TEST(FRsOwnedRadialForceEnumCallFrameTest, "Rureal.Interop.OwnedRadialForceEnumCallFrame",
	EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

bool FRsOwnedRadialForceEnumCallFrameTest::RunTest(const FString& Parameters)
{
	(void)Parameters;
	if (!TestTrue(TEXT("Owned frame dispatch runs on the game thread"), IsInGameThread()))
	{
		return false;
	}

	using FDescribe = int32 (RUREAL_KEYED_CC *)(const void*, const ANSICHAR* const*, int32, int32*);
	using FCreate = void* (RUREAL_KEYED_CC *)(const void*, int32, int32, uint64*);
	using FRelease = void (RUREAL_KEYED_CC *)(uint64);
	using FSlotWidth = int32 (RUREAL_KEYED_CC *)(uint64, const void*, int32, int32);
	using FInvoke = bool (RUREAL_KEYED_CC *)(UObject*, UFunction*, uint8*, uint8*);
	const auto Describe = FindRadialForceFrameBinding<FDescribe>("DescribeCallFrameV1_i32_ptr_utf8ptrarray_i32_i32ptr_c64");
	const auto Create = FindRadialForceFrameBinding<FCreate>("CreateOwnedCallFrameV1_ptr_ptr_i32_i32_u64ptr_c64");
	const auto Release = FindRadialForceFrameBinding<FRelease>("ReleaseOwnedCallFrameV1_void_u64_c64");
	const auto SlotWidth = FindRadialForceFrameBinding<FSlotWidth>("OwnedCallFrameSlotWidthV1_i32_u64_ptr_i32_i32_c64");
	const auto Invoke = FindRadialForceFrameBinding<FInvoke>("Bind_UReflection_InvokeFunction_v1_bool_object_function_bytes_bytes_c64");
	if (!TestTrue(TEXT("The owned frame and direct native invocation bindings are registered"),
		Describe != nullptr && Create != nullptr && Release != nullptr && SlotWidth != nullptr && Invoke != nullptr))
	{
		return false;
	}

	UClass* const Class = URadialForceComponent::StaticClass();
	UFunction* const Function = Class->FindFunctionByName(GET_FUNCTION_NAME_CHECKED(URadialForceComponent, AddObjectTypeToAffect));
	if (!TestNotNull(TEXT("Find the real AddObjectTypeToAffect UFunction"), Function))
	{
		return false;
	}

	const FByteProperty* const ObjectType = FindFProperty<FByteProperty>(Function, TEXT("ObjectType"));
	if (!TestNotNull(TEXT("ObjectType is an FByteProperty"), ObjectType)
		|| !TestTrue(TEXT("ObjectType is an EObjectTypeQuery input parameter"),
			ObjectType->Enum != nullptr && ObjectType->Enum == StaticEnum<EObjectTypeQuery>()
			&& ObjectType->HasAllPropertyFlags(CPF_Parm)
			&& !ObjectType->HasAnyPropertyFlags(CPF_OutParm | CPF_ReferenceParm | CPF_ReturnParm))
		|| !TestEqual(TEXT("ObjectType is a one-byte slot"), ObjectType->GetSize(), int32(1)))
	{
		return false;
	}

	const ANSICHAR* Names[] = {"ObjectType"};
	int32 Layout[4] = {};
	if (!TestEqual(TEXT("Describe the real function's single input"), Describe(Function, Names, UE_ARRAY_COUNT(Names), Layout), 0)
		|| !TestEqual(TEXT("The function has no return slot"), Layout[2], -1)
		|| !TestTrue(TEXT("The described input offset matches the reflected byte slot and is in bounds"),
			Layout[3] == ObjectType->GetOffset_ForInternal() && Layout[3] >= 0 && Layout[3] < Layout[0]))
	{
		return false;
	}

	TStrongObjectPtr<URadialForceComponent> Target(NewObject<URadialForceComponent>(GetTransientPackage()));
	const FArrayProperty* const Types = FindFProperty<FArrayProperty>(Class, TEXT("ObjectTypesToAffect"));
	const FByteProperty* const Element = Types != nullptr ? CastField<FByteProperty>(Types->Inner) : nullptr;
	if (!TestNotNull(TEXT("The target has a byte enum object-type array"), Element)
		|| !TestTrue(TEXT("The array stores EObjectTypeQuery values"), Element->Enum == ObjectType->Enum))
	{
		return false;
	}

	// The component's defaults already affect several object types. Use a fresh, empty array
	// so a successful invocation must actually add the selected value.
	FScriptArrayHelper AffectedTypes(Types, Types->ContainerPtrToValuePtr<void>(Target.Get()));
	AffectedTypes.EmptyValues();
	TestEqual(TEXT("The target starts with no affected object types"), AffectedTypes.Num(), 0);

	uint64 FrameId = 0;
	uint8* const Params = static_cast<uint8*>(Create(Function, Layout[0], Layout[1], &FrameId));
	ON_SCOPE_EXIT
	{
		if (FrameId != 0)
		{
			Release(FrameId);
		}
	};
	if (!TestNotNull(TEXT("Allocate an owned frame for AddObjectTypeToAffect"), Params))
	{
		return false;
	}

	constexpr int32 I32 = 5; // forward_frame_abi.inl
	constexpr int32 U8 = 2;
	constexpr int32 ScalarKind = -11;
	const int32 Offset = Layout[3];
	TestEqual(TEXT("The owned byte enum slot rejects the I32 selector"), SlotWidth(FrameId, Params, Offset, I32), ScalarKind);
	if (!TestEqual(TEXT("The owned byte enum slot accepts the U8 selector with width one"),
		SlotWidth(FrameId, Params, Offset, U8), 1))
	{
		return false;
	}

	// Exercise the native host slot and dispatch only, without a generated Rust wrapper.
	constexpr uint8 Payload = static_cast<uint8>(ObjectTypeQuery2);
	FMemory::Memcpy(Params + Offset, &Payload, sizeof(Payload));
	if (!TestTrue(TEXT("Direct native reflection invocation succeeds"), Invoke(Target.Get(), Function, Params, nullptr))
		|| !TestEqual(TEXT("Invocation adds exactly one object type to the target"), AffectedTypes.Num(), 1))
	{
		return false;
	}

	return TestEqual(TEXT("The added object type matches the one-byte payload"),
		Element->GetPropertyValue(AffectedTypes.GetRawPtr(0)), Payload);
}

#endif // WITH_DEV_AUTOMATION_TESTS && WITH_EDITOR

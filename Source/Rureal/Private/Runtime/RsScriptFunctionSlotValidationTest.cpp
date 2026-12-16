#include "Runtime/RsRuntimeHost.h"

#include "Camera/PlayerCameraManager.h"
#include "Engine/EngineTypes.h"
#include "Misc/AutomationTest.h"
#include "Misc/Guid.h"
#include "Rureal.h"
#include "Types/RsClass.h"
#include "Types/RsFunction.h"
#include "UObject/UnrealType.h"

#if WITH_DEV_AUTOMATION_TESTS

IMPLEMENT_SIMPLE_AUTOMATION_TEST(
	FRsScriptFunctionSlotValidationTest,
	"Rureal.ScriptFunctionSlotValidation",
	EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

namespace
{
	constexpr int32 RsSlotMaxParams = 8;
	constexpr uint32 RsSlotEvent =
		static_cast<uint32>(Rureal::Interop::EScriptFunctionFlags::Event);
	constexpr uint32 RsSlotReturn =
		static_cast<uint32>(Rureal::Interop::EScriptParamFlags::Return);
	constexpr uint32 RsSlotOut =
		static_cast<uint32>(Rureal::Interop::EScriptParamFlags::Out);
	constexpr uint32 RsSlotReference =
		static_cast<uint32>(Rureal::Interop::EScriptParamFlags::Reference);
	constexpr uint32 RsSlotConst =
		static_cast<uint32>(Rureal::Interop::EScriptParamFlags::Const);

	int32 RsSlotDummyInvoke(uint64, const Rureal::Interop::FRsScriptCallContext*)
	{
		return 0;
	}

	/**
	 * Builds a class descriptor whose function overrides one native event. The
	 * parameter table is derived from the parent's reflected slot order, but every
	 * Rust-side name is deliberately different from the reflected name.
	 */
	struct FRsSlotOverrideFixture
	{
		Rureal::Interop::FRsScriptParamDescriptor Params[RsSlotMaxParams] = {};
		Rureal::Interop::FRsScriptFunctionDescriptor Functions[2] = {};
		Rureal::Interop::FRsScriptClassDescriptor Descriptor = {};
		TArray<TUniquePtr<FTCHARToUTF8>> Storage;
		int32 ParamCount = 0;

		const ANSICHAR* Intern(const FString& Value)
		{
			Storage.Add(MakeUnique<FTCHARToUTF8>(*Value));
			return Storage.Last()->Get();
		}

		void Reset(const FString& ClassName, UClass* Base, const ANSICHAR* FunctionName, uint32 Flags)
		{
			Storage.Reset();
			ParamCount = 0;
			for (Rureal::Interop::FRsScriptParamDescriptor& Param : Params)
			{
				Param = {};
			}
			Functions[0] = {};
			Functions[1] = {};
			Descriptor = {};

			Descriptor.AbiVersion = Rureal::Interop::ScriptAbiVersion;
			Descriptor.Size = sizeof(Descriptor);
			Descriptor.ClassName = Intern(ClassName);
			Descriptor.BaseClassPath = Intern(Base->GetPathName());

			Functions[0].Name = FunctionName;
			Functions[0].Flags = Flags;
			Functions[0].Invoke = &RsSlotDummyInvoke;
			Functions[0].Params = Params;

			Descriptor.Functions = Functions;
			Descriptor.FunctionCount = 1;
		}

		uint32 KindFor(const FProperty* Property, const ANSICHAR*& OutTypePath)
		{
			using Rureal::Interop::EScriptTypeKind;
			OutTypePath = nullptr;
			if (CastField<FBoolProperty>(Property) != nullptr)
			{
				return static_cast<uint32>(EScriptTypeKind::Bool);
			}
			if (CastField<FFloatProperty>(Property) != nullptr)
			{
				return static_cast<uint32>(EScriptTypeKind::Float);
			}
			if (CastField<FDoubleProperty>(Property) != nullptr)
			{
				return static_cast<uint32>(EScriptTypeKind::Double);
			}
			// Unsigned integer properties derive from their signed counterpart.
			if (CastField<FUInt32Property>(Property) != nullptr)
			{
				return static_cast<uint32>(EScriptTypeKind::UInt32);
			}
			if (CastField<FUInt64Property>(Property) != nullptr)
			{
				return static_cast<uint32>(EScriptTypeKind::UInt64);
			}
			if (CastField<FInt64Property>(Property) != nullptr)
			{
				return static_cast<uint32>(EScriptTypeKind::Int64);
			}
			if (CastField<FIntProperty>(Property) != nullptr)
			{
				return static_cast<uint32>(EScriptTypeKind::Int32);
			}
			if (const FEnumProperty* Enum = CastField<FEnumProperty>(Property))
			{
				if (Enum->GetEnum() == nullptr)
				{
					return 0;
				}
				OutTypePath = Intern(Enum->GetEnum()->GetPathName());
				return static_cast<uint32>(EScriptTypeKind::Enum);
			}
			if (const FByteProperty* Byte = CastField<FByteProperty>(Property); Byte != nullptr && Byte->Enum != nullptr)
			{
				OutTypePath = Intern(Byte->Enum->GetPathName());
				return static_cast<uint32>(EScriptTypeKind::Enum);
			}
			if (const FStructProperty* Struct = CastField<FStructProperty>(Property))
			{
				OutTypePath = Intern(Struct->Struct->GetPathName());
				return static_cast<uint32>(EScriptTypeKind::Struct);
			}
			if (const FObjectProperty* Object = CastField<FObjectProperty>(Property))
			{
				OutTypePath = Intern(Object->PropertyClass->GetPathName());
				return static_cast<uint32>(EScriptTypeKind::Object);
			}
			return 0;
		}

		bool BuildFromParent(UFunction* Parent, const TCHAR* Prefix = TEXT("RustSlot"))
		{
			ParamCount = 0;
			for (TFieldIterator<FProperty> It(Parent, EFieldIteratorFlags::ExcludeSuper); It; ++It)
			{
				if (!It->HasAnyPropertyFlags(CPF_Parm))
				{
					continue;
				}
				if (ParamCount >= RsSlotMaxParams)
				{
					return false;
				}

				Rureal::Interop::FRsScriptParamDescriptor& Param = Params[ParamCount];
				Param = {};
				Param.Name = Intern(FString::Printf(TEXT("%s%d"), Prefix, ParamCount));
				Param.Kind = KindFor(*It, Param.TypePath);
				if (Param.Kind == 0)
				{
					return false;
				}

				const FBoolProperty* Bool = CastField<FBoolProperty>(*It);
				if (Bool != nullptr && !Bool->IsNativeBool())
				{
					return false;
				}

				const bool bReturn = It->HasAnyPropertyFlags(CPF_ReturnParm);
				const bool bConst = It->HasAnyPropertyFlags(CPF_ConstParm);
				const bool bOut = !bReturn && !bConst && It->HasAnyPropertyFlags(CPF_OutParm);
				const bool bRef = bOut && It->HasAnyPropertyFlags(CPF_ReferenceParm);
				Param.Flags = (bReturn ? RsSlotReturn : 0u)
					| (bConst ? RsSlotConst : 0u)
					| (bOut ? RsSlotOut : 0u)
					| (bRef ? RsSlotReference : 0u);

				++ParamCount;
			}
			Functions[0].ParamCount = ParamCount;
			return ParamCount > 0;
		}

		int32 FindReturnSlot() const
		{
			for (int32 Index = 0; Index < ParamCount; ++Index)
			{
				if ((Params[Index].Flags & RsSlotReturn) != 0)
				{
					return Index;
				}
			}
			return INDEX_NONE;
		}
	};
}

bool FRsScriptFunctionSlotValidationTest::RunTest(const FString& Parameters)
{
	(void)Parameters;
	FRurealRuntimeHost& Host = FRurealModule::Get().GetRuntimeHost();
	const FString Suffix = FGuid::NewGuid().ToString(EGuidFormats::Digits);
	constexpr uint32 Int32Kind = static_cast<uint32>(Rureal::Interop::EScriptTypeKind::Int32);

	UClass* const Base = APlayerCameraManager::StaticClass();
	UFunction* const Parent = Base != nullptr ? Base->FindFunctionByName(TEXT("BlueprintUpdateCamera")) : nullptr;
	if (!TestNotNull(TEXT("The native override fixture class is available"), Base)
		|| !TestNotNull(TEXT("The native override fixture function is available"), Parent))
	{
		return true;
	}
	// The fixture must exercise input, pure out, reference-out and return slots.
	if (!TestTrue(TEXT("The native override fixture has five reflected slots and a return"),
		Parent->NumParms == 5 && Parent->GetReturnProperty() != nullptr))
	{
		return true;
	}

	const ANSICHAR* const FunctionName = "BlueprintUpdateCamera";

	// A descriptor whose Rust parameter names differ from the parent's reflected
	// names is accepted because every slot matches by position.
	{
		FRsSlotOverrideFixture Fixture;
		const FString ClassName = FString::Printf(TEXT("ARsSlotPositional%s"), *Suffix);
		Fixture.Reset(ClassName, Base, FunctionName, RsSlotEvent);
		if (!TestTrue(TEXT("The fixture builds the parent's reflected slot table"), Fixture.BuildFromParent(Parent)))
		{
			return true;
		}
		for (int32 Index = 0; Index < Fixture.ParamCount; ++Index)
		{
			Fixture.Params[Index].Name = Fixture.Intern(FString::Printf(TEXT("RustRenamed%d"), Index));
		}

		TestTrue(TEXT("A position-matching override with renamed Rust parameters is accepted"),
			Host.RegisterScriptClass(&Fixture.Descriptor));
		URsClass* const ScriptClass = Host.FindScriptClass(FName(*ClassName));
		TestNotNull(TEXT("The positional override is registered"), ScriptClass);
		UFunction* const Compiled = ScriptClass != nullptr
			? ScriptClass->FindFunctionByName(TEXT("BlueprintUpdateCamera")) : nullptr;
		if (!TestNotNull(TEXT("The override function is published"), Compiled))
		{
			return true;
		}

		TestEqual(TEXT("The override keeps the parent's reflected slot count"),
			Compiled->NumParms, Parent->NumParms);
		TestNotNull(TEXT("The override keeps the parent's return slot"), Compiled->GetReturnProperty());
		TestNotNull(TEXT("Slot 0 keeps the parent's reflected name"),
			FindFProperty<FProperty>(Compiled, TEXT("CameraTarget")));
		TestNull(TEXT("Slot 0 does not publish the Rust name"),
			FindFProperty<FProperty>(Compiled, TEXT("RustRenamed0")));

		const FProperty* const Input = FindFProperty<FProperty>(Compiled, TEXT("CameraTarget"));
		TestTrue(TEXT("Slot 0 keeps the parent's input direction"),
			Input != nullptr
			&& !Input->HasAnyPropertyFlags(CPF_OutParm | CPF_ConstParm | CPF_ReturnParm));
		const FProperty* const Out = FindFProperty<FProperty>(Compiled, TEXT("NewCameraLocation"));
		TestTrue(TEXT("Slot 1 keeps the parent's pure-out direction"),
			Out != nullptr
			&& Out->HasAnyPropertyFlags(CPF_OutParm)
			&& !Out->HasAnyPropertyFlags(CPF_ReferenceParm | CPF_ConstParm | CPF_ReturnParm));
	}

	// A type mismatch is rejected at the parent slot's position.
	{
		FRsSlotOverrideFixture Fixture;
		const FString ClassName = FString::Printf(TEXT("ARsSlotTypeMismatch%s"), *Suffix);
		Fixture.Reset(ClassName, Base, FunctionName, RsSlotEvent);
		if (!TestTrue(TEXT("The type-mismatch fixture builds"), Fixture.BuildFromParent(Parent)))
		{
			return true;
		}
		Fixture.Params[1].Kind = Int32Kind;
		Fixture.Params[1].TypePath = nullptr;

		AddExpectedError(TEXT("does not match parent slot"), EAutomationExpectedErrorFlags::Contains, 1);
		TestFalse(TEXT("A parameter type mismatch is rejected by position"),
			Host.RegisterScriptClass(&Fixture.Descriptor));
		TestNull(TEXT("The mismatched class is not registered"), Host.FindScriptClass(FName(*ClassName)));
	}

	// Direction flags are normalized from the parent slot, not from the Rust name.
	{
		FRsSlotOverrideFixture Fixture;
		const FString ClassName = FString::Printf(TEXT("ARsSlotDirectionMismatch%s"), *Suffix);
		Fixture.Reset(ClassName, Base, FunctionName, RsSlotEvent);
		if (!TestTrue(TEXT("The direction-mismatch fixture builds"), Fixture.BuildFromParent(Parent)))
		{
			return true;
		}
		Fixture.Params[0].Flags |= RsSlotOut;

		AddExpectedError(TEXT("does not match parent slot"), EAutomationExpectedErrorFlags::Contains, 1);
		TestFalse(TEXT("An input slot marked Out is rejected by position"),
			Host.RegisterScriptClass(&Fixture.Descriptor));
		TestNull(TEXT("The direction-mismatched class is not registered"), Host.FindScriptClass(FName(*ClassName)));
	}

	// The return flag must land on the parent's return position.
	{
		FRsSlotOverrideFixture Fixture;
		const FString ClassName = FString::Printf(TEXT("ARsSlotReturnPosition%s"), *Suffix);
		Fixture.Reset(ClassName, Base, FunctionName, RsSlotEvent);
		if (!TestTrue(TEXT("The return-position fixture builds"), Fixture.BuildFromParent(Parent)))
		{
			return true;
		}
		const int32 ReturnSlot = Fixture.FindReturnSlot();
		if (!TestTrue(TEXT("The fixture has a return slot"), ReturnSlot != INDEX_NONE))
		{
			return true;
		}
		Fixture.Params[ReturnSlot].Flags &= ~RsSlotReturn;
		Fixture.Params[0].Flags |= RsSlotReturn;

		AddExpectedError(TEXT("does not match parent slot"), EAutomationExpectedErrorFlags::Contains, 1);
		TestFalse(TEXT("A return flag on the wrong parent position is rejected"),
			Host.RegisterScriptClass(&Fixture.Descriptor));
		TestNull(TEXT("The misplaced-return class is not registered"), Host.FindScriptClass(FName(*ClassName)));
	}

	// A descriptor may not omit the parent's return slot or add extra slots.
	{
		FRsSlotOverrideFixture Fixture;
		const FString ClassName = FString::Printf(TEXT("ARsSlotMissingReturn%s"), *Suffix);
		Fixture.Reset(ClassName, Base, FunctionName, RsSlotEvent);
		if (!TestTrue(TEXT("The missing-return fixture builds"), Fixture.BuildFromParent(Parent)))
		{
			return true;
		}
		const int32 ReturnSlot = Fixture.FindReturnSlot();
		if (!TestTrue(TEXT("The missing-return fixture has a return slot"), ReturnSlot != INDEX_NONE))
		{
			return true;
		}
		Fixture.Functions[0].ParamCount = ReturnSlot;

		AddExpectedError(TEXT("missing parent parameter"), EAutomationExpectedErrorFlags::Contains, 1);
		TestFalse(TEXT("An override that omits the parent return slot is rejected"),
			Host.RegisterScriptClass(&Fixture.Descriptor));
		TestNull(TEXT("The incomplete override class is not registered"), Host.FindScriptClass(FName(*ClassName)));
	}

	{
		FRsSlotOverrideFixture Fixture;
		const FString ClassName = FString::Printf(TEXT("ARsSlotExtraParam%s"), *Suffix);
		Fixture.Reset(ClassName, Base, FunctionName, RsSlotEvent);
		if (!TestTrue(TEXT("The extra-parameter fixture builds"), Fixture.BuildFromParent(Parent)))
		{
			return true;
		}
		Rureal::Interop::FRsScriptParamDescriptor& Extra = Fixture.Params[Fixture.ParamCount];
		Extra = Fixture.Params[0];
		Extra.Name = Fixture.Intern(TEXT("RustExtra"));
		Extra.Flags = 0;
		Fixture.Functions[0].ParamCount = Fixture.ParamCount + 1;

		AddExpectedError(TEXT("declares more parameters than its parent"), EAutomationExpectedErrorFlags::Contains, 1);
		TestFalse(TEXT("An override with an extra parameter is rejected"),
			Host.RegisterScriptClass(&Fixture.Descriptor));
		TestNull(TEXT("The over-long override class is not registered"), Host.FindScriptClass(FName(*ClassName)));
	}

	// Incomplete descriptors are rejected before the class is created.
	{
		FRsSlotOverrideFixture Fixture;
		const FString ClassName = FString::Printf(TEXT("ARsSlotMissingInvoke%s"), *Suffix);
		Fixture.Reset(ClassName, Base, FunctionName, RsSlotEvent);
		if (!TestTrue(TEXT("The missing-invoke fixture builds"), Fixture.BuildFromParent(Parent)))
		{
			return true;
		}
		Fixture.Functions[0].Invoke = nullptr;

		AddExpectedError(TEXT("invalid or duplicate function"), EAutomationExpectedErrorFlags::Contains, 1);
		TestFalse(TEXT("A function descriptor without an invoke callback is rejected"),
			Host.RegisterScriptClass(&Fixture.Descriptor));
		TestNull(TEXT("The incomplete class is not registered"), Host.FindScriptClass(FName(*ClassName)));
	}

	{
		FRsSlotOverrideFixture Fixture;
		const FString ClassName = FString::Printf(TEXT("ARsSlotMissingParamName%s"), *Suffix);
		Fixture.Reset(ClassName, Base, FunctionName, RsSlotEvent);
		if (!TestTrue(TEXT("The missing-parameter-name fixture builds"), Fixture.BuildFromParent(Parent)))
		{
			return true;
		}
		Fixture.Params[1].Name = nullptr;

		AddExpectedError(TEXT("invalid or duplicate parameter"), EAutomationExpectedErrorFlags::Contains, 1);
		TestFalse(TEXT("A parameter descriptor without a name is rejected"),
			Host.RegisterScriptClass(&Fixture.Descriptor));
		TestNull(TEXT("The unnamed-parameter class is not registered"), Host.FindScriptClass(FName(*ClassName)));
	}

	// Duplicate function descriptors are rejected before any object creation.
	{
		FRsSlotOverrideFixture Fixture;
		const FString ClassName = FString::Printf(TEXT("ARsSlotDuplicateFunction%s"), *Suffix);
		Fixture.Reset(ClassName, Base, FunctionName, RsSlotEvent);
		if (!TestTrue(TEXT("The duplicate-function fixture builds"), Fixture.BuildFromParent(Parent)))
		{
			return true;
		}
		Fixture.Functions[1] = Fixture.Functions[0];
		Fixture.Descriptor.FunctionCount = 2;

		AddExpectedError(TEXT("invalid or duplicate function"), EAutomationExpectedErrorFlags::Contains, 1);
		TestFalse(TEXT("Duplicate function descriptors are rejected"),
			Host.RegisterScriptClass(&Fixture.Descriptor));
		TestNull(TEXT("The duplicate-function class is not registered"), Host.FindScriptClass(FName(*ClassName)));
	}

	// The return slot's type must also match the parent position, not just its
	// direction.
	{
		FRsSlotOverrideFixture Fixture;
		const FString ClassName = FString::Printf(TEXT("ARsSlotReturnType%s"), *Suffix);
		Fixture.Reset(ClassName, Base, FunctionName, RsSlotEvent);
		if (!TestTrue(TEXT("The return-type fixture builds"), Fixture.BuildFromParent(Parent)))
		{
			return true;
		}
		const int32 ReturnSlot = Fixture.FindReturnSlot();
		if (!TestTrue(TEXT("The return-type fixture has a return slot"), ReturnSlot != INDEX_NONE))
		{
			return true;
		}
		Fixture.Params[ReturnSlot].Kind = Fixture.Params[ReturnSlot].Kind == Int32Kind
			? static_cast<uint32>(Rureal::Interop::EScriptTypeKind::Float)
			: Int32Kind;
		Fixture.Params[ReturnSlot].TypePath = nullptr;

		AddExpectedError(TEXT("does not match parent slot"), EAutomationExpectedErrorFlags::Contains, 1);
		TestFalse(TEXT("A return type mismatch is rejected by position"),
			Host.RegisterScriptClass(&Fixture.Descriptor));
		TestNull(TEXT("The mismatched-return-type class is not registered"),
			Host.FindScriptClass(FName(*ClassName)));
	}

	// Constness is part of the parent slot's direction and must not be guessed
	// from the Rust-side parameter name.
	{
		FRsSlotOverrideFixture Fixture;
		const FString ClassName = FString::Printf(TEXT("ARsSlotConstMismatch%s"), *Suffix);
		Fixture.Reset(ClassName, Base, FunctionName, RsSlotEvent);
		if (!TestTrue(TEXT("The const-mismatch fixture builds"), Fixture.BuildFromParent(Parent)))
		{
			return true;
		}
		Fixture.Params[0].Flags |= RsSlotConst;

		AddExpectedError(TEXT("does not match parent slot"), EAutomationExpectedErrorFlags::Contains, 1);
		TestFalse(TEXT("An input slot marked Const is rejected against a by-value parent slot"),
			Host.RegisterScriptClass(&Fixture.Descriptor));
		TestNull(TEXT("The const-mismatched class is not registered"),
			Host.FindScriptClass(FName(*ClassName)));
	}

	// Reference-ness is likewise fixed by the parent slot's direction.
	{
		FRsSlotOverrideFixture Fixture;
		const FString ClassName = FString::Printf(TEXT("ARsSlotReferenceMismatch%s"), *Suffix);
		Fixture.Reset(ClassName, Base, FunctionName, RsSlotEvent);
		if (!TestTrue(TEXT("The reference-mismatch fixture builds"), Fixture.BuildFromParent(Parent)))
		{
			return true;
		}
		int32 PureOutSlot = INDEX_NONE;
		for (int32 Index = 0; Index < Fixture.ParamCount; ++Index)
		{
			if ((Fixture.Params[Index].Flags & (RsSlotOut | RsSlotReference | RsSlotReturn)) == RsSlotOut)
			{
				PureOutSlot = Index;
				break;
			}
		}
		if (!TestTrue(TEXT("The reference-mismatch fixture has a pure out slot"), PureOutSlot != INDEX_NONE))
		{
			return true;
		}
		Fixture.Params[PureOutSlot].Flags |= RsSlotReference;

		AddExpectedError(TEXT("does not match parent slot"), EAutomationExpectedErrorFlags::Contains, 1);
		TestFalse(TEXT("A pure out slot marked Reference is rejected by position"),
			Host.RegisterScriptClass(&Fixture.Descriptor));
		TestNull(TEXT("The reference-mismatched class is not registered"),
			Host.FindScriptClass(FName(*ClassName)));
	}

	// Engine TEnumAsByte / Namespaced enums are reflected as FByteProperty with Enum
	// metadata. Overrides must resolve to that same representation to register.
	{
		UClass* const ActorClass = AActor::StaticClass();
		UFunction* const EndPlay = ActorClass != nullptr
			? ActorClass->FindFunctionByName(TEXT("ReceiveEndPlay")) : nullptr;
		if (TestNotNull(TEXT("The actor end-play event is available"), EndPlay))
		{
			FRsSlotOverrideFixture Fixture;
			const FString ClassName = FString::Printf(TEXT("ARsSlotEnumOverride%s"), *Suffix);
			Fixture.Reset(ClassName, ActorClass, "ReceiveEndPlay", RsSlotEvent);
			if (TestTrue(TEXT("The enum override fixture builds from the parent slots"),
				Fixture.BuildFromParent(EndPlay)))
			{
				const uint32 EnumKind = static_cast<uint32>(Rureal::Interop::EScriptTypeKind::Enum);
				if (TestEqual(TEXT("The fixture declares the enum input"), Fixture.ParamCount, 1)
					&& TestEqual(TEXT("The enum input kind"), Fixture.Params[0].Kind, EnumKind))
				{
					TestTrue(TEXT("An engine namespaced enum slot matches by position"),
						Host.RegisterScriptClass(&Fixture.Descriptor));
					URsClass* const ScriptClass = Host.FindScriptClass(FName(*ClassName));
					URsFunction* const Compiled = ScriptClass != nullptr
						? Cast<URsFunction>(ScriptClass->FindFunctionByName(TEXT("ReceiveEndPlay"))) : nullptr;
					if (TestNotNull(TEXT("The enum override is compiled"), Compiled))
					{
						const FProperty* const Reason = FindFProperty<FProperty>(Compiled, TEXT("EndPlayReason"));
						const FByteProperty* const Byte = CastField<FByteProperty>(Reason);
						TestTrue(TEXT("The compiled enum slot keeps the parent's byte representation"),
							Byte != nullptr && Byte->Enum == StaticEnum<EEndPlayReason::Type>()
							&& Byte->GetSize() == 1);
						TestNotNull(TEXT("The compiled override keeps a Rust binding"), Compiled->RustBinding);
					}
				}
			}
		}
	}

	// A regular (non-override) function publishes exactly the descriptor's slots
	// and builds Rust frame offsets in declaration order, without a parent and
	// without consulting Rust-side names.
	{
		FRsSlotOverrideFixture Fixture;
		const FString ClassName = FString::Printf(TEXT("ARsRegularSlot%s"), *Suffix);
		Fixture.Reset(ClassName, Base, "RsRegularSlotProbe", 0);
		Fixture.Functions[0].ParamCount = 3;

		Fixture.Params[0].Name = Fixture.Intern(TEXT("RustInput"));
		Fixture.Params[0].Kind = Int32Kind;
		Fixture.Params[0].Flags = 0;

		Fixture.Params[1].Name = Fixture.Intern(TEXT("RustOutText"));
		Fixture.Params[1].Kind = static_cast<uint32>(Rureal::Interop::EScriptTypeKind::String);
		Fixture.Params[1].Flags = RsSlotOut | RsSlotReference;

		Fixture.Params[2].Name = Fixture.Intern(TEXT("RustReturn"));
		Fixture.Params[2].Kind = static_cast<uint32>(Rureal::Interop::EScriptTypeKind::Float);
		Fixture.Params[2].Flags = RsSlotReturn;

		if (!TestTrue(TEXT("A regular function descriptor is accepted"),
			Host.RegisterScriptClass(&Fixture.Descriptor)))
		{
			return true;
		}
		URsClass* const ScriptClass = Host.FindScriptClass(FName(*ClassName));
		URsFunction* const Compiled = ScriptClass != nullptr
			? Cast<URsFunction>(ScriptClass->FindFunctionByName(TEXT("RsRegularSlotProbe"))) : nullptr;
		if (!TestNotNull(TEXT("The regular function is published"), Compiled))
		{
			return true;
		}

		TestEqual(TEXT("The regular function publishes all three descriptor slots"), Compiled->NumParms, 3);
		const FIntProperty* const Input = FindFProperty<FIntProperty>(Compiled, TEXT("RustInput"));
		const FStrProperty* const OutText = FindFProperty<FStrProperty>(Compiled, TEXT("RustOutText"));
		const FFloatProperty* const Return = CastField<FFloatProperty>(Compiled->GetReturnProperty());
		TestTrue(TEXT("The input keeps its by-value direction"),
			Input != nullptr && Input->HasAnyPropertyFlags(CPF_Parm)
			&& !Input->HasAnyPropertyFlags(CPF_OutParm | CPF_ReferenceParm | CPF_ConstParm | CPF_ReturnParm));
		TestTrue(TEXT("The out slot keeps its Out|Reference direction"),
			OutText != nullptr && OutText->HasAllPropertyFlags(CPF_Parm | CPF_OutParm | CPF_ReferenceParm)
			&& !OutText->HasAnyPropertyFlags(CPF_ConstParm | CPF_ReturnParm));
		TestTrue(TEXT("The declared return is the function's return slot"),
			Return != nullptr && Return->HasAllPropertyFlags(CPF_Parm | CPF_OutParm | CPF_ReturnParm));

		const FRsRustFunctionBinding* const Binding = Compiled->RustBinding;
		TestNotNull(TEXT("The regular function has a Rust binding"), Binding);
		if (Binding != nullptr && Input != nullptr && OutText != nullptr && Return != nullptr)
		{
			TestEqual(TEXT("ParamOffsets excludes the return slot"), Binding->ParamOffsets.Num(), 2);
			if (Binding->ParamOffsets.Num() == 2)
			{
				TestEqual(TEXT("The first offset follows declaration order"),
					Binding->ParamOffsets[0], Input->GetOffset_ForInternal());
				TestEqual(TEXT("The second offset follows declaration order"),
					Binding->ParamOffsets[1], OutText->GetOffset_ForInternal());
				TestTrue(TEXT("The return offset is not treated as a parameter slot"),
					Binding->ParamOffsets[0] != Return->GetOffset_ForInternal()
					&& Binding->ParamOffsets[1] != Return->GetOffset_ForInternal());
			}
		}
	}

	return true;
}

#endif // WITH_DEV_AUTOMATION_TESTS

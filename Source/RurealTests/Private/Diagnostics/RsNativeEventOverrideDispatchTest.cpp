#include "Misc/AutomationTest.h"
#include "RsTestFixture.h"

#if WITH_DEV_AUTOMATION_TESTS

#include "Extensions/RurealEditorSubsystem.h"
#include "Interop/RsInterop.h"
#include "Misc/Guid.h"
#include "Rureal.h"
#include "Runtime/RsObjectId.h"
#include "Runtime/RsRuntimeHost.h"
#include "Types/RsClass.h"
#include "Types/RsFunction.h"
#include "UObject/Package.h"
#include "UObject/Script.h"
#include "UObject/UnrealType.h"

IMPLEMENT_SIMPLE_AUTOMATION_TEST(
	FRsNativeEventOverrideDispatchTest,
	"Rureal.Interop.NativeEventOverrideDispatch",
	EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

namespace
{
	int32 GNativeEventInvokeCount = 0;
	uint64 GNativeEventObjectId = 0;
	const UFunction* GNativeEventFunction = nullptr;
	const UObject* GNativeEventOuter = nullptr;
	// The fixture returns false while it registers so the subsystem collection does
	// not keep an instance alive for the lifetime of the editor.
	bool GNativeEventReturnValue = false;

	int32 RsNativeEventInvoke(uint64 ObjectId, const Rureal::Interop::FRsScriptCallContext* Context)
	{
		++GNativeEventInvokeCount;
		GNativeEventObjectId = ObjectId;
		GNativeEventFunction = Context != nullptr
			? static_cast<const UFunction*>(Context->Function)
			: nullptr;
		GNativeEventOuter = nullptr;
		if (Context != nullptr && Context->Params != nullptr && Context->ParamOffsets != nullptr)
		{
			GNativeEventOuter = *reinterpret_cast<const UObject* const*>(
				Context->Params + Context->ParamOffsets[0]);
		}
		if (Context != nullptr && Context->ReturnAddress != nullptr)
		{
			*reinterpret_cast<bool*>(Context->ReturnAddress) = GNativeEventReturnValue;
		}
		return 0;
	}

	/** Mirrors the host's Out/Reference/Const interpretation for an override slot. */
	uint32 ScriptParamFlags(const FProperty* Property)
	{
		const bool bReturn = Property->HasAnyPropertyFlags(CPF_ReturnParm);
		const bool bConst = Property->HasAnyPropertyFlags(CPF_ConstParm);
		const bool bOut = !bReturn && !bConst && Property->HasAnyPropertyFlags(CPF_OutParm);
		const bool bReference = bOut && Property->HasAnyPropertyFlags(CPF_ReferenceParm);

		uint32 Flags = 0;
		if (bOut)
		{
			Flags |= static_cast<uint32>(Rureal::Interop::EScriptParamFlags::Out);
		}
		if (bReturn)
		{
			Flags |= static_cast<uint32>(Rureal::Interop::EScriptParamFlags::Return);
		}
		if (bReference)
		{
			Flags |= static_cast<uint32>(Rureal::Interop::EScriptParamFlags::Reference);
		}
		if (bConst)
		{
			Flags |= static_cast<uint32>(Rureal::Interop::EScriptParamFlags::Const);
		}
		return Flags;
	}
}

bool FRsNativeEventOverrideDispatchTest::RunTest(const FString& Parameters)
{
	(void)Parameters;
	if (!TestTrue(TEXT("ProcessEvent fixture runs on the game thread"), IsInGameThread()))
	{
		return false;
	}

	FRurealRuntimeHost& Host = FRurealModule::Get().GetRuntimeHost();

	// The fixture uses the plugin's real BlueprintNativeEvent, whose generated thunk
	// only takes the script path when the object's dynamic class is not native.
	UFunction* const NativeEvent = URurealEditorSubsystem::StaticClass()->FindFunctionByName(
		TEXT("K2_ShouldCreateSubsystem"));
	if (!TestNotNull(TEXT("URurealEditorSubsystem exposes the native event thunk"), NativeEvent)
		|| !TestTrue(TEXT("K2_ShouldCreateSubsystem is a BlueprintNativeEvent"),
			NativeEvent->HasAnyFunctionFlags(FUNC_BlueprintEvent)))
	{
		return false;
	}

	TArray<FProperty*> NativeParams;
	for (TFieldIterator<FProperty> It(NativeEvent, EFieldIteratorFlags::ExcludeSuper);
		It && It->HasAnyPropertyFlags(CPF_Parm); ++It)
	{
		NativeParams.Add(*It);
	}
	if (!TestEqual(TEXT("The native event has one object input and one bool return"), NativeParams.Num(), 2))
	{
		return false;
	}

	Rureal::Interop::FRsScriptParamDescriptor Params[2] = {};
	bool bHasOuterParameter = false;
	bool bHasReturnParameter = false;
	for (int32 Index = 0; Index < NativeParams.Num(); ++Index)
	{
		const FProperty* const Property = NativeParams[Index];
		Params[Index].Flags = ScriptParamFlags(Property);

		if (const FObjectProperty* const ObjectProperty = CastField<FObjectProperty>(Property))
		{
			if (ObjectProperty->PropertyClass != UObject::StaticClass()
				|| Property->HasAnyPropertyFlags(CPF_ReturnParm | CPF_OutParm | CPF_ReferenceParm))
			{
				AddError(FString::Printf(
					TEXT("Unexpected native event object slot '%s'; the fixture expects a plain UObject input."),
					*Property->GetName()));
				return false;
			}
			Params[Index].Name = "SubsystemOuter";
			Params[Index].Kind = static_cast<uint32>(Rureal::Interop::EScriptTypeKind::Object);
			Params[Index].TypePath = "/Script/CoreUObject.Object";
			bHasOuterParameter = true;
			continue;
		}

		if (CastField<FBoolProperty>(Property) != nullptr)
		{
			if (!Property->HasAnyPropertyFlags(CPF_ReturnParm))
			{
				AddError(FString::Printf(
					TEXT("Unexpected non-return bool slot '%s'; the fixture expects only the event return."),
					*Property->GetName()));
				return false;
			}
			Params[Index].Name = "ReturnValue";
			Params[Index].Kind = static_cast<uint32>(Rureal::Interop::EScriptTypeKind::Bool);
			bHasReturnParameter = true;
			continue;
		}

		AddError(FString::Printf(
			TEXT("Unsupported native event parameter '%s'; the fixture only describes UObject and bool slots."),
			*Property->GetName()));
		return false;
	}
	if (!TestTrue(TEXT("The native event matches the object input and bool return layout"),
		bHasOuterParameter && bHasReturnParameter))
	{
		return false;
	}

	// No project Rust class overrides a BlueprintNativeEvent yet; the Rust IEditorSubsystem
	// mapping emits this exact event name, so register the same descriptor shape through
	// the real host ABI while keeping the invoke callback in this test.
	Rureal::Interop::FRsScriptFunctionDescriptor Function = {};
	Function.Name = "K2_ShouldCreateSubsystem";
	Function.Flags = static_cast<uint32>(Rureal::Interop::EScriptFunctionFlags::Event);
	Function.Params = Params;
	Function.ParamCount = UE_ARRAY_COUNT(Params);
	Function.Invoke = &RsNativeEventInvoke;

	const FString Suffix = FGuid::NewGuid().ToString(EGuidFormats::Digits);
	const FString ClassName = FString::Printf(TEXT("URsNativeEventProbe%s"), *Suffix);
	FTCHARToUTF8 ClassNameUtf8(*ClassName);
	const FString BasePath = URurealEditorSubsystem::StaticClass()->GetPathName();
	FTCHARToUTF8 BasePathUtf8(*BasePath);

	Rureal::Interop::FRsScriptClassDescriptor Descriptor = {};
	Descriptor.AbiVersion = Rureal::Interop::ScriptAbiVersion;
	Descriptor.Size = sizeof(Descriptor);
	Descriptor.ClassName = ClassNameUtf8.Get();
	Descriptor.BaseClassPath = BasePathUtf8.Get();
	Descriptor.Functions = &Function;
	Descriptor.FunctionCount = 1;

	GNativeEventInvokeCount = 0;
	GNativeEventObjectId = 0;
	GNativeEventFunction = nullptr;
	GNativeEventOuter = nullptr;
	GNativeEventReturnValue = false;

	if (!TestTrue(TEXT("The native event override class registers"),
		Host.RegisterScriptClass(&Descriptor)))
	{
		return false;
	}

	URsClass* const ScriptClass = Host.FindScriptClass(FName(*ClassName));
	if (!TestNotNull(TEXT("The native event override class is registered"), ScriptClass)
		|| !TestTrue(TEXT("The override class derives from the native event base"),
			ScriptClass->GetSuperClass() == URurealEditorSubsystem::StaticClass()))
	{
		return false;
	}

	URsFunction* const Override = Cast<URsFunction>(
		ScriptClass->FindFunctionByName(TestFixtureFunctionName(ERsTestProbe::K2_ShouldCreateSubsystem)));
	if (!TestNotNull(TEXT("The override function is compiled"), Override)
		|| !TestTrue(TEXT("The override is a native BlueprintEvent function"),
			Override->HasAllFunctionFlags(FUNC_Native | FUNC_BlueprintEvent))
		|| !TestTrue(TEXT("The override retains the native event as its super function"),
			Override->GetSuperFunction() == NativeEvent)
		|| !TestTrue(TEXT("The override carries the fixture Rust invoke callback"),
			Override->RustBinding != nullptr && Override->RustBinding->Invoke == &RsNativeEventInvoke))
	{
		return false;
	}

	URurealEditorSubsystem* const Receiver = Cast<URurealEditorSubsystem>(
		ScriptClass->GetDefaultObject());
	if (!TestNotNull(TEXT("The override class has a default object"), Receiver))
	{
		return false;
	}

	UObject* const ExpectedOuter = GetTransientPackage();
	for (const bool bExpectedReturn : {false, true})
	{
		GNativeEventInvokeCount = 0;
		GNativeEventObjectId = 0;
		GNativeEventFunction = nullptr;
		GNativeEventOuter = nullptr;
		GNativeEventReturnValue = bExpectedReturn;

		const bool bCreated = Receiver->ShouldCreateSubsystem(ExpectedOuter);
		const FString Prefix = bExpectedReturn
			? TEXT("Returning true through the native event: ")
			: TEXT("Returning false through the native event: ");

		TestEqual(Prefix + TEXT("dispatches exactly once"), GNativeEventInvokeCount, 1);
		TestEqual(Prefix + TEXT("receives the receiver object id"),
			GNativeEventObjectId, Rureal::Interop::MakeObjectId(Receiver));
		TestTrue(Prefix + TEXT("dispatches the compiled override function"),
			GNativeEventFunction == Override);
		TestTrue(Prefix + TEXT("receives the caller outer"), GNativeEventOuter == ExpectedOuter);
		TestTrue(Prefix + TEXT("publishes the script return value"), bCreated == bExpectedReturn);
	}

	// A later subsystem scan must not create an instance from this fixture.
	GNativeEventReturnValue = false;

	URsClass* const RustBase = Host.FindScriptClass(FName(TestFixtureActorName()));
	if (!TestNotNull(TEXT("The Rust script fixture class is registered"), RustBase))
	{
		return false;
	}

	const FString ChildName = FString::Printf(TEXT("URsNativeEventChild%s"), *Suffix);
	FTCHARToUTF8 ChildNameUtf8(*ChildName);
	const FString RustBasePath = RustBase->GetPathName();
	FTCHARToUTF8 RustBaseUtf8(*RustBasePath);

	Rureal::Interop::FRsScriptClassDescriptor Child = {};
	Child.AbiVersion = Rureal::Interop::ScriptAbiVersion;
	Child.Size = sizeof(Child);
	Child.ClassName = ChildNameUtf8.Get();
	Child.BaseClassPath = RustBaseUtf8.Get();

	AddExpectedError(TEXT("deriving from script class"), EAutomationExpectedErrorFlags::Contains, 1);
	TestFalse(TEXT("Explicit Rust-over-Rust inheritance is rejected"),
		Host.RegisterScriptClass(&Child));
	TestNull(TEXT("The rejected Rust-derived class is not registered"),
		Host.FindScriptClass(FName(*ChildName)));

	return true;
}

#endif

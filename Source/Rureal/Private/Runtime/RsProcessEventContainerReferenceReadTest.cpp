#include "Misc/AutomationTest.h"

#if WITH_DEV_AUTOMATION_TESTS && WITH_EDITOR

#include "Components/SceneComponent.h"
#include "Interop/RsValueCodec.h"
#include "RsKeyedBinding.h"
#include "Runtime/RsObjectId.h"
#include "Types/RsFunction.h"
#include "UObject/PropertyOptional.h"
#include "UObject/Script.h"
#include "UObject/StructOnScope.h"
#include "UObject/UnrealType.h"

namespace
{
	using namespace Rureal::KeyedAbi;
	using Rureal::Interop::EScriptTypeKind;
	using Rureal::Interop::FRsScriptCallContext;
	using Rureal::Interop::ValueCodec::FRsValueError;
	using Rureal::Interop::ValueCodec::FRsValuePayload;
	using FReadReferenceElement = bool (RUREAL_KEYED_CC *)(
		uint8*, void*, uint8*, uint32, int32, int32, uint32, uint32, uint32,
		FRsValuePayload*, FRsValueError*);

	constexpr uint64 UnwrittenId = MAX_uint64;
	constexpr int32 CallerOutput = -31;
	constexpr int32 CallerReturn = -47;
	constexpr int32 WrittenOutput = 101;
	constexpr int32 WrittenReturn = 102;

	struct FContainerReferenceProbe
	{
		FReadReferenceElement Read = nullptr;
		EScriptTypeKind DeclaredValueKind = EScriptTypeKind::Object;
		int32 Entry = 0;
		int32 KeyStatus = -2;
		int32 ValueStatus = -2;
		uint64 KeyId = UnwrittenId;
		uint64 ValueId = UnwrittenId;
		int32 BodyCalls = 0;
	};

	FContainerReferenceProbe* ActiveContainerReferenceProbe = nullptr;

	int32 InvokeContainerReferenceProbe(uint64, const FRsScriptCallContext* Context)
	{
		FContainerReferenceProbe& Probe = *ActiveContainerReferenceProbe;
		// Seed the scratch frame before decoding so failure tests publication, not just the absence of a write.
		*reinterpret_cast<int32*>(Context->Params + Context->ParamOffsets[1]) = WrittenOutput;
		*reinterpret_cast<int32*>(Context->ReturnAddress) = WrittenReturn;
		if (Probe.Read == nullptr)
		{
			return -1;
		}

		void* Function = const_cast<void*>(Context->Function);
		const auto ReadReference = [&](uint32 Kind, uint32 Access, bool bOptional, uint64& OutId) -> int32
		{
			FRsValuePayload Payload{};
			FRsValueError Error{};
			const bool bOk = Probe.Read(Context->Params, Function, nullptr, 0, 0, Probe.Entry,
				Access, Kind, bOptional ? 24 : 23, &Payload, &Error);
			if (!bOk)
			{
				return -1;
			}
			if (!Payload.bIsSet)
			{
				return 0;
			}
			OutId = Payload.ObjectId;
			return 1;
		};
		Probe.KeyStatus = ReadReference(static_cast<uint32>(EScriptTypeKind::Class), 1, false, Probe.KeyId);
		Probe.ValueStatus = ReadReference(
			static_cast<uint32>(Probe.DeclaredValueKind), 2, true, Probe.ValueId);
		if (Probe.KeyStatus != (Probe.Entry == INDEX_NONE ? 0 : 1) || Probe.ValueStatus < 0)
		{
			return -1;
		}
		++Probe.BodyCalls;
		return 0;
	}
}

IMPLEMENT_SIMPLE_AUTOMATION_TEST(FRsProcessEventContainerReferenceReadTest, "Rureal.Interop.ProcessEventContainerReferenceRead",
	EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

bool FRsProcessEventContainerReferenceReadTest::RunTest(const FString& Parameters)
{
	(void)Parameters;
	const auto Read = reinterpret_cast<FReadReferenceElement>(FRsBindsRegistry::GetBoundFunction(
		"Bind_RsScript", "Bind_RsScript_ValueCodecFrameCellRead_v1_bool_bytes_ptr_bytes_u32_i32_i32_u32_u32_u32_valuepayloadout_valueerrorout_c64",
		GetRurealFunctionSize(static_cast<FReadReferenceElement>(nullptr))));
	if (!TestTrue(TEXT("The checked reference reader is registered under its keyed ABI"), Read != nullptr))
	{
		return false;
	}

	USceneComponent* Receiver = NewObject<USceneComponent>();
	USceneComponent* Target = NewObject<USceneComponent>();
	UClass* OwnerClass = Receiver->GetClass();
	const FName FunctionName = MakeUniqueObjectName(OwnerClass, URsFunction::StaticClass(), TEXT("ContainerReferenceReadProbe"));
	URsFunction* Function = NewObject<URsFunction>(OwnerClass, FunctionName, RF_Transient);
	Function->FunctionFlags = FUNC_Native | FUNC_Public | FUNC_HasOutParms;

	auto* Return = new FIntProperty(Function, TEXT("ReturnValue"));
	Return->SetPropertyFlags(CPF_Parm | CPF_OutParm | CPF_ReturnParm);
	Function->AddCppProperty(Return);
	auto* Output = new FIntProperty(Function, TEXT("Output"));
	Output->SetPropertyFlags(CPF_Parm | CPF_OutParm);
	Function->AddCppProperty(Output);
	auto* Map = new FMapProperty(Function, TEXT("Values"));
	auto* Key = new FClassProperty(Map, NAME_None);
	Key->PropertyClass = UClass::StaticClass();
	Key->SetMetaClass(UObject::StaticClass());
	Key->SetPropertyFlags(CPF_HasGetValueTypeHash);
	Map->AddCppProperty(Key);
	auto* Optional = new FOptionalProperty(Map, NAME_None);
	auto* Inner = new FObjectProperty(Optional, NAME_None);
	Inner->PropertyClass = USceneComponent::StaticClass();
	Optional->SetValueProperty(Inner);
	Map->AddCppProperty(Optional);
	Map->SetPropertyFlags(CPF_Parm);
	Function->AddCppProperty(Map);
	Function->StaticLink(true);
	Function->Bind();
	if (!TestTrue(TEXT("The fixture has a map, an out parameter, and a distinct return slot"),
		Function->NumParms == 3 && Function->GetReturnProperty() == Return))
	{
		return false;
	}

	FRsRustFunctionBinding Binding;
	Binding.FunctionName = FunctionName;
	Binding.Invoke = &InvokeContainerReferenceProbe;
	Binding.ParamOffsets = {Map->GetOffset_ForInternal(), Output->GetOffset_ForInternal()};
	TGuardValue<FRsRustFunctionBinding*> InstallBinding(Function->RustBinding, &Binding);
	TGuardValue<bool> AllowScriptExecution(GAllowActorScriptExecutionInEditor, true);
	const uint64 ClassId = Rureal::Interop::MakeObjectId(OwnerClass);
	const uint64 TargetId = Rureal::Interop::MakeObjectId(Target);

	const auto Run = [&](const TCHAR* Label, FReadReferenceElement Reader, EScriptTypeKind Kind, bool bHasEntry,
		bool bSet, UObject* Reference, int32 ValueStatus, uint64 ValueId, bool bSuccess)
	{
		FStructOnScope Frame(Function);
		uint8* Params = Frame.GetStructMemory();
		FScriptMapHelper Values(Map, Map->ContainerPtrToValuePtr<uint8>(Params));
		if (bHasEntry)
		{
			const int32 Internal = Values.AddDefaultValue_Invalid_NeedsRehash();
			Key->SetObjectPropertyValue(Values.GetKeyPtr(Internal), OwnerClass);
			if (bSet)
			{
				Inner->SetObjectPropertyValue(Optional->MarkSetAndGetInitializedValuePointerToReplace(Values.GetValuePtr(Internal)), Reference);
			}
			Values.Rehash();
		}
		Output->SetPropertyValue_InContainer(Params, CallerOutput);
		Return->SetPropertyValue_InContainer(Params, CallerReturn);

		FContainerReferenceProbe Probe;
		Probe.Read = Reader;
		Probe.DeclaredValueKind = Kind;
		Probe.Entry = bHasEntry ? 0 : INDEX_NONE;
		TGuardValue<FContainerReferenceProbe*> SetProbe(ActiveContainerReferenceProbe, &Probe);
		const int32 CallsBefore = Binding.InvokeCount;
		if (!bSuccess)
		{
			AddExpectedError(FString::Printf(TEXT("Rust script function '%s' failed with code -1."), *FunctionName.ToString()),
				EAutomationExpectedErrorFlags::Contains, 1);
		}
		Receiver->ProcessEvent(Function, Params);

		const FString Prefix = FString(Label) + TEXT(": ");
		TestEqual(Prefix + TEXT("class key status"), Probe.KeyStatus, Reader == nullptr ? -2 : (bHasEntry ? 1 : 0));
		TestEqual(Prefix + TEXT("class key ID"), Probe.KeyId, Reader != nullptr && bHasEntry ? ClassId : UnwrittenId);
		TestEqual(Prefix + TEXT("object value status"), Probe.ValueStatus, ValueStatus);
		TestEqual(Prefix + TEXT("object value ID"), Probe.ValueId, ValueId);
		TestEqual(Prefix + TEXT("body calls"), Probe.BodyCalls, bSuccess ? 1 : 0);
		TestEqual(Prefix + TEXT("successful invokes"), Binding.InvokeCount - CallsBefore, bSuccess ? 1 : 0);
		TestEqual(Prefix + TEXT("caller out parameter"), Output->GetPropertyValue_InContainer(Params),
			bSuccess ? WrittenOutput : CallerOutput);
		TestEqual(Prefix + TEXT("caller return"), Return->GetPropertyValue_InContainer(Params),
			bSuccess ? WrittenReturn : CallerReturn);
	};

	using EKind = EScriptTypeKind;
	Run(TEXT("Some live object"), Read, EKind::Object, true, true, Target, 1, TargetId, true);
	Run(TEXT("Some null"), Read, EKind::Object, true, true, nullptr, 1, 0, true);
	Run(TEXT("None"), Read, EKind::Object, true, false, nullptr, 0, UnwrittenId, true);
	Run(TEXT("Empty"), Read, EKind::Object, false, false, nullptr, 0, UnwrittenId, true);
	Run(TEXT("Wrong kind, live"), Read, EKind::Class, true, true, Target, -1, UnwrittenId, false);
	Run(TEXT("Wrong kind, None"), Read, EKind::WeakObject, true, false, nullptr, -1, UnwrittenId, false);
	Run(TEXT("Wrong kind, empty"), Read, EKind::Class, false, false, nullptr, -1, UnwrittenId, false);
	Run(TEXT("Missing binding"), nullptr, EKind::Object, true, true, Target, -2, UnwrittenId, false);
	return true;
}

#endif

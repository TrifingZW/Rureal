#include "Misc/AutomationTest.h"

#if WITH_DEV_AUTOMATION_TESTS && WITH_EDITOR

#include "Interop/RsInterop.h"
#include "Runtime/RsObjectId.h"
#include "Types/RsClass.h"
#include "Types/RsDelegateTest.h"
#include "UObject/Class.h"
#include "UObject/Package.h"
#include "UObject/Script.h"
#include "UObject/StrongObjectPtr.h"
#include "UObject/UnrealType.h"

namespace Bind_UReflection
{
	int32 DescribeCallFrameV1(const void* Function, const ANSICHAR* const* Names, int32 Count, int32* Out);
	void* CreateOwnedCallFrameV1(const void* Function, int32 Size, int32 Alignment, uint64* OutId);
	void ReleaseOwnedCallFrameV1(uint64 Id);
	int32 OwnedCallFrameContainerMatchV1(uint64 Id, const void* Params, int32 Index, int32 Kind, int32 First, int32 Second);
}

namespace Bind_RsScript
{
	UFunction* FindDelegate(uint64 ObjectId, const ANSICHAR* PropertyName);
	bool AddDelegate(uint64 ObjectId, const ANSICHAR* PropertyName, uint64 TargetId, const ANSICHAR* FunctionName);
	bool BroadcastDelegate(uint64 ObjectId, const ANSICHAR* PropertyName, uint8* Params);
	bool ResizeParamArray(uint8* Params, void* Function, int32 ParamIndex, int32 Length);
	int32 GetParamArrayLength(uint8* Params, void* Function, int32 ParamIndex);
	int32 GetParamArrayString(uint8* Params, void* Function, int32 ParamIndex, int32 ElementIndex, ANSICHAR* Out, int32 Capacity);
	bool SetParamArrayString(uint8* Params, void* Function, int32 ParamIndex, int32 ElementIndex, const ANSICHAR* Value);
	int32 GetParamSetLength(uint8* Params, void* Function, int32 ParamIndex);
	uint64 GetParamSetElementBits(uint8* Params, void* Function, int32 ParamIndex, int32 EntryIndex, uint32 Kind);
	bool AddParamSetValue(uint8* Params, void* Function, int32 ParamIndex, const Rureal::Interop::FRsScriptValue* Value);
	bool ResizeReturnArray(uint8* ReturnAddress, UFunction* Function, int32 Length);
	int32 GetReturnArrayLength(uint8* ReturnAddress, UFunction* Function);
	int32 GetReturnArrayString(uint8* ReturnAddress, UFunction* Function, int32 EntryIndex, ANSICHAR* Out, int32 Capacity);
	bool SetReturnArrayString(uint8* ReturnAddress, UFunction* Function, int32 EntryIndex, const ANSICHAR* Value);
}

namespace
{
	constexpr ANSICHAR ContainerQuery[] = "ContainerQuery";
	constexpr ANSICHAR OptionalQuery[] = "OptionalQuery";
	constexpr ANSICHAR NestedQuery[] = "NestedQuery";
	constexpr ANSICHAR ReferenceQuery[] = "ReferenceQuery";

	TStrongObjectPtr<URsClass> CreateDelegateOwnerClass(UFunction* Signature, const ANSICHAR* PropertyName)
	{
		// Complex container signatures cannot be expressed with the dynamic delegate
		// macros; link one transient property to a reflected signature instead.
		UClass* const BaseClass = UObject::StaticClass();
		TStrongObjectPtr<URsClass> OwnerClass(NewObject<URsClass>(GetTransientPackage(), NAME_None, RF_Transient));
		OwnerClass->SetSuperStruct(BaseClass);
		OwnerClass->ClassFlags = CLASS_Transient;
		OwnerClass->ClassWithin = BaseClass->ClassWithin;
		FDelegateProperty* Property = new FDelegateProperty(OwnerClass.Get(), FName(UTF8_TO_TCHAR(PropertyName)));
		Property->SignatureFunction = Signature;
		OwnerClass->AddCppProperty(Property);
		OwnerClass->Bind();
		OwnerClass->StaticLink(true);
		OwnerClass->AssembleReferenceTokenStream();
		OwnerClass->GetDefaultObject();
		OwnerClass->UpdateCustomPropertyListForPostConstruction();
		return OwnerClass;
	}

	bool CheckRejectedDelegateSignature(FAutomationTestBase& Test, UFunction* Signature,
		const ANSICHAR* PropertyName, const FString& Label)
	{
		int32 Layout[3] = {};
		if (!Test.TestEqual(Label + TEXT(" has a reflected layout"),
				Bind_UReflection::DescribeCallFrameV1(Signature, nullptr, -1, Layout), 0))
		{
			return false;
		}

		TStrongObjectPtr<URsClass> OwnerClass = CreateDelegateOwnerClass(Signature, PropertyName);
		TStrongObjectPtr<UObject> Owner(
			NewObject<UObject>(GetTransientPackage(), OwnerClass.Get(), NAME_None, RF_Transient));
		const uint64 OwnerId = Rureal::Interop::MakeObjectId(Owner.Get());
		UFunction* const Resolved = Bind_RsScript::FindDelegate(OwnerId, PropertyName);
		if (!Test.TestTrue(Label + TEXT(" resolves through the generated delegate property"),
				Resolved == Signature))
		{
			return false;
		}

		uint64 Id = 0;
		void* Params = Bind_UReflection::CreateOwnedCallFrameV1(
			Resolved, Layout[0], Layout[1], &Id);
		const FString NullLabel = Label + TEXT(" is rejected before the owned delegate frame is allocated");
		Test.TestNull(*NullLabel, Params);
		if (Params != nullptr)
		{
			Bind_UReflection::ReleaseOwnedCallFrameV1(Id);
		}
		return Params == nullptr;
	}
}

IMPLEMENT_SIMPLE_AUTOMATION_TEST(FRsGeneratedDelegateContainerAdmissionTest,
	"Rureal.Interop.GeneratedDelegateContainerAdmission",
	EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

bool FRsGeneratedDelegateContainerAdmissionTest::RunTest(const FString& Parameters)
{
	(void)Parameters;
	if (!TestTrue(TEXT("Container delegate admission runs on the game thread"), IsInGameThread()))
	{
		return false;
	}

	URsDelegateTestListener* Listener = NewObject<URsDelegateTestListener>();
	const uint64 ListenerId = Rureal::Interop::MakeObjectId(Listener);
	UFunction* Signature = Bind_RsScript::FindDelegate(ListenerId, ContainerQuery);
	if (!TestNotNull(TEXT("Resolve the UHT-generated single-cast container delegate"), Signature))
	{
		return false;
	}

	int32 Shape[3] = {};
	if (!TestEqual(TEXT("Describe the generated container delegate frame"),
			Bind_UReflection::DescribeCallFrameV1(Signature, nullptr, -1, Shape), 0)
		|| !TestTrue(TEXT("The generated container delegate has a return slot"),
			Shape[2] >= 0 && Shape[2] < Shape[0])
		|| !TestTrue(TEXT("Bind the reflected Array/Set listener"),
			Bind_RsScript::AddDelegate(ListenerId, ContainerQuery, ListenerId, "QueryContainers")))
	{
		return false;
	}

	using Rureal::Interop::EScriptTypeKind;
	constexpr int32 Array = static_cast<int32>(EScriptTypeKind::Array);
	constexpr int32 Set = static_cast<int32>(EScriptTypeKind::Set);
	constexpr int32 String = static_cast<int32>(EScriptTypeKind::String);
	constexpr int32 Int32 = static_cast<int32>(EScriptTypeKind::Int32);
	constexpr int32 Optional = static_cast<int32>(EScriptTypeKind::Optional);
	constexpr int32 Object = static_cast<int32>(EScriptTypeKind::Object);

	Rureal::Interop::FRsScriptValue Seed;
	Seed.Kind = Int32;
	Seed.Bits = 41;
	const ANSICHAR* const CallerInput[] = {"alpha", "beta"};
	const ANSICHAR* const PureOutSentinel = "caller-out";
	const ANSICHAR* const ReturnSentinel = "caller-return";

	struct FFrameToken
	{
		uint64 Id = 0;
		~FFrameToken() { if (Id != 0) { Bind_UReflection::ReleaseOwnedCallFrameV1(Id); } }
	};

	int32 CallbackCount = 0;
	for (const int32 Length : {2, 0})
	{
		const FString Prefix = FString::Printf(TEXT("%d input elements: "), Length);
		FFrameToken Frame;
		uint8* Data = static_cast<uint8*>(Bind_UReflection::CreateOwnedCallFrameV1(
			Signature, Shape[0], Shape[1], &Frame.Id));
		if (!TestNotNull(Prefix + TEXT("owned frame"), Data))
		{
			return false;
		}

		// Supported Array In and Set InOut shapes are admitted even when empty.
		TestEqual(Prefix + TEXT("Array input shape"), Bind_UReflection::OwnedCallFrameContainerMatchV1(
			Frame.Id, Data, 0, Array, String, 0), 1);
		TestEqual(Prefix + TEXT("Set InOut shape"), Bind_UReflection::OwnedCallFrameContainerMatchV1(
			Frame.Id, Data, 1, Set, Int32, 0), 1);
		TestEqual(Prefix + TEXT("Array pure Out shape"), Bind_UReflection::OwnedCallFrameContainerMatchV1(
			Frame.Id, Data, 2, Array, String, 0), 1);
		TestEqual(Prefix + TEXT("Array return shape"), Bind_UReflection::OwnedCallFrameContainerMatchV1(
			Frame.Id, Data, -1, Array, String, 0), 1);

		// The same live-frame query must not widen admission for the shapes the
		// generator and host still reject.
		TestEqual(Prefix + TEXT("Optional is not an accepted array leaf"),
			Bind_UReflection::OwnedCallFrameContainerMatchV1(Frame.Id, Data, 0, Array, Optional, 0), 0);
		TestEqual(Prefix + TEXT("nested Array is not an accepted array leaf"),
			Bind_UReflection::OwnedCallFrameContainerMatchV1(Frame.Id, Data, 0, Array, Array, 0), 0);
		TestEqual(Prefix + TEXT("object reference is not an accepted set leaf"),
			Bind_UReflection::OwnedCallFrameContainerMatchV1(Frame.Id, Data, 1, Set, Object, 0), 0);
		TestEqual(Prefix + TEXT("Array does not match the Set slot"),
			Bind_UReflection::OwnedCallFrameContainerMatchV1(Frame.Id, Data, 1, Array, Int32, 0), 0);

		if (!TestTrue(Prefix + TEXT("resize Array input"),
				Bind_RsScript::ResizeParamArray(Data, Signature, 0, Length)))
		{
			return false;
		}
		for (int32 Index = 0; Index < Length; ++Index)
		{
			if (!TestTrue(Prefix + FString::Printf(TEXT("write Array input %d"), Index),
					Bind_RsScript::SetParamArrayString(Data, Signature, 0, Index, CallerInput[Index])))
			{
				return false;
			}
		}

		if (!TestTrue(Prefix + TEXT("seed Set InOut"),
				Bind_RsScript::AddParamSetValue(Data, Signature, 1, &Seed)))
		{
			return false;
		}
		TestEqual(Prefix + TEXT("Set InOut seeded length"),
			Bind_RsScript::GetParamSetLength(Data, Signature, 1), 1);
		TestEqual(Prefix + TEXT("Set InOut seeded element"),
			Bind_RsScript::GetParamSetElementBits(Data, Signature, 1, 0, Int32), Seed.Bits);

		// Seed the pure Out and return slots so replacement, not accidental keep,
		// is observable after the callback.
		if (!TestTrue(Prefix + TEXT("seed Array pure Out"),
				Bind_RsScript::ResizeParamArray(Data, Signature, 2, 1))
			|| !TestTrue(Prefix + TEXT("write Array pure Out sentinel"),
				Bind_RsScript::SetParamArrayString(Data, Signature, 2, 0, PureOutSentinel)))
		{
			return false;
		}

		uint8* Return = Data + Shape[2];
		if (!TestTrue(Prefix + TEXT("seed Array return"),
				Bind_RsScript::ResizeReturnArray(Return, Signature, 1))
			|| !TestTrue(Prefix + TEXT("write Array return sentinel"),
				Bind_RsScript::SetReturnArrayString(Return, Signature, 0, ReturnSentinel)))
		{
			return false;
		}

		if (!TestTrue(Prefix + TEXT("broadcast the generated delegate"),
				Bind_RsScript::BroadcastDelegate(ListenerId, ContainerQuery, Data)))
		{
			return false;
		}

		++CallbackCount;
		TestEqual(Prefix + TEXT("callback count"), Listener->Count, CallbackCount);
		TestEqual(Prefix + TEXT("callback saw the Array length"), Listener->LastValue, Length);
		TestEqual(Prefix + TEXT("Array input length"), Bind_RsScript::GetParamArrayLength(Data, Signature, 0), Length);

		const int32 SetLength = Bind_RsScript::GetParamSetLength(Data, Signature, 1);
		TestEqual(Prefix + TEXT("Set InOut retains the seed and the callback element"), SetLength, 2);
		TSet<uint64> Seen;
		for (int32 Index = 0; Index < SetLength; ++Index)
		{
			Seen.Add(Bind_RsScript::GetParamSetElementBits(Data, Signature, 1, Index, Int32));
		}
		TestTrue(Prefix + TEXT("Set InOut contains the caller seed"), Seen.Contains(Seed.Bits));
		TestTrue(Prefix + TEXT("Set InOut contains the callback value"), Seen.Contains(static_cast<uint64>(Length)));

		TestEqual(Prefix + TEXT("pure Out length"), Bind_RsScript::GetParamArrayLength(Data, Signature, 2), Length);
		TestEqual(Prefix + TEXT("return length"), Bind_RsScript::GetReturnArrayLength(Return, Signature), Length);
		for (int32 Index = 0; Index < Length; ++Index)
		{
			ANSICHAR OutBuffer[16] = {};
			ANSICHAR ReturnBuffer[16] = {};
			const FString Expected(UTF8_TO_TCHAR(CallerInput[Index]));
			if (TestEqual(Prefix + FString::Printf(TEXT("pure Out element %d bytes"), Index),
					Bind_RsScript::GetParamArrayString(Data, Signature, 2, Index, OutBuffer, UE_ARRAY_COUNT(OutBuffer)),
					Expected.Len())
				&& TestEqual(Prefix + FString::Printf(TEXT("return element %d bytes"), Index),
					Bind_RsScript::GetReturnArrayString(Return, Signature, Index, ReturnBuffer, UE_ARRAY_COUNT(ReturnBuffer)),
					Expected.Len()))
			{
				TestEqual(Prefix + FString::Printf(TEXT("pure Out element %d"), Index),
					FString(UTF8_TO_TCHAR(OutBuffer)), Expected);
				TestEqual(Prefix + FString::Printf(TEXT("return element %d"), Index),
					FString(UTF8_TO_TCHAR(ReturnBuffer)), Expected);
			}
		}
	}

	TStrongObjectPtr<UFunction> OptionalSignature(NewObject<UFunction>(GetTransientPackage()));
	auto* OptionalValue = new FOptionalProperty(OptionalSignature.Get(), TEXT("OptionalValue"));
	OptionalValue->SetValueProperty(new FIntProperty(OptionalValue, NAME_None));
	OptionalValue->SetPropertyFlags(CPF_Parm);
	OptionalSignature->AddCppProperty(OptionalValue);
	OptionalSignature->StaticLink(true);
	if (!CheckRejectedDelegateSignature(*this, OptionalSignature.Get(), OptionalQuery,
			TEXT("TOptional parameter")))
	{
		return false;
	}

	TStrongObjectPtr<UFunction> NestedSignature(NewObject<UFunction>(GetTransientPackage()));
	auto* NestedArray = new FArrayProperty(NestedSignature.Get(), TEXT("NestedArray"));
	auto* InnerArray = new FArrayProperty(NestedArray, NAME_None);
	InnerArray->AddCppProperty(new FIntProperty(InnerArray, NAME_None));
	NestedArray->AddCppProperty(InnerArray);
	NestedArray->SetPropertyFlags(CPF_Parm);
	NestedSignature->AddCppProperty(NestedArray);
	NestedSignature->StaticLink(true);
	if (!CheckRejectedDelegateSignature(*this, NestedSignature.Get(), NestedQuery,
			TEXT("nested Array parameter")))
	{
		return false;
	}

	TStrongObjectPtr<UFunction> ReferenceSignature(NewObject<UFunction>(GetTransientPackage()));
	auto* ReferenceArray = new FArrayProperty(ReferenceSignature.Get(), TEXT("ReferenceArray"));
	auto* ReferenceElement = new FObjectProperty(ReferenceArray, NAME_None);
	ReferenceElement->PropertyClass = UObject::StaticClass();
	ReferenceArray->AddCppProperty(ReferenceElement);
	ReferenceArray->SetPropertyFlags(CPF_Parm);
	ReferenceSignature->AddCppProperty(ReferenceArray);
	ReferenceSignature->StaticLink(true);
	if (!CheckRejectedDelegateSignature(*this, ReferenceSignature.Get(), ReferenceQuery,
			TEXT("reference Array parameter")))
	{
		return false;
	}

	return true;
}

#endif

#include "Types/RsDelegateTest.h"
#include "RsTestFixture.h"

#include "GameFramework/Actor.h"
#include "Kismet/KismetStringLibrary.h"
#include "Misc/AutomationTest.h"
#include "Runtime/RsObjectId.h"
#include "Types/RsFunction.h"
#include "UObject/Class.h"
#include "UObject/ScriptDelegates.h"
#include "UObject/StrongObjectPtr.h"
#include "UObject/UnrealType.h"

#if WITH_DEV_AUTOMATION_TESTS

namespace
{
	UFunction* GetDelegateSignatureFunction(const FProperty* Property)
	{
		if (const FMulticastDelegateProperty* Multicast = CastField<FMulticastDelegateProperty>(Property))
		{
			return Multicast->SignatureFunction;
		}
		if (const FDelegateProperty* Single = CastField<FDelegateProperty>(Property))
		{
			return Single->SignatureFunction;
		}
		return nullptr;
	}

	bool CanBindDelegateTarget(const FProperty* Property, UObject* Target, const ANSICHAR* FunctionName)
	{
		UFunction* const Signature = GetDelegateSignatureFunction(Property);
		if (Signature == nullptr || !IsValid(Target) || FunctionName == nullptr || FunctionName[0] == '\0')
		{
			return false;
		}
		UFunction* const TargetFunction = Target->FindFunction(FName(UTF8_TO_TCHAR(FunctionName)));
		return TargetFunction != nullptr
			&& !TargetFunction->HasAnyFunctionFlags(FUNC_Static | FUNC_Delegate | FUNC_MulticastDelegate)
			&& URsFunction::MatchesReflectedSignature(Signature, TargetFunction);
	}

	bool RemoveDelegateFromMulticast(FMulticastDelegateProperty* Multicast, uint8* Data, const FScriptDelegate& Delegate)
	{
		if (!Delegate.IsBound())
		{
			return false;
		}
		const FMulticastScriptDelegate* ConstValue = Multicast->GetMulticastDelegate(Data);
		if (ConstValue == nullptr || !ConstValue->Contains(Delegate))
		{
			return false;
		}
		const_cast<FMulticastScriptDelegate*>(ConstValue)->Remove(Delegate);
		return true;
	}

	bool RemoveDelegateFromSingle(FDelegateProperty* Single, uint8* Data, const FScriptDelegate& Delegate)
	{
		FScriptDelegate* Value = Single->GetPropertyValuePtr(Data);
		if (!Delegate.IsBound() || Value == nullptr || !(*Value == Delegate))
		{
			return false;
		}
		*Value = FScriptDelegate();
		return true;
	}
}

	IMPLEMENT_SIMPLE_AUTOMATION_TEST(FRsDelegateBindingSignatureTest, "Rureal.Interop.DelegateBindingSignature",
		EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

	bool FRsDelegateBindingSignatureTest::RunTest(const FString& Parameters)
	{
		UClass* const Library = AActor::StaticClass();
		UObject* const Target = Library->GetDefaultObject();
		UFunction* const SignatureFunction = Library->FindFunctionByName(TestFixtureFunctionName(ERsTestProbe::K2_GetActorLocation));
		if (!TestNotNull(TEXT("Delegate signature fixture"), SignatureFunction)
			|| !TestNotNull(TEXT("Binding target fixture"), Target))
		{
			return false;
		}

		TUniquePtr<FMulticastDelegateProperty> Signature(
			new FMulticastDelegateProperty(Library, TEXT("DelegateSignatureFixture")));
		Signature->SignatureFunction = SignatureFunction;

		TestTrue(TEXT("An identical signature can bind"),
			CanBindDelegateTarget(Signature.Get(), Target, "K2_GetActorLocation"));
		TestFalse(TEXT("A different return type cannot bind"),
			CanBindDelegateTarget(Signature.Get(), Target, "K2_GetActorRotation"));
		TestFalse(TEXT("An unknown target function cannot bind"),
			CanBindDelegateTarget(Signature.Get(), Target, "RurealMissingFixture"));
		TestFalse(TEXT("A null target cannot bind"),
			CanBindDelegateTarget(Signature.Get(), 0, "Concat_StrStr"));
		TestFalse(TEXT("A non-delegate property has no bindable signature"),
			CanBindDelegateTarget(nullptr, nullptr, "Concat_StrStr"));
		TestFalse(TEXT("A null function name cannot bind"),
			CanBindDelegateTarget(Signature.Get(), Target, nullptr));
		TestFalse(TEXT("An empty function name cannot bind"),
			CanBindDelegateTarget(Signature.Get(), Target, ""));

		// 参数方向与类型以 UE 反射声明为准，不能只看目标函数是否存在。
		const FDelegateProperty* const ReferenceProperty = FindFProperty<FDelegateProperty>(
			URsReferenceDelegateTestOwner::StaticClass(), TEXT("ReferenceQuery"));
		const FMulticastDelegateProperty* const ContainerProperty = FindFProperty<FMulticastDelegateProperty>(
			URsDelegateTestListener::StaticClass(), TEXT("ContainerNotify"));
		TStrongObjectPtr<URsDelegateTestListener> Listener(NewObject<URsDelegateTestListener>());
		if (!TestNotNull(TEXT("Reference signature fixture"), ReferenceProperty)
			|| !TestNotNull(TEXT("Reference signature function"), ReferenceProperty->SignatureFunction.Get())
			|| !TestNotNull(TEXT("Container signature fixture"), ContainerProperty)
			|| !TestNotNull(TEXT("Container signature function"), ContainerProperty->SignatureFunction.Get())
			|| !TestNotNull(TEXT("Listener binding target"), Listener.Get()))
		{
			return false;
		}
		TestTrue(TEXT("An identical reference signature can bind"),
			CanBindDelegateTarget(ReferenceProperty, Listener.Get(), "OnReferences"));
		TestFalse(TEXT("A const-ref direction mismatch cannot bind"),
			CanBindDelegateTarget(ReferenceProperty, Listener.Get(), "OnReferencesConstRef"));
		TestFalse(TEXT("An inout direction mismatch cannot bind"),
			CanBindDelegateTarget(ReferenceProperty, Listener.Get(), "OnReferencesInOut"));
		TestTrue(TEXT("An identical container signature can bind"),
			CanBindDelegateTarget(ContainerProperty, Listener.Get(), "OnLabels"));
		TestFalse(TEXT("A different parameter type cannot bind"),
			CanBindDelegateTarget(ContainerProperty, Listener.Get(), "OnTest"));

		// 静态函数即使反射参数完全一致也不能作为实例目标。
		UClass* const StringClass = UKismetStringLibrary::StaticClass();
		UObject* const StringTarget = StringClass->GetDefaultObject();
		UFunction* const Concat = StringClass->FindFunctionByName(
			GET_FUNCTION_NAME_CHECKED(UKismetStringLibrary, Concat_StrStr));
		if (!TestNotNull(TEXT("Static target fixture"), Concat)
			|| !TestNotNull(TEXT("Static target object"), StringTarget))
		{
			return false;
		}
		TUniquePtr<FMulticastDelegateProperty> StaticSignature(
			new FMulticastDelegateProperty(StringClass, TEXT("StaticSignatureFixture")));
		StaticSignature->SignatureFunction = Concat;
		TestFalse(TEXT("A static target function cannot bind"),
			CanBindDelegateTarget(StaticSignature.Get(), StringTarget, "Concat_StrStr"));
		return true;
	}

	IMPLEMENT_SIMPLE_AUTOMATION_TEST(FRsDelegateRemovalTest, "Rureal.Interop.DelegateRemoval",
		EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

	bool FRsDelegateRemovalTest::RunTest(const FString& Parameters)
	{
		UClass* const Library = UKismetStringLibrary::StaticClass();
		UObject* const Target = Library->GetDefaultObject();
		UFunction* const Concat = Library->FindFunctionByName(
			GET_FUNCTION_NAME_CHECKED(UKismetStringLibrary, Concat_StrStr));
		UFunction* const Equal = Library->FindFunctionByName(
			GET_FUNCTION_NAME_CHECKED(UKismetStringLibrary, EqualEqual_StrStr));
		if (!TestNotNull(TEXT("Removal fixtures resolve"), Concat)
			|| !TestNotNull(TEXT("Comparison function resolves"), Equal))
		{
			return false;
		}

		FScriptDelegate Bound;
		Bound.BindUFunction(Target, Concat->GetFName());
		FScriptDelegate Other;
		Other.BindUFunction(Target, Equal->GetFName());
		// 未解析的对象/函数对不能与空单播槽比较相等。
		FScriptDelegate Unresolved;

		TUniquePtr<FDelegateProperty> Single(
			new FDelegateProperty(UObject::StaticClass(), TEXT("SingleDelegateFixture")));
		Single->SetPropertyFlags(CPF_ZeroConstructor | CPF_NoDestructor);
		uint8* Data = static_cast<uint8*>(Single->AllocateAndInitializeValue());
		FScriptDelegate* Value = Single->GetPropertyValuePtr(Data);
		TestFalse(TEXT("An unresolved pair does not match the empty singlecast slot"),
			RemoveDelegateFromSingle(Single.Get(), Data, Unresolved));
		*Value = Bound;
		TestFalse(TEXT("Removing another function does not clear a singlecast delegate"),
			RemoveDelegateFromSingle(Single.Get(), Data, Other));
		TestFalse(TEXT("An unresolved pair does not clear a bound singlecast delegate"),
			RemoveDelegateFromSingle(Single.Get(), Data, Unresolved));
		TestTrue(TEXT("The original singlecast binding remains"),
			Value->IsBound() && Value->GetFunctionName() == Concat->GetFName());
		TestTrue(TEXT("Removing the exact binding succeeds"),
			RemoveDelegateFromSingle(Single.Get(), Data, Bound));
		TestFalse(TEXT("The singlecast delegate is cleared"), Value->IsBound());
		TestFalse(TEXT("An unresolved pair does not match the cleared singlecast slot"),
			RemoveDelegateFromSingle(Single.Get(), Data, Unresolved));
		Single->DestroyAndFreeValue(Data);

		TUniquePtr<FMulticastInlineDelegateProperty> Multi(
			new FMulticastInlineDelegateProperty(UObject::StaticClass(), TEXT("MultiDelegateFixture")));
		Multi->SetPropertyFlags(CPF_ZeroConstructor | CPF_NoDestructor);
		Data = static_cast<uint8*>(Multi->AllocateAndInitializeValue());
		FMulticastScriptDelegate* MulticastValue =
			const_cast<FMulticastScriptDelegate*>(Multi->GetMulticastDelegate(Data));
		if (!TestNotNull(TEXT("Multicast storage resolves"), MulticastValue))
		{
			Multi->DestroyAndFreeValue(Data);
			return false;
		}
		MulticastValue->AddUnique(Bound);
		TestTrue(TEXT("The multicast binding exists"), MulticastValue->Contains(Bound));
		TestFalse(TEXT("An unresolved pair is not a multicast member"),
			RemoveDelegateFromMulticast(Multi.Get(), Data, Unresolved));
		TestFalse(TEXT("Removing an absent binding reports failure"),
			RemoveDelegateFromMulticast(Multi.Get(), Data, Other));
		TestTrue(TEXT("The existing multicast binding survives"), MulticastValue->Contains(Bound));
		TestTrue(TEXT("Removing the bound delegate succeeds"),
			RemoveDelegateFromMulticast(Multi.Get(), Data, Bound));
		TestFalse(TEXT("The multicast list no longer contains it"), MulticastValue->Contains(Bound));
		Multi->DestroyAndFreeValue(Data);
		return true;
	}
#endif

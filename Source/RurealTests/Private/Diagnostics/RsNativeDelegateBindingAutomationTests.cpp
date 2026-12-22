#include "RsNativeDelegateProbe.h"

#if WITH_DEV_AUTOMATION_TESTS

#include "Interop/RsValueCodec.h"
#include "Misc/AutomationTest.h"
#include "RsKeyedBinding.h"
#include "Runtime/RsObjectId.h"
#include "UObject/StrongObjectPtr.h"
#include "UObject/UObjectGlobals.h"

namespace
{
	struct FNativeDelegateApi
	{
		using FOp = bool (RUREAL_KEYED_CC *)(
			uint64, const ANSICHAR*, uint32, uint64, const ANSICHAR*, uint8*, void**,
			Rureal::Interop::ValueCodec::FRsValueError*);

		FOp Op = Resolve();

		static FOp Resolve()
		{
			return reinterpret_cast<FOp>(FRsBindsRegistry::GetBoundFunction(
				"Bind_RsScript",
				"Bind_RsScript_ValueCodecReflectionDelegateOp_v1_bool_u64_utf8_u32_u64_utf8_bytes_ptrout_valueerrorout_c64",
				GetRurealFunctionSize(static_cast<FOp>(nullptr))));
		}

		bool Valid() const { return Op != nullptr; }

		bool Invoke(uint32 InOp, uint64 OwnerId, const ANSICHAR* PropertyName, uint64 TargetId,
			const ANSICHAR* FunctionName, uint8* Params = nullptr) const
		{
			if (Op == nullptr)
			{
				return false;
			}
			Rureal::Interop::ValueCodec::FRsValueError Error{};
			return Op(OwnerId, PropertyName, InOp, TargetId, FunctionName, Params, nullptr, &Error);
		}

		bool Add(uint64 OwnerId, const ANSICHAR* PropertyName, uint64 TargetId,
			const ANSICHAR* FunctionName) const
		{
			return Invoke(1, OwnerId, PropertyName, TargetId, FunctionName);
		}

		bool Remove(uint64 OwnerId, const ANSICHAR* PropertyName, uint64 TargetId,
			const ANSICHAR* FunctionName) const
		{
			return Invoke(2, OwnerId, PropertyName, TargetId, FunctionName);
		}

		bool Contains(uint64 OwnerId, const ANSICHAR* PropertyName, uint64 TargetId,
			const ANSICHAR* FunctionName) const
		{
			return Invoke(3, OwnerId, PropertyName, TargetId, FunctionName);
		}

		bool Broadcast(uint64 OwnerId, const ANSICHAR* PropertyName, uint8* Params) const
		{
			return Invoke(4, OwnerId, PropertyName, 0, nullptr, Params);
		}
	};

	struct FNativeSignalCase
	{
		const TCHAR* Name;
		const ANSICHAR* Property;
		bool bSingle;
		void (*InvokeNative)(URsNativeDelegateProbe&);
	};

	const FNativeSignalCase NativeSignals[] =
	{
		{ TEXT("Singlecast"), "SingleSignal", true, [](URsNativeDelegateProbe& Owner) { Owner.SingleSignal.ExecuteIfBound(); } },
		{ TEXT("InlineMulticast"), "InlineSignal", false, [](URsNativeDelegateProbe& Owner) { Owner.InlineSignal.Broadcast(); } },
		{ TEXT("SparseMulticast"), "SparseSignal", false, [](URsNativeDelegateProbe& Owner) { Owner.SparseSignal.Broadcast(); } }
	};

	bool CheckBindingChanges(FAutomationTestBase& Test, const FNativeDelegateApi& Api, const FNativeSignalCase& Signal)
	{
		TStrongObjectPtr<URsNativeDelegateProbe> Owner(NewObject<URsNativeDelegateProbe>());
		TStrongObjectPtr<URsNativeDelegateProbe> First(NewObject<URsNativeDelegateProbe>());
		TStrongObjectPtr<URsNativeDelegateProbe> Second(NewObject<URsNativeDelegateProbe>());
		const uint64 OwnerId = Rureal::Interop::MakeObjectId(Owner.Get());
		const uint64 FirstId = Rureal::Interop::MakeObjectId(First.Get());
		const uint64 SecondId = Rureal::Interop::MakeObjectId(Second.Get());
		const ANSICHAR* Property = Signal.Property;

		if (!Test.TestTrue(TEXT("Bind the first pair"), Api.Add(OwnerId, Property, FirstId, "OnPrimary"))
			|| !Test.TestTrue(TEXT("Adding the same pair is idempotent"), Api.Add(OwnerId, Property, FirstId, "OnPrimary")))
		{
			return false;
		}
		Test.TestFalse(TEXT("Removing the same method on another object misses"), Api.Remove(OwnerId, Property, SecondId, "OnPrimary"));
		Test.TestFalse(TEXT("Removing another method on the same object misses"), Api.Remove(OwnerId, Property, FirstId, "OnAlternate"));
		Test.TestFalse(TEXT("A zero id with a named method is not a clear request"), Api.Remove(OwnerId, Property, 0, "OnPrimary"));
		Test.TestFalse(TEXT("A live id with an empty method is not a clear request"), Api.Remove(OwnerId, Property, FirstId, ""));
		Test.TestFalse(TEXT("A null name is not the generated empty string"), Api.Remove(OwnerId, Property, 0, nullptr));
		if (!Signal.bSingle)
		{
			Test.TestFalse(TEXT("The singlecast sentinel cannot clear a multicast list"), Api.Remove(OwnerId, Property, 0, ""));
		}
		if (!Test.TestFalse(TEXT("An unknown method cannot replace the binding"), Api.Add(OwnerId, Property, FirstId, "MissingMethod"))
			|| !Test.TestFalse(TEXT("An incompatible return type cannot replace the binding"), Api.Add(OwnerId, Property, FirstId, "QueryCount")))
		{
			return false;
		}
		Test.TestTrue(TEXT("The original pair remains"), Api.Contains(OwnerId, Property, FirstId, "OnPrimary"));
		Test.TestTrue(TEXT("Dispatch through the registered function"), Api.Broadcast(OwnerId, Property, nullptr));
		Test.TestEqual(TEXT("Two adds produced one callback"), First->Calls->Primary, 1);
		Signal.InvokeNative(*Owner.Get());
		Test.TestEqual(TEXT("The native property also calls the handler exactly once"), First->Calls->Primary, 2);

		if (!Test.TestTrue(TEXT("Bind another object"), Api.Add(OwnerId, Property, SecondId, "OnPrimary")))
		{
			return false;
		}
		if (Signal.bSingle)
		{
			Test.TestFalse(TEXT("Singlecast replacement displaced the original pair"), Api.Contains(OwnerId, Property, FirstId, "OnPrimary"));
		}
		else
		{
			Test.TestTrue(TEXT("Bind a distinct method on the first object"), Api.Add(OwnerId, Property, FirstId, "OnAlternate"));
			Test.TestTrue(TEXT("One removal consumes the duplicate add"), Api.Remove(OwnerId, Property, FirstId, "OnPrimary"));
		}
		Test.TestFalse(TEXT("Removing the absent pair fails"), Api.Remove(OwnerId, Property, FirstId, "OnPrimary"));
		Test.TestTrue(TEXT("Dispatch after removing or replacing the first pair"), Api.Broadcast(OwnerId, Property, nullptr));
		Test.TestEqual(TEXT("The removed method was not called again"), First->Calls->Primary, 2);
		Test.TestEqual(TEXT("A sibling method survives exact removal"), First->Calls->Alternate, Signal.bSingle ? 0 : 1);
		Test.TestEqual(TEXT("The other object saw one call"), Second->Calls->Primary, 1);

		Test.TestTrue(TEXT("Remove the second object's pair"), Api.Remove(OwnerId, Property, SecondId, "OnPrimary"));
		Test.TestFalse(TEXT("A second removal of that pair fails"), Api.Remove(OwnerId, Property, SecondId, "OnPrimary"));
		if (!Signal.bSingle)
		{
			Test.TestTrue(TEXT("The remaining method still dispatches"), Api.Broadcast(OwnerId, Property, nullptr));
			Test.TestEqual(TEXT("Only the remaining method ran"), First->Calls->Alternate, 2);
			Test.TestTrue(TEXT("Remove the last method"), Api.Remove(OwnerId, Property, FirstId, "OnAlternate"));
		}
		else
		{
			if (!Test.TestTrue(TEXT("Rebind the singlecast before clearing it"), Api.Add(OwnerId, Property, SecondId, "OnPrimary")))
			{
				return false;
			}
			Test.TestTrue(TEXT("Generated unbind arguments clear a bound singlecast"), Api.Remove(OwnerId, Property, 0, ""));
			Test.TestFalse(TEXT("The cleared singlecast no longer contains the pair"), Api.Contains(OwnerId, Property, SecondId, "OnPrimary"));
		}
		Test.TestFalse(TEXT("An empty slot does not contain a null target"), Api.Contains(OwnerId, Property, 0, "OnPrimary"));
		Test.TestFalse(TEXT("An empty slot cannot be removed with a null target"), Api.Remove(OwnerId, Property, 0, "OnPrimary"));
		Test.TestFalse(TEXT("An empty property does not dispatch"), Api.Broadcast(OwnerId, Property, nullptr));
		Signal.InvokeNative(*Owner.Get());
		Test.TestEqual(TEXT("Empty native dispatch did not call the first method"), First->Calls->Primary, 2);
		Test.TestEqual(TEXT("Empty native dispatch did not call the alternate method"), First->Calls->Alternate, Signal.bSingle ? 0 : 2);
		Test.TestEqual(TEXT("Empty native dispatch did not call the second object"), Second->Calls->Primary, 1);
		Test.TestEqual(TEXT("Only a singlecast accepts the clear sentinel on an empty property"), Api.Remove(OwnerId, Property, 0, ""), Signal.bSingle);
		return true;
	}

	bool CheckTargetLifetime(FAutomationTestBase& Test, const FNativeDelegateApi& Api, const FNativeSignalCase& Signal)
	{
		TStrongObjectPtr<URsNativeDelegateProbe> Owner(NewObject<URsNativeDelegateProbe>());
		TStrongObjectPtr<URsNativeDelegateProbe> OtherOwner(NewObject<URsNativeDelegateProbe>());
		TStrongObjectPtr<URsNativeDelegateProbe> Live(NewObject<URsNativeDelegateProbe>());
		TStrongObjectPtr<URsNativeDelegateProbe> Expiring(NewObject<URsNativeDelegateProbe>());
		const uint64 OwnerId = Rureal::Interop::MakeObjectId(Owner.Get());
		const uint64 OtherId = Rureal::Interop::MakeObjectId(OtherOwner.Get());
		const uint64 LiveId = Rureal::Interop::MakeObjectId(Live.Get());
		const uint64 ExpiringId = Rureal::Interop::MakeObjectId(Expiring.Get());
		const TWeakObjectPtr<URsNativeDelegateProbe> Weak(Expiring.Get());
		const TSharedRef<FRsNativeDelegateCalls> Witness = Expiring->Calls;
		const ANSICHAR* Property = Signal.Property;

		// One property will have no live listeners. The other keeps a survivor; for
		// multicast the expiring pair must already be in its list when invalidated.
		if (!Test.TestTrue(TEXT("Bind the expiring listener"), Api.Add(OwnerId, Property, ExpiringId, "OnPrimary"))
			|| (!Signal.bSingle && !Test.TestTrue(TEXT("Bind it on the mixed list"), Api.Add(OtherId, Property, ExpiringId, "OnPrimary")))
			|| !Test.TestTrue(TEXT("Bind the survivor"), Api.Add(OtherId, Property, LiveId, "OnPrimary"))
			|| !Test.TestTrue(TEXT("Dispatch to the listener while live"), Api.Broadcast(OwnerId, Property, nullptr))
			|| !Test.TestTrue(TEXT("Dispatch the other property while live"), Api.Broadcast(OtherId, Property, nullptr)))
		{
			return false;
		}
		const int32 ExpectedCalls = Signal.bSingle ? 1 : 2;
		Test.TestEqual(TEXT("The expiring listener was actually invoked"), Witness->Primary, ExpectedCalls);
		Test.TestEqual(TEXT("The survivor was actually invoked"), Live->Calls->Primary, 1);

		Expiring->MarkAsGarbage();
		Expiring.Reset();
		Test.TestFalse(TEXT("The target is invalid before collection"), Weak.IsValid());
		Test.TestFalse(TEXT("A garbage target is not a member"), Api.Contains(OwnerId, Property, ExpiringId, "OnPrimary"));
		Test.TestFalse(TEXT("A garbage target cannot be removed as a live pair"), Api.Remove(OwnerId, Property, ExpiringId, "OnPrimary"));
		Test.TestFalse(TEXT("A garbage target cannot be added"), Api.Add(OtherId, Property, ExpiringId, "OnPrimary"));
		Test.TestFalse(TEXT("A property with only an invalidated target does not dispatch"), Api.Broadcast(OwnerId, Property, nullptr));
		Test.TestTrue(TEXT("The other property still dispatches"), Api.Broadcast(OtherId, Property, nullptr));
		Test.TestEqual(TEXT("Neither dispatch called the invalid target"), Witness->Primary, ExpectedCalls);
		Test.TestEqual(TEXT("Mixed dispatch called the survivor once"), Live->Calls->Primary, 2);

		CollectGarbage(GARBAGE_COLLECTION_KEEPFLAGS);
		Test.TestFalse(TEXT("A collected id cannot bind"), Api.Add(OwnerId, Property, ExpiringId, "OnPrimary"));
		Test.TestFalse(TEXT("A collected id is not a member"), Api.Contains(OwnerId, Property, ExpiringId, "OnPrimary"));
		Test.TestFalse(TEXT("Collected listeners cannot dispatch"), Api.Broadcast(OwnerId, Property, nullptr));
		Test.TestTrue(TEXT("Rebind the formerly expired property"), Api.Add(OwnerId, Property, LiveId, "OnPrimary"));
		Test.TestFalse(TEXT("A stale removal cannot clear the replacement"), Api.Remove(OwnerId, Property, ExpiringId, "OnPrimary"));
		Test.TestTrue(TEXT("The replacement is still bound"), Api.Contains(OwnerId, Property, LiveId, "OnPrimary"));
		Test.TestTrue(TEXT("The replacement dispatches"), Api.Broadcast(OwnerId, Property, nullptr));
		Test.TestEqual(TEXT("Rebinding delivered exactly one new callback"), Live->Calls->Primary, 3);
		Test.TestEqual(TEXT("No callback reached the collected target"), Witness->Primary, ExpectedCalls);
		return true;
	}
}

IMPLEMENT_COMPLEX_AUTOMATION_TEST(FRsNativeDelegateBindingsTest, "Rureal.Interop.NativeDelegateBindings",
	EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

void FRsNativeDelegateBindingsTest::GetTests(TArray<FString>& OutBeautifiedNames, TArray<FString>& OutTestCommands) const
{
	for (const FNativeSignalCase& Signal : NativeSignals)
	{
		OutBeautifiedNames.Add(Signal.Name);
		OutTestCommands.Add(Signal.Name);
	}
}

bool FRsNativeDelegateBindingsTest::RunTest(const FString& Parameters)
{
	const FNativeDelegateApi Api;
	if (!TestTrue(TEXT("Resolve keyed delegate Add operation"), Api.Valid())
		|| !TestTrue(TEXT("Resolve keyed delegate Remove operation"), Api.Valid())
		|| !TestTrue(TEXT("Resolve keyed delegate Contains operation"), Api.Valid())
		|| !TestTrue(TEXT("Resolve keyed delegate Broadcast operation"), Api.Valid()))
	{
		return false;
	}
	for (const FNativeSignalCase& Signal : NativeSignals)
	{
		if (Parameters == Signal.Name)
		{
			return CheckBindingChanges(*this, Api, Signal) && CheckTargetLifetime(*this, Api, Signal);
		}
	}
	AddError(FString::Printf(TEXT("Unknown native delegate case: %s"), *Parameters));
	return false;
}

#endif // WITH_DEV_AUTOMATION_TESTS

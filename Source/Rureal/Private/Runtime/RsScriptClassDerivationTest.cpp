#include "Runtime/RsRuntimeHost.h"

#include "Engine/BlueprintGeneratedClass.h"
#include "Engine/EngineTypes.h"
#include "Engine/World.h"
#include "GameFramework/Actor.h"
#include "Internal/RsRuntimeInternal.h"
#include "Misc/AutomationTest.h"
#include "Misc/Guid.h"
#include "Misc/ScopeExit.h"
#include "Rureal.h"
#include "Runtime/RsObjectId.h"
#include "Types/RsClass.h"
#include "Types/RsFunction.h"
#include "UObject/Package.h"
#include "UObject/UObjectGlobals.h"

#if WITH_DEV_AUTOMATION_TESTS

IMPLEMENT_SIMPLE_AUTOMATION_TEST(
	FRsScriptClassDerivationRejectionTest,
	"Rureal.Runtime.ScriptClassDerivationRejections",
	EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

IMPLEMENT_SIMPLE_AUTOMATION_TEST(
	FRsScriptClassParentDispatchTest,
	"Rureal.Runtime.ScriptClassParentDispatch",
	EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

// M4-03 derived-class rejection. A script instance owns only the Rust state of the
// class that created it, and the host never casts a derived instance to its parent
// type, so a script class may not derive from another script class - neither directly
// nor through an intermediate Blueprint class. These cases pin the rejection route and
// prove that a rejected registration leaves no class object, name or binding residue.
namespace
{
	constexpr const ANSICHAR* DerivationActorBase = "/Script/Engine.Actor";

	/** Owns the UTF-8 strings and tables borrowed by one class descriptor. */
	struct FRsDerivationClassFixture
	{
		TArray<TUniquePtr<FTCHARToUTF8>> Storage;
		Rureal::Interop::FRsScriptFunctionDescriptor Functions[1] = {};
		Rureal::Interop::FRsScriptClassDescriptor Descriptor = {};
		FString ClassName;

		const ANSICHAR* Intern(const FString& Value)
		{
			Storage.Add(MakeUnique<FTCHARToUTF8>(*Value));
			return Storage.Last()->Get();
		}

		void Reset(const FString& InClassName, const ANSICHAR* BasePath)
		{
			Storage.Reset();
			Functions[0] = {};
			Descriptor = {};
			ClassName = InClassName;
			Descriptor.AbiVersion = Rureal::Interop::ScriptAbiVersion;
			Descriptor.Size = sizeof(Descriptor);
			Descriptor.ClassName = Intern(InClassName);
			Descriptor.BaseClassPath = BasePath;
		}

		void AddFunction(const ANSICHAR* Name, Rureal::Interop::FScriptInvokeFn Invoke)
		{
			Functions[0].Name = Name;
			Functions[0].Flags = 0;
			Functions[0].Invoke = Invoke;
			Descriptor.Functions = Functions;
			Descriptor.FunctionCount = 1;
		}
	};

	int32 RsParentDispatchCalls = 0;
	FName RsParentDispatchObservedClass = NAME_None;

	int32 RsParentDispatchInvoke(uint64 ObjectId, const Rureal::Interop::FRsScriptCallContext*)
	{
		++RsParentDispatchCalls;
		if (UObject* Object = FRurealModule::Get().GetRuntimeHost().ResolveObjectId(ObjectId))
		{
			RsParentDispatchObservedClass = Object->GetClass()->GetFName();
		}
		return 0;
	}
}

bool FRsScriptClassDerivationRejectionTest::RunTest(const FString& Parameters)
{
	(void)Parameters;
	FRurealRuntimeHost& Host = FRurealModule::Get().GetRuntimeHost();
	const FString Suffix = FGuid::NewGuid().ToString(EGuidFormats::Digits);

	// A script base published by this test keeps the cases independent of the project's
	// Rust fixtures and their registration order.
	FRsDerivationClassFixture BaseFixture;
	const FString BaseName = FString::Printf(TEXT("ARsDerivationBase%s"), *Suffix);
	BaseFixture.Reset(BaseName, DerivationActorBase);
	if (!TestTrue(TEXT("The script base class registers"), Host.RegisterScriptClass(&BaseFixture.Descriptor)))
	{
		return false;
	}
	URsClass* const ScriptBase = Host.FindScriptClass(FName(*BaseName));
	if (!TestNotNull(TEXT("The script base is published"), ScriptBase))
	{
		return false;
	}

	const FString ChildName = FString::Printf(TEXT("ARsDerivationChild%s"), *Suffix);

	// 1) Deriving directly from the published script class is rejected before any UE
	//    class object exists, so no half-built class or CDO can leak.
	{
		FRsDerivationClassFixture ChildFixture;
		FTCHARToUTF8 ScriptBasePath(*ScriptBase->GetPathName());
		ChildFixture.Reset(ChildName, ScriptBasePath.Get());

		AddExpectedError(TEXT("the base is a script class"), EAutomationExpectedErrorFlags::Contains, 1);
		TestFalse(TEXT("A script class cannot derive from another script class"),
			Host.RegisterScriptClass(&ChildFixture.Descriptor));
		TestNull(TEXT("The rejected direct child is not registered"),
			Host.FindScriptClass(FName(*ChildName)));
		TestNull(TEXT("The rejected direct child owns no UE class object"),
			FindObject<URsClass>(Rureal::Internal::GetScriptPackage(),
				*FString::Printf(TEXT("%s_C"), *ChildName)));
		TestTrue(TEXT("The script base still resolves to the same registration"),
			Host.FindScriptClass(FName(*BaseName)) == ScriptBase);
		TestTrue(TEXT("The script base keeps its engine super class"),
			ScriptBase->GetSuperClass() == AActor::StaticClass());
	}

	// 2) An intermediate Blueprint class does not restore the parent's Rust part, so a
	//    script class behind any non-script base is rejected the same way.
	{
		const FString IntermediaryName = FString::Printf(TEXT("URsDerivationIntermediary%s"), *Suffix);
		UBlueprintGeneratedClass* const Intermediary = NewObject<UBlueprintGeneratedClass>(
			GetTransientPackage(), FName(*IntermediaryName), RF_Public | RF_Transient);
		if (!TestNotNull(TEXT("The intermediate Blueprint class is created"), Intermediary))
		{
			return false;
		}
		Intermediary->SetSuperStruct(ScriptBase);
		TestTrue(TEXT("The intermediate class is not itself a script class"),
			Cast<URsClass>(Intermediary) == nullptr);
		TestTrue(TEXT("The intermediate class inherits the script base"),
			Intermediary->GetSuperClass() == ScriptBase);

		FRsDerivationClassFixture ChildFixture;
		FTCHARToUTF8 IntermediaryPath(*Intermediary->GetPathName());
		// The descriptor carries a borrowed path, so prove the fixture is reachable by
		// the same resolver the host uses before asserting the rejection.
		if (!TestTrue(TEXT("The intermediate class path resolves for the descriptor"),
			Rureal::Internal::ResolveClassPath(IntermediaryPath.Get()) == Intermediary))
		{
			return false;
		}
		ChildFixture.Reset(ChildName, IntermediaryPath.Get());

		AddExpectedError(TEXT("found through base"), EAutomationExpectedErrorFlags::Contains, 1);
		TestFalse(TEXT("A script class cannot derive through a Blueprint class of a script class"),
			Host.RegisterScriptClass(&ChildFixture.Descriptor));
		TestNull(TEXT("The rejected transitive child is not registered"),
			Host.FindScriptClass(FName(*ChildName)));
		TestNull(TEXT("The rejected transitive child owns no UE class object"),
			FindObject<URsClass>(Rureal::Internal::GetScriptPackage(),
				*FString::Printf(TEXT("%s_C"), *ChildName)));
	}

	// 3) The rejected name stays usable: an engine base compiles without residue from
	//    the earlier attempts, including the class default object.
	{
		FRsDerivationClassFixture RetryFixture;
		RetryFixture.Reset(ChildName, DerivationActorBase);

		TestTrue(TEXT("The rejected name is reusable with an engine base"),
			Host.RegisterScriptClass(&RetryFixture.Descriptor));
		URsClass* const Retried = Host.FindScriptClass(FName(*ChildName));
		if (!TestNotNull(TEXT("The retried class is published"), Retried))
		{
			return false;
		}
		TestTrue(TEXT("The retried class derives from the requested engine base"),
			Retried->GetSuperClass() == AActor::StaticClass());
		TestNotNull(TEXT("The retried class completed its class default object"),
			Retried->GetDefaultObject());
		// Confirms the script-package lookup used by the rejection cases above.
		TestTrue(TEXT("The published class object is reachable in the script package"),
			FindObject<URsClass>(Rureal::Internal::GetScriptPackage(),
				*FString::Printf(TEXT("%s_C"), *ChildName)) == Retried);
	}

	return true;
}

bool FRsScriptClassParentDispatchTest::RunTest(const FString& Parameters)
{
	(void)Parameters;
	FRurealRuntimeHost& Host = FRurealModule::Get().GetRuntimeHost();
	const FString Suffix = FGuid::NewGuid().ToString(EGuidFormats::Digits);

	FRsDerivationClassFixture ParentFixture;
	const FString ParentName = FString::Printf(TEXT("ARsParentState%s"), *Suffix);
	ParentFixture.Reset(ParentName, DerivationActorBase);
	ParentFixture.AddFunction("ProbeState", &RsParentDispatchInvoke);
	if (!TestTrue(TEXT("The parent class with a method registers"),
		Host.RegisterScriptClass(&ParentFixture.Descriptor)))
	{
		return false;
	}

	URsClass* const Parent = Host.FindScriptClass(FName(*ParentName));
	URsFunction* const Probe = Parent != nullptr
		? Cast<URsFunction>(Parent->FindFunctionByName(TEXT("ProbeState")))
		: nullptr;
	if (!TestNotNull(TEXT("The parent class is published"), Parent)
		|| !TestNotNull(TEXT("The parent method is published"), Probe))
	{
		return false;
	}
	TestTrue(TEXT("The parent method owns its own Rust binding"),
		Probe->RustBinding != nullptr && Probe->RustBinding->Invoke == &RsParentDispatchInvoke);

	// A derived script class is rejected; the parent's declaration state must not move.
	{
		FRsDerivationClassFixture ChildFixture;
		const FString ChildName = FString::Printf(TEXT("ARsParentStateChild%s"), *Suffix);
		FTCHARToUTF8 ParentPath(*Parent->GetPathName());
		ChildFixture.Reset(ChildName, ParentPath.Get());

		AddExpectedError(TEXT("deriving from script class"), EAutomationExpectedErrorFlags::Contains, 1);
		TestFalse(TEXT("The derived script class is rejected"),
			Host.RegisterScriptClass(&ChildFixture.Descriptor));
		TestNull(TEXT("The derived script class is not registered"),
			Host.FindScriptClass(FName(*ChildName)));
	}
	TestTrue(TEXT("The parent keeps the same UFunction object"),
		Parent->FindFunctionByName(TEXT("ProbeState")) == Probe);
	TestTrue(TEXT("The parent keeps the same Rust binding after the rejection"),
		Probe->RustBinding != nullptr && Probe->RustBinding->Invoke == &RsParentDispatchInvoke);

	// Dispatch on a parent instance must locate the parent's own Rust state and report
	// the declaring class, never a coerced derived type.
	UWorld* const World = UWorld::CreateWorld(EWorldType::Game, false);
	ON_SCOPE_EXIT
	{
		if (World != nullptr)
		{
			World->DestroyWorld(false);
		}
	};
	if (!TestNotNull(TEXT("The dispatch world is created"), World))
	{
		return false;
	}

	FActorSpawnParameters SpawnParameters;
	SpawnParameters.SpawnCollisionHandlingOverride = ESpawnActorCollisionHandlingMethod::AlwaysSpawn;
	AActor* const Instance = World->SpawnActor<AActor>(Parent, FTransform::Identity, SpawnParameters);
	if (!TestNotNull(TEXT("The parent instance spawns"), Instance))
	{
		return false;
	}
	TestTrue(TEXT("The instance class is the declared script class"), Instance->GetClass() == Parent);

	RsParentDispatchCalls = 0;
	RsParentDispatchObservedClass = NAME_None;
	Probe->RustBinding->Invoke(Rureal::Interop::MakeObjectId(Instance), nullptr);
	TestEqual(TEXT("The parent method dispatched exactly once"), RsParentDispatchCalls, 1);
	TestTrue(TEXT("The parent method observed its declaring class"),
		RsParentDispatchObservedClass == Parent->GetFName());

	return true;
}

#endif // WITH_DEV_AUTOMATION_TESTS

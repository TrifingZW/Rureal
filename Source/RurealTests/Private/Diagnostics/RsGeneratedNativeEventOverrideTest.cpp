#include "Misc/AutomationTest.h"
#include "RsTestFixture.h"

#if WITH_DEV_AUTOMATION_TESTS

#include "Containers/StringConv.h"
#include "Editor.h"
#include "Engine/World.h"
#include "GameFramework/Character.h"
#include "Interop/RsInterop.h"
#include "Misc/Guid.h"
#include "Misc/ScopeExit.h"
#include "Rureal.h"
#include "Runtime/RsRuntimeHost.h"
#include "Types/RsClass.h"
#include "Types/RsFunction.h"
#include "UObject/UnrealType.h"

IMPLEMENT_SIMPLE_AUTOMATION_TEST(
	FRsGeneratedNativeEventOverrideTest,
	"Rureal.Interop.GeneratedNativeEventOverride",
	EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

namespace
{
	const TCHAR* const NativeEventClassName = TestFixtureNativeEventName();
	const TCHAR* const NativeEventFunctionName = TEXT("OnJumped");
	const TCHAR* const NativeEventModuleName = TestFixtureModuleName();
}

/**
 * M4-03: a real Rust class registered by the staged test fixture module overrides
 * ACharacter::OnJumped, a public C++ BlueprintNativeEvent. The class and function come
 * from the macro-generated production descriptor, not from a descriptor built here.
 */
bool FRsGeneratedNativeEventOverrideTest::RunTest(const FString& Parameters)
{
	(void)Parameters;
	if (!TestTrue(TEXT("Native-event dispatch runs on the game thread"), IsInGameThread()))
	{
		return false;
	}

	FRurealRuntimeHost& Host = FRurealModule::Get().GetRuntimeHost();
	URsClass* const ScriptClass = Host.FindScriptClass(FName(NativeEventClassName));
	if (!TestNotNull(TEXT("The production Rust native-event class is registered"), ScriptClass))
	{
		return false;
	}

	const FRsCompiledScriptClass* const Compiled = Host.CompiledClasses.FindRef(ScriptClass);
	TestTrue(TEXT("The class was published by the staged test fixture descriptor"),
		Compiled != nullptr && Compiled->ModuleName == NativeEventModuleName
		&& Compiled->CreateInstance != nullptr && Compiled->DestroyInstance != nullptr);

	TestTrue(TEXT("The Rust class derives from the native event base"),
		ScriptClass->GetSuperClass() == ACharacter::StaticClass());

	UFunction* const ParentEvent = ACharacter::StaticClass()->FindFunctionByName(
		FName(NativeEventFunctionName));
	URsFunction* const Override = Cast<URsFunction>(
		ScriptClass->FindFunctionByName(FName(NativeEventFunctionName)));
	if (!TestNotNull(TEXT("ACharacter exposes the native event"), ParentEvent)
		|| !TestTrue(TEXT("The parent is a BlueprintNativeEvent"),
			ParentEvent->HasAnyFunctionFlags(FUNC_BlueprintEvent))
		|| !TestNotNull(TEXT("The Rust class publishes the event override"), Override))
	{
		return false;
	}

	TestTrue(TEXT("The override retains the parent event as its super function"),
		Override->GetSuperFunction() == ParentEvent);
	TestTrue(TEXT("The override is a native BlueprintEvent trampoline"),
		Override->HasAllFunctionFlags(FUNC_Native | FUNC_BlueprintEvent));
	TestTrue(TEXT("The override carries the generated Rust binding"),
		Override->RustBinding != nullptr && Override->RustBinding->Invoke != nullptr);

	FIntProperty* const JumpCount = FindFProperty<FIntProperty>(ScriptClass, TEXT("JumpCount"));
	if (!TestNotNull(TEXT("The fixture exposes the Rust write-back property"), JumpCount))
	{
		return false;
	}

	UWorld* const World = GEditor != nullptr ? GEditor->GetEditorWorldContext().World() : nullptr;
	if (!TestNotNull(TEXT("The editor world is available"), World))
	{
		return false;
	}

	// Editor-world actors only take their script path when script execution is allowed.
	TGuardValue<bool> AllowScriptExecution(GAllowActorScriptExecutionInEditor, true);

	FActorSpawnParameters SpawnParameters;
	SpawnParameters.ObjectFlags |= RF_Transient;
	SpawnParameters.SpawnCollisionHandlingOverride = ESpawnActorCollisionHandlingMethod::AlwaysSpawn;
	ACharacter* const Receiver = Cast<ACharacter>(
		World->SpawnActor<ACharacter>(ScriptClass, FTransform::Identity, SpawnParameters));
	if (!TestNotNull(TEXT("The Rust native-event character spawns"), Receiver))
	{
		return false;
	}
	ON_SCOPE_EXIT
	{
		World->DestroyActor(Receiver);
	};

	if (!TestEqual(TEXT("The Rust write-back starts at zero"),
		JumpCount->GetPropertyValue_InContainer(Receiver), 0))
	{
		return false;
	}

	const int32 CallsBefore = Host.GetFunctionInvokeCount(
		FName(NativeEventClassName), FName(NativeEventFunctionName));
	Receiver->OnJumped();
	const int32 CallsAfter = Host.GetFunctionInvokeCount(
		FName(NativeEventClassName), FName(NativeEventFunctionName));

	TestEqual(TEXT("The BlueprintNativeEvent dispatched the Rust override exactly once"),
		CallsAfter - CallsBefore, 1);
	TestEqual(TEXT("The Rust override wrote its state back to the host"),
		JumpCount->GetPropertyValue_InContainer(Receiver), 1);

	// The new native-event class must remain an invalid Rust base. The host rejects
	// script-over-script inheritance before publishing anything.
	const FString ChildName = FString::Printf(TEXT("URsNativeEventChild%s"),
		*FGuid::NewGuid().ToString(EGuidFormats::Digits));
	FTCHARToUTF8 ChildNameUtf8(*ChildName);
	const FString BasePath = ScriptClass->GetPathName();
	FTCHARToUTF8 BasePathUtf8(*BasePath);

	Rureal::Interop::FRsScriptClassDescriptor Child = {};
	Child.AbiVersion = Rureal::Interop::ScriptAbiVersion;
	Child.Size = sizeof(Child);
	Child.ClassName = ChildNameUtf8.Get();
	Child.BaseClassPath = BasePathUtf8.Get();

	AddExpectedError(TEXT("deriving from script class"), EAutomationExpectedErrorFlags::Contains, 1);
	TestFalse(TEXT("Explicit Rust-over-Rust inheritance is still rejected"),
		Host.RegisterScriptClass(&Child));
	TestNull(TEXT("The rejected Rust-derived class is not registered"),
		Host.FindScriptClass(FName(*ChildName)));

	return true;
}

#endif // WITH_DEV_AUTOMATION_TESTS

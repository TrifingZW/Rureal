#include "Misc/AutomationTest.h"

#if WITH_DEV_AUTOMATION_TESTS && WITH_EDITOR

#include "Containers/StringConv.h"
#include "Engine/World.h"
#include "GameFramework/Character.h"
#include "Misc/Guid.h"
#include "Misc/ScopeExit.h"
#include "Runtime/RsObjectId.h"
#include "Runtime/RsRuntimeHost.h"
#include "Rureal.h"
#include "Types/RsClass.h"
#include "Types/RsFunction.h"
#include "UObject/Script.h"
#include "UObject/UObjectGlobals.h"
#include "UObject/UnrealType.h"

IMPLEMENT_SIMPLE_AUTOMATION_TEST(FRsScriptInheritanceGeneratedParentTest,
	"Rureal.Runtime.ScriptInheritanceGeneratedParent",
	EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

namespace Rureal::ScriptInheritanceFixture
{
	// 有意让子声明只持有一个本地标记，JumpCount 必须由已投放 DLL 的父跳板写回。
	static TSet<uint64> Children;
	static void Create(uint64 Id) { Children.Add(Id); }
	static void Destroy(uint64 Id) { Children.Remove(Id); }
}

bool FRsScriptInheritanceGeneratedParentTest::RunTest(const FString& Parameters)
{
	using namespace Rureal::Interop;
	FRurealRuntimeHost& Host = FRurealModule::Get().GetRuntimeHost();
	const FName BaseName(TEXT("ATestRustNativeEventProbe"));
	const FName EventName(TEXT("OnJumped"));
	URsClass* Parent = Host.FindScriptClass(BaseName);
	if (!TestTrue(TEXT("The staged Rust BlueprintNativeEvent fixture is available"),
		IsValid(Parent) && Parent->GetSuperClass() == ACharacter::StaticClass()))
	{
		return false;
	}
	URsFunction* Method = Cast<URsFunction>(Parent->FindFunctionByName(EventName, EIncludeSuperFlag::ExcludeSuper));
	const FIntProperty* Count = FindFProperty<FIntProperty>(Parent, TEXT("JumpCount"));
	if (!TestNotNull(TEXT("The generated Rust counter is present"), Count)
		|| !TestTrue(TEXT("The actual Rust jump override is bound"), Method != nullptr && Method->RustBinding != nullptr
			&& Method->RustBinding->Invoke != nullptr && Method->GetSuperFunction() == ACharacter::StaticClass()->FindFunctionByName(EventName)))
	{
		return false;
	}
	const FString Name = TEXT("ARsInheritedJump") + FGuid::NewGuid().ToString(EGuidFormats::Digits);
	FTCHARToUTF8 NameUtf8(*Name);
	FTCHARToUTF8 Path(*Parent->GetPathName());
	FRsScriptClassDescriptor Descriptor{};
	Descriptor.AbiVersion = ScriptAbiVersion;
	Descriptor.Size = sizeof(Descriptor);
	Descriptor.ClassName = NameUtf8.Get();
	Descriptor.BaseClassPath = Path.Get();
	Descriptor.FeatureFlags = ScriptClassFeatures::DeclaredInstanceState;
	Descriptor.CreateInstance = &Rureal::ScriptInheritanceFixture::Create;
	Descriptor.DestroyInstance = &Rureal::ScriptInheritanceFixture::Destroy;
	if (!TestTrue(TEXT("Register the child against a rebuilt declaring-state capable DLL"),
		Host.RegisterScriptClass(&Descriptor)))
	{
		return false;
	}
	URsClass* Child = Host.FindScriptClass(FName(*Name));
	if (!TestTrue(TEXT("Inheritance did not copy or replace the parent's UFunction"), Child != nullptr
		&& Child->GetSuperClass() == Parent && Child->FindFunctionByName(EventName) == Method))
	{
		return false;
	}
	UWorld* World = UWorld::CreateWorld(EWorldType::Game, false);
	if (!TestNotNull(TEXT("Dispatch world"), World))
	{
		return false;
	}
	ON_SCOPE_EXIT { World->DestroyWorld(false); };
	TGuardValue<bool> AllowScripts(GAllowActorScriptExecutionInEditor, true);
	FActorSpawnParameters Spawn;
	Spawn.ObjectFlags |= RF_Transient;
	Spawn.SpawnCollisionHandlingOverride = ESpawnActorCollisionHandlingMethod::AlwaysSpawn;
	ACharacter* Instance = World->SpawnActor<ACharacter>(Child, FTransform::Identity, Spawn);
	if (!TestNotNull(TEXT("The Rust-derived character spawned"), Instance))
	{
		return false;
	}
	const uint64 Id = MakeObjectId(Instance);
	TestTrue(TEXT("Both the child and inherited declarations are available"),
		Rureal::ScriptInheritanceFixture::Children.Contains(Id) && Host.CanDispatchScriptFunction(Method, Instance));
	const int32 Before = Count->GetPropertyValue_InContainer(Instance);
	const int32 Calls = Host.GetFunctionInvokeCount(BaseName, EventName);
	Instance->OnJumped();
	Instance->OnJumped();
	TestEqual(TEXT("The real Rust parent ran twice"), Host.GetFunctionInvokeCount(BaseName, EventName) - Calls, 2);
	TestEqual(TEXT("Parent storage synchronized on the child UObject"), Count->GetPropertyValue_InContainer(Instance), Before + 2);
	TestTrue(TEXT("The child declaration survived both parent calls"), Rureal::ScriptInheritanceFixture::Children.Contains(Id));
	World->DestroyActor(Instance);
	CollectGarbage(GARBAGE_COLLECTION_KEEPFLAGS);
	// DestroyActor may leave the transient actor pending until a later purge; drive the
	// same deletion entry so the child declaration is deterministically retired.
	Host.OnScriptInstanceDeleted(Id);
	TestFalse(TEXT("GC retired the child marker"), Rureal::ScriptInheritanceFixture::Children.Contains(Id));
	TestNull(TEXT("GC retired the receiver before releasing the Rust parent"), Host.FindScriptObject(Id));
	return true;
}

#endif // WITH_DEV_AUTOMATION_TESTS && WITH_EDITOR

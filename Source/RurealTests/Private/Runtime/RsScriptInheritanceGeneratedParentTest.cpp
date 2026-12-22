#include "Misc/AutomationTest.h"
#include "RsTestFixture.h"

#if WITH_DEV_AUTOMATION_TESTS && WITH_EDITOR

#include "Containers/StringConv.h"
#include "Engine/World.h"
#include "GameFramework/Character.h"
#include "Internal/RsRuntimeInternal.h"
#include "Misc/Guid.h"
#include "Misc/ScopeExit.h"
#include "Runtime/RsObjectId.h"
#include "Runtime/RsRuntimeHost.h"
#include "Rureal.h"
#include "Types/RsClass.h"
#include "Types/RsFunction.h"
#include "UObject/Object.h"
#include "UObject/Package.h"
#include "UObject/Script.h"
#include "UObject/StrongObjectPtr.h"
#include "UObject/UObjectGlobals.h"
#include "UObject/UnrealType.h"

IMPLEMENT_SIMPLE_AUTOMATION_TEST(FRsScriptInheritanceGeneratedParentTest,
	"Rureal.Runtime.ScriptInheritanceGeneratedParent",
	EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

namespace Rureal::ScriptInheritanceFixture
{
	// 有意让子声明只持有一个本地标记，JumpCount 必须由已投放 DLL 的父跳板写回。
	static TSet<uint64> Children;
	/** 子层 Create/Destroy 的可观察计数，用于验证全链发布、逆序清理和幂等销毁。 */
	static int32 CreateCalls = 0;
	static int32 DestroyCalls = 0;
	static bool bFailCreate = false;
	static bool bDeleteDuringCreate = false;
	static bool bMarkGarbageDuringCreate = false;
	static bool bPublishedEarly = false;

	static void Create(uint64 Id)
	{
		++CreateCalls;
		Children.Add(Id);
		FRurealRuntimeHost& Host = FRurealModule::Get().GetRuntimeHost();
		// 全链就绪前不得发布实例或对象映射。
		bPublishedEarly |= Host.FindScriptObject(Id) != nullptr;
		if (bDeleteDuringCreate)
		{
			// 构造回调内的嵌套删除；外层必须仍然回滚，不能把该失效清掉后发布。
			Host.NotifyScriptInstanceDeletedForTesting(Id);
			Host.NotifyScriptInstanceDeletedForTesting(Id);
		}
		if (bMarkGarbageDuringCreate)
		{
			if (UObject* Object = Host.ResolveObjectId(Id))
			{
				Object->MarkAsGarbage();
			}
		}
		if (bFailCreate)
		{
			Rureal::Internal::HostErrorCallback("inheritance", "deliberate generated-parent child failure",
				static_cast<int32>(Rureal::Interop::EResult::Panic));
		}
	}
	static void Destroy(uint64 Id)
	{
		// 只统计本用例实际创建过的层；跨运行遗留对象不污染计数。
		if (Children.Remove(Id) != 0)
		{
			++DestroyCalls;
		}
	}

	// 标志复查用例使用独立的原生父层，避免把垃圾对象经由 Actor 生成路径传播。
	static void CreateNativeParent(uint64) {}
	static void DestroyNativeParent(uint64) {}
}

bool FRsScriptInheritanceGeneratedParentTest::RunTest(const FString& Parameters)
{
	using namespace Rureal::Interop;
	FRurealRuntimeHost& Host = FRurealModule::Get().GetRuntimeHost();
	// 静态计数器跨测试实例保留；本用例自包含，每次开始时重置。
	Rureal::ScriptInheritanceFixture::Children.Reset();
	Rureal::ScriptInheritanceFixture::CreateCalls = 0;
	Rureal::ScriptInheritanceFixture::DestroyCalls = 0;
	Rureal::ScriptInheritanceFixture::bFailCreate = false;
	Rureal::ScriptInheritanceFixture::bDeleteDuringCreate = false;
	Rureal::ScriptInheritanceFixture::bMarkGarbageDuringCreate = false;
	Rureal::ScriptInheritanceFixture::bPublishedEarly = false;
	const FName BaseName(TestFixtureNativeEventName());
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
	int32 IdIndex = 0;
	int32 IdSerial = 0;
	TestTrue(TEXT("The tracked id keeps a non-zero slot serial"),
		DecodeObjectId(Id, IdIndex, IdSerial) && IdSerial != 0 && IdIndex == static_cast<int32>(Instance->GetUniqueID()));
	const FRsCompiledScriptClass* PublishedLeaf = Host.ScriptInstances.FindRef(Id);
	TestTrue(TEXT("The complete chain was published under that id"),
		PublishedLeaf != nullptr && PublishedLeaf == Host.ResolveScriptDeclarationChain(Child)
		&& Host.ScriptObjects.FindRef(Id).Get() == Instance && !Host.ChangingScriptInstances.Contains(Id));
	TestFalse(TEXT("Nothing was published before every layer finished"),
		Rureal::ScriptInheritanceFixture::bPublishedEarly);
	TestEqual(TEXT("Only the child layer ran once at this point"), Rureal::ScriptInheritanceFixture::CreateCalls, 1);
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
	// 映射撤销后重复通知必须是空操作，不能再次触达任何声明层。
	TestEqual(TEXT("The child layer was retired exactly once"), Rureal::ScriptInheritanceFixture::DestroyCalls, 1);
	Host.OnScriptInstanceDeleted(Id);
	TestTrue(TEXT("Repeated deletion is idempotent"), Host.ScriptInstances.FindRef(Id) == nullptr
		&& Host.FindScriptObject(Id) == nullptr && !Host.ChangingScriptInstances.Contains(Id)
		&& Rureal::ScriptInheritanceFixture::DestroyCalls == 1);

	// 复用已登记父类，按场景注册新的子声明；每个类名只使用一次。
	struct FChildRegistration
	{
		FString Name;
		FTCHARToUTF8 NameUtf8;
		FTCHARToUTF8 BasePathUtf8;
		FRsScriptClassDescriptor ChildDescriptor{};
		URsClass* Class = nullptr;

		FChildRegistration(FRurealRuntimeHost& InHost, URsClass* InParent, const TCHAR* Prefix)
			: Name(FString(Prefix) + FGuid::NewGuid().ToString(EGuidFormats::Digits))
			, NameUtf8(*Name)
			, BasePathUtf8(*InParent->GetPathName())
		{
			ChildDescriptor.AbiVersion = Rureal::Interop::ScriptAbiVersion;
			ChildDescriptor.Size = sizeof(ChildDescriptor);
			ChildDescriptor.ClassName = NameUtf8.Get();
			ChildDescriptor.BaseClassPath = BasePathUtf8.Get();
			ChildDescriptor.FeatureFlags = Rureal::Interop::ScriptClassFeatures::DeclaredInstanceState;
			ChildDescriptor.CreateInstance = &Rureal::ScriptInheritanceFixture::Create;
			ChildDescriptor.DestroyInstance = &Rureal::ScriptInheritanceFixture::Destroy;
			Class = InHost.RegisterScriptClass(&ChildDescriptor) ? InHost.FindScriptClass(FName(*Name)) : nullptr;
		}
	};

	const auto CheckUnwound = [&](uint64 FailedId)
	{
		TestNull(TEXT("Rolled-back chain is not published"), Host.FindScriptObject(FailedId));
		TestFalse(TEXT("Rolled-back chain leaves no declaration"), Host.ScriptInstances.Contains(FailedId));
		TestFalse(TEXT("Rolled-back chain leaves no object mapping"), Host.ScriptObjects.Contains(FailedId));
		TestFalse(TEXT("Rolled-back chain leaves no construction marker"), Host.ChangingScriptInstances.Contains(FailedId));
		TestFalse(TEXT("Rolled-back chain retired the child marker"), Rureal::ScriptInheritanceFixture::Children.Contains(FailedId));
	};

	// 反例：子层构造报告失败时，从失败层开始反向撤销，不发布半成品链。
	{
		TGuardValue<bool> Fail(Rureal::ScriptInheritanceFixture::bFailCreate, true);
		AddExpectedError(TEXT("deliberate generated-parent child failure"), EAutomationExpectedErrorFlags::Contains, 1);
		AddExpectedError(TEXT("constructor error reported by module"), EAutomationExpectedErrorFlags::Contains, 1);
		const int32 CreatesBefore = Rureal::ScriptInheritanceFixture::CreateCalls;
		const int32 DestroysBefore = Rureal::ScriptInheritanceFixture::DestroyCalls;
		Rureal::ScriptInheritanceFixture::bPublishedEarly = false;
		FChildRegistration FailingChild(Host, Parent, TEXT("ARsFailingJump"));
		if (!TestNotNull(TEXT("Failing child registered"), FailingChild.Class))
		{
			return false;
		}
		ACharacter* Failed = World->SpawnActor<ACharacter>(FailingChild.Class, FTransform::Identity, Spawn);
		if (!TestNotNull(TEXT("The failing child actor spawned"), Failed))
		{
			return false;
		}
		const uint64 FailedId = MakeObjectId(Failed);
		TestEqual(TEXT("A failed construction started one layer"), Rureal::ScriptInheritanceFixture::CreateCalls - CreatesBefore, 1);
		TestEqual(TEXT("A failed construction retired that layer once"), Rureal::ScriptInheritanceFixture::DestroyCalls - DestroysBefore, 1);
		TestFalse(TEXT("Nothing was published before the rollback"), Rureal::ScriptInheritanceFixture::bPublishedEarly);
		CheckUnwound(FailedId);
		Host.OnScriptInstanceDeleted(FailedId);
		TestEqual(TEXT("Repeated deletion after failure is a no-op"), Rureal::ScriptInheritanceFixture::DestroyCalls - DestroysBefore, 1);
		World->DestroyActor(Failed);
	}

	// 反例：构造回调内发生同 ID 嵌套删除；外层必须仍然回滚，不能发布。
	{
		TGuardValue<bool> Delete(Rureal::ScriptInheritanceFixture::bDeleteDuringCreate, true);
		AddExpectedError(TEXT("receiver or declaration invalidated"), EAutomationExpectedErrorFlags::Contains, 1);
		const int32 DestroysBefore = Rureal::ScriptInheritanceFixture::DestroyCalls;
		Rureal::ScriptInheritanceFixture::bPublishedEarly = false;
		FChildRegistration CanceledChild(Host, Parent, TEXT("ARsCanceledJump"));
		if (!TestNotNull(TEXT("Canceled child registered"), CanceledChild.Class))
		{
			return false;
		}
		ACharacter* Canceled = World->SpawnActor<ACharacter>(CanceledChild.Class, FTransform::Identity, Spawn);
		if (!TestNotNull(TEXT("The canceled child actor spawned"), Canceled))
		{
			return false;
		}
		const uint64 CanceledId = MakeObjectId(Canceled);
		TestEqual(TEXT("The nested deletion retired the child once"), Rureal::ScriptInheritanceFixture::DestroyCalls - DestroysBefore, 1);
		TestFalse(TEXT("Nested deletion was not cleared before publication"), Rureal::ScriptInheritanceFixture::bPublishedEarly);
		CheckUnwound(CanceledId);
		World->DestroyActor(Canceled);
	}

	// 反例：构造返回时对象已被标记为垃圾；复查对象标志后回滚，不发布。
	{
		TGuardValue<bool> Garbage(Rureal::ScriptInheritanceFixture::bMarkGarbageDuringCreate, true);
		AddExpectedError(TEXT("receiver or declaration invalidated"), EAutomationExpectedErrorFlags::Contains, 1);
		const FString NativeParentName = TEXT("URsFlagParent") + FGuid::NewGuid().ToString(EGuidFormats::Digits);
		FTCHARToUTF8 NativeParentNameUtf8(*NativeParentName);
		FTCHARToUTF8 NativeObjectPath(*UObject::StaticClass()->GetPathName());
		FRsScriptClassDescriptor NativeParentDescriptor{};
		NativeParentDescriptor.AbiVersion = ScriptAbiVersion;
		NativeParentDescriptor.Size = sizeof(NativeParentDescriptor);
		NativeParentDescriptor.ClassName = NativeParentNameUtf8.Get();
		NativeParentDescriptor.BaseClassPath = NativeObjectPath.Get();
		NativeParentDescriptor.FeatureFlags = ScriptClassFeatures::DeclaredInstanceState;
		NativeParentDescriptor.CreateInstance = &Rureal::ScriptInheritanceFixture::CreateNativeParent;
		NativeParentDescriptor.DestroyInstance = &Rureal::ScriptInheritanceFixture::DestroyNativeParent;
		if (!TestTrue(TEXT("Native flag parent registered"), Host.RegisterScriptClass(&NativeParentDescriptor)))
		{
			return false;
		}
		URsClass* NativeParent = Host.FindScriptClass(FName(*NativeParentName));
		if (!TestNotNull(TEXT("Native flag parent published"), NativeParent))
		{
			return false;
		}
		const int32 DestroysBefore = Rureal::ScriptInheritanceFixture::DestroyCalls;
		FChildRegistration GarbageChild(Host, NativeParent, TEXT("URsFlagChild"));
		if (!TestNotNull(TEXT("Flag-checking child registered"), GarbageChild.Class))
		{
			return false;
		}
		TStrongObjectPtr<UObject> Garbaged(NewObject<UObject>(GetTransientPackage(), GarbageChild.Class));
		const uint64 GarbagedId = MakeObjectId(Garbaged.Get());
		TestEqual(TEXT("The invalidated layer was retired once"), Rureal::ScriptInheritanceFixture::DestroyCalls - DestroysBefore, 1);
		CheckUnwound(GarbagedId);
	}
	return true;
}

#endif // WITH_DEV_AUTOMATION_TESTS && WITH_EDITOR

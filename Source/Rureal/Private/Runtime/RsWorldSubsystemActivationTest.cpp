#include "Misc/AutomationTest.h"

#if WITH_DEV_AUTOMATION_TESTS

#include "Engine/Engine.h"
#include "Engine/World.h"
#include "Interop/RsInterop.h"
#include "Misc/Guid.h"
#include "Misc/ScopeExit.h"
#include "Rureal.h"
#include "Runtime/RsObjectId.h"
#include "Runtime/RsRuntimeHost.h"
#include "Subsystems/RurealSubsystems.h"
#include "Subsystems/SubsystemCollection.h"

// M4-06: 子系统激活是脚本类的公开生命周期扩展，不是只检查基类是否存在。
// 这里覆盖两条激活路径：
// - 已有 World 后注册脚本类，由 PublishScriptClass 走外部子系统激活；
// - 注册后再创建 World，由子系统集合的正常初始化发现派生类。
// Engine 子系统单独覆盖重复激活/释放，且事件必须经由真实原生覆盖分发。
namespace
{
	using Rureal::Interop::EScriptFunctionFlags;
	using Rureal::Interop::FRsScriptCallContext;
	using Rureal::Interop::FRsScriptClassDescriptor;
	using Rureal::Interop::FRsScriptFunctionDescriptor;

	struct FSubsystemDispatchProbe
	{
		int32 InitializeCalls = 0;
		int32 DeinitializeCalls = 0;
		TSet<uint64> InitializedIds;
		TSet<uint64> DeinitializedIds;

		void OnInitialize(uint64 ObjectId)
		{
			++InitializeCalls;
			InitializedIds.Add(ObjectId);
		}

		void OnDeinitialize(uint64 ObjectId)
		{
			++DeinitializeCalls;
			DeinitializedIds.Add(ObjectId);
		}
	};

	// 静态探针：脚本类在进程内保持注册，后续测试创建 World 时可能再次激活它。
	// 回调必须始终指向仍存活的存储，不能依赖当前测试的栈帧。
	FSubsystemDispatchProbe GWorldSubsystemProbe;
	FSubsystemDispatchProbe GEngineSubsystemProbe;

	int32 InvokeWorldInitialize(uint64 ObjectId, const FRsScriptCallContext* Context)
	{
		(void)Context;
		GWorldSubsystemProbe.OnInitialize(ObjectId);
		return 0;
	}

	int32 InvokeWorldDeinitialize(uint64 ObjectId, const FRsScriptCallContext* Context)
	{
		(void)Context;
		GWorldSubsystemProbe.OnDeinitialize(ObjectId);
		return 0;
	}

	int32 InvokeEngineInitialize(uint64 ObjectId, const FRsScriptCallContext* Context)
	{
		(void)Context;
		GEngineSubsystemProbe.OnInitialize(ObjectId);
		return 0;
	}

	int32 InvokeEngineDeinitialize(uint64 ObjectId, const FRsScriptCallContext* Context)
	{
		(void)Context;
		GEngineSubsystemProbe.OnDeinitialize(ObjectId);
		return 0;
	}

	struct FSubsystemClassFixture
	{
		FSubsystemClassFixture(const FString& ClassName, const FString& BasePath, bool bWorldSubsystem)
			: ClassNameUtf8(*ClassName)
			, BasePathUtf8(*BasePath)
		{
			const uint32 EventFlag = static_cast<uint32>(EScriptFunctionFlags::Event);

			Functions[0].Name = "ReceiveInitialize";
			Functions[0].Flags = EventFlag;
			Functions[0].Invoke = bWorldSubsystem ? &InvokeWorldInitialize : &InvokeEngineInitialize;

			Functions[1].Name = "ReceiveDeinitialize";
			Functions[1].Flags = EventFlag;
			Functions[1].Invoke = bWorldSubsystem ? &InvokeWorldDeinitialize : &InvokeEngineDeinitialize;

			Descriptor.AbiVersion = Rureal::Interop::ScriptAbiVersion;
			Descriptor.Size = sizeof(Descriptor);
			Descriptor.ClassName = ClassNameUtf8.Get();
			Descriptor.BaseClassPath = BasePathUtf8.Get();
			Descriptor.Functions = Functions;
			Descriptor.FunctionCount = static_cast<int32>(UE_ARRAY_COUNT(Functions));
		}

		FRsScriptFunctionDescriptor Functions[2] = {};
		FRsScriptClassDescriptor Descriptor = {};
		FTCHARToUTF8 ClassNameUtf8;
		FTCHARToUTF8 BasePathUtf8;
	};
}

IMPLEMENT_SIMPLE_AUTOMATION_TEST(
	FRsWorldSubsystemActivationTest,
	"Rureal.Runtime.SubsystemLifecycleActivation",
	EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

bool FRsWorldSubsystemActivationTest::RunTest(const FString& Parameters)
{
	(void)Parameters;
	if (!TestTrue(TEXT("Subsystem activation runs on the game thread"), IsInGameThread())
		|| !TestNotNull(TEXT("The engine is available for subsystem collections"), GEngine))
	{
		return false;
	}

	FRurealRuntimeHost& Host = FRurealModule::Get().GetRuntimeHost();
	FSubsystemDispatchProbe& WorldProbe = GWorldSubsystemProbe;
	FSubsystemDispatchProbe& EngineProbe = GEngineSubsystemProbe;
	WorldProbe = {};
	EngineProbe = {};

	UWorld* FirstWorld = UWorld::CreateWorld(EWorldType::Game, false);
	UWorld* SecondWorld = nullptr;
	URsClass* WorldScriptClass = nullptr;
	URsClass* EngineScriptClass = nullptr;
	ON_SCOPE_EXIT
	{
		// 先移除实例再销毁 World，避免生命周期回调落在已销毁的集合上。
		if (WorldScriptClass != nullptr)
		{
			FSubsystemCollectionBase::DeactivateExternalSubsystem(WorldScriptClass);
		}
		if (EngineScriptClass != nullptr)
		{
			FSubsystemCollectionBase::DeactivateExternalSubsystem(EngineScriptClass);
		}
		if (SecondWorld != nullptr)
		{
			SecondWorld->DestroyWorld(false);
			SecondWorld = nullptr;
		}
		if (FirstWorld != nullptr)
		{
			FirstWorld->DestroyWorld(false);
			FirstWorld = nullptr;
		}
	};

	if (!TestNotNull(TEXT("The first world exists before script registration"), FirstWorld))
	{
		return false;
	}

	const FString WorldClassName = FString::Printf(TEXT("URurealWorldSubsystemProbe%s"),
		*FGuid::NewGuid().ToString(EGuidFormats::Digits));
	FSubsystemClassFixture WorldFixture(WorldClassName,
		URurealWorldSubsystem::StaticClass()->GetPathName(), /*bWorldSubsystem=*/true);
	if (!TestTrue(TEXT("A world subsystem script class registers"), Host.RegisterScriptClass(&WorldFixture.Descriptor)))
	{
		return false;
	}

	WorldScriptClass = Host.FindScriptClass(FName(*WorldClassName));
	if (!TestNotNull(TEXT("The world subsystem script class is published"), WorldScriptClass)
		|| !TestTrue(TEXT("The world subsystem script class derives from the Rureal world subsystem base"),
			WorldScriptClass->IsChildOf(URurealWorldSubsystem::StaticClass()))
		|| !TestFalse(TEXT("The published world subsystem script class is concrete"),
			WorldScriptClass->HasAnyClassFlags(CLASS_Abstract)))
	{
		return false;
	}

	// An existing world must receive the instance through external activation.
	USubsystem* const FirstInstance = FirstWorld->GetSubsystemBase(
		TSubclassOf<UWorldSubsystem>(WorldScriptClass));
	if (!TestNotNull(TEXT("The existing world activated the script world subsystem"), FirstInstance)
		|| !TestTrue(TEXT("The activated subsystem instance uses the script class"),
			FirstInstance->GetClass() == WorldScriptClass))
	{
		return false;
	}

	const int32 InitializesAfterRegistration = WorldProbe.InitializeCalls;
	TestTrue(TEXT("Subsystem activation dispatched ReceiveInitialize at least once"),
		InitializesAfterRegistration > 0);
	TestTrue(TEXT("The existing world's instance received ReceiveInitialize"),
		WorldProbe.InitializedIds.Contains(Rureal::Interop::MakeObjectId(FirstInstance)));
	TestEqual(TEXT("No script world subsystem received ReceiveDeinitialize yet"),
		WorldProbe.DeinitializeCalls, 0);

	// A world created after registration must be discovered by the normal
	// subsystem collection initialization, not only by the external hook.
	SecondWorld = UWorld::CreateWorld(EWorldType::Game, false);
	if (!TestNotNull(TEXT("The second world was created after registration"), SecondWorld))
	{
		return false;
	}

	USubsystem* const SecondInstance = SecondWorld->GetSubsystemBase(
		TSubclassOf<UWorldSubsystem>(WorldScriptClass));
	if (!TestNotNull(TEXT("A world created after registration activates the script subsystem"), SecondInstance)
		|| !TestTrue(TEXT("The second world has its own subsystem instance"),
			SecondInstance != FirstInstance))
	{
		return false;
	}
	TestEqual(TEXT("Creating the second world dispatched exactly one additional ReceiveInitialize"),
		WorldProbe.InitializeCalls, InitializesAfterRegistration + 1);
	TestTrue(TEXT("The second world's instance received ReceiveInitialize"),
		WorldProbe.InitializedIds.Contains(Rureal::Interop::MakeObjectId(SecondInstance)));

	const int32 DeinitializesBeforeSecondTeardown = WorldProbe.DeinitializeCalls;
	const uint64 SecondInstanceId = Rureal::Interop::MakeObjectId(SecondInstance);
	SecondWorld->DestroyWorld(false);
	SecondWorld = nullptr;
	TestEqual(TEXT("Destroying the second world dispatched exactly one ReceiveDeinitialize"),
		WorldProbe.DeinitializeCalls, DeinitializesBeforeSecondTeardown + 1);
	TestTrue(TEXT("The second world's instance received ReceiveDeinitialize"),
		WorldProbe.DeinitializedIds.Contains(SecondInstanceId));
	TestTrue(TEXT("The first world's instance was not deinitialized with the second world"),
		!WorldProbe.DeinitializedIds.Contains(Rureal::Interop::MakeObjectId(FirstInstance)));

	// External deactivation removes and deinitializes the remaining live instance.
	// The editor world also owns a world subsystem collection, so external
	// deactivation may release more than the two test worlds. Assert that the
	// first world's instance is deinitialized and that every activation is
	// eventually balanced, rather than assuming a collection count.
	const int32 DeinitializesBeforeExternal = WorldProbe.DeinitializeCalls;
	FSubsystemCollectionBase::DeactivateExternalSubsystem(WorldScriptClass);
	TestTrue(TEXT("External deactivation dispatched ReceiveDeinitialize for the remaining instance"),
		WorldProbe.DeinitializeCalls > DeinitializesBeforeExternal);
	TestTrue(TEXT("The first world's instance received ReceiveDeinitialize on deactivation"),
		WorldProbe.DeinitializedIds.Contains(Rureal::Interop::MakeObjectId(FirstInstance)));
	TestNull(TEXT("The first world no longer resolves the deactivated script subsystem"),
		FirstWorld->GetSubsystemBase(TSubclassOf<UWorldSubsystem>(WorldScriptClass)));
	TestEqual(TEXT("Every activated world subsystem instance was deinitialized exactly once"),
		WorldProbe.DeinitializeCalls, WorldProbe.InitializeCalls);

	// Engine subsystems take the same external path but only have one collection,
	// so activation/deactivation can be repeated deterministically.
	const FString EngineClassName = FString::Printf(TEXT("URurealEngineSubsystemProbe%s"),
		*FGuid::NewGuid().ToString(EGuidFormats::Digits));
	FSubsystemClassFixture EngineFixture(EngineClassName,
		URurealEngineSubsystem::StaticClass()->GetPathName(), /*bWorldSubsystem=*/false);
	if (!TestTrue(TEXT("An engine subsystem script class registers"), Host.RegisterScriptClass(&EngineFixture.Descriptor)))
	{
		return false;
	}

	EngineScriptClass = Host.FindScriptClass(FName(*EngineClassName));
	if (!TestNotNull(TEXT("The engine subsystem script class is published"), EngineScriptClass)
		|| !TestTrue(TEXT("The engine subsystem script class derives from the Rureal engine subsystem base"),
			EngineScriptClass->IsChildOf(URurealEngineSubsystem::StaticClass())))
	{
		return false;
	}

	UEngineSubsystem* const EngineInstance = GEngine->GetEngineSubsystemBase(
		TSubclassOf<UEngineSubsystem>(EngineScriptClass));
	if (!TestNotNull(TEXT("The engine collection activated the script engine subsystem"), EngineInstance)
		|| !TestTrue(TEXT("The activated engine subsystem instance uses the script class"),
			EngineInstance->GetClass() == EngineScriptClass))
	{
		return false;
	}
	const int32 EngineInstances = EngineProbe.InitializeCalls;
	TestTrue(TEXT("Engine subsystem activation dispatched ReceiveInitialize"),
		EngineInstances > 0);
	TestTrue(TEXT("The engine subsystem instance received ReceiveInitialize"),
		EngineProbe.InitializedIds.Contains(Rureal::Interop::MakeObjectId(EngineInstance)));
	TestEqual(TEXT("The engine subsystem was not deinitialized before deactivation"),
		EngineProbe.DeinitializeCalls, 0);

	FSubsystemCollectionBase::DeactivateExternalSubsystem(EngineScriptClass);
	TestNull(TEXT("The engine collection removed the deactivated script subsystem"),
		GEngine->GetEngineSubsystemBase(TSubclassOf<UEngineSubsystem>(EngineScriptClass)));
	TestEqual(TEXT("Engine subsystem deactivation mirrored every initialization"),
		EngineProbe.DeinitializeCalls, EngineInstances);
	TestTrue(TEXT("The engine subsystem instance received ReceiveDeinitialize"),
		EngineProbe.DeinitializedIds.Contains(Rureal::Interop::MakeObjectId(EngineInstance)));

	// Reactivation must create a fresh instance and dispatch the native events again.
	FSubsystemCollectionBase::ActivateExternalSubsystem(EngineScriptClass);
	UEngineSubsystem* const ReactivatedInstance = GEngine->GetEngineSubsystemBase(
		TSubclassOf<UEngineSubsystem>(EngineScriptClass));
	if (!TestNotNull(TEXT("Reactivation created a new engine subsystem instance"), ReactivatedInstance)
		|| !TestTrue(TEXT("Reactivation did not reuse the deinitialized instance"),
			ReactivatedInstance != EngineInstance))
	{
		return false;
	}
	TestEqual(TEXT("Reactivation dispatched ReceiveInitialize for the new instance"),
		EngineProbe.InitializeCalls, EngineInstances * 2);
	TestTrue(TEXT("The reactivated engine subsystem received ReceiveInitialize"),
		EngineProbe.InitializedIds.Contains(Rureal::Interop::MakeObjectId(ReactivatedInstance)));

	FSubsystemCollectionBase::DeactivateExternalSubsystem(EngineScriptClass);
	TestEqual(TEXT("Deactivating the reactivated instance dispatched ReceiveDeinitialize"),
		EngineProbe.DeinitializeCalls, EngineInstances * 2);
	TestEqual(TEXT("Engine subsystem activation and deactivation stayed balanced"),
		EngineProbe.InitializeCalls, EngineProbe.DeinitializeCalls);
	return true;
}

#endif // WITH_DEV_AUTOMATION_TESTS

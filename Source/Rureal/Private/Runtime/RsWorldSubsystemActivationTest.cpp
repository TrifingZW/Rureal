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
		TMap<uint64, int32> InitializeCounts;
		TMap<uint64, int32> DeinitializeCounts;

		void OnInitialize(uint64 ObjectId)
		{
			++InitializeCalls;
			InitializedIds.Add(ObjectId);
			++InitializeCounts.FindOrAdd(ObjectId);
		}

		void OnDeinitialize(uint64 ObjectId)
		{
			++DeinitializeCalls;
			DeinitializedIds.Add(ObjectId);
			++DeinitializeCounts.FindOrAdd(ObjectId);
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
	const uint64 FirstInstanceId = Rureal::Interop::MakeObjectId(FirstInstance);
	TestTrue(TEXT("Subsystem activation dispatched ReceiveInitialize at least once"),
		InitializesAfterRegistration > 0);
	TestTrue(TEXT("The existing world's instance received ReceiveInitialize"),
		WorldProbe.InitializedIds.Contains(FirstInstanceId));
	TestEqual(TEXT("The existing world's instance initialized exactly once"),
		WorldProbe.InitializeCounts.FindRef(FirstInstanceId), 1);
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
	TestTrue(TEXT("Creating the second world added at least one ReceiveInitialize"),
		WorldProbe.InitializeCalls > InitializesAfterRegistration);
	TestEqual(TEXT("The second world's instance initialized exactly once"),
		WorldProbe.InitializeCounts.FindRef(Rureal::Interop::MakeObjectId(SecondInstance)), 1);
	TestTrue(TEXT("The second world's instance received ReceiveInitialize"),
		WorldProbe.InitializedIds.Contains(Rureal::Interop::MakeObjectId(SecondInstance)));

	const int32 DeinitializesBeforeSecondTeardown = WorldProbe.DeinitializeCalls;
	const uint64 SecondInstanceId = Rureal::Interop::MakeObjectId(SecondInstance);
	SecondWorld->DestroyWorld(false);
	SecondWorld = nullptr;
	TestTrue(TEXT("Destroying the second world dispatched ReceiveDeinitialize"),
		WorldProbe.DeinitializeCalls > DeinitializesBeforeSecondTeardown);
	TestEqual(TEXT("The second world's instance deinitialized exactly once"),
		WorldProbe.DeinitializeCounts.FindRef(SecondInstanceId), 1);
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
		WorldProbe.DeinitializedIds.Contains(FirstInstanceId));
	TestNull(TEXT("The first world no longer resolves the deactivated script subsystem"),
		FirstWorld->GetSubsystemBase(TSubclassOf<UWorldSubsystem>(WorldScriptClass)));
	TestEqual(TEXT("The first world's instance initialized exactly once"),
		WorldProbe.InitializeCounts.FindRef(FirstInstanceId), 1);
	TestEqual(TEXT("The first world's instance deinitialized exactly once"),
		WorldProbe.DeinitializeCounts.FindRef(FirstInstanceId), 1);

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

namespace
{
	/** A PIE-typed world context. Not a launched Play-In-Editor session, but the same world type,
	 *  context lookup and independent subsystem collection used by one. */
	struct FPieWorldContext
	{
		UWorld* World = nullptr;
		bool bHasContext = false;

		bool Create(FAutomationTestBase& Test, int32 PieInstance, const TCHAR* Label)
		{
			World = UWorld::CreateWorld(EWorldType::PIE, false);
			if (!Test.TestNotNull(FString::Printf(TEXT("The %s PIE world was created"), Label), World))
			{
				return false;
			}
			FWorldContext& Context = GEngine->CreateNewWorldContext(EWorldType::PIE);
			Context.PIEInstance = PieInstance;
			Context.SetCurrentWorld(World);
			bHasContext = true;
			return true;
		}

		void Destroy()
		{
			if (World == nullptr)
			{
				return;
			}
			UWorld* Old = World;
			World = nullptr;
			Old->DestroyWorld(false);
			if (bHasContext)
			{
				GEngine->DestroyWorldContext(Old);
				bHasContext = false;
			}
		}

		~FPieWorldContext() { Destroy(); }
	};
}

IMPLEMENT_SIMPLE_AUTOMATION_TEST(
	FRsPieSubsystemActivationTest,
	"Rureal.Runtime.PIESubsystemActivation",
	EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

bool FRsPieSubsystemActivationTest::RunTest(const FString& Parameters)
{
	(void)Parameters;
	if (!TestTrue(TEXT("PIE subsystem activation runs on the game thread"), IsInGameThread())
		|| !TestNotNull(TEXT("The engine is available for PIE contexts"), GEngine))
	{
		return false;
	}
	for (const FWorldContext& Context : GEngine->GetWorldContexts())
	{
		if (Context.WorldType == EWorldType::PIE)
		{
			AddError(TEXT("An existing PIE session owns the contexts. Run this fixture outside a play session."));
			return false;
		}
	}

	FRurealRuntimeHost& Host = FRurealModule::Get().GetRuntimeHost();
	FSubsystemDispatchProbe& WorldProbe = GWorldSubsystemProbe;
	FSubsystemDispatchProbe& EngineProbe = GEngineSubsystemProbe;
	WorldProbe = {};
	EngineProbe = {};

	URsClass* EngineScriptClass = nullptr;
	URsClass* WorldScriptClass = nullptr;
	FPieWorldContext First;
	FPieWorldContext Second;
	FPieWorldContext Third;
	ON_SCOPE_EXIT
	{
		// Remove all script instances before the PIE world collections are torn down.
		if (WorldScriptClass != nullptr)
		{
			FSubsystemCollectionBase::DeactivateExternalSubsystem(WorldScriptClass);
		}
		if (EngineScriptClass != nullptr)
		{
			FSubsystemCollectionBase::DeactivateExternalSubsystem(EngineScriptClass);
		}
	};

	const FString EngineClassName = FString::Printf(TEXT("URurealPieEngineSubsystemProbe%s"),
		*FGuid::NewGuid().ToString(EGuidFormats::Digits));
	FSubsystemClassFixture EngineFixture(EngineClassName,
		URurealEngineSubsystem::StaticClass()->GetPathName(), /*bWorldSubsystem=*/false);
	if (!TestTrue(TEXT("An engine subsystem script class registers before PIE"),
		Host.RegisterScriptClass(&EngineFixture.Descriptor)))
	{
		return false;
	}
	EngineScriptClass = Host.FindScriptClass(FName(*EngineClassName));
	if (!TestNotNull(TEXT("The PIE engine subsystem script class is published"), EngineScriptClass))
	{
		return false;
	}
	UEngineSubsystem* const EngineInstance = GEngine->GetEngineSubsystemBase(
		TSubclassOf<UEngineSubsystem>(EngineScriptClass));
	if (!TestNotNull(TEXT("The engine collection activated the script engine subsystem before PIE"), EngineInstance)
		|| !TestTrue(TEXT("The active engine subsystem uses the script class"),
			EngineInstance->GetClass() == EngineScriptClass))
	{
		return false;
	}
	const int32 EngineInitializeCalls = EngineProbe.InitializeCalls;
	TestTrue(TEXT("Engine subsystem activation dispatched ReceiveInitialize"), EngineInitializeCalls > 0);

	const FString WorldClassName = FString::Printf(TEXT("URurealPieWorldSubsystemProbe%s"),
		*FGuid::NewGuid().ToString(EGuidFormats::Digits));
	FSubsystemClassFixture WorldFixture(WorldClassName,
		URurealWorldSubsystem::StaticClass()->GetPathName(), /*bWorldSubsystem=*/true);
	if (!TestTrue(TEXT("A world subsystem script class registers before PIE"),
		Host.RegisterScriptClass(&WorldFixture.Descriptor)))
	{
		return false;
	}
	WorldScriptClass = Host.FindScriptClass(FName(*WorldClassName));
	if (!TestNotNull(TEXT("The PIE world subsystem script class is published"), WorldScriptClass))
	{
		return false;
	}
	// Publication may already have activated the class in the editor world; baseline it so
	// only the PIE world contributions are asserted.
	const int32 WorldInitializeBaseline = WorldProbe.InitializeCalls;

	// 编辑器世界也持有独立子系统集合。记录它的实例，确保 PIE 生命周期只影响
	// PIE World，并确认外部反激活仍覆盖编辑器世界。
	UWorld* EditorWorld = nullptr;
	for (const FWorldContext& Context : GEngine->GetWorldContexts())
	{
		if (Context.WorldType == EWorldType::Editor)
		{
			EditorWorld = Context.World();
			break;
		}
	}
	USubsystem* const EditorInstance = EditorWorld != nullptr
		? EditorWorld->GetSubsystemBase(TSubclassOf<UWorldSubsystem>(WorldScriptClass))
		: nullptr;
	const uint64 EditorInstanceId = EditorInstance != nullptr
		? Rureal::Interop::MakeObjectId(EditorInstance) : 0;

	if (!First.Create(*this, 0, TEXT("first")) || !Second.Create(*this, 1, TEXT("second")))
	{
		return false;
	}
	TestTrue(TEXT("Both PIE worlds have distinct engine contexts and instance ids"),
		First.World != Second.World && First.World->WorldType == EWorldType::PIE
		&& Second.World->WorldType == EWorldType::PIE
		&& GEngine->GetWorldContextFromWorld(First.World) != nullptr
		&& GEngine->GetWorldContextFromWorld(Second.World) != nullptr
		&& GEngine->GetWorldContextFromWorld(First.World)->PIEInstance == 0
		&& GEngine->GetWorldContextFromWorld(Second.World)->PIEInstance == 1
		&& GEngine->GetWorldContextFromPIEInstance(0) == GEngine->GetWorldContextFromWorld(First.World)
		&& GEngine->GetWorldContextFromPIEInstance(1) == GEngine->GetWorldContextFromWorld(Second.World));

	USubsystem* const FirstInstance = First.World->GetSubsystemBase(
		TSubclassOf<UWorldSubsystem>(WorldScriptClass));
	USubsystem* const SecondInstance = Second.World->GetSubsystemBase(
		TSubclassOf<UWorldSubsystem>(WorldScriptClass));
	if (!TestNotNull(TEXT("The first PIE world activated the script world subsystem"), FirstInstance)
		|| !TestNotNull(TEXT("The second PIE world activated the script world subsystem"), SecondInstance)
		|| !TestTrue(TEXT("Each PIE world owns a distinct subsystem instance"), FirstInstance != SecondInstance
			&& FirstInstance->GetOuter() == First.World && SecondInstance->GetOuter() == Second.World
			&& FirstInstance->GetClass() == WorldScriptClass && SecondInstance->GetClass() == WorldScriptClass))
	{
		return false;
	}
	if (EditorInstance != nullptr)
	{
		TestTrue(TEXT("The editor world's subsystem instance is distinct from each PIE instance"),
			EditorInstance != FirstInstance && EditorInstance != SecondInstance);
	}
	TestEqual(TEXT("Two PIE worlds dispatched exactly two additional initializations"),
		WorldProbe.InitializeCalls, WorldInitializeBaseline + 2);
	TestTrue(TEXT("Both PIE instances received ReceiveInitialize in their own world"),
		WorldProbe.InitializedIds.Contains(Rureal::Interop::MakeObjectId(FirstInstance))
		&& WorldProbe.InitializedIds.Contains(Rureal::Interop::MakeObjectId(SecondInstance)));
	TestEqual(TEXT("PIE world creation did not reinitialize the engine subsystem"),
		EngineProbe.InitializeCalls, EngineInitializeCalls);
	TestTrue(TEXT("The engine subsystem instance survives PIE world creation"),
		GEngine->GetEngineSubsystemBase(TSubclassOf<UEngineSubsystem>(EngineScriptClass)) == EngineInstance);

	const uint64 FirstInstanceId = Rureal::Interop::MakeObjectId(FirstInstance);
	const uint64 SecondInstanceId = Rureal::Interop::MakeObjectId(SecondInstance);
	const int32 DeinitializesBeforeFirstTeardown = WorldProbe.DeinitializeCalls;
	First.Destroy();
	TestEqual(TEXT("Destroying the first PIE world deinitialized exactly one instance"),
		WorldProbe.DeinitializeCalls, DeinitializesBeforeFirstTeardown + 1);
	TestTrue(TEXT("Only the destroyed PIE world's instance was deinitialized"),
		WorldProbe.DeinitializedIds.Contains(FirstInstanceId)
		&& !WorldProbe.DeinitializedIds.Contains(SecondInstanceId));
	TestTrue(TEXT("The destroyed PIE instance id is gone while the survivor remains addressable"),
		GEngine->GetWorldContextFromPIEInstance(0) == nullptr
		&& GEngine->GetWorldContextFromPIEInstance(1) == GEngine->GetWorldContextFromWorld(Second.World));
	TestTrue(TEXT("The surviving PIE world keeps its subsystem"),
		IsValid(SecondInstance)
			&& Second.World->GetSubsystemBase(TSubclassOf<UWorldSubsystem>(WorldScriptClass)) == SecondInstance);
	TestEqual(TEXT("The engine subsystem was not deinitialized by PIE world teardown"),
		EngineProbe.DeinitializeCalls, 0);
	if (EditorInstance != nullptr)
	{
		TestFalse(TEXT("Destroying a PIE world did not deinitialize the editor world's subsystem"),
			WorldProbe.DeinitializedIds.Contains(EditorInstanceId));
	}

	if (!Third.Create(*this, 2, TEXT("third")))
	{
		return false;
	}
	TestTrue(TEXT("The later PIE world has its own addressable context"),
		GEngine->GetWorldContextFromPIEInstance(2) == GEngine->GetWorldContextFromWorld(Third.World));
	USubsystem* const ThirdInstance = Third.World->GetSubsystemBase(
		TSubclassOf<UWorldSubsystem>(WorldScriptClass));
	if (!TestNotNull(TEXT("A later PIE world activates a fresh subsystem instance"), ThirdInstance)
		|| !TestTrue(TEXT("The later PIE instance is not one of the earlier instances"),
			ThirdInstance != FirstInstance && ThirdInstance != SecondInstance
			&& ThirdInstance->GetOuter() == Third.World))
	{
		return false;
	}
	TestEqual(TEXT("A later PIE world dispatched one additional initialization"),
		WorldProbe.InitializeCalls, WorldInitializeBaseline + 3);
	TestTrue(TEXT("The later PIE instance received ReceiveInitialize"),
		WorldProbe.InitializedIds.Contains(Rureal::Interop::MakeObjectId(ThirdInstance)));

	const int32 DeinitializesAfterFirstWorld = WorldProbe.DeinitializeCalls;
	Second.Destroy();
	Third.Destroy();
	TestEqual(TEXT("Destroying the remaining PIE worlds deinitialized each surviving instance once"),
		WorldProbe.DeinitializeCalls, DeinitializesAfterFirstWorld + 2);
	if (EditorInstance != nullptr)
	{
		TestFalse(TEXT("Destroying every PIE world did not deinitialize the editor world's subsystem"),
			WorldProbe.DeinitializedIds.Contains(EditorInstanceId));
	}
	// Deactivate the editor-world baseline too, then require a fully balanced lifecycle.
	FSubsystemCollectionBase::DeactivateExternalSubsystem(WorldScriptClass);
	TestEqual(TEXT("PIE world subsystem activation and deactivation stayed balanced"),
		WorldProbe.InitializeCalls, WorldProbe.DeinitializeCalls);
	if (EditorInstance != nullptr)
	{
		TestTrue(TEXT("External deactivation released the editor world's subsystem after the PIE session"),
			WorldProbe.DeinitializedIds.Contains(EditorInstanceId));
	}
	TestEqual(TEXT("The engine subsystem remains initialized across the PIE lifecycle"),
		EngineProbe.InitializeCalls, EngineInitializeCalls);

	FSubsystemCollectionBase::DeactivateExternalSubsystem(EngineScriptClass);
	TestNull(TEXT("The engine collection removed the deactivated script subsystem"),
		GEngine->GetEngineSubsystemBase(TSubclassOf<UEngineSubsystem>(EngineScriptClass)));
	TestEqual(TEXT("Engine subsystem deactivation mirrored its initialization"),
		EngineProbe.DeinitializeCalls, EngineInitializeCalls);
	FSubsystemCollectionBase::ActivateExternalSubsystem(EngineScriptClass);
	UEngineSubsystem* const Reactivated = GEngine->GetEngineSubsystemBase(
		TSubclassOf<UEngineSubsystem>(EngineScriptClass));
	TestTrue(TEXT("The engine subsystem reactivates after the PIE lifecycle"),
		IsValid(Reactivated) && Reactivated != EngineInstance && EngineProbe.InitializeCalls == EngineInitializeCalls * 2);
	FSubsystemCollectionBase::DeactivateExternalSubsystem(EngineScriptClass);
	TestEqual(TEXT("Engine subsystem activation and deactivation remained balanced"),
		EngineProbe.InitializeCalls, EngineProbe.DeinitializeCalls);
	return true;
}

#endif // WITH_DEV_AUTOMATION_TESTS

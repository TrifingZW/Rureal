#include "Misc/AutomationTest.h"

#if WITH_DEV_AUTOMATION_TESTS

#include "Editor.h"
#include "Editor/EditorEngine.h"
#include "Extensions/RurealEditorSubsystem.h"
#include "Interop/RsInterop.h"
#include "Misc/Guid.h"
#include "Misc/ScopeExit.h"
#include "Rureal.h"
#include "Runtime/RsObjectId.h"
#include "Runtime/RsRuntimeHost.h"
#include "Subsystems/SubsystemCollection.h"
#include "Types/RsFunction.h"

// M4-06: 编辑器侧子系统激活。Editor 子系统只在编辑器模块可用，因此不放进
// runtime 的 Game/World 子系统夹具。覆盖真实编辑器子系统集合的激活、释放和
// 重新激活，并确认事件经由脚本类的原生覆盖分发。
namespace
{
	using Rureal::Interop::EScriptFunctionFlags;
	using Rureal::Interop::FRsScriptCallContext;
	using Rureal::Interop::FRsScriptClassDescriptor;
	using Rureal::Interop::FRsScriptFunctionDescriptor;

	struct FEditorSubsystemProbe
	{
		int32 InitializeCalls = 0;
		int32 DeinitializeCalls = 0;
		TSet<uint64> InitializedIds;
		TSet<uint64> DeinitializedIds;
	};

	// 静态探针：脚本类在进程内保留注册，编辑器子系统集合再次初始化时仍可能回调。
	FEditorSubsystemProbe GEditorSubsystemProbe;

	int32 InvokeEditorInitialize(uint64 ObjectId, const FRsScriptCallContext* Context)
	{
		(void)Context;
		++GEditorSubsystemProbe.InitializeCalls;
		GEditorSubsystemProbe.InitializedIds.Add(ObjectId);
		return 0;
	}

	int32 InvokeEditorDeinitialize(uint64 ObjectId, const FRsScriptCallContext* Context)
	{
		(void)Context;
		++GEditorSubsystemProbe.DeinitializeCalls;
		GEditorSubsystemProbe.DeinitializedIds.Add(ObjectId);
		return 0;
	}

	struct FEditorSubsystemFixture
	{
		FEditorSubsystemFixture(const FString& ClassName, const FString& BasePath)
			: ClassNameUtf8(*ClassName)
			, BasePathUtf8(*BasePath)
		{
			const uint32 EventFlag = static_cast<uint32>(EScriptFunctionFlags::Event);

			Functions[0].Name = "ReceiveInitialize";
			Functions[0].Flags = EventFlag;
			Functions[0].Invoke = &InvokeEditorInitialize;

			Functions[1].Name = "ReceiveDeinitialize";
			Functions[1].Flags = EventFlag;
			Functions[1].Invoke = &InvokeEditorDeinitialize;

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
	FRsEditorSubsystemActivationTest,
	"Rureal.Runtime.EditorSubsystemActivation",
	EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

bool FRsEditorSubsystemActivationTest::RunTest(const FString& Parameters)
{
	(void)Parameters;
	if (!TestTrue(TEXT("Editor subsystem activation runs on the game thread"), IsInGameThread())
		|| !TestNotNull(TEXT("The editor engine is available"), GEditor))
	{
		return false;
	}

	FRurealRuntimeHost& Host = FRurealModule::Get().GetRuntimeHost();
	FEditorSubsystemProbe& Probe = GEditorSubsystemProbe;
	Probe = {};

	const FString ClassName = FString::Printf(TEXT("URurealEditorSubsystemProbe%s"),
		*FGuid::NewGuid().ToString(EGuidFormats::Digits));
	FEditorSubsystemFixture Fixture(ClassName,
		URurealEditorSubsystem::StaticClass()->GetPathName());
	URsClass* ScriptClass = nullptr;
	ON_SCOPE_EXIT
	{
		if (ScriptClass != nullptr)
		{
			FSubsystemCollectionBase::DeactivateExternalSubsystem(ScriptClass);
		}
	};

	if (!TestTrue(TEXT("An editor subsystem script class registers"),
		Host.RegisterScriptClass(&Fixture.Descriptor)))
	{
		return false;
	}

	ScriptClass = Host.FindScriptClass(FName(*ClassName));
	if (!TestNotNull(TEXT("The editor subsystem script class is published"), ScriptClass)
		|| !TestTrue(TEXT("The editor subsystem script class is concrete and derives from the base"),
			ScriptClass->IsChildOf(URurealEditorSubsystem::StaticClass())
			&& !ScriptClass->HasAnyClassFlags(CLASS_Abstract)))
	{
		return false;
	}

	// The native events must become script overrides; the subsystem collection calls
	// the base wrapper, which dispatches the override through ProcessEvent.
	const uint32 NativeEvent = FUNC_Native | FUNC_BlueprintEvent;
	URsFunction* const InitializeFunction = Cast<URsFunction>(
		ScriptClass->FindFunctionByName(TEXT("ReceiveInitialize")));
	URsFunction* const DeinitializeFunction = Cast<URsFunction>(
		ScriptClass->FindFunctionByName(TEXT("ReceiveDeinitialize")));
	if (!TestNotNull(TEXT("The editor subsystem override of ReceiveInitialize is published"),
			InitializeFunction)
		|| !TestNotNull(TEXT("The editor subsystem override of ReceiveDeinitialize is published"),
			DeinitializeFunction))
	{
		return false;
	}
	TestTrue(TEXT("ReceiveInitialize is a native script override"),
		(InitializeFunction->FunctionFlags & NativeEvent) == NativeEvent
			&& InitializeFunction->RustBinding != nullptr
			&& InitializeFunction->RustBinding->Invoke == &InvokeEditorInitialize);
	TestTrue(TEXT("ReceiveDeinitialize is a native script override"),
		(DeinitializeFunction->FunctionFlags & NativeEvent) == NativeEvent
			&& DeinitializeFunction->RustBinding != nullptr
			&& DeinitializeFunction->RustBinding->Invoke == &InvokeEditorDeinitialize);

	UEditorSubsystem* const Instance = GEditor->GetEditorSubsystemBase(
		TSubclassOf<UEditorSubsystem>(ScriptClass));
	if (!TestNotNull(TEXT("The editor collection activated the script subsystem"), Instance)
		|| !TestTrue(TEXT("The activated editor subsystem instance uses the script class"),
			Instance->GetClass() == ScriptClass))
	{
		return false;
	}
	TestTrue(TEXT("Editor subsystem activation dispatched ReceiveInitialize"),
		Probe.InitializeCalls > 0);
	const int32 ActivatedInstances = Probe.InitializeCalls;
	TestTrue(TEXT("The editor subsystem instance received ReceiveInitialize"),
		Probe.InitializedIds.Contains(Rureal::Interop::MakeObjectId(Instance)));
	TestEqual(TEXT("The editor subsystem was not deinitialized before deactivation"),
		Probe.DeinitializeCalls, 0);

	FSubsystemCollectionBase::DeactivateExternalSubsystem(ScriptClass);
	TestNull(TEXT("The editor collection removed the deactivated script subsystem"),
		GEditor->GetEditorSubsystemBase(TSubclassOf<UEditorSubsystem>(ScriptClass)));
	TestEqual(TEXT("Editor subsystem deactivation mirrored every initialization"),
		Probe.DeinitializeCalls, ActivatedInstances);
	TestTrue(TEXT("The editor subsystem instance received ReceiveDeinitialize"),
		Probe.DeinitializedIds.Contains(Rureal::Interop::MakeObjectId(Instance)));

	// Reactivation is a fresh instance, not a revived deinitialized object.
	FSubsystemCollectionBase::ActivateExternalSubsystem(ScriptClass);
	UEditorSubsystem* const ReactivatedInstance = GEditor->GetEditorSubsystemBase(
		TSubclassOf<UEditorSubsystem>(ScriptClass));
	if (!TestNotNull(TEXT("Reactivation created a new editor subsystem instance"), ReactivatedInstance)
		|| !TestTrue(TEXT("Reactivation did not reuse the deinitialized instance"),
			ReactivatedInstance != Instance))
	{
		return false;
	}
	TestEqual(TEXT("Reactivation dispatched ReceiveInitialize for the new instance"),
		Probe.InitializeCalls, ActivatedInstances * 2);
	TestTrue(TEXT("The reactivated editor subsystem received ReceiveInitialize"),
		Probe.InitializedIds.Contains(Rureal::Interop::MakeObjectId(ReactivatedInstance)));

	FSubsystemCollectionBase::DeactivateExternalSubsystem(ScriptClass);
	TestEqual(TEXT("Deactivating the reactivated instance dispatched ReceiveDeinitialize"),
		Probe.DeinitializeCalls, ActivatedInstances * 2);
	TestEqual(TEXT("Editor subsystem activation and deactivation stayed balanced"),
		Probe.InitializeCalls, Probe.DeinitializeCalls);
	return true;
}

#endif // WITH_DEV_AUTOMATION_TESTS

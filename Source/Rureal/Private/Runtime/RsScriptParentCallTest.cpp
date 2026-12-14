#include "Misc/AutomationTest.h"

#if WITH_DEV_AUTOMATION_TESTS

#include "Containers/StringConv.h"
#include "Internal/RsRuntimeInternal.h"
#include "Interop/RsInterop.h"
#include "Misc/Guid.h"
#include "Rureal.h"
#include "Runtime/RsObjectId.h"
#include "Runtime/RsRuntimeHost.h"
#include "Types/RsClass.h"
#include "Types/RsFunction.h"
#include "UObject/Package.h"
#include "UObject/Script.h"
#include "UObject/Stack.h"
#include "UObject/StrongObjectPtr.h"
#include "UObject/UObjectGlobals.h"
#include "UObject/UnrealType.h"

IMPLEMENT_SIMPLE_AUTOMATION_TEST(FRsScriptParentCallAdmissionTest,
	"Rureal.Runtime.ScriptParentCallAdmission",
	EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

IMPLEMENT_SIMPLE_AUTOMATION_TEST(FRsScriptParentCallNativeEventTest,
	"Rureal.Runtime.ScriptParentCallNativeEvent",
	EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

namespace
{
	using namespace Rureal::Interop;

	/**
	 * 父调用 (invoke_parent / InvokeParent) 的可观察状态。
	 *
	 * 回调只读取测试栈上的探针，不保存 UObject 地址；测试结束时全局探针还原为空，
	 * 迟到的销毁通知或其它用例的 GC 不会触达已离开作用域的栈帧。
	 */
	struct FParentCallProbe
	{
		TSet<uint64> ParentLayers;
		TSet<uint64> ChildLayers;
		int32 ParentCalls = 0;
		int32 AncestorCalls = 0;
		int32 ChildCalls = 0;
		int32 NativeEventCalls = 0;
		uint64 OtherId = 0;
		UObject* OtherObject = nullptr;
		FString RequestedName = TEXT("ProbeState");
		bool bLastResult = false;
		bool bExtraRejectionsOk = true;
		bool bUnexpectedDispatch = false;
		URsFunction* ParentMethod = nullptr;
		URsFunction* AncestorMethod = nullptr;
		URsFunction* ChildMethod = nullptr;
	};

	FParentCallProbe* ActiveParentCallProbe = nullptr;

	void CreateParentLayer(uint64 Id)
	{
		if (FParentCallProbe* Probe = ActiveParentCallProbe)
		{
			Probe->ParentLayers.Add(Id);
		}
	}

	void DestroyParentLayer(uint64 Id)
	{
		if (FParentCallProbe* Probe = ActiveParentCallProbe)
		{
			Probe->ParentLayers.Remove(Id);
		}
	}

	void CreateChildLayer(uint64 Id)
	{
		if (FParentCallProbe* Probe = ActiveParentCallProbe)
		{
			Probe->ChildLayers.Add(Id);
		}
	}

	void DestroyChildLayer(uint64 Id)
	{
		if (FParentCallProbe* Probe = ActiveParentCallProbe)
		{
			Probe->ChildLayers.Remove(Id);
		}
	}

	/** 父层跳板：只接受声明层真实分派过来的自身方法。 */
	int32 InvokeParentLayer(uint64 Id, const FRsScriptCallContext* Context)
	{
		FParentCallProbe* Probe = ActiveParentCallProbe;
		if (Probe == nullptr || Context == nullptr || !Probe->ParentLayers.Contains(Id))
		{
			return 1;
		}
		Probe->bUnexpectedDispatch |= Context->Function != Probe->ParentMethod
			&& Context->Function != Probe->AncestorMethod;
		++Probe->ParentCalls;
		if (Context->Function == Probe->AncestorMethod)
		{
			++Probe->AncestorCalls;
		}
		return 0;
	}

	/** 带参父方法：只作为“必须走完整帧”的反例目标，无参入口不得调用它。 */
	int32 QueryParentLayer(uint64 Id, const FRsScriptCallContext* Context)
	{
		if (Id == 0 || Context == nullptr || Context->Params == nullptr || Context->ParamOffsets == nullptr
			|| Context->ReturnAddress == nullptr)
		{
			return 1;
		}
		const int32 Delta = *reinterpret_cast<const int32*>(Context->Params + Context->ParamOffsets[0]);
		*reinterpret_cast<int32*>(Context->ReturnAddress) = 1 + Delta;
		return 0;
	}

	/** 子层跳板：在当前实例分派内请求父方法，并同时核对所有应拒绝的旁路。 */
	int32 InvokeChildLayer(uint64 Id, const FRsScriptCallContext* Context)
	{
		FParentCallProbe* Probe = ActiveParentCallProbe;
		if (Probe == nullptr || Context == nullptr || !Probe->ChildLayers.Contains(Id))
		{
			return 1;
		}
		Probe->bUnexpectedDispatch |= Context->Function != Probe->ChildMethod;
		++Probe->ChildCalls;

		FTCHARToUTF8 Requested(*Probe->RequestedName);
		Probe->bLastResult = URsFunction::InvokeParentById(Id, Requested.Get());

		// 旧式/错代 id、空名称、其它接收者、直接传入的错误接收者，以及不存在的
		// 父方法都必须在任意场景下被拒绝。
		Probe->bExtraRejectionsOk &= !URsFunction::InvokeParentById(static_cast<uint32>(Id), "ProbeState")
			&& !URsFunction::InvokeParentById(Id, nullptr)
			&& !URsFunction::InvokeParentById(Probe->OtherId, "ProbeState")
			&& !URsFunction::InvokeParent(Probe->OtherObject, TEXT("ProbeState"))
			&& !URsFunction::InvokeParentById(Id, "MissingSuperMethod");
		return 0;
	}

	/** 只记录本次父调用结果；用于原生事件/普通虚函数准入用例。 */
	int32 InvokeNativeDispatch(uint64 Id, const FRsScriptCallContext* Context)
	{
		FParentCallProbe* Probe = ActiveParentCallProbe;
		if (Probe == nullptr || Context == nullptr || !Probe->ChildLayers.Contains(Id))
		{
			return 1;
		}
		Probe->bUnexpectedDispatch |= Context->Function != Probe->ChildMethod;
		++Probe->ChildCalls;

		FTCHARToUTF8 Requested(*Probe->RequestedName);
		Probe->bLastResult = URsFunction::InvokeParentById(Id, Requested.Get());
		return 0;
	}

	/** 合成原生事件/普通虚函数目标的 thunk；只用于证明宿主是否真的分派到它。 */
	void SyntheticNativeTarget(UObject* Context, FFrame& Stack, RESULT_DECL)
	{
		(void)Context;
		(void)Stack;
		(void)Z_Param__Result;
		if (FParentCallProbe* Probe = ActiveParentCallProbe)
		{
			++Probe->NativeEventCalls;
		}
	}

	/**
	 * 在脚本父类上登记一个运行期原生 UFunction。
	 *
	 * 用合成目标而不是某个具体引擎事件，是为了让“原生蓝图事件允许”和“普通 C++
	 * 虚函数拒绝”只取决于本用例显式设置的标志位，不受引擎版本中某个事件是否标记为
	 * BlueprintNativeEvent 的影响。
	 */
	UFunction* AddSyntheticTarget(URsClass* Owner, const TCHAR* Name, EFunctionFlags Flags)
	{
		const FName FunctionName(Name);
		UFunction* Function = NewObject<UFunction>(Owner, FunctionName, RF_Public | RF_Transient);
		Function->FunctionFlags = Flags;
		// 与 CompileScriptClass 相同的顺序：先挂入字段链，再静态链接，最后登记查找表。
		Function->Next = Owner->Children;
		Owner->Children = Function;
		Function->StaticLink(true);
		Function->SetNativeFunc(&SyntheticNativeTarget);
		// 无参无返回：无参入口只允许这类目标。
		Function->NumParms = 0;
		Function->ParmsSize = 0;
		Owner->AddFunctionToFunctionMap(Function, FunctionName);
		return Function;
	}

	/** 用唯一短名注册可承载独立实例状态的脚本类；描述符借用本夹具的缓冲区。 */
	struct FParentCallClassFixture
	{
		FName Name;
		FTCHARToUTF8 ClassName;
		FTCHARToUTF8 BasePath;
		FRsScriptClassDescriptor Descriptor{};

		FParentCallClassFixture(const FString& BaseClassPath, FScriptInstanceFn Create, FScriptInstanceFn Destroy)
			: Name(*FString::Printf(TEXT("URsParentCall%s"), *FGuid::NewGuid().ToString(EGuidFormats::Digits)))
			, ClassName(*Name.ToString())
			, BasePath(*BaseClassPath)
		{
			Descriptor.AbiVersion = ScriptAbiVersion;
			Descriptor.Size = sizeof(Descriptor);
			Descriptor.ClassName = ClassName.Get();
			Descriptor.BaseClassPath = BasePath.Get();
			Descriptor.FeatureFlags = ScriptClassFeatures::DeclaredInstanceState;
			Descriptor.CreateInstance = Create;
			Descriptor.DestroyInstance = Destroy;
		}

		URsClass* Register(FRurealRuntimeHost& Host)
		{
			return Host.RegisterScriptClass(&Descriptor) ? Host.FindScriptClass(Name) : nullptr;
		}
	};
}

/**
 * 在一个有效 Rust 实例分派内验证父调用准入：
 * - 同名覆盖只能命中声明类上记录的 Super；
 * - 从声明类向上查找可以命中不同名的祖先事件；
 * - 静态、私有、每一种独立网络位、单播和多播委托、带参方法、缺失方法以及环境外
 *   调用全部拒绝；带参数方法只能走完整调用帧。
 */
bool FRsScriptParentCallAdmissionTest::RunTest(const FString& Parameters)
{
	(void)Parameters;
	FRurealRuntimeHost& Host = FRurealModule::Get().GetRuntimeHost();
	FParentCallProbe Probe;
	TGuardValue<FParentCallProbe*> Observe(ActiveParentCallProbe, &Probe);

	FParentCallClassFixture Base(UObject::StaticClass()->GetPathName(), &CreateParentLayer, &DestroyParentLayer);
	FRsScriptFunctionDescriptor BaseFunctions[3]{};
	BaseFunctions[0].Name = "ProbeState";
	BaseFunctions[0].Flags = static_cast<uint32>(EScriptFunctionFlags::Event);
	BaseFunctions[0].Invoke = &InvokeParentLayer;
	BaseFunctions[1].Name = "AncestorProbe";
	BaseFunctions[1].Flags = static_cast<uint32>(EScriptFunctionFlags::Event);
	BaseFunctions[1].Invoke = &InvokeParentLayer;
	FRsScriptParamDescriptor QueryDelta{};
	QueryDelta.Name = "Delta";
	QueryDelta.Kind = static_cast<uint32>(EScriptTypeKind::Int32);
	BaseFunctions[2].Name = "QueryParent";
	BaseFunctions[2].Flags = static_cast<uint32>(EScriptFunctionFlags::Callable);
	BaseFunctions[2].Params = &QueryDelta;
	BaseFunctions[2].ParamCount = 1;
	BaseFunctions[2].Invoke = &QueryParentLayer;
	Base.Descriptor.Functions = BaseFunctions;
	Base.Descriptor.FunctionCount = UE_ARRAY_COUNT(BaseFunctions);

	URsClass* const ParentClass = Base.Register(Host);
	if (!TestNotNull(TEXT("The parent script class registers"), ParentClass))
	{
		return false;
	}

	FParentCallClassFixture Child(ParentClass->GetPathName(), &CreateChildLayer, &DestroyChildLayer);
	FRsScriptFunctionDescriptor ChildFunction{};
	ChildFunction.Name = "ProbeState";
	ChildFunction.Flags = static_cast<uint32>(EScriptFunctionFlags::Event);
	ChildFunction.Invoke = &InvokeChildLayer;
	Child.Descriptor.Functions = &ChildFunction;
	Child.Descriptor.FunctionCount = 1;

	URsClass* const ChildClass = Child.Register(Host);
	if (!TestNotNull(TEXT("The direct script child registers"), ChildClass))
	{
		return false;
	}

	Probe.ParentMethod = Cast<URsFunction>(ParentClass->FindFunctionByName(TEXT("ProbeState"), EIncludeSuperFlag::ExcludeSuper));
	Probe.AncestorMethod = Cast<URsFunction>(ParentClass->FindFunctionByName(TEXT("AncestorProbe"), EIncludeSuperFlag::ExcludeSuper));
	Probe.ChildMethod = Cast<URsFunction>(ChildClass->FindFunctionByName(TEXT("ProbeState"), EIncludeSuperFlag::ExcludeSuper));
	if (!TestNotNull(TEXT("The parent declaration resolves"), Probe.ParentMethod)
		|| !TestNotNull(TEXT("The ancestor declaration resolves"), Probe.AncestorMethod)
		|| !TestNotNull(TEXT("The child override resolves"), Probe.ChildMethod)
		|| !TestTrue(TEXT("The child override records the actual Super"),
			Probe.ChildMethod->GetSuperFunction() == Probe.ParentMethod))
	{
		return false;
	}

	TStrongObjectPtr<UObject> Object(NewObject<UObject>(GetTransientPackage(), ChildClass));
	TStrongObjectPtr<UObject> Other(NewObject<UObject>(GetTransientPackage(), ParentClass));
	Probe.OtherObject = Other.Get();
	const uint64 Id = Rureal::Interop::MakeObjectId(Object.Get());
	Probe.OtherId = Rureal::Interop::MakeObjectId(Other.Get());
	// 受管构造函数通常已挂接；这里显式调用是幂等的，确保测试夹具不依赖构造细节。
	Host.OnScriptInstanceCreated(Object.Get());
	Host.OnScriptInstanceCreated(Other.Get());

	if (!TestTrue(TEXT("The full chain was published for the child instance"),
		Host.FindScriptObject(Id) == Object.Get() && Probe.ParentLayers.Contains(Id) && Probe.ChildLayers.Contains(Id))
		|| !TestEqual(TEXT("Both instances have their own parent state"), Probe.ParentLayers.Num(), 2)
		|| !TestEqual(TEXT("The child instance has its own child state"), Probe.ChildLayers.Num(), 1))
	{
		return false;
	}

	// 反例：环境外没有当前分派，也没有同接收者；父实例和 CDO 也不能借用子状态。
	TestFalse(TEXT("No ambient parent dispatch by object"),
		URsFunction::InvokeParent(Object.Get(), TEXT("ProbeState")));
	TestFalse(TEXT("No ambient parent dispatch by id"),
		URsFunction::InvokeParentById(Id, "ProbeState"));
	TestFalse(TEXT("A parent instance cannot receive the child override"),
		Host.CanDispatchScriptFunction(Probe.ChildMethod, Other.Get()));
	TestFalse(TEXT("A CDO cannot borrow parent state"),
		Host.CanDispatchScriptFunction(Probe.ParentMethod, ParentClass->GetDefaultObject()));

	const auto Dispatch = [&]()
	{
		Object->ProcessEvent(Probe.ChildMethod, nullptr);
	};

	// 正例：同名覆盖命中记录的那个 Super。
	{
		const int32 Before = Probe.ParentCalls;
		Probe.RequestedName = TEXT("ProbeState");
		Probe.bLastResult = false;
		Dispatch();
		TestTrue(TEXT("The same-name parent Rust event is dispatched"), Probe.bLastResult);
		TestEqual(TEXT("Exactly one parent invocation"), Probe.ParentCalls, Before + 1);
	}

	// 正例：从声明类向上查找不同名的祖先事件，不受同名覆盖规则影响。
	{
		const int32 Before = Probe.ParentCalls;
		const int32 AncestorBefore = Probe.AncestorCalls;
		Probe.RequestedName = TEXT("AncestorProbe");
		Probe.bLastResult = false;
		Dispatch();
		TestTrue(TEXT("A differently named ancestor Rust event is dispatched"), Probe.bLastResult);
		TestEqual(TEXT("The ancestor received the dispatch"), Probe.AncestorCalls, AncestorBefore + 1);
		TestEqual(TEXT("The ancestor invocation is counted once"), Probe.ParentCalls, Before + 1);
	}

	// 反例：同名但 Super 关系已失真时，不能借更远祖先或同名函数绕过。
	{
		UFunction* const OriginalSuper = Probe.ChildMethod->GetSuperFunction();
		Probe.ChildMethod->SetSuperStruct(nullptr);
		Probe.RequestedName = TEXT("ProbeState");
		Probe.bLastResult = true;
		Dispatch();
		TestFalse(TEXT("A same-name target must be the recorded Super"), Probe.bLastResult);
		Probe.ChildMethod->SetSuperStruct(OriginalSuper);
	}

	// 反例：带参方法必须走完整调用帧，不能从无参入口伪造。
	{
		Probe.RequestedName = TEXT("QueryParent");
		Probe.bLastResult = true;
		Dispatch();
		TestFalse(TEXT("A parameterized parent cannot use the frame-less entry"), Probe.bLastResult);
	}

	// 反例：不存在的父方法。
	{
		Probe.RequestedName = TEXT("MissingSuperMethod");
		Probe.bLastResult = true;
		Dispatch();
		TestFalse(TEXT("A missing parent is rejected"), Probe.bLastResult);
	}

	// 反例：静态、私有、每一种独立网络位、单播和多播委托目标。
	const EFunctionFlags RejectedFlags[] = {
		FUNC_Static,
		FUNC_Private,
		FUNC_Net,
		FUNC_NetServer,
		FUNC_NetClient,
		FUNC_NetMulticast,
		FUNC_NetReliable,
		FUNC_NetValidate,
		FUNC_NetRequest,
		FUNC_NetResponse,
		FUNC_Delegate,
		FUNC_MulticastDelegate,
	};
	for (const EFunctionFlags Flag : RejectedFlags)
	{
		TGuardValue<EFunctionFlags> Mutated(Probe.ParentMethod->FunctionFlags, Probe.ParentMethod->FunctionFlags | Flag);
		const int32 Before = Probe.ParentCalls;
		Probe.RequestedName = TEXT("ProbeState");
		Probe.bLastResult = true;
		Dispatch();
		TestFalse(*FString::Printf(TEXT("Target flag 0x%08x is rejected"), static_cast<uint32>(Flag)), Probe.bLastResult);
		TestEqual(TEXT("A rejected target never dispatches"), Probe.ParentCalls, Before);
	}

	TestTrue(TEXT("All wrong-id/null/foreign/missing requests were rejected"), Probe.bExtraRejectionsOk);
	TestFalse(TEXT("Every dispatch used the exact declaration identities"), Probe.bUnexpectedDispatch);
	TestEqual(TEXT("The parent recorded only the accepted call"),
		Host.GetFunctionInvokeCount(Base.Name, TEXT("ProbeState")), 1);
	TestEqual(TEXT("The differently named ancestor recorded only its accepted call"),
		Host.GetFunctionInvokeCount(Base.Name, TEXT("AncestorProbe")), 1);
	TestEqual(TEXT("The child override ran once per scenario"), Probe.ChildCalls,
		5 + static_cast<int32>(UE_ARRAY_COUNT(RejectedFlags)));

	Object.Reset();
	Other.Reset();
	CollectGarbage(GARBAGE_COLLECTION_KEEPFLAGS);
	return true;
}

/**
 * 原生蓝图事件准入：
 * - 无参无返回、原生且标记 BlueprintEvent 的已反射函数可以从父调用入口分派；
 * - 同一函数去掉 BlueprintEvent 后等价于普通 C++ 虚函数，必须拒绝。
 *
 * 两个目标都是本用例显式构造的 UFunction，因此不依赖引擎某个事件的当前标记。
 */
bool FRsScriptParentCallNativeEventTest::RunTest(const FString& Parameters)
{
	(void)Parameters;
	FRurealRuntimeHost& Host = FRurealModule::Get().GetRuntimeHost();
	FParentCallProbe Probe;
	TGuardValue<FParentCallProbe*> Observe(ActiveParentCallProbe, &Probe);

	FParentCallClassFixture Base(UObject::StaticClass()->GetPathName(), &CreateParentLayer, &DestroyParentLayer);
	FRsScriptFunctionDescriptor BaseFunction{};
	BaseFunction.Name = "DispatchProbe";
	BaseFunction.Flags = static_cast<uint32>(EScriptFunctionFlags::Event);
	BaseFunction.Invoke = &InvokeParentLayer;
	Base.Descriptor.Functions = &BaseFunction;
	Base.Descriptor.FunctionCount = 1;

	URsClass* const ParentClass = Base.Register(Host);
	if (!TestNotNull(TEXT("The native-event parent class registers"), ParentClass))
	{
		return false;
	}

	FParentCallClassFixture Child(ParentClass->GetPathName(), &CreateChildLayer, &DestroyChildLayer);
	FRsScriptFunctionDescriptor ChildFunction{};
	ChildFunction.Name = "DispatchProbe";
	ChildFunction.Flags = static_cast<uint32>(EScriptFunctionFlags::Event);
	ChildFunction.Invoke = &InvokeNativeDispatch;
	Child.Descriptor.Functions = &ChildFunction;
	Child.Descriptor.FunctionCount = 1;

	URsClass* const ChildClass = Child.Register(Host);
	if (!TestNotNull(TEXT("The native-event child class registers"), ChildClass))
	{
		return false;
	}

	Probe.ParentMethod = Cast<URsFunction>(ParentClass->FindFunctionByName(TEXT("DispatchProbe"), EIncludeSuperFlag::ExcludeSuper));
	Probe.ChildMethod = Cast<URsFunction>(ChildClass->FindFunctionByName(TEXT("DispatchProbe"), EIncludeSuperFlag::ExcludeSuper));
	if (!TestNotNull(TEXT("The native-event parent declaration resolves"), Probe.ParentMethod)
		|| !TestNotNull(TEXT("The native-event child override resolves"), Probe.ChildMethod)
		|| !TestTrue(TEXT("The child override records the actual Super"),
			Probe.ChildMethod->GetSuperFunction() == Probe.ParentMethod))
	{
		return false;
	}

	// 合成两个无参无返回的原生目标：一个标记为蓝图事件，一个只是普通虚函数。
	UFunction* const NativeEvent = AddSyntheticTarget(ParentClass, TEXT("NativeEventProbe"),
		FUNC_Native | FUNC_BlueprintEvent | FUNC_Event | FUNC_Public);
	UFunction* const OrdinaryVirtual = AddSyntheticTarget(ParentClass, TEXT("OrdinaryVirtualProbe"),
		FUNC_Native | FUNC_BlueprintCallable | FUNC_Public);
	if (!TestNotNull(TEXT("The synthetic native Blueprint event exists"), NativeEvent)
		|| !TestNotNull(TEXT("The synthetic ordinary virtual exists"), OrdinaryVirtual)
		|| !TestTrue(TEXT("The native target is a zero-argument native Blueprint event"),
			NativeEvent->HasAllFunctionFlags(FUNC_Native | FUNC_BlueprintEvent)
			&& NativeEvent->NumParms == 0 && NativeEvent->ParmsSize == 0)
		|| !TestTrue(TEXT("The ordinary virtual is native but not a Blueprint event"),
			OrdinaryVirtual->HasAllFunctionFlags(FUNC_Native)
			&& !OrdinaryVirtual->HasAnyFunctionFlags(FUNC_BlueprintEvent)
			&& OrdinaryVirtual->NumParms == 0 && OrdinaryVirtual->ParmsSize == 0))
	{
		return false;
	}

	TStrongObjectPtr<UObject> Object(NewObject<UObject>(GetTransientPackage(), ChildClass));
	const uint64 Id = Rureal::Interop::MakeObjectId(Object.Get());
	Host.OnScriptInstanceCreated(Object.Get());
	if (!TestTrue(TEXT("The native-event chain is published"),
		Host.FindScriptObject(Id) == Object.Get() && Probe.ParentLayers.Contains(Id) && Probe.ChildLayers.Contains(Id)))
	{
		return false;
	}

	const auto Dispatch = [&]()
	{
		Object->ProcessEvent(Probe.ChildMethod, nullptr);
	};

	// 正例：标记为原生蓝图事件的无参目标被接受，并实际进入原生 thunk。
	{
		const int32 Before = Probe.NativeEventCalls;
		Probe.RequestedName = TEXT("NativeEventProbe");
		Probe.bLastResult = false;
		Dispatch();
		TestTrue(TEXT("invoke_parent accepts the native Blueprint event"), Probe.bLastResult);
		TestEqual(TEXT("The native event thunk ran exactly once"), Probe.NativeEventCalls, Before + 1);
	}

	// 反例：同样的原生无参函数去掉 BlueprintEvent 后就是普通 C++ 虚函数，必须拒绝。
	{
		const int32 Before = Probe.NativeEventCalls;
		Probe.RequestedName = TEXT("OrdinaryVirtualProbe");
		Probe.bLastResult = true;
		Dispatch();
		TestFalse(TEXT("An ordinary C++ virtual is not a parent script target"), Probe.bLastResult);
		TestEqual(TEXT("The ordinary virtual thunk never ran"), Probe.NativeEventCalls, Before);
	}

	TestFalse(TEXT("Every dispatch used the exact declaration identities"), Probe.bUnexpectedDispatch);

	Object.Reset();
	CollectGarbage(GARBAGE_COLLECTION_KEEPFLAGS);
	return true;
}

#endif // WITH_DEV_AUTOMATION_TESTS

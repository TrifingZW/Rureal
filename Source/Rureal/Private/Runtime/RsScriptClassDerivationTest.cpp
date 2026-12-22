#include "Runtime/RsRuntimeHost.h"

#if WITH_DEV_AUTOMATION_TESTS

#include "Containers/StringConv.h"
#include "Engine/BlueprintGeneratedClass.h"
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
#include "UObject/Script.h"
#include "UObject/StrongObjectPtr.h"
#include "UObject/StructOnScope.h"
#include "UObject/UObjectGlobals.h"
#include "UObject/UnrealType.h"

IMPLEMENT_SIMPLE_AUTOMATION_TEST(FRsScriptClassDerivationRejectionTest,
	"Rureal.Runtime.ScriptClassDerivationRejections",
	EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

IMPLEMENT_SIMPLE_AUTOMATION_TEST(FRsScriptEventOverrideAdmissionTest,
	"Rureal.Runtime.ScriptEventOverrideAdmission",
	EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

IMPLEMENT_SIMPLE_AUTOMATION_TEST(FRsScriptClassParentDispatchTest,
	"Rureal.Runtime.ScriptClassParentDispatch",
	EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

IMPLEMENT_SIMPLE_AUTOMATION_TEST(FRsScriptInheritanceLifecycleTest,
	"Rureal.Runtime.ScriptInheritanceLifecycle",
	EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

IMPLEMENT_SIMPLE_AUTOMATION_TEST(FRsScriptClassAbstractFlagsTest,
	"Rureal.Runtime.ScriptClassAbstractFlags",
	EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

namespace
{
	using namespace Rureal::Interop;

	// 抽象层与具体层的实例回调用空实现：本用例只核对类 flags、真实派生与生成路径。
	void CreateAbstractChain(uint64) {}
	void DestroyAbstractChain(uint64) {}

	/** 用两种不兼容的存储模拟两个 DLL 持有的声明，不把派生指针当作父类型。 */
	struct FRsInheritanceProbe
	{
		// 其它测试的 UObject 可能在本次 CollectGarbage 才被回收。
		TSet<uint64> ObservedIds;
		TMap<uint64, int32> Parents;
		TMap<uint64, FString> Children;
		TArray<int32> Events;
		URsFunction* ParentMethod = nullptr;
		URsFunction* ChildMethod = nullptr;
		bool bFailChild = false;
		bool bCancelDuringCreate = false;
		bool bParentSucceeded = false;
		bool bUnexpectedDispatch = false;
	};

	// 测试结束后类仍可能被编辑器引用；回调不得保存栈内夹具的悬空地址。
	FRsInheritanceProbe* ActiveInheritanceProbe = nullptr;

	void CreateRsParent(uint64 Id)
	{
		if (FRsInheritanceProbe* Probe = ActiveInheritanceProbe)
		{
			Probe->ObservedIds.Add(Id);
			Probe->Parents.Add(Id, 10);
			Probe->Events.Add(1);
			// 同一对象的重复构造通知必须被挡在未提交的事务之外。
			FRurealRuntimeHost& Host = FRurealModule::Get().GetRuntimeHost();
			if (UObject* Object = Host.ResolveObjectId(Id))
			{
				Probe->bUnexpectedDispatch |= Host.FindScriptObject(Id) != nullptr;
				static bool bReentering = false;
				if (!bReentering)
				{
					TGuardValue<bool> Reenter(bReentering, true);
					Host.OnScriptInstanceCreated(Object);
				}
			}
		}
	}

	void CreateRsChild(uint64 Id)
	{
		if (FRsInheritanceProbe* Probe = ActiveInheritanceProbe)
		{
			Probe->Events.Add(2);
			Probe->Children.Add(Id, TEXT("child"));
			if (Probe->bCancelDuringCreate)
			{
				if (UObject* Receiver = FRurealModule::Get().GetRuntimeHost().ResolveObjectId(Id))
				{
					FRsScriptInstanceTracker Tracker(FRurealModule::Get().GetRuntimeHost());
					Tracker.NotifyUObjectDeleted(Receiver, Receiver->GetUniqueID());
					Tracker.NotifyUObjectDeleted(Receiver, Receiver->GetUniqueID());
				}
			}
			if (Probe->bFailChild)
			{
				Rureal::Internal::HostErrorCallback("inheritance", "deliberate child construction failure",
					static_cast<int32>(EResult::Panic));
			}
		}
	}

	void DestroyRsChild(uint64 Id)
	{
		if (FRsInheritanceProbe* Probe = ActiveInheritanceProbe; Probe != nullptr && Probe->ObservedIds.Contains(Id))
		{
			Probe->bUnexpectedDispatch |= !Probe->Parents.Contains(Id) || Probe->Children.Remove(Id) != 1;
			Probe->Events.Add(-2);
		}
	}

	void DestroyRsParent(uint64 Id)
	{
		if (FRsInheritanceProbe* Probe = ActiveInheritanceProbe; Probe != nullptr && Probe->ObservedIds.Contains(Id))
		{
			Probe->bUnexpectedDispatch |= Probe->Children.Contains(Id) || Probe->Parents.Remove(Id) != 1;
			Probe->Events.Add(-1);
		}
	}

	int32 InvokeRsParent(uint64 Id, const FRsScriptCallContext* Context)
	{
		FRsInheritanceProbe* Probe = ActiveInheritanceProbe;
		if (Probe == nullptr || Context == nullptr || !Probe->Parents.Contains(Id))
		{
			return 1;
		}
		Probe->bUnexpectedDispatch |= Context->Function != Probe->ParentMethod || Context->Reserved != 0;
		++Probe->Parents.FindChecked(Id);
		return 0;
	}

	int32 QueryRsParent(uint64 Id, const FRsScriptCallContext* Context)
	{
		const FRsInheritanceProbe* Probe = ActiveInheritanceProbe;
		if (Probe == nullptr || Context == nullptr || Context->Params == nullptr || Context->ParamOffsets == nullptr
			|| Context->ReturnAddress == nullptr || !Probe->Parents.Contains(Id))
		{
			return 1;
		}
		const int32 Delta = *reinterpret_cast<const int32*>(Context->Params + Context->ParamOffsets[0]);
		*reinterpret_cast<int32*>(Context->ReturnAddress) = Probe->Parents.FindChecked(Id) + Delta;
		return 0;
	}

	int32 InvokeRsChild(uint64 Id, const FRsScriptCallContext* Context)
	{
		FRsInheritanceProbe* Probe = ActiveInheritanceProbe;
		if (Probe == nullptr || Context == nullptr || !Probe->Children.Contains(Id))
		{
			return 1;
		}
		Probe->bUnexpectedDispatch |= Context->Function != Probe->ChildMethod;
		FString& Child = Probe->Children.FindChecked(Id);
		if (Child != TEXT("child"))
		{
			Probe->bUnexpectedDispatch = true; // 不让错误的 Super 查找无限递归。
			return 0;
		}
		Child.AppendChar(TEXT('!'));
		Probe->bParentSucceeded = URsFunction::InvokeParentById(Id, "ProbeState");
		Probe->bUnexpectedDispatch |= URsFunction::InvokeParentById(Id, "MissingSuperMethod")
			|| URsFunction::InvokeParentById(static_cast<uint32>(Id), "ProbeState")
			|| URsFunction::InvokeParentById(Id, nullptr)
			|| URsFunction::InvokeParentById(Id, "QueryParent"); // 不能用无参入口伪造调用帧。
		return 0;
	}

	struct FRsDerivationClassFixture
	{
		FName Name;
		FTCHARToUTF8 ClassName;
		FTCHARToUTF8 BasePath;
		FRsScriptClassDescriptor Descriptor{};
		FRsScriptFunctionDescriptor Function{};

		FRsDerivationClassFixture(UClass* Base, bool bParent = false)
			: Name(*FString::Printf(TEXT("URsInheritance%s"), *FGuid::NewGuid().ToString(EGuidFormats::Digits)))
			, ClassName(*Name.ToString())
			, BasePath(*Base->GetPathName())
		{
			Descriptor.AbiVersion = ScriptAbiVersion;
			Descriptor.Size = sizeof(Descriptor);
			Descriptor.ClassName = ClassName.Get();
			Descriptor.BaseClassPath = BasePath.Get();
			Descriptor.ModuleName = "RsDerivationTestModule";
			Descriptor.FeatureFlags = ScriptClassFeatures::DeclaredInstanceState;
			Descriptor.CreateInstance = bParent ? &CreateRsParent : &CreateRsChild;
			Descriptor.DestroyInstance = bParent ? &DestroyRsParent : &DestroyRsChild;
			Function.Name = "ProbeState";
			Function.Flags = static_cast<uint32>(EScriptFunctionFlags::Event);
			Function.Invoke = bParent ? &InvokeRsParent : &InvokeRsChild;
			Descriptor.Functions = &Function;
			Descriptor.FunctionCount = 1;
		}

		URsClass* Register(FRurealRuntimeHost& Host)
		{
			return Host.RegisterScriptClass(&Descriptor) ? Host.FindScriptClass(Name) : nullptr;
		}
	};
}

bool FRsScriptClassDerivationRejectionTest::RunTest(const FString& Parameters)
{
	using namespace Rureal::Interop;
	FRurealRuntimeHost& Host = FRurealModule::Get().GetRuntimeHost();
	FRsDerivationClassFixture Base(UObject::StaticClass(), true);
	constexpr uint32 Event = static_cast<uint32>(EScriptFunctionFlags::Event);
	constexpr uint32 Server = static_cast<uint32>(EScriptFunctionFlags::Server);
	FRsScriptFunctionDescriptor Methods[] = {Base.Function, Base.Function, Base.Function};
	Methods[1].Name = "LocalMethod";
	Methods[1].Flags = static_cast<uint32>(EScriptFunctionFlags::Callable);
	Methods[2].Name = "ServerProbe";
	Methods[2].Flags = Server;
	Base.Descriptor.Functions = Methods;
	Base.Descriptor.FunctionCount = UE_ARRAY_COUNT(Methods);
	Rureal::Interop::FRsScriptPropertyDescriptor Field{};
	Field.Name = "ParentValue";
	Field.Kind = static_cast<uint32>(Rureal::Interop::EScriptTypeKind::Int32);
	Base.Descriptor.Properties = &Field;
	Base.Descriptor.PropertyCount = 1;
	// 不带 _C 的生成包路径在父类登记前不可用；失败不能占用子类名称。
	FRsDerivationClassFixture Child(UObject::StaticClass());
	FTCHARToUTF8 ParentPath(*(Rureal::Internal::GetScriptPackage()->GetName() + TEXT(".") + Base.Name.ToString()));
	Child.Descriptor.BaseClassPath = ParentPath.Get();
	AddExpectedError(TEXT("base class not found:"), EAutomationExpectedErrorFlags::Contains, 1);
	TestFalse(TEXT("The parent must register first"), Host.RegisterScriptClass(&Child.Descriptor));
	TestNull(TEXT("An unresolved base does not publish a child"), Host.FindScriptClass(Child.Name));
	URsClass* Parent = Base.Register(Host);
	if (!TestNotNull(TEXT("Publish a capable parent"), Parent))
	{
		return false;
	}

	AddExpectedError(TEXT("canonical registered parent"), EAutomationExpectedErrorFlags::Contains, 5);
	AddExpectedError(TEXT("callbacks must be provided together"), EAutomationExpectedErrorFlags::Contains, 1);
	AddExpectedError(TEXT("declaring-class state requires instance callbacks"), EAutomationExpectedErrorFlags::Contains, 1);
	AddExpectedError(TEXT("found through base"), EAutomationExpectedErrorFlags::Contains, 1);
	AddExpectedError(TEXT("cannot shadow an inherited function"), EAutomationExpectedErrorFlags::Contains, 6);
	AddExpectedError(TEXT("cannot override '"), EAutomationExpectedErrorFlags::Contains, 1);
	AddExpectedError(TEXT("declares more parameters than its parent"), EAutomationExpectedErrorFlags::Contains, 1);
	AddExpectedError(TEXT("shadows an inherited property"), EAutomationExpectedErrorFlags::Contains, 2);
	AddExpectedError(TEXT("shadows an inherited function"), EAutomationExpectedErrorFlags::Contains, 1);
	const auto RejectBeforeConstruction = [&](const TCHAR* Reason)
	{
		TestFalse(Reason, Host.RegisterScriptClass(&Child.Descriptor));
		TestNull(TEXT("No child registration leaked"), Host.FindScriptClass(Child.Name));
		TestNull(TEXT("No child UClass leaked"), FindObject<URsClass>(Rureal::Internal::GetScriptPackage(),
			*(Child.Name.ToString() + TEXT("_C"))));
	};
	{
		// 有同名脚本标识和可解析的 UObject 路径，不代表宿主已登记这个类。
		TStrongObjectPtr<URsClass> Unregistered(NewObject<URsClass>(GetTransientPackage(), NAME_None, RF_Transient));
		Unregistered->SetScriptClassName(Base.Name);
		Unregistered->SetSuperStruct(UObject::StaticClass());
		FTCHARToUTF8 Path(*Unregistered->GetPathName());
		TGuardValue<const ANSICHAR*> Override(Child.Descriptor.BaseClassPath, Path.Get());
		RejectBeforeConstruction(TEXT("A lookalike is not the registered parent"));
	}
	// 旧分片即使带有模块信息和成对回调，也没有按声明分层的状态。
	for (const uint64 Features : {uint64{0}, ScriptClassFeatures::ModuleInfo})
	{
		TGuardValue<uint64> Legacy(Child.Descriptor.FeatureFlags, Features);
		RejectBeforeConstruction(TEXT("A legacy child cannot join a script chain"));
	}
	{
		TGuardValue<Rureal::Interop::FScriptInstanceFn> Missing(Child.Descriptor.DestroyInstance, nullptr);
		RejectBeforeConstruction(TEXT("callbacks must be provided together"));
		TGuardValue<Rureal::Interop::FScriptInstanceFn> MissingCreate(Child.Descriptor.CreateInstance, nullptr);
		RejectBeforeConstruction(TEXT("declaring-class state requires instance callbacks"));
	}
	for (const uint64 Features : {uint64{0}, ScriptClassFeatures::ModuleInfo})
	{
		FRsDerivationClassFixture Legacy(UObject::StaticClass(), true);
		Legacy.Descriptor.FeatureFlags = Features;
		URsClass* LegacyBase = Legacy.Register(Host);
		if (!TestNotNull(TEXT("Standalone legacy classes remain supported"), LegacyBase))
		{
			return false;
		}
		FTCHARToUTF8 Path(*LegacyBase->GetPathName());
		TGuardValue<const ANSICHAR*> Override(Child.Descriptor.BaseClassPath, Path.Get());
		RejectBeforeConstruction(TEXT("canonical registered parent"));
	}
	{
		UBlueprintGeneratedClass* Intermediary = NewObject<UBlueprintGeneratedClass>(
			GetTransientPackage(), NAME_None, RF_Public | RF_Transient);
		Intermediary->SetSuperStruct(Parent);
		FTCHARToUTF8 Path(*Intermediary->GetPathName());
		TGuardValue<const ANSICHAR*> Override(Child.Descriptor.BaseClassPath, Path.Get());
		RejectBeforeConstruction(TEXT("found through base"));
	}
	URsClass* RegisteredChild = Child.Register(Host);
	if (!TestTrue(TEXT("The rejected name can be reused with the exact registered parent"),
		RegisteredChild != nullptr && RegisteredChild->GetSuperClass() == Parent))
	{
		return false;
	}
	const UFunction* Rpc = Parent->FindFunctionByName(TEXT("ServerProbe"), EIncludeSuperFlag::ExcludeSuper);
	TestTrue(TEXT("An inherited RPC keeps its original network declaration"),
		Rpc != nullptr && Rpc->HasAllFunctionFlags(FUNC_Net | FUNC_NetServer)
		&& RegisteredChild->FindFunctionByName(TEXT("ServerProbe")) == Rpc);

	const auto RejectFunction = [&](const TCHAR* Reason, const ANSICHAR* Name, uint32 Flags)
	{
		FRsDerivationClassFixture Shadow(RegisteredChild);
		Shadow.Function.Name = Name;
		Shadow.Function.Flags = Flags;
		TestFalse(Reason, Host.RegisterScriptClass(&Shadow.Descriptor));
		TestNull(TEXT("A rejected method is never published"), Host.FindScriptClass(Shadow.Name));
	};
	RejectFunction(TEXT("A non-event cannot hide the parent by case"), "pRoBeStAtE", 0);
	RejectFunction(TEXT("An ordinary function cannot hide an ancestor"), "lOcAlMeThOd", 0);
	RejectFunction(TEXT("An event cannot promote an ordinary function"), "LocalMethod", Event);
	RejectFunction(TEXT("A method cannot hide a field"), "pArEnTvAlUe", Event);
	RejectFunction(TEXT("An RPC cannot become a local event"), "sErVeRpRoBe", Event);
	RejectFunction(TEXT("Repeating the RPC mode does not permit an override"), "ServerProbe", Server);
	RejectFunction(TEXT("A local event cannot become an RPC"), "ProbeState", Event | Server);
	RejectFunction(TEXT("An override cannot introduce reliability alone"), "ProbeState",
		Event | static_cast<uint32>(EScriptFunctionFlags::Reliable));
	FRsDerivationClassFixture WrongSignature(Parent);
	Rureal::Interop::FRsScriptParamDescriptor Param{};
	Param.Name = "Extra";
	Param.Kind = static_cast<uint32>(Rureal::Interop::EScriptTypeKind::Int32);
	WrongSignature.Function.ParamCount = 1;
	WrongSignature.Function.Params = &Param;
	TestNull(TEXT("A different signature cannot override the parent"), WrongSignature.Register(Host));
	FRsDerivationClassFixture HiddenField(Parent);
	Field.Name = "pArEnTvAlUe";
	HiddenField.Descriptor.Properties = &Field;
	HiddenField.Descriptor.PropertyCount = 1;
	TestNull(TEXT("An inherited field cannot be hidden from its declaring thunk"), HiddenField.Register(Host));
	FRsDerivationClassFixture HiddenMethod(RegisteredChild);
	Field.Name = "lOcAlMeThOd";
	HiddenMethod.Descriptor.Properties = &Field;
	HiddenMethod.Descriptor.PropertyCount = 1;
	TestNull(TEXT("A field cannot hide an inherited method"), HiddenMethod.Register(Host));
	TestTrue(TEXT("The parent registration is unchanged"), Host.FindScriptClass(Base.Name) == Parent);
	return true;
}

bool FRsScriptEventOverrideAdmissionTest::RunTest(const FString& Parameters)
{
	using namespace Rureal::Interop;
	FRurealRuntimeHost& Host = FRurealModule::Get().GetRuntimeHost();
	constexpr uint32 Out = static_cast<uint32>(EScriptParamFlags::Out);
	FRsScriptParamDescriptor Slots[2]{};
	Slots[0].Name = "Delta";
	Slots[0].Kind = static_cast<uint32>(EScriptTypeKind::Int32);
	Slots[0].Flags = Out | static_cast<uint32>(EScriptParamFlags::Reference);
	Slots[1].Name = "ReturnValue";
	Slots[1].Kind = Slots[0].Kind;
	Slots[1].Flags = static_cast<uint32>(EScriptParamFlags::Return);
	FRsDerivationClassFixture Base(UObject::StaticClass(), true);
	Base.Function.Name = "ComputeState";
	Base.Function.Params = Slots;
	Base.Function.ParamCount = UE_ARRAY_COUNT(Slots);
	Base.Function.Invoke = &QueryRsParent;
	URsClass* Parent = Base.Register(Host);
	UFunction* Original = Parent != nullptr ? Parent->FindFunctionByName(TEXT("ComputeState")) : nullptr;
	if (!TestNotNull(TEXT("An event with an inout and a return slot registers"), Original))
	{
		return false;
	}

	// Rust 参数名可以不同；传给 ProcessEvent 的帧仍由父声明的槽位决定。
#if WITH_METADATA
	Original->SetMetaData(TEXT("DisplayName"), TEXT("Compute State"));
	Original->SetMetaData(TEXT("ProbeMetadata"), TEXT("inherited"));
#endif
	FRsScriptParamDescriptor OverrideSlots[] = {Slots[0], Slots[1]};
	OverrideSlots[0].Name = "RustDelta";
	OverrideSlots[1].Name = "RustResult";
	const auto RegisterOverride = [&](URsClass* SuperClass, uint32 ExtraFlags = 0)
	{
		FRsDerivationClassFixture Derived(SuperClass);
		Derived.Function.Name = Base.Function.Name;
		Derived.Function.Params = OverrideSlots;
		Derived.Function.ParamCount = UE_ARRAY_COUNT(OverrideSlots);
		Derived.Function.Flags |= ExtraFlags;
		return Derived.Register(Host);
	};
	AddExpectedError(TEXT("does not match parent slot"), EAutomationExpectedErrorFlags::Contains, 3);
	AddExpectedError(TEXT("cannot override '"), EAutomationExpectedErrorFlags::Contains, 4);
	{
		TGuardValue<uint32> WrongType(OverrideSlots[0].Kind, static_cast<uint32>(EScriptTypeKind::Float));
		TestNull(TEXT("Equal width does not imply equal type"), RegisterOverride(Parent));
	}
	{
		TGuardValue<uint32> WrongDirection(OverrideSlots[0].Flags, Out);
		TestNull(TEXT("An output cannot replace an inout"), RegisterOverride(Parent));
	}
	{
		TGuardValue<uint32> WrongReturn(OverrideSlots[1].Flags, 0);
		TestNull(TEXT("An input cannot replace the return slot"), RegisterOverride(Parent));
	}
	TestNull(TEXT("A static function cannot override an instance event"),
		RegisterOverride(Parent, static_cast<uint32>(EScriptFunctionFlags::Static)));
	{
		TGuardValue<EFunctionFlags> Final(Original->FunctionFlags, Original->FunctionFlags | FUNC_Final);
		TestNull(TEXT("A final event cannot be overridden"), RegisterOverride(Parent));
	}

	{
		TGuardValue<EFunctionFlags> Private(Original->FunctionFlags, (Original->FunctionFlags & ~FUNC_Public) | FUNC_Private);
		TestNull(TEXT("A private event cannot be overridden"), RegisterOverride(Parent));
	}
	{
		TGuardValue<EFunctionFlags> Delegate(Original->FunctionFlags, Original->FunctionFlags | FUNC_Delegate);
		TestNull(TEXT("A delegate signature is not an overridable event"), RegisterOverride(Parent));
	}

	// 类必须直接继承已登记的原类；事件的 Super 则应跳过没有声明该方法的层。
	FRsDerivationClassFixture Intermediate(Parent);
	Intermediate.Descriptor.BaseClassPath = Base.ClassName.Get();
	Intermediate.Descriptor.Functions = nullptr;
	Intermediate.Descriptor.FunctionCount = 0;
	URsClass* Middle = Intermediate.Register(Host);
	if (!TestTrue(TEXT("A registered short name resolves to the original class"),
		Middle != nullptr && Middle->GetSuperClass() == Parent))
	{
		return false;
	}
	URsClass* Child = RegisterOverride(Middle);
	UFunction* Override = Child != nullptr
		? Child->FindFunctionByName(Original->GetFName(), EIncludeSuperFlag::ExcludeSuper) : nullptr;
	if (!TestTrue(TEXT("Renamed slots preserve the reflected frame and exact Super"),
		Override != nullptr && Override->GetOwnerClass() == Child && Override->GetSuperFunction() == Original
		&& URsFunction::MatchesReflectedSignature(Original, Override)))
	{
		return false;
	}
#if WITH_METADATA
	TestEqual(TEXT("An override inherits the parent display name"),
		Override->GetMetaData(TEXT("DisplayName")), FString(TEXT("Compute State")));
	TestEqual(TEXT("An override inherits other parent metadata"),
		Override->GetMetaData(TEXT("ProbeMetadata")), FString(TEXT("inherited")));
#endif
	const FIntProperty* Delta = FindFProperty<FIntProperty>(Override, TEXT("Delta"));
	TestTrue(TEXT("The override owns the cloned inout and return slots"),
		Delta != nullptr && Delta->GetOwnerStruct() == Override && Delta->HasAllPropertyFlags(CPF_OutParm | CPF_ReferenceParm)
		&& Override->GetReturnProperty() != nullptr && Override->GetReturnProperty()->GetFName() == TEXT("ReturnValue"));
	URsClass* Leaf = RegisterOverride(Child);
	UFunction* LeafMethod = Leaf != nullptr
		? Leaf->FindFunctionByName(Original->GetFName(), EIncludeSuperFlag::ExcludeSuper) : nullptr;
	if (!TestTrue(TEXT("An identical grandparent signature cannot bypass the nearest override"),
		LeafMethod != nullptr && LeafMethod->GetSuperFunction() == Override))
	{
		return false;
	}
	// 模拟重实例化后仍指向祖父声明的旧链接。签名相同，不能据此放行。
	AddExpectedError(TEXT("invalid parent Super link"), EAutomationExpectedErrorFlags::Contains, 1);
	LeafMethod->SetSuperStruct(Original);
	TestNull(TEXT("A stale Super cannot anchor another override"), RegisterOverride(Leaf));
	LeafMethod->SetSuperStruct(Override);

#if WITH_METADATA
	FRsDerivationClassFixture NativeEvent(AActor::StaticClass(), true);
	NativeEvent.Function.Name = "ReceiveBeginPlay";
	URsClass* NativeEventClass = NativeEvent.Register(Host);
	UFunction* NativeBeginPlay = NativeEventClass != nullptr
		? NativeEventClass->FindFunctionByName(TEXT("ReceiveBeginPlay"), EIncludeSuperFlag::ExcludeSuper) : nullptr;
	TestTrue(TEXT("An engine event override keeps the BeginPlay display name"),
		NativeBeginPlay != nullptr
		&& NativeBeginPlay->GetSuperFunction() == AActor::StaticClass()->FindFunctionByName(TEXT("ReceiveBeginPlay"))
		&& NativeBeginPlay->GetDisplayNameText().ToString() == TEXT("BeginPlay"));
#endif
	return true;
}

bool FRsScriptClassParentDispatchTest::RunTest(const FString& Parameters)
{
	FRurealRuntimeHost& Host = FRurealModule::Get().GetRuntimeHost();
	FRsInheritanceProbe Probe;
	TGuardValue<FRsInheritanceProbe*> Observe(ActiveInheritanceProbe, &Probe);
#if WITH_EDITOR
	TGuardValue<bool> AllowScriptExecution(GAllowActorScriptExecutionInEditor, true);
#endif
	FRsDerivationClassFixture Base(UObject::StaticClass(), true);
	const FString MessageName = TEXT("IRsInheritance") + FGuid::NewGuid().ToString(EGuidFormats::Digits);
	FTCHARToUTF8 MessageUtf8(*MessageName);
	FTCHARToUTF8 MessagePath(*(TEXT("/Script/RurealGenerated.") + MessageName));
	Rureal::Interop::FRsScriptInterfaceDescriptor Message{};
	Message.AbiVersion = Rureal::Interop::ScriptTypeAbiVersion;
	Message.Size = sizeof(Message);
	Message.Name = MessageUtf8.Get();
	Message.Path = MessagePath.Get();
	Message.Functions = &Base.Function;
	Message.FunctionCount = 1;
	if (!TestTrue(TEXT("The reflected interface signature registers"), Host.RegisterScriptInterface(&Message)))
	{
		return false;
	}
	const ANSICHAR* Interfaces[] = {Message.Name};
	FRsDerivationClassFixture MissingMethod(UObject::StaticClass(), true);
	MissingMethod.Descriptor.Interfaces = Interfaces;
	MissingMethod.Descriptor.InterfaceCount = 1;
	MissingMethod.Function.Name = "NotTheInterfaceMethod";
	AddExpectedError(TEXT("missing or incompatible interface message"), EAutomationExpectedErrorFlags::Contains, 1);
	TestNull(TEXT("Interface without its message implementation is rejected"), MissingMethod.Register(Host));
	Base.Descriptor.Interfaces = Interfaces;
	Base.Descriptor.InterfaceCount = 1;
	Rureal::Interop::FRsScriptParamDescriptor QuerySlots[2]{};
	QuerySlots[0].Name = "Delta";
	QuerySlots[0].Kind = static_cast<uint32>(Rureal::Interop::EScriptTypeKind::Int32);
	QuerySlots[1].Name = "ReturnValue";
	QuerySlots[1].Kind = QuerySlots[0].Kind;
	QuerySlots[1].Flags = static_cast<uint32>(Rureal::Interop::EScriptParamFlags::Return);
	Rureal::Interop::FRsScriptFunctionDescriptor Methods[2] = {Base.Function, {}};
	Methods[1].Name = "QueryParent";
	Methods[1].Params = QuerySlots;
	Methods[1].ParamCount = UE_ARRAY_COUNT(QuerySlots);
	Methods[1].Invoke = &QueryRsParent;
	Base.Descriptor.Functions = Methods;
	Base.Descriptor.FunctionCount = UE_ARRAY_COUNT(Methods);
	URsClass* Parent = Base.Register(Host);
	if (!TestNotNull(TEXT("Parent registered"), Parent))
	{
		return false;
	}
	FRsDerivationClassFixture Derived(Parent);
	URsClass* Child = Derived.Register(Host);
	if (!TestNotNull(TEXT("Direct script child registered"), Child))
	{
		return false;
	}
	FRsDerivationClassFixture Third(Child);
	Third.Descriptor.Functions = nullptr;
	Third.Descriptor.FunctionCount = 0;
	Third.Descriptor.CreateInstance = [](uint64 Id)
	{
		if (FRsInheritanceProbe* Active = ActiveInheritanceProbe)
		{
			Active->bUnexpectedDispatch |= !Active->Children.Contains(Id);
			Active->Events.Add(3);
		}
	};
	Third.Descriptor.DestroyInstance = [](uint64 Id)
	{
		if (FRsInheritanceProbe* Active = ActiveInheritanceProbe; Active != nullptr && Active->ObservedIds.Contains(Id))
		{
			Active->Events.Add(-3);
		}
	};
	URsClass* Leaf = Third.Register(Host);
	if (!TestNotNull(TEXT("Concrete grandchild registered"), Leaf))
	{
		return false;
	}
	FRsCompiledScriptClass* LeafDeclaration = Host.ResolveScriptDeclarationChain(Leaf);
	FRsCompiledScriptClass* RootDeclaration = Host.ResolveScriptDeclarationChain(Parent);
	if (!TestNotNull(TEXT("Registered leaf declaration"), LeafDeclaration)
		|| !TestNotNull(TEXT("Registered root declaration"), RootDeclaration))
	{
		return false;
	}
	AddExpectedError(TEXT("canonical registered parent"), EAutomationExpectedErrorFlags::Contains, 2);
	{
		TStrongObjectPtr<UBlueprintGeneratedClass> BlueprintLeaf(NewObject<UBlueprintGeneratedClass>(
			GetTransientPackage(), NAME_None, RF_Transient));
		BlueprintLeaf->SetSuperStruct(Leaf);
		TestTrue(TEXT("A Blueprint descendant adds no Rust state"),
			Host.ResolveScriptDeclarationChain(BlueprintLeaf.Get()) == LeafDeclaration);
	}
	{
		// 第三层没有本地方法，可直接按 PIE 路径映射，而不伪造 Rust 函数绑定。
		TStrongObjectPtr<URsClass> Copy(NewObject<URsClass>(GetTransientPackage(), NAME_None, RF_Transient));
		Copy->SetScriptClassName(Third.Name);
		Copy->SetSuperStruct(Child);
		Host.MapDuplicatedScriptClass(Copy.Get(), Leaf);
		TestTrue(TEXT("A mapped copy resolves for dispatch"), Host.ResolveScriptDeclarationChain(Copy.Get()) == LeafDeclaration);
		FRsDerivationClassFixture FromCopy(Copy.Get());
		TestFalse(TEXT("A mapped copy cannot declare a new script base"), Host.RegisterScriptClass(&FromCopy.Descriptor));
		TestNull(TEXT("No declaration was published against the copy"), Host.FindScriptClass(FromCopy.Name));
		Host.OnScriptInstanceDeleted(Rureal::Interop::MakeObjectId(Copy.Get()));
	}
	{
		// 即使直接父类支持独立状态，失去该能力的祖先也不能被跳过。
		TGuardValue<uint64> LegacyRoot(RootDeclaration->FeatureFlags, Rureal::Interop::ScriptClassFeatures::ModuleInfo);
		FRsDerivationClassFixture FromLeaf(Leaf);
		TestFalse(TEXT("Every declaring layer needs its own state bit"), Host.RegisterScriptClass(&FromLeaf.Descriptor));
		TestNull(TEXT("The incomplete chain was not extended"), Host.FindScriptClass(FromLeaf.Name));
	}
	Probe.ParentMethod = Cast<URsFunction>(Parent->FindFunctionByName(TEXT("ProbeState")));
	Probe.ChildMethod = Cast<URsFunction>(Leaf->FindFunctionByName(TEXT("ProbeState")));
	if (!TestNotNull(TEXT("Parent declaration resolves"), Probe.ParentMethod)
		|| !TestNotNull(TEXT("Inherited override resolves"), Probe.ChildMethod)
		|| !TestTrue(TEXT("The inherited override has the exact declaration and super"),
			Probe.ChildMethod->GetOwnerClass() == Child && Probe.ChildMethod->GetSuperFunction() == Probe.ParentMethod))
	{
		return false;
	}
	TestTrue(TEXT("CDOs do not allocate Rust values"), Probe.Events.IsEmpty());
	TestFalse(TEXT("CDOs cannot borrow parent state"), Host.CanDispatchScriptFunction(Probe.ParentMethod, Leaf->GetDefaultObject()));

	TStrongObjectPtr<UObject> Object(NewObject<UObject>(GetTransientPackage(), Leaf));
	TStrongObjectPtr<UObject> Other(NewObject<UObject>(GetTransientPackage(), Parent));
	const uint64 Id = Rureal::Interop::MakeObjectId(Object.Get());
	const uint64 OtherId = Rureal::Interop::MakeObjectId(Other.Get());
	Host.OnScriptInstanceCreated(Object.Get());
	if (!TestTrue(TEXT("Root-first, once per declaration, with independent objects"), Probe.Events == TArray<int32>{1, 2, 3, 1})
		|| !TestTrue(TEXT("The object is committed only once"), Host.FindScriptObject(Id) == Object.Get()))
	{
		return false;
	}
	TestFalse(TEXT("A parent instance cannot receive its child override"), Host.CanDispatchScriptFunction(Probe.ChildMethod, Other.Get()));
	TestFalse(TEXT("No ambient declaration outside a dispatch"), URsFunction::InvokeParent(Object.Get(), TEXT("ProbeState")));
	UClass* Interface = Host.FindScriptInterface(FName(*MessageName));
	UFunction* MessageFunction = Interface != nullptr ? Interface->FindFunctionByName(TEXT("ProbeState")) : nullptr;
	if (!TestTrue(TEXT("The leaf inherits an actual UE interface without a native subobject"),
		MessageFunction != nullptr && Leaf->ImplementsInterface(Interface)
		&& Parent->Interfaces.ContainsByPredicate([Interface](const FImplementedInterface& Entry)
		{
			return Entry.Class == Interface && Entry.bImplementedByK2;
		})))
	{
		return false;
	}
	UFunction* Implementation = Object->FindFunction(MessageFunction->GetFName());
	if (!TestTrue(TEXT("The UE interface resolves to the inherited override"), Implementation == Probe.ChildMethod))
	{
		return false;
	}
	Object->ProcessEvent(Implementation, nullptr);
	TestTrue(TEXT("Nested Super advanced from the middle declaration, not from the leaf"), Probe.bParentSucceeded);
	TestEqual(TEXT("Parent updated its own state"), Probe.Parents.FindRef(Id), 11);
	TestEqual(TEXT("Child retained its own state"), Probe.Children.FindRef(Id), FString(TEXT("child!")));
	Object->ProcessEvent(Probe.ParentMethod, nullptr);
	TestEqual(TEXT("Explicit parent UFunction did not redispatch virtually"), Probe.Parents.FindRef(Id), 12);
	TestEqual(TEXT("The other instance was untouched"), Probe.Parents.FindRef(OtherId), 10);
	UFunction* Query = Object->FindFunction(TEXT("QueryParent"));
	if (!TestTrue(TEXT("A non-overridden method is owned by the parent"), Query != nullptr && Query->GetOwnerClass() == Parent))
	{
		return false;
	}
	const FIntProperty* Delta = FindFProperty<FIntProperty>(Query, TEXT("Delta"));
	const FIntProperty* Return = CastField<FIntProperty>(Query->GetReturnProperty());
	if (!TestNotNull(TEXT("Parent input"), Delta) || !TestNotNull(TEXT("Parent return"), Return))
	{
		return false;
	}
	{
		FStructOnScope Frame(Query);
		Delta->SetPropertyValue_InContainer(Frame.GetStructMemory(), 8);
		Object->ProcessEvent(Query, Frame.GetStructMemory());
		TestEqual(TEXT("Inherited parameter and return slots use the parent's value"),
			Return->GetPropertyValue_InContainer(Frame.GetStructMemory()), 20);
	}
	TestEqual(TEXT("No fabricated parent invocation"), Host.GetFunctionInvokeCount(Base.Name, TEXT("QueryParent")), 1);
	TestEqual(TEXT("Counters belong to the declaring parent"), Host.GetFunctionInvokeCount(Base.Name, TEXT("ProbeState")), 2);
	TestEqual(TEXT("Exactly one override call"), Host.GetFunctionInvokeCount(Derived.Name, TEXT("ProbeState")), 1);
	TestTrue(TEXT("The instance is published before deletion"), Host.ScriptInstances.Contains(Id));
	Host.OnScriptInstanceDeleted(Id);
	Object.Reset();
	TestTrue(TEXT("Three-level destruction stops at this object's root"),
		Probe.Events == TArray<int32>{1, 2, 3, 1, -3, -2, -1} && Probe.Parents.Num() == 1 && Probe.Parents.Contains(OtherId));
	TestFalse(TEXT("All invocations used exact UE declaration identities"), Probe.bUnexpectedDispatch);
	return true;
}

bool FRsScriptInheritanceLifecycleTest::RunTest(const FString& Parameters)
{
	FRurealRuntimeHost& Host = FRurealModule::Get().GetRuntimeHost();
	FRsInheritanceProbe Probe;
	TGuardValue<FRsInheritanceProbe*> Observe(ActiveInheritanceProbe, &Probe);
	FRsDerivationClassFixture Base(UObject::StaticClass(), true);
	URsClass* Parent = Base.Register(Host);
	if (!TestNotNull(TEXT("Parent class"), Parent))
	{
		return false;
	}
	FRsDerivationClassFixture Derived(Parent);
	URsClass* Child = Derived.Register(Host);
	if (!TestNotNull(TEXT("Child class"), Child))
	{
		return false;
	}
	const auto CheckUnwound = [&](uint64 Id)
	{
		TestTrue(TEXT("Both layers retired once in reverse order"), Probe.Events == TArray<int32>{1, 2, -2, -1});
		TestTrue(TEXT("No residual Rust or host state"), Probe.Parents.IsEmpty() && Probe.Children.IsEmpty()
			&& !Host.ScriptInstances.Contains(Id) && !Host.ChangingScriptInstances.Contains(Id) && Host.FindScriptObject(Id) == nullptr);
		TestFalse(TEXT("Destroy never ran on a missing layer"), Probe.bUnexpectedDispatch);
		Probe.Events.Reset();
	};
	{
		TGuardValue<bool> Fail(Probe.bFailChild, true);
		AddExpectedError(TEXT("deliberate child construction failure"), EAutomationExpectedErrorFlags::Contains, 1);
		AddExpectedError(TEXT("constructor error reported by module"), EAutomationExpectedErrorFlags::Contains, 1);
		TStrongObjectPtr<UObject> Failed(NewObject<UObject>(GetTransientPackage(), Child));
		const uint64 Id = Rureal::Interop::MakeObjectId(Failed.Get());
		TestNull(TEXT("Failed construction never publishes an instance"), Host.FindScriptObject(Id));
		TestFalse(TEXT("No parent dispatch after a partial construction"),
			Host.CanDispatchScriptFunction(Cast<URsFunction>(Parent->FindFunctionByName(TEXT("ProbeState"))), Failed.Get()));
		Host.OnScriptInstanceDeleted(Id);
		CheckUnwound(Id);
	}
	{
		TGuardValue<bool> Cancel(Probe.bCancelDuringCreate, true);
		TStrongObjectPtr<UObject> Canceled(NewObject<UObject>(GetTransientPackage(), Child));
		const uint64 Id = Rureal::Interop::MakeObjectId(Canceled.Get());
		TestNull(TEXT("Reentrant deletion cannot republish the constructing object"), Host.FindScriptObject(Id));
		CheckUnwound(Id);
	}
	{
		TStrongObjectPtr<UObject> Live(NewObject<UObject>(GetTransientPackage(), Child));
		const uint64 Id = Rureal::Interop::MakeObjectId(Live.Get());
		TestTrue(TEXT("The complete object was published"), Host.FindScriptObject(Id) == Live.Get());
		Live->MarkAsGarbage();
		Live.Reset();
		CollectGarbage(GARBAGE_COLLECTION_KEEPFLAGS);
		// Transient automation objects can survive a keep-flags purge; drive the same
		// deletion entry the UObject listener invokes so the chain is deterministic.
		Host.OnScriptInstanceDeleted(Id);
		TestFalse(TEXT("Real deletion listener retired the chain"), Host.ScriptInstances.Contains(Id));
		Host.OnScriptInstanceDeleted(Id);
		CheckUnwound(Id);
	}
	FRsDerivationClassFixture Staged(Parent);
	TStrongObjectPtr<UObject> StagedObject;
	uint64 StagedId = 0;
	const int32 Failure = static_cast<int32>(Rureal::Interop::EResult::RegistrationFailed);
	const int32 Result = Host.RunModuleEntry([&]()
	{
		URsClass* Pending = Staged.Register(Host);
		if (TestNotNull(TEXT("Staged child"), Pending))
		{
			StagedObject.Reset(NewObject<UObject>(GetTransientPackage(), Pending));
			StagedId = Rureal::Interop::MakeObjectId(StagedObject.Get());
			TestNotNull(TEXT("Staged instance"), Host.FindScriptObject(StagedId));
		}
		return Failure;
	}, nullptr);
	TestEqual(TEXT("Entry failure propagated"), Result, Failure);
	CheckUnwound(StagedId);
	TestTrue(TEXT("Rollback kept the earlier parent registration"), Host.FindScriptClass(Base.Name) == Parent);
	TestNull(TEXT("Rollback removed the staged child"), Host.FindScriptClass(Staged.Name));
	return true;
}

bool FRsScriptClassAbstractFlagsTest::RunTest(const FString& Parameters)
{
	(void)Parameters;
	using namespace Rureal::Interop;
	FRurealRuntimeHost& Host = FRurealModule::Get().GetRuntimeHost();

	// 同一脚本声明链只改类 flags：父层 Abstract，子层保持具体。
	FRsDerivationClassFixture Abstract(AActor::StaticClass(), true);
	Abstract.Descriptor.ClassFlags = static_cast<uint32>(EScriptClassFlags::Abstract);
	Abstract.Descriptor.CreateInstance = &CreateAbstractChain;
	Abstract.Descriptor.DestroyInstance = &DestroyAbstractChain;
	URsClass* const AbstractClass = Abstract.Register(Host);
	if (!TestNotNull(TEXT("The abstract script class is published"), AbstractClass)
		|| !TestTrue(TEXT("ClassFlags.Abstract is reflected as CLASS_Abstract"),
			AbstractClass->HasAnyClassFlags(CLASS_Abstract))
		|| !TestTrue(TEXT("The abstract script class still derives from its native base"),
			AbstractClass->IsChildOf(AActor::StaticClass())))
	{
		return false;
	}

	FRsDerivationClassFixture Derived(AbstractClass);
	Derived.Descriptor.CreateInstance = &CreateAbstractChain;
	Derived.Descriptor.DestroyInstance = &DestroyAbstractChain;
	URsClass* const DerivedClass = Derived.Register(Host);
	if (!TestNotNull(TEXT("A concrete script class derives from the abstract script class"), DerivedClass)
		|| !TestFalse(TEXT("The derived script class is concrete"),
			DerivedClass->HasAnyClassFlags(CLASS_Abstract))
		|| !TestTrue(TEXT("The derived script class keeps the abstract script parent"),
			DerivedClass->GetSuperClass() == AbstractClass))
	{
		return false;
	}

	// 真实生成路径：抽象类走世界生成必须被引擎拒绝，具体派生仍应生成成功。
	UWorld* const World = UWorld::CreateWorld(EWorldType::Game, false);
	if (!TestNotNull(TEXT("Isolated spawn world is created"), World))
	{
		return false;
	}
	ON_SCOPE_EXIT { World->DestroyWorld(false); };

	FActorSpawnParameters Spawn;
	Spawn.ObjectFlags |= RF_Transient;
	Spawn.SpawnCollisionHandlingOverride = ESpawnActorCollisionHandlingMethod::AlwaysSpawn;
	TestNull(TEXT("An abstract script class cannot be spawned directly"),
		World->SpawnActor<AActor>(AbstractClass, FTransform::Identity, Spawn));
	AActor* const Instance = World->SpawnActor<AActor>(DerivedClass, FTransform::Identity, Spawn);
	TestTrue(TEXT("The concrete script subclass spawns as itself"),
		IsValid(Instance) && Instance->GetClass() == DerivedClass);
	return true;
}

#endif // WITH_DEV_AUTOMATION_TESTS

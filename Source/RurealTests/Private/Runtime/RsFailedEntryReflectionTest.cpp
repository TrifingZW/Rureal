#include "Runtime/RsRuntimeHost.h"
#include "RsTestFixture.h"

#if WITH_DEV_AUTOMATION_TESTS

#include "Misc/AutomationTest.h"
#include "Misc/Guid.h"
#include "Misc/Paths.h"
#include "Rureal.h"
#include "UObject/Package.h"
#include "UObject/UObjectGlobals.h"

#include <cstring>

namespace
{
	int32 FailedEntryInvoke(uint64, const Rureal::Interop::FRsScriptCallContext*)
	{
		return 0;
	}
}

IMPLEMENT_SIMPLE_AUTOMATION_TEST(FRsFailedEntryReflectionTest, "Rureal.Runtime.FailedEntryReflection",
	EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

bool FRsFailedEntryReflectionTest::RunTest(const FString& Parameters)
{
	using namespace Rureal::Interop;

	FRurealRuntimeHost Host;
	const FString Suffix = FGuid::NewGuid().ToString(EGuidFormats::Digits);
	const FString PriorEnumName = TEXT("ERsCommitted") + Suffix;
	const FString EnumName = TEXT("ERsFailed") + Suffix;
	const FString StructName = TEXT("FRsFailedStruct") + Suffix;
	const FString InterfaceName = TEXT("IRsFailed") + Suffix;
	const FString DelegateName = TEXT("FRsFailedDelegate") + Suffix;
	const FString DelegateSignatureName = DelegateName.RightChop(1) + TEXT("__DelegateSignature");
	const FName ClassName(TEXT("URsFailedEntryProbe"));
	const FName PriorImpl(TEXT("PriorImpl"));
	const FName NewImpl(TEXT("NewImpl"));
	const int32 Ok = static_cast<int32>(EResult::Ok);
	const int32 Failure = static_cast<int32>(EResult::RegistrationFailed);

	const FRsScriptEnumValueDescriptor Value{ "Ready", 7 };
	FRsScriptEnumDescriptor Enum;
	Enum.AbiVersion = ScriptTypeAbiVersion;
	Enum.Size = sizeof(Enum);
	Enum.Values = &Value;
	Enum.ValueCount = 1;

	const int32 PriorResult = Host.RunModuleEntry([&]
	{
		const FTCHARToUTF8 NameUtf8(*PriorEnumName);
		Enum.Name = NameUtf8.Get();
		return Host.RegisterScriptEnum(&Enum) && Host.RegisterScriptDelegateImpl("URsFailedEntryProbe", "PriorImpl")
			? Ok : Failure;
	}, nullptr);
	if (!TestEqual(TEXT("Earlier entry committed"), PriorResult, Ok))
	{
		return false;
	}
	UEnum* const PriorEnum = Host.FindScriptEnum(FName(*PriorEnumName));
	TestNotNull(TEXT("Earlier enum is registered"), PriorEnum);

	FRsScriptStructDescriptor Struct;
	Struct.AbiVersion = ScriptTypeAbiVersion;
	Struct.Size = sizeof(Struct);
	FRsScriptFunctionDescriptor InterfaceFunction;
	InterfaceFunction.Name = "Probe";
	FRsScriptInterfaceDescriptor Interface;
	Interface.AbiVersion = ScriptTypeAbiVersion;
	Interface.Size = sizeof(Interface);
	Interface.Functions = &InterfaceFunction;
	Interface.FunctionCount = 1;
	FRsScriptDelegateDescriptor Delegate;
	Delegate.AbiVersion = ScriptTypeAbiVersion;
	Delegate.Size = sizeof(Delegate);

	FRsModuleInfoExtension ModuleInfo;
	ModuleInfo.SchemaVersion = 1;
	ModuleInfo.ModuleName = "FailedEntryModule";
	ModuleInfo.ModuleVersion = "0.0.0";
	FRsScriptExtension Extension;
	Extension.Scope = static_cast<uint32>(EScriptExtensionScope::Module);
	Extension.Kind = ScriptExtensionKinds::ModuleInfo;
	Extension.Size = sizeof(Extension);
	Extension.DataSize = sizeof(ModuleInfo);
	Extension.OwnerPath = "/Script/FailedEntryModule";
	Extension.Data = &ModuleInfo;
	const int32 ExtensionsBefore = Host.ScriptExtensions.Num();

	UEnum* PublishedEnum = nullptr;
	const int32 FailedResult = Host.RunModuleEntry([&]
	{
		const FTCHARToUTF8 EnumUtf8(*EnumName);
		const FTCHARToUTF8 StructUtf8(*StructName);
		const FTCHARToUTF8 InterfaceUtf8(*InterfaceName);
		const FTCHARToUTF8 DelegateUtf8(*DelegateName);
		Enum.Name = EnumUtf8.Get();
		Struct.Name = StructUtf8.Get();
		Interface.Name = InterfaceUtf8.Get();
		Delegate.Name = DelegateUtf8.Get();
		TestTrue(TEXT("Entry registered enum"), Host.RegisterScriptEnum(&Enum));
		TestTrue(TEXT("Entry registered struct"), Host.RegisterScriptStruct(&Struct));
		TestTrue(TEXT("Entry registered interface"), Host.RegisterScriptInterface(&Interface));
		TestTrue(TEXT("Entry registered delegate signature"), Host.RegisterScriptDelegate(&Delegate));
		TestTrue(TEXT("Entry accepted duplicate implementation"), Host.RegisterScriptDelegateImpl("URsFailedEntryProbe", "PriorImpl"));
		TestTrue(TEXT("Entry staged new implementation"), Host.RegisterScriptDelegateImpl("URsFailedEntryProbe", "NewImpl"));
		TestTrue(TEXT("Entry registered a module extension"), Host.RegisterScriptExtensions(&Extension, 1));
		TestEqual(TEXT("Entry extension is visible during the entry"),
			Host.ScriptExtensions.Num(), ExtensionsBefore + 1);
		const TArray<FName>* CommittedImpls = Host.DelegateImpls.Find(ClassName);
		TestTrue(TEXT("New implementation not visible to object binding during entry"),
			CommittedImpls != nullptr && !CommittedImpls->Contains(NewImpl));

		PublishedEnum = Host.FindScriptEnum(FName(*EnumName));
		TestNotNull(TEXT("Types remain visible for use by the same entry"), PublishedEnum);
		return Failure;
	}, nullptr);
	TestEqual(TEXT("Entry failure propagated"), FailedResult, Failure);
	TestNull(TEXT("Failed enum removed from host"), Host.FindScriptEnum(FName(*EnumName)));
	TestNull(TEXT("Failed struct removed from host"), Host.FindScriptStruct(FName(*StructName)));
	TestNull(TEXT("Failed interface removed from host"), Host.FindScriptInterface(FName(*InterfaceName)));
	TestNull(TEXT("Failed delegate removed from host"), Host.FindScriptDelegate(FName(*DelegateName)));
	TestEqual(TEXT("Failed entry removes its module extension"),
		Host.ScriptExtensions.Num(), ExtensionsBefore);

	for (const FString& Name : {EnumName, StructName, InterfaceName, DelegateSignatureName})
	{
		const FString Path = TEXT("/Script/RurealGenerated.") + Name;
		TestNull(*FString::Printf(TEXT("UE path no longer resolves: %s"), *Path), FindObject<UField>(nullptr, *Path));
		TestNull(*FString::Printf(TEXT("UE short name no longer resolves: %s"), *Name),
			FindFirstObject<UField>(*Name, EFindFirstObjectOptions::NativeFirst));
	}
	UEnum* FoundEnum = nullptr;
	UEnum::LookupEnumName(FName(TEXT("/Script/RurealGenerated")), FName(*(EnumName + TEXT("::Ready"))),
		EFindFirstObjectOptions::None, &FoundEnum);
	TestNull(TEXT("Failed enum value removed from UE's global enum name table"), FoundEnum);
	if (PublishedEnum != nullptr)
	{
		TestTrue(TEXT("Existing enum reference retains its layout"), PublishedEnum->IsValidEnumValue(7));
	}
	TestTrue(TEXT("Earlier enum was not changed"), Host.FindScriptEnum(FName(*PriorEnumName)) == PriorEnum);
	const TArray<FName>* CommittedImpls = Host.DelegateImpls.Find(ClassName);
	TestTrue(TEXT("Earlier impl preserved without the failed entry's addition"),
		CommittedImpls != nullptr && CommittedImpls->Num() == 1 && CommittedImpls->Contains(PriorImpl));

	{
		const FString ScriptName = FString::Printf(TEXT("AFailedEntryClass%s"), *Suffix);
		FTCHARToUTF8 ScriptUtf8(*ScriptName);
		const FString BasePath(TEXT("/Script/Engine.Actor"));
		FTCHARToUTF8 BaseUtf8(*BasePath);
		FRsScriptClassDescriptor ClassDescriptor;
		ClassDescriptor.AbiVersion = ScriptAbiVersion;
		ClassDescriptor.Size = sizeof(ClassDescriptor);
		ClassDescriptor.ClassName = ScriptUtf8.Get();
		ClassDescriptor.BaseClassPath = BaseUtf8.Get();

		alignas(FRsScriptClassDescriptor) const int32 ShortHeader[] = {ScriptAbiVersion, 8};
		static_assert(sizeof(ShortHeader) == 8);
		FRsScriptClassDescriptor WrongVersionDescriptor = ClassDescriptor;
		WrongVersionDescriptor.AbiVersion = ScriptAbiVersion - 1;

		const int32 ClassResult = Host.RunModuleEntry([&]
		{
			TestTrue(TEXT("Entry queued a script class"), Host.RegisterScriptClass(&ClassDescriptor));
			TestTrue(TEXT("Entry owns the pending class"),
				Host.PendingScriptClasses.Contains(&ClassDescriptor));
			TestNull(TEXT("Pending class is not published before engine init"),
				Host.FindScriptClass(FName(*ScriptName)));

			const int32 PendingCount = Host.PendingScriptClasses.Num();
			const auto RejectBeforeQueueing = [&](const TCHAR* Case, const FRsScriptClassDescriptor* InvalidDescriptor, int32 Abi, int32 Size)
			{
				AddExpectedError(FString::Printf(TEXT("ABI %d, size %d; expected ABI %d, size %d"),
					Abi, Size, ScriptAbiVersion, ClassDescriptor.Size), EAutomationExpectedErrorFlags::Contains, 1);
				TestFalse(Case, Host.RegisterScriptClass(InvalidDescriptor));
				TestFalse(TEXT("Rejected descriptor is absent from the pending queue"),
					Host.PendingScriptClasses.Contains(InvalidDescriptor));
				TestEqual(TEXT("Rejection leaves the pending count unchanged"), Host.PendingScriptClasses.Num(), PendingCount);
			};
			RejectBeforeQueueing(TEXT("Short class descriptor is rejected before engine init"),
				reinterpret_cast<const FRsScriptClassDescriptor*>(ShortHeader), ShortHeader[0], ShortHeader[1]);
			RejectBeforeQueueing(TEXT("Wrong class descriptor ABI is rejected before engine init"),
				&WrongVersionDescriptor, WrongVersionDescriptor.AbiVersion, WrongVersionDescriptor.Size);
			return Failure;
		}, nullptr);

		TestEqual(TEXT("Script class entry failure propagated"), ClassResult, Failure);
		TestFalse(TEXT("Failed pending class removed from the entry queue"),
			Host.PendingScriptClasses.Contains(&ClassDescriptor));
		TestNull(TEXT("Failed script class removed from the host"), Host.FindScriptClass(FName(*ScriptName)));
	}
	return true;
}

IMPLEMENT_SIMPLE_AUTOMATION_TEST(
	FRsScriptExtensionOwnershipTest,
	"Rureal.Runtime.ScriptExtensionOwnership",
	EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

bool FRsScriptExtensionOwnershipTest::RunTest(const FString& Parameters)
{
	(void)Parameters;
	using namespace Rureal::Interop;

	FRurealRuntimeHost Host;
	const uint32 ModuleScope = static_cast<uint32>(EScriptExtensionScope::Module);
	const uint32 ClassScope = static_cast<uint32>(EScriptExtensionScope::Class);
	const int32 RecordSize = static_cast<int32>(sizeof(FRsScriptExtension));
	const int32 InfoSize = static_cast<int32>(sizeof(FRsModuleInfoExtension));
	{
		ANSICHAR ModuleOwner[] = "/Script/OwnedModule";
		ANSICHAR ModuleName[] = "OwnedModule";
		ANSICHAR ModuleVersion[] = "1.2.3";
		ANSICHAR UnknownOwner[] = "/Script/OwnedModule.Unknown";
		const FRsModuleInfoExtension Versioned{1, 0, ModuleName, ModuleVersion};
		const FRsModuleInfoExtension Unversioned{1, 0, "Unversioned", nullptr};
		// The same kind in a different scope is opaque, even if its data contains pointers.
		FRsModuleInfoExtension Opaque{0, 0, ModuleName, ModuleVersion};
		alignas(FRsModuleInfoExtension) uint8 Unaligned[sizeof(Versioned) + 1];
		std::memcpy(Unaligned + 1, &Versioned, sizeof(Versioned));
		FRsScriptExtension Batch[] = {
			{ModuleScope, ScriptExtensionKinds::ModuleInfo, RecordSize, InfoSize, ModuleOwner, Unaligned + 1},
			{ModuleScope, ScriptExtensionKinds::ModuleInfo, RecordSize, InfoSize, ModuleOwner, &Unversioned},
			{ClassScope, ScriptExtensionKinds::ModuleInfo, RecordSize, InfoSize, UnknownOwner, &Opaque},
		};
		if (!TestTrue(TEXT("Extension batch including an unaligned payload is accepted"), Host.RegisterScriptExtensions(Batch, UE_ARRAY_COUNT(Batch))))
		{
			return false;
		}

		ModuleOwner[0] = ModuleName[0] = ModuleVersion[0] = UnknownOwner[0] = '\0';
		std::memset(Unaligned, 0, sizeof(Unaligned));
		Opaque = {};
		for (FRsScriptExtension& Extension : Batch)
		{
			Extension = {};
		}
	}

	const auto CheckCommitted = [&]
	{
		if (!TestEqual(TEXT("Only the three committed extensions remain"), Host.ScriptExtensions.Num(), 3))
		{
			return;
		}

		const auto& Known = Host.ScriptExtensions[0];
		TestEqual(TEXT("Module scope copied"), Known.Scope, ModuleScope);
		TestEqual(TEXT("Module kind copied"), Known.Kind, ScriptExtensionKinds::ModuleInfo);
		TestEqual(TEXT("Module data size copied"), Known.DataSize, InfoSize);
		TestEqual(TEXT("Module owner copied"), Known.OwnerPath, FString(TEXT("/Script/OwnedModule")));
		if (TestTrue(TEXT("Known extension has module info"), Known.ModuleInfo.IsSet()))
		{
			const auto& Info = Known.ModuleInfo.GetValue();
			TestEqual(TEXT("Module name copied"), Info.Name, FString(TEXT("OwnedModule")));
			TestEqual(TEXT("Module version copied"), FString(Info.GetVersionForDiagnostics()), FString(TEXT("1.2.3")));
		}
		const auto& Unversioned = Host.ScriptExtensions[1].ModuleInfo;
		if (TestTrue(TEXT("Module info accepts a null version"), Unversioned.IsSet()))
		{
			TestFalse(TEXT("Null version is absent"), Unversioned.GetValue().Version.IsSet());
			TestEqual(TEXT("Null version displays as unknown"), FString(Unversioned.GetValue().GetVersionForDiagnostics()), FString(TEXT("<unknown>")));
		}

		// Destructure every stored field: there must be no opaque payload pointer or buffer.
		const auto& [Scope, Kind, DataSize, OwnerPath, ModuleInfo] = Host.ScriptExtensions[2];
		TestEqual(TEXT("Unknown extension scope copied"), Scope, ClassScope);
		TestEqual(TEXT("Unknown extension kind copied"), Kind, ScriptExtensionKinds::ModuleInfo);
		TestEqual(TEXT("Unknown extension data size copied"), DataSize, InfoSize);
		TestEqual(TEXT("Unknown extension owner copied"), OwnerPath, FString(TEXT("/Script/OwnedModule.Unknown")));
		TestFalse(TEXT("Unknown extension has no decoded payload"), ModuleInfo.IsSet());
	};
	CheckCommitted();

	const FRsModuleInfoExtension ExtraInfo{1, 0, "ExtraModule", "4.5.6"};
	FRsScriptExtension MixedBatch[] = {
		{ModuleScope, ScriptExtensionKinds::ModuleInfo, RecordSize, InfoSize, "/Script/ExtraModule", &ExtraInfo},
		{ModuleScope, ScriptExtensionKinds::ModuleInfo, RecordSize, InfoSize - 1, "/Script/ShortPayload", &ExtraInfo},
	};
	AddExpectedError(TEXT("Script module-info extension rejected: payload too small."), EAutomationExpectedErrorFlags::Contains, 1);
	TestFalse(TEXT("A short payload rejects the entire mixed batch"), Host.RegisterScriptExtensions(MixedBatch, UE_ARRAY_COUNT(MixedBatch)));
	CheckCommitted();

	const int32 Failure = static_cast<int32>(EResult::RegistrationFailed);
	const int32 EntryResult = Host.RunModuleEntry([&]
	{
		TestTrue(TEXT("The valid extension is accepted during entry"), Host.RegisterScriptExtensions(MixedBatch, 1));
		TestEqual(TEXT("Entry sees its extension before rollback"), Host.ScriptExtensions.Num(), 4);
		return Failure;
	}, nullptr);
	TestEqual(TEXT("Entry failure propagates"), EntryResult, Failure);
	CheckCommitted();
	return true;
}

IMPLEMENT_SIMPLE_AUTOMATION_TEST(
	FRsFailedEntryScriptClassTest,
	"Rureal.Runtime.FailedEntryScriptClass",
	EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

bool FRsFailedEntryScriptClassTest::RunTest(const FString& Parameters)
{
	(void)Parameters;
	using namespace Rureal::Interop;
	FRurealRuntimeHost& Host = FRurealModule::Get().GetRuntimeHost();
	const FString Suffix = FGuid::NewGuid().ToString(EGuidFormats::Digits);
	const FString Name = FString::Printf(TEXT("AFailedEntryClass%s"), *Suffix);
	FTCHARToUTF8 NameUtf8(*Name);
	const FString BasePath(TEXT("/Script/Engine.Actor"));
	FTCHARToUTF8 BaseUtf8(*BasePath);

	FRsScriptFunctionDescriptor Function;
	Function.Name = "Probe";
	Function.Invoke = &FailedEntryInvoke;
	FRsScriptClassDescriptor Descriptor;
	Descriptor.AbiVersion = ScriptAbiVersion;
	Descriptor.Size = sizeof(Descriptor);
	Descriptor.ClassName = NameUtf8.Get();
	Descriptor.BaseClassPath = BaseUtf8.Get();
	Descriptor.Functions = &Function;
	Descriptor.FunctionCount = 1;

	const FScriptInstanceFn CreateInstance = [](uint64) {};
	const FScriptInstanceFn DestroyInstance = [](uint64) {};
	FRsScriptClassDescriptor SourceDescriptor = Descriptor;
	SourceDescriptor.CreateInstance = CreateInstance;
	SourceDescriptor.DestroyInstance = DestroyInstance;

	URsClass* Staged = nullptr;
	URsFunction* StagedFunction = nullptr;
	const int32 Result = Host.RunModuleEntry([&]
	{
		TestTrue(TEXT("Entry compiled the script class"), Host.RegisterScriptClass(&SourceDescriptor));
		Staged = Host.FindScriptClass(FName(*Name));
		TestNotNull(TEXT("Compiled class is visible during the entry"), Staged);
		const FRsCompiledScriptClass* Compiled = Staged != nullptr ? Host.CompiledClasses.FindRef(Staged) : nullptr;
		if (TestNotNull(TEXT("Class is in the compiled set"), Compiled))
		{
			SourceDescriptor.CreateInstance = nullptr;
			SourceDescriptor.DestroyInstance = nullptr;
			TestTrue(TEXT("Compiled class retains the create callback after the source field is cleared"),
				Compiled->CreateInstance == CreateInstance);
			TestTrue(TEXT("Compiled class retains the destroy callback after the source field is cleared"),
				Compiled->DestroyInstance == DestroyInstance);
		}
		if (Staged != nullptr)
		{
			StagedFunction = Cast<URsFunction>(Staged->FindFunctionByName(FName(TEXT("Probe"))));
			TestNotNull(TEXT("Function is compiled"), StagedFunction);
			TestFalse(TEXT("Function is not transient so Blueprint event overrides can map its super struct"),
				StagedFunction != nullptr && StagedFunction->HasAnyFlags(RF_Transient));
			TestTrue(TEXT("Function carries a Rust binding"),
				StagedFunction != nullptr && StagedFunction->RustBinding != nullptr);
		}
		return static_cast<int32>(EResult::RegistrationFailed);
	}, nullptr);

	TestEqual(TEXT("Failed entry result propagated"), Result,
		static_cast<int32>(EResult::RegistrationFailed));
	TestNull(TEXT("Failed script class removed from the host"), Host.FindScriptClass(FName(*Name)));
	TestTrue(TEXT("Failed class removed from the compiled set"),
		Staged != nullptr && !Host.CompiledClasses.Contains(Staged));
	TestTrue(TEXT("Failed class function binding cleared"),
		StagedFunction != nullptr && StagedFunction->RustBinding == nullptr);
	// Quarantine must remove the failed generation from ordinary UE lookup while
	// leaving the referenced class and function objects alive above.
	const FString FailedClassPath = TEXT("/Script/RurealGenerated.") + Name + TEXT("_C");
	TestNull(TEXT("Failed class path no longer resolves"), FindObject<UClass>(nullptr, *FailedClassPath));
	TestNull(TEXT("Failed blueprint path no longer resolves"),
		FindObject<UObject>(nullptr, *(TEXT("/Script/RurealGenerated.") + Name)));
	TestNull(TEXT("Failed class short name no longer resolves"),
		FindFirstObject<UClass>(*(Name + TEXT("_C")), EFindFirstObjectOptions::NativeFirst));
	TestNull(TEXT("Failed class friendly short name no longer resolves"),
		FindFirstObject<UClass>(*Name, EFindFirstObjectOptions::NativeFirst));
	TestNotNull(TEXT("Existing fixture class remains registered"),
		Host.FindScriptClass(FName(TestFixtureActorName())));
	return true;
}

IMPLEMENT_SIMPLE_AUTOMATION_TEST(
	FRsEntryClassNotificationTest,
	"Rureal.Runtime.EntryClassNotification",
	EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

bool FRsEntryClassNotificationTest::RunTest(const FString& Parameters)
{
	(void)Parameters;
	using namespace Rureal::Interop;
	FRurealRuntimeHost Host;
	Host.bEngineReady = true;
	const FString Suffix = FGuid::NewGuid().ToString(EGuidFormats::Digits);
	const FString BasePath(TEXT("/Script/Engine.Actor"));
	FTCHARToUTF8 BaseUtf8(*BasePath);

	int32 Notifications = 0;
	FString NotifiedName;
	const FDelegateHandle Handle = Host.OnScriptClassRegistered.AddLambda(
		[&Notifications, &NotifiedName](UClass* Class)
		{
			++Notifications;
			if (Class != nullptr)
			{
				NotifiedName = Class->GetName();
			}
		});

	const FString FailedName = FString::Printf(TEXT("AFailedNotify%s"), *Suffix);
	FTCHARToUTF8 FailedUtf8(*FailedName);
	FRsScriptClassDescriptor FailedDescriptor;
	FailedDescriptor.AbiVersion = ScriptAbiVersion;
	FailedDescriptor.Size = sizeof(FailedDescriptor);
	FailedDescriptor.ClassName = FailedUtf8.Get();
	FailedDescriptor.BaseClassPath = BaseUtf8.Get();
	const int32 FailedResult = Host.RunModuleEntry([&]
	{
		TestTrue(TEXT("Failed entry compiled the class"),
			Host.RegisterScriptClass(&FailedDescriptor));
		return static_cast<int32>(EResult::RegistrationFailed);
	}, nullptr);
	TestEqual(TEXT("Failed entry result propagated"), FailedResult,
		static_cast<int32>(EResult::RegistrationFailed));
	TestEqual(TEXT("Failed entry does not broadcast class registration"), Notifications, 0);

	const FString SuccessName = FString::Printf(TEXT("ASuccessNotify%s"), *Suffix);
	FTCHARToUTF8 SuccessUtf8(*SuccessName);
	FRsScriptClassDescriptor SuccessDescriptor;
	SuccessDescriptor.AbiVersion = ScriptAbiVersion;
	SuccessDescriptor.Size = sizeof(SuccessDescriptor);
	SuccessDescriptor.ClassName = SuccessUtf8.Get();
	SuccessDescriptor.BaseClassPath = BaseUtf8.Get();
	const int32 SuccessResult = Host.RunModuleEntry([&]
	{
		TestTrue(TEXT("Successful entry compiled the class"),
			Host.RegisterScriptClass(&SuccessDescriptor));
		return static_cast<int32>(EResult::Ok);
	}, nullptr);
	TestEqual(TEXT("Successful entry result propagated"), SuccessResult,
		static_cast<int32>(EResult::Ok));
	TestEqual(TEXT("Successful entry broadcasts class registration once"), Notifications, 1);
	TestTrue(FString::Printf(TEXT("Broadcast identifies the compiled class (got '%s')"),
		*NotifiedName), NotifiedName == SuccessName + TEXT("_C"));
	TestNotNull(TEXT("Successful class remains registered"),
		Host.FindScriptClass(FName(*SuccessName)));

	Host.OnScriptClassRegistered.Remove(Handle);
	return true;
}

IMPLEMENT_SIMPLE_AUTOMATION_TEST(FRsShutdownRegistrationTest, "Rureal.Runtime.ShutdownRegistration",
	EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

bool FRsShutdownRegistrationTest::RunTest(const FString& Parameters)
{
	(void)Parameters;
	using namespace Rureal::Interop;
	FRsScriptClassDescriptor Pending;
	Pending.AbiVersion = ScriptAbiVersion;
	Pending.Size = sizeof(Pending);
	Pending.ClassName = "AShutdownPending";
	FRsScriptClassDescriptor Reentrant = Pending;
	Reentrant.ClassName = "AShutdownReentrant";
	FRurealRuntimeHost Host;
	{
		// Model the pre-engine-ready entry scope without loading staged modules.
		TGuardValue<bool> Transition(Host.bLifecycleTransition, true);
		Host.RunModuleEntry([&]
		{
			TestTrue(TEXT("Entry can queue during initialization"), Host.RegisterScriptClass(&Pending));
			return static_cast<int32>(EResult::Ok);
		}, nullptr);
	}

	bool bCheckedActiveCalls = false;
	const auto OnActiveCalls = [&]() -> uint32
	{
		bCheckedActiveCalls = true;
		TestFalse(TEXT("Registration reentered from shutdown is refused"), Host.RegisterScriptClass(&Reentrant));
		return 1;
	};
	TFunctionRef<uint32()> ActiveCalls(OnActiveCalls);
	static TFunctionRef<uint32()>* Probe = nullptr;
	TGuardValue<TFunctionRef<uint32()>*> ProbeScope(Probe, &ActiveCalls);
	Host.LoadedModules.AddDefaulted_GetRef().ActiveCalls = []() -> uint32 { return (*Probe)(); };

	AddExpectedError(TEXT("Script class rejected"), EAutomationExpectedErrorFlags::Contains, 1);
	AddExpectedError(TEXT("script calls or owned frame operations are still in flight"), EAutomationExpectedErrorFlags::Contains, 1);
	TestFalse(TEXT("Shutdown with an active call is refused"), Host.Shutdown());
	TestTrue(TEXT("Shutdown invoked the active-call probe"), bCheckedActiveCalls);
	TestTrue(TEXT("Refused shutdown preserves the original queue"),
		Host.PendingScriptClasses.Num() == 1 && Host.PendingScriptClasses.Contains(&Pending));
	TestTrue(TEXT("Registration resumes after refused shutdown"), Host.RegisterScriptClass(&Reentrant));
	return true;
}

IMPLEMENT_SIMPLE_AUTOMATION_TEST(FRsOwnedScriptClassDescriptorTest, "Rureal.Runtime.OwnedScriptClassDescriptor",
	EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

bool FRsOwnedScriptClassDescriptorTest::RunTest(const FString& Parameters)
{
	(void)Parameters;
	using namespace Rureal::Interop;

	struct FOwner
	{
		explicit FOwner(const ANSICHAR* Name) : Descriptor(MakeUnique<FRsScriptClassDescriptor>())
		{
			Descriptor->AbiVersion = ScriptAbiVersion;
			Descriptor->Size = sizeof(FRsScriptClassDescriptor);
			Descriptor->ClassName = Name;
			Descriptor->BaseClassPath = "/Script/Engine.Actor";
		}

		static void Release(void* Payload)
		{
			FOwner& Owner = *static_cast<FOwner*>(Payload);
			++Owner.Releases;
			Owner.Descriptor.Reset();
			if (Owner.OnRelease)
			{
				Owner.OnRelease();
			}
		}

		TUniquePtr<FRsScriptClassDescriptor> Descriptor;
		TFunction<void()> OnRelease;
		int32 Releases = 0;
	};

	FRurealRuntimeHost Host;
	const FString Suffix = FGuid::NewGuid().ToString(EGuidFormats::Digits);
	const FName ImmediateName(*(TEXT("ARsOwnedImmediate") + Suffix));
	const FName QueuedName(*(TEXT("ARsOwnedQueued") + Suffix));
	FTCHARToUTF8 ImmediateUtf8(*ImmediateName.ToString());
	FTCHARToUTF8 QueuedUtf8(*QueuedName.ToString());
	const auto Register = [&Host](FOwner& Owner)
	{
		return Host.RegisterScriptClassV2(Owner.Descriptor.Get(), &Owner, &FOwner::Release);
	};

	Host.bEngineReady = true;
	FOwner Immediate(ImmediateUtf8.Get());
	Immediate.OnRelease = [&]
	{
		TestNotNull(TEXT("Immediate release observes the compiled class"), Host.FindScriptClass(ImmediateName));
		// Check the guard without risking a global task drain if it regresses.
		TestTrue(TEXT("Immediate release runs with lifecycle reentry blocked"), Host.bLifecycleTransition);
	};
	TestTrue(TEXT("Immediate v2 registration succeeds"), Register(Immediate));
	TestEqual(TEXT("Immediate success releases before returning"), Immediate.Releases, 1);

	FOwner Rejected("");
	AddExpectedError(TEXT("Script class rejected: empty name or base path."), EAutomationExpectedErrorFlags::Contains, 1);
	TestFalse(TEXT("Immediate compile failure rejects ownership"), Register(Rejected));
	TestEqual(TEXT("Immediate rejection does not release"), Rejected.Releases, 0);
	TestNotNull(TEXT("Caller still owns the rejected descriptor"), Rejected.Descriptor.Get());
	AddExpectedError(TEXT("missing descriptor release callback"), EAutomationExpectedErrorFlags::Contains, 1);
	TestFalse(TEXT("v2 requires a release callback"),
		Host.RegisterScriptClassV2(Rejected.Descriptor.Get(), &Rejected, nullptr));

	Host.bEngineReady = false;
	FOwner Queued(QueuedUtf8.Get());
	FOwner TerminalFailure("");
	FOwner RolledBack("ARsOwnedRolledBack");
	FOwner Reentrant("ARsOwnedReentrant");
	FRsScriptClassDescriptor Borrowed = *RolledBack.Descriptor;
	const int32 Ok = static_cast<int32>(EResult::Ok);
	const int32 Failure = static_cast<int32>(EResult::RegistrationFailed);
	TestEqual(TEXT("Earlier entry commits an owned descriptor"), Host.RunModuleEntry([&]
	{
		return Register(Queued) && Register(TerminalFailure) ? Ok : Failure;
	}, nullptr), Ok);
	TestEqual(TEXT("Accepted pending descriptor has not been released"), Queued.Releases, 0);
	TestEqual(TEXT("Accepted pending failure has not been released"), TerminalFailure.Releases, 0);

	RolledBack.OnRelease = [&]
	{
		TestEqual(TEXT("Rollback detaches both v1 and v2 before calling release"), Host.PendingScriptClasses.Num(), 2);
		TestTrue(TEXT("Release sees the earlier owned entry still pending"),
			Host.PendingScriptClasses.Contains(Queued.Descriptor.Get()));
		TestFalse(TEXT("Release cannot register during rollback"), Register(Reentrant));
	};
	AddExpectedError(TEXT("Script class rejected: invalid thread, rollback in progress, or null descriptor."),
		EAutomationExpectedErrorFlags::Contains, 1);
	TestEqual(TEXT("Later entry rolls back the mixed queue tail"), Host.RunModuleEntry([&]
	{
		TestTrue(TEXT("Failed entry queues v1"), Host.RegisterScriptClass(&Borrowed));
		TestTrue(TEXT("Failed entry queues v2"), Register(RolledBack));
		TestEqual(TEXT("Failed entry sees both registrations in the shared queue"), Host.PendingScriptClasses.Num(), 4);
		return Failure;
	}, nullptr), Failure);
	TestEqual(TEXT("Rollback releases once"), RolledBack.Releases, 1);
	TestEqual(TEXT("Rollback does not release earlier entries"), Queued.Releases + TerminalFailure.Releases, 0);
	TestEqual(TEXT("Reentrant rejection leaves ownership with the caller"), Reentrant.Releases, 0);

	Queued.OnRelease = [&]
	{
		TestNotNull(TEXT("Queued success is registered before release"), Host.FindScriptClass(QueuedName));
		TestTrue(TEXT("Processing detached the queue before release"), Host.PendingScriptClasses.IsEmpty());
	};
	TerminalFailure.OnRelease = [&]
	{
		TestTrue(TEXT("Terminal failure also sees an empty queue"), Host.PendingScriptClasses.IsEmpty());
	};
	Host.bEngineReady = true;
	AddExpectedError(TEXT("Script class rejected: empty name or base path."), EAutomationExpectedErrorFlags::Contains, 2);
	AddExpectedError(TEXT("Failed to register 1 script class\\(es\\) after dependency resolution\\."),
		EAutomationExpectedErrorFlags::Contains, 1);
	TestFalse(TEXT("Processing reports a terminal compile failure"), Host.ProcessPendingScriptClasses());
	TestEqual(TEXT("Queued success releases once"), Queued.Releases, 1);
	TestEqual(TEXT("Terminal failure releases once, not once per attempt"), TerminalFailure.Releases, 1);

	Host.bEngineReady = false;
	FOwner ShutdownPending("ARsOwnedShutdown");
	ShutdownPending.OnRelease = [&]
	{
		TestTrue(TEXT("Shutdown empties the queue before release"), Host.PendingScriptClasses.IsEmpty());
		TestFalse(TEXT("Release cannot register during shutdown"), Register(Reentrant));
	};
	TestTrue(TEXT("A descriptor can remain pending until shutdown"), Register(ShutdownPending));
	AddExpectedError(TEXT("Script class rejected: invalid thread, rollback in progress, or null descriptor."),
		EAutomationExpectedErrorFlags::Contains, 1);
	{
		// Exercise the real shutdown queue step without draining the editor's global task tracker.
		TGuardValue<bool> Transition(Host.bLifecycleTransition, true);
		TGuardValue<bool> BlockRegistration(Host.bRollingBackEntry, true);
		Host.DiscardPendingScriptClassesForShutdown();
		Host.DiscardPendingScriptClassesForShutdown();
	}
	TestEqual(TEXT("Shutdown releases once even if the queue is discarded again"), ShutdownPending.Releases, 1);
	TestEqual(TEXT("Shutdown does not release previously completed ownership"),
		Immediate.Releases + RolledBack.Releases + Queued.Releases + TerminalFailure.Releases, 4);
	TestEqual(TEXT("Shutdown rejection also leaves ownership with the caller"), Reentrant.Releases, 0);

	for (const auto& Pair : Host.ScriptClasses)
	{
		Pair.Value->RemoveFromRoot();
	}
	Host.ShutdownScriptClasses();
	return true;
}

#if PLATFORM_WINDOWS && PLATFORM_64BITS && WITH_EDITOR

IMPLEMENT_SIMPLE_AUTOMATION_TEST(
	FRsDuplicateModuleLoadTest,
	"Rureal.Runtime.DuplicateModuleLoad",
	EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

bool FRsDuplicateModuleLoadTest::RunTest(const FString& Parameters)
{
	(void)Parameters;
	using namespace Rureal::Interop;
	FRurealRuntimeHost& Host = FRurealModule::Get().GetRuntimeHost();
	const auto IsFixture = [](const FRsLoadedModule& Module) { return Module.Name == TestFixtureModuleName(); };
	const FRsLoadedModule* Fixture = Host.LoadedModules.FindByPredicate(IsFixture);
	if (!TestNotNull(TEXT("The editor has loaded the staged test fixture module"), Fixture))
	{
		return false;
	}

	// Copy the record because a regression could reallocate LoadedModules.
	const FRsLoadedModule Before = *Fixture;
	if (!TestTrue(TEXT("The fixture has a DLL handle and a self-test export"), Before.Handle != nullptr && Before.SelfTest != nullptr)
		|| !TestTrue(TEXT("The loaded fixture DLL is on disk"), FPaths::FileExists(Before.LibraryPath)))
	{
		return false;
	}

	// LoadModule only uses ManifestPath to resolve Library; no manifest is written.
	FRsManifestEntry Duplicate;
	Duplicate.Name = FString(TestFixtureModuleName()) + TEXT("_duplicate_") + FGuid::NewGuid().ToString(EGuidFormats::Digits);
	Duplicate.ManifestPath = FPaths::Combine(FPaths::GetPath(Before.LibraryPath), Duplicate.Name + TEXT(".RurealLoad.json"));
	Duplicate.Library = FPaths::GetCleanFilename(Before.LibraryPath);

	const int32 LoadedCount = Host.LoadedModules.Num();
	const int32 FailedCount = Host.FailedModules.Num();
	const uint64 LastEntryId = Host.LastEntryId;
	AddExpectedError(FString::Printf(TEXT("is already held by module '%s'"), TestFixtureModuleName()), EAutomationExpectedErrorFlags::Contains, 1);
	TestFalse(TEXT("Loading the same DLL under a different manifest name is rejected"), Host.LoadModule(Duplicate));
	TestEqual(TEXT("The duplicate did not run a module entry"), Host.LastEntryId, LastEntryId);
	TestEqual(TEXT("The loaded module count is unchanged"), Host.LoadedModules.Num(), LoadedCount);
	TestEqual(TEXT("The failed module count is unchanged"), Host.FailedModules.Num(), FailedCount);
	const auto IsDuplicate = [&Duplicate](const FRsLoadedModule& Module) { return Module.Name == Duplicate.Name; };
	TestFalse(TEXT("The second logical name was not recorded"),
		Host.LoadedModules.ContainsByPredicate(IsDuplicate) || Host.FailedModules.ContainsByPredicate(IsDuplicate));

	const FRsLoadedModule* After = Host.LoadedModules.FindByPredicate(IsFixture);
	if (!TestNotNull(TEXT("The original logical name is still loaded"), After))
	{
		return false;
	}
	TestEqual(TEXT("The original DLL path is unchanged"), After->LibraryPath, Before.LibraryPath);
	TestEqual(TEXT("The original entry ID is unchanged"), After->EntryId, Before.EntryId);
	TestEqual(TEXT("The original task token is unchanged"), After->TaskToken, Before.TaskToken);
	TestEqual(TEXT("The original unload policy is unchanged"), After->bUnloadable, Before.bUnloadable);
	TestTrue(TEXT("The original shutdown, panic self-test, and active-call exports are unchanged"),
		After->Shutdown == Before.Shutdown && After->SelfTestPanic == Before.SelfTestPanic && After->ActiveCalls == Before.ActiveCalls);
	if (!TestTrue(TEXT("The original DLL handle and self-test export are unchanged"),
		After->Handle == Before.Handle && After->SelfTest == Before.SelfTest))
	{
		return false;
	}
	return TestEqual(TEXT("The original DLL still passes its string self-test"), After->SelfTest(SelfTest::Strings, 0), 0);
}

#endif // PLATFORM_WINDOWS && PLATFORM_64BITS && WITH_EDITOR

#endif // WITH_DEV_AUTOMATION_TESTS

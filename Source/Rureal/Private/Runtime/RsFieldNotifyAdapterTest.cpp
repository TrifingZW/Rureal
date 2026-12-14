#include "Misc/AutomationTest.h"

#if WITH_DEV_AUTOMATION_TESTS

#include "Binds/RsScriptAccess.h"
#include "Containers/StringConv.h"
#include "CoreGlobals.h"
#include "Interop/RsInterop.h"
#include "Misc/Guid.h"
#include "Runtime/RsFieldNotifyAdapter.h"
#include "Runtime/RsFieldNotifyAdapterBinding.h"
#include "Runtime/RsRuntimeHost.h"
#include "Rureal.h"
#include "Types/RsClass.h"
#include "UObject/Package.h"
#include "UObject/Script.h"
#include "UObject/ScriptInterface.h"
#include "Engine/DataAsset.h"
#include "Engine/GameInstance.h"
#include "UObject/StrongObjectPtr.h"
#include "UObject/UObjectGlobals.h"
#include "UObject/UnrealType.h"

IMPLEMENT_SIMPLE_AUTOMATION_TEST(
	FRsFieldNotifyAdapterTest,
	"Rureal.Runtime.FieldNotifyAdapter",
	EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

namespace
{
	constexpr ANSICHAR IntValueName[] = "NotifyValue";
	constexpr ANSICHAR ContainerValueName[] = "ContainerValue";
	void FieldNotifyFixtureInstance(uint64);

	// The public getter exposes storage + 10; the setter clamps before writing. Raw
	// reflection would therefore fail both the read and the change-count assertions.
	int32 ReadNotifyFixture(uint64 Id, const Rureal::Interop::FRsScriptCallContext* Frame)
	{
		UObject* Object = FRurealModule::Get().GetRuntimeHost().FindScriptObject(Id);
		const auto* Field = Object ? FindFProperty<FIntProperty>(Object->GetClass(), TEXT("AdjustedValue")) : nullptr;
		if (!Field || !Frame || !Frame->ReturnAddress)
		{
			return 1;
		}
		const int32 Raw = Field->GetPropertyValue_InContainer(Object);
		*reinterpret_cast<int32*>(Frame->ReturnAddress) = FMath::Clamp(Raw, 0, 89) + 10;
		if (Raw == -1)
		{
			// Even a successful thunk cannot publish a return slot across invalidation.
			Rureal::Script::BumpReflectionGeneration();
		}
		return 0;
	}

	int32 WriteNotifyFixture(uint64 Id, const Rureal::Interop::FRsScriptCallContext* Frame)
	{
		UObject* Object = FRurealModule::Get().GetRuntimeHost().FindScriptObject(Id);
		auto* Field = Object ? FindFProperty<FIntProperty>(Object->GetClass(), TEXT("AdjustedValue")) : nullptr;
		if (!Field || !Frame || !Frame->Params || !Frame->ParamOffsets)
		{
			return 1;
		}
		const int32 Requested = *reinterpret_cast<const int32*>(Frame->Params + Frame->ParamOffsets[0]);
		// A sentinel leaves a side effect, but forces the following getter to invalidate its frame.
		Field->SetPropertyValue_InContainer(Object, Requested == -1 ? -1 : FMath::Clamp(Requested, 10, 99) - 10);
		return 0;
	}

	// Descriptors are owned by the host until its release callback runs. Keeping
	// the UTF-8 storage and the property table in the same allocation means a
	// queued registration cannot outlive the descriptor graph it borrowed.
	struct FFieldNotifyFixtureDescriptor
	{
		FTCHARToUTF8 ClassNameUtf8;
		FTCHARToUTF8 BasePathUtf8;
		Rureal::Interop::FRsScriptPropertyDescriptor Properties[12];
		Rureal::Interop::FRsScriptMetadataEntry Metadata{"BlueprintSetter", "WriteAdjustedValue"};
		Rureal::Interop::FRsScriptParamDescriptor Slots[2]{};
		Rureal::Interop::FRsScriptFunctionDescriptor Accessors[2]{};
		const ANSICHAR* Interfaces[1] = {"/Script/FieldNotification.NotifyFieldValueChanged"};
		Rureal::Interop::FRsScriptClassDescriptor Descriptor;

		explicit FFieldNotifyFixtureDescriptor(const FString& ClassName)
			: ClassNameUtf8(*ClassName)
			, BasePathUtf8(TEXT("/Script/Engine.DataAsset"))
			, Properties{}
			, Descriptor{}
		{
			using namespace Rureal::Interop;

			Properties[0].Name = IntValueName;
			Properties[0].Kind = static_cast<uint32>(EScriptTypeKind::Int32);
			Properties[0].Flags = static_cast<uint32>(EScriptPropertyFlags::BlueprintVisible);

			// Deliberately unsupported by the adapter: it proves BindToField
			// rejects a real reflected field rather than trusting the name.
			Properties[1].Name = ContainerValueName;
			Properties[1].Kind = static_cast<uint32>(EScriptTypeKind::Array);
			Properties[1].InnerKind = static_cast<uint32>(EScriptTypeKind::Int32);
			Properties[1].Flags = static_cast<uint32>(EScriptPropertyFlags::BlueprintVisible);

			auto AddField = [this](int32 Index, const ANSICHAR* Name, EScriptTypeKind Kind)
			{
				Properties[Index].Name = Name;
				Properties[Index].Kind = static_cast<uint32>(Kind);
				Properties[Index].Flags = static_cast<uint32>(EScriptPropertyFlags::BlueprintVisible);
			};
			AddField(2, "AdjustedValue", EScriptTypeKind::Int32);
			AddField(3, "ReadOnlyValue", EScriptTypeKind::Int32);
			Properties[3].Flags |= static_cast<uint32>(EScriptPropertyFlags::BlueprintReadOnly);
			AddField(4, "WideValue", EScriptTypeKind::Int64);
			AddField(5, "TruthValue", EScriptTypeKind::Bool);
			AddField(6, "StringValue", EScriptTypeKind::String);
			AddField(7, "NameValue", EScriptTypeKind::Name);
			AddField(8, "GetterOnly", EScriptTypeKind::Int32);
			AddField(9, "SetterOnly", EScriptTypeKind::Int32);
			AddField(10, "HiddenValue", EScriptTypeKind::Int32);
			Properties[10].Flags = 0;
			AddField(11, "MetadataOnly", EScriptTypeKind::Int32);
			Properties[11].Metadata = &Metadata;
			Properties[11].MetadataCount = 1;

			Slots[0].Name = "ReturnValue";
			Slots[0].Kind = static_cast<uint32>(EScriptTypeKind::Int32);
			Slots[0].Flags = static_cast<uint32>(EScriptParamFlags::Return);
			Slots[1].Name = "Input";
			Slots[1].Kind = static_cast<uint32>(EScriptTypeKind::Int32);
			Accessors[0].Name = "ReadAdjustedValue";
			Accessors[0].Flags = static_cast<uint32>(EScriptFunctionFlags::BlueprintPure);
			Accessors[0].Params = &Slots[0];
			Accessors[0].ParamCount = 1;
			Accessors[0].Invoke = &ReadNotifyFixture;
			Accessors[1].Name = "WriteAdjustedValue";
			Accessors[1].Params = &Slots[1];
			Accessors[1].ParamCount = 1;
			Accessors[1].Invoke = &WriteNotifyFixture;
			Properties[2].Getter = Properties[8].Getter = Accessors[0].Name;
			Properties[2].Setter = Properties[9].Setter = Accessors[1].Name;

			Descriptor.AbiVersion = ScriptAbiVersion;
			Descriptor.Size = sizeof(Descriptor);
			Descriptor.ClassName = ClassNameUtf8.Get();
			Descriptor.BaseClassPath = BasePathUtf8.Get();
			Descriptor.Functions = Accessors;
			Descriptor.FunctionCount = UE_ARRAY_COUNT(Accessors);
			Descriptor.Properties = Properties;
			Descriptor.PropertyCount = UE_ARRAY_COUNT(Properties);
			Descriptor.CreateInstance = &FieldNotifyFixtureInstance;
			Descriptor.DestroyInstance = &FieldNotifyFixtureInstance;
		}
	};

	void ReleaseFieldNotifyFixture(void* Owner)
	{
		delete static_cast<FFieldNotifyFixtureDescriptor*>(Owner);
	}

	void FieldNotifyFixtureInstance(uint64)
	{
	}
}

bool FRsFieldNotifyAdapterTest::RunTest(const FString& Parameters)
{
	(void)Parameters;
	using namespace Rureal::Interop;

	if (!TestTrue(TEXT("FieldNotify runs on the game thread"), IsInGameThread()))
	{
		return false;
	}

	FRurealRuntimeHost& Host = FRurealModule::Get().GetRuntimeHost();
	const FString Suffix = FGuid::NewGuid().ToString(EGuidFormats::Digits);
	const FString ClassName = FString::Printf(TEXT("URsFieldNotifyAdapterFixture%s"), *Suffix);
	const FName FieldName(UTF8_TO_TCHAR(IntValueName));
	const FName ContainerFieldName(UTF8_TO_TCHAR(ContainerValueName));

	// V2 makes ownership explicit: success transfers the descriptor to the host,
	// failure leaves it here. The class is unique per run, so a rerun cannot
	// collide with a class published by an earlier automation pass.
	auto* Fixture = new FFieldNotifyFixtureDescriptor(ClassName);
	if (!Host.RegisterScriptClassV2(&Fixture->Descriptor, Fixture, &ReleaseFieldNotifyFixture))
	{
		delete Fixture;
		AddError(TEXT("Register a dynamic script class with a reflected int32 field"));
		return false;
	}

	URsClass* FixtureClass = Host.FindScriptClass(FName(*ClassName));
	if (!TestNotNull(TEXT("The script class is published"), FixtureClass))
	{
		return false;
	}

	TestFalse(TEXT("The script class does not advertise the native interface"),
		FixtureClass->ImplementsInterface(UNotifyFieldValueChanged::StaticClass()));
	const FIntProperty* Reflected = FindFProperty<FIntProperty>(FixtureClass, FieldName);
	if (!TestTrue(TEXT("The script field is a reflected Blueprint-visible int32"),
		Reflected != nullptr && Reflected->HasAnyPropertyFlags(CPF_BlueprintVisible)))
	{
		return false;
	}

	TStrongObjectPtr<UObject> Target(NewObject<UObject>(GetTransientPackage(), FixtureClass));
	if (!TestNotNull(TEXT("Create a script instance"), Target.Get()))
	{
		return false;
	}

	TStrongObjectPtr<URsFieldNotifyAdapter> Adapter(
		NewObject<URsFieldNotifyAdapter>(GetTransientPackage()));
	if (!TestNotNull(TEXT("Create the native adapter"), Adapter.Get()))
	{
		return false;
	}

	const TScriptInterface<INotifyFieldValueChanged> NotifyInterface(Adapter.Get());
	TestTrue(TEXT("The adapter exposes the native FieldNotify interface"),
		NotifyInterface.GetObject() == Adapter.Get() && NotifyInterface.GetInterface() != nullptr);

	TestFalse(TEXT("A null target is rejected"), Adapter->BindToField(nullptr, FieldName));
	TestFalse(TEXT("A missing field is rejected"),
		Adapter->BindToField(Target.Get(), FName(TEXT("Missing"))));
	TestFalse(TEXT("A container field is rejected"),
		Adapter->BindToField(Target.Get(), ContainerFieldName));
	TestFalse(TEXT("A failed bind leaves the adapter unbound"), Adapter->IsBound());

	if (!TestTrue(TEXT("Bind to the reflected script int32 field"),
		Adapter->BindToField(Target.Get(), FieldName)))
	{
		return false;
	}
	TestTrue(TEXT("The adapter reports the bound target"), Adapter->GetTarget() == Target.Get());
	TestEqual(TEXT("The adapter reports the bound field name"), Adapter->GetFieldName(), FieldName);
	TestTrue(TEXT("The adapter publishes a valid field id"), Adapter->GetFieldId().IsValid());
	TestEqual(TEXT("The published field id uses the script field name"),
		Adapter->GetFieldId().GetName(), FieldName);

	const UE::FieldNotification::FFieldId Resolved = Adapter->GetFieldNotificationDescriptor()
		.GetField(Adapter->GetClass(), FieldName);
	TestTrue(TEXT("The standard FieldNotify descriptor resolves the script field"),
		Resolved == Adapter->GetFieldId());

	int32 Value = -1;
	TestTrue(TEXT("Read the initial value"), Adapter->GetInt32(Value));
	TestEqual(TEXT("The script property starts at zero"), Value, 0);

	int32 NotificationCount = 0;
	UObject* NotifiedObject = nullptr;
	FName NotifiedField;
	URsFieldNotifyAdapter::FFieldValueChangedDelegate Delegate =
		URsFieldNotifyAdapter::FFieldValueChangedDelegate::CreateLambda(
			[&NotificationCount, &NotifiedObject, &NotifiedField](
				UObject* Object, UE::FieldNotification::FFieldId InField)
			{
				++NotificationCount;
				NotifiedObject = Object;
				NotifiedField = InField.GetName();
			});

	TestFalse(TEXT("Subscribing with a different field id is rejected"),
		Adapter->AddFieldValueChangedDelegate(
			UE::FieldNotification::FFieldId(FName(TEXT("Other")), 0), Delegate).IsValid());

	const FDelegateHandle Handle =
		Adapter->AddFieldValueChangedDelegate(Adapter->GetFieldId(), Delegate);
	if (!TestTrue(TEXT("Subscribe to the script field"), Handle.IsValid()))
	{
		return false;
	}

	const UE::FieldNotification::FFieldId WrongIndex(FieldName, 17);
	TestFalse(TEXT("Same name but wrong bit cannot subscribe"), Adapter->AddFieldValueChangedDelegate(WrongIndex, Delegate).IsValid());
	TestFalse(TEXT("Wrong bit cannot remove a valid delegate"), Adapter->RemoveFieldValueChangedDelegate(WrongIndex, Handle));
	Adapter->BroadcastFieldValueChanged(WrongIndex);
	TestTrue(TEXT("Repeated subscription by handle is idempotent"),
		Adapter->AddFieldValueChangedDelegate(Adapter->GetFieldId(), Delegate) == Handle);
	TestTrue(TEXT("Writing the current value succeeds"), Adapter->SetInt32(0));
	TestEqual(TEXT("An unchanged write does not notify"), NotificationCount, 0);

	TestTrue(TEXT("Writing a new value succeeds"), Adapter->SetInt32(42));
	Value = -1;
	TestTrue(TEXT("Read the updated value"), Adapter->GetInt32(Value));
	TestEqual(TEXT("The target storage contains the new value"), Value, 42);
	TestEqual(TEXT("The reflected property itself changed"),
		Reflected->GetPropertyValue_InContainer(Target.Get()), 42);
	TestEqual(TEXT("The script field notifies exactly once"), NotificationCount, 1);
	TestTrue(TEXT("The adapter is the notifying object"), NotifiedObject == Adapter.Get());
	TestEqual(TEXT("The notification carries the script field name"), NotifiedField, FieldName);

	TestTrue(TEXT("Writing the current value again succeeds"), Adapter->SetInt32(42));
	TestEqual(TEXT("An unchanged write does not add a notification"), NotificationCount, 1);

	Adapter->NotifyFieldChanged();
	TestEqual(TEXT("Explicit notification does not require a write"), NotificationCount, 2);

	TestTrue(TEXT("Remove the subscription"),
		Adapter->RemoveFieldValueChangedDelegate(Adapter->GetFieldId(), Handle));
	TestFalse(TEXT("A removed handle cannot remove anything else"),
		Adapter->RemoveFieldValueChangedDelegate(Adapter->GetFieldId(), Handle));
	TestTrue(TEXT("Writing after removal succeeds"), Adapter->SetInt32(43));
	TestEqual(TEXT("A removed subscription is not notified"), NotificationCount, 2);

	TStrongObjectPtr<UObject> ListenerOwner(NewObject<UGameInstance>(GetTransientPackage()));
	int32 WeakNotificationCount = 0;
	URsFieldNotifyAdapter::FFieldValueChangedDelegate WeakDelegate =
		URsFieldNotifyAdapter::FFieldValueChangedDelegate::CreateWeakLambda(
			ListenerOwner.Get(),
			[&WeakNotificationCount](UObject*, UE::FieldNotification::FFieldId)
			{
				++WeakNotificationCount;
			});

	TestTrue(TEXT("Subscribe a user-object-bound delegate"),
		Adapter->AddFieldValueChangedDelegate(Adapter->GetFieldId(), WeakDelegate).IsValid());
	TestEqual(TEXT("Remove subscriptions by user object"),
		Adapter->RemoveAllFieldValueChangedDelegates(ListenerOwner.Get()), 1);
	TestTrue(TEXT("Writing after bulk removal succeeds"), Adapter->SetInt32(44));
	TestEqual(TEXT("A bulk-removed subscription is not notified"), WeakNotificationCount, 0);

	Adapter->Unbind();
	TestFalse(TEXT("Unbind clears the binding"), Adapter->IsBound());
	TestFalse(TEXT("An unbound adapter has no field id"), Adapter->GetFieldId().IsValid());
	TestFalse(TEXT("An unbound adapter cannot read"), Adapter->GetInt32(Value));
	TestFalse(TEXT("An unbound adapter cannot write"), Adapter->SetInt32(45));
	TestNull(TEXT("An unbound adapter has no target"), Adapter->GetTarget());
	TestEqual(TEXT("An unbound adapter has no field name"), Adapter->GetFieldName(), FName(NAME_None));

	// Replacing the class-local descriptor policy must invalidate an adapter that still points
	// at the previous route, even when the target and reflected property remain unchanged.
	if (!TestTrue(TEXT("Rebind before replacing the class policy"),
		Adapter->BindToField(Target.Get(), FieldName)))
	{
		return false;
	}
	const UE::FieldNotification::FFieldId OldPolicyId = Adapter->GetFieldId();
	int32 PolicyCalls = 0;
	TestTrue(TEXT("Subscribe to the pre-replacement policy"),
		Adapter->AddFieldValueChangedDelegate(Adapter->GetFieldId(),
			URsFieldNotifyAdapter::FFieldValueChangedDelegate::CreateLambda(
				[&PolicyCalls](UObject*, UE::FieldNotification::FFieldId) { ++PolicyCalls; })).IsValid());
	int32 PolicyValue = 0;
	TestTrue(TEXT("Read through the pre-replacement policy"), Adapter->GetInt32(PolicyValue));
	TestTrue(TEXT("Write through the pre-replacement policy"), Adapter->SetInt32(PolicyValue + 1));
	TestEqual(TEXT("The pre-replacement policy notified once"), PolicyCalls, 1);
	FString PolicyError;
	TestTrue(TEXT("Install a replacement class-local route policy"),
		URsFieldNotifyAdapterBinding::Install(*FixtureClass, Fixture->Descriptor, PolicyError));
	TestTrue(TEXT("Policy replacement reports no error"), PolicyError.IsEmpty());
	TestFalse(TEXT("An adapter tied to the replaced descriptor fails closed"), Adapter->IsBound());
	TestFalse(TEXT("The replaced descriptor advertises no field id"), Adapter->GetFieldId().IsValid());
	TestFalse(TEXT("The replaced descriptor cannot read"), Adapter->GetInt32(PolicyValue));
	TestFalse(TEXT("The replaced descriptor cannot write"), Adapter->SetInt32(PolicyValue + 2));
	TestFalse(TEXT("The replaced descriptor no longer resolves through FieldNotify"), Adapter->GetFieldNotificationDescriptor()
		.GetField(Adapter->GetClass(), FieldName).IsValid());
	Adapter->BroadcastFieldValueChanged(OldPolicyId);
	Adapter->NotifyFieldChanged();
	TestEqual(TEXT("Stale-id and explicit notification after descriptor replacement are suppressed"), PolicyCalls, 1);
	TestTrue(TEXT("A fresh adapter binds through the replacement policy"),
		Adapter->BindToField(Target.Get(), FieldName));
	TestTrue(TEXT("The fresh binding subscribes"),
		Adapter->AddFieldValueChangedDelegate(Adapter->GetFieldId(),
			URsFieldNotifyAdapter::FFieldValueChangedDelegate::CreateLambda(
				[&PolicyCalls](UObject*, UE::FieldNotification::FFieldId) { ++PolicyCalls; })).IsValid());
	TestTrue(TEXT("Read through the replacement policy"), Adapter->GetInt32(PolicyValue));
	TestTrue(TEXT("Write through the replacement policy"), Adapter->SetInt32(PolicyValue + 1));
	TestEqual(TEXT("The replacement policy notified once"), PolicyCalls, 2);
	Adapter->Unbind();

	return true;
}

IMPLEMENT_SIMPLE_AUTOMATION_TEST(FRsFieldNotifySafetyTest, "Rureal.Runtime.FieldNotifyAdapterSafety",
	EAutomationTestFlags::EditorContext | EAutomationTestFlags::ClientContext | EAutomationTestFlags::EngineFilter)

bool FRsFieldNotifySafetyTest::RunTest(const FString& Parameters)
{
	(void)Parameters;
	using FDelegate = URsFieldNotifyAdapter::FFieldValueChangedDelegate;
	using UE::FieldNotification::FFieldId;
	if (!TestTrue(TEXT("Field access runs on the game thread"), IsInGameThread()))
	{
		return false;
	}
#if WITH_EDITOR
	TGuardValue<bool> AllowExecution(GAllowActorScriptExecutionInEditor, true);
#endif
	FRurealRuntimeHost& Host = FRurealModule::Get().GetRuntimeHost();
	const FString Name = TEXT("URsFieldNotifySafety") + FGuid::NewGuid().ToString(EGuidFormats::Digits);
	auto* Fixture = new FFieldNotifyFixtureDescriptor(Name);
	if (!Host.RegisterScriptClassV2(&Fixture->Descriptor, Fixture, &ReleaseFieldNotifyFixture))
	{
		delete Fixture;
		AddError(TEXT("Register the typed/accessor fixture"));
		return false;
	}
	URsClass* Class = Host.FindScriptClass(FName(*Name));
	if (!TestNotNull(TEXT("Typed script class is published"), Class))
	{
		return false;
	}
	TStrongObjectPtr<UObject> Target(NewObject<UObject>(GetTransientPackage(), Class));
	TStrongObjectPtr<UObject> Other(NewObject<UObject>(GetTransientPackage(), Class));
	TStrongObjectPtr<URsFieldNotifyAdapter> Adapter(NewObject<URsFieldNotifyAdapter>());
	const FName Adjusted(TEXT("AdjustedValue"));
	const auto* Storage = FindFProperty<FIntProperty>(Class, Adjusted);
	if (!TestTrue(TEXT("Independent script receivers and field storage"), Target.IsValid() && Other.IsValid()
		&& Adapter.IsValid() && Storage && Target.Get() != Other.Get()))
	{
		return false;
	}
	TestFalse(TEXT("The CDO cannot be a write target"), Adapter->BindToField(Class->GetDefaultObject(), Adjusted));
	for (const TCHAR* Rejected : {TEXT("HiddenValue"), TEXT("ReadOnlyValue"), TEXT("GetterOnly"), TEXT("SetterOnly"),
		TEXT("ContainerValue"), TEXT("MetadataOnly")})
	{
		TestFalse(FString(TEXT("No raw access to ")) + Rejected, Adapter->BindToField(Target.Get(), FName(Rejected)));
	}
	if (!TestTrue(TEXT("Bind the paired declared accessors"), Adapter->BindToField(Target.Get(), Adjusted)))
	{
		return false;
	}
	const FFieldId Id = Adapter->GetFieldId();
	int32 Calls = 0;
	int32 Observed = -1;
	bool bReentrantWrite = false;
	bool bReentrantBind = false;
	const FDelegateHandle Handle = Adapter->AddFieldValueChangedDelegate(Id, FDelegate::CreateLambda(
		[&](UObject* Sender, FFieldId Field)
		{
			++Calls;
			TestTrue(TEXT("Subscribers observe the adapter, exact id and final getter value"),
				Sender == Adapter.Get() && Field.GetName() == Adjusted && Field.GetIndex() == 0 && Adapter->GetInt32(Observed));
			if (Calls == 1)
			{
				Adapter->NotifyFieldChanged();
				bReentrantWrite = Adapter->SetInt32(61);
				bReentrantBind = Adapter->BindToField(Other.Get(), Adjusted);
			}
		}));
	int32 Value = -77;
	TestTrue(TEXT("Initial getter transforms storage zero to ten"), Handle.IsValid() && Adapter->GetInt32(Value) && Value == 10);
	TestTrue(TEXT("Equal visible values skip the setter"), Adapter->SetInt32(10));
	TestEqual(TEXT("No redundant setter entry"), Host.GetFunctionInvokeCount(FName(*Name), TEXT("WriteAdjustedValue")), 0);
	TestTrue(TEXT("The setter clamps, then the getter publishes the actual value"), Adapter->SetInt32(150));
	TestTrue(TEXT("Exactly one signal after normalization, no recursive publication"), Calls == 1 && Observed == 99
		&& !bReentrantWrite && !bReentrantBind && Adapter->GetTarget() == Target.Get());
	TestEqual(TEXT("The setter stored its transformed rather than requested value"), Storage->GetPropertyValue_InContainer(Target.Get()), 89);
	TestEqual(TEXT("The sibling instance is untouched"), Storage->GetPropertyValue_InContainer(Other.Get()), 0);
	TestTrue(TEXT("A different input may normalize to the same value"), Adapter->SetInt32(201));
	TestEqual(TEXT("No signal for a normalized no-op"), Calls, 1);
	TestEqual(TEXT("Both non-equal inputs reached the script setter"), Host.GetFunctionInvokeCount(FName(*Name), TEXT("WriteAdjustedValue")), 2);
	TestFalse(TEXT("Failed getter readback refuses publication after a setter side effect"), Adapter->SetInt32(-1));
	TestEqual(TEXT("A failed readback did not publish a notification"), Calls, 1);
	TestEqual(TEXT("The adapter cannot roll back an already completed setter"), Storage->GetPropertyValue_InContainer(Target.Get()), -1);
	Value = -77;
	TestFalse(TEXT("In-flight invalidation refuses a staged getter result"), Adapter->GetInt32(Value));
	TestEqual(TEXT("Failed read leaves the caller's value intact"), Value, -77);
	TestFalse(TEXT("A failed pre-read cannot start the setter"), Adapter->SetInt32(30));
	TestEqual(TEXT("Failed access does not signal"), Calls, 1);
	TestEqual(TEXT("The failed pre-read did not dispatch a setter"), Host.GetFunctionInvokeCount(FName(*Name), TEXT("WriteAdjustedValue")), 3);
	TestEqual(TEXT("Failed access does not touch storage"), Storage->GetPropertyValue_InContainer(Target.Get()), -1);
	TestTrue(TEXT("Explicit rebind after a lifecycle change"), Adapter->BindToField(Other.Get(), Adjusted));
	TestFalse(TEXT("A handle from the previous binding cannot unsubscribe a new one"), Adapter->RemoveFieldValueChangedDelegate(Id, Handle));
	TestTrue(TEXT("Independent receiver uses the declared setter"), Adapter->SetInt32(47));
	TestEqual(TEXT("The old subscription was cleared by rebind"), Calls, 1);
	TestEqual(TEXT("The sibling now has its own stored value"), Storage->GetPropertyValue_InContainer(Other.Get()), 37);

	int32 TypedCalls = 0;
	auto Bind = [&](FName Field)
	{
		const bool bBound = Adapter->BindToField(Target.Get(), Field);
		const auto Subscription = Adapter->AddFieldValueChangedDelegate(Adapter->GetFieldId(), FDelegate::CreateLambda(
			[&, Field](UObject* Sender, FFieldId Changed)
			{
				TestTrue(TEXT("The typed signal is for the current binding"), Sender == Adapter.Get() && Changed.GetName() == Field);
				++TypedCalls;
			}));
		return bBound && Subscription.IsValid();
	};
	constexpr int64 Exact = 9007199254740993LL;
	int64 Wide = -1;
	bool bTruth = false;
	FString String;
	FName Result;
	TestTrue(TEXT("Exact int64 including the bit beyond double precision"), Bind(TEXT("WideValue"))
		&& Adapter->SetInt64(Exact) && Adapter->SetInt64(Exact) && Adapter->GetInt64(Wide) && Wide == Exact);
	TestFalse(TEXT("A mismatched int32 write is not a conversion"), Adapter->SetInt32(0));
	TestFalse(TEXT("A mismatched read is not a conversion"), Adapter->GetInt32(Value));
	TestTrue(TEXT("Bool round trip"), Bind(TEXT("TruthValue")) && Adapter->SetBool(true) && Adapter->SetBool(true)
		&& Adapter->GetBool(bTruth) && bTruth);
	TestTrue(TEXT("Owned Unicode string round trip"), Bind(TEXT("StringValue")) && Adapter->SetString(TEXT("场景/雪"))
		&& Adapter->SetString(TEXT("场景/雪")) && Adapter->GetString(String) && String == TEXT("场景/雪"));
	TestTrue(TEXT("Name equality uses UE identity"), Bind(TEXT("NameValue")) && Adapter->SetNameValue(TEXT("Probe"))
		&& Adapter->SetNameValue(TEXT("probe")) && Adapter->GetNameValue(Result) && Result == TEXT("Probe"));
	TestEqual(TEXT("Each typed change signals exactly once"), TypedCalls, 4);
	TestFalse(TEXT("Failed rebind discards a live binding"), Adapter->BindToField(Target.Get(), TEXT("Missing")));
	TestFalse(TEXT("Failed bind removes descriptor publication"), Adapter->GetFieldNotificationDescriptor()
		.GetField(Adapter->GetClass(), TEXT("NameValue")).IsValid());
	TestTrue(TEXT("Bind for teardown"), Adapter->BindToField(Other.Get(), Adjusted));
	int32 Teardowns = 0;
	Adapter->AddFieldValueChangedDelegate(Id, FDelegate::CreateLambda([&](UObject*, FFieldId)
	{
		++Teardowns;
		Adapter->Unbind();
		Adapter->Unbind();
	}));
	Adapter->NotifyFieldChanged();
	TestTrue(TEXT("Callback unbind is deferred safely and idempotent"), Teardowns == 1 && !Adapter->IsBound());
	TestTrue(TEXT("Bind before weak target expiration"), Bind(TEXT("TruthValue")));
	const auto WeakDelegate = FDelegate::CreateWeakLambda(Other.Get(), [&](UObject*, FFieldId) { ++TypedCalls; });
	TestTrue(TEXT("A user-bound delegate is installed"), Adapter->AddFieldValueChangedDelegate(Adapter->GetFieldId(), WeakDelegate).IsValid());
	TestEqual(TEXT("A different field cannot bulk-remove the delegate"), Adapter->RemoveAllFieldValueChangedDelegates(Id, Other.Get()), 0);
	TestEqual(TEXT("The exact field removes only that user's delegate"),
		Adapter->RemoveAllFieldValueChangedDelegates(Adapter->GetFieldId(), Other.Get()), 1);
	const FFieldId ExpiredId = Adapter->GetFieldId();
	UObject* Expiring = Target.Get();
	Target.Reset();
	Expiring->MarkAsGarbage();
	Adapter->BroadcastFieldValueChanged(ExpiredId);
	TestTrue(TEXT("An expired target is no longer advertised or writable"), !Adapter->IsBound() && !Adapter->GetTarget()
		&& !Adapter->GetFieldId().IsValid() && Adapter->GetFieldName().IsNone() && !Adapter->SetBool(false)
		&& !Adapter->GetBool(bTruth) && !Adapter->GetFieldNotificationDescriptor().GetField(Adapter->GetClass(), TEXT("TruthValue")).IsValid());
	TestEqual(TEXT("Expiration suppresses even explicit notification"), TypedCalls, 4);
	Adapter->Unbind();
	return true;
}

IMPLEMENT_SIMPLE_AUTOMATION_TEST(FRsFieldNotifyInterfaceRejectionTest, "Rureal.Runtime.FieldNotifyInterfaceRejection",
	EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

bool FRsFieldNotifyInterfaceRejectionTest::RunTest(const FString& Parameters)
{
	(void)Parameters;
	FRurealRuntimeHost& Host = FRurealModule::Get().GetRuntimeHost();
	const FString Name = TEXT("URsRejectNotifyInterface") + FGuid::NewGuid().ToString(EGuidFormats::Digits);
	auto* Owner = new FFieldNotifyFixtureDescriptor(Name);
	Owner->Descriptor.Interfaces = Owner->Interfaces;
	Owner->Descriptor.InterfaceCount = UE_ARRAY_COUNT(Owner->Interfaces);
	AddExpectedError(TEXT("cannot declare the native INotifyFieldValueChanged interface"), EAutomationExpectedErrorFlags::Contains, 1);
	const bool bAccepted = Host.RegisterScriptClassV2(&Owner->Descriptor, Owner, &ReleaseFieldNotifyFixture);
	if (!bAccepted)
	{
		delete Owner;
	}
	TestFalse(TEXT("The interface array cannot bypass descriptor FieldNotify rejection"), bAccepted);
	TestNull(TEXT("An invalid native interface is never published"), Host.FindScriptClass(FName(*Name)));
	return true;
}

#endif // WITH_DEV_AUTOMATION_TESTS

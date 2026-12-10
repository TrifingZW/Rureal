#include "Misc/AutomationTest.h"

#if WITH_DEV_AUTOMATION_TESTS

#include "Containers/StringConv.h"
#include "CoreGlobals.h"
#include "Interop/RsInterop.h"
#include "Misc/Guid.h"
#include "Runtime/RsFieldNotifyAdapter.h"
#include "Runtime/RsRuntimeHost.h"
#include "Rureal.h"
#include "Types/RsClass.h"
#include "UObject/Package.h"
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

	// Descriptors are owned by the host until its release callback runs. Keeping
	// the UTF-8 storage and the property table in the same allocation means a
	// queued registration cannot outlive the descriptor graph it borrowed.
	struct FFieldNotifyFixtureDescriptor
	{
		FTCHARToUTF8 ClassNameUtf8;
		FTCHARToUTF8 BasePathUtf8;
		Rureal::Interop::FRsScriptPropertyDescriptor Properties[2];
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

			Descriptor.AbiVersion = ScriptAbiVersion;
			Descriptor.Size = sizeof(Descriptor);
			Descriptor.ClassName = ClassNameUtf8.Get();
			Descriptor.BaseClassPath = BasePathUtf8.Get();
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
	TestFalse(TEXT("A non-int32 field is rejected"),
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

	return true;
}

#endif // WITH_DEV_AUTOMATION_TESTS

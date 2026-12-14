#include "Extensions/Replication/RurealReplicatedObject.h"

#if WITH_DEV_AUTOMATION_TESTS

#include "Components/SceneComponent.h"
#include "Engine/World.h"
#include "Extensions/Replication/RsReplicationTestObject.h"
#include "GameFramework/Actor.h"
#include "Misc/AutomationTest.h"
#include "Misc/Guid.h"
#include "Misc/ScopeExit.h"
#include "Net/RepLayout.h"
#include "Runtime/RsRuntimeHost.h"
#include "Rureal.h"
#include "Types/RsClass.h"
#include "UObject/CoreNet.h"
#include "UObject/StrongObjectPtr.h"
#include "UObject/UObjectGlobals.h"
#include "UObject/UnrealType.h"

IMPLEMENT_SIMPLE_AUTOMATION_TEST(FRsReplicationSubobjectLifecycleTest,
	"Rureal.Replication.SubobjectLifecycle",
	EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

namespace
{
	bool EnableRegisteredSubObjectList(UObject& Object)
	{
		FBoolProperty* const Flag = FindFProperty<FBoolProperty>(Object.GetClass(),
			TEXT("bReplicateUsingRegisteredSubObjectList"));
		if (Flag == nullptr)
		{
			return false;
		}
		Flag->SetPropertyValue_InContainer(&Object, true);
		return true;
	}
}

bool FRsReplicationSubobjectLifecycleTest::RunTest(const FString& Parameters)
{
	(void)Parameters;
	UWorld* const World = UWorld::CreateWorld(EWorldType::Game, false);
	if (!TestNotNull(TEXT("Transient game world"), World))
	{
		return false;
	}
	ON_SCOPE_EXIT { World->DestroyWorld(false); };

	FActorSpawnParameters Spawn;
	Spawn.SpawnCollisionHandlingOverride = ESpawnActorCollisionHandlingMethod::AlwaysSpawn;
	AActor* const Owner = World->SpawnActor<AActor>(AActor::StaticClass(), FTransform::Identity, Spawn);
	if (!TestNotNull(TEXT("Native owner actor"), Owner)
		|| !TestTrue(TEXT("Owner uses the registered subobject list"), EnableRegisteredSubObjectList(*Owner)))
	{
		return false;
	}
	Owner->SetReplicates(true);

	USceneComponent* const Host = NewObject<USceneComponent>(Owner, TEXT("SubobjectHost"));
	if (!TestNotNull(TEXT("Component host"), Host)
		|| !TestTrue(TEXT("Component uses the registered subobject list"), EnableRegisteredSubObjectList(*Host)))
	{
		return false;
	}
	Host->RegisterComponent();
	if (!TestTrue(TEXT("Component registers with the owner"), Host->IsRegistered()))
	{
		return false;
	}
	Host->SetIsReplicated(true);
	TestTrue(TEXT("Component is replication-enabled"), Host->GetIsReplicated());

	// Outered directly to the actor: the actor owns the registry entry.
	TStrongObjectPtr<URsReplicationTestObject> Direct(NewObject<URsReplicationTestObject>(Owner));
	// A nested non-Actor outer must still resolve the owning actor for world and RPC routing.
	TStrongObjectPtr<URsReplicationTestObject> Middle(NewObject<URsReplicationTestObject>(Host));
	TStrongObjectPtr<URsReplicationTestObject> Nested(NewObject<URsReplicationTestObject>(Middle.Get()));
	if (!TestTrue(TEXT("Direct subobject resolves its owning actor"), Direct->GetOwningActor() == Owner)
		|| !TestTrue(TEXT("Direct subobject resolves the world"), Direct->GetWorld() == World)
		|| !TestTrue(TEXT("Nested subobject resolves its owning actor"), Nested->GetOwningActor() == Owner)
		|| !TestTrue(TEXT("Nested subobject resolves the world"), Nested->GetWorld() == World))
	{
		return false;
	}
	TestTrue(TEXT("Replicated state supports networking"), Direct->IsSupportedForNetworking());
	Direct->ReplicationState = ERurealReplicationState::DoNotReplicate;
	TestFalse(TEXT("DoNotReplicate is not networkable"), Direct->IsSupportedForNetworking());
	Direct->ReplicationState = ERurealReplicationState::Replicates;

	UFunction* const ProbeFunction = URurealReplicatedObject::StaticClass()->FindFunctionByName(TEXT("DestroyObject"));
	if (!TestNotNull(TEXT("RPC probe function"), ProbeFunction))
	{
		return false;
	}
	// The nested plain-UObject outer must not change the callspace seen by the owning actor.
	TestEqual(TEXT("Nested subobject routes callspace through its owner"),
		Nested->GetFunctionCallspace(ProbeFunction, nullptr), Owner->GetFunctionCallspace(ProbeFunction, nullptr));
	// A transient world has no net driver: routing must fail instead of dispatching locally.
	TestFalse(TEXT("No net driver rejects remote dispatch"), Direct->CallRemoteFunction(ProbeFunction, nullptr, nullptr, nullptr));

	if (!TestTrue(TEXT("Register the direct subobject with the actor"), [&]
		{
			Owner->AddReplicatedSubObject(Direct.Get());
			return Owner->IsReplicatedSubObjectRegistered(Direct.Get());
		}()))
	{
		return false;
	}
	TestTrue(TEXT("Actor-level tear-off reports success"), Direct->TearOffOnRemotePeers());
	TestFalse(TEXT("Actor-level tear-off unregisters"), Owner->IsReplicatedSubObjectRegistered(Direct.Get()));
	Owner->AddReplicatedSubObject(Direct.Get());
	TestTrue(TEXT("Actor-level remote destroy reports success"), Direct->DestroyOnRemotePeers());
	TestFalse(TEXT("Actor-level remote destroy unregisters"), Owner->IsReplicatedSubObjectRegistered(Direct.Get()));

	Owner->AddReplicatedSubObject(Direct.Get());
	TestTrue(TEXT("DestroyObject unregisters before garbage"), [&]
		{
			Direct->DestroyObject();
			return !Owner->IsReplicatedSubObjectRegistered(Direct.Get()) && !IsValid(Direct.Get());
		}());

	if (!TestTrue(TEXT("Register the nested subobject with the component"), [&]
		{
			Host->AddReplicatedSubObject(Nested.Get());
			return Host->IsReplicatedSubObjectRegistered(Nested.Get());
		}()))
	{
		return false;
	}
	TestTrue(TEXT("Component-level tear-off reports success"), Nested->TearOffOnRemotePeers());
	TestFalse(TEXT("Component-level tear-off unregisters"), Host->IsReplicatedSubObjectRegistered(Nested.Get()));
	Host->AddReplicatedSubObject(Nested.Get());
	TestTrue(TEXT("Component-level remote destroy reports success"), Nested->DestroyOnRemotePeers());
	TestFalse(TEXT("Component-level remote destroy unregisters"), Host->IsReplicatedSubObjectRegistered(Nested.Get()));

	// Unregistered subobjects fail explicitly instead of silently issuing a no-op request.
	TStrongObjectPtr<URsReplicationTestObject> Unregistered(NewObject<URsReplicationTestObject>(Owner));
	TestFalse(TEXT("Unregistered tear-off fails"), Unregistered->TearOffOnRemotePeers());
	TestFalse(TEXT("Unregistered remote destroy fails"), Unregistered->DestroyOnRemotePeers());
	return true;
}

namespace
{
	void CreateReplicatedUObject(uint64) {}
	void DestroyReplicatedUObject(uint64) {}
}

IMPLEMENT_SIMPLE_AUTOMATION_TEST(FRsReplicationSubobjectPropertyTest,
	"Rureal.Replication.SubobjectProperties",
	EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

bool FRsReplicationSubobjectPropertyTest::RunTest(const FString& Parameters)
{
	(void)Parameters;
	using namespace Rureal::Interop;
	FRurealRuntimeHost& Host = FRurealModule::Get().GetRuntimeHost();
	const FString Suffix = FGuid::NewGuid().ToString(EGuidFormats::Digits);
	const FString Name = FString::Printf(TEXT("URsReplicatedSubobject%s"), *Suffix);
	FTCHARToUTF8 NameUtf8(*Name);
	FTCHARToUTF8 BaseUtf8(TEXT("/Script/Rureal.RurealReplicatedObject"));
	FRsScriptPropertyDescriptor CounterField{};
	CounterField.Name = "Counter";
	CounterField.Kind = static_cast<uint32>(EScriptTypeKind::Int32);
	CounterField.Flags = static_cast<uint32>(EScriptPropertyFlags::Replicated);
	FRsScriptClassDescriptor Descriptor{};
	Descriptor.AbiVersion = ScriptAbiVersion;
	Descriptor.Size = sizeof(Descriptor);
	Descriptor.ClassName = NameUtf8.Get();
	Descriptor.BaseClassPath = BaseUtf8.Get();
	Descriptor.Properties = &CounterField;
	Descriptor.PropertyCount = 1;
	Descriptor.CreateInstance = &CreateReplicatedUObject;
	Descriptor.DestroyInstance = &DestroyReplicatedUObject;
	Descriptor.FeatureFlags = ScriptClassFeatures::DeclaredInstanceState;
	if (!TestTrue(TEXT("Register the replicated UObject class"), Host.RegisterScriptClass(&Descriptor)))
	{
		return false;
	}
	URsClass* const Class = Host.FindScriptClass(FName(*Name));
	FIntProperty* const Counter = Class != nullptr ? FindFProperty<FIntProperty>(Class, TEXT("Counter")) : nullptr;
	if (!TestTrue(TEXT("Published UObject class and property"), Class != nullptr && Counter != nullptr
		&& Class->IsChildOf(URurealReplicatedObject::StaticClass())))
	{
		return false;
	}
	TStrongObjectPtr<URurealReplicatedObject> Source(NewObject<URurealReplicatedObject>(GetTransientPackage(), Class));
	TStrongObjectPtr<URurealReplicatedObject> Target(NewObject<URurealReplicatedObject>(GetTransientPackage(), Class));
	if (!TestTrue(TEXT("Two replicated UObject instances"),
		Source.IsValid() && Target.IsValid() && Source.Get() != Target.Get()))
	{
		return false;
	}
	TArray<FLifetimeProperty> Lifetime;
	Source->GetLifetimeReplicatedProps(Lifetime);
	TestTrue(TEXT("Non-Actor lifetime list carries the replicated field"),
		Lifetime.ContainsByPredicate([Counter](const FLifetimeProperty& Slot)
		{
			return Slot.RepIndex == Counter->RepIndex;
		}));
	const TSharedPtr<FRepLayout> Layout = FRepLayout::CreateFromClass(Class);
	if (!TestTrue(TEXT("Non-Actor replication layout"), Layout.IsValid()))
	{
		return false;
	}
	Counter->SetPropertyValue_InContainer(Source.Get(), 321);
	FNetBitWriter Writer(nullptr, 4096);
	Layout->SerializeObjectReplicatedProperties(Source.Get(), Writer);
	FNetBitReader Reader(nullptr, Writer.GetData(), Writer.GetNumBits());
	Layout->SerializeObjectReplicatedProperties(Target.Get(), Reader);
	TestTrue(TEXT("Non-Actor property roundtrip"), !Writer.IsError() && !Reader.IsError()
		&& Counter->GetPropertyValue_InContainer(Target.Get()) == 321);
	return true;
}

#endif // WITH_DEV_AUTOMATION_TESTS

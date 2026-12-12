#include "Extensions/Replication/RsReplicationActor.h"

#if WITH_DEV_AUTOMATION_TESTS

#include "Engine/World.h"
#include "Misc/AutomationTest.h"
#include "Misc/ScopeExit.h"
#include "Net/Core/PropertyConditions/PropertyConditions.h"
#include "Net/Core/PropertyConditions/RepChangedPropertyTracker.h"
#include "Runtime/RsObjectId.h"
#include "Runtime/RsRuntimeHost.h"
#include "Rureal.h"
#include "Types/RsClass.h"
#include "UObject/UnrealType.h"

namespace Rureal::ReplicationTest
{
	// The native probe uses the same ABI as the macro. No class key or global mask.
	static TMap<uint64, uint32> Masks;
	static uint64 LastQuery = 0;

	static uint32 Query(uint64 Id)
	{
		LastQuery = Id;
		return Masks.FindRef(Id);
	}

	static void Create(uint64 Id) { Masks.FindOrAdd(Id) = 0; }
	static void Destroy(uint64 Id) { Masks.Remove(Id); }
}

IMPLEMENT_SIMPLE_AUTOMATION_TEST(FRsReplicationConditionsTest, "Rureal.Runtime.Replication.InstanceConditions",
	EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

bool FRsReplicationConditionsTest::RunTest(const FString& Parameters)
{
	(void)Parameters;
	using namespace Rureal::Interop;
	using namespace Rureal::ReplicationTest;
	FRsScriptPropertyDescriptor Fields[3] = {};
	for (auto& Field : Fields)
	{
		Field.Kind = static_cast<uint32>(EScriptTypeKind::Int32);
		Field.Flags = static_cast<uint32>(EScriptPropertyFlags::Replicated);
	}
	Fields[0].Name = "FirstGate";
	Fields[0].LifetimeCondition = "Custom";
	Fields[1].Name = "Control";
	Fields[1].LifetimeCondition = "OwnerOnly";
	Fields[2].Name = "LastGate";
	Fields[2].LifetimeCondition = "COND_Custom";
	FRsScriptClassDescriptor Descriptor = {};
	Descriptor.AbiVersion = ScriptAbiVersion;
	Descriptor.Size = sizeof(Descriptor);
	Descriptor.ClassName = "ARsNativeConditionProbe";
	Descriptor.BaseClassPath = "/Script/Rureal.RsReplicationActor";
	Descriptor.CreateInstance = &Create;
	Descriptor.DestroyInstance = &Destroy;
	Descriptor.Properties = Fields;
	Descriptor.PropertyCount = UE_ARRAY_COUNT(Fields);

	FString Reason;
	URsClass* Scratch = NewObject<URsClass>(GetTransientPackage());
	Scratch->SetSuperStruct(ARsReplicationActor::StaticClass());
	TestFalse(TEXT("Missing callback rejected"), Scratch->ConfigureCustomReplication(Descriptor, Reason));
	Descriptor.GetCustomReplicationState = &Query;
	Fields[0].Flags = 0;
	TestFalse(TEXT("Non-replicated Custom rejected"), Scratch->ConfigureCustomReplication(Descriptor, Reason));
	Fields[0].Flags = Fields[1].Flags;
	TestTrue(TEXT("Paired callback and both Custom spellings"), Scratch->ConfigureCustomReplication(Descriptor, Reason));
	TestTrue(TEXT("Repeated configuration is idempotent"), Scratch->ConfigureCustomReplication(Descriptor, Reason));
	Scratch->UnbindCustomReplication();
	URsClass* WrongBase = NewObject<URsClass>(GetTransientPackage());
	WrongBase->SetSuperStruct(AActor::StaticClass());
	TestFalse(TEXT("Plain actor cannot supply the hook"), WrongBase->ConfigureCustomReplication(Descriptor, Reason));

	FRurealRuntimeHost& Host = FRurealModule::Get().GetRuntimeHost();
	const FName Name(TEXT("ARsNativeConditionProbe"));
	if (Host.FindScriptClass(Name) == nullptr && !TestTrue(TEXT("Register the probe"), Host.RegisterScriptClass(&Descriptor)))
	{
		return false;
	}
	URsClass* Class = Host.FindScriptClass(Name);
	if (!TestNotNull(TEXT("Published probe"), Class) || !TestTrue(TEXT("Adapter base"), Class->IsChildOf(ARsReplicationActor::StaticClass())))
	{
		return false;
	}
	const FProperty* First = FindFProperty<FIntProperty>(Class, TEXT("FirstGate"));
	const FProperty* Last = FindFProperty<FIntProperty>(Class, TEXT("LastGate"));
	const FProperty* Control = FindFProperty<FIntProperty>(Class, TEXT("Control"));
	if (!TestTrue(TEXT("All three fields in ClassReps"), First && Last && Control
		&& Class->ClassReps.IsValidIndex(First->RepIndex) && Class->ClassReps[First->RepIndex].Property == First
		&& Class->ClassReps.IsValidIndex(Last->RepIndex) && Class->ClassReps[Last->RepIndex].Property == Last
		&& Class->ClassReps.IsValidIndex(Control->RepIndex) && Class->ClassReps[Control->RepIndex].Property == Control))
	{
		return false;
	}
	TArray<FLifetimeProperty> Lifetime;
	Class->GetLifetimeBlueprintReplicationList(Lifetime);
	const auto Matches = [&Lifetime](const FProperty* Field, ELifetimeCondition Condition)
	{
		return Lifetime.ContainsByPredicate([=](const FLifetimeProperty& Slot)
		{
			return Slot.RepIndex == Field->RepIndex && Slot.Condition == Condition;
		});
	};
	TestTrue(TEXT("Both Custom fields and the interleaved lifetime survive linking"), Lifetime.Num() == 3
		&& Matches(First, COND_Custom) && Matches(Last, COND_Custom) && Matches(Control, COND_OwnerOnly));

	LastQuery = 0;
	FCustomPropertyConditionState Defaults(Class->ClassReps.Num());
	const ARsReplicationActor* CDO = Class->GetDefaultObject<ARsReplicationActor>();
	CDO->GetReplicatedCustomConditionState(Defaults);
	TestTrue(TEXT("CDO never enters Rust or opens either gate"), LastQuery == 0
		&& !Defaults.GetActiveState(First->RepIndex) && !Defaults.GetActiveState(Last->RepIndex));

	TArray<FLifetimeProperty> ActorLifetime;
	CDO->GetLifetimeReplicatedProps(ActorLifetime);
	TestTrue(TEXT("Actor lifetime list polls both script Custom fields"),
		ActorLifetime.FilterByPredicate([=](const FLifetimeProperty& Slot)
		{
			return (Slot.RepIndex == First->RepIndex || Slot.RepIndex == Last->RepIndex)
				&& Slot.Condition == COND_Custom && !Slot.bIsPushBased;
		}).Num() == 2);

	UWorld* World = UWorld::CreateWorld(EWorldType::Game, false);
	if (!TestNotNull(TEXT("Transient game world"), World))
	{
		return false;
	}
	ON_SCOPE_EXIT { World->DestroyWorld(false); };
	FActorSpawnParameters Spawn;
	Spawn.SpawnCollisionHandlingOverride = ESpawnActorCollisionHandlingMethod::AlwaysSpawn;
	ARsReplicationActor* A = World->SpawnActor<ARsReplicationActor>(Class, FTransform::Identity, Spawn);
	ARsReplicationActor* B = World->SpawnActor<ARsReplicationActor>(Class, FTransform::Identity, Spawn);
	if (!TestTrue(TEXT("Two instances"), IsValid(A) && IsValid(B) && A != B))
	{
		return false;
	}
	const uint64 IdA = MakeObjectId(A);
	const uint64 IdB = MakeObjectId(B);
	if (!TestTrue(TEXT("Two instance lifecycle keys"), IdA != IdB && Masks.Contains(IdA) && Masks.Contains(IdB)))
	{
		return false;
	}
	Masks[IdA] = 1;
	Masks[IdB] = 2;
	FCustomPropertyConditionState InitialA(Class->ClassReps.Num());
	FCustomPropertyConditionState InitialB(Class->ClassReps.Num());
	FCustomPropertyConditionState NativeA(Class->ClassReps.Num());
	A->AActor::GetReplicatedCustomConditionState(NativeA);
	A->GetReplicatedCustomConditionState(InitialA);
	TestEqual(TEXT("Initial query uses A"), LastQuery, IdA);
	for (int32 Index = 0; Index < AActor::StaticClass()->ClassReps.Num(); ++Index)
	{
		const uint16 RepIndex = static_cast<uint16>(Index);
		TestEqual(TEXT("Native Actor condition unchanged"), InitialA.GetActiveState(RepIndex), NativeA.GetActiveState(RepIndex));
	}
	B->GetReplicatedCustomConditionState(InitialB);
	TestEqual(TEXT("Initial query uses B"), LastQuery, IdB);
	TestTrue(TEXT("Opposite initial gates, ordinary control untouched"),
		InitialA.GetActiveState(First->RepIndex) && !InitialA.GetActiveState(Last->RepIndex)
		&& !InitialB.GetActiveState(First->RepIndex) && InitialB.GetActiveState(Last->RepIndex)
		&& InitialA.GetActiveState(Control->RepIndex) && InitialB.GetActiveState(Control->RepIndex));

	auto& Manager = UE::Net::Private::FNetPropertyConditionManager::Get();
	const auto TrackerA = Manager.FindOrCreatePropertyTracker(FObjectKey(A));
	const auto TrackerB = Manager.FindOrCreatePropertyTracker(FObjectKey(B));
	if (!TestTrue(TEXT("Distinct UE trackers"), TrackerA.IsValid() && TrackerB.IsValid() && TrackerA != TrackerB))
	{
		return false;
	}
	URsClass::ApplyReplicationConditions(*B, nullptr);
	Masks[IdA] = 2;
	URsClass::ApplyReplicationConditions(*A, nullptr);
	URsClass::ApplyReplicationConditions(*A, nullptr);
	TestTrue(TEXT("Repeated update closes the old bit and opens the new bit"),
		!TrackerA->IsParentActive(First->RepIndex) && TrackerA->IsParentActive(Last->RepIndex));
	Masks[IdB] = 0;
	URsClass::ApplyReplicationConditions(*B, nullptr);
	TestTrue(TEXT("Zero explicitly closes both bits on B only"),
		!TrackerB->IsParentActive(First->RepIndex) && !TrackerB->IsParentActive(Last->RepIndex)
		&& TrackerA->IsParentActive(Last->RepIndex) && TrackerB->IsParentActive(Control->RepIndex));
	return true;
}

#endif // WITH_DEV_AUTOMATION_TESTS

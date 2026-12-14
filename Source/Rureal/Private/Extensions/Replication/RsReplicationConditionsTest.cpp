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
#include "UObject/Class.h"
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
	// 与 #[uclass] 生成的描述符一致：成对的实例回调随分层实例能力一起声明。
	Descriptor.FeatureFlags = ScriptClassFeatures::DeclaredInstanceState;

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

	// Only the direct native-adapter child may declare a mask. A deeper derived class
	// must not allocate a second bit namespace.
	URsClass* DirectBase = NewObject<URsClass>(GetTransientPackage());
	DirectBase->SetSuperStruct(ARsReplicationActor::StaticClass());
	TestTrue(TEXT("Direct adapter child configures"), DirectBase->ConfigureCustomReplication(Descriptor, Reason));
	URsClass* Deeper = NewObject<URsClass>(GetTransientPackage());
	Deeper->SetSuperStruct(DirectBase);
	TestFalse(TEXT("Deeper derivation cannot declare another mask"), Deeper->ConfigureCustomReplication(Descriptor, Reason));

	FRsScriptPropertyDescriptor PlainFields[1] = {};
	PlainFields[0].Name = "Plain";
	PlainFields[0].Kind = static_cast<uint32>(EScriptTypeKind::Int32);
	PlainFields[0].Flags = static_cast<uint32>(EScriptPropertyFlags::Replicated);
	FRsScriptClassDescriptor PlainDescriptor = Descriptor;
	PlainDescriptor.Properties = PlainFields;
	PlainDescriptor.PropertyCount = UE_ARRAY_COUNT(PlainFields);
	URsClass* NoCustom = NewObject<URsClass>(GetTransientPackage());
	NoCustom->SetSuperStruct(ARsReplicationActor::StaticClass());
	TestFalse(TEXT("An explicit hook requires at least one Custom field"),
		NoCustom->ConfigureCustomReplication(PlainDescriptor, Reason));

	FRsScriptPropertyDescriptor DuplicateFields[2] = {};
	for (auto& Field : DuplicateFields)
	{
		Field.Name = "Gate";
		Field.Kind = static_cast<uint32>(EScriptTypeKind::Int32);
		Field.Flags = static_cast<uint32>(EScriptPropertyFlags::Replicated);
		Field.LifetimeCondition = "Custom";
	}
	FRsScriptClassDescriptor DuplicateDescriptor = Descriptor;
	DuplicateDescriptor.Properties = DuplicateFields;
	DuplicateDescriptor.PropertyCount = UE_ARRAY_COUNT(DuplicateFields);
	URsClass* Duplicate = NewObject<URsClass>(GetTransientPackage());
	Duplicate->SetSuperStruct(ARsReplicationActor::StaticClass());
	TestFalse(TEXT("Duplicate Custom field names are rejected"),
		Duplicate->ConfigureCustomReplication(DuplicateDescriptor, Reason));

	static const ANSICHAR* const ManyNames[33] = {
		"G00", "G01", "G02", "G03", "G04", "G05", "G06", "G07", "G08", "G09",
		"G10", "G11", "G12", "G13", "G14", "G15", "G16", "G17", "G18", "G19",
		"G20", "G21", "G22", "G23", "G24", "G25", "G26", "G27", "G28", "G29",
		"G30", "G31", "G32",
	};
	FRsScriptPropertyDescriptor ManyFields[33] = {};
	int32 FieldIndex = 0;
	for (FRsScriptPropertyDescriptor& Field : ManyFields)
	{
		Field.Name = ManyNames[FieldIndex++];
		Field.Kind = static_cast<uint32>(EScriptTypeKind::Int32);
		Field.Flags = static_cast<uint32>(EScriptPropertyFlags::Replicated);
		Field.LifetimeCondition = "Custom";
	}
	FRsScriptClassDescriptor ManyDescriptor = Descriptor;
	ManyDescriptor.Properties = ManyFields;
	ManyDescriptor.PropertyCount = 32;
	URsClass* MaxFields = NewObject<URsClass>(GetTransientPackage());
	MaxFields->SetSuperStruct(ARsReplicationActor::StaticClass());
	TestTrue(TEXT("Exactly 32 Custom fields are accepted"),
		MaxFields->ConfigureCustomReplication(ManyDescriptor, Reason));
	MaxFields->UnbindCustomReplication();
	ManyDescriptor.PropertyCount = 33;
	URsClass* TooManyFields = NewObject<URsClass>(GetTransientPackage());
	TooManyFields->SetSuperStruct(ARsReplicationActor::StaticClass());
	TestFalse(TEXT("A 33rd Custom field is rejected"),
		TooManyFields->ConfigureCustomReplication(ManyDescriptor, Reason));

	FRsScriptClassDescriptor MissingCallbacks = Descriptor;
	URsClass* NoCreate = NewObject<URsClass>(GetTransientPackage());
	NoCreate->SetSuperStruct(ARsReplicationActor::StaticClass());
	MissingCallbacks.CreateInstance = nullptr;
	TestFalse(TEXT("Missing create callback is rejected"),
		NoCreate->ConfigureCustomReplication(MissingCallbacks, Reason));
	MissingCallbacks = Descriptor;
	URsClass* NoDestroy = NewObject<URsClass>(GetTransientPackage());
	NoDestroy->SetSuperStruct(ARsReplicationActor::StaticClass());
	MissingCallbacks.DestroyInstance = nullptr;
	TestFalse(TEXT("Missing destroy callback is rejected"),
		NoDestroy->ConfigureCustomReplication(MissingCallbacks, Reason));

	// 未声明实例钩子的类即使绕过描述符校验直接挂上 Custom 属性，Link 也必须在
	// 建立复制布局前移除 CPF_Net/RepNotify，只保留普通网络属性。
	URsClass* Unhooked = NewObject<URsClass>(GetTransientPackage());
	Unhooked->SetSuperStruct(UObject::StaticClass());
	Unhooked->ClassFlags = CLASS_Transient;
	Unhooked->ClassWithin = UObject::StaticClass()->ClassWithin;
	FIntProperty* Undeclared = new FIntProperty(Unhooked, FName(TEXT("UndeclaredCustom")));
	Undeclared->SetPropertyFlags(CPF_Net | CPF_RepNotify);
	Undeclared->SetBlueprintReplicationCondition(COND_Custom);
	Undeclared->RepNotifyFunc = FName(TEXT("OnRep_UndeclaredCustom"));
	Unhooked->AddCppProperty(Undeclared);
	FIntProperty* PlainNet = new FIntProperty(Unhooked, FName(TEXT("PlainNet")));
	PlainNet->SetPropertyFlags(CPF_Net);
	Unhooked->AddCppProperty(PlainNet);
	Unhooked->Bind();
	AddExpectedMessagePlain(TEXT("custom replication disabled for 'UndeclaredCustom'"),
		ELogVerbosity::Warning, EAutomationExpectedMessageFlags::Contains, 1);
	Unhooked->StaticLink(true);
	Unhooked->SetUpRuntimeReplicationData();
	TArray<FLifetimeProperty> UnhookedLifetime;
	Unhooked->GetLifetimeBlueprintReplicationList(UnhookedLifetime);
	TestTrue(TEXT("An undeclared Custom field leaves the layout and its notify"),
		!Undeclared->HasAnyPropertyFlags(CPF_Net | CPF_RepNotify)
		&& Undeclared->RepNotifyFunc.IsNone()
		&& UnhookedLifetime.Num() == 1 && UnhookedLifetime[0].RepIndex == PlainNet->RepIndex
		&& Unhooked->ClassReps.Num() == 1 && Unhooked->ClassReps[0].Property == PlainNet);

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
	if (!TestTrue(TEXT("Two serialized instance lifecycle keys"),
		IdA != IdB && (IdA >> 32) != 0 && (IdB >> 32) != 0 && Masks.Contains(IdA) && Masks.Contains(IdB)))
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

	// PreReplication only refreshes an existing tracker; without one it must not create
	// or query instance state.
	ARsReplicationActor* C = World->SpawnActor<ARsReplicationActor>(Class, FTransform::Identity, Spawn);
	const uint64 IdC = C != nullptr ? MakeObjectId(C) : 0;
	if (!TestTrue(TEXT("Third instance"), IsValid(C) && IdC != 0 && Masks.Contains(IdC)))
	{
		return false;
	}
	LastQuery = 0;
	URsClass::ApplyReplicationConditions(*C, nullptr);
	TestEqual(TEXT("Missing tracker does not query Rust"), LastQuery, static_cast<uint64>(0));
	Masks[IdC] = 1;
	const auto TrackerC = Manager.FindOrCreatePropertyTracker(FObjectKey(C));
	if (!TestTrue(TEXT("Third tracker"), TrackerC.IsValid()))
	{
		return false;
	}
	LastQuery = 0;
	URsClass::ApplyReplicationConditions(*C, nullptr);
	TestEqual(TEXT("PreReplication refreshes the existing tracker"), LastQuery, IdC);
	TestTrue(TEXT("Third instance opens only its own bit"),
		TrackerC->IsParentActive(First->RepIndex) && !TrackerC->IsParentActive(Last->RepIndex)
		&& !TrackerA->IsParentActive(First->RepIndex) && TrackerA->IsParentActive(Last->RepIndex));
	return true;
}

#endif // WITH_DEV_AUTOMATION_TESTS

#include "Misc/AutomationTest.h"

#if WITH_DEV_AUTOMATION_TESTS

#include "Components/InstancedStaticMeshComponent.h"
#include "Components/SceneComponent.h"
#include "Components/StaticMeshComponent.h"
#include "Diagnostics/RsScsFixture.h"
#include "Engine/InheritableComponentHandler.h"
#include "Engine/Level.h"
#include "Engine/SCS_Node.h"
#include "Engine/SimpleConstructionScript.h"
#include "GameFramework/SpringArmComponent.h"
#include "UObject/ObjectKey.h"
#include "UObject/StrongObjectPtr.h"

IMPLEMENT_SIMPLE_AUTOMATION_TEST(FRsScsDefaultRootReplacementTest, "Rureal.Runtime.SCS.DefaultRootReplacement",
	EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

bool FRsScsDefaultRootReplacementTest::RunTest(const FString& Parameters)
{
	(void)Parameters;
	using namespace Rureal::ScsEditorFixture;
	FWorld Fixture;
	if (!Fixture.Create(*this))
	{
		return false;
	}
	URsClass* Parent = RegisterParent(*this, false);
	TStrongObjectPtr<UBlueprint> Child(CreateChild(Parent));
	USimpleConstructionScript* Script = Child.IsValid() ? Child->SimpleConstructionScript.Get() : nullptr;
	USCS_Node* Fallback = Script != nullptr ? Script->GetDefaultSceneRootNode() : nullptr;
	if (!TestTrue(TEXT("The fallback must be active, not just a retained editor template"), Fallback != nullptr
		&& Script->GetRootNodes().Contains(Fallback) && Script->GetAllNodes().Contains(Fallback)))
	{
		return false;
	}
	const FName HierarchyArmName(TEXT("RootProbeArm"));
	const FName RootName(TEXT("RootProbePivot"));
	USCS_Node* Arm = Script->CreateNode(USpringArmComponent::StaticClass(), HierarchyArmName);
	if (!TestNotNull(TEXT("Create the fallback's arm node"), Arm))
	{
		return false;
	}
	Fallback->AddChildNode(Arm);
	UBlueprintGeneratedClass* Class = CompileChild(*this, *Child.Get(), HierarchyArmName);
	AActor* Before = Fixture.Spawn(Class);
	USpringArmComponent* OldArm = Read<USpringArmComponent>(Before, HierarchyArmName);
	if (!TestTrue(TEXT("Before editing, the real arm hangs from the instantiated fallback"), OldArm != nullptr
		&& Before->GetRootComponent() != nullptr && Before->GetRootComponent()->GetFName() == Fallback->GetVariableName()
		&& Before->GetRootComponent()->IsRegistered() && OldArm->GetAttachParent() == Before->GetRootComponent()
		&& CountScs(*Before) == 2 && HasParentDefault(Before)))
	{
		return false;
	}
	const FName LiveName = Before->GetFName();
	const FObjectKey OldActor(Before);
	const FObjectKey OldRoot(Before->GetRootComponent());
	// AddNode invokes ValidateSceneRootNodes. Do not remove the placeholder or manually move
	// its children: the automatic promotion (including a repeated validation) is under test.
	USCS_Node* Pivot = Script->CreateNode(USceneComponent::StaticClass(), RootName);
	if (!TestNotNull(TEXT("Create the replacement pivot"), Pivot))
	{
		return false;
	}
	Script->AddNode(Pivot);
	Script->ValidateSceneRootNodes();
	Script->ValidateSceneRootNodes();
	if (!TestTrue(TEXT("The old child moved exactly once and the placeholder is inactive"),
		Script->GetRootNodes().Num() == 1 && Script->GetRootNodes()[0] == Pivot && Script->GetAllNodes().Num() == 2
		&& !Script->GetAllNodes().Contains(Fallback) && Fallback->GetChildNodes().IsEmpty()
		&& Pivot->GetChildNodes().Num() == 1 && Pivot->GetChildNodes()[0] == Arm))
	{
		return false;
	}
	Class = CompileChild(*this, *Child.Get(), RootName);
	if (Class == nullptr)
	{
		return false;
	}
	auto Check = [&](AActor* Actor, const TCHAR* Phase)
	{
		USceneComponent* NewRoot = Read<USceneComponent>(Actor, RootName);
		USpringArmComponent* NewArm = Read<USpringArmComponent>(Actor, HierarchyArmName);
		return TestTrue(Phase, NewRoot != nullptr && NewArm != nullptr && Actor->GetClass() == Class
			&& Actor->GetRootComponent() == NewRoot && !NewRoot->GetAttachParent() && NewArm->GetAttachParent() == NewRoot
			&& FObjectKey(NewRoot) != OldRoot && CountScs(*Actor) == 2 && HasParentDefault(Actor));
	};
	AActor* Live = FindObjectFast<AActor>(Fixture.World->PersistentLevel, LiveName);
	TestTrue(TEXT("Structural edit replaced the original live actor"), IsValid(Live) && FObjectKey(Live) != OldActor);
	Check(Live, TEXT("Reinstanced actor has no duplicate default and keeps the migrated attachment"));
	Check(Fixture.Spawn(Class), TEXT("New actor has the same promoted root and one migrated attachment"));

	// Recompile again after the promotion. The default scene root must stay retired and
	// repeated validation must not recreate it or duplicate the migrated child.
	Class = CompileChild(*this, *Child.Get(), RootName);
	if (Class == nullptr)
	{
		return false;
	}
	TestTrue(TEXT("A second compile keeps one promoted root without recreating the placeholder"),
		Script->GetRootNodes().Num() == 1 && Script->GetRootNodes()[0] == Pivot
		&& Script->GetAllNodes().Num() == 2 && !Script->GetAllNodes().Contains(Fallback)
		&& Fallback->GetChildNodes().IsEmpty() && Pivot->GetChildNodes().Num() == 1
		&& Pivot->GetChildNodes()[0] == Arm);
	Check(Fixture.Spawn(Class), TEXT("Fresh actor after the second compile keeps the promoted structure"));
	AActor* Plain = Fixture.Spawn(Parent);
	TestTrue(TEXT("The script parent remains rootless and keeps its CDO value"), IsValid(Plain)
		&& HasParentDefault(Plain) && !Plain->GetRootComponent() && CountScs(*Plain) == 0);
	return true;
}

IMPLEMENT_SIMPLE_AUTOMATION_TEST(FRsScsInheritedClassChangeTest, "Rureal.Runtime.SCS.InheritedClassChange",
	EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

bool FRsScsInheritedClassChangeTest::RunTest(const FString& Parameters)
{
	(void)Parameters;
	using namespace Rureal::ScsEditorFixture;
	FWorld Fixture;
	if (!Fixture.Create(*this))
	{
		return false;
	}
	URsClass* Parent = RegisterParent(*this, true);
	TStrongObjectPtr<UBlueprint> Child(CreateChild(Parent));
	USimpleConstructionScript* Script = Child.IsValid() ? Child->SimpleConstructionScript.Get() : nullptr;
	USCS_Node* Mesh = Parent && Parent->SimpleConstructionScript ? Parent->SimpleConstructionScript->FindSCSNode(TEXT("mesh")) : nullptr;
	UInheritableComponentHandler* Handler = Script ? Child->GetInheritableComponentHandler(true) : nullptr;
	if (!TestTrue(TEXT("The isolated script mesh and child handler exist"), Handler && Mesh && Mesh->ComponentTemplate
		&& Mesh->ComponentTemplate->GetClass() == UStaticMeshComponent::StaticClass()))
	{
		return false;
	}
	const FComponentKey Key(Mesh);
	const FName HierarchyArmName(TEXT("SwapProbeArm"));
	const FName TipName(TEXT("SwapProbeTip"));
	USCS_Node* Arm = Script->CreateNode(USpringArmComponent::StaticClass(), HierarchyArmName);
	if (!TestNotNull(TEXT("Create the local arm"), Arm))
	{
		return false;
	}
	Arm->SetParent(Mesh);
	Script->AddNode(Arm);
	UStaticMeshComponent* OldOverride = Cast<UStaticMeshComponent>(Handler->CreateOverridenComponentTemplate(Key));
	if (!TestNotNull(TEXT("Initial inherited override exists"), OldOverride))
	{
		return false;
	}
	OldOverride->SetTranslucentSortPriority(143);
	UBlueprintGeneratedClass* Class = CompileChild(*this, *Child.Get(), HierarchyArmName);
	AActor* Before = Fixture.Spawn(Class);
	UStaticMeshComponent* InitialMesh = Read<UStaticMeshComponent>(Before, TEXT("mesh"));
	if (!TestTrue(TEXT("Baseline is an overridden exact StaticMeshComponent on the live actor"), InitialMesh != nullptr
		&& InitialMesh == Before->GetRootComponent() && InitialMesh->TranslucencySortPriority == 143 && CountScs(*Before) == 2))
	{
		return false;
	}
	const FName LiveName = Before->GetFName();
	const FObjectKey OldActor(Before);

	// Model the template portion of a parent rebuild in isolation. The reflected slot remains
	// UStaticMeshComponent*, so a subclass fits without patching a linked FProperty or its offset.
	// Keep the owner and GUID. Never change an arbitrary project class or an external Rust fixture.
	UActorComponent* Previous = Mesh->ComponentTemplate;
	const FName TemplateName = Previous->GetFName();
	if (!TestTrue(TEXT("Retire the isolated parent's previous archetype before replacing its class"),
		Previous->GetOuter() == Parent && Previous->HasAnyFlags(RF_Transient)
		&& Previous->Rename(nullptr, GetTransientPackage(), REN_DoNotDirty | REN_DontCreateRedirectors | REN_NonTransactional)))
	{
		return false;
	}
	UInstancedStaticMeshComponent* Replacement = NewObject<UInstancedStaticMeshComponent>(Parent, TemplateName,
		RF_Transient | RF_ArchetypeObject);
	Replacement->SetTranslucentSortPriority(37);
	Mesh->ComponentClass = Replacement->GetClass();
	Mesh->ComponentTemplate = Replacement;
	USCS_Node* Tip = Script->CreateNode(USceneComponent::StaticClass(), TipName);
	if (!TestNotNull(TEXT("Create an endpoint for the structural change"), Tip))
	{
		return false;
	}
	Tip->AttachToName = USpringArmComponent::SocketName;
	Arm->AddChildNode(Tip);
	Class = CompileChild(*this, *Child.Get(), TipName);
	Handler = Child->GetInheritableComponentHandler(false);
	if (!TestTrue(TEXT("Full compilation discards the stale, wrong-class override for the same owner/GUID"),
		Class != nullptr && Key.Match(FComponentKey(Mesh)) && Key.FindSCSNode() == Mesh
		&& (!Handler || Handler->GetOverridenComponentTemplate(Key) == nullptr)
		&& Mesh->GetActualComponentTemplate(Class) == Replacement))
	{
		return false;
	}
	auto Check = [&](AActor* Actor, const TCHAR* Phase, int32 Priority)
	{
		auto* Root = Read<UInstancedStaticMeshComponent>(Actor, TEXT("mesh"));
		auto* Boom = Read<USpringArmComponent>(Actor, HierarchyArmName);
		auto* Endpoint = Read<USceneComponent>(Actor, TipName);
		return TestTrue(Phase, Root && Boom && Endpoint && Actor->GetClass() == Class && HasParentDefault(Actor)
			&& Root != Replacement && Root == Actor->GetRootComponent() && !Root->GetAttachParent()
			&& Root->TranslucencySortPriority == Priority && Boom->GetAttachParent() == Root
			&& Endpoint->GetAttachParent() == Boom && Endpoint->GetAttachSocketName() == USpringArmComponent::SocketName
			&& CountScs(*Actor) == 3);
	};
	AActor* Live = FindObjectFast<AActor>(Fixture.World->PersistentLevel, LiveName);
	TestTrue(TEXT("The layout change forced actor replacement"), IsValid(Live) && FObjectKey(Live) != OldActor);
	Check(Live, TEXT("Reinstanced mesh changed class and retained the component hierarchy"), 37);
	Check(Fixture.Spawn(Class), TEXT("New child uses the replacement, not the stale override"), 37);

	Handler = Child->GetInheritableComponentHandler(true);
	UInstancedStaticMeshComponent* NewOverride = Handler
		? Cast<UInstancedStaticMeshComponent>(Handler->CreateOverridenComponentTemplate(Key)) : nullptr;
	if (!TestTrue(TEXT("Recreating the inheritable template is idempotent and class-correct"),
		NewOverride && NewOverride != Replacement && Handler->CreateOverridenComponentTemplate(Key) == NewOverride))
	{
		return false;
	}
	NewOverride->SetTranslucentSortPriority(211);
	Class = CompileChild(*this, *Child.Get(), TipName);
	if (Class == nullptr)
	{
		return false;
	}
	Check(Fixture.Spawn(Class), TEXT("New compatible override changes the child instance value"), 211);
	auto* ParentMesh = Read<UInstancedStaticMeshComponent>(Fixture.Spawn(Parent), TEXT("mesh"));
	TestTrue(TEXT("The parent instance and its replacement template keep their independent defaults"),
		ParentMesh && ParentMesh != Replacement && ParentMesh->TranslucencySortPriority == 37
		&& Replacement->TranslucencySortPriority == 37);
	return true;
}

#endif // WITH_DEV_AUTOMATION_TESTS

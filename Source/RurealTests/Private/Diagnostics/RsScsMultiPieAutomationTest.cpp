#include "Misc/AutomationTest.h"

#if WITH_DEV_AUTOMATION_TESTS

#include "Components/SceneComponent.h"
#include "Components/StaticMeshComponent.h"
#include "Diagnostics/RsScsFixture.h"
#include "Engine/InheritableComponentHandler.h"
#include "Engine/SCS_Node.h"
#include "Engine/SimpleConstructionScript.h"
#include "GameFramework/SpringArmComponent.h"
#include "UObject/StrongObjectPtr.h"

IMPLEMENT_SIMPLE_AUTOMATION_TEST(FRsScsMultiPieTest, "Rureal.Runtime.SCS.MultiPIEInstances",
	EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

bool FRsScsMultiPieTest::RunTest(const FString& Parameters)
{
	(void)Parameters;
	using namespace Rureal::ScsEditorFixture;
	if (!TestTrue(TEXT("PIE SCS construction requires the game thread"), IsInGameThread() && GEngine))
	{
		return false;
	}
	for (const FWorldContext& Context : GEngine->GetWorldContexts())
	{
		if (Context.WorldType == EWorldType::PIE)
		{
			AddError(TEXT("An existing PIE session owns the contexts. Run this fixture outside a play session."));
			return false;
		}
	}

	// Compile before creating the worlds. Both worlds deliberately share one generated class,
	// one set of templates and identical actor/component names, but never component instances.
	URsClass* Parent = RegisterParent(*this, true);
	TStrongObjectPtr<UBlueprint> Child(CreateChild(Parent));
	USimpleConstructionScript* Script = Child.IsValid() ? Child->SimpleConstructionScript.Get() : nullptr;
	USCS_Node* Mesh = Parent && Parent->SimpleConstructionScript ? Parent->SimpleConstructionScript->FindSCSNode(TEXT("mesh")) : nullptr;
	UInheritableComponentHandler* Handler = Script ? Child->GetInheritableComponentHandler(true) : nullptr;
	if (!TestTrue(TEXT("An inheritable mesh template is available"), Mesh && Handler))
	{
		return false;
	}
	auto* Override = Cast<UStaticMeshComponent>(Handler->CreateOverridenComponentTemplate(FComponentKey(Mesh)));
	if (!TestNotNull(TEXT("Create the PIE child mesh override"), Override))
	{
		return false;
	}
	Override->SetTranslucentSortPriority(103);
	const FName MultiPieArmName(TEXT("PieProbeArm"));
	const FName TipName(TEXT("PieProbeTip"));
	USCS_Node* Arm = Script->CreateNode(USpringArmComponent::StaticClass(), MultiPieArmName);
	USpringArmComponent* ArmTemplate = Arm ? Cast<USpringArmComponent>(Arm->ComponentTemplate) : nullptr;
	if (!TestNotNull(TEXT("Create the child arm template"), ArmTemplate))
	{
		return false;
	}
	Arm->SetParent(Mesh);
	Script->AddNode(Arm);
	ArmTemplate->TargetArmLength = 415.0f;
	USCS_Node* Tip = Script->CreateNode(USceneComponent::StaticClass(), TipName);
	if (!TestNotNull(TEXT("Create the socket child"), Tip))
	{
		return false;
	}
	Tip->AttachToName = USpringArmComponent::SocketName;
	Arm->AddChildNode(Tip);
	UBlueprintGeneratedClass* Class = CompileChild(*this, *Child.Get(), TipName);
	if (Class == nullptr)
	{
		return false;
	}
	FWorld First;
	FWorld Second;
	if (!First.Create(*this, 0) || !Second.Create(*this, 1))
	{
		return false;
	}
	TestTrue(TEXT("Distinct simultaneous PIE packages and engine contexts"), First.World != Second.World
		&& First.World->WorldType == EWorldType::PIE && Second.World->WorldType == EWorldType::PIE
		&& GEngine->GetWorldContextFromWorld(First.World) && GEngine->GetWorldContextFromWorld(Second.World)
		&& First.World->GetPackage() != Second.World->GetPackage() && First.World->GetPackage()->GetPIEInstanceID() == 0
		&& Second.World->GetPackage()->GetPIEInstanceID() == 1
		&& GEngine->GetWorldContextFromPIEInstance(0) == GEngine->GetWorldContextFromWorld(First.World)
		&& GEngine->GetWorldContextFromPIEInstance(1) == GEngine->GetWorldContextFromWorld(Second.World));

	struct FInstance
	{
		AActor* Actor;
		UStaticMeshComponent* Root;
		USpringArmComponent* Boom;
		USceneComponent* Endpoint;
	};
	auto Spawn = [&](const FWorld& World, FName Name)
	{
		AActor* Actor = World.Spawn(Class, Name);
		return FInstance{Actor, Read<UStaticMeshComponent>(Actor, TEXT("mesh")),
			Read<USpringArmComponent>(Actor, MultiPieArmName), Read<USceneComponent>(Actor, TipName)};
	};
	auto Check = [&](const FInstance& Instance, const FWorld& World, const TCHAR* Phase)
	{
		return TestTrue(Phase, IsValid(Instance.Actor) && Instance.Actor->GetWorld() == World.World
			&& Instance.Actor->GetClass() == Class && HasParentDefault(Instance.Actor) && CountScs(*Instance.Actor) == 3
			&& IsValid(Instance.Root) && IsValid(Instance.Boom) && IsValid(Instance.Endpoint)
			&& Read<UStaticMeshComponent>(Instance.Actor, TEXT("mesh")) == Instance.Root
			&& Read<USpringArmComponent>(Instance.Actor, MultiPieArmName) == Instance.Boom
			&& Read<USceneComponent>(Instance.Actor, TipName) == Instance.Endpoint
			&& Instance.Actor->GetRootComponent() == Instance.Root && !Instance.Root->GetAttachParent()
			&& Instance.Root->TranslucencySortPriority == 103 && Instance.Boom->TargetArmLength == 415.0f
			&& Instance.Boom->GetAttachParent() == Instance.Root && Instance.Endpoint->GetAttachParent() == Instance.Boom
			&& Instance.Endpoint->GetAttachSocketName() == USpringArmComponent::SocketName);
	};
	const FName SharedName(TEXT("ScsTwin"));
	const FInstance A = Spawn(First, SharedName);
	const FInstance B = Spawn(Second, SharedName);
	if (!Check(A, First, TEXT("PIE 0 has its own registered, overridden SCS tree"))
		|| !Check(B, Second, TEXT("PIE 1 has its own registered, overridden SCS tree")))
	{
		return false;
	}
	TestTrue(TEXT("Same names resolve to different objects"), A.Actor->GetFName() == B.Actor->GetFName()
		&& A.Actor != B.Actor && A.Root != B.Root && A.Boom != B.Boom && A.Endpoint != B.Endpoint);
	A.Root->SetTranslucentSortPriority(501);
	A.Boom->TargetArmLength = 902.0f;
	A.Endpoint->DetachFromComponent(FDetachmentTransformRules::KeepWorldTransform);
	TestTrue(TEXT("Only the first instance changed"), A.Root->TranslucencySortPriority == 501
		&& A.Boom->TargetArmLength == 902.0f && !A.Endpoint->GetAttachParent());
	Check(B, Second, TEXT("PIE 1 is independent of PIE 0 edits and detach"));
	First.Destroy();
	TestTrue(TEXT("Only the first context is gone"), !GEngine->GetWorldContextFromPIEInstance(0)
		&& GEngine->GetWorldContextFromPIEInstance(1) == GEngine->GetWorldContextFromWorld(Second.World));
	Check(B, Second, TEXT("Surviving actor still owns the same components after peer teardown"));
	const FInstance Fresh = Spawn(Second, NAME_None);
	Check(Fresh, Second, TEXT("Fresh survivor-world spawn uses pristine templates"));
	TestTrue(TEXT("The surviving world did not share components across spawns"), B.Root != Fresh.Root
		&& B.Boom != Fresh.Boom && B.Endpoint != Fresh.Endpoint);
	Second.Destroy();
	TestNull(TEXT("The second context also tears down"), GEngine->GetWorldContextFromPIEInstance(1));
	return true;
}

#endif // WITH_DEV_AUTOMATION_TESTS

#include "Misc/AutomationTest.h"

#if WITH_DEV_AUTOMATION_TESTS

#include "Components/InstancedStaticMeshComponent.h"
#include "Components/SceneComponent.h"
#include "Components/StaticMeshComponent.h"
#include "Containers/StringConv.h"
#include "Engine/Blueprint.h"
#include "Engine/Engine.h"
#include "Engine/SCS_Node.h"
#include "Engine/SimpleConstructionScript.h"
#include "Engine/StaticMeshActor.h"
#include "Engine/World.h"
#include "GameFramework/RotatingMovementComponent.h"
#include "GameFramework/SpringArmComponent.h"
#include "Runtime/RsRuntimeHost.h"
#include "Rureal.h"
#include "Types/RsClass.h"
#include "UObject/UnrealType.h"

namespace Rureal::ScsRuntimeFixture
{
	using namespace Interop;

	constexpr const ANSICHAR* Scene = "/Script/Engine.SceneComponent";
	constexpr const ANSICHAR* Arm = "/Script/Engine.SpringArmComponent";
	constexpr const ANSICHAR* Movement = "/Script/Engine.RotatingMovementComponent";

	/** The class name and canonical base path are owned; component strings are literals. */
	struct FRegistration
	{
		FTCHARToUTF8 Name;
		FTCHARToUTF8 BasePath;
		TArray<FRsScriptComponentDescriptor> Components;
		TArray<FRsScriptPropertyDescriptor> Properties;
		FRsScriptClassDescriptor Descriptor{};

		FRegistration(const FString& ClassName, const FString& InBasePath,
			TArray<FRsScriptComponentDescriptor> InComponents, FName Root)
			: Name(*ClassName), BasePath(*InBasePath), Components(MoveTemp(InComponents))
		{
			for (const auto& Component : Components)
			{
				if ((Component.Flags & EScriptComponentFlags::Override) != 0)
				{
					continue;
				}
				auto& Property = Properties.AddDefaulted_GetRef();
				Property.Name = Component.Name;
				Property.Kind = static_cast<uint32>(EScriptTypeKind::Object);
				Property.TypePath = Component.ClassPath;
				Property.Flags = static_cast<uint32>(EScriptPropertyFlags::Component)
					| static_cast<uint32>(EScriptPropertyFlags::BlueprintVisible);
				if (Root == FName(UTF8_TO_TCHAR(Component.Name)))
				{
					Property.Flags |= static_cast<uint32>(EScriptPropertyFlags::RootComponent);
				}
			}
			Descriptor.AbiVersion = ScriptAbiVersion;
			Descriptor.Size = sizeof(Descriptor);
			Descriptor.ClassName = Name.Get();
			Descriptor.BaseClassPath = BasePath.Get();
			// Each declaration has an empty, independent state; no DLL or shared fixture pointer.
			Descriptor.FeatureFlags = ScriptClassFeatures::DeclaredInstanceState;
			Descriptor.CreateInstance = [](uint64) {};
			Descriptor.DestroyInstance = [](uint64) {};
			Descriptor.Components = Components.GetData();
			Descriptor.ComponentCount = Components.Num();
			Descriptor.Properties = Properties.GetData();
			Descriptor.PropertyCount = Properties.Num();
		}
	};

	class FRuntimeScsWorld final
	{
	public:
		explicit FRuntimeScsWorld(FAutomationTestBase& InTest) : Test(InTest) {}
		FRuntimeScsWorld(const FRuntimeScsWorld&) = delete;
		FRuntimeScsWorld& operator=(const FRuntimeScsWorld&) = delete;
		~FRuntimeScsWorld()
		{
			if (World != nullptr)
			{
				World->DestroyWorld(false);
				GEngine->DestroyWorldContext(World);
			}
		}

		bool Create()
		{
			if (!Test.TestTrue(TEXT("Game-thread engine is ready"), IsInGameThread() && GEngine != nullptr))
			{
				return false;
			}
			World = UWorld::CreateWorld(EWorldType::Game, false);
			if (!Test.TestNotNull(TEXT("Create an isolated game world"), World))
			{
				return false;
			}
			GEngine->CreateNewWorldContext(EWorldType::Game).SetCurrentWorld(World);
			return true;
		}

		URsClass* Register(TArray<FRsScriptComponentDescriptor> Components, FName Root = NAME_None,
			const FString& BasePath = TEXT("/Script/Engine.Actor"))
		{
			const FString Name = TEXT("ARsScsRuntime") + FGuid::NewGuid().ToString(EGuidFormats::Digits);
			FRurealRuntimeHost& Host = FRurealModule::Get().GetRuntimeHost();
			auto* Owner = new FRegistration(Name, BasePath, MoveTemp(Components), Root);
			if (!Host.RegisterScriptClassV2(&Owner->Descriptor, Owner, [](void* Data) { delete static_cast<FRegistration*>(Data); }))
			{
				delete Owner;
				Test.AddError(TEXT("Register SCS class: ") + Name);
				return nullptr;
			}
			URsClass* Class = Host.FindScriptClass(FName(*Name));
			if (!Test.TestNotNull(TEXT("Publish the generated class synchronously"), Class))
			{
				return nullptr;
			}
#if WITH_EDITORONLY_DATA
			const UBlueprint* Blueprint = Cast<UBlueprint>(Class->ClassGeneratedBy);
			Test.TestTrue(TEXT("Owning Blueprint shares the host's layout and script"), Blueprint != nullptr
				&& Blueprint->GeneratedClass == Class && Blueprint->SkeletonGeneratedClass == Class
				&& Blueprint->SimpleConstructionScript == Class->SimpleConstructionScript);
#endif
			return Class;
		}

		AActor* Spawn(UClass* Class, int32 ExpectedScsCount)
		{
			if (Class == nullptr)
			{
				return nullptr;
			}
			FActorSpawnParameters Params;
			Params.SpawnCollisionHandlingOverride = ESpawnActorCollisionHandlingMethod::AlwaysSpawn;
			AActor* Actor = World->SpawnActor<AActor>(Class, FTransform::Identity, Params);
			if (!Test.TestTrue(TEXT("Spawn a live instance in the requested world"), IsValid(Actor)
				&& Actor->GetWorld() == World && Actor->GetClass() == Class && !Actor->IsTemplate()))
			{
				return nullptr;
			}
			int32 Count = 0;
			for (const UActorComponent* Component : Actor->GetComponents())
			{
				if (Component != nullptr && Component->CreationMethod == EComponentCreationMethod::SimpleConstructionScript)
				{
					++Count;
					Test.TestTrue(TEXT("Every SCS component is owned, registered and local to the world"),
						Component->GetOwner() == Actor && Component->GetOuter() == Actor && Component->IsRegistered()
						&& Component->GetWorld() == World && !Component->IsTemplate());
				}
			}
			Test.TestEqual(TEXT("No missing nodes or additional default scene roots"), Count, ExpectedScsCount);
			return Actor;
		}

		template <typename T>
		T* Read(const AActor& Actor, FName Name, EComponentCreationMethod Method = EComponentCreationMethod::SimpleConstructionScript)
		{
			const FObjectProperty* Slot = FindFProperty<FObjectProperty>(Actor.GetClass(), Name);
			T* Value = Slot != nullptr ? Cast<T>(Slot->GetObjectPropertyValue_InContainer(&Actor)) : nullptr;
			if (!Test.TestTrue(Name.ToString() + TEXT(": exact class, owner, registration and creation method"),
				IsValid(Value) && Value->GetClass() == T::StaticClass() && Value->GetOwner() == &Actor
				&& Value->GetWorld() == World && Value->IsRegistered() && Value->CreationMethod == Method))
			{
				return nullptr;
			}
			if (Method == EComponentCreationMethod::SimpleConstructionScript)
			{
				Test.TestNull(Name.ToString() + TEXT(": SCS instances are not stored on the CDO"),
					Slot->GetObjectPropertyValue_InContainer(Actor.GetClass()->GetDefaultObject()));
			}
			return Value;
		}

	private:
		FAutomationTestBase& Test;
		UWorld* World = nullptr;
	};
}

IMPLEMENT_SIMPLE_AUTOMATION_TEST(FRsScsRootMatrixTest, "Rureal.Runtime.SCS.RootMatrix",
	EAutomationTestFlags::EditorContext | EAutomationTestFlags::ClientContext | EAutomationTestFlags::EngineFilter)

bool FRsScsRootMatrixTest::RunTest(const FString& Parameters)
{
	(void)Parameters;
	using namespace Rureal::ScsRuntimeFixture;
	FRuntimeScsWorld Fixture(*this);
	if (!Fixture.Create())
	{
		return false;
	}
	AActor* Empty = Fixture.Spawn(Fixture.Register({}), 0);
	if (Empty == nullptr)
	{
		return false;
	}
	TestNull(TEXT("A plain Actor with no script and no native scene remains rootless"), Empty->GetRootComponent());

	URsClass* NonScene = Fixture.Register({{"SpinOnly", Movement}});
	AActor* Fallback = Fixture.Spawn(NonScene, 2);
	if (Fallback == nullptr || Fixture.Read<URotatingMovementComponent>(*Fallback, TEXT("SpinOnly")) == nullptr)
	{
		return false;
	}
	const FName DefaultName = USceneComponent::GetDefaultSceneRootVariableName();
	const USceneComponent* DefaultRoot = Fixture.Read<USceneComponent>(*Fallback, DefaultName);
	TestTrue(TEXT("Only non-scene declarations produce exactly one engine-compatible fallback"),
		IsValid(DefaultRoot) && DefaultRoot == Fallback->GetRootComponent() && DefaultRoot->GetClass() == USceneComponent::StaticClass()
		&& DefaultRoot->GetFName() == DefaultName
		&& DefaultRoot->GetAttachParent() == nullptr && DefaultRoot->GetOwner() == Fallback
		&& DefaultRoot->CreationMethod == EComponentCreationMethod::SimpleConstructionScript);

	// Neither the first descriptor (non-scene), nor the first scene (a forward reference) is eligible.
	for (const bool bExplicit : {false, true})
	{
		URsClass* Class = Fixture.Register({{"Spin", Movement}, {"Tip", Scene, 0, 0, "Boom", "SpringEndpoint"},
			{"Candidate", Scene}, {"Boom", Arm}, {"Sibling", Scene}}, bExplicit ? FName(TEXT("Boom")) : NAME_None);
		AActor* Actor = Fixture.Spawn(Class, 5);
		if (Actor == nullptr)
		{
			return false;
		}
		USceneComponent* Candidate = Fixture.Read<USceneComponent>(*Actor, TEXT("Candidate"));
		USpringArmComponent* Boom = Fixture.Read<USpringArmComponent>(*Actor, TEXT("Boom"));
		USceneComponent* Sibling = Fixture.Read<USceneComponent>(*Actor, TEXT("Sibling"));
		USceneComponent* Tip = Fixture.Read<USceneComponent>(*Actor, TEXT("Tip"));
		if (!Candidate || !Boom || !Sibling || !Tip || !Fixture.Read<URotatingMovementComponent>(*Actor, TEXT("Spin")))
		{
			return false;
		}
		USceneComponent* Root = bExplicit ? Boom : Candidate;
		TestTrue(TEXT("The explicit root wins, otherwise the first free scene wins"), Actor->GetRootComponent() == Root
			&& !Root->GetAttachParent() && Root->GetAttachSocketName().IsNone());
		TestTrue(TEXT("All other free scenes attach directly to the selected instance"),
			(bExplicit ? Candidate : Boom)->GetAttachParent() == Root && Sibling->GetAttachParent() == Root);
		TestTrue(TEXT("The forward-reference child uses the real spring arm endpoint"),
			Tip->GetAttachParent() == Boom && Tip->GetAttachSocketName() == USpringArmComponent::SocketName);
		const USimpleConstructionScript* Script = Class->SimpleConstructionScript;
		TestTrue(TEXT("Only the chosen scene and the non-scene component are SCS top-level nodes"),
			Script != nullptr && Script->GetRootNodes().Num() == 2 && Script->GetAllNodes().Num() == 5
			&& IsValid(Script->GetRootNodes()[0]) && Script->GetRootNodes()[0]->GetVariableName() == Root->GetFName());
	}
	return true;
}

IMPLEMENT_SIMPLE_AUTOMATION_TEST(FRsScsNativeClassOverrideTest, "Rureal.Runtime.SCS.NativeClassOverride",
	EAutomationTestFlags::EditorContext | EAutomationTestFlags::ClientContext | EAutomationTestFlags::EngineFilter)

bool FRsScsNativeClassOverrideTest::RunTest(const FString& Parameters)
{
	(void)Parameters;
	using namespace Rureal::ScsRuntimeFixture;
	FRuntimeScsWorld Fixture(*this);
	if (!Fixture.Create())
	{
		return false;
	}
	const auto* Original = GetDefault<AStaticMeshActor>()->GetStaticMeshComponent();
	URsClass* Class = Fixture.Register({{"Boom", Arm, 0, 0, "StaticMeshComponent"},
		{"StaticMeshComponent", "/Script/Engine.InstancedStaticMeshComponent", EScriptComponentFlags::Override},
		{"Sibling", Scene}, {"Tip", Scene, 0, 0, "Boom", "SpringEndpoint"}}, NAME_None, TEXT("/Script/Engine.StaticMeshActor"));
	if (!TestNotNull(TEXT("Native default is present"), Original) || Class == nullptr)
	{
		return false;
	}
	const UStaticMeshComponent* Default = Class->GetDefaultObject<AStaticMeshActor>()->GetStaticMeshComponent();
	TestTrue(TEXT("The generated class overrides the actual subobject name before CDO creation"),
		Class->ComponentClassOverrides.Num() == 1 && Class->ComponentClassOverrides[0].ComponentName == Original->GetFName()
		&& IsValid(Default) && Default != Original && Default->GetClass() == UInstancedStaticMeshComponent::StaticClass());
	UStaticMeshComponent* Previous = nullptr;
	for (int32 Index = 0; Index < 2; ++Index)
	{
		AActor* Actor = Fixture.Spawn(Class, 3);
		if (Actor == nullptr)
		{
			return false;
		}
		auto* Mesh = Fixture.Read<UInstancedStaticMeshComponent>(*Actor, TEXT("StaticMeshComponent"), EComponentCreationMethod::Native);
		auto* Boom = Fixture.Read<USpringArmComponent>(*Actor, TEXT("Boom"));
		auto* Tip = Fixture.Read<USceneComponent>(*Actor, TEXT("Tip"));
		auto* Sibling = Fixture.Read<USceneComponent>(*Actor, TEXT("Sibling"));
		if (!Mesh || !Boom || !Tip || !Sibling)
		{
			return false;
		}
		TestTrue(TEXT("The inherited native root changes type, not identity or ownership"),
			Actor->GetRootComponent() == Mesh && Mesh != Previous && Mesh != Default && Mesh != Original
			&& Mesh->GetFName() == Original->GetFName() && !Mesh->GetAttachParent());
		TestTrue(TEXT("Explicit and implicit attachments use this actor's substituted root"),
			Boom->GetAttachParent() == Mesh && Sibling->GetAttachParent() == Mesh && Tip->GetAttachParent() == Boom
			&& Tip->GetAttachSocketName() == USpringArmComponent::SocketName);
		Previous = Mesh;
	}
	TestTrue(TEXT("Native parent defaults are untouched"), Original == GetDefault<AStaticMeshActor>()->GetStaticMeshComponent()
		&& Original->GetClass() == UStaticMeshComponent::StaticClass());
	return true;
}

IMPLEMENT_SIMPLE_AUTOMATION_TEST(FRsScsNativeOverrideWithoutScsTest, "Rureal.Runtime.SCS.NativeOverrideWithoutScs",
	EAutomationTestFlags::EditorContext | EAutomationTestFlags::ClientContext | EAutomationTestFlags::EngineFilter)

bool FRsScsNativeOverrideWithoutScsTest::RunTest(const FString& Parameters)
{
	(void)Parameters;
	using namespace Rureal::ScsRuntimeFixture;
	FRuntimeScsWorld Fixture(*this);
	if (!Fixture.Create())
	{
		return false;
	}
	const auto* Original = GetDefault<AStaticMeshActor>()->GetStaticMeshComponent();
	// No local component: the only declaration is a native default subobject override.
	// This must not synthesize an SCS or a fallback root.
	URsClass* Class = Fixture.Register(
		{{"StaticMeshComponent", "/Script/Engine.InstancedStaticMeshComponent", EScriptComponentFlags::Override}},
		NAME_None, TEXT("/Script/Engine.StaticMeshActor"));
	if (!TestNotNull(TEXT("Native default is present"), Original) || Class == nullptr)
	{
		return false;
	}
	const UStaticMeshComponent* Default = Class->GetDefaultObject<AStaticMeshActor>()->GetStaticMeshComponent();
	TestTrue(TEXT("An override-only class stores the class override and creates no SCS"),
		Class->SimpleConstructionScript == nullptr && Class->ComponentClassOverrides.Num() == 1
		&& Class->ComponentClassOverrides[0].ComponentName == Original->GetFName()
		&& IsValid(Default) && Default != Original && Default->GetClass() == UInstancedStaticMeshComponent::StaticClass());
	UStaticMeshComponent* Previous = nullptr;
	for (int32 Index = 0; Index < 2; ++Index)
	{
		AActor* Actor = Fixture.Spawn(Class, 0);
		if (Actor == nullptr)
		{
			return false;
		}
		auto* Mesh = Fixture.Read<UInstancedStaticMeshComponent>(*Actor, TEXT("StaticMeshComponent"),
			EComponentCreationMethod::Native);
		if (Mesh == nullptr)
		{
			return false;
		}
		TestTrue(TEXT("The native override remains the unattached actor root"),
			Actor->GetRootComponent() == Mesh && !Mesh->GetAttachParent()
			&& Mesh->GetFName() == Original->GetFName() && Mesh != Previous && Mesh != Default && Mesh != Original);
		Previous = Mesh;
	}
	TestTrue(TEXT("Native parent defaults are untouched by the override-only class"),
		Original == GetDefault<AStaticMeshActor>()->GetStaticMeshComponent()
		&& Original->GetClass() == UStaticMeshComponent::StaticClass());
	return true;
}

IMPLEMENT_SIMPLE_AUTOMATION_TEST(FRsScsInheritedSocketTest, "Rureal.Runtime.SCS.InheritedSocket",
	EAutomationTestFlags::EditorContext | EAutomationTestFlags::ClientContext | EAutomationTestFlags::EngineFilter)

bool FRsScsInheritedSocketTest::RunTest(const FString& Parameters)
{
	(void)Parameters;
	using namespace Rureal::ScsRuntimeFixture;
	FRuntimeScsWorld Fixture(*this);
	if (!Fixture.Create())
	{
		return false;
	}
	URsClass* Parent = Fixture.Register({{"Anchor", Scene}, {"ParentBoom", Arm, 0, 0, "Anchor"}}, TEXT("Anchor"));
	if (!Parent)
	{
		return false;
	}
	// A missing reflected lookup falls back to the actor root in ExecuteScriptOnActor.
	// Attaching to a non-root inherited arm makes that silent fallback observable.
	URsClass* Child = Fixture.Register({{"InheritedTip", Scene, 0, 0, "ParentBoom", "SpringEndpoint"},
		{"FreeChild", Scene}}, NAME_None, Parent->GetPathName());
	AActor* Actor = Fixture.Spawn(Child, 4);
	if (!Actor)
	{
		return false;
	}
	auto* Anchor = Fixture.Read<USceneComponent>(*Actor, TEXT("Anchor"));
	auto* Boom = Fixture.Read<USpringArmComponent>(*Actor, TEXT("ParentBoom"));
	auto* Endpoint = Fixture.Read<USceneComponent>(*Actor, TEXT("InheritedTip"));
	auto* Free = Fixture.Read<USceneComponent>(*Actor, TEXT("FreeChild"));
	const USCS_Node* Tip = Child->SimpleConstructionScript ? Child->SimpleConstructionScript->FindSCSNode(TEXT("InheritedTip")) : nullptr;
	TestTrue(TEXT("Inherited parent reference keeps its declaring class and variable"), Tip && !Tip->bIsParentComponentNative
		&& Tip->ParentComponentOwnerClassName == Parent->GetFName() && Tip->ParentComponentOrVariableName == TEXT("ParentBoom"));
	TestTrue(TEXT("Named and implicit parents are distinct actual components on this actor"), Anchor && Boom && Endpoint && Free
		&& Actor->GetRootComponent() == Anchor && !Anchor->GetAttachParent() && Boom->GetAttachParent() == Anchor
		&& Endpoint->GetAttachParent() == Boom && Endpoint->GetAttachSocketName() == USpringArmComponent::SocketName
		&& Free->GetAttachParent() == Anchor && Free->GetAttachSocketName().IsNone());
	AActor* Original = Fixture.Spawn(Parent, 2);
	if (!Original)
	{
		return false;
	}
	TestTrue(TEXT("Child SCS nodes never leak into the declaring parent"),
		Fixture.Read<USpringArmComponent>(*Original, TEXT("ParentBoom")) != Boom
		&& FindFProperty<FObjectProperty>(Parent, TEXT("InheritedTip")) == nullptr);
	return true;
}

#endif // WITH_DEV_AUTOMATION_TESTS

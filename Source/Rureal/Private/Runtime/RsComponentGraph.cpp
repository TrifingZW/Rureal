#include "Runtime/RsComponentGraph.h"

#include "Components/ActorComponent.h"
#include "Components/SceneComponent.h"
#include "Containers/StringConv.h"
#include "Engine/Blueprint.h"
#include "Engine/SCS_Node.h"
#include "Engine/SimpleConstructionScript.h"
#include "GameFramework/Actor.h"
#include "Internal/RsRuntimeInternal.h"
#include "Misc/SecureHash.h"
#include "Types/RsClass.h"
#include "UObject/Package.h"
#include "UObject/UObjectGlobals.h"
#include "UObject/UnrealType.h"

namespace Rureal::Internal
{
	namespace
	{
		/** A native override occupies a descriptor index but never receives an SCS node. */
		struct FComponentPlan
		{
			FName Name;
			FName ParentName;
			FName SocketName;
			FName ExternalParentName;
			FName ExternalParentOwner;
			UClass* Class = nullptr;
			UActorComponent* OverrideTarget = nullptr;
			int32 LocalParent = INDEX_NONE;
			bool bNativeParent = false;

			bool IsFreeSceneNode() const
			{
				return OverrideTarget == nullptr && ParentName.IsNone() && Class->IsChildOf(USceneComponent::StaticClass());
			}
		};

		/** Persisted FComponentKey identity: do not include descriptor order, attachment or component type. */
		FGuid MakeStableScsNodeGuid(const FString& ClassName, FName ComponentName)
		{
			FString Identity = FString::Printf(TEXT("RurealSCSNodeV1|%s|%s"), *ClassName, *ComponentName.ToString());
			Identity.ToLowerInline();
			FTCHARToUTF8 Utf8(*Identity);
			uint32 Hash[5];
			FSHA1::HashBuffer(Utf8.Get(), static_cast<uint64>(Utf8.Length()), reinterpret_cast<uint8*>(Hash));
			const FGuid Guid(Hash[1], Hash[2], Hash[3], Hash[4]);
			return Guid.IsValid() ? Guid : FGuid(0x52555245u, 0x414C5343u, 0x53434E4Fu, 0x00000001u);
		}

		/** A reused class can still own the old template. NewObject cannot recycle a different UClass. */
		bool PrepareTemplateSlot(URsClass& Owner, FName TemplateName, FString& OutError)
		{
			UObject* Previous = FindObjectFast<UObject>(&Owner, TemplateName);
			if (Previous == nullptr)
			{
				return true;
			}
			// Only displace our transient class-owned templates, never native defaults or asset exports.
			if (!IsValid(Previous) || Previous->GetOuter() != &Owner || !Previous->IsA<UActorComponent>()
				|| !Previous->HasAnyFlags(RF_Transient)
				|| Previous->HasAnyFlags(RF_ClassDefaultObject | RF_DefaultSubObject | RF_InheritableComponentTemplate)
				|| !Previous->Rename(nullptr, GetTransientPackage(), REN_DoNotDirty | REN_DontCreateRedirectors | REN_NonTransactional))
			{
				OutError = FString::Printf(TEXT("cannot replace component template '%s' safely."), *TemplateName.ToString());
				return false;
			}
			return true;
		}

		bool InstallNodes(URsClass& Owner, USimpleConstructionScript& Script, const TArray<FComponentPlan>& Plans,
			int32 RootIndex, bool bNeedsFallback, FString& OutError)
		{
			const FString ClassName = Owner.GetScriptClassName().ToString();
			auto CreateNode = [&](FName Name, UClass* Type) -> USCS_Node*
			{
				const FName TemplateName(*(Name.ToString() + USimpleConstructionScript::ComponentTemplateNameSuffix));
				if (!PrepareTemplateSlot(Owner, TemplateName, OutError))
				{
					return nullptr;
				}
				USCS_Node* Node = NewObject<USCS_Node>(&Script, NAME_None, RF_Transient);
				Node->SetVariableName(Name, false);
				Node->VariableGuid = MakeStableScsNodeGuid(ClassName, Name);
				Node->ComponentClass = Type;
				Node->ComponentTemplate = NewObject<UActorComponent>(&Owner, Type, TemplateName, RF_Transient | RF_ArchetypeObject);
				return Node;
			};

			// ValidateSceneRootNodes only creates the engine placeholder in editor builds. A non-empty
			// non-scene-only script otherwise bypasses ExecuteScriptOnActor's empty-script fallback.
			if (bNeedsFallback)
			{
				const FName DefaultName = USceneComponent::GetDefaultSceneRootVariableName();
				USCS_Node* Fallback = Script.GetDefaultSceneRootNode();
				if (Fallback == nullptr)
				{
					Fallback = CreateNode(DefaultName, USceneComponent::StaticClass());
					if (Fallback == nullptr)
					{
						return false;
					}
				}
				if (Fallback->GetVariableName() != DefaultName || !Fallback->ComponentTemplate
					|| Fallback->ComponentTemplate->GetClass() != USceneComponent::StaticClass())
				{
					OutError = TEXT("invalid or renamed SCS fallback root.");
					return false;
				}
				Fallback->VariableGuid = MakeStableScsNodeGuid(ClassName, DefaultName);
				Script.AddNode(Fallback);
			}

			TArray<USCS_Node*> Nodes;
			Nodes.SetNumZeroed(Plans.Num());
			for (int32 Index = 0; Index < Plans.Num(); ++Index)
			{
				const FComponentPlan& Plan = Plans[Index];
				if (Plan.OverrideTarget != nullptr)
				{
					continue;
				}
				USCS_Node* Node = CreateNode(Plan.Name, Plan.Class);
				if (Node == nullptr)
				{
					return false;
				}
				Node->ParentComponentOrVariableName = Plan.ExternalParentName;
				Node->ParentComponentOwnerClassName = Plan.ExternalParentOwner;
				Node->bIsParentComponentNative = Plan.bNativeParent;
				Node->AttachToName = Plan.SocketName;
				Nodes[Index] = Node;
			}

			// Add the selected scene root before top-level non-scene or externally parented nodes.
			if (RootIndex != INDEX_NONE)
			{
				Script.AddNode(Nodes[RootIndex]);
			}
			for (int32 Index = 0; Index < Plans.Num(); ++Index)
			{
				if (Nodes[Index] != nullptr && Index != RootIndex && Plans[Index].LocalParent == INDEX_NONE)
				{
					Script.AddNode(Nodes[Index]);
				}
			}
			for (int32 Index = 0; Index < Plans.Num(); ++Index)
			{
				const int32 ParentIndex = Plans[Index].LocalParent;
				if (ParentIndex != INDEX_NONE)
				{
					Nodes[ParentIndex]->AddChildNode(Nodes[Index]);
				}
			}
			Script.FixupRootNodeParentReferences();
			Script.ValidateSceneRootNodes();
			return true;
		}
	}

	bool BuildComponentGraph(URsClass& Class, UBlueprint* Blueprint,
		const Interop::FRsScriptClassDescriptor& Descriptor, FString& OutError)
	{
		using namespace Rureal::Interop;
		OutError.Reset();
		auto Fail = [&OutError](FString Reason)
		{
			OutError = MoveTemp(Reason);
			return false;
		};
		UClass* BaseClass = Class.GetSuperClass();
		const int32 Count = Descriptor.ComponentCount;
		if (!IsInGameThread() || BaseClass == nullptr || Count < 0 || (Count > 0 && Descriptor.Components == nullptr)
			|| Descriptor.PropertyCount < 0 || (Descriptor.PropertyCount > 0 && Descriptor.Properties == nullptr))
		{
			return Fail(TEXT("invalid component table."));
		}
		if (Count > 0 && !BaseClass->IsChildOf(AActor::StaticClass()))
		{
			return Fail(TEXT("default components require an Actor base class."));
		}

		AActor* BaseActor = Count > 0 ? BaseClass->GetDefaultObject<AActor>() : nullptr;
		auto FindNativeComponentProperty = [&](FName Name) -> UActorComponent*
		{
			const FObjectProperty* Property = FindFProperty<FObjectProperty>(BaseClass, Name);
			return BaseActor != nullptr && Property != nullptr && Property->ArrayDim == 1
				&& Property->PropertyClass != nullptr && Property->PropertyClass->IsChildOf(UActorComponent::StaticClass())
				? Cast<UActorComponent>(Property->GetObjectPropertyValue_InContainer(BaseActor)) : nullptr;
		};
		auto IsNativeDefault = [BaseActor](const UActorComponent* Component)
		{
			return IsValid(Component) && Component->GetOuter() == BaseActor && Component->IsDefaultSubobject()
				&& Component->CreationMethod == EComponentCreationMethod::Native;
		};

		TArray<FComponentPlan> Plans;
		TMap<FName, int32> Indices;
		TMap<const UActorComponent*, UClass*> NativeOverrides;
		bool bHasLocalComponents = false;
		for (int32 Index = 0; Index < Count; ++Index)
		{
			const auto& Component = Descriptor.Components[Index];
			FComponentPlan& Plan = Plans.AddDefaulted_GetRef();
			Plan.Name = Component.Name != nullptr ? FName(UTF8_TO_TCHAR(Component.Name)) : NAME_None;
			FText InvalidNameReason;
			if (Plan.Name.IsNone() || !Plan.Name.IsValidObjectName(InvalidNameReason) || Indices.Contains(Plan.Name)
				|| (Component.Flags & ~EScriptComponentFlags::Override) != 0)
			{
				return Fail(FString::Printf(TEXT("invalid or duplicate component declaration at index %d ('%s')."), Index, *Plan.Name.ToString()));
			}
			Indices.Add(Plan.Name, Index);
			Plan.Class = Component.ClassPath && Component.ClassPath[0] ? ResolveClassPath(Component.ClassPath) : nullptr;
			if (!IsValid(Plan.Class) || !Plan.Class->IsChildOf(UActorComponent::StaticClass())
				|| Plan.Class->HasAnyClassFlags(CLASS_Abstract | CLASS_Deprecated | CLASS_NewerVersionExists))
			{
				return Fail(FString::Printf(TEXT("component '%s' requires a concrete ActorComponent class."), *Plan.Name.ToString()));
			}
			if ((Component.Flags & EScriptComponentFlags::Override) != 0)
			{
				Plan.OverrideTarget = FindNativeComponentProperty(Plan.Name);
				if (!IsNativeDefault(Plan.OverrideTarget) || !Plan.Class->IsChildOf(Plan.OverrideTarget->GetClass())
					|| NativeOverrides.Contains(Plan.OverrideTarget) || Component.AttachmentComponent != nullptr || Component.AttachmentSocket != nullptr
					|| !Class.IsChildOf(Plan.Class->ClassWithin))
				{
					return Fail(FString::Printf(TEXT("invalid native component override '%s': expected a unique compatible default subobject without attachment settings."), *Plan.Name.ToString()));
				}
				if (Plan.Class != Plan.OverrideTarget->GetClass() && !GetAllowNativeComponentClassOverrides())
				{
					return Fail(FString::Printf(TEXT("invalid native component override '%s': [Kismet] bAllowNativeComponentClassOverrides is disabled."), *Plan.Name.ToString()));
				}
				NativeOverrides.Add(Plan.OverrideTarget, Plan.Class);
				continue;
			}

			bHasLocalComponents = true;
			if (Plan.Name == USceneComponent::GetDefaultSceneRootVariableName())
			{
				return Fail(TEXT("component name 'DefaultSceneRoot' is reserved for the SCS fallback root."));
			}
			// Both the class-owned template and the actor-owned instance must be legal outers.
			if (!Class.GetClass()->IsChildOf(Plan.Class->ClassWithin) || !Class.IsChildOf(Plan.Class->ClassWithin)
				|| FindFProperty<FProperty>(BaseClass, Plan.Name) != nullptr
				|| (BaseActor != nullptr && BaseActor->GetDefaultSubobjectByName(Plan.Name) != nullptr))
			{
				return Fail(FString::Printf(TEXT("component '%s' has an incompatible template outer or shadows an inherited property or subobject."), *Plan.Name.ToString()));
			}
			Plan.ParentName = Component.AttachmentComponent != nullptr ? FName(UTF8_TO_TCHAR(Component.AttachmentComponent)) : NAME_None;
			Plan.SocketName = Component.AttachmentSocket != nullptr ? FName(UTF8_TO_TCHAR(Component.AttachmentSocket)) : NAME_None;
			if ((Component.AttachmentComponent != nullptr && Plan.ParentName.IsNone())
				|| (Component.AttachmentSocket != nullptr && (Plan.SocketName.IsNone() || Plan.ParentName.IsNone())))
			{
				return Fail(FString::Printf(TEXT("component '%s' has an invalid attachment parent or socket; sockets require a named parent."), *Plan.Name.ToString()));
			}
		}

		int32 RootIndex = INDEX_NONE;
		for (int32 Index = 0; Index < Descriptor.PropertyCount; ++Index)
		{
			const auto& Property = Descriptor.Properties[Index];
			const FName Name(UTF8_TO_TCHAR(Property.Name)); // Already validated by CompileScriptClass.
			const int32* ComponentIndex = Indices.Find(Name);
			const bool bRoot = (Property.Flags & static_cast<uint32>(EScriptPropertyFlags::RootComponent)) != 0;
			const bool bComponent = (Property.Flags & static_cast<uint32>(EScriptPropertyFlags::Component)) != 0;
			if (ComponentIndex == nullptr || Plans[*ComponentIndex].OverrideTarget != nullptr)
			{
				if (ComponentIndex != nullptr && !bRoot && !bComponent)
				{
					return Fail(FString::Printf(TEXT("property '%s' shadows a native component override."), *Name.ToString()));
				}
				if (bRoot || bComponent)
				{
					return Fail(FString::Printf(TEXT("component property '%s' has no local component declaration."), *Name.ToString()));
				}
				continue;
			}
			const FComponentPlan& Plan = Plans[*ComponentIndex];
			const FObjectProperty* Slot = FindFProperty<FObjectProperty>(&Class, Name);
			if (Slot == nullptr || Slot->GetOwnerClass() != &Class || Slot->ArrayDim != 1 || !Slot->PropertyClass
				|| !Plan.Class->IsChildOf(Slot->PropertyClass))
			{
				return Fail(FString::Printf(TEXT("component '%s' is incompatible with its reflected property."), *Name.ToString()));
			}
			if (bRoot)
			{
				if (RootIndex != INDEX_NONE || !Plan.IsFreeSceneNode())
				{
					return Fail(FString::Printf(TEXT("invalid root component '%s': expected a single unattached SceneComponent."), *Name.ToString()));
				}
				RootIndex = *ComponentIndex;
			}
		}

		bool bInheritedRoot = BaseActor != nullptr && BaseActor->GetRootComponent() != nullptr;
		if (BaseActor && bHasLocalComponents && !bInheritedRoot)
		{
			// ExecuteConstruction promotes the first unattached native scene even when the
			// native CDO has not explicitly assigned RootComponent.
			for (const UActorComponent* Component : BaseActor->GetComponents())
			{
				const auto* Scene = Cast<USceneComponent>(Component);
				if (IsNativeDefault(Scene) && Scene->GetAttachParent() == nullptr)
				{
					bInheritedRoot = true;
					break;
				}
			}
		}
		TMap<FName, USCS_Node*> InheritedNodes;
		if (bHasLocalComponents)
		{
			for (UClass* Owner = BaseClass; Owner != nullptr; Owner = Owner->GetSuperClass())
			{
				UBlueprintGeneratedClass* Generated = Cast<UBlueprintGeneratedClass>(Owner);
				USimpleConstructionScript* Parent = Generated != nullptr ? Generated->SimpleConstructionScript.Get() : nullptr;
				if (Parent == nullptr)
				{
					continue;
				}
				for (USCS_Node* Node : Parent->GetAllNodes())
				{
					if (Node != nullptr && !InheritedNodes.Contains(Node->GetVariableName()))
					{
						InheritedNodes.Add(Node->GetVariableName(), Node);
					}
				}
				// Parent scripts run first. Even an active parent DefaultSceneRoot (or the
				// engine's empty-script root) cannot be displaced by adding a node to this SCS.
				bInheritedRoot |= Parent->GetRootNodes().IsEmpty();
				for (const USCS_Node* Node : Parent->GetRootNodes())
				{
					bInheritedRoot |= Node != nullptr && Node->ComponentClass != nullptr
						&& Node->ComponentClass->IsChildOf(USceneComponent::StaticClass());
				}
			}
		}
		if (RootIndex != INDEX_NONE && bInheritedRoot)
		{
			return Fail(FString::Printf(TEXT("root component '%s' cannot replace an inherited scene root."), *Plans[RootIndex].Name.ToString()));
		}

		for (FComponentPlan& Plan : Plans)
		{
			if (Plan.OverrideTarget != nullptr)
			{
				continue;
			}
			if (InheritedNodes.Contains(Plan.Name))
			{
				return Fail(FString::Printf(TEXT("component '%s' shadows an inherited SCS component."), *Plan.Name.ToString()));
			}
			if (Plan.ParentName.IsNone())
			{
				continue;
			}
			if (!Plan.Class->IsChildOf(USceneComponent::StaticClass()) || Plan.ParentName == Plan.Name)
			{
				return Fail(FString::Printf(TEXT("invalid attachment on component '%s': only scene components may attach, and cannot attach to themselves."), *Plan.Name.ToString()));
			}

			const USceneComponent* ParentTemplate = nullptr;
			const int32* ParentIndex = Indices.Find(Plan.ParentName);
			if (ParentIndex != nullptr && Plans[*ParentIndex].OverrideTarget == nullptr)
			{
				Plan.LocalParent = *ParentIndex;
				ParentTemplate = Cast<USceneComponent>(Plans[*ParentIndex].Class->GetDefaultObject());
			}
			else if (USCS_Node* Inherited = InheritedNodes.FindRef(Plan.ParentName); ParentIndex == nullptr && Inherited != nullptr)
			{
				// ExecuteScriptOnActor resolves inherited (unlike native) attachments through a reflected slot.
				const FObjectProperty* Slot = FindFProperty<FObjectProperty>(BaseClass, Plan.ParentName);
				UBlueprintGeneratedClass* GeneratedBase = Cast<UBlueprintGeneratedClass>(BaseClass);
				const USimpleConstructionScript* Script = Cast<USimpleConstructionScript>(Inherited->GetOuter());
				UClass* Owner = Script != nullptr ? Script->GetOwnerClass() : nullptr;
				USceneComponent* Actual = GeneratedBase != nullptr && Owner != nullptr
					? Cast<USceneComponent>(Inherited->GetActualComponentTemplate(GeneratedBase)) : nullptr;
				if (IsValid(Actual) && Slot != nullptr && Slot->ArrayDim == 1 && Slot->GetOwnerClass() == Owner
					&& Slot->PropertyClass && Actual->IsA(Slot->PropertyClass) && FindFProperty<FProperty>(&Class, Plan.ParentName) == Slot
					&& Actual->GetClass() == Inherited->ComponentClass)
				{
					ParentTemplate = Actual;
					Plan.ExternalParentName = Inherited->GetVariableName();
					Plan.ExternalParentOwner = Owner->GetFName();
				}
			}
			else if (BaseActor != nullptr)
			{
				UActorComponent* Native = ParentIndex != nullptr ? Plans[*ParentIndex].OverrideTarget
					: Cast<UActorComponent>(BaseActor->GetDefaultSubobjectByName(Plan.ParentName));
				if (Native == nullptr)
				{
					Native = FindNativeComponentProperty(Plan.ParentName);
				}
				if (IsNativeDefault(Native))
				{
					UClass* const* OverrideClass = NativeOverrides.Find(Native);
					ParentTemplate = Cast<USceneComponent>(OverrideClass != nullptr && *OverrideClass != Native->GetClass()
						? (*OverrideClass)->GetDefaultObject() : Native);
					Plan.ExternalParentName = Native->GetFName();
					Plan.bNativeParent = true;
				}
			}
			if (!IsValid(ParentTemplate))
			{
				return Fail(FString::Printf(TEXT("component '%s' attachment parent '%s' is missing or not a scene component."), *Plan.Name.ToString(), *Plan.ParentName.ToString()));
			}
			// USpringArmComponent advertises SpringEndpoint through QuerySupportedSockets, not DoesSocketExist.
			if (!Plan.SocketName.IsNone() && !ParentTemplate->DoesSocketExist(Plan.SocketName)
				&& !ParentTemplate->GetAllSocketNames().Contains(Plan.SocketName))
			{
				return Fail(FString::Printf(TEXT("component '%s' attachment socket '%s' does not exist on parent '%s'."),
					*Plan.Name.ToString(), *Plan.SocketName.ToString(), *Plan.ParentName.ToString()));
			}
		}

		if (!bInheritedRoot && RootIndex == INDEX_NONE)
		{
			RootIndex = Plans.IndexOfByPredicate([](const FComponentPlan& Plan) { return Plan.IsFreeSceneNode(); });
		}
		if (RootIndex != INDEX_NONE)
		{
			for (int32 Index = 0; Index < Count; ++Index)
			{
				if (Index != RootIndex && Plans[Index].IsFreeSceneNode())
				{
					Plans[Index].LocalParent = RootIndex;
				}
			}
		}

		// Validate every edge before allocating templates, including forward declarations and disconnected cycles.
		TArray<int32> Walks;
		Walks.Init(INDEX_NONE, Count);
		for (int32 Index = 0; Index < Count; ++Index)
		{
			int32 Node = Index;
			while (Node != INDEX_NONE && Walks[Node] == INDEX_NONE)
			{
				Walks[Node] = Index;
				Node = Plans[Node].LocalParent;
			}
			if (Node != INDEX_NONE && Walks[Node] == Index)
			{
				return Fail(FString::Printf(TEXT("component '%s' is in a local attachment cycle."), *Plans[Node].Name.ToString()));
			}
		}
		const bool bNeedsFallback = bHasLocalComponents && RootIndex == INDEX_NONE && !bInheritedRoot;
		if (bNeedsFallback && FindFProperty<FProperty>(&Class, USceneComponent::GetDefaultSceneRootVariableName()) != nullptr)
		{
			return Fail(TEXT("property 'DefaultSceneRoot' conflicts with the SCS fallback root."));
		}

		// UBlueprintGeneratedClass::SetupObjectInitializer consumes the generated class table,
		// not the editor Blueprint's table. Use actual default subobject names, not property names.
		Class.ComponentClassOverrides.Reset(NativeOverrides.Num());
		for (const FComponentPlan& Plan : Plans)
		{
			if (Plan.OverrideTarget != nullptr)
			{
				Class.ComponentClassOverrides.Emplace(Plan.OverrideTarget->GetFName(), Plan.Class);
			}
		}
		Class.SimpleConstructionScript = nullptr;
		USimpleConstructionScript* Script = bHasLocalComponents ? NewObject<USimpleConstructionScript>(&Class) : nullptr;
		Class.SimpleConstructionScript = Script;
#if WITH_EDITORONLY_DATA
		if (Blueprint != nullptr)
		{
			Blueprint->SimpleConstructionScript = Script;
			Blueprint->ComponentClassOverrides = Class.ComponentClassOverrides;
		}
#else
		(void)Blueprint;
#endif
		if (Script != nullptr && !InstallNodes(Class, *Script, Plans, RootIndex, bNeedsFallback, OutError))
		{
			return false;
		}
		if (bNeedsFallback)
		{
			// Kismet normally creates the SCS variable. The managed compiler does not. Add it
			// after placeholder creation (UE would otherwise uniquify the node name), before Link.
			const FName Name = USceneComponent::GetDefaultSceneRootVariableName();
			USCS_Node* Fallback = Script->FindSCSNode(Name);
			if (!Fallback || !Script->GetRootNodes().Contains(Fallback))
			{
				return Fail(TEXT("the SCS fallback root was not installed."));
			}
			auto* Slot = new FObjectProperty(&Class, Name);
			Slot->PropertyClass = USceneComponent::StaticClass();
			Slot->SetPropertyFlags(CPF_BlueprintVisible | CPF_BlueprintReadOnly | CPF_NonTransactional);
			Class.AddCppProperty(Slot);
		}
		return true;
	}

	bool CheckComponentDefaults(const URsClass& Class, UObject* DefaultObject, FString& OutError)
	{
		OutError.Reset();
		if (!IsValid(DefaultObject) || !DefaultObject->HasAnyFlags(RF_ClassDefaultObject) || DefaultObject->GetClass() != &Class)
		{
			OutError = TEXT("missing script class default object.");
			return false;
		}
		for (const FBPComponentClassOverride& Override : Class.ComponentClassOverrides)
		{
			const UActorComponent* Component = Cast<UActorComponent>(DefaultObject->GetDefaultSubobjectByName(Override.ComponentName));
			if (!IsValid(Component) || Component->GetClass() != Override.ComponentClass || Component->GetOuter() != DefaultObject
				|| !Component->IsDefaultSubobject() || Component->CreationMethod != EComponentCreationMethod::Native)
			{
				OutError = FString::Printf(TEXT("native constructor did not apply component class override '%s'."), *Override.ComponentName.ToString());
				return false;
			}
		}
		return true;
	}

	bool RepointNativeComponentDefaults(const URsClass& Class, UObject& DefaultObject, FString& OutError)
	{
		OutError.Reset();
		if (Class.ComponentClassOverrides.IsEmpty())
		{
			return true;
		}

		UClass* const ParentClass = Class.GetSuperClass();
		UObject* const ParentDefaultObject = ParentClass != nullptr ? ParentClass->GetDefaultObject() : nullptr;
		TMap<UObject*, UObject*> Replacements;
		for (const FBPComponentClassOverride& Override : Class.ComponentClassOverrides)
		{
			UObject* const Replacement = DefaultObject.GetDefaultSubobjectByName(Override.ComponentName);
			if (!IsValid(Replacement) || Replacement->GetClass() != Override.ComponentClass || Replacement->GetOuter() != &DefaultObject)
			{
				OutError = FString::Printf(TEXT("missing default subobject for component class override '%s'."), *Override.ComponentName.ToString());
				return false;
			}
			UObject* const Inherited = IsValid(ParentDefaultObject)
				? ParentDefaultObject->GetDefaultSubobjectByName(Override.ComponentName) : nullptr;
			if (IsValid(Inherited) && Inherited != Replacement)
			{
				Replacements.Add(Inherited, Replacement);
			}
		}
		if (Replacements.IsEmpty())
		{
			return true;
		}

		// The CDO constructor created the correct subobjects, but inherited native property
		// initialization copies the parent CDO's references afterwards. Restore the slots here.
		for (TFieldIterator<FObjectProperty> It(&Class); It; ++It)
		{
			FObjectProperty* const Property = *It;
			if (Property->ArrayDim != 1)
			{
				continue;
			}
			UObject* const Value = Property->GetObjectPropertyValue_InContainer(&DefaultObject);
			if (UObject* const* Replacement = Replacements.Find(Value))
			{
				Property->SetObjectPropertyValue_InContainer(&DefaultObject, *Replacement);
			}
		}
		return true;
	}
}

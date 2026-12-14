#include "Extensions/Replication/RurealReplicatedObject.h"

#include "Components/ActorComponent.h"
#include "Engine/BlueprintGeneratedClass.h"
#include "Engine/Engine.h"
#include "Engine/NetDriver.h"
#include "GameFramework/Actor.h"
#include "UObject/Package.h"

namespace
{
	/**
	 * Resolve the actor that owns the replicated subobject registry for this object.
	 * The component (when present) owns the registry entry, so both it and its owner
	 * are returned. The outer walk is required for nested non-Actor outers.
	 */
	AActor* FindOwningRegistration(UObject* Object, UActorComponent*& OutComponent)
	{
		OutComponent = nullptr;
		for (UObject* Outer = Object != nullptr ? Object->GetOuter() : nullptr;
			Outer != nullptr; Outer = Outer->GetOuter())
		{
			if (UActorComponent* Component = Cast<UActorComponent>(Outer))
			{
				OutComponent = Component;
				return Component->GetOwner();
			}
			if (AActor* Actor = Cast<AActor>(Outer))
			{
				return Actor;
			}
		}
		return nullptr;
	}

	bool IsRegisteredSubObject(const AActor& Owner, const UActorComponent* Component, const UObject& SubObject)
	{
		return Component != nullptr
			? Component->IsReplicatedSubObjectRegistered(&SubObject)
			: Owner.IsReplicatedSubObjectRegistered(&SubObject);
	}

	void RemoveRegisteredSubObject(AActor& Owner, UActorComponent* Component, UObject& SubObject)
	{
		if (Component != nullptr)
		{
			Owner.RemoveActorComponentReplicatedSubObject(Component, &SubObject);
		}
		else
		{
			Owner.RemoveReplicatedSubObject(&SubObject);
		}
	}
}

UWorld* URurealReplicatedObject::GetWorld() const
{
	if (GetOuter() == nullptr)
	{
		return nullptr;
	}

	if (Cast<UPackage>(GetOuter()) != nullptr)
	{
		return Cast<UWorld>(GetOuter()->GetOuter());
	}

	const AActor* Owner = GetOwningActor();
	return Owner != nullptr ? Owner->GetWorld() : nullptr;
}

void URurealReplicatedObject::GetLifetimeReplicatedProps(
	TArray<FLifetimeProperty>& OutLifetimeProps) const
{
	Super::GetLifetimeReplicatedProps(OutLifetimeProps);

	if (UBlueprintGeneratedClass* GeneratedClass = Cast<UBlueprintGeneratedClass>(GetClass()))
	{
		GeneratedClass->GetLifetimeBlueprintReplicationList(OutLifetimeProps);
	}
}

bool URurealReplicatedObject::IsSupportedForNetworking() const
{
	return ReplicationState == ERurealReplicationState::Replicates;
}

int32 URurealReplicatedObject::GetFunctionCallspace(UFunction* Function, FFrame* Stack)
{
	if (HasAnyFlags(RF_ClassDefaultObject) || !IsSupportedForNetworking())
	{
		return GEngine != nullptr ? GEngine->GetGlobalFunctionCallspace(Function, this, Stack) : 0;
	}

	// A registered subobject may be outered to a plain UObject below its component or
	// actor. Route callspace through the owning actor instead of the immediate outer.
	if (AActor* Owner = GetOwningActor())
	{
		return Owner->GetFunctionCallspace(Function, Stack);
	}
	return GEngine != nullptr ? GEngine->GetGlobalFunctionCallspace(Function, this, Stack) : 0;
}

bool URurealReplicatedObject::CallRemoteFunction(
	UFunction* Function,
	void* Parms,
	struct FOutParmRec* OutParms,
	FFrame* Stack)
{
	AActor* Owner = GetOwningActor();
	if (Owner == nullptr)
	{
		return false;
	}

	UNetDriver* NetDriver = Owner->GetNetDriver();
	if (!IsValid(NetDriver))
	{
		return false;
	}

	NetDriver->ProcessRemoteFunction(Owner, Function, Parms, OutParms, Stack, this);
	return true;
}

AActor* URurealReplicatedObject::GetOwningActor() const
{
	return GetTypedOuter<AActor>();
}

void URurealReplicatedObject::DestroyObject()
{
	if (!IsValid(this))
	{
		return;
	}

	// The registry keeps a reference while the object is garbage; unregister first so
	// the owner stops treating a doomed object as a live replicated subobject.
	UActorComponent* Component = nullptr;
	if (AActor* Owner = FindOwningRegistration(this, Component);
		Owner != nullptr && IsRegisteredSubObject(*Owner, Component, *this))
	{
		RemoveRegisteredSubObject(*Owner, Component, *this);
	}

	MarkAsGarbage();
}

bool URurealReplicatedObject::DestroyOnRemotePeers()
{
	UActorComponent* Component = nullptr;
	AActor* Owner = FindOwningRegistration(this, Component);
	if (!IsValid(this) || !IsValid(Owner) || !Owner->HasAuthority()
		|| !IsRegisteredSubObject(*Owner, Component, *this))
	{
		return false;
	}

	if (Component != nullptr)
	{
		Owner->DestroyReplicatedSubObjectOnRemotePeers(Component, this);
	}
	else
	{
		Owner->DestroyReplicatedSubObjectOnRemotePeers(this);
	}
	return true;
}

bool URurealReplicatedObject::TearOffOnRemotePeers()
{
	UActorComponent* Component = nullptr;
	AActor* Owner = FindOwningRegistration(this, Component);
	if (!IsValid(this) || !IsValid(Owner) || !Owner->HasAuthority()
		|| !IsRegisteredSubObject(*Owner, Component, *this))
	{
		return false;
	}

	if (Component != nullptr)
	{
		Owner->TearOffReplicatedSubObjectOnRemotePeers(Component, this);
	}
	else
	{
		Owner->TearOffReplicatedSubObjectOnRemotePeers(this);
	}
	return true;
}

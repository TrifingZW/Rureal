#include "Extensions/Replication/RurealReplicatedObject.h"

#include "Engine/BlueprintGeneratedClass.h"
#include "Engine/Engine.h"
#include "Engine/NetDriver.h"
#include "GameFramework/Actor.h"
#include "UObject/Package.h"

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

	return GetOuter() != nullptr ? GetOuter()->GetFunctionCallspace(Function, Stack) : 0;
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
	if (IsValid(this))
	{
		MarkAsGarbage();
	}
}

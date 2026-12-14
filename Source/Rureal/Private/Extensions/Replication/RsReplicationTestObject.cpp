#include "Extensions/Replication/RsReplicationTestObject.h"

#include "Net/UnrealNetwork.h"

void URsReplicationTestObject::GetLifetimeReplicatedProps(TArray<FLifetimeProperty>& OutLifetimeProps) const
{
	Super::GetLifetimeReplicatedProps(OutLifetimeProps);
	DOREPLIFETIME(URsReplicationTestObject, ProbeValue);
}

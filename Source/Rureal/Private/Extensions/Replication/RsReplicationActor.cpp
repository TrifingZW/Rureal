#include "Extensions/Replication/RsReplicationActor.h"

#include "Types/RsClass.h"
#include "UObject/CoreNet.h"
#include "UObject/UnrealType.h"

ARsReplicationActor::ARsReplicationActor()
{
	bReplicates = true;
	SetCallPreReplication(true);
}

void ARsReplicationActor::GetLifetimeReplicatedProps(TArray<FLifetimeProperty>& OutLifetimeProps) const
{
	Super::GetLifetimeReplicatedProps(OutLifetimeProps);
	const TArray<FRepRecord>& Reps = GetClass()->ClassReps;
	for (FLifetimeProperty& Slot : OutLifetimeProps)
	{
		const FProperty* Field = Reps.IsValidIndex(Slot.RepIndex) ? Reps[Slot.RepIndex].Property : nullptr;
		if (Field != nullptr && Cast<URsClass>(Field->GetOwnerClass()) != nullptr)
		{
			Slot.bIsPushBased = false;
		}
	}
}

void ARsReplicationActor::GetReplicatedCustomConditionState(FCustomPropertyConditionState& OutActiveState) const
{
	Super::GetReplicatedCustomConditionState(OutActiveState);
	URsClass::ApplyReplicationConditions(*this, &OutActiveState);
}

void ARsReplicationActor::PreReplication(IRepChangedPropertyTracker& ChangedPropertyTracker)
{
	Super::PreReplication(ChangedPropertyTracker);
	URsClass::ApplyReplicationConditions(*this, nullptr);
}

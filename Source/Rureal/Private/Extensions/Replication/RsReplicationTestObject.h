#pragma once

#include "CoreMinimal.h"
#include "Extensions/Replication/RurealReplicatedObject.h"
#include "RsReplicationTestObject.generated.h"

/** Concrete test-only subclass; the production base is abstract. */
UCLASS()
class URsReplicationTestObject : public URurealReplicatedObject
{
	GENERATED_BODY()

public:
	virtual void GetLifetimeReplicatedProps(TArray<FLifetimeProperty>& OutLifetimeProps) const override;

	/** Server-authored value used by the component subobject network scenario. */
	UPROPERTY(Replicated)
	int32 ProbeValue = 0;
};

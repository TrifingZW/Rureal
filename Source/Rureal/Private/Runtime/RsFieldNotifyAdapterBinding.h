#pragma once

#include "CoreMinimal.h"
#include "Engine/DynamicBlueprintBinding.h"
#include "RsFieldNotifyAdapterBinding.generated.h"

class URsClass;
namespace Rureal::Interop
{
	struct FRsScriptClassDescriptor;
}

/** Names are copied while the descriptor is borrowed. An empty pair denotes ordinary storage. */
USTRUCT()
struct FRsFieldNotifyAdapterRoute
{
	GENERATED_BODY()

	UPROPERTY()
	FName Getter;

	UPROPERTY()
	FName Setter;
};

/**
 * Class-local access policy for the separate native adapter. Unlike editor metadata, these
 * names also exist when registering in a cooked game. This binding installs no delegates,
 * implements no interface and holds neither targets nor FProperty/foreign function pointers.
 */
UCLASS(Transient)
class URsFieldNotifyAdapterBinding final : public UDynamicBlueprintBinding
{
	GENERATED_BODY()

public:
	/** After interface resolution, reject synthetic native interface entries and replace our class-local policy. */
	static bool Install(URsClass& Owner, const Rureal::Interop::FRsScriptClassDescriptor& Descriptor, FString& OutError);

	const FRsFieldNotifyAdapterRoute* Find(FName Name) const { return Fields.Find(Name); }

private:
	UPROPERTY()
	TMap<FName, FRsFieldNotifyAdapterRoute> Fields;
};

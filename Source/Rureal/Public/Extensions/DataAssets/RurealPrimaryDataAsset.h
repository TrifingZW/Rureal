#pragma once

#include "CoreMinimal.h"
#include "Engine/DataAsset.h"
#include "RurealPrimaryDataAsset.generated.h"

/** 供 Rust 脚本类派生的主数据资产基类。 */
UCLASS(Abstract)
class RUREAL_API URurealPrimaryDataAsset : public UPrimaryDataAsset
{
	GENERATED_BODY()

public:
	virtual FPrimaryAssetId GetPrimaryAssetId() const override;

protected:
	/** AssetManager 用于识别该资产的名称。 */
	UPROPERTY(BlueprintReadWrite, EditAnywhere, Category = "Rureal|Asset Manager")
	FName AssetName;
};

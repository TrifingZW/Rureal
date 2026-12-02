#include "Extensions/DataAssets/RurealPrimaryDataAsset.h"

FPrimaryAssetId URurealPrimaryDataAsset::GetPrimaryAssetId() const
{
	return FPrimaryAssetId(AssetName, GetFName());
}

#include "RsContentSnapshot.h"

#include "AssetRegistry/AssetData.h"
#include "Engine/AssetManager.h"
#include "HAL/IConsoleManager.h"
#include "Misc/PackageName.h"

namespace
{
	bool IsSnapshotIdPart(const FString& Value)
	{
		if (Value.IsEmpty() || Value.TrimStartAndEnd() != Value
			|| Value.Equals(TEXT("None"), ESearchCase::IgnoreCase) || Value.Contains(TEXT(":")))
		{
			return false;
		}
		for (TCHAR Character : Value)
		{
			if (Character < 0x20 || (Character >= 0x7f && Character <= 0x9f))
			{
				return false;
			}
		}
		return true;
	}
}

namespace RurealContentSnapshot
{
	bool ExportPrimaryAssets(const FString& Output)
	{
		UAssetManager* Manager = UAssetManager::GetIfInitialized();
		if (Manager == nullptr)
		{
			UE_LOG(LogRurealContentSnapshot, Error, TEXT("The asset manager is not initialized; retry after editor startup."));
			return false;
		}

		TArray<FPrimaryAssetTypeInfo> Types;
		Manager->GetPrimaryAssetTypeInfoList(Types);
		TArray<FString> Rows;
		for (const FPrimaryAssetTypeInfo& Type : Types)
		{
			if (Type.bIsEditorOnly || Type.bIsDynamicAsset)
			{
				continue;
			}
			const FString TypeName = Type.PrimaryAssetType.ToString();
			if (!IsSnapshotIdPart(TypeName))
			{
				UE_LOG(LogRurealContentSnapshot, Error, TEXT("Invalid primary asset type: %s"), *TypeName);
				return false;
			}
			Rows.Add(FString::Printf(TEXT("type\t%s"), *TypeName));

			TArray<FPrimaryAssetId> Ids;
			Manager->GetPrimaryAssetIdList(Type.PrimaryAssetType, Ids);
			for (const FPrimaryAssetId& Id : Ids)
			{
				const FString Name = Id.PrimaryAssetName.ToString();
				const FSoftObjectPath ObjectPath = Manager->GetPrimaryAssetPath(Id);
				const FString Path = ObjectPath.ToString();
				FAssetData AssetData;
				if (!Id.IsValid() || Id.PrimaryAssetType != Type.PrimaryAssetType || !IsSnapshotIdPart(Name)
					|| !ObjectPath.GetSubPathString().IsEmpty() || !FPackageName::IsValidObjectPath(Path)
					|| !Manager->GetPrimaryAssetData(Id, AssetData) || AssetData.IsRedirector()
					|| !FPackageName::DoesPackageExist(ObjectPath.GetLongPackageName()))
				{
					UE_LOG(LogRurealContentSnapshot, Error,
						TEXT("Invalid primary asset record %s -> %s; save assets and refresh the asset manager before exporting."),
						*Id.ToString(), *Path);
					return false;
				}
				Rows.Add(FString::Printf(TEXT("asset\t%s\t%s\t%s"), *TypeName, *Name, *Path));
			}
		}

		return Publish(Output, TEXT("rureal-primary-assets\t1"), Rows);
	}
}

namespace
{
	void ExportPrimaryAssetsCommand()
	{
		RurealContentSnapshot::ExportPrimaryAssets();
	}

	void RequestPrimaryAssetSnapshot()
	{
		if (UAssetManager::GetIfInitialized() != nullptr)
		{
			UAssetManager::CallOrRegister_OnCompletedInitialScan(
				FSimpleMulticastDelegate::FDelegate::CreateStatic(&ExportPrimaryAssetsCommand));
		}
		else
		{
			UE_LOG(LogRurealContentSnapshot, Error, TEXT("The asset manager is not initialized; retry after editor startup."));
		}
	}

	FAutoConsoleCommand ExportPrimaryAssetSnapshot(
		TEXT("rureal.ExportPrimaryAssetSnapshot"),
		TEXT("Exports primary asset IDs and paths to Intermediate/Rureal/Content/PrimaryAssets.tsv."),
		FConsoleCommandDelegate::CreateStatic(&RequestPrimaryAssetSnapshot));
}

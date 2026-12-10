#include "RsContentSnapshot.h"

#include "AssetRegistry/ARFilter.h"
#include "AssetRegistry/AssetData.h"
#include "AssetRegistry/IAssetRegistry.h"
#include "HAL/IConsoleManager.h"
#include "Internationalization/StringTable.h"
#include "Internationalization/StringTableCore.h"
#include "Misc/PackageName.h"
#include "UObject/Package.h"

namespace RurealContentSnapshot
{
	bool ExportStringTables(const FString& Output)
	{
		IAssetRegistry* Registry = IAssetRegistry::Get();
		if (!Registry || !Registry->IsSearchAllAssets() || Registry->IsLoadingAssets())
		{
			UE_LOG(LogRurealContentSnapshot, Error, TEXT("The asset registry has not finished searching all assets; retry after editor startup."));
			return false;
		}

		FARFilter Filter;
		Filter.ClassPaths.Add(UStringTable::StaticClass()->GetClassPathName());
		Filter.bRecursiveClasses = true;
		Filter.bIncludeOnlyOnDiskAssets = true;
		TArray<FAssetData> Assets;
		if (!Registry->GetAssets(Filter, Assets))
		{
			UE_LOG(LogRurealContentSnapshot, Error, TEXT("Unable to enumerate saved String Table assets."));
			return false;
		}

		TArray<FString> Rows;
		for (const FAssetData& Asset : Assets)
		{
			if (!Asset.IsTopLevelAsset())
			{
				continue;
			}
			const FString Path = Asset.GetSoftObjectPath().ToString();
			if (!FPackageName::IsValidObjectPath(Path) || !FPackageName::DoesPackageExist(Asset.PackageName.ToString()))
			{
				UE_LOG(LogRurealContentSnapshot, Error, TEXT("Invalid String Table asset path: %s; refresh the asset registry before exporting."), *Path);
				return false;
			}
			const UStringTable* Table = Cast<UStringTable>(Asset.GetAsset());
			if (!Table || !Table->GetStringTableId().ToString().Equals(Path, ESearchCase::CaseSensitive)
				|| Table->GetOutermost()->IsDirty())
			{
				UE_LOG(LogRurealContentSnapshot, Error, TEXT("Cannot export String Table %s; save the asset and verify that the path resolves without a redirect."), *Path);
				return false;
			}

			Rows.Add(FString::Printf(TEXT("table\t%s"), *Path));
			bool bValidKeys = true;
			Table->GetStringTable()->EnumerateSourceStrings([&](const FString& Key, const FString&)
			{
				if (Key.IsEmpty() || Key.GetCharArray().Find(0) != Key.Len())
				{
					UE_LOG(LogRurealContentSnapshot, Error, TEXT("Invalid empty or NUL-containing String Table key in %s."), *Path);
					bValidKeys = false;
					return false;
				}
				FString Escaped = Key;
				Escaped.ReplaceInline(TEXT("\\"), TEXT("\\\\"), ESearchCase::CaseSensitive);
				Escaped.ReplaceInline(TEXT("\t"), TEXT("\\t"), ESearchCase::CaseSensitive);
				Escaped.ReplaceInline(TEXT("\r"), TEXT("\\r"), ESearchCase::CaseSensitive);
				Escaped.ReplaceInline(TEXT("\n"), TEXT("\\n"), ESearchCase::CaseSensitive);
				Rows.Add(FString::Printf(TEXT("key\t%s\t%s"), *Path, *Escaped));
				return true;
			});
			if (!bValidKeys)
			{
				return false;
			}
		}

		return Publish(Output, TEXT("rureal-string-tables\t1"), Rows);
	}
}

namespace
{
	void ExportStringTableSnapshotCommand()
	{
		RurealContentSnapshot::ExportStringTables();
	}

	FAutoConsoleCommand ExportStringTableSnapshot(
		TEXT("rureal.ExportStringTableSnapshot"),
		TEXT("Exports saved String Table asset IDs and keys to Intermediate/Rureal/Content/StringTables.tsv."),
		FConsoleCommandDelegate::CreateStatic(&ExportStringTableSnapshotCommand));
}

#include "RsContentSnapshot.h"

#include "GameplayTagContainer.h"
#include "GameplayTagsManager.h"
#include "HAL/IConsoleManager.h"

namespace
{
	bool IsSnapshotTagName(const FString& Name)
	{
		if (Name.IsEmpty() || Name.StartsWith(TEXT(" ")) || Name.EndsWith(TEXT(" "))
			|| Name.StartsWith(TEXT(".")) || Name.EndsWith(TEXT(".")) || Name.Contains(TEXT("..")))
		{
			return false;
		}
		for (TCHAR Character : Name)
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
	bool CollectGameplayTags(TArray<FString>& Rows)
	{
		Rows.Reset();
		UGameplayTagsManager& Manager = UGameplayTagsManager::Get();
		FGameplayTagContainer Tags;
		// Implicit parents are registered and can be used for hierarchical matches.
		Manager.RequestAllGameplayTags(Tags, /*OnlyIncludeDictionaryTags=*/false);
		Rows.Reserve(Tags.Num());
		for (const FGameplayTag& Tag : Tags)
		{
			const FString Name = Tag.ToString();
			if (!Tag.IsValid() || !IsSnapshotTagName(Name) || !Manager.IsValidGameplayTagString(Name))
			{
				UE_LOG(LogRurealContentSnapshot, Error, TEXT("Invalid gameplay tag in snapshot: %s"), *Name);
				return false;
			}
			Rows.Add(FString::Printf(TEXT("tag\t%s"), *Name));
		}
		return true;
	}

	bool ExportGameplayTags(const FString& Output)
	{
		TArray<FString> Rows;
		return CollectGameplayTags(Rows) && PublishCatalog(Output, TEXT("rureal-gameplay-tags\t1"), Rows);
	}
}

namespace
{
	void ExportGameplayTagsCommand()
	{
		RurealContentSnapshot::ExportGameplayTags();
	}

	void RequestGameplayTagSnapshot()
	{
		UGameplayTagsManager::CallOrRegister_OnDoneAddingNativeTagsDelegate(
			FSimpleMulticastDelegate::FDelegate::CreateStatic(&ExportGameplayTagsCommand));
	}

	FAutoConsoleCommand ExportGameplayTagSnapshotCommand(
		TEXT("rureal.ExportGameplayTagSnapshot"),
		TEXT("Exports registered tags to Intermediate/Rureal/Content/GameplayTags.tsv."),
		FConsoleCommandDelegate::CreateStatic(&RequestGameplayTagSnapshot));
}

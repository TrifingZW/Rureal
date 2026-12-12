#include "RsContentSnapshot.h"

#include "Engine/CollisionProfile.h"
#include "HAL/IConsoleManager.h"

namespace
{
	bool IsCollisionSnapshotName(const FString& Name)
	{
		if (Name.IsEmpty() || Name.TrimStartAndEnd() != Name || Name.Equals(TEXT("None"), ESearchCase::IgnoreCase))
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
	bool CollectCollision(TArray<FString>& Rows)
	{
		Rows.Reset();
		const UCollisionProfile* Settings = UCollisionProfile::Get();
		if (!Settings)
		{
			UE_LOG(LogRurealContentSnapshot, Error, TEXT("Collision settings are unavailable."));
			return false;
		}
		for (int32 Index = 0; Index < ECC_MAX; ++Index)
		{
			const ECollisionChannel Channel = static_cast<ECollisionChannel>(Index);
			const EObjectTypeQuery ObjectQuery = Settings->ConvertToObjectType(Channel);
			const ETraceTypeQuery TraceQuery = Settings->ConvertToTraceType(Channel);
			const bool bObject = ObjectQuery != ObjectTypeQuery_MAX;
			const bool bTrace = TraceQuery != TraceTypeQuery_MAX;
			// Unassigned slots also have display names. Only query-mapped channels are usable here.
			if (!bObject && !bTrace)
			{
				continue;
			}
			const FString Name = Settings->ReturnChannelNameFromContainerIndex(Index).ToString();
			const int32 QueryIndex = bTrace ? static_cast<int32>(TraceQuery) : static_cast<int32>(ObjectQuery);
			if (!IsCollisionSnapshotName(Name) || (bObject && bTrace)
				|| Settings->ConvertToCollisionChannel(bTrace, QueryIndex) != Channel)
			{
				UE_LOG(LogRurealContentSnapshot, Error, TEXT("Invalid collision channel %d (%s)."), Index, *Name);
				return false;
			}
			Rows.Add(FString::Printf(TEXT("channel\t%s\t%d\t%s\t%d"), *Name, Index,
				bTrace ? TEXT("trace") : TEXT("object"), QueryIndex));
		}

		for (int32 Index = 0; Index < Settings->GetNumOfProfiles(); ++Index)
		{
			const FCollisionResponseTemplate* Profile = Settings->GetProfileByIndex(Index);
			const FString Name = Profile ? Profile->Name.ToString() : FString();
			if (!IsCollisionSnapshotName(Name))
			{
				UE_LOG(LogRurealContentSnapshot, Error, TEXT("Invalid collision profile at index %d."), Index);
				return false;
			}
			Rows.Add(FString::Printf(TEXT("profile\t%s"), *Name));
		}

		return true;
	}

	bool ExportCollision(const FString& Output)
	{
		TArray<FString> Rows;
		return CollectCollision(Rows) && PublishCatalog(Output, TEXT("rureal-collision\t1"), Rows);
	}
}

namespace
{
	void ExportCollisionSnapshotCommand()
	{
		RurealContentSnapshot::ExportCollision();
	}

	FAutoConsoleCommand ExportCollisionSnapshot(
		TEXT("rureal.ExportCollisionSnapshot"),
		TEXT("Exports configured collision channels and profile names to Intermediate/Rureal/Content/Collision.tsv."),
		FConsoleCommandDelegate::CreateStatic(&ExportCollisionSnapshotCommand));
}

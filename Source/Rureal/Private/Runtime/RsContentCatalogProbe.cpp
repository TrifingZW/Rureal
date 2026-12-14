#include "Runtime/RsContentCatalogProbe.h"

#include "CollisionQueryParams.h"
#include "CoreGlobals.h"
#include "Engine/CollisionProfile.h"
#include "GameplayTagContainer.h"
#include "GameplayTagsManager.h"
#include "HAL/FileManager.h"
#include "HAL/PlatformProperties.h"
#include "Misc/App.h"
#include "Misc/CommandLine.h"
#include "Misc/FileHelper.h"
#include "Misc/Guid.h"
#include "Misc/Parse.h"
#include "Misc/Paths.h"
#include "RsPaths.h"
#include "Rureal.h"

namespace Rureal::ContentCatalogProbe
{
	/** Stable fixture codes. Failure to publish a receipt is never success. */
	enum class EResult : uint8
	{
		Passed = 0,
		InvalidPlan = 40,
		GameplayTag = 41,
		Channel = 42,
		Profile = 43,
		Retired = 44,
	};

	static bool ReadRunId(FString& Id)
	{
		FGuid Run;
		return FParse::Value(FCommandLine::Get(), TEXT("RurealContentCatalogProbe="), Id)
			&& FGuid::ParseExact(Id, EGuidFormats::Digits, Run) && Run.IsValid()
			&& Id.Equals(Run.ToString(EGuidFormats::Digits).ToLower(), ESearchCase::CaseSensitive);
	}

	/** 读取完整计划；命令行给计划加引号时容忍一层引号。 */
	static bool ReadPlan(FString& Plan)
	{
		if (!FParse::Value(FCommandLine::Get(), TEXT("RurealCatalogPlan="), Plan, /*bShouldStopOnSeparator=*/false))
		{
			return false;
		}
		Plan.TrimStartAndEndInline();
		if (Plan.Len() >= 2 && Plan[0] == TEXT('"') && Plan[Plan.Len() - 1] == TEXT('"'))
		{
			Plan = Plan.Mid(1, Plan.Len() - 2);
		}
		return !Plan.IsEmpty();
	}

	/** Accept only the canonical decimal indices emitted by the Rust consumer. */
	static bool ReadIndex(const FString& Text, int32& Out)
	{
		if (Text.IsEmpty() || Text.Len() > 2 || (Text.Len() == 2 && Text[0] == TEXT('0')))
		{
			return false;
		}
		Out = 0;
		for (TCHAR Digit : Text)
		{
			if (Digit < TEXT('0') || Digit > TEXT('9'))
			{
				return false;
			}
			Out = Out * 10 + (Digit - TEXT('0'));
		}
		return Out < 64;
	}

	/** Resolve a channel name through the exported index-to-name table; the reverse lookup is not exported. */
	static int32 FindChannelSlot(const UCollisionProfile& Settings, FName Name)
	{
		for (int32 Slot = 0; Slot < ECC_MAX; ++Slot)
		{
			if (Settings.ReturnChannelNameFromContainerIndex(Slot) == Name)
			{
				return Slot;
			}
		}
		return INDEX_NONE;
	}

	/** Confirm name, channel slot and the *kind-specific* query slot in both directions. */
	static bool MatchesChannel(const UCollisionProfile& Settings, FName Name, int32 Slot, int32 Query, bool bTrace)
	{
		const ECollisionChannel Channel = static_cast<ECollisionChannel>(Slot);
		const EObjectTypeQuery Object = Settings.ConvertToObjectType(Channel);
		const ETraceTypeQuery Trace = Settings.ConvertToTraceType(Channel);
		const bool bExactMapping = bTrace
			? Object == ObjectTypeQuery_MAX && Trace != TraceTypeQuery_MAX && static_cast<int32>(Trace) == Query
			: Trace == TraceTypeQuery_MAX && Object != ObjectTypeQuery_MAX && static_cast<int32>(Object) == Query;
		return bExactMapping && Settings.ReturnChannelNameFromContainerIndex(Slot) == Name
			&& FindChannelSlot(Settings, Name) == Slot
			&& Settings.ConvertToCollisionChannel(bTrace, Query) == Channel;
	}

	static bool ResolvesChannel(const UCollisionProfile& Settings, FName Name)
	{
		const int32 Slot = FindChannelSlot(Settings, Name);
		return Slot >= 0 && Slot < ECC_MAX;
	}

	/**
	 * 计划中的名称和索引直接用于查询运行时注册表。完整计划是否属于固定夹具，由
	 * 脚本从真实行独立构造并逐项比对；这里把替换后的名称当作未注册处理，分别
	 * 返回 Tag、通道或 Profile 失败码，而不是计划格式错误。
	 */
	static EResult CheckRow(const UCollisionProfile& Settings, const FString& Row, bool bLive)
	{
		TArray<FString> Fields;
		Row.ParseIntoArray(Fields, TEXT(":"), false);
		int32 ObjectSlot = INDEX_NONE, ObjectQuery = INDEX_NONE;
		int32 TraceSlot = INDEX_NONE, TraceQuery = INDEX_NONE;
		if (Fields.Num() != 9 || !Fields[0].Equals(bLive ? TEXT("live") : TEXT("retired"), ESearchCase::CaseSensitive)
			|| Fields[1].IsEmpty() || Fields[2].IsEmpty() || Fields[5].IsEmpty() || Fields[8].IsEmpty()
			|| !ReadIndex(Fields[3], ObjectSlot) || !ReadIndex(Fields[4], ObjectQuery)
			|| !ReadIndex(Fields[6], TraceSlot) || !ReadIndex(Fields[7], TraceQuery)
			|| ObjectSlot >= ECC_MAX || TraceSlot >= ECC_MAX || ObjectSlot == TraceSlot)
		{
			return EResult::InvalidPlan;
		}

		const FName TagName(*Fields[1]);
		const FName ObjectName(*Fields[2]);
		const FName TraceName(*Fields[5]);
		const FName ProfileName(*Fields[8]);
		UGameplayTagsManager& Tags = UGameplayTagsManager::Get();
		const FGameplayTag Tag = Tags.RequestGameplayTag(TagName, /*ErrorIfNotFound=*/false);
		ECollisionChannel ProfileObject = ECC_MAX;
		FCollisionResponseParams Responses;
		const bool bProfileFound = Settings.GetChannelAndResponseParams(ProfileName, ProfileObject, Responses);
		if (!bLive)
		{
			// Renames intentionally reuse both slots. A miss is required by old *name*, not index.
			return Tag.IsValid() || ResolvesChannel(Settings, ObjectName) || ResolvesChannel(Settings, TraceName) || bProfileFound
				? EResult::Retired : EResult::Passed;
		}
		const FGameplayTag Parent = Tags.RequestGameplayTag(FName(TEXT("Rureal.Catalog")), false);
		if (!Tag.IsValid() || Tag.GetTagName() != TagName || !Parent.IsValid() || !Tag.MatchesTag(Parent))
		{
			return EResult::GameplayTag;
		}
		if (!MatchesChannel(Settings, ObjectName, ObjectSlot, ObjectQuery, false)
			|| !MatchesChannel(Settings, TraceName, TraceSlot, TraceQuery, true))
		{
			return EResult::Channel;
		}
		// A profile with the right name but the wrong object type or custom response is stale too.
		if (!bProfileFound || static_cast<int32>(ProfileObject) != ObjectSlot
			|| Responses.CollisionResponse.GetResponse(static_cast<ECollisionChannel>(TraceSlot)) != ECR_Overlap)
		{
			return EResult::Profile;
		}
		return EResult::Passed;
	}

	static EResult CheckPlan(const FString& Plan, int32& RowIndex)
	{
		if (Plan.IsEmpty() || Plan.Len() > 1024)
		{
			return EResult::InvalidPlan;
		}
		TArray<FString> Rows;
		Plan.ParseIntoArray(Rows, TEXT("+"), false);
		if (Rows.IsEmpty())
		{
			return EResult::InvalidPlan;
		}
		const bool bBaseline = Rows[0].Equals(TEXT("baseline"), ESearchCase::CaseSensitive);
		const bool bAdd = Rows[0].Equals(TEXT("add"), ESearchCase::CaseSensitive);
		const bool bRename = Rows[0].Equals(TEXT("rename"), ESearchCase::CaseSensitive);
		const bool bDelete = Rows[0].Equals(TEXT("delete"), ESearchCase::CaseSensitive);
		if (!(bBaseline || bAdd || bRename || bDelete) || Rows.Num() != (bBaseline ? 3 : bAdd ? 4 : 5))
		{
			return EResult::InvalidPlan;
		}
		const UCollisionProfile* Settings = UCollisionProfile::Get();
		if (!Settings)
		{
			return EResult::Channel;
		}
		// 固定行序：Keep、Old、Added（add 阶段才有）、New（rename/delete 阶段才有）。
		// 名称由计划提供，退役判断只依赖行位置与状态。
		for (RowIndex = 1; RowIndex < Rows.Num(); ++RowIndex)
		{
			const bool bRetiredOld = RowIndex == 2 && (bRename || bDelete);
			const bool bRetiredNew = RowIndex == 4 && bDelete;
			const bool bLive = !bRetiredOld && !bRetiredNew;
			const EResult Result = CheckRow(*Settings, Rows[RowIndex], bLive);
			if (Result != EResult::Passed)
			{
				return Result;
			}
		}
		return EResult::Passed;
	}

	/** Publish exactly once under ProjectSavedDir, never under a caller-supplied filename. */
	static bool WriteReceipt(const FString& RunId, const FString& Text)
	{
		IFileManager& Files = IFileManager::Get();
		const FString Root = FPaths::Combine(FPaths::ProjectSavedDir(), TEXT("Rureal/ContentCatalogProbe"));
		const FString Output = FPaths::Combine(Root, RunId + TEXT(".txt"));
		if (Files.FileExists(*Output) || (!Files.DirectoryExists(*Root) && !Files.MakeDirectory(*Root, true)))
		{
			return false;
		}
		const FString Temp = Output + TEXT(".") + FGuid::NewGuid().ToString(EGuidFormats::Digits) + TEXT(".tmp");
		if (FFileHelper::SaveStringToFile(Text, *Temp, FFileHelper::EEncodingOptions::ForceUTF8WithoutBOM)
			&& Files.Move(*Output, *Temp, /*Replace=*/false))
		{
			return true;
		}
		Files.Delete(*Temp, false, true);
		return false;
	}
}

bool URsContentCatalogProbe::ShouldCreateSubsystem(UObject* Outer) const
{
	FString RunId;
	return Super::ShouldCreateSubsystem(Outer) && FPlatformProperties::RequiresCookedData()
		&& FApp::GetBuildTargetType() == EBuildTargetType::Game && !IsRunningCommandlet()
		&& Rureal::ContentCatalogProbe::ReadRunId(RunId);
}

void URsContentCatalogProbe::Initialize(FSubsystemCollectionBase& Collection)
{
	Super::Initialize(Collection);
	using namespace Rureal::ContentCatalogProbe;
	FString RunId, Plan;
	if (!ReadRunId(RunId))
	{
		return;
	}
	// 缺少或无法解析计划时保留空串，由 CheckPlan 统一返回 InvalidPlan（40）。
	if (!ReadPlan(Plan))
	{
		Plan.Reset();
	}
	int32 RowIndex = 0;
	const ::Rureal::ContentCatalogProbe::EResult Result = CheckPlan(Plan, RowIndex);
	const FString Receipt = Result == ::Rureal::ContentCatalogProbe::EResult::Passed
		? FString::Printf(TEXT("PASS: catalog-v1 %s %s %s\n"), *RunId, *RsPaths::GetRuntimeConfigurationName(), *Plan)
		: FString::Printf(TEXT("FAIL: catalog-v1 %s %d row=%d\n"), *RunId, static_cast<int32>(Result), RowIndex);
	if (!WriteReceipt(RunId, Receipt))
	{
		UE_LOG(LogRureal, Error, TEXT("Could not publish a fresh catalog probe receipt for %s."), *RunId);
	}
}

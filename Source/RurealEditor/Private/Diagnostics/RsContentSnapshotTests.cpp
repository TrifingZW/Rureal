#include "RsContentSnapshot.h"

#include "Containers/Set.h"
#include "Engine/AssetManager.h"
#include "HAL/FileManager.h"
#include "HAL/IConsoleManager.h"
#include "Misc/AutomationTest.h"
#include "Misc/CommandLine.h"
#include "Misc/CString.h"
#include "Misc/DateTime.h"
#include "Misc/FileHelper.h"
#include "Misc/Guid.h"
#include "Misc/Parse.h"
#include "Misc/Paths.h"
#include "Misc/ScopeExit.h"

#if WITH_DEV_AUTOMATION_TESTS

namespace
{
	/** Reads the published snapshot without treating a stale output as evidence of success. */
	bool ReadExportedSnapshot(FAutomationTestBase& Test, bool bExported, const TCHAR* FileName, FString& Text)
	{
		if (!Test.TestTrue(TEXT("snapshot exports"), bExported))
		{
			return false;
		}
		const FString Path = RurealContentSnapshot::GetSnapshotPath(FileName);
		return Test.TestTrue(TEXT("published snapshot is readable"), FFileHelper::LoadFileToString(Text, *Path));
	}

	/** Compare bytes and a sentinel mtime; equal filesystem ticks alone do not prove a no-op. */
	bool CheckCatalogExport(FAutomationTestBase& Test, const FString& Path,
		bool (*Export)(const FString&), const TCHAR* ExpectedConflict = nullptr)
	{
		IFileManager& Files = IFileManager::Get();
		if (!ExpectedConflict && !Test.TestTrue(TEXT("first catalog export succeeds"), Export(Path)))
		{
			return false;
		}
		TArray<uint8> Before, After;
		const FDateTime Earlier(2000, 1, 1);
		if (!Test.TestTrue(TEXT("previous catalog exists"), FFileHelper::LoadFileToArray(Before, *Path) && !Before.IsEmpty()))
		{
			return false;
		}
		Files.SetTimeStamp(*Path, Earlier);
		if (!Test.TestEqual(TEXT("catalog timestamp was set"), Files.GetTimeStamp(*Path), Earlier))
		{
			return false;
		}
		if (ExpectedConflict)
		{
			Test.AddExpectedError(FString(TEXT("Catalog conflict at Rust constant ")) + ExpectedConflict,
				EAutomationExpectedErrorFlags::Contains, 1);
		}
		return Test.TestEqual(TEXT("catalog publication result"), Export(Path), ExpectedConflict == nullptr)
			&& Test.TestTrue(TEXT("catalog bytes unchanged"), FFileHelper::LoadFileToArray(After, *Path) && After == Before)
			&& Test.TestEqual(TEXT("catalog not rewritten"), Files.GetTimeStamp(*Path), Earlier);
	}

	/** Negative controls use the same live collectors, never the normal publication paths. */
	bool CheckCatalogConflict(FAutomationTestBase& Test, const FString& Root, const FString& Conflict)
	{
		using namespace RurealContentSnapshot;
		const bool bTag = Conflict == TEXT("tag");
		const bool bChannel = Conflict == TEXT("channel");
		if (!Test.TestTrue(TEXT("known catalog conflict"), bTag || bChannel || Conflict == TEXT("profile")))
		{
			return false;
		}
		const TCHAR* Symbol = bTag ? TEXT("TAG_RUREAL_CATALOG_CLASH_ID")
			: bChannel ? TEXT("CHANNEL_RUREALCATALOGCLASH_ID") : TEXT("PROFILE_RUREALCATALOGCLASH_ID");
		const TCHAR* File = bTag ? TEXT("GameplayTags.tsv") : TEXT("Collision.tsv");
		if (!CheckCatalogExport(Test, FPaths::Combine(Root, File), bTag ? ExportGameplayTags : ExportCollision, Symbol))
		{
			return false;
		}
		// The CLI must also reject the real, unfiltered inputs. These are diagnostics, not a successful capture.
		const FString Rejected = FPaths::Combine(Root, TEXT("Rejected"));
		TArray<FString> Tags, Collision;
		return CollectGameplayTags(Tags) && CollectCollision(Collision)
			&& Publish(FPaths::Combine(Rejected, TEXT("GameplayTags.tsv")), TEXT("rureal-gameplay-tags\t1"), Tags)
			&& Publish(FPaths::Combine(Rejected, TEXT("Collision.tsv")), TEXT("rureal-collision\t1"), Collision);
	}

	bool ValidCatalogName(const FString& Name)
	{
		if (Name.IsEmpty() || Name.TrimStartAndEnd() != Name
			|| Name.Equals(TEXT("None"), ESearchCase::IgnoreCase))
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

IMPLEMENT_SIMPLE_AUTOMATION_TEST(
	FRsContentSnapshotPublishTest,
	"Rureal.ContentSnapshotPublish",
	EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

bool FRsContentSnapshotPublishTest::RunTest(const FString& Parameters)
{
	(void)Parameters;
	IFileManager& Files = IFileManager::Get();
	const FString Name = FString(TEXT("PublishTest-")) + FGuid::NewGuid().ToString(EGuidFormats::Digits);
	const FString Directory = RurealContentSnapshot::GetSnapshotPath(*Name);
	ON_SCOPE_EXIT { Files.DeleteDirectory(*Directory, false, true); };

	const FString Output = FPaths::Combine(Directory, TEXT("Snapshot.tsv"));
	const TCHAR* Header = TEXT("rureal-test\t1");
	TArray<FString> Rows{TEXT("tag\tKeep"), TEXT("tag\tOld")};
	if (!TestTrue(TEXT("first publish creates a snapshot"), RurealContentSnapshot::Publish(Output, Header, Rows)))
	{
		return false;
	}

	const FDateTime Earlier(2000, 1, 1);
	Files.SetTimeStamp(*Output, Earlier);
	TestEqual(TEXT("fixture timestamp was set"), Files.GetTimeStamp(*Output), Earlier);
	Rows.Swap(0, 1);
	TestTrue(TEXT("reordered rows publish successfully"), RurealContentSnapshot::Publish(Output, Header, Rows));
	TestEqual(TEXT("equivalent snapshot is not rewritten"), Files.GetTimeStamp(*Output), Earlier);

	Rows = {TEXT("tag\tNew"), TEXT("tag\tKeep")};
	TestTrue(TEXT("changed rows replace snapshot"), RurealContentSnapshot::Publish(Output, Header, Rows));
	FString Text;
	TestTrue(TEXT("replacement is readable"), FFileHelper::LoadFileToString(Text, *Output));
	TestEqual(TEXT("replacement removes stale rows"), Text, FString(TEXT("rureal-test\t1\ntag\tKeep\ntag\tNew\n")));

	// Production name conflicts must also fail closed without requiring a modified test project.
	const FString LastGood = Text;
	Files.SetTimeStamp(*Output, Earlier);
	const auto RejectCatalog = [&](const TCHAR* Schema, const TCHAR* Constant, TArray<FString> Conflicting)
	{
		AddExpectedError(FString(TEXT("Catalog conflict at Rust constant ")) + Constant, EAutomationExpectedErrorFlags::Contains, 1);
		TestFalse(TEXT("Rust symbol collision blocks publication"), RurealContentSnapshot::PublishCatalog(Output, Schema, Conflicting));
		TestTrue(TEXT("last good catalog remains readable"), FFileHelper::LoadFileToString(Text, *Output));
		TestEqual(TEXT("last good catalog remains intact"), Text, LastGood);
		TestEqual(TEXT("conflict did not touch catalog"), Files.GetTimeStamp(*Output), Earlier);
	};
	RejectCatalog(TEXT("rureal-gameplay-tags\t1"), TEXT("TAG_A_B"), {TEXT("tag\tA.B"), TEXT("tag\tA_B")});
	RejectCatalog(TEXT("rureal-collision\t1"), TEXT("CHANNEL_A_B"),
		{TEXT("channel\tA-B\t1\tobject\t0"), TEXT("channel\tA_B\t2\ttrace\t0")});
	RejectCatalog(TEXT("rureal-collision\t1"), TEXT("PROFILE_A_B"), {TEXT("profile\tA-B"), TEXT("profile\tA_B")});

	// The publication gate also rejects malformed or noncanonical rows. None of these
	// must touch the last good snapshot, even though no Rust constant collides.
	AddExpectedError(TEXT("Invalid catalog row"), EAutomationExpectedErrorFlags::Contains, 11);
	const auto RejectInvalid = [&](const TCHAR* Schema, TArray<FString> Invalid)
	{
		TestFalse(TEXT("malformed catalog row blocks publication"),
			RurealContentSnapshot::PublishCatalog(Output, Schema, Invalid));
	};
	RejectInvalid(TEXT("rureal-gameplay-tags\t1"), {TEXT("tag")});
	RejectInvalid(TEXT("rureal-gameplay-tags\t1"), {TEXT("tag\t")});
	RejectInvalid(TEXT("rureal-gameplay-tags\t1"), {TEXT("tag\tKeep\textra")});
	RejectInvalid(TEXT("rureal-gameplay-tags\t1"), {TEXT("tag\t.Leading")});
	RejectInvalid(TEXT("rureal-collision\t1"), {TEXT("channel\tA\t01\tobject\t0")});
	RejectInvalid(TEXT("rureal-collision\t1"), {TEXT("channel\tA\t64\tobject\t0")});
	RejectInvalid(TEXT("rureal-collision\t1"), {TEXT("channel\tA\t1\tsweep\t0")});
	RejectInvalid(TEXT("rureal-collision\t1"),
		{TEXT("channel\tA\t1\tobject\t0"), TEXT("channel\tB\t1\ttrace\t0")});
	RejectInvalid(TEXT("rureal-collision\t1"),
		{TEXT("channel\tA\t1\tobject\t0"), TEXT("channel\tB\t2\tobject\t0")});
	RejectInvalid(TEXT("rureal-collision\t1"), {TEXT("profile")});
	RejectInvalid(TEXT("rureal-collision\t1"), {TEXT("profile\t")});
	TestTrue(TEXT("last good catalog remains readable after rejected rows"), FFileHelper::LoadFileToString(Text, *Output));
	TestEqual(TEXT("malformed rows did not replace the catalog"), Text, LastGood);
	TestEqual(TEXT("malformed rows did not touch the catalog"), Files.GetTimeStamp(*Output), Earlier);

	AddExpectedError(TEXT("Could not create content snapshot directory"), EAutomationExpectedErrorFlags::Contains, 1);
	const FString BlockedChild = FPaths::Combine(Output, TEXT("Child"), TEXT("Snapshot.tsv"));
	TestFalse(TEXT("a file blocks parent creation"), RurealContentSnapshot::Publish(BlockedChild, Header, Rows));

	const FString BlockedOutput = FPaths::Combine(Directory, TEXT("Directory.tsv"));
	if (!TestTrue(TEXT("replacement blocker exists"), Files.MakeDirectory(*BlockedOutput, true)))
	{
		return false;
	}
	AddExpectedError(TEXT("Could not replace content snapshot"), EAutomationExpectedErrorFlags::Contains, 1);
	TestFalse(TEXT("directory cannot be replaced with snapshot"), RurealContentSnapshot::Publish(BlockedOutput, Header, Rows));
	TestTrue(TEXT("blocked destination remains intact"), Files.DirectoryExists(*BlockedOutput));
	TArray<FString> TemporaryFiles;
	Files.FindFiles(TemporaryFiles, *(BlockedOutput + TEXT(".*.tmp")), true, false);
	TestEqual(TEXT("failed replacement removes its temp file"), TemporaryFiles.Num(), 0);
	return true;
}

IMPLEMENT_SIMPLE_AUTOMATION_TEST(
	FRsCollisionSnapshotTest,
	"Rureal.ContentSnapshotCollision",
	EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

bool FRsCollisionSnapshotTest::RunTest(const FString& Parameters)
{
	(void)Parameters;
	FString Text;
	if (ReadExportedSnapshot(*this, RurealContentSnapshot::ExportCollision(), TEXT("Collision.tsv"), Text))
	{
		TestTrue(TEXT("collision snapshot has the expected header"),
			Text.StartsWith(TEXT("rureal-collision\t1\n")));
		TestTrue(TEXT("collision snapshot contains channels"), Text.Contains(TEXT("channel\t")));
		TestTrue(TEXT("collision snapshot contains profiles"), Text.Contains(TEXT("profile\t")));
	}
	return true;
}

IMPLEMENT_SIMPLE_AUTOMATION_TEST(
	FRsGameplayTagSnapshotTest,
	"Rureal.ContentSnapshotGameplayTags",
	EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

bool FRsGameplayTagSnapshotTest::RunTest(const FString& Parameters)
{
	(void)Parameters;
	FString Text;
	if (ReadExportedSnapshot(*this, RurealContentSnapshot::ExportGameplayTags(), TEXT("GameplayTags.tsv"), Text))
	{
		TestTrue(TEXT("gameplay tag snapshot has the expected header"),
			Text.StartsWith(TEXT("rureal-gameplay-tags\t1\n")));
	}
	return true;
}

IMPLEMENT_SIMPLE_AUTOMATION_TEST(
	FRsStringTableSnapshotTest,
	"Rureal.ContentSnapshotStringTables",
	EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

bool FRsStringTableSnapshotTest::RunTest(const FString& Parameters)
{
	(void)Parameters;
	FString Text;
	if (ReadExportedSnapshot(*this, RurealContentSnapshot::ExportStringTables(), TEXT("StringTables.tsv"), Text))
	{
		TestTrue(TEXT("string table snapshot has the expected header"),
			Text.StartsWith(TEXT("rureal-string-tables\t1\n")));
	}
	return true;
}

IMPLEMENT_SIMPLE_AUTOMATION_TEST(
	FRsPrimaryAssetSnapshotTest,
	"Rureal.ContentSnapshotPrimaryAssets",
	EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

bool FRsPrimaryAssetSnapshotTest::RunTest(const FString& Parameters)
{
	(void)Parameters;
	FString Text;
	if (ReadExportedSnapshot(*this, RurealContentSnapshot::ExportPrimaryAssets(), TEXT("PrimaryAssets.tsv"), Text))
	{
		TestTrue(TEXT("primary asset snapshot has the expected header"),
			Text.StartsWith(TEXT("rureal-primary-assets\t1\n")));
	}
	return true;
}

IMPLEMENT_SIMPLE_AUTOMATION_TEST(
	FRsContentSnapshotCatalogExportTest,
	"Rureal.ContentSnapshotCatalogExport",
	EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

bool FRsContentSnapshotCatalogExportTest::RunTest(const FString& Parameters)
{
	(void)Parameters;
	using namespace RurealContentSnapshot;
	FString Capture, Conflict;
	const bool bCapture = FParse::Value(FCommandLine::Get(), TEXT("RurealCatalogCapture="), Capture);
	const bool bConflict = FParse::Value(FCommandLine::Get(), TEXT("RurealCatalogConflict="), Conflict);
	FGuid Run = FGuid::NewGuid();
	if ((bCapture && (!FGuid::ParseExact(Capture, EGuidFormats::Digits, Run) || !Run.IsValid()))
		|| (bConflict && !bCapture))
	{
		AddError(TEXT("A catalog fixture requires a fresh, nonzero 32-hex-digit capture ID."));
		return false;
	}
	const FString Root = GetSnapshotPath(*FPaths::Combine(TEXT("Catalog"), Run.ToString(EGuidFormats::Digits).ToLower()));
	IFileManager& Files = IFileManager::Get();
	if (bConflict)
	{
		// The runner seeds this private directory with the last successful pair.
		return TestFalse(TEXT("new conflict capture"), Files.DirectoryExists(*FPaths::Combine(Root, TEXT("Rejected"))))
			&& CheckCatalogConflict(*this, Root, Conflict);
	}
	if (!TestFalse(TEXT("fresh catalog directory"), Files.DirectoryExists(*Root)))
	{
		return false;
	}
	ON_SCOPE_EXIT { if (!bCapture) { Files.DeleteDirectory(*Root, false, true); } };
	const FString TagPath = FPaths::Combine(Root, TEXT("GameplayTags.tsv"));
	if (!CheckCatalogExport(*this, TagPath, ExportGameplayTags))
	{
		return false;
	}

	FString TagText;
	if (!TestTrue(TEXT("gameplay tag snapshot is readable"), FFileHelper::LoadFileToString(TagText, *TagPath)))
	{
		return false;
	}
	TArray<FString> TagRows;
	TagText.ParseIntoArrayLines(TagRows);
	if (!TestTrue(TEXT("gameplay tag snapshot has the expected header"),
		TagRows.Num() > 0 && TagRows[0].Equals(TEXT("rureal-gameplay-tags\t1"), ESearchCase::CaseSensitive)))
	{
		return false;
	}
	TSet<FString> TagNames;

	for (int32 Index = 1; Index < TagRows.Num(); ++Index)
	{
		const FString& Row = TagRows[Index];
		if (!TestTrue(FString::Printf(TEXT("gameplay tag record %d"), Index), Row.StartsWith(TEXT("tag\t"), ESearchCase::CaseSensitive)))
		{
			return false;
		}
		const FString Name = Row.Mid(4);
		const bool bValidName = !Name.IsEmpty() && Name.TrimStartAndEnd() == Name
			&& !Name.StartsWith(TEXT(".")) && !Name.EndsWith(TEXT(".")) && !Name.Contains(TEXT(".."))
			&& !Name.Equals(TEXT("None"), ESearchCase::IgnoreCase);
		if (!TestTrue(FString::Printf(TEXT("gameplay tag name %d"), Index), bValidName))
		{
			return false;
		}
		if (!TestFalse(FString::Printf(TEXT("unique gameplay tag name %d"), Index), TagNames.Contains(Name)))
		{
			return false;
		}
		TagNames.Add(Name);

	}
	TestTrue(TEXT("gameplay tag snapshot contains tags"), TagNames.Num() > 0);

	const FString CollisionPath = FPaths::Combine(Root, TEXT("Collision.tsv"));
	if (!CheckCatalogExport(*this, CollisionPath, ExportCollision))
	{
		return false;
	}

	FString CollisionText;
	if (!TestTrue(TEXT("collision snapshot is readable"), FFileHelper::LoadFileToString(CollisionText, *CollisionPath)))
	{
		return false;
	}
	TArray<FString> CollisionRows;
	CollisionText.ParseIntoArrayLines(CollisionRows);
	if (!TestTrue(TEXT("collision snapshot has the expected header"),
		CollisionRows.Num() > 0 && CollisionRows[0].Equals(TEXT("rureal-collision\t1"), ESearchCase::CaseSensitive)))
	{
		return false;
	}
	TSet<FString> ChannelNames;
	TSet<FString> ProfileNames;

	TSet<int32> ChannelSlots;
	TSet<uint64> QuerySlots;
	for (int32 Index = 1; Index < CollisionRows.Num(); ++Index)
	{
		const FString& Row = CollisionRows[Index];
		TArray<FString> Fields;
		Row.ParseIntoArray(Fields, TEXT("\t"), false);
		if (!TestTrue(FString::Printf(TEXT("collision record %d"), Index), Fields.Num() > 0))
		{
			return false;
		}
		if (Fields[0] == TEXT("channel"))
		{
			if (!TestTrue(FString::Printf(TEXT("channel field count %d"), Index), Fields.Num() == 5)
				|| !TestTrue(FString::Printf(TEXT("channel name %d"), Index), ValidCatalogName(Fields[1])))
			{
				return false;
			}
			if (!TestTrue(TEXT("bounded decimal channel and query slots"),
				Fields[2].Len() <= 2 && Fields[4].Len() <= 2 && Fields[2].IsNumeric() && Fields[4].IsNumeric()))
			{
				return false;
			}
			const int32 ChannelSlot = FCString::Atoi(*Fields[2]);
			const int32 QuerySlot = FCString::Atoi(*Fields[4]);
			if (!TestTrue(TEXT("canonical decimal slot spelling"),
				Fields[2] == FString::FromInt(ChannelSlot) && Fields[4] == FString::FromInt(QuerySlot)))
			{
				return false;
			}
			const bool bObject = Fields[3] == TEXT("object");
			const bool bTrace = Fields[3] == TEXT("trace");
			if (!TestTrue(FString::Printf(TEXT("channel slot range %d"), Index), ChannelSlot >= 0 && ChannelSlot < 64)
				|| !TestTrue(FString::Printf(TEXT("query slot range %d"), Index), QuerySlot >= 0 && QuerySlot < 64)
				|| !TestTrue(FString::Printf(TEXT("query kind %d"), Index), bObject != bTrace))
			{
				return false;
			}
			if (!TestFalse(FString::Printf(TEXT("unique channel slot %d"), Index), ChannelSlots.Contains(ChannelSlot)))
			{
				return false;
			}
			ChannelSlots.Add(ChannelSlot);
			const uint64 QueryKey = (static_cast<uint64>(bTrace ? 1 : 0) << 32) | static_cast<uint64>(QuerySlot);
			if (!TestFalse(FString::Printf(TEXT("unique query slot %d"), Index), QuerySlots.Contains(QueryKey)))
			{
				return false;
			}
			QuerySlots.Add(QueryKey);
			if (!TestFalse(FString::Printf(TEXT("unique channel name %d"), Index), ChannelNames.Contains(Fields[1])))
			{
				return false;
			}
			ChannelNames.Add(Fields[1]);
		}
		else if (Fields[0] == TEXT("profile"))
		{
			if (!TestTrue(FString::Printf(TEXT("profile field count %d"), Index), Fields.Num() == 2)
				|| !TestTrue(FString::Printf(TEXT("profile name %d"), Index), ValidCatalogName(Fields[1])))
			{
				return false;
			}
			if (!TestFalse(FString::Printf(TEXT("unique profile name %d"), Index), ProfileNames.Contains(Fields[1])))
			{
				return false;
			}
			ProfileNames.Add(Fields[1]);
		}
		else
		{
			TestTrue(FString::Printf(TEXT("known collision record %d"), Index), false);
			return false;
		}
	}
	TestTrue(TEXT("collision snapshot contains channels"), ChannelNames.Num() > 0);
	TestTrue(TEXT("collision snapshot contains profiles"), ProfileNames.Num() > 0);
	return true;
}

namespace
{
	constexpr const TCHAR* FixtureRoot = TEXT("/Game/RurealSnapshotFixture/");
	constexpr const TCHAR* Phases[] = {TEXT("baseline"), TEXT("rename"), TEXT("delete")};

	FString PhaseReceipt(int32 Phase)
	{
		return FString::Printf(TEXT("rureal-snapshot-acceptance\t1\nphase\t%s\n"), Phases[Phase]);
	}

	FString FixturePath(const TCHAR* Name)
	{
		return FString::Printf(TEXT("%s%s.%s"), FixtureRoot, Name, Name);
	}

	bool CheckFixture(bool bCondition, const TCHAR* Expectation, const FString& Detail)
	{
		if (!bCondition)
		{
			UE_LOG(LogRurealContentSnapshot, Error, TEXT("Snapshot fixture: expected %s (%s)."), Expectation, *Detail);
		}
		return bCondition;
	}

	bool CheckReceipt(const FString& Directory, int32 Phase)
	{
		const FString File = FPaths::Combine(Directory, TEXT("Passed.tsv"));
		FString Text;
		return CheckFixture(FFileHelper::LoadFileToString(Text, *File), TEXT("a readable phase receipt"), File)
			&& CheckFixture(Text.Equals(PhaseReceipt(Phase), ESearchCase::CaseSensitive),
				TEXT("a receipt for the expected phase"), File);
	}

	bool ReadFixtureRows(const FString& File, const TCHAR* Header, TArray<FString>& Rows)
	{
		FString Text;
		if (!CheckFixture(FFileHelper::LoadFileToString(Text, *File), TEXT("a readable snapshot"), File))
		{
			return false;
		}
		Text.ParseIntoArrayLines(Rows);
		return CheckFixture(!Rows.IsEmpty() && Rows[0].Equals(Header, ESearchCase::CaseSensitive), TEXT("a v1 snapshot header"), File);
	}

	bool CheckFixtureTable(const TArray<FString>& Rows, const TCHAR* Name, const TCHAR* Key, bool bPresent)
	{
		const FString Path = FixturePath(Name);
		const FString TableRow = FString(TEXT("table\t")) + Path;
		const FString KeyPrefix = FString(TEXT("key\t")) + Path + TEXT("\t");
		const FString KeyRow = KeyPrefix + Key;
		int32 TableCount = 0;
		int32 KeyCount = 0;
		bool bExpectedKeyFound = false;
		for (const FString& Row : Rows)
		{
			TableCount += Row.Equals(TableRow, ESearchCase::CaseSensitive);
			KeyCount += Row.StartsWith(KeyPrefix, ESearchCase::CaseSensitive);
			bExpectedKeyFound |= Row.Equals(KeyRow, ESearchCase::CaseSensitive);
		}
		return CheckFixture(bPresent ? TableCount == 1 && KeyCount == 1 && bExpectedKeyFound : TableCount == 0 && KeyCount == 0,
			bPresent ? TEXT("exactly one table row and its single fixture key") : TEXT("no table or key rows"), Path);
	}

	bool CheckFixtureMap(const TArray<FString>& Rows, const TCHAR* Name, FString* ExpectedId)
	{
		const FString Path = FixturePath(Name);
		const FString Suffix = TEXT("\t") + Path;
		int32 PathCount = 0;
		FString Id;
		for (const FString& Row : Rows)
		{
			if (Row.StartsWith(TEXT("asset\t"), ESearchCase::CaseSensitive) && Row.EndsWith(Suffix, ESearchCase::CaseSensitive))
			{
				++PathCount;
				constexpr TCHAR MapPrefix[] = TEXT("asset\tMap\t");
				if (Row.StartsWith(MapPrefix, ESearchCase::CaseSensitive))
				{
					Id = Row.Mid(UE_ARRAY_COUNT(MapPrefix) - 1, Row.Len() - (UE_ARRAY_COUNT(MapPrefix) - 1) - Suffix.Len());
				}
			}
		}
		if (ExpectedId)
		{
			*ExpectedId = MoveTemp(Id);
		}
		return CheckFixture(ExpectedId ? PathCount == 1 && !ExpectedId->IsEmpty() : PathCount == 0,
			ExpectedId ? TEXT("exactly one Map primary asset ID at the fixture path") : TEXT("no primary asset rows at the former or unused path"), Path);
	}

	bool ReadFixtureMapId(const FString& File, const TCHAR* Name, FString& OutId)
	{
		TArray<FString> Rows;
		return ReadFixtureRows(File, TEXT("rureal-primary-assets\t1"), Rows)
			&& CheckFixtureMap(Rows, Name, &OutId);
	}

	bool CheckRetiredMapId(const TArray<FString>& CurrentRows, const FString& PreviousFile, const TCHAR* PreviousName)
	{
		TArray<FString> PreviousRows;
		FString PreviousId;
		if (!ReadFixtureRows(PreviousFile, TEXT("rureal-primary-assets\t1"), PreviousRows)
			|| !CheckFixtureMap(PreviousRows, PreviousName, &PreviousId))
		{
			return false;
		}
		const FString Prefix = FString(TEXT("asset\tMap\t")) + PreviousId + TEXT("\t");
		return CheckFixture(!CurrentRows.ContainsByPredicate([&Prefix](const FString& Row)
		{
			return Row.StartsWith(Prefix, ESearchCase::CaseSensitive);
		}), TEXT("no row for the retired primary asset ID"), PreviousId);
	}

	bool CheckFixturePhase(const FString& Root, int32 Phase)
	{
		const FString Directory = FPaths::Combine(Root, Phases[Phase]);
		const FString StringFile = FPaths::Combine(Directory, TEXT("StringTables.tsv"));
		const FString PrimaryFile = FPaths::Combine(Directory, TEXT("PrimaryAssets.tsv"));
		TArray<FString> Strings;
		TArray<FString> Primary;
		if (!ReadFixtureRows(StringFile, TEXT("rureal-string-tables\t1"), Strings)
			|| !ReadFixtureRows(PrimaryFile, TEXT("rureal-primary-assets\t1"), Primary))
		{
			return false;
		}

		FString KeepId, OldId, NewId;
		bool bPassed = CheckFixtureTable(Strings, TEXT("KeepTable"), TEXT("KeepKey"), true);
		bPassed &= CheckFixtureTable(Strings, TEXT("OldTable"), TEXT("ChangeKey"), Phase == 0);
		bPassed &= CheckFixtureTable(Strings, TEXT("NewTable"), TEXT("ChangeKey"), Phase == 1);
		bPassed &= CheckFixture(Primary.FilterByPredicate([](const FString& Row)
		{
			return Row.Equals(TEXT("type\tMap"), ESearchCase::CaseSensitive);
		}).Num() == 1, TEXT("exactly one non-editor-only Map primary asset type"), PrimaryFile);
		bPassed &= CheckFixtureMap(Primary, TEXT("KeepMap"), &KeepId);
		bPassed &= CheckFixtureMap(Primary, TEXT("OldMap"), Phase == 0 ? &OldId : nullptr);
		bPassed &= CheckFixtureMap(Primary, TEXT("NewMap"), Phase == 1 ? &NewId : nullptr);
		const FString& ChangedId = Phase == 0 ? OldId : NewId;
		bPassed &= CheckFixture(ChangedId.IsEmpty() || !KeepId.Equals(ChangedId, ESearchCase::CaseSensitive),
			TEXT("a phase Map primary asset ID distinct from KeepMap"), PrimaryFile);
		if (Phase >= 1)
		{
			bPassed &= CheckRetiredMapId(Primary, FPaths::Combine(Root, Phases[0], TEXT("PrimaryAssets.tsv")), TEXT("OldMap"));
		}
		if (Phase == 2)
		{
			bPassed &= CheckRetiredMapId(Primary, FPaths::Combine(Root, Phases[1], TEXT("PrimaryAssets.tsv")), TEXT("NewMap"));
		}
		return bPassed;
	}

	void CaptureSnapshotFixture(const FString& Run, int32 Phase)
	{
		using namespace RurealContentSnapshot;
		const FString Root = GetSnapshotPath(*FPaths::Combine(TEXT("Acceptance"), Run));
		const FString Directory = FPaths::Combine(Root, Phases[Phase]);
		const FString Receipt = FPaths::Combine(Directory, TEXT("Passed.tsv"));
		IFileManager& Files = IFileManager::Get();
		if (!CheckFixture(!Files.FileExists(*Receipt), TEXT("a phase not already captured; use a fresh run ID to repeat a passed phase"), Directory))
		{
			return;
		}
		FString KeepId;
		for (int32 Index = 0; Index < Phase; ++Index)
		{
			const FString Previous = FPaths::Combine(Root, Phases[Index]);
			if (!CheckReceipt(Previous, Index))
			{
				return;
			}
			// Prior phases are immutable evidence; revalidate them before chaining a new capture.
			if (!CheckFixturePhase(Root, Index))
			{
				return;
			}
			FString PreviousKeepId;
			if (!ReadFixtureMapId(FPaths::Combine(Previous, TEXT("PrimaryAssets.tsv")), TEXT("KeepMap"), PreviousKeepId))
			{
				return;
			}
			if (Index == 0)
			{
				KeepId = MoveTemp(PreviousKeepId);
			}
			else if (!CheckFixture(PreviousKeepId.Equals(KeepId, ESearchCase::CaseSensitive),
				TEXT("the same KeepMap primary asset ID as earlier phases"), Previous))
			{
				return;
			}
		}

		// Use the production exporters without writing the project's normal snapshot files.
		const FString StringFile = FPaths::Combine(Directory, TEXT("StringTables.tsv"));
		const FString PrimaryFile = FPaths::Combine(Directory, TEXT("PrimaryAssets.tsv"));
		UE_LOG(LogRurealContentSnapshot, Display, TEXT("Capturing snapshot fixture evidence: %s"), *Directory);
		const bool bStringsExported = ExportStringTables(StringFile);
		const bool bPrimaryExported = ExportPrimaryAssets(PrimaryFile);
		if (!bStringsExported || !bPrimaryExported || !CheckFixturePhase(Root, Phase))
		{
			return;
		}
		if (Phase > 0)
		{
			FString CurrentKeepId;
			if (!ReadFixtureMapId(PrimaryFile, TEXT("KeepMap"), CurrentKeepId)
				|| !CheckFixture(CurrentKeepId.Equals(KeepId, ESearchCase::CaseSensitive),
					TEXT("the same KeepMap primary asset ID as earlier phases"), PrimaryFile))
			{
				return;
			}
		}

		TArray<FString> Result{FString(TEXT("phase\t")) + Phases[Phase]};
		if (Publish(Receipt, TEXT("rureal-snapshot-acceptance\t1"), Result))
		{
			UE_LOG(LogRurealContentSnapshot, Display, TEXT("Snapshot fixture passed: %s"), *Directory);
		}
	}

	void RequestSnapshotFixture(const TArray<FString>& Args)
	{
		FGuid Run;
		int32 Phase = INDEX_NONE;
		if (Args.Num() == 2 && FGuid::ParseExact(Args[0], EGuidFormats::Digits, Run) && Run.IsValid())
		{
			for (int32 Index = 0; Index < UE_ARRAY_COUNT(Phases); ++Index)
			{
				if (Args[1].Equals(Phases[Index], ESearchCase::CaseSensitive))
				{
					Phase = Index;
					break;
				}
			}
		}
		if (Phase == INDEX_NONE)
		{
			UE_LOG(LogRurealContentSnapshot, Error, TEXT("Usage: rureal.CaptureSnapshotFixture <nonzero 32-hex-digit run ID> <baseline|rename|delete>"));
			return;
		}
		if (!CheckFixture(UAssetManager::GetIfInitialized() != nullptr, TEXT("an initialized Asset Manager; retry after startup"), Args[1]))
		{
			return;
		}
		UAssetManager::CallOrRegister_OnCompletedInitialScan(FSimpleMulticastDelegate::FDelegate::CreateLambda(
			[RunId = Run.ToString(EGuidFormats::Digits), Phase]() { CaptureSnapshotFixture(RunId, Phase); }));
	}

	FAutoConsoleCommand CaptureSnapshotFixtureCommand(
		TEXT("rureal.CaptureSnapshotFixture"),
		TEXT("Captures saved fixture snapshots in Intermediate/Rureal/Content/Acceptance. Use a disposable project: ")
		TEXT("under /Game/RurealSnapshotFixture save KeepTable (KeepKey), OldTable (ChangeKey), KeepMap and OldMap. ")
		TEXT("Include the folder in a non-editor-only Map Asset Manager scan. Capture baseline, rename OldTable/OldMap to NewTable/NewMap, ")
		TEXT("capture rename, delete NewTable/NewMap, then capture delete. Save and restart after edits to refresh the registry and Asset Manager. ")
		TEXT("Usage: rureal.CaptureSnapshotFixture <nonzero 32-hex-digit run ID> <baseline|rename|delete>. Reuse the run ID across phases."),
		FConsoleCommandWithArgsDelegate::CreateStatic(&RequestSnapshotFixture));
}

IMPLEMENT_SIMPLE_AUTOMATION_TEST(
	FRsContentSnapshotFixtureTest,
	"Rureal.ContentSnapshotFixture",
	EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

bool FRsContentSnapshotFixtureTest::RunTest(const FString& Parameters)
{
	(void)Parameters;
	using namespace RurealContentSnapshot;
	const FString Name = FString(TEXT("FixtureTest-")) + FGuid::NewGuid().ToString(EGuidFormats::Digits);
	const FString Root = GetSnapshotPath(*Name);
	ON_SCOPE_EXIT { IFileManager::Get().DeleteDirectory(*Root, false, true); };

	// Exercise the capture checks without creating assets or changing Asset Manager settings.
	const auto PublishPhase = [this, &Root](int32 Phase, TArray<FString> Strings, TArray<FString> Primary)
	{
		Strings.Add(TEXT("table\t/Game/RurealSnapshotFixture/KeepTable.KeepTable"));
		Strings.Add(TEXT("key\t/Game/RurealSnapshotFixture/KeepTable.KeepTable\tKeepKey"));
		Primary.Add(TEXT("type\tMap"));
		Primary.Add(TEXT("asset\tMap\tKeepMap\t/Game/RurealSnapshotFixture/KeepMap.KeepMap"));
		const FString Directory = FPaths::Combine(Root, Phases[Phase]);
		return TestTrue(FString::Printf(TEXT("%s string table evidence publishes"), Phases[Phase]),
			Publish(FPaths::Combine(Directory, TEXT("StringTables.tsv")), TEXT("rureal-string-tables\t1"), Strings))
			&& TestTrue(FString::Printf(TEXT("%s primary asset evidence publishes"), Phases[Phase]),
				Publish(FPaths::Combine(Directory, TEXT("PrimaryAssets.tsv")), TEXT("rureal-primary-assets\t1"), Primary));
	};

	if (!PublishPhase(0, {
		TEXT("table\t/Game/RurealSnapshotFixture/OldTable.OldTable"),
		TEXT("key\t/Game/RurealSnapshotFixture/OldTable.OldTable\tChangeKey")
	}, {TEXT("asset\tMap\tOriginalId\t/Game/RurealSnapshotFixture/OldMap.OldMap")})
		|| !TestTrue(TEXT("baseline accepts the keep and original rows"), CheckFixturePhase(Root, 0)))
	{
		return false;
	}

	const TArray<FString> RenamedStrings{
		TEXT("table\t/Game/RurealSnapshotFixture/NewTable.NewTable"),
		TEXT("key\t/Game/RurealSnapshotFixture/NewTable.NewTable\tChangeKey")
	};
	const TArray<FString> RenamedPrimary{TEXT("asset\tMap\tRenamedId\t/Game/RurealSnapshotFixture/NewMap.NewMap")};
	if (!PublishPhase(1, RenamedStrings, RenamedPrimary)
		|| !TestTrue(TEXT("rename accepts the new rows after the original rows disappear"), CheckFixturePhase(Root, 1))
		|| !PublishPhase(2, {}, {})
		|| !TestTrue(TEXT("delete accepts the keep rows alone"), CheckFixturePhase(Root, 2)))
	{
		return false;
	}

	TArray<FString> StaleStrings = RenamedStrings;
	StaleStrings.Add(TEXT("key\t/Game/RurealSnapshotFixture/OldTable.OldTable\tChangeKey"));
	TArray<FString> StalePrimary = RenamedPrimary;
	StalePrimary.Add(TEXT("asset\tMap\tOriginalId\t/Game/Other/Redirected.Redirected"));
	if (!PublishPhase(1, MoveTemp(StaleStrings), MoveTemp(StalePrimary))
		|| !PublishPhase(2, {}, {TEXT("asset\tMap\tRenamedId\t/Game/Other/Redirected.Redirected")}))
	{
		return false;
	}

	// AddExpectedError uses regex matching even with Contains; match the literal log punctuation.
	AddExpectedError(TEXT("expected no table or key rows \\(/Game/RurealSnapshotFixture/OldTable\\.OldTable\\)"),
		EAutomationExpectedErrorFlags::Contains, 1);
	AddExpectedError(TEXT("expected no row for the retired primary asset ID \\(OriginalId\\)"), EAutomationExpectedErrorFlags::Contains, 1);
	AddExpectedError(TEXT("expected no row for the retired primary asset ID \\(RenamedId\\)"), EAutomationExpectedErrorFlags::Contains, 1);
	TestFalse(TEXT("rename rejects an orphaned old key and the original ID at another path"), CheckFixturePhase(Root, 1));
	TestFalse(TEXT("delete rejects the renamed ID even at another path"), CheckFixturePhase(Root, 2));

	// A re-export may add rows, but retained fixtures still require exactly one table/key and one Map ID.
	AddExpectedError(TEXT("expected exactly one table row and its single fixture key \\(/Game/RurealSnapshotFixture/KeepTable\\.KeepTable\\)"),
		EAutomationExpectedErrorFlags::Contains, 1);
	AddExpectedError(TEXT("expected exactly one Map primary asset ID at the fixture path \\(/Game/RurealSnapshotFixture/KeepMap\\.KeepMap\\)"),
		EAutomationExpectedErrorFlags::Contains, 1);
	TArray<FString> ExtraKey{TEXT("key\t/Game/RurealSnapshotFixture/KeepTable.KeepTable\tExtraKey")};
	TArray<FString> DuplicateMap{TEXT("asset\tMap\tDuplicateId\t/Game/RurealSnapshotFixture/KeepMap.KeepMap")};
	if (!PublishPhase(2, MoveTemp(ExtraKey), MoveTemp(DuplicateMap)))
	{
		return false;
	}
	TestFalse(TEXT("extra keys and duplicate Map IDs are rejected as conflicts"), CheckFixturePhase(Root, 2));
	return true;
}

#endif // WITH_DEV_AUTOMATION_TESTS

#include "HotReload/RsHotReload.h"

#include "HAL/FileManager.h"
#include "Misc/AutomationTest.h"
#include "Misc/FileHelper.h"
#include "Misc/Guid.h"
#include "Misc/Paths.h"
#include "Runtime/RsRuntimeHost.h"
#include "Rureal.h"

#if WITH_DEV_AUTOMATION_TESTS

namespace
{
	FString MakeTestRoot()
	{
		return FPaths::Combine(
			FPaths::ProjectSavedDir(),
			TEXT("RurealHotReloadTest"),
			FGuid::NewGuid().ToString(EGuidFormats::Digits));
	}

	bool WriteText(const FString& Path, const TCHAR* Text)
	{
		return FFileHelper::SaveStringToFile(FString(Text), *Path);
	}

	FString ReadText(const FString& Path)
	{
		FString Text;
		FFileHelper::LoadFileToString(Text, *Path);
		return Text;
	}

	FString GetHotReloadBackupDir()
	{
		return FPaths::Combine(FPaths::ProjectSavedDir(), TEXT("RurealHotReloadBackup"));
	}

	void CleanupRoot(const FString& Root)
	{
		IFileManager::Get().DeleteDirectory(*Root, true, true);
	}
}

IMPLEMENT_SIMPLE_AUTOMATION_TEST(
	FRsHotReloadFilesTest,
	"Rureal.Runtime.HotReloadFiles",
	EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

bool FRsHotReloadFilesTest::RunTest(const FString& Parameters)
{
	(void)Parameters;
	const FString Root = MakeTestRoot();
	const FString Runtime = FPaths::Combine(Root, TEXT("Runtime"));
	const FString Backup = FPaths::Combine(Root, TEXT("Backup"));
	IFileManager& Filesystem = IFileManager::Get();
	Filesystem.MakeDirectory(*Runtime, true);

	// Backup copies every file, including the load descriptor.
	TestTrue(TEXT("backup fixture a"), WriteText(FPaths::Combine(Runtime, TEXT("a.dll")), TEXT("a")));
	TestTrue(TEXT("backup fixture b"),
		WriteText(FPaths::Combine(Runtime, TEXT("b.RurealLoad.json")), TEXT("b")));
	TestTrue(TEXT("backup succeeds"), RurealHotReloadFiles::BackupRuntime(Runtime, Backup));
	TestTrue(TEXT("backup copied a.dll"),
		ReadText(FPaths::Combine(Backup, TEXT("a.dll"))) == TEXT("a"));
	TestTrue(TEXT("backup copied the manifest"),
		ReadText(FPaths::Combine(Backup, TEXT("b.RurealLoad.json"))) == TEXT("b"));

	// A file occupying the backup path makes preparation fail.
	Filesystem.DeleteDirectory(*Backup, true, true);
	TestTrue(TEXT("backup blocker"), WriteText(Backup, TEXT("block")));
	AddExpectedError(TEXT("Cannot prepare hot reload backup directory"),
		EAutomationExpectedErrorFlags::Contains, 1);
	TestFalse(TEXT("backup fails when the destination cannot be created"),
		RurealHotReloadFiles::BackupRuntime(Runtime, Backup));
	Filesystem.Delete(*Backup, false, true, true);

	// Restore overwrites backup files and removes files that are not in the backup.
	TestTrue(TEXT("restore fixture"),
		WriteText(FPaths::Combine(Backup, TEXT("a.dll")), TEXT("new")));
	TestTrue(TEXT("restore fixture manifest"),
		WriteText(FPaths::Combine(Backup, TEXT("b.RurealLoad.json")), TEXT("b")));
	TestTrue(TEXT("restore stale file"),
		WriteText(FPaths::Combine(Runtime, TEXT("a.dll")), TEXT("old")));
	TestTrue(TEXT("restore extra file"),
		WriteText(FPaths::Combine(Runtime, TEXT("extra.bin")), TEXT("extra")));
	TestTrue(TEXT("restore succeeds"), RurealHotReloadFiles::RestoreRuntime(Runtime, Backup));
	TestTrue(TEXT("restore overwrote a.dll"),
		ReadText(FPaths::Combine(Runtime, TEXT("a.dll"))) == TEXT("new"));
	TestTrue(TEXT("restore recreated the manifest"),
		ReadText(FPaths::Combine(Runtime, TEXT("b.RurealLoad.json"))) == TEXT("b"));
	TestFalse(TEXT("restore removed the extra file"),
		Filesystem.FileExists(*FPaths::Combine(Runtime, TEXT("extra.bin"))));

	// A directory where a restored file should be makes the copy fail.
	Filesystem.DeleteDirectory(*Runtime, true, true);
	Filesystem.MakeDirectory(*FPaths::Combine(Runtime, TEXT("blocked.dll")), true);
	TestTrue(TEXT("blocked fixture"),
		WriteText(FPaths::Combine(Runtime, TEXT("blocked.dll"), TEXT("keep")), TEXT("keep")));
	TestTrue(TEXT("restore blocked fixture"),
		WriteText(FPaths::Combine(Backup, TEXT("blocked.dll")), TEXT("payload")));
	AddExpectedError(TEXT("Hot reload restore failed"), EAutomationExpectedErrorFlags::Contains, 1);
	TestFalse(TEXT("restore fails when a destination cannot be written"),
		RurealHotReloadFiles::RestoreRuntime(Runtime, Backup));
	TestTrue(TEXT("failed restore retains the backup"),
		Filesystem.FileExists(*FPaths::Combine(Backup, TEXT("blocked.dll"))));

	CleanupRoot(Root);
	return true;
}

IMPLEMENT_SIMPLE_AUTOMATION_TEST(
	FRsHotReloadBackupRefusalTest,
	"Rureal.Runtime.HotReloadBackupRefusal",
	EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

bool FRsHotReloadBackupRefusalTest::RunTest(const FString& Parameters)
{
	(void)Parameters;
	const FString BackupDir = GetHotReloadBackupDir();
	IFileManager& Filesystem = IFileManager::Get();
	// Keep any existing backup out of the way for the duration of this test.
	const FString SavedBackup = BackupDir + TEXT(".saved");
	Filesystem.DeleteDirectory(*SavedBackup, true, true);
	bool bMovedExistingBackup = false;
	if (Filesystem.DirectoryExists(*BackupDir))
	{
		if (!Filesystem.Move(*SavedBackup, *BackupDir))
		{
			AddError(FString::Printf(TEXT("Cannot move the existing backup %s out of the way."), *BackupDir));
			return false;
		}
		bMovedExistingBackup = true;
	}
	ON_SCOPE_EXIT
	{
		Filesystem.Delete(*BackupDir, false, true, true);
		Filesystem.DeleteDirectory(*BackupDir, true, true);
		if (bMovedExistingBackup)
		{
			Filesystem.Move(*SavedBackup, *BackupDir);
		}
	};

	if (!TestTrue(TEXT("backup blocker"), WriteText(BackupDir, TEXT("block"))))
	{
		return false;
	}
	FRurealRuntimeHost& Host = FRurealModule::Get().GetRuntimeHost();
	const int32 ModulesBefore = Host.GetNumLoadedModules();

	AddExpectedError(TEXT("Cannot prepare hot reload backup directory"),
		EAutomationExpectedErrorFlags::Contains, 1);
	TestFalse(TEXT("hot reload is refused when the backup cannot be prepared"), RurealRunHotReload());
	TestEqual(TEXT("a refused backup keeps the modules loaded"),
		Host.GetNumLoadedModules(), ModulesBefore);
	return true;
}

#endif // WITH_DEV_AUTOMATION_TESTS

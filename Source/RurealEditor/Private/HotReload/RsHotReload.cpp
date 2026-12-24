#include "HotReload/RsHotReload.h"

#include "Rureal.h"
#include "Interop/RsGeneratedGlue.h"
#include "Navigation/RsSourceCodeNavigation.h"
#include "RsPaths.h"
#include "Runtime/RsRuntimeHost.h"
#include "RsToolchain.h"
#include "Types/RsClass.h"

#include "BlueprintActionDatabase.h"
#include "CoreGlobals.h"
#include "Editor.h"
#include "Engine/Blueprint.h"
#include "Framework/Notifications/NotificationManager.h"
#include "IPlacementModeModule.h"
#include "Modules/ModuleManager.h"
#include "HAL/FileManager.h"
#include "HAL/PlatformMisc.h"
#include "HAL/PlatformProcess.h"
#include "HAL/PlatformTime.h"
#include "Internationalization/Regex.h"
#include "Kismet2/KismetEditorUtilities.h"
#include "Logging/MessageLog.h"
#include "Misc/App.h"
#include "Misc/FileHelper.h"
#include "Misc/Paths.h"
#include "SClassViewer.h"
#include "SourceCodeNavigation.h"
#include "UObject/UObjectIterator.h"
#include "Widgets/Notifications/SNotificationList.h"

DEFINE_LOG_CATEGORY_STATIC(LogRurealHotReload, Log, All);

namespace
{
	bool IsPIEActive()
	{
		return GEditor != nullptr && (GEditor->PlayWorld != nullptr || GEditor->bIsSimulatingInEditor);
	}

	void NotifyHotReloadBlocked(const FString& Message)
	{
		FNotificationInfo Info(FText::FromString(Message));
		Info.ExpireDuration = 8.0f;
		FSlateNotificationManager::Get().AddNotification(Info);
	}

	constexpr int32 MaxLoggedCargoCharacters = 4000;

	bool RunCargoCommand(const FString& XTaskArguments, FString& OutMessage)
	{
		const FRsToolchainStatus& Toolchain = RsToolchain::Detect();
		if (!Toolchain.bCargoFound)
		{
			OutMessage = TEXT("cargo was not found; install the Rust toolchain or set it on PATH");
			return false;
		}

		const FString ProjectDir = FPaths::ConvertRelativePathToFull(FPaths::ProjectDir());
		const FString WorkingDir = RsPaths::GetPluginRustDir();
		if (ProjectDir.Contains(TEXT("\"")) || ProjectDir.Contains(TEXT("\n")) || ProjectDir.Contains(TEXT("\r"))
			|| XTaskArguments.Contains(TEXT("\n")) || XTaskArguments.Contains(TEXT("\r")))
		{
			OutMessage = TEXT("invalid project path or cargo arguments");
			return false;
		}
		int32 ReturnCode = 0;

#if PLATFORM_WINDOWS
		// 从 GUI 编辑器进程启动时管道句柄不可靠，
		// 因此改为将 cargo 输出写入临时日志。
		// ProjectSavedDir 在同盘工程下可能是相对引擎可执行目录的路径；
		// cmd.exe 的工作目录已切到插件 Rust 目录，必须传绝对日志路径。
		const FString CargoLogPath = FPaths::ConvertRelativePathToFull(
			FPaths::Combine(FPaths::ProjectSavedDir(), TEXT("Logs"), TEXT("RurealCargo.log")));
		IFileManager::Get().MakeDirectory(*FPaths::GetPath(CargoLogPath), true);
		const FString CommandLine = FString::Printf(
			TEXT("/c \"\"%s\" xtask %s --project \"%s\" > \"%s\" 2>&1\""),
			*Toolchain.CargoPath,
			*XTaskArguments,
			*ProjectDir,
			*CargoLogPath);

		FProcHandle Process = FPlatformProcess::CreateProc(
			TEXT("cmd.exe"), *CommandLine, false, true, true, nullptr, 0, *WorkingDir, nullptr, nullptr);
		if (!Process.IsValid())
		{
			OutMessage = TEXT("failed to launch cmd.exe for cargo");
			return false;
		}

		FPlatformProcess::WaitForProc(Process);
		FPlatformProcess::GetProcReturnCode(Process, &ReturnCode);
		FPlatformProcess::CloseProc(Process);

		FFileHelper::LoadFileToString(OutMessage, *CargoLogPath);
		if (ReturnCode != 0)
		{
			if (OutMessage.IsEmpty())
			{
				OutMessage = FString::Printf(
					TEXT("cargo exited with code %d and wrote no output to %s"), ReturnCode, *CargoLogPath);
			}
			return false;
		}

		return true;
#else
		const FString Arguments = FString::Printf(TEXT("xtask %s --project \"%s\""), *XTaskArguments, *ProjectDir);
		FString StdOut;
		FString StdErr;
		const bool bLaunched = FPlatformProcess::ExecProcess(
			*Toolchain.CargoPath,
			*Arguments,
			&ReturnCode,
			&StdOut,
			&StdErr,
			*WorkingDir);

		FString CombinedOutput = StdOut;
		if (!StdErr.IsEmpty())
		{
			if (!CombinedOutput.IsEmpty() && !CombinedOutput.EndsWith(TEXT("\n")))
			{
				CombinedOutput += TEXT("\n");
			}
			CombinedOutput += StdErr;
		}
		if (!bLaunched || ReturnCode != 0)
		{
			if (!bLaunched && CombinedOutput.IsEmpty())
			{
				OutMessage = TEXT("failed to launch cargo");
			}
			else if (ReturnCode != 0 && CombinedOutput.IsEmpty())
			{
				OutMessage = FString::Printf(TEXT("cargo exited with code %d and produced no output"), ReturnCode);
			}
			else
			{
				OutMessage = CombinedOutput;
			}
			return false;
		}

		OutMessage = CombinedOutput;
		return true;
#endif
	}

	/** RiderLink 等编辑器日志器会逐行处理每条 UE_LOG；cargo 输出可能有数十 MB。 */
	FString BoundCargoMessageForLog(const FString& Message)
	{
		if (Message.Len() <= MaxLoggedCargoCharacters)
		{
			return Message;
		}
		const int32 Omitted = Message.Len() - MaxLoggedCargoCharacters;
#if PLATFORM_WINDOWS
		return FString::Printf(
			TEXT("[cargo output truncated: %d character(s) omitted; full output is in Saved/Logs/RurealCargo.log]\n%s"),
			Omitted, *Message.Right(MaxLoggedCargoCharacters));
#else
		return FString::Printf(
			TEXT("[cargo output truncated: %d character(s) omitted; full output was not persisted]\n%s"),
			Omitted, *Message.Right(MaxLoggedCargoCharacters));
#endif
	}

	FString GetRunningHostFingerprint()
	{
		if (!Rureal::Generated::HasGeneratedGlue())
		{
			return FString();
		}
		const char* Fingerprint = Rureal::Generated::GetGeneratedAbiFingerprint();
		return Fingerprint != nullptr ? FString(UTF8_TO_TCHAR(Fingerprint)).TrimStartAndEnd() : FString();
	}

	FString GetRunningHostTargetName(const FString& TargetType)
	{
		const FString EngineTarget = FString(TEXT("Unreal")) + TargetType;
		const FString Registered = FPlatformMisc::GetUBTTargetName();
		if (!Registered.IsEmpty() && Registered != EngineTarget)
		{
			return Registered;
		}
#if defined(UE_TARGET_NAME) && defined(UE_PROJECT_NAME)
		if (FCString::Stricmp(FApp::GetProjectName(), TEXT(UE_STRINGIZE(UE_PROJECT_NAME))) == 0)
		{
			return TEXT(UE_STRINGIZE(UE_TARGET_NAME));
		}
#endif
		FString Name = FApp::GetProjectName();
		if (!Name.IsEmpty() && TargetType != TEXT("Game"))
		{
			Name += TargetType;
		}
		return Name;
	}

	FString GetRunningHostBindingsWorkspace()
	{
		FString Workspace = FPlatformMisc::GetEnvironmentVariable(TEXT("RUREAL_BINDINGS_WORKSPACE")).TrimStartAndEnd();
		if (Workspace.IsEmpty())
		{
			Workspace = FPaths::Combine(TEXT("Intermediate"), TEXT("Rureal"), TEXT("Bindings"));
		}
		if (FPaths::IsRelative(Workspace))
		{
			Workspace = FPaths::Combine(FPaths::ProjectDir(), Workspace);
		}
		return FPaths::ConvertRelativePathToFull(Workspace);
	}

	FString BuildStageArguments()
	{
		const FString TargetType = RsPaths::GetRuntimeTargetTypeName();
		return FString::Printf(
			TEXT("stage --all --versioned --editor --target \"%s\" --target-type \"%s\" --configuration \"%s\" --platform \"%s\" --architecture \"%s\" --bindings-workspace \"%s\""),
			*GetRunningHostTargetName(TargetType),
			*TargetType,
			*RsPaths::GetRuntimeConfigurationName(),
			*RsPaths::GetRuntimePlatformName(),
			*RsPaths::GetRuntimeArchitectureName(),
			*GetRunningHostBindingsWorkspace());
	}

	bool RunCargoStage(FString& OutMessage)
	{
		const FString Fingerprint = GetRunningHostFingerprint();
		if (Fingerprint.IsEmpty())
		{
			OutMessage = TEXT("host generated ABI glue fingerprint is unavailable; rebuild the UE target before staging scripts");
			return false;
		}
		const FString Arguments = BuildStageArguments() + FString::Printf(
			TEXT(" --expected-abi-fingerprint \"%s\""), *Fingerprint);
		return RunCargoCommand(Arguments, OutMessage);
	}

	bool VerifyHostFingerprintForHotReload(FString& OutMessage)
	{
		const FString Fingerprint = GetRunningHostFingerprint();
		if (Fingerprint.IsEmpty())
		{
			OutMessage = TEXT("host generated ABI glue fingerprint is unavailable; rebuild the UE target before hot reloading Rust modules");
			return false;
		}
		const FString Arguments = BuildStageArguments() + FString::Printf(
			TEXT(" --preflight --expected-abi-fingerprint \"%s\""), *Fingerprint);
		if (RunCargoCommand(Arguments, OutMessage))
		{
			return true;
		}
		OutMessage = FString::Printf(
			TEXT("hot reload preflight failed for the running host fingerprint '%s'; if the fingerprint is stale against the current UHT reflection snapshot or target identity, rebuild the UE target instead of only restaging scripts.\n%s"),
			*Fingerprint, *BoundCargoMessageForLog(OutMessage));
		return false;
	}

	TArray<FString> ListModuleCrateDirectories()
	{
		TArray<FString> Directories;
		const FString RustDir = FPaths::Combine(FPaths::ProjectDir(), TEXT("Rust"));
		TArray<FString> Names;
		IFileManager::Get().FindFiles(Names, *FPaths::Combine(RustDir, TEXT("*")), false, true);
		for (const FString& Name : Names)
		{
			if (Name.StartsWith(TEXT(".")) || Name == TEXT("target") || Name == TEXT("bin")
				|| Name == TEXT("obj") || Name == TEXT("crates"))
			{
				continue;
			}
			const FString Directory = FPaths::Combine(RustDir, Name);
			if (FPaths::FileExists(FPaths::Combine(Directory, TEXT("Cargo.toml"))))
			{
				Directories.Add(Directory);
			}
		}
		return Directories;
	}

	FString ResolveDiagnosticPath(const FString& Path, const FString& WorkingDirectory)
	{
		if (!FPaths::IsRelative(Path))
		{
			return FPaths::ConvertRelativePathToFull(Path);
		}

		TArray<FString> Candidates;
		const FString ProjectRustDir = FPaths::Combine(FPaths::ProjectDir(), TEXT("Rust"));
		Candidates.Add(FPaths::ConvertRelativePathToFull(FPaths::Combine(ProjectRustDir, Path)));
		Candidates.Add(FPaths::ConvertRelativePathToFull(FPaths::Combine(WorkingDirectory, Path)));
		Candidates.Add(FPaths::ConvertRelativePathToFull(FPaths::Combine(FPaths::ProjectDir(), Path)));
		for (const FString& ModuleDir : ListModuleCrateDirectories())
		{
			Candidates.Add(FPaths::ConvertRelativePathToFull(FPaths::Combine(ModuleDir, Path)));
		}
		const FString BindingsSubdir = FPaths::Combine(TEXT("Intermediate"), TEXT("Rureal"), TEXT("Bindings"));
		Candidates.Add(FPaths::ConvertRelativePathToFull(
			FPaths::Combine(FPaths::ProjectDir(), BindingsSubdir, Path)));
		const FString PluginDir = FPaths::GetPath(RsPaths::GetPluginRustDir());
		Candidates.Add(FPaths::ConvertRelativePathToFull(
			FPaths::Combine(PluginDir, BindingsSubdir, Path)));

		for (const FString& Candidate : Candidates)
		{
			if (IFileManager::Get().FileExists(*Candidate))
			{
				return Candidate;
			}
		}

		return Candidates[0];
	}

	FString GetRuntimeBackupDir()
	{
		return FPaths::Combine(FPaths::ProjectSavedDir(), TEXT("RurealHotReloadBackup"));
	}

	/** 二进制复制；IFileManager::Copy 在某些沙箱/路径状态下不报告成功。 */
	bool CopyRuntimeFile(const FString& Source, const FString& Destination)
	{
		TArray<uint8> Data;
		return FFileHelper::LoadFileToArray(Data, *Source)
			&& FFileHelper::SaveArrayToFile(Data, *Destination);
	}

	/** 将 cargo 诊断行映射为对应的消息严重度。 */
	EMessageSeverity::Type SeverityFromLine(const FString& Line)
	{
		const FString Trimmed = Line.TrimStart();
		if (Trimmed.StartsWith(TEXT("error"), ESearchCase::IgnoreCase)
			&& (Trimmed.Len() == 5 || !FChar::IsAlnum(Trimmed[5])))
		{
			return EMessageSeverity::Error;
		}
		if (Trimmed.StartsWith(TEXT("warning"), ESearchCase::IgnoreCase)
			&& (Trimmed.Len() == 7 || !FChar::IsAlnum(Trimmed[7])))
		{
			return EMessageSeverity::Warning;
		}
		return EMessageSeverity::Info;
	}

	bool BackupRuntimeFiles(const FString& RuntimeDir, const FString& BackupDir)
	{
		IFileManager& Filesystem = IFileManager::Get();
		if ((Filesystem.DirectoryExists(*BackupDir) && !Filesystem.DeleteDirectory(*BackupDir, true, true))
			|| !Filesystem.MakeDirectory(*BackupDir, true) || !Filesystem.DirectoryExists(*BackupDir))
		{
			UE_LOG(LogRurealHotReload, Error, TEXT("Cannot prepare hot reload backup directory: %s"), *BackupDir);
			return false;
		}

		TArray<FString> Files;
		Filesystem.FindFiles(Files, *FPaths::Combine(RuntimeDir, TEXT("*")), true, false);
		bool bAllCopied = true;
		for (const FString& File : Files)
		{
			const FString Source = FPaths::Combine(RuntimeDir, File);
			const FString Destination = FPaths::Combine(BackupDir, File);
			if (CopyRuntimeFile(Source, Destination))
			{
				continue;
			}
			UE_LOG(LogRurealHotReload, Error, TEXT("Hot reload backup failed: %s"), *Source);
			bAllCopied = false;
		}

		return bAllCopied;
	}

	bool RestoreRuntimeFiles(const FString& RuntimeDir, const FString& BackupDir)
	{
		IFileManager& Filesystem = IFileManager::Get();
		if (!Filesystem.DirectoryExists(*BackupDir) || !Filesystem.MakeDirectory(*RuntimeDir, true)
			|| !Filesystem.DirectoryExists(*RuntimeDir))
		{
			UE_LOG(LogRurealHotReload, Error, TEXT("Cannot restore hot reload files from %s to %s."), *BackupDir, *RuntimeDir);
			return false;
		}

		TArray<FString> Files;
		Filesystem.FindFiles(Files, *FPaths::Combine(BackupDir, TEXT("*")), true, false);
		for (const FString& File : Files)
		{
			const FString Source = FPaths::Combine(BackupDir, File);
			const FString Destination = FPaths::Combine(RuntimeDir, File);
			if (!CopyRuntimeFile(Source, Destination))
			{
				UE_LOG(LogRurealHotReload, Error, TEXT("Hot reload restore failed: %s. Backup retained at %s."), *Destination, *BackupDir);
				return false;
			}
		}

		TArray<FString> RuntimeFiles;
		Filesystem.FindFiles(RuntimeFiles, *FPaths::Combine(RuntimeDir, TEXT("*")), true, false);
		for (const FString& File : RuntimeFiles)
		{
			const FString Path = FPaths::Combine(RuntimeDir, File);
			if (!Files.Contains(File) && !Filesystem.Delete(*Path, false, true, true))
			{
				UE_LOG(LogRurealHotReload, Error, TEXT("Hot reload restore could not remove %s. Backup retained at %s."), *Path, *BackupDir);
				return false;
			}
		}
		return true;
	}

		void ReportCargoDiagnostics(const FString& Output, const FString& WorkingDirectory)
	{
		static const FRegexPattern Pattern(TEXT("^(?:\\s*-->\\s*(.+?\\.rs)|\\s*([^\\s]+\\.rs)):(\\d+)(?::(\\d+))?"));
		const FName LogName(TEXT("Rureal"));
		FMessageLog MessageLog(LogName);
		MessageLog.NewPage(FText::FromString(TEXT("Rust Build")));

		int32 ErrorCount = 0;
		TArray<FString> Lines;
		Output.ParseIntoArrayLines(Lines);
		for (const FString& Line : Lines)
		{
			FRegexMatcher Matcher(Pattern, Line);
			if (Matcher.FindNext())
			{
				const FString Path = !Matcher.GetCaptureGroup(1).IsEmpty()
					? Matcher.GetCaptureGroup(1) : Matcher.GetCaptureGroup(2);
				const int32 LineNumber = FCString::Atoi(*Matcher.GetCaptureGroup(3));
				const FString AbsolutePath = ResolveDiagnosticPath(Path, WorkingDirectory);

				const EMessageSeverity::Type Severity = SeverityFromLine(Line);
				if (Severity == EMessageSeverity::Error)
				{
					++ErrorCount;
				}

				const TSharedRef<FTokenizedMessage> Message = FTokenizedMessage::Create(Severity);
				TSharedRef<IMessageToken> Link = FTextToken::Create(FText::FromString(
					FString::Printf(TEXT("%s:%d"), *Path, LineNumber)));
				Link->OnMessageTokenActivated(FOnMessageTokenActivated::CreateLambda(
					[AbsolutePath, LineNumber](const TSharedRef<IMessageToken>&)
					{
						FSourceCodeNavigation::OpenSourceFileAsync(AbsolutePath, LineNumber);
					}));
				Message->AddToken(Link);
				Message->AddToken(FTextToken::Create(FText::FromString(FString::Printf(TEXT(" %s"), *Line))));
				MessageLog.AddMessage(Message);
				continue;
			}

			const EMessageSeverity::Type Severity = SeverityFromLine(Line);
			if (Severity != EMessageSeverity::Info)
			{
				if (Severity == EMessageSeverity::Error)
				{
					++ErrorCount;
				}
				MessageLog.Message(Severity, FText::FromString(Line));
			}
		}

		MessageLog.Flush();
		if (ErrorCount > 0 && !FApp::IsUnattended())
		{
			MessageLog.Open(EMessageSeverity::Error);
		}
	}
}

namespace RurealHotReloadFiles
{
	bool BackupRuntime(const FString& RuntimeDir, const FString& BackupDir)
	{
		return BackupRuntimeFiles(RuntimeDir, BackupDir);
	}

	bool RestoreRuntime(const FString& RuntimeDir, const FString& BackupDir)
	{
		return RestoreRuntimeFiles(RuntimeDir, BackupDir);
	}
}

namespace
{
	URsClass* FindScriptAncestor(UClass* Class)
	{
		for (UClass* Current = Class; Current != nullptr; Current = Current->GetSuperClass())
		{
			if (URsClass* ScriptClass = Cast<URsClass>(Current))
			{
				return ScriptClass;
			}
		}
		return nullptr;
	}

	FName GetScriptClassName(const URsClass* ScriptClass)
	{
		FName ScriptName = ScriptClass->GetScriptClassName();
		if (ScriptName.IsNone())
		{
			FString FallbackName = ScriptClass->GetName();
			FallbackName.RemoveFromEnd(TEXT("_C"));
			ScriptName = FName(*FallbackName);
		}
		return ScriptName;
	}
}

void RurealRecompileBlueprints(bool bOnlyDirty)
{
	struct FRecompileEntry
	{
		UBlueprint* Blueprint = nullptr;
		URsClass* ScriptClass = nullptr;
		int32 Depth = 0;
	};

	FRurealRuntimeHost& Host = FRurealModule::Get().GetRuntimeHost();
	TArray<FRecompileEntry> Entries;
	TSet<URsClass*> DirtyClasses;

	for (TObjectIterator<UBlueprint> It; It; ++It)
	{
		UBlueprint* Blueprint = *It;
		if (!IsValid(Blueprint) || !IsValid(Blueprint->ParentClass))
		{
			continue;
		}

		URsClass* ScriptClass = FindScriptAncestor(Blueprint->ParentClass);
		if (ScriptClass == nullptr)
		{
			continue;
		}

		const FName ScriptName = GetScriptClassName(ScriptClass);
		URsClass* NewParent = Host.FindScriptClass(ScriptName);
		if (NewParent == nullptr)
		{
			UE_LOG(LogRurealHotReload, Warning,
				TEXT("Blueprint '%s' keeps its previous parent '%s' (script class not registered)."),
				*Blueprint->GetName(), *ScriptName.ToString());
			continue;
		}

		DirtyClasses.Add(NewParent);
		if (NewParent != ScriptClass)
		{
			DirtyClasses.Add(ScriptClass);
		}

		const bool bParentChanged = NewParent != ScriptClass;
		if (bOnlyDirty && !ScriptClass->IsDirty() && !NewParent->IsDirty() && !bParentChanged)
		{
			continue;
		}

		int32 Depth = 0;
		for (UClass* Current = Blueprint->ParentClass; Current != nullptr && Current != ScriptClass; Current = Current->GetSuperClass())
		{
			++Depth;
		}

		Entries.Add({Blueprint, ScriptClass, Depth});
	}

	Entries.Sort([](const FRecompileEntry& Left, const FRecompileEntry& Right)
	{
		return Left.Depth < Right.Depth;
	});

	constexpr EBlueprintCompileOptions Options = EBlueprintCompileOptions::SkipGarbageCollection
		| EBlueprintCompileOptions::SkipSave
		| EBlueprintCompileOptions::SkipDefaultObjectValidation
		| EBlueprintCompileOptions::SkipFiBSearchMetaUpdate
		| EBlueprintCompileOptions::SkipNewVariableDefaultsDetection;

	int32 Recompiled = 0;
	bool bHadError = false;
	for (const FRecompileEntry& Entry : Entries)
	{
		UBlueprint* Blueprint = Entry.Blueprint;
		if (!IsValid(Blueprint) || !IsValid(Blueprint->ParentClass))
		{
			continue;
		}

		URsClass* NewParent = Host.FindScriptClass(GetScriptClassName(Entry.ScriptClass));
		if (NewParent == nullptr)
		{
			continue;
		}

		if (Blueprint->ParentClass == Entry.ScriptClass && Blueprint->ParentClass != NewParent)
		{
			Blueprint->ParentClass = NewParent;
		}

		FKismetEditorUtilities::CompileBlueprint(Blueprint, Options);
		++Recompiled;
		if (Blueprint->Status == BS_Error)
		{
			bHadError = true;
		}
	}

	if (!bHadError)
	{
		for (URsClass* ScriptClass : DirtyClasses)
		{
			if (IsValid(ScriptClass))
			{
				ScriptClass->ClearDirty();
			}
		}
	}

	UE_LOG(LogRurealHotReload, Log, TEXT("Recompiled %d Blueprint subclass(es)%s."),
		Recompiled, bOnlyDirty ? TEXT(" (dirty only)") : TEXT(""));
}

void RurealRefreshPlacementMode()
{
	if (!IsInGameThread() || IsRunningCommandlet())
	{
		return;
	}
	// The editor can register script classes before the placement module finishes loading.
	IPlacementModeModule* Placement =
		FModuleManager::GetModulePtr<IPlacementModeModule>(TEXT("PlacementMode"));
	if (Placement == nullptr)
	{
		return;
	}
	Placement->OnAllPlaceableAssetsChanged().Broadcast();
	Placement->OnPlaceableItemFilteringChanged().Broadcast();
}

void RurealRefreshScriptTypeMenus()
{
	if (!IsInGameThread() || !GIsEditor || IsRunningCommandlet())
	{
		return;
	}
	FBlueprintActionDatabase::Get().RefreshAll();
	SClassViewer::RequestPopulateClassHierarchy();
	RurealRefreshPlacementMode();
}

bool RurealRunHotReload()
{
	FRsSourceCodeNavigation::InvalidateCache();

	if (IsPIEActive())
	{
		UE_LOG(LogRurealHotReload, Warning, TEXT("Hot reload deferred: stop PIE before reloading Rust modules."));
		return false;
	}

	FRurealRuntimeHost& Host = FRurealModule::Get().GetRuntimeHost();
	const int32 LiveInstances = Host.GetNumLiveScriptInstances();
	if (LiveInstances > 0)
	{
		const TArray<FString> Names = Host.GetLiveScriptInstanceNames();
		const FString Detail = Names.IsEmpty()
			? FString()
			: FString::Printf(TEXT(" (%s)"), *FString::Join(Names, TEXT(", ")));
		UE_LOG(LogRurealHotReload, Warning,
			TEXT("Hot reload refused: %d live script instance(s) remain%s. Close Blueprint editor previews or remove placed script actors, then reload again."),
			LiveInstances, *Detail);
		NotifyHotReloadBlocked(FString::Printf(
			TEXT("Rust hot reload refused: %d live script instance(s) remain. Close Blueprint editor previews or remove placed script actors, then reload again."),
			LiveInstances));
		return false;
	}

	FString FingerprintMessage;
	if (!VerifyHostFingerprintForHotReload(FingerprintMessage))
	{
		UE_LOG(LogRurealHotReload, Error, TEXT("Hot reload refused: %s"), *FingerprintMessage);
		NotifyHotReloadBlocked(FingerprintMessage);
		return false;
	}

	const FString RuntimeDir = RsPaths::GetRuntimeRootDir();
	const FString BackupDir = GetRuntimeBackupDir();
	if (!RurealHotReloadFiles::BackupRuntime(RuntimeDir, BackupDir))
	{
		return false;
	}

	if (!Host.Shutdown(/*bForHotReload=*/true))
	{
		UE_LOG(LogRurealHotReload, Error, TEXT("Hot reload aborted: the runtime could not release its modules."));
		return false;
	}

	FString CargoMessage;
	const bool bBuilt = RunCargoStage(CargoMessage);
	if (!bBuilt)
	{
		UE_LOG(LogRurealHotReload, Error, TEXT("cargo xtask stage failed:\n%s"), *BoundCargoMessageForLog(CargoMessage));
		ReportCargoDiagnostics(CargoMessage, RsPaths::GetPluginRustDir());

		if (RurealHotReloadFiles::RestoreRuntime(RuntimeDir, BackupDir))
		{
			if (Host.Initialize())
			{
				RurealRecompileBlueprints(true);
				RurealRefreshScriptTypeMenus();
			}
			else
			{
				UE_LOG(LogRurealHotReload, Error,
					TEXT("Hot reload rollback could not reload the previous runtime; Blueprint subclasses were left unchanged."));
			}
		}
		Host.FinalizeHotReload();
		return false;
	}

	if (!CargoMessage.IsEmpty())
	{
		UE_LOG(LogRurealHotReload, Log, TEXT("cargo xtask stage:\n%s"), *BoundCargoMessageForLog(CargoMessage));
	}

	const bool bAllLoaded = Host.Initialize();
	if (!bAllLoaded)
	{
		UE_LOG(LogRurealHotReload, Error,
			TEXT("Hot reload rollback: new staging set did not load completely (%d loaded)."),
			Host.GetNumLoadedModules());

		if (!Host.Shutdown(/*bForHotReload=*/true))
		{
			UE_LOG(LogRurealHotReload, Error,
				TEXT("Hot reload rollback failed: the new runtime could not release its modules."));
			Host.FinalizeHotReload();
			return false;
		}
		if (RurealHotReloadFiles::RestoreRuntime(RuntimeDir, BackupDir))
		{
			if (Host.Initialize())
			{
				RurealRecompileBlueprints(true);
				RurealRefreshScriptTypeMenus();
			}
			else
			{
				UE_LOG(LogRurealHotReload, Error,
					TEXT("Hot reload rollback could not reload the previous runtime; Blueprint subclasses were left unchanged."));
			}
		}
		Host.FinalizeHotReload();
		return false;
	}

	// A successful module rebuild replaces every script type. Recompile all subclasses, not only
	// dirty ones, so structure, function and interface changes are picked up together.
	RurealRecompileBlueprints(false);
	Host.FinalizeHotReload();
	RurealRefreshScriptTypeMenus();
	return true;
}

void RurealRequestHotReload()
{
	if (IsPIEActive())
	{
		UE_LOG(LogRurealHotReload, Warning, TEXT("Hot reload refused: stop PIE before reloading Rust modules."));
		NotifyHotReloadBlocked(TEXT("Rust hot reload refused while PIE is active. Stop PIE and reload again."));
		return;
	}

	FRurealRuntimeHost& Host = FRurealModule::Get().GetRuntimeHost();
	const int32 LiveInstances = Host.GetNumLiveScriptInstances();
	if (GEditor != nullptr && LiveInstances > 0)
	{
		const TArray<FString> Names = Host.GetLiveScriptInstanceNames();
		const FString Detail = Names.IsEmpty()
			? FString()
			: FString::Printf(TEXT(" (%s)"), *FString::Join(Names, TEXT(", ")));
		UE_LOG(LogRurealHotReload, Warning,
			TEXT("Hot reload refused: %d live script instance(s) remain%s. Close Blueprint editor previews or remove placed script actors, then reload again."),
			LiveInstances, *Detail);
		NotifyHotReloadBlocked(FString::Printf(
			TEXT("Rust hot reload refused: %d live script instance(s) remain. Close Blueprint editor previews or remove placed script actors, then reload again."),
			LiveInstances));
		return;
	}

	RurealRunHotReload();
}

void RurealStressHotReload()
{
	constexpr int32 Iterations = 20;
	FRurealRuntimeHost& Host = FRurealModule::Get().GetRuntimeHost();

	for (int32 Index = 0; Index < Iterations; ++Index)
	{
		if (!RurealRunHotReload())
		{
			UE_LOG(LogRurealHotReload, Error, TEXT("Stress hot reload stopped at round %d."), Index + 1);
			return;
		}

		UE_LOG(LogRurealHotReload, Log,
			TEXT("Hot reload round %d/%d: modules=%d instances=%d pool=%d table=%d."),
			Index + 1, Iterations, Host.GetNumLoadedModules(), Host.GetNumScriptInstances(),
			Host.GetReferencePool().Num(), Host.GetInstanceTable().Num());
	}

	UE_LOG(LogRurealHotReload, Log, TEXT("Stress hot reload completed (%d rounds)."), Iterations);
}

bool RurealGenerateBindings()
{
	FString Message;
	if (!RunCargoCommand(TEXT("generate"), Message))
	{
		UE_LOG(LogRurealHotReload, Error, TEXT("cargo xtask generate failed:\n%s"), *BoundCargoMessageForLog(Message));
		return false;
	}

	UE_LOG(LogRurealHotReload, Log, TEXT("cargo xtask generate completed.\n%s"), *BoundCargoMessageForLog(Message));
	return true;
}

bool RurealRunCargo(const FString& XTaskArguments, FString& OutMessage)
{
	return RunCargoCommand(XTaskArguments, OutMessage);
}

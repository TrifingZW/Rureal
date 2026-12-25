#include "Runtime/RsRuntimeHost.h"

#include "CoreGlobals.h"

#include "Binds/RsScriptAccess.h"
#include "Extensions/DeveloperSettings/RsSettingsLifecycle.h"
#include "Internal/RsRuntimeAccess.h"
#include "Internal/RsRuntimeInternal.h"
#include "Interop/RsValueCodecRust.h"
#include "Rureal.h"
#include "Runtime/RsAsyncTaskTracker.h"
#include "Runtime/RsModuleFingerprint.h"
#include "Runtime/RsObjectId.h"
#include "Types/RsHandleRegistry.h"

#include "HAL/FileManager.h"
#include "Misc/FileHelper.h"
#include "RsBindsRegistry.h"
#include "RsPaths.h"
#include "RsToolchain.h"
#include "Types/RsFunction.h"

#include "Dom/JsonObject.h"
#include "Engine/DataTable.h"
#include "HAL/PlatformMisc.h"
#include "HAL/PlatformProcess.h"
#include "Misc/App.h"
#include "Misc/CommandLine.h"
#include "Misc/Parse.h"
#include "Misc/CoreDelegates.h"
#include "Misc/EngineVersion.h"
#include "Misc/Paths.h"
#include "Misc/ScopeExit.h"
#include "Serialization/JsonReader.h"
#include "Serialization/JsonSerializer.h"
#include "UObject/Object.h"
#include "UObject/ObjectMacros.h"
#include "UObject/Package.h"
#include "UObject/UObjectArray.h"
#include "UObject/UObjectGlobals.h"

#if PLATFORM_WINDOWS
#include "Windows/WindowsHWrapper.h"
#endif

using Rureal::Internal::HostErrorCallback;
using Rureal::Internal::HostLogCallback;
using Rureal::Internal::ResultToString;

bool FRurealRuntimeHost::Initialize()
{
	if (!IsInGameThread() || bLifecycleTransition || ScriptInstanceTracker.IsValid())
	{
		UE_LOG(LogRureal, Error, TEXT("Rureal initialization refused: invalid thread or runtime already initialized."));
		return false;
	}
	TGuardValue<bool> Transition(bLifecycleTransition, true);
	Rureal::Interop::ResetTaskTracker();

	RuntimeRootDir = RsPaths::GetRuntimeRootDir();
	BuildHostTable();
	Rureal::Script::StartOwnedCallFrames();
	Rureal::Internal::InstallRsHandleReflectionHooks(this);

	ReferencePool.Initialize();
	InstanceTable.Initialize();

	ScriptInstanceTracker = MakeUnique<FRsScriptInstanceTracker>(*this);
	GUObjectArray.AddUObjectDeleteListener(ScriptInstanceTracker.Get());
	// 增量 GC 的 PostGarbageCollect 可能早于并行清扫完成，须在 purge 之后排空。
	ScriptDeletionHandle = FCoreUObjectDelegates::GetPostPurgeGarbageDelegate().AddRaw(
		ScriptInstanceTracker.Get(), &FRsScriptInstanceTracker::DrainDeletions);
	InstanceTableDeletionHandle = FCoreUObjectDelegates::GetPostPurgeGarbageDelegate().AddRaw(
		&InstanceTable, &FRsInstanceTable::DrainDeletions);
	ReferencePoolDeletionHandle = FCoreUObjectDelegates::GetPostPurgeGarbageDelegate().AddRaw(
		&ReferencePool, &FRsReferencePool::DrainDeletions);

	bEngineReady = GIsRunning;
	EngineInitHandle = FCoreDelegates::GetOnPostEngineInit().AddRaw(this, &FRurealRuntimeHost::HandlePostEngineInit);
	EngineLoopInitCompleteHandle = FCoreDelegates::OnFEngineLoopInitComplete.AddRaw(this, &FRurealRuntimeHost::HandleEngineLoopInitComplete);

	const FRsToolchainStatus Toolchain = RsToolchain::Detect();
	if (!Toolchain.bCargoFound)
	{
		UE_LOG(LogRureal, Warning,
			TEXT("Rust toolchain not detected (cargo). Build Rust modules with `cargo xtask stage` from Plugins/Rureal/Rust."));
	}

	if (!FPaths::DirectoryExists(RuntimeRootDir))
	{
		UE_LOG(LogRureal, Log, TEXT("Rust runtime directory not found: %s. No Rust modules will be loaded."), *RuntimeRootDir);
		return true;
	}

	const bool bManifestsValid = ScanManifests(RuntimeRootDir);

	const TArray<FRsManifestEntry> LoadOrder = BuildLoadOrder();
	bool bAllLoaded = bManifestsValid && LoadOrder.Num() == Manifests.Num();
	TSet<FString> SeenNames;
	TSet<FString> LoadedNames;
	for (const FRsManifestEntry& Manifest : LoadOrder)
	{
		if (SeenNames.Contains(Manifest.Name))
		{
			UE_LOG(LogRureal, Warning, TEXT("Duplicate Rureal module '%s' (%s); skipping."), *Manifest.Name, *Manifest.ManifestPath);
			bAllLoaded = false;
			continue;
		}

		FString MissingDependency;
		if (!AreDependenciesLoaded(Manifest, LoadedNames, MissingDependency))
		{
			UE_LOG(LogRureal, Error,
				TEXT("Rureal module '%s' skipped: dependency '%s' was not loaded."),
				*Manifest.Name, *MissingDependency);
			SeenNames.Add(Manifest.Name);
			bAllLoaded = false;
			continue;
		}

		SeenNames.Add(Manifest.Name);
		if (!LoadModule(Manifest))
		{
			bAllLoaded = false;
		}
		else
		{
			LoadedNames.Add(Manifest.Name);
		}
	}

	UE_LOG(LogRureal, Log, TEXT("Rureal runtime initialized: %d module(s) loaded from %s."), LoadedModules.Num(), *RuntimeRootDir);
	AppendRuntimeStatus(FString::Printf(
		TEXT("initialize: GIsRunning=%d engineReady=%d pending=%d modules=%d"),
		GIsRunning ? 1 : 0,
		bEngineReady ? 1 : 0,
		PendingScriptClasses.Num(),
		LoadedModules.Num()));

	return bEngineReady ? ProcessPendingScriptClasses() && bAllLoaded : bAllLoaded;
}

bool FRurealRuntimeHost::Shutdown(bool bForHotReload)
{
	if (!IsInGameThread() || bLifecycleTransition)
	{
		UE_LOG(LogRureal, Error, TEXT("Rureal shutdown refused: invalid thread or lifecycle transition already in progress."));
		return false;
	}
	TGuardValue<bool> Transition(bLifecycleTransition, true);
	// Closing the registration gate also covers user code called during drain.
	TGuardValue<bool> BlockRegistration(bRollingBackEntry, true);

	const int32 LiveInstances = bForHotReload ? GetNumLiveScriptInstances() : 0;
	if (LiveInstances > 0)
	{
		UE_LOG(LogRureal, Warning, TEXT("Rureal reload refused: %d live script instance(s) are still alive."), LiveInstances);
		return false;
	}

	const TArray<FString> LockedModules = GetNonUnloadableModules();
	if (LockedModules.Num() > 0)
	{
		UE_LOG(LogRureal, Error,
			TEXT("Rureal shutdown refused: non-unloadable module(s): %s."),
			*FString::Join(LockedModules, TEXT(", ")));
		return false;
	}

	// Do not wait on the game thread for a script call that may be below us on the stack.
	if (GetTotalActiveCalls() != 0 || Bind_UReflection::IsOwnedCallFrameBusy())
	{
		UE_LOG(LogRureal, Error, TEXT("Rureal shutdown refused: script calls or owned frame operations are still in flight."));
		return false;
	}

	if (!Rureal::Interop::BeginModuleUnload(5.0))
	{
		UE_LOG(LogRureal, Error, TEXT("Rureal shutdown refused: script work did not drain; keeping %d module(s) loaded."),
			LoadedModules.Num());
		Rureal::Interop::AbortModuleUnload();
		return false;
	}

	// Payload destruction runs user code while draining. Recheck before committing.
	if (GetTotalActiveCalls() != 0 || Bind_UReflection::IsOwnedCallFrameBusy()
		|| (bForHotReload && GetNumLiveScriptInstances() > 0))
	{
		UE_LOG(LogRureal, Error, TEXT("Rureal shutdown refused: script calls or instances appeared while draining work."));
		// Abort restores acceptance and callback draining without destroying timers,
		// async loads, or deferred work that the failed shutdown must not consume.
		Rureal::Interop::AbortModuleUnload();
		return false;
	}

	// Final commit: only now cancel timers, async loads, and deferred callbacks.
	if (!Rureal::Interop::CommitModuleUnload())
	{
		UE_LOG(LogRureal, Error, TEXT("Rureal shutdown refused: module unload commit was rejected."));
		Rureal::Interop::AbortModuleUnload();
		return false;
	}

	// Return owned descriptors and drop borrowed ones before any module teardown.
	DiscardPendingScriptClassesForShutdown();
	Rureal::Script::StopOwnedCallFrames();
	Rureal::Internal::RemoveRsHandleReflectionHooks(this);
	if (ScriptInstanceTracker.IsValid())
	{
		ScriptInstanceTracker->DrainDeletions();
	}
	InstanceTable.DrainDeletions();
	ReferencePool.DrainDeletions();

	// 关闭已提交，旧 CDO 仍可用。只注销正式注册的类，不为 PIE 副本重复广播。
	// 注销可能重入宿主，不能跨回调持有注册表的迭代器。
	// Editor-only settings/cheat-manager extensions unregister through engine modules
	// that are already closed during final process exit; hot reload still runs this.
	if (!GIsRequestingExit)
	{
		const auto PublishedClasses = ScriptClasses;
		for (const auto& Pair : PublishedClasses)
		{
			Rureal::Extensions::UnregisterScriptExtensions(Pair.Value);
		}
	}

	if (!GIsRequestingExit)
	{
		for (const auto& Pair : CompiledClasses)
		{
			if (Pair.Key == nullptr)
			{
				continue;
			}
			if (bForHotReload)
			{
				PreviousScriptClasses.AddUnique(Pair.Key);
			}
			if (URsClass* Script = Cast<URsClass>(Pair.Key))
			{
				Script->UnbindCustomReplication();
			}

			for (TFieldIterator<URsFunction> It(Pair.Key, EFieldIteratorFlags::ExcludeSuper); It; ++It)
			{
				It->RustBinding = nullptr;
			}
		}
	}

	// 每个对象先摘表、再由派生到基类析构。Drop 可以重入删除别的对象，不能持有迭代器。
	TArray<uint64> InstanceIds;
	ScriptInstances.GenerateKeyArray(InstanceIds);
	for (uint64 ObjectId : InstanceIds)
	{
		OnScriptInstanceDeleted(ObjectId);
	}

	ShutdownScriptClasses();
	ScriptExtensions.Reset();

	// 3) Unload in reverse dependency order, then release host-owned registries.
	for (int32 Index = LoadedModules.Num() - 1; Index >= 0; --Index)
	{
		UE_LOG(LogRureal, Log, TEXT("Unloading Rureal module: %s"), *LoadedModules[Index].Name);
		UnloadModule(LoadedModules[Index]);
	}

	LoadedModules.Reset();
	Manifests.Reset();
	Rureal::Interop::ValueCodec::RustBridge::ResetRegistry(this);

	if (ScriptInstanceTracker.IsValid())
	{
		FCoreUObjectDelegates::GetPostPurgeGarbageDelegate().Remove(ScriptDeletionHandle);
		ScriptDeletionHandle.Reset();
		GUObjectArray.RemoveUObjectDeleteListener(ScriptInstanceTracker.Get());
		ScriptInstanceTracker.Reset();
	}
	FCoreUObjectDelegates::GetPostPurgeGarbageDelegate().Remove(InstanceTableDeletionHandle);
	InstanceTableDeletionHandle.Reset();
	FCoreUObjectDelegates::GetPostPurgeGarbageDelegate().Remove(ReferencePoolDeletionHandle);
	ReferencePoolDeletionHandle.Reset();

	FCoreDelegates::GetOnPostEngineInit().Remove(EngineInitHandle);
	FCoreDelegates::OnFEngineLoopInitComplete.Remove(EngineLoopInitCompleteHandle);

	InstanceTable.Shutdown();
	ReferencePool.Shutdown();

	UE_LOG(LogRureal, Log, TEXT("Rureal runtime shut down."));
	return true;
}

bool FRurealRuntimeHost::ReloadModules()
{
	if (!Shutdown(/*bForHotReload=*/true))
	{
		return false;
	}
	const bool bAllLoaded = Initialize();
	FinalizeHotReload();
	return bAllLoaded;
}

int32 FRurealRuntimeHost::RunPanicSelfTest()
{
	int32 Panics = 0;

	for (FRsLoadedModule& Module : LoadedModules)
	{
		if (Module.SelfTestPanic == nullptr)
		{
			UE_LOG(LogRureal, Log, TEXT("Self-test: module '%s' exports no panic probe."), *Module.Name);
			continue;
		}

		const int32 Result = Module.SelfTestPanic();
		if (Result == static_cast<int32>(Rureal::Interop::EResult::Panic))
		{
			++Panics;
			UE_LOG(LogRureal, Log, TEXT("Self-test: module '%s' contained a panic as expected (code %d)."), *Module.Name, Result);
		}
		else
		{
			UE_LOG(LogRureal, Warning, TEXT("Self-test: module '%s' returned unexpected result %d (%s)."), *Module.Name, Result, ResultToString(Result));
		}
	}

	UE_LOG(LogRureal, Log, TEXT("Self-test finished: %d panic(s) contained across %d module(s)."), Panics, LoadedModules.Num());
	return Panics;
}

void FRurealRuntimeHost::LogStatus() const
{
	const FRsToolchainStatus Toolchain = RsToolchain::Detect();

	UE_LOG(LogRureal, Log, TEXT("Rureal status: ABI %d, runtime dir %s"), Rureal::Interop::AbiVersion, *RuntimeRootDir);
	UE_LOG(LogRureal, Log, TEXT("Rureal status: cargo %s, rustc %s"), Toolchain.bCargoFound ? *Toolchain.CargoPath : TEXT("<not found>"), Toolchain.bRustcFound ? *Toolchain.RustcPath : TEXT("<not found>"));
	UE_LOG(LogRureal, Log, TEXT("Rureal status: %d manifest(s), %d module(s) loaded."), Manifests.Num(), LoadedModules.Num());
	UE_LOG(LogRureal, Log, TEXT("Rureal status: reference pool %d object(s), instance table %d storage(s)."), ReferencePool.Num(), InstanceTable.Num());
	UE_LOG(LogRureal, Log, TEXT("Rureal status: %d pending script task(s), %d running background task(s)."),
		Rureal::Interop::GetPendingTaskCount(), Rureal::Interop::GetRunningBackgroundTaskCount());

	for (const FRsLoadedModule& Module : LoadedModules)
	{
		UE_LOG(LogRureal, Log, TEXT("  module '%s' -> %s"), *Module.Name, *Module.LibraryPath);
	}
}

void FRurealRuntimeHost::DumpModules() const
{
	const FString LoadOrderPath = FPaths::Combine(RuntimeRootDir, TEXT("RurealLoadOrder.json"));
	UE_LOG(LogRureal, Log, TEXT("Rureal modules: ABI %d, capabilities 0x%llx, load order file: %s."),
		Rureal::Interop::AbiVersion,
		static_cast<unsigned long long>(Rureal::Interop::GetHostCapabilities()),
		FPaths::FileExists(LoadOrderPath) ? TEXT("present") : TEXT("absent"));
	UE_LOG(LogRureal, Log, TEXT("Rureal modules: %d pending script task(s), %d running background task(s)."),
		Rureal::Interop::GetPendingTaskCount(), Rureal::Interop::GetRunningBackgroundTaskCount());
	UE_LOG(LogRureal, Log, TEXT("Rureal modules: %llu direct binding hit(s), %llu attempt(s)."),
		static_cast<unsigned long long>(Rureal::Interop::GetFastPathHits()),
		static_cast<unsigned long long>(Rureal::Interop::GetFastPathAttempts()));

	for (const FRsManifestEntry& Manifest : Manifests)
	{
		UE_LOG(LogRureal, Log, TEXT("  manifest '%s': priority=%d unloadable=%s dependencies=[%s] (%s)"),
			*Manifest.Name,
			Manifest.Priority,
			Manifest.bUnloadable ? TEXT("true") : TEXT("false"),
			*FString::Join(Manifest.Dependencies, TEXT(", ")),
			*Manifest.ManifestPath);
	}

	for (const FRsLoadedModule& Module : LoadedModules)
	{
		UE_LOG(LogRureal, Log, TEXT("  loaded '%s': unloadable=%s (%s)"),
			*Module.Name,
			Module.bUnloadable ? TEXT("true") : TEXT("false"),
			*Module.LibraryPath);
	}

	for (const FRegisteredScriptExtension& Extension : ScriptExtensions)
	{
		UE_LOG(LogRureal, Log, TEXT("  extension scope=%u kind=%u owner=%s data=%d byte(s)"),
			Extension.Scope,
			Extension.Kind,
			*Extension.OwnerPath,
			Extension.DataSize);

		if (Extension.ModuleInfo.IsSet())
		{
			const FRegisteredScriptExtension::FModuleInfo& Info = Extension.ModuleInfo.GetValue();
			UE_LOG(LogRureal, Log, TEXT("    module info: %s version %s"), *Info.Name, Info.GetVersionForDiagnostics());
		}
	}
}

namespace
{
	/** 共享 Editor 在主项目模块注册前可能仍叫 UnrealEditor，不能从可执行文件名推断项目目标。 */
	FString GetRurealTargetName(const FString& TargetType)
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

	/** 与 xtask 的单架构 ABI 白名单一致；未知平台或架构不借用宿主默认值。 */
	FString GetRurealTargetTriple(const FString& Platform, const FString& Arch)
	{
		const bool bArm = Arch == TEXT("arm64");
		if (!bArm && Arch != TEXT("x86_64"))
		{
			return {};
		}
		if (Platform == TEXT("Win64"))
		{
			return bArm ? TEXT("aarch64-pc-windows-msvc") : TEXT("x86_64-pc-windows-msvc");
		}
		if (Platform == TEXT("Mac"))
		{
			return bArm ? TEXT("aarch64-apple-darwin") : TEXT("x86_64-apple-darwin");
		}
		if (bArm && Platform == TEXT("LinuxArm64"))
		{
			return TEXT("aarch64-unknown-linux-gnu");
		}
		if (!bArm && Platform == TEXT("Linux"))
		{
			return TEXT("x86_64-unknown-linux-gnu");
		}
		return {};
	}

	bool MatchesRurealField(const FJsonObject& Object, const TCHAR* Key, const FString& Expected)
	{
		FString Actual;
		return Object.HasTypedField<EJson::String>(Key) && Object.TryGetStringField(Key, Actual)
			&& Actual.Equals(Expected, ESearchCase::CaseSensitive);
	}

	struct FRsManifestTarget
	{
		FString Platform = RsPaths::GetRuntimePlatformName();
		FString Arch = RsPaths::GetRuntimeArchitectureName();
		FString Configuration = RsPaths::GetRuntimeConfigurationName();
		FString Type = RsPaths::GetRuntimeTargetTypeName();
		FString Name = GetRurealTargetName(Type);
		FString Triple = GetRurealTargetTriple(Platform, Arch);
		FString Profile = Configuration == TEXT("Shipping") || Configuration == TEXT("Test") ? TEXT("release") : TEXT("debug");

		bool Matches(const FJsonObject& Identity, const FString& Module) const
		{
			if (!MatchesRurealField(Identity, TEXT("configuration"), Configuration)
				|| !MatchesRurealField(Identity, TEXT("targetType"), Type))
			{
				return false;
			}
#if WITH_DEV_AUTOMATION_TESTS && WITH_EDITOR && PLATFORM_WINDOWS
			// 旧卸载夹具由一次性无代码项目手写两字段身份，不能将该例外扩展到正常投放。
			if (Identity.Values.Num() == 2 && Type == TEXT("Editor") && Configuration == TEXT("Development")
				&& Arch == TEXT("x86_64") && Module == TEXT("rureal_callback_unload_fixture")
				&& FParse::Param(FCommandLine::Get(), TEXT("RurealScriptModuleUnloadFixture"))
				&& FPaths::GetCleanFilename(FPaths::GetProjectFilePath()) == TEXT("RurealScriptModuleUnloadFixture.uproject"))
			{
				return true;
			}
#endif
			return MatchesRurealField(Identity, TEXT("platform"), Platform)
				&& MatchesRurealField(Identity, TEXT("arch"), Arch)
				&& MatchesRurealField(Identity, TEXT("targetName"), Name)
				&& MatchesRurealField(Identity, TEXT("targetTriple"), Triple)
				&& MatchesRurealField(Identity, TEXT("profile"), Profile)
				&& MatchesRurealField(Identity, TEXT("module"), Module);
		}
	};

	/** 只允许本目录下由 xtask 生成的库名。版本标签来自清单，不按时间找最近的库。 */
	bool MatchesRurealLibrary(const FJsonObject& Root, const FRsManifestEntry& Entry, const TSet<FString>& OtherTargetStems)
	{
		for (int32 Index = 0; Index < Entry.Name.Len(); ++Index)
		{
			const TCHAR C = Entry.Name[Index];
			if (!(C >= 'a' && C <= 'z') && !(C >= 'A' && C <= 'Z') && !(C >= '0' && C <= '9') && C != '_' && C != '-')
			{
				return false;
			}
		}
		const FString Crate = Entry.Name.Replace(TEXT("-"), TEXT("_"));
		const FString Stem = PLATFORM_WINDOWS ? Crate : FString(TEXT("lib")) + Crate;
		const FString Extension = FString(TEXT(".")) + FPlatformProcess::GetModuleExtension();
		if (Entry.Library.Equals(Stem + Extension, ESearchCase::CaseSensitive))
		{
			// 非版本库名由多个配置共用，无法确认最后一次覆盖者。
			return !OtherTargetStems.Contains(Crate);
		}
		FString Hash;
		if (!Root.TryGetStringField(TEXT("libraryHash"), Hash) || Hash.Len() != 71
			|| !Hash.StartsWith(TEXT("sha256:"), ESearchCase::CaseSensitive))
		{
			return false;
		}
		for (int32 Index = 7; Index < Hash.Len(); ++Index)
		{
			if (!FChar::IsHexDigit(Hash[Index]))
			{
				return false;
			}
		}
		return Entry.Library.Equals(Stem + TEXT("-") + Hash.Mid(7, 16) + Extension, ESearchCase::CaseSensitive);
	}
}

bool FRurealRuntimeHost::ScanManifests(const FString& Directory)
{
	Manifests.Reset();
	const FRsManifestTarget Target;
	if (Target.Triple.IsEmpty() || Target.Name.IsEmpty() || Target.Configuration == TEXT("Unknown")
		|| Target.Type == TEXT("Unknown") || Target.Type == TEXT("Program"))
	{
		UE_LOG(LogRureal, Error, TEXT("Unsupported Rureal runtime target: %s/%s %s %s %s."),
			*Target.Platform, *Target.Arch, *Target.Name, *Target.Type, *Target.Configuration);
		return false;
	}

	TArray<FString> ManifestFiles;
	const FString Wildcard = FPaths::Combine(Directory, FString::Printf(TEXT("*.%s"), RsPaths::GetManifestExtension()));
	IFileManager::Get().FindFiles(ManifestFiles, *Wildcard, true, false);
	const FString Suffix = FString::Printf(TEXT(".%s.%s.%s"), *Target.Configuration, *Target.Type, RsPaths::GetManifestExtension());
	TSet<FString> OtherTargetStems;
	// 在读 JSON 前排除其它配置、角色及无身份旧文件。旧文件不可在当前目标缺失时顶替它。
	ManifestFiles.RemoveAll([&](const FString& FileName)
	{
		if (FileName.EndsWith(Suffix, ESearchCase::CaseSensitive))
		{
			return false;
		}
		int32 Dot = INDEX_NONE;
		if (FileName.FindChar(TEXT('.'), Dot))
		{
			OtherTargetStems.Add(FileName.Left(Dot).Replace(TEXT("-"), TEXT("_")));
		}
		return true;
	});
	ManifestFiles.Sort();
	for (const FString& FileName : ManifestFiles)
	{
		const FString ManifestPath = FPaths::Combine(Directory, FileName);

		FString JsonText;
		if (!FFileHelper::LoadFileToString(JsonText, *ManifestPath))
		{
			UE_LOG(LogRureal, Error, TEXT("Failed to read Rureal manifest: %s"), *ManifestPath);
			continue;
		}

		TSharedPtr<FJsonObject> Root;
		const TSharedRef<TJsonReader<>> Reader = TJsonReaderFactory<>::Create(JsonText);
		if (!FJsonSerializer::Deserialize(Reader, Root) || !Root.IsValid())
		{
			UE_LOG(LogRureal, Error, TEXT("Malformed Rureal manifest (invalid JSON): %s"), *ManifestPath);
			continue;
		}

		double SchemaVersion = 0.0;
		if (!Root->HasTypedField<EJson::Number>(TEXT("schemaVersion"))
			|| !Root->TryGetNumberField(TEXT("schemaVersion"), SchemaVersion) || SchemaVersion != 2.0)
		{
			UE_LOG(LogRureal, Error, TEXT("Expected Rureal manifest schema 2; restage this target: %s"), *ManifestPath);
			continue;
		}

		FRsManifestEntry Entry;
		const TSharedPtr<FJsonObject>* Identity = nullptr;
		if (!Root->TryGetStringField(TEXT("name"), Entry.Name) || Entry.Name.IsEmpty()
			|| !FileName.Equals(Entry.Name + Suffix, ESearchCase::CaseSensitive)
			|| !Root->TryGetObjectField(TEXT("identity"), Identity) || !Identity || !Identity->IsValid()
			|| !Target.Matches(**Identity, Entry.Name))
		{
			UE_LOG(LogRureal, Error, TEXT("Invalid Rureal manifest identity; expected %s %s/%s %s/%s (%s): %s"),
				*Target.Name, *Target.Platform, *Target.Arch, *Target.Configuration, *Target.Type, *Target.Triple, *ManifestPath);
			continue;
		}

		if (!Root->TryGetStringField(TEXT("library"), Entry.Library) || !MatchesRurealLibrary(*Root, Entry, OtherTargetStems))
		{
			UE_LOG(LogRureal, Error, TEXT("Invalid or ambiguous Rureal library '%s' in %s; restage with --versioned."),
				*Entry.Library, *ManifestPath);
			continue;
		}

		double Priority = 0.0;
		if (Root->HasField(TEXT("priority"))
			&& (!Root->TryGetNumberField(TEXT("priority"), Priority)
				|| !FMath::IsFinite(Priority) || Priority < MIN_int32 || Priority > MAX_int32
				|| Priority != static_cast<int32>(Priority)))
		{
			UE_LOG(LogRureal, Error, TEXT("Invalid Rureal manifest 'priority': %s"), *ManifestPath);
			continue;
		}

		bool bUnloadable = true;
		if (Root->HasField(TEXT("unloadable")) && !Root->TryGetBoolField(TEXT("unloadable"), bUnloadable))
		{
			UE_LOG(LogRureal, Error, TEXT("Invalid Rureal manifest 'unloadable': %s"), *ManifestPath);
			continue;
		}

		Entry.Priority = static_cast<int32>(Priority);
		Entry.bUnloadable = bUnloadable;
		Entry.ManifestPath = ManifestPath;

		const TArray<TSharedPtr<FJsonValue>>* Dependencies = nullptr;
		if (Root->HasField(TEXT("dependencies")))
		{
			if (!Root->TryGetArrayField(TEXT("dependencies"), Dependencies) || Dependencies == nullptr)
			{
				UE_LOG(LogRureal, Error, TEXT("Invalid Rureal manifest 'dependencies': %s"), *ManifestPath);
				continue;
			}
			bool bValidDependencies = true;
			for (const TSharedPtr<FJsonValue>& Value : *Dependencies)
			{
				FString Dependency;
				if (!Value.IsValid() || Value->Type != EJson::String || !Value->TryGetString(Dependency) || Dependency.IsEmpty())
				{
					bValidDependencies = false;
					break;
				}
				Entry.Dependencies.AddUnique(Dependency);
			}
			if (!bValidDependencies)
			{
				UE_LOG(LogRureal, Error, TEXT("Invalid Rureal manifest dependency name: %s"), *ManifestPath);
				continue;
			}
		}

		Manifests.Add(MoveTemp(Entry));
	}
	return Manifests.Num() == ManifestFiles.Num();
}

bool FRurealRuntimeHost::AreDependenciesLoaded(
	const FRsManifestEntry& Manifest,
	const TSet<FString>& LoadedNames,
	FString& OutMissing)
{
	OutMissing.Reset();
	for (const FString& Dependency : Manifest.Dependencies)
	{
		if (!LoadedNames.Contains(Dependency))
		{
			OutMissing = Dependency;
			return false;
		}
	}
	return true;
}

void FRurealRuntimeHost::AppendRuntimeStatus(const FString& Text) const
{
	const FString Directory = FPaths::Combine(FPaths::ProjectSavedDir(), TEXT("Rureal"));
	IFileManager::Get().MakeDirectory(*Directory, true);
	const FString Path = FPaths::Combine(Directory, TEXT("Startup.txt"));
	if (!FFileHelper::SaveStringToFile(
		Text + LINE_TERMINATOR,
		*Path,
		FFileHelper::EEncodingOptions::ForceUTF8WithoutBOM,
		&IFileManager::Get(),
		FILEWRITE_Append))
	{
		UE_LOG(LogRureal, Warning, TEXT("Failed to append Rureal startup status: %s"), *Path);
	}
}

TArray<FRsManifestEntry> FRurealRuntimeHost::BuildLoadOrder() const
{
	const FString LoadOrderPath = FPaths::Combine(RuntimeRootDir, TEXT("RurealLoadOrder.json"));
	TArray<FRsManifestEntry> Ordered;
	if (TryReadLoadOrderFile(LoadOrderPath, Ordered))
	{
		UE_LOG(LogRureal, Log, TEXT("Rureal load order: using %s (%d module(s))."), *LoadOrderPath, Ordered.Num());
		return Ordered;
	}

	return SortManifestsByDependencies();
}

bool FRurealRuntimeHost::TryReadLoadOrderFile(const FString& FilePath, TArray<FRsManifestEntry>& OutOrder) const
{
	if (!FPaths::FileExists(FilePath))
	{
		return false;
	}

	FString JsonText;
	if (!FFileHelper::LoadFileToString(JsonText, *FilePath))
	{
		UE_LOG(LogRureal, Error, TEXT("Failed to read Rureal load order: %s"), *FilePath);
		return false;
	}

	TSharedPtr<FJsonObject> Root;
	const TSharedRef<TJsonReader<>> Reader = TJsonReaderFactory<>::Create(JsonText);
	if (!FJsonSerializer::Deserialize(Reader, Root) || !Root.IsValid())
	{
		UE_LOG(LogRureal, Error, TEXT("Malformed Rureal load order (invalid JSON): %s"), *FilePath);
		return false;
	}

	int32 SchemaVersion = 0;
	if (!Root->TryGetNumberField(TEXT("schemaVersion"), SchemaVersion) || SchemaVersion != 1)
	{
		UE_LOG(LogRureal, Error, TEXT("Unsupported Rureal load order schema in %s (expected 1, got %d)."), *FilePath, SchemaVersion);
		return false;
	}

	const TArray<TSharedPtr<FJsonValue>>* Modules = nullptr;
	if (!Root->TryGetArrayField(TEXT("modules"), Modules) || Modules == nullptr)
	{
		UE_LOG(LogRureal, Error, TEXT("Rureal load order has no modules array: %s"), *FilePath);
		return false;
	}

	// 每个平台目录只有一份可选顺序文件，可能仍属于前一次 Editor/Client/Server 投放。
	if (!MatchesRurealField(*Root, TEXT("platform"), RsPaths::GetRuntimePlatformName()) || Modules->Num() != Manifests.Num())
	{
		return false;
	}

	TMap<FString, const FRsManifestEntry*> ByName;
	for (const FRsManifestEntry& Manifest : Manifests)
	{
		if (ByName.Contains(Manifest.Name))
		{
			UE_LOG(LogRureal, Warning, TEXT("Duplicate Rureal manifest name '%s'; keeping the first entry."), *Manifest.Name);
			continue;
		}
		ByName.Add(Manifest.Name, &Manifest);
	}

	TSet<FString> Added;
	for (const TSharedPtr<FJsonValue>& Value : *Modules)
	{
		const TSharedPtr<FJsonObject>* ModuleObject = nullptr;
		if (!Value.IsValid() || !Value->TryGetObject(ModuleObject) || ModuleObject == nullptr || !ModuleObject->IsValid())
		{
			continue;
		}

		FString Name;
		if (!(*ModuleObject)->TryGetStringField(TEXT("name"), Name) || Name.IsEmpty())
		{
			continue;
		}

		const FRsManifestEntry* const* Found = ByName.Find(Name);
		if (Found == nullptr || Added.Contains(Name)
			|| !MatchesRurealField(**ModuleObject, TEXT("manifest"), FPaths::GetCleanFilename((*Found)->ManifestPath))
			|| !MatchesRurealField(**ModuleObject, TEXT("library"), (*Found)->Library))
		{
			UE_LOG(LogRureal, Verbose, TEXT("Ignoring stale Rureal load order for '%s': %s"), *Name, *FilePath);
			OutOrder.Reset();
			return false;
		}
		OutOrder.Add(**Found);
		Added.Add(Name);
	}

	if (OutOrder.Num() == 0)
	{
		UE_LOG(LogRureal, Warning, TEXT("Rureal load order did not match any manifest; falling back to dependencies."));
		return false;
	}

	if (Added.Num() != Manifests.Num())
	{
		UE_LOG(LogRureal, Warning,
			TEXT("Rureal load order covers %d/%d manifest(s); falling back to dependency order."),
			Added.Num(), Manifests.Num());
		OutOrder.Reset();
		return false;
	}

	TSet<FString> Scanned;
	for (const FRsManifestEntry& Manifest : OutOrder)
	{
		for (const FString& Dependency : Manifest.Dependencies)
		{
			if (!Scanned.Contains(Dependency))
			{
				UE_LOG(LogRureal, Warning,
					TEXT("Rureal load order places '%s' before dependency '%s'; falling back to dependency order."),
					*Manifest.Name, *Dependency);
				OutOrder.Reset();
				return false;
			}
		}
		Scanned.Add(Manifest.Name);
	}

	return true;
}

TArray<FRsManifestEntry> FRurealRuntimeHost::SortManifestsByDependencies() const
{
	TMap<FString, FRsManifestEntry> ByName;
	for (const FRsManifestEntry& Manifest : Manifests)
	{
		if (ByName.Contains(Manifest.Name))
		{
			UE_LOG(LogRureal, Warning, TEXT("Duplicate Rureal manifest name '%s'; keeping the first entry."), *Manifest.Name);
			continue;
		}
		ByName.Add(Manifest.Name, Manifest);
	}

	TArray<FRsManifestEntry> Pending;
	for (const TPair<FString, FRsManifestEntry>& Pair : ByName)
	{
		Pending.Add(Pair.Value);
	}
	Pending.Sort([](const FRsManifestEntry& A, const FRsManifestEntry& B)
	{
		if (A.Priority != B.Priority)
		{
			return A.Priority < B.Priority;
		}
		return A.Name < B.Name;
	});

	TArray<FRsManifestEntry> Ordered;
	TSet<FString> Loaded;
	TSet<FString> Broken;

	while (Pending.Num() > 0)
	{
		TArray<FRsManifestEntry> Ready;
		TArray<FRsManifestEntry> Deferred;
		for (const FRsManifestEntry& Manifest : Pending)
		{
			bool bBlocked = false;
			bool bBroken = false;
			for (const FString& Dependency : Manifest.Dependencies)
			{
				if (Loaded.Contains(Dependency))
				{
					continue;
				}
				if (Broken.Contains(Dependency))
				{
					bBroken = true;
					break;
				}
				if (!ByName.Contains(Dependency))
				{
					UE_LOG(LogRureal, Error, TEXT("Rureal module '%s' depends on missing module '%s'; skipping it."), *Manifest.Name, *Dependency);
					bBroken = true;
					break;
				}
				bBlocked = true;
			}

			if (bBroken)
			{
				Broken.Add(Manifest.Name);
				continue;
			}
			if (bBlocked)
			{
				Deferred.Add(Manifest);
			}
			else
			{
				Ready.Add(Manifest);
			}
		}

		if (Ready.Num() == 0)
		{
			if (Deferred.Num() > 0)
			{
				TArray<FString> Names;
				for (const FRsManifestEntry& Manifest : Deferred)
				{
					Names.Add(Manifest.Name);
				}
				UE_LOG(LogRureal, Error, TEXT("Rureal module dependency cycle or unresolved dependency: %s; skipping them."), *FString::Join(Names, TEXT(", ")));
			}
			break;
		}

		Ready.Sort([](const FRsManifestEntry& A, const FRsManifestEntry& B)
		{
			if (A.Priority != B.Priority)
			{
				return A.Priority < B.Priority;
			}
			return A.Name < B.Name;
		});
		for (const FRsManifestEntry& Manifest : Ready)
		{
			Ordered.Add(Manifest);
			Loaded.Add(Manifest.Name);
		}
		Pending = MoveTemp(Deferred);
	}

	return Ordered;
}

bool FRurealRuntimeHost::LoadModule(const FRsManifestEntry& Manifest)
{
	if (!Rureal::Interop::IsHostTableReadyForEntry(HostTable))
	{
		UE_LOG(LogRureal, Error, TEXT("Rureal module '%s' skipped: host table is not ready for entry."), *Manifest.Name);
		return false;
	}

	for (const FString& Dependency : Manifest.Dependencies)
	{
		if (!LoadedModules.ContainsByPredicate([&Dependency](const FRsLoadedModule& Module)
			{ return Module.Name == Dependency; }))
		{
			UE_LOG(LogRureal, Error, TEXT("Rureal module '%s' skipped: dependency '%s' did not load."),
				*Manifest.Name, *Dependency);
			return false;
		}
	}

	const FString Directory = FPaths::GetPath(Manifest.ManifestPath);
	const FString LibraryPath = FPaths::ConvertRelativePathToFull(FPaths::Combine(Directory, Manifest.Library));

	const auto FindOwner = [this](auto Matches) -> const FRsLoadedModule*
	{
		if (const FRsLoadedModule* Owner = LoadedModules.FindByPredicate(Matches))
		{
			return Owner;
		}
		return FailedModules.FindByPredicate(Matches);
	};
	const auto LogDuplicate = [&Manifest, &LibraryPath](const FRsLoadedModule& Owner)
	{
		UE_LOG(LogRureal, Error, TEXT("Rureal module '%s' skipped: %s is already held by module '%s' (%s)."),
			*Manifest.Name, *LibraryPath, *Owner.Name, *Owner.LibraryPath);
	};
	if (const FRsLoadedModule* Owner = FindOwner([&LibraryPath](const FRsLoadedModule& Module)
		{ return Module.Handle != nullptr && FPaths::IsSamePath(Module.LibraryPath, LibraryPath); }))
	{
		LogDuplicate(*Owner);
		return false;
	}

	if (!FPaths::FileExists(LibraryPath))
	{
		UE_LOG(LogRureal, Error, TEXT("Rureal module '%s': library not found: %s"), *Manifest.Name, *LibraryPath);
		return false;
	}

#if PLATFORM_WINDOWS
	// A successful load owns one reference even if Windows reuses an existing image.
	// Search the DLL's directory and the Windows default directories, not CWD or PATH.
	// DLL_LOAD_DIR requires a native Windows path for dependency resolution.
	FString NativeLibraryPath = LibraryPath;
	NativeLibraryPath.ReplaceInline(TEXT("/"), TEXT("\\"));
	void* Handle = ::LoadLibraryExW(*NativeLibraryPath, nullptr,
		LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_DEFAULT_DIRS);
#else
	void* Handle = FPlatformProcess::GetDllHandle(*LibraryPath);
#endif
	if (Handle == nullptr)
	{
#if PLATFORM_WINDOWS
		const uint32 LoadError = ::GetLastError();
		UE_LOG(LogRureal, Error, TEXT("Rureal module '%s': failed to load library %s (Windows error %u)"),
			*Manifest.Name, *LibraryPath, LoadError);
#else
		UE_LOG(LogRureal, Error, TEXT("Rureal module '%s': failed to load library %s"), *Manifest.Name, *LibraryPath);
#endif
		return false;
	}

	// Paths need not compare equal for the platform loader to reuse an image.
	if (const FRsLoadedModule* Owner = FindOwner([Handle](const FRsLoadedModule& Module)
		{ return Module.Handle == Handle; }))
	{
		LogDuplicate(*Owner);
		FPlatformProcess::FreeDllHandle(Handle);
		return false;
	}

	using Rureal::Interop::EModuleExportPhase;
	Rureal::Interop::FRsModuleExports Exports;
	const auto LookupExport = [Handle](const TCHAR* Symbol)
	{
		return FPlatformProcess::GetDllExport(Handle, Symbol);
	};
	const auto RejectMissingExport = [&](const TCHAR* Symbol)
	{
		UE_LOG(LogRureal, Error, TEXT("Rureal module '%s': missing export '%s' in %s; rebuild and restage against this Rureal host."),
			*Manifest.Name, Symbol, *LibraryPath);
		FPlatformProcess::FreeDllHandle(Handle);
		return false;
	};
	if (const TCHAR* Missing = Exports.Resolve<EModuleExportPhase::Probe>(LookupExport))
	{
		return RejectMissingExport(Missing);
	}

	const int32 LibraryAbi = Exports.AbiVersion();
	if (LibraryAbi != Rureal::Interop::AbiVersion)
	{
		UE_LOG(LogRureal, Error, TEXT("Rureal module '%s': ABI mismatch (host %d, library %d); refusing to load %s. Rebuild and restage against this Rureal host."),
			*Manifest.Name, Rureal::Interop::AbiVersion, LibraryAbi, *LibraryPath);
		FPlatformProcess::FreeDllHandle(Handle);
		return false;
	}

	const Rureal::Internal::FRsFingerprintVerification FingerprintVerification =
		Rureal::Internal::VerifyLoadedModuleGeneratedAbiFingerprint(Handle, Manifest.Name, LibraryPath);
	Rureal::Internal::ReportGeneratedAbiFingerprintVerification(Manifest.Name, LibraryPath, FingerprintVerification);
	if (!FingerprintVerification.IsAccepted())
	{
		FPlatformProcess::FreeDllHandle(Handle);
		return false;
	}

	if (const TCHAR* Missing = Exports.Resolve<EModuleExportPhase::BeforeEntry>(LookupExport))
	{
		return RejectMissingExport(Missing);
	}

	const uint64 TaskToken = Exports.ModuleToken != nullptr ? Exports.ModuleToken() : 0;
	uint64 EntryId = 0;
	Rureal::Internal::FRsHandleRegistry& HandleRegistry = Rureal::Internal::GetRsHandleRegistry(this);
	HandleRegistry.BeginModule(Manifest.Name);
	const int32 EntryResult = RunModuleEntry([&] { return Exports.Entry(&HostTable); }, Exports.Shutdown, &EntryId, TaskToken);
	HandleRegistry.EndModule();
	if (EntryResult != static_cast<int32>(Rureal::Interop::EResult::Ok))
	{
		HandleRegistry.RemoveModule(Manifest.Name, /*bBumpEpoch=*/false);
		Rureal::Script::ResetScriptPropertyCache();
		// Failed entry rollback/shutdown has completed; release only this module's arena.
		Rureal::Interop::ValueCodec::RustBridge::ResetModule(this, TaskToken, EntryId);
		UE_LOG(LogRureal, Error, TEXT("Rureal module '%s': entry failed (%d: %s); keeping %s resident until process exit."),
			*Manifest.Name, EntryResult, ResultToString(EntryResult), *LibraryPath);
		FRsLoadedModule& Failed = FailedModules.AddDefaulted_GetRef();
		Failed.Name = Manifest.Name;
		Failed.LibraryPath = LibraryPath;
		Failed.Handle = Handle;
		Failed.TaskToken = TaskToken;
		Failed.bUnloadable = false;
		return false;
	}

	// After-entry exports are optional, so resolution cannot fail; the call assigns
	// their fields and returns null by contract.
	(void)Exports.Resolve<EModuleExportPhase::AfterEntry>(LookupExport);
	FRsLoadedModule Module;
	Module.Name = Manifest.Name;
	Module.LibraryPath = LibraryPath;
	Module.Handle = Handle;
	Module.EntryId = EntryId;
	Module.TaskToken = TaskToken;
	Module.bUnloadable = Manifest.bUnloadable;
	Module.Shutdown = Exports.Shutdown;
	Module.SelfTestPanic = Exports.SelfTestPanic;
	Module.SelfTest = Exports.SelfTest;
	Module.ActiveCalls = Exports.ActiveCalls;

	LoadedModules.Add(MoveTemp(Module));
	UE_LOG(LogRureal, Log, TEXT("Rureal module loaded: %s (%s)."), *Manifest.Name, *LibraryPath);
	return true;
}

void FRurealRuntimeHost::RegisterInstanceDeletionCallback(FRsInstanceTable::FOnObjectDeletedFn Callback)
{
	if (IsInGameThread() && EntryReflection != nullptr && ActiveListenerEntryId != 0)
	{
		InstanceTable.RegisterDeletionCallback(Callback, ActiveListenerEntryId);
		return;
	}

	UE_LOG(LogRureal, Warning,
		TEXT("Instance deletion callback registration ignored outside an active module entry (entry %llu, game thread %d)."),
		ActiveListenerEntryId, IsInGameThread() ? 1 : 0);
}

void FRurealRuntimeHost::UnregisterInstanceDeletionCallback(FRsInstanceTable::FOnObjectDeletedFn Callback)
{
	if (IsInGameThread() && ActiveListenerEntryId != 0)
	{
		InstanceTable.UnregisterDeletionCallback(Callback, ActiveListenerEntryId);
	}
}

int32 FRurealRuntimeHost::RunModuleEntry(
	TFunctionRef<int32()> Entry, Rureal::Interop::FShutdownFn Shutdown, uint64* OutEntryId, uint64 TaskToken)
{
	check(IsInGameThread() && EntryReflection == nullptr && !bRollingBackEntry && ActiveListenerEntryId == 0);
	TGuardValue<bool> Transition(bLifecycleTransition, true);
	const uint64 EntryId = ++LastEntryId;
	if (OutEntryId != nullptr)
	{
		*OutEntryId = EntryId;
	}
	Rureal::Interop::ValueCodec::RustBridge::BeginModuleScope(this, TaskToken, EntryId);
	ON_SCOPE_EXIT
	{
		Rureal::Interop::ValueCodec::RustBridge::EndModuleScope(this);
	};
	TSet<FRsCompiledScriptClass*> PreviousRegistrations;
	for (const auto& Pair : CompiledClasses)
	{
		PreviousRegistrations.Add(Pair.Value);
	}
	const int32 PendingClassStart = PendingScriptClasses.Num();
	const int32 ExtensionStart = ScriptExtensions.Num();
	FEntryReflection Reflection;
	Reflection.PreviousInterfaceProperties = InterfaceProperties;

	FRsAsyncTaskTracker::FEntryScope TaskScope(FRsAsyncTaskTracker::Get());
	int32 Result;
	{
		TGuardValue<uint64> ListenerScope(ActiveListenerEntryId, EntryId);
		TGuardValue<FEntryReflection*> Scope(EntryReflection, &Reflection);
		Result = Entry();
	}
	if (Result == static_cast<int32>(Rureal::Interop::EResult::Ok))
	{
		TaskScope.EndCapture();
		PublishEntryReflection(Reflection);
		TaskScope.Commit();
		return Result;
	}

	TGuardValue<bool> Rollback(bRollingBackEntry, true);
	InstanceTable.RemoveEntryDeletionCallbacks(EntryId);
	TaskScope.Cancel();
	if (TaskToken != 0)
	{
		// Worker-thread submissions cannot be staged on the entry stack; they carry
		// the module token so a failed entry only cancels this module's queued work.
		const int32 Canceled = FRsAsyncTaskTracker::Get().CancelQueuedTasksForToken(TaskToken);
		const int32 Running = FRsAsyncTaskTracker::Get().CountStartedTasksForToken(TaskToken);
		if (Canceled > 0 || Running > 0)
		{
			UE_LOG(LogRureal, Warning,
				TEXT("Failed entry canceled %d queued task(s); %d already-running task(s) from this module cannot be revoked."),
				Canceled, Running);
		}
	}
	TArray<FPendingScriptClass> DiscardedClasses = DetachPendingScriptClasses(PendingClassStart);
	ScriptExtensions.SetNum(ExtensionStart);
	RollbackModuleScriptClasses(PreviousRegistrations);
	RollbackEntryReflection(Reflection);
	// Return descriptor ownership only after queue and reflection rollback, and
	// while the failed DLL is still resident and its shutdown hook has not run.
	ReleasePendingScriptClasses(MoveTemp(DiscardedClasses));
	// Staged tasks and this module's queued token-tagged work are gone. This is
	// not a drain: other callbacks can still reach the failed DLL, which stays
	// resident.
	if (Shutdown != nullptr)
	{
		TGuardValue<uint64> ListenerScope(ActiveListenerEntryId, EntryId);
		Shutdown();
	}
	if (TaskToken != 0)
	{
		// Destruction callbacks may schedule more work for this module.
		FRsAsyncTaskTracker::Get().CancelQueuedTasksForToken(TaskToken);
	}
	check(PendingScriptClasses.Num() == PendingClassStart);
	return Result;
}

void FRurealRuntimeHost::UnloadModule(FRsLoadedModule& Module)
{
	if (Module.Shutdown != nullptr)
	{
		TGuardValue<uint64> ListenerScope(ActiveListenerEntryId, Module.EntryId);
		Rureal::Interop::ValueCodec::RustBridge::BeginModuleScope(this, Module.TaskToken, Module.EntryId);
		ON_SCOPE_EXIT
		{
			Rureal::Interop::ValueCodec::RustBridge::EndModuleScope(this);
		};
		Module.Shutdown();
		Module.Shutdown = nullptr;
	}
	InstanceTable.RemoveEntryDeletionCallbacks(Module.EntryId);
	Rureal::Internal::GetRsHandleRegistry(this).RemoveModule(Module.Name, /*bBumpEpoch=*/false);
	Rureal::Script::ResetScriptPropertyCache();
	// Release only this module's composed codec arena after shutdown and before DLL free.
	Rureal::Interop::ValueCodec::RustBridge::ResetModule(this, Module.TaskToken, Module.EntryId);

	if (Module.Handle != nullptr)
	{
		FPlatformProcess::FreeDllHandle(Module.Handle);
		Module.Handle = nullptr;
	}
}

void FRurealRuntimeHost::BuildHostTable()
{
	EngineVersionSource = FEngineVersion::Current().ToString();
	ProjectDirSource = FPaths::ConvertRelativePathToFull(FPaths::ProjectDir());
	EngineVersionUtf8 = MakeUnique<FTCHARToUTF8>(*EngineVersionSource);
	ProjectDirUtf8 = MakeUnique<FTCHARToUTF8>(*ProjectDirSource);

	HostTable.AbiVersion = Rureal::Interop::AbiVersion;
	HostTable.Size = Rureal::Interop::HostTableSize;
	HostTable.EngineVersion = EngineVersionUtf8->Get();
	HostTable.ProjectDir = ProjectDirUtf8->Get();
	HostTable.Log = &HostLogCallback;
	HostTable.ReportError = &HostErrorCallback;
	HostTable.GetBoundFunction = &FRsBindsRegistry::GetBoundFunction;
}

int32 FRurealRuntimeHost::RunSelfTestOnAllModules(uint32 Op, uint64 Arg)
{
	int32 Failures = 0;

	for (FRsLoadedModule& Module : LoadedModules)
	{
		if (Module.SelfTest == nullptr)
		{
			UE_LOG(LogRureal, Warning, TEXT("Self-test: module '%s' exports no rureal_self_test."), *Module.Name);
			++Failures;
			continue;
		}

		const int32 Result = Module.SelfTest(Op, Arg);
		UE_LOG(LogRureal, Log, TEXT("Self-test: op %u on module '%s' returned %d."), Op, *Module.Name, Result);

		if (Result != 0)
		{
			++Failures;
		}
	}

	return Failures;
}

void FRurealRuntimeHost::RunGcSelfTest()
{
	// UE5 中纯 UObject 是抽象类；UDataTable 是一个廉价且具体的临时持有者。
	UObject* TestObject = ::NewObject<UDataTable>(GetTransientPackage(), NAME_None, RF_Transient);
	const uint64 ObjectId = ReferencePool.RegisterObject(TestObject);
	UE_LOG(LogRureal, Log, TEXT("GC self-test: created '%s' (id %llu)."), *TestObject->GetName(), ObjectId);

	const int32 AcquireFailures = RunSelfTestOnAllModules(Rureal::Interop::SelfTest::GcAcquire, ObjectId);
	for (int32 Round = 0; Round < 3; ++Round)
	{
		RsCollectGarbageNow();
	}
	const bool bAliveAfterAcquire = ReferencePool.HasEntry(ObjectId) && ReferencePool.IsObjectValid(ObjectId);

	const int32 ReleaseFailures = RunSelfTestOnAllModules(Rureal::Interop::SelfTest::GcRelease, 0);
	UE_LOG(LogRureal, Log, TEXT("GC self-test: strong count after release: %d."), ReferencePool.GetStrongCount(ObjectId));
	for (int32 Round = 0; Round < 3; ++Round)
	{
		RsCollectGarbageNow();
		UE_LOG(LogRureal, Verbose, TEXT("GC self-test: after round %d entry present: %s."), Round, ReferencePool.HasEntry(ObjectId) ? TEXT("yes") : TEXT("no"));
	}
	const bool bCollectedAfterRelease = !ReferencePool.HasEntry(ObjectId);

	const bool bPassed = AcquireFailures == 0 && bAliveAfterAcquire && ReleaseFailures == 0 && bCollectedAfterRelease;
	if (bPassed)
	{
		UE_LOG(LogRureal, Log, TEXT("GC self-test PASSED (acquire failures: %d, alive after acquire: %s, release failures: %d, collected after release: %s)."),
			AcquireFailures, bAliveAfterAcquire ? TEXT("yes") : TEXT("no"), ReleaseFailures, bCollectedAfterRelease ? TEXT("yes") : TEXT("no"));
	}
	else
	{
		UE_LOG(LogRureal, Error, TEXT("GC self-test FAILED (acquire failures: %d, alive after acquire: %s, release failures: %d, collected after release: %s)."),
			AcquireFailures, bAliveAfterAcquire ? TEXT("yes") : TEXT("no"), ReleaseFailures, bCollectedAfterRelease ? TEXT("yes") : TEXT("no"));
	}
}

void FRurealRuntimeHost::RunReentrancySelfTest()
{
	int32 Failures = 0;
	int32 ModulesTested = 0;

	for (FRsLoadedModule& Module : LoadedModules)
	{
		// 每个模块独立创建对象：自检会在调用中途销毁它，不能跨模块复用同一个 id。
		UObject* TestObject = ::NewObject<UDataTable>(GetTransientPackage(), NAME_None, RF_Transient);
		const uint64 ObjectId = ReferencePool.RegisterObject(TestObject);
		UE_LOG(LogRureal, Log, TEXT("Reentrancy self-test: module '%s' created '%s' (id %llu)."),
			*Module.Name, *TestObject->GetName(), ObjectId);

		if (Module.SelfTest == nullptr)
		{
			UE_LOG(LogRureal, Warning, TEXT("Reentrancy self-test: module '%s' exports no rureal_self_test."), *Module.Name);
			++Failures;
			continue;
		}

		++ModulesTested;
		const int32 Result = Module.SelfTest(Rureal::Interop::SelfTest::Reentrancy, ObjectId);
		UE_LOG(LogRureal, Log, TEXT("Reentrancy self-test: module '%s' returned %d."), *Module.Name, Result);
		if (Result != 0)
		{
			++Failures;
		}

		RsCollectGarbageNow();
	}

	const bool bPassed = Failures == 0 && ModulesTested > 0;
	if (bPassed)
	{
		UE_LOG(LogRureal, Log, TEXT("Reentrancy self-test PASSED (modules: %d, failures: %d)."), ModulesTested, Failures);
	}
	else
	{
		UE_LOG(LogRureal, Error, TEXT("Reentrancy self-test FAILED (modules: %d, failures: %d)."), ModulesTested, Failures);
	}
}

void FRurealRuntimeHost::RunStringSelfTest()
{
	const int32 Failures = RunSelfTestOnAllModules(Rureal::Interop::SelfTest::Strings, 0);
	if (Failures == 0)
	{
		UE_LOG(LogRureal, Log, TEXT("String self-test PASSED."));
	}
	else
	{
		UE_LOG(LogRureal, Error, TEXT("String self-test FAILED (failures: %d)."), Failures);
	}
}

void FRurealRuntimeHost::RunEngineCallSelfTest()
{
	const int32 Failures = RunSelfTestOnAllModules(Rureal::Interop::SelfTest::EngineCalls, 0);
	if (Failures == 0)
	{
		UE_LOG(LogRureal, Log, TEXT("Engine call self-test PASSED."));
	}
	else
	{
		UE_LOG(LogRureal, Error, TEXT("Engine call self-test FAILED (failures: %d)."), Failures);
	}
}

int32 FRurealRuntimeHost::GetTotalActiveCalls() const
{
	int32 Total = 0;
	for (const FRsLoadedModule& Module : LoadedModules)
	{
		if (Module.ActiveCalls != nullptr)
		{
			Total += static_cast<int32>(Module.ActiveCalls());
		}
	}
	return Total;
}

int32 FRurealRuntimeHost::GetNumLiveScriptInstances() const
{
	int32 Count = 0;
	for (const TPair<uint64, TWeakObjectPtr<UObject>>& Pair : ScriptObjects)
	{
		const UObject* Object = Pair.Value.Get();
		if (Object != nullptr && !Object->HasAnyFlags(RF_ClassDefaultObject | RF_ArchetypeObject))
		{
			++Count;
		}
	}
	return Count;
}

TArray<FString> FRurealRuntimeHost::GetLiveScriptInstanceNames(int32 MaxCount) const
{
	TArray<FString> Names;
	for (const TPair<uint64, TWeakObjectPtr<UObject>>& Pair : ScriptObjects)
	{
		const UObject* Object = Pair.Value.Get();
		if (Object == nullptr || Object->HasAnyFlags(RF_ClassDefaultObject | RF_ArchetypeObject))
		{
			continue;
		}
		Names.Add(FString::Printf(TEXT("%s (%s)"), *Object->GetName(), *GetNameSafe(Object->GetClass())));
	}
	Names.Sort();
	if (MaxCount > 0 && Names.Num() > MaxCount)
	{
		Names.SetNum(MaxCount);
		Names.Add(TEXT("..."));
	}
	return Names;
}

TArray<FString> FRurealRuntimeHost::GetNonUnloadableModules() const
{
	TArray<FString> Modules;
	for (const FRsLoadedModule& Module : LoadedModules)
	{
		if (!Module.bUnloadable)
		{
			Modules.Add(Module.Name);
		}
	}
	for (const FRsLoadedModule& Module : FailedModules)
	{
		Modules.Add(Module.Name);
	}
	return Modules;
}


	int32 FRurealRuntimeHost::GetFunctionInvokeCount(const FName& ClassName, const FName& FunctionName) const
	{
		URsClass* const* Found = ScriptClasses.Find(ClassName);
		if (Found == nullptr || *Found == nullptr)
		{
			return 0;
		}

		FRsCompiledScriptClass* const* Compiled = CompiledClasses.Find(*Found);
		if (Compiled == nullptr || *Compiled == nullptr)
		{
			return 0;
		}

		for (const FRsRustFunctionBinding* Binding : (*Compiled)->FunctionBindings)
		{
			if (Binding != nullptr && Binding->FunctionName == FunctionName)
			{
				return Binding->InvokeCount;
			}
		}

		return 0;
	}

	UObject* FRurealRuntimeHost::FindScriptObject(uint64 ObjectId) const
	{
		if (!IsInGameThread())
		{
			return nullptr;
		}
		const TWeakObjectPtr<UObject>* Found = ScriptObjects.Find(ObjectId);
		return Found != nullptr ? Found->Get() : nullptr;
	}

	UObject* FRurealRuntimeHost::ResolveObjectId(uint64 ObjectId) const
	{
		if (!IsInGameThread())
		{
			return nullptr;
		}
		const auto IsLive = [](UObject* Object)
	{
		return Object != nullptr && IsValid(Object) && !Object->IsUnreachable()
			&& !Object->HasAnyFlags(RF_BeginDestroyed | RF_FinishDestroyed)
			&& (Object->GetClass() == nullptr
				|| (Object->GetClass()->ClassFlags & CLASS_NewerVersionExists) == 0);
	};

	if (UObject* ScriptObject = FindScriptObject(ObjectId))
	{
		return IsLive(ScriptObject) ? ScriptObject : nullptr;
	}

	if (UObject* PooledObject = ReferencePool.FindObject(ObjectId))
	{
		return IsLive(PooledObject) ? PooledObject : nullptr;
	}

	int32 Index = 0;
	int32 Serial = 0;
	if (!Rureal::Interop::DecodeObjectId(ObjectId, Index, Serial)
		|| Index <= 0 || Index >= GUObjectArray.GetObjectArrayNum())
	{
		return nullptr;
	}

#if defined(UE_OBJECT_ARRAY_VALIDATION) && UE_OBJECT_ARRAY_VALIDATION
	if (!GUObjectArray.IsValidIndex(Index))
	{
		return nullptr;
	}
#endif

	const FUObjectItem* Item = GUObjectArray.IndexToObject(Index);
	if (Item == nullptr)
	{
		return nullptr;
	}

	// 序列号为 0 表示旧格式或未分配序列号的条目；非零时必须精确匹配，
	// 否则槽位复用后旧 id 会解析成另一个对象。
	if (Serial != 0 && Item->GetSerialNumber() != Serial)
	{
		return nullptr;
	}

	UObject* Object = static_cast<UObject*>(Item->GetObject());
	return IsLive(Object) ? Object : nullptr;
}

void FRsScriptInstanceTracker::TrackObject(const UObjectBase* Object, uint64 ObjectId)
{
	if (Object == nullptr || ObjectId == 0)
	{
		return;
	}
	TrackedIds.Track(Object, static_cast<int32>(static_cast<uint32>(ObjectId)), ObjectId);
}

void FRsScriptInstanceTracker::NotifyUObjectDeleted(const UObjectBase* Object, int32 Index)
{
	uint64 ObjectId = TrackedIds.Take(Object, Index);
	if (ObjectId == 0)
	{
		// UE 5.8 在通知删除监听器前清零槽位序列号；未跟踪对象仅保留存活槽位回退路径。
		const FUObjectItem* Item = Index > 0 ? GUObjectArray.IndexToObject(Index) : nullptr;
		const int32 Serial = Item != nullptr ? Item->GetSerialNumber() : 0;
		if (Serial == 0)
		{
			return;
		}
		if (const UObjectBase* Occupant = Item->GetObject(); Occupant != nullptr && Occupant != Object)
		{
			return;
		}
		ObjectId = (static_cast<uint64>(static_cast<uint32>(Serial)) << 32) | static_cast<uint32>(Index);
	}
	if (!IsInGameThread())
	{
		PendingDeletions.Enqueue(ObjectId);
		return;
	}
	Host.OnScriptInstanceDeleted(ObjectId);
}

void FRsScriptInstanceTracker::DrainDeletions()
{
	if (!IsInGameThread())
	{
		return;
	}
	uint64 ObjectId;
	while (PendingDeletions.Dequeue(ObjectId))
	{
		Host.OnScriptInstanceDeleted(ObjectId);
	}
	Host.GetInstanceTable().DrainDeletions();
	Host.GetReferencePool().DrainDeletions();
}

void FRsScriptInstanceTracker::OnUObjectArrayShutdown()
{
	GUObjectArray.RemoveUObjectDeleteListener(this);
	TrackedIds.Reset();
}

#include "Runtime/RsRuntimeHost.h"

#include "Internal/RsRuntimeAccess.h"
#include "Internal/RsRuntimeInternal.h"
#include "Rureal.h"
#include "Runtime/RsObjectId.h"
#include "RsBindsRegistry.h"
#include "RsPaths.h"
#include "RsToolchain.h"

#include "Dom/JsonObject.h"
#include "Engine/DataTable.h"
#include "HAL/FileManager.h"
#include "HAL/PlatformProcess.h"
#include "HAL/PlatformTime.h"
#include "Misc/CoreDelegates.h"
#include "Misc/EngineVersion.h"
#include "Misc/FileHelper.h"
#include "Misc/Paths.h"
#include "Serialization/JsonReader.h"
#include "Serialization/JsonSerializer.h"
#include "UObject/Object.h"
#include "UObject/ObjectMacros.h"
#include "UObject/UObjectArray.h"
#include "UObject/UObjectGlobals.h"

using Rureal::Internal::HostErrorCallback;
using Rureal::Internal::HostLogCallback;
using Rureal::Internal::ResultToString;

void FRurealRuntimeHost::Initialize()
{
	Rureal::Interop::ResetTaskTracker();

	RuntimeRootDir = RsPaths::GetRuntimeRootDir();
	BuildHostTable();

	ReferencePool.Initialize();
	InstanceTable.Initialize();

	ScriptInstanceTracker = MakeUnique<FRsScriptInstanceTracker>(*this);
	GUObjectArray.AddUObjectDeleteListener(ScriptInstanceTracker.Get());

	bEngineReady = GIsRunning;
	EngineInitHandle = FCoreDelegates::GetOnPostEngineInit().AddRaw(this, &FRurealRuntimeHost::HandlePostEngineInit);

	const FRsToolchainStatus& Toolchain = RsToolchain::Detect();
	if (!Toolchain.bCargoFound)
	{
		UE_LOG(LogRureal, Warning,
			TEXT("Rust toolchain not detected (cargo). Build Rust modules with `cargo xtask stage` from Plugins/Rureal/Rust."));
	}

	if (!FPaths::DirectoryExists(RuntimeRootDir))
	{
		UE_LOG(LogRureal, Log, TEXT("Rust runtime directory not found: %s. No Rust modules will be loaded."), *RuntimeRootDir);
		return;
	}

	ScanManifests(RuntimeRootDir);

	const TArray<FRsManifestEntry> LoadOrder = BuildLoadOrder();
	TSet<FString> SeenNames;
	for (const FRsManifestEntry& Manifest : LoadOrder)
	{
		if (SeenNames.Contains(Manifest.Name))
		{
			UE_LOG(LogRureal, Warning, TEXT("Duplicate Rureal module '%s' (%s); skipping."), *Manifest.Name, *Manifest.ManifestPath);
			continue;
		}

		SeenNames.Add(Manifest.Name);
		LoadModule(Manifest);
	}

	UE_LOG(LogRureal, Log, TEXT("Rureal runtime initialized: %d module(s) loaded from %s."), LoadedModules.Num(), *RuntimeRootDir);

	if (bEngineReady)
	{
		ProcessPendingScriptClasses();
	}
}

void FRurealRuntimeHost::Shutdown()
{
	// 先停止脚本任务与计时器，再销毁脚本实例；否则后台任务可能在实例销毁后
	// 继续访问已经失效的存储，或在库卸载后调用脚本代码。
	if (!Rureal::Interop::PrepareForModuleUnload(5.0))
	{
		UE_LOG(LogRureal, Error, TEXT("Rureal shutdown: script background tasks did not drain; unloading anyway."));
	}

	// 在所属库仍处于已加载状态时销毁脚本部分。
	for (TPair<uint64, FRsCompiledScriptClass*>& Pair : ScriptInstances)
	{
		if (Pair.Value != nullptr && Pair.Value->Descriptor != nullptr && Pair.Value->Descriptor->DestroyInstance != nullptr)
		{
			Pair.Value->Descriptor->DestroyInstance(Pair.Key);
		}
	}
	ScriptInstances.Reset();
	ScriptObjects.Reset();

	ShutdownScriptClasses();
	ScriptExtensions.Reset();

	for (int32 Index = LoadedModules.Num() - 1; Index >= 0; --Index)
	{
		UE_LOG(LogRureal, Log, TEXT("Unloading Rureal module: %s"), *LoadedModules[Index].Name);
		UnloadModule(LoadedModules[Index]);
	}

	LoadedModules.Reset();
	Manifests.Reset();

	if (ScriptInstanceTracker.IsValid())
	{
		GUObjectArray.RemoveUObjectDeleteListener(ScriptInstanceTracker.Get());
		ScriptInstanceTracker.Reset();
	}

	FCoreDelegates::GetOnPostEngineInit().Remove(EngineInitHandle);
	PendingScriptClasses.Reset();

	InstanceTable.Shutdown();
	ReferencePool.Shutdown();

	UE_LOG(LogRureal, Log, TEXT("Rureal runtime shut down."));
}

bool FRurealRuntimeHost::ReloadModules()
{
	const int32 LiveInstances = GetNumLiveScriptInstances();
	if (LiveInstances > 0)
	{
		UE_LOG(LogRureal, Warning, TEXT("Rureal reload refused: %d live script instance(s) are still alive."), LiveInstances);
		return false;
	}

	TArray<FString> LockedModules = GetNonUnloadableModules();
	if (LockedModules.Num() > 0)
	{
		UE_LOG(LogRureal, Warning, TEXT("Rureal reload refused: non-unloadable module(s): %s"), *FString::Join(LockedModules, TEXT(", ")));
		return false;
	}

	if (!Rureal::Interop::PrepareForModuleUnload(5.0))
	{
		UE_LOG(LogRureal, Error, TEXT("Rureal reload refused: script tasks did not drain or unload was requested from inside a game-thread task."));
		Rureal::Interop::ResetTaskTracker();
		return false;
	}

	// 保持现有类对象存活，使蓝图的父类引用继续有效。
	// CompileScriptClass 会在重建前先清除它们生成的字段。
	PrepareForHotReload();
	Shutdown();
	Initialize();
	FinalizeHotReload();
	return true;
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
	const FRsToolchainStatus& Toolchain = RsToolchain::Detect();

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

	for (const Rureal::Interop::FRsScriptExtension& Extension : ScriptExtensions)
	{
		UE_LOG(LogRureal, Log, TEXT("  extension scope=%u kind=%u owner=%s data=%d byte(s)"),
			Extension.Scope,
			Extension.Kind,
			Extension.OwnerPath != nullptr ? UTF8_TO_TCHAR(Extension.OwnerPath) : TEXT("<null>"),
			Extension.DataSize);

		if (Extension.Scope == static_cast<uint32>(Rureal::Interop::EScriptExtensionScope::Module)
			&& Extension.Kind == Rureal::Interop::ScriptExtensionKinds::ModuleInfo
			&& Extension.DataSize >= static_cast<int32>(sizeof(Rureal::Interop::FRsModuleInfoExtension)))
		{
			const Rureal::Interop::FRsModuleInfoExtension* Info = static_cast<const Rureal::Interop::FRsModuleInfoExtension*>(Extension.Data);
			if (Info != nullptr && Info->ModuleName != nullptr)
			{
				UE_LOG(LogRureal, Log, TEXT("    module info: %s version %s"),
					UTF8_TO_TCHAR(Info->ModuleName),
					Info->ModuleVersion != nullptr ? UTF8_TO_TCHAR(Info->ModuleVersion) : TEXT("<unknown>"));
			}
		}
	}
}

void FRurealRuntimeHost::ScanManifests(const FString& Directory)
{
	TArray<FString> ManifestFiles;
	const FString Wildcard = FPaths::Combine(Directory, FString::Printf(TEXT("*%s"), RsPaths::GetManifestExtension()));
	IFileManager::Get().FindFiles(ManifestFiles, *Wildcard, true, false);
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
		const bool bHasSchemaVersion = Root->TryGetNumberField(TEXT("schemaVersion"), SchemaVersion);
		if (!bHasSchemaVersion || static_cast<int32>(SchemaVersion) != 1)
		{
			UE_LOG(LogRureal, Error, TEXT("Unsupported Rureal manifest schema in %s (expected 1, got %d)."), *ManifestPath, static_cast<int32>(SchemaVersion));
			continue;
		}

		FRsManifestEntry Entry;

		if (!Root->TryGetStringField(TEXT("name"), Entry.Name) || Entry.Name.IsEmpty())
		{
			UE_LOG(LogRureal, Error, TEXT("Rureal manifest missing 'name': %s"), *ManifestPath);
			continue;
		}

		if (!Root->TryGetStringField(TEXT("library"), Entry.Library) || Entry.Library.IsEmpty())
		{
			UE_LOG(LogRureal, Error, TEXT("Rureal manifest missing 'library': %s"), *ManifestPath);
			continue;
		}

		double Priority = 0.0;
		Root->TryGetNumberField(TEXT("priority"), Priority);

		bool bUnloadable = true;
		Root->TryGetBoolField(TEXT("unloadable"), bUnloadable);

		Entry.Priority = static_cast<int32>(Priority);
		Entry.bUnloadable = bUnloadable;
		Entry.ManifestPath = ManifestPath;

		const TArray<TSharedPtr<FJsonValue>>* Dependencies = nullptr;
		if (Root->TryGetArrayField(TEXT("dependencies"), Dependencies) && Dependencies != nullptr)
		{
			for (const TSharedPtr<FJsonValue>& Value : *Dependencies)
			{
				FString Dependency;
				if (Value.IsValid() && Value->TryGetString(Dependency) && !Dependency.IsEmpty())
				{
					Entry.Dependencies.AddUnique(Dependency);
				}
			}
		}

		Manifests.Add(Entry);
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
		if (Found == nullptr)
		{
			UE_LOG(LogRureal, Warning, TEXT("Rureal load order references unknown module '%s'; skipping."), *Name);
			continue;
		}

		if (Added.Contains(Name))
		{
			continue;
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
	const FString Directory = FPaths::GetPath(Manifest.ManifestPath);
	const FString LibraryPath = FPaths::ConvertRelativePathToFull(FPaths::Combine(Directory, Manifest.Library));

	if (!FPaths::FileExists(LibraryPath))
	{
		UE_LOG(LogRureal, Error, TEXT("Rureal module '%s': library not found: %s"), *Manifest.Name, *LibraryPath);
		return false;
	}

	void* Handle = FPlatformProcess::GetDllHandle(*LibraryPath);
	if (Handle == nullptr)
	{
		UE_LOG(LogRureal, Error, TEXT("Rureal module '%s': failed to load library %s"), *Manifest.Name, *LibraryPath);
		return false;
	}

	auto AbiVersionFn = reinterpret_cast<Rureal::Interop::FAbiVersionFn>(FPlatformProcess::GetDllExport(Handle, Rureal::Interop::Exports::AbiVersion));
	if (AbiVersionFn == nullptr)
	{
		UE_LOG(LogRureal, Error, TEXT("Rureal module '%s': missing export 'rureal_abi_version' in %s"), *Manifest.Name, *LibraryPath);
		FPlatformProcess::FreeDllHandle(Handle);
		return false;
	}

	const int32 LibraryAbi = AbiVersionFn();
	if (LibraryAbi != Rureal::Interop::AbiVersion)
	{
		UE_LOG(LogRureal, Error, TEXT("Rureal module '%s': ABI mismatch (host %d, library %d); refusing to load %s."),
			*Manifest.Name, Rureal::Interop::AbiVersion, LibraryAbi, *LibraryPath);
		FPlatformProcess::FreeDllHandle(Handle);
		return false;
	}

	auto EntryFn = reinterpret_cast<Rureal::Interop::FEntryFn>(FPlatformProcess::GetDllExport(Handle, Rureal::Interop::Exports::Entry));
	if (EntryFn == nullptr)
	{
		UE_LOG(LogRureal, Error, TEXT("Rureal module '%s': missing export 'rureal_entry' in %s"), *Manifest.Name, *LibraryPath);
		FPlatformProcess::FreeDllHandle(Handle);
		return false;
	}

	const int32 EntryResult = EntryFn(&HostTable);
	if (EntryResult != static_cast<int32>(Rureal::Interop::EResult::Ok))
	{
		UE_LOG(LogRureal, Error, TEXT("Rureal module '%s': entry failed (%d: %s); unloading %s."),
			*Manifest.Name, EntryResult, ResultToString(EntryResult), *LibraryPath);
		FPlatformProcess::FreeDllHandle(Handle);
		return false;
	}

	FRsLoadedModule Module;
	Module.Name = Manifest.Name;
	Module.LibraryPath = LibraryPath;
	Module.Handle = Handle;
	Module.bUnloadable = Manifest.bUnloadable;
	Module.Shutdown = reinterpret_cast<Rureal::Interop::FShutdownFn>(FPlatformProcess::GetDllExport(Handle, Rureal::Interop::Exports::Shutdown));
	Module.SelfTestPanic = reinterpret_cast<Rureal::Interop::FSelfTestPanicFn>(FPlatformProcess::GetDllExport(Handle, Rureal::Interop::Exports::SelfTestPanic));
	Module.SelfTest = reinterpret_cast<Rureal::Interop::FSelfTestFn>(FPlatformProcess::GetDllExport(Handle, Rureal::Interop::Exports::SelfTest));
	Module.ActiveCalls = reinterpret_cast<Rureal::Interop::FActiveCallsFn>(FPlatformProcess::GetDllExport(Handle, Rureal::Interop::Exports::ActiveCalls));

	LoadedModules.Add(MoveTemp(Module));
	UE_LOG(LogRureal, Log, TEXT("Rureal module loaded: %s (%s)."), *Manifest.Name, *LibraryPath);
	return true;
}

void FRurealRuntimeHost::UnloadModule(FRsLoadedModule& Module)
{
	if (Module.Shutdown != nullptr)
	{
		Module.Shutdown();
		Module.Shutdown = nullptr;
	}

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
	HostTable.Size = static_cast<int32>(sizeof(Rureal::Interop::FRsHostTable));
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
	UObject* TestObject = NewObject<UDataTable>(GetTransientPackage(), NAME_None, RF_Transient);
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
		UObject* TestObject = NewObject<UDataTable>(GetTransientPackage(), NAME_None, RF_Transient);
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
	return Modules;
}

	bool FRurealRuntimeHost::WaitForScriptSafePoint(double TimeoutSeconds)
	{
		const double Deadline = FPlatformTime::Seconds() + FMath::Max(0.0, TimeoutSeconds);
		while (FPlatformTime::Seconds() < Deadline)
		{
			if (GetTotalActiveCalls() == 0)
			{
				return true;
			}
			FPlatformProcess::Sleep(0.01f);
		}

		const int32 ActiveCalls = GetTotalActiveCalls();
		if (ActiveCalls != 0)
		{
			UE_LOG(LogRureal, Warning,
				TEXT("Rureal safe point timeout: %d script call(s) in flight, %d script instance(s) alive."),
				ActiveCalls, ScriptInstances.Num());
			return false;
		}

		return true;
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
	const TWeakObjectPtr<UObject>* Found = ScriptObjects.Find(ObjectId);
	return Found != nullptr ? Found->Get() : nullptr;
}

UObject* FRurealRuntimeHost::ResolveObjectId(uint64 ObjectId) const
{
	if (UObject* ScriptObject = FindScriptObject(ObjectId))
	{
		return ScriptObject;
	}

	if (UObject* PooledObject = ReferencePool.FindObject(ObjectId))
	{
		return PooledObject;
	}

	int32 Index = 0;
	int32 Serial = 0;
	if (!Rureal::Interop::DecodeObjectId(ObjectId, Index, Serial))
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

	return static_cast<UObject*>(Item->GetObject());
}

void FRsScriptInstanceTracker::NotifyUObjectDeleted(const UObjectBase* Object, int32 Index)
{
	Host.OnObjectDeleted(Object);
	Host.OnScriptInstanceDeleted(Rureal::Interop::MakeObjectIdFromIndex(Index));
}

void FRsScriptInstanceTracker::OnUObjectArrayShutdown()
{
	GUObjectArray.RemoveUObjectDeleteListener(this);
}

#include "HotReload/RsHotReloadSubsystem.h"

#include "HotReload/RsHotReload.h"
#include "Rureal.h"
#include "RurealEditor.h"
#include "Runtime/RsRuntimeHost.h"
#include "RsPaths.h"
#include "Settings/RsRurealEditorSettings.h"

#include "DirectoryWatcherModule.h"
#include "Editor.h"
#include "HAL/PlatformTime.h"
#include "IDirectoryWatcher.h"
#include "Interfaces/IPluginManager.h"
#include "Misc/Paths.h"
#include "Modules/ModuleManager.h"

namespace
{
	constexpr double ReloadDebounceSeconds = 0.75;
	constexpr double PIERetrySeconds = 1.0;

	bool IsRelevantSource(const FString& Filename)
	{
		const FString Normalized = Filename.Replace(TEXT("\\"), TEXT("/"));
		if (Normalized.Contains(TEXT("/target/")) || Normalized.Contains(TEXT("/bin/")) || Normalized.Contains(TEXT("/obj/")))
		{
			return false;
		}

		const FString Extension = FPaths::GetExtension(Filename).ToLower();
		return Extension == TEXT("rs") || Extension == TEXT("toml");
	}
}

void URsHotReloadSubsystem::Initialize(FSubsystemCollectionBase& Collection)
{
	Super::Initialize(Collection);

	RegisterWatcher(RsPaths::GetProjectRustDir());
	for (const TSharedRef<IPlugin>& Plugin : IPluginManager::Get().GetEnabledPlugins())
	{
		RegisterWatcher(FPaths::Combine(Plugin->GetBaseDir(), TEXT("Rust")));
	}
	RegisterWatcher(RsPaths::GetPluginRustDir());

	if (const URsRurealEditorSettings* Settings = GetDefault<URsRurealEditorSettings>();
		Settings != nullptr && Settings->bCompileOnStartup && !IsRunningCommandlet())
	{
		RequestReload();
	}
}

void URsHotReloadSubsystem::Deinitialize()
{
	TArray<FString> Directories;
	Watchers.GetKeys(Directories);
	for (const FString& Directory : Directories)
	{
		UnregisterWatcher(Directory);
	}
	Watchers.Reset();

	Super::Deinitialize();
}

void URsHotReloadSubsystem::Tick(float DeltaTime)
{
	if (!bReloadPending)
	{
		return;
	}

	const double Now = FPlatformTime::Seconds();
	if (Now < PendingReloadTime)
	{
		return;
	}

	const bool bInPIE = GEditor != nullptr
		&& (GEditor->PlayWorld != nullptr || GEditor->bIsSimulatingInEditor);
	if (bInPIE)
	{
		if (const URsRurealEditorSettings* Settings = GetDefault<URsRurealEditorSettings>();
			Settings != nullptr && !Settings->bReloadWhenPIEStops)
		{
			UE_LOG(LogRurealEditor, Log, TEXT("Hot reload cancelled: PIE is active and automatic retry is disabled."));
			bReloadPending = false;
			bDeferredLogged = false;
			return;
		}

		if (!bDeferredLogged)
		{
			UE_LOG(LogRurealEditor, Log, TEXT("Hot reload queued until PIE stops."));
			bDeferredLogged = true;
		}
		PendingReloadTime = Now + PIERetrySeconds;
		return;
	}

	const FRurealRuntimeHost& Host = FRurealModule::Get().GetRuntimeHost();
	const int32 LiveInstances = Host.GetNumLiveScriptInstances();
	if (LiveInstances > 0)
	{
		if (!bLiveInstancesLogged)
		{
			UE_LOG(LogRurealEditor, Log,
				TEXT("Hot reload queued: %d live script instance(s) remain. Reload will run once they are destroyed."),
				LiveInstances);
			bLiveInstancesLogged = true;
		}
		PendingReloadTime = Now + PIERetrySeconds;
		return;
	}

	bReloadPending = false;
	bDeferredLogged = false;
	bLiveInstancesLogged = false;
	RurealRunHotReload();
}

bool URsHotReloadSubsystem::IsTickable() const
{
	return true;
}

bool URsHotReloadSubsystem::IsTickableWhenPaused() const
{
	return true;
}

TStatId URsHotReloadSubsystem::GetStatId() const
{
	RETURN_QUICK_DECLARE_CYCLE_STAT(URsHotReloadSubsystem, STATGROUP_Tickables);
}

void URsHotReloadSubsystem::RequestReload()
{
	const URsRurealEditorSettings* Settings = GetDefault<URsRurealEditorSettings>();
	const double Debounce = Settings != nullptr ? Settings->ReloadDebounceSeconds : ReloadDebounceSeconds;
	PendingReloadTime = FPlatformTime::Seconds() + FMath::Max(0.1, Debounce);
	bReloadPending = true;
	bDeferredLogged = false;
	bLiveInstancesLogged = false;
}

void URsHotReloadSubsystem::HandleDirectoryChanged(const TArray<FFileChangeData>& Changes)
{
	const URsRurealEditorSettings* Settings = GetDefault<URsRurealEditorSettings>();
	if (Settings != nullptr && !Settings->bEnableAutomaticHotReload)
	{
		return;
	}

	for (const FFileChangeData& Change : Changes)
	{
		if (IsRelevantSource(Change.Filename))
		{
			RequestReload();
			return;
		}
	}
}

void URsHotReloadSubsystem::RegisterWatcher(const FString& Directory)
{
	if (!FPaths::DirectoryExists(Directory) || Watchers.Contains(Directory))
	{
		return;
	}

	FDirectoryWatcherModule& Module = FModuleManager::LoadModuleChecked<FDirectoryWatcherModule>("DirectoryWatcher");
	IDirectoryWatcher* Watcher = Module.Get();
	if (Watcher == nullptr)
	{
		return;
	}

	FDelegateHandle Handle;
	Watcher->RegisterDirectoryChangedCallback_Handle(
		Directory,
		IDirectoryWatcher::FDirectoryChanged::CreateUObject(this, &URsHotReloadSubsystem::HandleDirectoryChanged),
		Handle,
		IDirectoryWatcher::WatchOptions::IncludeDirectoryChanges);
	if (Handle.IsValid())
	{
		Watchers.Add(Directory, Handle);
	}
}

void URsHotReloadSubsystem::UnregisterWatcher(const FString& Directory)
{
	FDelegateHandle Handle;
	if (!Watchers.RemoveAndCopyValue(Directory, Handle) || !Handle.IsValid())
	{
		return;
	}

	if (!FModuleManager::Get().IsModuleLoaded("DirectoryWatcher"))
	{
		return;
	}

	FDirectoryWatcherModule& Module = FModuleManager::GetModuleChecked<FDirectoryWatcherModule>("DirectoryWatcher");
	if (IDirectoryWatcher* Watcher = Module.Get())
	{
		Watcher->UnregisterDirectoryChangedCallback_Handle(Directory, Handle);
	}
}

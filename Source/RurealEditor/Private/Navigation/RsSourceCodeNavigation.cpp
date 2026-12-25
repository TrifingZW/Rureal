#include "Navigation/RsSourceCodeNavigation.h"

#include "Framework/Notifications/NotificationManager.h"
#include "HAL/CriticalSection.h"
#include "HAL/FileManager.h"
#include "Interfaces/IPluginManager.h"
#include "Misc/EngineVersionComparison.h"
#include "Misc/FileHelper.h"
#include "Misc/Paths.h"
#include "Rureal.h"
#include "Types/RsClass.h"
#include "Widgets/Notifications/SNotificationList.h"

#define LOCTEXT_NAMESPACE "RsSourceCodeNavigation"

namespace
{
	struct FSourceLocation
	{
		FString File;
		int32 Line = 1;
	};

	FCriticalSection LocationCacheLock;
	TMap<FName, FSourceLocation> LocationCache;

	void NotifyOpenFailed(const FText& Reason)
	{
		FNotificationInfo Info(FText::Format(
			LOCTEXT("OpenRustSourceFailed", "Failed to open Rust source: {0}"),
			Reason));
		Info.ExpireDuration = 5.0f;
		if (const TSharedPtr<SNotificationItem> Notification = FSlateNotificationManager::Get().AddNotification(Info))
		{
			Notification->SetCompletionState(SNotificationItem::CS_Fail);
		}
	}

	void CollectSearchRoots(TArray<FString>& OutRoots)
	{
		OutRoots.Add(FPaths::Combine(FPaths::ProjectDir(), TEXT("Rust")));

		const FString PluginsDir = FPaths::ConvertRelativePathToFull(FPaths::ProjectPluginsDir());
		TArray<FString> PluginDirectories;
		IFileManager::Get().FindFiles(PluginDirectories, *FPaths::Combine(PluginsDir, TEXT("*")), false, true);
		for (const FString& Directory : PluginDirectories)
		{
			OutRoots.Add(FPaths::Combine(PluginsDir, Directory, TEXT("Rust")));
		}

		if (const TSharedPtr<IPlugin> Plugin = IPluginManager::Get().FindPlugin(TEXT("Rureal")))
		{
			const FString PluginRoot = Plugin->GetBaseDir();
			OutRoots.Add(FPaths::Combine(PluginRoot, TEXT("Rust")));
			OutRoots.Add(FPaths::Combine(PluginRoot, TEXT("Tests"), TEXT("Fixtures"), TEXT("Rust")));
		}
	}

	bool IsRuntimePath(const FString& Path)
	{
		const FString Normalized = Path.Replace(TEXT("\\"), TEXT("/"));
		if (Normalized.Contains(TEXT("/target/")) || Normalized.Contains(TEXT("/xtask/")))
		{
			return true;
		}

		// 只排除插件自带的运行库 crate；项目脚本模块同样位于 `Rust/crates/`，
		// 必须参与源码索引。
		if (const TSharedPtr<IPlugin> Plugin = IPluginManager::Get().FindPlugin(TEXT("Rureal")))
		{
			const FString RuntimeCrates = FPaths::Combine(Plugin->GetBaseDir(), TEXT("Rust"), TEXT("crates"))
				.Replace(TEXT("\\"), TEXT("/"));
			if (Normalized.StartsWith(RuntimeCrates, ESearchCase::IgnoreCase))
			{
				return true;
			}
		}

		return false;
	}

	bool IsIdentifierBoundary(const FString& Contents, int32 Index)
	{
		return Index >= Contents.Len()
			|| (!FChar::IsAlnum(Contents[Index]) && Contents[Index] != TEXT('_'));
	}

	int32 FindDeclarationLine(const FString& Contents, const FString& ClassName)
	{
		TArray<FString> Needles;
		Needles.Add(FString::Printf(TEXT("name = \"%s\""), *ClassName));
		Needles.Add(FString::Printf(TEXT("struct %s"), *ClassName));
		Needles.Add(FString::Printf(TEXT("enum %s"), *ClassName));
		Needles.Add(FString::Printf(TEXT("trait %s"), *ClassName));

		for (const FString& Needle : Needles)
		{
			int32 SearchFrom = 0;
			while (SearchFrom < Contents.Len())
			{
				const int32 Index = Contents.Find(*Needle, ESearchCase::CaseSensitive, ESearchDir::FromStart, SearchFrom);
				if (Index == INDEX_NONE)
				{
					break;
				}
				const int32 End = Index + Needle.Len();
				if (IsIdentifierBoundary(Contents, End))
				{
					int32 Line = 1;
					for (int32 Character = 0; Character < Index; ++Character)
					{
						if (Contents[Character] == TEXT('\n'))
						{
							++Line;
						}
					}
					return Line;
				}
				SearchFrom = End;
			}
		}

		return INDEX_NONE;
	}

	bool LocateFile(const FString& ClassName, FSourceLocation& OutLocation)
	{
		TArray<FString> Roots;
		CollectSearchRoots(Roots);

		for (const FString& Root : Roots)
		{
			if (!FPaths::DirectoryExists(Root))
			{
				continue;
			}

			TArray<FString> Files;
			IFileManager::Get().FindFilesRecursive(Files, *Root, TEXT("*.rs"), true, false);
			for (const FString& File : Files)
			{
				if (IsRuntimePath(File))
				{
					continue;
				}

				FString Contents;
				if (!FFileHelper::LoadFileToString(Contents, *File))
				{
					continue;
				}

				if (!Contents.Contains(ClassName, ESearchCase::CaseSensitive))
				{
					continue;
				}

				const int32 Line = FindDeclarationLine(Contents, ClassName);
				if (Line == INDEX_NONE)
				{
					continue;
				}

				OutLocation.File = File;
				OutLocation.Line = Line;
				return true;
			}
		}

		return false;
	}
}

const UClass* FRsSourceCodeNavigation::ResolveScriptClass(const UClass* Class)
{
	for (const UClass* Candidate = Class; Candidate != nullptr; Candidate = Candidate->GetSuperClass())
	{
		if (Cast<URsClass>(Candidate) != nullptr)
		{
			return Candidate;
		}
	}
	return nullptr;
}

bool FRsSourceCodeNavigation::FindClassSource(const UClass* Class, FString& OutFile, int32& OutLine)
{
	const UClass* ScriptClass = ResolveScriptClass(Class);
	if (ScriptClass == nullptr)
	{
		return false;
	}

	const FName ScriptName = ScriptClass->GetFName();
	const FString ClassName = CastChecked<URsClass>(ScriptClass)->GetScriptClassName().ToString();
	if (ClassName.IsEmpty())
	{
		return false;
	}

	{
		FScopeLock Lock(&LocationCacheLock);
		if (const FSourceLocation* Cached = LocationCache.Find(ScriptName))
		{
			OutFile = Cached->File;
			OutLine = Cached->Line;
			return !OutFile.IsEmpty();
		}
	}

	FSourceLocation Location;
	if (!LocateFile(ClassName, Location))
	{
		return false;
	}

	{
		FScopeLock Lock(&LocationCacheLock);
		LocationCache.Add(ScriptName, Location);
	}

	OutFile = Location.File;
	OutLine = Location.Line;
	return true;
}

bool FRsSourceCodeNavigation::OpenFile(const FString& File, int32 Line)
{
	if (!FPaths::FileExists(File))
	{
		NotifyOpenFailed(FText::FromString(File));
		return false;
	}

#if UE_VERSION_OLDER_THAN(5, 8, 0)
	return FSourceCodeNavigation::OpenSourceFile(File, Line, 0);
#else
	FSourceCodeNavigation::OpenSourceFileAsync(File, Line, 0);
	return true;
#endif
}

bool FRsSourceCodeNavigation::OpenClass(const UClass* Class)
{
	FString File;
	int32 Line = 1;
	if (!FindClassSource(Class, File, Line))
	{
		NotifyOpenFailed(FText::Format(
			LOCTEXT("MissingDeclaration", "No Rust declaration found for {0}."),
			Class != nullptr ? Class->GetDisplayNameText() : FText::FromString(TEXT("<null>"))));
		return false;
	}

	return OpenFile(File, Line);
}

void FRsSourceCodeNavigation::InvalidateCache()
{
	FScopeLock Lock(&LocationCacheLock);
	LocationCache.Reset();
}

bool FRsSourceCodeNavigation::CanNavigateToClass(const UClass* Class)
{
	return ResolveScriptClass(Class) != nullptr;
}

bool FRsSourceCodeNavigation::NavigateToClass(const UClass* Class)
{
	if (!CanNavigateToClass(Class))
	{
		return false;
	}

	return OpenClass(Class);
}

#undef LOCTEXT_NAMESPACE

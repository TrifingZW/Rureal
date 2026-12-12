#include "Extensions/RsSettingsRegistration.h"

#include "Extensions/DeveloperSettings/RurealDeveloperSettings.h"
#include "ISettingsCategory.h"
#include "ISettingsContainer.h"
#include "ISettingsModule.h"
#include "ISettingsSection.h"
#include "Misc/ScopeExit.h"
#include "Rureal.h"
#include "RurealEditor.h"
#include "Runtime/RsRuntimeHost.h"
#include "UObject/UObjectIterator.h"

namespace Rureal::Settings
{
	namespace
	{
		struct FPage
		{
			FName Container;
			FName Category;
			FName Section;
			TWeakObjectPtr<UObject> Defaults;
			TWeakPtr<ISettingsSection> Registration;

			TSharedPtr<ISettingsSection> Find(ISettingsModule& Settings) const
			{
				const auto Owner = Settings.GetContainer(Container);
				const auto Group = Owner ? Owner->GetCategory(Category) : nullptr;
				return Group ? Group->GetSection(Section, /*bIgnoreVisibility=*/true) : nullptr;
			}

			bool IsOwner(ISettingsModule& Settings) const
			{
				const auto Current = Find(Settings);
				return Current && Current == Registration.Pin()
					&& Current->GetSettingsObject().HasSameIndexAndSerialNumber(Defaults);
			}

			void Remove(ISettingsModule& Settings) const
			{
				if (IsOwner(Settings))
				{
					Settings.UnregisterSettings(Container, Category, Section);
				}
			}
		};

		// 重载可复用 UClass 地址，也可更换 CDO、配置层或区段。按逻辑类名替换旧记录。
		TMap<FName, FPage> Pages;
		TSet<FName> Updating;
		FDelegateHandle PublishedHandle;
		FDelegateHandle UnregisterHandle;
	}

	void RegisterClass(UClass* Class)
	{
		if (!IsInGameThread() || !PublishedHandle.IsValid() || !IsValid(Class)
			|| !Class->IsChildOf(URurealDeveloperSettings::StaticClass()))
		{
			return;
		}
		const auto* ScriptClass = Cast<URsClass>(Class);
		FRurealModule* Module = FModuleManager::GetModulePtr<FRurealModule>(TEXT("Rureal"));
		if (!ScriptClass || !Module || Module->GetRuntimeHost().FindScriptClass(ScriptClass->GetScriptClassName()) != Class)
		{
			return;
		}

		const FName Key = ScriptClass->GetScriptClassName();
		if (Updating.Contains(Key))
		{
			return;
		}
		auto* Defaults = Cast<URurealDeveloperSettings>(Class->GetDefaultObject(false));
		if (!IsValid(Defaults) || Class->HasAnyClassFlags(CLASS_Abstract | CLASS_Deprecated | CLASS_NewerVersionExists)
			|| Class->ClassConfigName.IsNone())
		{
			UnregisterClass(Class);
			return;
		}

		auto* Settings = FModuleManager::GetModulePtr<ISettingsModule>(TEXT("Settings"));
		if (!Settings)
		{
			return;
		}
		// Settings 会同步广播区段变更，不允许通知回调重入登记同一个类。
		Updating.Add(Key);
		ON_SCOPE_EXIT { Updating.Remove(Key); };
		FPage Page{Defaults->GetContainerName(), Defaults->GetCategoryName(), Defaults->GetSectionName(), Defaults, {}};
		if (const FPage* Existing = Pages.Find(Key))
		{
			if (Existing->Container == Page.Container && Existing->Category == Page.Category && Existing->Section == Page.Section)
			{
				// UE 可在不替换区段的情况下完成 CDO reinstancing。只更新同一注册的所有权凭据。
				const auto Current = Page.Find(*Settings);
				if (Current && Current == Existing->Registration.Pin() && Current->GetSettingsObject() == Page.Defaults)
				{
					Pages.FindChecked(Key).Defaults = Page.Defaults;
					return;
				}
			}
			const FPage Previous = *Existing;
			Pages.Remove(Key);
			Previous.Remove(*Settings);
		}
		if (Page.Find(*Settings))
		{
			UE_LOG(LogRurealEditor, Warning, TEXT("Settings section already owned: %s/%s/%s; skipped %s."),
				*Page.Container.ToString(), *Page.Category.ToString(), *Page.Section.ToString(), *Key.ToString());
			return;
		}
		Page.Registration = Settings->RegisterSettings(Page.Container, Page.Category, Page.Section,
			Defaults->GetSectionText(), Defaults->GetSectionDescription(), Page.Defaults);
		if (Page.IsOwner(*Settings))
		{
			Pages.Add(Key, MoveTemp(Page));
		}
	}

	void UnregisterClass(UClass* Class)
	{
		if (!IsInGameThread() || !IsValid(Class) || !Class->IsChildOf(URurealDeveloperSettings::StaticClass()))
		{
			return;
		}
		if (const auto* ScriptClass = Cast<URsClass>(Class))
		{
			const FName Key = ScriptClass->GetScriptClassName();
			const FPage* Existing = Pages.Find(Key);
			if (!Existing || Updating.Contains(Key) || (Existing->Defaults.IsValid() && Existing->Defaults->GetClass() != Class))
			{
				return;
			}
			Updating.Add(Key);
			ON_SCOPE_EXIT { Updating.Remove(Key); };
			FPage Page;
			if (Pages.RemoveAndCopyValue(Key, Page))
			{
				if (auto* Settings = FModuleManager::GetModulePtr<ISettingsModule>(TEXT("Settings")))
				{
					Page.Remove(*Settings);
				}
			}
		}
	}

	void Startup(FRurealRuntimeHost& Host)
	{
		if (PublishedHandle.IsValid() || IsRunningCommandlet() || !GIsEditor
			|| !FModuleManager::LoadModulePtr<ISettingsModule>(TEXT("Settings")))
		{
			return;
		}
		PublishedHandle = Host.OnScriptClassRegistered.AddStatic(&RegisterClass);
		UnregisterHandle = URurealDeveloperSettings::OnUnregisterSettings().AddStatic(&UnregisterClass);
		for (TObjectIterator<URsClass> It; It; ++It)
		{
			RegisterClass(*It);
		}
	}

	void Shutdown()
	{
		if (!PublishedHandle.IsValid())
		{
			return;
		}
		if (auto* Module = FModuleManager::GetModulePtr<FRurealModule>(TEXT("Rureal")))
		{
			Module->GetRuntimeHost().OnScriptClassRegistered.Remove(PublishedHandle);
		}
		PublishedHandle.Reset();
		URurealDeveloperSettings::OnUnregisterSettings().Remove(UnregisterHandle);
		UnregisterHandle.Reset();
		const TMap<FName, FPage> Outgoing = MoveTemp(Pages);
		if (auto* Settings = FModuleManager::GetModulePtr<ISettingsModule>(TEXT("Settings")))
		{
			for (const auto& Pair : Outgoing)
			{
				Pair.Value.Remove(*Settings);
			}
		}
	}
}

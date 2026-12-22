#include "Misc/AutomationTest.h"

#if WITH_DEV_AUTOMATION_TESTS

#include "Extensions/DeveloperSettings/RurealDeveloperSettings.h"
#include "Extensions/DeveloperSettings/RsSettingsLifecycle.h"
#include "Extensions/RsSettingsRegistration.h"
#include "HAL/FileManager.h"
#include "ISettingsCategory.h"
#include "ISettingsContainer.h"
#include "ISettingsModule.h"
#include "ISettingsSection.h"
#include "Misc/ConfigCacheIni.h"
#include "Misc/Paths.h"
#include "Misc/ScopeExit.h"
#include "Rureal.h"
#include "Runtime/RsRuntimeHost.h"
#include "UObject/Package.h"
#include "UObject/StrongObjectPtr.h"
#include "UObject/UnrealType.h"

IMPLEMENT_SIMPLE_AUTOMATION_TEST(FRsSettingsRegistrationTest, "Rureal.Runtime.DeveloperSettingsRegistrationAndIni",
	EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

bool FRsSettingsRegistrationTest::RunTest(const FString& Parameters)
{
	using namespace Rureal::Interop;
	if (!TestTrue(TEXT("Settings run in the editor on the game thread"), IsInGameThread() && GIsRunning && GConfig && !IsRunningCommandlet()))
	{
		return false;
	}
	auto* Settings = FModuleManager::GetModulePtr<ISettingsModule>(TEXT("Settings"));
	if (!TestNotNull(TEXT("The settings module is available"), Settings))
	{
		return false;
	}

	const FString ClassName = TEXT("URurealIniProbe") + FGuid::NewGuid().ToString(EGuidFormats::Digits);
	const FTCHARToUTF8 Name(*ClassName);
	const FTCHARToUTF8 Base(*URurealDeveloperSettings::StaticClass()->GetPathName());
	FRsScriptPropertyDescriptor Properties[2] = {};
	Properties[0].Name = "SavedValue";
	Properties[0].Kind = static_cast<uint32>(EScriptTypeKind::Int32);
	Properties[0].Flags = static_cast<uint32>(EScriptPropertyFlags::Config) | static_cast<uint32>(EScriptPropertyFlags::Edit);
	Properties[0].DefaultValue = 7;
	Properties[1].Name = "UnsavedValue";
	Properties[1].Kind = static_cast<uint32>(EScriptTypeKind::Int32);
	Properties[1].Flags = static_cast<uint32>(EScriptPropertyFlags::Edit);
	FRsScriptClassDescriptor Descriptor = {};
	Descriptor.AbiVersion = ScriptAbiVersion;
	Descriptor.Size = sizeof(Descriptor);
	Descriptor.ClassName = Name.Get();
	Descriptor.BaseClassPath = Base.Get();
	// 有意不设置 CLASS_Config，和 UHT 一样由声明的配置属性推导。
	Descriptor.ConfigName = "Game";
	Descriptor.Properties = Properties;
	Descriptor.PropertyCount = UE_ARRAY_COUNT(Properties);
	FRurealRuntimeHost& Host = FRurealModule::Get().GetRuntimeHost();
	if (!TestTrue(TEXT("The script settings class registers"), Host.RegisterScriptClass(&Descriptor)))
	{
		return false;
	}
	URsClass* Class = Host.FindScriptClass(FName(*ClassName));
	ON_SCOPE_EXIT { Rureal::Extensions::UnregisterScriptExtensions(Class); };
	if (!TestNotNull(TEXT("The script settings class was published"), Class))
	{
		return false;
	}
	auto* Defaults = Cast<URurealDeveloperSettings>(Class->GetDefaultObject(false));
	const auto* Saved = FindFProperty<FIntProperty>(Class, TEXT("SavedValue"));
	const auto* Unsaved = FindFProperty<FIntProperty>(Class, TEXT("UnsavedValue"));
	if (!TestNotNull(TEXT("A real settings CDO exists"), Defaults)
		|| !TestTrue(TEXT("Only the config property persists"), Class->HasAnyClassFlags(CLASS_Config)
			&& Saved && Unsaved && Saved->HasAnyPropertyFlags(CPF_Config)
			&& !Unsaved->HasAnyPropertyFlags(CPF_Config)))
	{
		return false;
	}
	const FName Container = Defaults->GetContainerName();
	const FName Category = Defaults->GetCategoryName();
	const FName Section = Defaults->GetSectionName();
	const auto FindPage = [&]() -> TSharedPtr<ISettingsSection>
	{
		const auto Owner = Settings->GetContainer(Container);
		const auto Group = Owner ? Owner->GetCategory(Category) : nullptr;
		return Group ? Group->GetSection(Section, true) : nullptr;
	};
	const auto Original = FindPage();
	if (!TestTrue(TEXT("Publication installed the CDO under Project/Game, without engine auto-discovery"),
		Container == TEXT("Project") && Category == NAME_Game && Section == Class->GetFName()
		&& !Defaults->SupportsAutoRegistration() && Original && Original->GetSettingsObject().Get() == Defaults))
	{
		return false;
	}
	Rureal::Settings::RegisterClass(Class);
	TestTrue(TEXT("Duplicate registration retains the exact section"), FindPage() == Original);

	// 独立缓存与非 CDO 实例，不替换 GConfig、不写 DefaultGame.ini，也不污染设置页的编辑值。
	const FString Ini = FConfigCacheIni::NormalizeConfigIniPath(FPaths::CreateTempFilename(
		*FPaths::ProjectSavedDir(), TEXT("RurealSettings-"), TEXT(".ini")));
	if (!TestFalse(TEXT("The unique ini does not already exist"), FPaths::FileExists(Ini)))
	{
		return false;
	}
	ON_SCOPE_EXIT
	{
		TestTrue(TEXT("Only the fixture ini is removed"), IFileManager::Get().Delete(*Ini, false, false, true));
	};
	const TStrongObjectPtr<URurealDeveloperSettings> Writer(
		NewObject<URurealDeveloperSettings>(GetTransientPackage(), Class, NAME_None, RF_Transient));
	const TStrongObjectPtr<URurealDeveloperSettings> Reader(
		NewObject<URurealDeveloperSettings>(GetTransientPackage(), Class, NAME_None, RF_Transient));
	if (!TestTrue(TEXT("Separate config instances were created"), Writer.Get() && Reader.Get() && Writer.Get() != Reader.Get()))
	{
		return false;
	}
	Saved->SetPropertyValue_InContainer(Writer.Get(), 406);
	Unsaved->SetPropertyValue_InContainer(Writer.Get(), 81);
	{
		FConfigCacheIni Cache(EConfigCacheType::Temporary);
		Cache.AddNewBranch(Ini);
		Writer->SaveConfig(CPF_Config, *Ini, &Cache, /*bAllowCopyToDefaultObject=*/false);
		// UE 不会 Flush Temporary 缓存。显式写出本分支，禁止远端写入。
		FConfigFile* File = Cache.FindConfigFile(Ini);
		if (!TestTrue(TEXT("SaveConfig wrote the isolated ini to disk"), File && File->Write(Ini, false) && FPaths::FileExists(Ini)))
		{
			return false;
		}
	}
	FConfigFile Disk;
	Disk.Read(Ini);
	int32 Value = 0;
	const FString ConfigSection = Class->GetPathName();
	TestTrue(TEXT("Disk contains the declared value in the class path section"),
		Disk.GetInt(*ConfigSection, TEXT("SavedValue"), Value) && Value == 406);
	TestFalse(TEXT("An editable non-config property was not serialized"), Disk.GetInt(*ConfigSection, TEXT("UnsavedValue"), Value));
	Saved->SetPropertyValue_InContainer(Reader.Get(), -1);
	Unsaved->SetPropertyValue_InContainer(Reader.Get(), -2);
	UObject::FLoadConfigParams Load;
	Load.ConfigClass = Class;
	Load.OverrideFile_NoThreadSafety = &Disk;
	Reader->LoadConfig(Load);
	TestEqual(TEXT("A fresh object read the persisted value"), Saved->GetPropertyValue_InContainer(Reader.Get()), 406);
	TestEqual(TEXT("The non-config property was not overwritten"), Unsaved->GetPropertyValue_InContainer(Reader.Get()), -2);
	TestEqual(TEXT("The published CDO retains the descriptor default"), Saved->GetPropertyValue_InContainer(Defaults), 7);
	TestNull(TEXT("GConfig never acquired the temporary branch"), GConfig->FindConfigFile(Ini));

	Rureal::Extensions::UnregisterScriptExtensions(Class);
	Rureal::Extensions::UnregisterScriptExtensions(Class);
	TestFalse(TEXT("Repeated unregistration removes the owned page"), FindPage().IsValid());
	Rureal::Settings::RegisterClass(Class);
	const auto Replacement = FindPage();
	if (!TestTrue(TEXT("The page can be registered again"), Replacement && Replacement != Original
		&& Replacement->GetSettingsObject().Get() == Defaults))
	{
		return false;
	}
	// 模拟其它模块接管同名区段；旧记录必须既不删除也不抢回该区段。
	Settings->UnregisterSettings(Container, Category, Section);
	const auto Foreign = Settings->RegisterSettings(Container, Category, Section, FText::FromName(Section),
		FText::GetEmpty(), TWeakObjectPtr<UObject>(Reader.Get()));
	ON_SCOPE_EXIT
	{
		if (Foreign && FindPage() == Foreign)
		{
			Settings->UnregisterSettings(Container, Category, Section);
		}
	};
	Rureal::Extensions::UnregisterScriptExtensions(Class);
	TestTrue(TEXT("A stale registration did not remove a foreign page"), Foreign && FindPage() == Foreign);
	Rureal::Settings::RegisterClass(Class);
	TestTrue(TEXT("Registration refused to overwrite a foreign page"), Foreign && FindPage() == Foreign);
	return true;
}

#endif // WITH_DEV_AUTOMATION_TESTS

#include "Extensions/DeveloperSettings/RurealDeveloperSettings.h"

#include "Internal/RsRuntimeAccess.h"
#include "Runtime/RsRuntimeHost.h"
#include "Types/RsClass.h"
#include "UObject/UnrealType.h"

void URurealDeveloperSettings::PostCDOContruct()
{
	Super::PostCDOContruct();
	UClass* SettingsClass = GetClass();
	if (!IsInGameThread() || Cast<URsClass>(SettingsClass) == nullptr || SettingsClass->GetDefaultObject(false) != this)
	{
		return;
	}

	// UHT 根据 CPF_Config 推导 CLASS_Config；脚本属性在 UHT 之后才生成。
	// 配置名仍由描述符或 Config=Game 提供，不把普通 Edit 属性升级为配置属性。
	if (!SettingsClass->HasAnyClassFlags(CLASS_Config) && !SettingsClass->ClassConfigName.IsNone())
	{
		for (TFieldIterator<FProperty> It(SettingsClass); It; ++It)
		{
			if (It->HasAnyPropertyFlags(CPF_Config))
			{
				SettingsClass->ClassFlags |= CLASS_Config;
				break;
			}
		}
	}

	// 宿主先构造 CDO，再写描述符默认值。只在发布时将 ini 叠加到最终默认值上；
	// 每个宿主只监听一次，不捕获可能回滚的脚本类或其 CDO。
	FRurealRuntimeHost* Host = RsGetRuntimeHost();
	if (Host != nullptr && !Host->OnScriptClassRegistered.IsBoundToObject(StaticClass()))
	{
		Host->OnScriptClassRegistered.AddWeakLambda(StaticClass(), [](UClass* Class)
		{
			if (IsValid(Class) && Class->IsChildOf(URurealDeveloperSettings::StaticClass())
				&& Class->HasAnyClassFlags(CLASS_Config) && !Class->ClassConfigName.IsNone()
				&& !Class->HasAnyClassFlags(CLASS_Deprecated | CLASS_NewerVersionExists))
			{
				if (UObject* Defaults = Class->GetDefaultObject(false); IsValid(Defaults))
				{
					Defaults->LoadConfig(Class);
				}
			}
		});
	}
}

#if WITH_EDITOR
URurealDeveloperSettings::FOnUnregisterSettings& URurealDeveloperSettings::OnUnregisterSettings()
{
	static FOnUnregisterSettings Event;
	return Event;
}
#endif

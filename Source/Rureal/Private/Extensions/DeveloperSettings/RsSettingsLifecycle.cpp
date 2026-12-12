#include "Extensions/DeveloperSettings/RsSettingsLifecycle.h"

#include "Extensions/CheatManager/RurealCheatManagerExtension.h"
#include "Extensions/DeveloperSettings/RurealDeveloperSettings.h"
#include "UObject/GarbageCollection.h"

void Rureal::Extensions::UnregisterScriptExtensions(UClass* Class)
{
	if (!IsInGameThread() || !IsValid(Class) || IsGarbageCollecting())
	{
		return;
	}
#if WITH_EDITOR
	if (Class->IsChildOf(URurealDeveloperSettings::StaticClass()))
	{
		URurealDeveloperSettings::OnUnregisterSettings().Broadcast(Class);
	}
#endif
	if (Class->IsChildOf(URurealCheatManagerExtension::StaticClass()))
	{
		if (auto* Defaults = Cast<URurealCheatManagerExtension>(Class->GetDefaultObject(false)); IsValid(Defaults))
		{
			Defaults->UnregisterExtension();
		}
	}
}

#include "Templates/RsPluginTemplateDescription.h"

#include "HAL/FileManager.h"
#include "HotReload/RsHotReload.h"
#include "Interfaces/IPluginManager.h"
#include "Misc/Paths.h"
#include "PluginDescriptor.h"
#include "RurealEditor.h"

void FRsPluginTemplateDescription::CustomizeDescriptorBeforeCreation(FPluginDescriptor& Descriptor)
{
	Descriptor.Plugins.Add(FPluginReferenceDescriptor(TEXT("Rureal"), true));
}

void FRsPluginTemplateDescription::OnPluginCreated(TSharedPtr<IPlugin> NewPlugin)
{
	if (!NewPlugin.IsValid())
	{
		return;
	}

	const FString RustDir = FPaths::Combine(NewPlugin->GetBaseDir(), TEXT("Rust"));
	TArray<FString> Manifests;
	IFileManager::Get().FindFilesRecursive(Manifests, *RustDir, TEXT("Cargo.toml"), true, false);
	if (Manifests.IsEmpty())
	{
		return;
	}

	FString Message;
	const FString Arguments = FString::Printf(
		TEXT("stage --versioned --editor --manifest \"%s\""),
		*FPaths::ConvertRelativePathToFull(Manifests[0]));
	if (!RurealRunCargo(Arguments, Message))
	{
		UE_LOG(LogRurealEditor, Warning, TEXT("Rust plugin staging failed:\n%s"), *Message);
	}
}

#pragma once

#include "CoreMinimal.h"
#include "Features/IPluginsEditorFeature.h"

/** Rureal 插件模板；创建后声明对 Rureal 插件的依赖。 */
class FRsPluginTemplateDescription final : public FPluginTemplateDescription
{
public:
	FRsPluginTemplateDescription(
		FText InName,
		FText InDescription,
		FString InOnDiskPath,
		bool InCanContainContent,
		EHostType::Type InModuleDescriptorType,
		ELoadingPhase::Type InLoadingPhase = ELoadingPhase::Default)
		: FPluginTemplateDescription(
			MoveTemp(InName),
			MoveTemp(InDescription),
			MoveTemp(InOnDiskPath),
			InCanContainContent,
			InModuleDescriptorType,
			InLoadingPhase)
	{
	}

	virtual void CustomizeDescriptorBeforeCreation(FPluginDescriptor& Descriptor) override;

	virtual void OnPluginCreated(TSharedPtr<IPlugin> NewPlugin) override;
};

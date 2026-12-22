#pragma once

#include "AssetTypeActions/AssetTypeActions_Blueprint.h"

	/**
	 * 将生成的 Rust 蓝图资产呈现为只读的 "Rust Class" 资产。
	 */
	class RUREALEDITOR_API FRsAssetTypeActions_Blueprint : public FAssetTypeActions_Blueprint
	{
	public:
		virtual FText GetName() const override;
		virtual UClass* GetSupportedClass() const override;
		virtual void OpenAssetEditor(
			const TArray<UObject*>& InObjects,
			TSharedPtr<class IToolkitHost> EditWithinLevelEditor = TSharedPtr<IToolkitHost>()) override;
		virtual bool SupportsOpenedMethod(const EAssetTypeActivationOpenedMethod OpenedMethod) const override;
		virtual bool CanRename(const FAssetData& Asset, FText* OutErrorMsg) const override;
		virtual bool CanDuplicate(const FAssetData& Asset, FText* OutErrorMsg) const override;
		virtual bool CanLocalize() const override;
		virtual void GetActions(const TArray<UObject*>& InObjects, FToolMenuSection& Section) override;
	};

#pragma once

#include "AssetTypeActions_Base.h"

/** 生成的 Rust 枚举与结构体不应进入可变资产编辑器。 */
class FRsAssetTypeAction_ReadOnly : public FAssetTypeActions_Base
{
public:
	FRsAssetTypeAction_ReadOnly(UClass* InSupportedClass, const FText& InName)
		: SupportedClass(InSupportedClass)
		, Name(InName)
	{
	}

	virtual UClass* GetSupportedClass() const override { return SupportedClass; }
	virtual FText GetName() const override { return Name; }
	virtual FColor GetTypeColor() const override { return FColor::White; }
	virtual uint32 GetCategories() override { return EAssetTypeCategories::Misc; }
	virtual bool SupportsOpenedMethod(const EAssetTypeActivationOpenedMethod OpenedMethod) const override { return false; }
	virtual bool CanRename(const FAssetData& Asset, FText* OutErrorMsg) const override { return false; }
	virtual bool CanDuplicate(const FAssetData& Asset, FText* OutErrorMsg) const override { return false; }
	virtual bool CanLocalize() const override { return false; }

private:
	UClass* SupportedClass;
	FText Name;
};

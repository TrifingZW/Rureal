#pragma once

#include "CoreMinimal.h"
#include "ISCSEditorUICustomization.h"
#include "Misc/EngineVersionComparison.h"

class SSubobjectEditor;
struct FSubobjectData;

/** 在组件树中为 Rust 脚本类声明的组件提供 “Edit in Rust” 入口。 */
class FRsSubobjectEditorCustomization : public ISCSEditorUICustomization
{
public:
#if UE_VERSION_OLDER_THAN(5, 8, 0)
	virtual TSharedPtr<SWidget> GetControlsWidget(const FSubobjectData& Data) const override;
#else
	virtual TSharedPtr<SWidget> GetControlsWidget(
		TSharedRef<SSubobjectEditor>& SubobjectEditor,
		const FSubobjectData& Data) const override;
#endif
};

#pragma once

#include "CoreMinimal.h"

class FUICommandList;

/** 注册 Level Editor 工具栏中的 Rureal 下拉菜单。 */
class FRsEditorToolbar
{
public:
	static void Register(const TSharedRef<FUICommandList>& InCommandList);
	static void Unregister();
};

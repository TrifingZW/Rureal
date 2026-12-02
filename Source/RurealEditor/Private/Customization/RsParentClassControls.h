#pragma once

#include "CoreMinimal.h"

class SWidget;
class UBlueprint;

/** 构建蓝图编辑器工具栏中的 Rust 父类控件。 */
TSharedRef<SWidget> MakeRsParentClassControls(UBlueprint* Blueprint);

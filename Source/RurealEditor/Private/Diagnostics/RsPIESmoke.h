#pragma once

#include "CoreMinimal.h"

/** 专用无人值守进程：在真实 PIE 中检查脚本 Actor 和三个子系统，等自然清理完毕再退出。 */
void RurealRunPIESmokeTest();

/** 模块卸载时停止 ticker 并解绑编辑器事件，不结束其它 PIE 会话。 */
void RurealDetachPIESmokeTest();

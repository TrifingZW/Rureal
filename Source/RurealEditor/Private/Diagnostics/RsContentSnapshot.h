#pragma once

#include "Containers/Array.h"
#include "Containers/UnrealString.h"
#include "Logging/LogMacros.h"

DECLARE_LOG_CATEGORY_EXTERN(LogRurealContentSnapshot, Log, All);

namespace RurealContentSnapshot
{
	/** 获取项目内容快照的绝对输出路径。 */
	FString GetSnapshotPath(const TCHAR* FileName);

	/** 排序并发布快照；文件未变化也返回成功，写入或替换失败则返回 false。 */
	bool Publish(const FString& Output, const TCHAR* Header, TArray<FString>& Rows);

	/** 导出碰撞通道与配置名称；供控制台命令和自动化共同调用。 */
	bool ExportCollision();

	/** 导出 Gameplay Tags。 */
	bool ExportGameplayTags();

	/** 导出已保存的 String Table 资产与键。 */
	bool ExportStringTables(const FString& Output = GetSnapshotPath(TEXT("StringTables.tsv")));

	/** 导出主资产 ID 与路径；要求资产管理器已完成初始扫描。 */
	bool ExportPrimaryAssets(const FString& Output = GetSnapshotPath(TEXT("PrimaryAssets.tsv")));
}

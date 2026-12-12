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

	/** 校验 Rust 名称空间后才发布；冲突的注册表不替换上次成功的快照。 */
	bool PublishCatalog(const FString& Output, const TCHAR* Header, TArray<FString>& Rows);

	/** 从生产注册表收集行，不写文件。负例可保留冲突原文，不能作为已发布快照。 */
	bool CollectCollision(TArray<FString>& Rows);
	bool CollectGameplayTags(TArray<FString>& Rows);

	/** 导出碰撞通道与配置名称；供控制台命令和自动化共同调用。 */
	bool ExportCollision(const FString& Output = GetSnapshotPath(TEXT("Collision.tsv")));

	/** 导出包括隐式父级在内的 Gameplay Tags。 */
	bool ExportGameplayTags(const FString& Output = GetSnapshotPath(TEXT("GameplayTags.tsv")));

	/** 导出已保存的 String Table 资产与键。 */
	bool ExportStringTables(const FString& Output = GetSnapshotPath(TEXT("StringTables.tsv")));

	/** 导出主资产 ID 与路径；要求资产管理器已完成初始扫描。 */
	bool ExportPrimaryAssets(const FString& Output = GetSnapshotPath(TEXT("PrimaryAssets.tsv")));
}

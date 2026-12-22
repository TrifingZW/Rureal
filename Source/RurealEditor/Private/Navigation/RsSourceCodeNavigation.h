#pragma once

#include "SourceCodeNavigation.h"

class UClass;

/** 将引擎的源码导航请求路由到 Rust 源文件。 */
class RUREALEDITOR_API FRsSourceCodeNavigation : public ISourceCodeNavigationHandler
{
public:
	/** 打开脚本类的 Rust 声明；失败时记录通知并返回 false。 */
	static bool OpenClass(const UClass* Class);

	/** 在项目与插件 Rust 目录中定位脚本类的源文件与行号。 */
	static bool FindClassSource(const UClass* Class, FString& OutFile, int32& OutLine);

	/** 沿继承链查找最近的 Rust 脚本类。 */
	static const UClass* ResolveScriptClass(const UClass* Class);

	/** 在默认 IDE 中打开指定源文件。 */
	static bool OpenFile(const FString& File, int32 Line = 1);

	/** 清空源码位置缓存；热重载后调用。 */
	static void InvalidateCache();

	virtual bool CanNavigateToClass(const UClass* Class) override;
	virtual bool NavigateToClass(const UClass* Class) override;
};

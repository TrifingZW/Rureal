#pragma once

#include "CoreMinimal.h"
#include "KismetCompiler.h"

class URsBlueprint;

/**
 * 用于承载 Rust 脚本类的内存中蓝图的 Kismet 编译器上下文。
 *
 * 类布局由 Rust 定义并由运行时宿主重建，因此标准蓝图编译阶段不得清除或重新生成它。
 */
class FRsCompilerContext : public FKismetCompilerContext
{
public:
	FRsCompilerContext(URsBlueprint* InBlueprint, FCompilerResultsLog& InMessageLog, const FKismetCompilerOptions& InCompileOptions);

protected:
	using Super = FKismetCompilerContext;

	virtual void SpawnNewClass(const FString& NewClassName) override;
	virtual void CleanAndSanitizeClass(UBlueprintGeneratedClass* ClassToClean, UObject*& InOldCDO) override;
	virtual void CreateClassVariablesFromBlueprint() override;
	virtual void CreateFunctionList() override;
	virtual void CopyTermDefaultsToDefaultObject(UObject* DefaultObject) override;
	virtual void FinishCompilingClass(UClass* Class) override;
};

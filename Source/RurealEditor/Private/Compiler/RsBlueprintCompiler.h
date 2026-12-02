#pragma once

#include "CoreMinimal.h"
#include "KismetCompilerModule.h"

/** 保持 Rust 所拥有的蓝图类不被破坏的 Kismet 编译器。 */
class FRsBlueprintCompiler : public IBlueprintCompiler
{
public:
	virtual bool CanCompile(const UBlueprint* Blueprint) override;
	virtual void Compile(UBlueprint* Blueprint, const FKismetCompilerOptions& CompileOptions, FCompilerResultsLog& Results) override;
};

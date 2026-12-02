#include "Compiler/RsBlueprintCompiler.h"

#include "Compiler/RsCompilerContext.h"
#include "Engine/Blueprint.h"
#include "Types/RsBlueprint.h"

bool FRsBlueprintCompiler::CanCompile(const UBlueprint* Blueprint)
{
	return Blueprint != nullptr && Blueprint->IsA<URsBlueprint>();
}

void FRsBlueprintCompiler::Compile(UBlueprint* Blueprint, const FKismetCompilerOptions& CompileOptions, FCompilerResultsLog& Results)
{
	URsBlueprint* RsBlueprint = CastChecked<URsBlueprint>(Blueprint);
	TSharedRef<FRsCompilerContext> Compiler = MakeShared<FRsCompilerContext>(RsBlueprint, Results, CompileOptions);
	Compiler->Compile();
}

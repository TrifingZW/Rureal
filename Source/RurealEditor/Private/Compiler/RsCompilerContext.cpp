#include "Compiler/RsCompilerContext.h"

#include "Engine/Blueprint.h"
#include "Engine/DynamicBlueprintBinding.h"
#include "Engine/SimpleConstructionScript.h"
#include "Kismet2/CompilerResultsLog.h"
#include "Types/RsBlueprint.h"
#include "Types/RsClass.h"

FRsCompilerContext::FRsCompilerContext(URsBlueprint* InBlueprint, FCompilerResultsLog& InMessageLog, const FKismetCompilerOptions& InCompileOptions)
	: FKismetCompilerContext(InBlueprint, InMessageLog, InCompileOptions)
{
}

void FRsCompilerContext::SpawnNewClass(const FString& NewClassName)
{
	if (URsClass* ExistingClass = Cast<URsClass>(Blueprint->GeneratedClass))
	{
		NewClass = ExistingClass;
		Blueprint->SkeletonGeneratedClass = ExistingClass;
		return;
	}

	Super::SpawnNewClass(NewClassName);
}

void FRsCompilerContext::CleanAndSanitizeClass(UBlueprintGeneratedClass* ClassToClean, UObject*& InOldCDO)
{
	if (URsClass* ScriptClass = Cast<URsClass>(ClassToClean))
	{
		// 布局由 Rust 掌控；保留该类及其生成的成员。
		NewClass = ScriptClass;
		InOldCDO = ScriptClass->GetDefaultObject(false);
		return;
	}

	Super::CleanAndSanitizeClass(ClassToClean, InOldCDO);
}

void FRsCompilerContext::CreateClassVariablesFromBlueprint()
{
	// Rust 属性由 FRurealRuntimeHost::CompileScriptClass 重建。
}

void FRsCompilerContext::CreateFunctionList()
{
	// Rust 函数由 FRurealRuntimeHost::CompileScriptClass 重建。
}

void FRsCompilerContext::CopyTermDefaultsToDefaultObject(UObject* DefaultObject)
{
	// Rust 类的默认对象由运行时宿主完成收尾。
}

void FRsCompilerContext::FinishCompilingClass(UClass* Class)
{
	Blueprint->Status = BS_UpToDate;

	if (URsClass* ScriptClass = Cast<URsClass>(Class))
	{
		ScriptClass->ClassGeneratedBy = Blueprint;
		if (Blueprint->GeneratedClass == ScriptClass)
		{
			// The host owns this layout, including a null SCS after the last declaration
			// was removed. Do not import a stale editor placeholder or append overrides.
			Blueprint->SkeletonGeneratedClass = ScriptClass;
			Blueprint->SimpleConstructionScript = ScriptClass->SimpleConstructionScript;
			Blueprint->ComponentClassOverrides = ScriptClass->ComponentClassOverrides;

			// Kismet's non-virtual BuildDynamicBindingObjects clears the array after this
			// callback when a consolidated graph exists. Keep host-owned transient bindings
			// (including the adapter policy), but never overwrite a freshly rebuilt binding.
			if (ConsolidatedEventGraph && !ScriptClass->DynamicBindingObjects.IsEmpty())
			{
				TArray<TWeakObjectPtr<UDynamicBlueprintBinding>> Saved;
				for (UDynamicBlueprintBinding* Binding : ScriptClass->DynamicBindingObjects)
				{
					if (IsValid(Binding) && Binding->GetOuter() == ScriptClass && Binding->HasAnyFlags(RF_Transient))
					{
						Saved.Add(Binding);
					}
				}
				AddPostCDOCompiledStep([Saved = MoveTemp(Saved)](const UObject::FPostCDOCompiledContext&, UObject* CDO)
				{
					URsClass* Owner = IsValid(CDO) ? Cast<URsClass>(CDO->GetClass()) : nullptr;
					for (const TWeakObjectPtr<UDynamicBlueprintBinding>& Weak : Saved)
					{
						UDynamicBlueprintBinding* Binding = Weak.Get();
						if (Owner && Binding && Binding->GetOuter() == Owner
							&& !UBlueprintGeneratedClass::GetDynamicBindingObject(Owner, Binding->GetClass()))
						{
							Owner->DynamicBindingObjects.Add(Binding);
						}
					}
				});
			}
		}
	}
}

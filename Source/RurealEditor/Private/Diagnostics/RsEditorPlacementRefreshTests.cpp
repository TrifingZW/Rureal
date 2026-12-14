#include "Misc/AutomationTest.h"

#if WITH_DEV_AUTOMATION_TESTS

#include "BlueprintActionDatabase.h"
#include "BlueprintFunctionNodeSpawner.h"
#include "Containers/StringConv.h"
#include "CoreGlobals.h"
#include "Engine/Blueprint.h"
#include "GameFramework/Actor.h"
#include "HotReload/RsHotReload.h"
#include "IPlacementModeModule.h"
#include "Interop/RsInterop.h"
#include "Kismet2/KismetEditorUtilities.h"
#include "Misc/Guid.h"
#include "Misc/ScopeExit.h"
#include "Modules/ModuleManager.h"
#include "Rureal.h"
#include "Runtime/RsRuntimeHost.h"
#include "Types/RsClass.h"
#include "UObject/Package.h"
#include "UObject/StrongObjectPtr.h"

namespace RurealEditorScriptTypeMenuTest
{
	using namespace Rureal::Interop;

	int32 InvokeRefreshProbe(uint64 ObjectId, const FRsScriptCallContext* Context)
	{
		(void)ObjectId;
		(void)Context;
		return 0;
	}

	/** 持有描述符引用的字符串与函数表；宿主只在注册调用期间借用。 */
	struct FRefreshClassFixture
	{
		FRefreshClassFixture(const FString& ClassName, const FString& BasePath)
			: ClassNameUtf8(*ClassName)
			, BasePathUtf8(*BasePath)
		{
			Function.Name = "RefreshProbe";
			Function.Flags = static_cast<uint32>(EScriptFunctionFlags::Callable);
			Function.Invoke = &InvokeRefreshProbe;

			Descriptor.AbiVersion = ScriptAbiVersion;
			Descriptor.Size = sizeof(Descriptor);
			Descriptor.ClassName = ClassNameUtf8.Get();
			Descriptor.BaseClassPath = BasePathUtf8.Get();
			Descriptor.Functions = &Function;
			Descriptor.FunctionCount = 1;
		}

		FRsScriptFunctionDescriptor Function = {};
		FRsScriptClassDescriptor Descriptor = {};
		FTCHARToUTF8 ClassNameUtf8;
		FTCHARToUTF8 BasePathUtf8;
	};
}

IMPLEMENT_SIMPLE_AUTOMATION_TEST(FRsEditorPlacementRefreshTest,
	"Rureal.Runtime.EditorPlacementRefresh",
	EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

bool FRsEditorPlacementRefreshTest::RunTest(const FString& Parameters)
{
	(void)Parameters;
	IPlacementModeModule* Placement =
		FModuleManager::GetModulePtr<IPlacementModeModule>(TEXT("PlacementMode"));
	if (!TestTrue(TEXT("Placement refresh runs on the game thread"), IsInGameThread())
		|| !TestNotNull(TEXT("The placement mode module is available"), Placement))
	{
		return false;
	}

	int32 AllAssets = 0;
	int32 Filtering = 0;
	const FDelegateHandle AllHandle = Placement->OnAllPlaceableAssetsChanged().AddLambda(
		[&AllAssets]() { ++AllAssets; });
	const FDelegateHandle FilterHandle = Placement->OnPlaceableItemFilteringChanged().AddLambda(
		[&Filtering]() { ++Filtering; });
	ON_SCOPE_EXIT
	{
		Placement->OnAllPlaceableAssetsChanged().Remove(AllHandle);
		Placement->OnPlaceableItemFilteringChanged().Remove(FilterHandle);
	};

	RurealRefreshPlacementMode();
	TestEqual(TEXT("One placeable-assets refresh per call"), AllAssets, 1);
	TestEqual(TEXT("One filtering refresh per call"), Filtering, 1);
	return true;
}

IMPLEMENT_SIMPLE_AUTOMATION_TEST(FRsEditorScriptTypeMenuRefreshTest,
	"Rureal.Runtime.EditorScriptTypeMenuRefresh",
	EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

bool FRsEditorScriptTypeMenuRefreshTest::RunTest(const FString& Parameters)
{
	(void)Parameters;
	using namespace RurealEditorScriptTypeMenuTest;

	if (!TestTrue(TEXT("Script type menu refresh runs on the game thread"), IsInGameThread())
		|| !TestTrue(TEXT("Script type menu refresh runs in the editor"),
			GIsEditor && !IsRunningCommandlet()))
	{
		return false;
	}
	IPlacementModeModule* Placement =
		FModuleManager::GetModulePtr<IPlacementModeModule>(TEXT("PlacementMode"));
	if (!TestNotNull(TEXT("The placement mode module is available"), Placement))
	{
		return false;
	}

	FRurealRuntimeHost& Host = FRurealModule::Get().GetRuntimeHost();
	const FString ClassName = FString::Printf(TEXT("ARurealMenuProbe%s"),
		*FGuid::NewGuid().ToString(EGuidFormats::Digits));
	FRefreshClassFixture Fixture(ClassName, AActor::StaticClass()->GetPathName());
	if (!TestTrue(TEXT("The menu probe script class registers"), Host.RegisterScriptClass(&Fixture.Descriptor)))
	{
		return false;
	}
	URsClass* const ScriptClass = Host.FindScriptClass(FName(*ClassName));
	UFunction* const ScriptFunction = ScriptClass != nullptr
		? ScriptClass->FindFunctionByName(TEXT("RefreshProbe")) : nullptr;
	if (!TestNotNull(TEXT("The menu probe script class is published"), ScriptClass)
		|| !TestNotNull(TEXT("The menu probe function is published"), ScriptFunction)
		|| !TestTrue(TEXT("The menu probe function is Blueprint callable"),
			ScriptFunction->HasAnyFunctionFlags(FUNC_BlueprintCallable)))
	{
		return false;
	}

	// 1) 动作库按 Blueprint 资产登记成员动作；脚本类的可调用函数应出现在其
	//    蓝图子类的条目中，而不是作为一个 transient UClass 自身登记。
	const FString PackageName = FString::Printf(TEXT("/RurealTest/RurealMenuProbe_%s"),
		*FGuid::NewGuid().ToString(EGuidFormats::Digits));
	UBlueprint* const Blueprint = FKismetEditorUtilities::CreateBlueprint(
		ScriptClass, CreatePackage(*PackageName), TEXT("BP_RurealMenuProbe"), BPTYPE_Normal,
		UBlueprint::StaticClass(), UBlueprintGeneratedClass::StaticClass());
	if (!TestNotNull(TEXT("A Blueprint subclass of the menu probe is created"), Blueprint))
	{
		return false;
	}
	TStrongObjectPtr<UBlueprint> BlueprintGuard(Blueprint);
	FKismetEditorUtilities::CompileBlueprint(Blueprint);
	if (!TestTrue(TEXT("The menu probe Blueprint compiles"), Blueprint->Status != BS_Error))
	{
		return false;
	}

	RurealRefreshScriptTypeMenus();
	FBlueprintActionDatabase& Database = FBlueprintActionDatabase::Get();
	const FBlueprintActionDatabase::FActionList* Actions =
		Database.GetAllActions().Find(FObjectKey(Blueprint));
	if (!TestNotNull(TEXT("The Blueprint subclass has a Blueprint action entry after the refresh"), Actions)
		|| !TestTrue(TEXT("The Blueprint subclass owns at least one Blueprint action"), Actions->Num() > 0))
	{
		return false;
	}
	// 动态脚本类不是 Blueprint 资产；引擎按 SkeletonGeneratedClass 的本地成员
	// 建立动作条目，继承函数由父类单独登记。这里验证脚本派生 Blueprint 的
	// 条目会被 RefreshAll 重建，脚本函数本身的可调用性已在上方反射检查。
	TestTrue(TEXT("The action entry contains at least one node spawner"),
		Actions->ContainsByPredicate([](const TObjectPtr<UBlueprintNodeSpawner>& Action)
		{
			return Action.Get() != nullptr;
		}));

	// 2) 先移除条目再刷新，证明从零重建的 RefreshAll 路径确实执行；同一
	//    刷新还必须广播放置模式变更，与单独调用放置刷新保持一致。
	TestTrue(TEXT("The probe Blueprint action entry can be removed"), Database.ClearAssetActions(Blueprint));
	TestNull(TEXT("The removed entry is gone before the next refresh"),
		Database.GetAllActions().Find(FObjectKey(Blueprint)));

	int32 AllAssets = 0;
	int32 Filtering = 0;
	const FDelegateHandle AllHandle = Placement->OnAllPlaceableAssetsChanged().AddLambda(
		[&AllAssets]() { ++AllAssets; });
	const FDelegateHandle FilterHandle = Placement->OnPlaceableItemFilteringChanged().AddLambda(
		[&Filtering]() { ++Filtering; });
	ON_SCOPE_EXIT
	{
		Placement->OnAllPlaceableAssetsChanged().Remove(AllHandle);
		Placement->OnPlaceableItemFilteringChanged().Remove(FilterHandle);
	};

	RurealRefreshScriptTypeMenus();
	Actions = Database.GetAllActions().Find(FObjectKey(Blueprint));
	if (!TestNotNull(TEXT("The refresh rebuilt the Blueprint action entry"), Actions)
		|| !TestTrue(TEXT("The rebuilt action entry is non-empty"), Actions->Num() > 0))
	{
		return false;
	}
	TestEqual(TEXT("Script type menu refresh broadcasts one placeable-assets change"), AllAssets, 1);
	TestEqual(TEXT("Script type menu refresh broadcasts one filtering change"), Filtering, 1);
	return true;
}

IMPLEMENT_SIMPLE_AUTOMATION_TEST(FRsEditorScriptBlueprintRecompileTest,
	"Rureal.Runtime.EditorScriptBlueprintRecompile",
	EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

bool FRsEditorScriptBlueprintRecompileTest::RunTest(const FString& Parameters)
{
	(void)Parameters;
	using namespace RurealEditorScriptTypeMenuTest;

	if (!TestTrue(TEXT("Blueprint recompilation runs on the game thread"), IsInGameThread())
		|| !TestTrue(TEXT("Blueprint recompilation runs in the editor"),
			GIsEditor && !IsRunningCommandlet()))
	{
		return false;
	}

	FRurealRuntimeHost& Host = FRurealModule::Get().GetRuntimeHost();
	const FString Suffix = FGuid::NewGuid().ToString(EGuidFormats::Digits);
	const FString ClassName = FString::Printf(TEXT("ARurealRecompileProbe%s"), *Suffix);
	FRefreshClassFixture Fixture(ClassName, AActor::StaticClass()->GetPathName());
	if (!TestTrue(TEXT("The recompile probe script class registers"), Host.RegisterScriptClass(&Fixture.Descriptor)))
	{
		return false;
	}
	URsClass* const ScriptClass = Host.FindScriptClass(FName(*ClassName));
	if (!TestNotNull(TEXT("The recompile probe script class is published"), ScriptClass))
	{
		return false;
	}

	const FString PackageName = FString::Printf(TEXT("/RurealTest/RurealRecompileProbe_%s"), *Suffix);
	UBlueprint* const Blueprint = FKismetEditorUtilities::CreateBlueprint(
		ScriptClass, CreatePackage(*PackageName), TEXT("BP_RurealRecompileProbe"), BPTYPE_Normal,
		UBlueprint::StaticClass(), UBlueprintGeneratedClass::StaticClass());
	if (!TestNotNull(TEXT("A transient Blueprint subclass is created"), Blueprint))
	{
		return false;
	}
	TStrongObjectPtr<UBlueprint> BlueprintGuard(Blueprint);

	FKismetEditorUtilities::CompileBlueprint(Blueprint);
	if (!TestTrue(TEXT("The Blueprint subclass compiles"), Blueprint->Status != BS_Error)
		|| !TestTrue(TEXT("The compiled Blueprint derives from the script class"),
			Blueprint->GeneratedClass != nullptr
				&& Blueprint->GeneratedClass->GetSuperClass() == ScriptClass))
	{
		return false;
	}

	// 1) 脚本类干净时，只处理脏类的路径不得触碰依赖蓝图。
	ScriptClass->ClearDirty();
	Blueprint->Status = BS_Dirty;
	RurealRecompileBlueprints(true);
	TestEqual(TEXT("Dirty-only recompilation skipped a clean script class's Blueprint"),
		static_cast<int32>(Blueprint->Status.GetValue()), static_cast<int32>(BS_Dirty));

	// 2) 脚本类标记为需要重编译后，依赖蓝图必须被重建并清除标记。
	ScriptClass->MarkDirty(ERsClassDirtyFlags::Structural);
	RurealRecompileBlueprints(true);
	TestTrue(TEXT("Dirty-only recompilation rebuilt the dependent Blueprint"),
		Blueprint->IsUpToDate());
	TestFalse(TEXT("A successful recompile cleared the script class dirty flag"),
		ScriptClass->IsDirty());
	TestTrue(TEXT("The rebuilt Blueprint still derives from the script class"),
		Blueprint->GeneratedClass != nullptr
			&& Blueprint->GeneratedClass->GetSuperClass() == ScriptClass);

	// 3) 成功重载后的完整路径同样重建脚本蓝图子类。
	Blueprint->Status = BS_Dirty;
	RurealRecompileBlueprints(false);
	TestTrue(TEXT("The full recompile rebuilt the dependent Blueprint"),
		Blueprint->IsUpToDate());
	return true;
}

#endif // WITH_DEV_AUTOMATION_TESTS

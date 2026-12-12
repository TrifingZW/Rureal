#pragma once

#include "CoreMinimal.h"
#include "Engine/BlueprintGeneratedClass.h"
#include "Interop/RsInterop.h"
#include "RsClass.generated.h"

class ARsReplicationActor;

/** 需要依赖蓝图重新编译的结构性变更。 */
enum class ERsClassDirtyFlags : uint8
{
	None = 0,
	Structural = 1 << 0,
	Constructor = 1 << 1,
};
ENUM_CLASS_FLAGS(ERsClassDirtyFlags)

/** 由 Rust 脚本类描述符生成的蓝图级类；其 UObject 名称带 `_C` 后缀。 */
UCLASS()
class RUREAL_API URsClass : public UBlueprintGeneratedClass
{
	GENERATED_BODY()

public:
	/** 受管类的类构造函数；委托给第一个原生构造函数并创建 Rust 部分。 */
	static void ManagedRsConstructor(const FObjectInitializer& ObjectInitializer);

	/** 设置 Rust 侧使用的描述符名称；UObject 名称会追加 `_C`。 */
	void SetScriptClassName(const FName& InScriptClassName)
	{
		ScriptClassName = InScriptClassName;
	}

	/** 返回 Rust 侧使用的描述符名称，不含生成的类后缀。 */
	const FName& GetScriptClassName() const
	{
		return ScriptClassName;
	}

	/** 将类标记为需要重新编译依赖蓝图。 */
	void MarkDirty(ERsClassDirtyFlags InDirtyFlags)
	{
		DirtyFlags |= InDirtyFlags;
	}

	/** 依赖蓝图重建完成后清除待处理的重编译标记。 */
	void ClearDirty()
	{
		DirtyFlags = ERsClassDirtyFlags::None;
	}

	/** 是否存在待处理的依赖蓝图重编译。 */
	bool IsDirty() const
	{
		return DirtyFlags != ERsClassDirtyFlags::None;
	}

	/** 当前待处理的重编译标记。 */
	ERsClassDirtyFlags GetDirtyFlags() const
	{
		return DirtyFlags;
	}

	/** 脚本类由 Rust 定义，因此其名称对网络复制保持稳定。 */
	virtual bool IsFullNameStableForNetworking() const override
	{
		return true;
	}

	/** 脚本类由 Rust 定义，因此其名称对网络复制保持稳定。 */
	virtual bool IsNameStableForNetworking() const override
	{
		return true;
	}

	/** 所属蓝图被复制时重建生成的类。 */
	virtual void PostDuplicate(bool bDuplicateForPIE) override;

	/** 编译期间、首次 Link 前调用；只复制字段名与模块期回调，不借用注册期描述符。 */
	bool ConfigureCustomReplication(const Rureal::Interop::FRsScriptClassDescriptor& Descriptor, FString& OutError);

	/** 撤销注册时解绑，保留存量布局的位序，以便剩余对象按全关闭处理。 */
	void UnbindCustomReplication() { CustomReplicationCallback = nullptr; }

	/** 初始化或刷新实际 Actor 上的脚本条件；InitialState 为空表示 PreReplication。 */
	static void ApplyReplicationConditions(const ARsReplicationActor& Instance, FCustomPropertyConditionState* InitialState);

	/** 重算本类复制属性数，并在创建复制布局前排除没有实例钩子的自定义属性。 */
	virtual void Link(FArchive& Ar, bool bRelinkExistingProperties) override;

	/** 类被清除时重置延迟构造状态。 */
	virtual void PurgeClass(bool bRecompilingOnLoad) override;

#if WITH_EDITOR
	/** 解析原型对象，跳过仅编辑器使用的场景根占位对象。 */
	virtual UObject* FindArchetype(const UClass* ArchetypeClass, const FName ArchetypeName) const override;
#endif

	/** 类默认对象创建期间为 true。 */
	bool bDeferredCreation = false;


private:
	/** 来自 Rust 描述符的逻辑类名。 */
	UPROPERTY()
	FName ScriptClassName;

	/** Custom 子序列按描述符顺序编号；PIE 副本保留位序，不复制或序列化 DLL 地址。 */
	UPROPERTY()
	TArray<FName> CustomReplicationProperties;

	Rureal::Interop::FScriptCustomReplicationFn CustomReplicationCallback = nullptr;

	/** 仅编辑器使用的重编译状态；按设计不参与序列化。 */
	ERsClassDirtyFlags DirtyFlags = ERsClassDirtyFlags::None;
};

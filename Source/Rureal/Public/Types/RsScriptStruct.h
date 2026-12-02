#pragma once

#include "CoreMinimal.h"
#include "StructUtils/UserDefinedStruct.h"
#include "RsScriptStruct.generated.h"

/** 由 Rust #[ustruct] 描述符创建的 UUserDefinedStruct。 */
UCLASS()
class RUREAL_API URsScriptStruct : public UUserDefinedStruct
{
	GENERATED_BODY()

public:
	/** 将已注册的 Rust 默认值拷贝到每个新实例。 */
	virtual void InitializeStruct(void* Dest, int32 ArrayDim = 1) const override;

	/** 在不重新初始化内存的前提下应用标量与字符串默认值。 */
	void ApplyDefaults(void* Dest, int32 ArrayDim) const;

	/** 保存从 Rust 描述符捕获的字段默认值。 */
	void SetFieldDefaults(const TMap<FName, double>& InNumericDefaults, const TMap<FName, FString>& InStringDefaults);

	/** 参与用户定义结构体的编辑器生命周期。 */
	void InitializeScriptStruct();

#if WITH_EDITOR
	/** 在依赖对象重建期间保持原有内存布局存活。 */
	void PrepareForRecompile();
#endif

private:
	/** 根据当前字段布局与 Rust 默认值构建默认实例。 */
	void InitializeStructDefaults();

	TMap<FName, double> NumericDefaults;
	TMap<FName, FString> StringDefaults;

	/** 供用户定义结构体机制使用的原始默认实例。 */
	TUniquePtr<uint8[]> StructDefaults;
};

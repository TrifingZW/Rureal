#pragma once

#include "CoreMinimal.h"
#include "Engine/UserDefinedEnum.h"
#include "RsEnum.generated.h"

/** 由 Rust #[uenum] 描述符创建的 UUserDefinedEnum。 */
UCLASS()
class RUREAL_API URsEnum : public UUserDefinedEnum
{
	GENERATED_BODY()

public:
	/** Rust 枚举生成规范名称，不附带用户定义枚举的 `::` 修饰。 */
	virtual FString GenerateFullEnumName(const TCHAR* InEnumName) const override
	{
		return UEnum::GenerateFullEnumName(InEnumName);
	}

	/** 脚本枚举的名称对网络复制保持稳定。 */
	virtual bool IsFullNameStableForNetworking() const override
	{
		return true;
	}

	/** 脚本枚举的名称对网络复制保持稳定。 */
	virtual bool IsNameStableForNetworking() const override
	{
		return true;
	}
};

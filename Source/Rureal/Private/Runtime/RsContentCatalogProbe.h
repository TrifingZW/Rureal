#pragma once

#include "Subsystems/GameInstanceSubsystem.h"
#include "RsContentCatalogProbe.generated.h"

/**
 * 一次性 Cook 后 catalog 查询。只在显式请求的 Game 进程创建，不注册命令、
 * 不修改配置或注册表，也不要求项目有 Rust 脚本模块。
 */
UCLASS(Transient, NotBlueprintable)
class URsContentCatalogProbe final : public UGameInstanceSubsystem
{
	GENERATED_BODY()

public:
	virtual bool ShouldCreateSubsystem(UObject* Outer) const override;
	virtual void Initialize(FSubsystemCollectionBase& Collection) override;
};

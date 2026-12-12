#pragma once

#include "CoreMinimal.h"
#include "GameFramework/CheatManager.h"
#include "RurealCheatManagerExtension.generated.h"

/** 供 Rust 脚本类派生的 CheatManager 扩展基类。 */
UCLASS(Abstract)
class RUREAL_API URurealCheatManagerExtension : public UCheatManagerExtension
{
	GENERATED_BODY()

public:
	virtual void PostCDOContruct() override;
	virtual void BeginDestroy() override;

	/** 仅具体类的 CDO 可订阅。UE 会同步回放现存的 CheatManager。 */
	void RegisterExtension();

	/** 先停止接收新管理器，再从存活管理器中移除本 CDO 添加的扩展。 */
	void UnregisterExtension();

private:
	bool CanRegisterExtension() const;
	void OnCheatManagerCreated(UCheatManager* Manager);

	FDelegateHandle ManagerCreatedHandle;
	TArray<TWeakObjectPtr<URurealCheatManagerExtension>> OwnedExtensions;
	bool bRegistering = false;
	bool bUnregistering = false;
	bool bListening = false;
};

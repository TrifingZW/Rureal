#pragma once

#include "CoreMinimal.h"
#include "EditorSubsystem.h"
#include "RurealEditorSubsystem.generated.h"

/** 供 Rust 脚本类派生的编辑器子系统基类。 */
UCLASS(Blueprintable, BlueprintType, Abstract)
class RUREALEDITOR_API URurealEditorSubsystem : public UEditorSubsystem
{
	GENERATED_BODY()

public:
	virtual void Initialize(FSubsystemCollectionBase& Collection) override;
	virtual void Deinitialize() override;
	virtual bool ShouldCreateSubsystem(UObject* Outer) const override;

protected:
	UFUNCTION(BlueprintNativeEvent, meta = (ScriptName = "ShouldCreateSubsystem"))
	bool K2_ShouldCreateSubsystem(UObject* SubsystemOuter) const;

	UFUNCTION(BlueprintImplementableEvent, meta = (ScriptName = "ReceiveInitialize"))
	void ReceiveInitialize();

	UFUNCTION(BlueprintImplementableEvent, meta = (ScriptName = "ReceiveDeinitialize"))
	void ReceiveDeinitialize();
};

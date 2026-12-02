#include "Extensions/RurealEditorSubsystem.h"

bool URurealEditorSubsystem::K2_ShouldCreateSubsystem_Implementation(UObject* SubsystemOuter) const
{
	(void)SubsystemOuter;
	return true;
}

void URurealEditorSubsystem::Initialize(FSubsystemCollectionBase& Collection)
{
	Super::Initialize(Collection);
	ReceiveInitialize();
}

void URurealEditorSubsystem::Deinitialize()
{
	Super::Deinitialize();
	ReceiveDeinitialize();
}

bool URurealEditorSubsystem::ShouldCreateSubsystem(UObject* Outer) const
{
	if (!Super::ShouldCreateSubsystem(Outer))
	{
		return false;
	}

	return K2_ShouldCreateSubsystem(Outer);
}

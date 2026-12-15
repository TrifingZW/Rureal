#include "Assets/RsAssetTypeActions.h"

#include "Navigation/RsSourceCodeNavigation.h"
#include "RurealEditor.h"
#include "Settings/RsRurealEditorSettings.h"
#include "ToolMenu.h"
#include "ToolMenuSection.h"
#include "Types/RsBlueprint.h"
#include "Types/RsClass.h"

#include "Engine/Blueprint.h"

FText FRsAssetTypeActions_Blueprint::GetName() const
{
	return FText::FromString(TEXT("Rust Class"));
}

UClass* FRsAssetTypeActions_Blueprint::GetSupportedClass() const
{
	return URsBlueprint::StaticClass();
}

void FRsAssetTypeActions_Blueprint::OpenAssetEditor(
	const TArray<UObject*>& InObjects,
	TSharedPtr<class IToolkitHost> EditWithinLevelEditor)
{
	(void)EditWithinLevelEditor;

	const URsRurealEditorSettings* Settings = GetDefault<URsRurealEditorSettings>();
	if (Settings != nullptr && !Settings->bEnableSourceNavigation)
	{
		return;
	}

	for (UObject* Object : InObjects)
	{
		if (const UBlueprint* Blueprint = Cast<UBlueprint>(Object))
		{
			FRsSourceCodeNavigation::OpenClass(Blueprint->GeneratedClass);
		}
	}
}

bool FRsAssetTypeActions_Blueprint::SupportsOpenedMethod(
	const EAssetTypeActivationOpenedMethod OpenedMethod) const
{
	return OpenedMethod == EAssetTypeActivationOpenedMethod::Edit;
}

bool FRsAssetTypeActions_Blueprint::CanRename(const FAssetData& Asset, FText* OutErrorMsg) const
{
	return false;
}

bool FRsAssetTypeActions_Blueprint::CanDuplicate(const FAssetData& Asset, FText* OutErrorMsg) const
{
	return false;
}

bool FRsAssetTypeActions_Blueprint::CanLocalize() const
{
	return false;
}

void FRsAssetTypeActions_Blueprint::GetActions(const TArray<UObject*>& InObjects, FToolMenuSection& Section)
{
	FAssetTypeActions_Blueprint::GetActions(InObjects, Section);

	const URsRurealEditorSettings* Settings = GetDefault<URsRurealEditorSettings>();
	if (Settings != nullptr && !Settings->bEnableSourceNavigation)
	{
		return;
	}

	TArray<TWeakObjectPtr<URsBlueprint>> Blueprints;
	for (UObject* Object : InObjects)
	{
		if (URsBlueprint* Blueprint = Cast<URsBlueprint>(Object))
		{
			Blueprints.Add(Blueprint);
		}
	}

	if (Blueprints.IsEmpty())
	{
		return;
	}

	Section.AddMenuEntry(
		TEXT("RurealOpenSource"),
		FText::FromString(TEXT("Open Rust Source")),
		FText::FromString(TEXT("Open the Rust source file that declares this script class.")),
		FSlateIcon(),
		FUIAction(FExecuteAction::CreateLambda([Blueprints]()
		{
			for (const TWeakObjectPtr<URsBlueprint>& WeakBlueprint : Blueprints)
			{
				URsBlueprint* Blueprint = WeakBlueprint.Get();
				URsClass* ScriptClass = Blueprint != nullptr
					? Cast<URsClass>(Blueprint->GeneratedClass)
					: nullptr;
				if (ScriptClass != nullptr)
				{
					FRsSourceCodeNavigation::OpenClass(ScriptClass);
				}
			}
		})));
}

#include "Library/RurealEditorFunctionLibrary.h"

#include "Editor.h"
#include "HotReload/RsHotReload.h"
#include "Settings/RsRurealEditorSettings.h"

bool URurealEditorFunctionLibrary::IsAutomaticHotReloadEnabled()
{
	const URsRurealEditorSettings* Settings = GetDefault<URsRurealEditorSettings>();
	return Settings != nullptr && Settings->bEnableAutomaticHotReload;
}

bool URurealEditorFunctionLibrary::IsPIEActive()
{
	return GEditor != nullptr && (GEditor->PlayWorld != nullptr || GEditor->bIsSimulatingInEditor);
}

void URurealEditorFunctionLibrary::RequestHotReload()
{
	RurealRequestHotReload();
}

void URurealEditorFunctionLibrary::RecompileBlueprints()
{
	RurealRecompileBlueprints(false);
}

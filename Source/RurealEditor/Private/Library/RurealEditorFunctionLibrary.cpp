#include "Library/RurealEditorFunctionLibrary.h"

#include "Editor.h"
#include "HotReload/RsHotReload.h"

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

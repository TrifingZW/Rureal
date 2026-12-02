#include "RsBindsRegistry.h"
#include "Runtime/RsObjectId.h"

#include "Editor.h"
#include "Engine/Engine.h"

DECLARE_RUREAL_BINDER(Bind_URurealEditor)
{
	uint64 GetEditor()
	{
		return GEditor != nullptr ? Rureal::Interop::MakeObjectId(GEditor) : 0;
	}

	uint64 GetEngine()
	{
		return GEngine != nullptr ? Rureal::Interop::MakeObjectId(GEngine) : 0;
	}

	bool IsPIEActive()
	{
		return GEditor != nullptr && (GEditor->PlayWorld != nullptr || GEditor->bIsSimulatingInEditor);
	}

	void RequestEndPIE()
	{
		if (GEditor != nullptr)
		{
			GEditor->RequestEndPlayMap();
		}
	}

	BIND_RUREAL_FUNCTION(GetEditor)
	BIND_RUREAL_FUNCTION(GetEngine)
	BIND_RUREAL_FUNCTION(IsPIEActive)
	BIND_RUREAL_FUNCTION(RequestEndPIE)
}

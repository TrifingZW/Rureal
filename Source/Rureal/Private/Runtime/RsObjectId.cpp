#include "Runtime/RsObjectId.h"

#include "UObject/Object.h"
#include "UObject/UObjectArray.h"

namespace Rureal::Interop
{
	uint64 MakeObjectIdFromIndex(int32 Index)
	{
		if (Index <= 0)
		{
			return 0;
		}

		int32 Serial = 0;
		if (const FUObjectItem* Item = GUObjectArray.IndexToObject(Index))
		{
			Serial = Item->GetSerialNumber();
		}

		return (static_cast<uint64>(static_cast<uint32>(Serial)) << 32)
			| static_cast<uint64>(static_cast<uint32>(Index));
	}

	uint64 MakeObjectId(const UObject* Object)
	{
		return Object != nullptr ? MakeObjectIdFromIndex(Object->GetUniqueID()) : 0;
	}

	bool DecodeObjectId(uint64 ObjectId, int32& OutIndex, int32& OutSerial)
	{
		const uint32 Index = static_cast<uint32>(ObjectId & 0xffffffffu);
		if (Index == 0)
		{
			return false;
		}

		OutIndex = static_cast<int32>(Index);
		OutSerial = static_cast<int32>(static_cast<uint32>(ObjectId >> 32));
		return true;
	}
}

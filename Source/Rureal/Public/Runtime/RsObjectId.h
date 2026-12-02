#pragma once

#include "CoreMinimal.h"

class UObject;

namespace Rureal::Interop
{
	/**
	 * 生成稳定的对象 id：低 32 位为对象数组索引，高 32 位为槽位序列号。
	 *
	 * 序列号使弱引用在槽位被复用后失效，而不是静默指向新对象。
	 */
	RUREAL_API uint64 MakeObjectId(const UObject* Object);

	/** 由对象数组索引生成 id；用于对象删除监听器。 */
	RUREAL_API uint64 MakeObjectIdFromIndex(int32 Index);

	/** 拆解对象 id；索引无效时返回 false。 */
	RUREAL_API bool DecodeObjectId(uint64 ObjectId, int32& OutIndex, int32& OutSerial);
}

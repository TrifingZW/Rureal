#pragma once

#include "CoreMinimal.h"

class UObject;
class UObjectBase;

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

	/**
	 * 在对象存活期间记录索引与完整 id，供删除监听器在槽位序列号被清零后仍能识别对象。
	 */
	class RUREAL_API FRsTrackedObjectIds
	{
	public:
		/** 记录对象身份与原 id；Object 为空时仅按索引校验。 */
		void Track(const UObjectBase* Object, int32 Index, uint64 ObjectId);

		/** 取出并移除匹配的对象 id；对象身份不符或未记录时返回 0。 */
		uint64 Take(const UObjectBase* Object, int32 Index);

		/** 移除指定 id 的记录。 */
		void Untrack(uint64 ObjectId);

		/** 清空全部记录。 */
		void Reset();

	private:
		struct FEntry
		{
			const UObjectBase* Object = nullptr;
			uint64 ObjectId = 0;
		};

		FCriticalSection Mutex;
		TMap<int32, FEntry> ByIndex;
	};
}

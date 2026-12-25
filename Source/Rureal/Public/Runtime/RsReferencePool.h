#pragma once

#include "CoreMinimal.h"
#include "Containers/Queue.h"
#include "Runtime/RsObjectId.h"
#include "UObject/GCObject.h"
#include "UObject/ObjectPtr.h"
#include "UObject/UObjectArray.h"
#include "UObject/WeakObjectPtr.h"
#include "UObject/WeakObjectPtrTemplates.h"

class UObject;

/**
 * 在脚本句柄与垃圾回收器之间建立桥接的强引用池。
 *
 * 在此注册的对象仅在其强引用计数大于零时对 GC 可见；删除监听器会在对象
 * 死亡时移除对应条目。
 */
class RUREAL_API FRsReferencePool : public FGCObject, public FUObjectArray::FUObjectDeleteListener
{
public:
	FRsReferencePool();
	virtual ~FRsReferencePool() override;

	/** 向对象数组注册删除监听器。 */
	void Initialize();

	/** 注销监听器并清空所有池条目。 */
	void Shutdown();

	/** 将对象注册到池中；返回其脚本 id（失败时为 0）。 */
	uint64 RegisterObject(UObject* Object);

	/** 宿主侧查找；对象已删除时返回空。 */
	UObject* FindObject(uint64 ObjectId) const;

	/** 增加一个强引用；对象未知时返回 false。 */
	bool AddStrong(uint64 ObjectId);

	/** 释放一个强引用；对象未知时返回 false。 */
	bool ReleaseStrong(uint64 ObjectId);

	/** 对象是否已注册且仍存活。 */
	bool IsObjectValid(uint64 ObjectId) const;

	/** 该对象 id 是否已有池条目。 */
	bool HasEntry(uint64 ObjectId) const;

	/** 当前强引用计数；对象未知时为零。 */
	int32 GetStrongCount(uint64 ObjectId) const;

	/** 已注册对象的数量。 */
	int32 Num() const;

	/**
	 * 在游戏线程处理并行清扫线程排队的删除。非游戏线程调用时为空操作，
	 * 重复排队的 id 在条目已移除后为空操作。
	 */
	void DrainDeletions();

	// FGCObject 接口
	virtual void AddReferencedObjects(FReferenceCollector& Collector) override;
	virtual FString GetReferencerName() const override;

	// FUObjectArray::FUObjectDeleteListener 接口
	virtual void NotifyUObjectDeleted(const UObjectBase* Object, int32 Index) override;
	virtual void OnUObjectArrayShutdown() override;

private:
	struct FEntry
	{
		TWeakObjectPtr<UObject> Object;
		int32 StrongCount = 0;
	};

	/** 仅在游戏线程移除条目。 */
	void ProcessDeletion(uint64 ObjectId);

	TMap<uint64, FEntry> Entries;
	Rureal::Interop::FRsTrackedObjectIds TrackedIds;
	/** 并行清扫线程只入队 id；Entries 仍由游戏线程独占。 */
	TQueue<uint64, EQueueMode::Mpsc> PendingDeletions;
	bool bInitialized = false;
};

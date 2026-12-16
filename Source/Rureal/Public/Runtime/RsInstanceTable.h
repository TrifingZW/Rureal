#pragma once

#include "CoreMinimal.h"
#include "Containers/Queue.h"
#include "Runtime/RsObjectId.h"
#include "UObject/UObjectArray.h"

/**
 * 将对象 id 映射到库分配存储的旁表。
 *
 * 删除监听器将对象销毁事件上报给所属库，使其能把存储标记为失效，并在进行中的
 * 占用（claim）释放后再延迟释放。
 */
class RUREAL_API FRsInstanceTable : public FUObjectArray::FUObjectDeleteListener
{
public:
	/** 删除回调，参数为对象 id 及其关联的存储。 */
	using FOnObjectDeletedFn = void (*)(uint64 ObjectId, void* Storage);

	FRsInstanceTable();
	virtual ~FRsInstanceTable() override;

	/** 以本类作为 UObject 类名注册删除监听器。 */
	void Initialize();

	/** 注销监听器并清空所有存储条目。 */
	void Shutdown();

	/** 注册在关联对象被销毁时触发的回调；重复注册被忽略。 */
	void RegisterDeletionCallback(FOnObjectDeletedFn Callback, uint64 EntryId = 0);

	/** Remove a callback only if it belongs to this entry (zero for native callers). */
	void UnregisterDeletionCallback(FOnObjectDeletedFn Callback, uint64 EntryId = 0);
	void RemoveEntryDeletionCallbacks(uint64 EntryId);

	/** 将库存储关联到指定对象 id。 */
	bool Attach(uint64 ObjectId, void* Storage);

	/** 移除并返回关联到指定对象 id 的存储。 */
	void* Detach(uint64 ObjectId);

	/** 返回关联到指定对象 id 的存储（若存在）。 */
	void* Find(uint64 ObjectId) const;

	/** 已关联的存储条目数量。 */
	int32 Num() const;

	/**
	 * 在游戏线程处理并行清扫线程排队的删除。非游戏线程调用时为空操作，
	 * 重复排队的 id 在条目已移除后为空操作。
	 */
	void DrainDeletions();

	// FUObjectArray::FUObjectDeleteListener 接口
	virtual void NotifyUObjectDeleted(const UObjectBase* Object, int32 Index) override;
	virtual void OnUObjectArrayShutdown() override;

private:
	struct FDeletionCallback
	{
		FOnObjectDeletedFn Function;
		uint64 EntryId;
	};

	/** 仅在游戏线程移除存储并调用回调。 */
	void ProcessDeletion(uint64 ObjectId);

	TMap<uint64, void*> StorageById;
	TArray<FDeletionCallback> DeletionCallbacks;
	Rureal::Interop::FRsTrackedObjectIds TrackedIds;
	/** 并行清扫线程只入队 id；存储和回调仍由游戏线程独占。 */
	TQueue<uint64, EQueueMode::Mpsc> PendingDeletions;
	bool bInitialized = false;
};

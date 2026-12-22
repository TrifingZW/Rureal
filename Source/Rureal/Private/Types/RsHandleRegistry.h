#pragma once

#include "CoreMinimal.h"
#include "UObject/WeakObjectPtrTemplates.h"

class UObject;

namespace Rureal::Internal
{
	/** Distinct failure codes returned by the keyed handle bindings. */
	enum class ERsHandleErrorCode : int32
	{
		Ok = 0,
		NotGameThread = 1,
		InvalidArgument = 2,
		HostUnavailable = 3,
		NotFound = 4,
		StaleEpoch = 5,
		MissingHandle = 6,
		KindMismatch = 7,
		DuplicateConflict = 8,
		RegistrationFailed = 9,
	};

	enum class ERsTypeHandleKind : uint8
	{
		Class,
		Struct,
		Enum,
		Interface,
		Delegate,
	};

	enum class ERsMemberHandleKind : uint8
	{
		Property,
		Function,
		Field,
		Component,
	};

	/** 会话内类型句柄；ReflectionEpoch 失效后必须重新解析。 */
	struct FRsTypeHandle
	{
		uint32 TypeId = 0;
		uint64 ReflectionEpoch = 0;
		ERsTypeHandleKind Kind = ERsTypeHandleKind::Class;
		FString CanonicalPath;
		FString ShortName;
		FString ModuleName;
		TWeakObjectPtr<UObject> ReflectionObject;

		bool IsValid() const
		{
			return TypeId != 0 && ReflectionEpoch != 0;
		}
	};

	/** 会话内类型成员句柄；与所属 TypeId 共享失效世代。 */
	struct FRsMemberHandle
	{
		uint32 MemberId = 0;
		uint32 TypeId = 0;
		uint64 ReflectionEpoch = 0;
		ERsMemberHandleKind Kind = ERsMemberHandleKind::Property;
		FString Name;
		FString CanonicalPath;

		bool IsValid() const
		{
			return MemberId != 0 && TypeId != 0 && ReflectionEpoch != 0;
		}
	};

	/**
	 * 宿主侧类型/成员句柄注册表。
	 *
	 * 规范路径与反射对象属于宿主；TypeId 与成员 id 只在当前模块会话有效。
	 * 世代递增使旧句柄失效但保留规范路径条目；模块卸载移除该模块的全部条目，
	 * 之后重新注册会分配新的 TypeId。
	 */
	class FRsHandleRegistry
	{
	public:
		FRsHandleRegistry() = default;

		uint64 GetReflectionEpoch() const { return ReflectionEpoch; }

		/** Synchronize the session epoch with the script reflection generation. */
		void SetReflectionEpoch(uint64 InEpoch);

		/** 递增会话反射世代；旧句柄立即失效，规范路径条目保留。 */
		uint64 BumpReflectionEpoch();

		/** 清空所有类型与成员并递增世代；下一个注册使用新的 TypeId。 */
		void ClearAll(bool bBumpEpoch = true);

		/** 当前模块入口作用域；用于为入口期间注册的类型记录归属。 */
		void BeginModule(const FString& ModuleName);
		void EndModule();
		FString GetActiveModule() const;


		bool RegisterType(
			const FString& CanonicalPath,
			const FString& ShortName,
			ERsTypeHandleKind Kind,
			UObject* ReflectionObject,
			FRsTypeHandle& OutHandle,
			FString& OutError,
			const FString& ModuleOverride = FString());

		bool RegisterMember(
			uint32 TypeId,
			const FString& Name,
			ERsMemberHandleKind Kind,
			FRsMemberHandle& OutHandle,
			FString& OutError);

		bool FindTypeByPath(const FString& CanonicalPath, FRsTypeHandle& OutHandle) const;
		bool FindTypeById(uint32 TypeId, FRsTypeHandle& OutHandle) const;
		bool FindMemberById(uint32 MemberId, FRsMemberHandle& OutHandle) const;
		bool FindMemberByName(uint32 TypeId, const FString& Name, ERsMemberHandleKind Kind, FRsMemberHandle& OutHandle) const;
		bool ValidateTypeHandle(const FRsTypeHandle& Handle) const;
		bool ValidateMemberHandle(const FRsMemberHandle& Handle) const;

		/** 移除一个类型及其成员；默认不改变世代（用于失败入口回滚）。 */
		bool RemoveType(uint32 TypeId, bool bBumpEpoch = false);
		int32 RemoveTypesByReflectionObject(const UObject* Object);
		/** 模块卸载清理；默认递增反射世代。 */
		int32 RemoveModule(const FString& ModuleName, bool bBumpEpoch = true);

		int32 GetNumTypes() const { return TypesById.Num(); }
		int32 GetNumMembers() const { return MembersById.Num(); }
		int32 GetNumTypesForModule(const FString& ModuleName) const;

	private:
		bool RemoveTypeInternal(uint32 TypeId);
		FRsTypeHandle MakeTypeHandle(const FRsTypeHandle& Entry) const;
		FRsMemberHandle MakeMemberHandle(const FRsMemberHandle& Entry) const;

		uint64 ReflectionEpoch = 1;
		uint32 NextTypeId = 1;
		uint32 NextMemberId = 1;
		TMap<FString, uint32> TypeIdByPath;
		TMap<uint32, FRsTypeHandle> TypesById;
		TMap<FString, uint32> MemberIdByKey;
		TMap<uint32, FRsMemberHandle> MembersById;
		TArray<FString> ActiveModules;
	};

	/** 每个宿主实例拥有独立的会话注册表，避免局部宿主清理影响全局宿主。 */
	FRsHandleRegistry& GetRsHandleRegistry(const void* HostOwner);
	void BumpAllRsHandleReflectionEpochs();
	void SyncAllRsHandleReflectionEpochs(uint64 Epoch);

	/** 排队脚本类描述符的模块归属；在编译或释放描述符时消费。 */
	void SetPendingScriptClassOwner(const void* Descriptor, const FString& ModuleName);
	FString FindPendingScriptClassOwner(const void* Descriptor);
	void ClearPendingScriptClassOwner(const void* Descriptor);

	/** 真实宿主生命周期钩子：装载/卸载时建立和撤销反射世代监听。 */
	void InstallRsHandleReflectionHooks(const void* HostOwner);
	void RemoveRsHandleReflectionHooks(const void* HostOwner);
}

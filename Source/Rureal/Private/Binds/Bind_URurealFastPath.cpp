#include "RsKeyedBinding.h"

#include "Binds/RsScriptAccess.h"
#include "Internal/RsRuntimeAccess.h"
#include "Runtime/RsObjectId.h"
#include "Runtime/RsRuntimeHost.h"

#include "GameFramework/Actor.h"
#include "Misc/EngineVersion.h"
#include "Misc/ScopeExit.h"
#include "Templates/AlignmentTemplates.h"
#include "UObject/Class.h"
#include "UObject/GarbageCollection.h"
#include "UObject/StrongObjectPtr.h"
#include "UObject/UObjectArray.h"
#include "UObject/UObjectIterator.h"
#include "UObject/UnrealType.h"

#include <atomic>

// 与普通原生实例调用共用宿主的布局、帧生命周期、结构槽校验和派发，不手造 FFrame。
namespace Bind_UReflection
{
	int32 DescribeCallFrameV1(const void* Function, const ANSICHAR* const* Names, int32 Count, int32* Out);
	void* CreateOwnedCallFrameV1(const void* Function, int32 Size, int32 Alignment, uint64* OutId);
	void ReleaseOwnedCallFrameV1(uint64 Id);
	int32 OwnedCallFrameLiveV1(uint64 Id, const void* Params, const void* Function);
	int32 OwnedCallFrameStructWidthV1(uint64 Id, const void* Params, int32 Offset, const ANSICHAR* Path, int32 Size);
	bool InvokeFunction(UObject* Context, UFunction* Function, uint8* Params, uint8* ReturnAddress);
}

/** 仅供显式手写入口选择。生成绑定既不探测这组键，也不按名字改写派发。 */
DECLARE_RUREAL_BINDER(Bind_URurealFastPath)
{
	namespace
	{
		std::atomic<uint64> GFastPathHits{0};
		std::atomic<uint64> GFastPathAttempts{0};

		constexpr int32 Rejected = -1;
		constexpr int32 NotApplicable = 0;
		constexpr int32 Committed = 1;

		/** 先检查线程；代际、宿主和 UObject 数组均不能在工作线程读取。 */
		bool IsCurrent(uint64 Generation)
		{
			if (!IsInGameThread() || Generation == 0 || IsGarbageCollecting() || IsIncrementalReachabilityAnalysisPending())
			{
				return false;
			}
			const FRurealRuntimeHost* Host = RsGetRuntimeHost();
			return Host != nullptr && Host->CanScheduleScriptCallbacks()
				&& Rureal::Script::GetReflectionGeneration() == Generation;
		}

		/** 不能接受旧式仅索引 ID，也不能让池条目掩盖槽位复用。只解引用对象数组中的当前对象。 */
		AActor* ResolveActor(uint64 Id)
		{
			int32 Index = 0;
			int32 Serial = 0;
			if (!Rureal::Interop::DecodeObjectId(Id, Index, Serial) || Serial == 0
				|| Index <= 0 || Index >= GUObjectArray.GetObjectArrayNum())
			{
				return nullptr;
			}
#if defined(UE_OBJECT_ARRAY_VALIDATION) && UE_OBJECT_ARRAY_VALIDATION
			if (!GUObjectArray.IsValidIndex(Index))
			{
				return nullptr;
			}
#endif
			const FUObjectItem* Item = GUObjectArray.IndexToObject(Index);
			if (Item == nullptr || Item->GetSerialNumber() != Serial)
			{
				return nullptr;
			}
			UObject* Object = static_cast<UObject*>(Item->GetObject());
			if (!IsValid(Object) || Object->IsUnreachable()
				|| Object->HasAnyInternalFlags(EInternalObjectFlags::Async | EInternalObjectFlags::AsyncLoadingPhase1
					| EInternalObjectFlags::AsyncLoadingPhase2)
				|| Object->HasAnyFlags(RF_NeedInitialization | RF_NeedLoad | RF_NeedPostLoad | RF_NeedPostLoadSubobjects
					| RF_BeginDestroyed | RF_FinishDestroyed | RF_NewerVersionExists | RF_ClassDefaultObject | RF_ArchetypeObject)
				|| Rureal::Script::ResolveObject(Id) != Object)
			{
				return nullptr;
			}
			AActor* Actor = Cast<AActor>(Object);
			return Actor != nullptr && !Actor->IsActorBeingDestroyed() && IsValid(Actor->GetClass())
				&& !Actor->GetClass()->HasAnyClassFlags(CLASS_NewerVersionExists) ? Actor : nullptr;
		}

		/** 将反射入口与确切的无参 const 成员签名绑定。K2 包装只对应下列两个值读取。 */
		template <typename T>
		struct TGetter
		{
			const TCHAR* Name;
			T (AActor::*Native)() const;
			bool bVirtual = false;
		};

		const TGetter<FVector> Location{TEXT("K2_GetActorLocation"), &AActor::GetActorLocation};
		const TGetter<FRotator> Rotation{TEXT("K2_GetActorRotation"), &AActor::GetActorRotation};
		const TGetter<FVector> Scale{TEXT("GetActorScale3D"), &AActor::GetActorScale3D};
		const TGetter<FVector> Velocity{TEXT("GetVelocity"), &AActor::GetVelocity, true};

		template <typename T>
		UFunction* ResolveGetter(AActor* Actor, const TGetter<T>& Getter, int32 (&Shape)[3])
		{
			constexpr int32 Size = sizeof(T);
			constexpr int32 Alignment = alignof(T);
			const FName Name(Getter.Name);
			UClass* const Owner = AActor::StaticClass();
			UFunction* Function = Owner->FindFunctionByName(Name);
			// 白名单排除 static、RPC（包括单独的网络标志）、事件、委托和权限/执行域限制。
			constexpr EFunctionFlags Required = FUNC_Native | FUNC_Public | FUNC_Const | FUNC_BlueprintCallable | FUNC_BlueprintPure;
			constexpr EFunctionFlags Allowed = Required | FUNC_Final | FUNC_RequiredAPI | FUNC_HasDefaults | FUNC_HasOutParms;
			if (!IsValid(Function) || Function->IsUnreachable() || Function->HasAnyFlags(RF_NewerVersionExists)
				|| Function->GetOuter() != Owner || Function->GetFName() != Name
				|| Function->GetClass() != UFunction::StaticClass() || Function->GetSuperFunction() != nullptr
				|| Actor->FindFunction(Name) != Function || Function->GetNativeFunc() == nullptr
				|| !Function->HasAllFunctionFlags(Required)
				|| (static_cast<uint32>(Function->FunctionFlags) & ~static_cast<uint32>(Allowed)) != 0
				|| Function->NumParms != 1 || Function->ParmsSize != Size)
			{
				return nullptr;
			}

			const FStructProperty* Return = CastField<FStructProperty>(Function->GetReturnProperty());
			const UScriptStruct* const Type = TBaseStructure<T>::Get();
			if (!IsValid(Type) || Return == nullptr || Return->GetClass() != FStructProperty::StaticClass()
				|| Return->GetOwnerStruct() != Function || Return->Struct != Type || Return->ArrayDim != 1
				|| Function->ChildProperties != Return || Return->Next != nullptr || Return->GetFName() != TEXT("ReturnValue")
				|| !Return->HasAllPropertyFlags(CPF_Parm | CPF_OutParm | CPF_ReturnParm)
				|| Return->HasAnyPropertyFlags(CPF_ReferenceParm | CPF_ConstParm) || Return->HasSetter()
				|| !Rureal::Script::CanAccessPropertyStorage(Return, false)
				|| Return->GetSize() != Size || Type->GetStructureSize() != Size
				|| Return->GetMinAlignment() != Alignment || Type->GetMinAlignment() != Alignment
				|| Bind_UReflection::DescribeCallFrameV1(Function, nullptr, 0, Shape) != 0
				|| Shape[0] != Size || Shape[1] != Alignment || Shape[2] != 0)
			{
				return nullptr;
			}
			return Function;
		}

		template <typename T>
		bool ReadReflected(AActor* Actor, UFunction* Function, const int32 (&Shape)[3], uint64 Id, uint64 Generation, T& Value)
		{
			using namespace Bind_UReflection;
			uint64 Token = 0;
			uint8* Params = static_cast<uint8*>(CreateOwnedCallFrameV1(Function, Shape[0], Shape[1], &Token));
			ON_SCOPE_EXIT
			{
				if (Token != 0)
				{
					ReleaseOwnedCallFrameV1(Token);
				}
			};
			const ANSICHAR* Path = std::is_same_v<T, FRotator> ? "/Script/CoreUObject.Rotator" : "/Script/CoreUObject.Vector";
			const auto IsLive = [&]
			{
				return IsCurrent(Generation) && OwnedCallFrameLiveV1(Token, Params, Function) == 1
					&& OwnedCallFrameStructWidthV1(Token, Params, Shape[2], Path, Shape[0]) == Shape[0];
			};
			// 唯一返回槽位于偏移 0。先验证 token，绝不让已退休帧落入旧版裸缓冲区分支。
			if (Token == 0 || Params == nullptr || !IsLive() || ResolveActor(Id) != Actor
				|| !InvokeFunction(Actor, Function, Params, Params) || !IsLive())
			{
				return false;
			}
			Value = *reinterpret_cast<const T*>(Params);
			return true;
		}

		template <typename T>
		int32 Read(const TGetter<T>& Getter, bool bDirect, uint64 Id, uint64 Generation, double* X, double* Y, double* Z)
		{
			if (bDirect)
			{
				GFastPathAttempts.fetch_add(1, std::memory_order_relaxed);
			}
			if (!IsCurrent(Generation) || !X || !Y || !Z || X == Y || X == Z || Y == Z
				|| !IsAligned(X, alignof(double)) || !IsAligned(Y, alignof(double)) || !IsAligned(Z, alignof(double)))
			{
				return Rejected;
			}
			AActor* Actor = ResolveActor(Id);
			int32 Shape[3] = {};
			UFunction* Function = Actor != nullptr ? ResolveGetter(Actor, Getter, Shape) : nullptr;
			if (Function == nullptr || !IsCurrent(Generation))
			{
				return Rejected;
			}
			// 只在未派发时报告可回退。5.8 之外不假设 K2 包装仍等价。嵌套/失效中的帧
			// 由通用入口决定是否接受；子类虚调用（尤其是 GetVelocity）保留给原生跳板。
			if (bDirect)
			{
				const FEngineVersion& Version = FEngineVersion::Current();
				if (Version.GetMajor() != 5 || Version.GetMinor() != 8 || Bind_UReflection::IsOwnedCallFrameBusy()
					|| (Actor->GetClass() != AActor::StaticClass()
						&& (Getter.bVirtual || !Function->HasAnyFunctionFlags(FUNC_Final))))
				{
					return NotApplicable;
				}
			}

			TStrongObjectPtr<AActor> Pin(Actor);
			T Value;
			if (bDirect)
			{
				Value = (Actor->*Getter.Native)();
			}
			else if (!ReadReflected(Actor, Function, Shape, Id, Generation, Value))
			{
				return Rejected;
			}
			if (!IsCurrent(Generation) || ResolveActor(Id) != Actor)
			{
				return Rejected;
			}
			if constexpr (std::is_same_v<T, FRotator>)
			{
				*X = Value.Pitch;
				*Y = Value.Yaw;
				*Z = Value.Roll;
			}
			else
			{
				*X = Value.X;
				*Y = Value.Y;
				*Z = Value.Z;
			}
			if (bDirect)
			{
				GFastPathHits.fetch_add(1, std::memory_order_relaxed);
			}
			return Committed;
		}
	}

#if WITH_DEV_AUTOMATION_TESTS
	/** 只错配夹具的契约，不修改共享 UFunction。两个入口都不能把同宽旋转当作向量。 */
	bool RejectsMismatchedActorReturn(uint64 Id, uint64 Generation)
	{
		static_assert(sizeof(FVector) == sizeof(FRotator));
		const TGetter<FVector> WrongType{Rotation.Name, Location.Native};
		FVector Result(19.25, -7.5, 56.125);
		const FVector Sentinel = Result;
		return Read(WrongType, true, Id, Generation, &Result.X, &Result.Y, &Result.Z) == Rejected
			&& Result == Sentinel
			&& Read(WrongType, false, Id, Generation, &Result.X, &Result.Y, &Result.Z) == Rejected
			&& Result == Sentinel;
	}
#endif

	/** ObjectPtr::from_raw 可接收任意地址；禁止对传入值执行 Cast、IsValid 或 GetUniqueID。 */
	uint64 ActorIdForAddress(const void* Address, uint64 Generation)
	{
		if (Address != nullptr && IsCurrent(Generation))
		{
			for (TObjectIterator<AActor> It; It; ++It)
			{
				if (static_cast<const void*>(*It) == Address)
				{
					const uint64 Id = Rureal::Interop::MakeObjectId(*It);
					return IsCurrent(Generation) && ResolveActor(Id) == *It ? Id : 0;
				}
			}
		}
		return 0;
	}

#define RUREAL_ACTOR_READER(Name, Getter) \
	int32 Get##Name(uint64 Id, uint64 Generation, double* X, double* Y, double* Z) \
	{ \
		return Read(Getter, true, Id, Generation, X, Y, Z); \
	} \
	int32 Reflect##Name(uint64 Id, uint64 Generation, double* X, double* Y, double* Z) \
	{ \
		return Read(Getter, false, Id, Generation, X, Y, Z); \
	}
	RUREAL_ACTOR_READER(ActorLocation, Location)
	RUREAL_ACTOR_READER(ActorRotation, Rotation)
	RUREAL_ACTOR_READER(ActorScale3D, Scale)
	RUREAL_ACTOR_READER(Velocity, Velocity)
#undef RUREAL_ACTOR_READER

#include "../../../../Rust/crates/rureal-core/keyed_bindings_ururealfastpath.inl"

	/** ABI 6 已发布的四个 v1 键仅供旧 DLL 调用。共享表按 binder + 函数名去重，
	 * 因此用独立的原生命名空间注册同名 v1；线上 binder 和完整键均保持原样。
	 * 地址只参与比较，不能证明调用前没有发生地址复用。新调用一律传带序列号的 ID。 */
	namespace Abi6
	{
		using ::Bind_URurealFastPath::RurealBinderName;

		template <typename T>
		bool ReadAddress(const TGetter<T>& Getter, const void* Address, double* X, double* Y, double* Z)
		{
			if (!IsInGameThread() || Address == nullptr)
			{
				return false;
			}
			const uint64 Generation = Rureal::Script::GetReflectionGeneration();
			const uint64 Id = ActorIdForAddress(Address, Generation);
			if (Id == 0)
			{
				return false;
			}
			// v1 只能返回 bool。仅在尚未派发时走同一受检反射入口，保留子类的虚派发。
			const int32 Status = Read(Getter, true, Id, Generation, X, Y, Z);
			return Status == Committed || (Status == NotApplicable
				&& Read(Getter, false, Id, Generation, X, Y, Z) == Committed);
		}

		bool GetActorLocation(void* Address, double* X, double* Y, double* Z)
		{
			return ReadAddress(Location, Address, X, Y, Z);
		}

		bool GetActorRotation(void* Address, double* Pitch, double* Yaw, double* Roll)
		{
			return ReadAddress(Rotation, Address, Pitch, Yaw, Roll);
		}

		bool GetActorScale3D(void* Address, double* X, double* Y, double* Z)
		{
			return ReadAddress(Scale, Address, X, Y, Z);
		}

		bool GetVelocity(void* Address, double* X, double* Y, double* Z)
		{
			return ReadAddress(Velocity, Address, X, Y, Z);
		}

		RUREAL_KEYED_BINDING(Bind_URurealFastPath::Abi6, GetActorLocation, "Bind_URurealFastPath_GetActorLocation_v1_bool_ptr_f64out_f64out_f64out_c64", Bool, Ptr, F64Out, F64Out, F64Out)
		RUREAL_KEYED_BINDING(Bind_URurealFastPath::Abi6, GetActorRotation, "Bind_URurealFastPath_GetActorRotation_v1_bool_ptr_f64out_f64out_f64out_c64", Bool, Ptr, F64Out, F64Out, F64Out)
		RUREAL_KEYED_BINDING(Bind_URurealFastPath::Abi6, GetActorScale3D, "Bind_URurealFastPath_GetActorScale3D_v1_bool_ptr_f64out_f64out_f64out_c64", Bool, Ptr, F64Out, F64Out, F64Out)
		RUREAL_KEYED_BINDING(Bind_URurealFastPath::Abi6, GetVelocity, "Bind_URurealFastPath_GetVelocity_v1_bool_ptr_f64out_f64out_f64out_c64", Bool, Ptr, F64Out, F64Out, F64Out)
	}
}

namespace Rureal::Interop
{
	uint64 GetFastPathHits()
	{
		return Bind_URurealFastPath::GFastPathHits.load(std::memory_order_relaxed);
	}

	uint64 GetFastPathAttempts()
	{
		return Bind_URurealFastPath::GFastPathAttempts.load(std::memory_order_relaxed);
	}
}

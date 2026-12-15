#include "RsKeyedBinding.h"
#include "RsFrameReuse.h"
#include "RsScriptAccess.h"
#include "Runtime/RsObjectId.h"

#include "Rureal.h"
#include "Containers/Utf8String.h"
#include "HAL/PlatformMisc.h"
#include "Internal/RsRuntimeInternal.h"
#include "Internal/RsRuntimeAccess.h"
#include "Runtime/RsAsyncTaskTracker.h"
#include "Runtime/RsRuntimeHost.h"

#include "UObject/Class.h"
#include "UObject/EnumProperty.h"
#include "UObject/GarbageCollection.h"
#include "UObject/Interface.h"
#include "UObject/Object.h"
#include "UObject/ObjectMacros.h"
#include "UObject/Package.h"
#include "UObject/PropertyOptional.h"
#include "UObject/Script.h"
#include "UObject/ScriptInterface.h"
#include "UObject/Stack.h"
#include "UObject/StrongObjectPtr.h"
#include "UObject/Utf8StrProperty.h"
#include "Containers/Ticker.h"
#include "Async/Async.h"
#include "UObject/UnrealType.h"
#include "UObject/UObjectGlobals.h"
#include "UObject/UObjectHash.h"

#include "Blueprint/UserWidget.h"
#include "Components/Widget.h"
#include "Blueprint/WidgetTree.h"
#include "Engine/AssetManager.h"
#include "Engine/GameInstance.h"
#include "Engine/StreamableManager.h"
#include "Engine/World.h"
#include "GameFramework/Actor.h"
#include "GameFramework/Pawn.h"
#include "GameFramework/PlayerController.h"
#include "TimerManager.h"
#include "UObject/SoftObjectPath.h"

#if WITH_DEV_AUTOMATION_TESTS
#include "Kismet/GameplayStatics.h"
#include "Kismet/KismetMathLibrary.h"
#include "Kismet/KismetStringLibrary.h"
#include "Misc/AutomationTest.h"
#include "Types/RsDelegateTest.h"
#endif

DECLARE_RUREAL_BINDER(Bind_UReflection)
{
	UClass* FindClass(const ANSICHAR* ClassPath);
	int32 CopyStringParam(const uint8* Slot, ANSICHAR* Out, int32 Capacity);

	namespace
	{
		// The callback tables and lifecycle state are game-thread-only.
		struct FTimerEntry
		{
			FTimerHandle Handle;
			TWeakObjectPtr<UWorld> World;
			void* Payload = nullptr;
			void (*Destroy)(void*) = nullptr;
			bool bExecuting = false;
		};

		struct FAsyncLoadEntry
		{
			TSharedPtr<FStreamableHandle> Handle;
			TWeakObjectPtr<UWorld> World;
			void* Payload = nullptr;
			void (*Destroy)(void*) = nullptr;
		};

		TMap<uint64, FTimerEntry> TimerHandles;
		TMap<uint64, FAsyncLoadEntry> AsyncLoads;
		TMap<uint64, FTSTicker::FDelegateHandle> DeferHandles;
		uint64 NextTimerId = 1;
		uint64 NextAsyncLoadId = 1;
		uint64 NextDeferId = 1;
		FDelegateHandle TimerWorldCleanupHandle;
		int32 ActiveCallbackOperations = 0;
		bool bCallbacksDraining = false;
		bool bCallbackDrainInProgress = false;
		bool bCallbackDrainPrepared = false;
		bool bCallbacksDrainingRestoreValue = false;
		bool bClearingWorldCallbacks = false;

		bool CanEnqueueScriptCallback()
		{
			if (!IsInGameThread() || bCallbacksDraining || bClearingWorldCallbacks)
			{
				return false;
			}

			const FRurealRuntimeHost* Host = RsGetRuntimeHost();
			// There is no commit hook to publish an engine callback after a synchronous entry succeeds.
			return Host != nullptr && Host->CanScheduleScriptCallbacks() && Host->GetCallbackEntryId() == 0;
		}

		void DestroyCallbackPayload(void (*Destroy)(void*), void* Payload)
		{
			if (Destroy != nullptr && Payload != nullptr)
			{
				Destroy(Payload);
			}
		}

		void DisposeTimer(FTimerEntry& Entry, UWorld* World)
		{
			if (World != nullptr)
			{
				World->GetTimerManager().ClearTimer(Entry.Handle);
			}
			// A running loop holds a local copy and releases the payload on callback return.
			if (!Entry.bExecuting)
			{
				DestroyCallbackPayload(Entry.Destroy, Entry.Payload);
			}
		}

		void DisposeAsyncLoad(FAsyncLoadEntry& Entry)
		{
			if (Entry.Handle.IsValid())
			{
				Entry.Handle->CancelHandle();
			}
			DestroyCallbackPayload(Entry.Destroy, Entry.Payload);
		}

		void RunTimer(uint64 TimerId, void (*Callback)(void*), bool bLoop)
		{
			FTimerEntry Entry;
			if (bLoop)
			{
				FTimerEntry* Pending = TimerHandles.Find(TimerId);
				if (bCallbacksDraining || Pending == nullptr || Pending->bExecuting)
				{
					return;
				}
				Entry = *Pending;
				Pending->bExecuting = true;
			}
			else if (!TimerHandles.RemoveAndCopyValue(TimerId, Entry))
			{
				return;
			}

			TGuardValue<int32> Operation(ActiveCallbackOperations, ActiveCallbackOperations + 1);
			if (!bCallbacksDraining)
			{
				Callback(Entry.Payload);
			}
			if (bLoop)
			{
				if (FTimerEntry* Pending = TimerHandles.Find(TimerId))
				{
					Pending->bExecuting = false;
					return;
				}
			}
			DestroyCallbackPayload(Entry.Destroy, Entry.Payload);
		}

		void ClearAsyncLoadsForWorld(UWorld* World)
		{
			if (World == nullptr)
			{
				return;
			}

			TArray<uint64> Expired;
			for (const TPair<uint64, FAsyncLoadEntry>& Pair : AsyncLoads)
			{
				if (Pair.Value.World.Get() == World)
				{
					Expired.Add(Pair.Key);
				}
			}

			for (uint64 LoadId : Expired)
			{
				FAsyncLoadEntry Entry;
				if (!AsyncLoads.RemoveAndCopyValue(LoadId, Entry))
				{
					continue;
				}
				DisposeAsyncLoad(Entry);
			}
		}

		void ClearTimersForWorld(UWorld* World)
		{
			if (World == nullptr)
			{
				return;
			}

			TArray<uint64> Expired;
			for (const TPair<uint64, FTimerEntry>& Pair : TimerHandles)
			{
				if (Pair.Value.World.Get() == World)
				{
					Expired.Add(Pair.Key);
				}
			}

			for (uint64 TimerId : Expired)
			{
				FTimerEntry Entry;
				if (!TimerHandles.RemoveAndCopyValue(TimerId, Entry))
				{
					continue;
				}

				DisposeTimer(Entry, World);
			}
		}

		void EnsureTimerWorldCleanup()
		{
			if (TimerWorldCleanupHandle.IsValid())
			{
				return;
			}

			TimerWorldCleanupHandle = FWorldDelegates::OnWorldCleanup.AddStatic(
				[](UWorld* World, bool bSessionEnded, bool bCleanupResources)
				{
					(void)bSessionEnded;
					(void)bCleanupResources;
					TGuardValue<bool> ClearingWorld(bClearingWorldCallbacks, true);
					TGuardValue<int32> Operation(ActiveCallbackOperations, ActiveCallbackOperations + 1);
					ClearTimersForWorld(World);
					ClearAsyncLoadsForWorld(World);
				});
		}

		void ClearAllTimersAndDefers()
		{
			// Unpublish all work before cancellation or any Rust destructor can reenter.
			TMap<uint64, FTimerEntry> Timers = MoveTemp(TimerHandles);
			TMap<uint64, FAsyncLoadEntry> Loads = MoveTemp(AsyncLoads);
			TMap<uint64, FTSTicker::FDelegateHandle> Defers = MoveTemp(DeferHandles);
			if (TimerWorldCleanupHandle.IsValid())
			{
				FWorldDelegates::OnWorldCleanup.Remove(TimerWorldCleanupHandle);
				TimerWorldCleanupHandle.Reset();
			}

			for (TPair<uint64, FTimerEntry>& Pair : Timers)
			{
				DisposeTimer(Pair.Value, Pair.Value.World.Get());
			}
			for (TPair<uint64, FAsyncLoadEntry>& Pair : Loads)
			{
				DisposeAsyncLoad(Pair.Value);
			}
			for (const TPair<uint64, FTSTicker::FDelegateHandle>& Pair : Defers)
			{
				FTSTicker::GetCoreTicker().RemoveTicker(Pair.Value);
			}
		}

		/** 将 UTF-8 路径解析为已加载的对象。 */
		UObject* ResolveObjectPath(const ANSICHAR* Path)
		{
			if (Path == nullptr)
			{
				return nullptr;
			}

			const FString ObjectPath(UTF8_TO_TCHAR(Path));
			return LoadObject<UObject>(nullptr, *ObjectPath);
		}
	}
	UClass* FindClass(const ANSICHAR* ClassPath)
	{
		return Rureal::Internal::ResolveClassPath(ClassPath);
	}

	UFunction* FindFunction(UClass* Class, const ANSICHAR* FunctionName)
	{
		if (Class == nullptr || FunctionName == nullptr)
		{
			return nullptr;
		}

		return Class->FindFunctionByName(FName(UTF8_TO_TCHAR(FunctionName)));
	}

	int32 GetParmsSize(UFunction* Function)
	{
		return Function != nullptr ? static_cast<int32>(Function->ParmsSize) : -1;
	}

	namespace
	{
		/** Borrowed fields are local to this lookup, never held by the plan cache. */
		struct FCallFramePlan
		{
			TArray<FProperty*, TInlineAllocator<FrameReuse::MaxSlots>> Parameters;
			FProperty* Return = nullptr;
			int32 Size = 0;
			int32 Alignment = 0;
			int32 OutCount = 0;
			bool bHasLocals = false;
			uint64 Serial = 0;
		};

		/** Called only after checking the game thread and the live function. */
		bool ParseCallFramePlan(UFunction* Function, FCallFramePlan& Plan)
		{
			Plan.Size = Function->ParmsSize;
			Plan.Alignment = FMath::Max<int32>(1, Function->GetMinAlignment());
			if (!FMath::IsPowerOfTwo(Plan.Alignment))
			{
				return false;
			}

			for (TFieldIterator<FProperty> It(Function, EFieldIteratorFlags::ExcludeSuper); It; ++It)
			{
				FProperty* Property = *It;
				if (!Property->HasAnyPropertyFlags(CPF_Parm))
				{
					Plan.bHasLocals = true;
					continue;
				}
				const int32 Offset = Property->GetOffset_ForInternal();
				const int32 Size = Property->GetSize();
				const int32 Alignment = Property->GetMinAlignment();
				// Forward codecs address whole, non-overlapping slots. Property chain order
				// is not offset order (UHT places the return slot first by offset).
				const TCHAR* Rejection = nullptr;
				if (Plan.bHasLocals) { Rejection = TEXT("local before parameter"); }
				else if (Property->ArrayDim != 1) { Rejection = TEXT("array dimension"); }
				else if (Offset < 0) { Rejection = TEXT("negative offset"); }
				else if (Offset > Plan.Size) { Rejection = TEXT("offset beyond frame"); }
				else if (Size <= 0) { Rejection = TEXT("non-positive size"); }
				else if (Size > Plan.Size - Offset) { Rejection = TEXT("slot beyond frame"); }
				else if (Alignment <= 0) { Rejection = TEXT("non-positive alignment"); }
				else if (!FMath::IsPowerOfTwo(Alignment)) { Rejection = TEXT("unaligned property"); }
				else if (Offset % Alignment != 0) { Rejection = TEXT("misaligned offset"); }
				if (Rejection != nullptr)
				{
					UE_LOG(LogRureal, Verbose,
						TEXT("Frame plan rejected %s: %s (property %s offset %d size %d alignment %d; plan size %d alignment %d)."),
						Function != nullptr ? *Function->GetPathName() : TEXT("<null>"),
						Rejection, *Property->GetName(), Offset, Size, Alignment, Plan.Size, Plan.Alignment);
					return false;
				}
				Plan.Alignment = FMath::Max(Plan.Alignment, Alignment);
				if (Property->HasAnyPropertyFlags(CPF_ReturnParm))
				{
					if (Plan.Return != nullptr)
					{
						return false;
					}
					Plan.Return = Property;
				}
				Plan.Parameters.Add(Property);
			}

			if (!FMath::IsPowerOfTwo(Plan.Alignment))
			{
				return false;
			}

			// Reject overlapping slots independently of the reflected property order.
			for (int32 Left = 0; Left < Plan.Parameters.Num(); ++Left)
			{
				const int32 LeftBegin = Plan.Parameters[Left]->GetOffset_ForInternal();
				const int32 LeftEnd = LeftBegin + Plan.Parameters[Left]->GetSize();
				for (int32 Right = Left + 1; Right < Plan.Parameters.Num(); ++Right)
				{
					const int32 RightBegin = Plan.Parameters[Right]->GetOffset_ForInternal();
					const int32 RightEnd = RightBegin + Plan.Parameters[Right]->GetSize();
					if (LeftBegin < RightEnd && RightBegin < LeftEnd)
					{
						return false;
					}
				}
			}
			if (Plan.Parameters.Num() != Function->NumParms || Plan.Return != Function->GetReturnProperty())
			{
				UE_LOG(LogRureal, Verbose,
					TEXT("Frame plan rejected %s: parameter count %d vs %d, return slot %s."),
					Function != nullptr ? *Function->GetPathName() : TEXT("<null>"),
					Plan.Parameters.Num(), Function != nullptr ? Function->NumParms : -1,
					Plan.Return == (Function != nullptr ? Function->GetReturnProperty() : nullptr) ? TEXT("matched") : TEXT("mismatched"));
				return false;
			}
			return true;
		}

		bool IsCallFrameAddressValid(const FCallFramePlan& Plan, const uint8* Params)
		{
			return Params != nullptr && reinterpret_cast<UPTRINT>(Params) % Plan.Alignment == 0;
		}

		enum class EOwnedSlotKind : int32
		{
		#define RUREAL_FORWARD_FRAME_BINDER(...)
		#define RUREAL_FORWARD_FRAME(...)
		#define RUREAL_FORWARD_FRAME_FAILURE(...)
		#define RUREAL_FORWARD_FRAME_SLOT_KIND(Name, Id) Name = Id,
		#include "../../../../Rust/crates/rureal-core/forward_frame_abi.inl"
		#undef RUREAL_FORWARD_FRAME_SLOT_KIND
		#undef RUREAL_FORWARD_FRAME_FAILURE
		#undef RUREAL_FORWARD_FRAME
		#undef RUREAL_FORWARD_FRAME_BINDER
		};

		struct FFrameScalarCodec
		{
			Rureal::Interop::EScriptTypeKind Kind;
			EOwnedSlotKind Slot;
		};

		FFrameScalarCodec ClassifyFrameScalar(const FProperty& Property)
		{
			using Rureal::Interop::EScriptTypeKind;
			const FFieldClass* Type = Property.GetClass();
			if (Type == FBoolProperty::StaticClass())
			{
				return {EScriptTypeKind::Bool, static_cast<const FBoolProperty&>(Property).IsNativeBool()
					? EOwnedSlotKind::Bool : EOwnedSlotKind::BoolBitfield};
			}
			if (Type == FByteProperty::StaticClass())
			{
				// An enum-backed byte may only be detached via the top-level enum path.
				return {static_cast<const FByteProperty&>(Property).Enum == nullptr
					? EScriptTypeKind::UInt8 : EScriptTypeKind::Enum, EOwnedSlotKind::U8};
			}
#define RUREAL_FRAME_SCALAR(PropertyType, KindName, SlotKind) \
			if (Type == PropertyType::StaticClass()) \
			{ \
				return {EScriptTypeKind::KindName, EOwnedSlotKind::SlotKind}; \
			}
			RUREAL_FRAME_SCALAR(FInt8Property, Int8, I8)
			RUREAL_FRAME_SCALAR(FInt16Property, Int16, I16)
			RUREAL_FRAME_SCALAR(FIntProperty, Int32, I32)
			RUREAL_FRAME_SCALAR(FInt64Property, Int64, I64)
			RUREAL_FRAME_SCALAR(FUInt16Property, UInt16, U16)
			RUREAL_FRAME_SCALAR(FUInt32Property, UInt32, U32)
			RUREAL_FRAME_SCALAR(FUInt64Property, UInt64, U64)
			RUREAL_FRAME_SCALAR(FFloatProperty, Float, F32)
			RUREAL_FRAME_SCALAR(FDoubleProperty, Double, F64)
			RUREAL_FRAME_SCALAR(FStrProperty, String, String)
			RUREAL_FRAME_SCALAR(FNameProperty, Name, Name)
			RUREAL_FRAME_SCALAR(FUtf8StrProperty, Utf8String, Utf8String)
#undef RUREAL_FRAME_SCALAR
			// FText destruction can run user code, including while GC holds its lock.
			return {};
		}

		namespace OwnedFrameTraits
		{
			// Frame bits from the shared script_types.inl trait column. The host must not
			// redefine the admission rule as separate property switches.
			constexpr uint16 FrameLeaf = 1024;
			constexpr uint16 FrameStruct = 2048;
			constexpr uint16 FrameReference = 4096;
			constexpr uint16 FrameEnum = 8192;
			constexpr uint16 FrameContainer = 16384;
			constexpr uint16 FrameContainerElement = 32768;

			bool Has(Rureal::Interop::EScriptTypeKind Kind, uint16 Trait)
			{
				return (Rureal::Interop::ScriptTypeRules::TraitsFor(static_cast<uint32>(Kind)) & Trait) != 0;
			}
		}

		bool IsDetachableFrameLeaf(Rureal::Interop::EScriptTypeKind Kind)
		{
			return OwnedFrameTraits::Has(Kind, OwnedFrameTraits::FrameLeaf);
		}

		bool IsDetachableFrameContainerLeaf(Rureal::Interop::EScriptTypeKind Kind)
		{
			return OwnedFrameTraits::Has(Kind, OwnedFrameTraits::FrameContainerElement);
		}

		bool IsFrameIntegerProperty(const FFieldClass* Type)
		{
			return Type == FByteProperty::StaticClass() || Type == FInt8Property::StaticClass()
				|| Type == FInt16Property::StaticClass() || Type == FIntProperty::StaticClass()
				|| Type == FInt64Property::StaticClass() || Type == FUInt16Property::StaticClass()
				|| Type == FUInt32Property::StaticClass() || Type == FUInt64Property::StaticClass();
		}

		bool IsDetachableFrameContainerElement(const FProperty* Property)
		{
			// Only scalar leaves with a generated element codec share the container rule;
			// nested containers, references, structs, enums and optionals have no bit.
			return Property != nullptr && Property->ArrayDim == 1
				&& IsDetachableFrameContainerLeaf(ClassifyFrameScalar(*Property).Kind);
		}

		bool CanDetachFrameProperty(const FProperty* Property, int32 Depth = 0)
		{
			// Admit only slots the shared type rules mark for an owned forward frame, and
			// only where engine initialization/destruction work on a detached copy without
			// creating slots that need UObject GC tracing.
			using Rureal::Interop::EScriptTypeKind;
			if (Property == nullptr || Depth >= 16 || Property->ArrayDim != 1)
			{
				return false;
			}
			const bool bTopLevel = Depth == 0;
			const FFieldClass* Type = Property->GetClass();
			if (Type == FArrayProperty::StaticClass())
			{
				if (!bTopLevel || !OwnedFrameTraits::Has(EScriptTypeKind::Array, OwnedFrameTraits::FrameContainer))
				{
					return false;
				}
				const auto* Array = static_cast<const FArrayProperty*>(Property);
				// PostDuplicate does not copy ArrayFlags.
				return Array->ArrayFlags == EArrayPropertyFlags::None
					&& IsDetachableFrameContainerElement(Array->Inner);
			}
			if (Type == FMapProperty::StaticClass())
			{
				if (!bTopLevel || !OwnedFrameTraits::Has(EScriptTypeKind::Map, OwnedFrameTraits::FrameContainer))
				{
					return false;
				}
				const auto* Map = static_cast<const FMapProperty*>(Property);
				return IsDetachableFrameContainerElement(Map->KeyProp)
					&& IsDetachableFrameContainerElement(Map->ValueProp);
			}
			if (Type == FSetProperty::StaticClass())
			{
				if (!bTopLevel || !OwnedFrameTraits::Has(EScriptTypeKind::Set, OwnedFrameTraits::FrameContainer))
				{
					return false;
				}
				return IsDetachableFrameContainerElement(static_cast<const FSetProperty*>(Property)->ElementProp);
			}
			if (Type == FStructProperty::StaticClass())
			{
				// Any top-level struct slot is initialized and destroyed through UE using
				// the detached property; containers have no nested struct codec.
				// Engine value types such as FVector do not rely on POD struct flags.
				const FStructProperty* StructProperty = static_cast<const FStructProperty*>(Property);
				return bTopLevel && OwnedFrameTraits::Has(EScriptTypeKind::Struct, OwnedFrameTraits::FrameStruct)
					&& StructProperty->Struct != nullptr;
			}
			if (Type == FObjectProperty::StaticClass() || Type == FClassProperty::StaticClass())
			{
				// Raw object/class pointers have trivial initialization and destruction;
				// the frame is only alive for a synchronous game-thread call.
				const EScriptTypeKind Kind = Type == FObjectProperty::StaticClass()
					? EScriptTypeKind::Object : EScriptTypeKind::Class;
				return bTopLevel && OwnedFrameTraits::Has(Kind, OwnedFrameTraits::FrameReference)
					&& Property->GetSize() == static_cast<int32>(sizeof(UObject*));
			}
			if (Type == FInterfaceProperty::StaticClass())
			{
				return bTopLevel && OwnedFrameTraits::Has(EScriptTypeKind::Interface, OwnedFrameTraits::FrameReference)
					&& Property->GetSize() == static_cast<int32>(sizeof(FScriptInterface));
			}
			if (Type == FEnumProperty::StaticClass())
			{
				const auto* EnumProperty = static_cast<const FEnumProperty*>(Property);
				const FProperty* Storage = EnumProperty->GetUnderlyingProperty();
				return bTopLevel && OwnedFrameTraits::Has(EScriptTypeKind::Enum, OwnedFrameTraits::FrameEnum)
					&& Storage != nullptr && IsFrameIntegerProperty(Storage->GetClass());
			}
			if (Type == FByteProperty::StaticClass())
			{
				// UHT exports a top-level byte slot as uint8 even when enum metadata is present,
				// and the host strips that metadata from the detached storage.
				return bTopLevel && IsDetachableFrameLeaf(EScriptTypeKind::UInt8);
			}
			// FOptionalProperty and nested containers intentionally have no shared frame bit.
			return bTopLevel && IsDetachableFrameLeaf(ClassifyFrameScalar(*Property).Kind);
		}

		TUniquePtr<FProperty> DetachFrameSlotProperty(const FProperty& Slot)
		{
			const FFieldClass* Type = Slot.GetClass();
			const bool bNumericSlot = Type == FEnumProperty::StaticClass() || Type == FByteProperty::StaticClass();
			const FProperty* Storage = &Slot;
			if (Type == FEnumProperty::StaticClass())
			{
				// The wrapper references a live UEnum; only its integer storage is needed here.
				Storage = static_cast<const FEnumProperty&>(Slot).GetUnderlyingProperty();
				if (Storage == nullptr || !IsFrameIntegerProperty(Storage->GetClass()))
				{
					return nullptr;
				}
			}
			else if (!bNumericSlot && !CanDetachFrameProperty(&Slot))
			{
				return nullptr;
			}

			TUniquePtr<FProperty> Detached(CastFieldChecked<FProperty>(FField::Duplicate(Storage, FFieldVariant())));
			if (FByteProperty* Byte = CastField<FByteProperty>(Detached.Get()))
			{
				Byte->Enum = nullptr;
			}
			// Keep the detached codec within the exact slot validated by the live plan.
			if (Detached->ArrayDim != 1 || Detached->GetSize() != Slot.GetSize()
				|| Detached->GetMinAlignment() != Slot.GetMinAlignment()
				|| (bNumericSlot && !Detached->HasAllPropertyFlags(CPF_ZeroConstructor | CPF_NoDestructor)))
			{
				return nullptr;
			}
			return Detached;
		}

		namespace FrameFailure
	{
		#define RUREAL_FORWARD_FRAME_BINDER(...)
		#define RUREAL_FORWARD_FRAME(...)
		#define RUREAL_FORWARD_FRAME_SLOT_KIND(...)
		#define RUREAL_FORWARD_FRAME_FAILURE(Name, Code) inline constexpr int32 Name = Code;
		#include "../../../../Rust/crates/rureal-core/forward_frame_abi.inl"
		#undef RUREAL_FORWARD_FRAME_FAILURE
		#undef RUREAL_FORWARD_FRAME_SLOT_KIND
		#undef RUREAL_FORWARD_FRAME
		#undef RUREAL_FORWARD_FRAME_BINDER
	}

		int32 GetSlotCodecWidth(const FProperty& Property, EOwnedSlotKind Kind, int32* OutFailure = nullptr)
		{
			const FFieldClass* Type = Property.GetClass();
			int32 Width = 0;
			switch (Kind)
			{
#define RUREAL_SLOT_CODEC(KindName, PropertyType, ValueType) \
			case EOwnedSlotKind::KindName: \
				Width = Type == PropertyType::StaticClass() ? sizeof(ValueType) : 0; \
				break;
			RUREAL_SLOT_CODEC(I8, FInt8Property, int8)
			RUREAL_SLOT_CODEC(U8, FByteProperty, uint8)
			RUREAL_SLOT_CODEC(I16, FInt16Property, int16)
			RUREAL_SLOT_CODEC(U16, FUInt16Property, uint16)
			RUREAL_SLOT_CODEC(I32, FIntProperty, int32)
			RUREAL_SLOT_CODEC(U32, FUInt32Property, uint32)
			RUREAL_SLOT_CODEC(I64, FInt64Property, int64)
			RUREAL_SLOT_CODEC(U64, FUInt64Property, uint64)
			RUREAL_SLOT_CODEC(F32, FFloatProperty, float)
			RUREAL_SLOT_CODEC(F64, FDoubleProperty, double)
			RUREAL_SLOT_CODEC(String, FStrProperty, FString)
			RUREAL_SLOT_CODEC(Utf8String, FUtf8StrProperty, FUtf8String)
			RUREAL_SLOT_CODEC(Name, FNameProperty, FName)
			RUREAL_SLOT_CODEC(Interface, FInterfaceProperty, FScriptInterface)
#undef RUREAL_SLOT_CODEC
			case EOwnedSlotKind::Bool:
				if (Type == FBoolProperty::StaticClass() && static_cast<const FBoolProperty&>(Property).IsNativeBool())
				{
					static_assert(sizeof(bool) == 1);
					Width = sizeof(bool);
				}
				break;
			case EOwnedSlotKind::BoolBitfield:
				if (Type == FBoolProperty::StaticClass() && !static_cast<const FBoolProperty&>(Property).IsNativeBool())
				{
					Width = 1;
				}
				break;
			default:
				break;
			}
			if (Property.ArrayDim != 1)
			{
				if (OutFailure != nullptr)
				{
					*OutFailure = FrameFailure::ArrayDim;
				}
				return 0;
			}
			if (Width == 0 || Property.GetSize() != Width)
			{
				if (OutFailure != nullptr)
				{
					*OutFailure = FrameFailure::ScalarKind;
				}
				UE_LOG(LogRureal, Verbose,
					TEXT("Owned slot codec mismatch: property %s (%s size %d) requested kind %d width %d."),
					*Property.GetName(), *Property.GetClass()->GetName(), Property.GetSize(),
					static_cast<int32>(Kind), Width);
				return 0;
			}
			return Width;
		}

#if WITH_DEV_AUTOMATION_TESTS
		uint64 DestroyedOwnedStringSlots = 0;
#endif

		struct FOwnedCallFrame
		{
			struct FSlot
			{
				TUniquePtr<FProperty> Property;
				int32 Offset;
			};
			TArray<FSlot, TInlineAllocator<FrameReuse::MaxSlots>> Slots;
			TWeakObjectPtr<UFunction> Function;
			uint64 Generation = 0;
			uint64 PlanSerial = 0;
			int32 Alignment = 0;
			uint8* Params = nullptr;
			int32 Size = 0;
			int32 Initialized = 0;
			bool bRetired = false;
			bool bInvoking = false;

			/** A parked frame owns only storage and detached codecs, never initialized values. */
			void DestroyValues()
			{
				while (Initialized > 0)
				{
					const FSlot& Slot = Slots[--Initialized];
					const FProperty& Property = *Slot.Property;
					Property.DestroyValue(Params + Slot.Offset);
#if WITH_DEV_AUTOMATION_TESTS
					DestroyedOwnedStringSlots += Property.GetClass() == FStrProperty::StaticClass();
#endif
				}
			}

			~FOwnedCallFrame()
			{
				DestroyValues();
				FMemory::Free(Params);
			}
		};

		// The registry, reuse state and counters have the same game-thread lifetime.
		bool bAcceptOwnedCallFrames = false;
		bool bInvalidatingOwnedCallFrames = false;
		uint64 FrameInvalidationSerial = 0;
		FrameReuse::FSnapshot ReuseStats;

		/** No registry, weak object or generation access until this gate succeeds. */
		int32 OwnedFrameAccessFailure()
		{
			if (!IsInGameThread())
			{
				return FrameFailure::NotGameThread;
			}
			if (!bAcceptOwnedCallFrames)
			{
				return FrameFailure::FramesDisabled;
			}
			return bInvalidatingOwnedCallFrames || IsGarbageCollecting() || IsIncrementalReachabilityAnalysisPending()
				? FrameFailure::Invalidating : 0;
		}

		bool CanAccessOwnedFrames()
		{
			return OwnedFrameAccessFailure() == 0;
		}

		/** Only these detached, built-in codecs can outlive an individual call. In
		 * particular never keep a struct, object, enum, container or bool mask in a spare. */
		bool CanParkSlot(const FProperty& Property)
		{
			const FFrameScalarCodec Codec = ClassifyFrameScalar(Property);
			return Codec.Slot != EOwnedSlotKind{} && Property.GetClass() != FBoolProperty::StaticClass()
				&& Codec.Kind != Rureal::Interop::EScriptTypeKind::Enum
				&& IsDetachableFrameLeaf(Codec.Kind);
		}

		/** Value-only proof of the checks made by ParseCallFramePlan. A hit walks
		 * the current chain once, without repeating the pairwise overlap check.
		 * The real fields (including nested types) are still used for all codecs. */
		struct FCheckedFrameSlot
		{
			FName Name;
			FName Type;
			EPropertyFlags Flags;
			int32 Offset;
			int32 Size;
			int32 Alignment;

			bool Matches(const FProperty& Property) const
			{
				return Property.ArrayDim == 1 && Name == Property.GetFName()
					&& Type == Property.GetClass()->GetFName() && Flags == Property.GetPropertyFlags()
					&& Offset == Property.GetOffset_ForInternal() && Size == Property.GetSize()
					&& Alignment == Property.GetMinAlignment();
			}
		};

		struct FCachedFramePlan
		{
			uint64 Generation = 0;
			uint64 Serial = 0;
			int32 Size = 0;
			int32 FunctionAlignment = 0;
			int32 Alignment = 0;
			int32 OutCount = 0;
			bool bCanPark = true;
			TArray<FCheckedFrameSlot, TInlineAllocator<FrameReuse::MaxSlots>> Slots;
			TUniquePtr<FOwnedCallFrame> Spare;

			bool TryResolve(UFunction& Function, FCallFramePlan& Plan) const
			{
				if (Generation != Rureal::Script::GetReflectionGeneration() || Size != Function.ParmsSize
					|| FunctionAlignment != Function.GetMinAlignment() || Slots.Num() != Function.NumParms)
				{
					return false;
				}
				// Only exact parameter-only chains are cached. No old FField address
				// is dereferenced, even if the owner was relinked in place.
				TFieldIterator<FProperty> It(&Function, EFieldIteratorFlags::ExcludeSuper);
				for (const FCheckedFrameSlot& Slot : Slots)
				{
					if (!It || !Slot.Matches(**It) || (bCanPark && !CanParkSlot(**It)))
					{
						return false;
					}
					Plan.Parameters.Add(*It);
					if (It->HasAnyPropertyFlags(CPF_ReturnParm))
					{
						Plan.Return = *It;
					}
					++It;
				}
				if (It || Plan.Return != Function.GetReturnProperty())
				{
					return false;
				}
				Plan.Size = Size;
				Plan.Alignment = Alignment;
				Plan.OutCount = OutCount;
				Plan.Serial = Serial;
				return true;
			}
		};

		// Game-thread only. IDs never repeat, even across reflection generations or Rust reloads.
		TMap<uint64, TUniquePtr<FOwnedCallFrame>> OwnedCallFrames;
		TMap<const uint8*, uint64> OwnedCallFrameIds;
		uint64 LastOwnedCallFrameId = 0;
		// Constructors and destructors can also reenter the runtime and request unload.
		int32 ActiveOwnedCallOperations = 0;

		// One spare per exact plan. Saturation falls back to the generic path;
		// no capacity eviction can invalidate another call's checked-out plan.
		TMap<TWeakObjectPtr<UFunction>, FCachedFramePlan> CachedFramePlans;
		uint64 LastFramePlanSerial = 0;

		bool BuildCallFramePlan(UFunction* Function, FCallFramePlan& Plan)
		{
			if (!IsInGameThread() || bInvalidatingOwnedCallFrames || IsGarbageCollecting()
				|| IsIncrementalReachabilityAnalysisPending() || !IsValid(Function))
			{
				return false;
			}
			if (!ReuseStats.bEnabled || !bAcceptOwnedCallFrames)
			{
				return ParseCallFramePlan(Function, Plan);
			}
			const TWeakObjectPtr<UFunction> Key(Function);
			if (const FCachedFramePlan* Cached = CachedFramePlans.Find(Key))
			{
				if (Cached->TryResolve(*Function, Plan))
				{
					++ReuseStats.PlanHits;
					return true;
				}
				// An in-place relink without a generation bump also invalidates Rust's
				// cached names/directions. Never silently accept the new shape for an
				// old caller. Reset can run destructors: do not touch borrowed fields again.
				Rureal::Script::ResetScriptPropertyCache();
				return false;
			}
			++ReuseStats.PlanBuilds;
			if (!ParseCallFramePlan(Function, Plan))
			{
				return false;
			}
			if (Plan.bHasLocals || Plan.Parameters.Num() > FrameReuse::MaxSlots || Plan.Size > FrameReuse::MaxBytes
				|| Plan.Alignment > FrameReuse::MaxAlignment || CachedFramePlans.Num() >= FrameReuse::MaxPlans
				|| LastFramePlanSerial == MAX_uint64)
			{
				return true;
			}
			FCachedFramePlan Cached;
			Cached.Generation = Rureal::Script::GetReflectionGeneration();
			Cached.Serial = ++LastFramePlanSerial;
			Cached.Size = Plan.Size;
			Cached.Alignment = Plan.Alignment;
			Cached.FunctionAlignment = Function->GetMinAlignment();
			for (const FProperty* Property : Plan.Parameters)
			{
				Cached.Slots.Add(FCheckedFrameSlot{Property->GetFName(), Property->GetClass()->GetFName(),
					Property->GetPropertyFlags(), Property->GetOffset_ForInternal(), Property->GetSize(), Property->GetMinAlignment()});
				Cached.bCanPark &= CanParkSlot(*Property);
				Cached.OutCount += Property->HasAnyPropertyFlags(CPF_OutParm) ? 1 : 0;
			}
			Plan.OutCount = Cached.OutCount;
			Plan.Serial = Cached.Serial;
			CachedFramePlans.Add(Key, MoveTemp(Cached));
			return true;
		}

		bool IsParkedAddress(const uint8* Params)
		{
			for (const auto& Pair : CachedFramePlans)
			{
				if (Pair.Value.Spare && Pair.Value.Spare->Params == Params)
				{
					return true;
				}
			}
			return false;
		}

		FCachedFramePlan* FindReusablePlan(const TWeakObjectPtr<UFunction>& Function, uint64 Serial)
		{
			if (!Serial || !CanAccessOwnedFrames() || !ReuseStats.bEnabled || !Function.IsValid())
			{
				return nullptr;
			}
			FCachedFramePlan* Cached = CachedFramePlans.Find(Function);
			return Cached && Cached->Serial == Serial && Cached->bCanPark
				&& Cached->Generation == Rureal::Script::GetReflectionGeneration() ? Cached : nullptr;
		}

		FString OwnedFrameFunctionName(const FOwnedCallFrame& Frame)
		{
			return Frame.Function.IsValid() ? Frame.Function->GetPathName() : FString(TEXT("<stale>"));
		}

		FString OwnedFrameSlotName(const FOwnedCallFrame& Frame, int32 Offset)
		{
			for (const FOwnedCallFrame::FSlot& Slot : Frame.Slots)
			{
				if (Slot.Offset == Offset && Slot.Property)
				{
					return Slot.Property->GetName();
				}
			}
			return TEXT("<no slot>");
		}

		FString OwnedFrameSlotType(const FOwnedCallFrame& Frame, int32 Offset)
		{
			for (const FOwnedCallFrame::FSlot& Slot : Frame.Slots)
			{
				if (Slot.Offset == Offset && Slot.Property)
				{
					return Slot.Property->GetClass()->GetName();
				}
			}
			return TEXT("<no slot>");
		}

		void LogOwnedFrameFailure(const FOwnedCallFrame& Frame, int32 Offset, int32 Reason)
		{
			UE_LOG(LogRureal, Verbose,
				TEXT("Owned call frame %s rejected slot %d (%s, %s): reason %d, frame size %d."),
				*OwnedFrameFunctionName(Frame), Offset, *OwnedFrameSlotName(Frame, Offset),
				*OwnedFrameSlotType(Frame, Offset), Reason, Frame.Size);
		}

		// The entry point checks the game thread, acceptance, GC and invalidation
		// before touching the registry. This part only checks the specific lease.
		int32 OwnedFrameLivenessReason(const FOwnedCallFrame& Frame, const void* Params)
		{
			if (Frame.Params != Params)
			{
				return FrameFailure::AddressMismatch;
			}
			if (Frame.bRetired)
			{
				return FrameFailure::Retired;
			}
			if (Frame.bInvoking)
			{
				return FrameFailure::Invoking;
			}
			if (Frame.Generation != Rureal::Script::GetReflectionGeneration() || !Frame.Function.IsValid())
			{
				return FrameFailure::FunctionStale;
			}
			return 0;
		}

		void RetireOwnedCallFrame(uint64 Id)
		{
			if (TUniquePtr<FOwnedCallFrame>* Entry = OwnedCallFrames.Find(Id))
			{
				(*Entry)->bRetired = true;
				if ((*Entry)->bInvoking)
				{
					// Leave both indices intact until the native stack unwinds. A
					// cancelled invocation is never a source of reusable storage.
					(*Entry)->PlanSerial = 0;
					return;
				}

				TGuardValue<int32> Operation(ActiveOwnedCallOperations, ActiveOwnedCallOperations + 1);
				TUniquePtr<FOwnedCallFrame> Frame = MoveTemp(*Entry);
				OwnedCallFrameIds.Remove(Frame->Params);
				OwnedCallFrames.Remove(Id);
				// Even detached properties can run code. Resolve the destination
				// *after* destruction; reentry may have filled or discarded the spare.
				Frame->DestroyValues();
				if (FCachedFramePlan* Cached = FindReusablePlan(Frame->Function, Frame->PlanSerial);
					Cached && !Cached->Spare && Frame->Generation == Cached->Generation)
				{
					Cached->Spare = MoveTemp(Frame);
				}
			}
		}

		class FOwnedCallInvocation
		{
		public:
			FOwnedCallInvocation() = default;
			FOwnedCallInvocation(const FOwnedCallInvocation&) = delete;
			FOwnedCallInvocation& operator=(const FOwnedCallInvocation&) = delete;

			bool Begin(UFunction* Function, const uint8* Params)
			{
				if (!IsInGameThread() || Frame != nullptr || bInvalidatingOwnedCallFrames
					|| IsGarbageCollecting() || IsIncrementalReachabilityAnalysisPending())
				{
					return false;
				}
				const uint64* FoundId = OwnedCallFrameIds.Find(Params);
				if (FoundId == nullptr)
				{
					// The legacy ABI also accepts caller-owned memory, never parked storage.
					return !ReuseStats.bEnabled || !IsParkedAddress(Params);
				}
				FOwnedCallFrame& Entry = *OwnedCallFrames.FindChecked(*FoundId);
				if (!bAcceptOwnedCallFrames || !Function || OwnedFrameLivenessReason(Entry, Params) != 0
					|| Entry.Function.Get() != Function)
				{
					return false;
				}
				Id = *FoundId;
				Frame = &Entry;
				Frame->bInvoking = true;
				++ActiveOwnedCallOperations;
				return true;
			}

			bool IsCurrent() const
			{
				return Frame == nullptr || (!Frame->bRetired && CanAccessOwnedFrames()
					&& Frame->Generation == Rureal::Script::GetReflectionGeneration() && Frame->Function.IsValid());
			}

			bool Matches(const FCallFramePlan& Plan) const
			{
				return Frame == nullptr || (IsCurrent() && Frame->Size == Plan.Size && Frame->Alignment == Plan.Alignment
					&& (Frame->PlanSerial == 0 || Frame->PlanSerial == Plan.Serial));
			}

			bool IsOwned() const { return Frame != nullptr; }

			~FOwnedCallInvocation()
			{
				if (Frame != nullptr)
				{
					Frame->bInvoking = false;
					if (Frame->bRetired)
					{
						RetireOwnedCallFrame(Id);
					}
					--ActiveOwnedCallOperations;
				}
			}

		private:
			uint64 Id = 0;
			FOwnedCallFrame* Frame = nullptr;
		};
	}

	void InvalidateOwnedCallFrames()
	{
		if (!IsInGameThread() || bInvalidatingOwnedCallFrames)
		{
			return;
		}
		TGuardValue<bool> Invalidating(bInvalidatingOwnedCallFrames, true);
		++FrameInvalidationSerial;
		// GC may already hold its lock. No weak resolution or user destructors
		// are needed to discard the parked, fully destroyed built-in values.
		CachedFramePlans.Empty();
		TArray<uint64, TInlineAllocator<16>> Ids;
		for (const auto& Pair : OwnedCallFrames)
		{
			Pair.Value->bRetired = true;
			Ids.Add(Pair.Key);
		}
		for (uint64 Id : Ids)
		{
			RetireOwnedCallFrame(Id);
		}
	}

	void SetOwnedCallFrameAcceptance(bool bAccept)
	{
		if (!IsInGameThread() || bAccept == bAcceptOwnedCallFrames || bInvalidatingOwnedCallFrames)
		{
			return;
		}
		bAcceptOwnedCallFrames = bAccept;
		// Match the Rust module's one-time opt-in. Do not poll the environment on calls.
		static const bool bOptIn = FPlatformMisc::GetEnvironmentVariable(TEXT("RUREAL_FRAME_REUSE")) == TEXT("1");
		ReuseStats.bEnabled = bAccept && bOptIn;
		if (!bAccept)
		{
			InvalidateOwnedCallFrames();
		}
	}

	bool IsOwnedCallFrameBusy()
	{
		return !IsInGameThread() || bInvalidatingOwnedCallFrames || ActiveOwnedCallOperations != 0;
	}

	FrameReuse::FSnapshot FrameReuse::Snapshot()
	{
		if (!IsInGameThread())
		{
			return {};
		}
		FSnapshot Result = ReuseStats;
#if WITH_DEV_AUTOMATION_TESTS
		Result.DestroyedStrings = DestroyedOwnedStringSlots;
#endif
		Result.Plans = CachedFramePlans.Num();
		for (const auto& Pair : CachedFramePlans)
		{
			Result.Parked += Pair.Value.Spare ? 1 : 0;
		}
		return Result;
	}

#if WITH_DEV_AUTOMATION_TESTS
	bool FrameReuse::SetModeForTest(bool bEnabled)
	{
		if (!CanAccessOwnedFrames() || IsOwnedCallFrameBusy() || !OwnedCallFrames.IsEmpty())
		{
			return false;
		}
		CachedFramePlans.Empty();
		ReuseStats.bEnabled = bEnabled;
		return true;
	}
#endif
	FProperty* FindIdleOwnedFrameProperty(uint64 Id, const uint8* Params, int32 Offset)
	{
		if (!CanAccessOwnedFrames())
		{
			return nullptr;
		}
		TUniquePtr<FOwnedCallFrame>* Entry = OwnedCallFrames.Find(Id);
		if (Entry == nullptr || !*Entry || OwnedFrameLivenessReason(**Entry, Params) != 0)
		{
			return nullptr;
		}
		for (const FOwnedCallFrame::FSlot& Slot : (*Entry)->Slots)
		{
			if (Slot.Offset == Offset && Slot.Property)
			{
				return Slot.Property.Get();
			}
		}
		return nullptr;
	}

	bool ReadFrameBool(uint64 Id, uint8* Params, int32 Offset, uint32* Out)
	{
		if (Out == nullptr)
		{
			return false;
		}
		FProperty* Property = FindIdleOwnedFrameProperty(Id, Params, Offset);
		FBoolProperty* Bool = CastField<FBoolProperty>(Property);
		if (Bool == nullptr || Params == nullptr)
		{
			return false;
		}
		*Out = Bool->GetPropertyValue(Params + Offset) ? 1u : 0u;
		return true;
	}

	bool WriteFrameBool(uint64 Id, uint8* Params, int32 Offset, uint32 Value)
	{
		FProperty* Property = FindIdleOwnedFrameProperty(Id, Params, Offset);
		FBoolProperty* Bool = CastField<FBoolProperty>(Property);
		if (Bool == nullptr || Params == nullptr)
		{
			return false;
		}
		Bool->SetPropertyValue(Params + Offset, Value != 0);
		return true;
	}

	bool ReadFrameInterface(uint64 Id, uint8* Params, int32 Offset, uint64* OutId)
	{
		if (OutId == nullptr)
		{
			return false;
		}
		FProperty* Property = FindIdleOwnedFrameProperty(Id, Params, Offset);
		if (CastField<FInterfaceProperty>(Property) == nullptr || Params == nullptr)
		{
			return false;
		}
		const FScriptInterface* Interface = reinterpret_cast<const FScriptInterface*>(Params + Offset);
		UObject* Object = Interface->GetObject();
		*OutId = Object != nullptr ? Rureal::Interop::MakeObjectId(Object) : 0;
		return true;
	}

	// Use the live property's declared type, without resolving or loading the expected path.
	static UClass* MatchFrameReferenceClass(FProperty* Property, uint32 Kind, const ANSICHAR* ExpectedPath)
	{
		if (Property == nullptr || ExpectedPath == nullptr || ExpectedPath[0] == '\0')
		{
			return nullptr;
		}
		using Rureal::Interop::EScriptTypeKind;
		UClass* DeclaredClass = nullptr;
		const FFieldClass* Type = Property->GetClass();
		if (Kind == static_cast<uint32>(EScriptTypeKind::Object) && Type == FObjectProperty::StaticClass())
		{
			DeclaredClass = static_cast<FObjectProperty*>(Property)->PropertyClass.Get();
		}
		else if (Kind == static_cast<uint32>(EScriptTypeKind::Class) && Type == FClassProperty::StaticClass())
		{
			DeclaredClass = static_cast<FClassProperty*>(Property)->MetaClass.Get();
		}
		else if (Kind == static_cast<uint32>(EScriptTypeKind::Interface) && Type == FInterfaceProperty::StaticClass())
		{
			DeclaredClass = static_cast<FInterfaceProperty*>(Property)->InterfaceClass;
		}
		return IsValid(DeclaredClass) && DeclaredClass->GetPathName().Equals(UTF8_TO_TCHAR(ExpectedPath), ESearchCase::IgnoreCase)
			? DeclaredClass : nullptr;
	}

	// Metadata only: a pure out slot has no input object to validate.
	bool MatchFrameReference(uint64 Id, const uint8* Params, int32 Offset, uint32 Kind, const ANSICHAR* ExpectedPath)
	{
		return MatchFrameReferenceClass(FindIdleOwnedFrameProperty(Id, Params, Offset), Kind, ExpectedPath) != nullptr;
	}

	// Read using the live property's representation. The caller's ID is untouched on failure.
	bool ReadFrameReference(uint64 Id, const uint8* Params, int32 Offset, uint32 Kind,
		const ANSICHAR* ExpectedPath, uint64* OutId)
	{
		using Rureal::Interop::EScriptTypeKind;
		FProperty* Property = FindIdleOwnedFrameProperty(Id, Params, Offset);
		UClass* DeclaredClass = MatchFrameReferenceClass(Property, Kind, ExpectedPath);
		if (DeclaredClass == nullptr || Params == nullptr || OutId == nullptr)
		{
			return false;
		}
		const bool bInterface = Kind == static_cast<uint32>(EScriptTypeKind::Interface);
		const uint8* Slot = Params + Offset;
		UObject* Object = bInterface ? reinterpret_cast<const FScriptInterface*>(Slot)->GetObject()
			: static_cast<FObjectProperty*>(Property)->GetObjectPropertyValue(Slot);
		if (Object == nullptr)
		{
			if (Property->HasAnyPropertyFlags(CPF_NonNullable))
			{
				return false;
			}
			*OutId = 0;
			return true;
		}
		if (!IsValid(Object))
		{
			return false;
		}
		if (bInterface)
		{
			// Blueprint implementations need not have a native interface address.
			if (!Object->GetClass()->ImplementsInterface(DeclaredClass))
			{
				return false;
			}
		}
		else if (Kind == static_cast<uint32>(EScriptTypeKind::Class))
		{
			const UClass* Class = Cast<UClass>(Object);
			if (Class == nullptr || !Class->IsChildOf(DeclaredClass))
			{
				return false;
			}
		}
		else if (!Object->IsA(DeclaredClass))
		{
			return false;
		}
		const uint64 ObjectId = Rureal::Interop::MakeObjectId(Object);
		if (ObjectId == 0 || Rureal::Script::ResolveObject(ObjectId) != Object)
		{
			return false;
		}
		*OutId = ObjectId;
		return true;
	}

	bool WriteFrameInterface(uint64 Id, uint8* Params, int32 Offset, uint64 ObjectId, const ANSICHAR* ExpectedPath)
	{
		FProperty* Property = FindIdleOwnedFrameProperty(Id, Params, Offset);
		UClass* InterfaceClass = MatchFrameReferenceClass(Property,
			static_cast<uint32>(Rureal::Interop::EScriptTypeKind::Interface), ExpectedPath);
		if (InterfaceClass == nullptr || Params == nullptr)
		{
			return false;
		}
		UObject* Object = ObjectId != 0 ? Rureal::Script::ResolveObject(ObjectId) : nullptr;
		if (Object == nullptr ? ObjectId != 0 || Property->HasAnyPropertyFlags(CPF_NonNullable)
			: !Object->GetClass()->ImplementsInterface(InterfaceClass))
		{
			return false;
		}
		FScriptInterface* Interface = reinterpret_cast<FScriptInterface*>(Params + Offset);
		Interface->SetObject(Object);
		Interface->SetInterface(Object != nullptr ? Object->GetInterfaceAddress(InterfaceClass) : nullptr);
		return true;
	}

	bool ValidateFrameObject(uint64 Id, uint8* Params, int32 Offset, uint32 Kind, const ANSICHAR* ExpectedPath, uint64 ObjectId)
	{
		using Rureal::Interop::EScriptTypeKind;
		if (Kind != static_cast<uint32>(EScriptTypeKind::Object) && Kind != static_cast<uint32>(EScriptTypeKind::Class))
		{
			return false;
		}
		FProperty* Property = FindIdleOwnedFrameProperty(Id, Params, Offset);
		UClass* DeclaredClass = MatchFrameReferenceClass(Property, Kind, ExpectedPath);
		if (DeclaredClass == nullptr)
		{
			return false;
		}
		if (ObjectId == 0)
		{
			return !Property->HasAnyPropertyFlags(CPF_NonNullable);
		}
		UObject* Object = Rureal::Script::ResolveObject(ObjectId);
		if (Kind == static_cast<uint32>(EScriptTypeKind::Class))
		{
			UClass* Class = Cast<UClass>(Object);
			return Class != nullptr && Class->IsChildOf(DeclaredClass);
		}
		return Object != nullptr && Object->IsA(DeclaredClass);
	}

	// Count -1 queries only the shape. Leave the complete caller buffer untouched on failure.
	int32 DescribeCallFrameV1(const void* RawFunction, const ANSICHAR* const* Names, int32 Count, int32* Out)
	{
		if (Out == nullptr || Count < -1 || Count > MAX_uint8 || (Count > 0 && Names == nullptr))
		{
			return -1;
		}
		FCallFramePlan Plan;
		if (!BuildCallFramePlan(const_cast<UFunction*>(static_cast<const UFunction*>(RawFunction)), Plan))
		{
			return -2;
		}
		if (Count >= 0)
		{
			if (Count != Plan.Parameters.Num() - (Plan.Return != nullptr ? 1 : 0))
			{
				return -3;
			}
			// The experimental path can publish directly from the checked chain
			// after validating every name. Do not partially write on a late mismatch.
			TArray<int32, TInlineAllocator<16>> Offsets;
			int32 Named = 0;
			for (const FProperty* Property : Plan.Parameters)
			{
				if (Property == Plan.Return)
				{
					continue;
				}
				const ANSICHAR* Name = Names[Named++];
				if (Name == nullptr || Property->GetFName() != FName(UTF8_TO_TCHAR(Name)))
				{
					return -3;
				}
				if (!ReuseStats.bEnabled)
				{
					Offsets.Add(Property->GetOffset_ForInternal());
				}
			}
			if (ReuseStats.bEnabled)
			{
				int32 Index = 3;
				for (const FProperty* Property : Plan.Parameters)
				{
					if (Property != Plan.Return)
					{
						Out[Index++] = Property->GetOffset_ForInternal();
					}
				}
			}
			else
			{
				for (int32 Index = 0; Index < Offsets.Num(); ++Index)
				{
					Out[3 + Index] = Offsets[Index];
				}
			}
		}
		Out[0] = Plan.Size;
		Out[1] = Plan.Alignment;
		Out[2] = Plan.Return != nullptr ? Plan.Return->GetOffset_ForInternal() : -1;
		return 0;
	}


	// The caller must already have resolved a live UFunction in the current generation.
	void* CreateOwnedCallFrameV1(const void* RawFunction, int32 Size, int32 Alignment, uint64* OutId)
	{
		if (OutId == nullptr)
		{
			return nullptr;
		}
		*OutId = 0;
		if (!CanAccessOwnedFrames() || LastOwnedCallFrameId == MAX_uint64)
		{
			return nullptr;
		}
		TGuardValue<int32> Operation(ActiveOwnedCallOperations, ActiveOwnedCallOperations + 1);
		const uint64 Generation = Rureal::Script::GetReflectionGeneration();
		const uint64 Invalidation = FrameInvalidationSerial;
		UFunction* Function = const_cast<UFunction*>(static_cast<const UFunction*>(RawFunction));
		if (!IsValid(Function))
		{
			return nullptr;
		}
		FCallFramePlan Plan;
		if (!BuildCallFramePlan(Function, Plan))
		{
			return nullptr;
		}
		if (Size != Plan.Size || Alignment != Plan.Alignment)
		{
			UE_LOG(LogRureal, Verbose,
				TEXT("Owned call frame rejected for %s: requested size %d/alignment %d, resolved size %d/alignment %d."),
				*Function->GetPathName(), Size, Alignment, Plan.Size, Plan.Alignment);
			return nullptr;
		}

		const TWeakObjectPtr<UFunction> Owner(Function);
		// Struct initialization may call user code, including GC. Hold the owner
		// through construction and partial rollback only, never in the cache.
		TStrongObjectPtr<UFunction> ConstructionPin;
		const auto CanPublish = [&]()
		{
			return Invalidation == FrameInvalidationSerial && CanAccessOwnedFrames()
				&& Generation == Rureal::Script::GetReflectionGeneration() && Owner.Get() == Function
				&& LastOwnedCallFrameId != MAX_uint64;
		};
		// A spare is checked out exclusively before any constructor runs. Reentry
		// can grow or clear the map, but cannot move the checked-out allocation.
		TUniquePtr<FOwnedCallFrame> Frame;
		if (FCachedFramePlan* Cached = FindReusablePlan(Owner, Plan.Serial))
		{
			Frame = MoveTemp(Cached->Spare);
		}
		const bool bReused = Frame != nullptr;
		const SIZE_T AllocationSize = FMath::Max(1, Size);
		if (bReused)
		{
			if (!Frame->bRetired || Frame->bInvoking || Frame->Initialized != 0 || Frame->Function != Owner
				|| Frame->Generation != Generation || Frame->PlanSerial != Plan.Serial
				|| Frame->Size != Size || Frame->Alignment != Alignment || Frame->Slots.Num() != Plan.Parameters.Num())
			{
				return nullptr;
			}
			Frame->bRetired = false;
		}
		else
		{
			Frame = MakeUnique<FOwnedCallFrame>();
			Frame->Function = Owner;
			Frame->Generation = Generation;
			Frame->PlanSerial = Plan.Serial;
			Frame->Size = Size;
			Frame->Alignment = Alignment;
			for (const FProperty* Property : Plan.Parameters)
			{
				if (Property->GetClass() == FStructProperty::StaticClass() && !ConstructionPin.IsValid())
				{
					ConstructionPin.Reset(Function);
				}
				const int32 Offset = Property->GetOffset_ForInternal();
				TUniquePtr<FProperty> Detached = DetachFrameSlotProperty(*Property);
				if (!CanPublish())
				{
					return nullptr;
				}
				if (!Detached)
				{
					UE_LOG(LogRureal, Verbose, TEXT("Owned call frame rejected %s: cannot detach slot %s (%s)."),
						*Function->GetPathName(), *Property->GetName(), *Property->GetClass()->GetName());
					return nullptr;
				}
				// Enum storage does not carry the wrapper's offset in the UFunction.
				Frame->Slots.Add(FOwnedCallFrame::FSlot{MoveTemp(Detached), Offset});
			}
			Frame->Params = static_cast<uint8*>(FMemory::Malloc(AllocationSize, Alignment));
		}
		if (!IsCallFrameAddressValid(Plan, Frame->Params) || !CanPublish())
		{
			return nullptr;
		}
		// Clear padding and the zero-argument sentinel too. Always run the UE
		// constructors; partial failure unwinds only the initialized prefix.
		FMemory::Memzero(Frame->Params, AllocationSize);
		for (const FOwnedCallFrame::FSlot& Slot : Frame->Slots)
		{
			Slot.Property->InitializeValue(Frame->Params + Slot.Offset);
			++Frame->Initialized;
			if (!CanPublish())
			{
				return nullptr;
			}
		}
		if (ReuseStats.bEnabled)
		{
			ReuseStats.ReusedFrames += bReused ? 1 : 0;
			ReuseStats.NewFrames += bReused ? 0 : 1;
		}
		const uint64 Id = ++LastOwnedCallFrameId;
		uint8* Params = Frame->Params;
		OwnedCallFrameIds.Add(Params, Id);
		OwnedCallFrames.Add(Id, MoveTemp(Frame));
		*OutId = Id;
		return Params;
	}

	void ReleaseOwnedCallFrameV1(uint64 Id)
	{
		// Rust owns only the token and must release it on the game thread.
		if (ensureMsgf(IsInGameThread(), TEXT("Owned call frames must be released on the game thread.")))
		{
			RetireOwnedCallFrame(Id);
		}
	}

	// Identity-only snapshot, including frames with no slots. This does not pin the frame.
	int32 OwnedCallFrameLiveV1(uint64 Id, const void* Params, const void* RawFunction)
	{
		if (const int32 Failure = OwnedFrameAccessFailure())
		{
			return Failure;
		}
		const TUniquePtr<FOwnedCallFrame>* Entry = OwnedCallFrames.Find(Id);
		if (Entry == nullptr)
		{
			return FrameFailure::UnknownId;
		}
		const FOwnedCallFrame& Frame = **Entry;
		if (const int32 Reason = OwnedFrameLivenessReason(Frame, Params))
		{
			return Reason;
		}
		return Frame.Function.Get() == RawFunction ? 1 : FrameFailure::FunctionStale;
	}

	int32 OwnedCallFrameSlotWidthV1(uint64 Id, const void* Params, int32 Offset, int32 Kind)
	{
		if (const int32 Failure = OwnedFrameAccessFailure())
		{
			return Failure;
		}
		if (Offset < 0)
		{
			return FrameFailure::BadOffset;
		}
		const TUniquePtr<FOwnedCallFrame>* Entry = OwnedCallFrames.Find(Id);
		if (Entry == nullptr)
		{
			return FrameFailure::UnknownId;
		}
		const FOwnedCallFrame& Frame = **Entry;
		if (const int32 Reason = OwnedFrameLivenessReason(Frame, Params))
		{
			LogOwnedFrameFailure(Frame, Offset, Reason);
			return Reason;
		}
		for (const FOwnedCallFrame::FSlot& Slot : Frame.Slots)
		{
			if (Slot.Offset == Offset)
			{
				int32 Failure = 0;
				const int32 Width = GetSlotCodecWidth(*Slot.Property, static_cast<EOwnedSlotKind>(Kind), &Failure);
				if (Width > 0)
				{
					return Width;
				}
				const int32 Reason = Failure != 0 ? Failure : FrameFailure::ScalarKind;
				LogOwnedFrameFailure(Frame, Offset, Reason);
				return Reason;
			}
		}
		LogOwnedFrameFailure(Frame, Offset, FrameFailure::NoSlot);
		return FrameFailure::NoSlot;
	}

	static bool MatchesContainerLeaf(const FProperty* Property, int32 Tag)
	{
		if (Property == nullptr)
		{
			return false;
		}
		const FFrameScalarCodec Codec = ClassifyFrameScalar(*Property);
		return static_cast<int32>(Codec.Kind) == Tag && IsDetachableFrameContainerLeaf(Codec.Kind)
			&& GetSlotCodecWidth(*Property, Codec.Slot) > 0;
	}

	int32 OwnedCallFrameContainerMatchV1(uint64 Id, const void* Params, int32 Index,
		int32 Kind, int32 First, int32 Second)
	{
		if (!CanAccessOwnedFrames() || Index < -1)
		{
			return 0;
		}
		const TUniquePtr<FOwnedCallFrame>* Entry = OwnedCallFrames.Find(Id);
		if (Entry == nullptr || OwnedFrameLivenessReason(**Entry, Params) != 0)
		{
			return 0;
		}
		// Match the container readers' index convention, which excludes the return slot.
		const bool bReadReturn = Index == -1;
		for (TFieldIterator<FProperty> It((*Entry)->Function.Get()); It && It->HasAnyPropertyFlags(CPF_Parm); ++It)
		{
			if (It->HasAnyPropertyFlags(CPF_ReturnParm) != bReadReturn)
			{
				continue;
			}
			if (!bReadReturn && Index-- != 0)
			{
				continue;
			}
			using Rureal::Interop::EScriptTypeKind;
			switch (static_cast<EScriptTypeKind>(Kind))
			{
			case EScriptTypeKind::Array:
				if (const auto* Array = CastField<FArrayProperty>(*It))
				{
					return Second == 0 && MatchesContainerLeaf(Array->Inner, First);
				}
				break;
			case EScriptTypeKind::Set:
				if (const auto* Set = CastField<FSetProperty>(*It))
				{
					return Second == 0 && MatchesContainerLeaf(Set->ElementProp, First);
				}
				break;
			case EScriptTypeKind::Map:
				if (const auto* Map = CastField<FMapProperty>(*It))
				{
					return MatchesContainerLeaf(Map->KeyProp, First) && MatchesContainerLeaf(Map->ValueProp, Second);
				}
				break;
			default: break;
			}
			return 0;
		}
		return 0;
	}

	int32 OwnedCallFrameStructWidthV1(uint64 Id, const void* Params, int32 Offset, const ANSICHAR* StructPath, int32 Size)
	{
		if (const int32 Failure = OwnedFrameAccessFailure())
		{
			return Failure;
		}
		if (Offset < 0 || StructPath == nullptr || StructPath[0] == '\0' || Size <= 0)
		{
			return FrameFailure::BadArgument;
		}
		const TUniquePtr<FOwnedCallFrame>* Entry = OwnedCallFrames.Find(Id);
		if (Entry == nullptr)
		{
			return FrameFailure::UnknownId;
		}
		const FOwnedCallFrame& Frame = **Entry;
		if (const int32 Reason = OwnedFrameLivenessReason(Frame, Params))
		{
			LogOwnedFrameFailure(Frame, Offset, Reason);
			return Reason;
		}
		for (const FOwnedCallFrame::FSlot& Slot : Frame.Slots)
		{
			if (Slot.Offset != Offset)
			{
				continue;
			}
			int32 Reason = 0;
			const FStructProperty* StructProperty = CastField<FStructProperty>(Slot.Property.Get());
			if (StructProperty == nullptr || StructProperty->Struct == nullptr)
			{
				Reason = FrameFailure::StructNotStruct;
			}
			else if (StructProperty->GetSize() != Size)
			{
				Reason = FrameFailure::StructSize;
			}
			else if (!StructProperty->Struct->GetPathName().Equals(UTF8_TO_TCHAR(StructPath), ESearchCase::CaseSensitive))
			{
				Reason = FrameFailure::StructPath;
			}
			if (Reason != 0)
			{
				LogOwnedFrameFailure(Frame, Offset, Reason);
				return Reason;
			}
			return Size;
		}
		LogOwnedFrameFailure(Frame, Offset, FrameFailure::NoSlot);
		return FrameFailure::NoSlot;
	}

	int32 OwnedCallFrameObjectKindV1(uint64 Id, const void* Params, int32 Offset, int32 RequestedKind)
	{
		if (const int32 Failure = OwnedFrameAccessFailure())
		{
			return Failure;
		}
		if (Offset < 0)
		{
			return FrameFailure::BadOffset;
		}
		const TUniquePtr<FOwnedCallFrame>* Entry = OwnedCallFrames.Find(Id);
		if (Entry == nullptr)
		{
			return FrameFailure::UnknownId;
		}
		const FOwnedCallFrame& Frame = **Entry;
		if (const int32 Reason = OwnedFrameLivenessReason(Frame, Params))
		{
			LogOwnedFrameFailure(Frame, Offset, Reason);
			return Reason;
		}
		for (const FOwnedCallFrame::FSlot& Slot : Frame.Slots)
		{
			if (Slot.Offset != Offset)
			{
				continue;
			}
			const FFieldClass* Type = Slot.Property->GetClass();
			const int32 Kind = Type == FClassProperty::StaticClass()
				? static_cast<int32>(EOwnedSlotKind::Class)
				: Type == FObjectProperty::StaticClass() ? static_cast<int32>(EOwnedSlotKind::Object) : 0;
			if (Kind == 0 || (RequestedKind != 0 && RequestedKind != Kind))
			{
				LogOwnedFrameFailure(Frame, Offset, FrameFailure::ObjectKind);
				return FrameFailure::ObjectKind;
			}
			return Kind;
		}
		LogOwnedFrameFailure(Frame, Offset, FrameFailure::NoSlot);
		return FrameFailure::NoSlot;
	}

	namespace ForwardFrameAbi
	{
		using ptr = const void*;
		using i32 = int32;
		using u64 = uint64;
		using utf8ptrarray = const ANSICHAR* const*;
		using utf8 = const ANSICHAR*;
		using i32ptr = i32*;
		using u64ptr = u64*;
		using TResult_ptr = void*;
		using TResult_i32 = i32;
		using TResult_void = void;

		static_assert(sizeof(void*) == 8 && alignof(void*) == 8);
		static_assert(sizeof(i32) == 4 && alignof(i32) == 4);
		static_assert(sizeof(u64) == 8 && alignof(u64) == 8);
		static_assert(sizeof(ANSICHAR) == 1 && alignof(ANSICHAR) == 1);
	}

	// The published forward-frame keys keep their original spelling but use exact typed lookup.
#if PLATFORM_WINDOWS
#define RUREAL_FORWARD_FRAME_CC_c64 __cdecl
#else
#define RUREAL_FORWARD_FRAME_CC_c64
#endif
#define RUREAL_FORWARD_FRAME_BINDER(Binder, Convention) \
	namespace ForwardFrameAbi { \
		using ::Binder::RurealBinderName; \
		static constexpr ANSICHAR NativeBinder[] = #Binder; \
		template <typename R, typename... Args> \
		using TFunction = R (RUREAL_FORWARD_FRAME_CC_##Convention *)(Args...); \
	}
#define RUREAL_FORWARD_FRAME(Symbol, Alias, Native, Key, Result, ...) \
	namespace ForwardFrameAbi { using Alias = TFunction<TResult_##Result, __VA_ARGS__>; } \
	static_assert(std::is_same_v<decltype(&Native), ForwardFrameAbi::Alias>, #Native " ABI mismatch"); \
	static_assert(sizeof(ForwardFrameAbi::Alias) == 8); \
	static const FRsBoundFunction Native##Binding = FRsBindsRegistry::RegisterTypedBoundFunction( \
		ForwardFrameAbi::RurealBinderName, ForwardFrameAbi::NativeBinder, #Key, reinterpret_cast<void*>(&Native), \
		GetRurealFunctionSize(static_cast<ForwardFrameAbi::Alias>(&Native)));
#define RUREAL_FORWARD_FRAME_SLOT_KIND(Name, Id)
#define RUREAL_FORWARD_FRAME_FAILURE(...)
#include "../../../../Rust/crates/rureal-core/forward_frame_abi.inl"
#undef RUREAL_FORWARD_FRAME_FAILURE
#undef RUREAL_FORWARD_FRAME_SLOT_KIND
#undef RUREAL_FORWARD_FRAME
#undef RUREAL_FORWARD_FRAME_BINDER
#undef RUREAL_FORWARD_FRAME_CC_c64

#if WITH_DEV_AUTOMATION_TESTS
	IMPLEMENT_SIMPLE_AUTOMATION_TEST(FRsForwardFrameTypedLookupTest, "Rureal.Interop.ForwardFrameTypedLookup",
		EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

	bool FRsForwardFrameTypedLookupTest::RunTest(const FString& Parameters)
	{
		constexpr ANSICHAR Binder[] = "Bind_UReflection";
		constexpr ANSICHAR Key[] = "DescribeCallFrameV1_i32_ptr_utf8ptrarray_i32_i32ptr_c64";
		constexpr int32 ParameterBytes = 28;
		TestTrue(TEXT("Published key resolves to the checked native function"),
			FRsBindsRegistry::GetBoundFunction(Binder, Key, ParameterBytes) == reinterpret_cast<void*>(&DescribeCallFrameV1));

		AddExpectedError(TEXT("Noncanonical typed lookup"), EAutomationExpectedErrorFlags::Contains, 2);
		TestNull(TEXT("Folded binder spelling is rejected"),
			FRsBindsRegistry::GetBoundFunction("bind_ureflection", Key, ParameterBytes));
		TestNull(TEXT("Folded key spelling is rejected"),
			FRsBindsRegistry::GetBoundFunction(Binder, "describecallframev1_i32_ptr_utf8ptrarray_i32_i32ptr_c64", ParameterBytes));

		AddExpectedError(TEXT("Parameter size mismatch"), EAutomationExpectedErrorFlags::Contains, 1);
		TestNull(TEXT("Incorrect parameter byte count is rejected"),
			FRsBindsRegistry::GetBoundFunction(Binder, Key, ParameterBytes + 1));
		return true;
	}

	IMPLEMENT_SIMPLE_AUTOMATION_TEST(FRsOwnedFrameContainerLeafTest, "Rureal.Interop.OwnedFrameContainerLeaf",
		EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

	bool FRsOwnedFrameContainerLeafTest::RunTest(const FString& Parameters)
	{
		using Rureal::Interop::EScriptTypeKind;
		TStrongObjectPtr<UFunction> Function(NewObject<UFunction>(GetTransientPackage()));
		auto* Numbers = new FArrayProperty(Function.Get(), TEXT("Numbers"));
		Numbers->AddCppProperty(new FUInt64Property(Numbers, NAME_None));
		Numbers->SetPropertyFlags(CPF_Parm);
		Function->AddCppProperty(Numbers);
		Function->StaticLink(true);

		int32 Layout[3] = {};
		if (!TestEqual(TEXT("Describe the scalar array frame"), DescribeCallFrameV1(Function.Get(), nullptr, -1, Layout), 0))
		{
			return false;
		}
		uint64 Id = 0;
		const void* Params = CreateOwnedCallFrameV1(Function.Get(), Layout[0], Layout[1], &Id);
		if (!TestNotNull(TEXT("Allocate the scalar array frame"), Params))
		{
			return false;
		}
		const int32 Array = static_cast<int32>(EScriptTypeKind::Array);
		TestEqual(TEXT("An empty array still matches its exact leaf kind"),
			OwnedCallFrameContainerMatchV1(Id, Params, 0, Array, static_cast<int32>(EScriptTypeKind::UInt64), 0), 1);
		TestEqual(TEXT("An empty array does not match a same-width leaf kind"),
			OwnedCallFrameContainerMatchV1(Id, Params, 0, Array, static_cast<int32>(EScriptTypeKind::Int64), 0), 0);
		ReleaseOwnedCallFrameV1(Id);

		TStrongObjectPtr<UFunction> ReferenceFunction(NewObject<UFunction>(GetTransientPackage()));
		auto* Objects = new FArrayProperty(ReferenceFunction.Get(), TEXT("Objects"));
		auto* Object = new FObjectProperty(Objects, NAME_None);
		Object->PropertyClass = AActor::StaticClass();
		Objects->AddCppProperty(Object);
		Objects->SetPropertyFlags(CPF_Parm);
		ReferenceFunction->AddCppProperty(Objects);
		ReferenceFunction->StaticLink(true);
		if (!TestEqual(TEXT("The reference array has a reflected layout"),
			DescribeCallFrameV1(ReferenceFunction.Get(), nullptr, -1, Layout), 0))
		{
			return false;
		}
		Id = 0;
		Params = CreateOwnedCallFrameV1(ReferenceFunction.Get(), Layout[0], Layout[1], &Id);
		TestNull(TEXT("A reference array cannot be detached into an owned frame"), Params);
		if (Params != nullptr)
		{
			ReleaseOwnedCallFrameV1(Id);
		}
		return true;
	}

	IMPLEMENT_SIMPLE_AUTOMATION_TEST(FRsOwnedFrameDetachAdmissionTest, "Rureal.Interop.OwnedFrameDetachAdmission",
		EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

	bool FRsOwnedFrameDetachAdmissionTest::RunTest(const FString& Parameters)
	{
		TStrongObjectPtr<UFunction> Function(NewObject<UFunction>(GetTransientPackage()));

		auto* Int = new FIntProperty(Function.Get(), TEXT("Int"));
		auto* Wide = new FUInt32Property(Function.Get(), TEXT("Wide"));
		TestTrue(TEXT("A signed scalar leaf detaches"), CanDetachFrameProperty(Int));
		TestTrue(TEXT("uint32 remains a top-level scalar leaf"), CanDetachFrameProperty(Wide));

		auto* IntArray = new FArrayProperty(Function.Get(), TEXT("IntArray"));
		IntArray->AddCppProperty(new FIntProperty(IntArray, NAME_None));
		auto* WideArray = new FArrayProperty(Function.Get(), TEXT("WideArray"));
		WideArray->AddCppProperty(new FUInt32Property(WideArray, NAME_None));
		TestTrue(TEXT("A shared scalar element still detaches"), CanDetachFrameProperty(IntArray));
		TestFalse(TEXT("uint32 has no shared container element bit"), CanDetachFrameProperty(WideArray));

		auto* Nested = new FArrayProperty(Function.Get(), TEXT("Nested"));
		auto* Inner = new FArrayProperty(Nested, NAME_None);
		Inner->AddCppProperty(new FIntProperty(Inner, NAME_None));
		Nested->AddCppProperty(Inner);
		TestFalse(TEXT("Nested containers share no frame container bit"), CanDetachFrameProperty(Nested));

		auto* Map = new FMapProperty(Function.Get(), TEXT("Map"));
		auto* MapKey = new FIntProperty(Map, NAME_None);
		MapKey->SetPropertyFlags(CPF_HasGetValueTypeHash);
		Map->AddCppProperty(MapKey);
		Map->AddCppProperty(new FStrProperty(Map, NAME_None));
		TestTrue(TEXT("A detached map with scalar leaves is admitted"), CanDetachFrameProperty(Map));

		auto* Set = new FSetProperty(Function.Get(), TEXT("Set"));
		auto* SetKey = new FIntProperty(Set, NAME_None);
		SetKey->SetPropertyFlags(CPF_HasGetValueTypeHash);
		Set->AddCppProperty(SetKey);
		TestTrue(TEXT("A detached set with a scalar leaf is admitted"), CanDetachFrameProperty(Set));

		auto* Optional = new FOptionalProperty(Function.Get(), TEXT("Optional"));
		Optional->SetValueProperty(new FIntProperty(Optional, NAME_None));
		TestFalse(TEXT("Optional has no shared owned frame bit"), CanDetachFrameProperty(Optional));

		auto* Struct = new FStructProperty(Function.Get(), TEXT("Struct"));
		Struct->Struct = FindObject<UScriptStruct>(nullptr, TEXT("/Script/CoreUObject.Vector"));
		if (!TestNotNull(TEXT("The struct fixture resolves"), Struct->Struct.Get()))
		{
			return false;
		}
		TestTrue(TEXT("A complete top-level struct slot detaches"), CanDetachFrameProperty(Struct));
		auto* StructArray = new FArrayProperty(Function.Get(), TEXT("StructArray"));
		auto* StructElement = new FStructProperty(StructArray, NAME_None);
		StructElement->Struct = Struct->Struct;
		StructArray->AddCppProperty(StructElement);
		TestFalse(TEXT("A struct container element is not a scalar leaf"), CanDetachFrameProperty(StructArray));

		auto* Object = new FObjectProperty(Function.Get(), TEXT("Object"));
		Object->PropertyClass = AActor::StaticClass();
		TestTrue(TEXT("A top-level object reference detaches"), CanDetachFrameProperty(Object));

		auto* Interface = new FInterfaceProperty(Function.Get(), TEXT("Interface"));
		Interface->SetInterfaceClass(UInterface::StaticClass());
		TestTrue(TEXT("A top-level interface reference detaches"), CanDetachFrameProperty(Interface));

		UEnum* Enum = StaticEnum<ECollisionChannel>();
		if (!TestNotNull(TEXT("The enum fixture resolves"), Enum))
		{
			return false;
		}
		auto* EnumProperty = new FEnumProperty(Function.Get(), TEXT("Enum"));
		EnumProperty->AddCppProperty(new FIntProperty(EnumProperty, NAME_None));
		EnumProperty->SetEnum(Enum);
		TestTrue(TEXT("A top-level enum slot detaches"), CanDetachFrameProperty(EnumProperty));

		auto* ByteEnum = new FByteProperty(Function.Get(), TEXT("ByteEnum"));
		ByteEnum->Enum = Enum;
		TestTrue(TEXT("An enum-backed byte uses the top-level uint8 rule"), CanDetachFrameProperty(ByteEnum));

		auto* EnumArray = new FArrayProperty(Function.Get(), TEXT("EnumArray"));
		auto* EnumElement = new FEnumProperty(EnumArray, NAME_None);
		EnumElement->AddCppProperty(new FIntProperty(EnumElement, NAME_None));
		EnumElement->SetEnum(Enum);
		EnumArray->AddCppProperty(EnumElement);
		TestFalse(TEXT("An enum container element has no scalar element bit"), CanDetachFrameProperty(EnumArray));

		// Integration: the shared predicate is what rejects the real frame allocation.
		TStrongObjectPtr<UFunction> WideFunction(NewObject<UFunction>(GetTransientPackage()));
		auto* WideParam = new FArrayProperty(WideFunction.Get(), TEXT("Values"));
		WideParam->AddCppProperty(new FUInt32Property(WideParam, NAME_None));
		WideParam->SetPropertyFlags(CPF_Parm);
		WideFunction->AddCppProperty(WideParam);
		WideFunction->StaticLink(true);
		int32 WideLayout[3] = {};
		if (!TestEqual(TEXT("Describe the uint32 array frame"),
			DescribeCallFrameV1(WideFunction.Get(), nullptr, -1, WideLayout), 0))
		{
			return false;
		}
		uint64 WideId = 0;
		void* WideParams = CreateOwnedCallFrameV1(WideFunction.Get(), WideLayout[0], WideLayout[1], &WideId);
		TestNull(TEXT("A uint32 array cannot allocate an owned frame"), WideParams);
		if (WideParams != nullptr)
		{
			ReleaseOwnedCallFrameV1(WideId);
		}

		return true;
	}

	IMPLEMENT_SIMPLE_AUTOMATION_TEST(FRsOwnedEnumCallFrameTest, "Rureal.Interop.OwnedEnumCallFrame",
		EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

	bool FRsOwnedEnumCallFrameTest::RunTest(const FString& Parameters)
	{
		UEnum* Enum = StaticEnum<ECollisionChannel>();
		if (!TestNotNull(TEXT("Enum metadata for the fixture"), Enum))
		{
			return false;
		}
		TStrongObjectPtr<UFunction> Function(NewObject<UFunction>(GetTransientPackage()));
		auto* Guard = new FInt64Property(Function.Get(), TEXT("Guard"));
		Guard->SetPropertyFlags(CPF_Parm);
		auto* Wide = new FEnumProperty(Function.Get(), TEXT("Wide"));
		Wide->AddCppProperty(new FIntProperty(Wide, NAME_None));
		Wide->SetEnum(Enum);
		Wide->SetPropertyFlags(CPF_Parm);
		auto* Byte = new FByteProperty(Function.Get(), TEXT("ReturnValue"));
		Byte->Enum = Enum;
		Byte->SetPropertyFlags(CPF_Parm | CPF_OutParm | CPF_ReturnParm);
		auto* Bool = new FBoolProperty(Function.Get(), TEXT("Flag"));
		Bool->SetBoolSize(sizeof(bool), true);
		Bool->SetPropertyFlags(CPF_Parm);
		Function->AddCppProperty(Byte);
		Function->AddCppProperty(Bool);
		Function->AddCppProperty(Wide);
		Function->AddCppProperty(Guard);
		Function->StaticLink(true);

		const ANSICHAR* Names[] = {"Guard", "Wide", "Flag"};
		int32 Layout[6] = {};
		if (!TestEqual(TEXT("Describe enum input and return slots"),
			DescribeCallFrameV1(Function.Get(), Names, UE_ARRAY_COUNT(Names), Layout), 0))
		{
			return false;
		}
		const int32 GuardOffset = Layout[3];
		const int32 WideOffset = Layout[4];
		const int32 BoolOffset = Layout[5];
		const int32 ByteOffset = Layout[2];
		TestTrue(TEXT("Wide input and byte return are distinct, nonzero slots"),
			GuardOffset == 0 && WideOffset > GuardOffset && ByteOffset > WideOffset);

		uint64 Id = 0;
		uint8* Params = static_cast<uint8*>(CreateOwnedCallFrameV1(Function.Get(), Layout[0], Layout[1], &Id));
		if (!TestNotNull(TEXT("Allocate a frame with both enum property kinds"), Params))
		{
			return false;
		}
		const FOwnedCallFrame& Frame = *OwnedCallFrames.FindChecked(Id);
		if (!TestEqual(TEXT("The frame owns all four slots"), Frame.Slots.Num(), 4))
		{
			ReleaseOwnedCallFrameV1(Id);
			return false;
		}
		const FOwnedCallFrame::FSlot& WideSlot = Frame.Slots[1];
		const FOwnedCallFrame::FSlot& ByteSlot = Frame.Slots[3];
		const FByteProperty* DetachedByte = CastField<FByteProperty>(ByteSlot.Property.Get());
		TestTrue(TEXT("Wide enum stores only its detached signed backing field"),
			WideSlot.Property->GetClass() == FIntProperty::StaticClass()
			&& WideSlot.Property.Get() != Wide->GetUnderlyingProperty());
		TestTrue(TEXT("Byte return stores a detached byte without UEnum metadata"),
			DetachedByte != nullptr && DetachedByte != Byte && DetachedByte->Enum == nullptr && Byte->Enum == Enum);
		const bool bValidLayout = TestTrue(TEXT("Enum widths match the native slots"),
			Wide->GetSize() == sizeof(int32) && Byte->GetSize() == sizeof(uint8)
			&& WideSlot.Property->GetSize() == sizeof(int32) && ByteSlot.Property->GetSize() == sizeof(uint8));
		const bool bValidOffsets = TestTrue(TEXT("Detached fields use the aligned outer slot offsets"),
			GuardOffset == Guard->GetOffset_ForInternal()
			&& WideSlot.Offset == WideOffset && WideOffset == Wide->GetOffset_ForInternal()
			&& ByteSlot.Offset == ByteOffset && ByteOffset == Byte->GetOffset_ForInternal()
			&& reinterpret_cast<UPTRINT>(Params + WideOffset) % alignof(int32) == 0
			&& reinterpret_cast<UPTRINT>(Params + ByteOffset) % alignof(uint8) == 0);
		if (!bValidLayout || !bValidOffsets)
		{
			ReleaseOwnedCallFrameV1(Id);
			return false;
		}

		const auto SlotWidth = [Id, Params](int32 Offset, EOwnedSlotKind Kind)
		{
			return OwnedCallFrameSlotWidthV1(Id, Params, Offset, static_cast<int32>(Kind));
		};
		TestEqual(TEXT("Signed 64-bit scalar codec matches the guard"), SlotWidth(GuardOffset, EOwnedSlotKind::I64), 8);
		TestEqual(TEXT("Signed 32-bit codec matches the enum backing slot"), SlotWidth(WideOffset, EOwnedSlotKind::I32), 4);
		TestEqual(TEXT("Unsigned byte codec matches the byte enum return"), SlotWidth(ByteOffset, EOwnedSlotKind::U8), 1);
		TestEqual(TEXT("Same-width float is not the enum backing kind"), SlotWidth(WideOffset, EOwnedSlotKind::F32), FrameFailure::ScalarKind);
		TestEqual(TEXT("Same-width unsigned integer is not the signed kind"), SlotWidth(WideOffset, EOwnedSlotKind::U32), FrameFailure::ScalarKind);
		TestEqual(TEXT("Bool cannot address the byte enum return"), SlotWidth(ByteOffset, EOwnedSlotKind::Bool), FrameFailure::ScalarKind);
		TestEqual(TEXT("A native bool has a one-byte codec"), SlotWidth(BoolOffset, EOwnedSlotKind::Bool), 1);
		TestEqual(TEXT("An unsigned byte cannot address the native bool"), SlotWidth(BoolOffset, EOwnedSlotKind::U8), FrameFailure::ScalarKind);
		TestEqual(TEXT("A scalar codec cannot start inside a slot"), SlotWidth(WideOffset + 1, EOwnedSlotKind::U8), FrameFailure::NoSlot);
		TestEqual(TEXT("Out-of-frame offset is rejected"), SlotWidth(Layout[0], EOwnedSlotKind::U8), FrameFailure::NoSlot);
		TestEqual(TEXT("Unknown kind is rejected"), OwnedCallFrameSlotWidthV1(Id, Params, WideOffset, -1), FrameFailure::ScalarKind);
		TestEqual(TEXT("A correct ID with the wrong address is rejected"),
			OwnedCallFrameSlotWidthV1(Id, Params + WideOffset, WideOffset, static_cast<int32>(EOwnedSlotKind::I32)), FrameFailure::AddressMismatch);

		int32 WideValue = 1;
		uint8 ByteValue = 1;
		FMemory::Memcpy(&WideValue, Params + WideOffset, sizeof(WideValue));
		FMemory::Memcpy(&ByteValue, Params + ByteOffset, sizeof(ByteValue));
		TestEqual(TEXT("Wide enum slot starts at zero"), WideValue, int32(0));
		TestEqual(TEXT("Byte enum slot starts at zero"), ByteValue, uint8(0));

		const int64 GuardValue = 0x102030405060708LL;
		const int32 WidePayload = -0x1234567;
		const uint8 BytePayload = 37;
		FMemory::Memcpy(Params + GuardOffset, &GuardValue, sizeof(GuardValue));
		FMemory::Memcpy(Params + WideOffset, &WidePayload, sizeof(WidePayload));
		FMemory::Memcpy(Params + ByteOffset, &BytePayload, sizeof(BytePayload));
		{
			FOwnedCallInvocation Active;
			if (!TestTrue(TEXT("Pin enum frame for invocation"), Active.Begin(Function.Get(), Params)))
			{
				ReleaseOwnedCallFrameV1(Id);
				return false;
			}
			TestEqual(TEXT("A frame in active use does not expose a codec slot"), SlotWidth(WideOffset, EOwnedSlotKind::I32), FrameFailure::Invoking);
			Rureal::Script::ResetScriptPropertyCache();
			TestFalse(TEXT("Invalidation retires the pinned frame"), Active.IsCurrent());
			if (!TestTrue(TEXT("Retired frame remains allocated while pinned"), OwnedCallFrames.Contains(Id)))
			{
				return false;
			}
			int64 GuardResult = 0;
			FMemory::Memcpy(&GuardResult, Params + GuardOffset, sizeof(GuardResult));
			FMemory::Memcpy(&WideValue, Params + WideOffset, sizeof(WideValue));
			FMemory::Memcpy(&ByteValue, Params + ByteOffset, sizeof(ByteValue));
			TestEqual(TEXT("Adjacent slot remains intact"), GuardResult, GuardValue);
			TestEqual(TEXT("Wide enum payload survives until unwind"), WideValue, WidePayload);
			TestEqual(TEXT("Byte enum payload survives until unwind"), ByteValue, BytePayload);
		}
		TestFalse(TEXT("Unwinding releases the retired enum frame"), OwnedCallFrames.Contains(Id));
		ReleaseOwnedCallFrameV1(Id);
		return true;
	}

	IMPLEMENT_SIMPLE_AUTOMATION_TEST(FRsOwnedStringCallFrameTest, "Rureal.Interop.OwnedStringCallFrame",
		EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

	bool FRsOwnedStringCallFrameTest::RunTest(const FString& Parameters)
	{
		UFunction* Function = UKismetStringLibrary::StaticClass()->FindFunctionByName(
			GET_FUNCTION_NAME_CHECKED(UKismetStringLibrary, Concat_StrStr));
		UFunction* ZeroParamFunction = AActor::StaticClass()->FindFunctionByName(TEXT("K2_DestroyActor"));
		FCallFramePlan Plan;
		FCallFramePlan ZeroParamPlan;
		if (!TestTrue(TEXT("Zero-parameter fixture has no frame slots"), BuildCallFramePlan(ZeroParamFunction, ZeroParamPlan)
			&& ZeroParamPlan.Size == 0 && ZeroParamPlan.Parameters.IsEmpty()))
		{
			return false;
		}
		if (!TestTrue(TEXT("String function has a valid frame plan"), BuildCallFramePlan(Function, Plan))
			|| !TestEqual(TEXT("Two input strings and one return string"), Plan.Parameters.Num(), 3))
		{
			return false;
		}
		for (const FProperty* Property : Plan.Parameters)
		{
			if (!TestTrue(TEXT("Slot is an FString with a destructor"), Property->GetClass() == FStrProperty::StaticClass()
				&& !Property->HasAnyPropertyFlags(CPF_NoDestructor)))
			{
				return false;
			}
		}

		uint64 RejectedId = 1;
		TestTrue(TEXT("Mismatched shape is rejected"),
			CreateOwnedCallFrameV1(Function, Plan.Size + 1, Plan.Alignment, &RejectedId) == nullptr);
		TestEqual(TEXT("Failure clears the ID"), RejectedId, uint64(0));

		uint64 OldId = 0;
		uint8* OldParams = static_cast<uint8*>(CreateOwnedCallFrameV1(Function, Plan.Size, Plan.Alignment, &OldId));
		if (!TestNotNull(TEXT("Create the first frame"), OldParams))
		{
			return false;
		}
		TestTrue(TEXT("The first frame has a nonzero ID"), OldId != 0);
		TestEqual(TEXT("The live query accepts the exact idle frame identity"),
			OwnedCallFrameLiveV1(OldId, OldParams, Function), 1);
		TestEqual(TEXT("The live query rejects a different address"),
			OwnedCallFrameLiveV1(OldId, &OldId, Function), FrameFailure::AddressMismatch);
		TestEqual(TEXT("The live query rejects a different function"),
			OwnedCallFrameLiveV1(OldId, OldParams, ZeroParamFunction), FrameFailure::FunctionStale);
		const int32 StringOffset = Plan.Parameters[0]->GetOffset_ForInternal();
		TestEqual(TEXT("String codec uses the native width"),
			OwnedCallFrameSlotWidthV1(OldId, OldParams, StringOffset, static_cast<int32>(EOwnedSlotKind::String)),
			int32(sizeof(FString)));
		TestEqual(TEXT("An integer cannot overwrite an FString slot"),
			OwnedCallFrameSlotWidthV1(OldId, OldParams, StringOffset, static_cast<int32>(EOwnedSlotKind::U64)), FrameFailure::ScalarKind);
		TestEqual(TEXT("An FString is not an FUtf8String"),
			OwnedCallFrameSlotWidthV1(OldId, OldParams, StringOffset, static_cast<int32>(EOwnedSlotKind::Utf8String)), FrameFailure::ScalarKind);
		for (FProperty* Property : Plan.Parameters)
		{
			*Property->ContainerPtrToValuePtr<FString>(OldParams) = FString::ChrN(128, TEXT('x'));
		}

		const uint64 Before = DestroyedOwnedStringSlots;
		const uint64 Generation = Rureal::Script::GetReflectionGeneration();
		{
			FOwnedCallInvocation Active;
			if (!TestTrue(TEXT("Pin the frame for invocation"), Active.Begin(Function, OldParams)))
			{
				ReleaseOwnedCallFrameV1(OldId);
				return false;
			}
			TestEqual(TEXT("The live query rejects an invoking frame"),
				OwnedCallFrameLiveV1(OldId, OldParams, Function), FrameFailure::Invoking);
			FOwnedCallInvocation Reentrant;
			TestFalse(TEXT("Cannot recursively invoke using the same frame"), Reentrant.Begin(Function, OldParams));
			Rureal::Script::ResetScriptPropertyCache();
			TestTrue(TEXT("Invalidation advanced the generation"), Generation != Rureal::Script::GetReflectionGeneration());
			TestFalse(TEXT("The active frame was invalidated"), Active.IsCurrent());
			TestEqual(TEXT("The live query rejects a retired frame even while pinned"),
				OwnedCallFrameLiveV1(OldId, OldParams, Function), FrameFailure::Retired);
			ReleaseOwnedCallFrameV1(OldId);
			TestEqual(TEXT("Destruction waits until invocation unwinds"), DestroyedOwnedStringSlots, Before);
			TestEqual(TEXT("The active native stack still has its string"),
				Plan.Parameters[0]->ContainerPtrToValuePtr<FString>(OldParams)->Len(), 128);
		}
		TestEqual(TEXT("Each populated slot was destroyed once"), DestroyedOwnedStringSlots, Before + 3);

		uint64 NewId = 0;
		void* NewParams = CreateOwnedCallFrameV1(Function, Plan.Size, Plan.Alignment, &NewId);
		if (!TestNotNull(TEXT("Create a frame in the new generation"), NewParams))
		{
			return false;
		}
		TestTrue(TEXT("IDs are never reused"), NewId > OldId);
		TestEqual(TEXT("An old ID cannot authorize a slot, even with the new frame address"),
			OwnedCallFrameSlotWidthV1(OldId, NewParams, StringOffset, static_cast<int32>(EOwnedSlotKind::String)), FrameFailure::UnknownId);
		ReleaseOwnedCallFrameV1(OldId);
		TestEqual(TEXT("A stale release destroys nothing"), DestroyedOwnedStringSlots, Before + 3);
		TestTrue(TEXT("The new frame remains registered"), OwnedCallFrames.Contains(NewId));
		const uint64 NewGeneration = Rureal::Script::GetReflectionGeneration();
		ReleaseOwnedCallFrameV1(NewId);
		TestEqual(TEXT("Normal release does not change the reflection generation"),
			Rureal::Script::GetReflectionGeneration(), NewGeneration);
		TestEqual(TEXT("The live query rejects a frame released in this generation"),
			OwnedCallFrameLiveV1(NewId, NewParams, Function), FrameFailure::UnknownId);
		ReleaseOwnedCallFrameV1(NewId);
		TestEqual(TEXT("Normal release also destroys each slot only once"), DestroyedOwnedStringSlots, Before + 6);

		uint64 ZeroParamId = 0;
		void* ZeroParams = CreateOwnedCallFrameV1(ZeroParamFunction, ZeroParamPlan.Size, ZeroParamPlan.Alignment, &ZeroParamId);
		if (!TestNotNull(TEXT("A zero-parameter frame still has an address"), ZeroParams))
		{
			return false;
		}
		TestEqual(TEXT("The live query does not require a frame slot"),
			OwnedCallFrameLiveV1(ZeroParamId, ZeroParams, ZeroParamFunction), 1);
		ReleaseOwnedCallFrameV1(ZeroParamId);
		return true;
	}
#endif

	int32 GetPropertyOffset(UFunction* Function, const ANSICHAR* PropertyName)
	{
		if (Function == nullptr || PropertyName == nullptr)
		{
			return -1;
		}

		FProperty* Property = FindFProperty<FProperty>(Function, FName(UTF8_TO_TCHAR(PropertyName)));
		return Property != nullptr ? Property->GetOffset_ForInternal() : -1;
	}

	static bool ResolveLegacyFrame(UFunction* Function, uint8* Params, FCallFramePlan& Plan)
	{
		// Do not tie the legacy caller's initialization/destruction pair to a
		// cache entry or an owned-frame generation. Its own lifetime rules apply.
		return IsInGameThread() && IsValid(Function) && !OwnedCallFrameIds.Contains(Params)
			&& (!ReuseStats.bEnabled || !IsParkedAddress(Params))
			&& ParseCallFramePlan(Function, Plan) && IsCallFrameAddressValid(Plan, Params);
	}

	void InitializeParams(UFunction* Function, uint8* Params)
	{
		FCallFramePlan Plan;
		if (!ResolveLegacyFrame(Function, Params, Plan))
		{
			return;
		}

		for (FProperty* Property : Plan.Parameters)
		{
			Property->InitializeValue_InContainer(Params);
		}
	}

	void DestroyParams(UFunction* Function, uint8* Params)
	{
		FCallFramePlan Plan;
		if (!ResolveLegacyFrame(Function, Params, Plan))
		{
			return;
		}

		for (int32 Index = Plan.Parameters.Num(); Index > 0; --Index)
		{
			Plan.Parameters[Index - 1]->DestroyValue_InContainer(Params);
		}
	}

	static bool InvokeFunctionImpl(UObject* Context, UFunction* Function, uint8* Params, uint8* ReturnAddress,
		const FOwnedCallInvocation& Invocation)
	{
		FCallFramePlan Plan;
		if (!BuildCallFramePlan(Function, Plan) || !Invocation.Matches(Plan)
			|| !IsCallFrameAddressValid(Plan, Params) || !IsValid(Context))
		{
			return false;
		}

		UClass* const OwnerClass = Function->GetOuterUClass();
		if (OwnerClass == nullptr)
		{
			return false;
		}
		if (OwnerClass->IsChildOf(UInterface::StaticClass()))
		{
			if (!OwnerClass->HasAllClassFlags(CLASS_Interface | CLASS_Native)
				|| Function->HasAnyFunctionFlags(FUNC_Static) || Function->GetNativeFunc() == nullptr)
			{
				return false;
			}

			// Validate the exact receiver Invoke will resolve. A native interface lookup
			// skips K2 implementations, but a zero offset still returns the UObject itself.
			const void* const InterfaceAddress = Context->GetInterfaceAddress(OwnerClass);
			if (InterfaceAddress == nullptr || InterfaceAddress == Context)
			{
				return false;
			}
			// Keep Context as the UObject; UFunction::Invoke applies the adjustment.
		}
		else if (!Context->IsA(OwnerClass))
		{
			return false;
		}

		if (ReturnAddress != (Plan.Return != nullptr ? Plan.Return->ContainerPtrToValuePtr<uint8>(Params) : nullptr))
		{
			return false;
		}

		// This bridge invokes an ordinary native entry directly. Event dispatch and
		// RPC callspace require a different entry and must not silently become local calls.
		if (!Function->HasAnyFunctionFlags(FUNC_Native)
			|| Function->HasAnyFunctionFlags(FUNC_Net | FUNC_BlueprintEvent | FUNC_Event | FUNC_Delegate | FUNC_MulticastDelegate))
		{
			UE_LOG(LogRureal, Warning, TEXT("Rureal forward call rejected unsupported dispatch for '%s'."), *Function->GetPathName());
			return false;
		}

		TStrongObjectPtr<UObject> ContextPin(Invocation.IsOwned() ? Context : nullptr);
		TStrongObjectPtr<UFunction> FunctionPin(Invocation.IsOwned() ? Function : nullptr);
		FFrame NewStack(Context, Function, Params, nullptr, Function->ChildProperties);
		// 原生跳板按属性链读取参数；若保留函数脚本指针，`StepCompiledIn` 会误走字节码分支。
		NewStack.Code = nullptr;
		FOutParmRec** LastOut = &NewStack.OutParms;
		TArray<FOutParmRec, TInlineAllocator<8>> OutParms;
		// All linked records must have stable addresses, even beyond the inline capacity.
		OutParms.Reserve(Plan.Serial != 0 ? Plan.OutCount : Plan.Parameters.Num());

		for (FProperty* Property : Plan.Parameters)
		{
			if (!Property->HasAllPropertyFlags(CPF_OutParm))
			{
				continue;
			}

			// A stale count must never reallocate an already linked out-parameter chain.
			if (Plan.Serial != 0 && OutParms.Num() >= Plan.OutCount)
			{
				return false;
			}
			FOutParmRec* Out = &OutParms.AddDefaulted_GetRef();
			Out->PropAddr = Property->ContainerPtrToValuePtr<uint8>(Params);
			Out->Property = Property;
			*LastOut = Out;
			LastOut = &Out->NextOutParm;
		}

		*LastOut = nullptr;
		if (Plan.Serial != 0 && (OutParms.Num() != Plan.OutCount || !Invocation.IsCurrent()))
		{
			return false;
		}
		Function->Invoke(Context, NewStack, ReturnAddress);
		return Invocation.IsCurrent();
	}

	bool InvokeFunction(UObject* Context, UFunction* Function, uint8* Params, uint8* ReturnAddress)
	{
		FOwnedCallInvocation Invocation;
		return Invocation.Begin(Function, Params) && InvokeFunctionImpl(Context, Function, Params, ReturnAddress, Invocation);
	}

	bool InvokeEvent(UObject* Context, UFunction* Function, uint8* Params, uint8* ReturnAddress)
	{
		FOwnedCallInvocation Invocation;
		FCallFramePlan Plan;
		if (!Invocation.Begin(Function, Params) || !BuildCallFramePlan(Function, Plan)
			|| !Invocation.Matches(Plan) || !IsCallFrameAddressValid(Plan, Params)
			|| !IsValid(Context) || !Context->IsA(Function->GetOuterUClass()))
		{
			return false;
		}
		// 事件没有原生入口；只接受 Blueprint/原生事件且不允许网络 RPC。
		if (Plan.Return != nullptr
			|| !Function->HasAnyFunctionFlags(FUNC_Event | FUNC_BlueprintEvent)
			|| Function->HasAnyFunctionFlags(FUNC_Net | FUNC_NetServer | FUNC_NetClient | FUNC_NetMulticast | FUNC_Delegate | FUNC_MulticastDelegate))
		{
			UE_LOG(LogRureal, Warning, TEXT("Rureal event call rejected unsupported dispatch for '%s'."), *Function->GetPathName());
			return false;
		}
		if (ReturnAddress != (Plan.Return != nullptr ? Plan.Return->ContainerPtrToValuePtr<uint8>(Params) : nullptr))
		{
			return false;
		}

		TStrongObjectPtr<UObject> ContextPin(Invocation.IsOwned() ? Context : nullptr);
		TStrongObjectPtr<UFunction> FunctionPin(Invocation.IsOwned() ? Function : nullptr);
		Context->ProcessEvent(Function, Params);
		return Invocation.IsCurrent();
	}

	bool InvokeRpc(UObject* Context, UFunction* Function, uint8* Params, uint8* ReturnAddress)
	{
		FOwnedCallInvocation Invocation;
		FCallFramePlan Plan;
		if (!Invocation.Begin(Function, Params) || !BuildCallFramePlan(Function, Plan)
			|| !Invocation.Matches(Plan) || !IsCallFrameAddressValid(Plan, Params)
			|| !IsValid(Context) || !Context->IsA(Function->GetOuterUClass()))
		{
			return false;
		}
		// 与生成器 rpc_entry 一致：普通 RPC 必须有唯一目标，不能把服务请求或响应当作普通发送。
		const EFunctionFlags Target = Function->FunctionFlags & (FUNC_NetServer | FUNC_NetClient | FUNC_NetMulticast);
		// 不能只看 FUNC_HasOutParms：动态签名可能漏标，非 const 的 ReferenceParm 本身也表示 InOut。
		const bool bHasOutput = Plan.Parameters.ContainsByPredicate([](const FProperty* Param)
		{
			return Param->HasAnyPropertyFlags(CPF_OutParm | CPF_ReturnParm)
				|| (Param->HasAnyPropertyFlags(CPF_ReferenceParm) && !Param->HasAnyPropertyFlags(CPF_ConstParm));
		});
		// WithValidation sets FUNC_NetValidate on the sender; only a separately reflected
		// `_Validate` callback is not a callable RPC entry.
		const bool bValidateCallback = Function->HasAnyFunctionFlags(FUNC_NetValidate)
			&& Function->GetName().EndsWith(TEXT("_Validate"), ESearchCase::IgnoreCase);
		if (Plan.Return != nullptr || ReturnAddress != nullptr || bHasOutput
			|| !Function->HasAllFunctionFlags(FUNC_Net | FUNC_Native)
			|| (Target != FUNC_NetServer && Target != FUNC_NetClient && Target != FUNC_NetMulticast)
			|| bValidateCallback
			|| Function->HasAnyFunctionFlags(FUNC_Static | FUNC_Delegate | FUNC_MulticastDelegate
				| FUNC_NetRequest | FUNC_NetResponse | FUNC_HasOutParms))
		{
			UE_LOG(LogRureal, Warning, TEXT("Rureal RPC call rejected unsupported dispatch for '%s'."), *Function->GetPathName());
			return false;
		}

		// The virtual callspace lookup can reenter the host and invalidate reflection.
		TStrongObjectPtr<UObject> ContextPin(Invocation.IsOwned() ? Context : nullptr);
		TStrongObjectPtr<UFunction> FunctionPin(Invocation.IsOwned() ? Function : nullptr);
		const int32 Callspace = Context->GetFunctionCallspace(Function, nullptr);
		if (!Invocation.IsCurrent())
		{
			return false;
		}

		// ProcessEvent 对原生网络函数同时处理 Remote 发送与 Local 执行；
		// 完全被吸收的调用必须报告失败，而不是伪装成本地成功。
		if ((Callspace & (FunctionCallspace::Local | FunctionCallspace::Remote)) == 0)
		{
			UE_LOG(LogRureal, Verbose, TEXT("Rureal RPC call absorbed for '%s'."), *Function->GetPathName());
			return false;
		}

		bool bInvoked = true;
		if ((Callspace & FunctionCallspace::Local) == 0)
		{
			// 仅远端：直接使用 CallRemoteFunction 的返回值判断 NetDriver 是否接管。
			FFrame Stack(Context, Function, Params, nullptr, Function->ChildProperties);
			Stack.Code = nullptr;
			bInvoked = Context->CallRemoteFunction(Function, Params, nullptr, &Stack);
		}
		else
		{
			// 本地或本地+远端：ProcessEvent 会按 callspace 发送并/或执行。
			Context->ProcessEvent(Function, Params);
		}
		return bInvoked && Invocation.IsCurrent();
	}

	uint32 GetParamFlags(UFunction* Function, const ANSICHAR* ParamName)
	{
		if (!IsInGameThread() || !IsValid(Function) || ParamName == nullptr)
		{
			return 0;
		}

		FProperty* Property = FindFProperty<FProperty>(Function, FName(UTF8_TO_TCHAR(ParamName)));
		if (Property == nullptr)
		{
			return 0;
		}

		uint32 Flags = 16u; // found marker
		if (Property->HasAnyPropertyFlags(CPF_OutParm)) { Flags |= 1u; }
		if (Property->HasAnyPropertyFlags(CPF_ReferenceParm)) { Flags |= 2u; }
		if (Property->HasAnyPropertyFlags(CPF_ConstParm)) { Flags |= 4u; }
		if (Property->HasAnyPropertyFlags(CPF_ReturnParm)) { Flags |= 8u; }
		return Flags;
	}

	int32 GetReturnOffset(UFunction* Function)
	{
		if (!IsInGameThread() || !IsValid(Function))
		{
			return -1;
		}
		FProperty* Return = Function->GetReturnProperty();
		return Return != nullptr ? Return->GetOffset_ForInternal() : -1;
	}

	bool InvokeDelegateWithFrame(UObject* Owner, UFunction* SignatureFunction, uint8* Params,
		TFunctionRef<void(bool bOwned)> Dispatch)
	{
		FOwnedCallInvocation Invocation;
		if (!Invocation.Begin(SignatureFunction, Params))
		{
			return false;
		}
		const bool bOwned = Invocation.IsOwned();
		if (bOwned && (!IsValid(Owner) || !IsValid(SignatureFunction)))
		{
			return false;
		}
		if (bOwned && ReuseStats.bEnabled)
		{
			FCallFramePlan Plan;
			if (!BuildCallFramePlan(SignatureFunction, Plan) || !Invocation.Matches(Plan)
				|| !IsCallFrameAddressValid(Plan, Params))
			{
				return false;
			}
		}
		TStrongObjectPtr<UObject> OwnerPin(bOwned ? Owner : nullptr);
		TStrongObjectPtr<UFunction> SignaturePin(bOwned ? SignatureFunction : nullptr);
		Dispatch(bOwned);
		return Invocation.IsCurrent();
	}

#if WITH_DEV_AUTOMATION_TESTS
	IMPLEMENT_SIMPLE_AUTOMATION_TEST(FRsOwnedRpcCallFrameTest, "Rureal.Interop.OwnedRpcCallFrame",
		EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

	bool FRsOwnedRpcCallFrameTest::RunTest(const FString& Parameters)
	{
		TStrongObjectPtr<URsDelegateTestListener> Context(NewObject<URsDelegateTestListener>());
		TStrongObjectPtr<UFunction> Function(NewObject<UFunction>(Context->GetClass()));
		Function->FunctionFlags = FUNC_Native | FUNC_Net | FUNC_NetServer;
		auto* String = new FStrProperty(Function.Get(), TEXT("Input"));
		String->SetPropertyFlags(CPF_Parm);
		Function->AddCppProperty(String);
		Function->StaticLink(true);
		Context->RpcProbeFunction = Function.Get();

		FCallFramePlan Plan;
		if (!TestTrue(TEXT("Build a one-string RPC frame without a return slot"), BuildCallFramePlan(Function.Get(), Plan)
			&& Plan.Parameters.Num() == 1 && Plan.Return == nullptr))
		{
			return false;
		}

		uint64 ControlId = 0;
		uint8* ControlParams = static_cast<uint8*>(CreateOwnedCallFrameV1(Function.Get(), Plan.Size, Plan.Alignment, &ControlId));
		if (!TestNotNull(TEXT("Allocate the control frame"), ControlParams))
		{
			return false;
		}
		TestTrue(TEXT("A live frame dispatches locally"), InvokeRpc(Context.Get(), Function.Get(), ControlParams, nullptr));
		TestEqual(TEXT("One local dispatch"), Context->RpcProbeLocalDispatches, 1);
		ReleaseOwnedCallFrameV1(ControlId);

		uint64 Id = 0;
		uint8* Params = static_cast<uint8*>(CreateOwnedCallFrameV1(Function.Get(), Plan.Size, Plan.Alignment, &Id));
		if (!TestNotNull(TEXT("Allocate the frame to retire"), Params))
		{
			return false;
		}
		*String->ContainerPtrToValuePtr<FString>(Params) = FString::ChrN(128, TEXT('x'));
		const uint64 Before = DestroyedOwnedStringSlots;
		bool bQueriedCallspace = false;
		Context->OnRpcProbeCallspace.BindLambda([&]
		{
			bQueriedCallspace = true;
			Rureal::Script::BumpReflectionGeneration();
			TestTrue(TEXT("Retirement keeps the frame registered during callspace lookup"), OwnedCallFrames.Contains(Id));
			TestEqual(TEXT("Destruction waits until InvokeRpc unwinds"), DestroyedOwnedStringSlots, Before);
		});
		TestFalse(TEXT("Retiring the frame during callspace lookup rejects the RPC"),
			InvokeRpc(Context.Get(), Function.Get(), Params, nullptr));
		Context->OnRpcProbeCallspace.Unbind();
		TestTrue(TEXT("Callspace was queried"), bQueriedCallspace);
		TestEqual(TEXT("Retired frame did not dispatch locally"), Context->RpcProbeLocalDispatches, 1);
		TestEqual(TEXT("No remote dispatch"), Context->RpcProbeRemoteDispatches, 0);
		TestFalse(TEXT("The retired frame is removed on return"), OwnedCallFrames.Contains(Id));
		TestEqual(TEXT("The retired string slot is destroyed once"), DestroyedOwnedStringSlots, Before + 1);
		ReleaseOwnedCallFrameV1(Id);
		TestEqual(TEXT("Releasing the retired ID does not destroy again"), DestroyedOwnedStringSlots, Before + 1);
		return true;
	}

	IMPLEMENT_SIMPLE_AUTOMATION_TEST(FRsOwnedDelegateCallFrameTest, "Rureal.Interop.OwnedDelegateCallFrame",
		EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

	bool FRsOwnedDelegateCallFrameTest::RunTest(const FString& Parameters)
	{
		UClass* Class = UKismetStringLibrary::StaticClass();
		UObject* Owner = Class->GetDefaultObject();
		UFunction* Function = Class->FindFunctionByName(GET_FUNCTION_NAME_CHECKED(UKismetStringLibrary, Concat_StrStr));
		UFunction* OtherFunction = Class->FindFunctionByName(GET_FUNCTION_NAME_CHECKED(UKismetStringLibrary, EqualEqual_StrStr));
		FCallFramePlan Plan;
		if (!TestTrue(TEXT("Resolve two distinct functions and the frame plan"), IsValid(OtherFunction)
			&& OtherFunction != Function && BuildCallFramePlan(Function, Plan)))
		{
			return false;
		}

		uint64 Id = 0;
		uint8* Params = static_cast<uint8*>(CreateOwnedCallFrameV1(Function, Plan.Size, Plan.Alignment, &Id));
		if (!TestNotNull(TEXT("Allocate an owned frame"), Params))
		{
			return false;
		}
		bool bDispatched = false;
		TestFalse(TEXT("A different signature cannot use the frame"),
			InvokeDelegateWithFrame(Owner, OtherFunction, Params, [&](bool) { bDispatched = true; }));
		TestFalse(TEXT("Signature mismatch did not run dispatch"), bDispatched);

		const uint64 Before = DestroyedOwnedStringSlots;
		TestFalse(TEXT("Reentrant invalidation discards the dispatch result"),
			InvokeDelegateWithFrame(Owner, Function, Params, [&](bool bOwned)
			{
				TestTrue(TEXT("Dispatch recognized the owned frame"), bOwned);
				Rureal::Script::BumpReflectionGeneration();
				TestEqual(TEXT("Invalidation kept the dispatch frame alive"), DestroyedOwnedStringSlots, Before);
			}));
		TestFalse(TEXT("The invalidated frame is gone after dispatch"), OwnedCallFrames.Contains(Id));
		ReleaseOwnedCallFrameV1(Id);
		return true;
	}
#endif

#if WITH_DEV_AUTOMATION_TESTS
	IMPLEMENT_SIMPLE_AUTOMATION_TEST(FRsOwnedReferenceSlotTest, "Rureal.Interop.OwnedReferenceSlot",
		EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

	bool FRsOwnedReferenceSlotTest::RunTest(const FString& Parameters)
	{
		using Rureal::Interop::EScriptTypeKind;
		constexpr uint32 ObjectKind = static_cast<uint32>(EScriptTypeKind::Object);
		constexpr uint32 ClassKind = static_cast<uint32>(EScriptTypeKind::Class);
		constexpr uint32 InterfaceKind = static_cast<uint32>(EScriptTypeKind::Interface);
		constexpr const ANSICHAR* ActorPath = "/Script/Engine.Actor";
		constexpr const ANSICHAR* PawnPath = "/Script/Engine.Pawn";
		constexpr const ANSICHAR* InterfacePath = "/Script/CoreUObject.Interface";

		TStrongObjectPtr<UFunction> Function(NewObject<UFunction>(GetTransientPackage()));
		auto* Object = new FObjectProperty(Function.Get(), TEXT("ObjectResult"));
		Object->PropertyClass = AActor::StaticClass();
		Object->SetPropertyFlags(CPF_Parm | CPF_OutParm | CPF_NonNullable);
		auto* Class = new FClassProperty(Function.Get(), TEXT("ClassResult"));
		Class->PropertyClass = UClass::StaticClass();
		Class->SetMetaClass(AActor::StaticClass());
		Class->SetPropertyFlags(CPF_Parm | CPF_OutParm);
		auto* Interface = new FInterfaceProperty(Function.Get(), TEXT("InterfaceResult"));
		Interface->SetInterfaceClass(UInterface::StaticClass());
		Interface->SetPropertyFlags(CPF_Parm | CPF_OutParm);
		Function->AddCppProperty(Interface);
		Function->AddCppProperty(Class);
		Function->AddCppProperty(Object);
		Function->StaticLink(true);

		const ANSICHAR* Names[] = {"ObjectResult", "ClassResult", "InterfaceResult"};
		int32 Layout[6] = {};
		if (!TestEqual(TEXT("Describe pure output slots"),
			DescribeCallFrameV1(Function.Get(), Names, UE_ARRAY_COUNT(Names), Layout), 0))
		{
			return false;
		}
		const int32 ObjectOffset = Layout[3];
		const int32 ClassOffset = Layout[4];
		const int32 InterfaceOffset = Layout[5];
		uint64 Id = 0;
		uint8* Params = static_cast<uint8*>(CreateOwnedCallFrameV1(Function.Get(), Layout[0], Layout[1], &Id));
		if (!TestNotNull(TEXT("Allocate the output frame"), Params))
		{
			return false;
		}

		TestTrue(TEXT("Unwritten object output matches its declared class"),
			MatchFrameReference(Id, Params, ObjectOffset, ObjectKind, ActorPath));
		TestTrue(TEXT("Unwritten class output matches its declared metaclass"),
			MatchFrameReference(Id, Params, ClassOffset, ClassKind, ActorPath));
		TestTrue(TEXT("Unwritten interface output matches its declared interface"),
			MatchFrameReference(Id, Params, InterfaceOffset, InterfaceKind, InterfacePath));
		TestFalse(TEXT("An object slot rejects a different declared class"),
			MatchFrameReference(Id, Params, ObjectOffset, ObjectKind, PawnPath));
		TestFalse(TEXT("A class slot rejects a different declared metaclass"),
			MatchFrameReference(Id, Params, ClassOffset, ClassKind, PawnPath));
		TestFalse(TEXT("A class property cannot be treated as a plain UClass object property"),
			MatchFrameReference(Id, Params, ClassOffset, ObjectKind, "/Script/CoreUObject.Class"));
		TestFalse(TEXT("An interface slot rejects a different declared path"),
			MatchFrameReference(Id, Params, InterfaceOffset, InterfaceKind, ActorPath));
		TestFalse(TEXT("A null interface input still requires the correct declared path"),
			WriteFrameInterface(Id, Params, InterfaceOffset, 0, ActorPath));
		TestTrue(TEXT("A nullable interface slot accepts null for the declared path"),
			WriteFrameInterface(Id, Params, InterfaceOffset, 0, InterfacePath));
		uint64 Result = 17;
		TestFalse(TEXT("Callback left non-nullable object unset"),
			ReadFrameReference(Id, Params, ObjectOffset, ObjectKind, ActorPath, &Result));
		TestEqual(TEXT("Rejected null preserves destination"), Result, uint64(17));
		TestTrue(TEXT("Nullable interface produces a null identity"),
			ReadFrameReference(Id, Params, InterfaceOffset, InterfaceKind, InterfacePath, &Result));
		TestEqual(TEXT("Nullable null is distinct from failure"), Result, uint64(0));

		UObject* Pawn = APawn::StaticClass()->GetDefaultObject();
		Object->SetObjectPropertyValue(Params + ObjectOffset, Pawn);
		TestTrue(TEXT("Object output accepts a derived instance"),
			ReadFrameReference(Id, Params, ObjectOffset, ObjectKind, ActorPath, &Result));
		TestEqual(TEXT("Identity of the produced instance"), Result, Rureal::Interop::MakeObjectId(Pawn));
		Class->SetObjectPropertyValue(Params + ClassOffset, APawn::StaticClass());
		TestTrue(TEXT("Class output accepts a subclass"),
			ReadFrameReference(Id, Params, ClassOffset, ClassKind, ActorPath, &Result));
		const uint64 PawnClassId = Rureal::Interop::MakeObjectId(APawn::StaticClass());
		TestEqual(TEXT("Identity of the produced class"), Result, PawnClassId);

		Object->SetObjectPropertyValue(Params + ObjectOffset, GetTransientPackage());
		Class->SetObjectPropertyValue(Params + ClassOffset, UObject::StaticClass());
		reinterpret_cast<FScriptInterface*>(Params + InterfaceOffset)->SetObject(GetTransientPackage());
		TestFalse(TEXT("Wrong object type"),
			ReadFrameReference(Id, Params, ObjectOffset, ObjectKind, ActorPath, &Result));
		TestFalse(TEXT("Wrong metaclass"),
			ReadFrameReference(Id, Params, ClassOffset, ClassKind, ActorPath, &Result));
		TestFalse(TEXT("Object does not implement interface"),
			ReadFrameReference(Id, Params, InterfaceOffset, InterfaceKind, InterfacePath, &Result));
		TestEqual(TEXT("Failed reads preserve prior identity"), Result, PawnClassId);
		ReleaseOwnedCallFrameV1(Id);
		TestFalse(TEXT("A released frame cannot match a reference slot"),
			MatchFrameReference(Id, Params, InterfaceOffset, InterfaceKind, InterfacePath));
		return true;
	}

	IMPLEMENT_SIMPLE_AUTOMATION_TEST(FRsOwnedSlotValidationTest, "Rureal.Interop.OwnedSlotValidation",
		EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

	bool FRsOwnedSlotValidationTest::RunTest(const FString& Parameters)
	{
		UClass* const MathClass = FindObject<UClass>(nullptr, TEXT("/Script/Engine.KismetMathLibrary"));
		UClass* const StaticsClass = FindObject<UClass>(nullptr, TEXT("/Script/Engine.GameplayStatics"));
		UFunction* const AddVector = MathClass != nullptr
			? MathClass->FindFunctionByName(TEXT("Add_VectorVector")) : nullptr;
		UFunction* const GetPlayerPawn = StaticsClass != nullptr
			? StaticsClass->FindFunctionByName(TEXT("GetPlayerPawn")) : nullptr;
		UScriptStruct* const Vector = FindObject<UScriptStruct>(nullptr, TEXT("/Script/CoreUObject.Vector"));
		if (!TestNotNull(TEXT("Vector-taking fixture resolves"), AddVector)
			|| !TestNotNull(TEXT("Object-taking fixture resolves"), GetPlayerPawn)
			|| !TestNotNull(TEXT("Vector struct resolves"), Vector))
		{
			return false;
		}
		const int32 VectorSize = Vector->GetStructureSize();
		constexpr int32 HeaderWords = 3;

		{
			const ANSICHAR* const Names[] = {"A", "B"};
			int32 Layout[HeaderWords + 2] = {};
			if (!TestEqual(TEXT("Describe the vector function"),
				DescribeCallFrameV1(AddVector, Names, UE_ARRAY_COUNT(Names), Layout), 0))
			{
				return false;
			}

			uint64 Id = 0;
			uint8* const Params = static_cast<uint8*>(
				CreateOwnedCallFrameV1(AddVector, Layout[0], Layout[1], &Id));
			if (!TestNotNull(TEXT("Allocate a vector frame"), Params))
			{
				return false;
			}
			const int32 VectorOffset = Layout[HeaderWords];
			const int32 ReturnOffset = Layout[2];

			TestEqual(TEXT("The vector slot reports its own path and size"),
				OwnedCallFrameStructWidthV1(Id, Params, VectorOffset, "/Script/CoreUObject.Vector", VectorSize),
				VectorSize);
			TestEqual(TEXT("A same-size other struct is rejected"),
				OwnedCallFrameStructWidthV1(Id, Params, VectorOffset, "/Script/CoreUObject.Rotator", VectorSize), FrameFailure::StructPath);
			TestEqual(TEXT("A mismatched mirror size is rejected"),
				OwnedCallFrameStructWidthV1(Id, Params, VectorOffset, "/Script/CoreUObject.Vector", VectorSize + 1), FrameFailure::StructSize);
			TestEqual(TEXT("A struct slot is not onto an object slot"),
				OwnedCallFrameObjectKindV1(Id, Params, VectorOffset, 0), FrameFailure::ObjectKind);
			TestEqual(TEXT("The return slot is the same struct"),
				OwnedCallFrameStructWidthV1(Id, Params, ReturnOffset, "/Script/CoreUObject.Vector", VectorSize),
				VectorSize);
			ReleaseOwnedCallFrameV1(Id);
		}

		{
			const ANSICHAR* const Names[] = {"WorldContextObject", "PlayerIndex"};
			int32 Layout[HeaderWords + 2] = {};
			if (!TestEqual(TEXT("Describe the object function"),
				DescribeCallFrameV1(GetPlayerPawn, Names, UE_ARRAY_COUNT(Names), Layout), 0))
			{
				return false;
			}

			uint64 Id = 0;
			uint8* const Params = static_cast<uint8*>(
				CreateOwnedCallFrameV1(GetPlayerPawn, Layout[0], Layout[1], &Id));
			if (!TestNotNull(TEXT("Allocate an object frame"), Params))
			{
				return false;
			}
			const int32 ObjectOffset = Layout[HeaderWords];

			TestEqual(TEXT("A plain object slot is classified as an object"),
				OwnedCallFrameObjectKindV1(Id, Params, ObjectOffset, 0),
				static_cast<int32>(EOwnedSlotKind::Object));
			TestEqual(TEXT("Requesting a class kind does not match an object slot"),
				OwnedCallFrameObjectKindV1(Id, Params, ObjectOffset, static_cast<int32>(EOwnedSlotKind::Class)), FrameFailure::ObjectKind);
			TestEqual(TEXT("An object slot is not a struct slot"),
				OwnedCallFrameStructWidthV1(Id, Params, ObjectOffset, "/Script/CoreUObject.Vector", VectorSize), FrameFailure::StructNotStruct);
			ReleaseOwnedCallFrameV1(Id);
		}

		return true;
	}
#endif

	bool InvokeStaticFunction(UClass* Class, UFunction* Function, uint8* Params, uint8* ReturnAddress)
	{
		FOwnedCallInvocation Invocation;
		if (!Invocation.Begin(Function, Params) || !IsValid(Class) || !IsValid(Function)
			|| !Function->HasAnyFunctionFlags(FUNC_Static)
			|| !Class->IsChildOf(Function->GetOuterUClass()))
		{
			return false;
		}

		// GetDefaultObject can run user code before we build the native stack.
		const uint64 Generation = Rureal::Script::GetReflectionGeneration();
		TStrongObjectPtr<UClass> ClassPin(Class);
		TStrongObjectPtr<UFunction> FunctionPin(Function);
		UObject* ClassDefaultObject = Class->GetDefaultObject();
		return Invocation.IsCurrent() && Generation == Rureal::Script::GetReflectionGeneration()
			&& InvokeFunctionImpl(ClassDefaultObject, Function, Params, ReturnAddress, Invocation);
	}

	UObject* GetClassDefaultObject(UClass* Class)
	{
		return Class != nullptr ? Class->GetDefaultObject() : nullptr;
	}

	int32 GetScriptStructSize(const ANSICHAR* StructPath)
	{
		if (StructPath == nullptr)
		{
			return -1;
		}

		const FString Path(UTF8_TO_TCHAR(StructPath));
		UScriptStruct* Struct = FindObject<UScriptStruct>(nullptr, *Path);
		if (Struct == nullptr)
		{
			Struct = FindFirstObject<UScriptStruct>(*Path, EFindFirstObjectOptions::NativeFirst);
		}

		return Struct != nullptr ? static_cast<int32>(Struct->GetStructureSize()) : -1;
	}

	int32 GetScriptStructFieldOffset(const ANSICHAR* StructPath, const ANSICHAR* FieldName)
	{
		if (StructPath == nullptr || FieldName == nullptr)
		{
			return -1;
		}

		const FString Path(UTF8_TO_TCHAR(StructPath));
		UScriptStruct* Struct = FindObject<UScriptStruct>(nullptr, *Path);
		if (Struct == nullptr)
		{
			Struct = FindFirstObject<UScriptStruct>(*Path, EFindFirstObjectOptions::NativeFirst);
		}
		if (Struct == nullptr)
		{
			return -1;
		}

		const FProperty* Property = Struct->FindPropertyByName(FName(UTF8_TO_TCHAR(FieldName)));
		return Property != nullptr ? Property->GetOffset_ForInternal() : -1;
	}

	int32 GetScriptStructAlignment(const ANSICHAR* StructPath)
	{
		if (StructPath == nullptr)
		{
			return -1;
		}

		const FString Path(UTF8_TO_TCHAR(StructPath));
		UScriptStruct* Struct = FindObject<UScriptStruct>(nullptr, *Path);
		if (Struct == nullptr)
		{
			Struct = FindFirstObject<UScriptStruct>(*Path, EFindFirstObjectOptions::NativeFirst);
		}

		return Struct != nullptr ? Struct->GetMinAlignment() : -1;
	}

	void SetStringParam(uint8* Slot, const ANSICHAR* Utf8)
	{
		if (Slot == nullptr || Utf8 == nullptr)
		{
			return;
		}

		*reinterpret_cast<FString*>(Slot) = FString(UTF8_TO_TCHAR(Utf8));
	}

	void SetUtf8StringParam(uint8* Slot, const ANSICHAR* Utf8)
	{
		if (Slot == nullptr || Utf8 == nullptr)
		{
			return;
		}

		*reinterpret_cast<FUtf8String*>(Slot) = FUtf8String(reinterpret_cast<const UTF8CHAR*>(Utf8));
	}

	int32 CopyUtf8StringParam(const uint8* Slot, ANSICHAR* Out, int32 Capacity)
	{
		if (Slot == nullptr)
		{
			return -1;
		}

		const FUtf8String& Value = *reinterpret_cast<const FUtf8String*>(Slot);
		const int32 Length = Value.Len();
		if (Out != nullptr && Capacity > Length)
		{
			if (Length > 0)
			{
				FMemory::Memcpy(Out, Value.GetCharArray().GetData(), Length);
			}
			Out[Length] = '\0';
		}

		return Length;
	}

	int32 CopyStringParam(const uint8* Slot, ANSICHAR* Out, int32 Capacity)
	{
		if (Slot == nullptr)
		{
			return -1;
		}

		const FString& Value = *reinterpret_cast<const FString*>(Slot);
		FTCHARToUTF8 Utf8(*Value);
		const int32 Length = Utf8.Length();

		if (Out != nullptr && Capacity > Length)
		{
			FMemory::Memcpy(Out, Utf8.Get(), Length);
			Out[Length] = '\0';
		}

		return Length;
	}

	void SetNameParam(uint8* Slot, const ANSICHAR* Utf8)
	{
		if (Slot == nullptr || Utf8 == nullptr)
		{
			return;
		}

		*reinterpret_cast<FName*>(Slot) = FName(UTF8_TO_TCHAR(Utf8));
	}

	int32 CopyNameParam(const uint8* Slot, ANSICHAR* Out, int32 Capacity)
	{
		if (Slot == nullptr)
		{
			return -1;
		}

		const FName Value = *reinterpret_cast<const FName*>(Slot);
		const FString Text = Value.ToString();
		return CopyStringParam(reinterpret_cast<const uint8*>(&Text), Out, Capacity);
	}

	void SetTextParam(uint8* Slot, const ANSICHAR* Utf8)
	{
		if (Slot == nullptr || Utf8 == nullptr)
		{
			return;
		}

		Rureal::Script::TryDecodeTextWire(Utf8, *reinterpret_cast<FText*>(Slot));
	}

	bool SetTextParamChecked(uint8* Slot, const ANSICHAR* Utf8)
	{
		if (Slot == nullptr || Utf8 == nullptr)
		{
			return false;
		}

		FText Decoded;
		if (!Rureal::Script::TryDecodeTextWire(Utf8, Decoded))
		{
			UE_LOG(LogRureal, Warning, TEXT("SetTextParamChecked: malformed RFT2 text wire rejected."));
			return false;
		}
		*reinterpret_cast<FText*>(Slot) = MoveTemp(Decoded);
		return true;
	}

	int32 CopyTextParam(const uint8* Slot, ANSICHAR* Out, int32 Capacity)
	{
		if (Slot == nullptr)
		{
			return -1;
		}

		return Rureal::Script::CopyTextWire(*reinterpret_cast<const FText*>(Slot), Out, Capacity);
	}

	void SetSoftPathParam(uint8* Slot, const ANSICHAR* Utf8)
	{
		if (Slot == nullptr || Utf8 == nullptr)
		{
			return;
		}

		*reinterpret_cast<FSoftObjectPtr*>(Slot) = FSoftObjectPtr(FSoftObjectPath(FString(UTF8_TO_TCHAR(Utf8))));
	}

	int32 CopySoftPathParam(const uint8* Slot, ANSICHAR* Out, int32 Capacity)
	{
		if (Slot == nullptr)
		{
			return -1;
		}

		const FString Path = reinterpret_cast<const FSoftObjectPtr*>(Slot)->ToString();
		return CopyStringParam(reinterpret_cast<const uint8*>(&Path), Out, Capacity);
	}

	bool IsValidObject(const UObject* Object)
	{
		return IsValid(Object);
	}

	UClass* GetObjectClass(const UObject* Object)
	{
		return IsValid(Object) ? Object->GetClass() : nullptr;
	}

	uint64 GetObjectId(const UObject* Object)
	{
		return IsValid(Object) ? Rureal::Interop::MakeObjectId(Object) : 0;
	}

	UObject* GetObjectOuter(const UObject* Object)
	{
		return IsValid(Object) ? Object->GetOuter() : nullptr;
	}

	UObject* GetObjectWorld(const UObject* Object)
	{
		return IsValid(Object) ? Object->GetWorld() : nullptr;
	}

	int32 CopyObjectName(const UObject* Object, ANSICHAR* Out, int32 Capacity)
	{
		if (!IsValid(Object))
		{
			return -1;
		}

		const FString Name = Object->GetName();
		return CopyStringParam(reinterpret_cast<const uint8*>(&Name), Out, Capacity);
	}

	int32 CopyObjectPathName(const UObject* Object, ANSICHAR* Out, int32 Capacity)
	{
		if (!IsValid(Object))
		{
			return -1;
		}

		const FString PathName = Object->GetPathName();
		return CopyStringParam(reinterpret_cast<const uint8*>(&PathName), Out, Capacity);
	}

	int32 CopyObjectDisplayName(const UObject* Object, ANSICHAR* Out, int32 Capacity)
	{
		if (!IsValid(Object))
		{
			return -1;
		}

		#if WITH_EDITORONLY_DATA
		const FString DisplayName = Object->GetClass()->GetDisplayNameText().ToString();
		#else
		const FString DisplayName = Object->GetClass()->GetName();
		#endif
		return CopyStringParam(reinterpret_cast<const uint8*>(&DisplayName), Out, Capacity);
	}

	bool IsClassChildOf(const UClass* Class, const ANSICHAR* ParentPath)
	{
		UClass* Parent = FindClass(ParentPath);
		return Class != nullptr && Parent != nullptr && Class->IsChildOf(Parent);
	}

	bool IsObjectA(const UObject* Object, const ANSICHAR* ClassPath)
	{
		return IsValid(Object) && IsClassChildOf(Object->GetClass(), ClassPath);
	}

	UObject* NewObjectFromPath(const ANSICHAR* ClassPath, UObject* Outer, const ANSICHAR* Name)
	{
		UClass* Class = FindClass(ClassPath);
		if (Class == nullptr)
		{
			return nullptr;
		}

		const FName ObjectName = Name != nullptr ? FName(UTF8_TO_TCHAR(Name)) : NAME_None;
		UObject* OuterObject = Outer != nullptr ? Outer : GetTransientPackage();
		return ::NewObject<UObject>(OuterObject, Class, ObjectName, RF_Transient | RF_Public);
	}

	UObject* DuplicateObject(const UObject* Source, UObject* Outer, const ANSICHAR* Name)
	{
		if (!IsValid(Source))
		{
			return nullptr;
		}

		const FName ObjectName = Name != nullptr ? FName(UTF8_TO_TCHAR(Name)) : NAME_None;
		return ::DuplicateObject(Source, Outer, ObjectName);
	}

	UObject* LoadObjectFromPath(const ANSICHAR* Path)
	{
		return ResolveObjectPath(Path);
	}

	UClass* LoadClassFromPath(const ANSICHAR* Path)
	{
		if (Path == nullptr)
		{
			return nullptr;
		}

		const FString ClassPath(UTF8_TO_TCHAR(Path));
		return LoadClass<UObject>(nullptr, *ClassPath);
	}

	UObject* ResolveSoftObject(const ANSICHAR* Path)
	{
		if (Path == nullptr)
		{
			return nullptr;
		}

		return FSoftObjectPath(FString(UTF8_TO_TCHAR(Path))).TryLoad();
	}

	UClass* ResolveSoftClass(const ANSICHAR* Path)
	{
		if (Path == nullptr)
		{
			return nullptr;
		}

		return Cast<UClass>(FSoftClassPath(FString(UTF8_TO_TCHAR(Path))).TryLoad());
	}

	UObject* SpawnActorFromClass(
		UClass* Class,
		UObject* WorldContext,
		double X,
		double Y,
		double Z,
		double Pitch,
		double Yaw,
		double Roll,
		UObject* Owner,
		UObject* Instigator)
	{
		if (Class == nullptr || !Class->IsChildOf(AActor::StaticClass()))
		{
			return nullptr;
		}

		UWorld* World = IsValid(WorldContext) ? WorldContext->GetWorld() : nullptr;
		if (World == nullptr)
		{
			return nullptr;
		}

		FActorSpawnParameters Parameters;
		Parameters.Owner = Cast<AActor>(Owner);
		Parameters.Instigator = Cast<APawn>(Instigator);
		Parameters.SpawnCollisionHandlingOverride = ESpawnActorCollisionHandlingMethod::AlwaysSpawn;

		const FTransform Transform(FRotator(Pitch, Yaw, Roll), FVector(X, Y, Z));
		return World->SpawnActor<AActor>(Class, Transform, Parameters);
	}

	UObject* CreateWidgetFromClass(UClass* WidgetClass, UObject* OwningObject)
	{
		if (WidgetClass == nullptr || !WidgetClass->IsChildOf(UUserWidget::StaticClass()))
		{
			return nullptr;
		}

		if (APlayerController* Controller = Cast<APlayerController>(OwningObject))
		{
			return ::CreateWidget<UUserWidget>(Controller, WidgetClass);
		}
		if (UGameInstance* GameInstance = Cast<UGameInstance>(OwningObject))
		{
			return ::CreateWidget<UUserWidget>(GameInstance, WidgetClass);
		}
		if (UWorld* World = Cast<UWorld>(OwningObject))
		{
			return ::CreateWidget<UUserWidget>(World, WidgetClass);
		}
		if (UWidget* Widget = Cast<UWidget>(OwningObject))
		{
			return ::CreateWidget<UUserWidget>(Widget, WidgetClass);
		}
		if (UWidgetTree* WidgetTree = Cast<UWidgetTree>(OwningObject))
		{
			return ::CreateWidget<UUserWidget>(WidgetTree, WidgetClass);
		}
		if (UWorld* World = IsValid(OwningObject) ? OwningObject->GetWorld() : nullptr)
		{
			return ::CreateWidget<UUserWidget>(World, WidgetClass);
		}

		return nullptr;
	}

	bool DestroyObject(UObject* Object)
	{
		if (!IsValid(Object))
		{
			return false;
		}

		if (AActor* Actor = Cast<AActor>(Object))
		{
			return Actor->Destroy();
		}

		Object->ConditionalBeginDestroy();
		return true;
	}

	bool IsGameThread()
	{
		return IsInGameThread();
	}

	bool AreNamesEqual(const ANSICHAR* Left, const ANSICHAR* Right)
	{
		if (Left == nullptr || Right == nullptr)
		{
			return false;
		}

		return FName(UTF8_TO_TCHAR(Left)) == FName(UTF8_TO_TCHAR(Right));
	}

	int32 CompareNames(const ANSICHAR* Left, const ANSICHAR* Right)
	{
		if (Left == nullptr || Right == nullptr)
		{
			return Left == Right ? 0 : (Left == nullptr ? -1 : 1);
		}

		return FName(UTF8_TO_TCHAR(Left)).Compare(FName(UTF8_TO_TCHAR(Right)));
	}

	int32 SanitizeName(const ANSICHAR* Input, ANSICHAR* Out, int32 Capacity)
	{
		if (Input == nullptr)
		{
			return -1;
		}

		const FString Sanitized = FName(UTF8_TO_TCHAR(Input)).ToString();
		return CopyStringParam(reinterpret_cast<const uint8*>(&Sanitized), Out, Capacity);
	}

	uint64 SetWorldTimer(
		UObject* WorldContext,
		void (*Callback)(void*),
		void (*Destroy)(void*),
		void* Payload,
		float Delay,
		bool Loop)
	{
		if (Callback == nullptr || !CanEnqueueScriptCallback())
		{
			return 0;
		}

		TGuardValue<int32> Operation(ActiveCallbackOperations, ActiveCallbackOperations + 1);
		UWorld* World = IsValid(WorldContext) ? WorldContext->GetWorld() : nullptr;
		if (World == nullptr)
		{
			return 0;
		}

		EnsureTimerWorldCleanup();

		const uint64 TimerId = NextTimerId++;
		FTimerHandle Handle;
		FTimerDelegate Delegate = FTimerDelegate::CreateLambda([Callback, TimerId, Loop]()
		{
			RunTimer(TimerId, Callback, Loop);
		});

		World->GetTimerManager().SetTimer(Handle, Delegate, FMath::Max(Delay, 0.001f), Loop);
		if (!Handle.IsValid())
		{
			return 0;
		}

		TimerHandles.Add(TimerId, FTimerEntry{ Handle, World, Payload, Destroy });
		return TimerId;
	}

#if WITH_DEV_AUTOMATION_TESTS
	IMPLEMENT_SIMPLE_AUTOMATION_TEST(FRsTimerSelfCancellationTest, "Rureal.Runtime.TimerSelfCancellation",
		EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

	bool FRsTimerSelfCancellationTest::RunTest(const FString& Parameters)
	{
		struct FProbe
		{
			uint64 Id;
			int32 Calls = 0;
			int32 Destructions = 0;
			int32 DestructionsInsideCallback = -1;
			bool bRemoved = false;
		};
		FProbe Probe{NextTimerId++};
		FTimerEntry Entry;
		Entry.Payload = &Probe;
		Entry.Destroy = [](void* Payload) { ++static_cast<FProbe*>(Payload)->Destructions; };
		TimerHandles.Add(Probe.Id, MoveTemp(Entry));

		RunTimer(Probe.Id, [](void* Payload)
		{
			FProbe& State = *static_cast<FProbe*>(Payload);
			++State.Calls;
			FTimerEntry Executing;
			State.bRemoved = TimerHandles.RemoveAndCopyValue(State.Id, Executing);
			if (State.bRemoved)
			{
				DisposeTimer(Executing, nullptr);
			}
			State.DestructionsInsideCallback = State.Destructions;
		}, true);

		TestTrue(TEXT("The callback removed its running timer"), Probe.bRemoved);
		TestEqual(TEXT("The callback entered once"), Probe.Calls, 1);
		TestEqual(TEXT("The payload stayed alive until the callback returned"), Probe.DestructionsInsideCallback, 0);
		TestEqual(TEXT("The payload was destroyed exactly once on return"), Probe.Destructions, 1);
		TestFalse(TEXT("The canceled timer remains absent"), TimerHandles.Contains(Probe.Id));
		// Do not leave a pointer to the stack probe in the tracker on regression.
		TimerHandles.Remove(Probe.Id);
		return true;
	}
#endif

	bool ClearWorldTimer(UObject* WorldContext, uint64 TimerId)
	{
		if (!IsInGameThread())
		{
			return false;
		}

		TGuardValue<int32> Operation(ActiveCallbackOperations, ActiveCallbackOperations + 1);
		UWorld* World = IsValid(WorldContext) ? WorldContext->GetWorld() : nullptr;
		const FTimerEntry* Pending = TimerHandles.Find(TimerId);
		if (World == nullptr || Pending == nullptr || Pending->World.Get() != World)
		{
			return false;
		}

		FTimerEntry Entry;
		if (!TimerHandles.RemoveAndCopyValue(TimerId, Entry))
		{
			return false;
		}
		DisposeTimer(Entry, World);
		return true;
	}

	UObject* GetObjectPointer(uint64 ObjectId)
	{
		FRurealRuntimeHost* Host = RsGetRuntimeHost();
		return Host != nullptr ? Host->ResolveObjectId(ObjectId) : nullptr;
	}

	uint64 RequestAsyncLoad(
		UObject* WorldContext,
		const ANSICHAR* Path,
		void (*OnComplete)(void*, uint64, bool),
		void (*OnDestroy)(void*),
		void* Payload)
	{
		// Unlike timers, loads consume the payload even on rejection.
		if (!IsInGameThread())
		{
			DestroyCallbackPayload(OnDestroy, Payload);
			return 0;
		}

		TGuardValue<int32> Operation(ActiveCallbackOperations, ActiveCallbackOperations + 1);
		UWorld* World = Path != nullptr && CanEnqueueScriptCallback() && IsValid(WorldContext)
			? WorldContext->GetWorld() : nullptr;
		if (World == nullptr)
		{
			DestroyCallbackPayload(OnDestroy, Payload);
			return 0;
		}

		EnsureTimerWorldCleanup();

		const uint64 LoadId = NextAsyncLoadId++;
		const FSoftObjectPath SoftPath(UTF8_TO_TCHAR(Path));

		FAsyncLoadEntry Entry;
		Entry.World = World;
		Entry.Payload = Payload;
		Entry.Destroy = OnDestroy;
		FStreamableAsyncLoadParams Params;
		Params.TargetsToStream.Add(SoftPath);
		Params.OnComplete = FStreamableDelegateWithHandle::CreateLambda([LoadId, OnComplete](TSharedPtr<FStreamableHandle> Handle)
		{
			FAsyncLoadEntry Completed;
			if (!AsyncLoads.RemoveAndCopyValue(LoadId, Completed))
			{
				return;
			}

			TGuardValue<int32> Operation(ActiveCallbackOperations, ActiveCallbackOperations + 1);
			if (bCallbacksDraining)
			{
				DisposeAsyncLoad(Completed);
				return;
			}

			UObject* Loaded = Handle.IsValid() ? Handle->GetLoadedAsset() : nullptr;
			if (OnComplete != nullptr)
			{
				OnComplete(Completed.Payload, Rureal::Interop::MakeObjectId(Loaded), Loaded != nullptr);
			}
			DestroyCallbackPayload(Completed.Destroy, Completed.Payload);
		});
		// Publish our entry before a cached load can complete.
		Params.bManageActiveHandle = true;
		Params.bStartStalled = true;
		Entry.Handle = UAssetManager::Get().GetStreamableManager().RequestAsyncLoad(MoveTemp(Params));
		if (!Entry.Handle.IsValid())
		{
			DestroyCallbackPayload(Entry.Destroy, Entry.Payload);
			return 0;
		}

		TSharedPtr<FStreamableHandle> Handle = Entry.Handle;
		AsyncLoads.Add(LoadId, MoveTemp(Entry));
		Handle->StartStalledHandle();
		return LoadId;
	}

	bool CancelAsyncLoad(uint64 LoadId)
	{
		if (!IsInGameThread())
		{
			return false;
		}

		FAsyncLoadEntry Entry;
		if (!AsyncLoads.RemoveAndCopyValue(LoadId, Entry))
		{
			return false;
		}

		TGuardValue<int32> Operation(ActiveCallbackOperations, ActiveCallbackOperations + 1);
		DisposeAsyncLoad(Entry);
		return true;
	}

	bool Defer(const void* Callback)
	{
		if (Callback == nullptr || !CanEnqueueScriptCallback())
		{
			return false;
		}

		const uint64 DeferId = NextDeferId++;
		const FTSTicker::FDelegateHandle Handle = FTSTicker::GetCoreTicker().AddTicker(
			FTickerDelegate::CreateLambda([Callback, DeferId](float)
			{
				if (DeferHandles.Remove(DeferId) != 0 && !bCallbacksDraining)
				{
					TGuardValue<int32> Operation(ActiveCallbackOperations, ActiveCallbackOperations + 1);
					reinterpret_cast<void (*)()>(Callback)();
				}
				return false;
			}),
			0.0f);

		if (!Handle.IsValid())
		{
			return false;
		}

		DeferHandles.Add(DeferId, Handle);
		return true;
	}

	bool ScheduleGameThread(void (*Callback)(void*), void (*Destroy)(void*), void* Payload)
	{
		return FRsAsyncTaskTracker::Get().ScheduleGameThread(Callback, Destroy, Payload);
	}

	bool ScheduleBackground(void (*Callback)(void*), void (*Destroy)(void*), void* Payload)
	{
		return FRsAsyncTaskTracker::Get().ScheduleBackground(Callback, Destroy, Payload);
	}

	bool ScheduleGameThreadForToken(
		void (*Callback)(void*), void (*Destroy)(void*), void* Payload, uint64 Token)
	{
		return FRsAsyncTaskTracker::Get().ScheduleGameThreadForToken(Callback, Destroy, Payload, Token);
	}

	bool ScheduleBackgroundForToken(
		void (*Callback)(void*), void (*Destroy)(void*), void* Payload, uint64 Token)
	{
		return FRsAsyncTaskTracker::Get().ScheduleBackgroundForToken(Callback, Destroy, Payload, Token);
	}

#include "../../../../Rust/crates/rureal-core/keyed_bindings_ureflection.inl"
#include "../../../../Rust/crates/rureal-core/reflection_bindings_ureflection.inl"
}

namespace Rureal::Interop
{
	bool BeginModuleUnload(double TimeoutSeconds)
	{
		using namespace Bind_UReflection;
		if (!IsInGameThread() || ActiveCallbackOperations != 0 || bCallbackDrainInProgress)
		{
			return false;
		}

		TGuardValue<bool> Drain(bCallbackDrainInProgress, true);
		const bool bWasDraining = bCallbacksDraining;
		bCallbacksDrainingRestoreValue = bWasDraining;
		bCallbacksDraining = true;
		if (!FRsAsyncTaskTracker::Get().PrepareForModuleUnload(TimeoutSeconds))
		{
			bCallbacksDraining = bWasDraining;
			return false;
		}

		bCallbackDrainPrepared = true;
		return true;
	}

	bool CommitModuleUnload()
	{
		using namespace Bind_UReflection;
		if (!IsInGameThread() || ActiveCallbackOperations != 0 || bCallbackDrainInProgress
			|| !bCallbackDrainPrepared)
		{
			return false;
		}

		TGuardValue<bool> Drain(bCallbackDrainInProgress, true);
		bCallbacksDraining = true;
		ClearAllTimersAndDefers();
		bCallbackDrainPrepared = false;
		return true;
	}

	bool AbortModuleUnload()
	{
		using namespace Bind_UReflection;
		if (!IsInGameThread() || ActiveCallbackOperations != 0 || bCallbackDrainInProgress)
		{
			return false;
		}

		TGuardValue<bool> Drain(bCallbackDrainInProgress, true);
		if (bCallbackDrainPrepared)
		{
			const bool bRestore = bCallbacksDrainingRestoreValue;
			bCallbacksDraining = bRestore;
			bCallbackDrainPrepared = false;
			if (!bRestore)
			{
				FRsAsyncTaskTracker::Get().Reset();
			}
		}
		return true;
	}

	bool PrepareForModuleUnload(double TimeoutSeconds)
	{
		if (!BeginModuleUnload(TimeoutSeconds))
		{
			return false;
		}
		if (!CommitModuleUnload())
		{
			AbortModuleUnload();
			return false;
		}
		return true;
	}

	void ResetTaskTracker()
	{
		using namespace Bind_UReflection;
		if (!IsInGameThread() || ActiveCallbackOperations != 0 || bCallbackDrainInProgress)
		{
			return;
		}

		TGuardValue<bool> Reset(bCallbackDrainInProgress, true);
		FRsAsyncTaskTracker::Get().Reset();
		bCallbacksDraining = false;
		bCallbackDrainPrepared = false;
	}

	int32 GetPendingTaskCount()
	{
		return FRsAsyncTaskTracker::Get().GetPendingCount();
	}

	int32 GetRunningBackgroundTaskCount()
	{
		return FRsAsyncTaskTracker::Get().GetRunningBackgroundCount();
	}
}

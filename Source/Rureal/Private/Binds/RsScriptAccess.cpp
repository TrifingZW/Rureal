#include "Binds/RsScriptAccess.h"
#include "Runtime/RsObjectId.h"

#include "Internal/RsRuntimeAccess.h"
#include "Rureal.h"
#include "Containers/StringConv.h"
#include "Containers/Utf8String.h"
#include "Runtime/RsRuntimeHost.h"
#include "Types/RsEnum.h"
#include "Types/RsHandleRegistry.h"

#include "UObject/Class.h"
#include "UObject/GarbageCollection.h"
#include "UObject/Object.h"
#include "UObject/ObjectMacros.h"
#include "UObject/Package.h"
#include "UObject/FieldPathProperty.h"
#include "UObject/PropertyOptional.h"
#include "UObject/ScriptInterface.h"
#include "UObject/TextProperty.h"
#include "UObject/Utf8StrProperty.h"
#include "UObject/UnrealType.h"
#include "UObject/UObjectGlobals.h"

#include "Engine/EngineTypes.h"
#include "Engine/HitResult.h"

#include <cstring>
#include <limits>

static_assert(
	Rureal::Interop::TScriptPointerContracts<Rureal::Interop::FRsScriptAccessPath>::Num == 3,
	"access-path pointer contract rows changed");

#if WITH_DEV_AUTOMATION_TESTS
#include "GameFramework/Actor.h"
#include "Misc/AutomationTest.h"
#endif

namespace Rureal::Interop
{
	bool RunBitfieldSelfTest()
	{
		FBoolProperty* Blocking = FindFProperty<FBoolProperty>(FHitResult::StaticStruct(), TEXT("bBlockingHit"));
		FBoolProperty* StartPenetrating = FindFProperty<FBoolProperty>(FHitResult::StaticStruct(), TEXT("bStartPenetrating"));
		if (Blocking == nullptr || StartPenetrating == nullptr)
		{
			return false;
		}

		FHitResult Hit;
		FMemory::Memzero(&Hit, sizeof(FHitResult));
		uint8* Data = reinterpret_cast<uint8*>(&Hit);
		const uint32 BoolKind = static_cast<uint32>(EScriptTypeKind::Bool);
		bool bOk = true;

		bOk &= Script::SetValueBits(Blocking, Data, BoolKind, 1);
		bOk &= Blocking->GetPropertyValue(Data) && !StartPenetrating->GetPropertyValue(Data);

		bOk &= Script::SetValueBits(StartPenetrating, Data, BoolKind, 1);
		bOk &= StartPenetrating->GetPropertyValue(Data) && Blocking->GetPropertyValue(Data);

		bOk &= Script::SetValueBits(Blocking, Data, BoolKind, 0);
		bOk &= !Blocking->GetPropertyValue(Data) && StartPenetrating->GetPropertyValue(Data);

		return bOk;
	}
}

namespace Rureal::Script
{
	namespace
	{
		/** 游戏线程上的属性查找缓存，以类与属性名作为键。 */
		TMap<TWeakObjectPtr<UClass>, TMap<FName, FProperty*>> GPropertyCache;

		/** 类布局、父类与模块生命周期变化时递增。 */
		uint64 GReflectionGeneration = 1;
		FDelegateHandle GarbageCollectStartedHandle;
#if WITH_EDITOR
		FDelegateHandle ObjectsReinstancedHandle;
		FDelegateHandle ReloadCompleteHandle;
#endif
	}

	RUREAL_API uint64 GetReflectionGeneration()
	{
		return GReflectionGeneration;
	}

	RUREAL_API void BumpReflectionGeneration()
	{
		++GReflectionGeneration;
		if (GReflectionGeneration == 0)
		{
			GReflectionGeneration = 1;
		}
		Rureal::Internal::SyncAllRsHandleReflectionEpochs(GReflectionGeneration);
		Bind_UReflection::InvalidateOwnedCallFrames();
	}

	void StartOwnedCallFrames()
	{
		check(IsInGameThread() && !GarbageCollectStartedHandle.IsValid());
		// Run after GC takes its lock: a pre-GC listener can still call Rust and
		// create a frame. Detached value destruction does not access the object array.
		GarbageCollectStartedHandle = FCoreUObjectDelegates::GetGarbageCollectStartedDelegate().AddStatic(&ResetScriptPropertyCache);
#if WITH_EDITOR
		ObjectsReinstancedHandle = FCoreUObjectDelegates::OnObjectsReinstanced.AddLambda(
			[](const FCoreUObjectDelegates::FReplacementObjectMap&) { ResetScriptPropertyCache(); });
		ReloadCompleteHandle = FCoreUObjectDelegates::ReloadCompleteDelegate.AddLambda(
			[](EReloadCompleteReason) { ResetScriptPropertyCache(); });
#endif
		Bind_UReflection::SetOwnedCallFrameAcceptance(true);
	}

	void StopOwnedCallFrames()
	{
		check(IsInGameThread());
		Bind_UReflection::SetOwnedCallFrameAcceptance(false);
		ResetScriptPropertyCache();
		FCoreUObjectDelegates::GetGarbageCollectStartedDelegate().Remove(GarbageCollectStartedHandle);
		GarbageCollectStartedHandle.Reset();
#if WITH_EDITOR
		FCoreUObjectDelegates::OnObjectsReinstanced.Remove(ObjectsReinstancedHandle);
		ObjectsReinstancedHandle.Reset();
		FCoreUObjectDelegates::ReloadCompleteDelegate.Remove(ReloadCompleteHandle);
		ReloadCompleteHandle.Reset();
#endif
	}

	UObject* ResolveObject(uint64 ObjectId)
	{
		FRurealRuntimeHost* Host = RsGetRuntimeHost();
		return Host != nullptr ? Host->ResolveObjectId(ObjectId) : nullptr;
	}

	FProperty* FindScriptProperty(UObject* Object, const ANSICHAR* PropertyName)
	{
		if (Object == nullptr || PropertyName == nullptr)
		{
			return nullptr;
		}

		UClass* Class = Object->GetClass();
		const FName Name(UTF8_TO_TCHAR(PropertyName));
		TMap<FName, FProperty*>& ClassCache = GPropertyCache.FindOrAdd(Class);
		if (FProperty** Cached = ClassCache.Find(Name))
		{
			return *Cached;
		}

		FProperty* Property = FindFProperty<FProperty>(Class, Name);
		ClassCache.Add(Name, Property);
		return Property;
	}

	static bool SupportsPropertyWrite(const FProperty* Property)
	{
		if (Property == nullptr || CastField<FSoftObjectProperty>(Property) || CastField<FFieldPathProperty>(Property))
		{
			return false;
		}
		if (const FOptionalProperty* Optional = CastField<FOptionalProperty>(Property))
		{
			return SupportsPropertyWrite(Optional->GetValueProperty());
		}
		if (const FArrayProperty* Array = CastField<FArrayProperty>(Property))
		{
			return SupportsPropertyWrite(Array->Inner);
		}
		if (const FSetProperty* Set = CastField<FSetProperty>(Property))
		{
			return SupportsPropertyWrite(Set->ElementProp);
		}
		if (const FMapProperty* Map = CastField<FMapProperty>(Property))
		{
			return SupportsPropertyWrite(Map->KeyProp) && SupportsPropertyWrite(Map->ValueProp);
		}
		return true;
	}

	static bool IsPropertyDirectionAllowed(const FProperty* Property, bool bForWrite)
	{
		if (Property == nullptr || Property->ArrayDim != 1
			|| (bForWrite && (Property->HasAnyPropertyFlags(CPF_BlueprintReadOnly) || !SupportsPropertyWrite(Property))))
		{
			return false;
		}

		// Named Blueprint accessors are UFunctions, not native property thunks.
#if WITH_METADATA
		if (Property->HasMetaData(FName(bForWrite ? TEXT("BlueprintSetter") : TEXT("BlueprintGetter"))))
		{
			return false;
		}
#endif
		return true;
	}

	bool CanAccessPropertyStorage(const FProperty* Property, bool bForWrite)
	{
		return IsPropertyDirectionAllowed(Property, bForWrite)
			&& !(bForWrite ? Property->HasSetter() : Property->HasGetter());
	}

	FScopedPropertyValue::~FScopedPropertyValue()
	{
		if (TemporaryProperty != nullptr)
		{
			TemporaryProperty->DestroyAndFreeValue(TemporaryData);
		}
	}

	bool FScopedPropertyValue::Open(UObject* Object, FProperty* Property, bool bForWrite, uint8*& OutData)
	{
		if (Object == nullptr || !IsPropertyDirectionAllowed(Property, bForWrite))
		{
			return false;
		}
		if (!(bForWrite ? Property->HasSetter() : Property->HasGetter()))
		{
			OutData = Property->ContainerPtrToValuePtr<uint8>(Object);
			return true;
		}
		// Only marshal values whose reflection storage is also the native thunk's
		// value representation. In particular, packed bools and object wrappers
		// are not interchangeable with C++ bools and raw pointers.
		const FBoolProperty* Bool = CastField<FBoolProperty>(Property);
		if (!(Bool != nullptr && Bool->IsNativeBool()) && !CastField<FNumericProperty>(Property)
			&& !CastField<FEnumProperty>(Property) && !CastField<FStrProperty>(Property)
			&& !CastField<FNameProperty>(Property) && !CastField<FTextProperty>(Property)
			&& !CastField<FUtf8StrProperty>(Property))
		{
			return false;
		}
		TemporaryProperty = Property;
		TemporaryData = Property->AllocateAndInitializeValue();
		OutData = static_cast<uint8*>(TemporaryData);
		if (bForWrite)
		{
			SetterTarget = Object;
		}
		else
		{
			Property->CallGetter(Object, TemporaryData);
		}
		return true;
	}

	bool FScopedPropertyValue::Commit(bool bSuccess)
	{
		if (UObject* Target = SetterTarget)
		{
			SetterTarget = nullptr;
			if (bSuccess)
			{
				TemporaryProperty->CallSetter(Target, TemporaryData);
			}
		}
		return bSuccess;
	}

#if WITH_DEV_AUTOMATION_TESTS
	IMPLEMENT_SIMPLE_AUTOMATION_TEST(FRsPropertyAccessTest, "Rureal.Interop.PropertyAccess",
		EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

	bool FRsPropertyAccessTest::RunTest(const FString& Parameters)
	{
		struct FTestAccessor : FIntProperty
		{
			FTestAccessor() : FIntProperty(UObject::StaticClass(), FName(TEXT("RurealAccessFixture"))) {}
			bool HasGetter() const override { return true; }
			bool HasSetter() const override { return true; }
			void CallGetter(const void*, void* Out) const override { *static_cast<int32*>(Out) = Value + 1; }
			void CallSetter(void*, const void* In) const override { Value = *static_cast<const int32*>(In) * 2; }
			mutable int32 Value = 5;
		};

		TUniquePtr<FTestAccessor> Fixture(new FTestAccessor());
		FTestAccessor& Property = *Fixture;
		UObject* Object = GetMutableDefault<UObject>();
		const uint32 Kind = static_cast<uint32>(Rureal::Interop::EScriptTypeKind::Int32);
		uint8* Data = nullptr;
		TestFalse(TEXT("Native getter cannot be bypassed"), CanAccessPropertyStorage(&Property, false));
		TestFalse(TEXT("Native setter cannot be bypassed"), CanAccessPropertyStorage(&Property, true));
		{
			FScopedPropertyValue Scope;
			if (TestTrue(TEXT("Read through getter"), Scope.Open(Object, &Property, false, Data)))
			{
				TestEqual(TEXT("Getter result"), GetValueBits(&Property, Data, Kind), uint64(6));
			}
		}
		{
			FScopedPropertyValue Scope;
			if (TestTrue(TEXT("Stage write"), Scope.Open(Object, &Property, true, Data)))
			{
				TestTrue(TEXT("Commit write"), Scope.Commit(SetValueBits(&Property, Data, Kind, 11)));
				TestEqual(TEXT("Setter result"), Property.Value, 22);
			}
		}
		{
			FScopedPropertyValue Scope;
			if (TestTrue(TEXT("Stage rejected write"), Scope.Open(Object, &Property, true, Data)))
			{
				TestFalse(TEXT("Wrong value kind is not committed"), Scope.Commit(SetValueString(&Property, Data, "wrong kind")));
			}
			TestEqual(TEXT("Rejected write leaves value unchanged"), Property.Value, 22);
		}
		Property.SetPropertyFlags(CPF_BlueprintReadOnly);
		FScopedPropertyValue Scope;
		TestFalse(TEXT("Read-only blocks even a native setter"), Scope.Open(Object, &Property, true, Data));
		return true;
	}

	IMPLEMENT_SIMPLE_AUTOMATION_TEST(FRsPropertyObjectConstraintTest, "Rureal.Interop.PropertyObjectConstraint",
		EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

	bool FRsPropertyObjectConstraintTest::RunTest(const FString& Parameters)
	{
		UClass* Class = AActor::StaticClass();
		TUniquePtr<FObjectProperty> ReferenceFixture(new FObjectProperty(UObject::StaticClass(), FName(TEXT("ReferenceFixture"))));
		FObjectProperty& Reference = *ReferenceFixture;
		Reference.PropertyClass = Class;
		uint8* Data = static_cast<uint8*>(Reference.AllocateAndInitializeValue());
		UObject* Actor = Class->GetDefaultObject();
		TestTrue(TEXT("Compatible object"), SetObjectOnValue(&Reference, Data, Actor));
		TestFalse(TEXT("Wrong object class"), SetObjectOnValue(&Reference, Data, GetMutableDefault<UObject>()));
		TestTrue(TEXT("Rejected object leaves value unchanged"), GetObjectFromValue(&Reference, Data) == Actor);
		Reference.SetPropertyFlags(CPF_NonNullable);
		TestFalse(TEXT("Null rejected for non-nullable object"), SetObjectOnValue(&Reference, Data, nullptr));
		Reference.DestroyAndFreeValue(Data);

		TUniquePtr<FClassProperty> SubclassFixture(new FClassProperty(UObject::StaticClass(), FName(TEXT("SubclassFixture"))));
		FClassProperty& Subclass = *SubclassFixture;
		Subclass.PropertyClass = UClass::StaticClass();
		Subclass.SetMetaClass(Class);
		Data = static_cast<uint8*>(Subclass.AllocateAndInitializeValue());
		TestTrue(TEXT("Compatible subclass"), SetObjectOnValue(&Subclass, Data, Class));
		TestFalse(TEXT("Wrong metaclass"), SetObjectOnValue(&Subclass, Data, UObject::StaticClass()));
		TestTrue(TEXT("Rejected subclass leaves value unchanged"), GetObjectFromValue(&Subclass, Data) == Class);
		Subclass.DestroyAndFreeValue(Data);
		return true;
	}
#endif

	void ResetScriptPropertyCache()
	{
		GPropertyCache.Empty();
		BumpReflectionGeneration();
	}

	int32 WriteUtf8(const FString& Value, ANSICHAR* Out, int32 Capacity)
	{
		FTCHARToUTF8 Utf8(*Value);
		const int32 Length = Utf8.Length();

		if (Out != nullptr && Capacity > Length)
		{
			FMemory::Memcpy(Out, Utf8.Get(), Length);
			Out[Length] = '\0';
		}

		return Length;
	}

	static const FStructProperty* ResolveStructForField(FProperty* Property, uint8*& Data, bool bForWrite)
	{
		// A checked read or write of Some(Struct) visits its fields using the same path as the Optional.
		if (const auto* Optional = CastField<FOptionalProperty>(Property))
		{
			const FProperty* Inner = Optional->GetValueProperty();
			if (!CanAccessPropertyStorage(Inner, bForWrite) || !Optional->IsSet(Data))
			{
				return nullptr;
			}
			if (bForWrite)
			{
				// Only an existing payload is addressable; field writes do not create Some.
				Data = static_cast<uint8*>(Optional->GetValuePointerForReplaceIfSet(Data));
				if (Data == nullptr)
				{
					return nullptr;
				}
			}
			else
			{
				Data = const_cast<uint8*>(static_cast<const uint8*>(Optional->GetValuePointerForRead(Data)));
			}
			return CastField<FStructProperty>(Inner);
		}
		return CastField<FStructProperty>(Property);
	}

	static bool ResolvePropertyPath(UObject* Object, const FString& Path, FProperty*& OutProperty, uint8*& OutData, bool bForWrite)
	{
		if (Object == nullptr)
		{
			return false;
		}

		TArray<FString> Segments;
		Path.ParseIntoArray(Segments, TEXT("."), true);
		if (Segments.IsEmpty())
		{
			return false;
		}

		FProperty* Property = FindFProperty<FProperty>(Object->GetClass(), FName(*Segments[0]));
		if (!CanAccessPropertyStorage(Property, bForWrite))
		{
			return false;
		}

		uint8* Data = Property->ContainerPtrToValuePtr<uint8>(Object);
		for (int32 Index = 1; Index < Segments.Num(); ++Index)
		{
			const FStructProperty* StructProperty = ResolveStructForField(Property, Data, bForWrite);
			if (StructProperty == nullptr || StructProperty->Struct == nullptr)
			{
				return false;
			}

			Property = FindFProperty<FProperty>(StructProperty->Struct, FName(*Segments[Index]));
			if (!CanAccessPropertyStorage(Property, bForWrite))
			{
				return false;
			}

			Data = Property->ContainerPtrToValuePtr<uint8>(Data);
		}

		OutProperty = Property;
		OutData = Data;
		return true;
	}

	bool ValidateScriptAccessPath(const Rureal::Interop::FRsScriptAccessPath* Path)
	{
		if (Path == nullptr)
		{
			return false;
		}

		Rureal::Interop::FRsScriptPointerViolation Violation;
		return Rureal::Interop::ValidateScriptPointerContracts(*Path, Violation);
	}

	bool ResolveAccessPath(
		UObject* Object,
		const Rureal::Interop::FRsScriptAccessPath* Path,
		FProperty*& OutProperty,
		uint8*& OutData,
		bool bForWrite,
		bool bResolveOptional)
	{
		if (!IsInGameThread() || IsGarbageCollecting() || IsIncrementalReachabilityAnalysisPending()
			|| Object == nullptr || !ValidateScriptAccessPath(Path))
		{
			return false;
		}

		FProperty* Property = nullptr;
		uint8* Data = nullptr;
		if (!ResolvePropertyPath(Object, FString(UTF8_TO_TCHAR(Path->Property)), Property, Data, bForWrite))
		{
			return false;
		}

		for (int32 Index = 0; Index < Path->SegmentCount; ++Index)
		{
			const Rureal::Interop::FRsScriptPathSegment& Segment = Path->Segments[Index];
			if (Segment.Index < 0 || !CanAccessPropertyStorage(Property, bForWrite))
			{
				return false;
			}

			switch (static_cast<Rureal::Interop::EScriptTypeKind>(Segment.Kind))
			{
			case Rureal::Interop::EScriptTypeKind::Array:
			{
				FArrayProperty* Array = CastField<FArrayProperty>(Property);
				if (Array == nullptr || Array->Inner == nullptr)
				{
					return false;
				}

				FScriptArrayHelper Helper(Array, Data);
				if (!Helper.IsValidIndex(Segment.Index))
				{
					return false;
				}

				Data = Helper.GetRawPtr(Segment.Index);
				Property = Array->Inner;
				break;
			}
			case Rureal::Interop::EScriptTypeKind::Set:
			{
				FSetProperty* Set = CastField<FSetProperty>(Property);
				if (bForWrite || Set == nullptr || Set->ElementProp == nullptr)
				{
					return false;
				}

				FScriptSetHelper Helper(Set, Data);
				const int32 Internal = Helper.FindInternalIndex(Segment.Index);
				if (Internal == INDEX_NONE)
				{
					return false;
				}

				Data = Helper.GetElementPtr(Internal);
				Property = Set->ElementProp;
				break;
			}
			case Rureal::Interop::EScriptTypeKind::Map:
			{
				FMapProperty* Map = CastField<FMapProperty>(Property);
				if (Map == nullptr || Map->ValueProp == nullptr || Map->KeyProp == nullptr
					|| (Segment.Side != Rureal::Interop::PathSide::Key
						&& Segment.Side != Rureal::Interop::PathSide::Value)
					|| (bForWrite && Segment.Side == Rureal::Interop::PathSide::Key))
				{
					return false;
				}

				FScriptMapHelper Helper(Map, Data);
				const int32 Internal = Helper.FindInternalIndex(Segment.Index);
				if (Internal == INDEX_NONE)
				{
					return false;
				}

				if (Segment.Side == Rureal::Interop::PathSide::Key)
				{
					Data = Helper.GetKeyPtr(Internal);
					Property = Map->KeyProp;
				}
				else
				{
					Data = Helper.GetValuePtr(Internal);
					Property = Map->ValueProp;
				}
				break;
			}
			default:
				return false;
			}
		}

		if (Path->Field != nullptr)
		{
			TArray<FString> Fields;
			FString(UTF8_TO_TCHAR(Path->Field)).ParseIntoArray(Fields, TEXT("."), true);
			for (const FString& FieldName : Fields)
			{
				const FStructProperty* StructProperty = ResolveStructForField(Property, Data, bForWrite);
				if (StructProperty == nullptr || StructProperty->Struct == nullptr)
				{
					return false;
				}

				FProperty* Field = FindFProperty<FProperty>(StructProperty->Struct, FName(*FieldName));
				if (!CanAccessPropertyStorage(Field, bForWrite))
				{
					return false;
				}

				Data = Field->ContainerPtrToValuePtr<uint8>(Data);
				Property = Field;
			}
		}

		if (!CanAccessPropertyStorage(Property, bForWrite))
		{
			return false;
		}

		OutProperty = Property;
		OutData = Data;

		if (bResolveOptional)
		{
			if (FOptionalProperty* Optional = CastField<FOptionalProperty>(Property))
			{
				Property = Optional->GetValueProperty();
				if (!CanAccessPropertyStorage(Property, bForWrite))
				{
					return false;
				}

				if (bForWrite)
				{
					// Resolution must not create Some: callers stage the Optional and commit
					// only after the leaf write succeeds. Only an existing payload is addressable.
					Data = static_cast<uint8*>(Optional->GetValuePointerForReplaceIfSet(Data));
					if (Data == nullptr)
					{
						return false;
					}
				}
				else
				{
					if (!Optional->IsSet(Data))
					{
						return false;
					}
					Data = const_cast<uint8*>(static_cast<const uint8*>(Optional->GetValuePointerForRead(Data)));
				}

				OutProperty = Property;
				OutData = Data;
			}
		}

		return true;
	}

	namespace
	{
		using EKind = Rureal::Interop::EScriptTypeKind;


		template <typename FWriteValue>
		bool WriteOptionalValue(FOptionalProperty* Optional, uint8* Data, FWriteValue WriteValue)
		{
			FProperty* Inner = Optional->GetValueProperty();
			if (Data == nullptr || Inner == nullptr)
			{
				return false;
			}

			// Stage the complete Optional so a rejected leaf write cannot publish Some or
			// partially replace an existing payload.
			void* Pending = Optional->AllocateAndInitializeValue();
			if (Optional->IsSet(Data))
			{
				Optional->CopyCompleteValue(Pending, Data);
			}
			void* PendingValue = Optional->MarkSetAndGetInitializedValuePointerToReplace(Pending);
			const bool bApplied = WriteValue(Inner, static_cast<uint8*>(PendingValue));
			if (bApplied)
			{
				Optional->CopyCompleteValue(Data, Pending);
			}
			Optional->DestroyAndFreeValue(Pending);
			return bApplied;
		}

		static bool SetDecodedTextValue(FProperty* Property, uint8* Data, const FText& Text)
		{
			if (FOptionalProperty* Optional = CastField<FOptionalProperty>(Property))
			{
				return WriteOptionalValue(Optional, Data, [&Text](FProperty* Inner, uint8* InnerData)
				{
					return SetDecodedTextValue(Inner, InnerData, Text);
				});
			}
			if (FTextProperty* TextProperty = CastField<FTextProperty>(Property))
			{
				TextProperty->SetPropertyValue(Data, Text);
				return true;
			}
			return false;
		}

		const FProperty* GetNumericLeaf(const FProperty* Property)
		{
			while (const FOptionalProperty* Optional = CastField<FOptionalProperty>(Property))
			{
				Property = Optional->GetValueProperty();
			}
			return Property;
		}

		bool IsEnumSlot(const FProperty* Property)
		{
			if (const FByteProperty* Byte = CastField<FByteProperty>(Property))
			{
				return Byte->Enum != nullptr;
			}
			return CastField<FEnumProperty>(Property) != nullptr;
		}

		const FNumericProperty* GetEnumStorage(const FProperty* Property, const UEnum*& OutEnum)
		{
			if (const FEnumProperty* Enum = CastField<FEnumProperty>(Property))
			{
				OutEnum = Enum->GetEnum();
				return Enum->GetUnderlyingProperty();
			}
			if (const FByteProperty* Byte = CastField<FByteProperty>(Property))
			{
				OutEnum = Byte->Enum;
				return Byte;
			}
			return nullptr;
		}

		bool IsUnsignedEnumStorage(const FNumericProperty* Storage)
		{
			return CastField<FByteProperty>(Storage) || CastField<FUInt16Property>(Storage)
				|| CastField<FUInt32Property>(Storage) || CastField<FUInt64Property>(Storage);
		}

		bool IsEnumKind(EKind Kind)
		{
			// Preserve the legacy signed-int and byte selectors, but validate the payload and the slot.
			return Kind == EKind::Enum || Kind == EKind::Int32 || Kind == EKind::UInt8;
		}

		bool WriteEnumBits(FProperty* Property, uint8* Data, EKind Kind, uint64 Bits)
		{
			const FProperty* Leaf = GetNumericLeaf(Property);
			const UEnum* Enum = nullptr;
			const FNumericProperty* Storage = GetEnumStorage(Leaf, Enum);
			if (!IsEnumKind(Kind) || Enum == nullptr || Storage == nullptr
				|| Leaf->ArrayDim != 1 || Storage->ArrayDim != 1 || !Storage->IsInteger())
			{
				return false;
			}

			const int64 Signed = static_cast<int64>(Bits);
			if ((Kind == EKind::Int32 && (Signed < MIN_int32 || Signed > MAX_int32))
				|| (Kind == EKind::UInt8 && Bits > MAX_uint8))
			{
				return false;
			}

			const int32 Width = Storage->GetSize() * 8;
			if (Width != 8 && Width != 16 && Width != 32 && Width != 64)
			{
				return false;
			}
			const bool bUnsigned = IsUnsignedEnumStorage(Storage);
			if (Width < 64)
			{
				const int64 SignedLimit = int64(1) << (Width - 1);
				if (bUnsigned ? Bits >= (uint64(1) << Width) : (Signed < -SignedLimit || Signed >= SignedLimit))
				{
					return false;
				}
			}

			if (const URsEnum* ScriptEnum = Cast<URsEnum>(Enum))
			{
				if (!CastField<FByteProperty>(Storage) && !CastField<FIntProperty>(Storage))
				{
					return false;
				}
				const int32 Index = ScriptEnum->GetIndexByValue(Signed);
				// DisplayNameMap contains the descriptor variants, not UE's generated MAX entry.
				if (Index == INDEX_NONE || !ScriptEnum->DisplayNameMap.Contains(ScriptEnum->GetNameByIndex(Index)))
				{
					return false;
				}
			}

			if (FOptionalProperty* Optional = CastField<FOptionalProperty>(Property))
			{
				return WriteOptionalValue(Optional, Data, [Kind, Bits](FProperty* Inner, uint8* InnerData)
				{
					return WriteEnumBits(Inner, InnerData, Kind, Bits);
				});
			}

			if (bUnsigned)
			{
				Storage->SetIntPropertyValue(Data, Bits);
			}
			else
			{
				Storage->SetIntPropertyValue(Data, Signed);
			}
			return true;
		}
	}

	bool RequiresBitsForNumber(const FProperty* Property, uint32 Kind)
	{
		if (Kind == static_cast<uint32>(EKind::Int64) || Kind == static_cast<uint32>(EKind::UInt64))
		{
			return true;
		}

		// Inspect storage, not just the selector: legacy enum selectors also name narrow integers.
		const FProperty* Leaf = GetNumericLeaf(Property);
		if (const FEnumProperty* Enum = CastField<FEnumProperty>(Leaf))
		{
			const FNumericProperty* Storage = Enum->GetUnderlyingProperty();
			return Storage != nullptr && Storage->IsInteger() && Storage->GetSize() >= static_cast<int32>(sizeof(int64));
		}
		return CastField<FInt64Property>(Leaf) != nullptr || CastField<FUInt64Property>(Leaf) != nullptr;
	}

	double GetValueNumber(FProperty* Property, const uint8* Data, uint32 Kind)
	{
		if (RequiresBitsForNumber(Property, Kind))
		{
			return std::numeric_limits<double>::quiet_NaN();
		}
		if (Property == nullptr || Data == nullptr)
		{
			return 0.0;
		}

		while (FOptionalProperty* Optional = CastField<FOptionalProperty>(Property))
		{
			if (!Optional->IsSet(Data))
			{
				return 0.0;
			}

			Data = static_cast<const uint8*>(Optional->GetValuePointerForRead(Data));
			Property = Optional->GetValueProperty();
		}

		const Rureal::Interop::EScriptTypeKind TypeKind = static_cast<Rureal::Interop::EScriptTypeKind>(Kind);

		if (IsEnumKind(TypeKind) && IsEnumSlot(Property))
		{
			const UEnum* Enum = nullptr;
			const FNumericProperty* Storage = GetEnumStorage(Property, Enum);
			if (Enum == nullptr || Storage == nullptr || !Storage->IsInteger())
			{
				return 0.0;
			}
			return IsUnsignedEnumStorage(Storage)
				? static_cast<double>(Storage->GetUnsignedIntPropertyValue(Data))
				: static_cast<double>(Storage->GetSignedIntPropertyValue(Data));
		}

		switch (TypeKind)
		{
		case Rureal::Interop::EScriptTypeKind::Int32:
			if (FIntProperty* Inner = CastField<FIntProperty>(Property))
			{
				return static_cast<double>(Inner->GetPropertyValue(Data));
			}
			break;
		case Rureal::Interop::EScriptTypeKind::UInt32:
			if (FUInt32Property* Inner = CastField<FUInt32Property>(Property))
			{
				return static_cast<double>(Inner->GetPropertyValue(Data));
			}
			break;
		case Rureal::Interop::EScriptTypeKind::Float:
			if (FFloatProperty* Inner = CastField<FFloatProperty>(Property))
			{
				return static_cast<double>(Inner->GetPropertyValue(Data));
			}
			break;
		case Rureal::Interop::EScriptTypeKind::Double:
			if (FDoubleProperty* Inner = CastField<FDoubleProperty>(Property))
			{
				return Inner->GetPropertyValue(Data);
			}
			break;
		case Rureal::Interop::EScriptTypeKind::Bool:
			if (FBoolProperty* Inner = CastField<FBoolProperty>(Property))
			{
				return Inner->GetPropertyValue(Data) ? 1.0 : 0.0;
			}
			break;
		case Rureal::Interop::EScriptTypeKind::UInt8:
			if (FByteProperty* Inner = CastField<FByteProperty>(Property))
			{
				return static_cast<double>(Inner->GetPropertyValue(Data));
			}
			break;
		case Rureal::Interop::EScriptTypeKind::Int16:
			if (FInt16Property* Inner = CastField<FInt16Property>(Property))
			{
				return static_cast<double>(Inner->GetPropertyValue(Data));
			}
			break;
		case Rureal::Interop::EScriptTypeKind::UInt16:
			if (FUInt16Property* Inner = CastField<FUInt16Property>(Property))
			{
				return static_cast<double>(Inner->GetPropertyValue(Data));
			}
			break;

		case Rureal::Interop::EScriptTypeKind::Int8:
			if (FInt8Property* Inner = CastField<FInt8Property>(Property))
			{
				return static_cast<double>(Inner->GetPropertyValue(Data));
			}
			break;
		default:
			break;
		}

		return 0.0;
	}


	bool SetValueNumber(FProperty* Property, uint8* Data, uint32 Kind, double Value)
	{
		if (Property == nullptr || Data == nullptr || RequiresBitsForNumber(Property, Kind))
		{
			return false;
		}

		const EKind TypeKind = static_cast<EKind>(Kind);
		if (TypeKind == EKind::Enum || IsEnumSlot(GetNumericLeaf(Property)))
		{
			const UEnum* Enum = nullptr;
			const FNumericProperty* Storage = GetEnumStorage(GetNumericLeaf(Property), Enum);
			// Number only reaches narrow enum storage. Check conversion before casting, then validate the actual storage.
			return Storage != nullptr && !(Value < 0.0 && IsUnsignedEnumStorage(Storage))
				&& Value >= MIN_int32 && Value <= MAX_uint32 && static_cast<double>(static_cast<int64>(Value)) == Value
				&& WriteEnumBits(Property, Data, TypeKind, static_cast<uint64>(static_cast<int64>(Value)));
		}

		if (FOptionalProperty* Optional = CastField<FOptionalProperty>(Property))
		{
			return WriteOptionalValue(Optional, Data, [Kind, Value](FProperty* Inner, uint8* InnerData)
			{
				return SetValueNumber(Inner, InnerData, Kind, Value);
			});
		}

		switch (TypeKind)
		{
		case Rureal::Interop::EScriptTypeKind::Int32:
			if (FIntProperty* Inner = CastField<FIntProperty>(Property))
			{
				Inner->SetPropertyValue(Data, static_cast<int32>(Value));
				return true;
			}
			break;
		case Rureal::Interop::EScriptTypeKind::UInt32:
			if (FUInt32Property* Inner = CastField<FUInt32Property>(Property))
			{
				Inner->SetPropertyValue(Data, static_cast<uint32>(Value));
				return true;
			}
			break;
		case Rureal::Interop::EScriptTypeKind::Float:
			if (FFloatProperty* Inner = CastField<FFloatProperty>(Property))
			{
				Inner->SetPropertyValue(Data, static_cast<float>(Value));
				return true;
			}
			break;
		case Rureal::Interop::EScriptTypeKind::Double:
			if (FDoubleProperty* Inner = CastField<FDoubleProperty>(Property))
			{
				Inner->SetPropertyValue(Data, Value);
				return true;
			}
			break;
		case Rureal::Interop::EScriptTypeKind::Bool:
			if (FBoolProperty* Inner = CastField<FBoolProperty>(Property))
			{
				Inner->SetPropertyValue(Data, Value != 0.0);
				return true;
			}
			break;
		case Rureal::Interop::EScriptTypeKind::UInt8:
			if (FByteProperty* Inner = CastField<FByteProperty>(Property))
			{
				Inner->SetPropertyValue(Data, static_cast<uint8>(Value));
				return true;
			}
			break;
		case Rureal::Interop::EScriptTypeKind::Int16:
			if (FInt16Property* Inner = CastField<FInt16Property>(Property))
			{
				Inner->SetPropertyValue(Data, static_cast<int16>(Value));
				return true;
			}
			break;
		case Rureal::Interop::EScriptTypeKind::UInt16:
			if (FUInt16Property* Inner = CastField<FUInt16Property>(Property))
			{
				Inner->SetPropertyValue(Data, static_cast<uint16>(Value));
				return true;
			}
			break;

		case Rureal::Interop::EScriptTypeKind::Int8:
			if (FInt8Property* Inner = CastField<FInt8Property>(Property))
			{
				Inner->SetPropertyValue(Data, static_cast<int8>(Value));
				return true;
			}
			break;
		default:
			break;
		}

		return false;
	}

	bool TryGetValueBits(FProperty* Property, const uint8* Data, uint32 Kind, uint64& OutValue)
	{
		OutValue = 0;
		if (Property == nullptr || Data == nullptr)
		{
			return false;
		}

		if (FOptionalProperty* Optional = CastField<FOptionalProperty>(Property))
		{
			if (!Optional->IsSet(Data))
			{
				return false;
			}

			return TryGetValueBits(Optional->GetValueProperty(), static_cast<const uint8*>(Optional->GetValuePointerForRead(Data)), Kind, OutValue);
		}

		const Rureal::Interop::EScriptTypeKind TypeKind = static_cast<Rureal::Interop::EScriptTypeKind>(Kind);

		if (TypeKind == Rureal::Interop::EScriptTypeKind::Int32
			|| TypeKind == Rureal::Interop::EScriptTypeKind::UInt8
			|| TypeKind == Rureal::Interop::EScriptTypeKind::Enum)
		{
			if (FEnumProperty* EnumProperty = CastField<FEnumProperty>(Property))
			{
				const FNumericProperty* Underlying = EnumProperty->GetUnderlyingProperty();
				if (Underlying != nullptr && Underlying->IsInteger())
				{
					OutValue = IsUnsignedEnumStorage(Underlying) ? Underlying->GetUnsignedIntPropertyValue(Data)
						: static_cast<uint64>(Underlying->GetSignedIntPropertyValue(Data));
					return true;
				}
			}
		}

		switch (TypeKind)
		{
		case Rureal::Interop::EScriptTypeKind::Int32:
			if (FIntProperty* Inner = CastField<FIntProperty>(Property))
			{
				OutValue = static_cast<uint64>(static_cast<int64>(Inner->GetPropertyValue(Data)));
				return true;
			}
			break;
		case Rureal::Interop::EScriptTypeKind::UInt32:
			if (FUInt32Property* Inner = CastField<FUInt32Property>(Property))
			{
				OutValue = static_cast<uint64>(Inner->GetPropertyValue(Data));
				return true;
			}
			break;
		case Rureal::Interop::EScriptTypeKind::Bool:
			if (FBoolProperty* Inner = CastField<FBoolProperty>(Property))
			{
				OutValue = Inner->GetPropertyValue(Data) ? 1u : 0u;
				return true;
			}
			break;
		case Rureal::Interop::EScriptTypeKind::UInt8:
			if (FByteProperty* Inner = CastField<FByteProperty>(Property))
			{
				OutValue = static_cast<uint64>(Inner->GetPropertyValue(Data));
				return true;
			}
			break;
		case Rureal::Interop::EScriptTypeKind::Int16:
			if (FInt16Property* Inner = CastField<FInt16Property>(Property))
			{
				OutValue = static_cast<uint64>(static_cast<int64>(Inner->GetPropertyValue(Data)));
				return true;
			}
			break;
		case Rureal::Interop::EScriptTypeKind::UInt16:
			if (FUInt16Property* Inner = CastField<FUInt16Property>(Property))
			{
				OutValue = static_cast<uint64>(Inner->GetPropertyValue(Data));
				return true;
			}
			break;
		case Rureal::Interop::EScriptTypeKind::Int64:
			if (FInt64Property* Inner = CastField<FInt64Property>(Property))
			{
				OutValue = static_cast<uint64>(Inner->GetPropertyValue(Data));
				return true;
			}
			break;
		case Rureal::Interop::EScriptTypeKind::UInt64:
			if (FUInt64Property* Inner = CastField<FUInt64Property>(Property))
			{
				OutValue = Inner->GetPropertyValue(Data);
				return true;
			}
			break;
		case Rureal::Interop::EScriptTypeKind::Int8:
			if (FInt8Property* Inner = CastField<FInt8Property>(Property))
			{
				OutValue = static_cast<uint64>(static_cast<int64>(Inner->GetPropertyValue(Data)));
				return true;
			}
			break;
		case Rureal::Interop::EScriptTypeKind::Enum:
			if (FEnumProperty* EnumProperty = CastField<FEnumProperty>(Property))
			{
				const FNumericProperty* Underlying = EnumProperty->GetUnderlyingProperty();
				if (Underlying != nullptr && Underlying->IsInteger())
				{
					OutValue = IsUnsignedEnumStorage(Underlying) ? Underlying->GetUnsignedIntPropertyValue(Data)
						: static_cast<uint64>(Underlying->GetSignedIntPropertyValue(Data));
					return true;
				}
			}
			if (FByteProperty* ByteProperty = CastField<FByteProperty>(Property))
			{
				OutValue = static_cast<uint64>(ByteProperty->GetPropertyValue(Data));
				return true;
			}
			break;
		default:
			break;
		}

		return false;
	}

	uint64 GetValueBits(FProperty* Property, uint8* Data, uint32 Kind)
	{
		uint64 Value = 0;
		return TryGetValueBits(Property, Data, Kind, Value) ? Value : 0;
	}

	bool SetValueBits(FProperty* Property, uint8* Data, uint32 Kind, uint64 Value)
	{
		if (Property == nullptr || Data == nullptr)
		{
			return false;
		}

		const EKind TypeKind = static_cast<EKind>(Kind);
		if (TypeKind == EKind::Enum || IsEnumSlot(GetNumericLeaf(Property)))
		{
			return WriteEnumBits(Property, Data, TypeKind, Value);
		}

		if (FOptionalProperty* Optional = CastField<FOptionalProperty>(Property))
		{
			return WriteOptionalValue(Optional, Data, [Kind, Value](FProperty* Inner, uint8* InnerData)
			{
				return SetValueBits(Inner, InnerData, Kind, Value);
			});
		}

		switch (TypeKind)
		{
		case Rureal::Interop::EScriptTypeKind::Int32:
			if (FIntProperty* Inner = CastField<FIntProperty>(Property))
			{
				Inner->SetPropertyValue(Data, static_cast<int32>(Value));
				return true;
			}
			break;
		case Rureal::Interop::EScriptTypeKind::UInt32:
			if (FUInt32Property* Inner = CastField<FUInt32Property>(Property))
			{
				Inner->SetPropertyValue(Data, static_cast<uint32>(Value));
				return true;
			}
			break;
		case Rureal::Interop::EScriptTypeKind::Bool:
			if (FBoolProperty* Inner = CastField<FBoolProperty>(Property))
			{
				Inner->SetPropertyValue(Data, Value != 0);
				return true;
			}
			break;
		case Rureal::Interop::EScriptTypeKind::UInt8:
			if (FByteProperty* Inner = CastField<FByteProperty>(Property))
			{
				Inner->SetPropertyValue(Data, static_cast<uint8>(Value));
				return true;
			}
			break;
		case Rureal::Interop::EScriptTypeKind::Int16:
			if (FInt16Property* Inner = CastField<FInt16Property>(Property))
			{
				Inner->SetPropertyValue(Data, static_cast<int16>(Value));
				return true;
			}
			break;
		case Rureal::Interop::EScriptTypeKind::UInt16:
			if (FUInt16Property* Inner = CastField<FUInt16Property>(Property))
			{
				Inner->SetPropertyValue(Data, static_cast<uint16>(Value));
				return true;
			}
			break;
		case Rureal::Interop::EScriptTypeKind::Int64:
			if (FInt64Property* Inner = CastField<FInt64Property>(Property))
			{
				Inner->SetPropertyValue(Data, static_cast<int64>(Value));
				return true;
			}
			break;
		case Rureal::Interop::EScriptTypeKind::UInt64:
			if (FUInt64Property* Inner = CastField<FUInt64Property>(Property))
			{
				Inner->SetPropertyValue(Data, Value);
				return true;
			}
			break;
		case Rureal::Interop::EScriptTypeKind::Int8:
			if (FInt8Property* Inner = CastField<FInt8Property>(Property))
			{
				Inner->SetPropertyValue(Data, static_cast<int8>(Value));
				return true;
			}
			break;
		default:
			break;
		}

		return false;
	}

	namespace
	{
		constexpr ANSICHAR TextWirePrefix[] = "\x1F" "RFT2" "\x1F";
		constexpr int32 TextWirePrefixSize = UE_ARRAY_COUNT(TextWirePrefix) - 1;
		constexpr int32 TextWireLengthWidth = 8;
		constexpr int32 TextWireMaxBytes = MAX_int32 - 1; // Leave room for the terminator.

		struct FTextWireField
		{
			const ANSICHAR* Data;
			int32 Size;
		};

		bool TakeTextWireField(const ANSICHAR*& Cursor, int32& Remaining, FTextWireField& Out)
		{
			if (Remaining < TextWireLengthWidth)
			{
				return false;
			}

			uint32 Size = 0;
			for (int32 Index = 0; Index < TextWireLengthWidth; ++Index)
			{
				const ANSICHAR Digit = Cursor[Index];
				if (Digit >= '0' && Digit <= '9')
				{
					Size = (Size << 4) | static_cast<uint32>(Digit - '0');
				}
				else if (Digit >= 'a' && Digit <= 'f')
				{
					Size = (Size << 4) | static_cast<uint32>(Digit - 'a' + 10);
				}
				else
				{
					return false;
				}
			}

			Cursor += TextWireLengthWidth;
			Remaining -= TextWireLengthWidth;
			if (Size > static_cast<uint32>(Remaining))
			{
				return false;
			}
			Out = {Cursor, static_cast<int32>(Size)};
			Cursor += Out.Size;
			Remaining -= Out.Size;
			return true;
		}

		// Validate RFC 3629 before UE conversion, which may replace malformed input.
		bool IsValidTextWireUtf8(const FTextWireField& Field)
		{
			const uint8* Cursor = reinterpret_cast<const uint8*>(Field.Data);
			const uint8* End = Cursor + Field.Size;
			while (Cursor != End)
			{
				const uint8 Lead = *Cursor++;
				if (Lead < 0x80)
				{
					continue;
				}
				if (Lead < 0xC2 || Lead > 0xF4)
				{
					return false;
				}
				const int32 TailSize = Lead < 0xE0 ? 1 : (Lead < 0xF0 ? 2 : 3);
				if (End - Cursor < TailSize)
				{
					return false;
				}
				const uint8 First = *Cursor;
				// Exclude overlong encodings, UTF-16 surrogates, and values above U+10FFFF.
				if ((Lead == 0xE0 && First < 0xA0) || (Lead == 0xF0 && First < 0x90)
					|| (Lead == 0xED && First > 0x9F) || (Lead == 0xF4 && First > 0x8F))
				{
					return false;
				}
				for (int32 Index = 0; Index < TailSize; ++Index)
				{
					if ((*Cursor++ & 0xC0) != 0x80)
					{
						return false;
					}
				}
			}
			return true;
		}

		FString DecodeTextWireField(const FTextWireField& Field)
		{
			if (Field.Size == 0)
			{
				return FString();
			}
			const auto Wide = StringCast<TCHAR>(reinterpret_cast<const UTF8CHAR*>(Field.Data), Field.Size);
			return FString(Wide.Length(), Wide.Get());
		}

		FTextProperty* FindTextValueProperty(FProperty* Property)
		{
			while (FOptionalProperty* Optional = CastField<FOptionalProperty>(Property))
			{
				Property = Optional->GetValueProperty();
			}
			return CastField<FTextProperty>(Property);
		}
	}

	int32 CopyTextWire(const FText& Text, ANSICHAR* Out, int32 Capacity)
	{
		const FString Display = Text.ToString();
		const TOptional<FString> Namespace = FTextInspector::GetNamespace(Text);
		const TOptional<FString> Key = FTextInspector::GetKey(Text);
		const FString* Source = FTextInspector::GetSourceString(Text);
		const FString Empty;
		const FString* Fields[] = {
			Namespace.IsSet() ? &Namespace.GetValue() : &Empty,
			Key.IsSet() ? &Key.GetValue() : &Empty,
			Source != nullptr ? Source : &Display,
			&Display,
		};

		TArray<ANSICHAR> Wire;
		Wire.Append(TextWirePrefix, TextWirePrefixSize);
		for (const FString* Field : Fields)
		{
			const FTCHARToUTF8 Utf8(**Field, Field->Len());
			const int32 Size = Utf8.Length();
			if (Size > TextWireMaxBytes - Wire.Num() - TextWireLengthWidth
				|| (Size > 0 && std::memchr(Utf8.Get(), 0, Size) != nullptr))
			{
				return -1;
			}
			ANSICHAR Header[TextWireLengthWidth];
			for (int32 Index = 0; Index < TextWireLengthWidth; ++Index)
			{
				Header[Index] = "0123456789abcdef"[(static_cast<uint32>(Size) >> (4 * (TextWireLengthWidth - 1 - Index))) & 0xf];
			}
			Wire.Append(Header, TextWireLengthWidth);
			if (Size > 0)
			{
				Wire.Append(reinterpret_cast<const ANSICHAR*>(Utf8.Get()), Size);
			}
		}
		if (Out != nullptr && Capacity > Wire.Num())
		{
			FMemory::Memcpy(Out, Wire.GetData(), Wire.Num());
			Out[Wire.Num()] = '\0';
		}
		return Wire.Num();
	}

	bool TryDecodeTextWire(const ANSICHAR* Wire, FText& Out)
	{
		if (Wire == nullptr)
		{
			return false;
		}
		const size_t Size = std::strlen(Wire);
		if (Size < TextWirePrefixSize || Size > TextWireMaxBytes
			|| FMemory::Memcmp(Wire, TextWirePrefix, TextWirePrefixSize) != 0)
		{
			return false;
		}

		const ANSICHAR* Cursor = Wire + TextWirePrefixSize;
		int32 Remaining = static_cast<int32>(Size) - TextWirePrefixSize;
		FTextWireField Fields[4];
		for (FTextWireField& Field : Fields)
		{
			if (!TakeTextWireField(Cursor, Remaining, Field))
			{
				return false;
			}
		}
		if (Remaining != 0)
		{
			return false;
		}

		for (const FTextWireField& Field : Fields)
		{
			if (!IsValidTextWireUtf8(Field))
			{
				return false;
			}
		}
		const FString Namespace = DecodeTextWireField(Fields[0]);
		const FString Key = DecodeTextWireField(Fields[1]);
		const FString Source = DecodeTextWireField(Fields[2]);
		const FString Display = DecodeTextWireField(Fields[3]);
		Out = Namespace.IsEmpty() && Key.IsEmpty()
			? FText::FromString(Display)
			: FText::AsLocalizable_Advanced(FTextKey(Namespace), FTextKey(Key), Source);
		return true;
	}

	int32 GetValueString(FProperty* Property, uint8* Data, ANSICHAR* Out, int32 Capacity)
	{
		if (Property == nullptr || Data == nullptr)
		{
			return -1;
		}

		if (FOptionalProperty* Optional = CastField<FOptionalProperty>(Property))
		{
			if (!Optional->IsSet(Data))
			{
				return 0;
			}

			Data = const_cast<uint8*>(static_cast<const uint8*>(Optional->GetValuePointerForRead(Data)));
			return GetValueString(Optional->GetValueProperty(), Data, Out, Capacity);
		}

		if (FStrProperty* StringProperty = CastField<FStrProperty>(Property))
		{
			return WriteUtf8(StringProperty->GetPropertyValue(Data), Out, Capacity);
		}
		if (FNameProperty* NameProperty = CastField<FNameProperty>(Property))
		{
			return WriteUtf8(NameProperty->GetPropertyValue(Data).ToString(), Out, Capacity);
		}
		if (FTextProperty* TextProperty = CastField<FTextProperty>(Property))
		{
			return CopyTextWire(TextProperty->GetPropertyValue(Data), Out, Capacity);
		}
		if (FUtf8StrProperty* Utf8Property = CastField<FUtf8StrProperty>(Property))
		{
			const FString Value(UTF8_TO_TCHAR(Utf8Property->GetPropertyValue(Data).GetCharArray().GetData()));
			return WriteUtf8(Value, Out, Capacity);
		}
		if (FFieldPathProperty* FieldPathProperty = CastField<FFieldPathProperty>(Property))
		{
			return WriteUtf8(FieldPathProperty->GetPropertyValue(Data).ToString(), Out, Capacity);
		}
		if (FSoftObjectProperty* SoftProperty = CastField<FSoftObjectProperty>(Property))
		{
			return WriteUtf8(SoftProperty->GetPropertyValue(Data).ToString(), Out, Capacity);
		}

		return -1;
	}

	bool IsOptionalTextProperty(FProperty* Property)
	{
		return CastField<FOptionalProperty>(Property) != nullptr && FindTextValueProperty(Property) != nullptr;
	}

	bool SetValueString(FProperty* Property, uint8* Data, const ANSICHAR* Value)
	{
		if (Property == nullptr || Data == nullptr || Value == nullptr)
		{
			return false;
		}

		if (FindTextValueProperty(Property) != nullptr)
		{
			FText Text;
			if (!TryDecodeTextWire(Value, Text))
			{
				return false;
			}
			return SetDecodedTextValue(Property, Data, Text);
		}

		if (FOptionalProperty* Optional = CastField<FOptionalProperty>(Property))
		{
			void* Pending = Optional->AllocateAndInitializeValue();
			uint8* Inner = static_cast<uint8*>(Optional->MarkSetAndGetInitializedValuePointerToReplace(Pending));
			const bool bApplied = SetValueString(Optional->GetValueProperty(), Inner, Value);
			if (bApplied)
			{
				Optional->CopyCompleteValue(Data, Pending);
			}
			Optional->DestroyAndFreeValue(Pending);
			return bApplied;
		}

		if (FStrProperty* StringProperty = CastField<FStrProperty>(Property))
		{
			StringProperty->SetPropertyValue(Data, FString(UTF8_TO_TCHAR(Value)));
			return true;
		}
		if (FNameProperty* NameProperty = CastField<FNameProperty>(Property))
		{
			NameProperty->SetPropertyValue(Data, FName(UTF8_TO_TCHAR(Value)));
			return true;
		}

		if (FUtf8StrProperty* Utf8Property = CastField<FUtf8StrProperty>(Property))
		{
			Utf8Property->SetPropertyValue(Data, FUtf8String(reinterpret_cast<const UTF8CHAR*>(Value)));
			return true;
		}
		if (FFieldPathProperty* FieldPathProperty = CastField<FFieldPathProperty>(Property))
		{
			FFieldPath Path;
			Path.Generate(*FString(UTF8_TO_TCHAR(Value)));
			FieldPathProperty->SetPropertyValue(Data, Path);
			return true;
		}
		if (FSoftObjectProperty* SoftProperty = CastField<FSoftObjectProperty>(Property))
		{
			SoftProperty->SetPropertyValue(Data, FSoftObjectPtr(FSoftObjectPath(FString(UTF8_TO_TCHAR(Value)))));
			return true;
		}

		return false;
	}

	UObject* GetObjectFromValue(FProperty* Property, uint8* Data)
	{
		if (Property == nullptr || Data == nullptr)
		{
			return nullptr;
		}

		if (FOptionalProperty* Optional = CastField<FOptionalProperty>(Property))
		{
			if (!Optional->IsSet(Data))
			{
				return nullptr;
			}

			Data = const_cast<uint8*>(static_cast<const uint8*>(Optional->GetValuePointerForRead(Data)));
			return GetObjectFromValue(Optional->GetValueProperty(), Data);
		}

		if (FObjectPropertyBase* ObjectProperty = CastField<FObjectPropertyBase>(Property))
		{
			return ObjectProperty->GetObjectPropertyValue(Data);
		}

		if (FInterfaceProperty* InterfaceProperty = CastField<FInterfaceProperty>(Property))
		{
			return InterfaceProperty->GetPropertyValue(Data).GetObject();
		}

		return nullptr;
	}

	bool SetObjectOnValue(FProperty* Property, uint8* Data, UObject* Value)
	{
		if (Property == nullptr || Data == nullptr)
		{
			return false;
		}

		if (FOptionalProperty* Optional = CastField<FOptionalProperty>(Property))
		{
			void* Pending = Optional->AllocateAndInitializeValue();
			uint8* Inner = static_cast<uint8*>(Optional->MarkSetAndGetInitializedValuePointerToReplace(Pending));
			const bool bApplied = SetObjectOnValue(Optional->GetValueProperty(), Inner, Value);
			if (bApplied)
			{
				Optional->CopyCompleteValue(Data, Pending);
			}
			Optional->DestroyAndFreeValue(Pending);
			return bApplied;
		}

		if ((Value == nullptr && Property->HasAnyPropertyFlags(CPF_NonNullable))
			|| CastField<FSoftObjectProperty>(Property) != nullptr)
		{
			return false;
		}

		if (FObjectPropertyBase* ObjectProperty = CastField<FObjectPropertyBase>(Property))
		{
			if (Value != nullptr && (ObjectProperty->PropertyClass == nullptr || !Value->IsA(ObjectProperty->PropertyClass)))
			{
				return false;
			}
			if (const FClassProperty* ClassProperty = CastField<FClassProperty>(Property); ClassProperty != nullptr && Value != nullptr)
			{
				const UClass* Class = Cast<UClass>(Value);
				if (Class == nullptr || ClassProperty->MetaClass == nullptr || !Class->IsChildOf(ClassProperty->MetaClass))
				{
					return false;
				}
			}
			ObjectProperty->SetObjectPropertyValue(Data, Value);
			return true;
		}

		if (FInterfaceProperty* InterfaceProperty = CastField<FInterfaceProperty>(Property))
		{
			FScriptInterface Interface;
			Interface.SetObject(Value);

			UClass* InterfaceClass = InterfaceProperty->InterfaceClass;
			if (Value != nullptr && (InterfaceClass == nullptr || !Value->GetClass()->ImplementsInterface(InterfaceClass)))
			{
				return false;
			}
			if (Value != nullptr)
			{
				Interface.SetInterface(Value->GetInterfaceAddress(InterfaceClass));
			}

			InterfaceProperty->SetPropertyValue(Data, Interface);
			return true;
		}

		return false;
	}

	bool SetObjectIdOnValue(FProperty* Property, uint8* Data, uint64 ObjectId)
	{
		UObject* Value = ObjectId != 0 ? ResolveObject(ObjectId) : nullptr;
		return (ObjectId == 0 || Value != nullptr) && SetObjectOnValue(Property, Data, Value);
	}

	bool ApplyScriptValue(FProperty* Property, uint8* Data, const Rureal::Interop::FRsScriptValue& Value)
	{
		if (Property == nullptr || Data == nullptr)
		{
			return false;
		}

		if (Value.Kind == static_cast<uint32>(Rureal::Interop::EScriptTypeKind::Text))
		{
			return FindTextValueProperty(Property) != nullptr && SetValueString(Property, Data, Value.String);
		}

		const EKind Kind = static_cast<EKind>(Value.Kind);
		if (Kind == EKind::Enum || (Kind != EKind::Optional && IsEnumSlot(GetNumericLeaf(Property))))
		{
			return SetValueBits(Property, Data, Value.Kind, Value.Bits);
		}

		if (FOptionalProperty* Optional = CastField<FOptionalProperty>(Property))
		{
			if (Value.Kind == static_cast<uint32>(Rureal::Interop::EScriptTypeKind::Optional))
			{
				Optional->MarkUnset(Data);
				return true;
			}
			if (FindTextValueProperty(Optional) != nullptr)
			{
				return false;
			}

			return WriteOptionalValue(Optional, Data, [&Value](FProperty* Inner, uint8* InnerData)
			{
				return ApplyScriptValue(Inner, InnerData, Value);
			});
		}

		switch (static_cast<Rureal::Interop::EScriptTypeKind>(Value.Kind))
		{
		case Rureal::Interop::EScriptTypeKind::Int32:
			if (FIntProperty* Inner = CastField<FIntProperty>(Property))
			{
				Inner->SetPropertyValue(Data, static_cast<int32>(Value.Bits));
				return true;
			}
			break;
		case Rureal::Interop::EScriptTypeKind::UInt32:
			if (FUInt32Property* Inner = CastField<FUInt32Property>(Property))
			{
				Inner->SetPropertyValue(Data, static_cast<uint32>(Value.Bits));
				return true;
			}
			break;
		case Rureal::Interop::EScriptTypeKind::Float:
			if (FFloatProperty* Inner = CastField<FFloatProperty>(Property))
			{
				Inner->SetPropertyValue(Data, static_cast<float>(Value.Number));
				return true;
			}
			break;
		case Rureal::Interop::EScriptTypeKind::Double:
			if (FDoubleProperty* Inner = CastField<FDoubleProperty>(Property))
			{
				Inner->SetPropertyValue(Data, Value.Number);
				return true;
			}
			break;
		case Rureal::Interop::EScriptTypeKind::Bool:
			if (FBoolProperty* Inner = CastField<FBoolProperty>(Property))
			{
				Inner->SetPropertyValue(Data, Value.Bits != 0);
				return true;
			}
			break;
		case Rureal::Interop::EScriptTypeKind::UInt8:
			if (FByteProperty* Inner = CastField<FByteProperty>(Property))
			{
				Inner->SetPropertyValue(Data, static_cast<uint8>(Value.Bits));
				return true;
			}
			break;
		case Rureal::Interop::EScriptTypeKind::Int16:
			if (FInt16Property* Inner = CastField<FInt16Property>(Property))
			{
				Inner->SetPropertyValue(Data, static_cast<int16>(Value.Bits));
				return true;
			}
			break;
		case Rureal::Interop::EScriptTypeKind::UInt16:
			if (FUInt16Property* Inner = CastField<FUInt16Property>(Property))
			{
				Inner->SetPropertyValue(Data, static_cast<uint16>(Value.Bits));
				return true;
			}
			break;
		case Rureal::Interop::EScriptTypeKind::Int64:
			if (FInt64Property* Inner = CastField<FInt64Property>(Property))
			{
				Inner->SetPropertyValue(Data, static_cast<int64>(Value.Bits));
				return true;
			}
			break;
		case Rureal::Interop::EScriptTypeKind::UInt64:
			if (FUInt64Property* Inner = CastField<FUInt64Property>(Property))
			{
				Inner->SetPropertyValue(Data, Value.Bits);
				return true;
			}
			break;
		case Rureal::Interop::EScriptTypeKind::Int8:
			if (FInt8Property* Inner = CastField<FInt8Property>(Property))
			{
				Inner->SetPropertyValue(Data, static_cast<int8>(Value.Bits));
				return true;
			}
			break;
		case Rureal::Interop::EScriptTypeKind::String:
			if (FStrProperty* Inner = CastField<FStrProperty>(Property); Inner != nullptr && Value.String != nullptr)
			{
				Inner->SetPropertyValue(Data, FString(UTF8_TO_TCHAR(Value.String)));
				return true;
			}
			break;
		case Rureal::Interop::EScriptTypeKind::Utf8String:
			if (FUtf8StrProperty* Inner = CastField<FUtf8StrProperty>(Property); Inner != nullptr && Value.String != nullptr)
			{
				Inner->SetPropertyValue(Data, FUtf8String(reinterpret_cast<const UTF8CHAR*>(Value.String)));
				return true;
			}
			break;
		case Rureal::Interop::EScriptTypeKind::Name:
			if (FNameProperty* Inner = CastField<FNameProperty>(Property); Inner != nullptr && Value.String != nullptr)
			{
				Inner->SetPropertyValue(Data, FName(UTF8_TO_TCHAR(Value.String)));
				return true;
			}
			break;

		case Rureal::Interop::EScriptTypeKind::SoftObject:
		case Rureal::Interop::EScriptTypeKind::SoftClass:
			if (FSoftObjectProperty* Inner = CastField<FSoftObjectProperty>(Property); Inner != nullptr && Value.String != nullptr)
			{
				Inner->SetPropertyValue(Data, FSoftObjectPtr(FSoftObjectPath(FString(UTF8_TO_TCHAR(Value.String)))));
				return true;
			}
			break;
		case Rureal::Interop::EScriptTypeKind::Object:
			if (CastField<FObjectPropertyBase>(Property) != nullptr)
			{
				return SetObjectIdOnValue(Property, Data, Value.Object);
			}
			break;
		case Rureal::Interop::EScriptTypeKind::Interface:
			if (CastField<FInterfaceProperty>(Property) != nullptr)
			{
				return SetObjectIdOnValue(Property, Data, Value.Object);
			}
			break;
		case Rureal::Interop::EScriptTypeKind::Class:
			if (CastField<FClassProperty>(Property) != nullptr)
			{
				return SetObjectIdOnValue(Property, Data, Value.Object);
			}
			break;
		default:
			break;
		}

		return false;
	}

	bool ApplyScriptValue(FProperty* Property, uint8* Data, const Rureal::Interop::FRsScriptValue* Value)
	{
		if (Property == nullptr || Data == nullptr || Value == nullptr)
		{
			return false;
		}

		if (Value->Kind == static_cast<uint32>(Rureal::Interop::EScriptTypeKind::Text))
		{
			return FindTextValueProperty(Property) != nullptr && SetValueString(Property, Data, Value->String);
		}

		const EKind Kind = static_cast<EKind>(Value->Kind);
		if (Kind == EKind::Enum || (Kind != EKind::Optional && IsEnumSlot(GetNumericLeaf(Property))))
		{
			return SetValueBits(Property, Data, Value->Kind, Value->Bits);
		}

		if (FOptionalProperty* Optional = CastField<FOptionalProperty>(Property))
		{
			if (Value->Kind == static_cast<uint32>(Rureal::Interop::EScriptTypeKind::Optional))
			{
				Optional->MarkUnset(Data);
				return true;
			}
			if (FindTextValueProperty(Optional) != nullptr)
			{
				// This overload also accepts these string kinds for a bare FText slot.
				return (Value->Kind == static_cast<uint32>(Rureal::Interop::EScriptTypeKind::String)
					|| Value->Kind == static_cast<uint32>(Rureal::Interop::EScriptTypeKind::Utf8String))
					&& SetValueString(Property, Data, Value->String);
			}

			return WriteOptionalValue(Optional, Data, [Value](FProperty* Inner, uint8* InnerData)
			{
				return ApplyScriptValue(Inner, InnerData, Value);
			});
		}

		switch (static_cast<Rureal::Interop::EScriptTypeKind>(Value->Kind))
		{
		case Rureal::Interop::EScriptTypeKind::String:
			return SetValueString(Property, Data, Value->String);
		case Rureal::Interop::EScriptTypeKind::Utf8String:
			return SetValueString(Property, Data, Value->String);
		case Rureal::Interop::EScriptTypeKind::Name:
			if (FNameProperty* NameProperty = CastField<FNameProperty>(Property); NameProperty != nullptr && Value->String != nullptr)
			{
				NameProperty->SetPropertyValue(Data, FName(UTF8_TO_TCHAR(Value->String)));
				return true;
			}
			return false;

		case Rureal::Interop::EScriptTypeKind::SoftObject:
		case Rureal::Interop::EScriptTypeKind::SoftClass:
			if (FSoftObjectProperty* SoftProperty = CastField<FSoftObjectProperty>(Property); SoftProperty != nullptr && Value->String != nullptr)
			{
				SoftProperty->SetPropertyValue(Data, FSoftObjectPtr(FSoftObjectPath(FString(UTF8_TO_TCHAR(Value->String)))));
				return true;
			}
			return false;
		case Rureal::Interop::EScriptTypeKind::Object:
		case Rureal::Interop::EScriptTypeKind::Interface:
		case Rureal::Interop::EScriptTypeKind::Class:
			return SetObjectIdOnValue(Property, Data, Value->Object);
		case Rureal::Interop::EScriptTypeKind::Int32:
		case Rureal::Interop::EScriptTypeKind::UInt32:
		case Rureal::Interop::EScriptTypeKind::Bool:
		case Rureal::Interop::EScriptTypeKind::UInt8:
		case Rureal::Interop::EScriptTypeKind::Int16:
		case Rureal::Interop::EScriptTypeKind::UInt16:
		case Rureal::Interop::EScriptTypeKind::Int64:
		case Rureal::Interop::EScriptTypeKind::UInt64:
		case Rureal::Interop::EScriptTypeKind::Int8:
			return SetValueBits(Property, Data, Value->Kind, Value->Bits);
		default:
			return SetValueNumber(Property, Data, Value->Kind, Value->Number);
		}
	}

	bool FillScriptValue(FProperty* Property, uint8* Data, Rureal::Interop::FRsScriptValue* Out)
	{
		if (Property == nullptr || Data == nullptr || Out == nullptr)
		{
			return false;
		}

		using Rureal::Interop::EScriptTypeKind;
		EScriptTypeKind Kind;
		if (CastField<FSoftObjectProperty>(Property) == nullptr
			&& CastField<FClassProperty>(Property) == nullptr
			&& CastField<FObjectPropertyBase>(Property) != nullptr)
		{
			// Weak and lazy object properties share the object wire kind; the host
			// resolves the value through the concrete property.
			Kind = EScriptTypeKind::Object;
		}
		else if (CastField<FInterfaceProperty>(Property) != nullptr)
		{
			Kind = EScriptTypeKind::Interface;
		}
		else if (CastField<FIntProperty>(Property) != nullptr)
		{
			Kind = EScriptTypeKind::Int32;
		}
		else if (CastField<FUInt32Property>(Property) != nullptr)
		{
			Kind = EScriptTypeKind::UInt32;
		}
		else if (CastField<FInt64Property>(Property) != nullptr)
		{
			Kind = EScriptTypeKind::Int64;
		}
		else if (CastField<FUInt64Property>(Property) != nullptr)
		{
			Kind = EScriptTypeKind::UInt64;
		}
		else if (CastField<FInt16Property>(Property) != nullptr)
		{
			Kind = EScriptTypeKind::Int16;
		}
		else if (CastField<FUInt16Property>(Property) != nullptr)
		{
			Kind = EScriptTypeKind::UInt16;
		}
		else if (CastField<FInt8Property>(Property) != nullptr)
		{
			Kind = EScriptTypeKind::Int8;
		}
		else if (CastField<FEnumProperty>(Property) != nullptr)
		{
			Kind = EScriptTypeKind::Enum;
		}
		else if (CastField<FFloatProperty>(Property) != nullptr)
		{
			Kind = EScriptTypeKind::Float;
		}
		else if (CastField<FDoubleProperty>(Property) != nullptr)
		{
			Kind = EScriptTypeKind::Double;
		}
		else if (CastField<FBoolProperty>(Property) != nullptr)
		{
			Kind = EScriptTypeKind::Bool;
		}
		else if (const FByteProperty* Byte = CastField<FByteProperty>(Property); Byte != nullptr)
		{
			Kind = Byte->Enum != nullptr ? EScriptTypeKind::Enum : EScriptTypeKind::UInt8;
		}
		else
		{
			return false;
		}

		Rureal::Interop::FRsScriptValue Result;
		Result.Kind = static_cast<uint32>(Kind);
		if (Kind == EScriptTypeKind::Object || Kind == EScriptTypeKind::Interface)
		{
			UObject* Object = GetObjectFromValue(Property, Data);
			Result.Object = Object != nullptr ? Rureal::Interop::MakeObjectId(Object) : 0;
		}
		else if (Kind == EScriptTypeKind::Int32
			|| Kind == EScriptTypeKind::UInt32
			|| Kind == EScriptTypeKind::Int64
			|| Kind == EScriptTypeKind::UInt64
			|| Kind == EScriptTypeKind::Int16
			|| Kind == EScriptTypeKind::UInt16
			|| Kind == EScriptTypeKind::Int8
			|| Kind == EScriptTypeKind::UInt8
			|| Kind == EScriptTypeKind::Bool
			|| Kind == EScriptTypeKind::Enum)
		{
			Result.Bits = GetValueBits(Property, Data, Result.Kind);
		}
		else
		{
			Result.Number = GetValueNumber(Property, Data, Result.Kind);
		}
		*Out = Result;
		return true;
	}

#if WITH_DEV_AUTOMATION_TESTS
	IMPLEMENT_SIMPLE_AUTOMATION_TEST(FRsOptionalWriteTransactionTest, "Rureal.Interop.OptionalWriteTransaction",
		EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

	bool FRsOptionalWriteTransactionTest::RunTest(const FString& Parameters)
	{
		UFunction* Fixture = NewObject<UFunction>(GetTransientPackage());
		auto* Optional = new FOptionalProperty(Fixture, TEXT("Optional"));
		auto* Inner = new FIntProperty(Optional, NAME_None);
		Optional->SetValueProperty(Inner);
		Fixture->AddCppProperty(Optional);
		Fixture->StaticLink(true);

		uint8* Data = static_cast<uint8*>(Optional->AllocateAndInitializeValue());
		TestFalse(TEXT("Optional starts unset"), Optional->IsSet(Data));

		TestFalse(TEXT("Rejected leaf write leaves unset storage unset"),
			WriteOptionalValue(Optional, Data, [](FProperty*, uint8*) { return false; }));
		TestFalse(TEXT("Rejected write did not publish Some"), Optional->IsSet(Data));

		TestTrue(TEXT("Commit an initial value"),
			WriteOptionalValue(Optional, Data, [](FProperty* Property, uint8* PropertyData)
			{
				static_cast<FIntProperty*>(Property)->SetPropertyValue(PropertyData, 7);
				return true;
			}));
		TestTrue(TEXT("Committed Optional is set"), Optional->IsSet(Data));
		TestEqual(TEXT("Committed payload"), Inner->GetPropertyValue(Optional->GetValuePointerForRead(Data)), 7);

		TestFalse(TEXT("Rejected replacement is not committed"),
			WriteOptionalValue(Optional, Data, [](FProperty* Property, uint8* PropertyData)
			{
				static_cast<FIntProperty*>(Property)->SetPropertyValue(PropertyData, 9);
				return false;
			}));
		TestTrue(TEXT("Rejected replacement keeps Some"), Optional->IsSet(Data));
		TestEqual(TEXT("Rejected replacement preserves the old payload"),
			Inner->GetPropertyValue(Optional->GetValuePointerForRead(Data)), 7);

		Optional->MarkUnset(Data);
		TestFalse(TEXT("Wrong leaf kind leaves unset storage unset"),
			SetValueBits(Optional, Data, static_cast<uint32>(Rureal::Interop::EScriptTypeKind::String), 1));
		TestFalse(TEXT("Wrong leaf kind did not publish Some"), Optional->IsSet(Data));
		Optional->DestroyAndFreeValue(Data);
		return true;
	}
#endif
}

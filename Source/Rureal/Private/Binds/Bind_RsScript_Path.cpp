#include "Binds/RsScriptAccess.h"
#include "Runtime/RsObjectId.h"
#include "RsKeyedBinding.h"
#include "Types/RsValueCodecBuilder.h"

#include "Internal/RsRuntimeAccess.h"
#include "Internal/RsRuntimeInternal.h"
#include "Rureal.h"
#include "Runtime/RsRuntimeHost.h"

#include "Misc/ScopeExit.h"
#include "UObject/Class.h"
#include "UObject/EnumProperty.h"
#include "UObject/GarbageCollection.h"
#include "UObject/Object.h"
#include "UObject/ObjectMacros.h"
#include "UObject/PropertyOptional.h"
#include "UObject/TextProperty.h"
#include "UObject/UnrealType.h"
#include "UObject/UObjectGlobals.h"
#include "UObject/Utf8StrProperty.h"

#if WITH_DEV_AUTOMATION_TESTS
#include "Math/Color.h"
#include "Misc/AutomationTest.h"
#include "UObject/Package.h"
#endif

DECLARE_RUREAL_BINDER_CONTINUATION(Bind_RsScript)
{
using namespace Rureal::Script;
namespace ValueCodecNs = Rureal::Interop::ValueCodec;
// Legacy path exports keep their symbols/signatures and delegate to generic value codec primitives.

	namespace
	{
		using Rureal::Interop::EScriptTypeKind;
		using Rureal::Interop::FRsPropertyValueNode;


		constexpr int32 MaxPropertyValueDepth = 32; // The root occupies level 1.
		constexpr EScriptTypeKind UnsupportedReplacementKind{};

		class FStagedReplacementValue
		{
		public:
			explicit FStagedReplacementValue(const FProperty* InProperty)
				: Property(InProperty), Data(static_cast<uint8*>(Property->AllocateAndInitializeValue()))
			{}

			~FStagedReplacementValue() { Property->DestroyAndFreeValue(Data); }
			FStagedReplacementValue(const FStagedReplacementValue&) = delete;
			FStagedReplacementValue& operator=(const FStagedReplacementValue&) = delete;

			uint8* Get() const { return Data; }

		private:
			const FProperty* Property;
			uint8* Data;
		};

		/**
		 * Stages a complete Optional payload and copies it back only after the mutation
		 * succeeds, so resolution and failed conversions never publish Some.
		 */
		template <typename FMutation>
		bool MutatePathValue(FProperty* Property, uint8* Data, FMutation Mutation)
		{
			if (Property == nullptr || Data == nullptr)
			{
				return false;
			}

			FOptionalProperty* Optional = CastField<FOptionalProperty>(Property);
			if (Optional == nullptr)
			{
				return Mutation(Property, Data);
			}

			FProperty* Inner = Optional->GetValueProperty();
			if (Inner == nullptr)
			{
				return false;
			}
			void* Pending = Optional->AllocateAndInitializeValue();
			if (Optional->IsSet(Data))
			{
				Optional->CopyCompleteValue(Pending, Data);
			}
			uint8* PendingValue = static_cast<uint8*>(Optional->MarkSetAndGetInitializedValuePointerToReplace(Pending));
			const bool bApplied = Mutation(Inner, PendingValue);
			if (bApplied)
			{
				Optional->CopyCompleteValue(Data, Pending);
			}
			Optional->DestroyAndFreeValue(Pending);
			return bApplied;
		}

		EScriptTypeKind ClassifyReplacementProperty(const FProperty* Property)
		{
			if (Property == nullptr || Property->ArrayDim != 1 || Property->GetSize() <= 0)
			{
				return UnsupportedReplacementKind;
			}

			// Exact reflected classes, not the conversion/alias rules of incremental writes.
			const FFieldClass* Type = Property->GetClass();
			if (Type == FByteProperty::StaticClass())
			{
				return static_cast<const FByteProperty*>(Property)->Enum != nullptr
					? EScriptTypeKind::Enum : EScriptTypeKind::UInt8;
			}
			if (Type == FEnumProperty::StaticClass())
			{
				const auto* Enum = static_cast<const FEnumProperty*>(Property);
				const FNumericProperty* Underlying = Enum->GetUnderlyingProperty();
				return Enum->GetEnum() != nullptr && Underlying != nullptr && Underlying->ArrayDim == 1 && Underlying->IsInteger()
					? EScriptTypeKind::Enum : UnsupportedReplacementKind;
			}
			if (Type == FStructProperty::StaticClass())
			{
				return static_cast<const FStructProperty*>(Property)->Struct != nullptr
					? EScriptTypeKind::Struct : UnsupportedReplacementKind;
			}
			if (Type == FObjectProperty::StaticClass())
			{
				return static_cast<const FObjectProperty*>(Property)->PropertyClass != nullptr
					? EScriptTypeKind::Object : UnsupportedReplacementKind;
			}
			if (Type == FWeakObjectProperty::StaticClass())
			{
				return static_cast<const FWeakObjectProperty*>(Property)->PropertyClass != nullptr
					? EScriptTypeKind::WeakObject : UnsupportedReplacementKind;
			}
			if (Type == FLazyObjectProperty::StaticClass())
			{
				return static_cast<const FLazyObjectProperty*>(Property)->PropertyClass != nullptr
					? EScriptTypeKind::LazyObject : UnsupportedReplacementKind;
			}
			if (Type == FClassProperty::StaticClass())
			{
				const auto* Class = static_cast<const FClassProperty*>(Property);
				return Class->PropertyClass != nullptr && Class->MetaClass != nullptr
					? EScriptTypeKind::Class : UnsupportedReplacementKind;
			}
			if (Type == FInterfaceProperty::StaticClass())
			{
				return static_cast<const FInterfaceProperty*>(Property)->InterfaceClass != nullptr
					? EScriptTypeKind::Interface : UnsupportedReplacementKind;
			}
			if (Type == FArrayProperty::StaticClass()) return EScriptTypeKind::Array;
			if (Type == FMapProperty::StaticClass()) return EScriptTypeKind::Map;
			if (Type == FSetProperty::StaticClass()) return EScriptTypeKind::Set;
			if (Type == FOptionalProperty::StaticClass()) return EScriptTypeKind::Optional;
			if (Type == FBoolProperty::StaticClass()) return EScriptTypeKind::Bool;
			if (Type == FInt8Property::StaticClass()) return EScriptTypeKind::Int8;
			if (Type == FInt16Property::StaticClass()) return EScriptTypeKind::Int16;
			if (Type == FUInt16Property::StaticClass()) return EScriptTypeKind::UInt16;
			if (Type == FIntProperty::StaticClass()) return EScriptTypeKind::Int32;
			if (Type == FUInt32Property::StaticClass()) return EScriptTypeKind::UInt32;
			if (Type == FInt64Property::StaticClass()) return EScriptTypeKind::Int64;
			if (Type == FUInt64Property::StaticClass()) return EScriptTypeKind::UInt64;
			if (Type == FFloatProperty::StaticClass()) return EScriptTypeKind::Float;
			if (Type == FDoubleProperty::StaticClass()) return EScriptTypeKind::Double;
			if (Type == FStrProperty::StaticClass()) return EScriptTypeKind::String;
			if (Type == FUtf8StrProperty::StaticClass()) return EScriptTypeKind::Utf8String;
			if (Type == FNameProperty::StaticClass()) return EScriptTypeKind::Name;
			if (Type == FTextProperty::StaticClass()) return EScriptTypeKind::Text;
			return UnsupportedReplacementKind;
		}

		bool MatchesPropertyReadSchema(const FProperty* Property, const Rureal::Interop::FRsScriptTypeDescriptor* Expected, int32 Depth)
		{
			if (Expected == nullptr || Depth > MaxPropertyValueDepth || !CanAccessPropertyStorage(Property, false))
			{
				return false;
			}

			const auto Kind = static_cast<EScriptTypeKind>(Expected->Kind);
			if (Kind != ClassifyReplacementProperty(Property))
			{
				// Some readable leaf kinds do not have a whole-value replacement codec.
				return Property->ArrayDim == 1 && Expected->TypePath == nullptr
					&& Expected->Inner == nullptr && Expected->Key == nullptr
					&& ((Kind == EScriptTypeKind::SoftObject && Property->GetClass() == FSoftObjectProperty::StaticClass())
						|| (Kind == EScriptTypeKind::SoftClass && Property->GetClass() == FSoftClassProperty::StaticClass())
						|| (Kind == EScriptTypeKind::FieldPath && Property->GetClass() == FFieldPathProperty::StaticClass()));
			}

			switch (Kind)
			{
			case EScriptTypeKind::Array:
				return MatchesPropertyReadSchema(static_cast<const FArrayProperty*>(Property)->Inner, Expected->Inner, Depth + 1);
			case EScriptTypeKind::Map:
			{
				const auto* Map = static_cast<const FMapProperty*>(Property);
				return MatchesPropertyReadSchema(Map->KeyProp, Expected->Key, Depth + 1)
					&& MatchesPropertyReadSchema(Map->ValueProp, Expected->Inner, Depth + 1);
			}
			case EScriptTypeKind::Set:
				return MatchesPropertyReadSchema(static_cast<const FSetProperty*>(Property)->ElementProp, Expected->Inner, Depth + 1);
			case EScriptTypeKind::Optional:
				return MatchesPropertyReadSchema(static_cast<const FOptionalProperty*>(Property)->GetValueProperty(), Expected->Inner, Depth + 1);
			case EScriptTypeKind::Enum:
				if (Expected->TypePath != nullptr)
				{
					// Rust script enum identity is the registered UE name, not the descriptor's package alias.
					const FRurealRuntimeHost* Host = RsGetRuntimeHost();
					if (Host == nullptr)
					{
						return false;
					}
					const UEnum* ExpectedEnum = Host->FindScriptEnum(FName(UTF8_TO_TCHAR(Expected->TypePath)));
					if (ExpectedEnum == nullptr)
					{
						return false;
					}
					if (const auto* Enum = CastField<FEnumProperty>(Property))
					{
						const FNumericProperty* Underlying = Enum->GetUnderlyingProperty();
						return Underlying != nullptr && Underlying->IsInteger() && Enum->GetEnum() == ExpectedEnum;
					}
					const auto* Byte = CastField<FByteProperty>(Property);
					return Byte != nullptr && Byte->Enum != nullptr && Byte->Enum == ExpectedEnum;
				}
				return true;
			case EScriptTypeKind::Struct:
				if (Expected->TypePath != nullptr)
				{
					const FRurealRuntimeHost* Host = RsGetRuntimeHost();
					return Host != nullptr && static_cast<const FStructProperty*>(Property)->Struct
						== Host->FindScriptStruct(FName(UTF8_TO_TCHAR(Expected->TypePath)));
				}
				return true;
			default:
				return Kind != UnsupportedReplacementKind && Expected->TypePath == nullptr;
			}
		}

		bool CanDecodeReplacementProperty(const FProperty* Property, int32 Depth, bool bNeedsHash = false)
		{
			using namespace Rureal::Interop::ScriptTypeRules;

			if (Depth > MaxPropertyValueDepth)
			{
				return false;
			}

			const EScriptTypeKind Kind = ClassifyReplacementProperty(Property);
			const uint16 Traits = TraitsFor(static_cast<uint32>(Kind));
			if ((Traits & PropertyReplacement) == 0 || (bNeedsHash && ((Traits & PropertyReplacementHash) == 0
				|| !Property->HasAnyPropertyFlags(CPF_HasGetValueTypeHash))))
			{
				return false;
			}

			// Validate even empty containers / None. Structs are sparse, so their field
			// declarations are checked only when named by the wire value.
			switch (Kind)
			{
			case EScriptTypeKind::Array:
				return CanDecodeReplacementProperty(static_cast<const FArrayProperty*>(Property)->Inner, Depth + 1)
					&& CanAccessPropertyStorage(Property, true);
			case EScriptTypeKind::Map:
			{
				const auto* Map = static_cast<const FMapProperty*>(Property);
				return CanDecodeReplacementProperty(Map->KeyProp, Depth + 1, true)
					&& CanDecodeReplacementProperty(Map->ValueProp, Depth + 1) && CanAccessPropertyStorage(Property, true);
			}
			case EScriptTypeKind::Set:
				return CanDecodeReplacementProperty(static_cast<const FSetProperty*>(Property)->ElementProp, Depth + 1, true)
					&& CanAccessPropertyStorage(Property, true);
			case EScriptTypeKind::Optional:
				return CanDecodeReplacementProperty(static_cast<const FOptionalProperty*>(Property)->GetValueProperty(), Depth + 1, bNeedsHash)
					&& CanAccessPropertyStorage(Property, true);
			case EScriptTypeKind::Struct:
				if (bNeedsHash)
				{
					// Dynamically declared maps/sets can have the hash flag even when
					// the underlying struct has no native hash operation.
					const auto* Ops = static_cast<const FStructProperty*>(Property)->Struct->GetCppStructOps();
					if (Ops == nullptr || !Ops->HasGetTypeHash())
					{
						return false;
					}
				}
				break;
			case EScriptTypeKind::Enum:
				if (const auto* Enum = CastField<FEnumProperty>(Property); bNeedsHash && Enum != nullptr
					&& !Enum->GetUnderlyingProperty()->HasAnyPropertyFlags(CPF_HasGetValueTypeHash))
				{
					return false;
				}
				break;
			default:
				break;
			}
			return CanAccessPropertyStorage(Property, true);
		}

		bool DecodeReplacementLeaf(FProperty* Property, uint8* Data, const Rureal::Interop::FRsScriptValue& Value,
			EScriptTypeKind Kind)
		{
			if (Kind == EScriptTypeKind::Object || Kind == EScriptTypeKind::Class || Kind == EScriptTypeKind::Interface
				|| Kind == EScriptTypeKind::WeakObject || Kind == EScriptTypeKind::LazyObject)
			{
				UObject* Object = Value.Object != 0 ? ResolveObject(Value.Object) : nullptr;
				return (Value.Object == 0 || IsValid(Object)) && SetObjectOnValue(Property, Data, Object);
			}
			if (Kind == EScriptTypeKind::Float && FMath::IsFinite(Value.Number)
				&& FMath::Abs(Value.Number) > static_cast<double>(TNumericLimits<float>::Max()))
			{
				return false;
			}
			// The pointer overload consumes Bits even for a wide integer or reflected enum.
			// Round-trip in staging to reject a truncated payload (or a non-canonical bool).
			if (!ApplyScriptValue(Property, Data, &Value))
			{
				return false;
			}
			uint64 Bits = 0;
			return !ValueCodecNs::LegacyBridge::TryReadBits(Property, Data, Value.Kind, Bits) || Bits == Value.Bits;
		}

		/** Seeds sparse structs from existing storage, including structs wrapped in a set Optional. */
		void SeedSparseReplacement(FProperty* Property, uint8* Destination, const uint8* Existing)
		{
			if (const auto* Optional = CastField<FOptionalProperty>(Property))
			{
				if (Optional->IsSet(Existing) && CastField<FStructProperty>(Optional->GetValueProperty()))
				{
					Property->CopyCompleteValue(Destination, Existing);
				}
			}
			else if (CastField<FStructProperty>(Property))
			{
				Property->CopyCompleteValue(Destination, Existing);
			}
		}

		bool DecodeReplacementNode(FProperty* Property, uint8* Data, const FRsPropertyValueNode* Nodes,
			int32& Cursor, int32 Limit, int32 Depth, bool bNamed = false)
		{
			if (Depth > MaxPropertyValueDepth || Cursor >= Limit)
			{
				return false;
			}

			const FRsPropertyValueNode& Node = Nodes[Cursor];
			const EScriptTypeKind Kind = ClassifyReplacementProperty(Property);
			if (Kind == UnsupportedReplacementKind || Node.Value.Kind != static_cast<uint32>(Kind)
				|| Node.SubtreeSize < 1 || Node.SubtreeSize > Limit - Cursor
				|| Node.ChildCount < 0 || Node.ChildCount >= Node.SubtreeSize
				|| (bNamed ? (Node.Field == nullptr || *Node.Field == '\0') : Node.Field != nullptr))
			{
				return false;
			}

			const int32 End = Cursor + Node.SubtreeSize;
			++Cursor;
			const auto DecodeChild = [&](FProperty* Child, uint8* ChildData, bool bChildNamed = false)
			{
				return DecodeReplacementNode(Child, ChildData, Nodes, Cursor, End, Depth + 1, bChildNamed);
			};

			switch (Kind)
			{
			case EScriptTypeKind::Array:
			{
				auto* Array = static_cast<FArrayProperty*>(Property);
				FScriptArrayHelper Helper(Array, Data);
				for (int32 Index = 0; Index < Node.ChildCount; ++Index)
				{
					if (!DecodeChild(Array->Inner, Helper.GetRawPtr(Helper.AddValue())))
					{
						return false;
					}
				}
				break;
			}
			case EScriptTypeKind::Map:
			{
				if (Node.ChildCount % 2 != 0)
				{
					return false;
				}
				auto* Map = static_cast<FMapProperty*>(Property);
				FScriptMapHelper Helper(Map, Data);
				for (int32 Index = 0; Index < Node.ChildCount; Index += 2)
				{
					FStagedReplacementValue Key(Map->KeyProp);
					// FindMapIndexWithKey is a linear pair lookup. Use the raw-key
					// hash lookup with the same semantics as AddPair.
					if (!DecodeChild(Map->KeyProp, Key.Get()) || Helper.FindMapPairIndexFromHash(Key.Get()) != INDEX_NONE)
					{
						return false;
					}
					FStagedReplacementValue Value(Map->ValueProp);
					if (!DecodeChild(Map->ValueProp, Value.Get()))
					{
						return false;
					}
					Helper.AddPair(Key.Get(), Value.Get());
				}
				break;
			}
			case EScriptTypeKind::Set:
			{
				auto* Set = static_cast<FSetProperty*>(Property);
				FScriptSetHelper Helper(Set, Data);
				for (int32 Index = 0; Index < Node.ChildCount; ++Index)
				{
					FStagedReplacementValue Element(Set->ElementProp);
					if (!DecodeChild(Set->ElementProp, Element.Get()) || Helper.FindElementIndexFromHash(Element.Get()) != INDEX_NONE)
					{
						return false;
					}
					Helper.AddElement(Element.Get());
				}
				break;
			}
			case EScriptTypeKind::Optional:
			{
				auto* Optional = static_cast<FOptionalProperty*>(Property);
				if (Node.ChildCount == 1)
				{
					auto* Inner = static_cast<uint8*>(Optional->MarkSetAndGetInitializedValuePointerToReplace(Data));
					if (!DecodeChild(Optional->GetValueProperty(), Inner) || !Optional->IsSet(Data))
					{
						return false;
					}
				}
				else if (Node.ChildCount == 0)
				{
					Optional->MarkUnset(Data);
				}
				else
				{
					return false;
				}
				break;
			}
			case EScriptTypeKind::Struct:
			{
				auto* Struct = static_cast<FStructProperty*>(Property);
				TSet<const FProperty*> SeenFields;
				for (int32 Index = 0; Index < Node.ChildCount; ++Index)
				{
					if (Cursor >= End || Nodes[Cursor].Field == nullptr || *Nodes[Cursor].Field == '\0')
					{
						return false;
					}
					const FName Name(UTF8_TO_TCHAR(Nodes[Cursor].Field), FNAME_Find);
					FProperty* Field = Name.IsNone() ? nullptr : FindFProperty<FProperty>(Struct->Struct, Name);
					if (Field == nullptr || SeenFields.Contains(Field) || !CanDecodeReplacementProperty(Field, Depth + 1))
					{
						return false;
					}
					SeenFields.Add(Field);
					uint8* FieldData = Field->ContainerPtrToValuePtr<uint8>(Data);
					FStagedReplacementValue FieldValue(Field);
					SeedSparseReplacement(Field, FieldValue.Get(), FieldData);
					if (!DecodeChild(Field, FieldValue.Get(), true))
					{
						return false;
					}
					Field->CopyCompleteValue(FieldData, FieldValue.Get());
				}
				break;
			}
			default:
				return Node.ChildCount == 0 && Cursor == End && DecodeReplacementLeaf(Property, Data, Node.Value, Kind);
			}
			return Cursor == End;
		}

		bool ReplacePropertyValue(FProperty* Property, uint8* Data, const FRsPropertyValueNode* Nodes, int32 NodeCount)
		{
			if (Data == nullptr || Nodes == nullptr || NodeCount <= 0
				|| Nodes[0].Field != nullptr || Nodes[0].SubtreeSize != NodeCount
				|| !CanDecodeReplacementProperty(Property, 1)
				|| Nodes[0].Value.Kind != static_cast<uint32>(ClassifyReplacementProperty(Property)))
			{
				return false;
			}

			FStagedReplacementValue Staged(Property);
			SeedSparseReplacement(Property, Staged.Get(), Data);
			int32 Cursor = 0;
			if (!DecodeReplacementNode(Property, Staged.Get(), Nodes, Cursor, NodeCount, 1) || Cursor != NodeCount)
			{
				return false;
			}
			Property->CopyCompleteValue(Data, Staged.Get());
			return true;
		}
	}

	RUREAL_API bool ReplacePathValue(uint64 ObjectId, const Rureal::Interop::FRsScriptAccessPath* Path,
		const Rureal::Interop::FRsPropertyValueNode* Nodes, int32 NodeCount)
	{
		// The detached values are not traced, and neither the path nor the wire
		// buffer is retained. Keep the operation synchronous and out of GC slices.
		if (!IsInGameThread() || IsGarbageCollecting() || IsIncrementalReachabilityAnalysisPending()
			|| Nodes == nullptr || NodeCount <= 0
			|| !ValidateScriptAccessPath(Path)
			|| *Path->Property == '\0'
			|| (Path->Field != nullptr && *Path->Field == '\0'))
		{
			return false;
		}

		UObject* Object = ResolveObject(ObjectId);
		FProperty* Property = nullptr;
		uint8* Data = nullptr;
		return IsValid(Object) && ResolveAccessPath(Object, Path, Property, Data, true, false)
			&& ReplacePropertyValue(Property, Data, Nodes, NodeCount);
	}

	static int32 ReadContainerLength(FProperty* Property, uint8* Data)
	{
		// Legacy length helper delegates to the generic ContainerOp primitive.
		int32 Count = 0;
		return ValueCodecNs::LegacyBridge::ContainerLength(Property, Data, Count) ? Count : -1;
	}


	// -1: unresolved or wrong schema, otherwise a length or Optional's 0/1 state.



	bool SelectPathElement(
		FProperty* ContainerProperty,
		uint8* ContainerData,
		int32 Index,
		uint32 Side,
		FProperty*& OutProperty,
		uint8*& OutData)
	{
		if (FArrayProperty* Array = CastField<FArrayProperty>(ContainerProperty))
		{
			OutProperty = Array->Inner;
			FScriptArrayHelper Helper(Array, ContainerData);
			if (!Helper.IsValidIndex(Index) || OutProperty == nullptr)
			{
				return false;
			}

			OutData = Helper.GetRawPtr(Index);
			return true;
		}

		if (FSetProperty* Set = CastField<FSetProperty>(ContainerProperty))
		{
			OutProperty = Set->ElementProp;
			FScriptSetHelper Helper(Set, ContainerData);
			const int32 Internal = Helper.FindInternalIndex(Index);
			if (Internal == INDEX_NONE || OutProperty == nullptr)
			{
				return false;
			}

			OutData = Helper.GetElementPtr(Internal);
			return true;
		}

		if (FMapProperty* Map = CastField<FMapProperty>(ContainerProperty))
		{
			const bool bKey = Side == Rureal::Interop::PathSide::Key;
			OutProperty = bKey ? Map->KeyProp : Map->ValueProp;
			FScriptMapHelper Helper(Map, ContainerData);
			const int32 Internal = Helper.FindInternalIndex(Index);
			if (Internal == INDEX_NONE || OutProperty == nullptr)
			{
				return false;
			}

			OutData = bKey ? Helper.GetKeyPtr(Internal) : Helper.GetValuePtr(Internal);
			return true;
		}

		// 标量属性访问会忽略元素选择器。
		OutProperty = ContainerProperty;
		OutData = ContainerData;
		return true;
	}

	bool ResolveScalarPath(UObject* Object, const Rureal::Interop::FRsScriptAccessPath* Path,
		int32 Index, uint32 Side, bool bForWrite, FScopedPropertyValue& Scope,
		FProperty*& Property, uint8*& Data, const uint32* NumberKind = nullptr)
	{
		using namespace Rureal::Interop;
		if (!IsInGameThread() || Index < 0 || (Side != PathSide::Key && Side != PathSide::Value)
			|| !ValidateScriptAccessPath(Path))
		{
			return false;
		}
		// Only a whole top-level scalar can use a native accessor. All paths that
		// borrow storage must pass the direction checks at every traversed field.
		if (Path->SegmentCount == 0 && Path->Field == nullptr && Index == 0 && Side == PathSide::Value
			&& FCStringAnsi::Strchr(Path->Property, '.') == nullptr)
		{
			Property = FindScriptProperty(Object, Path->Property);
			if (Property != nullptr && !CastField<FArrayProperty>(Property)
				&& !CastField<FMapProperty>(Property) && !CastField<FSetProperty>(Property))
			{
				// Reject a wide Number request before invoking a native getter or staging a setter.
				return (NumberKind == nullptr || !RequiresBitsForNumber(Property, *NumberKind))
					&& Scope.Open(Object, Property, bForWrite, Data);
			}
		}
		if (!ResolveAccessPath(Object, Path, Property, Data, bForWrite, false)
			|| (bForWrite && (CastField<FSetProperty>(Property)
				|| (Side == PathSide::Key && CastField<FMapProperty>(Property)))))
		{
			return false;
		}
		return SelectPathElement(Property, Data, Index, Side, Property, Data)
			&& CanAccessPropertyStorage(Property, bForWrite);
	}



	UFunction* FindInterfaceFunction(UObject* Object, const FName& FunctionName)
	{
		if (Object == nullptr || Object->GetClass() == nullptr)
		{
			return nullptr;
		}

		if (UFunction* Function = Object->GetClass()->FindFunctionByName(FunctionName))
		{
			return Function;
		}

		for (UClass* Current = Object->GetClass(); Current != nullptr; Current = Current->GetSuperClass())
		{
			for (const FImplementedInterface& Interface : Current->Interfaces)
			{
				if (Interface.Class != nullptr)
				{
					if (UFunction* Function = Interface.Class->FindFunctionByName(FunctionName))
					{
						return Function;
					}
				}
			}
		}

		return nullptr;
	}

	bool CallInterfaceFunction(
		uint64 ObjectId,
		const ANSICHAR* FunctionName,
		const Rureal::Interop::FRsScriptValue* Args,
		int32 ArgCount,
		Rureal::Interop::FRsScriptValue* OutResult)
	{
		UObject* Object = ResolveObject(ObjectId);
		if (!IsInGameThread() || Object == nullptr || FunctionName == nullptr || ArgCount < 0
			|| (ArgCount > 0 && Args == nullptr))
		{
			return false;
		}

		UFunction* Function = FindInterfaceFunction(Object, FName(UTF8_TO_TCHAR(FunctionName)));
		if (Function == nullptr)
		{
			return false;
		}

		TArray<FProperty*, TInlineAllocator<16>> Parameters;
		FProperty* ReturnProperty = Function->GetReturnProperty();
		int32 ExpectedArgCount = 0;
		for (TFieldIterator<FProperty> It(Function); It && It->HasAnyPropertyFlags(CPF_Parm); ++It)
		{
			if (It->ArrayDim != 1)
			{
				return false;
			}
			if (*It != ReturnProperty)
			{
				if (It->HasAnyPropertyFlags(CPF_OutParm | CPF_ReferenceParm)
					&& !It->HasAnyPropertyFlags(CPF_ConstParm))
				{
					return false;
				}
				++ExpectedArgCount;
			}
			Parameters.Add(*It);
		}
		if (ArgCount != ExpectedArgCount || Parameters.Num() != Function->NumParms)
		{
			return false;
		}

		const int32 ParmsSize = FMath::Max(static_cast<int32>(Function->ParmsSize), 1);
		uint8* Params = static_cast<uint8*>(FMemory::Malloc(ParmsSize, Function->GetMinAlignment()));
		FMemory::Memzero(Params, ParmsSize);
		for (FProperty* Property : Parameters)
		{
			Property->InitializeValue_InContainer(Params);
		}
		ON_SCOPE_EXIT
		{
			for (FProperty* Property : Parameters)
			{
				Property->DestroyValue_InContainer(Params);
			}
			FMemory::Free(Params);
		};

		int32 ArgIndex = 0;
		for (FProperty* Property : Parameters)
		{
			if (Property != ReturnProperty
				&& !ApplyScriptValue(Property, Property->ContainerPtrToValuePtr<uint8>(Params), &Args[ArgIndex++]))
			{
				return false;
			}
		}

		Rureal::Interop::FRsScriptValue Result;
		uint8* ReturnSlot = nullptr;
		if (ReturnProperty != nullptr)
		{
			ReturnSlot = ReturnProperty->ContainerPtrToValuePtr<uint8>(Params);
			// Check the return property against the dynamic result protocol before invoking user code.
			if (!FillScriptValue(ReturnProperty, ReturnSlot, &Result))
			{
				return false;
			}
		}

		const uint64 FailureToken = Rureal::Internal::BeginScriptFailureScope();
		Object->ProcessEvent(Function, Params);
		if (Rureal::Internal::EndScriptFailureScope(FailureToken))
		{
			return false;
		}
		if (OutResult != nullptr)
		{
			if (ReturnProperty != nullptr && !FillScriptValue(ReturnProperty, ReturnSlot, &Result))
			{
				return false;
			}
			*OutResult = Result;
		}
		return true;
	}



#if WITH_DEV_AUTOMATION_TESTS
	IMPLEMENT_SIMPLE_AUTOMATION_TEST(FRsReplacePathValueTest, "Rureal.Interop.ReplacePathValue",
		EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

	bool FRsReplacePathValueTest::RunTest(const FString& Parameters)
	{
		const auto Node = [](EScriptTypeKind Kind, int32 Children = 0, int32 Size = 1, const ANSICHAR* Field = nullptr)
		{
			FRsPropertyValueNode Result{};
			Result.Value.Kind = static_cast<uint32>(Kind);
			Result.Field = Field;
			Result.ChildCount = Children;
			Result.SubtreeSize = Size;
			return Result;
		};

		UFunction* Fixture = NewObject<UFunction>(GetTransientPackage());
		auto* Map = new FMapProperty(Fixture, TEXT("Map"));
		auto* Key = new FNameProperty(Map, NAME_None);
		Key->SetPropertyFlags(CPF_HasGetValueTypeHash);
		Map->AddCppProperty(Key);
		auto* Array = new FArrayProperty(Map, NAME_None);
		Array->AddCppProperty(new FUInt64Property(Array, NAME_None));
		Map->AddCppProperty(Array);
		auto* Set = new FSetProperty(Fixture, TEXT("Set"));
		auto* Element = new FNameProperty(Set, NAME_None);
		Element->SetPropertyFlags(CPF_HasGetValueTypeHash);
		Set->AddCppProperty(Element);
		auto* TextSet = new FSetProperty(Fixture, TEXT("TextSet"));
		auto* TextElement = new FTextProperty(TextSet, NAME_None);
		// Synthetic hash flags can occur on dynamically declared set elements.
		TextElement->SetPropertyFlags(CPF_HasGetValueTypeHash);
		TextSet->AddCppProperty(TextElement);
		auto* Optional = new FOptionalProperty(Fixture, TEXT("Opt"));
		Optional->SetValueProperty(new FUInt64Property(Optional, NAME_None));
		auto* Struct = new FStructProperty(Fixture, TEXT("Color"));
		Struct->Struct = TBaseStructure<FLinearColor>::Get();
		Fixture->AddCppProperty(Map);
		Fixture->AddCppProperty(Set);
		Fixture->AddCppProperty(TextSet);
		Fixture->AddCppProperty(Optional);
		Fixture->AddCppProperty(Struct);
		auto* OptionalColor = new FOptionalProperty(Fixture, TEXT("OptionalColor"));
		auto* ColorInner = new FStructProperty(OptionalColor, NAME_None);
		ColorInner->Struct = Struct->Struct;
		OptionalColor->SetValueProperty(ColorInner);
		Fixture->AddCppProperty(OptionalColor);
		auto* Fixed = new FUInt64Property(Fixture, TEXT("Fixed"));
		Fixed->ArrayDim = 2;
		Fixture->AddCppProperty(Fixed);
		Fixture->StaticLink(true);

		constexpr uint64 Wide = 0xfedcba9876543210ull;
		FStagedReplacementValue MapStorage(Map);
		FRsPropertyValueNode MapNodes[] = {
			Node(EScriptTypeKind::Map, 4, 7), Node(EScriptTypeKind::Name),
			Node(EScriptTypeKind::Array, 1, 2), Node(EScriptTypeKind::UInt64),
			Node(EScriptTypeKind::Name), Node(EScriptTypeKind::Array, 1, 2), Node(EScriptTypeKind::UInt64),
		};
		MapNodes[1].Value.String = "First";
		MapNodes[3].Value.Bits = Wide;
		MapNodes[4].Value.String = "Second";
		MapNodes[6].Value.Bits = Wide + 1;
		if (!TestTrue(TEXT("Replace a map of arrays"), ReplacePropertyValue(Map, MapStorage.Get(), MapNodes, 7)))
		{
			return false;
		}
		FScriptMapHelper MapHelper(Map, MapStorage.Get());
		const FName First(TEXT("First"));
		const auto ReadFirst = [&]() -> uint64
		{
			const uint8* ArrayData = MapHelper.FindValueFromHash(&First);
			if (ArrayData != nullptr)
			{
				FScriptArrayHelper Elements(Array, ArrayData);
				if (Elements.Num() == 1)
				{
					return ValueCodecNs::LegacyBridge::ReadBits(Array->Inner, Elements.GetRawPtr(0), MapNodes[3].Value.Kind);
				}
			}
			return 0;
		};
		TestEqual(TEXT("Wide integer uses Bits, not Number"), ReadFirst(), Wide);
		MapNodes[3].Value.Bits = 42;
		MapNodes[4].Value.String = "FIRST";
		TestFalse(TEXT("Reject UE-equal map keys"), ReplacePropertyValue(Map, MapStorage.Get(), MapNodes, 7));
		MapNodes[4].Value.String = "Second";
		MapNodes[6].SubtreeSize = 2;
		TestFalse(TEXT("Reject a subtree crossing its parent"), ReplacePropertyValue(Map, MapStorage.Get(), MapNodes, 7));
		TestFalse(TEXT("Reject a truncated buffer"), ReplacePropertyValue(Map, MapStorage.Get(), MapNodes, 6));
		MapNodes[6].SubtreeSize = 1;
		MapNodes[5].ChildCount = 0;
		TestFalse(TEXT("Reject unconsumed subtree entries"), ReplacePropertyValue(Map, MapStorage.Get(), MapNodes, 7));
		MapNodes[5].ChildCount = 1;
		MapNodes[6].Field = "Unexpected";
		TestFalse(TEXT("Reject named array children"), ReplacePropertyValue(Map, MapStorage.Get(), MapNodes, 7));
		TestEqual(TEXT("Late failure preserves the original map value"), ReadFirst(), Wide);

		FStagedReplacementValue SetStorage(Set);
		FRsPropertyValueNode SetNodes[] = {Node(EScriptTypeKind::Set, 2, 3), Node(EScriptTypeKind::Name), Node(EScriptTypeKind::Name)};
		SetNodes[1].Value.String = "First";
		SetNodes[2].Value.String = "FIRST";
		TestFalse(TEXT("Reject UE-equal set elements"), ReplacePropertyValue(Set, SetStorage.Get(), SetNodes, 3));
		TestEqual(TEXT("Failed set is still empty"), FScriptSetHelper(Set, SetStorage.Get()).Num(), 0);

		const FRsPropertyValueNode EmptySet = Node(EScriptTypeKind::Set);
		TestTrue(TEXT("Accept an empty set of names"), ReplacePropertyValue(Set, SetStorage.Get(), &EmptySet, 1));
		FStagedReplacementValue TextSetStorage(TextSet);
		TestTrue(TEXT("The synthetic text element has the UE hash flag"), TextElement->HasAnyPropertyFlags(CPF_HasGetValueTypeHash));
		TestFalse(TEXT("Reject an empty set of text even with the UE hash flag"),
			ReplacePropertyValue(TextSet, TextSetStorage.Get(), &EmptySet, 1));

		FStagedReplacementValue OptionalStorage(Optional);
		FRsPropertyValueNode OptionalNodes[] = {Node(EScriptTypeKind::Optional, 1, 2), Node(EScriptTypeKind::Int64)};
		TestFalse(TEXT("Reject wrong Some kind"), ReplacePropertyValue(Optional, OptionalStorage.Get(), OptionalNodes, 2));
		TestFalse(TEXT("Failure does not set the live Optional"), Optional->IsSet(OptionalStorage.Get()));
		OptionalNodes[1] = Node(EScriptTypeKind::UInt64);
		TestTrue(TEXT("Commit Some"), ReplacePropertyValue(Optional, OptionalStorage.Get(), OptionalNodes, 2));
		TestTrue(TEXT("Some is set"), Optional->IsSet(OptionalStorage.Get()));
		OptionalNodes[0] = Node(EScriptTypeKind::Optional);
		TestTrue(TEXT("Commit None"), ReplacePropertyValue(Optional, OptionalStorage.Get(), OptionalNodes, 1));
		TestFalse(TEXT("None clears the live Optional"), Optional->IsSet(OptionalStorage.Get()));

		uint64 FixedValues[] = {Wide, Wide + 1};
		TestFalse(TEXT("Reject fixed-size reflected arrays"),
			ReplacePropertyValue(Fixed, reinterpret_cast<uint8*>(FixedValues), &OptionalNodes[1], 1));
		TestEqual(TEXT("Fixed array is unchanged"), FixedValues[0], Wide);

		FLinearColor Color(1.f, 2.f, 3.f, 4.f);
		uint8* ColorData = reinterpret_cast<uint8*>(&Color);
		FRsPropertyValueNode ColorNodes[] = {Node(EScriptTypeKind::Struct, 1, 2), Node(EScriptTypeKind::Float, 0, 1, "R"),
			Node(EScriptTypeKind::Float, 0, 1, "r")};
		ColorNodes[1].Value.Number = 5.0;
		TestTrue(TEXT("Commit a sparse root Struct"), ReplacePropertyValue(Struct, ColorData, ColorNodes, 2));
		TestTrue(TEXT("Omitted fields retain their values"), Color == FLinearColor(5.f, 2.f, 3.f, 4.f));
		ColorNodes[0] = Node(EScriptTypeKind::Struct, 2, 3);
		ColorNodes[1].Value.Number = 6.0;
		TestFalse(TEXT("Reject duplicate reflected fields"), ReplacePropertyValue(Struct, ColorData, ColorNodes, 3));
		TestTrue(TEXT("Failed sparse write preserves the original Struct"), Color == FLinearColor(5.f, 2.f, 3.f, 4.f));

		FStagedReplacementValue OptionalColorStorage(OptionalColor);
		ColorInner->CopyCompleteValue(OptionalColor->MarkSetAndGetInitializedValuePointerToReplace(OptionalColorStorage.Get()), &Color);
		FRsPropertyValueNode OptionalColorNodes[] = {Node(EScriptTypeKind::Optional, 1, 3),
			Node(EScriptTypeKind::Struct, 1, 2), ColorNodes[1]};
		TestTrue(TEXT("Commit a sparse Struct inside an existing Some"), ReplacePropertyValue(OptionalColor, OptionalColorStorage.Get(), OptionalColorNodes, 3));
		if (TestTrue(TEXT("The patched Optional remains set"), OptionalColor->IsSet(OptionalColorStorage.Get())))
		{
			const auto* Patched = static_cast<const FLinearColor*>(OptionalColor->GetValuePointerForRead(OptionalColorStorage.Get()));
			TestTrue(TEXT("Sparse Optional Struct preserves omitted fields"), *Patched == FLinearColor(6.f, 2.f, 3.f, 4.f));
		}
		OptionalColorNodes[0] = Node(EScriptTypeKind::Optional);
		TestTrue(TEXT("Commit None after preserving a sparse Struct"), ReplacePropertyValue(OptionalColor, OptionalColorStorage.Get(), OptionalColorNodes, 1));
		TestFalse(TEXT("None discards the old Struct"), OptionalColor->IsSet(OptionalColorStorage.Get()));
		return true;
	}

	IMPLEMENT_SIMPLE_AUTOMATION_TEST(FRsPathOptionalMutationTest, "Rureal.Interop.PathOptionalMutation",
		EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

	bool FRsPathOptionalMutationTest::RunTest(const FString& Parameters)
	{
		UFunction* Fixture = NewObject<UFunction>(GetTransientPackage());
		auto* Optional = new FOptionalProperty(Fixture, TEXT("Optional"));
		auto* Array = new FArrayProperty(Optional, NAME_None);
		Array->AddCppProperty(new FIntProperty(Array, NAME_None));
		Optional->SetValueProperty(Array);
		Fixture->AddCppProperty(Optional);
		Fixture->StaticLink(true);

		uint8* Data = static_cast<uint8*>(Optional->AllocateAndInitializeValue());
		TestFalse(TEXT("Optional starts unset"), Optional->IsSet(Data));

		TestFalse(TEXT("Rejected mutation leaves unset storage unset"),
			MutatePathValue(Optional, Data, [](FProperty*, uint8*) { return false; }));
		TestFalse(TEXT("Rejected mutation did not publish Some"), Optional->IsSet(Data));

		TestTrue(TEXT("Commit a container mutation"), MutatePathValue(Optional, Data,
			[](FProperty* Leaf, uint8* LeafData)
			{
				FScriptArrayHelper(CastFieldChecked<FArrayProperty>(Leaf), LeafData).AddValue();
				return true;
			}));
		TestTrue(TEXT("Committed mutation is set"), Optional->IsSet(Data));
		TestEqual(TEXT("Committed container payload"),
			FScriptArrayHelper(Array, Optional->GetValuePointerForRead(Data)).Num(), 1);

		TestFalse(TEXT("Rejected replacement is not committed"), MutatePathValue(Optional, Data,
			[](FProperty* Leaf, uint8* LeafData)
			{
				FScriptArrayHelper(CastFieldChecked<FArrayProperty>(Leaf), LeafData).AddValue();
				return false;
			}));
		TestTrue(TEXT("Rejected replacement keeps Some"), Optional->IsSet(Data));
		TestEqual(TEXT("Rejected replacement preserves the old payload"),
			FScriptArrayHelper(Array, Optional->GetValuePointerForRead(Data)).Num(), 1);

		Optional->DestroyAndFreeValue(Data);
		return true;
	}
#endif

static bool IsPathTextKind(uint32 Kind)
{
	using Rureal::Interop::EScriptTypeKind;
	switch (static_cast<EScriptTypeKind>(Kind))
	{
	case EScriptTypeKind::String:
	case EScriptTypeKind::Name:
	case EScriptTypeKind::Text:
	case EScriptTypeKind::Utf8String:
	case EScriptTypeKind::FieldPath:
	case EScriptTypeKind::SoftObject:
	case EScriptTypeKind::SoftClass:
		return true;
	default:
		return false;
	}
}

bool ValueCodecReflectionPathRead(
	uint64 ObjectId,
	const Rureal::Interop::FRsScriptAccessPath* Path,
	int32 Index,
	uint32 Kind,
	uint32 Side,
	uint32 Mode,
	Rureal::Interop::ValueCodec::FRsValuePayload* Out,
	Rureal::Interop::ValueCodec::FRsValueError* Error)
{
	if (Error == nullptr || Out == nullptr)
	{
		return false;
	}
	Error->Clear();
	ANSICHAR* const OutText = Out->OutText;
	const int32 Capacity = Out->Capacity;
	Out->Clear();
	Out->OutText = OutText;
	Out->Capacity = Capacity;

	UObject* Object = ResolveObject(ObjectId);
	FProperty* Property = nullptr;
	uint8* Data = nullptr;
	FScopedPropertyValue Scope;
	const auto ModeEnum = static_cast<ValueCodecNs::EValueMode>(Mode);
	switch (ModeEnum)
	{
	case ValueCodecNs::EValueMode::Number:
		if (!ResolveScalarPath(Object, Path, Index, Side, false, Scope, Property, Data, &Kind))
		{
			Out->Number = ValueCodecNs::LegacyBridge::ReadNumber(Property, nullptr, Kind);
			return false;
		}
		Out->Number = ValueCodecNs::LegacyBridge::ReadNumber(Property, Data, Kind);
		Out->bIsSet = true;
		return true;
	case ValueCodecNs::EValueMode::Bits:
	{
		if (!ResolveScalarPath(Object, Path, Index, Side, false, Scope, Property, Data))
		{
			return false;
		}
		uint64 Bits = 0;
		const bool bRead = ValueCodecNs::LegacyBridge::TryReadBits(Property, Data, Kind, Bits);
		Out->Bits = Bits;
		Out->bIsSet = bRead;
		return bRead;
	}
	case ValueCodecNs::EValueMode::Text:
	{
		if (!IsPathTextKind(Kind)
			|| !ResolveScalarPath(Object, Path, Index, Side, false, Scope, Property, Data))
		{
			Out->TextLength = -1;
			return false;
		}
		const int32 Length = ValueCodecNs::LegacyBridge::ReadString(Property, Data, Out->OutText, Out->Capacity);
		Out->TextLength = Length;
		Out->bIsSet = Length >= 0;
		return Length >= 0;
	}
	case ValueCodecNs::EValueMode::Object:
		if (!ResolveScalarPath(Object, Path, Index, Side, false, Scope, Property, Data))
		{
			Out->ObjectId = 0;
			return false;
		}
		Out->ObjectId = ValueCodecNs::LegacyBridge::ReadObjectId(Property, Data);
		Out->bIsSet = true;
		return true;
	case ValueCodecNs::EValueMode::Presence:
	{
		if (!ResolveAccessPath(Object, Path, Property, Data, false, false)
			|| CastField<FOptionalProperty>(Property) == nullptr)
		{
			Out->bIsSet = false;
			return false;
		}
		Out->bIsSet = ValueCodecNs::LegacyBridge::IsPresenceSet(Property, Data);
		return true;
	}
	default:
		return false;
	}
}

bool ValueCodecReflectionPathWrite(
	uint64 ObjectId,
	const Rureal::Interop::FRsScriptAccessPath* Path,
	int32 Index,
	uint32 Kind,
	uint32 Side,
	uint32 Mode,
	const Rureal::Interop::ValueCodec::FRsValuePayload* Value,
	Rureal::Interop::ValueCodec::FRsValueError* Error)
{
	if (Error == nullptr || Value == nullptr)
	{
		return false;
	}
	Error->Clear();

	UObject* Object = ResolveObject(ObjectId);
	FProperty* Property = nullptr;
	uint8* Data = nullptr;
	FScopedPropertyValue Scope;
	switch (static_cast<ValueCodecNs::EValueMode>(Mode))
	{
	case ValueCodecNs::EValueMode::Number:
		if (!ResolveScalarPath(Object, Path, Index, Side, true, Scope, Property, Data, &Kind))
		{
			return false;
		}
		return Scope.Commit(ValueCodecNs::LegacyBridge::WriteNumber(Property, Data, Kind, Value->Number));
	case ValueCodecNs::EValueMode::Bits:
		if (!ResolveScalarPath(Object, Path, Index, Side, true, Scope, Property, Data))
		{
			return false;
		}
		return Scope.Commit(ValueCodecNs::LegacyBridge::WriteBits(Property, Data, Kind, Value->Bits));
	case ValueCodecNs::EValueMode::Text:
		if (!IsPathTextKind(Kind) || Value->Text == nullptr
			|| !ResolveScalarPath(Object, Path, Index, Side, true, Scope, Property, Data))
		{
			return false;
		}
		return Scope.Commit(ValueCodecNs::LegacyBridge::WriteString(Property, Data, Value->Text));
	case ValueCodecNs::EValueMode::Object:
		if (!ResolveScalarPath(Object, Path, Index, Side, true, Scope, Property, Data))
		{
			return false;
		}
		return Scope.Commit(ValueCodecNs::LegacyBridge::WriteObjectId(Property, Data, Value->ObjectId));
	case ValueCodecNs::EValueMode::Presence:
		if (!ResolveAccessPath(Object, Path, Property, Data, true, false)
			|| CastField<FOptionalProperty>(Property) == nullptr)
		{
			return false;
		}
		return ValueCodecNs::LegacyBridge::ClearPresence(Property, Data);
	default:
		return false;
	}
}

	enum class EReflectionPathContainerOp : uint32
	{
		Length = 0,
		CheckedState = 1,
		Resize = 2,
		Clear = 3,
	};

	enum class EReflectionPathInsertOp : uint32
	{
		InsertMapValue = 0,
		InsertMapContainer = 1,
		InsertSetValue = 2,
	};

	RUREAL_API bool ValueCodecReflectionPathContainerOp(
		uint64 ObjectId,
		const Rureal::Interop::FRsScriptAccessPath* Path,
		uint32 Op,
		int32 Length,
		const Rureal::Interop::FRsScriptTypeDescriptor* Expected,
		Rureal::Interop::ValueCodec::FRsValuePayload* Out,
		Rureal::Interop::ValueCodec::FRsValueError* Error)
	{
		if (Error == nullptr || Out == nullptr)
		{
			return false;
		}
		Error->Clear();
		Out->Clear();
		Out->Count = -1;
		const auto ContainerOp = static_cast<EReflectionPathContainerOp>(Op);
		if (ContainerOp == EReflectionPathContainerOp::Length)
		{
			FProperty* Property = nullptr;
			uint8* Data = nullptr;
			if (!ResolveAccessPath(ResolveObject(ObjectId), Path, Property, Data))
			{
				Out->Count = -1;
				return false;
			}
			const int32 Count = ReadContainerLength(Property, Data);
			Out->Count = Count;
			return Count >= 0;
		}
		if (ContainerOp == EReflectionPathContainerOp::CheckedState)
		{
			FProperty* Property = nullptr;
			uint8* Data = nullptr;
			if (!ResolveAccessPath(ResolveObject(ObjectId), Path, Property, Data, false, false)
				|| !MatchesPropertyReadSchema(Property, Expected, 1))
			{
				Out->Count = -1;
				return false;
			}
			if (CastField<FOptionalProperty>(Property) != nullptr)
			{
				Out->Count = ValueCodecNs::LegacyBridge::IsPresenceSet(Property, Data) ? 1 : 0;
				return true;
			}
			const int32 Count = ReadContainerLength(Property, Data);
			Out->Count = Count;
			return Count >= 0;
		}
		if (ContainerOp == EReflectionPathContainerOp::Resize)
		{
			FProperty* Property = nullptr;
			uint8* Data = nullptr;
			if (Length < 0
				|| !ResolveAccessPath(ResolveObject(ObjectId), Path, Property, Data, true, false))
			{
				return false;
			}
			return MutatePathValue(Property, Data, [Length](FProperty* Leaf, uint8* LeafData)
			{
				return ValueCodecNs::LegacyBridge::ContainerResize(Leaf, LeafData, Length);
			});
		}
		if (ContainerOp == EReflectionPathContainerOp::Clear)
		{
			FProperty* Property = nullptr;
			uint8* Data = nullptr;
			if (!ResolveAccessPath(ResolveObject(ObjectId), Path, Property, Data, true, false))
			{
				return false;
			}
			return MutatePathValue(Property, Data, [](FProperty* Leaf, uint8* LeafData)
			{
				return ValueCodecNs::LegacyBridge::ContainerClear(Leaf, LeafData);
			});
		}
		return false;
	}

	bool ValueCodecReflectionPathInsert(
		uint64 ObjectId,
		const Rureal::Interop::FRsScriptAccessPath* Path,
		uint32 Op,
		const Rureal::Interop::FRsScriptValue* Key,
		const Rureal::Interop::FRsScriptValue* Value,
		uint32 ValueKind,
		Rureal::Interop::ValueCodec::FRsValueError* Error)
	{
		if (Error == nullptr)
		{
			return false;
		}
		Error->Clear();
		const auto InsertOp = static_cast<EReflectionPathInsertOp>(Op);
		UObject* Object = ResolveObject(ObjectId);
		FProperty* Property = nullptr;
		uint8* Data = nullptr;
		if (InsertOp == EReflectionPathInsertOp::InsertMapValue)
		{
			if (Key == nullptr || Value == nullptr
				|| !ResolveAccessPath(Object, Path, Property, Data, true, false))
			{
				return false;
			}
			return MutatePathValue(Property, Data, [Key, Value](FProperty* Leaf, uint8* LeafData)
			{
				FMapProperty* Map = CastField<FMapProperty>(Leaf);
				if (Map == nullptr || Map->KeyProp == nullptr || Map->ValueProp == nullptr)
				{
					return false;
				}
				void* KeyData = Map->KeyProp->AllocateAndInitializeValue();
				void* ValueData = Map->ValueProp->AllocateAndInitializeValue();
				const bool bApplied = ApplyScriptValue(Map->KeyProp, static_cast<uint8*>(KeyData), Key)
					&& ApplyScriptValue(Map->ValueProp, static_cast<uint8*>(ValueData), Value);
				if (bApplied)
				{
					FScriptMapHelper(Map, LeafData).AddPair(KeyData, ValueData);
				}
				Map->KeyProp->DestroyAndFreeValue(KeyData);
				Map->ValueProp->DestroyAndFreeValue(ValueData);
				return bApplied;
			});
		}
		if (InsertOp == EReflectionPathInsertOp::InsertMapContainer)
		{
			if (Key == nullptr
				|| !ResolveAccessPath(Object, Path, Property, Data, true, false))
			{
				return false;
			}
			return MutatePathValue(Property, Data, [Key, ValueKind](FProperty* Leaf, uint8* LeafData)
			{
				FMapProperty* Map = CastField<FMapProperty>(Leaf);
				if (Map == nullptr || Map->KeyProp == nullptr || Map->ValueProp == nullptr)
				{
					return false;
				}
				const bool bExpectedKind = (ValueKind == static_cast<uint32>(Rureal::Interop::EScriptTypeKind::Array)
						&& CastField<FArrayProperty>(Map->ValueProp) != nullptr)
					|| (ValueKind == static_cast<uint32>(Rureal::Interop::EScriptTypeKind::Set)
						&& CastField<FSetProperty>(Map->ValueProp) != nullptr)
					|| (ValueKind == static_cast<uint32>(Rureal::Interop::EScriptTypeKind::Map)
						&& CastField<FMapProperty>(Map->ValueProp) != nullptr)
					|| (ValueKind == static_cast<uint32>(Rureal::Interop::EScriptTypeKind::Struct)
						&& CastField<FStructProperty>(Map->ValueProp) != nullptr);
				if (!bExpectedKind)
				{
					return false;
				}
				void* KeyData = Map->KeyProp->AllocateAndInitializeValue();
				void* ValueData = Map->ValueProp->AllocateAndInitializeValue();
				const bool bApplied = ApplyScriptValue(Map->KeyProp, static_cast<uint8*>(KeyData), Key);
				if (bApplied)
				{
					FScriptMapHelper(Map, LeafData).AddPair(KeyData, ValueData);
				}
				Map->KeyProp->DestroyAndFreeValue(KeyData);
				Map->ValueProp->DestroyAndFreeValue(ValueData);
				return bApplied;
			});
		}
		if (InsertOp == EReflectionPathInsertOp::InsertSetValue)
		{
			if (Value == nullptr
				|| !ResolveAccessPath(Object, Path, Property, Data, true, false))
			{
				return false;
			}
			return MutatePathValue(Property, Data, [Value](FProperty* Leaf, uint8* LeafData)
			{
				FSetProperty* Set = CastField<FSetProperty>(Leaf);
				if (Set == nullptr || Set->ElementProp == nullptr)
				{
					return false;
				}
				void* ElementData = Set->ElementProp->AllocateAndInitializeValue();
				const bool bApplied = ApplyScriptValue(Set->ElementProp, static_cast<uint8*>(ElementData), Value);
				if (bApplied)
				{
					FScriptSetHelper(Set, LeafData).AddElement(ElementData);
				}
				Set->ElementProp->DestroyAndFreeValue(ElementData);
				return bApplied;
			});
		}
		return false;
	}

#include "../../../../Rust/crates/rureal-core/keyed_bindings_rsscript_path.inl"
#include "../../../../Rust/crates/rureal-core/keyed_bindings_rsscript_pathcells.inl"
#include "../../../../Rust/crates/rureal-core/keyed_bindings_rsscript_pathcontainercells.inl"
#include "../../../../Rust/crates/rureal-core/reflection_bindings_path.inl"
}

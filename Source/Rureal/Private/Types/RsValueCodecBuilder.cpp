#include "Types/RsValueCodecBuilder.h"

#include "Binds/RsScriptAccess.h"
#include "Runtime/RsObjectId.h"

#include "Containers/StringConv.h"
#include "Containers/UnrealString.h"
#include "Containers/Utf8String.h"
#include "UObject/Class.h"
#include "UObject/EnumProperty.h"
#include "UObject/FieldPathProperty.h"
#include "UObject/Object.h"
#include "UObject/ObjectMacros.h"
#include "UObject/PropertyOptional.h"
#include "UObject/ScriptInterface.h"
#include "UObject/SparseDelegate.h"
#include "UObject/TextProperty.h"
#include "UObject/UnrealType.h"
#include "UObject/Utf8StrProperty.h"

#include <cmath>
#include <cstring>
#include <limits>

namespace Rureal::Interop::ValueCodec
{
	namespace
	{
		bool IsScalarBridgeKind(EScriptTypeKind Kind)
		{
			switch (Kind)
			{
			case EScriptTypeKind::Int8:
			case EScriptTypeKind::UInt8:
			case EScriptTypeKind::Int16:
			case EScriptTypeKind::UInt16:
			case EScriptTypeKind::Int32:
			case EScriptTypeKind::UInt32:
			case EScriptTypeKind::Int64:
			case EScriptTypeKind::UInt64:
			case EScriptTypeKind::Float:
			case EScriptTypeKind::Double:
			case EScriptTypeKind::Bool:
			case EScriptTypeKind::Enum:
				return true;
			default:
				return false;
			}
		}

		bool IsTextBridgeKind(EScriptTypeKind Kind)
		{
			switch (Kind)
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

		bool IsObjectBridgeKind(EScriptTypeKind Kind)
		{
			switch (Kind)
			{
			case EScriptTypeKind::Object:
			case EScriptTypeKind::Class:
			case EScriptTypeKind::Interface:
			case EScriptTypeKind::WeakObject:
			case EScriptTypeKind::LazyObject:
				return true;
			default:
				return false;
			}
		}

		bool IsDelegateBridgeKind(EScriptTypeKind Kind)
		{
			return Kind == EScriptTypeKind::Delegate || Kind == EScriptTypeKind::DelegateSingle;
		}

		const FProperty* GetContextProperty(const FRsValueContext& Context)
		{
			return static_cast<const FProperty*>(Context.Descriptor);
		}

		bool BridgeReadLeaf(const FRsValueContext& Context, const FRsValueSlot& Slot,
			FRsValuePayload& Out, FRsValueError& Error);
		bool BridgeWriteLeaf(const FRsValueContext& Context, FRsValueSlot& Slot,
			const FRsValuePayload& Value, FRsValueError& Error);
		bool BridgeCloneLeaf(const FRsValueContext& Context, const FRsValueSlot& Source,
			FRsValueSlot& Destination, FRsValueError& Error);

		FRsValueCodec MakeBridgeLeafCodec(EScriptTypeKind Kind)
		{
			FRsValueCodec Codec;
			Codec.Kind = Kind;
			Codec.Size = 0;
			Codec.Alignment = 1;
			Codec.Flags = ECodecFlags::Leaf | ECodecFlags::HostManaged;
			if (IsTextBridgeKind(Kind))
			{
				Codec.Flags |= ECodecFlags::Text | ECodecFlags::Dynamic;
			}
			if (IsDelegateBridgeKind(Kind))
			{
				Codec.Flags |= ECodecFlags::Delegate;
			}
			Codec.Read = &BridgeReadLeaf;
			Codec.Write = &BridgeWriteLeaf;
			Codec.Clone = &BridgeCloneLeaf;
			return Codec;
		}

#define RUREAL_SCRIPT_TYPE(KindName, RustConstant, Tag, Reflection, Aliases) \
		const FRsValueCodec GBridge##KindName##Codec = MakeBridgeLeafCodec(EScriptTypeKind::KindName);
#include "../../../../Rust/crates/rureal-sys/script_types.inl"
#undef RUREAL_SCRIPT_TYPE

		struct FBridgeCodecEntry
		{
			EScriptTypeKind Kind;
			const FRsValueCodec* Codec;
		};

		const FBridgeCodecEntry GBridgeCodecEntries[] = {
#define RUREAL_SCRIPT_TYPE(KindName, RustConstant, Tag, Reflection, Aliases) \
			{EScriptTypeKind::KindName, &GBridge##KindName##Codec},
#include "../../../../Rust/crates/rureal-sys/script_types.inl"
#undef RUREAL_SCRIPT_TYPE
		};

		bool BridgeReadLeaf(const FRsValueContext& Context, const FRsValueSlot& Slot,
			FRsValuePayload& Out, FRsValueError& Error)
		{
			const FProperty* Property = GetContextProperty(Context);
			const FRsValueCodec* Codec = Context.Codec;
			if (Property == nullptr || Codec == nullptr || Slot.Data == nullptr)
			{
				Error.Set(EResult::InvalidArgument, "bridge read requires property, codec and slot.", Codec);
				return false;
			}
			uint8* Data = static_cast<uint8*>(Slot.Data);
			const EScriptTypeKind Kind = Codec->Kind;
			EValueMode Mode = Context.Mode;
			if (Mode == EValueMode::Default)
			{
				if (IsTextBridgeKind(Kind))
				{
					Mode = EValueMode::Text;
				}
				else if (IsObjectBridgeKind(Kind))
				{
					Mode = EValueMode::Object;
				}
				else
				{
					Mode = EValueMode::Bits;
				}
			}

			if (IsScalarBridgeKind(Kind))
			{
				if (Mode == EValueMode::Number)
				{
					Out.Number = Rureal::Script::GetValueNumber(
						const_cast<FProperty*>(Property), Data, static_cast<uint32>(Kind));
					Out.bIsSet = true;
					return true;
				}
				if (Mode == EValueMode::Bits)
				{
					uint64 Bits = 0;
					if (!Rureal::Script::TryGetValueBits(
						const_cast<FProperty*>(Property), Data, static_cast<uint32>(Kind), Bits))
					{
						Error.Set(EResult::EntryFailed, "property bit read failed.", Codec);
						return false;
					}
					Out.Bits = Bits;
					Out.bIsSet = true;
					return true;
				}
				if (Mode == EValueMode::ExactBits)
				{
					uint64 Bits = 0;
					if (!ReadExactScalarBits(Property, Kind, Data, Bits))
					{
						Error.Set(EResult::EntryFailed, "exact scalar bit read failed.", Codec);
						return false;
					}
					Out.Bits = Bits;
					Out.bIsSet = true;
					return true;
				}
				Error.Set(EResult::InvalidArgument, "scalar read mode is not supported.", Codec);
				return false;
			}

			if (IsTextBridgeKind(Kind))
			{
				if (Mode == EValueMode::ExactText)
				{
					const int32 Length = ReadExactTextValue(Property, Data, Kind, Out.OutText, Out.Capacity);
					if (Length < 0)
					{
						Error.Set(EResult::EntryFailed, "exact text read failed.", Codec);
						return false;
					}
					Out.TextLength = Length;
					Out.Count = Length;
					Out.bIsSet = true;
					return true;
				}
				if (Mode == EValueMode::Text || Mode == EValueMode::Default)
				{
					const int32 Length = Rureal::Script::GetValueString(
						const_cast<FProperty*>(Property), Data, Out.OutText, Out.Capacity);
					if (Length < 0)
					{
						Error.Set(EResult::EntryFailed, "text read failed.", Codec);
						return false;
					}
					Out.TextLength = Length;
					Out.Count = Length;
					Out.bIsSet = true;
					return true;
				}
				Error.Set(EResult::InvalidArgument, "text read mode is not supported.", Codec);
				return false;
			}

			if (IsObjectBridgeKind(Kind))
			{
				if (Mode == EValueMode::ExactObject)
				{
					uint64 Id = 0;
					if (ReadExactObjectValue(Property, Data, Kind, Id) < 0)
					{
						Error.Set(EResult::EntryFailed, "exact object read failed.", Codec);
						return false;
					}
					Out.ObjectId = Id;
					Out.Bits = Id;
					Out.bIsSet = true;
					return true;
				}
				if (Mode == EValueMode::Object || Mode == EValueMode::Default)
				{
					UObject* Value = Rureal::Script::GetObjectFromValue(const_cast<FProperty*>(Property), Data);
					Out.ObjectId = Value != nullptr ? MakeObjectId(Value) : 0;
					Out.Bits = Out.ObjectId;
					Out.bIsSet = true;
					return true;
				}
				Error.Set(EResult::InvalidArgument, "object read mode is not supported.", Codec);
				return false;
			}

			if (IsDelegateBridgeKind(Kind))
			{
				Error.Set(EResult::EntryFailed, "delegate values are read through delegate operations.", Codec);
				return false;
			}

			Error.Set(EResult::InvalidArgument, "bridge kind has no leaf read operation.", Codec);
			return false;
		}

		bool BridgeWriteLeaf(const FRsValueContext& Context, FRsValueSlot& Slot,
			const FRsValuePayload& Value, FRsValueError& Error)
		{
			const FProperty* Property = GetContextProperty(Context);
			const FRsValueCodec* Codec = Context.Codec;
			if (Property == nullptr || Codec == nullptr || Slot.Data == nullptr)
			{
				Error.Set(EResult::InvalidArgument, "bridge write requires property, codec and slot.", Codec);
				return false;
			}
			uint8* Data = static_cast<uint8*>(Slot.Data);
			const EScriptTypeKind Kind = Codec->Kind;
			EValueMode Mode = Context.Mode;
			if (Mode == EValueMode::Default)
			{
				if (IsTextBridgeKind(Kind))
				{
					Mode = EValueMode::Text;
				}
				else if (IsObjectBridgeKind(Kind))
				{
					Mode = EValueMode::Object;
				}
				else if (Kind == EScriptTypeKind::Float || Kind == EScriptTypeKind::Double)
				{
					Mode = EValueMode::Number;
				}
				else
				{
					Mode = EValueMode::Bits;
				}
			}

			if (IsScalarBridgeKind(Kind))
			{
				if (Mode == EValueMode::Number)
				{
					return Rureal::Script::SetValueNumber(
						const_cast<FProperty*>(Property), Data, static_cast<uint32>(Kind), Value.Number);
				}
				if (Mode == EValueMode::Bits)
				{
					return Rureal::Script::SetValueBits(
						const_cast<FProperty*>(Property), Data, static_cast<uint32>(Kind), Value.Bits);
				}
				Error.Set(EResult::InvalidArgument, "scalar write mode is not supported.", Codec);
				return false;
			}

			if (IsTextBridgeKind(Kind))
			{
				if (Mode != EValueMode::Text && Mode != EValueMode::Default)
				{
					Error.Set(EResult::InvalidArgument, "text write mode is not supported.", Codec);
					return false;
				}
				if (Value.Text == nullptr)
				{
					Error.Set(EResult::InvalidArgument, "text write requires an input string.", Codec);
					return false;
				}
				return Rureal::Script::SetValueString(const_cast<FProperty*>(Property), Data, Value.Text);
			}

			if (IsObjectBridgeKind(Kind))
			{
				if (Mode != EValueMode::Object && Mode != EValueMode::Default)
				{
					Error.Set(EResult::InvalidArgument, "object write mode is not supported.", Codec);
					return false;
				}
				return Rureal::Script::SetObjectIdOnValue(
					const_cast<FProperty*>(Property), Data, Value.ObjectId);
			}

			if (IsDelegateBridgeKind(Kind))
			{
				Error.Set(EResult::EntryFailed, "delegate values are written through delegate operations.", Codec);
				return false;
			}

			Error.Set(EResult::InvalidArgument, "bridge kind has no leaf write operation.", Codec);
			return false;
		}

		bool BridgeCloneLeaf(const FRsValueContext& Context, const FRsValueSlot& Source,
			FRsValueSlot& Destination, FRsValueError& Error)
		{
			const FProperty* Property = GetContextProperty(Context);
			if (Property == nullptr || Context.Codec == nullptr
				|| Source.Data == nullptr || Destination.Data == nullptr)
			{
				Error.Set(EResult::InvalidArgument, "bridge clone requires property, codec and slots.", Context.Codec);
				return false;
			}
			if (Source.Data != Destination.Data)
			{
				FProperty* MutableProperty = const_cast<FProperty*>(Property);
				MutableProperty->CopyCompleteValue(static_cast<uint8*>(Destination.Data), Source.Data);
			}
			return true;
		}

		bool BridgeCompositeClone(const FRsValueContext& Context, const FRsValueSlot& Source,
			FRsValueSlot& Destination, FRsValueError& Error)
		{
			return BridgeCloneLeaf(Context, Source, Destination, Error);
		}

		const FProperty* PropertyFromContext(const FRsValueContext& Context)
		{
			return static_cast<const FProperty*>(Context.Descriptor);
		}

		bool BridgeOptionalRead(const FRsValueContext& Context, const FRsValueSlot& Slot,
			FRsValuePayload& Out, FRsValueError& Error)
		{
			const FProperty* Property = PropertyFromContext(Context);
			const FOptionalProperty* Optional = CastField<FOptionalProperty>(const_cast<FProperty*>(Property));
			if (Optional == nullptr || Context.Codec == nullptr || Context.Codec->Element == nullptr
				|| Slot.Data == nullptr)
			{
				Error.Set(EResult::InvalidArgument, "optional read requires optional property, element codec and slot.", Context.Codec);
				return false;
			}
			uint8* Data = static_cast<uint8*>(Slot.Data);
			const bool bSet = Optional->IsSet(Data);
			Out.bIsSet = bSet;
			if (Context.Mode == EValueMode::Presence)
			{
				return true;
			}
			if (!bSet)
			{
				if (Context.Mode == EValueMode::Bits || Context.Mode == EValueMode::ExactBits)
				{
					Error.Set(EResult::EntryFailed, "optional value is unset.", Context.Codec);
					return false;
				}
				Out.Number = 0.0;
				Out.ObjectId = 0;
				Out.TextLength = 0;
				Out.Count = 0;
				return true;
			}
			const void* Value = Optional->GetValuePointerForReadIfSet(Data);
			if (Value == nullptr)
			{
				Error.Set(EResult::EntryFailed, "optional value pointer is unavailable.", Context.Codec);
				return false;
			}
			FRsValueContext ElementContext;
			ElementContext.Codec = Context.Codec->Element;
			ElementContext.Mode = Context.Mode;
			ElementContext.Descriptor = Optional->GetValueProperty();
			ElementContext.Host = Context.Host;
			ElementContext.Index = Context.Index;
			ElementContext.Access = Context.Access;
			FRsValueSlot ElementSlot;
			ElementSlot.Data = const_cast<void*>(Value);
			ElementSlot.Codec = Context.Codec->Element;
			FRsValuePayload ElementPayload;
			ElementPayload.OutText = Out.OutText;
			ElementPayload.Capacity = Out.Capacity;
			if (!ReadValue(ElementContext, ElementSlot, ElementPayload, Error))
			{
				return false;
			}
			Out.Bits = ElementPayload.Bits;
			Out.Number = ElementPayload.Number;
			Out.ObjectId = ElementPayload.ObjectId;
			Out.TextLength = ElementPayload.TextLength;
			Out.Count = ElementPayload.Count;
			Out.bIsSet = true;
			return true;
		}

		bool BridgeOptionalWrite(const FRsValueContext& Context, FRsValueSlot& Slot,
			const FRsValuePayload& Value, FRsValueError& Error)
		{
			const FProperty* Property = PropertyFromContext(Context);
			FOptionalProperty* Optional = CastField<FOptionalProperty>(const_cast<FProperty*>(Property));
			if (Optional == nullptr || Context.Codec == nullptr || Context.Codec->Element == nullptr
				|| Slot.Data == nullptr)
			{
				Error.Set(EResult::InvalidArgument, "optional write requires optional property, element codec and slot.", Context.Codec);
				return false;
			}
			uint8* Data = static_cast<uint8*>(Slot.Data);
			if (!Value.bIsSet)
			{
				Optional->MarkUnset(Data);
				return true;
			}
			void* Pending = Optional->AllocateAndInitializeValue();
			if (Pending == nullptr)
			{
				Error.Set(EResult::EntryFailed, "optional staging allocation failed.", Context.Codec);
				return false;
			}
			if (Optional->IsSet(Data))
			{
				Optional->CopyCompleteValue(Pending, Data);
			}
			uint8* PendingValue = static_cast<uint8*>(Optional->MarkSetAndGetInitializedValuePointerToReplace(Pending));
			if (PendingValue == nullptr)
			{
				Optional->DestroyAndFreeValue(Pending);
				Error.Set(EResult::EntryFailed, "optional staging value is unavailable.", Context.Codec);
				return false;
			}
			FRsValueContext ElementContext;
			ElementContext.Codec = Context.Codec->Element;
			ElementContext.Mode = Context.Mode;
			ElementContext.Descriptor = Optional->GetValueProperty();
			ElementContext.Host = Context.Host;
			ElementContext.Index = Context.Index;
			ElementContext.Access = Context.Access;
			FRsValueSlot ElementSlot;
			ElementSlot.Data = PendingValue;
			ElementSlot.Codec = Context.Codec->Element;
			const bool bApplied = WriteValue(ElementContext, ElementSlot, Value, Error);
			if (bApplied)
			{
				Optional->CopyCompleteValue(Data, Pending);
			}
			Optional->DestroyAndFreeValue(Pending);
			return bApplied;
		}

		bool BridgeOptionalClone(const FRsValueContext& Context, const FRsValueSlot& Source,
			FRsValueSlot& Destination, FRsValueError& Error)
		{
			return BridgeCompositeClone(Context, Source, Destination, Error);
		}

		bool BridgeArrayRead(const FRsValueContext& Context, const FRsValueSlot& Slot,
			FRsValuePayload& Out, FRsValueError& Error)
		{
			const FArrayProperty* Array = CastField<FArrayProperty>(
				const_cast<FProperty*>(PropertyFromContext(Context)));
			if (Array == nullptr || Slot.Data == nullptr)
			{
				Error.Set(EResult::InvalidArgument, "array read requires array property and slot.", Context.Codec);
				return false;
			}
			Out.Count = FScriptArrayHelper(const_cast<FArrayProperty*>(Array), static_cast<uint8*>(Slot.Data)).Num();
			Out.Bits = static_cast<uint64>(Out.Count);
			Out.bIsSet = true;
			return true;
		}

		bool BridgeArrayWrite(const FRsValueContext& Context, FRsValueSlot& Slot,
			const FRsValuePayload& Value, FRsValueError& Error)
		{
			(void)Slot;
			(void)Value;
			Error.Set(EResult::EntryFailed, "array writes use ContainerOp or CloneValue.", Context.Codec);
			return false;
		}

		bool BridgeArrayContainer(const FRsValueContext& Context, const FRsValueSlot& Slot,
			FRsValueContainerRequest& Request, FRsValueError& Error)
		{
			FArrayProperty* Array = CastField<FArrayProperty>(
				const_cast<FProperty*>(PropertyFromContext(Context)));
			if (Array == nullptr || Slot.Data == nullptr || Context.Codec == nullptr
				|| Context.Codec->Element == nullptr)
			{
				Error.Set(EResult::InvalidArgument, "array container operation requires property, codec and slot.", Context.Codec);
				return false;
			}
			FScriptArrayHelper Helper(Array, static_cast<uint8*>(Slot.Data));
			switch (Request.Op)
			{
			case ERsContainerOp::Length:
				Request.OutCount = Helper.Num();
				return true;
			case ERsContainerOp::Resize:
				if (Request.Length < 0)
				{
					Error.Set(EResult::InvalidArgument, "array resize length is negative.", Context.Codec, Request.Length);
					return false;
				}
				Helper.Resize(Request.Length);
				return true;
			case ERsContainerOp::Clear:
				Helper.EmptyValues();
				return true;
			case ERsContainerOp::GetEntry:
				if (!Helper.IsValidIndex(Request.Index))
				{
					Error.Set(EResult::EntryFailed, "array entry index is out of range.", Context.Codec, Request.Index);
					return false;
				}
				Request.Entry.Data = Helper.GetRawPtr(Request.Index);
				Request.Entry.Codec = Context.Codec->Element;
				Request.Entry.Size = 0;
				return true;
			default:
				Error.Set(EResult::EntryFailed, "array container operation is not supported by the bridge.", Context.Codec, Request.Index);
				return false;
			}
		}

		bool BridgeMapRead(const FRsValueContext& Context, const FRsValueSlot& Slot,
			FRsValuePayload& Out, FRsValueError& Error)
		{
			const FMapProperty* Map = CastField<FMapProperty>(
				const_cast<FProperty*>(PropertyFromContext(Context)));
			if (Map == nullptr || Slot.Data == nullptr)
			{
				Error.Set(EResult::InvalidArgument, "map read requires map property and slot.", Context.Codec);
				return false;
			}
			Out.Count = FScriptMapHelper(const_cast<FMapProperty*>(Map), static_cast<uint8*>(Slot.Data)).Num();
			Out.Bits = static_cast<uint64>(Out.Count);
			Out.bIsSet = true;
			return true;
		}

		bool BridgeMapWrite(const FRsValueContext& Context, FRsValueSlot& Slot,
			const FRsValuePayload& Value, FRsValueError& Error)
		{
			(void)Slot;
			(void)Value;
			Error.Set(EResult::EntryFailed, "map writes use ContainerOp or CloneValue.", Context.Codec);
			return false;
		}

		bool BridgeMapContainer(const FRsValueContext& Context, const FRsValueSlot& Slot,
			FRsValueContainerRequest& Request, FRsValueError& Error)
		{
			FMapProperty* Map = CastField<FMapProperty>(
				const_cast<FProperty*>(PropertyFromContext(Context)));
			if (Map == nullptr || Slot.Data == nullptr || Context.Codec == nullptr
				|| Context.Codec->Element == nullptr || Context.Codec->Key == nullptr)
			{
				Error.Set(EResult::InvalidArgument, "map container operation requires property, codec and slot.", Context.Codec);
				return false;
			}
			FScriptMapHelper Helper(Map, static_cast<uint8*>(Slot.Data));
			switch (Request.Op)
			{
			case ERsContainerOp::Length:
				Request.OutCount = Helper.Num();
				return true;
			case ERsContainerOp::Clear:
				Helper.EmptyValues();
				return true;
			case ERsContainerOp::GetEntry:
			{
				const int32 Internal = Helper.FindInternalIndex(Request.Index);
				if (Internal == INDEX_NONE)
				{
					Error.Set(EResult::EntryFailed, "map entry index is out of range.", Context.Codec, Request.Index);
					return false;
				}
				if (Request.Access == PathSide::Key)
				{
					Request.Entry.Data = Helper.GetKeyPtr(Internal);
					Request.Entry.Codec = Context.Codec->Key;
				}
				else
				{
					Request.Entry.Data = Helper.GetValuePtr(Internal);
					Request.Entry.Codec = Context.Codec->Element;
				}
				Request.Entry.Size = 0;
				return true;
			}
			default:
				Error.Set(EResult::EntryFailed, "map container operation is not supported by the bridge.", Context.Codec, Request.Index);
				return false;
			}
		}

		bool BridgeSetRead(const FRsValueContext& Context, const FRsValueSlot& Slot,
			FRsValuePayload& Out, FRsValueError& Error)
		{
			const FSetProperty* Set = CastField<FSetProperty>(
				const_cast<FProperty*>(PropertyFromContext(Context)));
			if (Set == nullptr || Slot.Data == nullptr)
			{
				Error.Set(EResult::InvalidArgument, "set read requires set property and slot.", Context.Codec);
				return false;
			}
			Out.Count = FScriptSetHelper(const_cast<FSetProperty*>(Set), static_cast<uint8*>(Slot.Data)).Num();
			Out.Bits = static_cast<uint64>(Out.Count);
			Out.bIsSet = true;
			return true;
		}

		bool BridgeSetWrite(const FRsValueContext& Context, FRsValueSlot& Slot,
			const FRsValuePayload& Value, FRsValueError& Error)
		{
			(void)Slot;
			(void)Value;
			Error.Set(EResult::EntryFailed, "set writes use ContainerOp or CloneValue.", Context.Codec);
			return false;
		}

		bool BridgeSetContainer(const FRsValueContext& Context, const FRsValueSlot& Slot,
			FRsValueContainerRequest& Request, FRsValueError& Error)
		{
			FSetProperty* Set = CastField<FSetProperty>(
				const_cast<FProperty*>(PropertyFromContext(Context)));
			if (Set == nullptr || Slot.Data == nullptr || Context.Codec == nullptr
				|| Context.Codec->Element == nullptr)
			{
				Error.Set(EResult::InvalidArgument, "set container operation requires property, codec and slot.", Context.Codec);
				return false;
			}
			FScriptSetHelper Helper(Set, static_cast<uint8*>(Slot.Data));
			switch (Request.Op)
			{
			case ERsContainerOp::Length:
				Request.OutCount = Helper.Num();
				return true;
			case ERsContainerOp::Clear:
				Helper.EmptyElements();
				return true;
			case ERsContainerOp::GetEntry:
			{
				const int32 Internal = Helper.FindInternalIndex(Request.Index);
				if (Internal == INDEX_NONE)
				{
					Error.Set(EResult::EntryFailed, "set entry index is out of range.", Context.Codec, Request.Index);
					return false;
				}
				Request.Entry.Data = Helper.GetElementPtr(Internal);
				Request.Entry.Codec = Context.Codec->Element;
				Request.Entry.Size = 0;
				return true;
			}
			default:
				Error.Set(EResult::EntryFailed, "set container operation is not supported by the bridge.", Context.Codec, Request.Index);
				return false;
			}
		}

		bool BridgeStructRead(const FRsValueContext& Context, const FRsValueSlot& Slot,
			FRsValuePayload& Out, FRsValueError& Error)
		{
			(void)Slot;
			(void)Out;
			Error.Set(EResult::EntryFailed, "host struct values are read through field codecs.", Context.Codec);
			return false;
		}

		bool BridgeStructWrite(const FRsValueContext& Context, FRsValueSlot& Slot,
			const FRsValuePayload& Value, FRsValueError& Error)
		{
			(void)Slot;
			(void)Value;
			Error.Set(EResult::EntryFailed, "host struct values are written through field codecs.", Context.Codec);
			return false;
		}

		// ---------------------------------------------------------------------
		// 精确反射类型表与读取器
		// ---------------------------------------------------------------------

		struct FPropertyClassEntry
		{
			const FFieldClass* PropertyClass;
			EScriptTypeKind Kind;
		};

		const FPropertyClassEntry GScalarPropertyClasses[] = {
			{FInt8Property::StaticClass(), EScriptTypeKind::Int8},
			{FInt16Property::StaticClass(), EScriptTypeKind::Int16},
			{FUInt16Property::StaticClass(), EScriptTypeKind::UInt16},
			{FIntProperty::StaticClass(), EScriptTypeKind::Int32},
			{FUInt32Property::StaticClass(), EScriptTypeKind::UInt32},
			{FInt64Property::StaticClass(), EScriptTypeKind::Int64},
			{FUInt64Property::StaticClass(), EScriptTypeKind::UInt64},
			{FFloatProperty::StaticClass(), EScriptTypeKind::Float},
			{FDoubleProperty::StaticClass(), EScriptTypeKind::Double},
			{FBoolProperty::StaticClass(), EScriptTypeKind::Bool},
		};

		const FPropertyClassEntry GTextPropertyClasses[] = {
			{FStrProperty::StaticClass(), EScriptTypeKind::String},
			{FNameProperty::StaticClass(), EScriptTypeKind::Name},
			{FTextProperty::StaticClass(), EScriptTypeKind::Text},
			{FUtf8StrProperty::StaticClass(), EScriptTypeKind::Utf8String},
			{FSoftObjectProperty::StaticClass(), EScriptTypeKind::SoftObject},
			{FSoftClassProperty::StaticClass(), EScriptTypeKind::SoftClass},
		};

		const FPropertyClassEntry GObjectPropertyClasses[] = {
			{FObjectProperty::StaticClass(), EScriptTypeKind::Object},
			{FClassProperty::StaticClass(), EScriptTypeKind::Class},
			{FInterfaceProperty::StaticClass(), EScriptTypeKind::Interface},
			{FWeakObjectProperty::StaticClass(), EScriptTypeKind::WeakObject},
			{FLazyObjectProperty::StaticClass(), EScriptTypeKind::LazyObject},
		};

		bool MatchesPropertyTable(const FProperty* Property, EScriptTypeKind Kind,
			const FPropertyClassEntry* Entries, int32 Count)
		{
			if (Property == nullptr || Property->ArrayDim != 1)
			{
				return false;
			}
			for (int32 Index = 0; Index < Count; ++Index)
			{
				if (Entries[Index].Kind == Kind)
				{
					return Property->GetClass() == Entries[Index].PropertyClass;
				}
			}
			return false;
		}

		template <typename PropertyType>
		bool ReadExactIntegerProperty(const FProperty* Property, const void* Value, uint64& OutBits)
		{
			const PropertyType* Typed = CastField<PropertyType>(const_cast<FProperty*>(Property));
			if (Typed == nullptr || Typed->ArrayDim != 1 || Value == nullptr)
			{
				return false;
			}
			OutBits = static_cast<uint64>(Typed->GetPropertyValue(Value));
			return true;
		}

		bool ReadExactFloatProperty(const FProperty* Property, const void* Value, uint64& OutBits)
		{
			const FFloatProperty* Typed = CastField<FFloatProperty>(const_cast<FProperty*>(Property));
			if (Typed == nullptr || Typed->ArrayDim != 1 || Value == nullptr)
			{
				return false;
			}
			uint32 Bits = 0;
			FMemory::Memcpy(&Bits, Value, sizeof(Bits));
			OutBits = Bits;
			return true;
		}

		bool ReadExactDoubleProperty(const FProperty* Property, const void* Value, uint64& OutBits)
		{
			const FDoubleProperty* Typed = CastField<FDoubleProperty>(const_cast<FProperty*>(Property));
			if (Typed == nullptr || Typed->ArrayDim != 1 || Value == nullptr)
			{
				return false;
			}
			uint64 Bits = 0;
			FMemory::Memcpy(&Bits, Value, sizeof(Bits));
			OutBits = Bits;
			return true;
		}

		struct FExactScalarReadEntry
		{
			EScriptTypeKind Kind;
			bool (*Read)(const FProperty* Property, const void* Value, uint64& OutBits);
		};

		const FExactScalarReadEntry GExactScalarReads[] = {
			{EScriptTypeKind::Int8, &ReadExactIntegerProperty<FInt8Property>},
			{EScriptTypeKind::UInt8, &ReadExactIntegerProperty<FByteProperty>},
			{EScriptTypeKind::Int16, &ReadExactIntegerProperty<FInt16Property>},
			{EScriptTypeKind::UInt16, &ReadExactIntegerProperty<FUInt16Property>},
			{EScriptTypeKind::Int32, &ReadExactIntegerProperty<FIntProperty>},
			{EScriptTypeKind::UInt32, &ReadExactIntegerProperty<FUInt32Property>},
			{EScriptTypeKind::Int64, &ReadExactIntegerProperty<FInt64Property>},
			{EScriptTypeKind::UInt64, &ReadExactIntegerProperty<FUInt64Property>},
			{EScriptTypeKind::Bool, &ReadExactIntegerProperty<FBoolProperty>},
			{EScriptTypeKind::Float, &ReadExactFloatProperty},
			{EScriptTypeKind::Double, &ReadExactDoubleProperty},
		};

		int32 CopyExactTextBytes(const void* Bytes, int32 Length, ANSICHAR* Out, int32 Capacity)
		{
			if (Out != nullptr && Capacity > Length)
			{
				if (Length > 0)
				{
					FMemory::Memcpy(Out, Bytes, Length);
				}
				Out[Length] = '\0';
			}
			return Length;
		}

		int32 CopyExactTextString(const FString& Value, ANSICHAR* Out, int32 Capacity)
		{
			const FTCHARToUTF8 Utf8(*Value, Value.Len());
			return CopyExactTextBytes(Utf8.Get(), Utf8.Length(), Out, Capacity);
		}

		int32 ReadExactTextString(const FProperty* Property, const void* Value, ANSICHAR* Out, int32 Capacity)
		{
			if (Property == nullptr || Property->GetClass() != FStrProperty::StaticClass() || Value == nullptr)
			{
				return -1;
			}
			const FStrProperty* Typed = static_cast<const FStrProperty*>(Property);
			return CopyExactTextString(Typed->GetPropertyValue(Value), Out, Capacity);
		}

		int32 ReadExactTextName(const FProperty* Property, const void* Value, ANSICHAR* Out, int32 Capacity)
		{
			if (Property == nullptr || Property->GetClass() != FNameProperty::StaticClass() || Value == nullptr)
			{
				return -1;
			}
			const FNameProperty* Typed = static_cast<const FNameProperty*>(Property);
			return CopyExactTextString(Typed->GetPropertyValue(Value).ToString(), Out, Capacity);
		}

		int32 ReadExactTextText(const FProperty* Property, const void* Value, ANSICHAR* Out, int32 Capacity)
		{
			if (Property == nullptr || Property->GetClass() != FTextProperty::StaticClass() || Value == nullptr)
			{
				return -1;
			}
			const FTextProperty* Typed = static_cast<const FTextProperty*>(Property);
			return Rureal::Script::CopyTextWire(Typed->GetPropertyValue(Value), Out, Capacity);
		}

		int32 ReadExactTextUtf8(const FProperty* Property, const void* Value, ANSICHAR* Out, int32 Capacity)
		{
			if (Property == nullptr || Property->GetClass() != FUtf8StrProperty::StaticClass() || Value == nullptr)
			{
				return -1;
			}
			const FUtf8StrProperty* Typed = static_cast<const FUtf8StrProperty*>(Property);
			const FUtf8String Utf8 = Typed->GetPropertyValue(Value);
			return CopyExactTextBytes(Utf8.GetCharArray().GetData(), Utf8.Len(), Out, Capacity);
		}

		int32 ReadExactTextSoft(const FProperty* Property, const void* Value, ANSICHAR* Out, int32 Capacity)
		{
			if (Property == nullptr || Property->GetClass() != FSoftObjectProperty::StaticClass() || Value == nullptr)
			{
				return -1;
			}
			const FSoftObjectProperty* Typed = static_cast<const FSoftObjectProperty*>(Property);
			return CopyExactTextString(Typed->GetPropertyValue(Value).ToString(), Out, Capacity);
		}

		int32 ReadExactTextSoftClass(const FProperty* Property, const void* Value, ANSICHAR* Out, int32 Capacity)
		{
			if (Property == nullptr || Property->GetClass() != FSoftClassProperty::StaticClass() || Value == nullptr)
			{
				return -1;
			}
			const FSoftObjectProperty* Typed = static_cast<const FSoftObjectProperty*>(Property);
			return CopyExactTextString(Typed->GetPropertyValue(Value).ToString(), Out, Capacity);
		}

		struct FExactTextReadEntry
		{
			EScriptTypeKind Kind;
			int32 (*Read)(const FProperty* Property, const void* Value, ANSICHAR* Out, int32 Capacity);
		};

		const FExactTextReadEntry GExactTextReads[] = {
			{EScriptTypeKind::String, &ReadExactTextString},
			{EScriptTypeKind::Name, &ReadExactTextName},
			{EScriptTypeKind::Text, &ReadExactTextText},
			{EScriptTypeKind::Utf8String, &ReadExactTextUtf8},
			{EScriptTypeKind::SoftObject, &ReadExactTextSoft},
			{EScriptTypeKind::SoftClass, &ReadExactTextSoftClass},
		};

		int32 ReadExactWeakOrLazyObject(const FProperty* Property, const void* Value, uint64& OutId)
		{
			if (Property == nullptr || Value == nullptr)
			{
				return -1;
			}
			const FObjectPropertyBase* Typed = static_cast<const FObjectPropertyBase*>(Property);
			UObject* Object = Typed->GetObjectPropertyValue(Value);
			if (Object == nullptr)
			{
				OutId = 0;
				return 1;
			}
			if (!IsValid(Object))
			{
				return -1;
			}
			const uint64 Id = MakeObjectId(Object);
			if (Id == 0)
			{
				return -1;
			}
			OutId = Id;
			return 1;
		}

		int32 ReadExactInterfaceObject(const FProperty* Property, const void* Value, uint64& OutId)
		{
			if (Property == nullptr || Value == nullptr)
			{
				return -1;
			}
			const FInterfaceProperty* Typed = static_cast<const FInterfaceProperty*>(Property);
			FScriptInterface Interface = Typed->GetPropertyValue(Value);
			TObjectPtr<UObject> Reference = Interface.GetObjectRef();
			const bool bExplicitNull = IsObjectHandleNull(Reference.GetHandle());
			UObject* Object = Reference.Get();
			if (Object == nullptr && (!bExplicitNull || Typed->HasAnyPropertyFlags(CPF_NonNullable)))
			{
				return -1;
			}
			if (Object == nullptr)
			{
				OutId = 0;
				return 1;
			}
			if (!IsValid(Object))
			{
				return -1;
			}
			const uint64 Id = MakeObjectId(Object);
			if (Id == 0)
			{
				return -1;
			}
			OutId = Id;
			return 1;
		}

		int32 ReadExactStrongObject(const FProperty* Property, const void* Value, uint64& OutId)
		{
			if (Property == nullptr || Value == nullptr)
			{
				return -1;
			}
			const FObjectProperty* Typed = static_cast<const FObjectProperty*>(Property);
			TObjectPtr<UObject> Reference = Typed->GetObjectPtrPropertyValue(Value);
			const bool bExplicitNull = IsObjectHandleNull(Reference.GetHandle());
			UObject* Object = Reference.Get();
			if (Object == nullptr && (!bExplicitNull || Typed->HasAnyPropertyFlags(CPF_NonNullable)))
			{
				return -1;
			}
			if (Object == nullptr)
			{
				OutId = 0;
				return 1;
			}
			if (!IsValid(Object))
			{
				return -1;
			}
			const uint64 Id = MakeObjectId(Object);
			if (Id == 0)
			{
				return -1;
			}
			OutId = Id;
			return 1;
		}

		struct FExactObjectReadEntry
		{
			EScriptTypeKind Kind;
			int32 (*Read)(const FProperty* Property, const void* Value, uint64& OutId);
		};

		const FExactObjectReadEntry GExactObjectReads[] = {
			{EScriptTypeKind::Object, &ReadExactStrongObject},
			{EScriptTypeKind::Class, &ReadExactStrongObject},
			{EScriptTypeKind::Interface, &ReadExactInterfaceObject},
			{EScriptTypeKind::WeakObject, &ReadExactWeakOrLazyObject},
			{EScriptTypeKind::LazyObject, &ReadExactWeakOrLazyObject},
		};

		// ---------------------------------------------------------------------
		// 属性 codec 缓存与组合
		// ---------------------------------------------------------------------

		FRsValueCodecArena GPropertyCodecArena;
		TMap<const FProperty*, const FRsValueCodec*> GPropertyCodecCache;
		uint64 GPropertyCodecGeneration = 0;

		EScriptTypeKind ClassifyPropertyKind(const FProperty* Property)
		{
			if (Property == nullptr || Property->ArrayDim != 1)
			{
				return static_cast<EScriptTypeKind>(0);
			}
			if (Property->GetClass() == FByteProperty::StaticClass())
			{
				return static_cast<const FByteProperty*>(Property)->Enum != nullptr
					? EScriptTypeKind::Enum : EScriptTypeKind::UInt8;
			}
			struct FKindEntry
			{
				const FFieldClass* PropertyClass;
				EScriptTypeKind Kind;
			};
			static const FKindEntry Entries[] = {
				{FInt8Property::StaticClass(), EScriptTypeKind::Int8},
				{FInt16Property::StaticClass(), EScriptTypeKind::Int16},
				{FUInt16Property::StaticClass(), EScriptTypeKind::UInt16},
				{FIntProperty::StaticClass(), EScriptTypeKind::Int32},
				{FUInt32Property::StaticClass(), EScriptTypeKind::UInt32},
				{FInt64Property::StaticClass(), EScriptTypeKind::Int64},
				{FUInt64Property::StaticClass(), EScriptTypeKind::UInt64},
				{FFloatProperty::StaticClass(), EScriptTypeKind::Float},
				{FDoubleProperty::StaticClass(), EScriptTypeKind::Double},
				{FBoolProperty::StaticClass(), EScriptTypeKind::Bool},
				{FStrProperty::StaticClass(), EScriptTypeKind::String},
				{FNameProperty::StaticClass(), EScriptTypeKind::Name},
				{FTextProperty::StaticClass(), EScriptTypeKind::Text},
				{FUtf8StrProperty::StaticClass(), EScriptTypeKind::Utf8String},
				{FFieldPathProperty::StaticClass(), EScriptTypeKind::FieldPath},
				{FObjectProperty::StaticClass(), EScriptTypeKind::Object},
				{FClassProperty::StaticClass(), EScriptTypeKind::Class},
				{FInterfaceProperty::StaticClass(), EScriptTypeKind::Interface},
				{FWeakObjectProperty::StaticClass(), EScriptTypeKind::WeakObject},
				{FLazyObjectProperty::StaticClass(), EScriptTypeKind::LazyObject},
				{FSoftObjectProperty::StaticClass(), EScriptTypeKind::SoftObject},
				{FSoftClassProperty::StaticClass(), EScriptTypeKind::SoftClass},
				{FEnumProperty::StaticClass(), EScriptTypeKind::Enum},
				{FStructProperty::StaticClass(), EScriptTypeKind::Struct},
				{FArrayProperty::StaticClass(), EScriptTypeKind::Array},
				{FMapProperty::StaticClass(), EScriptTypeKind::Map},
				{FSetProperty::StaticClass(), EScriptTypeKind::Set},
				{FOptionalProperty::StaticClass(), EScriptTypeKind::Optional},
				{FDelegateProperty::StaticClass(), EScriptTypeKind::DelegateSingle},
				{FMulticastInlineDelegateProperty::StaticClass(), EScriptTypeKind::Delegate},
				{FMulticastDelegateProperty::StaticClass(), EScriptTypeKind::Delegate},
				{FMulticastSparseDelegateProperty::StaticClass(), EScriptTypeKind::Delegate},
			};
			for (const FKindEntry& Entry : Entries)
			{
				if (Property->GetClass() == Entry.PropertyClass)
				{
					return Entry.Kind;
				}
			}
			return static_cast<EScriptTypeKind>(0);
		}

		const FRsValueCodec* BuildPropertyCodec(const FProperty* Property, FRsValueError& Error, int32 Depth)
		{
			constexpr int32 MaxDepth = 32;
			if (Property == nullptr || Depth > MaxDepth)
			{
				return nullptr;
			}
			if (const FOptionalProperty* Optional = CastField<FOptionalProperty>(const_cast<FProperty*>(Property)))
			{
				const FProperty* Inner = Optional->GetValueProperty();
				const FRsValueCodec* Element = BuildPropertyCodec(Inner, Error, Depth + 1);
				if (Element == nullptr)
				{
					return nullptr;
				}
				FRsValueCodec Prototype;
				Prototype.Kind = EScriptTypeKind::Optional;
				Prototype.Size = 0;
				Prototype.Alignment = 1;
				Prototype.Flags = ECodecFlags::Optional | ECodecFlags::HostManaged;
				Prototype.Read = &BridgeOptionalRead;
				Prototype.Write = &BridgeOptionalWrite;
				Prototype.Clone = &BridgeOptionalClone;
				Prototype.Element = Element;
				return GPropertyCodecArena.Allocate(Prototype, Error);
			}
			if (const FArrayProperty* Array = CastField<FArrayProperty>(const_cast<FProperty*>(Property)))
			{
				const FRsValueCodec* Element = BuildPropertyCodec(Array->Inner, Error, Depth + 1);
				if (Element == nullptr)
				{
					return nullptr;
				}
				FRsValueCodec Prototype;
				Prototype.Kind = EScriptTypeKind::Array;
				Prototype.Size = 0;
				Prototype.Alignment = 1;
				Prototype.Flags = ECodecFlags::Container | ECodecFlags::HostManaged;
				Prototype.Read = &BridgeArrayRead;
				Prototype.Write = &BridgeArrayWrite;
				Prototype.Clone = &BridgeCompositeClone;
				Prototype.Container = &BridgeArrayContainer;
				Prototype.Element = Element;
				return GPropertyCodecArena.Allocate(Prototype, Error);
			}
			if (const FMapProperty* Map = CastField<FMapProperty>(const_cast<FProperty*>(Property)))
			{
				const FRsValueCodec* Key = BuildPropertyCodec(Map->KeyProp, Error, Depth + 1);
				const FRsValueCodec* Value = BuildPropertyCodec(Map->ValueProp, Error, Depth + 1);
				if (Key == nullptr || Value == nullptr)
				{
					return nullptr;
				}
				FRsValueCodec Prototype;
				Prototype.Kind = EScriptTypeKind::Map;
				Prototype.Size = 0;
				Prototype.Alignment = 1;
				Prototype.Flags = ECodecFlags::Container | ECodecFlags::HostManaged;
				Prototype.Read = &BridgeMapRead;
				Prototype.Write = &BridgeMapWrite;
				Prototype.Clone = &BridgeCompositeClone;
				Prototype.Container = &BridgeMapContainer;
				Prototype.Element = Value;
				Prototype.Key = Key;
				return GPropertyCodecArena.Allocate(Prototype, Error);
			}
			if (const FSetProperty* Set = CastField<FSetProperty>(const_cast<FProperty*>(Property)))
			{
				const FRsValueCodec* Element = BuildPropertyCodec(Set->ElementProp, Error, Depth + 1);
				if (Element == nullptr)
				{
					return nullptr;
				}
				FRsValueCodec Prototype;
				Prototype.Kind = EScriptTypeKind::Set;
				Prototype.Size = 0;
				Prototype.Alignment = 1;
				Prototype.Flags = ECodecFlags::Container | ECodecFlags::HostManaged;
				Prototype.Read = &BridgeSetRead;
				Prototype.Write = &BridgeSetWrite;
				Prototype.Clone = &BridgeCompositeClone;
				Prototype.Container = &BridgeSetContainer;
				Prototype.Element = Element;
				return GPropertyCodecArena.Allocate(Prototype, Error);
			}
			if (CastField<FStructProperty>(const_cast<FProperty*>(Property)) != nullptr)
			{
				const FRsValueStructLayout* Layout = GPropertyCodecArena.AllocateStructLayout(
					nullptr, 0, 0, 1, Error);
				if (Layout == nullptr)
				{
					return nullptr;
				}
				FRsValueCodec Prototype;
				Prototype.Kind = EScriptTypeKind::Struct;
				Prototype.Size = 0;
				Prototype.Alignment = 1;
				Prototype.Flags = ECodecFlags::Struct | ECodecFlags::HostManaged;
				Prototype.Read = &BridgeStructRead;
				Prototype.Write = &BridgeStructWrite;
				Prototype.Clone = &BridgeCompositeClone;
				Prototype.StructLayout = Layout;
				return GPropertyCodecArena.Allocate(Prototype, Error);
			}
			const EScriptTypeKind Kind = ClassifyPropertyKind(Property);
			if (static_cast<uint32>(Kind) == 0)
			{
				return nullptr;
			}
			return GetKindCodec(Kind);
		}
	}

	const FRsValueCodec* GetKindCodec(EScriptTypeKind Kind)
	{
		switch (Kind)
		{
		case EScriptTypeKind::Struct:
		case EScriptTypeKind::Array:
		case EScriptTypeKind::Map:
		case EScriptTypeKind::Set:
		case EScriptTypeKind::Optional:
			return nullptr;
		default:
			break;
		}
		for (const FBridgeCodecEntry& Entry : GBridgeCodecEntries)
		{
			if (Entry.Kind == Kind)
			{
				return Entry.Codec;
			}
		}
		return nullptr;
	}

	const FRsValueCodec* GetPropertyCodec(const FProperty* Property)
	{
		if (Property == nullptr)
		{
			return nullptr;
		}
		const uint64 Generation = Rureal::Script::GetReflectionGeneration();
		if (Generation != GPropertyCodecGeneration)
		{
			GPropertyCodecArena.Reset();
			GPropertyCodecCache.Empty();
			GPropertyCodecGeneration = Generation;
		}
		if (const FRsValueCodec** Found = GPropertyCodecCache.Find(Property))
		{
			return *Found;
		}
		FRsValueError Error;
		const FRsValueCodec* Codec = BuildPropertyCodec(Property, Error, 0);
		if (Codec != nullptr)
		{
			GPropertyCodecCache.Add(Property, Codec);
		}
		return Codec;
	}

	void ResetPropertyCodecCache()
	{
		GPropertyCodecArena.Reset();
		GPropertyCodecCache.Empty();
		GPropertyCodecGeneration = Rureal::Script::GetReflectionGeneration();
	}

	bool PropertyMatchesScalarKind(const FProperty* Property, EScriptTypeKind Kind)
	{
		if (Property == nullptr || Property->ArrayDim != 1)
		{
			return false;
		}
		if (Kind == EScriptTypeKind::UInt8)
		{
			const FByteProperty* Byte = CastField<FByteProperty>(const_cast<FProperty*>(Property));
			return Byte != nullptr && Byte->Enum == nullptr && Property->GetClass() == FByteProperty::StaticClass();
		}
		return MatchesPropertyTable(Property, Kind, GScalarPropertyClasses,
			static_cast<int32>(sizeof(GScalarPropertyClasses) / sizeof(GScalarPropertyClasses[0])));
	}

	bool PropertyMatchesTextKind(const FProperty* Property, EScriptTypeKind Kind)
	{
		return MatchesPropertyTable(Property, Kind, GTextPropertyClasses,
			static_cast<int32>(sizeof(GTextPropertyClasses) / sizeof(GTextPropertyClasses[0])));
	}

	bool PropertyMatchesObjectKind(const FProperty* Property, EScriptTypeKind Kind)
	{
		return MatchesPropertyTable(Property, Kind, GObjectPropertyClasses,
			static_cast<int32>(sizeof(GObjectPropertyClasses) / sizeof(GObjectPropertyClasses[0])));
	}

	bool PropertyMatchesEnumProperty(const FProperty* Property)
	{
		if (Property == nullptr || Property->ArrayDim != 1)
		{
			return false;
		}
		if (const FEnumProperty* Enum = CastField<FEnumProperty>(const_cast<FProperty*>(Property)))
		{
			const FNumericProperty* Underlying = Enum->GetUnderlyingProperty();
			return Enum->GetEnum() != nullptr && Underlying != nullptr
				&& Underlying->ArrayDim == 1 && Underlying->IsInteger();
		}
		const FByteProperty* Byte = CastField<FByteProperty>(const_cast<FProperty*>(Property));
		return Byte != nullptr && Byte->Enum != nullptr;
	}

	bool ReadExactScalarBits(const FProperty* Property, EScriptTypeKind Kind, const void* Value, uint64& OutBits)
	{
		if (!PropertyMatchesScalarKind(Property, Kind))
		{
			return false;
		}
		for (const FExactScalarReadEntry& Entry : GExactScalarReads)
		{
			if (Entry.Kind == Kind)
			{
				return Entry.Read(Property, Value, OutBits);
			}
		}
		return false;
	}

	int32 ReadExactTextValue(const FProperty* Property, const void* Value, EScriptTypeKind Kind,
		ANSICHAR* Out, int32 Capacity)
	{
		if (!PropertyMatchesTextKind(Property, Kind))
		{
			return -1;
		}
		for (const FExactTextReadEntry& Entry : GExactTextReads)
		{
			if (Entry.Kind == Kind)
			{
				const int32 Length = Entry.Read(Property, Value, Out, Capacity);
				if (Length < 0 || Length == std::numeric_limits<int32>::max()
					|| (Out != nullptr && Capacity <= Length))
				{
					return -1;
				}
				return Length;
			}
		}
		return -1;
	}

	int32 ReadExactObjectValue(const FProperty* Property, const void* Value, EScriptTypeKind Kind, uint64& OutId)
	{
		if (!PropertyMatchesObjectKind(Property, Kind))
		{
			return -1;
		}
		for (const FExactObjectReadEntry& Entry : GExactObjectReads)
		{
			if (Entry.Kind == Kind)
			{
				return Entry.Read(Property, Value, OutId);
			}
		}
		return -1;
	}

	namespace LegacyBridge
	{
		double ReadNumber(const FProperty* Property, const uint8* Data, uint32 Kind)
		{
			const auto TypeKind = static_cast<EScriptTypeKind>(Kind);
			FRsValueContext Context;
			Context.Codec = GetKindCodec(TypeKind);
			Context.Mode = EValueMode::Number;
			Context.Descriptor = Property;
			FRsValueSlot Slot;
			Slot.Data = const_cast<uint8*>(Data);
			FRsValuePayload Payload;
			FRsValueError Error;
			if (!ReadValue(Context, Slot, Payload, Error))
			{
				return Rureal::Script::RequiresBitsForNumber(Property, Kind)
					? std::numeric_limits<double>::quiet_NaN() : 0.0;
			}
			return Payload.Number;
		}

		bool TryReadBits(const FProperty* Property, const uint8* Data, uint32 Kind, uint64& OutBits)
		{
			const auto TypeKind = static_cast<EScriptTypeKind>(Kind);
			FRsValueContext Context;
			Context.Codec = GetKindCodec(TypeKind);
			Context.Mode = EValueMode::Bits;
			Context.Descriptor = Property;
			FRsValueSlot Slot;
			Slot.Data = const_cast<uint8*>(Data);
			FRsValuePayload Payload;
			FRsValueError Error;
			if (!ReadValue(Context, Slot, Payload, Error))
			{
				return false;
			}
			OutBits = Payload.Bits;
			return true;
		}

		uint64 ReadBits(const FProperty* Property, const uint8* Data, uint32 Kind)
		{
			uint64 Bits = 0;
			return TryReadBits(Property, Data, Kind, Bits) ? Bits : 0;
		}

		int32 ReadString(const FProperty* Property, const uint8* Data, ANSICHAR* Out, int32 Capacity)
		{
			const EScriptTypeKind PropertyKind = ClassifyPropertyKind(Property);
			FRsValueContext Context;
			Context.Mode = EValueMode::Text;
			Context.Descriptor = Property;
			Context.Codec = GetKindCodec(IsTextBridgeKind(PropertyKind) ? PropertyKind : EScriptTypeKind::String);
			FRsValueSlot Slot;
			Slot.Data = const_cast<uint8*>(Data);
			FRsValuePayload Payload;
			Payload.OutText = Out;
			Payload.Capacity = Capacity;
			FRsValueError Error;
			if (!ReadValue(Context, Slot, Payload, Error))
			{
				return -1;
			}
			return Payload.TextLength;
		}

		uint64 ReadObjectId(const FProperty* Property, const uint8* Data)
		{
			const EScriptTypeKind Kind = ClassifyPropertyKind(Property);
			FRsValueContext Context;
			Context.Codec = GetKindCodec(IsObjectBridgeKind(Kind) ? Kind : EScriptTypeKind::Object);
			Context.Mode = EValueMode::Object;
			Context.Descriptor = Property;
			FRsValueSlot Slot;
			Slot.Data = const_cast<uint8*>(Data);
			FRsValuePayload Payload;
			FRsValueError Error;
			if (!ReadValue(Context, Slot, Payload, Error))
			{
				return 0;
			}
			return Payload.ObjectId;
		}

		bool WriteNumber(FProperty* Property, uint8* Data, uint32 Kind, double Value)
		{
			const auto TypeKind = static_cast<EScriptTypeKind>(Kind);
			FRsValueContext Context;
			Context.Codec = GetKindCodec(TypeKind);
			Context.Mode = EValueMode::Number;
			Context.Descriptor = Property;
			FRsValueSlot Slot = MakeValueSlot(Data);
			FRsValuePayload Payload;
			Payload.Number = Value;
			FRsValueError Error;
			return WriteValue(Context, Slot, Payload, Error);
		}

		bool WriteBits(FProperty* Property, uint8* Data, uint32 Kind, uint64 Value)
		{
			const auto TypeKind = static_cast<EScriptTypeKind>(Kind);
			FRsValueContext Context;
			Context.Codec = GetKindCodec(TypeKind);
			Context.Mode = EValueMode::Bits;
			Context.Descriptor = Property;
			FRsValueSlot Slot = MakeValueSlot(Data);
			FRsValuePayload Payload;
			Payload.Bits = Value;
			FRsValueError Error;
			return WriteValue(Context, Slot, Payload, Error);
		}

		bool WriteString(FProperty* Property, uint8* Data, const ANSICHAR* Value)
		{
			const EScriptTypeKind Kind = ClassifyPropertyKind(Property);
			FRsValueContext Context;
			Context.Codec = GetKindCodec(IsTextBridgeKind(Kind) ? Kind : EScriptTypeKind::String);
			Context.Mode = EValueMode::Text;
			Context.Descriptor = Property;
			FRsValueSlot Slot = MakeValueSlot(Data);
			FRsValuePayload Payload;
			Payload.Text = Value;
			FRsValueError Error;
			return WriteValue(Context, Slot, Payload, Error);
		}

		bool WriteObjectId(FProperty* Property, uint8* Data, uint64 ObjectId)
		{
			const EScriptTypeKind Kind = ClassifyPropertyKind(Property);
			FRsValueContext Context;
			Context.Codec = GetKindCodec(IsObjectBridgeKind(Kind) ? Kind : EScriptTypeKind::Object);
			Context.Mode = EValueMode::Object;
			Context.Descriptor = Property;
			FRsValueSlot Slot = MakeValueSlot(Data);
			FRsValuePayload Payload;
			Payload.ObjectId = ObjectId;
			FRsValueError Error;
			return WriteValue(Context, Slot, Payload, Error);
		}

		bool TryReadExactBits(const FProperty* Property, EScriptTypeKind Kind, const void* Value, uint64& OutBits)
		{
			FRsValueContext Context;
			Context.Codec = GetKindCodec(Kind);
			Context.Mode = EValueMode::ExactBits;
			Context.Descriptor = Property;
			FRsValueSlot Slot;
			Slot.Data = const_cast<void*>(Value);
			FRsValuePayload Payload;
			FRsValueError Error;
			if (!ReadValue(Context, Slot, Payload, Error))
			{
				return false;
			}
			OutBits = Payload.Bits;
			return true;
		}

		int32 ReadExactText(const FProperty* Property, const void* Value, EScriptTypeKind Kind,
			ANSICHAR* Out, int32 Capacity)
		{
			FRsValueContext Context;
			Context.Codec = GetKindCodec(Kind);
			Context.Mode = EValueMode::ExactText;
			Context.Descriptor = Property;
			FRsValueSlot Slot;
			Slot.Data = const_cast<void*>(Value);
			FRsValuePayload Payload;
			Payload.OutText = Out;
			Payload.Capacity = Capacity;
			FRsValueError Error;
			if (!ReadValue(Context, Slot, Payload, Error))
			{
				return -1;
			}
			return Payload.TextLength;
		}

		int32 ReadExactObject(const FProperty* Property, const void* Value, EScriptTypeKind Kind, uint64& OutId)
		{
			FRsValueContext Context;
			Context.Codec = GetKindCodec(Kind);
			Context.Mode = EValueMode::ExactObject;
			Context.Descriptor = Property;
			FRsValueSlot Slot;
			Slot.Data = const_cast<void*>(Value);
			FRsValuePayload Payload;
			FRsValueError Error;
			if (!ReadValue(Context, Slot, Payload, Error))
			{
				return -1;
			}
			OutId = Payload.ObjectId;
			return 1;
		}

		bool IsPresenceSet(const FProperty* Property, const uint8* Data)
		{
			if (Property == nullptr || Data == nullptr
				|| CastField<FOptionalProperty>(const_cast<FProperty*>(Property)) == nullptr)
			{
				return false;
			}
			FRsValueContext Context = MakePropertyContext(Property, EValueMode::Presence);
			if (Context.Codec == nullptr)
			{
				return false;
			}
			FRsValueSlot Slot;
			Slot.Data = const_cast<uint8*>(Data);
			FRsValuePayload Payload;
			FRsValueError Error;
			return ReadValue(Context, Slot, Payload, Error) && Payload.bIsSet;
		}

		bool ClearPresence(FProperty* Property, uint8* Data)
		{
			if (Property == nullptr || Data == nullptr
				|| CastField<FOptionalProperty>(Property) == nullptr)
			{
				return false;
			}
			FRsValueContext Context = MakePropertyContext(Property, EValueMode::Presence);
			if (Context.Codec == nullptr)
			{
				return false;
			}
			FRsValueSlot Slot = MakeValueSlot(Data);
			FRsValuePayload Payload;
			Payload.bIsSet = false;
			FRsValueError Error;
			return WriteValue(Context, Slot, Payload, Error);
		}

		bool ContainerLength(const FProperty* Property, uint8* Data, int32& OutCount)
		{
			OutCount = 0;
			if (Property == nullptr || Data == nullptr)
			{
				return false;
			}
			FRsValueContext Context = MakePropertyContext(Property, EValueMode::Default);
			if (Context.Codec == nullptr)
			{
				return false;
			}
			FRsValueSlot Slot = MakeValueSlot(Data);
			FRsValueContainerRequest Request;
			Request.Op = ERsContainerOp::Length;
			FRsValueError Error;
			if (!ContainerOp(Context, Slot, Request, Error))
			{
				return false;
			}
			OutCount = Request.OutCount;
			return true;
		}

		bool ContainerResize(FProperty* Property, uint8* Data, int32 Length)
		{
			if (Property == nullptr || Data == nullptr)
			{
				return false;
			}
			FRsValueContext Context = MakePropertyContext(Property, EValueMode::Default);
			if (Context.Codec == nullptr)
			{
				return false;
			}
			FRsValueSlot Slot = MakeValueSlot(Data);
			FRsValueContainerRequest Request;
			Request.Op = ERsContainerOp::Resize;
			Request.Length = Length;
			FRsValueError Error;
			return ContainerOp(Context, Slot, Request, Error);
		}

		bool ContainerClear(FProperty* Property, uint8* Data)
		{
			if (Property == nullptr || Data == nullptr)
			{
				return false;
			}
			FRsValueContext Context = MakePropertyContext(Property, EValueMode::Default);
			if (Context.Codec == nullptr)
			{
				return false;
			}
			FRsValueSlot Slot = MakeValueSlot(Data);
			FRsValueContainerRequest Request;
			Request.Op = ERsContainerOp::Clear;
			FRsValueError Error;
			return ContainerOp(Context, Slot, Request, Error);
		}
	}
}

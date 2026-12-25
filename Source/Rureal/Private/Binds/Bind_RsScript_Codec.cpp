#include "Binds/RsScriptAccess.h"
#include "Internal/RsRuntimeAccess.h"
#include "Interop/RsValueCodec.h"
#include "Interop/RsValueCodecRust.h"
#include "RsKeyedBinding.h"
#include "Runtime/RsObjectId.h"
#include "Types/RsValueCodecBuilder.h"

#include "UObject/Class.h"
#include "UObject/PropertyOptional.h"
#include "UObject/UnrealType.h"

DECLARE_RUREAL_BINDER_CONTINUATION(Bind_RsScript)
{
namespace ValueCodecNs = Rureal::Interop::ValueCodec;
using Rureal::Interop::EResult;
using Rureal::Interop::EScriptTypeKind;
using ValueCodecNs::EValueMode;
using ValueCodecNs::FRsValueCodec;
using ValueCodecNs::FRsValueCodecRegistry;
using ValueCodecNs::FRsValueContainerRequest;
using ValueCodecNs::FRsValueContext;
using ValueCodecNs::FRsValueError;
using ValueCodecNs::FRsValuePayload;
using ValueCodecNs::FRsValueSlot;
using ValueCodecNs::FRsValueStructField;

namespace
{
	bool FailValueCodec(FRsValueError* Error, EResult Code, const ANSICHAR* Message)
	{
		if (Error != nullptr)
		{
			Error->Clear();
			Error->Set(Code, Message);
		}
		return false;
	}

	bool ValidateCodecInputTree(const FRsValueCodec* Codec, FRsValueError& Error)
	{
		return ValueCodecNs::RustBridge::ValidateCodecTree(Codec, Error);
	}

	bool ValidateContextSlotCodecs(const FRsValueContext& Context, const FRsValueSlot& Slot, FRsValueError& Error)
	{
		return ValidateCodecInputTree(Context.Codec, Error) && ValidateCodecInputTree(Slot.Codec, Error);
	}

	bool ComposeContainerImpl(uint32 Kind, const FRsValueCodec* Element, const FRsValueCodec* Key,
		uint64 OwnerToken, const FRsValueCodec** OutCodec, FRsValueError* Error)
	{
		if (!IsInGameThread())
		{
			return FailValueCodec(Error, EResult::InvalidArgument, "value codec operations require the game thread.");
		}
		if (Error == nullptr)
		{
			return false;
		}
		if (OutCodec == nullptr)
		{
			return FailValueCodec(Error, EResult::InvalidArgument, "container composition requires an output codec pointer.");
		}
		*OutCodec = nullptr;
		Error->Clear();
		const EScriptTypeKind CodecKind = static_cast<EScriptTypeKind>(Kind);
		if (!ValueCodecNs::IsKnownCodecKind(CodecKind))
		{
			return FailValueCodec(Error, EResult::InvalidArgument, "unknown container codec kind.");
		}
		FRsValueCodecRegistry& Registry = ValueCodecNs::RustBridge::GetActiveRegistry(RsGetRuntimeHost(), OwnerToken);
		const FRsValueCodec* Codec = nullptr;
		switch (CodecKind)
		{
		case EScriptTypeKind::Optional:
			if (Key != nullptr)
			{
				return FailValueCodec(Error, EResult::InvalidArgument, "optional composition does not accept a key codec.");
			}
			if (!ValidateCodecInputTree(Element, *Error))
			{
				return false;
			}
			Codec = Registry.ComposeOptional(Element, *Error);
			break;
		case EScriptTypeKind::Array:
			if (Key != nullptr)
			{
				return FailValueCodec(Error, EResult::InvalidArgument, "array composition does not accept a key codec.");
			}
			if (!ValidateCodecInputTree(Element, *Error))
			{
				return false;
			}
			Codec = Registry.ComposeArray(Element, *Error);
			break;
		case EScriptTypeKind::Set:
			if (Key != nullptr)
			{
				return FailValueCodec(Error, EResult::InvalidArgument, "set composition does not accept a key codec.");
			}
			if (!ValidateCodecInputTree(Element, *Error))
			{
				return false;
			}
			Codec = Registry.ComposeSet(Element, *Error);
			break;
		case EScriptTypeKind::Map:
			if (Element == nullptr || Key == nullptr)
			{
				return FailValueCodec(Error, EResult::InvalidArgument, "map composition requires element and key codecs.");
			}
			if (!ValidateCodecInputTree(Key, *Error) || !ValidateCodecInputTree(Element, *Error))
			{
				return false;
			}
			Codec = Registry.ComposeMap(Key, Element, *Error);
			break;
		default:
			return FailValueCodec(Error, EResult::InvalidArgument,
				"container composition requires an optional, array, set or map kind.");
		}
		if (Codec == nullptr)
		{
			if (Error->IsOk())
			{
				Error->Set(EResult::EntryFailed, "container codec composition failed.");
			}
			return false;
		}
		*OutCodec = Codec;
		return true;
	}

	bool ComposeStructImpl(const FRsValueStructField* Fields, int32 Count, uint64 OwnerToken,
		const FRsValueCodec** OutCodec, FRsValueError* Error)
	{
		if (!IsInGameThread())
		{
			return FailValueCodec(Error, EResult::InvalidArgument, "value codec operations require the game thread.");
		}
		if (Error == nullptr)
		{
			return false;
		}
		if (OutCodec == nullptr)
		{
			return FailValueCodec(Error, EResult::InvalidArgument, "struct composition requires an output codec pointer.");
		}
		*OutCodec = nullptr;
		Error->Clear();
		if (Count < 0 || (Count > 0 && Fields == nullptr))
		{
			return FailValueCodec(Error, EResult::InvalidArgument, "struct composition input is malformed.");
		}
		for (int32 Index = 0; Index < Count; ++Index)
		{
			if (!ValidateCodecInputTree(Fields[Index].Codec, *Error))
			{
				return false;
			}
		}
		FRsValueCodecRegistry& Registry = ValueCodecNs::RustBridge::GetActiveRegistry(RsGetRuntimeHost(), OwnerToken);
		const FRsValueCodec* Codec = Registry.ComposeStruct(Fields, Count, *Error);
		if (Codec == nullptr)
		{
			if (Error->IsOk())
			{
				Error->Set(EResult::EntryFailed, "struct codec composition failed.");
			}
			return false;
		}
		*OutCodec = Codec;
		return true;
	}
}

bool ValueCodecGetBuiltin(uint32 Kind, const FRsValueCodec** OutCodec, FRsValueError* Error)
{
	if (!IsInGameThread())
	{
		return FailValueCodec(Error, EResult::InvalidArgument, "value codec operations require the game thread.");
	}
	if (Error == nullptr)
	{
		return false;
	}
	if (OutCodec == nullptr)
	{
		return FailValueCodec(Error, EResult::InvalidArgument, "builtin lookup requires an output codec pointer.");
	}
	*OutCodec = nullptr;
	Error->Clear();
	const EScriptTypeKind CodecKind = static_cast<EScriptTypeKind>(Kind);
	if (!ValueCodecNs::IsKnownCodecKind(CodecKind))
	{
		return FailValueCodec(Error, EResult::InvalidArgument, "unknown value codec kind.");
	}
	const FRsValueCodec* Codec = ValueCodecNs::GetBuiltinCodec(CodecKind);
	if (Codec == nullptr)
	{
		return FailValueCodec(Error, EResult::EntryFailed, "builtin value codec unavailable.");
	}
	*OutCodec = Codec;
	return true;
}

bool ValueCodecComposeContainer(uint32 Kind, const FRsValueCodec* Element, const FRsValueCodec* Key,
	const FRsValueCodec** OutCodec, FRsValueError* Error)
{
	return ComposeContainerImpl(Kind, Element, Key, 0, OutCodec, Error);
}

bool ValueCodecComposeContainerOwned(uint32 Kind, const FRsValueCodec* Element, const FRsValueCodec* Key,
	uint64 OwnerToken, const FRsValueCodec** OutCodec, FRsValueError* Error)
{
	return ComposeContainerImpl(Kind, Element, Key, OwnerToken, OutCodec, Error);
}

bool ValueCodecComposeStruct(const FRsValueStructField* Fields, int32 Count, const FRsValueCodec** OutCodec,
	FRsValueError* Error)
{
	return ComposeStructImpl(Fields, Count, 0, OutCodec, Error);
}

bool ValueCodecComposeStructOwned(const FRsValueStructField* Fields, int32 Count, uint64 OwnerToken,
	const FRsValueCodec** OutCodec, FRsValueError* Error)
{
	return ComposeStructImpl(Fields, Count, OwnerToken, OutCodec, Error);
}

bool ValueCodecDescribe(const FRsValueCodec* Codec, uint32* OutKind, int32* OutSize, int32* OutAlignment,
	uint32* OutFlags, FRsValueError* Error)
{
	if (!IsInGameThread())
	{
		return FailValueCodec(Error, EResult::InvalidArgument, "value codec operations require the game thread.");
	}
	if (Error == nullptr)
	{
		return false;
	}
	if (OutKind == nullptr || OutSize == nullptr || OutAlignment == nullptr || OutFlags == nullptr)
	{
		return FailValueCodec(Error, EResult::InvalidArgument, "codec describe requires output pointers.");
	}
	Error->Clear();
	uint32 Kind = 0;
	int32 Size = 0;
	int32 Alignment = 0;
	uint32 Flags = 0;
	if (!ValueCodecNs::RustBridge::DescribeCodec(Codec, Kind, Size, Alignment, Flags, *Error))
	{
		return false;
	}
	*OutKind = Kind;
	*OutSize = Size;
	*OutAlignment = Alignment;
	*OutFlags = Flags;
	return true;
}

bool ValueCodecReadValue(const FRsValueContext* Context, const FRsValueSlot* Slot, FRsValuePayload* Out,
	FRsValueError* Error)
{
	if (!IsInGameThread())
	{
		return FailValueCodec(Error, EResult::InvalidArgument, "value codec operations require the game thread.");
	}
	if (Error == nullptr)
	{
		return false;
	}
	if (Context == nullptr || Slot == nullptr || Out == nullptr)
	{
		return FailValueCodec(Error, EResult::InvalidArgument, "read requires context, slot and payload.");
	}
	Error->Clear();
	if (!ValidateContextSlotCodecs(*Context, *Slot, *Error))
	{
		return false;
	}
	return ValueCodecNs::ReadValue(*Context, *Slot, *Out, *Error);
}

bool ValueCodecWriteValue(const FRsValueContext* Context, FRsValueSlot* Slot, const FRsValuePayload* Value,
	FRsValueError* Error)
{
	if (!IsInGameThread())
	{
		return FailValueCodec(Error, EResult::InvalidArgument, "value codec operations require the game thread.");
	}
	if (Error == nullptr)
	{
		return false;
	}
	if (Context == nullptr || Slot == nullptr || Value == nullptr)
	{
		return FailValueCodec(Error, EResult::InvalidArgument, "write requires context, slot and payload.");
	}
	Error->Clear();
	if (!ValidateContextSlotCodecs(*Context, *Slot, *Error))
	{
		return false;
	}
	return ValueCodecNs::WriteValue(*Context, *Slot, *Value, *Error);
}

bool ValueCodecCloneValue(const FRsValueContext* Context, const FRsValueSlot* Source, FRsValueSlot* Destination,
	FRsValueError* Error)
{
	if (!IsInGameThread())
	{
		return FailValueCodec(Error, EResult::InvalidArgument, "value codec operations require the game thread.");
	}
	if (Error == nullptr)
	{
		return false;
	}
	if (Context == nullptr || Source == nullptr || Destination == nullptr)
	{
		return FailValueCodec(Error, EResult::InvalidArgument, "clone requires context, source and destination.");
	}
	Error->Clear();
	if (!ValidateCodecInputTree(Context->Codec, *Error)
		|| !ValidateCodecInputTree(Source->Codec, *Error)
		|| !ValidateCodecInputTree(Destination->Codec, *Error))
	{
		return false;
	}
	return ValueCodecNs::CloneValue(*Context, *Source, *Destination, *Error);
}

bool ValueCodecGetValueSize(const FRsValueContext* Context, const FRsValueSlot* Slot, int32* OutSize,
	FRsValueError* Error)
{
	if (!IsInGameThread())
	{
		return FailValueCodec(Error, EResult::InvalidArgument, "value codec operations require the game thread.");
	}
	if (OutSize != nullptr)
	{
		*OutSize = -1;
	}
	if (Error == nullptr)
	{
		return false;
	}
	if (Context == nullptr || Slot == nullptr || OutSize == nullptr)
	{
		return FailValueCodec(Error, EResult::InvalidArgument, "value size requires context, slot and size output.");
	}
	Error->Clear();
	if (!ValidateContextSlotCodecs(*Context, *Slot, *Error))
	{
		return false;
	}
	const int32 Size = ValueCodecNs::GetValueSize(*Context, *Slot, *Error);
	if (Size < 0)
	{
		if (Error->IsOk())
		{
			Error->Set(EResult::EntryFailed, "value size is unavailable.");
		}
		return false;
	}
	*OutSize = Size;
	return true;
}

bool ValueCodecContainerOp(const FRsValueContext* Context, const FRsValueSlot* Slot,
	FRsValueContainerRequest* Request, FRsValueError* Error)
{
	if (!IsInGameThread())
	{
		return FailValueCodec(Error, EResult::InvalidArgument, "value codec operations require the game thread.");
	}
	if (Error == nullptr)
	{
		return false;
	}
	if (Context == nullptr || Slot == nullptr || Request == nullptr)
	{
		return FailValueCodec(Error, EResult::InvalidArgument, "container operation requires context, slot and request.");
	}
	Error->Clear();
	if (!ValidateContextSlotCodecs(*Context, *Slot, *Error)
		|| !ValidateCodecInputTree(Request->Entry.Codec, *Error)
		|| !ValidateCodecInputTree(Request->Key.Codec, *Error))
	{
		return false;
	}
	return ValueCodecNs::ContainerOp(*Context, *Slot, *Request, *Error);
}

bool ValueCodecValidate(const FRsValueCodec* Codec, FRsValueError* Error)
{
	if (!IsInGameThread())
	{
		return FailValueCodec(Error, EResult::InvalidArgument, "value codec operations require the game thread.");
	}
	if (Error == nullptr)
	{
		return false;
	}
	if (Codec == nullptr)
	{
		return FailValueCodec(Error, EResult::InvalidArgument, "codec node is null.");
	}
	Error->Clear();
	if (!ValidateCodecInputTree(Codec, *Error))
	{
		return false;
	}
	return ValueCodecNs::ValidateValueCodec(Codec, *Error);
}

bool ValueCodecResetRegistry()
{
	if (!IsInGameThread())
	{
		return false;
	}
	ValueCodecNs::RustBridge::ResetRegistry(RsGetRuntimeHost());
	return true;
}

namespace
{
	FProperty* ResolveReflectionOptionalValue(FProperty* Property, uint8*& Data)
	{
		if (FOptionalProperty* Optional = CastField<FOptionalProperty>(Property))
		{
			if (!Optional->IsSet(Data))
			{
				return nullptr;
			}

			Data = const_cast<uint8*>(static_cast<const uint8*>(Optional->GetValuePointerForRead(Data)));
			return Optional->GetValueProperty();
		}

		return Property;
	}

	FProperty* FindReflectionStructField(
		UObject* Object,
		const ANSICHAR* PropertyPath,
		const ANSICHAR* FieldName,
		uint8** OutData,
		bool bForWrite,
		bool bKeepOptionalWrapper)
	{
		if (!IsInGameThread() || Object == nullptr || PropertyPath == nullptr || FieldName == nullptr)
		{
			return nullptr;
		}

		FString Path = UTF8_TO_TCHAR(PropertyPath);
		TArray<FString> Segments;
		Path.ParseIntoArray(Segments, TEXT("."), true);
		if (Segments.IsEmpty())
		{
			return nullptr;
		}

		FProperty* TopProperty = FindFProperty<FProperty>(Object->GetClass(), FName(*Segments[0]));
		FStructProperty* TopStruct = CastField<FStructProperty>(TopProperty);
		if (!Rureal::Script::CanAccessPropertyStorage(TopStruct, bForWrite) || TopStruct->Struct == nullptr)
		{
			return nullptr;
		}

		void* StructData = TopStruct->ContainerPtrToValuePtr<void>(Object);
		UScriptStruct* Struct = TopStruct->Struct;
		for (int32 Index = 1; Index < Segments.Num(); ++Index)
		{
			FStructProperty* InnerProperty = FindFProperty<FStructProperty>(Struct, FName(*Segments[Index]));
			if (!Rureal::Script::CanAccessPropertyStorage(InnerProperty, bForWrite) || InnerProperty->Struct == nullptr)
			{
				return nullptr;
			}

			StructData = InnerProperty->ContainerPtrToValuePtr<void>(StructData);
			Struct = InnerProperty->Struct;
		}

		FProperty* Field = FindFProperty<FProperty>(Struct, FName(UTF8_TO_TCHAR(FieldName)));
		if (!Rureal::Script::CanAccessPropertyStorage(Field, bForWrite))
		{
			return nullptr;
		}

		uint8* Data = Field->ContainerPtrToValuePtr<uint8>(StructData);
		if (FOptionalProperty* Optional = CastField<FOptionalProperty>(Field);
			Optional != nullptr && !bKeepOptionalWrapper)
		{
			if (!bForWrite)
			{
				if (!Optional->IsSet(Data))
				{
					return nullptr;
				}

				Data = const_cast<uint8*>(static_cast<const uint8*>(Optional->GetValuePointerForRead(Data)));
				Field = Optional->GetValueProperty();
				if (Field == nullptr)
				{
					return nullptr;
				}
			}
		}

		*OutData = Data;
		return Field;
	}

	void FillReflectionReadDefaults(uint32 Mode, FProperty* Property, uint32 Kind, FRsValuePayload& Out)
	{
		Out.Clear();
		if (Mode == static_cast<uint32>(EValueMode::Number))
		{
			Out.Number = ValueCodecNs::LegacyBridge::ReadNumber(Property, nullptr, Kind);
		}
		else if (Mode == static_cast<uint32>(EValueMode::Text))
		{
			Out.TextLength = -1;
		}
	}
}

bool ValueCodecReflectionPropertyRead(
	uint64 ObjectId,
	const ANSICHAR* PropertyName,
	uint32 Kind,
	uint32 Mode,
	FRsValuePayload* Out,
	FRsValueError* Error)
{
	if (!IsInGameThread())
	{
		return FailValueCodec(Error, EResult::InvalidArgument, "value codec operations require the game thread.");
	}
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

	UObject* Object = Rureal::Script::ResolveObject(ObjectId);
	FProperty* Property = Rureal::Script::FindScriptProperty(Object, PropertyName);
	if (Object == nullptr || !Rureal::Script::CanAccessPropertyStorage(Property, false))
	{
		FillReflectionReadDefaults(Mode, Property, Kind, *Out);
		return FailValueCodec(Error, EResult::EntryFailed, "reflection property is unavailable.");
	}

	uint8* Data = Property->ContainerPtrToValuePtr<uint8>(Object);
	if (Mode != static_cast<uint32>(EValueMode::Number))
	{
		FProperty* ValueProperty = ResolveReflectionOptionalValue(Property, Data);
		if (ValueProperty == nullptr)
		{
			Out->TextLength = Mode == static_cast<uint32>(EValueMode::Text) ? 0 : -1;
			return true;
		}
		Property = ValueProperty;
	}

	switch (static_cast<EValueMode>(Mode))
	{
	case EValueMode::Number:
		Out->Number = ValueCodecNs::LegacyBridge::ReadNumber(Property, Data, Kind);
		Out->bIsSet = true;
		return true;
	case EValueMode::Bits:
	{
		uint64 Bits = 0;
		const bool bRead = ValueCodecNs::LegacyBridge::TryReadBits(Property, Data, Kind, Bits);
		Out->Bits = Bits;
		Out->bIsSet = bRead;
		if (!bRead)
		{
			return FailValueCodec(Error, EResult::EntryFailed, "reflection bit read failed.");
		}
		return true;
	}
	case EValueMode::Text:
	{
		const int32 Length = ValueCodecNs::LegacyBridge::ReadString(Property, Data, Out->OutText, Out->Capacity);
		Out->TextLength = Length;
		Out->bIsSet = Length >= 0;
		if (Length < 0)
		{
			return FailValueCodec(Error, EResult::EntryFailed, "reflection text read failed.");
		}
		return true;
	}
	case EValueMode::Object:
		Out->ObjectId = ValueCodecNs::LegacyBridge::ReadObjectId(Property, Data);
		Out->bIsSet = true;
		return true;
	default:
		return FailValueCodec(Error, EResult::InvalidArgument, "unsupported reflection read mode.");
	}
}

bool ValueCodecReflectionPropertyWrite(
	uint64 ObjectId,
	const ANSICHAR* PropertyName,
	uint32 Kind,
	uint32 Mode,
	const FRsValuePayload* Value,
	FRsValueError* Error)
{
	if (!IsInGameThread())
	{
		return FailValueCodec(Error, EResult::InvalidArgument, "value codec operations require the game thread.");
	}
	if (Error == nullptr || Value == nullptr)
	{
		return false;
	}
	Error->Clear();

	UObject* Object = Rureal::Script::ResolveObject(ObjectId);
	FProperty* Property = Rureal::Script::FindScriptProperty(Object, PropertyName);
	if (Object == nullptr || !Rureal::Script::CanAccessPropertyStorage(Property, true))
	{
		return FailValueCodec(Error, EResult::EntryFailed, "reflection property is unavailable.");
	}

	uint8* Data = Property->ContainerPtrToValuePtr<uint8>(Object);
	switch (static_cast<EValueMode>(Mode))
	{
	case EValueMode::Number:
		return ValueCodecNs::LegacyBridge::WriteNumber(Property, Data, Kind, Value->Number);
	case EValueMode::Bits:
		return ValueCodecNs::LegacyBridge::WriteBits(Property, Data, Kind, Value->Bits);
	case EValueMode::Text:
		return Value->Text != nullptr && ValueCodecNs::LegacyBridge::WriteString(Property, Data, Value->Text);
	case EValueMode::Object:
		return ValueCodecNs::LegacyBridge::WriteObjectId(Property, Data, Value->ObjectId);
	default:
		return FailValueCodec(Error, EResult::InvalidArgument, "unsupported reflection write mode.");
	}
}

bool ValueCodecReflectionStructRead(
	uint64 ObjectId,
	const ANSICHAR* PropertyPath,
	const ANSICHAR* FieldName,
	uint32 Kind,
	uint32 Mode,
	FRsValuePayload* Out,
	FRsValueError* Error)
{
	if (!IsInGameThread())
	{
		return FailValueCodec(Error, EResult::InvalidArgument, "value codec operations require the game thread.");
	}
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

	uint8* Data = nullptr;
	const bool bKeepOptionalWrapper = Mode == static_cast<uint32>(EValueMode::Number);
	FProperty* Property = FindReflectionStructField(
		Rureal::Script::ResolveObject(ObjectId), PropertyPath, FieldName, &Data, false, bKeepOptionalWrapper);
	if (Property == nullptr || Data == nullptr)
	{
		FillReflectionReadDefaults(Mode, Property, Kind, *Out);
		return FailValueCodec(Error, EResult::EntryFailed, "reflection struct field is unavailable.");
	}

	switch (static_cast<EValueMode>(Mode))
	{
	case EValueMode::Number:
		Out->Number = ValueCodecNs::LegacyBridge::ReadNumber(Property, Data, Kind);
		Out->bIsSet = true;
		return true;
	case EValueMode::Bits:
	{
		uint64 Bits = 0;
		const bool bRead = ValueCodecNs::LegacyBridge::TryReadBits(Property, Data, Kind, Bits);
		Out->Bits = Bits;
		Out->bIsSet = bRead;
		if (!bRead)
		{
			return FailValueCodec(Error, EResult::EntryFailed, "reflection struct field bit read failed.");
		}
		return true;
	}
	case EValueMode::Text:
	{
		const int32 Length = ValueCodecNs::LegacyBridge::ReadString(Property, Data, Out->OutText, Out->Capacity);
		Out->TextLength = Length;
		Out->bIsSet = Length >= 0;
		if (Length < 0)
		{
			return FailValueCodec(Error, EResult::EntryFailed, "reflection struct field text read failed.");
		}
		return true;
	}
	case EValueMode::Object:
		Out->ObjectId = ValueCodecNs::LegacyBridge::ReadObjectId(Property, Data);
		Out->bIsSet = true;
		return true;
	default:
		return FailValueCodec(Error, EResult::InvalidArgument, "unsupported reflection struct read mode.");
	}
}

bool ValueCodecReflectionStructWrite(
	uint64 ObjectId,
	const ANSICHAR* PropertyPath,
	const ANSICHAR* FieldName,
	uint32 Kind,
	uint32 Mode,
	const FRsValuePayload* Value,
	FRsValueError* Error)
{
	if (!IsInGameThread())
	{
		return FailValueCodec(Error, EResult::InvalidArgument, "value codec operations require the game thread.");
	}
	if (Error == nullptr || Value == nullptr)
	{
		return false;
	}
	Error->Clear();

	uint8* Data = nullptr;
	FProperty* Property = FindReflectionStructField(
		Rureal::Script::ResolveObject(ObjectId), PropertyPath, FieldName, &Data, true, true);
	if (Property == nullptr || Data == nullptr)
	{
		return FailValueCodec(Error, EResult::EntryFailed, "reflection struct field is unavailable.");
	}

	switch (static_cast<EValueMode>(Mode))
	{
	case EValueMode::Number:
		return ValueCodecNs::LegacyBridge::WriteNumber(Property, Data, Kind, Value->Number);
	case EValueMode::Bits:
		return ValueCodecNs::LegacyBridge::WriteBits(Property, Data, Kind, Value->Bits);
	case EValueMode::Text:
		return Value->Text != nullptr && ValueCodecNs::LegacyBridge::WriteString(Property, Data, Value->Text);
	case EValueMode::Object:
		return ValueCodecNs::LegacyBridge::WriteObjectId(Property, Data, Value->ObjectId);
	default:
		return FailValueCodec(Error, EResult::InvalidArgument, "unsupported reflection struct write mode.");
	}
}

#include "../../../../Rust/crates/rureal-core/keyed_bindings_rsscript_codec.inl"
#include "../../../../Rust/crates/rureal-core/keyed_bindings_rsscript_cells.inl"
}

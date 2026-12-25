#include "Interop/RsValueCodec.h"
#include "Interop/RsValueCodecRust.h"

#include <cmath>
#include <cstdlib>
#include <cstring>
#include <limits>
#include <memory>
#include <mutex>
#include <new>
#include <type_traits>
#include <unordered_map>
#include <unordered_set>
#include <vector>

namespace Rureal::Interop::ValueCodec
{
	namespace
	{
		constexpr int32 Int32Max = std::numeric_limits<int32>::max();

		bool IsPowerOfTwo(int32 Value)
		{
			return Value > 0 && (Value & (Value - 1)) == 0;
		}

		bool AlignUpChecked(int32 Value, int32 Alignment, int32& OutValue)
		{
			if (Value < 0 || !IsPowerOfTwo(Alignment))
			{
				return false;
			}
			const int64 Rounded = (static_cast<int64>(Value) + Alignment - 1)
				/ Alignment * Alignment;
			if (Rounded < 0 || Rounded > Int32Max)
			{
				return false;
			}
			OutValue = static_cast<int32>(Rounded);
			return true;
		}

		int32 MaxInt32(int32 A, int32 B)
		{
			return A >= B ? A : B;
		}

		const FRsValueCodec* ResolveCodec(const FRsValueContext& Context, FRsValueError& Error)
		{
			const FRsValueCodec* Codec = Context.Codec;
			if (Codec == nullptr && Context.Kind != 0)
			{
				const EScriptTypeKind Kind = static_cast<EScriptTypeKind>(Context.Kind);
				if (!IsKnownCodecKind(Kind))
				{
					Error.Set(EResult::InvalidArgument, "value codec kind is unknown.");
					return nullptr;
				}
				Codec = GetBuiltinCodec(Kind);
			}
			if (Codec == nullptr)
			{
				Error.Set(EResult::InvalidArgument, "value codec could not be resolved from the context or kind.");
				return nullptr;
			}
			if (Context.Kind != 0 && static_cast<uint32>(Codec->Kind) != Context.Kind)
			{
				Error.Set(EResult::InvalidArgument, "requested value kind does not match the selected codec.", Codec);
				return nullptr;
			}
			return Codec;
		}

		// ---------------------------------------------------------------------
		// 标量 codec
		// ---------------------------------------------------------------------

		template <typename Storage>
		void ReadScalarStorage(Storage Value, uint64& OutBits, double& OutNumber)
		{
			if constexpr (std::is_same_v<Storage, float>)
			{
				uint32 Raw = 0;
				std::memcpy(&Raw, &Value, sizeof(Raw));
				OutBits = Raw;
				OutNumber = static_cast<double>(Value);
			}
			else if constexpr (std::is_same_v<Storage, double>)
			{
				std::memcpy(&OutBits, &Value, sizeof(OutBits));
				OutNumber = Value;
			}
			else if constexpr (std::is_signed_v<Storage>)
			{
				OutBits = static_cast<uint64>(static_cast<int64>(Value));
				OutNumber = static_cast<double>(Value);
			}
			else
			{
				OutBits = static_cast<uint64>(Value);
				OutNumber = static_cast<double>(Value);
			}
		}

		template <typename Storage>
		bool ConvertNumber(double Number, Storage& OutValue)
		{
			if (!std::isfinite(Number))
			{
				return false;
			}
			if constexpr (std::is_same_v<Storage, float>)
			{
				if (std::fabs(Number) > static_cast<double>(std::numeric_limits<float>::max()))
				{
					return false;
				}
				OutValue = static_cast<float>(Number);
				return true;
			}
			else if constexpr (std::is_same_v<Storage, double>)
			{
				OutValue = Number;
				return true;
			}
			else if constexpr (std::is_signed_v<Storage>)
			{
				if (std::trunc(Number) != Number)
				{
					return false;
				}
				if (Number < static_cast<double>(std::numeric_limits<Storage>::lowest())
					|| Number > static_cast<double>(std::numeric_limits<Storage>::max()))
				{
					return false;
				}
				OutValue = static_cast<Storage>(Number);
				return true;
			}
			else
			{
				if (std::trunc(Number) != Number || Number < 0.0
					|| Number > static_cast<double>(std::numeric_limits<Storage>::max()))
				{
					return false;
				}
				OutValue = static_cast<Storage>(Number);
				return true;
			}
		}

		template <typename Storage>
		bool ConvertBits(uint64 Bits, Storage& OutValue)
		{
			if constexpr (std::is_same_v<Storage, float>)
			{
				if (Bits > std::numeric_limits<uint32>::max())
				{
					return false;
				}
				const uint32 Raw = static_cast<uint32>(Bits);
				std::memcpy(&OutValue, &Raw, sizeof(Raw));
				return true;
			}
			else if constexpr (std::is_same_v<Storage, double>)
			{
				std::memcpy(&OutValue, &Bits, sizeof(OutValue));
				return true;
			}
			else if constexpr (std::is_signed_v<Storage>)
			{
				const int64 Signed = static_cast<int64>(Bits);
				if (Signed < static_cast<int64>(std::numeric_limits<Storage>::lowest())
					|| Signed > static_cast<int64>(std::numeric_limits<Storage>::max()))
				{
					return false;
				}
				OutValue = static_cast<Storage>(Signed);
				return true;
			}
			else
			{
				if (Bits > static_cast<uint64>(std::numeric_limits<Storage>::max()))
				{
					return false;
				}
				OutValue = static_cast<Storage>(Bits);
				return true;
			}
		}

		template <typename Storage, EScriptTypeKind Kind>
		bool ReadScalarCodec(const FRsValueContext& Context, const FRsValueSlot& Slot,
			FRsValuePayload& Out, FRsValueError& Error)
		{
			const FRsValueCodec* Codec = Context.Codec;
			if (Codec == nullptr)
			{
				Error.Set(EResult::InvalidArgument, "scalar read requires a resolved codec.");
				return false;
			}
			if (Slot.Data == nullptr)
			{
				Error.Set(EResult::EntryFailed, "scalar read requires a value slot.", Codec);
				return false;
			}
			Storage Value{};
			std::memcpy(&Value, Slot.Data, sizeof(Storage));
			ReadScalarStorage(Value, Out.Bits, Out.Number);
			Out.bIsSet = true;
			return true;
		}

		template <typename Storage, EScriptTypeKind Kind>
		bool WriteScalarCodec(const FRsValueContext& Context, FRsValueSlot& Slot,
			const FRsValuePayload& Value, FRsValueError& Error)
		{
			const FRsValueCodec* Codec = Context.Codec;
			if (Codec == nullptr)
			{
				Error.Set(EResult::InvalidArgument, "scalar write requires a resolved codec.");
				return false;
			}
			if (Slot.Data == nullptr)
			{
				Error.Set(EResult::EntryFailed, "scalar write requires a value slot.", Codec);
				return false;
			}
			EValueMode Mode = Context.Mode;
			if (Mode == EValueMode::Default)
			{
				Mode = std::is_floating_point_v<Storage> ? EValueMode::Number : EValueMode::Bits;
			}
			Storage Converted{};
			const bool bConverted = (Mode == EValueMode::Number)
				? ConvertNumber(Value.Number, Converted)
				: ConvertBits(Value.Bits, Converted);
			if (!bConverted)
			{
				Error.Set(EResult::EntryFailed, "scalar value does not fit the target codec.", Codec);
				return false;
			}
			std::memcpy(Slot.Data, &Converted, sizeof(Storage));
			return true;
		}

		bool ReadBoolCodec(const FRsValueContext& Context, const FRsValueSlot& Slot,
			FRsValuePayload& Out, FRsValueError& Error)
		{
			const FRsValueCodec* Codec = Context.Codec;
			if (Codec == nullptr || Slot.Data == nullptr)
			{
				Error.Set(EResult::InvalidArgument, "bool read requires a resolved codec and slot.", Codec);
				return false;
			}
			uint8 Raw = 0;
			std::memcpy(&Raw, Slot.Data, 1);
			if (Raw > 1)
			{
				Error.Set(EResult::EntryFailed, "canonical bool storage must be 0 or 1.", Codec);
				return false;
			}
			Out.Bits = Raw;
			Out.Number = Raw != 0 ? 1.0 : 0.0;
			Out.bIsSet = true;
			return true;
		}

		bool WriteBoolCodec(const FRsValueContext& Context, FRsValueSlot& Slot,
			const FRsValuePayload& Value, FRsValueError& Error)
		{
			const FRsValueCodec* Codec = Context.Codec;
			if (Codec == nullptr || Slot.Data == nullptr)
			{
				Error.Set(EResult::InvalidArgument, "bool write requires a resolved codec and slot.", Codec);
				return false;
			}
			const EValueMode Mode = Context.Mode == EValueMode::Default ? EValueMode::Bits : Context.Mode;
			bool bValue = false;
			if (Mode == EValueMode::Number)
			{
				if (Value.Number != 0.0 && Value.Number != 1.0)
				{
					Error.Set(EResult::EntryFailed, "canonical bool write requires 0 or 1.", Codec);
					return false;
				}
				bValue = Value.Number != 0.0;
			}
			else
			{
				if (Value.Bits > 1)
				{
					Error.Set(EResult::EntryFailed, "canonical bool bits must be 0 or 1.", Codec);
					return false;
				}
				bValue = Value.Bits != 0;
			}
			const uint8 Raw = bValue ? 1 : 0;
			std::memcpy(Slot.Data, &Raw, 1);
			return true;
		}

		template <typename Storage, EScriptTypeKind Kind>
		bool CloneFixedCodec(const FRsValueContext& Context, const FRsValueSlot& Source,
			FRsValueSlot& Destination, FRsValueError& Error)
		{
			const FRsValueCodec* Codec = Context.Codec;
			if (Codec == nullptr || Codec->Size <= 0)
			{
				Error.Set(EResult::InvalidArgument, "fixed clone requires a sized codec.", Codec);
				return false;
			}
			if (Source.Data == nullptr || Destination.Data == nullptr)
			{
				Error.Set(EResult::EntryFailed, "fixed clone requires source and destination slots.", Codec);
				return false;
			}
			if (Source.Data != Destination.Data)
			{
				std::memcpy(Destination.Data, Source.Data, static_cast<size_t>(Codec->Size));
			}
			return true;
		}

		template <typename Storage, EScriptTypeKind Kind>
		const FRsValueCodec MakeScalarCodec()
		{
			FRsValueCodec Codec;
			Codec.Kind = Kind;
			Codec.Size = static_cast<int32>(sizeof(Storage));
			Codec.Alignment = static_cast<int32>(alignof(Storage));
			Codec.Flags = ECodecFlags::Leaf;
			Codec.Read = &ReadScalarCodec<Storage, Kind>;
			Codec.Write = &WriteScalarCodec<Storage, Kind>;
			Codec.Clone = &CloneFixedCodec<Storage, Kind>;
			return Codec;
		}

		const FRsValueCodec GInt32Codec = MakeScalarCodec<int32, EScriptTypeKind::Int32>();
		const FRsValueCodec GFloatCodec = MakeScalarCodec<float, EScriptTypeKind::Float>();
		const FRsValueCodec GDoubleCodec = MakeScalarCodec<double, EScriptTypeKind::Double>();
		const FRsValueCodec GInt8Codec = MakeScalarCodec<int8, EScriptTypeKind::Int8>();
		const FRsValueCodec GUInt8Codec = MakeScalarCodec<uint8, EScriptTypeKind::UInt8>();
		const FRsValueCodec GInt16Codec = MakeScalarCodec<int16, EScriptTypeKind::Int16>();
		const FRsValueCodec GUInt16Codec = MakeScalarCodec<uint16, EScriptTypeKind::UInt16>();
		const FRsValueCodec GInt64Codec = MakeScalarCodec<int64, EScriptTypeKind::Int64>();
		const FRsValueCodec GUInt64Codec = MakeScalarCodec<uint64, EScriptTypeKind::UInt64>();
		const FRsValueCodec GUInt32Codec = MakeScalarCodec<uint32, EScriptTypeKind::UInt32>();

		const FRsValueCodec GBoolCodec = []
		{
			FRsValueCodec Codec;
			Codec.Kind = EScriptTypeKind::Bool;
			Codec.Size = 1;
			Codec.Alignment = 1;
			Codec.Flags = ECodecFlags::Leaf;
			Codec.Read = &ReadBoolCodec;
			Codec.Write = &WriteBoolCodec;
			Codec.Clone = &CloneFixedCodec<uint8, EScriptTypeKind::Bool>;
			return Codec;
		}();

		bool ReadEnumCodec(const FRsValueContext& Context, const FRsValueSlot& Slot,
			FRsValuePayload& Out, FRsValueError& Error)
		{
			const FRsValueCodec* Codec = Context.Codec;
			if (Codec == nullptr || Slot.Data == nullptr)
			{
				Error.Set(EResult::InvalidArgument, "enum read requires a resolved codec and slot.", Codec);
				return false;
			}
			uint64 Raw = 0;
			std::memcpy(&Raw, Slot.Data, sizeof(Raw));
			Out.Bits = Raw;
			Out.Number = static_cast<double>(static_cast<int64>(Raw));
			Out.bIsSet = true;
			return true;
		}

		bool WriteEnumCodec(const FRsValueContext& Context, FRsValueSlot& Slot,
			const FRsValuePayload& Value, FRsValueError& Error)
		{
			const FRsValueCodec* Codec = Context.Codec;
			if (Codec == nullptr || Slot.Data == nullptr)
			{
				Error.Set(EResult::InvalidArgument, "enum write requires a resolved codec and slot.", Codec);
				return false;
			}
			const EValueMode Mode = Context.Mode == EValueMode::Default ? EValueMode::Bits : Context.Mode;
			uint64 Raw = 0;
			if (Mode == EValueMode::Number)
			{
				if (!std::isfinite(Value.Number) || std::trunc(Value.Number) != Value.Number
					|| Value.Number < static_cast<double>(std::numeric_limits<int64>::lowest())
					|| Value.Number >= 9223372036854775808.0)
				{
					Error.Set(EResult::EntryFailed, "enum number is not a representable integer.", Codec);
					return false;
				}
				Raw = static_cast<uint64>(static_cast<int64>(Value.Number));
			}
			else
			{
				Raw = Value.Bits;
			}
			std::memcpy(Slot.Data, &Raw, sizeof(Raw));
			return true;
		}

		const FRsValueCodec GEnumCodec = []
		{
			FRsValueCodec Codec;
			Codec.Kind = EScriptTypeKind::Enum;
			Codec.Size = 8;
			Codec.Alignment = 8;
			Codec.Flags = ECodecFlags::Leaf;
			Codec.Read = &ReadEnumCodec;
			Codec.Write = &WriteEnumCodec;
			Codec.Clone = &CloneFixedCodec<uint64, EScriptTypeKind::Enum>;
			return Codec;
		}();

		// ---------------------------------------------------------------------
		// 字符串/路径类 codec（规范布局 FRsValueText）
		// ---------------------------------------------------------------------

		bool ReadTextCodec(const FRsValueContext& Context, const FRsValueSlot& Slot,
			FRsValuePayload& Out, FRsValueError& Error)
		{
			const FRsValueCodec* Codec = Context.Codec;
			if (Codec == nullptr || Slot.Data == nullptr)
			{
				Error.Set(EResult::InvalidArgument, "text read requires a resolved codec and slot.", Codec);
				return false;
			}
			const FRsValueText* Header = static_cast<const FRsValueText*>(Slot.Data);
			if (Header->Length < 0 || Header->Capacity < 0 || Header->Length > Header->Capacity
				|| (Header->Length > 0 && Header->Data == nullptr))
			{
				Error.Set(EResult::EntryFailed, "canonical text header is malformed.", Codec);
				return false;
			}
			if (Out.OutText != nullptr && Out.Capacity < 0)
			{
				Error.Set(EResult::InvalidArgument, "text output capacity is negative.", Codec);
				return false;
			}
			if (Out.OutText != nullptr && Out.Capacity > Header->Length)
			{
				if (Header->Length > 0)
				{
					std::memcpy(Out.OutText, Header->Data, static_cast<size_t>(Header->Length));
				}
				Out.OutText[Header->Length] = '\0';
			}
			Out.TextLength = Header->Length;
			Out.Count = Header->Length;
			Out.bIsSet = true;
			return true;
		}

		bool WriteTextCodec(const FRsValueContext& Context, FRsValueSlot& Slot,
			const FRsValuePayload& Value, FRsValueError& Error)
		{
			const FRsValueCodec* Codec = Context.Codec;
			if (Codec == nullptr || Slot.Data == nullptr)
			{
				Error.Set(EResult::InvalidArgument, "text write requires a resolved codec and slot.", Codec);
				return false;
			}
			if (Value.Text == nullptr)
			{
				Error.Set(EResult::InvalidArgument, "text write requires an input string.", Codec);
				return false;
			}
			const size_t Length = std::strlen(Value.Text);
			if (Length > static_cast<size_t>(Int32Max))
			{
				Error.Set(EResult::EntryFailed, "text value is too long.", Codec);
				return false;
			}
			FRsValueText* Header = static_cast<FRsValueText*>(Slot.Data);
			if (Header->Capacity < 0 || Header->Length < 0 || Header->Length > Header->Capacity)
			{
				Error.Set(EResult::EntryFailed, "canonical text header is malformed.", Codec);
				return false;
			}
			if (Header->Data == nullptr || Header->Capacity <= static_cast<int32>(Length))
			{
				Error.Set(EResult::EntryFailed, "text destination buffer is too small.", Codec);
				return false;
			}
			if (Length > 0)
			{
				std::memcpy(Header->Data, Value.Text, Length);
			}
			Header->Data[Length] = '\0';
			Header->Length = static_cast<int32>(Length);
			return true;
		}

		bool CloneTextCodec(const FRsValueContext& Context, const FRsValueSlot& Source,
			FRsValueSlot& Destination, FRsValueError& Error)
		{
			const FRsValueCodec* Codec = Context.Codec;
			if (Codec == nullptr || Source.Data == nullptr || Destination.Data == nullptr)
			{
				Error.Set(EResult::InvalidArgument, "text clone requires a resolved codec and slots.", Codec);
				return false;
			}
			const FRsValueText* SourceHeader = static_cast<const FRsValueText*>(Source.Data);
			FRsValueText* DestinationHeader = static_cast<FRsValueText*>(Destination.Data);
			if (SourceHeader->Length < 0 || SourceHeader->Capacity < 0
				|| SourceHeader->Length > SourceHeader->Capacity
				|| (SourceHeader->Length > 0 && SourceHeader->Data == nullptr))
			{
				Error.Set(EResult::EntryFailed, "canonical source text header is malformed.", Codec);
				return false;
			}
			if (DestinationHeader->Capacity < 0 || DestinationHeader->Length < 0
				|| DestinationHeader->Length > DestinationHeader->Capacity
				|| DestinationHeader->Capacity <= SourceHeader->Length
				|| (SourceHeader->Length > 0 && DestinationHeader->Data == nullptr))
			{
				Error.Set(EResult::EntryFailed, "canonical destination text buffer is too small.", Codec);
				return false;
			}
			if (SourceHeader->Length > 0)
			{
				std::memcpy(DestinationHeader->Data, SourceHeader->Data, static_cast<size_t>(SourceHeader->Length));
			}
			DestinationHeader->Data[SourceHeader->Length] = '\0';
			DestinationHeader->Length = SourceHeader->Length;
			return true;
		}

		template <EScriptTypeKind Kind>
		const FRsValueCodec MakeTextCodec()
		{
			FRsValueCodec Codec;
			Codec.Kind = Kind;
			Codec.Size = static_cast<int32>(sizeof(FRsValueText));
			Codec.Alignment = static_cast<int32>(alignof(FRsValueText));
			Codec.Flags = ECodecFlags::Leaf | ECodecFlags::Dynamic | ECodecFlags::Text;
			Codec.Read = &ReadTextCodec;
			Codec.Write = &WriteTextCodec;
			Codec.Clone = &CloneTextCodec;
			return Codec;
		}

		const FRsValueCodec GStringCodec = MakeTextCodec<EScriptTypeKind::String>();
		const FRsValueCodec GNameCodec = MakeTextCodec<EScriptTypeKind::Name>();
		const FRsValueCodec GTextCodec = MakeTextCodec<EScriptTypeKind::Text>();
		const FRsValueCodec GUtf8StringCodec = MakeTextCodec<EScriptTypeKind::Utf8String>();
		const FRsValueCodec GFieldPathCodec = MakeTextCodec<EScriptTypeKind::FieldPath>();
		const FRsValueCodec GSoftObjectCodec = MakeTextCodec<EScriptTypeKind::SoftObject>();
		const FRsValueCodec GSoftClassCodec = MakeTextCodec<EScriptTypeKind::SoftClass>();

		// ---------------------------------------------------------------------
		// 对象/接口引用 codec 与委托 codec
		// ---------------------------------------------------------------------

		bool ReadObjectCodec(const FRsValueContext& Context, const FRsValueSlot& Slot,
			FRsValuePayload& Out, FRsValueError& Error)
		{
			const FRsValueCodec* Codec = Context.Codec;
			if (Codec == nullptr || Slot.Data == nullptr)
			{
				Error.Set(EResult::InvalidArgument, "object read requires a resolved codec and slot.", Codec);
				return false;
			}
			uint64 Id = 0;
			std::memcpy(&Id, Slot.Data, sizeof(Id));
			Out.ObjectId = Id;
			Out.Bits = Id;
			Out.bIsSet = true;
			return true;
		}

		bool WriteObjectCodec(const FRsValueContext& Context, FRsValueSlot& Slot,
			const FRsValuePayload& Value, FRsValueError& Error)
		{
			const FRsValueCodec* Codec = Context.Codec;
			if (Codec == nullptr || Slot.Data == nullptr)
			{
				Error.Set(EResult::InvalidArgument, "object write requires a resolved codec and slot.", Codec);
				return false;
			}
			const uint64 Id = Value.ObjectId;
			std::memcpy(Slot.Data, &Id, sizeof(Id));
			return true;
		}

		template <EScriptTypeKind Kind>
		const FRsValueCodec MakeObjectCodec()
		{
			FRsValueCodec Codec;
			Codec.Kind = Kind;
			Codec.Size = 8;
			Codec.Alignment = 8;
			Codec.Flags = ECodecFlags::Leaf;
			Codec.Read = &ReadObjectCodec;
			Codec.Write = &WriteObjectCodec;
			Codec.Clone = &CloneFixedCodec<uint64, Kind>;
			return Codec;
		}

		const FRsValueCodec GObjectCodec = MakeObjectCodec<EScriptTypeKind::Object>();
		const FRsValueCodec GClassCodec = MakeObjectCodec<EScriptTypeKind::Class>();
		const FRsValueCodec GInterfaceCodec = MakeObjectCodec<EScriptTypeKind::Interface>();
		const FRsValueCodec GWeakObjectCodec = MakeObjectCodec<EScriptTypeKind::WeakObject>();
		const FRsValueCodec GLazyObjectCodec = MakeObjectCodec<EScriptTypeKind::LazyObject>();

		bool ReadDelegateCodec(const FRsValueContext& Context, const FRsValueSlot& Slot,
			FRsValuePayload& Out, FRsValueError& Error)
		{
			const FRsValueCodec* Codec = Context.Codec;
			if (Codec == nullptr || Slot.Data == nullptr)
			{
				Error.Set(EResult::InvalidArgument, "delegate read requires a resolved codec and slot.", Codec);
				return false;
			}
			const FRsValueDelegate* Delegate = static_cast<const FRsValueDelegate*>(Slot.Data);
			Out.ObjectId = Delegate->TargetId;
			Out.Bits = Delegate->TargetId;
			if (Delegate->FunctionName != nullptr)
			{
				const size_t Length = std::strlen(Delegate->FunctionName);
				if (Length > static_cast<size_t>(Int32Max))
				{
					Error.Set(EResult::EntryFailed, "delegate function name is too long.", Codec);
					return false;
				}
				Out.TextLength = static_cast<int32>(Length);
			}
			else
			{
				Out.TextLength = 0;
			}
			Out.bIsSet = Delegate->TargetId != 0;
			return true;
		}

		bool WriteDelegateCodec(const FRsValueContext& Context, FRsValueSlot& Slot,
			const FRsValuePayload& Value, FRsValueError& Error)
		{
			const FRsValueCodec* Codec = Context.Codec;
			if (Codec == nullptr || Slot.Data == nullptr)
			{
				Error.Set(EResult::InvalidArgument, "delegate write requires a resolved codec and slot.", Codec);
				return false;
			}
			FRsValueDelegate* Delegate = static_cast<FRsValueDelegate*>(Slot.Data);
			Delegate->TargetId = Value.ObjectId != 0 ? Value.ObjectId : Value.Bits;
			Delegate->FunctionName = Value.Text;
			return true;
		}

		bool CloneDelegateCodec(const FRsValueContext& Context, const FRsValueSlot& Source,
			FRsValueSlot& Destination, FRsValueError& Error)
		{
			const FRsValueCodec* Codec = Context.Codec;
			if (Codec == nullptr || Source.Data == nullptr || Destination.Data == nullptr)
			{
				Error.Set(EResult::InvalidArgument, "delegate clone requires a resolved codec and slots.", Codec);
				return false;
			}
			const FRsValueDelegate* SourceValue = static_cast<const FRsValueDelegate*>(Source.Data);
			FRsValueDelegate* DestinationValue = static_cast<FRsValueDelegate*>(Destination.Data);
			if (SourceValue != DestinationValue)
			{
				*DestinationValue = *SourceValue;
			}
			return true;
		}

		template <EScriptTypeKind Kind>
		const FRsValueCodec MakeDelegateCodec()
		{
			FRsValueCodec Codec;
			Codec.Kind = Kind;
			Codec.Size = static_cast<int32>(sizeof(FRsValueDelegate));
			Codec.Alignment = static_cast<int32>(alignof(FRsValueDelegate));
			Codec.Flags = ECodecFlags::Leaf | ECodecFlags::Delegate;
			Codec.Read = &ReadDelegateCodec;
			Codec.Write = &WriteDelegateCodec;
			Codec.Clone = &CloneDelegateCodec;
			return Codec;
		}

		const FRsValueCodec GDelegateCodec = MakeDelegateCodec<EScriptTypeKind::Delegate>();
		const FRsValueCodec GDelegateSingleCodec = MakeDelegateCodec<EScriptTypeKind::DelegateSingle>();

		// ---------------------------------------------------------------------
		// Optional / 容器 / 结构体 codec
		// ---------------------------------------------------------------------

		int32 GetOptionalPayloadAlignment(const FRsValueCodec* Element)
		{
			return MaxInt32(4, Element != nullptr ? Element->Alignment : 1);
		}

		int32 GetOptionalPayloadOffset(const FRsValueCodec* Element)
		{
			int32 Offset = 0;
			AlignUpChecked(4, GetOptionalPayloadAlignment(Element), Offset);
			return Offset;
		}

		int32 GetOptionalTotalSize(const FRsValueCodec* Element)
		{
			int32 Size = 0;
			AlignUpChecked(GetOptionalPayloadOffset(Element) + (Element != nullptr ? Element->Size : 0),
				GetOptionalPayloadAlignment(Element), Size);
			return Size;
		}

		int32 GetElementStride(const FRsValueCodec* Element)
		{
			return Element != nullptr ? Element->Size : 0;
		}

		int32 GetMapValueOffset(const FRsValueCodec* Key, const FRsValueCodec* Value)
		{
			int32 Offset = 0;
			if (Key == nullptr || Value == nullptr)
			{
				return 0;
			}
			AlignUpChecked(Key->Size, Value->Alignment, Offset);
			return Offset;
		}

		int32 GetMapEntryAlignment(const FRsValueCodec* Key, const FRsValueCodec* Value)
		{
			if (Key == nullptr || Value == nullptr)
			{
				return 1;
			}
			return MaxInt32(Key->Alignment, Value->Alignment);
		}

		int32 GetMapEntryStride(const FRsValueCodec* Key, const FRsValueCodec* Value)
		{
			int32 Stride = 0;
			if (Key == nullptr || Value == nullptr)
			{
				return 0;
			}
			AlignUpChecked(GetMapValueOffset(Key, Value) + Value->Size, GetMapEntryAlignment(Key, Value), Stride);
			return Stride;
		}

		bool ValidateContainerHeader(const FRsValueCodec* Codec, const FRsValueSlot& Slot,
			const FRsValueContainer& Header, FRsValueError& Error)
		{
			const bool bMap = Codec->Kind == EScriptTypeKind::Map;
			const int32 ExpectedStride = bMap
				? GetMapEntryStride(Codec->Key, Codec->Element)
				: GetElementStride(Codec->Element);
			if (Header.Count < 0 || Header.Capacity < 0 || Header.Count > Header.Capacity
				|| ExpectedStride <= 0 || (Header.Capacity > 0 && (Header.Storage == nullptr || Header.Stride != ExpectedStride)))
			{
				Error.Set(EResult::EntryFailed, "canonical container header is malformed.", Codec);
				return false;
			}
			if (Header.Capacity == 0 && Header.Stride != 0 && Header.Stride != ExpectedStride)
			{
				Error.Set(EResult::EntryFailed, "canonical container stride is malformed.", Codec);
				return false;
			}
			if (Slot.Size > 0 && Slot.Size < static_cast<int32>(sizeof(FRsValueContainer)))
			{
				Error.Set(EResult::EntryFailed, "container slot is smaller than its header.", Codec);
				return false;
			}
			return true;
		}

		bool ReadContainerCodec(const FRsValueContext& Context, const FRsValueSlot& Slot,
			FRsValuePayload& Out, FRsValueError& Error)
		{
			const FRsValueCodec* Codec = Context.Codec;
			if (Codec == nullptr || Slot.Data == nullptr)
			{
				Error.Set(EResult::InvalidArgument, "container read requires a resolved codec and slot.", Codec);
				return false;
			}
			const FRsValueContainer Header = *static_cast<const FRsValueContainer*>(Slot.Data);
			if (!ValidateContainerHeader(Codec, Slot, Header, Error))
			{
				return false;
			}
			Out.Count = Header.Count;
			Out.Bits = static_cast<uint64>(Header.Count);
			Out.bIsSet = true;
			return true;
		}

		bool WriteContainerCodec(const FRsValueContext& Context, FRsValueSlot& Slot,
			const FRsValuePayload& Value, FRsValueError& Error)
		{
			(void)Slot;
			(void)Value;
			Error.Set(EResult::EntryFailed,
				"container writes use ContainerOp or CloneValue.", Context.Codec);
			return false;
		}

		bool CloneContainerCodec(const FRsValueContext& Context, const FRsValueSlot& Source,
			FRsValueSlot& Destination, FRsValueError& Error)
		{
			const FRsValueCodec* Codec = Context.Codec;
			if (Codec == nullptr || Source.Data == nullptr || Destination.Data == nullptr)
			{
				Error.Set(EResult::InvalidArgument, "container clone requires a resolved codec and slots.", Codec);
				return false;
			}
			const FRsValueContainer SourceHeader = *static_cast<const FRsValueContainer*>(Source.Data);
			FRsValueContainer DestinationHeader = *static_cast<FRsValueContainer*>(Destination.Data);
			if (!ValidateContainerHeader(Codec, Source, SourceHeader, Error))
			{
				return false;
			}
			const bool bMap = Codec->Kind == EScriptTypeKind::Map;
			const int32 ExpectedStride = bMap
				? GetMapEntryStride(Codec->Key, Codec->Element)
				: GetElementStride(Codec->Element);
			if (DestinationHeader.Count < 0 || DestinationHeader.Capacity < SourceHeader.Count
				|| ExpectedStride <= 0
				|| (SourceHeader.Count > 0 && (DestinationHeader.Storage == nullptr
					|| DestinationHeader.Stride != ExpectedStride)))
			{
				Error.Set(EResult::EntryFailed, "container clone destination is too small or malformed.", Codec);
				return false;
			}
			uint8* SourceBytes = static_cast<uint8*>(SourceHeader.Storage);
			uint8* DestinationBytes = static_cast<uint8*>(DestinationHeader.Storage);
			const int32 ValueOffset = bMap ? GetMapValueOffset(Codec->Key, Codec->Element) : 0;
			for (int32 Index = 0; Index < SourceHeader.Count; ++Index)
			{
				const int32 SourceOffset = Index * ExpectedStride;
				const int32 DestinationOffset = Index * ExpectedStride;
				if (bMap)
				{
					FRsValueContext KeyContext;
					KeyContext.Codec = Codec->Key;
					FRsValueSlot KeySource;
					KeySource.Data = SourceBytes + SourceOffset;
					KeySource.Size = Codec->Key->Size;
					KeySource.Codec = Codec->Key;
					FRsValueSlot KeyDestination;
					KeyDestination.Data = DestinationBytes + DestinationOffset;
					KeyDestination.Size = Codec->Key->Size;
					KeyDestination.Codec = Codec->Key;
					if (!CloneValue(KeyContext, KeySource, KeyDestination, Error))
					{
						return false;
					}
					FRsValueContext ValueContext;
					ValueContext.Codec = Codec->Element;
					FRsValueSlot ValueSource;
					ValueSource.Data = SourceBytes + SourceOffset + ValueOffset;
					ValueSource.Size = Codec->Element->Size;
					ValueSource.Codec = Codec->Element;
					FRsValueSlot ValueDestination;
					ValueDestination.Data = DestinationBytes + DestinationOffset + ValueOffset;
					ValueDestination.Size = Codec->Element->Size;
					ValueDestination.Codec = Codec->Element;
					if (!CloneValue(ValueContext, ValueSource, ValueDestination, Error))
					{
						return false;
					}
				}
				else
				{
					FRsValueContext ElementContext;
					ElementContext.Codec = Codec->Element;
					FRsValueSlot ElementSource;
					ElementSource.Data = SourceBytes + SourceOffset;
					ElementSource.Size = Codec->Element->Size;
					ElementSource.Codec = Codec->Element;
					FRsValueSlot ElementDestination;
					ElementDestination.Data = DestinationBytes + DestinationOffset;
					ElementDestination.Size = Codec->Element->Size;
					ElementDestination.Codec = Codec->Element;
					if (!CloneValue(ElementContext, ElementSource, ElementDestination, Error))
					{
						return false;
					}
				}
			}
			DestinationHeader.Stride = ExpectedStride;
			DestinationHeader.Count = SourceHeader.Count;
			*static_cast<FRsValueContainer*>(Destination.Data) = DestinationHeader;
			return true;
		}

		bool ContainerElementEquals(const FRsValueCodec* Element, const void* A, const void* B)
		{
			if (Element == nullptr || A == nullptr || B == nullptr)
			{
				return false;
			}
			if ((Element->Flags & ECodecFlags::Text) != 0)
			{
				const FRsValueText* Left = static_cast<const FRsValueText*>(A);
				const FRsValueText* Right = static_cast<const FRsValueText*>(B);
				return Left->Length == Right->Length && Left->Length >= 0
					&& (Left->Length == 0 || (Left->Data != nullptr && Right->Data != nullptr
						&& std::memcmp(Left->Data, Right->Data, static_cast<size_t>(Left->Length)) == 0));
			}
			if ((Element->Flags & (ECodecFlags::Struct | ECodecFlags::Container | ECodecFlags::Optional | ECodecFlags::Delegate)) != 0
				|| Element->Size <= 0)
			{
				return false;
			}
			return std::memcmp(A, B, static_cast<size_t>(Element->Size)) == 0;
		}

		bool CloneIntoEntry(const FRsValueCodec* ChildCodec, const FRsValueSlot& Input,
			uint8* DestinationData, FRsValueError& Error)
		{
			if (ChildCodec == nullptr || Input.Data == nullptr || DestinationData == nullptr)
			{
				Error.Set(EResult::InvalidArgument, "container entry requires codec and source storage.", ChildCodec);
				return false;
			}
			if (Input.Codec != nullptr && Input.Codec != ChildCodec)
			{
				Error.Set(EResult::InvalidArgument, "container entry codec does not match the element codec.", ChildCodec);
				return false;
			}
			FRsValueContext Context;
			Context.Codec = ChildCodec;
			FRsValueSlot Source;
			Source.Data = Input.Data;
			Source.Size = Input.Size;
			Source.Codec = ChildCodec;
			FRsValueSlot Destination;
			Destination.Data = DestinationData;
			Destination.Size = ChildCodec->Size;
			Destination.Codec = ChildCodec;
			return CloneValue(Context, Source, Destination, Error);
		}

		bool ContainerCodec(const FRsValueContext& Context, const FRsValueSlot& Slot,
			FRsValueContainerRequest& Request, FRsValueError& Error)
		{
			const FRsValueCodec* Codec = Context.Codec;
			if (Codec == nullptr || Slot.Data == nullptr)
			{
				Error.Set(EResult::InvalidArgument, "container operation requires a resolved codec and slot.", Codec);
				return false;
			}
			FRsValueContainer Header = *static_cast<FRsValueContainer*>(Slot.Data);
			if (!ValidateContainerHeader(Codec, Slot, Header, Error))
			{
				return false;
			}
			const bool bMap = Codec->Kind == EScriptTypeKind::Map;
			const bool bArray = Codec->Kind == EScriptTypeKind::Array;
			const bool bSet = Codec->Kind == EScriptTypeKind::Set;
			const int32 Stride = bMap
				? GetMapEntryStride(Codec->Key, Codec->Element)
				: GetElementStride(Codec->Element);
			const int32 ValueOffset = bMap ? GetMapValueOffset(Codec->Key, Codec->Element) : 0;
			uint8* Storage = static_cast<uint8*>(Header.Storage);
			switch (Request.Op)
			{
			case ERsContainerOp::Length:
				Request.OutCount = Header.Count;
				return true;
			case ERsContainerOp::Resize:
				if (!bArray || Request.Length < 0 || Request.Length > Header.Capacity)
				{
					Error.Set(EResult::EntryFailed, "only arrays can resize within their storage capacity.", Codec, Request.Length);
					return false;
				}
				if (Request.Length > Header.Count)
				{
					if (Storage == nullptr)
					{
						Error.Set(EResult::EntryFailed, "array storage is missing.", Codec);
						return false;
					}
					std::memset(Storage + Header.Count * Stride, 0,
						static_cast<size_t>((Request.Length - Header.Count) * Stride));
				}
				Header.Count = Request.Length;
				Header.Stride = Stride;
				*static_cast<FRsValueContainer*>(Slot.Data) = Header;
				return true;
			case ERsContainerOp::Clear:
				Header.Count = 0;
				if (Header.Capacity > 0)
				{
					Header.Stride = Stride;
				}
				*static_cast<FRsValueContainer*>(Slot.Data) = Header;
				return true;
			case ERsContainerOp::GetEntry:
			{
				if (Request.Index < 0 || Request.Index >= Header.Count || Storage == nullptr)
				{
					Error.Set(EResult::EntryFailed, "container entry index is out of range.", Codec, Request.Index);
					return false;
				}
				uint8* EntryData = Storage + Request.Index * Stride;
				const FRsValueCodec* EntryCodec = Codec->Element;
				if (bMap && Request.Access == ::Rureal::Interop::PathSide::Key)
				{
					EntryData = Storage + Request.Index * Stride;
					EntryCodec = Codec->Key;
				}
				else if (bMap)
				{
					EntryData = Storage + Request.Index * Stride + ValueOffset;
				}
				Request.Entry.Data = EntryData;
				Request.Entry.Size = EntryCodec->Size;
				Request.Entry.Codec = EntryCodec;
				return true;
			}
			case ERsContainerOp::SetEntry:
			case ERsContainerOp::AddEntry:
			{
				int32 EntryIndex = Request.Index;
				if (Request.Op == ERsContainerOp::AddEntry)
				{
					if (Header.Count >= Header.Capacity || Storage == nullptr)
					{
						Error.Set(EResult::EntryFailed, "container has no capacity for another entry.", Codec);
						return false;
					}
					EntryIndex = Header.Count;
					if (bSet)
					{
						for (int32 Existing = 0; Existing < Header.Count; ++Existing)
						{
							if (ContainerElementEquals(Codec->Element, Storage + Existing * Stride, Request.Entry.Data))
							{
								return true;
							}
						}
					}
				}
				else if (EntryIndex < 0 || EntryIndex >= Header.Count || Storage == nullptr)
				{
					Error.Set(EResult::EntryFailed, "container entry index is out of range.", Codec, EntryIndex);
					return false;
				}
				uint8* EntryData = Storage + EntryIndex * Stride;
				if (bMap)
				{
					if (!CloneIntoEntry(Codec->Key, Request.Key, EntryData, Error))
					{
						return false;
					}
					if (!CloneIntoEntry(Codec->Element, Request.Entry, EntryData + ValueOffset, Error))
					{
						return false;
					}
				}
				else if (!CloneIntoEntry(Codec->Element, Request.Entry, EntryData, Error))
				{
					return false;
				}
				if (Request.Op == ERsContainerOp::AddEntry)
				{
					++Header.Count;
				}
				Header.Stride = Stride;
				*static_cast<FRsValueContainer*>(Slot.Data) = Header;
				return true;
			}
			default:
				Error.Set(EResult::InvalidArgument, "unknown container operation.", Codec);
				return false;
			}
		}

		template <EScriptTypeKind Kind>
		const FRsValueCodec MakeContainerTemplateCodec()
		{
			FRsValueCodec Codec;
			Codec.Kind = Kind;
			Codec.Size = static_cast<int32>(sizeof(FRsValueContainer));
			Codec.Alignment = static_cast<int32>(alignof(FRsValueContainer));
			Codec.Flags = ECodecFlags::Container;
			Codec.Read = &ReadContainerCodec;
			Codec.Write = &WriteContainerCodec;
			Codec.Clone = &CloneContainerCodec;
			Codec.Container = &ContainerCodec;
			return Codec;
		}

		const FRsValueCodec GArrayCodec = MakeContainerTemplateCodec<EScriptTypeKind::Array>();
		const FRsValueCodec GSetCodec = MakeContainerTemplateCodec<EScriptTypeKind::Set>();
		const FRsValueCodec GMapCodec = MakeContainerTemplateCodec<EScriptTypeKind::Map>();

		bool ReadOptionalCodec(const FRsValueContext& Context, const FRsValueSlot& Slot,
			FRsValuePayload& Out, FRsValueError& Error)
		{
			const FRsValueCodec* Codec = Context.Codec;
			if (Codec == nullptr || Slot.Data == nullptr || Codec->Element == nullptr)
			{
				Error.Set(EResult::InvalidArgument, "optional read requires a resolved codec, element and slot.", Codec);
				return false;
			}
			uint32 State = 0;
			std::memcpy(&State, Slot.Data, sizeof(State));
			if (State > 1)
			{
				Error.Set(EResult::EntryFailed, "optional presence flag is malformed.", Codec);
				return false;
			}
			Out.bIsSet = State != 0;
			if (Context.Mode == EValueMode::Presence)
			{
				return true;
			}
			if (State == 0)
			{
				if (Context.Mode == EValueMode::Bits || Context.Mode == EValueMode::ExactBits)
				{
					Error.Set(EResult::EntryFailed, "optional value is unset.", Codec);
					return false;
				}
				Out.Number = 0.0;
				Out.ObjectId = 0;
				Out.TextLength = 0;
				Out.Count = 0;
				return true;
			}
			FRsValueContext ElementContext;
			ElementContext.Codec = Codec->Element;
			ElementContext.Mode = Context.Mode;
			ElementContext.Descriptor = Context.Descriptor;
			ElementContext.Host = Context.Host;
			ElementContext.Index = Context.Index;
			ElementContext.Access = Context.Access;
			FRsValueSlot ElementSlot;
			ElementSlot.Data = static_cast<uint8*>(Slot.Data) + Codec->PayloadOffset;
			ElementSlot.Size = Codec->Element->Size;
			ElementSlot.Codec = Codec->Element;
			FRsValuePayload ElementOut;
			ElementOut.OutText = Out.OutText;
			ElementOut.Capacity = Out.Capacity;
			if (!ReadValue(ElementContext, ElementSlot, ElementOut, Error))
			{
				return false;
			}
			Out.Bits = ElementOut.Bits;
			Out.Number = ElementOut.Number;
			Out.ObjectId = ElementOut.ObjectId;
			Out.TextLength = ElementOut.TextLength;
			Out.Count = ElementOut.Count;
			Out.bIsSet = true;
			return true;
		}

		bool WriteOptionalCodec(const FRsValueContext& Context, FRsValueSlot& Slot,
			const FRsValuePayload& Value, FRsValueError& Error)
		{
			const FRsValueCodec* Codec = Context.Codec;
			if (Codec == nullptr || Slot.Data == nullptr || Codec->Element == nullptr)
			{
				Error.Set(EResult::InvalidArgument, "optional write requires a resolved codec, element and slot.", Codec);
				return false;
			}
			uint8* Data = static_cast<uint8*>(Slot.Data);
			if (!Value.bIsSet)
			{
				const uint32 State = 0;
				std::memcpy(Data, &State, sizeof(State));
				return true;
			}
			FRsValueContext ElementContext;
			ElementContext.Codec = Codec->Element;
			ElementContext.Mode = Context.Mode;
			ElementContext.Descriptor = Context.Descriptor;
			ElementContext.Host = Context.Host;
			ElementContext.Index = Context.Index;
			ElementContext.Access = Context.Access;
			FRsValueSlot ElementSlot;
			ElementSlot.Data = Data + Codec->PayloadOffset;
			ElementSlot.Size = Codec->Element->Size;
			ElementSlot.Codec = Codec->Element;
			if (!WriteValue(ElementContext, ElementSlot, Value, Error))
			{
				return false;
			}
			const uint32 State = 1;
			std::memcpy(Data, &State, sizeof(State));
			return true;
		}

		bool CloneOptionalCodec(const FRsValueContext& Context, const FRsValueSlot& Source,
			FRsValueSlot& Destination, FRsValueError& Error)
		{
			const FRsValueCodec* Codec = Context.Codec;
			if (Codec == nullptr || Source.Data == nullptr || Destination.Data == nullptr || Codec->Element == nullptr)
			{
				Error.Set(EResult::InvalidArgument, "optional clone requires a resolved codec, element and slots.", Codec);
				return false;
			}
			uint32 SourceState = 0;
			std::memcpy(&SourceState, Source.Data, sizeof(SourceState));
			if (SourceState > 1)
			{
				Error.Set(EResult::EntryFailed, "optional presence flag is malformed.", Codec);
				return false;
			}
			uint8* DestinationData = static_cast<uint8*>(Destination.Data);
			if (SourceState == 0)
			{
				const uint32 State = 0;
				std::memcpy(DestinationData, &State, sizeof(State));
				return true;
			}
			FRsValueContext ElementContext;
			ElementContext.Codec = Codec->Element;
			FRsValueSlot ElementSource;
			ElementSource.Data = const_cast<uint8*>(static_cast<const uint8*>(Source.Data)) + Codec->PayloadOffset;
			ElementSource.Size = Codec->Element->Size;
			ElementSource.Codec = Codec->Element;
			FRsValueSlot ElementDestination;
			ElementDestination.Data = DestinationData + Codec->PayloadOffset;
			ElementDestination.Size = Codec->Element->Size;
			ElementDestination.Codec = Codec->Element;
			if (!CloneValue(ElementContext, ElementSource, ElementDestination, Error))
			{
				return false;
			}
			const uint32 State = 1;
			std::memcpy(DestinationData, &State, sizeof(State));
			return true;
		}

		const FRsValueCodec GOptionalCodec = []
		{
			FRsValueCodec Codec;
			Codec.Kind = EScriptTypeKind::Optional;
			Codec.Size = 0;
			Codec.Alignment = 1;
			Codec.Flags = ECodecFlags::Optional;
			Codec.Read = &ReadOptionalCodec;
			Codec.Write = &WriteOptionalCodec;
			Codec.Clone = &CloneOptionalCodec;
			return Codec;
		}();

		bool ReadStructCodec(const FRsValueContext& Context, const FRsValueSlot& Slot,
			FRsValuePayload& Out, FRsValueError& Error)
		{
			const FRsValueCodec* Codec = Context.Codec;
			if (Codec == nullptr || Slot.Data == nullptr || Codec->StructLayout == nullptr)
			{
				Error.Set(EResult::InvalidArgument, "struct read requires a resolved codec, layout and slot.", Codec);
				return false;
			}
			const FRsValueStructLayout* Layout = Codec->StructLayout;
			for (int32 Index = 0; Index < Layout->FieldCount; ++Index)
			{
				const FRsValueStructField& Field = Layout->Fields[Index];
				const FRsValueCodec* FieldCodec = Field.Codec;
				const bool bCanonicalLayout = (Codec->Flags & ECodecFlags::HostManaged) == 0;
				if (FieldCodec == nullptr || Field.Offset < 0
					|| (bCanonicalLayout && (FieldCodec->Size <= 0
						|| static_cast<int64>(Field.Offset) + FieldCodec->Size > Codec->Size)))
				{
					Error.Set(EResult::EntryFailed, "struct field layout is malformed.", Codec, Index);
					return false;
				}
				FRsValueContext FieldContext;
				FieldContext.Codec = Field.Codec;
				FieldContext.Mode = Context.Mode;
				FieldContext.Descriptor = Context.Descriptor;
				FieldContext.Host = Context.Host;
				FieldContext.Index = Index;
				FRsValueSlot FieldSlot;
				FieldSlot.Data = static_cast<uint8*>(Slot.Data) + Field.Offset;
				FieldSlot.Size = Field.Codec->Size;
				FieldSlot.Codec = Field.Codec;
				FRsValuePayload FieldPayload;
				if (!ReadValue(FieldContext, FieldSlot, FieldPayload, Error))
				{
					Error.Index = Index;
					return false;
				}
			}
			Out.Count = Layout->FieldCount;
			Out.bIsSet = true;
			return true;
		}

		bool WriteStructCodec(const FRsValueContext& Context, FRsValueSlot& Slot,
			const FRsValuePayload& Value, FRsValueError& Error)
		{
			(void)Slot;
			(void)Value;
			Error.Set(EResult::EntryFailed,
				"struct values are written field-by-field or cloned.", Context.Codec);
			return false;
		}

		bool CloneStructCodec(const FRsValueContext& Context, const FRsValueSlot& Source,
			FRsValueSlot& Destination, FRsValueError& Error)
		{
			const FRsValueCodec* Codec = Context.Codec;
			if (Codec == nullptr || Source.Data == nullptr || Destination.Data == nullptr
				|| Codec->StructLayout == nullptr)
			{
				Error.Set(EResult::InvalidArgument, "struct clone requires a resolved codec, layout and slots.", Codec);
				return false;
			}
			const FRsValueStructLayout* Layout = Codec->StructLayout;
			for (int32 Index = 0; Index < Layout->FieldCount; ++Index)
			{
				const FRsValueStructField& Field = Layout->Fields[Index];
				if (Field.Codec == nullptr || Field.Offset < 0)
				{
					Error.Set(EResult::EntryFailed, "struct field layout is malformed.", Codec, Index);
					return false;
				}
				FRsValueContext FieldContext;
				FieldContext.Codec = Field.Codec;
				FRsValueSlot SourceSlot;
				SourceSlot.Data = static_cast<uint8*>(Source.Data) + Field.Offset;
				SourceSlot.Size = Field.Codec->Size;
				SourceSlot.Codec = Field.Codec;
				FRsValueSlot DestinationSlot;
				DestinationSlot.Data = static_cast<uint8*>(Destination.Data) + Field.Offset;
				DestinationSlot.Size = Field.Codec->Size;
				DestinationSlot.Codec = Field.Codec;
				if (!CloneValue(FieldContext, SourceSlot, DestinationSlot, Error))
				{
					Error.Index = Index;
					return false;
				}
			}
			return true;
		}

		const FRsValueCodec GStructCodec = []
		{
			FRsValueCodec Codec;
			Codec.Kind = EScriptTypeKind::Struct;
			Codec.Size = 0;
			Codec.Alignment = 1;
			Codec.Flags = ECodecFlags::Struct;
			Codec.Read = &ReadStructCodec;
			Codec.Write = &WriteStructCodec;
			Codec.Clone = &CloneStructCodec;
			return Codec;
		}();

		// ---------------------------------------------------------------------
		// 校验
		// ---------------------------------------------------------------------

		bool ValidateCodecRec(const FRsValueCodec* Codec, FRsValueError& Error, int32 Depth)
		{
			if (Codec == nullptr)
			{
				Error.Set(EResult::InvalidArgument, "codec node is null.");
				return false;
			}
			if (Depth > MaxCodecValidationDepth)
			{
				Error.Set(EResult::InvalidArgument, "codec tree exceeds the maximum depth or contains a cycle.", Codec);
				return false;
			}
			if (!IsKnownCodecKind(Codec->Kind))
			{
				Error.Set(EResult::InvalidArgument, "codec kind is unknown.", Codec);
				return false;
			}
			if (Codec->Read == nullptr || Codec->Write == nullptr || Codec->Clone == nullptr)
			{
				Error.Set(EResult::InvalidArgument, "codec is missing read, write or clone operations.", Codec);
				return false;
			}
			if (Codec->Size < 0 || Codec->Alignment <= 0 || !IsPowerOfTwo(Codec->Alignment))
			{
				Error.Set(EResult::InvalidArgument, "codec size or alignment is malformed.", Codec);
				return false;
			}
			const bool bHostManaged = (Codec->Flags & ECodecFlags::HostManaged) != 0;
			if (!bHostManaged && Codec->Size > 0 && Codec->Size % Codec->Alignment != 0)
			{
				Error.Set(EResult::InvalidArgument, "codec size is not aligned to its alignment.", Codec);
				return false;
			}

			switch (Codec->Kind)
			{
			case EScriptTypeKind::Optional:
				if (Codec->Element == nullptr || Codec->Key != nullptr || Codec->StructLayout != nullptr || Codec->Container != nullptr)
				{
					Error.Set(EResult::InvalidArgument, "optional codec requires an element codec and no key/container/layout.", Codec);
					return false;
				}
				if (!ValidateCodecRec(Codec->Element, Error, Depth + 1))
				{
					return false;
				}
				if (!bHostManaged)
				{
					if ((Codec->Element->Flags & ECodecFlags::HostManaged) != 0 || Codec->Element->Size <= 0)
					{
						Error.Set(EResult::InvalidArgument, "canonical optional requires a fixed-size element codec.", Codec);
						return false;
					}
					const int32 Alignment = GetOptionalPayloadAlignment(Codec->Element);
					const int32 Offset = GetOptionalPayloadOffset(Codec->Element);
					const int32 Size = GetOptionalTotalSize(Codec->Element);
					if (Codec->Alignment != Alignment || Codec->PayloadOffset != Offset || Codec->Size != Size)
					{
						Error.Set(EResult::InvalidArgument, "optional codec layout does not match its element.", Codec);
						return false;
					}
				}
				return true;
			case EScriptTypeKind::Array:
			case EScriptTypeKind::Set:
				if (Codec->Element == nullptr || Codec->Key != nullptr || Codec->StructLayout != nullptr || Codec->Container == nullptr)
				{
					Error.Set(EResult::InvalidArgument, "array/set codec requires an element codec and container operation.", Codec);
					return false;
				}
				if (!ValidateCodecRec(Codec->Element, Error, Depth + 1))
				{
					return false;
				}
				if (!bHostManaged)
				{
					if ((Codec->Element->Flags & ECodecFlags::HostManaged) != 0 || Codec->Element->Size <= 0
						|| Codec->Size != static_cast<int32>(sizeof(FRsValueContainer))
						|| Codec->Alignment != static_cast<int32>(alignof(FRsValueContainer)))
					{
						Error.Set(EResult::InvalidArgument, "canonical container codec requires a fixed element and container header layout.", Codec);
						return false;
					}
				}
				return true;
			case EScriptTypeKind::Map:
				if (Codec->Element == nullptr || Codec->Key == nullptr || Codec->StructLayout != nullptr || Codec->Container == nullptr)
				{
					Error.Set(EResult::InvalidArgument, "map codec requires key, value and container operation.", Codec);
					return false;
				}
				if (!ValidateCodecRec(Codec->Key, Error, Depth + 1)
					|| !ValidateCodecRec(Codec->Element, Error, Depth + 1))
				{
					return false;
				}
				if (!bHostManaged)
				{
					if ((Codec->Key->Flags & ECodecFlags::HostManaged) != 0
						|| (Codec->Element->Flags & ECodecFlags::HostManaged) != 0
						|| Codec->Key->Size <= 0 || Codec->Element->Size <= 0
						|| Codec->Size != static_cast<int32>(sizeof(FRsValueContainer))
						|| Codec->Alignment != static_cast<int32>(alignof(FRsValueContainer)))
					{
						Error.Set(EResult::InvalidArgument, "canonical map codec requires fixed key/value layouts.", Codec);
						return false;
					}
				}
				return true;
			case EScriptTypeKind::Struct:
			{
				if (Codec->Element != nullptr || Codec->Key != nullptr || Codec->Container != nullptr
					|| Codec->StructLayout == nullptr)
				{
					Error.Set(EResult::InvalidArgument, "struct codec requires a layout and no element/key/container.", Codec);
					return false;
				}
				const FRsValueStructLayout* Layout = Codec->StructLayout;
				if (Layout->FieldCount < 0 || (Layout->FieldCount > 0 && Layout->Fields == nullptr)
					|| Layout->Size < 0 || Layout->Alignment <= 0 || !IsPowerOfTwo(Layout->Alignment))
				{
					Error.Set(EResult::InvalidArgument, "struct layout is malformed.", Codec);
					return false;
				}
				if (!bHostManaged && (Codec->Size != Layout->Size || Codec->Alignment != Layout->Alignment))
				{
					Error.Set(EResult::InvalidArgument, "struct codec size or alignment does not match its layout.", Codec);
					return false;
				}
				for (int32 Index = 0; Index < Layout->FieldCount; ++Index)
				{
					const FRsValueStructField& Field = Layout->Fields[Index];
					if (Field.Codec == nullptr)
					{
						Error.Set(EResult::InvalidArgument, "struct field has no codec.", Codec, Index);
						return false;
					}
					if (!ValidateCodecRec(Field.Codec, Error, Depth + 1))
					{
						return false;
					}
					if (Field.Offset < 0)
					{
						Error.Set(EResult::InvalidArgument, "struct field offset is negative.", Codec, Index);
						return false;
					}
					if (Field.Name != nullptr)
					{
						if (Field.Name[0] == '\0')
						{
							Error.Set(EResult::InvalidArgument, "struct field name is empty.", Codec, Index);
							return false;
						}
						for (int32 Other = 0; Other < Index; ++Other)
						{
							if (Layout->Fields[Other].Name != nullptr
								&& std::strcmp(Layout->Fields[Other].Name, Field.Name) == 0)
							{
								Error.Set(EResult::InvalidArgument, "struct field names must be unique.", Codec, Index);
								return false;
							}
						}
					}
					if (!bHostManaged)
					{
						if ((Field.Codec->Flags & ECodecFlags::HostManaged) != 0 || Field.Codec->Size <= 0
							|| Field.Offset % Field.Codec->Alignment != 0
							|| Field.Codec->Alignment > Layout->Alignment
							|| static_cast<int64>(Field.Offset) + Field.Codec->Size > Layout->Size)
						{
							Error.Set(EResult::InvalidArgument, "struct field layout is misaligned or out of bounds.", Codec, Index);
							return false;
						}
						for (int32 Other = 0; Other < Index; ++Other)
						{
							const FRsValueStructField& Previous = Layout->Fields[Other];
							if (Previous.Codec == nullptr || Previous.Codec->Size <= 0)
							{
								continue;
							}
							const int64 Start = Field.Offset;
							const int64 End = Start + Field.Codec->Size;
							const int64 PreviousStart = Previous.Offset;
							const int64 PreviousEnd = PreviousStart + Previous.Codec->Size;
							if (Start < PreviousEnd && PreviousStart < End)
							{
								Error.Set(EResult::InvalidArgument, "struct fields overlap.", Codec, Index);
								return false;
							}
						}
					}
				}
				if (!bHostManaged && Layout->Size > 0 && Layout->Size % Layout->Alignment != 0)
				{
					Error.Set(EResult::InvalidArgument, "struct layout size is not aligned.", Codec);
					return false;
				}
				return true;
			}
			default:
				if (Codec->Element != nullptr || Codec->Key != nullptr || Codec->Container != nullptr
					|| Codec->StructLayout != nullptr)
				{
					Error.Set(EResult::InvalidArgument, "leaf codec must not carry child pointers.", Codec);
					return false;
				}
				return true;
			}
		}

		bool IsStructLayoutValidForBuild(const FRsValueStructField* Fields, int32 FieldCount,
			int32 Size, int32 Alignment, FRsValueError& Error)
		{
			if (FieldCount < 0 || (FieldCount > 0 && Fields == nullptr) || Size < 0
				|| Alignment <= 0 || !IsPowerOfTwo(Alignment))
			{
				Error.Set(EResult::InvalidArgument, "struct layout input is malformed.");
				return false;
			}
			return true;
		}
	}

	bool IsKnownCodecKind(EScriptTypeKind Kind)
	{
		switch (Kind)
		{
#define RUREAL_SCRIPT_TYPE(KindName, RustConstant, Tag, Reflection, Aliases) case EScriptTypeKind::KindName:
#include "../../../../Rust/crates/rureal-sys/script_types.inl"
#undef RUREAL_SCRIPT_TYPE
			return true;
		default:
			return false;
		}
	}

	const FRsValueCodec* GetBuiltinCodec(EScriptTypeKind Kind)
	{
		switch (Kind)
		{
#define RUREAL_SCRIPT_TYPE(KindName, RustConstant, Tag, Reflection, Aliases) \
		case EScriptTypeKind::KindName: return &G##KindName##Codec;
#include "../../../../Rust/crates/rureal-sys/script_types.inl"
#undef RUREAL_SCRIPT_TYPE
		default:
			return nullptr;
		}
	}

	namespace
	{
		const FRsValueCodec* const GBuiltinCodecPointers[] = {
#define RUREAL_SCRIPT_TYPE(KindName, RustConstant, Tag, Reflection, Aliases) &G##KindName##Codec,
#include "../../../../Rust/crates/rureal-sys/script_types.inl"
#undef RUREAL_SCRIPT_TYPE
		};

		bool IsBuiltinCodecPointer(const FRsValueCodec* Codec)
		{
			if (Codec == nullptr)
			{
				return false;
			}
			for (const FRsValueCodec* Builtin : GBuiltinCodecPointers)
			{
				if (Builtin == Codec)
				{
					return true;
				}
			}
			return false;
		}
	}

	bool ValidateValueCodec(const FRsValueCodec* Codec, FRsValueError& Error)
	{
		Error.Clear();
		if (Codec != nullptr)
		{
			Error.Codec = Codec;
		}
		return ValidateCodecRec(Codec, Error, 0);
	}

	bool ValidateValueSlot(const FRsValueCodec* Codec, const FRsValueSlot& Slot, FRsValueError& Error)
	{
		if (Codec == nullptr)
		{
			Error.Set(EResult::InvalidArgument, "value slot has no codec.");
			return false;
		}
		if (Slot.Data == nullptr)
		{
			Error.Set(EResult::EntryFailed, "value slot data is null.", Codec);
			return false;
		}
		if ((Codec->Flags & ECodecFlags::HostManaged) != 0)
		{
			return true;
		}
		if (Codec->Alignment <= 0 || !IsPowerOfTwo(Codec->Alignment))
		{
			Error.Set(EResult::InvalidArgument, "codec alignment is malformed.", Codec);
			return false;
		}
		if (reinterpret_cast<std::uintptr_t>(Slot.Data) % static_cast<std::uintptr_t>(Codec->Alignment) != 0)
		{
			Error.Set(EResult::InvalidArgument, "value slot is not aligned for its codec.", Codec);
			return false;
		}
		if (Slot.Size > 0 && Codec->Size > 0 && Slot.Size < Codec->Size)
		{
			Error.Set(EResult::EntryFailed, "value slot is smaller than its codec.", Codec);
			return false;
		}
		return true;
	}

	bool ReadValue(const FRsValueContext& Context, const FRsValueSlot& Slot, FRsValuePayload& Out, FRsValueError& Error)
	{
		Error.Clear();
		const FRsValueCodec* Codec = ResolveCodec(Context, Error);
		if (Codec == nullptr)
		{
			return false;
		}
		if (!ValidateValueCodec(Codec, Error) || !ValidateValueSlot(Codec, Slot, Error))
		{
			return false;
		}
		FRsValueContext Resolved = Context;
		Resolved.Codec = Codec;
		if (!Codec->Read(Resolved, Slot, Out, Error))
		{
			if (Error.IsOk())
			{
				Error.Set(EResult::EntryFailed, "value read failed.", Codec);
			}
			return false;
		}
		return true;
	}

	bool WriteValue(const FRsValueContext& Context, FRsValueSlot& Slot, const FRsValuePayload& Value, FRsValueError& Error)
	{
		Error.Clear();
		const FRsValueCodec* Codec = ResolveCodec(Context, Error);
		if (Codec == nullptr)
		{
			return false;
		}
		if (!ValidateValueCodec(Codec, Error) || !ValidateValueSlot(Codec, Slot, Error))
		{
			return false;
		}
		FRsValueContext Resolved = Context;
		Resolved.Codec = Codec;
		if (!Codec->Write(Resolved, Slot, Value, Error))
		{
			if (Error.IsOk())
			{
				Error.Set(EResult::EntryFailed, "value write failed.", Codec);
			}
			return false;
		}
		return true;
	}

	bool CloneValue(const FRsValueContext& Context, const FRsValueSlot& Source,
		FRsValueSlot& Destination, FRsValueError& Error)
	{
		Error.Clear();
		FRsValueContext Resolved = Context;
		if (Resolved.Codec == nullptr)
		{
			Resolved.Codec = Source.Codec != nullptr ? Source.Codec : Destination.Codec;
		}
		const FRsValueCodec* Codec = ResolveCodec(Resolved, Error);
		if (Codec == nullptr)
		{
			return false;
		}
		if (!ValidateValueCodec(Codec, Error))
		{
			return false;
		}
		if (Source.Codec != nullptr && Source.Codec != Codec)
		{
			Error.Set(EResult::InvalidArgument, "source slot codec does not match the clone codec.", Codec);
			return false;
		}
		if (Destination.Codec != nullptr && Destination.Codec != Codec)
		{
			Error.Set(EResult::InvalidArgument, "destination slot codec does not match the clone codec.", Codec);
			return false;
		}
		if (!ValidateValueSlot(Codec, Source, Error) || !ValidateValueSlot(Codec, Destination, Error))
		{
			return false;
		}
		Resolved.Codec = Codec;
		if (!Codec->Clone(Resolved, Source, Destination, Error))
		{
			if (Error.IsOk())
			{
				Error.Set(EResult::EntryFailed, "value clone failed.", Codec);
			}
			return false;
		}
		return true;
	}

	int32 GetValueSize(const FRsValueContext& Context, const FRsValueSlot& Slot, FRsValueError& Error)
	{
		Error.Clear();
		const FRsValueCodec* Codec = ResolveCodec(Context, Error);
		if (Codec == nullptr)
		{
			return -1;
		}
		if (!ValidateValueCodec(Codec, Error) || !ValidateValueSlot(Codec, Slot, Error))
		{
			return -1;
		}
		if ((Codec->Flags & ECodecFlags::Text) != 0)
		{
			FRsValueContext Resolved = Context;
			Resolved.Codec = Codec;
			FRsValuePayload Payload;
			if (!Codec->Read(Resolved, Slot, Payload, Error))
			{
				return -1;
			}
			return Payload.TextLength >= 0 ? Payload.TextLength : -1;
		}
		if (Codec->Size > 0)
		{
			return Codec->Size;
		}
		Error.Set(EResult::EntryFailed, "value size is host-defined for this codec.", Codec);
		return -1;
	}

	bool ContainerOp(const FRsValueContext& Context, const FRsValueSlot& Container,
		FRsValueContainerRequest& Request, FRsValueError& Error)
	{
		Error.Clear();
		FRsValueContext Resolved = Context;
		if (Resolved.Codec == nullptr && Container.Codec != nullptr)
		{
			Resolved.Codec = Container.Codec;
		}
		const FRsValueCodec* Codec = ResolveCodec(Resolved, Error);
		if (Codec == nullptr)
		{
			return false;
		}
		if (!ValidateValueCodec(Codec, Error) || !ValidateValueSlot(Codec, Container, Error))
		{
			return false;
		}
		if (Codec->Container == nullptr)
		{
			Error.Set(EResult::InvalidArgument, "codec does not support container operations.", Codec);
			return false;
		}
		Resolved.Codec = Codec;
		Resolved.Index = Request.Index;
		Resolved.Access = Request.Access;
		if (!Codec->Container(Resolved, Container, Request, Error))
		{
			if (Error.IsOk())
			{
				Error.Set(EResult::EntryFailed, "container operation failed.", Codec, Request.Index);
			}
			return false;
		}
		return true;
	}

	// -------------------------------------------------------------------------
	// arena / registry
	// -------------------------------------------------------------------------

	struct FRsValueCodecArena::FImpl
	{
		struct FAllocation
		{
			void* Ptr = nullptr;
			size_t ByteCount = 0;
			size_t Alignment = 1;
		};

		std::vector<FAllocation> Allocations;
		std::unordered_set<const void*> CodecNodes;
		std::unordered_set<const void*> Layouts;
		std::unordered_set<const void*> FieldArrays;
		int32 NodeCount = 0;
		int32 ByteCount = 0;
	};

	FRsValueCodecArena::FRsValueCodecArena()
	{
		Impl = static_cast<FImpl*>(::operator new(sizeof(FImpl)));
		new (Impl) FImpl();
	}

	FRsValueCodecArena::~FRsValueCodecArena()
	{
		Reset();
		Impl->~FImpl();
		::operator delete(Impl);
		Impl = nullptr;
	}

	void FRsValueCodecArena::Reset()
	{
		if (Impl == nullptr)
		{
			return;
		}
		for (const FImpl::FAllocation& Allocation : Impl->Allocations)
		{
			::operator delete(Allocation.Ptr, std::align_val_t(Allocation.Alignment));
		}
		Impl->Allocations.clear();
		Impl->CodecNodes.clear();
		Impl->Layouts.clear();
		Impl->FieldArrays.clear();
		Impl->NodeCount = 0;
		Impl->ByteCount = 0;
	}

	const FRsValueCodec* FRsValueCodecArena::Allocate(const FRsValueCodec& Prototype, FRsValueError& Error)
	{
		if (!ValidateValueCodec(&Prototype, Error))
		{
			return nullptr;
		}
		const size_t ByteCount = sizeof(FRsValueCodec);
		const size_t Alignment = alignof(FRsValueCodec);
		void* Memory = ::operator new(ByteCount, std::align_val_t(Alignment));
		new (Memory) FRsValueCodec(Prototype);
		Impl->Allocations.push_back({ Memory, ByteCount, Alignment });
		Impl->CodecNodes.insert(Memory);
		++Impl->NodeCount;
		Impl->ByteCount += static_cast<int32>(ByteCount);
		return static_cast<const FRsValueCodec*>(Memory);
	}

	const FRsValueStructLayout* FRsValueCodecArena::AllocateStructLayout(
		const FRsValueStructField* Fields, int32 FieldCount, int32 Size, int32 Alignment, FRsValueError& Error)
	{
		if (!IsStructLayoutValidForBuild(Fields, FieldCount, Size, Alignment, Error))
		{
			return nullptr;
		}
		const size_t LayoutBytes = sizeof(FRsValueStructLayout);
		void* LayoutMemory = ::operator new(LayoutBytes, std::align_val_t(alignof(FRsValueStructLayout)));
		FRsValueStructField* FieldCopy = nullptr;
		size_t FieldBytes = 0;
		if (FieldCount > 0)
		{
			FieldBytes = static_cast<size_t>(FieldCount) * sizeof(FRsValueStructField);
			FieldCopy = static_cast<FRsValueStructField*>(
				::operator new(FieldBytes, std::align_val_t(alignof(FRsValueStructField))));
			for (int32 Index = 0; Index < FieldCount; ++Index)
			{
				new (&FieldCopy[Index]) FRsValueStructField(Fields[Index]);
				if (Fields[Index].Name != nullptr)
				{
					// Caller-owned field name strings are only guaranteed for the compose call;
					// keep an arena-owned copy because validation reads names on later operations.
					const size_t NameBytes = std::strlen(Fields[Index].Name) + 1;
					ANSICHAR* NameCopy = static_cast<ANSICHAR*>(
						::operator new(NameBytes, std::align_val_t(1)));
					std::memcpy(NameCopy, Fields[Index].Name, NameBytes);
					FieldCopy[Index].Name = NameCopy;
					Impl->Allocations.push_back({ NameCopy, NameBytes, 1 });
					Impl->ByteCount += static_cast<int32>(NameBytes);
				}
			}
		}
		new (LayoutMemory) FRsValueStructLayout();
		FRsValueStructLayout* Layout = static_cast<FRsValueStructLayout*>(LayoutMemory);
		Layout->Fields = FieldCopy;
		Layout->FieldCount = FieldCount;
		Layout->Size = Size;
		Layout->Alignment = Alignment;
		Impl->Allocations.push_back({ LayoutMemory, LayoutBytes, alignof(FRsValueStructLayout) });
		Impl->Layouts.insert(LayoutMemory);
		if (FieldCopy != nullptr)
		{
			Impl->Allocations.push_back({ FieldCopy, FieldBytes, alignof(FRsValueStructField) });
			Impl->FieldArrays.insert(FieldCopy);
		}
		Impl->ByteCount += static_cast<int32>(LayoutBytes + FieldBytes);
		return Layout;
	}

	const FRsValueCodec* FRsValueCodecArena::BuildOptional(const FRsValueCodec* Element, FRsValueError& Error)
	{
		if (Element == nullptr)
		{
			Error.Set(EResult::InvalidArgument, "optional composition requires an element codec.");
			return nullptr;
		}
		if (!ValidateValueCodec(Element, Error))
		{
			return nullptr;
		}
		FRsValueCodec Prototype = GOptionalCodec;
		Prototype.Element = Element;
		if ((Element->Flags & ECodecFlags::HostManaged) != 0)
		{
			Prototype.Flags |= ECodecFlags::HostManaged;
			Prototype.Size = 0;
			Prototype.Alignment = 1;
			Prototype.PayloadOffset = 0;
		}
		else
		{
			if (Element->Size <= 0)
			{
				Error.Set(EResult::InvalidArgument, "canonical optional requires a fixed-size element codec.");
				return nullptr;
			}
			Prototype.Alignment = GetOptionalPayloadAlignment(Element);
			Prototype.PayloadOffset = GetOptionalPayloadOffset(Element);
			Prototype.Size = GetOptionalTotalSize(Element);
		}
		return Allocate(Prototype, Error);
	}

	const FRsValueCodec* FRsValueCodecArena::BuildArray(const FRsValueCodec* Element, FRsValueError& Error)
	{
		if (Element == nullptr)
		{
			Error.Set(EResult::InvalidArgument, "array composition requires an element codec.");
			return nullptr;
		}
		if (!ValidateValueCodec(Element, Error))
		{
			return nullptr;
		}
		FRsValueCodec Prototype = GArrayCodec;
		Prototype.Element = Element;
		if ((Element->Flags & ECodecFlags::HostManaged) != 0)
		{
			Prototype.Flags |= ECodecFlags::HostManaged;
			Prototype.Size = 0;
			Prototype.Alignment = 1;
		}
		else if (Element->Size <= 0)
		{
			Error.Set(EResult::InvalidArgument, "canonical array requires a fixed-size element codec.");
			return nullptr;
		}
		return Allocate(Prototype, Error);
	}

	const FRsValueCodec* FRsValueCodecArena::BuildSet(const FRsValueCodec* Element, FRsValueError& Error)
	{
		if (Element == nullptr)
		{
			Error.Set(EResult::InvalidArgument, "set composition requires an element codec.");
			return nullptr;
		}
		if (!ValidateValueCodec(Element, Error))
		{
			return nullptr;
		}
		FRsValueCodec Prototype = GSetCodec;
		Prototype.Element = Element;
		if ((Element->Flags & ECodecFlags::HostManaged) != 0)
		{
			Prototype.Flags |= ECodecFlags::HostManaged;
			Prototype.Size = 0;
			Prototype.Alignment = 1;
		}
		else if (Element->Size <= 0)
		{
			Error.Set(EResult::InvalidArgument, "canonical set requires a fixed-size element codec.");
			return nullptr;
		}
		return Allocate(Prototype, Error);
	}

	const FRsValueCodec* FRsValueCodecArena::BuildMap(const FRsValueCodec* Key, const FRsValueCodec* Element, FRsValueError& Error)
	{
		if (Key == nullptr || Element == nullptr)
		{
			Error.Set(EResult::InvalidArgument, "map composition requires key and value codecs.");
			return nullptr;
		}
		if (!ValidateValueCodec(Key, Error) || !ValidateValueCodec(Element, Error))
		{
			return nullptr;
		}
		FRsValueCodec Prototype = GMapCodec;
		Prototype.Key = Key;
		Prototype.Element = Element;
		if ((Key->Flags & ECodecFlags::HostManaged) != 0 || (Element->Flags & ECodecFlags::HostManaged) != 0)
		{
			Prototype.Flags |= ECodecFlags::HostManaged;
			Prototype.Size = 0;
			Prototype.Alignment = 1;
		}
		else if (Key->Size <= 0 || Element->Size <= 0)
		{
			Error.Set(EResult::InvalidArgument, "canonical map requires fixed-size key and value codecs.");
			return nullptr;
		}
		return Allocate(Prototype, Error);
	}

	const FRsValueCodec* FRsValueCodecArena::BuildStruct(
		const FRsValueStructField* Fields, int32 FieldCount, FRsValueError& Error)
	{
		if (FieldCount < 0 || (FieldCount > 0 && Fields == nullptr))
		{
			Error.Set(EResult::InvalidArgument, "struct composition input is malformed.");
			return nullptr;
		}
		int32 Alignment = 1;
		int32 Size = 0;
		bool bHostManaged = false;
		for (int32 Index = 0; Index < FieldCount; ++Index)
		{
			const FRsValueStructField& Field = Fields[Index];
			if (Field.Codec == nullptr || Field.Offset < 0)
			{
				Error.Set(EResult::InvalidArgument, "struct field is missing a codec or offset.", nullptr, Index);
				return nullptr;
			}
			if (!ValidateValueCodec(Field.Codec, Error))
			{
				return nullptr;
			}
			if ((Field.Codec->Flags & ECodecFlags::HostManaged) != 0 || Field.Codec->Size <= 0)
			{
				bHostManaged = true;
				continue;
			}
			Alignment = MaxInt32(Alignment, Field.Codec->Alignment);
			if (Field.Offset % Field.Codec->Alignment != 0)
			{
				Error.Set(EResult::InvalidArgument, "struct field is misaligned.", nullptr, Index);
				return nullptr;
			}
			const int64 FieldEnd = static_cast<int64>(Field.Offset) + Field.Codec->Size;
			if (FieldEnd > Int32Max)
			{
				Error.Set(EResult::InvalidArgument, "struct field extends beyond the supported size.", nullptr, Index);
				return nullptr;
			}
			Size = MaxInt32(Size, static_cast<int32>(FieldEnd));
		}
		int32 AlignedSize = 0;
		if (!AlignUpChecked(Size, Alignment, AlignedSize))
		{
			Error.Set(EResult::InvalidArgument, "struct size overflows.");
			return nullptr;
		}
		const FRsValueStructLayout* Layout = AllocateStructLayout(
			Fields, FieldCount, bHostManaged ? 0 : AlignedSize, bHostManaged ? 1 : Alignment, Error);
		if (Layout == nullptr)
		{
			return nullptr;
		}
		FRsValueCodec Prototype = GStructCodec;
		Prototype.StructLayout = Layout;
		Prototype.Size = bHostManaged ? 0 : AlignedSize;
		Prototype.Alignment = bHostManaged ? 1 : Alignment;
		if (bHostManaged)
		{
			Prototype.Flags |= ECodecFlags::HostManaged;
		}
		return Allocate(Prototype, Error);
	}

	int32 FRsValueCodecArena::GetNodeCount() const
	{
		return Impl != nullptr ? Impl->NodeCount : 0;
	}

	int32 FRsValueCodecArena::GetByteCount() const
	{
		return Impl != nullptr ? Impl->ByteCount : 0;
	}

	bool FRsValueCodecArena::ContainsCodec(const void* Pointer) const
	{
		return Impl != nullptr && Pointer != nullptr
			&& Impl->CodecNodes.find(Pointer) != Impl->CodecNodes.end();
	}

	bool FRsValueCodecArena::ContainsLayout(const void* Pointer) const
	{
		return Impl != nullptr && Pointer != nullptr
			&& Impl->Layouts.find(Pointer) != Impl->Layouts.end();
	}

	bool FRsValueCodecArena::ContainsFieldArray(const void* Pointer) const
	{
		return Impl != nullptr && Pointer != nullptr
			&& Impl->FieldArrays.find(Pointer) != Impl->FieldArrays.end();
	}

	const FRsValueCodec* FRsValueCodecRegistry::FindBuiltin(EScriptTypeKind Kind) const
	{
		return GetBuiltinCodec(Kind);
	}

	const FRsValueCodec* FRsValueCodecRegistry::ComposeOptional(const FRsValueCodec* Element, FRsValueError& Error)
	{
		return Arena.BuildOptional(Element, Error);
	}

	const FRsValueCodec* FRsValueCodecRegistry::ComposeArray(const FRsValueCodec* Element, FRsValueError& Error)
	{
		return Arena.BuildArray(Element, Error);
	}

	const FRsValueCodec* FRsValueCodecRegistry::ComposeSet(const FRsValueCodec* Element, FRsValueError& Error)
	{
		return Arena.BuildSet(Element, Error);
	}

	const FRsValueCodec* FRsValueCodecRegistry::ComposeMap(
		const FRsValueCodec* Key, const FRsValueCodec* Element, FRsValueError& Error)
	{
		return Arena.BuildMap(Key, Element, Error);
	}

	const FRsValueCodec* FRsValueCodecRegistry::ComposeStruct(
		const FRsValueStructField* Fields, int32 FieldCount, FRsValueError& Error)
	{
		return Arena.BuildStruct(Fields, FieldCount, Error);
	}

	const FRsValueCodec* FRsValueCodecRegistry::Allocate(const FRsValueCodec& Prototype, FRsValueError& Error)
	{
		return Arena.Allocate(Prototype, Error);
	}

	FRsValueCodecArena& FRsValueCodecRegistry::GetArena()
	{
		return Arena;
	}

	const FRsValueCodecArena& FRsValueCodecRegistry::GetArena() const
	{
		return Arena;
	}

	void FRsValueCodecRegistry::Reset()
	{
		Arena.Reset();
	}

	namespace
	{
		const ANSICHAR* const GStaleCodecMessage = "codec handle expired or owner module unloaded";

		struct FRsHostCodecOwnerState
		{
			struct FActiveScope
			{
				uint64 EntryId = 0;
				uint64 ModuleToken = 0;
			};

			FRsValueCodecRegistry HostShared;
			std::unordered_map<uint64, std::unique_ptr<FRsValueCodecRegistry>> ModuleRegistries;
			std::unordered_map<uint64, std::unique_ptr<FRsValueCodecRegistry>> EntryRegistries;
			std::vector<FActiveScope> ActiveScopes;
		};

		struct FRsHostCodecRegistryTable
		{
			std::mutex Mutex;
			std::unordered_map<const void*, std::unique_ptr<FRsHostCodecOwnerState>> Hosts;
		};

		FRsHostCodecRegistryTable& GetHostCodecRegistryTable()
		{
			static FRsHostCodecRegistryTable Table;
			return Table;
		}

		FRsHostCodecOwnerState& GetHostCodecStateLocked(FRsHostCodecRegistryTable& Table, const void* HostOwner)
		{
			std::unique_ptr<FRsHostCodecOwnerState>& Entry = Table.Hosts[HostOwner];
			if (!Entry)
			{
				Entry = std::make_unique<FRsHostCodecOwnerState>();
			}
			return *Entry;
		}

		FRsValueCodecRegistry& GetModuleCodecRegistryLocked(FRsHostCodecOwnerState& State, uint64 ModuleToken)
		{
			std::unique_ptr<FRsValueCodecRegistry>& Entry = State.ModuleRegistries[ModuleToken];
			if (!Entry)
			{
				Entry = std::make_unique<FRsValueCodecRegistry>();
			}
			return *Entry;
		}

		FRsValueCodecRegistry& GetEntryCodecRegistryLocked(FRsHostCodecOwnerState& State, uint64 EntryId)
		{
			std::unique_ptr<FRsValueCodecRegistry>& Entry = State.EntryRegistries[EntryId];
			if (!Entry)
			{
				Entry = std::make_unique<FRsValueCodecRegistry>();
			}
			return *Entry;
		}

		template <typename Predicate>
		bool AnyCodecArenaContains(
			const std::unordered_map<const void*, std::unique_ptr<FRsHostCodecOwnerState>>& Hosts,
			Predicate Matches)
		{
			for (const auto& HostPair : Hosts)
			{
				const FRsHostCodecOwnerState& State = *HostPair.second;
				if (Matches(State.HostShared))
				{
					return true;
				}
				for (const auto& Pair : State.ModuleRegistries)
				{
					if (Pair.second && Matches(*Pair.second))
					{
						return true;
					}
				}
				for (const auto& Pair : State.EntryRegistries)
				{
					if (Pair.second && Matches(*Pair.second))
					{
						return true;
					}
				}
			}
			return false;
		}

		bool TableContainsCodecLocked(const FRsHostCodecRegistryTable& Table, const FRsValueCodec* Codec)
		{
			if (Codec == nullptr)
			{
				return false;
			}
			if (IsBuiltinCodecPointer(Codec))
			{
				return true;
			}
			return AnyCodecArenaContains(Table.Hosts, [Codec](const FRsValueCodecRegistry& Registry)
			{
				return Registry.GetArena().ContainsCodec(Codec);
			});
		}

		bool TableContainsLayoutLocked(const FRsHostCodecRegistryTable& Table, const void* Pointer)
		{
			return AnyCodecArenaContains(Table.Hosts, [Pointer](const FRsValueCodecRegistry& Registry)
			{
				return Registry.GetArena().ContainsLayout(Pointer);
			});
		}

		bool TableContainsFieldArrayLocked(const FRsHostCodecRegistryTable& Table, const void* Pointer)
		{
			return AnyCodecArenaContains(Table.Hosts, [Pointer](const FRsValueCodecRegistry& Registry)
			{
				return Registry.GetArena().ContainsFieldArray(Pointer);
			});
		}

		bool ValidateCodecTreeLocked(const FRsHostCodecRegistryTable& Table, const FRsValueCodec* Codec,
			FRsValueError& Error, int32 Depth)
		{
			if (Codec == nullptr || Depth > MaxCodecValidationDepth)
			{
				return true;
			}
			if (!TableContainsCodecLocked(Table, Codec))
			{
				Error.Set(EResult::EntryFailed, GStaleCodecMessage, Codec);
				return false;
			}
			const EScriptTypeKind Kind = Codec->Kind;
			switch (Kind)
			{
			case EScriptTypeKind::Optional:
			case EScriptTypeKind::Array:
			case EScriptTypeKind::Set:
				return ValidateCodecTreeLocked(Table, Codec->Element, Error, Depth + 1);
			case EScriptTypeKind::Map:
				return ValidateCodecTreeLocked(Table, Codec->Key, Error, Depth + 1)
					&& ValidateCodecTreeLocked(Table, Codec->Element, Error, Depth + 1);
			case EScriptTypeKind::Struct:
			{
				const FRsValueStructLayout* Layout = Codec->StructLayout;
				if (Layout == nullptr)
				{
					return true;
				}
				if (!TableContainsLayoutLocked(Table, Layout))
				{
					Error.Set(EResult::EntryFailed, GStaleCodecMessage, Codec);
					return false;
				}
				if (Layout->FieldCount <= 0 || Layout->Fields == nullptr)
				{
					return true;
				}
				if (!TableContainsFieldArrayLocked(Table, Layout->Fields))
				{
					Error.Set(EResult::EntryFailed, GStaleCodecMessage, Codec);
					return false;
				}
				for (int32 Index = 0; Index < Layout->FieldCount; ++Index)
				{
					if (!ValidateCodecTreeLocked(Table, Layout->Fields[Index].Codec, Error, Depth + 1))
					{
						return false;
					}
				}
				return true;
			}
			default:
				return true;
			}
		}

		void ResetOwnerStateArenas(FRsHostCodecOwnerState& State)
		{
			State.HostShared.Reset();
			for (auto& Pair : State.ModuleRegistries)
			{
				if (Pair.second)
				{
					Pair.second->Reset();
				}
			}
			for (auto& Pair : State.EntryRegistries)
			{
				if (Pair.second)
				{
					Pair.second->Reset();
				}
			}
			State.ModuleRegistries.clear();
			State.EntryRegistries.clear();
		}
	}

	namespace RustBridge
	{
		FRsValueCodecRegistry& GetRegistry(const void* HostOwner)
		{
			FRsHostCodecRegistryTable& Table = GetHostCodecRegistryTable();
			std::lock_guard<std::mutex> Lock(Table.Mutex);
			return GetHostCodecStateLocked(Table, HostOwner).HostShared;
		}

		FRsValueCodecRegistry& GetActiveRegistry(const void* HostOwner, uint64 OwnerToken)
		{
			FRsHostCodecRegistryTable& Table = GetHostCodecRegistryTable();
			std::lock_guard<std::mutex> Lock(Table.Mutex);
			FRsHostCodecOwnerState& State = GetHostCodecStateLocked(Table, HostOwner);
			if (!State.ActiveScopes.empty())
			{
				const FRsHostCodecOwnerState::FActiveScope& Scope = State.ActiveScopes.back();
				if (Scope.ModuleToken != 0)
				{
					return GetModuleCodecRegistryLocked(State, Scope.ModuleToken);
				}
				if (OwnerToken != 0)
				{
					return GetModuleCodecRegistryLocked(State, OwnerToken);
				}
				if (Scope.EntryId != 0)
				{
					return GetEntryCodecRegistryLocked(State, Scope.EntryId);
				}
				return State.HostShared;
			}
			if (OwnerToken != 0)
			{
				return GetModuleCodecRegistryLocked(State, OwnerToken);
			}
			return State.HostShared;
		}

		void BeginModuleScope(const void* HostOwner, uint64 ModuleToken, uint64 EntryId)
		{
			FRsHostCodecRegistryTable& Table = GetHostCodecRegistryTable();
			std::lock_guard<std::mutex> Lock(Table.Mutex);
			FRsHostCodecOwnerState& State = GetHostCodecStateLocked(Table, HostOwner);
			State.ActiveScopes.push_back({ EntryId, ModuleToken });
		}

		void EndModuleScope(const void* HostOwner)
		{
			FRsHostCodecRegistryTable& Table = GetHostCodecRegistryTable();
			std::lock_guard<std::mutex> Lock(Table.Mutex);
			const auto Found = Table.Hosts.find(HostOwner);
			if (Found != Table.Hosts.end() && Found->second && !Found->second->ActiveScopes.empty())
			{
				Found->second->ActiveScopes.pop_back();
			}
		}

		void ResetModule(const void* HostOwner, uint64 ModuleToken, uint64 EntryId)
		{
			FRsHostCodecRegistryTable& Table = GetHostCodecRegistryTable();
			std::lock_guard<std::mutex> Lock(Table.Mutex);
			const auto Found = Table.Hosts.find(HostOwner);
			if (Found == Table.Hosts.end() || !Found->second)
			{
				return;
			}
			FRsHostCodecOwnerState& State = *Found->second;
			if (ModuleToken != 0)
			{
				State.ModuleRegistries.erase(ModuleToken);
			}
			if (EntryId != 0)
			{
				State.EntryRegistries.erase(EntryId);
			}
		}

		void ResetRegistry(const void* HostOwner)
		{
			FRsHostCodecRegistryTable& Table = GetHostCodecRegistryTable();
			std::lock_guard<std::mutex> Lock(Table.Mutex);
			const auto Found = Table.Hosts.find(HostOwner);
			if (Found != Table.Hosts.end() && Found->second)
			{
				ResetOwnerStateArenas(*Found->second);
			}
		}

		void ResetAllRegistries()
		{
			FRsHostCodecRegistryTable& Table = GetHostCodecRegistryTable();
			std::lock_guard<std::mutex> Lock(Table.Mutex);
			for (auto& Pair : Table.Hosts)
			{
				if (Pair.second)
				{
					ResetOwnerStateArenas(*Pair.second);
				}
			}
		}

		bool IsLiveCodec(const FRsValueCodec* Codec)
		{
			FRsHostCodecRegistryTable& Table = GetHostCodecRegistryTable();
			std::lock_guard<std::mutex> Lock(Table.Mutex);
			return TableContainsCodecLocked(Table, Codec);
		}

		bool ValidateCodecTree(const FRsValueCodec* Codec, FRsValueError& Error)
		{
			FRsHostCodecRegistryTable& Table = GetHostCodecRegistryTable();
			std::lock_guard<std::mutex> Lock(Table.Mutex);
			return ValidateCodecTreeLocked(Table, Codec, Error, 0);
		}

		bool DescribeCodec(const FRsValueCodec* Codec, uint32& OutKind, int32& OutSize,
			int32& OutAlignment, uint32& OutFlags, FRsValueError& Error)
		{
			Error.Clear();
			if (Codec == nullptr)
			{
				Error.Set(EResult::InvalidArgument, "codec node is null.");
				return false;
			}
			FRsHostCodecRegistryTable& Table = GetHostCodecRegistryTable();
			std::lock_guard<std::mutex> Lock(Table.Mutex);
			if (!TableContainsCodecLocked(Table, Codec))
			{
				Error.Set(EResult::EntryFailed, GStaleCodecMessage, Codec);
				return false;
			}
			OutKind = static_cast<uint32>(Codec->Kind);
			OutSize = Codec->Size;
			OutAlignment = Codec->Alignment;
			OutFlags = Codec->Flags;
			return true;
		}
	}
}

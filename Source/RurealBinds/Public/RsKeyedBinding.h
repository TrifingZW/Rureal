#pragma once

#include "RsBindsRegistry.h"

#include <cstddef>
#include <cstdint>
#include <cstring>
#include <string_view>
#include <type_traits>

class UClass;
class UFunction;
class UObject;

namespace Rureal::Interop
{
	namespace ValueCodec
	{
		struct FRsValueCodec;
		struct FRsValueError;
		struct FRsValueContext;
		struct FRsValueSlot;
		struct FRsValuePayload;
		struct FRsValueContainerRequest;
		struct FRsValueStructField;
	}

	struct FRsScriptAccessPath;
	struct FRsScriptTypeDescriptor;
	struct FRsScriptValue;
	struct FRsPropertyValueNode;
	struct FRsScriptClassDescriptor;
	struct FRsScriptEnumDescriptor;
	struct FRsScriptStructDescriptor;
	struct FRsScriptInterfaceDescriptor;
	struct FRsScriptDelegateDescriptor;
	struct FRsScriptExtension;
}

#if PLATFORM_WINDOWS
#define RUREAL_KEYED_CC __cdecl
#else
#define RUREAL_KEYED_CC
#endif

namespace Rureal::KeyedAbi
{
	static_assert(sizeof(void*) == 8 && sizeof(void (*)()) == 8, "Rureal c64 requires 64-bit pointers");

	template <typename T, int32 Size>
	constexpr bool MatchesSize()
	{
		if constexpr (std::is_void_v<T>)
		{
			return Size == 0;
		}
		else
		{
			return sizeof(T) == Size;
		}
	}

	constexpr bool Consume(std::string_view& Text, std::string_view Prefix)
	{
		if (Text.substr(0, Prefix.size()) != Prefix)
		{
			return false;
		}
		Text.remove_prefix(Prefix.size());
		return true;
	}

	constexpr bool ConsumeTypeToken(std::string_view& Key, std::string_view Token)
	{
		if (!Consume(Key, "_"))
		{
			return false;
		}
		for (const char Ch : Token)
		{
			const char Lower = Ch >= 'A' && Ch <= 'Z' ? static_cast<char>(Ch + ('a' - 'A')) : Ch;
			if (Key.empty() || Key.front() != Lower)
			{
				return false;
			}
			Key.remove_prefix(1);
		}
		return true;
	}

	constexpr bool IsCanonicalKey(std::string_view Key, std::string_view NativeBinder,
		std::string_view Function, std::string_view Result, std::string_view Arguments)
	{
		// Some producers live in a nested namespace of the wire binder.
		const std::string_view Binder = NativeBinder.substr(0, NativeBinder.find("::"));
		if (!Consume(Key, Binder) || !Consume(Key, "_") || !Consume(Key, Function) || !Consume(Key, "_v")
			|| Key.empty() || Key.front() < '1' || Key.front() > '9')
		{
			return false;
		}

		uint64 Version = 0;
		while (!Key.empty() && Key.front() >= '0' && Key.front() <= '9')
		{
			Version = Version * 10 + (Key.front() - '0');
			if (Version > 0xffffffffu)
			{
				return false;
			}
			Key.remove_prefix(1);
		}
		if (!ConsumeTypeToken(Key, Result))
		{
			return false;
		}
		while (!Arguments.empty())
		{
			const auto Comma = Arguments.find(',');
			std::string_view Token = Arguments.substr(0, Comma);
			const auto Start = Token.find_first_not_of(' ');
			if (Start == std::string_view::npos)
			{
				return false;
			}
			Token = Token.substr(Start, Token.find_last_not_of(' ') - Start + 1);
			if (!ConsumeTypeToken(Key, Token))
			{
				return false;
			}
			if (Comma == std::string_view::npos)
			{
				break;
			}
			Arguments.remove_prefix(Comma + 1);
		}
		return Key == "_c64";
	}

	static_assert(IsCanonicalKey("Bind_Test_Read_v1_u64_c64", "Bind_Test", "Read", "U64", ""));
	static_assert(IsCanonicalKey("Bind_Test_Register_v2_bool_u64_utf8_c64",
		"Bind_Test::Native", "Register", "Bool", "U64, Utf8"));
	static_assert(!IsCanonicalKey("Bind_Test_Register_v2_bool_utf8_u64_c64",
		"Bind_Test::Native", "Register", "Bool", "U64, Utf8"));
	static_assert(IsCanonicalKey("Bind_Test_Register_v1_bool_enumdescriptor_c64",
		"Bind_Test", "Register", "Bool", "EnumDescriptor"));
	static_assert(!IsCanonicalKey("Bind_Test_Register_v1_bool_enumdescriptor_c64",
		"Bind_Test", "Register", "Bool", "StructDescriptor"));

// Token names are part of the wire key. Add a new token rather than changing
// an existing token's ABI, including the signature of a callback type.
#define RUREAL_ABI_TYPE(Token, Native, Rust, Size) \
	using Token = Native; \
	static_assert(MatchesSize<Token, Size>(), "Rureal c64 type size mismatch: " #Token);
#include "../../../Rust/crates/rureal-core/keyed_binding_types.inl"
#undef RUREAL_ABI_TYPE

	enum class ERegistrationContract
	{
		Unchecked,
		TransferOnSuccess,
		CopyBeforeReturn,
	};

	enum class ERegistrationPointers
	{
		Unchecked,
		NonNullDescriptorAndRelease,
		NullTableOnlyWhenEmpty,
	};

	struct FRegistrationContract
	{
		ERegistrationContract Ownership = ERegistrationContract::Unchecked;
		ERegistrationPointers Pointers = ERegistrationPointers::Unchecked;
		int32 Size = 0;
		int32 Alignment = 0;
		int32 Version = 0;
	};

	constexpr FRegistrationContract GetRegistrationContract(std::string_view Binder, std::string_view Function)
	{
#define RUREAL_BINDING_POLICY(Policy, NativeBinder, Name, Field)
#define RUREAL_REGISTRATION_CONTRACT(Policy, NativeBinder, Name, Ownership, Pointers, Size, Alignment, Version) \
		if (Binder == #NativeBinder && Function == #Name) \
		{ \
			return {ERegistrationContract::Ownership, ERegistrationPointers::Pointers, Size, Alignment, Version}; \
		}
#include "../../../Rust/crates/rureal-core/keyed_binding_policy.inl"
#undef RUREAL_REGISTRATION_CONTRACT
#undef RUREAL_BINDING_POLICY
		return {};
	}

	template <auto Native, int32 Size, int32 Alignment, int32 Version, typename T>
	bool RUREAL_KEYED_CC RegisterTransferredDescriptor(const T* Descriptor, void* Owner, PayloadCallback Release)
	{
		static_assert(sizeof(T) == Size && alignof(T) == Alignment);
		static_assert(offsetof(T, AbiVersion) == 0 && offsetof(T, Size) == sizeof(int32));
		static_assert(std::is_same_v<decltype(T::AbiVersion), int32> && std::is_same_v<decltype(T::Size), int32>);
		if (Descriptor == nullptr || Release == nullptr || reinterpret_cast<std::uintptr_t>(Descriptor) % Alignment != 0)
		{
			UE_LOG(LogRurealBinds, Error, TEXT("Owned class registration rejected: missing or misaligned descriptor, or missing release callback."));
			return false;
		}

		// Only the fixed header is guaranteed readable until version and size match.
		int32 Header[2];
		std::memcpy(Header, Descriptor, sizeof(Header));
		if (Header[0] != Version || Header[1] != Size)
		{
			UE_LOG(LogRurealBinds, Error, TEXT("Owned class registration rejected: descriptor ABI/size %d/%d, expected %d/%d."),
				Header[0], Header[1], Version, Size);
			return false;
		}

		// Owner is an opaque (possibly null) token. Only the native callee can
		// accept the transfer; it may run Release inline, so don't touch it again.
		return Native(Descriptor, Owner, Release);
	}

	template <auto Native, int32 Size, int32 Alignment, typename T>
	bool RUREAL_KEYED_CC RegisterCopiedTable(const T* Table, int32 Count)
	{
		static_assert(sizeof(T) == Size && alignof(T) == Alignment);
		if (Count < 0 || (Count > 0 && (Table == nullptr || reinterpret_cast<std::uintptr_t>(Table) % Alignment != 0)))
		{
			UE_LOG(LogRurealBinds, Error, TEXT("Script extension registration rejected: invalid count or missing/misaligned non-empty table."));
			return false;
		}

		// The native callee validates the records and copies only the data it retains.
		return Native(Table, Count);
	}

	template <auto Native, ERegistrationContract Ownership, ERegistrationPointers Pointers,
		int32 Size, int32 Alignment, int32 Version>
	constexpr auto CheckedAddress()
	{
		if constexpr (Ownership == ERegistrationContract::TransferOnSuccess)
		{
			static_assert(Pointers == ERegistrationPointers::NonNullDescriptorAndRelease && Version > 0);
			decltype(Native) Address = &RegisterTransferredDescriptor<Native, Size, Alignment, Version>;
			return Address;
		}
		else if constexpr (Ownership == ERegistrationContract::CopyBeforeReturn)
		{
			static_assert(Pointers == ERegistrationPointers::NullTableOnlyWhenEmpty && Version == 0);
			decltype(Native) Address = &RegisterCopiedTable<Native, Size, Alignment>;
			return Address;
		}
		else
		{
			static_assert(Ownership == ERegistrationContract::Unchecked && Pointers == ERegistrationPointers::Unchecked);
			return Native;
		}
	}
}

// Include each manifest inside its binder namespace. Check the complete native
// signature before erasing the pointer type for the registry. Published keys
// predate c64 signature encoding, so pin their original argument byte counts
// and register their exact wire spelling just like canonical keys.
#define RUREAL_KEYED_BINDING(Binder, FunctionName, Key, Result, ...) \
	RUREAL_KEYED_BINDING_IMPL(Binder, FunctionName, Key, -1, Result, __VA_ARGS__)

// Field names the Rust entry preflight slot; native signature checking is unchanged.
#define RUREAL_REQUIRED_REGISTRATION(Binder, FunctionName, Key, Field, Result, ...) \
	RUREAL_KEYED_BINDING(Binder, FunctionName, Key, Result, __VA_ARGS__)

#define RUREAL_PUBLISHED_BINDING(Binder, FunctionName, Key, Size, Result, ...) \
	RUREAL_KEYED_BINDING_IMPL(Binder, FunctionName, Key, Size, Result, __VA_ARGS__)

#define RUREAL_KEYED_BINDING_IMPL(Binder, FunctionName, Key, PublishedSize, Result, ...) \
	namespace RurealKeyed_##FunctionName \
	{ \
		using namespace ::Rureal::KeyedAbi; \
		using Expected = ::Rureal::KeyedAbi::Result (RUREAL_KEYED_CC *)(__VA_ARGS__); \
		static_assert(std::is_same_v<Expected, decltype(&::Binder::FunctionName)>, \
			"Rureal c64 signature mismatch: " #Binder "." #FunctionName); \
		constexpr int32 ArgumentBytes = GetRurealFunctionSize(static_cast<Expected>(&::Binder::FunctionName)); \
		static_assert(PublishedSize == -1 || ArgumentBytes == PublishedSize, \
			"Rureal published argument size mismatch: " #Binder "." #FunctionName); \
		static_assert(PublishedSize != -1 || ::Rureal::KeyedAbi::IsCanonicalKey( \
			std::string_view(Key, sizeof(Key) - 1), #Binder, #FunctionName, #Result, #__VA_ARGS__), \
			"Rureal c64 key mismatch: " #Binder "." #FunctionName); \
		constexpr auto Contract = ::Rureal::KeyedAbi::GetRegistrationContract(#Binder, #FunctionName); \
		constexpr Expected Address = ::Rureal::KeyedAbi::CheckedAddress<&::Binder::FunctionName, \
			Contract.Ownership, Contract.Pointers, Contract.Size, Contract.Alignment, Contract.Version>(); \
		static const FRsBoundFunction Registration = FRsBindsRegistry::RegisterTypedBoundFunction( \
			::Binder::RurealBinderName, #Binder, Key, reinterpret_cast<void*>(Address), ArgumentBytes); \
	}

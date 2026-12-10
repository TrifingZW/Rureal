#pragma once

#include "CoreTypes.h"

#include <cstddef>
#include <type_traits>

namespace Rureal::Interop
{
	struct FRsScriptCallContext;

	namespace HostAbi
	{
		using EntryUtf8 = const ANSICHAR*;
		using CallUtf8 = const ANSICHAR*;
		// Historical native spelling; the address is not owned or writable by the module.
		using BoundAddress = void*;
		// Borrowed for the duration of one script callback.
		using ScriptCallContext = const FRsScriptCallContext*;
	}

#if PLATFORM_WINDOWS
#define RUREAL_HOST_CC_C __cdecl
#else
#define RUREAL_HOST_CC_C
#endif

#define RUREAL_HOST_VERSION(Version, PrefixBytes, PointerSlots) \
	constexpr int32 AbiVersion = Version; \
	constexpr int32 HostTableSize = static_cast<int32>(PrefixBytes + PointerSlots * sizeof(void*));
#define RUREAL_HOST_HEADER(Native, Rust, Type, Default, Offset)
#define RUREAL_HOST_TEXT(Native, Rust, Type, Slot)
#define RUREAL_HOST_CALLBACK(Native, Rust, NativeFn, RustFn, Convention, Return, Args, Presence, Slot) \
	extern "C" { using NativeFn = Return (RUREAL_HOST_CC_##Convention *) Args; }
#include "../../../../Rust/crates/rureal-sys/host_abi.inl"
#undef RUREAL_HOST_VERSION
#undef RUREAL_HOST_CALLBACK
#undef RUREAL_HOST_HEADER

	/** 固定前缀；宿主表版本或尺寸不匹配时也必须可读。 */
	struct FRsHostHeader
	{
#define RUREAL_HOST_VERSION(Version, PrefixBytes, PointerSlots)
#define RUREAL_HOST_HEADER(Native, Rust, Type, Default, Offset) Type Native = Default;
#define RUREAL_HOST_CALLBACK(Native, Rust, NativeFn, RustFn, Convention, Return, Args, Presence, Slot)
#include "../../../../Rust/crates/rureal-sys/host_abi.inl"
	};

	/** 入口调用期借出的表；模块按值复制，不保留表指针。 */
	struct FRsHostTable
	{
#undef RUREAL_HOST_TEXT
#undef RUREAL_HOST_CALLBACK
#define RUREAL_HOST_TEXT(Native, Rust, Type, Slot) HostAbi::Type Native = nullptr;
#define RUREAL_HOST_CALLBACK(Native, Rust, NativeFn, RustFn, Convention, Return, Args, Presence, Slot) \
	NativeFn Native = nullptr;
#include "../../../../Rust/crates/rureal-sys/host_abi.inl"
	};

#undef RUREAL_HOST_VERSION
#undef RUREAL_HOST_HEADER
#undef RUREAL_HOST_TEXT
#undef RUREAL_HOST_CALLBACK
#define RUREAL_HOST_VERSION(Version, PrefixBytes, PointerSlots) \
	static_assert(sizeof(FRsHostHeader) == PrefixBytes); \
	static_assert(alignof(FRsHostHeader) == alignof(int32)); \
	static_assert(sizeof(FRsHostTable) == HostTableSize); \
	static_assert(alignof(FRsHostTable) == sizeof(void*));
#define RUREAL_HOST_HEADER(Native, Rust, Type, Default, Offset) \
	static_assert(offsetof(FRsHostHeader, Native) == Offset); \
	static_assert(offsetof(FRsHostTable, Native) == Offset);
#define RUREAL_HOST_TEXT(Native, Rust, Type, Slot) \
	static_assert(offsetof(FRsHostTable, Native) == sizeof(FRsHostHeader) + Slot * sizeof(void*));
#define RUREAL_HOST_CALLBACK(Native, Rust, NativeFn, RustFn, Convention, Return, Args, Presence, Slot) \
	RUREAL_HOST_TEXT(Native, Rust, NativeFn, Slot) \
	static_assert(sizeof(NativeFn) == sizeof(void*) && alignof(NativeFn) == alignof(void*));
	static_assert(std::is_standard_layout_v<FRsHostHeader> && std::is_standard_layout_v<FRsHostTable>);
	static_assert(std::is_trivially_copyable_v<FRsHostHeader> && std::is_trivially_copyable_v<FRsHostTable>);
#include "../../../../Rust/crates/rureal-sys/host_abi.inl"
#undef RUREAL_HOST_VERSION
#undef RUREAL_HOST_HEADER
#undef RUREAL_HOST_TEXT
#undef RUREAL_HOST_CALLBACK

	/** 校验宿主自己构造的完整表；不用于读取未知地址或短前缀。 */
	constexpr bool IsHostTableReadyForEntry(const FRsHostTable& Table)
	{
#define RUREAL_HOST_VERSION(Version, PrefixBytes, PointerSlots)
#define RUREAL_HOST_HEADER(Native, Rust, Type, Default, Offset)
#define RUREAL_HOST_TEXT(Native, Rust, Type, Slot)
#define RUREAL_HOST_CHECK_Optional(Native)
#define RUREAL_HOST_CHECK_Required(Native) && Table.Native != nullptr
#define RUREAL_HOST_CALLBACK(Native, Rust, NativeFn, RustFn, Convention, Return, Args, Presence, Slot) \
	RUREAL_HOST_CHECK_##Presence(Native)
		return Table.AbiVersion == AbiVersion && Table.Size == HostTableSize
#include "../../../../Rust/crates/rureal-sys/host_abi.inl"
			;
#undef RUREAL_HOST_VERSION
#undef RUREAL_HOST_HEADER
#undef RUREAL_HOST_TEXT
#undef RUREAL_HOST_CALLBACK
#undef RUREAL_HOST_CHECK_Optional
#undef RUREAL_HOST_CHECK_Required
	}

	namespace HostAbi
	{
		using HostTableIn = const FRsHostTable*;
	}

#define RUREAL_MODULE_EXPORT(Field, NativeFn, RustFn, Symbol, Convention, Safety, Return, Args, Stage, Availability) \
	extern "C" { using NativeFn = Return (RUREAL_HOST_CC_##Convention *) Args; } \
	static_assert(sizeof(NativeFn) == sizeof(void*) && alignof(NativeFn) == alignof(void*));
#include "../../../../Rust/crates/rureal-sys/module_exports.inl"
#undef RUREAL_MODULE_EXPORT

// Script callback aliases are single-sourced with the Rust projection.
#define RUREAL_SCRIPT_CALLBACK(Rust, Native, Convention, Return, Args, Doc) \
	using Native = Return (RUREAL_HOST_CC_##Convention *) Args; \
	static_assert(sizeof(Native) == sizeof(void*) && alignof(Native) == alignof(void*));
#include "../../../../Rust/crates/rureal-sys/script_callbacks.inl"
#undef RUREAL_SCRIPT_CALLBACK
#undef RUREAL_HOST_CC_C

	namespace Exports
	{
#define RUREAL_MODULE_EXPORT(Field, NativeFn, RustFn, Symbol, Convention, Safety, Return, Args, Stage, Availability) \
		inline constexpr const TCHAR* Field = TEXT(#Symbol);
#include "../../../../Rust/crates/rureal-sys/module_exports.inl"
#undef RUREAL_MODULE_EXPORT
	}

	enum class EModuleExportPhase { Probe, BeforeEntry, AfterEntry };
	enum class EModuleExportPresence { Required, Optional };

	/** 地址仅在 DLL 驻留期间有效；按加载阶段解析并返回首个缺失的必需符号。 */
	struct FRsModuleExports
	{
#define RUREAL_MODULE_EXPORT(Field, NativeFn, RustFn, Symbol, Convention, Safety, Return, Args, Stage, Availability) \
		NativeFn Field = nullptr;
#include "../../../../Rust/crates/rureal-sys/module_exports.inl"
#undef RUREAL_MODULE_EXPORT

		template <EModuleExportPhase Phase, typename TLookup>
		const TCHAR* Resolve(TLookup&& Lookup)
		{
			// All mandatory exports must be found before module code can enter.
#define RUREAL_MODULE_EXPORT(Field, NativeFn, RustFn, Symbol, Convention, Safety, Return, Args, Stage, Availability) \
			static_assert(EModuleExportPhase::Stage != EModuleExportPhase::AfterEntry \
				|| EModuleExportPresence::Availability == EModuleExportPresence::Optional); \
			if constexpr (Phase == EModuleExportPhase::Stage) \
			{ \
				Field = reinterpret_cast<NativeFn>(Lookup(Exports::Field)); \
				if (EModuleExportPresence::Availability == EModuleExportPresence::Required && Field == nullptr) \
				{ \
					return Exports::Field; \
				} \
			}
#include "../../../../Rust/crates/rureal-sys/module_exports.inl"
#undef RUREAL_MODULE_EXPORT
			return nullptr;
		}
	};
}

#pragma once

#include "Interop/RsValueCodec.h"

namespace Rureal::Interop::ValueCodec
{
	/**
	 * Per-host/module composed codec arenas exposed to Rust through keyed bindings.
	 *
	 * Ownership model:
	 * - Builtin codecs are process-static and always live.
	 * - Composed codecs are owned by one host-shared arena or one module/entry arena.
	 * - During an active module entry scope, composition is attributed to that loaded
	 *   module when it has a token, otherwise to the caller module token, otherwise to
	 *   the visible entry scope. Outside an entry, the caller module token selects the
	 *   module arena; a zero token falls back to the host-shared arena.
	 * - A token-bearing module never falls back to the host-shared arena while its
	 *   token is available, so its composed nodes are released on rollback/unload.
	 * - Arena boundaries do not forbid cross-module composition, but every node in a
	 *   composed tree must remain in a live arena. Operations validate membership
	 *   before dereferencing and fail with an explicit stale-handle error otherwise.
	 */
	namespace RustBridge
	{
		/** Host-shared fallback arena; bounded by host lifetime. */
		FRsValueCodecRegistry& GetRegistry(const void* HostOwner);

		/** Arena that receives compositions from the active entry or calling module. */
		FRsValueCodecRegistry& GetActiveRegistry(const void* HostOwner, uint64 OwnerToken);

		/** Enter/leave the entry scope used to attribute compositions to a loaded module. */
		void BeginModuleScope(const void* HostOwner, uint64 ModuleToken, uint64 EntryId);
		void EndModuleScope(const void* HostOwner);

		/** Release only the arenas owned by one module token/entry id. */
		void ResetModule(const void* HostOwner, uint64 ModuleToken, uint64 EntryId);

		/** Release every host-shared, module and entry arena for one host (compat reset). */
		void ResetRegistry(const void* HostOwner);

		/** Release every composed node across all hosts and modules. */
		void ResetAllRegistries();

		/** Non-dereferencing check that Codec is a builtin or live arena node. */
		bool IsLiveCodec(const FRsValueCodec* Codec);

		/**
		 * Non-dereferencing traversal that ensures every reachable codec pointer,
		 * struct layout and layout field array belongs to a live arena or builtin table.
		 * Null pointers are tolerated so core validation reports its existing errors.
		 */
		bool ValidateCodecTree(const FRsValueCodec* Codec, FRsValueError& Error);

		/** Copy metadata from a live node; rejects stale pointers without dereferencing. */
		bool DescribeCodec(
			const FRsValueCodec* Codec,
			uint32& OutKind,
			int32& OutSize,
			int32& OutAlignment,
			uint32& OutFlags,
			FRsValueError& Error);
	}
}

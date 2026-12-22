#include "Types/RsHandleRegistry.h"

#include "Binds/RsScriptAccess.h"
#include "Engine/EngineTypes.h"
#include "UObject/GarbageCollection.h"
#include "UObject/Object.h"
#include "UObject/UObjectGlobals.h"

namespace Rureal::Internal
{
	namespace
	{
		FString NormalizeHandleKey(const FString& Value)
		{
			FString Key = Value;
			Key.ToUpperInline();
			return Key;
		}

		FString MakeMemberKey(uint32 TypeId, ERsMemberHandleKind Kind, const FString& Name)
		{
			return FString::Printf(TEXT("%u|%u|%s"), TypeId, static_cast<uint32>(Kind), *NormalizeHandleKey(Name));
		}

		FDelegateHandle GObjectsReinstancedHandle;
		FDelegateHandle GReloadCompleteHandle;
		bool bHooksInstalled = false;
		TSet<const void*> GHookOwners;
		TMap<const void*, TUniquePtr<FRsHandleRegistry>> GHostRegistries;
		TMap<const void*, FString> GPendingScriptClassOwners;
	}

	FRsHandleRegistry& GetRsHandleRegistry(const void* HostOwner)
	{
		TUniquePtr<FRsHandleRegistry>& Entry = GHostRegistries.FindOrAdd(HostOwner);
		if (!Entry.IsValid())
		{
			Entry = MakeUnique<FRsHandleRegistry>();
			Entry->SetReflectionEpoch(Rureal::Script::GetReflectionGeneration());
		}
		return *Entry;
	}

	void BumpAllRsHandleReflectionEpochs()
	{
		for (auto& Pair : GHostRegistries)
		{
			if (Pair.Value.IsValid())
			{
				Pair.Value->BumpReflectionEpoch();
			}
		}
	}

	void SyncAllRsHandleReflectionEpochs(uint64 Epoch)
	{
		for (auto& Pair : GHostRegistries)
		{
			if (Pair.Value.IsValid())
			{
				Pair.Value->SetReflectionEpoch(Epoch);
			}
		}
	}

	void FRsHandleRegistry::SetReflectionEpoch(uint64 InEpoch)
	{
		ReflectionEpoch = InEpoch != 0 ? InEpoch : 1;
	}

	void SetPendingScriptClassOwner(const void* Descriptor, const FString& ModuleName)
	{
		if (Descriptor != nullptr)
		{
			GPendingScriptClassOwners.Add(Descriptor, ModuleName);
		}
	}

	FString FindPendingScriptClassOwner(const void* Descriptor)
	{
		const FString* Found = Descriptor != nullptr ? GPendingScriptClassOwners.Find(Descriptor) : nullptr;
		return Found != nullptr ? *Found : FString();
	}

	void ClearPendingScriptClassOwner(const void* Descriptor)
	{
		if (Descriptor != nullptr)
		{
			GPendingScriptClassOwners.Remove(Descriptor);
		}
	}

	uint64 FRsHandleRegistry::BumpReflectionEpoch()
	{
		++ReflectionEpoch;
		if (ReflectionEpoch == 0)
		{
			ReflectionEpoch = 1;
		}
		return ReflectionEpoch;
	}

	void FRsHandleRegistry::ClearAll(bool bBumpEpoch)
	{
		TypeIdByPath.Reset();
		TypesById.Reset();
		MemberIdByKey.Reset();
		MembersById.Reset();
		if (bBumpEpoch)
		{
			BumpReflectionEpoch();
		}
	}

	void FRsHandleRegistry::BeginModule(const FString& ModuleName)
	{
		ActiveModules.Add(ModuleName);
	}

	void FRsHandleRegistry::EndModule()
	{
		if (!ActiveModules.IsEmpty())
		{
			ActiveModules.Pop();
		}
	}

	FString FRsHandleRegistry::GetActiveModule() const
	{
		return ActiveModules.IsEmpty() ? FString() : ActiveModules.Last();
	}


	FRsTypeHandle FRsHandleRegistry::MakeTypeHandle(const FRsTypeHandle& Entry) const
	{
		FRsTypeHandle Handle = Entry;
		Handle.ReflectionEpoch = ReflectionEpoch;
		return Handle;
	}

	FRsMemberHandle FRsHandleRegistry::MakeMemberHandle(const FRsMemberHandle& Entry) const
	{
		FRsMemberHandle Handle = Entry;
		Handle.ReflectionEpoch = ReflectionEpoch;
		return Handle;
	}

	bool FRsHandleRegistry::RegisterType(
		const FString& CanonicalPath,
		const FString& ShortName,
		ERsTypeHandleKind Kind,
		UObject* ReflectionObject,
		FRsTypeHandle& OutHandle,
		FString& OutError,
		const FString& ModuleOverride)
	{
		OutHandle = {};
		OutError.Reset();
		if (CanonicalPath.IsEmpty() || ShortName.IsEmpty())
		{
			OutError = TEXT("type handle registration requires a non-empty canonical path and short name.");
			return false;
		}

		const FString PathKey = NormalizeHandleKey(CanonicalPath);
		if (const uint32* ExistingId = TypeIdByPath.Find(PathKey))
		{
			const FRsTypeHandle* Existing = TypesById.Find(*ExistingId);
			OutError = Existing != nullptr
				? FString::Printf(TEXT("duplicate canonical type path '%s': already registered as '%s' (module '%s')."),
					*CanonicalPath, *Existing->ShortName, *Existing->ModuleName)
				: FString::Printf(TEXT("duplicate canonical type path '%s'."), *CanonicalPath);
			return false;
		}

		if (NextTypeId == 0)
		{
			NextTypeId = 1;
		}
		const uint32 TypeId = NextTypeId++;
		if (NextTypeId == 0)
		{
			NextTypeId = 1;
		}

		FRsTypeHandle Entry;
		Entry.TypeId = TypeId;
		Entry.Kind = Kind;
		Entry.CanonicalPath = CanonicalPath;
		Entry.ShortName = ShortName;
		Entry.ModuleName = ModuleOverride.IsEmpty() ? GetActiveModule() : ModuleOverride;
		Entry.ReflectionObject = ReflectionObject;
		TypesById.Add(TypeId, Entry);
		TypeIdByPath.Add(PathKey, TypeId);
		OutHandle = MakeTypeHandle(Entry);
		return true;
	}

	bool FRsHandleRegistry::RegisterMember(
		uint32 TypeId,
		const FString& Name,
		ERsMemberHandleKind Kind,
		FRsMemberHandle& OutHandle,
		FString& OutError)
	{
		OutHandle = {};
		OutError.Reset();
		if (TypeId == 0 || Name.IsEmpty())
		{
			OutError = TEXT("member handle registration requires a valid type id and non-empty name.");
			return false;
		}
		const FRsTypeHandle* Owner = TypesById.Find(TypeId);
		if (Owner == nullptr)
		{
			OutError = FString::Printf(TEXT("member '%s' references unknown type id %u."), *Name, TypeId);
			return false;
		}

		const FString MemberKey = MakeMemberKey(TypeId, Kind, Name);
		if (const uint32* ExistingId = MemberIdByKey.Find(MemberKey))
		{
			const FRsMemberHandle* Existing = MembersById.Find(*ExistingId);
			OutError = Existing != nullptr
				? FString::Printf(TEXT("duplicate member '%s' on type '%s' (existing id %u)."),
					*Name, *Owner->CanonicalPath, Existing->MemberId)
				: FString::Printf(TEXT("duplicate member '%s' on type '%s'."), *Name, *Owner->CanonicalPath);
			return false;
		}

		if (NextMemberId == 0)
		{
			NextMemberId = 1;
		}
		const uint32 MemberId = NextMemberId++;
		if (NextMemberId == 0)
		{
			NextMemberId = 1;
		}

		FRsMemberHandle Entry;
		Entry.MemberId = MemberId;
		Entry.TypeId = TypeId;
		Entry.Kind = Kind;
		Entry.Name = Name;
		Entry.CanonicalPath = Owner->CanonicalPath + TEXT("::") + Name;
		MembersById.Add(MemberId, Entry);
		MemberIdByKey.Add(MemberKey, MemberId);
		OutHandle = MakeMemberHandle(Entry);
		return true;
	}

	bool FRsHandleRegistry::FindTypeByPath(const FString& CanonicalPath, FRsTypeHandle& OutHandle) const
	{
		OutHandle = {};
		const uint32* FoundId = TypeIdByPath.Find(NormalizeHandleKey(CanonicalPath));
		const FRsTypeHandle* Entry = FoundId != nullptr ? TypesById.Find(*FoundId) : nullptr;
		if (Entry == nullptr)
		{
			return false;
		}
		OutHandle = MakeTypeHandle(*Entry);
		return true;
	}

	bool FRsHandleRegistry::FindTypeById(uint32 TypeId, FRsTypeHandle& OutHandle) const
	{
		OutHandle = {};
		const FRsTypeHandle* Entry = TypesById.Find(TypeId);
		if (Entry == nullptr)
		{
			return false;
		}
		OutHandle = MakeTypeHandle(*Entry);
		return true;
	}

	bool FRsHandleRegistry::FindMemberById(uint32 MemberId, FRsMemberHandle& OutHandle) const
	{
		OutHandle = {};
		const FRsMemberHandle* Entry = MembersById.Find(MemberId);
		if (Entry == nullptr)
		{
			return false;
		}
		OutHandle = MakeMemberHandle(*Entry);
		return true;
	}

	bool FRsHandleRegistry::FindMemberByName(uint32 TypeId, const FString& Name, ERsMemberHandleKind Kind, FRsMemberHandle& OutHandle) const
	{
		OutHandle = {};
		if (TypeId == 0 || Name.IsEmpty())
		{
			return false;
		}
		const uint32* FoundId = MemberIdByKey.Find(MakeMemberKey(TypeId, Kind, Name));
		const FRsMemberHandle* Entry = FoundId != nullptr ? MembersById.Find(*FoundId) : nullptr;
		if (Entry == nullptr || Entry->TypeId != TypeId || Entry->Kind != Kind)
		{
			return false;
		}
		OutHandle = MakeMemberHandle(*Entry);
		return true;
	}

	bool FRsHandleRegistry::ValidateTypeHandle(const FRsTypeHandle& Handle) const
	{
		if (!Handle.IsValid() || Handle.ReflectionEpoch != ReflectionEpoch)
		{
			return false;
		}
		const FRsTypeHandle* Entry = TypesById.Find(Handle.TypeId);
		return Entry != nullptr
			&& Entry->Kind == Handle.Kind
			&& Entry->CanonicalPath.Equals(Handle.CanonicalPath, ESearchCase::IgnoreCase);
	}

	bool FRsHandleRegistry::ValidateMemberHandle(const FRsMemberHandle& Handle) const
	{
		if (!Handle.IsValid() || Handle.ReflectionEpoch != ReflectionEpoch)
		{
			return false;
		}
		const FRsMemberHandle* Entry = MembersById.Find(Handle.MemberId);
		if (Entry == nullptr || Entry->TypeId != Handle.TypeId || Entry->Kind != Handle.Kind
			|| !Entry->Name.Equals(Handle.Name, ESearchCase::IgnoreCase)
			|| Entry->CanonicalPath != Handle.CanonicalPath)
		{
			return false;
		}
		return TypesById.Contains(Handle.TypeId);
	}

	bool FRsHandleRegistry::RemoveTypeInternal(uint32 TypeId)
	{
		const FRsTypeHandle* Entry = TypesById.Find(TypeId);
		if (Entry == nullptr)
		{
			return false;
		}
		TArray<uint32> RemovedMembers;
		for (const auto& Pair : MembersById)
		{
			if (Pair.Value.TypeId == TypeId)
			{
				RemovedMembers.Add(Pair.Key);
			}
		}
		for (uint32 MemberId : RemovedMembers)
		{
			if (const FRsMemberHandle* Member = MembersById.Find(MemberId))
			{
				MemberIdByKey.Remove(MakeMemberKey(TypeId, Member->Kind, Member->Name));
			}
			MembersById.Remove(MemberId);
		}
		TypeIdByPath.Remove(NormalizeHandleKey(Entry->CanonicalPath));
		TypesById.Remove(TypeId);
		return true;
	}

	bool FRsHandleRegistry::RemoveType(uint32 TypeId, bool bBumpEpoch)
	{
		const bool bRemoved = RemoveTypeInternal(TypeId);
		if (bRemoved && bBumpEpoch)
		{
			BumpReflectionEpoch();
		}
		return bRemoved;
	}

	int32 FRsHandleRegistry::RemoveTypesByReflectionObject(const UObject* Object)
	{
		if (Object == nullptr)
		{
			return 0;
		}
		TArray<uint32> Matches;
		for (const auto& Pair : TypesById)
		{
			if (Pair.Value.ReflectionObject.Get() == Object)
			{
				Matches.Add(Pair.Key);
			}
		}
		for (uint32 TypeId : Matches)
		{
			RemoveTypeInternal(TypeId);
		}
		return Matches.Num();
	}

	int32 FRsHandleRegistry::RemoveModule(const FString& ModuleName, bool bBumpEpoch)
	{
		TArray<uint32> Matches;
		for (const auto& Pair : TypesById)
		{
			if (Pair.Value.ModuleName.Equals(ModuleName, ESearchCase::IgnoreCase))
			{
				Matches.Add(Pair.Key);
			}
		}
		for (uint32 TypeId : Matches)
		{
			RemoveTypeInternal(TypeId);
		}
		for (auto It = GPendingScriptClassOwners.CreateIterator(); It; ++It)
		{
			if (It.Value().Equals(ModuleName, ESearchCase::IgnoreCase))
			{
				It.RemoveCurrent();
			}
		}
		if (bBumpEpoch)
		{
			BumpReflectionEpoch();
		}
		return Matches.Num();
	}

	int32 FRsHandleRegistry::GetNumTypesForModule(const FString& ModuleName) const
	{
		int32 Count = 0;
		for (const auto& Pair : TypesById)
		{
			if (Pair.Value.ModuleName.Equals(ModuleName, ESearchCase::IgnoreCase))
			{
				++Count;
			}
		}
		return Count;
	}

	void InstallRsHandleReflectionHooks(const void* HostOwner)
	{
		if (HostOwner != nullptr)
		{
			GHookOwners.Add(HostOwner);
		}
		if (bHooksInstalled)
		{
			return;
		}
		bHooksInstalled = true;
#if WITH_EDITOR
		GObjectsReinstancedHandle = FCoreUObjectDelegates::OnObjectsReinstanced.AddLambda(
			[](const FCoreUObjectDelegates::FReplacementObjectMap&)
			{
				BumpAllRsHandleReflectionEpochs();
			});
		GReloadCompleteHandle = FCoreUObjectDelegates::ReloadCompleteDelegate.AddLambda(
			[](EReloadCompleteReason)
			{
				BumpAllRsHandleReflectionEpochs();
			});
#endif
	}

	void RemoveRsHandleReflectionHooks(const void* HostOwner)
	{
		if (HostOwner != nullptr)
		{
			GHookOwners.Remove(HostOwner);
		}
		if (!bHooksInstalled || !GHookOwners.IsEmpty())
		{
			return;
		}
		bHooksInstalled = false;
#if WITH_EDITOR
		FCoreUObjectDelegates::OnObjectsReinstanced.Remove(GObjectsReinstancedHandle);
		GObjectsReinstancedHandle.Reset();
		FCoreUObjectDelegates::ReloadCompleteDelegate.Remove(GReloadCompleteHandle);
		GReloadCompleteHandle.Reset();
#endif
	}
}

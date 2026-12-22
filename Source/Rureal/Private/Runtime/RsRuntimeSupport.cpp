#include "Internal/RsRuntimeInternal.h"

#include "Containers/Utf8String.h"
#include "Internal/RsRuntimeAccess.h"
#include "Runtime/RsRuntimeHost.h"
#include "Rureal.h"
#include "Types/RsEnum.h"

#include "UObject/Class.h"
#include "UObject/EnumProperty.h"
#include "UObject/FieldPathProperty.h"
#include "UObject/Interface.h"
#include "UObject/Object.h"
#include "UObject/ObjectMacros.h"
#include "UObject/Package.h"
#include "UObject/PropertyOptional.h"
#include "UObject/UObjectGlobals.h"
#include "UObject/UObjectHash.h"
#include "UObject/TextProperty.h"
#include "UObject/Utf8StrProperty.h"
#include "UObject/UnrealType.h"

#include "Misc/Paths.h"
#include "HAL/PlatformTLS.h"

#include <atomic>

namespace
{
	constexpr TCHAR ScriptPackageName[] = TEXT("/Script/RurealGenerated");
	thread_local FString GPendingScriptException;
	thread_local TArray<uint64> GScriptExceptionScopes;
	std::atomic<uint64> GNextScriptExceptionToken{1};
	struct FScriptFailureScope
	{
		uint64 Token = 0;
		bool bFailed = false;
	};
	thread_local TArray<FScriptFailureScope> GScriptFailureScopes;
	thread_local uint64 GNextScriptFailureToken = 1;
	FCriticalSection GScriptExceptionMutex;
	TMap<uint64, FString> GScriptExceptionsByToken;
	TArray<TPair<uint32, FString>> GUnscopedScriptExceptions;
	constexpr int32 MaxUnscopedScriptExceptions = 32;
}

namespace Rureal::Internal
{
	void HostLogCallback(const ANSICHAR* CrateName, const ANSICHAR* Message, uint8 Level)
	{
		// 转换为 FString：UTF8_TO_TCHAR 返回的是临时转换缓冲区，
		// 不能比其所在语句存活更久。
		const FString Crate = CrateName != nullptr ? FString(UTF8_TO_TCHAR(CrateName)) : FString(TEXT("rureal"));
		const FString Text = Message != nullptr ? FString(UTF8_TO_TCHAR(Message)) : FString();

		switch (static_cast<Rureal::Interop::ELogLevel>(Level))
		{
		case Rureal::Interop::ELogLevel::Error:
			UE_LOG(LogRureal, Error, TEXT("[%s] %s"), *Crate, *Text);
			break;
		case Rureal::Interop::ELogLevel::Warning:
			UE_LOG(LogRureal, Warning, TEXT("[%s] %s"), *Crate, *Text);
			break;
		case Rureal::Interop::ELogLevel::Info:
			UE_LOG(LogRureal, Log, TEXT("[%s] %s"), *Crate, *Text);
			break;
		default:
			UE_LOG(LogRureal, Verbose, TEXT("[%s] %s"), *Crate, *Text);
			break;
		}
	}

	RUREAL_API void HostErrorCallback(const ANSICHAR* CrateName, const ANSICHAR* Message, int32 Code)
	{
		const FString Crate = CrateName != nullptr ? FString(UTF8_TO_TCHAR(CrateName)) : FString(TEXT("rureal"));
		const FString Text = Message != nullptr ? FString(UTF8_TO_TCHAR(Message)) : FString();
		if (Code == static_cast<int32>(Rureal::Interop::EResult::Panic))
		{
			if (!GScriptExceptionScopes.IsEmpty())
			{
				// Attach to the innermost scope so nested callbacks cannot erase an
				// outer call's diagnostic.
				const uint64 Token = GScriptExceptionScopes.Last();
				FScopeLock Lock(&GScriptExceptionMutex);
				GScriptExceptionsByToken.Add(Token, Text);
			}
			else if (IsInGameThread())
			{
				GPendingScriptException = Text;
			}
			else
			{
				// A worker-thread panic has no scope to drain it. Keep it for the next
				// consumer instead of losing it with the worker's thread-local state.
				FScopeLock Lock(&GScriptExceptionMutex);
				if (GUnscopedScriptExceptions.Num() >= MaxUnscopedScriptExceptions)
				{
					GUnscopedScriptExceptions.RemoveAt(0, 1, EAllowShrinking::No);
				}
				GUnscopedScriptExceptions.Emplace(FPlatformTLS::GetCurrentThreadId(), Text);
			}
		}
		UE_LOG(LogRureal, Error, TEXT("[%s] %s (code %d)"), *Crate, *Text, Code);
	}

	UPackage* GetScriptPackage()
	{
		if (UPackage* ExistingPackage = FindPackage(nullptr, ScriptPackageName))
		{
			ExistingPackage->SetPackageFlags(PKG_CompiledIn);
			return ExistingPackage;
		}

		UPackage* Package = CreatePackage(ScriptPackageName);
		Package->SetPackageFlags(PKG_CompiledIn);
		return Package;
	}

	void ApplyScriptTypeMetadata(
		UField* Field,
		const FString& DisplayName,
		const FString& Category,
		const FString& ToolTip,
		bool bBlueprintType)
	{
#if WITH_EDITORONLY_DATA
		if (Field == nullptr)
		{
			return;
		}

		if (bBlueprintType && !Field->HasMetaData(TEXT("BlueprintType")))
		{
			Field->SetMetaData(TEXT("BlueprintType"), TEXT("true"));
		}
		if (!DisplayName.IsEmpty() && !Field->HasMetaData(TEXT("DisplayName")))
		{
			Field->SetMetaData(TEXT("DisplayName"), *DisplayName);
		}
		if (!Category.IsEmpty() && !Field->HasMetaData(TEXT("Category")))
		{
			Field->SetMetaData(TEXT("Category"), *Category);
		}
		if (!ToolTip.IsEmpty() && !Field->HasMetaData(TEXT("ToolTip")))
		{
			Field->SetMetaData(TEXT("ToolTip"), *ToolTip);
		}
#endif
	}

	void ApplyScriptPropertyMetadata(FField* Field, const FString& Category, const FString& ToolTip)
	{
#if WITH_EDITORONLY_DATA
		if (Field == nullptr)
		{
			return;
		}

		if (!Category.IsEmpty() && !Field->HasMetaData(TEXT("Category")))
		{
			Field->SetMetaData(TEXT("Category"), *Category);
		}
		if (!ToolTip.IsEmpty() && !Field->HasMetaData(TEXT("ToolTip")))
		{
			Field->SetMetaData(TEXT("ToolTip"), *ToolTip);
		}
#endif
	}

	void ApplyScriptPropertyFlags(FProperty* Property, uint32 Flags)
	{
		if (Property == nullptr)
		{
			return;
		}

		auto Has = [Flags](Rureal::Interop::EScriptPropertyFlags Flag)
		{
			return (Flags & static_cast<uint32>(Flag)) != 0;
		};

		if (Has(Rureal::Interop::EScriptPropertyFlags::Edit))
		{
			Property->PropertyFlags |= CPF_Edit;
		}
		if (Has(Rureal::Interop::EScriptPropertyFlags::BlueprintVisible))
		{
			Property->PropertyFlags |= CPF_BlueprintVisible;
		}
		if (Has(Rureal::Interop::EScriptPropertyFlags::BlueprintReadOnly))
		{
			Property->PropertyFlags |= CPF_BlueprintReadOnly;
		}
		if (Has(Rureal::Interop::EScriptPropertyFlags::BlueprintAssignable))
		{
			Property->PropertyFlags |= CPF_BlueprintAssignable;
		}
		if (Has(Rureal::Interop::EScriptPropertyFlags::Component))
		{
			Property->PropertyFlags |= CPF_InstancedReference | CPF_ExportObject | CPF_Edit;
		}
		if (Has(Rureal::Interop::EScriptPropertyFlags::Replicated))
		{
			Property->PropertyFlags |= CPF_Net;
		}
		if (Has(Rureal::Interop::EScriptPropertyFlags::EditDefaultsOnly))
		{
			Property->PropertyFlags |= CPF_Edit | CPF_DisableEditOnInstance;
		}
		if (Has(Rureal::Interop::EScriptPropertyFlags::EditInstanceOnly))
		{
			Property->PropertyFlags |= CPF_Edit | CPF_DisableEditOnTemplate;
		}
		if (Has(Rureal::Interop::EScriptPropertyFlags::AdvancedDisplay))
		{
			Property->PropertyFlags |= CPF_AdvancedDisplay;
		}
		if (Has(Rureal::Interop::EScriptPropertyFlags::ExposeOnSpawn))
		{
			Property->PropertyFlags |= CPF_ExposeOnSpawn;
		}
		if (Has(Rureal::Interop::EScriptPropertyFlags::SaveGame))
		{
			Property->PropertyFlags |= CPF_SaveGame;
		}
		if (Has(Rureal::Interop::EScriptPropertyFlags::Transient))
		{
			Property->PropertyFlags |= CPF_Transient;
		}
		if (Has(Rureal::Interop::EScriptPropertyFlags::DuplicateTransient))
		{
			Property->PropertyFlags |= CPF_DuplicateTransient;
		}
		if (Has(Rureal::Interop::EScriptPropertyFlags::NoClear))
		{
			Property->PropertyFlags |= CPF_NoClear;
		}
		if (Has(Rureal::Interop::EScriptPropertyFlags::Config))
		{
			Property->PropertyFlags |= CPF_Config;
		}
		if (Has(Rureal::Interop::EScriptPropertyFlags::Instanced))
		{
			Property->PropertyFlags |= CPF_InstancedReference | CPF_PersistentInstance | CPF_ExportObject;
		}
		if (Has(Rureal::Interop::EScriptPropertyFlags::Export))
		{
			Property->PropertyFlags |= CPF_ExportObject;
		}
		if (Has(Rureal::Interop::EScriptPropertyFlags::EditFixedSize))
		{
			Property->PropertyFlags |= CPF_EditFixedSize;
		}
		if (Has(Rureal::Interop::EScriptPropertyFlags::EditConst))
		{
			Property->PropertyFlags |= CPF_EditConst;
		}
		if (Has(Rureal::Interop::EScriptPropertyFlags::AssetRegistrySearchable))
		{
			Property->PropertyFlags |= CPF_AssetRegistrySearchable;
		}
		if (Has(Rureal::Interop::EScriptPropertyFlags::SimpleDisplay))
		{
			Property->PropertyFlags |= CPF_SimpleDisplay;
		}
		if (Has(Rureal::Interop::EScriptPropertyFlags::Protected))
		{
			Property->PropertyFlags |= CPF_Protected;
		}
		if (Has(Rureal::Interop::EScriptPropertyFlags::GlobalConfig))
		{
			Property->PropertyFlags |= CPF_GlobalConfig;
		}
		if (Has(Rureal::Interop::EScriptPropertyFlags::NonPIEDuplicateTransient))
		{
			Property->PropertyFlags |= CPF_NonPIEDuplicateTransient;
		}
		if (Has(Rureal::Interop::EScriptPropertyFlags::EditorOnly))
		{
			Property->PropertyFlags |= CPF_EditorOnly;
		}
		if (Has(Rureal::Interop::EScriptPropertyFlags::RepSkip))
		{
			Property->PropertyFlags |= CPF_RepSkip;
		}
		if (Has(Rureal::Interop::EScriptPropertyFlags::TextExportTransient))
		{
			Property->PropertyFlags |= CPF_TextExportTransient;
		}
		if (Has(Rureal::Interop::EScriptPropertyFlags::PersistentInstance))
		{
			Property->PropertyFlags |= CPF_PersistentInstance;
		}
		if (Has(Rureal::Interop::EScriptPropertyFlags::NonTransactional))
		{
			Property->PropertyFlags |= CPF_NonTransactional;
		}
	}

	void ApplyScriptMetadata(
		UField* Field,
		const Rureal::Interop::FRsScriptMetadataEntry* Entries,
		int32 Count)
	{
#if WITH_EDITORONLY_DATA
		if (Field == nullptr || Entries == nullptr || Count <= 0)
		{
			return;
		}

		for (int32 Index = 0; Index < Count; ++Index)
		{
			const Rureal::Interop::FRsScriptMetadataEntry& Entry = Entries[Index];
			if (Entry.Key == nullptr || Entry.Value == nullptr)
			{
				continue;
			}

			const FString Key(UTF8_TO_TCHAR(Entry.Key));
			if (Key.IsEmpty())
			{
				continue;
			}

			Field->SetMetaData(*Key, UTF8_TO_TCHAR(Entry.Value));
		}
#else
		(void)Field;
		(void)Entries;
		(void)Count;
#endif
	}

	void ApplyScriptEnumValueMetadata(
		UEnum* Enum,
		int32 ValueIndex,
		const Rureal::Interop::FRsScriptMetadataEntry* Entries,
		int32 Count)
	{
#if WITH_EDITORONLY_DATA
		if (Enum == nullptr || Entries == nullptr || Count <= 0)
		{
			return;
		}

		for (int32 Index = 0; Index < Count; ++Index)
		{
			const Rureal::Interop::FRsScriptMetadataEntry& Entry = Entries[Index];
			if (Entry.Key == nullptr || Entry.Value == nullptr)
			{
				continue;
			}

			Enum->SetMetaData(UTF8_TO_TCHAR(Entry.Key), UTF8_TO_TCHAR(Entry.Value), ValueIndex);
		}
#else
		(void)Enum;
		(void)ValueIndex;
		(void)Entries;
		(void)Count;
#endif
	}

	void ApplyScriptMetadata(
		FField* Field,
		const Rureal::Interop::FRsScriptMetadataEntry* Entries,
		int32 Count)
	{
#if WITH_EDITORONLY_DATA
		if (Field == nullptr || Entries == nullptr || Count <= 0)
		{
			return;
		}

		for (int32 Index = 0; Index < Count; ++Index)
		{
			const Rureal::Interop::FRsScriptMetadataEntry& Entry = Entries[Index];
			if (Entry.Key == nullptr || Entry.Value == nullptr)
			{
				continue;
			}

			const FString Key(UTF8_TO_TCHAR(Entry.Key));
			if (Key.IsEmpty())
			{
				continue;
			}

			Field->SetMetaData(*Key, UTF8_TO_TCHAR(Entry.Value));
		}
#else
		(void)Field;
		(void)Entries;
		(void)Count;
#endif
	}

	bool ValidateBorrowedTable(
		int32 Count, const void* Table, const FString& Context, const TCHAR* TableName)
	{
		if (Count < 0 || (Count > 0 && Table == nullptr))
		{
			UE_LOG(LogRureal, Error,
				TEXT("%s: invalid %s (count %d, table %s)."),
				*Context, TableName, Count, Table != nullptr ? TEXT("present") : TEXT("null"));
			return false;
		}
		return true;
	}

	bool ValidateScriptMetadataTable(
		const Rureal::Interop::FRsScriptMetadataEntry* Entries,
		int32 Count,
		const FString& Context)
	{
		if (!ValidateBorrowedTable(Count, Entries, Context, TEXT("metadata table")))
		{
			return false;
		}

		TSet<FString> Keys;
		for (int32 Index = 0; Index < Count; ++Index)
		{
			const Rureal::Interop::FRsScriptMetadataEntry& Entry = Entries[Index];
			if (Entry.Key == nullptr || Entry.Key[0] == '\0')
			{
				UE_LOG(LogRureal, Error, TEXT("%s: metadata entry %d has a null or empty key."), *Context, Index);
				return false;
			}
			if (Entry.Value == nullptr)
			{
				UE_LOG(LogRureal, Error, TEXT("%s: metadata entry %d ('%s') has a null value."),
					*Context, Index, UTF8_TO_TCHAR(Entry.Key));
				return false;
			}

			FString Key(UTF8_TO_TCHAR(Entry.Key));
			Key.ToUpperInline();
			if (Keys.Contains(Key))
			{
				UE_LOG(LogRureal, Error, TEXT("%s: duplicate metadata key '%s' at entry %d."),
					*Context, UTF8_TO_TCHAR(Entry.Key), Index);
				return false;
			}
			Keys.Add(Key);
		}
		return true;
	}

	bool ReportScriptPointerContractViolation(
		const TCHAR* Field,
		Rureal::Interop::EScriptPointerNullability Nullability,
		const FString& Context)
	{
		UE_LOG(LogRureal, Warning,
			TEXT("%s: pointer contract violation for field '%s' (%s)."),
			*Context,
			Field != nullptr ? Field : TEXT("<null>"),
			Rureal::Interop::GetScriptPointerNullabilityName(Nullability));
		return false;
	}

	uint64 BeginScriptFailureScope()
	{
		const uint64 Token = GNextScriptFailureToken++;
		GScriptFailureScopes.Add({Token, false});
		return Token;
	}

	bool EndScriptFailureScope(uint64 Token)
	{
		for (int32 Index = GScriptFailureScopes.Num() - 1; Index >= 0; --Index)
		{
			if (GScriptFailureScopes[Index].Token == Token)
			{
				const bool bFailed = GScriptFailureScopes[Index].bFailed;
				GScriptFailureScopes.RemoveAt(Index);
				return bFailed;
			}
		}
		return false;
	}

	bool HasScriptFailureScope()
	{
		return !GScriptFailureScopes.IsEmpty();
	}

	void ReportScriptFailure()
	{
		if (!GScriptFailureScopes.IsEmpty())
		{
			GScriptFailureScopes.Last().bFailed = true;
		}
	}

	uint64 BeginPendingScriptExceptionScope()
	{
		const uint64 Token = GNextScriptExceptionToken.fetch_add(1, std::memory_order_relaxed);
		GScriptExceptionScopes.Add(Token);
		return Token;
	}

	void EndPendingScriptExceptionScope(uint64 Token)
	{
		{
			FScopeLock Lock(&GScriptExceptionMutex);
			GScriptExceptionsByToken.Remove(Token);
		}
		if (!GScriptExceptionScopes.IsEmpty() && GScriptExceptionScopes.Last() == Token)
		{
			GScriptExceptionScopes.Pop();
		}
		else
		{
			GScriptExceptionScopes.RemoveSingle(Token);
		}
	}

	bool ConsumePendingScriptException(uint64 Token, FString& OutMessage, bool bIncludeUnscoped)
	{
		FScopeLock Lock(&GScriptExceptionMutex);
		if (FString* Found = GScriptExceptionsByToken.Find(Token))
		{
			OutMessage = MoveTemp(*Found);
			GScriptExceptionsByToken.Remove(Token);
			return true;
		}

		// A script call already reported failure, so surface an unattributed worker
		// panic here rather than losing it with the worker's thread-local state.
		if (bIncludeUnscoped && !GUnscopedScriptExceptions.IsEmpty())
		{
			OutMessage = MoveTemp(GUnscopedScriptExceptions[0].Value);
			GUnscopedScriptExceptions.RemoveAt(0, 1, EAllowShrinking::No);
			return true;
		}
		return false;
	}

	void ClearPendingScriptException()
	{
		if (!GScriptExceptionScopes.IsEmpty())
		{
			FScopeLock Lock(&GScriptExceptionMutex);
			GScriptExceptionsByToken.Remove(GScriptExceptionScopes.Last());
			return;
		}
		GPendingScriptException.Reset();
	}

	bool ConsumePendingScriptException(FString& OutMessage)
	{
		if (!GScriptExceptionScopes.IsEmpty()
			&& ConsumePendingScriptException(GScriptExceptionScopes.Last(), OutMessage, false))
		{
			return true;
		}
		if (!GPendingScriptException.IsEmpty())
		{
			OutMessage = MoveTemp(GPendingScriptException);
			GPendingScriptException.Reset();
			return true;
		}
		return false;
	}

	void NotifyScriptTypeRegistered(UField* Field, ENotifyRegistrationType RegistrationType)
	{
		if (Field == nullptr)
		{
			return;
		}

		NotifyRegistrationEvent(
			Field->GetOutermost()->GetFName(),
			Field->GetFName(),
			RegistrationType,
			ENotifyRegistrationPhase::NRP_Finished,
			nullptr,
			false,
			Field);

		UE_LOG(LogRureal, Verbose, TEXT("Loader registration: %s (%d)."), *Field->GetPathName(), static_cast<int32>(RegistrationType));
	}

	const TCHAR* ResultToString(int32 Code)
	{
		switch (static_cast<Rureal::Interop::EResult>(Code))
		{
		case Rureal::Interop::EResult::Ok:
			return TEXT("ok");
		case Rureal::Interop::EResult::InvalidArgument:
			return TEXT("invalid argument");
		case Rureal::Interop::EResult::AbiMismatch:
			return TEXT("ABI mismatch");
		case Rureal::Interop::EResult::EntryFailed:
			return TEXT("entry failed");
		case Rureal::Interop::EResult::RegistrationFailed:
			return TEXT("registration failed");
		case Rureal::Interop::EResult::Panic:
			return TEXT("panic contained");
		default:
			return TEXT("unknown");
		}
	}

	UClass* ResolveClassPath(const ANSICHAR* Path)
	{
		if (Path == nullptr)
		{
			return nullptr;
		}

		const FString ObjectPath(UTF8_TO_TCHAR(Path));
		UClass* Class = FindObject<UClass>(nullptr, *ObjectPath);
		if (Class == nullptr && !ObjectPath.EndsWith(TEXT("_C"), ESearchCase::CaseSensitive))
		{
			// 脚本类以 "_C" 后缀命名；允许同时使用用户友好路径。
			Class = FindObject<UClass>(nullptr, *FString::Printf(TEXT("%s_C"), *ObjectPath));
		}
		if (Class == nullptr)
		{
			Class = FindFirstObject<UClass>(*ObjectPath, EFindFirstObjectOptions::NativeFirst);
		}
		if (Class == nullptr)
		{
			FString ShortName = FPaths::GetCleanFilename(ObjectPath);
			if (!ShortName.EndsWith(TEXT("_C"), ESearchCase::CaseSensitive))
			{
				ShortName.Append(TEXT("_C"));
			}
			Class = FindFirstObject<UClass>(*ShortName, EFindFirstObjectOptions::NativeFirst);
		}
		return Class;
	}

	UScriptStruct* ResolveStructPath(const ANSICHAR* Path)
	{
		if (Path == nullptr)
		{
			return nullptr;
		}

		const FString ObjectPath(UTF8_TO_TCHAR(Path));
		UScriptStruct* Struct = FindObject<UScriptStruct>(nullptr, *ObjectPath);
		if (Struct == nullptr)
		{
			Struct = FindFirstObject<UScriptStruct>(*ObjectPath, EFindFirstObjectOptions::NativeFirst);
		}
		return Struct;
	}

	UEnum* ResolveEnumPath(const ANSICHAR* Path)
	{
		if (Path == nullptr)
		{
			return nullptr;
		}

		const FString ObjectPath(UTF8_TO_TCHAR(Path));
		UEnum* Enum = FindObject<UEnum>(nullptr, *ObjectPath);
		if (Enum == nullptr)
		{
			Enum = FindFirstObject<UEnum>(*ObjectPath, EFindFirstObjectOptions::NativeFirst);
		}
		if (Enum == nullptr)
		{
			FString ShortName = ObjectPath;
			int32 Separator = INDEX_NONE;
			if (ShortName.FindLastChar(TEXT('.'), Separator))
			{
				ShortName = ShortName.Mid(Separator + 1);
			}
			if (FRurealRuntimeHost* Host = RsGetRuntimeHost())
			{
				Enum = Host->FindScriptEnum(FName(*ShortName));
			}
		}
		return Enum;
	}

	FProperty* CreateScriptPropertyFromType(
		FFieldVariant Outer,
		const FName& PropertyName,
		const Rureal::Interop::FRsScriptTypeDescriptor* Type)
	{
		if (Type == nullptr)
		{
			return nullptr;
		}

		switch (static_cast<Rureal::Interop::EScriptTypeKind>(Type->Kind))
		{
		case Rureal::Interop::EScriptTypeKind::Int32:
			return new FIntProperty(Outer, PropertyName);
		case Rureal::Interop::EScriptTypeKind::UInt32:
			return new FUInt32Property(Outer, PropertyName);
		case Rureal::Interop::EScriptTypeKind::Float:
			return new FFloatProperty(Outer, PropertyName);
		case Rureal::Interop::EScriptTypeKind::Double:
			return new FDoubleProperty(Outer, PropertyName);
		case Rureal::Interop::EScriptTypeKind::Bool:
			return new FBoolProperty(Outer, PropertyName);
		case Rureal::Interop::EScriptTypeKind::UInt8:
			return new FByteProperty(Outer, PropertyName);
		case Rureal::Interop::EScriptTypeKind::Int64:
			return new FInt64Property(Outer, PropertyName);
		case Rureal::Interop::EScriptTypeKind::UInt64:
			return new FUInt64Property(Outer, PropertyName);
		case Rureal::Interop::EScriptTypeKind::Int16:
			return new FInt16Property(Outer, PropertyName);
		case Rureal::Interop::EScriptTypeKind::UInt16:
			return new FUInt16Property(Outer, PropertyName);
		case Rureal::Interop::EScriptTypeKind::Int8:
			return new FInt8Property(Outer, PropertyName);
		case Rureal::Interop::EScriptTypeKind::String:
			return new FStrProperty(Outer, PropertyName);
		case Rureal::Interop::EScriptTypeKind::Utf8String:
			return new FUtf8StrProperty(Outer, PropertyName);
		case Rureal::Interop::EScriptTypeKind::Name:
			return new FNameProperty(Outer, PropertyName);
		case Rureal::Interop::EScriptTypeKind::Object:
		{
			FObjectProperty* Property = new FObjectProperty(Outer, PropertyName);
			Property->PropertyClass = ResolveClassPath(Type->TypePath);
			if (Property->PropertyClass == nullptr)
			{
				if (Type->TypePath != nullptr)
				{
					UE_LOG(LogRureal, Error, TEXT("Script property '%s': object class not found: %s"),
						*PropertyName.ToString(), UTF8_TO_TCHAR(Type->TypePath));
					delete Property;
					return nullptr;
				}
				Property->PropertyClass = UObject::StaticClass();
			}
			return Property;
		}
		case Rureal::Interop::EScriptTypeKind::WeakObject:
		{
			FWeakObjectProperty* Property = new FWeakObjectProperty(Outer, PropertyName);
			Property->PropertyClass = ResolveClassPath(Type->TypePath);
			if (Property->PropertyClass == nullptr)
			{
				if (Type->TypePath != nullptr)
				{
					UE_LOG(LogRureal, Error, TEXT("Script property '%s': weak object class not found: %s"),
						*PropertyName.ToString(), UTF8_TO_TCHAR(Type->TypePath));
					delete Property;
					return nullptr;
				}
				Property->PropertyClass = UObject::StaticClass();
			}
			return Property;
		}
		case Rureal::Interop::EScriptTypeKind::LazyObject:
		{
			FLazyObjectProperty* Property = new FLazyObjectProperty(Outer, PropertyName);
			Property->PropertyClass = ResolveClassPath(Type->TypePath);
			if (Property->PropertyClass == nullptr)
			{
				if (Type->TypePath != nullptr)
				{
					UE_LOG(LogRureal, Error, TEXT("Script property '%s': lazy object class not found: %s"),
						*PropertyName.ToString(), UTF8_TO_TCHAR(Type->TypePath));
					delete Property;
					return nullptr;
				}
				Property->PropertyClass = UObject::StaticClass();
			}
			return Property;
		}
		case Rureal::Interop::EScriptTypeKind::FieldPath:
		{
			return new FFieldPathProperty(Outer, PropertyName);
		}
		case Rureal::Interop::EScriptTypeKind::Interface:
		{
			FInterfaceProperty* Property = new FInterfaceProperty(Outer, PropertyName);
			UClass* InterfaceClass = ResolveClassPath(Type->TypePath);
			if (InterfaceClass == nullptr && Type->TypePath != nullptr)
			{
				FString ShortName(UTF8_TO_TCHAR(Type->TypePath));
				int32 Separator = INDEX_NONE;
				if (ShortName.FindLastChar(TEXT('.'), Separator))
				{
					ShortName = ShortName.Mid(Separator + 1);
				}

				if (FRurealRuntimeHost* Host = RsGetRuntimeHost())
				{
					InterfaceClass = Host->FindScriptInterface(FName(*ShortName));
				}
			}
			if (InterfaceClass == nullptr)
			{
				if (Type->TypePath != nullptr)
				{
					UE_LOG(LogRureal, Error, TEXT("Script property '%s': interface class not found: %s"),
						*PropertyName.ToString(), UTF8_TO_TCHAR(Type->TypePath));
					delete Property;
					return nullptr;
				}
				InterfaceClass = UInterface::StaticClass();
			}
			Property->SetInterfaceClass(InterfaceClass);
			if (FRurealRuntimeHost* Host = RsGetRuntimeHost())
			{
				Host->RememberInterfaceProperty(Property, InterfaceClass);
			}
			return Property;
		}
		case Rureal::Interop::EScriptTypeKind::Class:
		{
			FClassProperty* Property = new FClassProperty(Outer, PropertyName);
			Property->PropertyClass = UClass::StaticClass();
			UClass* MetaClass = ResolveClassPath(Type->TypePath);
			if (MetaClass == nullptr && Type->TypePath != nullptr)
			{
				UE_LOG(LogRureal, Error, TEXT("Script property '%s': meta class not found: %s"),
					*PropertyName.ToString(), UTF8_TO_TCHAR(Type->TypePath));
				delete Property;
				return nullptr;
			}
			Property->SetMetaClass(MetaClass != nullptr ? MetaClass : UObject::StaticClass());
			return Property;
		}
		case Rureal::Interop::EScriptTypeKind::Text:
			return new FTextProperty(Outer, PropertyName);
		case Rureal::Interop::EScriptTypeKind::SoftObject:
		{
			FSoftObjectProperty* Property = new FSoftObjectProperty(Outer, PropertyName);
			UClass* PropertyClass = ResolveClassPath(Type->TypePath);
			if (PropertyClass == nullptr && Type->TypePath != nullptr)
			{
				UE_LOG(LogRureal, Error, TEXT("Script property '%s': soft object class not found: %s"),
					*PropertyName.ToString(), UTF8_TO_TCHAR(Type->TypePath));
				delete Property;
				return nullptr;
			}
			Property->PropertyClass = PropertyClass != nullptr ? PropertyClass : UObject::StaticClass();
			return Property;
		}
		case Rureal::Interop::EScriptTypeKind::SoftClass:
		{
			FSoftClassProperty* Property = new FSoftClassProperty(Outer, PropertyName);
			Property->PropertyClass = UClass::StaticClass();
			UClass* MetaClass = ResolveClassPath(Type->TypePath);
			if (MetaClass == nullptr && Type->TypePath != nullptr)
			{
				UE_LOG(LogRureal, Error, TEXT("Script property '%s': soft class meta class not found: %s"),
					*PropertyName.ToString(), UTF8_TO_TCHAR(Type->TypePath));
				delete Property;
				return nullptr;
			}
			Property->SetMetaClass(MetaClass != nullptr ? MetaClass : UObject::StaticClass());
			return Property;
		}
		case Rureal::Interop::EScriptTypeKind::Optional:
		{
			FOptionalProperty* Property = new FOptionalProperty(Outer, PropertyName);
			FProperty* Inner = CreateScriptPropertyFromType(Property, NAME_None, Type->Inner);
			if (Inner == nullptr)
			{
				UE_LOG(LogRureal, Error, TEXT("Script property '%s': unsupported optional inner type."), *PropertyName.ToString());
				delete Property;
				return nullptr;
			}
			Property->SetValueProperty(Inner);
			return Property;
		}
		case Rureal::Interop::EScriptTypeKind::Array:
		{
			FArrayProperty* Property = new FArrayProperty(Outer, PropertyName);
			FProperty* Inner = CreateScriptPropertyFromType(Property, NAME_None, Type->Inner);
			if (Inner == nullptr)
			{
				UE_LOG(LogRureal, Error, TEXT("Script property '%s': unsupported array element type."), *PropertyName.ToString());
				delete Property;
				return nullptr;
			}
			Property->AddCppProperty(Inner);
			return Property;
		}
		case Rureal::Interop::EScriptTypeKind::Set:
		{
			FSetProperty* Property = new FSetProperty(Outer, PropertyName);
			FProperty* Element = CreateScriptPropertyFromType(Property, NAME_None, Type->Inner);
			if (Element == nullptr)
			{
				UE_LOG(LogRureal, Error, TEXT("Script property '%s': unsupported set element type."), *PropertyName.ToString());
				delete Property;
				return nullptr;
			}
			Element->PropertyFlags |= CPF_HasGetValueTypeHash;
			Property->AddCppProperty(Element);
			return Property;
		}
		case Rureal::Interop::EScriptTypeKind::Map:
		{
			FMapProperty* Property = new FMapProperty(Outer, PropertyName);
			FProperty* Key = CreateScriptPropertyFromType(Property, NAME_None, Type->Key);
			FProperty* Value = CreateScriptPropertyFromType(Property, NAME_None, Type->Inner);
			if (Key == nullptr || Value == nullptr)
			{
				UE_LOG(LogRureal, Error, TEXT("Script property '%s': unsupported map key/value type."), *PropertyName.ToString());
				delete Key;
				delete Value;
				delete Property;
				return nullptr;
			}
			Key->PropertyFlags |= CPF_HasGetValueTypeHash;
			Value->PropertyFlags |= CPF_HasGetValueTypeHash;
			Property->AddCppProperty(Key);
			Property->AddCppProperty(Value);
			return Property;
		}
		case Rureal::Interop::EScriptTypeKind::Delegate:
		{
			FRurealRuntimeHost* Host = RsGetRuntimeHost();
			UFunction* Signature = Host != nullptr && Type->TypePath != nullptr
				? Host->FindScriptDelegate(FName(UTF8_TO_TCHAR(Type->TypePath)))
				: nullptr;
			if (Signature == nullptr)
			{
				UE_LOG(LogRureal, Error, TEXT("Script property '%s': delegate signature not found: %s"), *PropertyName.ToString(), Type->TypePath != nullptr ? UTF8_TO_TCHAR(Type->TypePath) : TEXT("<null>"));
				return nullptr;
			}

			FMulticastInlineDelegateProperty* Property = new FMulticastInlineDelegateProperty(Outer, PropertyName);
			Property->SignatureFunction = Signature;
			return Property;
		}
		case Rureal::Interop::EScriptTypeKind::DelegateSingle:
		{
			FRurealRuntimeHost* Host = RsGetRuntimeHost();
			UFunction* Signature = Host != nullptr && Type->TypePath != nullptr
				? Host->FindScriptDelegate(FName(UTF8_TO_TCHAR(Type->TypePath)))
				: nullptr;
			if (Signature == nullptr)
			{
				UE_LOG(LogRureal, Error, TEXT("Script property '%s': delegate signature not found: %s"), *PropertyName.ToString(), Type->TypePath != nullptr ? UTF8_TO_TCHAR(Type->TypePath) : TEXT("<null>"));
				return nullptr;
			}

			FDelegateProperty* Property = new FDelegateProperty(Outer, PropertyName);
			Property->SignatureFunction = Signature;
			return Property;
		}
		case Rureal::Interop::EScriptTypeKind::Enum:
		{
			UEnum* Enum = ResolveEnumPath(Type->TypePath);
			if (Enum == nullptr)
			{
				UE_LOG(LogRureal, Error, TEXT("Script property '%s': enum not found: %s"), *PropertyName.ToString(), Type->TypePath != nullptr ? UTF8_TO_TCHAR(Type->TypePath) : TEXT("<null>"));
				return nullptr;
			}

			// TEnumAsByte (Regular/Namespaced) is reflected as a byte property carrying Enum metadata.
			// Open enums declared as `enum class` use FEnumProperty with their declared integer storage.
			if (Enum->GetCppForm() != UEnum::ECppForm::EnumClass)
			{
				FByteProperty* Property = new FByteProperty(Outer, PropertyName);
				Property->Enum = Enum;
				return Property;
			}

			FEnumProperty* Property = new FEnumProperty(Outer, PropertyName);
			FNumericProperty* Underlying = nullptr;
			switch (Enum->GetUnderlyingType())
			{
			case UEnum::EUnderlyingType::int8: Underlying = new FInt8Property(Property, NAME_None); break;
			case UEnum::EUnderlyingType::int16: Underlying = new FInt16Property(Property, NAME_None); break;
			case UEnum::EUnderlyingType::int32: Underlying = new FIntProperty(Property, NAME_None); break;
			case UEnum::EUnderlyingType::int64: Underlying = new FInt64Property(Property, NAME_None); break;
			case UEnum::EUnderlyingType::uint8: Underlying = new FByteProperty(Property, NAME_None); break;
			case UEnum::EUnderlyingType::uint16: Underlying = new FUInt16Property(Property, NAME_None); break;
			case UEnum::EUnderlyingType::uint32: Underlying = new FUInt32Property(Property, NAME_None); break;
			case UEnum::EUnderlyingType::uint64: Underlying = new FUInt64Property(Property, NAME_None); break;
			default: Underlying = new FIntProperty(Property, NAME_None); break;
			}
			Property->AddCppProperty(Underlying);
			Property->SetEnum(Enum);
			return Property;
		}
		case Rureal::Interop::EScriptTypeKind::Struct:
		{
			UScriptStruct* Struct = ResolveStructPath(Type->TypePath);
			if (Struct == nullptr && Type->TypePath != nullptr)
			{
				FString ShortName(UTF8_TO_TCHAR(Type->TypePath));
				int32 Separator = INDEX_NONE;
				if (ShortName.FindLastChar(TEXT('.'), Separator))
				{
					ShortName = ShortName.Mid(Separator + 1);
				}
				Struct = FindFirstObject<UScriptStruct>(*ShortName, EFindFirstObjectOptions::NativeFirst);
				if (Struct == nullptr && !ShortName.StartsWith(TEXT("F")))
				{
					Struct = FindFirstObject<UScriptStruct>(*FString::Printf(TEXT("F%s"), *ShortName), EFindFirstObjectOptions::NativeFirst);
				}
			}
			if (Struct == nullptr)
			{
				UE_LOG(LogRureal, Error, TEXT("Script property '%s': struct class not found: %s"), *PropertyName.ToString(), Type->TypePath != nullptr ? UTF8_TO_TCHAR(Type->TypePath) : TEXT("<null>"));
				return nullptr;
			}

			FStructProperty* Property = new FStructProperty(Outer, PropertyName);
			Property->Struct = Struct;
			return Property;
		}
		default:
			return nullptr;
		}
	}

	FProperty* CreateScriptProperty(
		FFieldVariant Outer,
		const FName& PropertyName,
		const uint32 Kind,
		const ANSICHAR* TypePath,
		const uint32 InnerKind,
		const ANSICHAR* InnerTypePath,
		const uint32 KeyKind,
		const ANSICHAR* KeyTypePath,
		const uint32 ValueKind,
		const ANSICHAR* ValueTypePath)
	{
		Rureal::Interop::FRsScriptTypeDescriptor Type;
		Type.Kind = Kind;
		Type.TypePath = TypePath;

		Rureal::Interop::FRsScriptTypeDescriptor Inner;
		Rureal::Interop::FRsScriptTypeDescriptor Key;
		Rureal::Interop::FRsScriptTypeDescriptor Value;
		if (Kind == static_cast<uint32>(Rureal::Interop::EScriptTypeKind::Map))
		{
			Key.Kind = KeyKind;
			Key.TypePath = KeyTypePath;
			Value.Kind = ValueKind;
			Value.TypePath = ValueTypePath;
			Type.Key = &Key;
			Type.Inner = &Value;
		}
		else if (Kind == static_cast<uint32>(Rureal::Interop::EScriptTypeKind::Array)
			|| Kind == static_cast<uint32>(Rureal::Interop::EScriptTypeKind::Set)
			|| Kind == static_cast<uint32>(Rureal::Interop::EScriptTypeKind::Optional))
		{
			Inner.Kind = InnerKind;
			Inner.TypePath = InnerTypePath;
			Type.Inner = &Inner;
		}

		return CreateScriptPropertyFromType(Outer, PropertyName, &Type);
	}

	bool TypeTreeContainsContainer(const Rureal::Interop::FRsScriptTypeDescriptor* Type)
	{
		if (Type == nullptr)
		{
			return false;
		}

		switch (static_cast<Rureal::Interop::EScriptTypeKind>(Type->Kind))
		{
		case Rureal::Interop::EScriptTypeKind::Array:
		case Rureal::Interop::EScriptTypeKind::Set:
		case Rureal::Interop::EScriptTypeKind::Map:
			return true;
		default:
			return TypeTreeContainsContainer(Type->Inner) || TypeTreeContainsContainer(Type->Key);
		}
	}

	/** 向一个已初始化的属性存储槽应用标量或字符串默认值。 */
	void ApplyScriptDefault(
		FProperty* Property,
		uint8* Data,
		double DefaultValue,
		const ANSICHAR* DefaultString)
	{
		if (Property == nullptr || Data == nullptr)
		{
			return;
		}

		if (FIntProperty* IntProperty = CastField<FIntProperty>(Property))
		{
			IntProperty->SetPropertyValue(Data, static_cast<int32>(DefaultValue));
		}
		else if (FUInt32Property* UInt32Property = CastField<FUInt32Property>(Property))
		{
			UInt32Property->SetPropertyValue(Data, static_cast<uint32>(DefaultValue));
		}
		else if (FFloatProperty* FloatProperty = CastField<FFloatProperty>(Property))
		{
			FloatProperty->SetPropertyValue(Data, static_cast<float>(DefaultValue));
		}
		else if (FDoubleProperty* DoubleProperty = CastField<FDoubleProperty>(Property))
		{
			DoubleProperty->SetPropertyValue(Data, DefaultValue);
		}
		else if (FBoolProperty* BoolProperty = CastField<FBoolProperty>(Property))
		{
			BoolProperty->SetPropertyValue(Data, DefaultValue != 0.0);
		}
		else if (FByteProperty* ByteProperty = CastField<FByteProperty>(Property))
		{
			ByteProperty->SetPropertyValue(Data, static_cast<uint8>(DefaultValue));
		}
		else if (FInt64Property* Int64Property = CastField<FInt64Property>(Property))
		{
			Int64Property->SetPropertyValue(Data, static_cast<int64>(DefaultValue));
		}
		else if (FUInt64Property* UInt64Property = CastField<FUInt64Property>(Property))
		{
			UInt64Property->SetPropertyValue(Data, static_cast<uint64>(DefaultValue));
		}
		else if (FInt16Property* Int16Property = CastField<FInt16Property>(Property))
		{
			Int16Property->SetPropertyValue(Data, static_cast<int16>(DefaultValue));
		}
		else if (FUInt16Property* UInt16Property = CastField<FUInt16Property>(Property))
		{
			UInt16Property->SetPropertyValue(Data, static_cast<uint16>(DefaultValue));
		}
		else if (FInt8Property* Int8Property = CastField<FInt8Property>(Property))
		{
			Int8Property->SetPropertyValue(Data, static_cast<int8>(DefaultValue));
		}
		else if (FEnumProperty* EnumProperty = CastField<FEnumProperty>(Property))
		{
			if (FNumericProperty* Underlying = EnumProperty->GetUnderlyingProperty())
			{
				Underlying->SetIntPropertyValue(Data, static_cast<int64>(DefaultValue));
			}
		}
		else if (FStrProperty* StringProperty = CastField<FStrProperty>(Property))
		{
			if (DefaultString != nullptr)
			{
				StringProperty->SetPropertyValue(Data, FString(UTF8_TO_TCHAR(DefaultString)));
			}
		}
		else if (FUtf8StrProperty* Utf8Property = CastField<FUtf8StrProperty>(Property))
		{
			if (DefaultString != nullptr)
			{
				Utf8Property->SetPropertyValue(Data, FUtf8String(reinterpret_cast<const UTF8CHAR*>(DefaultString)));
			}
		}
	}
}

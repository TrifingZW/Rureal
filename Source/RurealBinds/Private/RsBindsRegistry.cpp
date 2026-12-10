#include "RsBindsRegistry.h"

#include <string_view>

DEFINE_LOG_CATEGORY(LogRurealBinds);

namespace
{
	bool IsPublishedKey(const FString& Binder, const FString& Key)
	{
		// These keys predate _c64, but must still resolve only to checked registrations.
#define RUREAL_PUBLISHED_BINDING(NativeBinder, Function, WireKey, Size, Result, ...) \
		if (Binder.Equals(TEXT(#NativeBinder), ESearchCase::IgnoreCase) && Key.Equals(TEXT(WireKey), ESearchCase::IgnoreCase)) \
		{ \
			return true; \
		}
#include "../../../Rust/crates/rureal-core/reflection_bindings_host.inl"
#include "../../../Rust/crates/rureal-core/reflection_bindings_instance_table.inl"
#include "../../../Rust/crates/rureal-core/reflection_bindings_path.inl"
#include "../../../Rust/crates/rureal-core/reflection_bindings_reference_pool.inl"
#include "../../../Rust/crates/rureal-core/reflection_bindings_structs.inl"
#include "../../../Rust/crates/rureal-core/reflection_bindings_test.inl"
#include "../../../Rust/crates/rureal-core/reflection_bindings_ureflection.inl"
#undef RUREAL_PUBLISHED_BINDING
		return false;
	}
}

TMap<FName, TArray<FRsBoundFunction>>& FRsBindsRegistry::GetStorage()
{
	static TMap<FName, TArray<FRsBoundFunction>> Storage;
	return Storage;
}

const FRsBoundFunction& FRsBindsRegistry::RegisterBoundFunction(const FName& BinderName, const FName& FunctionName, void* FunctionPointer, int32 ParameterSize)
{
	TArray<FRsBoundFunction>& Functions = GetStorage().FindOrAdd(BinderName);
	return Functions.Emplace_GetRef(FunctionName, ParameterSize, FunctionPointer);
}

FRsBoundFunction FRsBindsRegistry::RegisterTypedBoundFunction(const FName& BinderName, const ANSICHAR* NativeBinder, const ANSICHAR* Key, void* FunctionPointer, int32 ParameterSize)
{
	if (NativeBinder == nullptr || *NativeBinder == '\0' || Key == nullptr || *Key == '\0')
	{
		UE_LOG(LogRurealBinds, Error, TEXT("Invalid typed registration: missing binder or key."));
		return {};
	}

	const std::string_view NativeName(NativeBinder);
	const std::string_view WireBinder = NativeName.substr(0, NativeName.find("::"));
	const FString WireBinderName(static_cast<int32>(WireBinder.size()), ANSI_TO_TCHAR(NativeBinder));
	if (BinderName != FName(*WireBinderName) || FunctionPointer == nullptr || ParameterSize < 0)
	{
		UE_LOG(LogRurealBinds, Error, TEXT("Invalid typed registration for %s.%s."),
			*BinderName.ToString(), ANSI_TO_TCHAR(Key));
		return {};
	}

	FRsBoundFunction& Function = GetStorage().FindOrAdd(BinderName).Emplace_GetRef(FName(Key), ParameterSize, FunctionPointer);
	Function.TypedBinder = WireBinderName;
	Function.TypedKey = ANSI_TO_TCHAR(Key);
	return Function;
}

void* FRsBindsRegistry::GetBoundFunction(const ANSICHAR* BinderName, const ANSICHAR* FunctionName, int32 ParameterSize)
{
	if (BinderName == nullptr || FunctionName == nullptr)
	{
		return nullptr;
	}

	const FString BinderText(UTF8_TO_TCHAR(BinderName));
	const FString KeyText(UTF8_TO_TCHAR(FunctionName));
	const FName Binder(*BinderText);
	const FName Function(*KeyText);

	const TArray<FRsBoundFunction>* Functions = GetStorage().Find(Binder);
	if (Functions == nullptr)
	{
		UE_LOG(LogRurealBinds, Error, TEXT("Unknown binder '%s' requested by a Rureal library."), *Binder.ToString());
		return nullptr;
	}

	const bool bCanonicalKey = KeyText.Len() > BinderText.Len() && KeyText[BinderText.Len()] == TEXT('_')
		&& KeyText.StartsWith(BinderText, ESearchCase::IgnoreCase)
		&& KeyText.EndsWith(TEXT("_c64"), ESearchCase::IgnoreCase);

	const FRsBoundFunction* Match = nullptr;
	for (const FRsBoundFunction& Candidate : *Functions)
	{
		if (Candidate.Name != Function)
		{
			continue;
		}
		if (Match != nullptr)
		{
			// Keep first-match behavior only when neither registration is checked.
			if (!bCanonicalKey && Match->TypedKey.IsEmpty() && Candidate.TypedKey.IsEmpty()
				&& !IsPublishedKey(BinderText, KeyText))
			{
				continue;
			}
			UE_LOG(LogRurealBinds, Error, TEXT("Ambiguous registration for %s.%s."),
				*Binder.ToString(), *Function.ToString());
			return nullptr;
		}
		Match = &Candidate;
	}

	if (Match == nullptr)
	{
		UE_LOG(LogRurealBinds, Error, TEXT("Unknown function %s.%s requested by a Rureal library."), *Binder.ToString(), *Function.ToString());
		return nullptr;
	}

	if (!Match->TypedKey.IsEmpty())
	{
		if (!Match->TypedBinder.Equals(BinderText, ESearchCase::CaseSensitive)
			|| !Match->TypedKey.Equals(KeyText, ESearchCase::CaseSensitive))
		{
			UE_LOG(LogRurealBinds, Error, TEXT("Noncanonical typed lookup for %s.%s."),
				*BinderText, *KeyText);
			return nullptr;
		}
	}
	else if (bCanonicalKey || IsPublishedKey(BinderText, KeyText))
	{
		// Names in the typed wire namespace must come from the checked registration path.
		UE_LOG(LogRurealBinds, Error, TEXT("Unchecked registration for typed key %s.%s."),
			*Binder.ToString(), *Function.ToString());
		return nullptr;
	}

	if (Match->ParameterSize != ParameterSize)
	{
		UE_LOG(LogRurealBinds, Error, TEXT("Parameter size mismatch for %s.%s (host %d, library %d)."),
			*Binder.ToString(), *Function.ToString(), Match->ParameterSize, ParameterSize);
		return nullptr;
	}

	return Match->FunctionPointer;
}

void FRsBindsRegistry::LogRegisteredFunctions()
{
	for (const TPair<FName, TArray<FRsBoundFunction>>& Pair : GetStorage())
	{
		for (const FRsBoundFunction& Function : Pair.Value)
		{
			UE_LOG(LogRurealBinds, Verbose, TEXT("bound %s.%s (%d bytes)"), *Pair.Key.ToString(), *Function.Name.ToString(), Function.ParameterSize);
		}
	}
}

void FRsBindsRegistry::DumpRegisteredFunctions()
{
	int32 Total = 0;
	for (const TPair<FName, TArray<FRsBoundFunction>>& Pair : GetStorage())
	{
		UE_LOG(LogRurealBinds, Log, TEXT("binder %s: %d function(s)"), *Pair.Key.ToString(), Pair.Value.Num());
		for (const FRsBoundFunction& Function : Pair.Value)
		{
			UE_LOG(LogRurealBinds, Log, TEXT("  %s.%s (%d bytes)"), *Pair.Key.ToString(), *Function.Name.ToString(), Function.ParameterSize);
			++Total;
		}
	}
	UE_LOG(LogRurealBinds, Log, TEXT("binder total: %d function(s)."), Total);
}

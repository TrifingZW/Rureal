#pragma once

#include "CoreMinimal.h"
#include "Interop/RsInterop.h"
#include "Rureal.h"

namespace Rureal::Internal::DescriptorValidation
{
	inline constexpr uint32 KnownClassFlags =
		static_cast<uint32>(Rureal::Interop::EScriptClassFlags::Abstract)
		| static_cast<uint32>(Rureal::Interop::EScriptClassFlags::DefaultConfig)
		| static_cast<uint32>(Rureal::Interop::EScriptClassFlags::Config)
		| static_cast<uint32>(Rureal::Interop::EScriptClassFlags::Transient)
		| static_cast<uint32>(Rureal::Interop::EScriptClassFlags::Optional)
		| static_cast<uint32>(Rureal::Interop::EScriptClassFlags::NotPlaceable)
		| static_cast<uint32>(Rureal::Interop::EScriptClassFlags::PerObjectConfig)
		| static_cast<uint32>(Rureal::Interop::EScriptClassFlags::EditInlineNew)
		| static_cast<uint32>(Rureal::Interop::EScriptClassFlags::CollapseCategories)
		| static_cast<uint32>(Rureal::Interop::EScriptClassFlags::Const)
		| static_cast<uint32>(Rureal::Interop::EScriptClassFlags::DefaultToInstanced)
		| static_cast<uint32>(Rureal::Interop::EScriptClassFlags::Hidden)
		| static_cast<uint32>(Rureal::Interop::EScriptClassFlags::HideDropDown)
		| static_cast<uint32>(Rureal::Interop::EScriptClassFlags::GlobalUserConfig)
		| static_cast<uint32>(Rureal::Interop::EScriptClassFlags::Deprecated)
		| static_cast<uint32>(Rureal::Interop::EScriptClassFlags::MinimalAPI)
		| static_cast<uint32>(Rureal::Interop::EScriptClassFlags::RequiredAPI)
		| static_cast<uint32>(Rureal::Interop::EScriptClassFlags::ConfigDoNotCheckDefaults)
		| static_cast<uint32>(Rureal::Interop::EScriptClassFlags::ProjectUserConfig)
		| static_cast<uint32>(Rureal::Interop::EScriptClassFlags::NeedsDeferredDependencyLoading)
		| static_cast<uint32>(Rureal::Interop::EScriptClassFlags::MatchedSerializers);

	inline constexpr uint32 KnownFunctionFlags =
		static_cast<uint32>(Rureal::Interop::EScriptFunctionFlags::Callable)
		| static_cast<uint32>(Rureal::Interop::EScriptFunctionFlags::Event)
		| static_cast<uint32>(Rureal::Interop::EScriptFunctionFlags::Tick)
		| static_cast<uint32>(Rureal::Interop::EScriptFunctionFlags::BlueprintPure)
		| static_cast<uint32>(Rureal::Interop::EScriptFunctionFlags::BlueprintEvent)
		| static_cast<uint32>(Rureal::Interop::EScriptFunctionFlags::Server)
		| static_cast<uint32>(Rureal::Interop::EScriptFunctionFlags::Client)
		| static_cast<uint32>(Rureal::Interop::EScriptFunctionFlags::NetMulticast)
		| static_cast<uint32>(Rureal::Interop::EScriptFunctionFlags::Reliable)
		| static_cast<uint32>(Rureal::Interop::EScriptFunctionFlags::BlueprintInternalUseOnly)
		| static_cast<uint32>(Rureal::Interop::EScriptFunctionFlags::Exec)
		| static_cast<uint32>(Rureal::Interop::EScriptFunctionFlags::BlueprintAuthorityOnly)
		| static_cast<uint32>(Rureal::Interop::EScriptFunctionFlags::BlueprintCosmetic)
		| static_cast<uint32>(Rureal::Interop::EScriptFunctionFlags::CallInEditor)
		| static_cast<uint32>(Rureal::Interop::EScriptFunctionFlags::WithValidation)
		| static_cast<uint32>(Rureal::Interop::EScriptFunctionFlags::Static)
		| static_cast<uint32>(Rureal::Interop::EScriptFunctionFlags::BlueprintImplementableEvent);

	inline constexpr uint32 KnownPropertyFlags = 0xFFFFFFFFu;
	inline constexpr uint32 KnownComponentFlags = Rureal::Interop::EScriptComponentFlags::Override;
	inline constexpr uint32 KnownInterfaceFlags = static_cast<uint32>(Rureal::Interop::EScriptInterfaceFlags::CannotImplementInBlueprint);
	inline constexpr uint64 KnownClassFeatures =
		Rureal::Interop::ScriptClassFeatures::ModuleInfo
		| Rureal::Interop::ScriptClassFeatures::DeclaredInstanceState;

	inline constexpr uint32 ParamOut = static_cast<uint32>(Rureal::Interop::EScriptParamFlags::Out);
	inline constexpr uint32 ParamReturn = static_cast<uint32>(Rureal::Interop::EScriptParamFlags::Return);
	inline constexpr uint32 ParamReference = static_cast<uint32>(Rureal::Interop::EScriptParamFlags::Reference);
	inline constexpr uint32 ParamConst = static_cast<uint32>(Rureal::Interop::EScriptParamFlags::Const);
	inline constexpr int32 MaxTypeTreeDepth = 16;

	inline bool IsKnownTypeKind(uint32 Kind)
	{
		return Rureal::Interop::ScriptTypeRules::TraitsFor(Kind) != 0;
	}

	inline bool IsContainerKind(uint32 Kind)
	{
		return Kind == static_cast<uint32>(Rureal::Interop::EScriptTypeKind::Array)
			|| Kind == static_cast<uint32>(Rureal::Interop::EScriptTypeKind::Set)
			|| Kind == static_cast<uint32>(Rureal::Interop::EScriptTypeKind::Map);
	}

	inline bool IsNestedOnlyKind(uint32 Kind)
	{
		return IsContainerKind(Kind)
			|| Kind == static_cast<uint32>(Rureal::Interop::EScriptTypeKind::Optional);
	}

	inline bool IsFlatContainerElementKind(uint32 Kind)
	{
		return IsKnownTypeKind(Kind) && !IsNestedOnlyKind(Kind);
	}

	inline bool IsValidParamDirectionFlags(uint32 Flags)
	{
		return Flags == 0
			|| Flags == ParamConst
			|| Flags == ParamOut
			|| Flags == (ParamOut | ParamReference)
			|| Flags == ParamReturn;
	}

	inline bool ValidateOptionalPathString(const ANSICHAR* Path, bool& bOutInvalid)
	{
		bOutInvalid = false;
		if (Path == nullptr)
		{
			return true;
		}
		const FString Value(UTF8_TO_TCHAR(Path));
		if (Value.IsEmpty())
		{
			bOutInvalid = true;
			return false;
		}
		for (int32 Index = 0; Index < Value.Len(); ++Index)
		{
			if (FChar::IsControl(Value[Index]) || FChar::IsWhitespace(Value[Index]))
			{
				bOutInvalid = true;
				return false;
			}
		}
		return true;
	}

	inline bool ValidateTypeTree(
		const Rureal::Interop::FRsScriptTypeDescriptor* Type,
		const FString& Context,
		int32 Depth = 0,
		const TCHAR* OwnerLabel = TEXT("type tree"))
	{
		if (Type == nullptr)
		{
			return true;
		}
		if (Depth > MaxTypeTreeDepth)
		{
			UE_LOG(LogRureal, Error, TEXT("%s: %s exceeds maximum depth %d at kind %u."),
				*Context, OwnerLabel, MaxTypeTreeDepth, Type->Kind);
			return false;
		}
		if (!IsKnownTypeKind(Type->Kind))
		{
			UE_LOG(LogRureal, Error, TEXT("%s: %s contains unsupported type kind %u at depth %d."),
				*Context, OwnerLabel, Type->Kind, Depth);
			return false;
		}
		if (Type->TypePath != nullptr)
		{
			bool bInvalid = false;
			if (!ValidateOptionalPathString(Type->TypePath, bInvalid) || bInvalid)
			{
				UE_LOG(LogRureal, Error, TEXT("%s: %s has an empty or malformed type path at depth %d."),
					*Context, OwnerLabel, Depth);
				return false;
			}
		}

		switch (static_cast<Rureal::Interop::EScriptTypeKind>(Type->Kind))
		{
		case Rureal::Interop::EScriptTypeKind::Optional:
		case Rureal::Interop::EScriptTypeKind::Array:
		case Rureal::Interop::EScriptTypeKind::Set:
			if (Type->Inner == nullptr)
			{
				UE_LOG(LogRureal, Error, TEXT("%s: %s kind %u requires an inner type at depth %d."),
					*Context, OwnerLabel, Type->Kind, Depth);
				return false;
			}
			return ValidateTypeTree(Type->Inner, Context, Depth + 1, OwnerLabel);
		case Rureal::Interop::EScriptTypeKind::Map:
			if (Type->Key == nullptr || Type->Inner == nullptr)
			{
				UE_LOG(LogRureal, Error, TEXT("%s: %s map kind requires key and value types at depth %d."),
					*Context, OwnerLabel, Depth);
				return false;
			}
			return ValidateTypeTree(Type->Key, Context, Depth + 1, OwnerLabel)
				&& ValidateTypeTree(Type->Inner, Context, Depth + 1, OwnerLabel);
		default:
			return true;
		}
	}

	inline bool ValidateFlatTypeDescriptor(
		uint32 Kind,
		const ANSICHAR* TypePath,
		uint32 InnerKind,
		const ANSICHAR* InnerTypePath,
		uint32 KeyKind,
		const ANSICHAR* KeyTypePath,
		uint32 ValueKind,
		const ANSICHAR* ValueTypePath,
		const Rureal::Interop::FRsScriptTypeDescriptor* TypeTree,
		const FString& Context,
		const TCHAR* MemberLabel,
		bool bRequireFlatFields = true)
	{
		if (!IsKnownTypeKind(Kind))
		{
			return false;
		}
		bool bInvalidPath = false;
		if (!ValidateOptionalPathString(TypePath, bInvalidPath) || bInvalidPath
			|| !ValidateOptionalPathString(InnerTypePath, bInvalidPath) || bInvalidPath
			|| !ValidateOptionalPathString(KeyTypePath, bInvalidPath) || bInvalidPath
			|| !ValidateOptionalPathString(ValueTypePath, bInvalidPath) || bInvalidPath)
		{
			UE_LOG(LogRureal, Error, TEXT("%s: %s has an empty or malformed type path."), *Context, MemberLabel);
			return false;
		}

		const auto IsKind = [Kind](Rureal::Interop::EScriptTypeKind Expected)
		{
			return Kind == static_cast<uint32>(Expected);
		};
		if (TypeTree == nullptr)
		{
			if (IsKind(Rureal::Interop::EScriptTypeKind::Array) || IsKind(Rureal::Interop::EScriptTypeKind::Set)
				|| IsKind(Rureal::Interop::EScriptTypeKind::Optional))
			{
				if (!IsFlatContainerElementKind(InnerKind))
				{
					UE_LOG(LogRureal, Error, TEXT("%s: %s kind %u has invalid flat element kind %u (expected a non-container supported kind)."),
						*Context, MemberLabel, Kind, InnerKind);
					return false;
				}
				if (KeyKind != 0 || ValueKind != 0)
				{
					UE_LOG(LogRureal, Error, TEXT("%s: %s kind %u must not declare map key/value kinds."),
						*Context, MemberLabel, Kind);
					return false;
				}
			}
			else if (IsKind(Rureal::Interop::EScriptTypeKind::Map))
			{
				if (!IsFlatContainerElementKind(InnerKind)
					|| !IsFlatContainerElementKind(KeyKind) || !IsFlatContainerElementKind(ValueKind))
				{
					UE_LOG(LogRureal, Error, TEXT("%s: %s map kind has invalid flat inner/key/value kinds (%u, %u, %u)."),
						*Context, MemberLabel, InnerKind, KeyKind, ValueKind);
					return false;
				}
			}
			else if (InnerKind != 0 || KeyKind != 0 || ValueKind != 0)
			{
				UE_LOG(LogRureal, Error, TEXT("%s: %s kind %u must not declare container inner kinds (%u, %u, %u)."),
					*Context, MemberLabel, Kind, InnerKind, KeyKind, ValueKind);
				return false;
			}
			return true;
		}

		if (!ValidateTypeTree(TypeTree, Context, 0, MemberLabel))
		{
			return false;
		}
		if (TypeTree->Kind != Kind)
		{
			UE_LOG(LogRureal, Error, TEXT("%s: %s flat kind %u disagrees with its type tree kind %u."),
				*Context, MemberLabel, Kind, TypeTree->Kind);
			return false;
		}
		if (IsKind(Rureal::Interop::EScriptTypeKind::Array) || IsKind(Rureal::Interop::EScriptTypeKind::Set)
			|| IsKind(Rureal::Interop::EScriptTypeKind::Optional))
		{
			const bool bMissingFlat = bRequireFlatFields && InnerKind == 0;
			if (bMissingFlat || TypeTree->Inner == nullptr
				|| (InnerKind != 0 && InnerKind != TypeTree->Inner->Kind))
			{
				UE_LOG(LogRureal, Error, TEXT("%s: %s flat element kind %u disagrees with its type tree."),
					*Context, MemberLabel, InnerKind);
				return false;
			}
		}
		else if (IsKind(Rureal::Interop::EScriptTypeKind::Map))
		{
			const bool bMissingFlat = bRequireFlatFields && (InnerKind == 0 || KeyKind == 0 || ValueKind == 0);
			if (bMissingFlat || TypeTree->Key == nullptr || TypeTree->Inner == nullptr
				|| (InnerKind != 0 && InnerKind != TypeTree->Inner->Kind)
				|| (KeyKind != 0 && KeyKind != TypeTree->Key->Kind)
				|| (ValueKind != 0 && ValueKind != TypeTree->Inner->Kind))
			{
				UE_LOG(LogRureal, Error, TEXT("%s: %s flat map kinds (%u, %u, %u) disagree with its type tree."),
					*Context, MemberLabel, InnerKind, KeyKind, ValueKind);
				return false;
			}
		}
		else if (InnerKind != 0 || KeyKind != 0 || ValueKind != 0)
		{
			UE_LOG(LogRureal, Error, TEXT("%s: %s kind %u must not declare container inner kinds with a type tree."),
				*Context, MemberLabel, Kind);
			return false;
		}
		return true;
	}
}

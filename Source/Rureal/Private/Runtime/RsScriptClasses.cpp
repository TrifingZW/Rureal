#include "Runtime/RsRuntimeHost.h"
#include "Runtime/RsComponentGraph.h"
#include "Runtime/RsDescriptorValidation.h"
#include "Runtime/RsFieldNotifyAdapterBinding.h"
#include "Runtime/RsObjectId.h"

#include "Async/RurealAsyncActions.h"
#include "Binds/RsScriptAccess.h"
#include "Internal/RsRuntimeInternal.h"
#include "Rureal.h"
#include "Types/RsBlueprint.h"
#include "Types/RsFunction.h"
#include "Types/RsClass.h"
#include "Types/RsHandleRegistry.h"
#include "Types/RsScriptStruct.h"

#include "Components/ActorComponent.h"
#include "Containers/StringConv.h"
#include "Containers/Utf8String.h"
#include "Engine/Blueprint.h"
#include "Engine/SimpleConstructionScript.h"
#include "GameFramework/Actor.h"
#include "HAL/FileManager.h"
#include "INotifyFieldValueChanged.h"
#include "Misc/FileHelper.h"
#include "Misc/Paths.h"
#include "Misc/ScopeExit.h"
#include "Subsystems/Subsystem.h"
#include "Subsystems/SubsystemCollection.h"
#include "UObject/Class.h"
#include "UObject/CoreNetTypes.h"
#include "UObject/MetaData.h"
#include "UObject/ObjectMacros.h"
#include "UObject/Package.h"
#include "UObject/PropertyOptional.h"
#include "UObject/UObjectGlobals.h"
#include "UObject/UObjectHash.h"
#include "UObject/TextProperty.h"
#include "UObject/Utf8StrProperty.h"
#include "UObject/UnrealType.h"

#include <cstddef>
#include <cstring>

using Rureal::Internal::ApplyScriptMetadata;
using Rureal::Internal::ApplyScriptPropertyFlags;
using Rureal::Internal::ApplyScriptPropertyMetadata;
using Rureal::Internal::ApplyScriptTypeMetadata;
using Rureal::Internal::CreateScriptProperty;
using Rureal::Internal::CreateScriptPropertyFromType;
using Rureal::Internal::GetScriptPackage;
using Rureal::Internal::NotifyScriptTypeRegistered;
using Rureal::Internal::ScriptDelegateHandlerName;
using Rureal::Internal::ValidateBorrowedTable;
using Rureal::Internal::ValidateScriptMetadataTable;
using Rureal::Internal::ERsMemberHandleKind;
using Rureal::Internal::ERsTypeHandleKind;
using Rureal::Internal::FRsHandleRegistry;
using Rureal::Internal::FRsMemberHandle;
using Rureal::Internal::FRsTypeHandle;
using Rureal::Internal::GetRsHandleRegistry;
using Rureal::Internal::SetPendingScriptClassOwner;
using Rureal::Internal::FindPendingScriptClassOwner;
using Rureal::Internal::ClearPendingScriptClassOwner;


namespace
{
	bool ValidateScriptClassDescriptorHeader(
		const Rureal::Interop::FRsScriptClassDescriptor* Descriptor, bool bLogMismatch = true)
	{
		using namespace Rureal::Interop;
		FRsScriptDescriptorHeader Header{-1, -1};
		if (TryReadScriptDescriptorHeader(Descriptor, Header))
		{
			return true;
		}
		if (bLogMismatch)
		{
			UE_LOG(LogRureal, Error,
				TEXT("Script class rejected: descriptor ABI/size mismatch (ABI %d, size %d; expected ABI %d, size %d). Rebuild and restage the script module."),
				Header.AbiVersion, Header.Size,
				TScriptDescriptorAbi<FRsScriptClassDescriptor>::Value,
				static_cast<int32>(sizeof(FRsScriptClassDescriptor)));
		}
		return false;
	}

	constexpr uint32 ScriptEnumKind = static_cast<uint32>(Rureal::Interop::EScriptTypeKind::Enum);

	bool IsValidScriptEnumDefault(
		const Rureal::Interop::FRsScriptPropertyDescriptor& Property, bool bAllowUnresolvedEnum)
	{
		if (Property.DefaultString != nullptr)
		{
			return false;
		}
		// The descriptor has no presence bit. An omitted default and an explicit numeric
		// zero must both retain the legacy zero, even if zero isn't a declared variant.
		const double Value = Property.DefaultValue;
		if (Value == 0.0)
		{
			return true;
		}

		const ANSICHAR* EnumPath = Property.TypeTree != nullptr ? Property.TypeTree->TypePath : Property.TypePath;
		if (bAllowUnresolvedEnum && Rureal::Internal::ResolveEnumPath(EnumPath) == nullptr)
		{
			// Before engine init the enum may not be registered yet. Check the payload now;
			// compilation will validate membership against the resolved type.
			return Value >= 0 && Value <= MAX_uint8 && FMath::TruncToDouble(Value) == Value;
		}

		// Use the same field factory and codec as the CDO, without creating or purging a class.
		TUniquePtr<FProperty> EnumProperty(CreateScriptProperty(GetTransientPackage(), NAME_None, ScriptEnumKind, EnumPath));
		uint64 Scratch = 0;
		return Rureal::Script::SetValueNumber(EnumProperty.Get(), reinterpret_cast<uint8*>(&Scratch), ScriptEnumKind, Value);
	}

	bool ValidateScriptClassPropertyDefaults(
		const Rureal::Interop::FRsScriptClassDescriptor& Descriptor, bool bAllowUnresolvedEnum)
	{
		const ANSICHAR* ClassName = Descriptor.ClassName != nullptr ? Descriptor.ClassName : "<null>";
		if (Descriptor.PropertyCount < 0 || (Descriptor.PropertyCount > 0 && Descriptor.Properties == nullptr))
		{
			UE_LOG(LogRureal, Error, TEXT("Script class '%s': invalid property table."), UTF8_TO_TCHAR(ClassName));
			return false;
		}
		for (int32 Index = 0; Index < Descriptor.PropertyCount; ++Index)
		{
			const auto& Property = Descriptor.Properties[Index];
			if (Property.Kind == ScriptEnumKind && !IsValidScriptEnumDefault(Property, bAllowUnresolvedEnum))
			{
				UE_LOG(LogRureal, Error,
					TEXT("Script class '%s': property '%s' has an invalid enum default."),
					UTF8_TO_TCHAR(ClassName), Property.Name != nullptr ? UTF8_TO_TCHAR(Property.Name) : TEXT("<null>"));
				return false;
			}
			if (Rureal::Internal::HasUnsupportedWideIntegerDefault(Property.Kind, Property.DefaultValue, Property.DefaultString))
			{
				UE_LOG(LogRureal, Error,
					TEXT("Script class '%s': property '%s' has an unsupported i64/u64 default; omit it for implicit zero."),
					UTF8_TO_TCHAR(ClassName), Property.Name != nullptr ? UTF8_TO_TCHAR(Property.Name) : TEXT("<null>"));
				return false;
			}
		}
		return true;
	}

	constexpr uint32 ScriptDelegateKind = static_cast<uint32>(Rureal::Interop::EScriptTypeKind::Delegate);
	constexpr uint32 ScriptDelegateSingleKind = static_cast<uint32>(Rureal::Interop::EScriptTypeKind::DelegateSingle);

	/**
	 * 组件类引用与 `#[uclass(components = ...)]` 宏解析器共用同一拼写规则：
	 * 裸短类名，或 /Package/Path.Package.Object 形式的对象路径。
	 * 这里只预检拼写，不解析 UE 类注册表。
	 */
	bool IsValidComponentRegistryReference(const ANSICHAR* Reference)
	{
		if (Reference == nullptr)
		{
			return false;
		}

		const FString Value(UTF8_TO_TCHAR(Reference));
		if (Value.IsEmpty() || Value.Equals(TEXT("None"), ESearchCase::IgnoreCase))
		{
			return false;
		}
		for (int32 Index = 0; Index < Value.Len(); ++Index)
		{
			if (FChar::IsControl(Value[Index]) || FChar::IsWhitespace(Value[Index]))
			{
				return false;
			}
		}

		if (!Value.StartsWith(TEXT("/")))
		{
			// 短类名不允许包含 '/' 或 '.'；带分隔符但没有前导 '/' 的引用两者都不是。
			return !Value.Contains(TEXT("/")) && !Value.Contains(TEXT("."));
		}

		const FString Path = Value.Mid(1);
		if (Path.IsEmpty())
		{
			return false;
		}

		TArray<FString> Segments;
		Path.ParseIntoArray(Segments, TEXT("/"), /*InCullEmpty=*/false);
		for (const FString& Segment : Segments)
		{
			if (Segment.IsEmpty())
			{
				return false;
			}
		}

		int32 LastSeparator = INDEX_NONE;
		Path.FindLastChar(TEXT('/'), LastSeparator);
		const FString Directory = LastSeparator != INDEX_NONE ? Path.Left(LastSeparator) : FString();
		const FString Last = LastSeparator != INDEX_NONE ? Path.Mid(LastSeparator + 1) : Path;
		TArray<FString> DirectorySegments;
		Directory.ParseIntoArray(DirectorySegments, TEXT("/"), /*InCullEmpty=*/false);
		for (const FString& Segment : DirectorySegments)
		{
			// 类名只能出现在最后一个 '/' 之后，目录段不得包含 '.'。
			if (Segment.Contains(TEXT(".")))
			{
				return false;
			}
		}

		int32 Dot = INDEX_NONE;
		if (!Last.FindChar(TEXT('.'), Dot))
		{
			return false;
		}
		const FString Package = Last.Left(Dot);
		const FString Object = Last.Mid(Dot + 1);
		return !Package.IsEmpty() && !Object.IsEmpty() && !Object.Contains(TEXT("."));
	}

	/**
	 * 委托签名引用与 `#[uclass(delegates = ...)]` 宏解析器共用同一拼写规则：
	 * 裸反射名且以 'F' 开头；宿主以 FName 直接查委托注册表。
	 */
	bool IsValidDelegateRegistryReference(const ANSICHAR* Reference)
	{
		if (Reference == nullptr)
		{
			return false;
		}

		const FString Value(UTF8_TO_TCHAR(Reference));
		if (Value.IsEmpty() || Value.Equals(TEXT("None"), ESearchCase::IgnoreCase))
		{
			return false;
		}
		for (int32 Index = 0; Index < Value.Len(); ++Index)
		{
			if (FChar::IsControl(Value[Index]) || FChar::IsWhitespace(Value[Index]))
			{
				return false;
			}
		}
		if (Value.Contains(TEXT("/")) || Value.Contains(TEXT(".")))
		{
			return false;
		}
		return Value.Len() > 1 && Value[0] == TEXT('F');
	}

	bool ValidateScriptDelegateTypeReference(uint32 Kind, const ANSICHAR* TypePath, const FString& Context)
	{
		if (Kind != ScriptDelegateKind && Kind != ScriptDelegateSingleKind)
		{
			return true;
		}
		if (!IsValidDelegateRegistryReference(TypePath))
		{
			UE_LOG(LogRureal, Error,
				TEXT("%s: invalid delegate registry reference '%s'; expected a bare reflected name starting with 'F'."),
				*Context, TypePath != nullptr ? UTF8_TO_TCHAR(TypePath) : TEXT("<null>"));
			return false;
		}
		return true;
	}

	/** 按工厂实际生成的属性检查多播签名，兼顾扁平描述符和嵌套类型树。单播允许写回。 */
	bool HasValidMulticastSignatures(const FProperty* Property)
	{
		if (const FMulticastDelegateProperty* Multicast = CastField<FMulticastDelegateProperty>(Property))
		{
			const UFunction* Signature = Multicast->SignatureFunction;
			if (!IsValid(Signature) || !Signature->HasAllFunctionFlags(FUNC_Delegate | FUNC_MulticastDelegate)
				|| Signature->GetReturnProperty() != nullptr)
			{
				return false;
			}

			// UE 的 const ref 输入也可能带 CPF_OutParm，不能仅凭 FUNC_HasOutParms 拒绝。
			for (TFieldIterator<FProperty> It(Signature, EFieldIteratorFlags::ExcludeSuper); It; ++It)
			{
				if (It->HasAnyPropertyFlags(CPF_ReturnParm)
					|| (It->HasAnyPropertyFlags(CPF_OutParm | CPF_ReferenceParm) && !It->HasAnyPropertyFlags(CPF_ConstParm)))
				{
					return false;
				}
			}
		}
		else if (const FOptionalProperty* Optional = CastField<FOptionalProperty>(Property))
		{
			return HasValidMulticastSignatures(Optional->GetValueProperty());
		}
		else if (const FArrayProperty* Array = CastField<FArrayProperty>(Property))
		{
			return HasValidMulticastSignatures(Array->Inner);
		}
		else if (const FSetProperty* Set = CastField<FSetProperty>(Property))
		{
			return HasValidMulticastSignatures(Set->ElementProp);
		}
		else if (const FMapProperty* Map = CastField<FMapProperty>(Property))
		{
			return HasValidMulticastSignatures(Map->KeyProp) && HasValidMulticastSignatures(Map->ValueProp);
		}
		return true;
	}

	bool ValidateScriptDelegateTypeTree(
		const Rureal::Interop::FRsScriptTypeDescriptor* Type, const FString& Context, int32 Depth)
	{
		if (Type == nullptr)
		{
			return true;
		}
		if (!ValidateScriptDelegateTypeReference(Type->Kind, Type->TypePath, Context))
		{
			return false;
		}

		// 类型树是借用的指针载荷；限制递归深度，避免错误描述符让预检无限递归。
		constexpr int32 MaxTypeTreeDepth = 16;
		const auto Recurse = [&](const Rureal::Interop::FRsScriptTypeDescriptor* Child)
		{
			if (Depth >= MaxTypeTreeDepth)
			{
				UE_LOG(LogRureal, Error, TEXT("%s: delegate type tree is nested too deeply."), *Context);
				return false;
			}
			return ValidateScriptDelegateTypeTree(Child, Context, Depth + 1);
		};

		switch (static_cast<Rureal::Interop::EScriptTypeKind>(Type->Kind))
		{
		case Rureal::Interop::EScriptTypeKind::Optional:
		case Rureal::Interop::EScriptTypeKind::Array:
		case Rureal::Interop::EScriptTypeKind::Set:
			return Recurse(Type->Inner);
		case Rureal::Interop::EScriptTypeKind::Map:
			return Recurse(Type->Key) && Recurse(Type->Inner);
		default:
			return true;
		}
	}

	/**
	 * 在任何对象创建或嵌套载荷读取之前校验类描述符的借用表、元数据配对和回调配对。
	 * 计数只说明声明长度，不能证明数组实际足够长或指针可读。
	 */
	bool ValidateScriptClassPayloadTables(const Rureal::Interop::FRsScriptClassDescriptor& Descriptor)
	{
		const FString Context = FString::Printf(TEXT("Script class '%s'"),
			Descriptor.ClassName != nullptr ? UTF8_TO_TCHAR(Descriptor.ClassName) : TEXT("<null>"));
		if (!ValidateBorrowedTable(Descriptor.FunctionCount, Descriptor.Functions, Context, TEXT("function table"))
			|| !ValidateBorrowedTable(Descriptor.PropertyCount, Descriptor.Properties, Context, TEXT("property table"))
			|| !ValidateBorrowedTable(Descriptor.ComponentCount, Descriptor.Components, Context, TEXT("component table"))
			|| !ValidateBorrowedTable(Descriptor.InterfaceCount, Descriptor.Interfaces, Context, TEXT("interface table"))
			|| !ValidateScriptMetadataTable(Descriptor.Metadata, Descriptor.MetadataCount, Context))
		{
			return false;
		}
		if ((Descriptor.CreateInstance == nullptr) != (Descriptor.DestroyInstance == nullptr))
		{
			UE_LOG(LogRureal, Error,
				TEXT("%s: create and destroy instance callbacks must be provided together."), *Context);
			return false;
		}

		if ((Descriptor.FeatureFlags & Rureal::Interop::ScriptClassFeatures::DeclaredInstanceState) != 0
			&& Descriptor.CreateInstance == nullptr)
		{
			UE_LOG(LogRureal, Error, TEXT("%s: declaring-class state requires instance callbacks."), *Context);
			return false;
		}
		if ((Descriptor.ClassFlags & ~Rureal::Internal::DescriptorValidation::KnownClassFlags) != 0)
		{
			UE_LOG(LogRureal, Error, TEXT("%s: unknown class flags 0x%x (expected mask 0x%x)."),
				*Context, Descriptor.ClassFlags, Rureal::Internal::DescriptorValidation::KnownClassFlags);
			return false;
		}
		if ((Descriptor.FeatureFlags & ~Rureal::Internal::DescriptorValidation::KnownClassFeatures) != 0)
		{
			UE_LOG(LogRureal, Error, TEXT("%s: unknown class feature flags 0x%llx (expected mask 0x%llx)."),
				*Context, static_cast<unsigned long long>(Descriptor.FeatureFlags),
				static_cast<unsigned long long>(Rureal::Internal::DescriptorValidation::KnownClassFeatures));
			return false;
		}
		if ((Descriptor.FeatureFlags & Rureal::Interop::ScriptClassFeatures::ModuleInfo) != 0
			&& (Descriptor.ModuleName == nullptr || Descriptor.ModuleName[0] == '\0'))
		{
			UE_LOG(LogRureal, Error, TEXT("%s: ModuleInfo feature requires a non-empty ModuleName."), *Context);
			return false;
		}

		constexpr uint32 WithValidationFlag =
			static_cast<uint32>(Rureal::Interop::EScriptFunctionFlags::WithValidation);
		constexpr uint32 ServerFlag = static_cast<uint32>(Rureal::Interop::EScriptFunctionFlags::Server);
		constexpr uint32 ClientFlag = static_cast<uint32>(Rureal::Interop::EScriptFunctionFlags::Client);
		constexpr uint32 MulticastFlag =
			static_cast<uint32>(Rureal::Interop::EScriptFunctionFlags::NetMulticast);
		constexpr uint32 RpcFlagMask = ServerFlag | ClientFlag | MulticastFlag;
		constexpr uint32 ReturnFlag =
			static_cast<uint32>(Rureal::Interop::EScriptParamFlags::Return);
		constexpr uint32 OutFlag = static_cast<uint32>(Rureal::Interop::EScriptParamFlags::Out);
		constexpr uint32 ReferenceFlag =
			static_cast<uint32>(Rureal::Interop::EScriptParamFlags::Reference);
		// Reject incomplete or duplicate function descriptors before the class is created,
		// so a failure never leaves a half-built class or a partially registered binding.
		TSet<FName> FunctionNames;
		for (int32 Index = 0; Index < Descriptor.FunctionCount; ++Index)
		{
			const auto& Function = Descriptor.Functions[Index];
			const FString FunctionName = Function.Name != nullptr ? FString(UTF8_TO_TCHAR(Function.Name)) : FString();
			const FName FunctionKey(*FunctionName);
			const FString FunctionContext = FString::Printf(TEXT("%s function '%s'"), *Context,
				Function.Name != nullptr ? UTF8_TO_TCHAR(Function.Name) : TEXT("<null>"));
			if ((Function.Flags & ~Rureal::Internal::DescriptorValidation::KnownFunctionFlags) != 0)
			{
				UE_LOG(LogRureal, Error, TEXT("%s: unknown function flags 0x%x (expected mask 0x%x)."),
					*FunctionContext, Function.Flags, Rureal::Internal::DescriptorValidation::KnownFunctionFlags);
				return false;
			}
			if (FunctionName.IsEmpty() || FunctionKey.IsNone() || FunctionNames.Contains(FunctionKey)
				|| Function.Invoke == nullptr)
			{
				UE_LOG(LogRureal, Error,
					TEXT("%s: invalid or duplicate function descriptor; a unique name and invoke callback are required."),
					*FunctionContext);
				return false;
			}
			FunctionNames.Add(FunctionKey);

			if (!ValidateBorrowedTable(Function.ParamCount, Function.Params, FunctionContext, TEXT("parameter table"))
				|| !ValidateScriptMetadataTable(Function.Metadata, Function.MetadataCount, FunctionContext))
			{
				return false;
			}
			if (Function.ParamCount < 0 || Function.ParamCount > MAX_uint8)
			{
				UE_LOG(LogRureal, Error, TEXT("%s: invalid parameter table."), *FunctionContext);
				return false;
			}
			if (((Function.Flags & WithValidationFlag) != 0) != (Function.Validate != nullptr))
			{
				UE_LOG(LogRureal, Error,
					TEXT("%s: the validation callback must be present exactly when WithValidation is declared."),
					*FunctionContext);
				return false;
			}

			TSet<FName> ParamNames;
			bool bHasReturn = false;
			for (int32 ParamIndex = 0; ParamIndex < Function.ParamCount; ++ParamIndex)
			{
				const auto& Param = Function.Params[ParamIndex];
				const FString ParamName = Param.Name != nullptr ? FString(UTF8_TO_TCHAR(Param.Name)) : FString();
				const FName ParamKey(*ParamName);
				const bool bReturn = (Param.Flags & ReturnFlag) != 0;
				if (ParamName.IsEmpty() || ParamKey.IsNone() || ParamNames.Contains(ParamKey)
					|| (bReturn && bHasReturn))
				{
					UE_LOG(LogRureal, Error,
						TEXT("%s: invalid or duplicate parameter at index %d."), *FunctionContext, ParamIndex);
					return false;
				}
				ParamNames.Add(ParamKey);
				bHasReturn |= bReturn;
				if ((Function.Flags & RpcFlagMask) != 0 && !bReturn
					&& (Param.Flags & (OutFlag | ReferenceFlag)) != 0)
				{
					UE_LOG(LogRureal, Error,
						TEXT("%s: network RPCs cannot publish mutable or out parameters; use a typed adapter."),
						*FunctionContext);
					return false;
				}
				if (!Rureal::Internal::DescriptorValidation::IsValidParamDirectionFlags(Param.Flags))
				{
					UE_LOG(LogRureal, Error, TEXT("%s: invalid direction flags 0x%x at parameter index %d."),
						*FunctionContext, Param.Flags, ParamIndex);
					return false;
				}
				if ((Rureal::Interop::ScriptTypeRules::TraitsFor(Param.Kind) & Rureal::Interop::ScriptTypeRules::ScriptCall) == 0
					|| (Param.TypeTree != nullptr && Param.TypeTree->Kind != Param.Kind))
				{
					UE_LOG(LogRureal, Error,
						TEXT("%s: unsupported type %u or a mismatched type tree at parameter index %d."),
						*FunctionContext, Param.Kind, ParamIndex);
					return false;
				}

				const FString ParamContext = FString::Printf(TEXT("%s parameter %d"), *FunctionContext, ParamIndex);
				if (!Rureal::Internal::DescriptorValidation::ValidateFlatTypeDescriptor(
					Param.Kind, Param.TypePath, 0, nullptr, 0, nullptr, 0, nullptr, Param.TypeTree,
					ParamContext, TEXT("parameter"), false))
				{
					return false;
				}
				if (!ValidateScriptMetadataTable(Param.Metadata, Param.MetadataCount, ParamContext))
				{
					return false;
				}
			}
			if ((Function.Flags & RpcFlagMask) != 0 && bHasReturn)
			{
				UE_LOG(LogRureal, Error,
					TEXT("%s: network RPCs cannot publish return values; use a typed adapter."),
					*FunctionContext);
				return false;
			}
		}

		TSet<FName> PropertyNames;
		for (int32 Index = 0; Index < Descriptor.PropertyCount; ++Index)
		{
			const auto& Property = Descriptor.Properties[Index];
			const FString PropertyName = Property.Name != nullptr ? FString(UTF8_TO_TCHAR(Property.Name)) : FString();
			const FName PropertyKey(*PropertyName);
			const FString PropertyContext = FString::Printf(TEXT("%s property '%s'"), *Context,
				Property.Name != nullptr ? UTF8_TO_TCHAR(Property.Name) : TEXT("<null>"));
			if (PropertyName.IsEmpty() || PropertyKey.IsNone() || PropertyNames.Contains(PropertyKey))
			{
				UE_LOG(LogRureal, Error, TEXT("%s: invalid or duplicate property at index %d ('%s')."),
					*Context, Index, *PropertyName);
				return false;
			}
			PropertyNames.Add(PropertyKey);
			if ((Property.Flags & ~Rureal::Internal::DescriptorValidation::KnownPropertyFlags) != 0)
			{
				UE_LOG(LogRureal, Error, TEXT("%s: unknown property flags 0x%x (expected mask 0x%x)."),
					*PropertyContext, Property.Flags, Rureal::Internal::DescriptorValidation::KnownPropertyFlags);
				return false;
			}
			if (!ValidateScriptMetadataTable(Property.Metadata, Property.MetadataCount, PropertyContext))
			{
				return false;
			}

			// 委托属性以裸签名名直接查委托注册表；与宏解析器保持相同的拼写预检。
			const bool bDelegateReferenceValid = Property.TypeTree != nullptr
				? ValidateScriptDelegateTypeTree(Property.TypeTree, PropertyContext, 0)
				: ValidateScriptDelegateTypeReference(Property.Kind, Property.TypePath, PropertyContext)
					&& ValidateScriptDelegateTypeReference(Property.InnerKind, Property.InnerTypePath, PropertyContext)
					&& ValidateScriptDelegateTypeReference(Property.KeyKind, Property.KeyTypePath, PropertyContext)
					&& ValidateScriptDelegateTypeReference(Property.ValueKind, Property.ValueTypePath, PropertyContext);
			if (!bDelegateReferenceValid)
			{
				return false;
			}
			if (Rureal::Interop::ScriptTypeRules::TraitsFor(Property.Kind) == 0
				|| (Property.TypeTree != nullptr && Property.TypeTree->Kind != Property.Kind))
			{
				UE_LOG(LogRureal, Error, TEXT("%s: property '%s' has unsupported declared type %u or a mismatched type tree."),
					*Context, *PropertyName, Property.Kind);
				return false;
			}
			if (!Rureal::Internal::DescriptorValidation::ValidateFlatTypeDescriptor(
				Property.Kind, Property.TypePath, Property.InnerKind, Property.InnerTypePath,
				Property.KeyKind, Property.KeyTypePath, Property.ValueKind, Property.ValueTypePath,
				Property.TypeTree, PropertyContext, TEXT("property")))
			{
				return false;
			}
		}

		TSet<FName> ComponentNames;
		for (int32 Index = 0; Index < Descriptor.ComponentCount; ++Index)
		{
			const auto& Component = Descriptor.Components[Index];
			const FString ComponentName = Component.Name != nullptr ? FString(UTF8_TO_TCHAR(Component.Name)) : FString();
			const FName ComponentKey(*ComponentName);
			FText InvalidNameReason;
			if (ComponentName.IsEmpty() || ComponentKey.IsNone() || !ComponentKey.IsValidObjectName(InvalidNameReason)
				|| ComponentNames.Contains(ComponentKey)
				|| (Component.Flags & ~Rureal::Internal::DescriptorValidation::KnownComponentFlags) != 0)
			{
				UE_LOG(LogRureal, Error, TEXT("%s: invalid or duplicate component declaration at index %d ('%s')."),
					*Context, Index, *ComponentName);
				return false;
			}
			ComponentNames.Add(ComponentKey);
			const FString ComponentContext = FString::Printf(TEXT("%s component '%s'"), *Context,
				Component.Name != nullptr ? UTF8_TO_TCHAR(Component.Name) : TEXT("<null>"));
			if (!ValidateScriptMetadataTable(Component.Metadata, Component.MetadataCount, ComponentContext))
			{
				return false;
			}

			// 组件类路径与宏解析器保持相同的注册表引用拼写预检；类解析仍留到编译期。
			if (!IsValidComponentRegistryReference(Component.ClassPath))
			{
				UE_LOG(LogRureal, Error,
					TEXT("%s: invalid component registry reference '%s'; expected a class short name or a /Package/Path.Object class path."),
					*ComponentContext,
					Component.ClassPath != nullptr ? UTF8_TO_TCHAR(Component.ClassPath) : TEXT("<null>"));
				return false;
			}
		}

		TSet<FName> InterfaceNames;
		for (int32 Index = 0; Index < Descriptor.InterfaceCount; ++Index)
		{
			const ANSICHAR* InterfaceReference = Descriptor.Interfaces[Index];
			if (InterfaceReference == nullptr || InterfaceReference[0] == '\0')
			{
				UE_LOG(LogRureal, Error, TEXT("%s: missing interface reference at index %d."), *Context, Index);
				return false;
			}
			const FString InterfaceName(UTF8_TO_TCHAR(InterfaceReference));
			const FName InterfaceKey(*InterfaceName);
			if (InterfaceKey.IsNone() || InterfaceNames.Contains(InterfaceKey))
			{
				UE_LOG(LogRureal, Error, TEXT("%s: unresolved or duplicate interface '%s'."), *Context, *InterfaceName);
				return false;
			}
			InterfaceNames.Add(InterfaceKey);
		}
		return true;
	}

	/** 区分直接 Rust 父类和跨越中间 Blueprint 的另一条构造路径。 */
	UClass* FindScriptClassInBaseChain(UClass* BaseClass)
	{
		for (UClass* It = BaseClass; It != nullptr; It = It->GetSuperClass())
		{
			if (Cast<URsClass>(It) != nullptr)
			{
				return It;
			}
		}
		return nullptr;
	}

	/** 分派可以沿已映射的 PIE 副本查找；登记新声明时，每层都必须是支持独立状态的原类。 */
	bool CanExtendScriptChain(const UClass* BaseClass, const FRsCompiledScriptClass& Parent)
	{
		for (const FRsCompiledScriptClass* Layer = &Parent; Layer != nullptr; Layer = Layer->ParentDeclaration)
		{
			if (Layer->Class != BaseClass || (Layer->FeatureFlags & Rureal::Interop::ScriptClassFeatures::DeclaredInstanceState) == 0
				|| Layer->CreateInstance == nullptr || Layer->DestroyInstance == nullptr)
			{
				return false;
			}
			BaseClass = BaseClass->GetSuperClass();
		}
		return true;
	}

	/** 脚本类名称遵循 UE 的对象家族前缀约定。 */
	bool HasValidScriptClassPrefix(const FString& Name)
	{
		return Name.Len() > 1 && (Name[0] == TEXT('A') || Name[0] == TEXT('U'));
	}

	bool SameTypePath(const ANSICHAR* Left, const ANSICHAR* Right)
	{
		if (Left == nullptr || Right == nullptr)
		{
			return Left == Right;
		}
		return FCStringAnsi::Strcmp(Left, Right) == 0;
	}

	bool SameDeclaredTypeTree(
		const Rureal::Interop::FRsScriptTypeDescriptor* Left,
		const Rureal::Interop::FRsScriptTypeDescriptor* Right,
		int32 Depth = 0)
	{
		if (Left == nullptr || Right == nullptr)
		{
			return Left == Right;
		}
		return Depth < 4
			&& Left->Kind == Right->Kind
			&& SameTypePath(Left->TypePath, Right->TypePath)
			&& SameDeclaredTypeTree(Left->Inner, Right->Inner, Depth + 1)
			&& SameDeclaredTypeTree(Left->Key, Right->Key, Depth + 1);
	}

	/** Accessor signatures must match the property they expose. */
	bool SameAccessorType(
		const Rureal::Interop::FRsScriptParamDescriptor& Param,
		const Rureal::Interop::FRsScriptPropertyDescriptor& Property)
	{
		if (Param.TypeTree != nullptr && Property.TypeTree != nullptr)
		{
			return SameDeclaredTypeTree(Param.TypeTree, Property.TypeTree);
		}
		return Param.Kind == Property.Kind && SameTypePath(Param.TypePath, Property.TypePath);
	}

	void QuarantineFailedScriptClass(UObject* Object);

	/** 释放构建到一半的脚本类，避免注册失败时留下孤儿对象。 */
	void DiscardFailedScriptClass(
		URsClass* NewClass,
		UBlueprint* OwningBlueprint,
		FRsCompiledScriptClass* Compiled,
		bool bReuseExistingClass)
	{
		if (NewClass != nullptr)
		{
			NewClass->UnbindCustomReplication();
			for (TFieldIterator<URsFunction> It(NewClass, EFieldIteratorFlags::ExcludeSuper); It; ++It)
			{
				It->RustBinding = nullptr;
			}
		}

		if (Compiled != nullptr)
		{
			for (FRsRustFunctionBinding* Binding : Compiled->FunctionBindings)
			{
				delete Binding;
			}
			delete Compiled;
		}

		if (NewClass == nullptr || bReuseExistingClass)
		{
			return;
		}

		// 半成品类没有 ClassConstructor，仍留在脚本包中会被全局类遍历（例如
		// WorldPartition）调用 GetDefaultObject 并触发断言。移到 Transient 包隔离。
		QuarantineFailedScriptClass(NewClass);
#if WITH_EDITORONLY_DATA
		if (OwningBlueprint != nullptr && NewClass->ClassGeneratedBy != OwningBlueprint)
		{
			QuarantineFailedScriptClass(OwningBlueprint);
		}
#endif
	}

	/**
	 * 移除失败入口新增脚本类的普通路径/短名可见性，同时保留已被引用的对象。
	 * 不标记垃圾：CDO、Blueprint 或 C++ 仍可能持有这些字段。
	 */
	void QuarantineFailedScriptClass(UObject* Object)
	{
		if (Object == nullptr)
		{
			return;
		}

		const FString OriginalPath = Object->GetPathName();
#if WITH_EDITORONLY_DATA
		UObject* OwningBlueprint = nullptr;
		if (const UClass* Class = Cast<UClass>(Object))
		{
			OwningBlueprint = Class->ClassGeneratedBy;
		}
#endif

		Object->ClearFlags(RF_Public | RF_Standalone);
		Object->SetFlags(RF_Transient);
		Object->RemoveFromRoot();

		UPackage* TransientPackage = GetTransientPackage();
		const FString QuarantineName = MakeUniqueObjectName(
			TransientPackage, Object->GetClass(), FName(TEXT("RurealFailedEntry"))).ToString();
		if (!Object->UObject::Rename(*QuarantineName, TransientPackage,
			REN_DontCreateRedirectors | REN_NonTransactional | REN_DoNotDirty))
		{
			UE_LOG(LogRureal, Error,
				TEXT("Failed to quarantine script class '%s'; UE lookups may still find it."), *OriginalPath);
		}

#if WITH_EDITORONLY_DATA
		if (OwningBlueprint != nullptr)
		{
			OwningBlueprint->ClearFlags(RF_Public | RF_Standalone);
			OwningBlueprint->SetFlags(RF_Transient);
			const FString BlueprintQuarantineName = MakeUniqueObjectName(
				TransientPackage, OwningBlueprint->GetClass(), FName(TEXT("RurealFailedEntry"))).ToString();
			OwningBlueprint->Rename(*BlueprintQuarantineName, TransientPackage,
				REN_DontCreateRedirectors | REN_NonTransactional | REN_DoNotDirty);
		}
#endif
	}

	/** 脚本类从父类继承的类标志。 */
	constexpr EClassFlags ScriptInheritedClassFlags =
		CLASS_DefaultConfig | CLASS_Config | CLASS_Transient | CLASS_Optional
		| CLASS_NotPlaceable | CLASS_PerObjectConfig | CLASS_EditInlineNew
		| CLASS_CollapseCategories | CLASS_Const | CLASS_DefaultToInstanced
		| CLASS_Hidden | CLASS_HideDropDown | CLASS_GlobalUserConfig
		| CLASS_MinimalAPI | CLASS_RequiredAPI | CLASS_Deprecated;

	/** 将描述符中的位掩码转换为引擎类标志。 */
	EClassFlags ToScriptClassFlags(uint32 Flags)
	{
		EClassFlags Result = CLASS_None;
		if ((Flags & static_cast<uint32>(Rureal::Interop::EScriptClassFlags::Abstract)) != 0) { Result |= CLASS_Abstract; }
		if ((Flags & static_cast<uint32>(Rureal::Interop::EScriptClassFlags::DefaultConfig)) != 0) { Result |= CLASS_DefaultConfig; }
		if ((Flags & static_cast<uint32>(Rureal::Interop::EScriptClassFlags::Config)) != 0) { Result |= CLASS_Config; }
		if ((Flags & static_cast<uint32>(Rureal::Interop::EScriptClassFlags::Transient)) != 0) { Result |= CLASS_Transient; }
		if ((Flags & static_cast<uint32>(Rureal::Interop::EScriptClassFlags::Optional)) != 0) { Result |= CLASS_Optional; }
		if ((Flags & static_cast<uint32>(Rureal::Interop::EScriptClassFlags::NotPlaceable)) != 0) { Result |= CLASS_NotPlaceable; }
		if ((Flags & static_cast<uint32>(Rureal::Interop::EScriptClassFlags::PerObjectConfig)) != 0) { Result |= CLASS_PerObjectConfig; }
		if ((Flags & static_cast<uint32>(Rureal::Interop::EScriptClassFlags::EditInlineNew)) != 0) { Result |= CLASS_EditInlineNew; }
		if ((Flags & static_cast<uint32>(Rureal::Interop::EScriptClassFlags::CollapseCategories)) != 0) { Result |= CLASS_CollapseCategories; }
		if ((Flags & static_cast<uint32>(Rureal::Interop::EScriptClassFlags::Const)) != 0) { Result |= CLASS_Const; }
		if ((Flags & static_cast<uint32>(Rureal::Interop::EScriptClassFlags::DefaultToInstanced)) != 0) { Result |= CLASS_DefaultToInstanced; }
		if ((Flags & static_cast<uint32>(Rureal::Interop::EScriptClassFlags::Hidden)) != 0) { Result |= CLASS_Hidden; }
		if ((Flags & static_cast<uint32>(Rureal::Interop::EScriptClassFlags::HideDropDown)) != 0) { Result |= CLASS_HideDropDown; }
		if ((Flags & static_cast<uint32>(Rureal::Interop::EScriptClassFlags::GlobalUserConfig)) != 0) { Result |= CLASS_GlobalUserConfig; }
		if ((Flags & static_cast<uint32>(Rureal::Interop::EScriptClassFlags::Deprecated)) != 0) { Result |= CLASS_Deprecated; }
		if ((Flags & static_cast<uint32>(Rureal::Interop::EScriptClassFlags::MinimalAPI)) != 0) { Result |= CLASS_MinimalAPI; }
		if ((Flags & static_cast<uint32>(Rureal::Interop::EScriptClassFlags::RequiredAPI)) != 0) { Result |= CLASS_RequiredAPI; }

		if ((Flags & static_cast<uint32>(Rureal::Interop::EScriptClassFlags::ConfigDoNotCheckDefaults)) != 0) { Result |= CLASS_ConfigDoNotCheckDefaults; }
		if ((Flags & static_cast<uint32>(Rureal::Interop::EScriptClassFlags::ProjectUserConfig)) != 0) { Result |= CLASS_ProjectUserConfig; }
		if ((Flags & static_cast<uint32>(Rureal::Interop::EScriptClassFlags::NeedsDeferredDependencyLoading)) != 0) { Result |= CLASS_NeedsDeferredDependencyLoading; }
		if ((Flags & static_cast<uint32>(Rureal::Interop::EScriptClassFlags::MatchedSerializers)) != 0) { Result |= CLASS_MatchedSerializers; }
		return Result;
	}

	/** 将描述符中的生命周期条件名称转换为引擎枚举。 */
	TOptional<ELifetimeCondition> ParseLifetimeCondition(const ANSICHAR* Name)
	{
		if (Name == nullptr)
		{
			return {};
		}

		FString Value(UTF8_TO_TCHAR(Name));
		Value.RemoveFromStart(TEXT("COND_"));

		static const TMap<FString, ELifetimeCondition> Conditions = {
			{ TEXT("None"), COND_None },
			{ TEXT("InitialOnly"), COND_InitialOnly },
			{ TEXT("OwnerOnly"), COND_OwnerOnly },
			{ TEXT("SkipOwner"), COND_SkipOwner },
			{ TEXT("SimulatedOnly"), COND_SimulatedOnly },
			{ TEXT("AutonomousOnly"), COND_AutonomousOnly },
			{ TEXT("SimulatedOrPhysics"), COND_SimulatedOrPhysics },
			{ TEXT("InitialOrOwner"), COND_InitialOrOwner },
			{ TEXT("Custom"), COND_Custom },
			{ TEXT("ReplayOrOwner"), COND_ReplayOrOwner },
			{ TEXT("ReplayOnly"), COND_ReplayOnly },
			{ TEXT("SimulatedOnlyNoReplay"), COND_SimulatedOnlyNoReplay },
			{ TEXT("SimulatedOrPhysicsNoReplay"), COND_SimulatedOrPhysicsNoReplay },
			{ TEXT("SkipReplay"), COND_SkipReplay },
			{ TEXT("Dynamic"), COND_Dynamic },
			{ TEXT("Never"), COND_Never },
		};

		if (const ELifetimeCondition* Found = Conditions.Find(Value))
		{
			return *Found;
		}

		return {};
	}

	/** 根据父类与脚本 Tick 函数决定默认 Tick 设置。 */
	void SetupRustTickSettings(
		UObject* DefaultObject,
		UClass* Class,
		const Rureal::Interop::FRsScriptClassDescriptor* Descriptor)
	{
		if (DefaultObject == nullptr || Class == nullptr || Class->GetSuperClass() == nullptr)
		{
			return;
		}

		FTickFunction* TickFunction = nullptr;
		FTickFunction* ParentTickFunction = nullptr;
		if (AActor* Actor = Cast<AActor>(DefaultObject))
		{
			TickFunction = &Actor->PrimaryActorTick;
			ParentTickFunction = &Class->GetSuperClass()->GetDefaultObject<AActor>()->PrimaryActorTick;
		}
		else if (UActorComponent* Component = Cast<UActorComponent>(DefaultObject))
		{
			TickFunction = &Component->PrimaryComponentTick;
			ParentTickFunction = &Class->GetSuperClass()->GetDefaultObject<UActorComponent>()->PrimaryComponentTick;
		}

		if (TickFunction == nullptr || ParentTickFunction == nullptr)
		{
			return;
		}

		TickFunction->bCanEverTick = ParentTickFunction->bCanEverTick;
		TickFunction->bStartWithTickEnabled = ParentTickFunction->bStartWithTickEnabled;
		if (TickFunction->bCanEverTick && TickFunction->bStartWithTickEnabled)
		{
			return;
		}

		bool bHasScriptTick = false;
		if (Descriptor != nullptr && Descriptor->Functions != nullptr)
		{
			const uint32 TickFlag = static_cast<uint32>(Rureal::Interop::EScriptFunctionFlags::Tick);
			for (int32 Index = 0; Index < Descriptor->FunctionCount; ++Index)
			{
				if ((Descriptor->Functions[Index].Flags & TickFlag) != 0)
				{
					bHasScriptTick = true;
					break;
				}
			}
		}

		TickFunction->bCanEverTick = bHasScriptTick;
		TickFunction->bStartWithTickEnabled = bHasScriptTick;
	}
}

void FRurealRuntimeHost::FPendingScriptClass::ReleaseDescriptor()
{
	const FPendingScriptClass Completed = *this;
	*this = {};
	ClearPendingScriptClassOwner(Completed.Descriptor);
	if (Completed.Release != nullptr)
	{
		Completed.Release(Completed.Owner);
	}
}

bool FRurealRuntimeHost::RegisterScriptClass(const Rureal::Interop::FRsScriptClassDescriptor* Descriptor)
{
	return RegisterScriptClassInternal({Descriptor});
}

bool FRurealRuntimeHost::RegisterScriptClassV2(
	const Rureal::Interop::FRsScriptClassDescriptor* Descriptor, void* Owner, void (*Release)(void*))
{
	if (Release == nullptr)
	{
		UE_LOG(LogRureal, Error, TEXT("Script class rejected: missing descriptor release callback."));
		return false;
	}
	return RegisterScriptClassInternal({Descriptor, Owner, Release});
}

bool FRurealRuntimeHost::RegisterScriptClassInternal(FPendingScriptClass Registration)
{
	const auto* Descriptor = Registration.Descriptor;
	if (!IsInGameThread() || bRollingBackEntry || Descriptor == nullptr)
	{
		UE_LOG(LogRureal, Error, TEXT("Script class rejected: invalid thread, rollback in progress, or null descriptor."));
		return false;
	}

	if (bEngineReady)
	{
		// Compilation can publish the class, and Release can also call foreign code.
		// Neither can tear down the runtime while this registration is on the stack.
		TGuardValue<bool> Transition(bLifecycleTransition, true);
		if (!CompileScriptClass(Descriptor))
		{
			return false;
		}
		Registration.ReleaseDescriptor();
		return true;
	}
	if (!ValidateScriptClassDescriptorHeader(Descriptor)
		|| !ValidateScriptClassPayloadTables(*Descriptor)
		|| !ValidateScriptClassPropertyDefaults(*Descriptor, /*bAllowUnresolvedEnum=*/true))
	{
		return false;
	}

	SetPendingScriptClassOwner(Descriptor, GetRsHandleRegistry(this).GetActiveModule());
	PendingScriptClasses.Add(Registration);
	UE_LOG(LogRureal, Log, TEXT("Script class queued until engine init: %s"),
		Descriptor->ClassName != nullptr ? UTF8_TO_TCHAR(Descriptor->ClassName) : TEXT("<null>"));
	return true;
}

void FRurealRuntimeHost::HandlePostEngineInit()
{
	AppendRuntimeStatus(TEXT("post-engine-init"));
	bEngineReady = true;
	if (bLifecycleTransition)
	{
		// Initialize will process the queue after loading the current group of modules.
		return;
	}
	TGuardValue<bool> Transition(bLifecycleTransition, true);
	ProcessPendingScriptClasses();
}

void FRurealRuntimeHost::HandleEngineLoopInitComplete()
{
	AppendRuntimeStatus(TEXT("engine-loop-init-complete"));
	bEngineReady = true;
	if (bLifecycleTransition)
	{
		return;
	}
	TGuardValue<bool> Transition(bLifecycleTransition, true);
	ProcessPendingScriptClasses();
}

TArray<FRurealRuntimeHost::FPendingScriptClass> FRurealRuntimeHost::DetachPendingScriptClasses(int32 FirstIndex)
{
	check(FirstIndex >= 0 && FirstIndex <= PendingScriptClasses.Num());
	if (FirstIndex == 0)
	{
		return MoveTemp(PendingScriptClasses);
	}

	TArray<FPendingScriptClass> Detached;
	const int32 Count = PendingScriptClasses.Num() - FirstIndex;
	if (Count > 0)
	{
		Detached.Append(PendingScriptClasses.GetData() + FirstIndex, Count);
		PendingScriptClasses.SetNum(FirstIndex, EAllowShrinking::No);
	}
	return Detached;
}

void FRurealRuntimeHost::ReleasePendingScriptClasses(TArray<FPendingScriptClass> Pending)
{
	for (FPendingScriptClass& Registration : Pending)
	{
		Registration.ReleaseDescriptor();
	}
}

void FRurealRuntimeHost::DiscardPendingScriptClassesForShutdown()
{
	check(bLifecycleTransition && bRollingBackEntry);
	ReleasePendingScriptClasses(DetachPendingScriptClasses(0));
}

bool FRurealRuntimeHost::ProcessPendingScriptClasses()
{
	check(IsInGameThread() && bEngineReady && EntryReflection == nullptr);
	TGuardValue<bool> Transition(bLifecycleTransition, true);
	TArray<FPendingScriptClass> Pending = DetachPendingScriptClasses(0);
	const int32 InitialCount = Pending.Num();

	FString ModuleList;
	for (const FRsLoadedModule& Module : LoadedModules)
	{
		if (!ModuleList.IsEmpty())
		{
			ModuleList += TEXT(", ");
		}
		ModuleList += Module.Name;
	}
	auto WriteStartupStatus = [this](const FString& Text) { AppendRuntimeStatus(Text); };

	while (!Pending.IsEmpty())
	{
		TArray<FPendingScriptClass> Remaining;
		bool bProgress = false;
		// 不同 DLL 的队列顺序不等于继承顺序。只推迟明确在本批中的父类，避免
		// 误解析为旧的热重载残留类；无进展时仍由下面的失败路径归还所有权。
		TSet<FName> PendingBases;
		const FString PackagePrefix = GetScriptPackage()->GetName() + TEXT(".");
		for (const FPendingScriptClass& Registration : Pending)
		{
			if (ValidateScriptClassDescriptorHeader(Registration.Descriptor, false) && Registration.Descriptor->ClassName != nullptr)
			{
				const FString Name(UTF8_TO_TCHAR(Registration.Descriptor->ClassName));
				PendingBases.Add(FName(*Name));
				PendingBases.Add(FName(*(Name + TEXT("_C"))));
				PendingBases.Add(FName(*(PackagePrefix + Name)));
				PendingBases.Add(FName(*(PackagePrefix + Name + TEXT("_C"))));
			}
		}
		for (FPendingScriptClass& Registration : Pending)
		{
			const ANSICHAR* Base = ValidateScriptClassDescriptorHeader(Registration.Descriptor, false)
				? Registration.Descriptor->BaseClassPath : nullptr;
			const bool bPendingBase = Base != nullptr && PendingBases.Contains(FName(UTF8_TO_TCHAR(Base)));
			if (!bPendingBase && CompileScriptClass(Registration.Descriptor))
			{
				bProgress = true;
				Registration.ReleaseDescriptor();
			}
			else
			{
				Remaining.Add(Registration);
				Registration = {};
			}
		}

		if (!bProgress)
		{
			UE_LOG(LogRureal, Error, TEXT("Failed to register %d script class(es) after dependency resolution."), Remaining.Num());
			FString Failures;
			for (const FPendingScriptClass& Registration : Remaining)
			{
				const auto* Descriptor = Registration.Descriptor;
				if (!ValidateScriptClassDescriptorHeader(Descriptor, /*bLogMismatch=*/false) || Descriptor->ClassName == nullptr)
				{
					continue;
				}
				if (!Failures.IsEmpty())
				{
					Failures += TEXT(", ");
				}
				Failures += UTF8_TO_TCHAR(Descriptor->ClassName);
			}
			WriteStartupStatus(FString::Printf(
				TEXT("script classes: pending=%d failed=%d modules=%d [%s] failures=[%s]"),
				InitialCount, Remaining.Num(), LoadedModules.Num(), *ModuleList, *Failures));
			ReleasePendingScriptClasses(MoveTemp(Remaining));
			return false;
		}

		Pending = MoveTemp(Remaining);
	}

	WriteStartupStatus(FString::Printf(
		TEXT("script classes: pending=%d failed=0 modules=%d [%s]"),
		InitialCount, LoadedModules.Num(), *ModuleList));
	return true;
}

bool FRurealRuntimeHost::CompileScriptClass(const Rureal::Interop::FRsScriptClassDescriptor* Descriptor)
{
	if (!ValidateScriptClassDescriptorHeader(Descriptor)
		|| !ValidateScriptClassPayloadTables(*Descriptor)
		|| !ValidateScriptClassPropertyDefaults(*Descriptor, /*bAllowUnresolvedEnum=*/false))
	{
		return false;
	}

	const FString ClassName = Descriptor->ClassName != nullptr ? FString(UTF8_TO_TCHAR(Descriptor->ClassName)) : FString();
	const FString BasePath = Descriptor->BaseClassPath != nullptr ? FString(UTF8_TO_TCHAR(Descriptor->BaseClassPath)) : FString();
	if (ClassName.IsEmpty() || BasePath.IsEmpty())
	{
		UE_LOG(LogRureal, Error, TEXT("Script class rejected: empty name or base path."));
		return false;
	}

	Rureal::Script::ResetScriptPropertyCache();

	if (!HasValidScriptClassPrefix(ClassName))
	{
		UE_LOG(LogRureal, Error, TEXT("Script class rejected: '%s' must start with 'A' or 'U'."), *ClassName);
		return false;
	}

	if (FindScriptClass(FName(*ClassName)) != nullptr)
	{
		UE_LOG(LogRureal, Error, TEXT("Script class rejected: duplicate registration for '%s'."), *ClassName);
		return false;
	}
	const FString ClassCanonicalPath = FString::Printf(TEXT("/Script/RurealGenerated.%s_C"), *ClassName);
	{
		FRsTypeHandle ExistingHandle;
		if (GetRsHandleRegistry(this).FindTypeByPath(ClassCanonicalPath, ExistingHandle))
		{
			UE_LOG(LogRureal, Error, TEXT("Script class rejected: duplicate canonical type path '%s' conflicts with '%s' (module '%s')."),
				*ClassCanonicalPath, *ExistingHandle.ShortName, *ExistingHandle.ModuleName);
			return false;
		}
	}

	constexpr TCHAR GeneratedPrefix[] = TEXT("/Script/RurealGenerated.");
	const bool bGeneratedPath = BasePath.StartsWith(GeneratedPrefix, ESearchCase::IgnoreCase);
	UClass* BaseClass = nullptr;
	if (bGeneratedPath)
	{
		// Published script classes are host-owned; their object path is the canonical
		// identity even when the linker has not indexed the generated package yet.
		for (const auto& Pair : ScriptClasses)
		{
			if (IsValid(Pair.Value) && Pair.Value->GetPathName().Equals(BasePath, ESearchCase::IgnoreCase))
			{
				BaseClass = Pair.Value;
				break;
			}
		}
	}
	// 与待登记队列接受的短名一致，避免全局短名查找先命中同名副本。
	const bool bShortName = !BasePath.Contains(TEXT("/")) && !BasePath.Contains(TEXT("."));
	if (BaseClass == nullptr && (bGeneratedPath || bShortName))
	{
		const FString Name = bGeneratedPath ? BasePath.RightChop(UE_ARRAY_COUNT(GeneratedPrefix) - 1) : BasePath;
		FString ScriptName = Name;
		if (ScriptName.RemoveFromEnd(TEXT("_C")))
		{
			BaseClass = FindScriptClass(FName(*ScriptName));
		}
		if (BaseClass == nullptr)
		{
			BaseClass = FindScriptClass(FName(*Name));
		}
	}
	if (BaseClass == nullptr && !bGeneratedPath)
	{
		BaseClass = Rureal::Internal::ResolveClassPath(Descriptor->BaseClassPath);
	}
	if (!IsValid(BaseClass) || BaseClass->HasAnyClassFlags(CLASS_NewerVersionExists | CLASS_Interface))
	{
		UE_LOG(LogRureal, Error, TEXT("Script class '%s': base class not found: %s"), *ClassName, *BasePath);
		return false;
	}

	// 旧 DLL 的 insert/remove 只认识 ObjectId。任一端未声明分层契约，就不能
	// 安全地复用旧回调；也不允许用 REINST/PIE 副本或同名短路径冒充已注册父类。
	constexpr uint64 DeclaredState = Rureal::Interop::ScriptClassFeatures::DeclaredInstanceState;
	FRsCompiledScriptClass* ParentDeclaration = nullptr;
	if (const UClass* ScriptAncestor = FindScriptClassInBaseChain(BaseClass))
	{
		if (ScriptAncestor != BaseClass)
		{
			UE_LOG(LogRureal, Error,
				TEXT("Script class '%s': deriving from script class '%s' found through base '%s' requires a direct script base."),
				*ClassName, *ScriptAncestor->GetName(), *BaseClass->GetName());
			return false;
		}

		ParentDeclaration = ResolveScriptDeclarationChain(BaseClass);
		const FString CanonicalPath = BaseClass->GetPathName();
		const bool bExactBase = BasePath.Equals(CanonicalPath, ESearchCase::IgnoreCase)
			|| BasePath.Equals(BaseClass->GetName(), ESearchCase::IgnoreCase)
			|| (BasePath + TEXT("_C")).Equals(CanonicalPath, ESearchCase::IgnoreCase)
			|| (BasePath + TEXT("_C")).Equals(BaseClass->GetName(), ESearchCase::IgnoreCase);
		if (!bExactBase || ParentDeclaration == nullptr || !CanExtendScriptChain(BaseClass, *ParentDeclaration)
			|| ParentDeclaration->Class->GetScriptClassName() == FName(*ClassName)
			|| (Descriptor->FeatureFlags & DeclaredState) == 0)
		{
			UE_LOG(LogRureal, Error,
				TEXT("Script class '%s': deriving from script class '%s' requires the canonical registered parent and declaring-class lifecycle callbacks on both classes; rebuild and restage both modules."),
				*ClassName, *ScriptAncestor->GetName());
			return false;
		}
	}

	// 运行时脚本类型位于稳定的编译期内置包中。这使已保存的蓝图子类在编辑器
	// 重启后仍可解析，同时不会创建 Content Browser 能够保存的资产。
	UPackage* ScriptPackage = GetScriptPackage();

	const FName ClassFName(*ClassName);
	const FName ClassObjectFName(*FString::Printf(TEXT("%s_C"), *ClassName));
	URsClass* ExistingClass = FindObject<URsClass>(ScriptPackage, *ClassObjectFName.ToString());
	URsClass* NewClass = NewObject<URsClass>(ScriptPackage, URsClass::StaticClass(), ClassObjectFName, RF_Public);
	const bool bRebuildingExistingClass = ExistingClass != nullptr && ExistingClass == NewClass;
	if (bRebuildingExistingClass)
	{
		// NewObject 会复用同一地址上的对象；重建属性、函数与 CDO 之前，
		// 先清理被恢复的类状态。
		NewClass->PurgeClass(true);
		NewClass->MarkDirty(ERsClassDirtyFlags::Structural | ERsClassDirtyFlags::Constructor);
	}
	NewClass->SetScriptClassName(ClassFName);
	NewClass->SetSuperStruct(BaseClass);
	NewClass->ClassFlags = BaseClass->ClassFlags & ScriptInheritedClassFlags;
	NewClass->ClassFlags &= ~(CLASS_Abstract | CLASS_Deprecated);
	NewClass->ClassFlags |= ToScriptClassFlags(Descriptor->ClassFlags);
	NewClass->ClassCastFlags = BaseClass->ClassCastFlags;
	NewClass->ClassWithin = BaseClass->ClassWithin;
	NewClass->ClassConfigName = BaseClass->ClassConfigName;
	if (Descriptor->ConfigName != nullptr)
	{
		NewClass->ClassConfigName = FName(UTF8_TO_TCHAR(Descriptor->ConfigName));
	}

	UBlueprint* OwningBlueprint = nullptr;
#if WITH_EDITORONLY_DATA
	OwningBlueprint = NewObject<URsBlueprint>(ScriptPackage, ClassFName, RF_Public | RF_LoadCompleted);
	OwningBlueprint->GeneratedClass = NewClass;
	OwningBlueprint->SkeletonGeneratedClass = NewClass;
	OwningBlueprint->ParentClass = BaseClass;
	OwningBlueprint->BlueprintType = BPTYPE_Normal;
	OwningBlueprint->Status = BS_UpToDate;
	OwningBlueprint->bLegacyNeedToPurgeSkelRefs = false;
	OwningBlueprint->bIsRegeneratingOnLoad = false;
	OwningBlueprint->bRecompileOnLoad = false;
	OwningBlueprint->SimpleConstructionScript = nullptr;
	OwningBlueprint->ComponentClassOverrides.Reset();
	OwningBlueprint->BlueprintDisplayName = ClassName;
	NewClass->ClassGeneratedBy = OwningBlueprint;
#endif

	const FString MemberCategory = FString::Printf(TEXT("Rureal|%s"), *ClassName);
	ApplyScriptTypeMetadata(
		NewClass,
		ClassName,
		TEXT("Rureal"),
		FString::Printf(TEXT("Rust script class '%s'."), *ClassName),
		true);
	ApplyScriptMetadata(NewClass, Descriptor->Metadata, Descriptor->MetadataCount);
#if WITH_EDITORONLY_DATA
	if (BaseClass->IsChildOf(URurealAsyncActionBase::StaticClass())
		|| BaseClass->IsChildOf(URurealCancellableAsyncAction::StaticClass()))
	{
		NewClass->SetMetaData(TEXT("HasDedicatedAsyncNode"), TEXT("true"));
	}
#endif

	FRsCompiledScriptClass* Compiled = new FRsCompiledScriptClass();
	Compiled->Class = NewClass;
	Compiled->ParentDeclaration = ParentDeclaration;
	Compiled->CreateInstance = Descriptor->CreateInstance;
	Compiled->DestroyInstance = Descriptor->DestroyInstance;
	Compiled->ModuleName = Descriptor->ModuleName != nullptr ? FString(UTF8_TO_TCHAR(Descriptor->ModuleName)) : FString();
	Compiled->ModuleVersion = Descriptor->ModuleVersion != nullptr ? FString(UTF8_TO_TCHAR(Descriptor->ModuleVersion)) : FString();
	Compiled->FeatureFlags = Descriptor->FeatureFlags;

	// 此后的任何失败都必须释放构建了一半的类及其持有的绑定；
	// 这样重试时能从干净的包状态开始。
	auto Fail = [&](const TCHAR* Reason) -> bool
	{
		UE_LOG(LogRureal, Error, TEXT("Script class '%s': %s"), *ClassName, Reason);
		DiscardFailedScriptClass(NewClass, OwningBlueprint, Compiled, bRebuildingExistingClass);
		return false;
	};

	const int32 FunctionCount = Descriptor->FunctionCount;
	if (FunctionCount < 0 || (FunctionCount > 0 && Descriptor->Functions == nullptr))
	{
		return Fail(TEXT("invalid function table."));
	}

	const uint32 TickFlag = static_cast<uint32>(Rureal::Interop::EScriptFunctionFlags::Tick);
	const uint32 EventFlag = static_cast<uint32>(Rureal::Interop::EScriptFunctionFlags::Event);
	const uint32 PureFlag = static_cast<uint32>(Rureal::Interop::EScriptFunctionFlags::BlueprintPure);
	const uint32 ServerFlag = static_cast<uint32>(Rureal::Interop::EScriptFunctionFlags::Server);
	const uint32 ClientFlag = static_cast<uint32>(Rureal::Interop::EScriptFunctionFlags::Client);
	const uint32 MulticastFlag = static_cast<uint32>(Rureal::Interop::EScriptFunctionFlags::NetMulticast);
	const uint32 ReliableFlag = static_cast<uint32>(Rureal::Interop::EScriptFunctionFlags::Reliable);
	const uint32 OutFlag = static_cast<uint32>(Rureal::Interop::EScriptParamFlags::Out);
	const uint32 ReturnFlag = static_cast<uint32>(Rureal::Interop::EScriptParamFlags::Return);
	const uint32 ReferenceFlag = static_cast<uint32>(Rureal::Interop::EScriptParamFlags::Reference);
	const uint32 ConstFlag = static_cast<uint32>(Rureal::Interop::EScriptParamFlags::Const);
	const uint32 InternalFunctionFlag = static_cast<uint32>(Rureal::Interop::EScriptFunctionFlags::BlueprintInternalUseOnly);
	const uint32 ExecFlag = static_cast<uint32>(Rureal::Interop::EScriptFunctionFlags::Exec);
	const uint32 AuthorityOnlyFlag = static_cast<uint32>(Rureal::Interop::EScriptFunctionFlags::BlueprintAuthorityOnly);
	const uint32 CosmeticFlag = static_cast<uint32>(Rureal::Interop::EScriptFunctionFlags::BlueprintCosmetic);
	const uint32 CallInEditorFlag = static_cast<uint32>(Rureal::Interop::EScriptFunctionFlags::CallInEditor);
	const uint32 WithValidationFlag = static_cast<uint32>(Rureal::Interop::EScriptFunctionFlags::WithValidation);
	const uint32 StaticFlag = static_cast<uint32>(Rureal::Interop::EScriptFunctionFlags::Static);

	TSet<FName> FunctionNames;
	TMap<FName, const Rureal::Interop::FRsScriptFunctionDescriptor*> RegisteredFunctions;
	for (int32 Index = 0; Index < FunctionCount; ++Index)
	{
		const Rureal::Interop::FRsScriptFunctionDescriptor& FunctionDescriptor = Descriptor->Functions[Index];
		const FString FunctionName = FunctionDescriptor.Name != nullptr ? FString(UTF8_TO_TCHAR(FunctionDescriptor.Name)) : FString();
		const int32 DescriptorParamCount = FunctionDescriptor.ParamCount;
		const FName FunctionKey(*FunctionName);
		if (FunctionKey.IsNone() || FunctionNames.Contains(FunctionKey) || FunctionDescriptor.Invoke == nullptr)
		{
			return Fail(*FString::Printf(TEXT("invalid or duplicate function '%s'."), *FunctionName));
		}
		FunctionNames.Add(FunctionKey);
		if ((FunctionDescriptor.Flags & WithValidationFlag) != 0
			&& (FunctionDescriptor.Validate == nullptr || (FunctionDescriptor.Flags & (ServerFlag | ClientFlag | MulticastFlag)) == 0))
		{
			return Fail(*FString::Printf(TEXT("function '%s' declared WithValidation without a validation hook or RPC mode."), *FunctionName));
		}
		if (DescriptorParamCount < 0 || DescriptorParamCount > MAX_uint8
			|| (DescriptorParamCount > 0 && FunctionDescriptor.Params == nullptr))
		{
			return Fail(*FString::Printf(TEXT("function '%s' has an invalid parameter table."), *FunctionName));
		}

		TSet<FName> ParamNames;
		bool bHasReturn = false;
		for (int32 ParamIndex = 0; ParamIndex < DescriptorParamCount; ++ParamIndex)
		{
			const auto& Param = FunctionDescriptor.Params[ParamIndex];
			const FName Name = Param.Name != nullptr ? FName(UTF8_TO_TCHAR(Param.Name)) : NAME_None;
			const bool bReturn = (Param.Flags & ReturnFlag) != 0;
			if (Name.IsNone() || ParamNames.Contains(Name) || (bReturn && bHasReturn))
			{
				return Fail(*FString::Printf(TEXT("function '%s' has an invalid or duplicate parameter at index %d."), *FunctionName, ParamIndex));
			}
			ParamNames.Add(Name);
			bHasReturn |= bReturn;
			if ((Rureal::Interop::ScriptTypeRules::TraitsFor(Param.Kind) & Rureal::Interop::ScriptTypeRules::ScriptCall) == 0
				|| (Param.TypeTree != nullptr && Param.TypeTree->Kind != Param.Kind))
			{
				return Fail(*FString::Printf(TEXT("function '%s' has unsupported type %u or a mismatched type tree at index %d."),
					*FunctionName, Param.Kind, ParamIndex));
			}
		}

		// UE 分开查找属性和函数，跨种类同名也会遮蔽继承的反射成员。
		if (ParentDeclaration != nullptr && FindFProperty<FProperty>(BaseClass, FunctionKey) != nullptr)
		{
			return Fail(*FString::Printf(TEXT("function '%s' shadows an inherited property."), *FunctionName));
		}

		// Blueprint subclasses set an override function's SuperStruct to this function when the
		// event is implemented, so it must remain importable (RF_Transient objects are skipped
		// by the package harvester and fail the super-struct mapping assertion on save).
		URsFunction* NewFunction = NewObject<URsFunction>(NewClass, URsFunction::StaticClass(), FName(*FunctionName), RF_Public);

		const bool bIsEvent = (FunctionDescriptor.Flags & (EventFlag | TickFlag)) != 0;
		const bool bIsPure = (FunctionDescriptor.Flags & PureFlag) != 0;

		// 不能让普通同名方法遮住父类事件，或把本地父函数重解释为 RPC。
		UFunction* ParentFunction = (bIsEvent || ParentDeclaration != nullptr)
			? BaseClass->FindFunctionByName(FunctionKey) : nullptr;
		constexpr EFunctionFlags NetworkFlags = FUNC_Net | FUNC_NetServer | FUNC_NetClient | FUNC_NetMulticast
			| FUNC_NetReliable | FUNC_NetValidate | FUNC_NetRequest | FUNC_NetResponse;
		if (ParentFunction != nullptr
			&& (!bIsEvent || !IsValid(ParentFunction) || ParentFunction->HasAnyFunctionFlags(NetworkFlags)
				|| (FunctionDescriptor.Flags & (ServerFlag | ClientFlag | MulticastFlag | ReliableFlag | WithValidationFlag)) != 0))
		{
			return Fail(*FString::Printf(TEXT("function '%s' cannot shadow an inherited function or override an RPC."), *FunctionName));
		}
		TArray<FProperty*> Parameters;
		FProperty* ExpectedReturnProperty = nullptr;
		auto ReleaseParameters = [&Parameters]()
		{
			for (FProperty* Property : Parameters)
			{
				delete Property;
			}
		};
		if (ParentFunction != nullptr)
		{
			// 同名接口消息不等于基类链上的声明，不能用它建立 Super 关系。
			const UClass* Owner = ParentFunction->GetOwnerClass();
			if (!IsValid(Owner) || !BaseClass->IsChildOf(Owner)
				|| Owner->FindFunctionByName(FunctionKey, EIncludeSuperFlag::ExcludeSuper) != ParentFunction
				|| ParentFunction->HasAnyFunctionFlags(FUNC_Static | FUNC_Final | FUNC_Private | FUNC_Delegate | FUNC_MulticastDelegate)
				|| !ParentFunction->HasAnyFunctionFlags(FUNC_BlueprintEvent)
				|| (FunctionDescriptor.Flags & StaticFlag) != 0)
			{
				return Fail(*FString::Printf(TEXT("function '%s' cannot override '%s'."), *FunctionName, *ParentFunction->GetPathName()));
			}
			// 父方法本身也可能是重写。重实例化后不能沿用跳过最近声明的旧 Super。
			if (Cast<URsFunction>(ParentFunction) != nullptr)
			{
				const UClass* OwnerBase = Owner->GetSuperClass();
				if (!IsValid(OwnerBase) || ParentFunction->GetSuperFunction() != OwnerBase->FindFunctionByName(FunctionKey))
				{
					return Fail(*FString::Printf(TEXT("override '%s' has an invalid parent Super link."), *FunctionName));
				}
			}
			// 与引擎 Blueprint 编译器一致继承父函数元数据（例如 BeginPlay 的 DisplayName），
			// 脚本显式声明的元数据随后覆盖。
#if WITH_METADATA
			FMetaData::CopyMetadata(ParentFunction, NewFunction);
#endif
			constexpr EFunctionFlags InheritFlags = FUNC_FuncInherit | FUNC_Public | FUNC_Protected | FUNC_Private | FUNC_BlueprintPure | FUNC_BlueprintEvent | FUNC_Event | FUNC_HasOutParms;
			NewFunction->FunctionFlags = ParentFunction->FunctionFlags & InheritFlags;
			NewFunction->SetSuperStruct(ParentFunction);

			// Overrides are matched against the parent's reflected parameter slots by
			// position. Rust-side names are deliberately ignored: the clones below keep
			// the parent's reflected names, offsets, directions and return slot.
			const bool bParentHasReturn = ParentFunction->GetReturnProperty() != nullptr;
			int32 ParamIndex = 0;
			for (TFieldIterator<FProperty> It(ParentFunction, EFieldIteratorFlags::ExcludeSuper); It; ++It)
			{
				if (!It->HasAnyPropertyFlags(CPF_Parm))
				{
					continue;
				}
				if (ParamIndex >= DescriptorParamCount)
				{
					ReleaseParameters();
					return Fail(*FString::Printf(TEXT("override '%s' is missing parent parameter '%s'."), *FunctionName, *It->GetName()));
				}

				const auto& Param = FunctionDescriptor.Params[ParamIndex];
				// Resolve the declared type with the parent slot's reflected name so the
				// check cannot depend on the Rust-side parameter name.
				TUniquePtr<FProperty> Declared(Param.TypeTree != nullptr
					? CreateScriptPropertyFromType(NewFunction, It->GetFName(), Param.TypeTree)
					: CreateScriptProperty(NewFunction, It->GetFName(), Param.Kind, Param.TypePath));
				const bool bReturn = It->HasAnyPropertyFlags(CPF_ReturnParm);
				const bool bConst = It->HasAnyPropertyFlags(CPF_ConstParm);
				const bool bOut = !bReturn && !bConst && It->HasAnyPropertyFlags(CPF_OutParm);
				const bool bRef = bOut && It->HasAnyPropertyFlags(CPF_ReferenceParm);
				const FBoolProperty* Bool = CastField<FBoolProperty>(*It);
				const bool bDeclaredReturn = (Param.Flags & ReturnFlag) != 0;
				if (!Declared || !It->SameType(Declared.Get()) || It->ArrayDim != 1
					|| (Bool != nullptr && !Bool->IsNativeBool())
					|| bReturn != bDeclaredReturn
					|| bConst != ((Param.Flags & ConstFlag) != 0)
					|| bOut != ((Param.Flags & OutFlag) != 0)
					|| bRef != ((Param.Flags & ReferenceFlag) != 0))
				{
					ReleaseParameters();
					return Fail(*FString::Printf(
						TEXT("override '%s' parameter slot %d does not match parent slot '%s' (%s); type and direction (return=%d out=%d ref=%d const=%d) must match by position."),
						*FunctionName, ParamIndex, *It->GetName(), *It->GetCPPType(),
						bReturn ? 1 : 0, bOut ? 1 : 0, bRef ? 1 : 0, bConst ? 1 : 0));
				}

				FProperty* Clone = CastField<FProperty>(FField::Duplicate(*It, NewFunction, It->GetFName()));
				if (Clone == nullptr)
				{
					ReleaseParameters();
					return Fail(*FString::Printf(TEXT("cannot clone parent slot '%s' of override '%s'."), *It->GetName(), *FunctionName));
				}

				Clone->PropertyFlags |= CPF_BlueprintVisible | CPF_BlueprintReadOnly;
				Clone->Next = nullptr;
				if (bReturn)
				{
					ExpectedReturnProperty = Clone;
				}
				Parameters.Add(Clone);
				++ParamIndex;
			}
			if (ParamIndex != DescriptorParamCount)
			{
				ReleaseParameters();
				return Fail(*FString::Printf(TEXT("override '%s' declares more parameters than its parent."), *FunctionName));
			}
			if (bHasReturn != bParentHasReturn)
			{
				ReleaseParameters();
				return Fail(*FString::Printf(
					TEXT("override '%s' return slot does not match its parent (descriptor=%s, parent=%s)."),
					*FunctionName,
					bHasReturn ? TEXT("return") : TEXT("no return"),
					bParentHasReturn ? TEXT("return") : TEXT("no return")));
			}

			// AddCppProperty prepends; preserve the reflected declaration order.
			for (int32 ParameterIndex = Parameters.Num() - 1; ParameterIndex >= 0; --ParameterIndex)
			{
				NewFunction->AddCppProperty(Parameters[ParameterIndex]);
			}
		}
		else
		{
			NewFunction->FunctionFlags = FUNC_Public | FUNC_BlueprintCallable;
			bool bHasOutParams = false;
			for (int32 ParamIndex = 0; ParamIndex < DescriptorParamCount; ++ParamIndex)
			{
				const Rureal::Interop::FRsScriptParamDescriptor& ParamDescriptor = FunctionDescriptor.Params[ParamIndex];
				const FString ParamName = ParamDescriptor.Name != nullptr ? FString(UTF8_TO_TCHAR(ParamDescriptor.Name)) : FString();
				if (ParamName.IsEmpty())
				{
					continue;
				}

				FProperty* ParamProperty = ParamDescriptor.TypeTree != nullptr
					? CreateScriptPropertyFromType(NewFunction, FName(*ParamName), ParamDescriptor.TypeTree)
					: CreateScriptProperty(NewFunction, FName(*ParamName), ParamDescriptor.Kind, ParamDescriptor.TypePath);
				if (ParamProperty == nullptr)
				{
					ReleaseParameters();
					return Fail(*FString::Printf(TEXT("function '%s' parameter '%s' has unsupported type %u."), *FunctionName, *ParamName, ParamDescriptor.Kind));
				}

				ParamProperty->PropertyFlags |= CPF_Parm;
				if ((ParamDescriptor.Flags & ConstFlag) != 0)
				{
					ParamProperty->PropertyFlags |= CPF_ConstParm;
				}
				ApplyScriptMetadata(ParamProperty, ParamDescriptor.Metadata, ParamDescriptor.MetadataCount);
				if ((ParamDescriptor.Flags & ReturnFlag) != 0)
				{
					ParamProperty->PropertyFlags |= CPF_OutParm | CPF_ReturnParm;
					bHasOutParams = true;
				}
				else if ((ParamDescriptor.Flags & OutFlag) != 0)
				{
					ParamProperty->PropertyFlags |= CPF_OutParm;
					if ((ParamDescriptor.Flags & ReferenceFlag) != 0)
					{
						ParamProperty->PropertyFlags |= CPF_ReferenceParm;
					}
					bHasOutParams = true;
				}

				Parameters.Add(ParamProperty);
			}

			for (int32 ParameterIndex = Parameters.Num() - 1; ParameterIndex >= 0; --ParameterIndex)
			{
				NewFunction->AddCppProperty(Parameters[ParameterIndex]);
			}

			if (bHasOutParams)
			{
				NewFunction->FunctionFlags |= FUNC_HasOutParms;
			}
		}

		ApplyScriptTypeMetadata(
			NewFunction,
			FString(),
			MemberCategory,
			FString::Printf(TEXT("Rust function '%s' on '%s'."), *FunctionName, *ClassName),
			false);
		ApplyScriptMetadata(NewFunction, FunctionDescriptor.Metadata, FunctionDescriptor.MetadataCount);
#if WITH_EDITORONLY_DATA
		if ((FunctionDescriptor.Flags & InternalFunctionFlag) != 0)
		{
			NewFunction->SetMetaData(TEXT("BlueprintInternalUseOnly"), TEXT("true"));
		}
#endif

		const uint32 ImplementableEventFlag = static_cast<uint32>(Rureal::Interop::EScriptFunctionFlags::BlueprintImplementableEvent);
		const bool bImplementableEvent = (FunctionDescriptor.Flags & ImplementableEventFlag) != 0;
		if (!bImplementableEvent)
		{
			NewFunction->FunctionFlags |= FUNC_Native;
		}
		if ((FunctionDescriptor.Flags & StaticFlag) != 0)
		{
			NewFunction->FunctionFlags |= FUNC_Static;
		}
		if (bIsEvent)
		{
			NewFunction->FunctionFlags |= FUNC_BlueprintEvent;
			if (ParentFunction == nullptr)
			{
				NewFunction->FunctionFlags |= FUNC_Event;
			}
		}
		if (bIsPure)
		{
			NewFunction->FunctionFlags |= FUNC_BlueprintPure | FUNC_BlueprintCallable;
		}

		const uint32 RpcFlags = FunctionDescriptor.Flags & (ServerFlag | ClientFlag | MulticastFlag);
		if (RpcFlags != 0)
		{
			NewFunction->FunctionFlags |= FUNC_Net;
			if (RpcFlags & ServerFlag) { NewFunction->FunctionFlags |= FUNC_NetServer; }
			if (RpcFlags & ClientFlag) { NewFunction->FunctionFlags |= FUNC_NetClient; }
			if (RpcFlags & MulticastFlag) { NewFunction->FunctionFlags |= FUNC_NetMulticast; }
		}
		if ((FunctionDescriptor.Flags & ReliableFlag) != 0)
		{
			NewFunction->FunctionFlags |= FUNC_NetReliable;
		}
		if ((FunctionDescriptor.Flags & ExecFlag) != 0)
		{
			NewFunction->FunctionFlags |= FUNC_Exec;
		}
		if ((FunctionDescriptor.Flags & AuthorityOnlyFlag) != 0)
		{
			NewFunction->FunctionFlags |= FUNC_BlueprintAuthorityOnly;
		}
		if ((FunctionDescriptor.Flags & CosmeticFlag) != 0)
		{
			NewFunction->FunctionFlags |= FUNC_BlueprintCosmetic;
		}
		if ((FunctionDescriptor.Flags & CallInEditorFlag) != 0)
		{
			#if WITH_EDITORONLY_DATA
			NewFunction->SetMetaData(TEXT("CallInEditor"), TEXT("true"));
			#endif
		}
		if ((FunctionDescriptor.Flags & WithValidationFlag) != 0)
		{
			NewFunction->FunctionFlags |= FUNC_NetValidate;
		}

		NewFunction->RustBinding = new FRsRustFunctionBinding();
		NewFunction->RustBinding->FunctionName = FName(*FunctionName);
		NewFunction->RustBinding->Invoke = FunctionDescriptor.Invoke;
		NewFunction->RustBinding->Validate = FunctionDescriptor.Validate;
		Compiled->FunctionBindings.Add(NewFunction->RustBinding);

		NewFunction->Next = NewClass->Children;
		NewClass->Children = NewFunction;
		NewFunction->StaticLink(true);
		// 链接后的布局才是 ProcessEvent 真正使用的帧。穿过未重写事件的脚本层时，
		// 实际声明也可能是原生 UFunction，仍须核对偏移、方向和 Super 身份。
		if (ParentFunction != nullptr
			&& (NewFunction->GetSuperFunction() != ParentFunction
				|| !URsFunction::MatchesReflectedSignature(ParentFunction, NewFunction)))
		{
			return Fail(*FString::Printf(TEXT("override '%s' does not preserve the declaring script frame."), *FunctionName));
		}
		if (NewFunction->NumParms != DescriptorParamCount
			|| bHasReturn != (NewFunction->GetReturnProperty() != nullptr)
			|| (ExpectedReturnProperty != nullptr && NewFunction->GetReturnProperty() != ExpectedReturnProperty))
		{
			return Fail(*FString::Printf(TEXT("function '%s' has an inconsistent reflected parameter count or return slot."), *FunctionName));
		}

		#if UE_BLUEPRINT_EVENTGRAPH_FASTCALLS
		// 脚本函数没有事件图；蓝图编译器可能把同名桩接到事件图快路，
		// 使 ProcessEvent 把返回槽指向栈上临时量。清除后始终走本函数的跳板。
		NewFunction->EventGraphFunction = nullptr;
		NewFunction->EventGraphCallOffset = INDEX_NONE;
		#endif

		for (const FProperty* Parameter : Parameters)
		{
			const int32 Offset = Parameter->GetOffset_ForInternal();
			const int32 Size = Parameter->GetSize();
			const bool bReturn = Parameter->HasAnyPropertyFlags(CPF_ReturnParm);
			if (Offset < 0 || Size <= 0 || Offset > NewFunction->ParmsSize || Size > NewFunction->ParmsSize - Offset
				|| (bReturn && Parameter != NewFunction->GetReturnProperty()))
			{
				return Fail(*FString::Printf(TEXT("function '%s' has an invalid reflected slot '%s'."), *FunctionName, *Parameter->GetName()));
			}
			if (!bReturn)
			{
				NewFunction->RustBinding->ParamOffsets.Add(Offset);
			}
		}

		if (!bImplementableEvent)
		{
			NewClass->AddNativeFunction(*NewFunction->GetName(), &URsFunction::InvokeRust);
		}
		NewFunction->Bind();
		NewClass->AddFunctionToFunctionMap(NewFunction, NewFunction->GetFName());
		RegisteredFunctions.Add(FunctionKey, &FunctionDescriptor);
	}

	const int32 PropertyCount = Descriptor->PropertyCount;
	TSet<FName> PropertyNames;
	TArray<TUniquePtr<FProperty>> Properties;
	for (int32 Index = 0; Index < PropertyCount; ++Index)
	{
		const Rureal::Interop::FRsScriptPropertyDescriptor& PropertyDescriptor = Descriptor->Properties[Index];
		const FString PropertyName = PropertyDescriptor.Name != nullptr ? FString(UTF8_TO_TCHAR(PropertyDescriptor.Name)) : FString();
		const FName PropertyKey(*PropertyName);
		if (PropertyKey.IsNone() || PropertyNames.Contains(PropertyKey))
		{
			return Fail(*FString::Printf(TEXT("invalid or duplicate property at index %d ('%s')."), Index, *PropertyName));
		}
		// 父跳板按真实接收者和反射名同步，遮蔽会让父写入落到子字段。
		if (ParentDeclaration != nullptr && FindFProperty<FProperty>(BaseClass, PropertyKey) != nullptr)
		{
			return Fail(*FString::Printf(TEXT("property '%s' shadows an inherited property."), *PropertyName));
		}
		if (ParentDeclaration != nullptr && BaseClass->FindFunctionByName(PropertyKey) != nullptr)
		{
			return Fail(*FString::Printf(TEXT("property '%s' shadows an inherited function."), *PropertyName));
		}
		PropertyNames.Add(PropertyKey);

		if (Rureal::Interop::ScriptTypeRules::TraitsFor(PropertyDescriptor.Kind) == 0
			|| (PropertyDescriptor.TypeTree != nullptr && PropertyDescriptor.TypeTree->Kind != PropertyDescriptor.Kind))
		{
			return Fail(*FString::Printf(TEXT("property '%s' has unsupported declared type %u or a mismatched type tree."),
				*PropertyName, PropertyDescriptor.Kind));
		}

		auto ValidateAccessor = [&](const ANSICHAR* Accessor, bool bSetter) -> bool
		{
			if (Accessor == nullptr)
			{
				return true;
			}

			const FString AccessorName(UTF8_TO_TCHAR(Accessor));
			const FName AccessorKey(*AccessorName);
			const Rureal::Interop::FRsScriptFunctionDescriptor* const* Found =
				RegisteredFunctions.Find(AccessorKey);
			if (AccessorName.IsEmpty() || Found == nullptr || *Found == nullptr)
			{
				return Fail(*FString::Printf(TEXT("property '%s': %s '%s' is not a registered function."),
					*PropertyName, bSetter ? TEXT("setter") : TEXT("getter"), *AccessorName));
			}

			const Rureal::Interop::FRsScriptFunctionDescriptor& Function = **Found;
			if ((Function.Flags & StaticFlag) != 0)
			{
				return Fail(*FString::Printf(TEXT("property '%s': %s '%s' must be an instance function."),
					*PropertyName, bSetter ? TEXT("setter") : TEXT("getter"), *AccessorName));
			}

			const int32 ParamCount = Function.ParamCount;
			if (ParamCount < 0 || (ParamCount > 0 && Function.Params == nullptr))
			{
				return Fail(*FString::Printf(TEXT("property '%s': %s '%s' has an invalid parameter table."),
					*PropertyName, bSetter ? TEXT("setter") : TEXT("getter"), *AccessorName));
			}

			int32 ValueParams = 0;
			const Rureal::Interop::FRsScriptParamDescriptor* ReturnParam = nullptr;
			const Rureal::Interop::FRsScriptParamDescriptor* ValueParam = nullptr;
			for (int32 ParamIndex = 0; ParamIndex < ParamCount; ++ParamIndex)
			{
				const Rureal::Interop::FRsScriptParamDescriptor& Param = Function.Params[ParamIndex];
				if ((Param.Flags & ReturnFlag) != 0)
				{
					ReturnParam = &Param;
					continue;
				}
				++ValueParams;
				ValueParam = &Param;
			}

			if (!bSetter)
			{
				if (ValueParams != 0 || ReturnParam == nullptr
					|| !SameAccessorType(*ReturnParam, PropertyDescriptor))
				{
					return Fail(*FString::Printf(TEXT("property '%s': getter '%s' must take no parameters and return the property type."),
						*PropertyName, *AccessorName));
				}
			}
			else if (ReturnParam != nullptr || ValueParams != 1
				|| !SameAccessorType(*ValueParam, PropertyDescriptor))
			{
				return Fail(*FString::Printf(TEXT("property '%s': setter '%s' must take exactly one property-typed parameter."),
					*PropertyName, *AccessorName));
			}
			return true;
		};
		if (!ValidateAccessor(PropertyDescriptor.Getter, false)
			|| !ValidateAccessor(PropertyDescriptor.Setter, true))
		{
			return false;
		}

		FProperty* NewProperty = PropertyDescriptor.TypeTree != nullptr
			? CreateScriptPropertyFromType(NewClass, FName(*PropertyName), PropertyDescriptor.TypeTree)
			: CreateScriptProperty(
				NewClass,
				FName(*PropertyName),
				PropertyDescriptor.Kind,
				PropertyDescriptor.TypePath,
				PropertyDescriptor.InnerKind,
				PropertyDescriptor.InnerTypePath,
				PropertyDescriptor.KeyKind,
				PropertyDescriptor.KeyTypePath,
				PropertyDescriptor.ValueKind,
				PropertyDescriptor.ValueTypePath);
		if (NewProperty == nullptr)
		{
			return Fail(*FString::Printf(TEXT("property '%s' has an unsupported declared type %u."), *PropertyName, PropertyDescriptor.Kind));
		}

		Properties.Emplace(NewProperty);
		if (!HasValidMulticastSignatures(NewProperty))
		{
			return Fail(*FString::Printf(TEXT("property '%s': multicast delegates require an input-only signature without writeback or return slots; use a singlecast delegate for outputs."),
				*PropertyName));
		}
		ApplyScriptPropertyFlags(NewProperty, PropertyDescriptor.Flags);

		if (PropertyDescriptor.RepNotify != nullptr)
		{
			NewProperty->PropertyFlags |= CPF_RepNotify;
			NewProperty->RepNotifyFunc = FName(UTF8_TO_TCHAR(PropertyDescriptor.RepNotify));
		}
		if (PropertyDescriptor.LifetimeCondition != nullptr)
		{
			const TOptional<ELifetimeCondition> Condition = ParseLifetimeCondition(PropertyDescriptor.LifetimeCondition);
			if (!Condition.IsSet())
			{
				return Fail(*FString::Printf(
					TEXT("property '%s' declares unknown lifetime condition '%s'."),
					*PropertyName, UTF8_TO_TCHAR(PropertyDescriptor.LifetimeCondition)));
			}
			// Custom 只在首次 Link 前由声明类一次性核对字段顺序、实例钩子和原生适配器。
			NewProperty->SetBlueprintReplicationCondition(*Condition);
		}

		ApplyScriptPropertyMetadata(
			NewProperty,
			MemberCategory,
			FString::Printf(TEXT("Rust property '%s' on '%s'."), *PropertyName, *ClassName));
		ApplyScriptMetadata(
			NewProperty,
			PropertyDescriptor.Metadata,
			PropertyDescriptor.MetadataCount);
		if ((PropertyDescriptor.Flags & static_cast<uint32>(Rureal::Interop::EScriptPropertyFlags::FieldNotify)) != 0)
		{
			// Dynamic UClasses cannot implement the native INotifyFieldValueChanged
			// interface; registering the property would publish a field that never notifies.
			return Fail(*FString::Printf(
				TEXT("property '%s' requests FieldNotify, which dynamic script classes cannot implement; expose it through a native INotifyFieldValueChanged adapter."),
				*PropertyName));
		}
#if WITH_EDITORONLY_DATA
		if ((PropertyDescriptor.Flags & static_cast<uint32>(Rureal::Interop::EScriptPropertyFlags::BlueprintInternalUseOnly)) != 0)
		{
			NewProperty->SetMetaData(TEXT("BlueprintInternalUseOnly"), TEXT("true"));
		}
		if (PropertyDescriptor.Getter != nullptr)
		{
			NewProperty->SetMetaData(TEXT("BlueprintGetter"), UTF8_TO_TCHAR(PropertyDescriptor.Getter));
		}
		if (PropertyDescriptor.Setter != nullptr)
		{
			NewProperty->SetMetaData(TEXT("BlueprintSetter"), UTF8_TO_TCHAR(PropertyDescriptor.Setter));
		}
#endif

		NewProperty->Next = nullptr;
	}

	// AddCppProperty prepends and takes ownership.
	for (int32 PropertyIndex = Properties.Num() - 1; PropertyIndex >= 0; --PropertyIndex)
	{
		NewClass->AddCppProperty(Properties[PropertyIndex].Release());
	}

	// UHT normally derives CLASS_Config from CPF_Config. Script properties are added after
	// UHT, so derive the same flag before the CDO is constructed and settings are loaded.
	for (TFieldIterator<FProperty> It(NewClass); It; ++It)
	{
		if (It->HasAnyPropertyFlags(CPF_Config))
		{
			NewClass->ClassFlags |= CLASS_Config;
			break;
		}
	}

	FString ComponentError;
	if (!Rureal::Internal::BuildComponentGraph(*NewClass, OwningBlueprint, *Descriptor, ComponentError))
	{
		return Fail(*ComponentError);
	}

	const int32 InterfaceCount = Descriptor->InterfaceCount;
	TSet<UClass*> DeclaredInterfaces;
	if (InterfaceCount > 0)
	{
		for (int32 Index = 0; Index < InterfaceCount; ++Index)
		{
			const ANSICHAR* InterfaceNameUtf8 = Descriptor->Interfaces[Index];
			if (InterfaceNameUtf8 == nullptr || *InterfaceNameUtf8 == '\0')
			{
				return Fail(TEXT("missing interface reference."));
			}

			const FName InterfaceName(UTF8_TO_TCHAR(InterfaceNameUtf8));
			UClass* InterfaceClass = FindScriptInterface(InterfaceName);
			if (InterfaceClass == nullptr)
			{
				// 原生 UInterface 以短名或对象路径注册；仅接受标记为 Interface 的类。
				const FString InterfacePath(UTF8_TO_TCHAR(InterfaceNameUtf8));
				InterfaceClass = FindObject<UClass>(nullptr, *InterfacePath);
				if (InterfaceClass == nullptr)
				{
					InterfaceClass = FindFirstObject<UClass>(*InterfacePath, EFindFirstObjectOptions::NativeFirst);
				}
				if (InterfaceClass != nullptr && !InterfaceClass->HasAnyClassFlags(CLASS_Interface))
				{
					InterfaceClass = nullptr;
				}
			}

			if (!IsValid(InterfaceClass) || !InterfaceClass->HasAnyClassFlags(CLASS_Interface)
				|| InterfaceClass->HasAnyClassFlags(CLASS_NewerVersionExists) || DeclaredInterfaces.Contains(InterfaceClass))
			{
				return Fail(*FString::Printf(TEXT("unresolved or duplicate interface '%s'."), *InterfaceName.ToString()));
			}
			DeclaredInterfaces.Add(InterfaceClass);
			if (InterfaceClass == UNotifyFieldValueChanged::StaticClass())
			{
				return Fail(TEXT("a dynamic class cannot declare the native INotifyFieldValueChanged interface; use the FieldNotify adapter."));
			}
			const bool bScriptInterface = FindScriptInterface(InterfaceClass->GetFName()) == InterfaceClass;
			const bool bInherited = BaseClass->ImplementsInterface(InterfaceClass);
			if (!bScriptInterface && !bInherited && !InterfaceClass->HasAnyClassFlags(CLASS_Native))
			{
				return Fail(TEXT("interface is not an active script or native declaration."));
			}
#if WITH_METADATA
			if (!bScriptInterface && !bInherited && InterfaceClass->HasMetaData(TEXT("CannotImplementInterfaceInBlueprint")))
			{
				return Fail(TEXT("a native-only interface requires a native implementation."));
			}
#endif
			// 消息按接收者及 UE 名称查找，不会替我们验证参数缓冲区。不得把接口
			// 自己的签名桩当作实例实现，也不能让动态 UClass 伪造 C++ 接口偏移。
			bool bHasMessage = false;
			for (TFieldIterator<UFunction> Method(InterfaceClass, EFieldIteratorFlags::ExcludeSuper); Method; ++Method)
			{
				UFunction* Implementation = NewClass->FindFunctionByName(Method->GetFName(), EIncludeSuperFlag::ExcludeSuper);
				if (Implementation == nullptr && bInherited)
				{
					continue; // 保留原生父类的真实接口子对象及其虚函数表。
				}
				if (Implementation == nullptr)
				{
					Implementation = BaseClass->FindFunctionByName(Method->GetFName());
				}
				if (!Method->HasAnyFunctionFlags(FUNC_BlueprintEvent) || !IsValid(Implementation)
					|| Implementation->HasAnyFunctionFlags(FUNC_Static | FUNC_Net | FUNC_Delegate)
					|| Cast<URsFunction>(Implementation) == nullptr || Implementation->GetOwnerClass() == InterfaceClass
					|| !URsFunction::MatchesReflectedSignature(*Method, Implementation))
				{
					return Fail(*FString::Printf(TEXT("missing or incompatible interface message '%s'."), *Method->GetPathName()));
				}
				bHasMessage = true;
			}
			if (bInherited)
			{
				continue;
			}
			if (!bScriptInterface && !bHasMessage)
			{
				return Fail(TEXT("native interface has no dispatchable UE messages."));
			}
			FImplementedInterface ImplementedInterface;
			ImplementedInterface.Class = InterfaceClass;
			ImplementedInterface.bImplementedByK2 = true;
			ImplementedInterface.PointerOffset = 0;
			NewClass->Interfaces.Add(ImplementedInterface);
		}
	}

	FString ReplicationError;
	if (!NewClass->ConfigureCustomReplication(*Descriptor, ReplicationError))
	{
		return Fail(*ReplicationError);
	}
	FString AdapterError;
	if (!URsFieldNotifyAdapterBinding::Install(*NewClass, *Descriptor, AdapterError))
	{
		return Fail(*AdapterError);
	}

	NewClass->ClassConstructor = &URsClass::ManagedRsConstructor;
	NewClass->Bind();
	NewClass->StaticLink(true);
	NewClass->AssembleReferenceTokenStream();

	NewClass->bDeferredCreation = true;
	UObject* ClassDefaultObject = NewClass->GetDefaultObject(true);
	NewClass->bDeferredCreation = false;
	if (!Rureal::Internal::CheckComponentDefaults(*NewClass, ClassDefaultObject, ComponentError))
	{
		return Fail(*ComponentError);
	}

	for (int32 Index = 0; Index < PropertyCount; ++Index)
	{
		const Rureal::Interop::FRsScriptPropertyDescriptor& PropertyDescriptor = Descriptor->Properties[Index];
		const FString PropertyName = PropertyDescriptor.Name != nullptr ? FString(UTF8_TO_TCHAR(PropertyDescriptor.Name)) : FString();
		FProperty* Property = PropertyName.IsEmpty() ? nullptr : FindFProperty<FProperty>(NewClass, FName(*PropertyName));
		if (Property == nullptr)
		{
			continue;
		}

		if (FIntProperty* IntProperty = CastField<FIntProperty>(Property))
		{
			IntProperty->SetPropertyValue_InContainer(ClassDefaultObject, static_cast<int32>(PropertyDescriptor.DefaultValue));
		}
		else if (FUInt32Property* UInt32Property = CastField<FUInt32Property>(Property))
		{
			UInt32Property->SetPropertyValue_InContainer(ClassDefaultObject, static_cast<uint32>(PropertyDescriptor.DefaultValue));
		}
		else if (FInt64Property* Int64Property = CastField<FInt64Property>(Property))
		{
			Int64Property->SetPropertyValue_InContainer(ClassDefaultObject, 0);
		}
		else if (FUInt64Property* UInt64Property = CastField<FUInt64Property>(Property))
		{
			UInt64Property->SetPropertyValue_InContainer(ClassDefaultObject, 0);
		}
		else if (FInt16Property* Int16Property = CastField<FInt16Property>(Property))
		{
			Int16Property->SetPropertyValue_InContainer(ClassDefaultObject, static_cast<int16>(PropertyDescriptor.DefaultValue));
		}
		else if (FUInt16Property* UInt16Property = CastField<FUInt16Property>(Property))
		{
			UInt16Property->SetPropertyValue_InContainer(ClassDefaultObject, static_cast<uint16>(PropertyDescriptor.DefaultValue));
		}
		else if (FInt8Property* Int8Property = CastField<FInt8Property>(Property))
		{
			Int8Property->SetPropertyValue_InContainer(ClassDefaultObject, static_cast<int8>(PropertyDescriptor.DefaultValue));
		}
		else if (FFloatProperty* FloatProperty = CastField<FFloatProperty>(Property))
		{
			FloatProperty->SetPropertyValue_InContainer(ClassDefaultObject, static_cast<float>(PropertyDescriptor.DefaultValue));
		}
		else if (FDoubleProperty* DoubleProperty = CastField<FDoubleProperty>(Property))
		{
			DoubleProperty->SetPropertyValue_InContainer(ClassDefaultObject, PropertyDescriptor.DefaultValue);
		}
		else if (FBoolProperty* BoolProperty = CastField<FBoolProperty>(Property))
		{
			BoolProperty->SetPropertyValue_InContainer(ClassDefaultObject, PropertyDescriptor.DefaultValue != 0.0);
		}
		else if (FByteProperty* ByteProperty = CastField<FByteProperty>(Property))
		{
			ByteProperty->SetPropertyValue_InContainer(ClassDefaultObject, static_cast<uint8>(PropertyDescriptor.DefaultValue));
		}
		else if (FEnumProperty* EnumProperty = CastField<FEnumProperty>(Property))
		{
			uint8* Data = EnumProperty->ContainerPtrToValuePtr<uint8>(ClassDefaultObject);
			if (PropertyDescriptor.DefaultValue == 0.0)
			{
				// Preserve the descriptor's ambiguous zero; all other values use the codec.
				EnumProperty->GetUnderlyingProperty()->SetIntPropertyValue(Data, int64(0));
			}
			else if (!Rureal::Script::SetValueNumber(EnumProperty, Data, ScriptEnumKind, PropertyDescriptor.DefaultValue))
			{
				return Fail(*FString::Printf(TEXT("property '%s' has an invalid enum default."), *PropertyName));
			}
		}
		else if (FStrProperty* StringProperty = CastField<FStrProperty>(Property))
		{
			if (PropertyDescriptor.DefaultString != nullptr)
			{
				StringProperty->SetPropertyValue_InContainer(ClassDefaultObject, FString(UTF8_TO_TCHAR(PropertyDescriptor.DefaultString)));
			}
		}
		else if (FNameProperty* NameProperty = CastField<FNameProperty>(Property))
		{
			if (PropertyDescriptor.DefaultString != nullptr)
			{
				NameProperty->SetPropertyValue_InContainer(ClassDefaultObject, FName(UTF8_TO_TCHAR(PropertyDescriptor.DefaultString)));
			}
		}
		else if (FTextProperty* TextProperty = CastField<FTextProperty>(Property))
		{
			if (PropertyDescriptor.DefaultString != nullptr)
			{
				TextProperty->SetPropertyValue_InContainer(ClassDefaultObject, FText::FromString(FString(UTF8_TO_TCHAR(PropertyDescriptor.DefaultString))));
			}
		}
		else if (FUtf8StrProperty* Utf8Property = CastField<FUtf8StrProperty>(Property))
		{
			if (PropertyDescriptor.DefaultString != nullptr)
			{
				Utf8Property->SetPropertyValue_InContainer(
					ClassDefaultObject,
					FUtf8String(reinterpret_cast<const UTF8CHAR*>(PropertyDescriptor.DefaultString)));
			}
		}
		else if (FSoftObjectProperty* SoftProperty = CastField<FSoftObjectProperty>(Property))
		{
			if (PropertyDescriptor.DefaultString != nullptr)
			{
				SoftProperty->SetPropertyValue_InContainer(ClassDefaultObject, FSoftObjectPtr(FSoftObjectPath(FString(UTF8_TO_TCHAR(PropertyDescriptor.DefaultString)))));
			}
		}
		else if (FStructProperty* StructProperty = CastField<FStructProperty>(Property))
		{
			if (URsScriptStruct* RsStruct = Cast<URsScriptStruct>(StructProperty->Struct))
			{
				RsStruct->ApplyDefaults(StructProperty->ContainerPtrToValuePtr<void>(ClassDefaultObject), 1);
			}
		}
	}

	if (AActor* ActorDefaultObject = Cast<AActor>(ClassDefaultObject))
	{
		for (int32 Index = 0; Index < PropertyCount; ++Index)
		{
			const Rureal::Interop::FRsScriptPropertyDescriptor& PropertyDescriptor = Descriptor->Properties[Index];
			if (PropertyDescriptor.Flags & static_cast<uint32>(Rureal::Interop::EScriptPropertyFlags::Replicated))
			{
				ActorDefaultObject->SetReplicates(true);
				break;
			}
		}

		const uint32 RpcFlagMask = static_cast<uint32>(Rureal::Interop::EScriptFunctionFlags::Server)
			| static_cast<uint32>(Rureal::Interop::EScriptFunctionFlags::Client)
			| static_cast<uint32>(Rureal::Interop::EScriptFunctionFlags::NetMulticast);
		for (int32 Index = 0; Index < FunctionCount; ++Index)
		{
			if ((Descriptor->Functions[Index].Flags & RpcFlagMask) != 0)
			{
				ActorDefaultObject->SetReplicates(true);
				break;
			}
		}
	}

	SetupRustTickSettings(ClassDefaultObject, NewClass, Descriptor);

	NewClass->SetUpRuntimeReplicationData();
	NewClass->UpdateCustomPropertyListForPostConstruction();
	// Repoint only after the instance delta list is built: the list must keep excluding the
	// CDO's native component slots so instances retain their constructor-created subobjects.
	if (!Rureal::Internal::RepointNativeComponentDefaults(*NewClass, *ClassDefaultObject, ComponentError))
	{
		return Fail(*ComponentError);
	}

	FString ModuleOwner = FindPendingScriptClassOwner(Descriptor);
	if (ModuleOwner.IsEmpty())
	{
		ModuleOwner = GetRsHandleRegistry(this).GetActiveModule();
	}
	if (ModuleOwner.IsEmpty() && Descriptor->ModuleName != nullptr)
	{
		ModuleOwner = FString(UTF8_TO_TCHAR(Descriptor->ModuleName));
	}
	FRsTypeHandle TypeHandle;
	FString HandleError;
	if (!GetRsHandleRegistry(this).RegisterType(ClassCanonicalPath, ClassName, ERsTypeHandleKind::Class,
		NewClass, TypeHandle, HandleError, ModuleOwner))
	{
		return Fail(*FString::Printf(TEXT("handle registry rejected class: %s"), *HandleError));
	}
	for (int32 Index = 0; Index < FunctionCount; ++Index)
	{
		const ANSICHAR* MemberName = Descriptor->Functions[Index].Name;
		FRsMemberHandle MemberHandle;
		if (MemberName == nullptr || MemberName[0] == '\0'
			|| !GetRsHandleRegistry(this).RegisterMember(TypeHandle.TypeId, FString(UTF8_TO_TCHAR(MemberName)),
				ERsMemberHandleKind::Function, MemberHandle, HandleError))
		{
			GetRsHandleRegistry(this).RemoveType(TypeHandle.TypeId);
			return Fail(*FString::Printf(TEXT("handle registry rejected function member: %s"), *HandleError));
		}
	}
	for (int32 Index = 0; Index < PropertyCount; ++Index)
	{
		const ANSICHAR* MemberName = Descriptor->Properties[Index].Name;
		FRsMemberHandle MemberHandle;
		if (MemberName == nullptr || MemberName[0] == '\0'
			|| !GetRsHandleRegistry(this).RegisterMember(TypeHandle.TypeId, FString(UTF8_TO_TCHAR(MemberName)),
				ERsMemberHandleKind::Property, MemberHandle, HandleError))
		{
			GetRsHandleRegistry(this).RemoveType(TypeHandle.TypeId);
			return Fail(*FString::Printf(TEXT("handle registry rejected property member: %s"), *HandleError));
		}
	}
	for (int32 Index = 0; Index < Descriptor->ComponentCount; ++Index)
	{
		const ANSICHAR* MemberName = Descriptor->Components[Index].Name;
		FRsMemberHandle MemberHandle;
		if (MemberName == nullptr || MemberName[0] == '\0'
			|| !GetRsHandleRegistry(this).RegisterMember(TypeHandle.TypeId, FString(UTF8_TO_TCHAR(MemberName)),
				ERsMemberHandleKind::Component, MemberHandle, HandleError))
		{
			GetRsHandleRegistry(this).RemoveType(TypeHandle.TypeId);
			return Fail(*FString::Printf(TEXT("handle registry rejected component member: %s"), *HandleError));
		}
	}
	NewClass->AddToRoot();
	ScriptClasses.Add(FName(*ClassName), NewClass);
	CompiledClasses.Add(NewClass, Compiled);
	if (EntryReflection != nullptr)
	{
		EntryReflection->ScriptClassPublications.Add(NewClass);
	}
	else
	{
		PublishScriptClass(NewClass);
	}

	FString ModuleSuffix;
	if (!Compiled->ModuleName.IsEmpty())
	{
		ModuleSuffix = FString::Printf(TEXT(", module=%s version=%s"), *Compiled->ModuleName, *Compiled->ModuleVersion);
	}

	UE_LOG(LogRureal, Log, TEXT("Script class registered: %s (%d function(s)%s)."),
		*ClassName,
		Compiled->FunctionBindings.Num(),
		*ModuleSuffix);
	return true;
}

void FRurealRuntimeHost::PublishScriptClass(URsClass* Class)
{
	NotifyScriptTypeRegistered(Class, ENotifyRegistrationType::NRT_Class);
	OnScriptClassRegistered.Broadcast(Class);
	if (Class->IsChildOf(USubsystem::StaticClass()))
	{
		FSubsystemCollectionBase::ActivateExternalSubsystem(Class);
		UE_LOG(LogRureal, Log, TEXT("Script subsystem activated: %s."), *Class->GetName());
	}
}

FRsCompiledScriptClass* FRurealRuntimeHost::ResolveScriptDeclarationChain(UClass* Class) const
{
	FRsCompiledScriptClass* Leaf = nullptr;
	FRsCompiledScriptClass* Expected = nullptr;
	for (UClass* It = Class; It != nullptr; It = It->GetSuperClass())
	{
		const URsClass* Script = Cast<URsClass>(It);
		if (Script == nullptr)
		{
			if (Expected != nullptr)
			{
				return nullptr;
			}
			continue; // Blueprint 派生实例本身不增加 Rust 声明。
		}
		FRsCompiledScriptClass* Found = CompiledClasses.FindRef(It);
		if (!IsValid(Script) || Script->bDeferredCreation || It->HasAnyClassFlags(CLASS_NewerVersionExists)
			|| Found == nullptr || !IsValid(Found->Class) || FindScriptClass(Script->GetScriptClassName()) != Found->Class
			|| (Leaf != nullptr && Found != Expected)
			|| (It != Found->Class && DuplicatedScriptClasses.FindRef(Rureal::Interop::MakeObjectId(It)) != It))
		{
			return nullptr;
		}
		if (Leaf == nullptr)
		{
			Leaf = Found;
		}
		Expected = Found->ParentDeclaration;
	}
	return Expected == nullptr ? Leaf : nullptr;
}

bool FRurealRuntimeHost::CanDispatchScriptFunction(const URsFunction* Function, const UObject* Receiver) const
{
	if (!IsInGameThread() || bRollingBackEntry || !IsValid(Function))
	{
		return false;
	}
	UClass* Owner = Function->GetOwnerClass();
	const FRsCompiledScriptClass* Declaration = CompiledClasses.FindRef(Owner);
	if (!IsValid(Owner) || Declaration == nullptr || Function->RustBinding == nullptr
		|| !Declaration->FunctionBindings.Contains(Function->RustBinding)
		|| Function->RustBinding->FunctionName != Function->GetFName()
		|| Owner->FindFunctionByName(Function->GetFName(), EIncludeSuperFlag::ExcludeSuper) != Function
		|| ResolveScriptDeclarationChain(Owner) != Declaration)
	{
		return false;
	}
	if (Function->HasAnyFunctionFlags(FUNC_Static))
	{
		return true;
	}
	if (!IsValid(Receiver) || !Receiver->IsA(Owner))
	{
		return false;
	}
	// 原生测试桥等无状态描述符可在 CDO 上调用；Rust 实例跳板绝不借用 CDO。
	if (Declaration->CreateInstance == nullptr)
	{
		return Declaration->ParentDeclaration == nullptr;
	}
	return HasScriptInstanceState(Receiver);
}

bool FRurealRuntimeHost::HasScriptInstanceState(const UObject* Receiver) const
{
	if (!IsInGameThread() || bRollingBackEntry || !IsValid(Receiver)
		|| Receiver->HasAnyFlags(RF_BeginDestroyed | RF_FinishDestroyed | RF_NewerVersionExists))
	{
		return false;
	}
	const uint64 Id = Rureal::Interop::MakeObjectId(Receiver);
	const FRsCompiledScriptClass* Leaf = ScriptInstances.FindRef(Id);
	return Leaf != nullptr && Leaf->CreateInstance != nullptr && FindScriptObject(Id) == Receiver
		&& ResolveScriptDeclarationChain(Receiver->GetClass()) == Leaf;
}

void FRurealRuntimeHost::BindDeclaredScriptDelegates(UObject* Object)
{
	if (!IsInGameThread() || bRollingBackEntry || !IsValid(Object) || DelegateImpls.IsEmpty())
	{
		return;
	}
	const uint64 Id = Rureal::Interop::MakeObjectId(Object);
	const FRsCompiledScriptClass* Leaf = ScriptInstances.FindRef(Id);
	if (Leaf == nullptr || FindScriptObject(Id) != Object || Leaf != ResolveScriptDeclarationChain(Object->GetClass()))
	{
		return;
	}
	for (UClass* It = Object->GetClass(); It != nullptr; It = It->GetSuperClass())
	{
		const URsClass* Script = Cast<URsClass>(It);
		if (Script == nullptr || !CompiledClasses.Contains(It))
		{
			continue;
		}
		const TArray<FName>* Names = DelegateImpls.Find(Script->GetScriptClassName());
		if (Names == nullptr)
		{
			continue;
		}
		// BindUFunction 按接收者查找最派生方法。校验的必须是最终方法，而不是
		// 仅检查声明上同名的函数；整组通过后才交给既有幂等绑定逻辑。
		for (FName Name : *Names)
		{
			FProperty* Property = FindFProperty<FProperty>(It, Name);
			const FMulticastDelegateProperty* Multi = CastField<FMulticastDelegateProperty>(Property);
			const FDelegateProperty* Single = CastField<FDelegateProperty>(Property);
			const UFunction* Signature = nullptr;
			if (Multi != nullptr) { Signature = Multi->SignatureFunction; }
			if (Single != nullptr) { Signature = Single->SignatureFunction; }
			const UFunction* Target = Object->FindFunction(ScriptDelegateHandlerName(Name));
			if (Target == nullptr)
			{
				Target = Object->FindFunction(Name);
			}
			const URsFunction* Handler = Cast<URsFunction>(Target);
			if (Property == nullptr || Property->ArrayDim != 1 || !IsValid(Target)
				|| (Handler != nullptr && !CanDispatchScriptFunction(Handler, Object))
				|| Target->HasAnyFunctionFlags(FUNC_Static | FUNC_Delegate)
				|| !URsFunction::MatchesReflectedSignature(Signature, Target))
			{
				return;
			}
		}
		BindDelegatesForObject(Object, It);
	}
}

void FRurealRuntimeHost::OnScriptInstanceCreated(UObject* Object)
{
	if (!IsInGameThread() || bRollingBackEntry || !IsValid(Object)
		|| Object->HasAnyFlags(RF_ClassDefaultObject | RF_ArchetypeObject | RF_BeginDestroyed | RF_FinishDestroyed | RF_NewerVersionExists))
	{
		return;
	}
	const uint64 ObjectId = Rureal::Interop::MakeObjectId(Object);
	if (ObjectId == 0 || ScriptInstances.Contains(ObjectId) || ChangingScriptInstances.Contains(ObjectId))
	{
		return;
	}
	FRsCompiledScriptClass* Leaf = ResolveScriptDeclarationChain(Object->GetClass());
	if (Leaf == nullptr)
	{
		return;
	}

	TGuardValue<bool> Transition(bLifecycleTransition, true);
	ChangingScriptInstances.Add(ObjectId, true);
	if (ScriptInstanceTracker.IsValid())
	{
		ScriptInstanceTracker->TrackObject(Object, ObjectId);
	}
	ON_SCOPE_EXIT { ChangingScriptInstances.Remove(ObjectId); };
	const TWeakObjectPtr<UObject> WeakObject(Object);
	TArray<FRsCompiledScriptClass*, TInlineAllocator<4>> Chain;
	for (FRsCompiledScriptClass* It = Leaf; It != nullptr; It = It->ParentDeclaration)
	{
		Chain.Add(It);
	}
	for (int32 Index = Chain.Num() - 1; Index >= 0; --Index)
	{
		FRsCompiledScriptClass* Current = Chain[Index];
		if (Current->CreateInstance == nullptr)
		{
			continue;
		}
		// void(u64) 的 ABI 不变。宏包装器在未安装状态（包括 panic）时上报异常。
		const uint64 ExceptionToken = Rureal::Internal::BeginPendingScriptExceptionScope();
		Current->CreateInstance(ObjectId);
		FString Failure;
		const bool bReportedFailure = Rureal::Internal::ConsumePendingScriptException(ExceptionToken, Failure, false);
		Rureal::Internal::EndPendingScriptExceptionScope(ExceptionToken);
		// 构造回调返回后必须重新核对对象标志和声明链：对象可能已进入销毁或垃圾
		// 状态，同 ID 的嵌套删除会把 ChangingScriptInstances 翻成 false。任一失效
		// 都从当前层开始逆序撤销，不发布半成品链，也不清除嵌套回调留下的失效标记。
		const UObject* LiveObject = WeakObject.Get();
		if (bReportedFailure || !ChangingScriptInstances.FindRef(ObjectId)
			|| LiveObject == nullptr
			|| LiveObject->HasAnyFlags(RF_ClassDefaultObject | RF_ArchetypeObject | RF_BeginDestroyed | RF_FinishDestroyed | RF_NewerVersionExists)
			|| ResolveScriptDeclarationChain(LiveObject->GetClass()) != Leaf)
		{
			// 包括可能已经部分安装状态的当前声明，不触碰尚未开始的派生声明。
			DestroyScriptDeclarations(ObjectId, Current);
			UE_LOG(LogRureal, Warning, TEXT("Script instance creation aborted (%llu): %s"), ObjectId,
				Failure.IsEmpty() ? TEXT("receiver or declaration invalidated") : TEXT("constructor error reported by module"));
			return;
		}
	}
	// 全链就绪后才发布实例和对象映射。发布前再用弱引用核对一次，覆盖没有创建
	// 回调的层以及最后一个回调之后才发生的失效。
	UObject* PublishObject = WeakObject.Get();
	if (PublishObject == nullptr
		|| PublishObject->HasAnyFlags(RF_ClassDefaultObject | RF_ArchetypeObject | RF_BeginDestroyed | RF_FinishDestroyed | RF_NewerVersionExists)
		|| ResolveScriptDeclarationChain(PublishObject->GetClass()) != Leaf)
	{
		DestroyScriptDeclarations(ObjectId, Leaf);
		UE_LOG(LogRureal, Warning, TEXT("Script instance creation aborted (%llu): receiver or declaration invalidated"), ObjectId);
		return;
	}
	ChangingScriptInstances.Remove(ObjectId);
	ScriptInstances.Add(ObjectId, Leaf);
	ScriptObjects.Add(ObjectId, WeakObject);
	BindDeclaredScriptDelegates(PublishObject);
	UE_LOG(LogRureal, Log, TEXT("Script instance created: %s (%llu)."), *PublishObject->GetName(), ObjectId);
}

void FRurealRuntimeHost::MapDuplicatedScriptClass(URsClass* DuplicateClass, URsClass* SourceClass)
{
	if (DuplicateClass == nullptr || SourceClass == nullptr || DuplicateClass == SourceClass)
	{
		return;
	}

	if (!IsInGameThread() || bRollingBackEntry || !IsValid(DuplicateClass) || !IsValid(SourceClass)
		|| DuplicateClass->GetScriptClassName() != SourceClass->GetScriptClassName())
	{
		return;
	}
	// Add 可能使 TMap 内的指针失效，先复制注册指针。
	FRsCompiledScriptClass* Compiled = CompiledClasses.FindRef(SourceClass);
	if (Compiled == nullptr || ResolveScriptDeclarationChain(SourceClass) != Compiled
		|| (CompiledClasses.Contains(DuplicateClass) && CompiledClasses.FindRef(DuplicateClass) != Compiled))
	{
		UE_LOG(LogRureal, Warning,
			TEXT("Duplicated script class '%s' has no managed registration for '%s'."),
			*DuplicateClass->GetName(), *SourceClass->GetName());
		return;
	}

	// 副本共享源类的注册信息及其函数绑定。
	// ShutdownScriptClasses 在释放前会对指针去重。
	if (Compiled->Class == DuplicateClass)
	{
		return;
	}
	const uint64 DuplicateId = Rureal::Interop::MakeObjectId(DuplicateClass);
	if (DuplicateId == 0)
	{
		return;
	}
	// 参数偏移与跳板函数指针不是 UPROPERTY 数据。先逐项核对副本，再原子
	// 发布映射，不能让一部分方法从同名父声明借用绑定，另一部分仍指向旧模块。
	TMap<FRsRustFunctionBinding*, URsFunction*> Rebindings;
	bool bCompatible = true;
	for (TFieldIterator<URsFunction> It(DuplicateClass, EFieldIteratorFlags::ExcludeSuper); It; ++It)
	{
		if (It->GetOwnerClass() != DuplicateClass)
		{
			bCompatible = false;
			continue;
		}
		It->RustBinding = nullptr;
		URsFunction* SourceFunction = Cast<URsFunction>(SourceClass->FindFunctionByName(It->GetFName(), EIncludeSuperFlag::ExcludeSuper));
		constexpr EFunctionFlags DispatchFlags = FUNC_Static | FUNC_Native | FUNC_Net | FUNC_NetValidate | FUNC_BlueprintEvent;
		if (!IsValid(SourceFunction) || SourceFunction->GetOwnerClass() != SourceClass
			|| SourceFunction->RustBinding == nullptr || Rebindings.Contains(SourceFunction->RustBinding)
			|| !Compiled->FunctionBindings.Contains(SourceFunction->RustBinding)
			|| (SourceFunction->FunctionFlags & DispatchFlags) != (It->FunctionFlags & DispatchFlags)
			|| !URsFunction::MatchesReflectedSignature(SourceFunction, *It))
		{
			bCompatible = false;
			continue;
		}
		Rebindings.Add(SourceFunction->RustBinding, *It);
	}
	if (!bCompatible || Rebindings.Num() != Compiled->FunctionBindings.Num())
	{
		DuplicatedScriptClasses.Remove(DuplicateId);
		CompiledClasses.Remove(DuplicateClass);
		UE_LOG(LogRureal, Warning, TEXT("Duplicated script class '%s' has incompatible local functions."), *DuplicateClass->GetName());
		return;
	}
	for (const auto& Pair : Rebindings)
	{
		Pair.Value->RustBinding = Pair.Key;
		Pair.Value->Bind();
	}
	DuplicatedScriptClasses.Add(DuplicateId, DuplicateClass);
	CompiledClasses.Add(DuplicateClass, Compiled);
	if (ScriptInstanceTracker.IsValid())
	{
		ScriptInstanceTracker->TrackObject(DuplicateClass, DuplicateId);
	}

	UE_LOG(LogRureal, Verbose, TEXT("Duplicated script class mapped: %s -> %s."),
		*DuplicateClass->GetName(), *SourceClass->GetName());
}

void FRurealRuntimeHost::DumpScriptTypes() const
{
	UE_LOG(LogRureal, Log, TEXT("Rureal script types: %d registered."), ScriptClasses.Num());
	for (const TPair<FName, URsClass*>& Pair : ScriptClasses)
	{
		URsClass* ScriptClass = Pair.Value;
		if (!IsValid(ScriptClass))
		{
			continue;
		}

		UE_LOG(LogRureal, Log, TEXT("  class %s (%s) -> %s"),
			*ScriptClass->GetName(),
			*Pair.Key.ToString(),
			*GetPathNameSafe(ScriptClass->GetSuperClass()));

		if (FRsCompiledScriptClass* const* Compiled = CompiledClasses.Find(ScriptClass); Compiled != nullptr && *Compiled != nullptr)
		{
			UE_LOG(LogRureal, Log, TEXT("    module %s version %s flags=0x%llx"),
				(*Compiled)->ModuleName.IsEmpty() ? TEXT("<legacy>") : *(*Compiled)->ModuleName,
				(*Compiled)->ModuleVersion.IsEmpty() ? TEXT("<legacy>") : *(*Compiled)->ModuleVersion,
				static_cast<unsigned long long>((*Compiled)->FeatureFlags));
		}

		for (TFieldIterator<UFunction> Function(ScriptClass); Function; ++Function)
		{
			UE_LOG(LogRureal, Log, TEXT("    fn %s flags=0x%08x"),
				*Function->GetName(),
				Function->FunctionFlags);
		}

		for (TFieldIterator<FProperty> Property(ScriptClass); Property; ++Property)
		{
			UE_LOG(LogRureal, Log, TEXT("    prop %s : %s"),
				*Property->GetName(),
				*Property->GetCPPType());
		}
	}
}

void FRurealRuntimeHost::DestroyScriptDeclarations(uint64 ObjectId, FRsCompiledScriptClass* Leaf)
{
	if (Leaf == nullptr)
	{
		return;
	}
	// 不再遍历已销毁的 UObject 或其类。注册记录直到整条链退出才释放。
	// 从 Leaf（失败层或已发布层的派生端）向基类逐层清理；Rust 回调对重复
	// 销毁为空操作，因此重复进入不会二次释放同一层的值。
	for (FRsCompiledScriptClass* It = Leaf; It != nullptr; It = It->ParentDeclaration)
	{
		if (It->DestroyInstance != nullptr)
		{
			const uint64 ExceptionToken = Rureal::Internal::BeginPendingScriptExceptionScope();
			It->DestroyInstance(ObjectId);
			// Drop 期间的 panic 已上报，不影响其它声明的清理。
			Rureal::Internal::EndPendingScriptExceptionScope(ExceptionToken);
		}
	}
}

void FRurealRuntimeHost::OnScriptInstanceDeleted(uint64 ObjectId)
{
	if (ObjectId == 0)
	{
		return;
	}
	UClass* Duplicate = nullptr;
	if (DuplicatedScriptClasses.RemoveAndCopyValue(ObjectId, Duplicate))
	{
		// 异步清扫的旧通知可能晚于同一地址上的新副本登记，不能按地址误删。
		const FRsCompiledScriptClass* Registration = CompiledClasses.FindRef(Duplicate);
		if (Registration != nullptr && Registration->Class != Duplicate && DuplicatedScriptClasses.FindKey(Duplicate) == nullptr)
		{
			CompiledClasses.Remove(Duplicate);
		}
	}
	if (bool* Creating = ChangingScriptInstances.Find(ObjectId))
	{
		*Creating = false; // 构造回调退栈后，由构造者回滚已开始的声明。
		return;
	}
	FRsCompiledScriptClass* Leaf = nullptr;
	if (!ScriptInstances.RemoveAndCopyValue(ObjectId, Leaf))
	{
		return;
	}
	ScriptObjects.Remove(ObjectId);
	TGuardValue<bool> Transition(bLifecycleTransition, true);
	ChangingScriptInstances.Add(ObjectId, false);
	ON_SCOPE_EXIT { ChangingScriptInstances.Remove(ObjectId); };
	DestroyScriptDeclarations(ObjectId, Leaf);
	UE_LOG(LogRureal, Log, TEXT("Script instance destroyed (%llu)."), ObjectId);
}


void FRurealRuntimeHost::FinalizeHotReload()
{
	TSet<UClass*> CurrentClasses;
	for (const TPair<FName, URsClass*>& Pair : ScriptClasses)
	{
		if (Pair.Value != nullptr)
		{
			CurrentClasses.Add(Pair.Value);
		}
	}

	for (const TWeakObjectPtr<UClass>& WeakClass : PreviousScriptClasses)
	{
		UClass* OldClass = WeakClass.Get();
		if (OldClass == nullptr || CurrentClasses.Contains(OldClass))
		{
			continue;
		}

		TArray<UClass*> DerivedClasses;
		GetDerivedClasses(OldClass, DerivedClasses, false);
		const bool bReferencedByDerivedClass = DerivedClasses.ContainsByPredicate(
			[](const UClass* DerivedClass)
			{
				return IsValid(DerivedClass);
			});

		if (bReferencedByDerivedClass)
		{
			UE_LOG(LogRureal, Warning,
				TEXT("Script class '%s' is no longer registered but still has derived classes; keeping it alive."),
				*OldClass->GetName());
			continue;
		}

		for (TFieldIterator<URsFunction> It(OldClass, EFieldIteratorFlags::ExcludeSuper); It; ++It)
		{
			It->RustBinding = nullptr;
			It->MarkAsGarbage();
		}

#if WITH_EDITORONLY_DATA
		if (UObject* OwningBlueprint = OldClass->ClassGeneratedBy)
		{
			OldClass->ClassGeneratedBy = nullptr;
			OwningBlueprint->MarkAsGarbage();
		}
#endif

		OldClass->RemoveFromRoot();
		OldClass->MarkAsGarbage();
		UE_LOG(LogRureal, Log, TEXT("Removed script class released: %s"), *OldClass->GetName());
	}

	PreviousScriptClasses.Reset();
}

void FRurealRuntimeHost::RollbackModuleScriptClasses(const TSet<FRsCompiledScriptClass*>& PreviousRegistrations)
{
	if (ScriptInstanceTracker.IsValid())
	{
		ScriptInstanceTracker->DrainDeletions();
	}
	TSet<FRsCompiledScriptClass*> RegistrationsToRemove;
	TArray<UClass*> ClassesToRemove;
	for (const auto& Pair : CompiledClasses)
	{
		if (Pair.Value != nullptr && !PreviousRegistrations.Contains(Pair.Value))
		{
			RegistrationsToRemove.Add(Pair.Value);
			ClassesToRemove.Add(Pair.Key);
		}
	}

	// A rebuilt class and its previous registration share the same UClass. Only
	// classes introduced by this failed entry may be quarantined.
	TSet<UClass*> PreviouslyRegisteredClasses;
	for (FRsCompiledScriptClass* Previous : PreviousRegistrations)
	{
		if (Previous != nullptr && Previous->Class != nullptr)
		{
			PreviouslyRegisteredClasses.Add(Previous->Class);
		}
	}

	Rureal::Script::ResetScriptPropertyCache();
	for (UClass* Class : ClassesToRemove)
	{
		CompiledClasses.Remove(Class);
		if (Class != nullptr)
		{
			if (URsClass* Script = Cast<URsClass>(Class))
			{
				Script->UnbindCustomReplication();
			}
			GetRsHandleRegistry(this).RemoveTypesByReflectionObject(Class);
			DuplicatedScriptClasses.Remove(Rureal::Interop::MakeObjectId(Class));
			for (TFieldIterator<URsFunction> It(Class, EFieldIteratorFlags::ExcludeSuper); It; ++It)
			{
				It->RustBinding = nullptr;
			}
		}
	}

	TArray<uint64> InstanceIds;
	for (const auto& Pair : ScriptInstances)
	{
		for (FRsCompiledScriptClass* It = Pair.Value; It != nullptr; It = It->ParentDeclaration)
		{
			if (RegistrationsToRemove.Contains(It))
			{
				InstanceIds.Add(Pair.Key);
				break;
			}
		}
	}
	for (uint64 ObjectId : InstanceIds)
	{
		OnScriptInstanceDeleted(ObjectId);
	}

	for (FRsCompiledScriptClass* Compiled : RegistrationsToRemove)
	{
		if (URsClass* Class = Compiled->Class)
		{
			ScriptClasses.Remove(Class->GetScriptClassName());
			// Keep any UE object already referenced by a CDO or Blueprint alive but inert.
			if (!PreviouslyRegisteredClasses.Contains(Class))
			{
				QuarantineFailedScriptClass(Class);
			}
		}
		for (FRsRustFunctionBinding* Binding : Compiled->FunctionBindings)
		{
			delete Binding;
		}
		delete Compiled;
	}
}

	void FRurealRuntimeHost::ShutdownScriptClasses()
	{
		Rureal::Script::ResetScriptPropertyCache();
		if (UObjectInitialized() && !IsEngineExitRequested())
		{
			for (const TPair<UClass*, FRsCompiledScriptClass*>& Pair : CompiledClasses)
			{
				if (Pair.Key != nullptr)
				{
					for (TFieldIterator<URsFunction> It(Pair.Key, EFieldIteratorFlags::ExcludeSuper); It; ++It)
					{
						It->RustBinding = nullptr;
					}
				}
			}
			for (const TPair<FName, UEnum*>& Pair : ScriptEnums)
			{
				if (IsValid(Pair.Value))
				{
					Pair.Value->RemoveFromRoot();
				}
			}
			for (const TPair<FName, UScriptStruct*>& Pair : ScriptStructs)
			{
				if (IsValid(Pair.Value))
				{
					Pair.Value->RemoveFromRoot();
				}
			}
			for (const TPair<FName, UClass*>& Pair : ScriptInterfaces)
			{
				if (IsValid(Pair.Value))
				{
					Pair.Value->RemoveFromRoot();
				}
			}
			for (const TPair<FName, UFunction*>& Pair : ScriptDelegates)
			{
				if (IsValid(Pair.Value))
				{
					Pair.Value->RemoveFromRoot();
				}
			}
		}
		TSet<FRsCompiledScriptClass*> ReleasedRegistrations;
		for (TPair<UClass*, FRsCompiledScriptClass*>& Pair : CompiledClasses)
		{
			if (Pair.Value == nullptr || ReleasedRegistrations.Contains(Pair.Value))
			{
				continue;
			}
			ReleasedRegistrations.Add(Pair.Value);

			for (FRsRustFunctionBinding* Binding : Pair.Value->FunctionBindings)
			{
				delete Binding;
			}
			delete Pair.Value;
		}

	CompiledClasses.Empty();
	DuplicatedScriptClasses.Empty();
	ChangingScriptInstances.Empty();
	ScriptInstances.Empty();
	ScriptObjects.Empty();
	ScriptClasses.Empty();
	ScriptEnums.Empty();
	ScriptStructs.Empty();
	ScriptInterfaces.Empty();
	ScriptDelegates.Empty();
	DelegateImpls.Empty();
	InterfaceProperties.Empty();
	// The shutdown path already bumped the script generation and synced handle epochs.
	GetRsHandleRegistry(this).ClearAll(/*bBumpEpoch=*/false);
}

#include "RsKeyedBinding.h"

#include "Binds/RsScriptAccess.h"
#include "Internal/RsRuntimeInternal.h"
#include "Internal/RsRuntimeAccess.h"
#include "Runtime/RsObjectId.h"
#include "Runtime/RsRuntimeHost.h"

#include "AssetRegistry/AssetData.h"
#include "Components/InputComponent.h"
#include "Containers/StringConv.h"
#include "Engine/AssetManager.h"
#include "Engine/DataTable.h"
#include "Engine/Engine.h"
#include "Engine/World.h"
#include "EnhancedInputComponent.h"
#include "EnhancedInputSubsystems.h"
#include "GameplayTagContainer.h"
#include "GameplayTagsManager.h"
#include "InputAction.h"
#include "InputCoreTypes.h"
#include "Internationalization/StringTableCore.h"
#include "Internationalization/StringTableRegistry.h"
#include "NativeGameplayTags.h"
#include "Subsystems/SubsystemBlueprintLibrary.h"
#include "StructUtils/InstancedStruct.h"
#include "UObject/Class.h"
#include "UObject/UnrealType.h"
#include "UObject/UObjectGlobals.h"

#if WITH_DEV_AUTOMATION_TESTS
#include "GameFramework/Actor.h"
#include "Misc/AutomationTest.h"
#endif

namespace RurealExtensions
{
	/** 将 UTF-8 文本拷贝到调用方缓冲区；返回所需字节数（不含终止符）。 */
	int32 CopyUtf8(const FString& Text, ANSICHAR* Out, int32 Capacity)
	{
		const FTCHARToUTF8 Converted(*Text);
		const int32 Length = Converted.Length();
		if (Out != nullptr && Capacity > 0)
		{
			const int32 ToCopy = FMath::Min(Length, Capacity - 1);
			FMemory::Memcpy(Out, Converted.Get(), ToCopy);
			Out[ToCopy] = '\0';
		}
		return Length;
	}

	/** 将对象 id 解析为存活对象。 */
	UObject* ResolveObject(uint64 ObjectId)
	{
		if (!IsInGameThread())
		{
			return nullptr;
		}
		FRurealRuntimeHost* Host = RsGetRuntimeHost();
		return Host != nullptr ? Host->ResolveObjectId(ObjectId) : nullptr;
	}

	/** 按对象路径查找类。 */
	UClass* FindClass(const ANSICHAR* ClassPath)
	{
		return Rureal::Internal::ResolveClassPath(ClassPath);
	}

	/** 解析 UTF-8 FName 文本。 */
	FName ToName(const ANSICHAR* Text)
	{
		return Text != nullptr ? FName(UTF8_TO_TCHAR(Text)) : NAME_None;
	}
}

DECLARE_RUREAL_BINDER(Bind_URurealInstancedStruct)
{
	FInstancedStruct* GetValue(uint64 ObjectId, const ANSICHAR* PropertyName, bool bForWrite = false)
	{
		UObject* Object = RurealExtensions::ResolveObject(ObjectId);
		if (!IsInGameThread() || Object == nullptr || PropertyName == nullptr || PropertyName[0] == '\0')
		{
			return nullptr;
		}

		// The keyed ABI carries a UTF-8 property path. Resolve the complete dotted
		// struct field path instead of only a root FProperty name.
		Rureal::Interop::FRsScriptAccessPath Path;
		Path.Property = PropertyName;
		Path.Segments = nullptr;
		Path.SegmentCount = 0;
		Path.Field = nullptr;

		FProperty* Property = nullptr;
		uint8* Data = nullptr;
		if (!Rureal::Script::ResolveAccessPath(Object, &Path, Property, Data, bForWrite, /*bResolveOptional=*/false))
		{
			return nullptr;
		}

		FStructProperty* StructProperty = CastField<FStructProperty>(Property);
		if (StructProperty == nullptr || StructProperty->Struct == nullptr
			|| StructProperty->Struct->GetFName() != FName(TEXT("InstancedStruct")))
		{
			return nullptr;
		}

		return reinterpret_cast<FInstancedStruct*>(Data);
	}

	int32 GetSize(uint64 ObjectId, const ANSICHAR* PropertyName)
	{
		const FInstancedStruct* Value = GetValue(ObjectId, PropertyName);
		const UScriptStruct* Struct = Value != nullptr ? Value->GetScriptStruct() : nullptr;
		return Struct != nullptr ? Struct->GetStructureSize() : 0;
	}

	int32 GetStructPath(uint64 ObjectId, const ANSICHAR* PropertyName, ANSICHAR* Out, int32 Capacity)
	{
		const FInstancedStruct* Value = GetValue(ObjectId, PropertyName);
		const UScriptStruct* Struct = Value != nullptr ? Value->GetScriptStruct() : nullptr;
		return Struct != nullptr ? RurealExtensions::CopyUtf8(Struct->GetPathName(), Out, Capacity) : 0;
	}

	int32 ReadBytes(uint64 ObjectId, const ANSICHAR* PropertyName, uint8* Out, int32 Capacity)
	{
		const FInstancedStruct* Value = GetValue(ObjectId, PropertyName);
		const UScriptStruct* Struct = Value != nullptr ? Value->GetScriptStruct() : nullptr;
		if (Struct == nullptr || (Struct->StructFlags & STRUCT_IsPlainOldData) == 0)
		{
			return -1;
		}

		const int32 Size = Struct->GetStructureSize();
		if (Out != nullptr && Capacity >= Size && Size > 0)
		{
			FMemory::Memcpy(Out, Value->GetMemory(), Size);
		}
		return Size;
	}

	bool WriteBytes(uint64 ObjectId, const ANSICHAR* PropertyName, const ANSICHAR* StructPath, const uint8* Data, int32 Length)
	{
		FInstancedStruct* Value = GetValue(ObjectId, PropertyName, /*bForWrite=*/true);
		if (Value == nullptr || StructPath == nullptr || Length < 0 || (Length > 0 && Data == nullptr))
		{
			return false;
		}

		UScriptStruct* Struct = FindObject<UScriptStruct>(nullptr, UTF8_TO_TCHAR(StructPath));
		if (Struct == nullptr || (Struct->StructFlags & STRUCT_IsPlainOldData) == 0
			|| Struct->GetStructureSize() != Length)
		{
			return false;
		}

		Value->InitializeAs(Struct, Data);
		return true;
	}

	bool Reset(uint64 ObjectId, const ANSICHAR* PropertyName)
	{
		FInstancedStruct* Value = GetValue(ObjectId, PropertyName, /*bForWrite=*/true);
		if (Value == nullptr)
		{
			return false;
		}

		Value->Reset();
		return true;
	}

#include "../../../../Rust/crates/rureal-core/keyed_bindings_ururealinstancedstruct.inl"
}

DECLARE_RUREAL_BINDER(Bind_URurealAssetManager)
{
	UObject* GetAssetManager()
	{
		return IsInGameThread() ? UAssetManager::GetIfInitialized() : nullptr;
	}

	int32 GetPrimaryAssetIdList(const ANSICHAR* TypeName, ANSICHAR* Out, int32 Capacity)
	{
		if (!IsInGameThread())
		{
			return -1;
		}
		UAssetManager* Manager = UAssetManager::GetIfInitialized();
		if (Manager == nullptr || TypeName == nullptr)
		{
			return -1;
		}

		TArray<FPrimaryAssetId> Ids;
		if (!Manager->GetPrimaryAssetIdList(FPrimaryAssetType(RurealExtensions::ToName(TypeName)), Ids))
		{
			return -1;
		}

		FString Text;
		for (const FPrimaryAssetId& Id : Ids)
		{
			if (!Text.IsEmpty())
			{
				Text.AppendChar('\n');
			}
			Text.Append(Id.ToString());
		}
		return RurealExtensions::CopyUtf8(Text, Out, Capacity);
	}

	int32 GetPrimaryAssetPath(const ANSICHAR* TypeName, const ANSICHAR* AssetName, ANSICHAR* Out, int32 Capacity)
	{
		if (!IsInGameThread())
		{
			return -1;
		}
		UAssetManager* Manager = UAssetManager::GetIfInitialized();
		if (Manager == nullptr || TypeName == nullptr || AssetName == nullptr)
		{
			return -1;
		}

		const FPrimaryAssetId Id(FPrimaryAssetType(RurealExtensions::ToName(TypeName)), RurealExtensions::ToName(AssetName));
		const FSoftObjectPath Path = Manager->GetPrimaryAssetPath(Id);
		return RurealExtensions::CopyUtf8(Path.ToString(), Out, Capacity);
	}

	bool DoesPrimaryAssetExist(const ANSICHAR* TypeName, const ANSICHAR* AssetName)
	{
		if (!IsInGameThread())
		{
			return false;
		}
		UAssetManager* Manager = UAssetManager::GetIfInitialized();
		if (Manager == nullptr || TypeName == nullptr || AssetName == nullptr)
		{
			return false;
		}

		const FPrimaryAssetId Id(FPrimaryAssetType(RurealExtensions::ToName(TypeName)), RurealExtensions::ToName(AssetName));
		return Manager->GetPrimaryAssetPath(Id).IsValid();
	}

#include "../../../../Rust/crates/rureal-core/keyed_bindings_ururealassetmanager.inl"
}

DECLARE_RUREAL_BINDER(Bind_URurealDataTable)
{
	UDataTable* GetTable(uint64 ObjectId)
	{
		return Cast<UDataTable>(RurealExtensions::ResolveObject(ObjectId));
	}

	int32 GetRowNames(uint64 ObjectId, ANSICHAR* Out, int32 Capacity)
	{
		const UDataTable* Table = GetTable(ObjectId);
		if (Table == nullptr)
		{
			return -1;
		}

		FString Text;
		for (const FName& RowName : Table->GetRowNames())
		{
			if (!Text.IsEmpty())
			{
				Text.AppendChar('\n');
			}
			Text.Append(RowName.ToString());
		}
		return RurealExtensions::CopyUtf8(Text, Out, Capacity);
	}

	int32 CopyRow(uint64 TableId, const ANSICHAR* RowName, void* Out, int32 Capacity)
	{
		const UDataTable* Table = GetTable(TableId);
		if (Table == nullptr || RowName == nullptr)
		{
			return -1;
		}

		const UScriptStruct* RowStruct = Table->GetRowStruct();
		if (RowStruct == nullptr || (RowStruct->StructFlags & STRUCT_IsPlainOldData) == 0)
		{
			return -1;
		}

		const uint8* Row = Table->FindRowUnchecked(FName(UTF8_TO_TCHAR(RowName)));
		if (Row == nullptr)
		{
			return -1;
		}

		const int32 Size = RowStruct->GetStructureSize();
		if (Out != nullptr && Capacity >= Size)
		{
			FMemory::Memcpy(Out, Row, Size);
		}
		return Size;
	}

	bool DoesRowExist(uint64 TableId, const ANSICHAR* RowName)
	{
		const UDataTable* Table = GetTable(TableId);
		return Table != nullptr && Table->FindRowUnchecked(RurealExtensions::ToName(RowName)) != nullptr;
	}

	int32 GetRowStructPath(uint64 ObjectId, ANSICHAR* Out, int32 Capacity)
	{
		const UDataTable* Table = GetTable(ObjectId);
		const UScriptStruct* Struct = Table != nullptr ? Table->GetRowStruct() : nullptr;
		return Struct != nullptr ? RurealExtensions::CopyUtf8(Struct->GetPathName(), Out, Capacity) : 0;
	}

#include "../../../../Rust/crates/rureal-core/keyed_bindings_ururealdatatable.inl"
}

DECLARE_RUREAL_BINDER(Bind_URurealSubsystem)
{
	UObject* GetEngineSubsystem(const ANSICHAR* ClassPath)
	{
		if (!IsInGameThread())
		{
			return nullptr;
		}
		return USubsystemBlueprintLibrary::GetEngineSubsystem(RurealExtensions::FindClass(ClassPath));
	}

	UObject* GetGameInstanceSubsystem(uint64 ContextObjectId, const ANSICHAR* ClassPath)
	{
		if (!IsInGameThread())
		{
			return nullptr;
		}
		return USubsystemBlueprintLibrary::GetGameInstanceSubsystem(
			RurealExtensions::ResolveObject(ContextObjectId),
			RurealExtensions::FindClass(ClassPath));
	}

	UObject* GetLocalPlayerSubsystem(uint64 ContextObjectId, const ANSICHAR* ClassPath)
	{
		if (!IsInGameThread())
		{
			return nullptr;
		}
		return USubsystemBlueprintLibrary::GetLocalPlayerSubsystem(
			RurealExtensions::ResolveObject(ContextObjectId),
			RurealExtensions::FindClass(ClassPath));
	}

	UObject* GetWorldSubsystem(uint64 ContextObjectId, const ANSICHAR* ClassPath)
	{
		if (!IsInGameThread())
		{
			return nullptr;
		}
		return USubsystemBlueprintLibrary::GetWorldSubsystem(
			RurealExtensions::ResolveObject(ContextObjectId),
			RurealExtensions::FindClass(ClassPath));
	}

#include "../../../../Rust/crates/rureal-core/keyed_bindings_ururealsubsystem.inl"
}

DECLARE_RUREAL_BINDER(Bind_URurealInput)
{
	/** FInputActionHandlerSignature is void(); FInputAxisHandlerSignature is void(float). */
	static bool MatchesInputDelegateSignature(const UFunction* Function, bool bAxis)
	{
		if (!IsValid(Function) || Function->HasAnyFunctionFlags(FUNC_Static | FUNC_Delegate | FUNC_MulticastDelegate)
			|| Function->GetReturnProperty() != nullptr)
		{
			return false;
		}

		TFieldIterator<FProperty> It(Function, EFieldIteratorFlags::ExcludeSuper);
		if (!bAxis)
		{
			return Function->NumParms == 0 && Function->ParmsSize == 0 && !It;
		}

		if (Function->NumParms != 1 || !It)
		{
			return false;
		}
		FProperty* Param = *It;
		if (Param == nullptr || !Param->HasAnyPropertyFlags(CPF_Parm)
			|| Param->HasAnyPropertyFlags(CPF_ReturnParm | CPF_OutParm | CPF_ReferenceParm | CPF_ConstParm)
			|| Param->ArrayDim != 1 || Param->GetOffset_ForInternal() != 0)
		{
			return false;
		}
		const FFloatProperty* FloatProperty = CastField<FFloatProperty>(Param);
		if (FloatProperty == nullptr || FloatProperty->GetSize() != static_cast<int32>(sizeof(float)))
		{
			return false;
		}
		++It;
		return !It;
	}

	static bool CanBindInputFunction(UObject* Target, const ANSICHAR* FunctionName, bool bAxis, FName& OutFunctionName)
	{
		if (!IsValid(Target) || FunctionName == nullptr || FunctionName[0] == '\0')
		{
			return false;
		}
		OutFunctionName = RurealExtensions::ToName(FunctionName);
		return MatchesInputDelegateSignature(Target->FindFunction(OutFunctionName), bAxis);
	}

	bool BindAction(uint64 ComponentId, const ANSICHAR* ActionName, int32 InputEvent, uint64 TargetId,
		const ANSICHAR* FunctionName, bool ConsumeInput, bool ExecuteWhenPaused)
	{
		UInputComponent* Component = Cast<UInputComponent>(RurealExtensions::ResolveObject(ComponentId));
		UObject* Target = RurealExtensions::ResolveObject(TargetId);
		FName ResolvedFunction;
		if (!IsInGameThread() || !IsValid(Component) || ActionName == nullptr
			|| !CanBindInputFunction(Target, FunctionName, /*bAxis=*/false, ResolvedFunction))
		{
			return false;
		}

		FInputActionHandlerSignature Handler;
		Handler.BindUFunction(Target, ResolvedFunction);

		FInputActionBinding Binding(RurealExtensions::ToName(ActionName), static_cast<EInputEvent>(InputEvent));
		Binding.ActionDelegate = Handler;
		Binding.bConsumeInput = ConsumeInput;
		Binding.bExecuteWhenPaused = ExecuteWhenPaused;
		Component->AddActionBinding(Binding);
		return true;
	}

	bool BindAxis(uint64 ComponentId, const ANSICHAR* AxisName, uint64 TargetId,
		const ANSICHAR* FunctionName, bool ConsumeInput, bool ExecuteWhenPaused)
	{
		UInputComponent* Component = Cast<UInputComponent>(RurealExtensions::ResolveObject(ComponentId));
		UObject* Target = RurealExtensions::ResolveObject(TargetId);
		FName ResolvedFunction;
		if (!IsInGameThread() || !IsValid(Component) || AxisName == nullptr
			|| !CanBindInputFunction(Target, FunctionName, /*bAxis=*/true, ResolvedFunction))
		{
			return false;
		}

		FInputAxisBinding Binding(RurealExtensions::ToName(AxisName));
		Binding.bConsumeInput = ConsumeInput;
		Binding.bExecuteWhenPaused = ExecuteWhenPaused;
		Binding.AxisDelegate.BindDelegate(Target, ResolvedFunction);
		Component->AxisBindings.Add(Binding);
		return true;
	}

	bool BindEnhancedAction(uint64 ComponentId, const ANSICHAR* ActionPath, int32 TriggerEvent,
		uint64 TargetId, const ANSICHAR* FunctionName, uint32* OutHandle)
	{
		if (!IsInGameThread())
		{
			return false;
		}
		UEnhancedInputComponent* Component = Cast<UEnhancedInputComponent>(RurealExtensions::ResolveObject(ComponentId));
		UObject* Target = RurealExtensions::ResolveObject(TargetId);
		UInputAction* Action = ActionPath != nullptr
			? LoadObject<UInputAction>(nullptr, UTF8_TO_TCHAR(ActionPath))
			: nullptr;
		if (Component == nullptr || Target == nullptr || Action == nullptr || FunctionName == nullptr
			|| OutHandle == nullptr)
		{
			return false;
		}

		*OutHandle = Component->BindAction(
			Action,
			static_cast<ETriggerEvent>(TriggerEvent),
			Target,
			RurealExtensions::ToName(FunctionName)).GetHandle();
		return true;
	}

	bool RemoveEnhancedBinding(uint64 ComponentId, uint32 Handle)
	{
		UEnhancedInputComponent* Component = Cast<UEnhancedInputComponent>(RurealExtensions::ResolveObject(ComponentId));
		return IsInGameThread() && Component != nullptr && Component->RemoveBindingByHandle(Handle);
	}

#if WITH_DEV_AUTOMATION_TESTS
	IMPLEMENT_SIMPLE_AUTOMATION_TEST(FRsInputBindingSignatureTest, "Rureal.Interop.InputBindingSignature",
		EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

	bool FRsInputBindingSignatureTest::RunTest(const FString& Parameters)
	{
		UObject* Target = AActor::StaticClass()->GetDefaultObject();
		if (!TestNotNull(TEXT("Actor target fixture"), Target))
		{
			return false;
		}

		FName ActionName;
		FName AxisName;
		TestTrue(TEXT("Zero-parameter function matches the action delegate"),
			CanBindInputFunction(Target, "K2_DestroyActor", /*bAxis=*/false, ActionName));
		TestFalse(TEXT("Float function does not match the action delegate"),
			CanBindInputFunction(Target, "SetLifeSpan", /*bAxis=*/false, ActionName));
		TestTrue(TEXT("Float-parameter function matches the axis delegate"),
			CanBindInputFunction(Target, "SetLifeSpan", /*bAxis=*/true, AxisName));
		TestFalse(TEXT("Zero-parameter function does not match the axis delegate"),
			CanBindInputFunction(Target, "K2_DestroyActor", /*bAxis=*/true, AxisName));
		TestFalse(TEXT("Bool-parameter function does not match the axis delegate"),
			CanBindInputFunction(Target, "SetActorTickEnabled", /*bAxis=*/true, AxisName));
		TestFalse(TEXT("Missing function does not match"),
			CanBindInputFunction(Target, "RurealMissingFixture", /*bAxis=*/false, ActionName));
		TestFalse(TEXT("Missing function does not match axis"),
			CanBindInputFunction(Target, "RurealMissingFixture", /*bAxis=*/true, AxisName));
		TestFalse(TEXT("Empty function name does not match"),
			CanBindInputFunction(Target, "", /*bAxis=*/false, ActionName));
		TestFalse(TEXT("Null function name does not match"),
			CanBindInputFunction(Target, nullptr, /*bAxis=*/false, ActionName));
		return true;
	}
#endif

#include "../../../../Rust/crates/rureal-core/keyed_bindings_ururealinput.inl"
}

DECLARE_RUREAL_BINDER(Bind_URurealGameplayTags)
{
	TArray<TSharedPtr<FNativeGameplayTag>> RegisteredTags;

	int32 AddTag(const ANSICHAR* TagName, const ANSICHAR* Comment, ANSICHAR* Out, int32 Capacity)
	{
		if (!IsInGameThread() || TagName == nullptr)
		{
			return -1;
		}

		const FString NameText(UTF8_TO_TCHAR(TagName));
		UGameplayTagsManager& Manager = UGameplayTagsManager::Get();
		const FGameplayTag Existing = Manager.RequestGameplayTag(FName(*NameText), false);
		if (Existing.IsValid())
		{
			return RurealExtensions::CopyUtf8(Existing.ToString(), Out, Capacity);
		}

		TSharedPtr<FNativeGameplayTag> NewTag = MakeShared<FNativeGameplayTag>(
			FName(TEXT("Rureal")),
			FName(TEXT("Rureal")),
			FName(*NameText),
			Comment != nullptr ? FString(UTF8_TO_TCHAR(Comment)) : FString(),
			ENativeGameplayTagToken::PRIVATE_USE_MACRO_INSTEAD);
		RegisteredTags.Add(NewTag);
		return RurealExtensions::CopyUtf8(NewTag->GetTag().ToString(), Out, Capacity);
	}

	bool IsTagValid(const ANSICHAR* TagName)
	{
		return IsInGameThread() && TagName != nullptr
			&& UGameplayTagsManager::Get().RequestGameplayTag(FName(UTF8_TO_TCHAR(TagName)), false).IsValid();
	}

#include "../../../../Rust/crates/rureal-core/keyed_bindings_ururealgameplaytags.inl"
}

DECLARE_RUREAL_BINDER(Bind_URurealStringTable)
{
	FStringTableConstPtr FindTable(const ANSICHAR* TableId)
	{
		return FStringTableRegistry::Get().FindStringTable(RurealExtensions::ToName(TableId));
	}

	int32 GetRegisteredTables(ANSICHAR* Out, int32 Capacity)
	{
		if (!IsInGameThread())
		{
			return -1;
		}
		FString Text;
		FStringTableRegistry::Get().EnumerateStringTables(
			[&Text](const FName& TableId, const FStringTableConstRef&)
			{
				if (!Text.IsEmpty())
				{
					Text.AppendChar('\n');
				}
				Text.Append(TableId.ToString());
				return true;
			});
		return RurealExtensions::CopyUtf8(Text, Out, Capacity);
	}

	int32 GetKeys(const ANSICHAR* TableId, ANSICHAR* Out, int32 Capacity)
	{
		if (!IsInGameThread())
		{
			return -1;
		}
		FStringTableConstPtr Table = FindTable(TableId);
		if (!Table.IsValid())
		{
			return -1;
		}

		FString Text;
		Table->EnumerateKeysAndSourceStrings(
			[&Text](const FTextKey& Key, const FString&)
			{
				if (!Text.IsEmpty())
				{
					Text.AppendChar('\n');
				}
				Text.Append(Key.ToString());
				return true;
			});
		return RurealExtensions::CopyUtf8(Text, Out, Capacity);
	}

	int32 GetNamespace(const ANSICHAR* TableId, ANSICHAR* Out, int32 Capacity)
	{
		if (!IsInGameThread())
		{
			return -1;
		}
		FStringTableConstPtr Table = FindTable(TableId);
		return Table.IsValid()
			? RurealExtensions::CopyUtf8(Table->GetNamespace(), Out, Capacity)
			: -1;
	}

	int32 GetEntry(const ANSICHAR* TableId, const ANSICHAR* Key, ANSICHAR* Out, int32 Capacity)
	{
		if (!IsInGameThread())
		{
			return -1;
		}
		FStringTableConstPtr Table = FindTable(TableId);
		if (!Table.IsValid() || Key == nullptr)
		{
			return -1;
		}

		FString Value;
		if (!Table->GetSourceString(FTextKey(UTF8_TO_TCHAR(Key)), Value))
		{
			return 0;
		}
		return RurealExtensions::CopyUtf8(Value, Out, Capacity);
	}

	bool IsRegisteredTable(const ANSICHAR* TableId)
	{
		return IsInGameThread() && TableId != nullptr && FindTable(TableId).IsValid();
	}

	bool IsRegisteredEntry(const ANSICHAR* TableId, const ANSICHAR* Key)
	{
		if (!IsInGameThread())
		{
			return false;
		}
		FStringTableConstPtr Table = FindTable(TableId);
		if (!Table.IsValid() || Key == nullptr)
		{
			return false;
		}

		FString Value;
		return Table->GetSourceString(FTextKey(UTF8_TO_TCHAR(Key)), Value);
	}

#include "../../../../Rust/crates/rureal-core/keyed_bindings_ururealstringtable.inl"
}

DECLARE_RUREAL_BINDER(Bind_URurealWorldLifecycle)
{
	using FWorldCleanupFn = void (*)(uint64);

	TArray<FWorldCleanupFn> WorldCleanupCallbacks;
	FDelegateHandle WorldCleanupHandle;

	void RegisterWorldCleanup(FWorldCleanupFn Callback)
	{
		if (!IsInGameThread() || Callback == nullptr)
		{
			return;
		}

		if (!WorldCleanupCallbacks.Contains(Callback))
		{
			WorldCleanupCallbacks.Add(Callback);
		}

		if (WorldCleanupHandle.IsValid())
		{
			return;
		}

		WorldCleanupHandle = FWorldDelegates::OnWorldCleanup.AddStatic(
			[](UWorld* World, bool bSessionEnded, bool bCleanupResources)
			{
				(void)bSessionEnded;
				(void)bCleanupResources;
				if (World == nullptr)
				{
					return;
				}

				const uint64 WorldId = Rureal::Interop::MakeObjectId(World);
				const TArray<FWorldCleanupFn> Snapshot = WorldCleanupCallbacks;
				for (FWorldCleanupFn Callback : Snapshot)
				{
					if (Callback != nullptr)
					{
						Callback(WorldId);
					}
				}
			});
	}

	UObject* GetCurrentWorld()
	{
		if (!IsInGameThread() || GEngine == nullptr)
		{
			return nullptr;
		}

		// Ambiguous when several game or PIE worlds exist. Guessing could bind an
		// async load to the wrong world, so callers fall back to an explicit world.
		UWorld* OnlyWorld = nullptr;
		for (const FWorldContext& Context : GEngine->GetWorldContexts())
		{
			if (Context.WorldType != EWorldType::Game && Context.WorldType != EWorldType::PIE)
			{
				continue;
			}

			UWorld* const World = Context.World();
			if (World == nullptr)
			{
				continue;
			}
			if (OnlyWorld != nullptr && OnlyWorld != World)
			{
				return nullptr;
			}
			OnlyWorld = World;
		}

		return OnlyWorld;
	}

	void UnregisterWorldCleanup(FWorldCleanupFn Callback)
	{
		if (!IsInGameThread())
		{
			return;
		}
		WorldCleanupCallbacks.Remove(Callback);
		if (!WorldCleanupCallbacks.IsEmpty() || !WorldCleanupHandle.IsValid())
		{
			return;
		}

		FWorldDelegates::OnWorldCleanup.Remove(WorldCleanupHandle);
		WorldCleanupHandle.Reset();
	}

#include "../../../../Rust/crates/rureal-core/keyed_bindings_ururealworldlifecycle.inl"
}

DECLARE_RUREAL_BINDER(Bind_URurealCoreUObject)
{
	void MatrixFromRotator(double Pitch, double Yaw, double Roll, void* OutMatrix)
	{
		if (OutMatrix == nullptr)
		{
			return;
		}

		const FMatrix Matrix = FRotator(Pitch, Yaw, Roll).Quaternion().ToMatrix();
		FMemory::Memcpy(OutMatrix, &Matrix, sizeof(FMatrix));
	}

	bool ResolveSoftObjectPath(const ANSICHAR* Path, uint64* OutObjectId)
	{
		if (!IsInGameThread() || Path == nullptr || OutObjectId == nullptr)
		{
			return false;
		}

		const FSoftObjectPath SoftPath(UTF8_TO_TCHAR(Path));
		UObject* Object = SoftPath.ResolveObject();
		if (Object == nullptr)
		{
			return false;
		}

		*OutObjectId = Rureal::Interop::MakeObjectId(Object);
		return true;
	}

#include "../../../../Rust/crates/rureal-core/keyed_bindings_ururealcoreuobject.inl"
}

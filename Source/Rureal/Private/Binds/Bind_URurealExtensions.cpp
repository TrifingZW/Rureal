#include "RsBindsRegistry.h"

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
	FInstancedStruct* GetValue(uint64 ObjectId, const ANSICHAR* PropertyName)
	{
		UObject* Object = RurealExtensions::ResolveObject(ObjectId);
		if (Object == nullptr || PropertyName == nullptr)
		{
			return nullptr;
		}

		FProperty* Property = FindFProperty<FProperty>(Object->GetClass(), RurealExtensions::ToName(PropertyName));
		FStructProperty* StructProperty = CastField<FStructProperty>(Property);
		if (StructProperty == nullptr || StructProperty->Struct == nullptr
			|| StructProperty->Struct->GetFName() != FName(TEXT("InstancedStruct")))
		{
			return nullptr;
		}

		return StructProperty->ContainerPtrToValuePtr<FInstancedStruct>(Object);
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
		FInstancedStruct* Value = GetValue(ObjectId, PropertyName);
		if (Value == nullptr || StructPath == nullptr)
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
		FInstancedStruct* Value = GetValue(ObjectId, PropertyName);
		if (Value == nullptr)
		{
			return false;
		}

		Value->Reset();
		return true;
	}

	BIND_RUREAL_FUNCTION(GetSize)
	BIND_RUREAL_FUNCTION(GetStructPath)
	BIND_RUREAL_FUNCTION(ReadBytes)
	BIND_RUREAL_FUNCTION(WriteBytes)
	BIND_RUREAL_FUNCTION(Reset)
}

DECLARE_RUREAL_BINDER(Bind_URurealAssetManager)
{
	UObject* GetAssetManager()
	{
		return UAssetManager::GetIfInitialized();
	}

	int32 GetPrimaryAssetIdList(const ANSICHAR* TypeName, ANSICHAR* Out, int32 Capacity)
	{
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
		UAssetManager* Manager = UAssetManager::GetIfInitialized();
		if (Manager == nullptr || TypeName == nullptr || AssetName == nullptr)
		{
			return false;
		}

		const FPrimaryAssetId Id(FPrimaryAssetType(RurealExtensions::ToName(TypeName)), RurealExtensions::ToName(AssetName));
		return Manager->GetPrimaryAssetPath(Id).IsValid();
	}

	BIND_RUREAL_FUNCTION(GetAssetManager)
	BIND_RUREAL_FUNCTION(GetPrimaryAssetIdList)
	BIND_RUREAL_FUNCTION(GetPrimaryAssetPath)
	BIND_RUREAL_FUNCTION(DoesPrimaryAssetExist)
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
		if (RowStruct == nullptr)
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

	BIND_RUREAL_FUNCTION(GetRowNames)
	BIND_RUREAL_FUNCTION(DoesRowExist)
	BIND_RUREAL_FUNCTION(CopyRow)
	BIND_RUREAL_FUNCTION(GetRowStructPath)
}

DECLARE_RUREAL_BINDER(Bind_URurealSubsystem)
{
	UObject* GetEngineSubsystem(const ANSICHAR* ClassPath)
	{
		return USubsystemBlueprintLibrary::GetEngineSubsystem(RurealExtensions::FindClass(ClassPath));
	}

	UObject* GetGameInstanceSubsystem(uint64 ContextObjectId, const ANSICHAR* ClassPath)
	{
		return USubsystemBlueprintLibrary::GetGameInstanceSubsystem(
			RurealExtensions::ResolveObject(ContextObjectId),
			RurealExtensions::FindClass(ClassPath));
	}

	UObject* GetLocalPlayerSubsystem(uint64 ContextObjectId, const ANSICHAR* ClassPath)
	{
		return USubsystemBlueprintLibrary::GetLocalPlayerSubsystem(
			RurealExtensions::ResolveObject(ContextObjectId),
			RurealExtensions::FindClass(ClassPath));
	}

	UObject* GetWorldSubsystem(uint64 ContextObjectId, const ANSICHAR* ClassPath)
	{
		return USubsystemBlueprintLibrary::GetWorldSubsystem(
			RurealExtensions::ResolveObject(ContextObjectId),
			RurealExtensions::FindClass(ClassPath));
	}

	BIND_RUREAL_FUNCTION(GetEngineSubsystem)
	BIND_RUREAL_FUNCTION(GetGameInstanceSubsystem)
	BIND_RUREAL_FUNCTION(GetLocalPlayerSubsystem)
	BIND_RUREAL_FUNCTION(GetWorldSubsystem)
}

DECLARE_RUREAL_BINDER(Bind_URurealInput)
{
	bool BindAction(uint64 ComponentId, const ANSICHAR* ActionName, int32 InputEvent, uint64 TargetId,
		const ANSICHAR* FunctionName, bool ConsumeInput, bool ExecuteWhenPaused)
	{
		UInputComponent* Component = Cast<UInputComponent>(RurealExtensions::ResolveObject(ComponentId));
		UObject* Target = RurealExtensions::ResolveObject(TargetId);
		if (Component == nullptr || Target == nullptr || ActionName == nullptr || FunctionName == nullptr)
		{
			return false;
		}

		FInputActionHandlerSignature Handler;
		Handler.BindUFunction(Target, RurealExtensions::ToName(FunctionName));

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
		if (Component == nullptr || Target == nullptr || AxisName == nullptr || FunctionName == nullptr)
		{
			return false;
		}

		FInputAxisBinding Binding(RurealExtensions::ToName(AxisName));
		Binding.bConsumeInput = ConsumeInput;
		Binding.bExecuteWhenPaused = ExecuteWhenPaused;
		Binding.AxisDelegate.BindDelegate(Target, RurealExtensions::ToName(FunctionName));
		Component->AxisBindings.Add(Binding);
		return true;
	}

	bool BindEnhancedAction(uint64 ComponentId, const ANSICHAR* ActionPath, int32 TriggerEvent,
		uint64 TargetId, const ANSICHAR* FunctionName, uint32* OutHandle)
	{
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
		return Component != nullptr && Component->RemoveBindingByHandle(Handle);
	}

	BIND_RUREAL_FUNCTION(BindAction)
	BIND_RUREAL_FUNCTION(BindAxis)
	BIND_RUREAL_FUNCTION(BindEnhancedAction)
	BIND_RUREAL_FUNCTION(RemoveEnhancedBinding)
}

DECLARE_RUREAL_BINDER(Bind_URurealGameplayTags)
{
	TArray<TSharedPtr<FNativeGameplayTag>> RegisteredTags;

	int32 AddTag(const ANSICHAR* TagName, const ANSICHAR* Comment, ANSICHAR* Out, int32 Capacity)
	{
		if (TagName == nullptr)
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
		return TagName != nullptr
			&& UGameplayTagsManager::Get().RequestGameplayTag(FName(UTF8_TO_TCHAR(TagName)), false).IsValid();
	}

	BIND_RUREAL_FUNCTION(AddTag)
	BIND_RUREAL_FUNCTION(IsTagValid)
}

DECLARE_RUREAL_BINDER(Bind_URurealStringTable)
{
	FStringTableConstPtr FindTable(const ANSICHAR* TableId)
	{
		return FStringTableRegistry::Get().FindStringTable(RurealExtensions::ToName(TableId));
	}

	int32 GetRegisteredTables(ANSICHAR* Out, int32 Capacity)
	{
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
		FStringTableConstPtr Table = FindTable(TableId);
		return Table.IsValid()
			? RurealExtensions::CopyUtf8(Table->GetNamespace(), Out, Capacity)
			: -1;
	}

	int32 GetEntry(const ANSICHAR* TableId, const ANSICHAR* Key, ANSICHAR* Out, int32 Capacity)
	{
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
		return TableId != nullptr && FindTable(TableId).IsValid();
	}

	bool IsRegisteredEntry(const ANSICHAR* TableId, const ANSICHAR* Key)
	{
		FStringTableConstPtr Table = FindTable(TableId);
		if (!Table.IsValid() || Key == nullptr)
		{
			return false;
		}

		FString Value;
		return Table->GetSourceString(FTextKey(UTF8_TO_TCHAR(Key)), Value);
	}

	BIND_RUREAL_FUNCTION(GetRegisteredTables)
	BIND_RUREAL_FUNCTION(GetKeys)
	BIND_RUREAL_FUNCTION(GetNamespace)
	BIND_RUREAL_FUNCTION(GetEntry)
	BIND_RUREAL_FUNCTION(IsRegisteredTable)
	BIND_RUREAL_FUNCTION(IsRegisteredEntry)
}

DECLARE_RUREAL_BINDER(Bind_URurealWorldLifecycle)
{
	using FWorldCleanupFn = void (*)(uint64);

	TArray<FWorldCleanupFn> WorldCleanupCallbacks;
	FDelegateHandle WorldCleanupHandle;

	void RegisterWorldCleanup(FWorldCleanupFn Callback)
	{
		if (Callback == nullptr)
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
				for (FWorldCleanupFn Callback : WorldCleanupCallbacks)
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
		if (GEngine == nullptr)
		{
			return nullptr;
		}

		for (const FWorldContext& Context : GEngine->GetWorldContexts())
		{
			if (Context.WorldType != EWorldType::Game && Context.WorldType != EWorldType::PIE)
			{
				continue;
			}

			if (UWorld* World = Context.World())
		{
				return World;
			}
		}

		return nullptr;
	}

	void UnregisterWorldCleanup(FWorldCleanupFn Callback)
	{
		WorldCleanupCallbacks.Remove(Callback);
		if (!WorldCleanupCallbacks.IsEmpty() || !WorldCleanupHandle.IsValid())
		{
			return;
		}

		FWorldDelegates::OnWorldCleanup.Remove(WorldCleanupHandle);
		WorldCleanupHandle.Reset();
	}

	BIND_RUREAL_FUNCTION(RegisterWorldCleanup)
	BIND_RUREAL_FUNCTION(UnregisterWorldCleanup)
	BIND_RUREAL_FUNCTION(GetCurrentWorld)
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
		if (Path == nullptr || OutObjectId == nullptr)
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

	BIND_RUREAL_FUNCTION(MatrixFromRotator)
	BIND_RUREAL_FUNCTION(ResolveSoftObjectPath)
}

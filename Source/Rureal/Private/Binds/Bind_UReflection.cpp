#include "RsBindsRegistry.h"
#include "Runtime/RsObjectId.h"

#include "Rureal.h"
#include "Containers/Utf8String.h"
#include "Internal/RsRuntimeInternal.h"
#include "Internal/RsRuntimeAccess.h"
#include "Runtime/RsAsyncTaskTracker.h"
#include "Runtime/RsRuntimeHost.h"

#include "UObject/Class.h"
#include "UObject/Object.h"
#include "UObject/ObjectMacros.h"
#include "UObject/Package.h"
#include "UObject/Script.h"
#include "UObject/Stack.h"
#include "Containers/Ticker.h"
#include "Async/Async.h"
#include "UObject/UnrealType.h"
#include "UObject/UObjectGlobals.h"
#include "UObject/UObjectHash.h"

#include "Blueprint/UserWidget.h"
#include "Components/Widget.h"
#include "Blueprint/WidgetTree.h"
#include "Engine/AssetManager.h"
#include "Engine/GameInstance.h"
#include "Engine/StreamableManager.h"
#include "Engine/World.h"
#include "GameFramework/Actor.h"
#include "GameFramework/Pawn.h"
#include "GameFramework/PlayerController.h"
#include "TimerManager.h"
#include "UObject/SoftObjectPath.h"

DECLARE_RUREAL_BINDER(Bind_UReflection)
{
	UClass* FindClass(const ANSICHAR* ClassPath);
	int32 CopyStringParam(const uint8* Slot, ANSICHAR* Out, int32 Capacity);

	namespace
	{
		/** 活动计时器句柄；仅在游戏线程上访问。 */
		struct FTimerEntry
		{
			FTimerHandle Handle;
			TWeakObjectPtr<UWorld> World;
			void* Payload = nullptr;
			void (*Destroy)(void*) = nullptr;
		};

		struct FAsyncLoadEntry
		{
			TSharedPtr<FStreamableHandle> Handle;
			TWeakObjectPtr<UWorld> World;
			void* Payload = nullptr;
			void (*Destroy)(void*) = nullptr;
		};

		TMap<uint64, FTimerEntry> TimerHandles;
		TMap<uint64, FAsyncLoadEntry> AsyncLoads;
		TArray<FTSTicker::FDelegateHandle> DeferHandles;
		uint64 NextTimerId = 1;
		uint64 NextAsyncLoadId = 1;
		FDelegateHandle TimerWorldCleanupHandle;

		void DestroyAsyncLoad(FAsyncLoadEntry& Entry)
		{
			if (Entry.Destroy != nullptr && Entry.Payload != nullptr)
			{
				Entry.Destroy(Entry.Payload);
				Entry.Payload = nullptr;
			}
		}

		void ClearAsyncLoadsForWorld(UWorld* World)
		{
			if (World == nullptr)
			{
				return;
			}

			TArray<uint64> Expired;
			for (const TPair<uint64, FAsyncLoadEntry>& Pair : AsyncLoads)
			{
				if (Pair.Value.World.Get() == World)
				{
					Expired.Add(Pair.Key);
				}
			}

			for (uint64 LoadId : Expired)
			{
				FAsyncLoadEntry Entry;
				if (!AsyncLoads.RemoveAndCopyValue(LoadId, Entry))
				{
					continue;
				}
				if (Entry.Handle.IsValid())
				{
					Entry.Handle->CancelHandle();
				}
				DestroyAsyncLoad(Entry);
			}
		}

		void ClearAllAsyncLoads()
		{
			for (TPair<uint64, FAsyncLoadEntry>& Pair : AsyncLoads)
			{
				if (Pair.Value.Handle.IsValid())
				{
					Pair.Value.Handle->CancelHandle();
				}
				DestroyAsyncLoad(Pair.Value);
			}
			AsyncLoads.Empty();
		}

		void ClearTimersForWorld(UWorld* World)
		{
			if (World == nullptr)
			{
				return;
			}

			TArray<uint64> Expired;
			for (const TPair<uint64, FTimerEntry>& Pair : TimerHandles)
			{
				if (Pair.Value.World.Get() == World)
				{
					Expired.Add(Pair.Key);
				}
			}

			for (uint64 TimerId : Expired)
			{
				FTimerEntry Entry;
				if (!TimerHandles.RemoveAndCopyValue(TimerId, Entry))
				{
					continue;
				}

				World->GetTimerManager().ClearTimer(Entry.Handle);
				if (Entry.Destroy != nullptr && Entry.Payload != nullptr)
				{
					Entry.Destroy(Entry.Payload);
				}
			}
		}

		void EnsureTimerWorldCleanup()
		{
			if (TimerWorldCleanupHandle.IsValid())
			{
				return;
			}

			TimerWorldCleanupHandle = FWorldDelegates::OnWorldCleanup.AddStatic(
				[](UWorld* World, bool bSessionEnded, bool bCleanupResources)
				{
					(void)bSessionEnded;
					(void)bCleanupResources;
					ClearTimersForWorld(World);
					ClearAsyncLoadsForWorld(World);
				});
		}

		/** 模块卸载前释放全部 Rust 计时器与延迟回调载荷。 */
		void ClearAllTimersAndDefers()
		{
			for (TPair<uint64, FTimerEntry>& Pair : TimerHandles)
			{
				if (UWorld* World = Pair.Value.World.Get())
				{
					World->GetTimerManager().ClearTimer(Pair.Value.Handle);
				}

				if (Pair.Value.Destroy != nullptr && Pair.Value.Payload != nullptr)
				{
					Pair.Value.Destroy(Pair.Value.Payload);
				}
			}
			TimerHandles.Empty();
			ClearAllAsyncLoads();

			for (FTSTicker::FDelegateHandle Handle : DeferHandles)
			{
				if (Handle.IsValid())
				{
					FTSTicker::GetCoreTicker().RemoveTicker(Handle);
				}
			}
			DeferHandles.Empty();
		}

		/** 将 UTF-8 路径解析为已加载的对象。 */
		UObject* ResolveObjectPath(const ANSICHAR* Path)
		{
			if (Path == nullptr)
			{
				return nullptr;
			}

			const FString ObjectPath(UTF8_TO_TCHAR(Path));
			return LoadObject<UObject>(nullptr, *ObjectPath);
		}
	}
	UClass* FindClass(const ANSICHAR* ClassPath)
	{
		return Rureal::Internal::ResolveClassPath(ClassPath);
	}

	UFunction* FindFunction(UClass* Class, const ANSICHAR* FunctionName)
	{
		if (Class == nullptr || FunctionName == nullptr)
		{
			return nullptr;
		}

		return Class->FindFunctionByName(FName(UTF8_TO_TCHAR(FunctionName)));
	}

	int32 GetParmsSize(UFunction* Function)
	{
		return Function != nullptr ? static_cast<int32>(Function->ParmsSize) : -1;
	}

	int32 GetPropertyOffset(UFunction* Function, const ANSICHAR* PropertyName)
	{
		if (Function == nullptr || PropertyName == nullptr)
		{
			return -1;
		}

		FProperty* Property = FindFProperty<FProperty>(Function, FName(UTF8_TO_TCHAR(PropertyName)));
		return Property != nullptr ? Property->GetOffset_ForInternal() : -1;
	}

	void InitializeParams(UFunction* Function, uint8* Params)
	{
		if (Function == nullptr || Params == nullptr)
		{
			return;
		}

		uint8 ParamsLeft = Function->NumParms;
		for (TFieldIterator<FProperty> PropIt(Function); PropIt && ParamsLeft; ++PropIt, --ParamsLeft)
		{
			PropIt->InitializeValue_InContainer(Params);
		}
	}

	void DestroyParams(UFunction* Function, uint8* Params)
	{
		if (Function == nullptr || Params == nullptr)
		{
			return;
		}

		uint8 ParamsLeft = Function->NumParms;
		for (TFieldIterator<FProperty> PropIt(Function); PropIt && ParamsLeft; ++PropIt, --ParamsLeft)
		{
			PropIt->DestroyValue_InContainer(Params);
		}
	}

	bool InvokeFunction(UObject* Context, UFunction* Function, uint8* Params, uint8* ReturnAddress)
	{
		if (!IsValid(Context) || !IsValid(Function) || Params == nullptr)
		{
			return false;
		}

		if (!Function->HasAnyFunctionFlags(FUNC_Native) && Function->HasAnyFunctionFlags(FUNC_Event))
		{
			Context->ProcessEvent(Function, Params);
			return true;
		}

		FFrame NewStack(Context, Function, Params, nullptr, Function->ChildProperties);
		// 原生跳板按属性链读取参数；若保留函数脚本指针，`StepCompiledIn` 会误走字节码分支。
		NewStack.Code = nullptr;
		FOutParmRec** LastOut = &NewStack.OutParms;

		for (TFieldIterator<FProperty> PropIt(Function); PropIt; ++PropIt)
		{
			FProperty* Property = *PropIt;
			if (!Property->HasAllPropertyFlags(CPF_OutParm))
			{
				continue;
			}

			FOutParmRec* Out = static_cast<FOutParmRec*>(UE_VSTACK_ALLOC(VirtualStackAllocator, sizeof(FOutParmRec)));
			Out->PropAddr = Property->ContainerPtrToValuePtr<uint8>(Params);
			Out->Property = Property;
			*LastOut = Out;
			LastOut = &Out->NextOutParm;
		}

		*LastOut = nullptr;
		Function->Invoke(Context, NewStack, ReturnAddress);
		return true;
	}

	bool InvokeStaticFunction(UClass* Class, UFunction* Function, uint8* Params, uint8* ReturnAddress)
	{
		if (Class == nullptr)
		{
			return false;
		}

		UObject* ClassDefaultObject = Class->GetDefaultObject();
		return InvokeFunction(ClassDefaultObject, Function, Params, ReturnAddress);
	}

	UObject* GetClassDefaultObject(UClass* Class)
	{
		return Class != nullptr ? Class->GetDefaultObject() : nullptr;
	}

	int32 GetScriptStructSize(const ANSICHAR* StructPath)
	{
		if (StructPath == nullptr)
		{
			return -1;
		}

		const FString Path(UTF8_TO_TCHAR(StructPath));
		UScriptStruct* Struct = FindObject<UScriptStruct>(nullptr, *Path);
		if (Struct == nullptr)
		{
			Struct = FindFirstObject<UScriptStruct>(*Path, EFindFirstObjectOptions::NativeFirst);
		}

		return Struct != nullptr ? static_cast<int32>(Struct->GetStructureSize()) : -1;
	}

	void SetStringParam(uint8* Slot, const ANSICHAR* Utf8)
	{
		if (Slot == nullptr || Utf8 == nullptr)
		{
			return;
		}

		*reinterpret_cast<FString*>(Slot) = FString(UTF8_TO_TCHAR(Utf8));
	}

	void SetUtf8StringParam(uint8* Slot, const ANSICHAR* Utf8)
	{
		if (Slot == nullptr || Utf8 == nullptr)
		{
			return;
		}

		*reinterpret_cast<FUtf8String*>(Slot) = FUtf8String(reinterpret_cast<const UTF8CHAR*>(Utf8));
	}

	int32 CopyUtf8StringParam(const uint8* Slot, ANSICHAR* Out, int32 Capacity)
	{
		if (Slot == nullptr)
		{
			return -1;
		}

		const FUtf8String& Value = *reinterpret_cast<const FUtf8String*>(Slot);
		const int32 Length = Value.Len();
		if (Out != nullptr && Capacity > Length)
		{
			FMemory::Memcpy(Out, Value.GetCharArray().GetData(), Length);
			Out[Length] = '\0';
		}

		return Length;
	}

	int32 CopyStringParam(const uint8* Slot, ANSICHAR* Out, int32 Capacity)
	{
		if (Slot == nullptr)
		{
			return -1;
		}

		const FString& Value = *reinterpret_cast<const FString*>(Slot);
		FTCHARToUTF8 Utf8(*Value);
		const int32 Length = Utf8.Length();

		if (Out != nullptr && Capacity > Length)
		{
			FMemory::Memcpy(Out, Utf8.Get(), Length);
			Out[Length] = '\0';
		}

		return Length;
	}

	void SetNameParam(uint8* Slot, const ANSICHAR* Utf8)
	{
		if (Slot == nullptr || Utf8 == nullptr)
		{
			return;
		}

		*reinterpret_cast<FName*>(Slot) = FName(UTF8_TO_TCHAR(Utf8));
	}

	int32 CopyNameParam(const uint8* Slot, ANSICHAR* Out, int32 Capacity)
	{
		if (Slot == nullptr)
		{
			return -1;
		}

		const FName Value = *reinterpret_cast<const FName*>(Slot);
		const FString Text = Value.ToString();
		return CopyStringParam(reinterpret_cast<const uint8*>(&Text), Out, Capacity);
	}

	void SetTextParam(uint8* Slot, const ANSICHAR* Utf8)
	{
		if (Slot == nullptr || Utf8 == nullptr)
		{
			return;
		}

		*reinterpret_cast<FText*>(Slot) = FText::FromString(FString(UTF8_TO_TCHAR(Utf8)));
	}

	int32 CopyTextParam(const uint8* Slot, ANSICHAR* Out, int32 Capacity)
	{
		if (Slot == nullptr)
		{
			return -1;
		}

		const FString Text = reinterpret_cast<const FText*>(Slot)->ToString();
		return CopyStringParam(reinterpret_cast<const uint8*>(&Text), Out, Capacity);
	}

	void SetSoftPathParam(uint8* Slot, const ANSICHAR* Utf8)
	{
		if (Slot == nullptr || Utf8 == nullptr)
		{
			return;
		}

		*reinterpret_cast<FSoftObjectPtr*>(Slot) = FSoftObjectPtr(FSoftObjectPath(FString(UTF8_TO_TCHAR(Utf8))));
	}

	int32 CopySoftPathParam(const uint8* Slot, ANSICHAR* Out, int32 Capacity)
	{
		if (Slot == nullptr)
		{
			return -1;
		}

		const FString Path = reinterpret_cast<const FSoftObjectPtr*>(Slot)->ToString();
		return CopyStringParam(reinterpret_cast<const uint8*>(&Path), Out, Capacity);
	}

	bool IsValidObject(const UObject* Object)
	{
		return IsValid(Object);
	}

	UClass* GetObjectClass(const UObject* Object)
	{
		return IsValid(Object) ? Object->GetClass() : nullptr;
	}

	uint64 GetObjectId(const UObject* Object)
	{
		return IsValid(Object) ? Rureal::Interop::MakeObjectId(Object) : 0;
	}

	UObject* GetObjectOuter(const UObject* Object)
	{
		return IsValid(Object) ? Object->GetOuter() : nullptr;
	}

	UObject* GetObjectWorld(const UObject* Object)
	{
		return IsValid(Object) ? Object->GetWorld() : nullptr;
	}

	int32 CopyObjectName(const UObject* Object, ANSICHAR* Out, int32 Capacity)
	{
		if (!IsValid(Object))
		{
			return -1;
		}

		const FString Name = Object->GetName();
		return CopyStringParam(reinterpret_cast<const uint8*>(&Name), Out, Capacity);
	}

	int32 CopyObjectPathName(const UObject* Object, ANSICHAR* Out, int32 Capacity)
	{
		if (!IsValid(Object))
		{
			return -1;
		}

		const FString PathName = Object->GetPathName();
		return CopyStringParam(reinterpret_cast<const uint8*>(&PathName), Out, Capacity);
	}

	int32 CopyObjectDisplayName(const UObject* Object, ANSICHAR* Out, int32 Capacity)
	{
		if (!IsValid(Object))
		{
			return -1;
		}

		#if WITH_EDITORONLY_DATA
		const FString DisplayName = Object->GetClass()->GetDisplayNameText().ToString();
		#else
		const FString DisplayName = Object->GetClass()->GetName();
		#endif
		return CopyStringParam(reinterpret_cast<const uint8*>(&DisplayName), Out, Capacity);
	}

	bool IsClassChildOf(const UClass* Class, const ANSICHAR* ParentPath)
	{
		UClass* Parent = FindClass(ParentPath);
		return Class != nullptr && Parent != nullptr && Class->IsChildOf(Parent);
	}

	bool IsObjectA(const UObject* Object, const ANSICHAR* ClassPath)
	{
		return IsValid(Object) && IsClassChildOf(Object->GetClass(), ClassPath);
	}

	UObject* NewObjectFromPath(const ANSICHAR* ClassPath, UObject* Outer, const ANSICHAR* Name)
	{
		UClass* Class = FindClass(ClassPath);
		if (Class == nullptr)
		{
			return nullptr;
		}

		const FName ObjectName = Name != nullptr ? FName(UTF8_TO_TCHAR(Name)) : NAME_None;
		UObject* OuterObject = Outer != nullptr ? Outer : GetTransientPackage();
		return ::NewObject<UObject>(OuterObject, Class, ObjectName, RF_Transient | RF_Public);
	}

	UObject* DuplicateObject(const UObject* Source, UObject* Outer, const ANSICHAR* Name)
	{
		if (!IsValid(Source))
		{
			return nullptr;
		}

		const FName ObjectName = Name != nullptr ? FName(UTF8_TO_TCHAR(Name)) : NAME_None;
		return ::DuplicateObject(Source, Outer, ObjectName);
	}

	UObject* LoadObjectFromPath(const ANSICHAR* Path)
	{
		return ResolveObjectPath(Path);
	}

	UClass* LoadClassFromPath(const ANSICHAR* Path)
	{
		if (Path == nullptr)
		{
			return nullptr;
		}

		const FString ClassPath(UTF8_TO_TCHAR(Path));
		return LoadClass<UObject>(nullptr, *ClassPath);
	}

	UObject* ResolveSoftObject(const ANSICHAR* Path)
	{
		if (Path == nullptr)
		{
			return nullptr;
		}

		return FSoftObjectPath(FString(UTF8_TO_TCHAR(Path))).TryLoad();
	}

	UClass* ResolveSoftClass(const ANSICHAR* Path)
	{
		if (Path == nullptr)
		{
			return nullptr;
		}

		return Cast<UClass>(FSoftClassPath(FString(UTF8_TO_TCHAR(Path))).TryLoad());
	}

	UObject* SpawnActorFromClass(
		UClass* Class,
		UObject* WorldContext,
		double X,
		double Y,
		double Z,
		double Pitch,
		double Yaw,
		double Roll,
		UObject* Owner,
		UObject* Instigator)
	{
		if (Class == nullptr || !Class->IsChildOf(AActor::StaticClass()))
		{
			return nullptr;
		}

		UWorld* World = IsValid(WorldContext) ? WorldContext->GetWorld() : nullptr;
		if (World == nullptr)
		{
			return nullptr;
		}

		FActorSpawnParameters Parameters;
		Parameters.Owner = Cast<AActor>(Owner);
		Parameters.Instigator = Cast<APawn>(Instigator);
		Parameters.SpawnCollisionHandlingOverride = ESpawnActorCollisionHandlingMethod::AlwaysSpawn;

		const FTransform Transform(FRotator(Pitch, Yaw, Roll), FVector(X, Y, Z));
		return World->SpawnActor<AActor>(Class, Transform, Parameters);
	}

	UObject* CreateWidgetFromClass(UClass* WidgetClass, UObject* OwningObject)
	{
		if (WidgetClass == nullptr || !WidgetClass->IsChildOf(UUserWidget::StaticClass()))
		{
			return nullptr;
		}

		if (APlayerController* Controller = Cast<APlayerController>(OwningObject))
		{
			return ::CreateWidget<UUserWidget>(Controller, WidgetClass);
		}
		if (UGameInstance* GameInstance = Cast<UGameInstance>(OwningObject))
		{
			return ::CreateWidget<UUserWidget>(GameInstance, WidgetClass);
		}
		if (UWorld* World = Cast<UWorld>(OwningObject))
		{
			return ::CreateWidget<UUserWidget>(World, WidgetClass);
		}
		if (UWidget* Widget = Cast<UWidget>(OwningObject))
		{
			return ::CreateWidget<UUserWidget>(Widget, WidgetClass);
		}
		if (UWidgetTree* WidgetTree = Cast<UWidgetTree>(OwningObject))
		{
			return ::CreateWidget<UUserWidget>(WidgetTree, WidgetClass);
		}
		if (UWorld* World = IsValid(OwningObject) ? OwningObject->GetWorld() : nullptr)
		{
			return ::CreateWidget<UUserWidget>(World, WidgetClass);
		}

		return nullptr;
	}

	bool DestroyObject(UObject* Object)
	{
		if (!IsValid(Object))
		{
			return false;
		}

		if (AActor* Actor = Cast<AActor>(Object))
		{
			return Actor->Destroy();
		}

		Object->ConditionalBeginDestroy();
		return true;
	}

	bool IsGameThread()
	{
		return IsInGameThread();
	}

	bool AreNamesEqual(const ANSICHAR* Left, const ANSICHAR* Right)
	{
		if (Left == nullptr || Right == nullptr)
		{
			return false;
		}

		return FName(UTF8_TO_TCHAR(Left)) == FName(UTF8_TO_TCHAR(Right));
	}

	int32 CompareNames(const ANSICHAR* Left, const ANSICHAR* Right)
	{
		if (Left == nullptr || Right == nullptr)
		{
			return Left == Right ? 0 : (Left == nullptr ? -1 : 1);
		}

		return FName(UTF8_TO_TCHAR(Left)).Compare(FName(UTF8_TO_TCHAR(Right)));
	}

	int32 SanitizeName(const ANSICHAR* Input, ANSICHAR* Out, int32 Capacity)
	{
		if (Input == nullptr)
		{
			return -1;
		}

		const FString Sanitized = FName(UTF8_TO_TCHAR(Input)).ToString();
		return CopyStringParam(reinterpret_cast<const uint8*>(&Sanitized), Out, Capacity);
	}

	uint64 SetWorldTimer(
		UObject* WorldContext,
		void (*Callback)(void*),
		void (*Destroy)(void*),
		void* Payload,
		float Delay,
		bool Loop)
	{
		UWorld* World = IsValid(WorldContext) ? WorldContext->GetWorld() : nullptr;
		if (World == nullptr || Callback == nullptr)
		{
			return 0;
		}

		EnsureTimerWorldCleanup();

		const uint64 TimerId = NextTimerId++;
		FTimerHandle Handle;
		FTimerDelegate Delegate = FTimerDelegate::CreateLambda([Callback, Destroy, Payload, TimerId, Loop]()
		{
			Callback(Payload);
			if (!Loop)
			{
				TimerHandles.Remove(TimerId);
				if (Destroy != nullptr)
				{
					Destroy(Payload);
				}
			}
		});

		World->GetTimerManager().SetTimer(Handle, Delegate, FMath::Max(Delay, 0.001f), Loop);
		if (!Handle.IsValid())
		{
			return 0;
		}

		TimerHandles.Add(TimerId, FTimerEntry{ Handle, World, Payload, Destroy });
		return TimerId;
	}

	bool ClearWorldTimer(UObject* WorldContext, uint64 TimerId)
	{
		UWorld* World = IsValid(WorldContext) ? WorldContext->GetWorld() : nullptr;
		FTimerEntry Entry;
		if (World == nullptr || !TimerHandles.RemoveAndCopyValue(TimerId, Entry))
		{
			return false;
		}

		World->GetTimerManager().ClearTimer(Entry.Handle);
		if (Entry.Destroy != nullptr && Entry.Payload != nullptr)
		{
			Entry.Destroy(Entry.Payload);
		}
		return true;
	}

	UObject* GetObjectPointer(uint64 ObjectId)
	{
		FRurealRuntimeHost* Host = RsGetRuntimeHost();
		return Host != nullptr ? Host->ResolveObjectId(ObjectId) : nullptr;
	}

	uint64 RequestAsyncLoad(
		UObject* WorldContext,
		const ANSICHAR* Path,
		void (*OnComplete)(void*, uint64, bool),
		void (*OnDestroy)(void*),
		void* Payload)
	{
		UWorld* World = IsValid(WorldContext) ? WorldContext->GetWorld() : nullptr;
		if (World == nullptr || Path == nullptr)
		{
			if (OnDestroy != nullptr && Payload != nullptr)
			{
				OnDestroy(Payload);
			}
			return 0;
		}

		EnsureTimerWorldCleanup();

		const uint64 LoadId = NextAsyncLoadId++;
		const FSoftObjectPath SoftPath(UTF8_TO_TCHAR(Path));

		FAsyncLoadEntry Entry;
		Entry.World = World;
		Entry.Payload = Payload;
		Entry.Destroy = OnDestroy;
		FStreamableAsyncLoadParams Params;
		Params.TargetsToStream.Add(SoftPath);
		Params.OnComplete = FStreamableDelegateWithHandle::CreateLambda([LoadId, OnComplete](TSharedPtr<FStreamableHandle> Handle)
		{
			FAsyncLoadEntry Completed;
			if (!AsyncLoads.RemoveAndCopyValue(LoadId, Completed))
			{
				return;
			}

			UObject* Loaded = Handle.IsValid() ? Handle->GetLoadedAsset() : nullptr;
			if (OnComplete != nullptr)
			{
				OnComplete(Completed.Payload, Rureal::Interop::MakeObjectId(Loaded), Loaded != nullptr);
			}
			DestroyAsyncLoad(Completed);
		});
		Params.bManageActiveHandle = true;

		Entry.Handle = UAssetManager::Get().GetStreamableManager().RequestAsyncLoad(MoveTemp(Params));

		if (!Entry.Handle.IsValid())
		{
			DestroyAsyncLoad(Entry);
			return 0;
		}

		AsyncLoads.Add(LoadId, MoveTemp(Entry));
		return LoadId;
	}

	bool CancelAsyncLoad(uint64 LoadId)
	{
		FAsyncLoadEntry Entry;
		if (!AsyncLoads.RemoveAndCopyValue(LoadId, Entry))
		{
			return false;
		}

		if (Entry.Handle.IsValid())
		{
			Entry.Handle->CancelHandle();
		}
		DestroyAsyncLoad(Entry);
		return true;
	}

	bool Defer(const void* Callback)
	{
		if (Callback == nullptr)
		{
			return false;
		}

		EnsureTimerWorldCleanup();

		const FTSTicker::FDelegateHandle Handle = FTSTicker::GetCoreTicker().AddTicker(
			FTickerDelegate::CreateLambda([Callback](float)
			{
				reinterpret_cast<void (*)()>(Callback)();
				return false;
			}),
			0.0f);

		if (!Handle.IsValid())
		{
			return false;
		}

		DeferHandles.Add(Handle);
		return true;
	}

	bool ScheduleGameThread(void (*Callback)(void*), void (*Destroy)(void*), void* Payload)
	{
		return FRsAsyncTaskTracker::Get().ScheduleGameThread(Callback, Destroy, Payload);
	}

	bool ScheduleBackground(void (*Callback)(void*), void (*Destroy)(void*), void* Payload)
	{
		return FRsAsyncTaskTracker::Get().ScheduleBackground(Callback, Destroy, Payload);
	}

	BIND_RUREAL_FUNCTION(FindClass)
	BIND_RUREAL_FUNCTION(FindFunction)
	BIND_RUREAL_FUNCTION(GetParmsSize)
	BIND_RUREAL_FUNCTION(GetPropertyOffset)
	BIND_RUREAL_FUNCTION(InitializeParams)
	BIND_RUREAL_FUNCTION(DestroyParams)
	BIND_RUREAL_FUNCTION(InvokeFunction)
	BIND_RUREAL_FUNCTION(InvokeStaticFunction)
	BIND_RUREAL_FUNCTION(GetClassDefaultObject)
	BIND_RUREAL_FUNCTION(GetScriptStructSize)
	BIND_RUREAL_FUNCTION(SetStringParam)
	BIND_RUREAL_FUNCTION(SetUtf8StringParam)
	BIND_RUREAL_FUNCTION(CopyUtf8StringParam)
	BIND_RUREAL_FUNCTION(CopyStringParam)
	BIND_RUREAL_FUNCTION(SetNameParam)
	BIND_RUREAL_FUNCTION(CopyNameParam)
	BIND_RUREAL_FUNCTION(SetTextParam)
	BIND_RUREAL_FUNCTION(CopyTextParam)
	BIND_RUREAL_FUNCTION(SetSoftPathParam)
	BIND_RUREAL_FUNCTION(CopySoftPathParam)
	BIND_RUREAL_FUNCTION(IsValidObject)
	BIND_RUREAL_FUNCTION(GetObjectClass)
	BIND_RUREAL_FUNCTION(GetObjectId)
	BIND_RUREAL_FUNCTION(GetObjectOuter)
	BIND_RUREAL_FUNCTION(GetObjectWorld)
	BIND_RUREAL_FUNCTION(CopyObjectName)
	BIND_RUREAL_FUNCTION(CopyObjectPathName)
	BIND_RUREAL_FUNCTION(CopyObjectDisplayName)
	BIND_RUREAL_FUNCTION(IsClassChildOf)
	BIND_RUREAL_FUNCTION(IsObjectA)
	BIND_RUREAL_FUNCTION(NewObjectFromPath)
	BIND_RUREAL_FUNCTION(DuplicateObject)
	BIND_RUREAL_FUNCTION(LoadObjectFromPath)
	BIND_RUREAL_FUNCTION(LoadClassFromPath)
	BIND_RUREAL_FUNCTION(ResolveSoftObject)
	BIND_RUREAL_FUNCTION(ResolveSoftClass)
	BIND_RUREAL_FUNCTION(SpawnActorFromClass)
	BIND_RUREAL_FUNCTION(CreateWidgetFromClass)
	BIND_RUREAL_FUNCTION(DestroyObject)
	BIND_RUREAL_FUNCTION(IsGameThread)
	BIND_RUREAL_FUNCTION(AreNamesEqual)
	BIND_RUREAL_FUNCTION(CompareNames)
	BIND_RUREAL_FUNCTION(SanitizeName)
	BIND_RUREAL_FUNCTION(SetWorldTimer)
	BIND_RUREAL_FUNCTION(ClearWorldTimer)
	BIND_RUREAL_FUNCTION(RequestAsyncLoad)
	BIND_RUREAL_FUNCTION(CancelAsyncLoad)
	BIND_RUREAL_FUNCTION(GetObjectPointer)
	BIND_RUREAL_FUNCTION(Defer)
	BIND_RUREAL_FUNCTION(ScheduleGameThread)
	BIND_RUREAL_FUNCTION(ScheduleBackground)
}

namespace Rureal::Interop
{
	bool PrepareForModuleUnload(double TimeoutSeconds)
	{
		if (!FRsAsyncTaskTracker::Get().PrepareForModuleUnload(TimeoutSeconds))
		{
			return false;
		}

		Bind_UReflection::ClearAllTimersAndDefers();
		return true;
	}

	void ResetTaskTracker()
	{
		FRsAsyncTaskTracker::Get().Reset();
	}

	int32 GetPendingTaskCount()
	{
		return FRsAsyncTaskTracker::Get().GetPendingCount();
	}

	int32 GetRunningBackgroundTaskCount()
	{
		return FRsAsyncTaskTracker::Get().GetRunningBackgroundCount();
	}
}

#include "RsKeyedBinding.h"
#include "Runtime/RsObjectId.h"

#include "Internal/RsRuntimeAccess.h"
#include "Rureal.h"
#include "Runtime/RsRuntimeHost.h"

#include "Blueprint/UserWidget.h"
#include "Containers/StringConv.h"
#include "Components/ActorComponent.h"
#include "Engine/Engine.h"
#include "Engine/GameInstance.h"
#include "Engine/World.h"
#include "GameFramework/WorldSettings.h"
#include "GameFramework/Actor.h"
#include "GameFramework/PlayerController.h"
#include "Kismet/KismetSystemLibrary.h"
#include "Misc/PackageName.h"
#include "UObject/CoreNetTypes.h"
#include "UObject/Package.h"
#include "UObject/UObjectGlobals.h"

namespace RurealGameplay
{
	UObject* ResolveObject(uint64 ObjectId)
	{
		if (!IsInGameThread())
		{
			return nullptr;
		}
		FRurealRuntimeHost* Host = RsGetRuntimeHost();
		return Host != nullptr ? Host->ResolveObjectId(ObjectId) : nullptr;
	}

	FString Utf8(const ANSICHAR* Text)
	{
		return Text != nullptr ? FString(UTF8_TO_TCHAR(Text)) : FString();
	}

	UWorld* ResolveWorld(const UObject* WorldContext)
	{
		return WorldContext != nullptr && GEngine != nullptr
			? GEngine->GetWorldFromContextObject(WorldContext, EGetWorldErrorMode::ReturnNull)
			: nullptr;
	}

	// Returns true when the registration is known to be ineffective. UE itself only emits ensure
	// messages for these cases, so a script would otherwise see a successful call with no traffic.
	bool RejectSubObjectRegistration(
		const TCHAR* Function,
		const UObject* Host,
		UObject* SubObject,
		int32 Condition,
		bool bHostReplicated,
		bool bUsesRegisteredSubObjectList)
	{
		if (!IsValid(SubObject))
		{
			UE_LOG(LogRureal, Warning, TEXT("rureal-subobject-rejected: missing-object function=%s host=%s"),
				Function, *GetNameSafe(Host));
			return true;
		}
		if (SubObject->HasAnyFlags(RF_ArchetypeObject | RF_ClassDefaultObject))
		{
			UE_LOG(LogRureal, Warning,
				TEXT("rureal-subobject-rejected: archetype-object function=%s host=%s subobject=%s"),
				Function, *GetNameSafe(Host), *GetNameSafe(SubObject));
			return true;
		}
		if (!bUsesRegisteredSubObjectList)
		{
			UE_LOG(LogRureal, Warning,
				TEXT("rureal-subobject-rejected: registration-disabled function=%s host=%s subobject=%s"),
				Function, *GetNameSafe(Host), *GetNameSafe(SubObject));
			return true;
		}
		if (!bHostReplicated)
		{
			UE_LOG(LogRureal, Warning,
				TEXT("rureal-subobject-rejected: host-replication-disabled function=%s host=%s subobject=%s"),
				Function, *GetNameSafe(Host), *GetNameSafe(SubObject));
			return true;
		}
		if (Condition < static_cast<int32>(COND_None) || Condition >= static_cast<int32>(COND_Max))
		{
			UE_LOG(LogRureal, Warning,
				TEXT("rureal-subobject-rejected: invalid-condition function=%s host=%s condition=%d"),
				Function, *GetNameSafe(Host), Condition);
			return true;
		}
		if (static_cast<ELifetimeCondition>(Condition) == COND_Custom)
		{
			// Engine subobject registries do not support COND_Custom; it would be accepted by the
			// public API but no instance hook can ever activate it.
			UE_LOG(LogRureal, Warning,
				TEXT("rureal-subobject-rejected: custom-condition-unsupported function=%s host=%s subobject=%s"),
				Function, *GetNameSafe(Host), *GetNameSafe(SubObject));
			return true;
		}
		if (!SubObject->IsSupportedForNetworking())
		{
			UE_LOG(LogRureal, Warning,
				TEXT("rureal-subobject-rejected: subobject-not-networkable function=%s host=%s subobject=%s"),
				Function, *GetNameSafe(Host), *GetNameSafe(SubObject));
			return true;
		}
		return false;
	}
}

DECLARE_RUREAL_BINDER(Bind_URurealGameplay)
{
	bool AddActorReplicatedSubObject(uint64 ActorId, uint64 SubObjectId, int32 Condition)
	{
		AActor* Actor = Cast<AActor>(RurealGameplay::ResolveObject(ActorId));
		UObject* SubObject = RurealGameplay::ResolveObject(SubObjectId);
		if (Actor == nullptr || SubObject == nullptr)
		{
			return false;
		}
		if (RurealGameplay::RejectSubObjectRegistration(TEXT("AddActorReplicatedSubObject"), Actor,
			SubObject, Condition, Actor->GetIsReplicated(), Actor->IsUsingRegisteredSubObjectList()))
		{
			return false;
		}

		Actor->AddReplicatedSubObject(SubObject, static_cast<ELifetimeCondition>(Condition));
		return true;
	}

	bool RemoveActorReplicatedSubObject(uint64 ActorId, uint64 SubObjectId)
	{
		AActor* Actor = Cast<AActor>(RurealGameplay::ResolveObject(ActorId));
		UObject* SubObject = RurealGameplay::ResolveObject(SubObjectId);
		if (Actor == nullptr || SubObject == nullptr)
		{
			return false;
		}

		Actor->RemoveReplicatedSubObject(SubObject);
		return true;
	}

	bool IsActorReplicatedSubObjectRegistered(uint64 ActorId, uint64 SubObjectId)
	{
		const AActor* Actor = Cast<AActor>(RurealGameplay::ResolveObject(ActorId));
		const UObject* SubObject = RurealGameplay::ResolveObject(SubObjectId);
		return Actor != nullptr && SubObject != nullptr && Actor->IsReplicatedSubObjectRegistered(SubObject);
	}

	bool AddComponentReplicatedSubObject(uint64 ComponentId, uint64 SubObjectId, int32 Condition)
	{
		UActorComponent* Component = Cast<UActorComponent>(RurealGameplay::ResolveObject(ComponentId));
		UObject* SubObject = RurealGameplay::ResolveObject(SubObjectId);
		if (Component == nullptr || SubObject == nullptr)
		{
			return false;
		}
		const AActor* OwnerActor = Component->GetOwner();
		const bool bUsesRegisteredSubObjectList = Component->IsUsingRegisteredSubObjectList()
			&& OwnerActor != nullptr && OwnerActor->IsUsingRegisteredSubObjectList();
		if (RurealGameplay::RejectSubObjectRegistration(TEXT("AddComponentReplicatedSubObject"),
			Component, SubObject, Condition, Component->GetIsReplicated(), bUsesRegisteredSubObjectList))
		{
			return false;
		}

		Component->AddReplicatedSubObject(SubObject, static_cast<ELifetimeCondition>(Condition));
		return true;
	}

	bool RemoveComponentReplicatedSubObject(uint64 ComponentId, uint64 SubObjectId)
	{
		UActorComponent* Component = Cast<UActorComponent>(RurealGameplay::ResolveObject(ComponentId));
		UObject* SubObject = RurealGameplay::ResolveObject(SubObjectId);
		if (Component == nullptr || SubObject == nullptr)
		{
			return false;
		}

		Component->RemoveReplicatedSubObject(SubObject);
		return true;
	}

	bool IsComponentReplicatedSubObjectRegistered(uint64 ComponentId, uint64 SubObjectId)
	{
		const UActorComponent* Component = Cast<UActorComponent>(RurealGameplay::ResolveObject(ComponentId));
		const UObject* SubObject = RurealGameplay::ResolveObject(SubObjectId);
		return Component != nullptr && SubObject != nullptr
			&& Component->IsReplicatedSubObjectRegistered(SubObject);
	}

	bool SetComponentIsReplicated(uint64 ComponentId, bool bReplicated)
	{
		UActorComponent* Component = Cast<UActorComponent>(RurealGameplay::ResolveObject(ComponentId));
		if (Component == nullptr)
		{
			return false;
		}

		Component->SetIsReplicated(bReplicated);
		return true;
	}

	bool GetComponentIsReplicated(uint64 ComponentId)
	{
		const UActorComponent* Component = Cast<UActorComponent>(RurealGameplay::ResolveObject(ComponentId));
		return Component != nullptr && Component->GetIsReplicated();
	}

	bool SetActorReplicates(uint64 ActorId, bool bReplicates)
	{
		AActor* Actor = Cast<AActor>(RurealGameplay::ResolveObject(ActorId));
		if (Actor == nullptr)
		{
			return false;
		}

		Actor->SetReplicates(bReplicates);
		return true;
	}

	bool GetActorReplicates(uint64 ActorId)
	{
		const AActor* Actor = Cast<AActor>(RurealGameplay::ResolveObject(ActorId));
		return Actor != nullptr && Actor->GetIsReplicated();
	}

	bool MarkActorNetworkAddressable(uint64 ActorId)
	{
		AActor* Actor = Cast<AActor>(RurealGameplay::ResolveObject(ActorId));
		if (Actor == nullptr)
		{
			return false;
		}

		Actor->SetNetAddressable();
		return true;
	}

	bool GetActorBounds(
		uint64 ActorId,
		bool bOnlyCollidingComponents,
		double* OutOrigin,
		double* OutExtent)
	{
		const AActor* Actor = Cast<AActor>(RurealGameplay::ResolveObject(ActorId));
		if (Actor == nullptr || OutOrigin == nullptr || OutExtent == nullptr)
		{
			return false;
		}

		FVector Origin;
		FVector Extent;
		Actor->GetActorBounds(bOnlyCollidingComponents, Origin, Extent, false);
		OutOrigin[0] = Origin.X;
		OutOrigin[1] = Origin.Y;
		OutOrigin[2] = Origin.Z;
		OutExtent[0] = Extent.X;
		OutExtent[1] = Extent.Y;
		OutExtent[2] = Extent.Z;
		return true;
	}

	uint64 GetComponentByClass(uint64 ActorId, const ANSICHAR* ClassPath)
	{
		const AActor* Actor = Cast<AActor>(RurealGameplay::ResolveObject(ActorId));
		if (Actor == nullptr || ClassPath == nullptr)
		{
			return 0;
		}

		const FString Path = RurealGameplay::Utf8(ClassPath);
		UClass* ComponentClass = FindObject<UClass>(nullptr, *Path);
		if (ComponentClass == nullptr)
		{
			ComponentClass = FindFirstObject<UClass>(*Path, EFindFirstObjectOptions::NativeFirst);
		}
		if (ComponentClass == nullptr || !ComponentClass->IsChildOf(UActorComponent::StaticClass()))
		{
			return 0;
		}

		const UActorComponent* Component = Actor->FindComponentByClass(ComponentClass);
		return Component != nullptr ? Rureal::Interop::MakeObjectId(Component) : 0;
	}

	uint64 GetComponentByName(uint64 ActorId, const ANSICHAR* ComponentName)
	{
		const AActor* Actor = Cast<AActor>(RurealGameplay::ResolveObject(ActorId));
		if (Actor == nullptr || ComponentName == nullptr)
		{
			return 0;
		}

		const FName Name(UTF8_TO_TCHAR(ComponentName));
		TInlineComponentArray<UActorComponent*> Components(Actor);
		for (UActorComponent* Component : Components)
		{
			if (Component != nullptr && Component->GetFName() == Name)
			{
				return Rureal::Interop::MakeObjectId(Component);
			}
		}
		return 0;
	}

	uint64 GetLocalPlayer(uint64 ControllerId)
	{
		const APlayerController* Controller = Cast<APlayerController>(RurealGameplay::ResolveObject(ControllerId));
		const ULocalPlayer* LocalPlayer = Controller != nullptr ? Controller->GetLocalPlayer() : nullptr;
		return LocalPlayer != nullptr ? Rureal::Interop::MakeObjectId(LocalPlayer) : 0;
	}

	uint64 GetOwningPlayerController(uint64 WidgetId)
	{
		const UUserWidget* Widget = Cast<UUserWidget>(RurealGameplay::ResolveObject(WidgetId));
		const APlayerController* Controller = Widget != nullptr ? Widget->GetOwningPlayer() : nullptr;
		return Controller != nullptr ? Rureal::Interop::MakeObjectId(Controller) : 0;
	}

	bool SetOwningPlayerController(uint64 WidgetId, uint64 ControllerId)
	{
		UUserWidget* Widget = Cast<UUserWidget>(RurealGameplay::ResolveObject(WidgetId));
		APlayerController* Controller = Cast<APlayerController>(RurealGameplay::ResolveObject(ControllerId));
		if (Widget == nullptr || (ControllerId != 0 && Controller == nullptr))
		{
			return false;
		}

		Widget->SetOwningPlayer(Controller);
		return true;
	}

	uint64 GetOwningLocalPlayer(uint64 WidgetId)
	{
		const UUserWidget* Widget = Cast<UUserWidget>(RurealGameplay::ResolveObject(WidgetId));
		const ULocalPlayer* LocalPlayer = Widget != nullptr ? Widget->GetOwningLocalPlayer() : nullptr;
		return LocalPlayer != nullptr ? Rureal::Interop::MakeObjectId(LocalPlayer) : 0;
	}

	uint64 CreateWidget(uint64 WorldContextId, const ANSICHAR* ClassPath, uint64 OwningControllerId)
	{
		UObject* WorldContext = RurealGameplay::ResolveObject(WorldContextId);
		const FString Path = RurealGameplay::Utf8(ClassPath);
		UClass* Class = FindObject<UClass>(nullptr, *Path);
		if (Class == nullptr)
		{
			Class = FindFirstObject<UClass>(*Path, EFindFirstObjectOptions::NativeFirst);
		}
		if (WorldContext == nullptr || Class == nullptr || !Class->IsChildOf(UUserWidget::StaticClass()))
		{
			return 0;
		}

		APlayerController* Controller = Cast<APlayerController>(RurealGameplay::ResolveObject(OwningControllerId));
		UUserWidget* Widget = Controller != nullptr
			? CreateWidget<UUserWidget>(Controller, Class)
			: nullptr;
		if (Widget == nullptr)
		{
			if (UWorld* World = RurealGameplay::ResolveWorld(WorldContext))
			{
				Widget = CreateWidget<UUserWidget>(World, Class);
			}
			else if (UGameInstance* GameInstance = Cast<UGameInstance>(WorldContext))
			{
				Widget = CreateWidget<UUserWidget>(GameInstance, Class);
			}
		}

		return Widget != nullptr ? Rureal::Interop::MakeObjectId(Widget) : 0;
	}

	uint64 GetWorldSettings(uint64 ObjectId)
	{
		const UObject* Object = RurealGameplay::ResolveObject(ObjectId);
		UWorld* World = RurealGameplay::ResolveWorld(Object);
		AWorldSettings* Settings = World != nullptr ? World->GetWorldSettings() : nullptr;
		return Settings != nullptr ? Rureal::Interop::MakeObjectId(Settings) : 0;
	}

	bool IsTemplate(uint64 ObjectId)
	{
		const UObject* Object = RurealGameplay::ResolveObject(ObjectId);
		return Object != nullptr && Object->IsTemplate();
	}

	bool IsInBlueprint(uint64 ObjectId)
	{
		const UObject* Object = RurealGameplay::ResolveObject(ObjectId);
		return Object != nullptr && Object->IsInBlueprint();
	}

	void MarkAsGarbage(uint64 ObjectId)
	{
		if (UObject* Object = RurealGameplay::ResolveObject(ObjectId))
		{
			Object->MarkAsGarbage();
		}
	}

	uint64 GetOuter(uint64 ObjectId)
	{
		const UObject* Object = RurealGameplay::ResolveObject(ObjectId);
		const UObject* Outer = Object != nullptr ? Object->GetOuter() : nullptr;
		return Outer != nullptr ? Rureal::Interop::MakeObjectId(Outer) : 0;
	}

	int32 GetWorldType(uint64 ObjectId)
	{
		const UObject* Object = RurealGameplay::ResolveObject(ObjectId);
		const UWorld* World = RurealGameplay::ResolveWorld(Object);
		return World != nullptr ? static_cast<int32>(World->WorldType) : 0;
	}

	bool ServerTravel(uint64 WorldContextId, const ANSICHAR* URL, bool bAbsolute, bool bSkipGameNotify)
	{
		UWorld* World = RurealGameplay::ResolveWorld(RurealGameplay::ResolveObject(WorldContextId));
		if (World == nullptr || URL == nullptr)
		{
			return false;
		}

		return World->ServerTravel(RurealGameplay::Utf8(URL), bAbsolute, bSkipGameNotify);
	}

	bool SeamlessTravel(uint64 WorldContextId, const ANSICHAR* URL, bool bAbsolute)
	{
		UWorld* World = RurealGameplay::ResolveWorld(RurealGameplay::ResolveObject(WorldContextId));
		if (World == nullptr || URL == nullptr)
		{
			return false;
		}

		World->SeamlessTravel(RurealGameplay::Utf8(URL), bAbsolute);
		return true;
	}

	void RegisterMountPoint(const ANSICHAR* RootPath, const ANSICHAR* ContentPath)
	{
		if (!IsInGameThread() || RootPath == nullptr || ContentPath == nullptr)
		{
			return;
		}
		FPackageName::RegisterMountPoint(RurealGameplay::Utf8(RootPath), RurealGameplay::Utf8(ContentPath));
	}

	void UnRegisterMountPoint(const ANSICHAR* RootPath, const ANSICHAR* ContentPath)
	{
		if (!IsInGameThread() || RootPath == nullptr || ContentPath == nullptr)
		{
			return;
		}
		FPackageName::UnRegisterMountPoint(RurealGameplay::Utf8(RootPath), RurealGameplay::Utf8(ContentPath));
	}

	bool MountPointExists(const ANSICHAR* RootPath)
	{
		return IsInGameThread() && RootPath != nullptr
			&& FPackageName::MountPointExists(RurealGameplay::Utf8(RootPath));
	}

	void PrintString(
		uint64 WorldContextId,
		const ANSICHAR* Message,
		bool bPrintToScreen,
		bool bPrintToLog,
		float Duration)
	{
		UObject* WorldContext = RurealGameplay::ResolveObject(WorldContextId);
		if (WorldContext == nullptr || Message == nullptr)
		{
			return;
		}

		UKismetSystemLibrary::PrintString(
			WorldContext,
			RurealGameplay::Utf8(Message),
			bPrintToScreen,
			bPrintToLog,
			FLinearColor::White,
			Duration);
	}

	double GetWorldTimeSeconds(uint64 WorldContextId)
	{
		const UWorld* World = RurealGameplay::ResolveWorld(RurealGameplay::ResolveObject(WorldContextId));
		return World != nullptr ? World->GetTimeSeconds() : 0.0;
	}

	double GetRealTimeSeconds(uint64 WorldContextId)
	{
		const UWorld* World = RurealGameplay::ResolveWorld(RurealGameplay::ResolveObject(WorldContextId));
		return World != nullptr ? World->GetRealTimeSeconds() : 0.0;
	}

	int32 GetMapName(uint64 WorldContextId, ANSICHAR* Out, int32 Capacity)
	{
		const UWorld* World = RurealGameplay::ResolveWorld(RurealGameplay::ResolveObject(WorldContextId));
		if (World == nullptr)
		{
			return 0;
		}

		const FTCHARToUTF8 Converted(*World->GetMapName());
		const int32 Length = Converted.Length();
		if (Out != nullptr && Capacity > 0)
		{
			const int32 ToCopy = FMath::Min(Length, Capacity - 1);
			FMemory::Memcpy(Out, Converted.Get(), ToCopy);
			Out[ToCopy] = '\0';
		}
		return Length;
	}

	uint64 GetGameInstance(uint64 WorldContextId)
	{
		const UWorld* World = RurealGameplay::ResolveWorld(RurealGameplay::ResolveObject(WorldContextId));
		const UGameInstance* GameInstance = World != nullptr ? World->GetGameInstance() : nullptr;
		return GameInstance != nullptr ? Rureal::Interop::MakeObjectId(GameInstance) : 0;
	}

#include "../../../../Rust/crates/rureal-core/keyed_bindings_ururealgameplay.inl"
}

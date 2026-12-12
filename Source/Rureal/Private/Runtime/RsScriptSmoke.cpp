#include "Runtime/RsRuntimeHost.h"
#include "Runtime/RsObjectId.h"

#include "Internal/RsRuntimeAccess.h"
#include "Rureal.h"
#include "Types/RsDelegateTest.h"

#include "Components/StaticMeshComponent.h"
#include "Containers/Utf8String.h"
#include "Engine/Blueprint.h"
#include "Engine/Engine.h"
#include "Engine/SimpleConstructionScript.h"
#include "Engine/UserDefinedEnum.h"
#include "Engine/World.h"
#include "GameFramework/Actor.h"
#include "HAL/PlatformMisc.h"
#include "HAL/PlatformTime.h"
#include "Net/RepLayout.h"
#include "StructUtils/UserDefinedStruct.h"
#include "TimerManager.h"
#include "UObject/Class.h"
#include "UObject/CoreNet.h"
#include "UObject/EnumProperty.h"
#include "UObject/FieldPathProperty.h"
#include "UObject/ObjectMacros.h"
#include "UObject/Package.h"
#include "UObject/PropertyOptional.h"
#include "UObject/ScriptDelegates.h"
#include "UObject/ScriptInterface.h"
#include "UObject/UObjectGlobals.h"
#include "UObject/UnrealType.h"
#include "UObject/Utf8StrProperty.h"

namespace
{
	void RunDisabledCustomReplicationSmoke()
	{
		// Negative control: a bare UObject has no ARsReplicationActor instance hooks.
		// Keep its Custom slot local even when the property bypasses descriptor checks.
		UClass* BaseClass = UObject::StaticClass();
		URsClass* FixtureClass = NewObject<URsClass>(GetTransientPackage(), URsClass::StaticClass(), NAME_None, RF_Transient);
		FixtureClass->SetSuperStruct(BaseClass);
		FixtureClass->ClassFlags = CLASS_Transient;
		FixtureClass->ClassWithin = BaseClass->ClassWithin;

		FIntProperty* CustomCounter = new FIntProperty(FixtureClass, FName(TEXT("CustomCounter")));
		CustomCounter->SetPropertyFlags(CPF_Net | CPF_RepNotify);
		CustomCounter->SetBlueprintReplicationCondition(COND_Custom);
		CustomCounter->RepNotifyFunc = FName(TEXT("OnRep_CustomCounter"));
		FixtureClass->AddCppProperty(CustomCounter);

		FIntProperty* Counter = new FIntProperty(FixtureClass, FName(TEXT("Counter")));
		Counter->SetPropertyFlags(CPF_Net);
		FixtureClass->AddCppProperty(Counter);

		FixtureClass->Bind();
		FixtureClass->StaticLink(true);
		FixtureClass->StaticLink(true); // Relinking must not accumulate replication slots.
		FixtureClass->SetUpRuntimeReplicationData();
		TArray<FLifetimeProperty> Lifetime;
		FixtureClass->GetLifetimeBlueprintReplicationList(Lifetime);

		if (CustomCounter->HasAnyPropertyFlags(CPF_Net | CPF_RepNotify)
			|| CustomCounter->RepNotifyFunc != NAME_None
			|| Lifetime.Num() != 1 || Lifetime[0].RepIndex != Counter->RepIndex
			|| FixtureClass->ClassReps.Num() != 1
			|| FixtureClass->ClassReps[0].Property != Counter)
		{
			UE_LOG(LogRureal, Error, TEXT("Script smoke: custom replication fixture expected only Counter in ClassReps, with CustomCounter and its notify disabled."));
			return;
		}

		TSharedPtr<FRepLayout> Layout = FRepLayout::CreateFromClass(FixtureClass);
		if (!Layout.IsValid())
		{
			UE_LOG(LogRureal, Error, TEXT("Script smoke: custom replication fixture could not build a rep layout."));
			return;
		}

		UObject* First = NewObject<UObject>(GetTransientPackage(), FixtureClass);
		UObject* Second = NewObject<UObject>(GetTransientPackage(), FixtureClass);
		CustomCounter->SetPropertyValue_InContainer(First, 101);
		CustomCounter->SetPropertyValue_InContainer(Second, 202);

		const auto RoundTrip = [&](UObject* Source, UObject* Target, int32 Value)
		{
			Counter->SetPropertyValue_InContainer(Source, Value);
			FNetBitWriter Writer(nullptr, 4096);
			Layout->SerializeObjectReplicatedProperties(Source, Writer);
			FNetBitReader Reader(nullptr, Writer.GetData(), Writer.GetNumBits());
			Layout->SerializeObjectReplicatedProperties(Target, Reader);
			return !Writer.IsError() && !Reader.IsError()
				&& Counter->GetPropertyValue_InContainer(Target) == Value
				&& CustomCounter->GetPropertyValue_InContainer(First) == 101
				&& CustomCounter->GetPropertyValue_InContainer(Second) == 202;
		};

		// This verifies layout exclusion on two instances, not lifetime conditions over the network.
		if (RoundTrip(First, Second, 123) && RoundTrip(Second, First, 456))
		{
			UE_LOG(LogRureal, Log, TEXT("Script smoke: custom replication disabled; layout roundtrips preserved distinct CustomCounter values."));
		}
		else
		{
			UE_LOG(LogRureal, Error, TEXT("Script smoke: custom replication fixture failed a layout roundtrip or transferred CustomCounter."));
		}
	}
}

void FRurealRuntimeHost::RunScriptActorSmokeTest()
{
	RunDisabledCustomReplicationSmoke();

	if (GEngine == nullptr)
	{
		UE_LOG(LogRureal, Error, TEXT("Script smoke: GEngine unavailable."));
		return;
	}

	UWorld* World = nullptr;
	UWorld* EditorWorld = nullptr;
	for (const FWorldContext& Context : GEngine->GetWorldContexts())
	{
		if (Context.World() == nullptr)
		{
			continue;
		}

		if (Context.WorldType == EWorldType::Game || Context.WorldType == EWorldType::PIE)
		{
			World = Context.World();
			break;
		}

		if (Context.WorldType == EWorldType::Editor && EditorWorld == nullptr)
		{
			EditorWorld = Context.World();
		}
	}

	// 无头编辑器没有 Game/PIE 世界时，使用编辑器世界执行诊断。
	if (World == nullptr)
	{
		World = EditorWorld;
	}

	if (World == nullptr)
	{
		UE_LOG(LogRureal, Error, TEXT("Script smoke: no game world."));
		return;
	}

	URsClass* ScriptClass = FindScriptClass(FName(TEXT("ATestRustActor")));
	if (ScriptClass == nullptr)
	{
		UE_LOG(LogRureal, Error, TEXT("Script smoke: ATestRustActor is not registered."));
		return;
	}

	FActorSpawnParameters SpawnParameters;
	SpawnParameters.SpawnCollisionHandlingOverride = ESpawnActorCollisionHandlingMethod::AlwaysSpawn;

	AActor* Actor = World->SpawnActor<AActor>(ScriptClass, FTransform::Identity, SpawnParameters);
	if (Actor == nullptr)
	{
		UE_LOG(LogRureal, Error, TEXT("Script smoke: failed to spawn ATestRustActor."));
		return;
	}

	UE_LOG(LogRureal, Log, TEXT("Script smoke: spawned %s."), *Actor->GetName());

	if (UActorComponent* MeshComponent = Actor->FindComponentByClass(UStaticMeshComponent::StaticClass()))
	{
		UE_LOG(LogRureal, Log, TEXT("Script smoke: default component '%s' (%s) present."), *MeshComponent->GetName(), *MeshComponent->GetClass()->GetName());
	}
	else
	{
		UE_LOG(LogRureal, Error, TEXT("Script smoke: default StaticMeshComponent missing."));
	}

	if (FObjectProperty* MeshProperty = FindFProperty<FObjectProperty>(ScriptClass, TEXT("Mesh")))
	{
		UObject* MeshValue = MeshProperty->GetObjectPropertyValue_InContainer(Actor);
		UE_LOG(LogRureal, Log, TEXT("Script smoke: default component property Mesh=%s."),
			MeshValue != nullptr ? *MeshValue->GetName() : TEXT("<null>"));

		if (UFunction* MeshValidFunction = ScriptClass->FindFunctionByName(TEXT("MeshValid")))
		{
			if (FBoolProperty* ReturnProperty = FindFProperty<FBoolProperty>(MeshValidFunction, TEXT("ReturnValue")))
			{
				alignas(16) uint8 ParameterBuffer[64] = {};
				Actor->ProcessEvent(MeshValidFunction, ParameterBuffer);
				UE_LOG(LogRureal, Log, TEXT("Script smoke: MeshValid() returned %s."),
					ReturnProperty->GetPropertyValue_InContainer(ParameterBuffer) ? TEXT("true") : TEXT("false"));
			}
		}

		if (FWeakObjectProperty* WeakProperty = FindFProperty<FWeakObjectProperty>(ScriptClass, TEXT("WeakMesh")))
		{
			WeakProperty->SetObjectPropertyValue_InContainer(Actor, MeshValue);
			if (UFunction* WeakProbe = ScriptClass->FindFunctionByName(TEXT("WeakProbe")))
			{
				if (FBoolProperty* ReturnProperty = FindFProperty<FBoolProperty>(WeakProbe, TEXT("ReturnValue")))
				{
					alignas(16) uint8 ParameterBuffer[64] = {};
					Actor->ProcessEvent(WeakProbe, ParameterBuffer);
					UE_LOG(LogRureal, Log, TEXT("Script smoke: WeakProbe() returned %s."),
						ReturnProperty->GetPropertyValue_InContainer(ParameterBuffer) ? TEXT("true") : TEXT("false"));
				}
			}
		}

		if (FLazyObjectProperty* LazyProperty = FindFProperty<FLazyObjectProperty>(ScriptClass, TEXT("LazyMesh")))
		{
			LazyProperty->SetObjectPropertyValue_InContainer(Actor, MeshValue);
			if (UFunction* LazyProbe = ScriptClass->FindFunctionByName(TEXT("LazyProbe")))
			{
				if (FBoolProperty* ReturnProperty = FindFProperty<FBoolProperty>(LazyProbe, TEXT("ReturnValue")))
				{
					alignas(16) uint8 ParameterBuffer[64] = {};
					Actor->ProcessEvent(LazyProbe, ParameterBuffer);
					UE_LOG(LogRureal, Log, TEXT("Script smoke: LazyProbe() returned %s."),
						ReturnProperty->GetPropertyValue_InContainer(ParameterBuffer) ? TEXT("true") : TEXT("false"));
				}
			}
		}
	}

	if (FIntProperty* CounterProperty = FindFProperty<FIntProperty>(ScriptClass, TEXT("counter")))
	{
		const int32 DefaultValue = CounterProperty->GetPropertyValue_InContainer(ScriptClass->GetDefaultObject());
		const int32 InstanceValue = CounterProperty->GetPropertyValue_InContainer(Actor);
		CounterProperty->SetPropertyValue_InContainer(Actor, 42);
		const int32 UpdatedValue = CounterProperty->GetPropertyValue_InContainer(Actor);
		UE_LOG(LogRureal, Log, TEXT("Script smoke: property counter CDO=%d instance=%d updated=%d."), DefaultValue, InstanceValue, UpdatedValue);
		UE_LOG(LogRureal, Log, TEXT("Script smoke: counter repNotify=%s repNotifyFunc=%s."),
			(CounterProperty->PropertyFlags & CPF_RepNotify) != 0 ? TEXT("true") : TEXT("false"),
			*CounterProperty->RepNotifyFunc.ToString());
	}
	else
	{
		UE_LOG(LogRureal, Error, TEXT("Script smoke: property 'counter' was not created."));
	}

	int32 NetPropertyCount = 0;
	for (TFieldIterator<FProperty> It(ScriptClass, EFieldIteratorFlags::ExcludeSuper); It; ++It)
	{
		if ((It->PropertyFlags & CPF_Net) != 0)
		{
			++NetPropertyCount;
		}
	}
	UE_LOG(LogRureal, Log, TEXT("Script smoke: replication netProperties=%d classReps=%d actorReplicates=%s."),
		NetPropertyCount, ScriptClass->ClassReps.Num(), Actor->GetIsReplicated() ? TEXT("true") : TEXT("false"));

	TSharedPtr<FRepLayout> RepLayout = FRepLayout::CreateFromClass(ScriptClass);
	UE_LOG(LogRureal, Log, TEXT("Script smoke: replication layout=%s."),
		RepLayout.IsValid() ? TEXT("built") : TEXT("failed"));

	if (FProperty* SpeedProperty = FindFProperty<FProperty>(ScriptClass, TEXT("Speed")))
	{
		UE_LOG(LogRureal, Log, TEXT("Script smoke: Speed flags editDefaultsOnly=%s advancedDisplay=%s."),
			(SpeedProperty->PropertyFlags & CPF_DisableEditOnInstance) != 0 ? TEXT("true") : TEXT("false"),
			(SpeedProperty->PropertyFlags & CPF_AdvancedDisplay) != 0 ? TEXT("true") : TEXT("false"));
	}

	if (UFunction* ServerPingFunction = ScriptClass->FindFunctionByName(TEXT("ServerPing")))
	{
		URsFunction* RsServerPing = Cast<URsFunction>(ServerPingFunction);
		const bool bHasValidation = (ServerPingFunction->FunctionFlags & FUNC_NetValidate) != 0
			&& RsServerPing != nullptr
			&& RsServerPing->RustBinding != nullptr
			&& RsServerPing->RustBinding->Validate != nullptr;
		UE_LOG(LogRureal, Log, TEXT("Script smoke: ServerPing flags net=%s server=%s reliable=%s validation=%s."),
			(ServerPingFunction->FunctionFlags & FUNC_Net) != 0 ? TEXT("true") : TEXT("false"),
			(ServerPingFunction->FunctionFlags & FUNC_NetServer) != 0 ? TEXT("true") : TEXT("false"),
			(ServerPingFunction->FunctionFlags & FUNC_NetReliable) != 0 ? TEXT("true") : TEXT("false"),
			bHasValidation ? TEXT("true") : TEXT("false") );

		if (bHasValidation)
		{
			if (FIntProperty* ValueProperty = FindFProperty<FIntProperty>(ServerPingFunction, TEXT("Value")))
			{
				TArray<uint8> ValidationParams;
				ValidationParams.SetNumZeroed(ServerPingFunction->GetStructureSize());
				ServerPingFunction->InitializeStruct(ValidationParams.GetData());

				Rureal::Interop::FRsScriptCallContext ValidationContext;
				ValidationContext.Params = ValidationParams.GetData();
				ValidationContext.ParamOffsets = RsServerPing->RustBinding->ParamOffsets.GetData();
				ValidationContext.ReturnAddress = nullptr;
				ValidationContext.Function = ServerPingFunction;
				const uint64 ObjectId = Rureal::Interop::MakeObjectId(Actor);

				ValueProperty->SetPropertyValue_InContainer(ValidationParams.GetData(), -1);
				const int32 Rejected = RsServerPing->RustBinding->Validate(ObjectId, &ValidationContext);
				ValueProperty->SetPropertyValue_InContainer(ValidationParams.GetData(), 5);
				const int32 Accepted = RsServerPing->RustBinding->Validate(ObjectId, &ValidationContext);
				UE_LOG(LogRureal, Log, TEXT("Script smoke: ServerPing validation rejectedNegative=%s acceptedPositive=%s."),
					Rejected != 0 ? TEXT("true") : TEXT("false"),
					Accepted == 0 ? TEXT("true") : TEXT("false"));
				ServerPingFunction->DestroyStruct(ValidationParams.GetData());
			}
		}
	}

	if (FEnumProperty* ColorProperty = FindFProperty<FEnumProperty>(ScriptClass, TEXT("Color")))
	{
		if (FNumericProperty* Underlying = ColorProperty->GetUnderlyingProperty())
		{
			const int64 DefaultColor = Underlying->GetSignedIntPropertyValue(ColorProperty->ContainerPtrToValuePtr<uint8>(Actor));
			Underlying->SetIntPropertyValue(ColorProperty->ContainerPtrToValuePtr<uint8>(Actor), static_cast<int64>(0));

			if (UFunction* ColorFunction = ScriptClass->FindFunctionByName(TEXT("ColorValue")))
			{
				if (FIntProperty* ReturnProperty = FindFProperty<FIntProperty>(ColorFunction, TEXT("ReturnValue")))
				{
					alignas(16) uint8 ParameterBuffer[64] = {};
					Actor->ProcessEvent(ColorFunction, ParameterBuffer);
					UE_LOG(LogRureal, Log, TEXT("Script smoke: enum default=%d updated ColorValue=%d."),
						static_cast<int32>(DefaultColor), ReturnProperty->GetPropertyValue_InContainer(ParameterBuffer));
				}
			}
		}
	}

	if (RepLayout.IsValid())
	{
		AActor* ReplicationSource = World->SpawnActor<AActor>(ScriptClass, FTransform::Identity, SpawnParameters);
		AActor* ReplicationTarget = World->SpawnActor<AActor>(ScriptClass, FTransform::Identity, SpawnParameters);
		if (ReplicationSource != nullptr && ReplicationTarget != nullptr)
		{
			if (FIntProperty* CounterProperty = FindFProperty<FIntProperty>(ScriptClass, TEXT("counter")))
			{
				CounterProperty->SetPropertyValue_InContainer(ReplicationSource, 123);

				FNetBitWriter Writer(nullptr, 4096);
				RepLayout->SerializeObjectReplicatedProperties(ReplicationSource, Writer);
				FNetBitReader Reader(nullptr, Writer.GetData(), Writer.GetNumBits());
				RepLayout->SerializeObjectReplicatedProperties(ReplicationTarget, Reader);

				const int32 Received = CounterProperty->GetPropertyValue_InContainer(ReplicationTarget);
				UE_LOG(LogRureal, Log, TEXT("Script smoke: replication roundtrip source=123 target=%d readerError=%s."),
					Received, Reader.IsError() ? TEXT("true") : TEXT("false"));
			}
		}
		if (ReplicationSource != nullptr)
		{
			ReplicationSource->Destroy();
		}
		if (ReplicationTarget != nullptr)
		{
			ReplicationTarget->Destroy();
		}
	}

	if (FArrayProperty* NumbersProperty = FindFProperty<FArrayProperty>(ScriptClass, TEXT("Numbers")))
	{
		if (FIntProperty* Inner = CastField<FIntProperty>(NumbersProperty->Inner))
		{
			FScriptArrayHelper Helper(NumbersProperty, NumbersProperty->ContainerPtrToValuePtr<void>(Actor));
			Helper.Resize(3);
			Inner->SetPropertyValue_InContainer(Helper.GetRawPtr(0), 4);
			Inner->SetPropertyValue_InContainer(Helper.GetRawPtr(1), 5);
			Inner->SetPropertyValue_InContainer(Helper.GetRawPtr(2), 6);

			if (UFunction* SumFunction = ScriptClass->FindFunctionByName(TEXT("SumNumbers")))
			{
				if (FIntProperty* ReturnProperty = FindFProperty<FIntProperty>(SumFunction, TEXT("ReturnValue")))
				{
					alignas(16) uint8 ParameterBuffer[64] = {};
					Actor->ProcessEvent(SumFunction, ParameterBuffer);
					UE_LOG(LogRureal, Log, TEXT("Script smoke: SumNumbers() returned %d."), ReturnProperty->GetPropertyValue_InContainer(ParameterBuffer));
				}
			}

			if (UFunction* PushFunction = ScriptClass->FindFunctionByName(TEXT("PushNumber")))
			{
				FIntProperty* ValueProperty = FindFProperty<FIntProperty>(PushFunction, TEXT("Value"));
				FIntProperty* ReturnProperty = FindFProperty<FIntProperty>(PushFunction, TEXT("ReturnValue"));
				if (ValueProperty != nullptr && ReturnProperty != nullptr)
				{
					alignas(16) uint8 ParameterBuffer[64] = {};
					ValueProperty->SetPropertyValue_InContainer(ParameterBuffer, 7);
					Actor->ProcessEvent(PushFunction, ParameterBuffer);
					UE_LOG(LogRureal, Log, TEXT("Script smoke: PushNumber(7) returned %d, engine length=%d."),
						ReturnProperty->GetPropertyValue_InContainer(ParameterBuffer),
						Helper.Num());
				}
			}
		}
	}

	if (FStructProperty* PointProperty = FindFProperty<FStructProperty>(ScriptClass, TEXT("Point")))
	{
		if (PointProperty->Struct != nullptr)
		{
			FFloatProperty* XProperty = FindFProperty<FFloatProperty>(PointProperty->Struct, TEXT("X"));
			FFloatProperty* YProperty = FindFProperty<FFloatProperty>(PointProperty->Struct, TEXT("Y"));
			if (XProperty != nullptr && YProperty != nullptr)
			{
				void* StructData = PointProperty->ContainerPtrToValuePtr<void>(Actor);
				UE_LOG(LogRureal, Log, TEXT("Script smoke: struct defaults Point=(%.2f, %.2f)."),
					XProperty->GetPropertyValue_InContainer(StructData),
					YProperty->GetPropertyValue_InContainer(StructData));
				XProperty->SetPropertyValue_InContainer(StructData, 1.5f);
				YProperty->SetPropertyValue_InContainer(StructData, 2.5f);

				if (UFunction* SumFunction = ScriptClass->FindFunctionByName(TEXT("PointSum")))
				{
					if (FFloatProperty* ReturnProperty = FindFProperty<FFloatProperty>(SumFunction, TEXT("ReturnValue")))
					{
						alignas(16) uint8 ParameterBuffer[64] = {};
						Actor->ProcessEvent(SumFunction, ParameterBuffer);
						UE_LOG(LogRureal, Log, TEXT("Script smoke: PointSum() returned %.2f."), ReturnProperty->GetPropertyValue_InContainer(ParameterBuffer));
					}
				}

				if (UFunction* MoveFunction = ScriptClass->FindFunctionByName(TEXT("MovePoint")))
				{
					FFloatProperty* DeltaX = FindFProperty<FFloatProperty>(MoveFunction, TEXT("DeltaX"));
					FFloatProperty* DeltaY = FindFProperty<FFloatProperty>(MoveFunction, TEXT("DeltaY"));
					FFloatProperty* ReturnProperty = FindFProperty<FFloatProperty>(MoveFunction, TEXT("ReturnValue"));
					if (DeltaX != nullptr && DeltaY != nullptr && ReturnProperty != nullptr)
					{
						alignas(16) uint8 ParameterBuffer[64] = {};
						DeltaX->SetPropertyValue_InContainer(ParameterBuffer, 1.0f);
						DeltaY->SetPropertyValue_InContainer(ParameterBuffer, 1.0f);
						Actor->ProcessEvent(MoveFunction, ParameterBuffer);
						UE_LOG(LogRureal, Log, TEXT("Script smoke: MovePoint(1,1) returned %.2f, engine=(%.2f, %.2f)."),
							ReturnProperty->GetPropertyValue_InContainer(ParameterBuffer),
							XProperty->GetPropertyValue_InContainer(StructData),
							YProperty->GetPropertyValue_InContainer(StructData));
					}
				}
			}
		}
	}

	if (FStructProperty* NestedProperty = FindFProperty<FStructProperty>(ScriptClass, TEXT("Nested")))
	{
		if (NestedProperty->Struct != nullptr)
		{
			FStructProperty* InnerProperty = FindFProperty<FStructProperty>(NestedProperty->Struct, TEXT("Inner"));
			if (InnerProperty != nullptr && InnerProperty->Struct != nullptr)
			{
				void* NestedData = NestedProperty->ContainerPtrToValuePtr<void>(Actor);
				void* InnerData = InnerProperty->ContainerPtrToValuePtr<void>(NestedData);
				if (FFloatProperty* XProperty = FindFProperty<FFloatProperty>(InnerProperty->Struct, TEXT("X")))
				{
					XProperty->SetPropertyValue_InContainer(InnerData, 7.0f);
				}
				if (FFloatProperty* YProperty = FindFProperty<FFloatProperty>(InnerProperty->Struct, TEXT("Y")))
				{
					YProperty->SetPropertyValue_InContainer(InnerData, 8.0f);
				}

				if (UFunction* SumFunction = ScriptClass->FindFunctionByName(TEXT("NestedSum")))
				{
					if (FDoubleProperty* ReturnProperty = FindFProperty<FDoubleProperty>(SumFunction, TEXT("ReturnValue")))
					{
						alignas(16) uint8 ParameterBuffer[64] = {};
						Actor->ProcessEvent(SumFunction, ParameterBuffer);
						UE_LOG(LogRureal, Log, TEXT("Script smoke: NestedSum() returned %.2f."), ReturnProperty->GetPropertyValue_InContainer(ParameterBuffer));
					}
				}
			}
		}
	}

	if (FStructProperty* BagProperty = FindFProperty<FStructProperty>(ScriptClass, TEXT("Bag")))
	{
		if (BagProperty->Struct != nullptr)
		{
			FArrayProperty* ValuesProperty = FindFProperty<FArrayProperty>(BagProperty->Struct, TEXT("Values"));
			FIntProperty* ValueInner = ValuesProperty != nullptr ? CastField<FIntProperty>(ValuesProperty->Inner) : nullptr;
			if (ValuesProperty != nullptr && ValueInner != nullptr)
			{
				void* BagData = BagProperty->ContainerPtrToValuePtr<void>(Actor);
				if (FStrProperty* LabelProperty = FindFProperty<FStrProperty>(BagProperty->Struct, TEXT("Label")))
				{
					UE_LOG(LogRureal, Log, TEXT("Script smoke: struct string default Bag.Label='%s'."),
						*LabelProperty->GetPropertyValue_InContainer(BagData));
				}
				FScriptArrayHelper Helper(ValuesProperty, ValuesProperty->ContainerPtrToValuePtr<void>(BagData));
				Helper.Resize(2);
				ValueInner->SetPropertyValue(Helper.GetRawPtr(0), 3);
				ValueInner->SetPropertyValue(Helper.GetRawPtr(1), 4);

				if (UFunction* SumFunction = ScriptClass->FindFunctionByName(TEXT("BagSum")))
				{
					if (FIntProperty* ReturnProperty = FindFProperty<FIntProperty>(SumFunction, TEXT("ReturnValue")))
					{
						alignas(16) uint8 ParameterBuffer[64] = {};
						Actor->ProcessEvent(SumFunction, ParameterBuffer);
						UE_LOG(LogRureal, Log, TEXT("Script smoke: BagSum() returned %d."), ReturnProperty->GetPropertyValue_InContainer(ParameterBuffer));
					}
				}
			}
		}
	}

	if (FMapProperty* ScoresProperty = FindFProperty<FMapProperty>(ScriptClass, TEXT("Scores")))
	{
		if (const FIntProperty* KeyProperty = CastField<FIntProperty>(ScoresProperty->GetKeyProperty()); KeyProperty != nullptr)
		{
			if (const FIntProperty* ValueProperty = CastField<FIntProperty>(ScoresProperty->GetValueProperty()); ValueProperty != nullptr)
			{
				FScriptMapHelper Helper(ScoresProperty, ScoresProperty->ContainerPtrToValuePtr<void>(Actor));
				int32 Key = 1;
				int32 Value = 10;
				Helper.AddPair(&Key, &Value);
				Key = 2;
				Value = 20;
				Helper.AddPair(&Key, &Value);

				if (UFunction* SumFunction = ScriptClass->FindFunctionByName(TEXT("MapSum")))
				{
					if (FIntProperty* ReturnProperty = FindFProperty<FIntProperty>(SumFunction, TEXT("ReturnValue")))
					{
						alignas(16) uint8 ParameterBuffer[64] = {};
						Actor->ProcessEvent(SumFunction, ParameterBuffer);
						UE_LOG(LogRureal, Log, TEXT("Script smoke: MapSum() returned %d."), ReturnProperty->GetPropertyValue_InContainer(ParameterBuffer));
					}
				}

				if (UFunction* InsertFunction = ScriptClass->FindFunctionByName(TEXT("MapInsert")))
				{
					FIntProperty* KeyParam = FindFProperty<FIntProperty>(InsertFunction, TEXT("Key"));
					FIntProperty* ValueParam = FindFProperty<FIntProperty>(InsertFunction, TEXT("Value"));
					FIntProperty* ReturnProperty = FindFProperty<FIntProperty>(InsertFunction, TEXT("ReturnValue"));
					if (KeyParam != nullptr && ValueParam != nullptr && ReturnProperty != nullptr)
					{
						alignas(16) uint8 ParameterBuffer[64] = {};
						KeyParam->SetPropertyValue_InContainer(ParameterBuffer, 3);
						ValueParam->SetPropertyValue_InContainer(ParameterBuffer, 30);
						Actor->ProcessEvent(InsertFunction, ParameterBuffer);
						UE_LOG(LogRureal, Log, TEXT("Script smoke: MapInsert(3,30) returned %d, engine size=%d."),
							ReturnProperty->GetPropertyValue_InContainer(ParameterBuffer), Helper.Num());
					}
				}
			}
		}
	}

	if (FSetProperty* TagsProperty = FindFProperty<FSetProperty>(ScriptClass, TEXT("Tags")))
	{
		if (const FIntProperty* ElementProperty = CastField<FIntProperty>(TagsProperty->GetElementProperty()); ElementProperty != nullptr)
		{
			FScriptSetHelper Helper(TagsProperty, TagsProperty->ContainerPtrToValuePtr<void>(Actor));
			int32 Element = 3;
			Helper.AddElement(&Element);
			Element = 4;
			Helper.AddElement(&Element);

			if (UFunction* SumFunction = ScriptClass->FindFunctionByName(TEXT("SetSum")))
			{
				if (FIntProperty* ReturnProperty = FindFProperty<FIntProperty>(SumFunction, TEXT("ReturnValue")))
				{
					alignas(16) uint8 ParameterBuffer[64] = {};
					Actor->ProcessEvent(SumFunction, ParameterBuffer);
					UE_LOG(LogRureal, Log, TEXT("Script smoke: SetSum() returned %d."), ReturnProperty->GetPropertyValue_InContainer(ParameterBuffer));
				}
			}

			if (UFunction* InsertFunction = ScriptClass->FindFunctionByName(TEXT("SetInsert")))
			{
				FIntProperty* ValueParam = FindFProperty<FIntProperty>(InsertFunction, TEXT("Value"));
				FIntProperty* ReturnProperty = FindFProperty<FIntProperty>(InsertFunction, TEXT("ReturnValue"));
				if (ValueParam != nullptr && ReturnProperty != nullptr)
				{
					alignas(16) uint8 ParameterBuffer[64] = {};
					ValueParam->SetPropertyValue_InContainer(ParameterBuffer, 5);
					Actor->ProcessEvent(InsertFunction, ParameterBuffer);
					UE_LOG(LogRureal, Log, TEXT("Script smoke: SetInsert(5) returned %d, engine size=%d."),
						ReturnProperty->GetPropertyValue_InContainer(ParameterBuffer), Helper.Num());
				}
			}
		}
	}

	if (FArrayProperty* NestedNumbersProperty = FindFProperty<FArrayProperty>(ScriptClass, TEXT("NestedNumbers")))
	{
		if (FArrayProperty* InnerArray = CastField<FArrayProperty>(NestedNumbersProperty->Inner))
		{
			if (FIntProperty* Inner = CastField<FIntProperty>(InnerArray->Inner))
			{
				FScriptArrayHelper OuterHelper(NestedNumbersProperty, NestedNumbersProperty->ContainerPtrToValuePtr<void>(Actor));
				OuterHelper.Resize(2);

				const int32 Values[] = {1, 2, 3, 4, 5, 6};
				int32 ValueIndex = 0;
				for (int32 Row = 0; Row < 2; ++Row)
				{
					FScriptArrayHelper RowHelper(InnerArray, OuterHelper.GetRawPtr(Row));
					RowHelper.Resize(3);
					for (int32 Column = 0; Column < 3; ++Column)
					{
						Inner->SetPropertyValue(RowHelper.GetRawPtr(Column), Values[ValueIndex++]);
					}
				}

				if (UFunction* SumFunction = ScriptClass->FindFunctionByName(TEXT("NestedNumbersSum")))
				{
					if (FIntProperty* ReturnProperty = FindFProperty<FIntProperty>(SumFunction, TEXT("ReturnValue")))
					{
						alignas(16) uint8 ParameterBuffer[64] = {};
						Actor->ProcessEvent(SumFunction, ParameterBuffer);
						UE_LOG(LogRureal, Log, TEXT("Script smoke: NestedNumbersSum() returned %d."), ReturnProperty->GetPropertyValue_InContainer(ParameterBuffer));
					}
				}
			}
		}
	}

	if (FMapProperty* GroupedScoresProperty = FindFProperty<FMapProperty>(ScriptClass, TEXT("GroupedScores")))
	{
		FIntProperty* KeyProperty = CastField<FIntProperty>(GroupedScoresProperty->KeyProp);
		FArrayProperty* ValueProperty = CastField<FArrayProperty>(GroupedScoresProperty->ValueProp);
		FIntProperty* ValueInner = ValueProperty != nullptr ? CastField<FIntProperty>(ValueProperty->Inner) : nullptr;
		if (KeyProperty != nullptr && ValueProperty != nullptr && ValueInner != nullptr)
		{
			FScriptMapHelper Helper(GroupedScoresProperty, GroupedScoresProperty->ContainerPtrToValuePtr<void>(Actor));
			for (int32 Group = 0; Group < 2; ++Group)
			{
				int32 Key = Group + 1;
				void* ValueData = ValueProperty->AllocateAndInitializeValue();
				FScriptArrayHelper ValueHelper(ValueProperty, ValueData);
				ValueHelper.Resize(2);
				ValueInner->SetPropertyValue(ValueHelper.GetRawPtr(0), 10 + Group * 20);
				ValueInner->SetPropertyValue(ValueHelper.GetRawPtr(1), 20 + Group * 20);
				Helper.AddPair(&Key, ValueData);
				ValueProperty->DestroyAndFreeValue(ValueData);
			}

			if (UFunction* SumFunction = ScriptClass->FindFunctionByName(TEXT("GroupedScoresSum")))
			{
				if (FIntProperty* ReturnProperty = FindFProperty<FIntProperty>(SumFunction, TEXT("ReturnValue")))
				{
					alignas(16) uint8 ParameterBuffer[64] = {};
					Actor->ProcessEvent(SumFunction, ParameterBuffer);
					UE_LOG(LogRureal, Log, TEXT("Script smoke: GroupedScoresSum() returned %d."), ReturnProperty->GetPropertyValue_InContainer(ParameterBuffer));
				}
			}
		}
	}

	if (FArrayProperty* ScoreGroupsProperty = FindFProperty<FArrayProperty>(ScriptClass, TEXT("ScoreGroups")))
	{
		FMapProperty* InnerMap = CastField<FMapProperty>(ScoreGroupsProperty->Inner);
		FIntProperty* KeyProperty = InnerMap != nullptr ? CastField<FIntProperty>(InnerMap->KeyProp) : nullptr;
		FIntProperty* ValueProperty = InnerMap != nullptr ? CastField<FIntProperty>(InnerMap->ValueProp) : nullptr;
		if (InnerMap != nullptr && KeyProperty != nullptr && ValueProperty != nullptr)
		{
			FScriptArrayHelper OuterHelper(ScoreGroupsProperty, ScoreGroupsProperty->ContainerPtrToValuePtr<void>(Actor));
			OuterHelper.Resize(2);

			FScriptMapHelper First(InnerMap, OuterHelper.GetRawPtr(0));
			int32 Key = 1;
			int32 Value = 5;
			First.AddPair(&Key, &Value);
			Key = 2;
			Value = 7;
			First.AddPair(&Key, &Value);

			FScriptMapHelper Second(InnerMap, OuterHelper.GetRawPtr(1));
			Key = 3;
			Value = 10;
			Second.AddPair(&Key, &Value);

			if (UFunction* SumFunction = ScriptClass->FindFunctionByName(TEXT("ScoreGroupsSum")))
			{
				if (FIntProperty* ReturnProperty = FindFProperty<FIntProperty>(SumFunction, TEXT("ReturnValue")))
				{
					alignas(16) uint8 ParameterBuffer[64] = {};
					Actor->ProcessEvent(SumFunction, ParameterBuffer);
					UE_LOG(LogRureal, Log, TEXT("Script smoke: ScoreGroupsSum() returned %d."), ReturnProperty->GetPropertyValue_InContainer(ParameterBuffer));
				}
			}
		}
	}

	if (FArrayProperty* PointsProperty = FindFProperty<FArrayProperty>(ScriptClass, TEXT("Points")))
	{
		FStructProperty* PointElement = CastField<FStructProperty>(PointsProperty->Inner);
		if (PointElement != nullptr && PointElement->Struct != nullptr)
		{
			FFloatProperty* XProperty = FindFProperty<FFloatProperty>(PointElement->Struct, TEXT("X"));
			FFloatProperty* YProperty = FindFProperty<FFloatProperty>(PointElement->Struct, TEXT("Y"));
			if (XProperty != nullptr && YProperty != nullptr)
			{
				FScriptArrayHelper Helper(PointsProperty, PointsProperty->ContainerPtrToValuePtr<void>(Actor));
				Helper.Resize(2);
				XProperty->SetPropertyValue_InContainer(Helper.GetRawPtr(0), 1.0f);
				YProperty->SetPropertyValue_InContainer(Helper.GetRawPtr(0), 2.0f);
				XProperty->SetPropertyValue_InContainer(Helper.GetRawPtr(1), 3.0f);
				YProperty->SetPropertyValue_InContainer(Helper.GetRawPtr(1), 4.0f);

				if (UFunction* SumFunction = ScriptClass->FindFunctionByName(TEXT("PointsSum")))
				{
					if (FDoubleProperty* ReturnProperty = FindFProperty<FDoubleProperty>(SumFunction, TEXT("ReturnValue")))
					{
						alignas(16) uint8 ParameterBuffer[64] = {};
						Actor->ProcessEvent(SumFunction, ParameterBuffer);
						UE_LOG(LogRureal, Log, TEXT("Script smoke: PointsSum() returned %.2f."), ReturnProperty->GetPropertyValue_InContainer(ParameterBuffer));
					}
				}
			}
		}
	}

	if (FMapProperty* PointMapProperty = FindFProperty<FMapProperty>(ScriptClass, TEXT("PointMap")))
	{
		FIntProperty* KeyProperty = CastField<FIntProperty>(PointMapProperty->KeyProp);
		FStructProperty* ValueProperty = CastField<FStructProperty>(PointMapProperty->ValueProp);
		if (KeyProperty != nullptr && ValueProperty != nullptr && ValueProperty->Struct != nullptr)
		{
			FFloatProperty* XProperty = FindFProperty<FFloatProperty>(ValueProperty->Struct, TEXT("X"));
			FFloatProperty* YProperty = FindFProperty<FFloatProperty>(ValueProperty->Struct, TEXT("Y"));
			if (XProperty != nullptr && YProperty != nullptr)
			{
				FScriptMapHelper Helper(PointMapProperty, PointMapProperty->ContainerPtrToValuePtr<void>(Actor));
				for (int32 Index = 0; Index < 2; ++Index)
				{
					int32 Key = Index + 1;
					void* ValueData = ValueProperty->AllocateAndInitializeValue();
					XProperty->SetPropertyValue_InContainer(ValueData, static_cast<float>(5 + Index));
					YProperty->SetPropertyValue_InContainer(ValueData, static_cast<float>(6 + Index));
					Helper.AddPair(&Key, ValueData);
					ValueProperty->DestroyAndFreeValue(ValueData);
				}

				if (UFunction* SumFunction = ScriptClass->FindFunctionByName(TEXT("PointMapSum")))
				{
					if (FDoubleProperty* ReturnProperty = FindFProperty<FDoubleProperty>(SumFunction, TEXT("ReturnValue")))
					{
						alignas(16) uint8 ParameterBuffer[64] = {};
						Actor->ProcessEvent(SumFunction, ParameterBuffer);
						UE_LOG(LogRureal, Log, TEXT("Script smoke: PointMapSum() returned %.2f."), ReturnProperty->GetPropertyValue_InContainer(ParameterBuffer));
					}
				}
			}
		}
	}

	if (UFunction* PrintFunction = ScriptClass->FindFunctionByName(TEXT("PrintProbe")))
	{
		if (FDoubleProperty* ReturnProperty = FindFProperty<FDoubleProperty>(PrintFunction, TEXT("ReturnValue")))
		{
			alignas(16) uint8 ParameterBuffer[64] = {};
			Actor->ProcessEvent(PrintFunction, ParameterBuffer);
			UE_LOG(LogRureal, Log, TEXT("Script smoke: PrintProbe() returned %.1f."), ReturnProperty->GetPropertyValue_InContainer(ParameterBuffer));
		}
	}

	if (UFunction* NameFunction = ScriptClass->FindFunctionByName(TEXT("FnameProbe")))
	{
		if (FDoubleProperty* ReturnProperty = FindFProperty<FDoubleProperty>(NameFunction, TEXT("ReturnValue")))
		{
			alignas(16) uint8 ParameterBuffer[64] = {};
			Actor->ProcessEvent(NameFunction, ParameterBuffer);
			UE_LOG(LogRureal, Log, TEXT("Script smoke: FnameProbe() returned %.1f."), ReturnProperty->GetPropertyValue_InContainer(ParameterBuffer));
		}
	}

	if (UFunction* DeferFunction = ScriptClass->FindFunctionByName(TEXT("DeferProbe")))
	{
		if (FBoolProperty* ReturnProperty = FindFProperty<FBoolProperty>(DeferFunction, TEXT("ReturnValue")))
		{
			alignas(16) uint8 ParameterBuffer[64] = {};
			Actor->ProcessEvent(DeferFunction, ParameterBuffer);
			UE_LOG(LogRureal, Log, TEXT("Script smoke: DeferProbe() returned %s."), ReturnProperty->GetPropertyValue_InContainer(ParameterBuffer) ? TEXT("true") : TEXT("false"));
		}
	}

	if (UFunction* AsyncFunction = ScriptClass->FindFunctionByName(TEXT("AsyncProbe")))
	{
		if (FBoolProperty* ReturnProperty = FindFProperty<FBoolProperty>(AsyncFunction, TEXT("ReturnValue")))
		{
			alignas(16) uint8 ParameterBuffer[64] = {};
			Actor->ProcessEvent(AsyncFunction, ParameterBuffer);
			UE_LOG(LogRureal, Log, TEXT("Script smoke: AsyncProbe() returned %s."), ReturnProperty->GetPropertyValue_InContainer(ParameterBuffer) ? TEXT("true") : TEXT("false"));
		}
	}

	if (UFunction* BenchFunction = ScriptClass->FindFunctionByName(TEXT("BenchEngineCalls")))
	{
		FIntProperty* IterationsProperty = FindFProperty<FIntProperty>(BenchFunction, TEXT("Iterations"));
		FIntProperty* ReturnProperty = FindFProperty<FIntProperty>(BenchFunction, TEXT("ReturnValue"));
		if (IterationsProperty != nullptr && ReturnProperty != nullptr)
		{
			alignas(16) uint8 ParameterBuffer[64] = {};
			const int32 Iterations = 10000;
			IterationsProperty->SetPropertyValue_InContainer(ParameterBuffer, Iterations);
			const double Start = FPlatformTime::Seconds();
			Actor->ProcessEvent(BenchFunction, ParameterBuffer);
			const double Elapsed = FPlatformTime::Seconds() - Start;
			UE_LOG(LogRureal, Log, TEXT("Script smoke: BenchEngineCalls %d iterations in %.4fs (successes=%d)."),
				Iterations, Elapsed, ReturnProperty->GetPropertyValue_InContainer(ParameterBuffer));
		}
	}

	if (UFunction* BoundsFunction = ScriptClass->FindFunctionByName(TEXT("ActorBounds")))
	{
		if (FDoubleProperty* ReturnProperty = FindFProperty<FDoubleProperty>(BoundsFunction, TEXT("ReturnValue")))
		{
			alignas(16) uint8 ParameterBuffer[64] = {};
			Actor->ProcessEvent(BoundsFunction, ParameterBuffer);
			UE_LOG(LogRureal, Log, TEXT("Script smoke: ActorBounds() returned %.3f."), ReturnProperty->GetPropertyValue_InContainer(ParameterBuffer));
		}
	}

	if (UFunction* ProbeFunction = ScriptClass->FindFunctionByName(TEXT("ActorProbe")))
	{
		if (FDoubleProperty* ReturnProperty = FindFProperty<FDoubleProperty>(ProbeFunction, TEXT("ReturnValue")))
		{
			alignas(16) uint8 ParameterBuffer[64] = {};
			Actor->ProcessEvent(ProbeFunction, ParameterBuffer);
			UE_LOG(LogRureal, Log, TEXT("Script smoke: ActorProbe() returned %.3f."),
				ReturnProperty->GetPropertyValue_InContainer(ParameterBuffer));
		}
	}

	if (UFunction* PingFunction = ScriptClass->FindFunctionByName(TEXT("Ping")))
	{
		Actor->ProcessEvent(PingFunction, nullptr);
	}

	if (UFunction* AddFunction = ScriptClass->FindFunctionByName(TEXT("AddToCounter")))
	{
		FIntProperty* AmountProperty = FindFProperty<FIntProperty>(AddFunction, TEXT("Amount"));
		FIntProperty* ReturnProperty = FindFProperty<FIntProperty>(AddFunction, TEXT("ReturnValue"));
		if (AmountProperty != nullptr && ReturnProperty != nullptr)
		{
			alignas(16) uint8 ParameterBuffer[64] = {};
			AmountProperty->SetPropertyValue_InContainer(ParameterBuffer, 35);
			Actor->ProcessEvent(AddFunction, ParameterBuffer);
			const int32 ReturnValue = ReturnProperty->GetPropertyValue_InContainer(ParameterBuffer);
			UE_LOG(LogRureal, Log, TEXT("Script smoke: AddToCounter(35) returned %d."), ReturnValue);
		}
	}

	if (UFunction* ExportFunction = ScriptClass->FindFunctionByName(TEXT("ExportCounter")))
	{
		FIntProperty* OutCounterProperty = FindFProperty<FIntProperty>(ExportFunction, TEXT("OutCounter"));
		FIntProperty* ReturnProperty = FindFProperty<FIntProperty>(ExportFunction, TEXT("ReturnValue"));
		if (OutCounterProperty != nullptr && ReturnProperty != nullptr)
		{
			alignas(16) uint8 ParameterBuffer[64] = {};
			OutCounterProperty->SetPropertyValue_InContainer(ParameterBuffer, -1);
			Actor->ProcessEvent(ExportFunction, ParameterBuffer);
			const int32 OutValue = OutCounterProperty->GetPropertyValue_InContainer(ParameterBuffer);
			const int32 ReturnValue = ReturnProperty->GetPropertyValue_InContainer(ParameterBuffer);
			UE_LOG(LogRureal, Log, TEXT("Script smoke: ExportCounter() out=%d return=%d."), OutValue, ReturnValue);
		}
	}

	if (UFunction* PanicFunction = ScriptClass->FindFunctionByName(TEXT("PanicProbe")))
	{
		alignas(16) uint8 ParameterBuffer[64] = {};
		Actor->ProcessEvent(PanicFunction, ParameterBuffer);
		UE_LOG(LogRureal, Log, TEXT("Script smoke: PanicProbe() returned after contained panic."));
	}

	UE_LOG(LogRureal, Log, TEXT("Script smoke: class implements %d interface(s)."), ScriptClass->Interfaces.Num());

	if (FInterfaceProperty* InterfaceProperty = FindFProperty<FInterfaceProperty>(ScriptClass, TEXT("InterfaceRef")))
	{
		FScriptInterface InterfaceValue;
		InterfaceValue.SetObject(Actor);
		InterfaceValue.SetInterface(Actor);
		InterfaceProperty->SetPropertyValue_InContainer(Actor, InterfaceValue);

		if (UFunction* ValidFunction = ScriptClass->FindFunctionByName(TEXT("InterfaceRefValid")))
		{
			if (FBoolProperty* ReturnProperty = FindFProperty<FBoolProperty>(ValidFunction, TEXT("ReturnValue")))
			{
				alignas(16) uint8 ParameterBuffer[64] = {};
				Actor->ProcessEvent(ValidFunction, ParameterBuffer);
				UE_LOG(LogRureal, Log, TEXT("Script smoke: InterfaceRefValid() returned %s."),
					ReturnProperty->GetPropertyValue_InContainer(ParameterBuffer) ? TEXT("true") : TEXT("false"));
			}
		}
	}

	if (UFunction* InterfaceCallFunction = ScriptClass->FindFunctionByName(TEXT("InterfaceCallProbe")))
	{
		if (FIntProperty* ReturnProperty = FindFProperty<FIntProperty>(InterfaceCallFunction, TEXT("ReturnValue")))
		{
			alignas(16) uint8 ParameterBuffer[64] = {};
			Actor->ProcessEvent(InterfaceCallFunction, ParameterBuffer);
			const int32 Value = ReturnProperty->GetPropertyValue_InContainer(ParameterBuffer);
			UE_LOG(LogRureal, Log, TEXT("Script smoke: InterfaceCallProbe() returned %d%s."), Value,
				Value == -1 ? TEXT(" (reentrant self-call rejected)") : TEXT(""));
		}
	}

	if (UFunction* InterfaceFunction = ScriptClass->FindFunctionByName(TEXT("InterfacePing")))
	{
		FIntProperty* ValueProperty = FindFProperty<FIntProperty>(InterfaceFunction, TEXT("Value"));
		FIntProperty* ReturnProperty = FindFProperty<FIntProperty>(InterfaceFunction, TEXT("ReturnValue"));
		if (ValueProperty != nullptr && ReturnProperty != nullptr)
		{
			alignas(16) uint8 ParameterBuffer[64] = {};
			ValueProperty->SetPropertyValue_InContainer(ParameterBuffer, 1);
			Actor->ProcessEvent(InterfaceFunction, ParameterBuffer);
			const int32 ReturnValue = ReturnProperty->GetPropertyValue_InContainer(ParameterBuffer);
			UE_LOG(LogRureal, Log, TEXT("Script smoke: InterfacePing(1) returned %d."), ReturnValue);
		}
	}

	if (UFunction* BroadcastFunction = ScriptClass->FindFunctionByName(TEXT("BroadcastTest")))
	{
		URsDelegateTestListener* Listener = NewObject<URsDelegateTestListener>(GetTransientPackage(), NAME_None, RF_Transient);
		Listener->AddToRoot();

		if (FMulticastDelegateProperty* DelegateProperty = FindFProperty<FMulticastDelegateProperty>(ScriptClass, TEXT("OnTest")))
		{
			if (const FMulticastScriptDelegate* Existing = DelegateProperty->GetMulticastDelegate(
				DelegateProperty->ContainerPtrToValuePtr<uint8>(Actor)))
			{
				UE_LOG(LogRureal, Log, TEXT("Script smoke: reverse delegate bound=%s."), Existing->IsBound() ? TEXT("yes") : TEXT("no"));
				int32 Value = 77;
				Existing->ProcessDelegate<UObject>(&Value);
			}

			if (UFunction* HitsFunction = ScriptClass->FindFunctionByName(TEXT("DelegateHits")))
			{
				if (FIntProperty* ReturnProperty = FindFProperty<FIntProperty>(HitsFunction, TEXT("ReturnValue")))
				{
					alignas(16) uint8 ParameterBuffer[64] = {};
					Actor->ProcessEvent(HitsFunction, ParameterBuffer);
					UE_LOG(LogRureal, Log, TEXT("Script smoke: DelegateHits() after reverse broadcast = %d."), ReturnProperty->GetPropertyValue_InContainer(ParameterBuffer));
				}
			}

			FScriptDelegate ScriptDelegate;
			ScriptDelegate.BindUFunction(Listener, TEXT("OnTest"));
			void* PropertyValue = DelegateProperty->ContainerPtrToValuePtr<uint8>(Actor);
			DelegateProperty->AddDelegate(ScriptDelegate, nullptr, PropertyValue);

			Actor->ProcessEvent(BroadcastFunction, nullptr);
			UE_LOG(LogRureal, Log, TEXT("Script smoke: delegate broadcast count=%d last=%d."), Listener->Count, Listener->LastValue);

			DelegateProperty->RemoveDelegate(ScriptDelegate, nullptr, PropertyValue);
		}

		Listener->RemoveFromRoot();
	}

	TWeakObjectPtr<AActor> WeakActor(Actor);
	FTimerHandle Handle;
	World->GetTimerManager().SetTimer(Handle, FTimerDelegate::CreateLambda([this, WeakActor]()
	{
		for (const TPair<UClass*, FRsCompiledScriptClass*>& Pair : CompiledClasses)
		{
			if (Pair.Value == nullptr)
			{
				continue;
			}

			for (const FRsRustFunctionBinding* Binding : Pair.Value->FunctionBindings)
			{
				if (Binding != nullptr)
				{
					UE_LOG(LogRureal, Log, TEXT("Script smoke: %s invoked %d time(s)."), *Binding->FunctionName.ToString(), Binding->InvokeCount);
				}
			}
		}

		if (AActor* LiveActor = WeakActor.Get())
		{
			if (UFunction* AsyncHitsFunction = LiveActor->FindFunction(TEXT("AsyncHits")))
			{
				if (FIntProperty* ReturnProperty = FindFProperty<FIntProperty>(AsyncHitsFunction, TEXT("ReturnValue")))
				{
					alignas(16) uint8 ParameterBuffer[64] = {};
					LiveActor->ProcessEvent(AsyncHitsFunction, ParameterBuffer);
					UE_LOG(LogRureal, Log, TEXT("Script smoke: AsyncHits() returned %d."), ReturnProperty->GetPropertyValue_InContainer(ParameterBuffer));
				}
			}

			LiveActor->Destroy();
		}

		RsCollectGarbageNow();
		UE_LOG(LogRureal, Log, TEXT("Script smoke: finished."));
		FPlatformMisc::RequestExit(false);
	}), 1.5f, false);
}

namespace
{
	/** 为运行时诊断定位第一个 Game 或 PIE 世界。 */
	UWorld* FindSmokeWorld()
	{
		if (GEngine == nullptr)
		{
			return nullptr;
		}

		for (const FWorldContext& Context : GEngine->GetWorldContexts())
		{
			if (Context.World() != nullptr
				&& (Context.WorldType == EWorldType::Game || Context.WorldType == EWorldType::PIE))
			{
				return Context.World();
			}
		}

		return nullptr;
	}

	bool SetPointFields(UScriptStruct* Struct, uint8* Data, float X, float Y)
	{
		FFloatProperty* XProperty = FindFProperty<FFloatProperty>(Struct, TEXT("X"));
		FFloatProperty* YProperty = FindFProperty<FFloatProperty>(Struct, TEXT("Y"));
		if (XProperty == nullptr || YProperty == nullptr)
		{
			return false;
		}

		XProperty->SetPropertyValue(XProperty->ContainerPtrToValuePtr<uint8>(Data), X);
		YProperty->SetPropertyValue(YProperty->ContainerPtrToValuePtr<uint8>(Data), Y);
		return true;
	}
}

void FRurealRuntimeHost::RunScriptTypeSmokeTest()
{
	bool bPassed = true;

	UEnum* Enum = FindScriptEnum(FName(TEXT("ETestRustColor")));
	UUserDefinedEnum* UserEnum = Cast<UUserDefinedEnum>(Enum);
	const bool bEnumDefined = UserEnum != nullptr;
	const bool bEnumNames = UserEnum != nullptr && UserEnum->DisplayNameMap.Num() > 0;
	int64 GreenValue = INDEX_NONE;
	if (Enum != nullptr)
	{
		for (int32 Index = 0; Index < Enum->NumEnums(); ++Index)
		{
			const FString ItemName = Enum->GetNameStringByIndex(Index);
			UE_LOG(LogRureal, Log, TEXT("Script types: enum[%d] %s = %lld."),
				Index, *ItemName, static_cast<long long>(Enum->GetValueByIndex(Index)));
			if (ItemName == TEXT("ETestRustColor::Green"))
			{
				GreenValue = Enum->GetValueByIndex(Index);
			}
		}
	}
	const bool bEnumValues = GreenValue == 5;
	bPassed &= bEnumDefined && bEnumNames && bEnumValues;

	UScriptStruct* Struct = FindScriptStruct(FName(TEXT("FTestRustPoint")));
	UUserDefinedStruct* UserStruct = Cast<UUserDefinedStruct>(Struct);
	const bool bStructDefined = UserStruct != nullptr;
	const bool bStructGuid = UserStruct != nullptr && UserStruct->Guid.IsValid();
	const bool bStructStatus = UserStruct != nullptr && UserStruct->Status == UDSS_UpToDate;
	bPassed &= bStructDefined && bStructGuid && bStructStatus;

	URsClass* ScriptClass = FindScriptClass(FName(TEXT("ATestRustActor")));
	UFunction* AddPoints = ScriptClass != nullptr ? ScriptClass->FindFunctionByName(TEXT("AddPoints")) : nullptr;
	FStructProperty* LeftParameter = AddPoints != nullptr ? FindFProperty<FStructProperty>(AddPoints, TEXT("Left")) : nullptr;
	FStructProperty* RightParameter = AddPoints != nullptr ? FindFProperty<FStructProperty>(AddPoints, TEXT("Right")) : nullptr;
	FStructProperty* ReturnParameter = AddPoints != nullptr ? FindFProperty<FStructProperty>(AddPoints, TEXT("ReturnValue")) : nullptr;
	const bool bStructParameters = LeftParameter != nullptr
		&& RightParameter != nullptr
		&& ReturnParameter != nullptr
		&& LeftParameter->Struct == Struct
		&& RightParameter->Struct == Struct
		&& ReturnParameter->Struct == Struct;
	bPassed &= bStructParameters;

	UFunction* TranslatePoint = ScriptClass != nullptr ? ScriptClass->FindFunctionByName(TEXT("TranslatePoint")) : nullptr;
	FStructProperty* PointParameter = TranslatePoint != nullptr ? FindFProperty<FStructProperty>(TranslatePoint, TEXT("Point")) : nullptr;
	FStructProperty* DeltaParameter = TranslatePoint != nullptr ? FindFProperty<FStructProperty>(TranslatePoint, TEXT("Delta")) : nullptr;
	const bool bOutStructParameter = PointParameter != nullptr
		&& DeltaParameter != nullptr
		&& PointParameter->Struct == Struct
		&& DeltaParameter->Struct == Struct
		&& PointParameter->HasAnyPropertyFlags(CPF_OutParm | CPF_ReferenceParm);
	bPassed &= bOutStructParameter;

	FNameProperty* TagProperty = ScriptClass != nullptr ? FindFProperty<FNameProperty>(ScriptClass, TEXT("Tag")) : nullptr;
	const bool bNameProperty = TagProperty != nullptr
		&& TagProperty->GetPropertyValue_InContainer(ScriptClass->GetDefaultObject()).ToString() == TEXT("RurealTag");
	bPassed &= bNameProperty;

	UFunction* TagLen = ScriptClass != nullptr ? ScriptClass->FindFunctionByName(TEXT("TagLen")) : nullptr;
	UFunction* EchoTag = ScriptClass != nullptr ? ScriptClass->FindFunctionByName(TEXT("EchoTag")) : nullptr;
	UFunction* AssignTag = ScriptClass != nullptr ? ScriptClass->FindFunctionByName(TEXT("AssignTag")) : nullptr;

	FClassProperty* ActorClassProperty = ScriptClass != nullptr ? FindFProperty<FClassProperty>(ScriptClass, TEXT("ActorClass")) : nullptr;
	const bool bClassProperty = ActorClassProperty != nullptr
		&& ActorClassProperty->MetaClass == AActor::StaticClass();
	bPassed &= bClassProperty;

	UFunction* ActorClassValid = ScriptClass != nullptr ? ScriptClass->FindFunctionByName(TEXT("ActorClassValid")) : nullptr;
	UFunction* EchoActorClass = ScriptClass != nullptr ? ScriptClass->FindFunctionByName(TEXT("EchoActorClass")) : nullptr;

	FTextProperty* TextProperty = ScriptClass != nullptr ? FindFProperty<FTextProperty>(ScriptClass, TEXT("TextLabel")) : nullptr;
	const bool bTextProperty = TextProperty != nullptr
		&& TextProperty->GetPropertyValue_InContainer(ScriptClass->GetDefaultObject()).ToString() == TEXT("Rureal Text");
	bPassed &= bTextProperty;

	UFunction* TextLen = ScriptClass != nullptr ? ScriptClass->FindFunctionByName(TEXT("TextLen")) : nullptr;
	UFunction* EchoText = ScriptClass != nullptr ? ScriptClass->FindFunctionByName(TEXT("EchoText")) : nullptr;
	UFunction* Utf8Len = ScriptClass != nullptr ? ScriptClass->FindFunctionByName(TEXT("Utf8Len")) : nullptr;
	UFunction* EchoUtf8 = ScriptClass != nullptr ? ScriptClass->FindFunctionByName(TEXT("EchoUtf8")) : nullptr;
	UFunction* AssignText = ScriptClass != nullptr ? ScriptClass->FindFunctionByName(TEXT("AssignText")) : nullptr;

	FSoftObjectProperty* SoftObjectProperty = ScriptClass != nullptr ? FindFProperty<FSoftObjectProperty>(ScriptClass, TEXT("SoftMesh")) : nullptr;
	FSoftClassProperty* SoftClassProperty = ScriptClass != nullptr ? FindFProperty<FSoftClassProperty>(ScriptClass, TEXT("SoftActorClass")) : nullptr;
	const bool bSoftProperty = SoftObjectProperty != nullptr
		&& SoftClassProperty != nullptr
		&& SoftClassProperty->MetaClass == AActor::StaticClass();
	bPassed &= bSoftProperty;

	UFunction* SoftObjectNull = ScriptClass != nullptr ? ScriptClass->FindFunctionByName(TEXT("SoftObjectNull")) : nullptr;
	UFunction* EchoSoftPath = ScriptClass != nullptr ? ScriptClass->FindFunctionByName(TEXT("EchoSoftPath")) : nullptr;
	UFunction* EchoSoftClass = ScriptClass != nullptr ? ScriptClass->FindFunctionByName(TEXT("EchoSoftClass")) : nullptr;

	FOptionalProperty* OptionalCounter = ScriptClass != nullptr ? FindFProperty<FOptionalProperty>(ScriptClass, TEXT("OptionalCounter")) : nullptr;
	FStructProperty* GameplayTagProperty = ScriptClass != nullptr ? FindFProperty<FStructProperty>(ScriptClass, TEXT("GameplayTag")) : nullptr;
	UFunction* GameplayTagLen = ScriptClass != nullptr ? ScriptClass->FindFunctionByName(TEXT("GameplayTagLen")) : nullptr;
	FFieldPathProperty* FieldPathProperty = ScriptClass != nullptr ? FindFProperty<FFieldPathProperty>(ScriptClass, TEXT("FieldPath")) : nullptr;
	UFunction* FieldPathLen = ScriptClass != nullptr ? ScriptClass->FindFunctionByName(TEXT("FieldPathLen")) : nullptr;
	FOptionalProperty* OptionalName = ScriptClass != nullptr ? FindFProperty<FOptionalProperty>(ScriptClass, TEXT("OptionalName")) : nullptr;
	const bool bOptionalProperty = OptionalCounter != nullptr
		&& OptionalName != nullptr
		&& CastField<FIntProperty>(OptionalCounter->GetValueProperty()) != nullptr
		&& CastField<FNameProperty>(OptionalName->GetValueProperty()) != nullptr;
	bPassed &= bOptionalProperty;

	UFunction* OptionalCounterSet = ScriptClass != nullptr ? ScriptClass->FindFunctionByName(TEXT("OptionalCounterSet")) : nullptr;
	UFunction* SetOptionalCounter = ScriptClass != nullptr ? ScriptClass->FindFunctionByName(TEXT("SetOptionalCounter")) : nullptr;
	UFunction* ClearOptionalCounter = ScriptClass != nullptr ? ScriptClass->FindFunctionByName(TEXT("ClearOptionalCounter")) : nullptr;
	UFunction* OptionalNameSet = ScriptClass != nullptr ? ScriptClass->FindFunctionByName(TEXT("OptionalNameSet")) : nullptr;
	UFunction* SetOptionalName = ScriptClass != nullptr ? ScriptClass->FindFunctionByName(TEXT("SetOptionalName")) : nullptr;
	UFunction* EchoOptional = ScriptClass != nullptr ? ScriptClass->FindFunctionByName(TEXT("EchoOptional")) : nullptr;
	UFunction* OptionalParamSet = ScriptClass != nullptr ? ScriptClass->FindFunctionByName(TEXT("OptionalParamSet")) : nullptr;
	UFunction* OptionalOut = ScriptClass != nullptr ? ScriptClass->FindFunctionByName(TEXT("OptionalOut")) : nullptr;
	UFunction* ClassProbe = ScriptClass != nullptr ? ScriptClass->FindFunctionByName(TEXT("ClassProbe")) : nullptr;
	UFunction* LoadClassProbe = ScriptClass != nullptr ? ScriptClass->FindFunctionByName(TEXT("LoadClassProbe")) : nullptr;
	UFunction* ExecutorProbe = ScriptClass != nullptr ? ScriptClass->FindFunctionByName(TEXT("ExecutorProbe")) : nullptr;
	UFunction* GameThreadProbe = ScriptClass != nullptr ? ScriptClass->FindFunctionByName(TEXT("GameThreadProbe")) : nullptr;
	UFunction* NewObjectProbe = ScriptClass != nullptr ? ScriptClass->FindFunctionByName(TEXT("NewObjectProbe")) : nullptr;
	UFunction* NameSemanticsProbe = ScriptClass != nullptr ? ScriptClass->FindFunctionByName(TEXT("NameSemanticsProbe")) : nullptr;
	UFunction* GeneratedContainerProbe = ScriptClass != nullptr ? ScriptClass->FindFunctionByName(TEXT("GeneratedContainerProbe")) : nullptr;
	UFunction* SpawnProbe = ScriptClass != nullptr ? ScriptClass->FindFunctionByName(TEXT("SpawnProbe")) : nullptr;
	UFunction* WideSum = ScriptClass != nullptr ? ScriptClass->FindFunctionByName(TEXT("WideSum")) : nullptr;
	UFunction* SliceProbe = ScriptClass != nullptr ? ScriptClass->FindFunctionByName(TEXT("SliceProbe")) : nullptr;

	FDelegateProperty* SingleDelegateProperty = ScriptClass != nullptr ? FindFProperty<FDelegateProperty>(ScriptClass, TEXT("OnSingle")) : nullptr;
	const bool bSingleDelegate = SingleDelegateProperty != nullptr;
	bPassed &= bSingleDelegate;

	UFunction* BroadcastSingleTest = ScriptClass != nullptr ? ScriptClass->FindFunctionByName(TEXT("BroadcastSingleTest")) : nullptr;
	UFunction* SingleDelegateHits = ScriptClass != nullptr ? ScriptClass->FindFunctionByName(TEXT("SingleDelegateHits")) : nullptr;

	FIntProperty* AccessorCounter = ScriptClass != nullptr ? FindFProperty<FIntProperty>(ScriptClass, TEXT("AccessorCounter")) : nullptr;
	UFunction* GetAccessorCounter = ScriptClass != nullptr ? ScriptClass->FindFunctionByName(TEXT("GetAccessorCounter")) : nullptr;
	UFunction* SetAccessorCounter = ScriptClass != nullptr ? ScriptClass->FindFunctionByName(TEXT("SetAccessorCounter")) : nullptr;
	bool bAccessorProperty = AccessorCounter != nullptr
		&& GetAccessorCounter != nullptr
		&& SetAccessorCounter != nullptr;
#if WITH_EDITORONLY_DATA
	bAccessorProperty = bAccessorProperty
		&& AccessorCounter->GetMetaData(TEXT("BlueprintGetter")) == TEXT("GetAccessorCounter")
		&& AccessorCounter->GetMetaData(TEXT("BlueprintSetter")) == TEXT("SetAccessorCounter");
#endif
	bPassed &= bAccessorProperty;

	UFunction* SumArray = ScriptClass != nullptr ? ScriptClass->FindFunctionByName(TEXT("SumArray")) : nullptr;
	UFunction* PushArray = ScriptClass != nullptr ? ScriptClass->FindFunctionByName(TEXT("PushArray")) : nullptr;
	UFunction* SumOptionalArray = ScriptClass != nullptr ? ScriptClass->FindFunctionByName(TEXT("SumOptionalArray")) : nullptr;
	UFunction* OptionalArraySum = ScriptClass != nullptr ? ScriptClass->FindFunctionByName(TEXT("OptionalArraySum")) : nullptr;
	const bool bArrayParam = SumArray != nullptr && PushArray != nullptr;
	bPassed &= bArrayParam;

	UFunction* SumMap = ScriptClass != nullptr ? ScriptClass->FindFunctionByName(TEXT("SumMap")) : nullptr;
	UFunction* ClearMapParam = ScriptClass != nullptr ? ScriptClass->FindFunctionByName(TEXT("ClearMapParam")) : nullptr;
	UFunction* SumSet = ScriptClass != nullptr ? ScriptClass->FindFunctionByName(TEXT("SumSet")) : nullptr;
	UFunction* InsertSetParam = ScriptClass != nullptr ? ScriptClass->FindFunctionByName(TEXT("InsertSetParam")) : nullptr;
	const bool bMapSetParam = SumMap != nullptr && ClearMapParam != nullptr && SumSet != nullptr && InsertSetParam != nullptr;
	bPassed &= bMapSetParam;

	bool bOwningBlueprintScs = true;
#if WITH_EDITORONLY_DATA
	bOwningBlueprintScs = false;
	if (ScriptClass != nullptr)
	{
		if (UBlueprint* OwningBlueprint = Cast<UBlueprint>(ScriptClass->ClassGeneratedBy))
		{
			bOwningBlueprintScs = OwningBlueprint->SimpleConstructionScript == ScriptClass->SimpleConstructionScript;
		}
	}
	bPassed &= bOwningBlueprintScs;
#endif

	bool bStructCall = true;
	if (UWorld* World = FindSmokeWorld(); World != nullptr && ScriptClass != nullptr && AddPoints != nullptr)
	{
		FActorSpawnParameters SpawnParameters;
		SpawnParameters.SpawnCollisionHandlingOverride = ESpawnActorCollisionHandlingMethod::AlwaysSpawn;
		AActor* Actor = World->SpawnActor<AActor>(ScriptClass, FTransform::Identity, SpawnParameters);
		if (Actor != nullptr)
		{
			TArray<uint8> Buffer;
			Buffer.SetNumZeroed(AddPoints->GetStructureSize());
			AddPoints->InitializeStruct(Buffer.GetData());

			bStructCall = SetPointFields(Struct, LeftParameter->ContainerPtrToValuePtr<uint8>(Buffer.GetData()), 1.0f, 2.0f)
				&& SetPointFields(Struct, RightParameter->ContainerPtrToValuePtr<uint8>(Buffer.GetData()), 3.0f, 4.0f);

			Actor->ProcessEvent(AddPoints, Buffer.GetData());

			const uint8* ResultData = ReturnParameter->ContainerPtrToValuePtr<uint8>(Buffer.GetData());
			FFloatProperty* ResultX = FindFProperty<FFloatProperty>(Struct, TEXT("X"));
			FFloatProperty* ResultY = FindFProperty<FFloatProperty>(Struct, TEXT("Y"));
			if (ResultX != nullptr && ResultY != nullptr)
			{
				const float X = ResultX->GetPropertyValue(ResultX->ContainerPtrToValuePtr<uint8>(ResultData));
				const float Y = ResultY->GetPropertyValue(ResultY->ContainerPtrToValuePtr<uint8>(ResultData));
				bStructCall &= FMath::IsNearlyEqual(X, 4.0f) && FMath::IsNearlyEqual(Y, 6.0f);
				UE_LOG(LogRureal, Log, TEXT("Script types: AddPoints returned (%g, %g)."), X, Y);
			}
			else
			{
				bStructCall = false;
			}

			AddPoints->DestroyStruct(Buffer.GetData());

			if (TagLen != nullptr)
			{
				TArray<uint8> NameBuffer;
				NameBuffer.SetNumZeroed(TagLen->GetStructureSize());
				TagLen->InitializeStruct(NameBuffer.GetData());
				Actor->ProcessEvent(TagLen, NameBuffer.GetData());
				FIntProperty* ReturnProperty = FindFProperty<FIntProperty>(TagLen, TEXT("ReturnValue"));
				const int32 Length = ReturnProperty != nullptr
					? ReturnProperty->GetPropertyValue_InContainer(NameBuffer.GetData())
					: -1;
				bStructCall &= Length == 9;
				TagLen->DestroyStruct(NameBuffer.GetData());
			}

			if (EchoTag != nullptr)
			{
				TArray<uint8> NameBuffer;
				NameBuffer.SetNumZeroed(EchoTag->GetStructureSize());
				EchoTag->InitializeStruct(NameBuffer.GetData());
				if (FNameProperty* ValueProperty = FindFProperty<FNameProperty>(EchoTag, TEXT("Value")))
				{
					ValueProperty->SetPropertyValue_InContainer(NameBuffer.GetData(), FName(TEXT("Echo")));
				}
				Actor->ProcessEvent(EchoTag, NameBuffer.GetData());
				FNameProperty* ReturnProperty = FindFProperty<FNameProperty>(EchoTag, TEXT("ReturnValue"));
				const FString Echoed = ReturnProperty != nullptr
					? ReturnProperty->GetPropertyValue_InContainer(NameBuffer.GetData()).ToString()
					: FString();
				bStructCall &= Echoed == TEXT("Echo");
				EchoTag->DestroyStruct(NameBuffer.GetData());
			}

			if (AssignTag != nullptr)
			{
				TArray<uint8> NameBuffer;
				NameBuffer.SetNumZeroed(AssignTag->GetStructureSize());
				AssignTag->InitializeStruct(NameBuffer.GetData());
				FNameProperty* ValueProperty = FindFProperty<FNameProperty>(AssignTag, TEXT("Value"));
				if (ValueProperty != nullptr)
				{
					ValueProperty->SetPropertyValue_InContainer(NameBuffer.GetData(), FName(TEXT("Before")));
				}
				Actor->ProcessEvent(AssignTag, NameBuffer.GetData());
				const FString Assigned = ValueProperty != nullptr
					? ValueProperty->GetPropertyValue_InContainer(NameBuffer.GetData()).ToString()
					: FString();
				bStructCall &= Assigned == TEXT("RurealTag");
				AssignTag->DestroyStruct(NameBuffer.GetData());
			}

			if (ActorClassProperty != nullptr && ActorClassValid != nullptr)
			{
				ActorClassProperty->SetObjectPropertyValue_InContainer(Actor, AActor::StaticClass());
				TArray<uint8> ClassBuffer;
				ClassBuffer.SetNumZeroed(ActorClassValid->GetStructureSize());
				ActorClassValid->InitializeStruct(ClassBuffer.GetData());
				Actor->ProcessEvent(ActorClassValid, ClassBuffer.GetData());
				FBoolProperty* ReturnProperty = FindFProperty<FBoolProperty>(ActorClassValid, TEXT("ReturnValue"));
				const bool bValid = ReturnProperty != nullptr
					&& ReturnProperty->GetPropertyValue_InContainer(ClassBuffer.GetData());
				bStructCall &= bValid;
				ActorClassValid->DestroyStruct(ClassBuffer.GetData());
			}

			if (EchoActorClass != nullptr)
			{
				TArray<uint8> ClassBuffer;
				ClassBuffer.SetNumZeroed(EchoActorClass->GetStructureSize());
				EchoActorClass->InitializeStruct(ClassBuffer.GetData());
				if (FClassProperty* ValueProperty = FindFProperty<FClassProperty>(EchoActorClass, TEXT("Value")))
				{
					ValueProperty->SetObjectPropertyValue_InContainer(ClassBuffer.GetData(), AActor::StaticClass());
				}
				Actor->ProcessEvent(EchoActorClass, ClassBuffer.GetData());
				FClassProperty* ReturnProperty = FindFProperty<FClassProperty>(EchoActorClass, TEXT("ReturnValue"));
				const UClass* Echoed = ReturnProperty != nullptr
					? Cast<UClass>(ReturnProperty->GetObjectPropertyValue_InContainer(ClassBuffer.GetData()))
					: nullptr;
				bStructCall &= Echoed == AActor::StaticClass();
				EchoActorClass->DestroyStruct(ClassBuffer.GetData());
			}

			if (TextLen != nullptr)
			{
				TArray<uint8> TextBuffer;
				TextBuffer.SetNumZeroed(TextLen->GetStructureSize());
				TextLen->InitializeStruct(TextBuffer.GetData());
				Actor->ProcessEvent(TextLen, TextBuffer.GetData());
				FIntProperty* ReturnProperty = FindFProperty<FIntProperty>(TextLen, TEXT("ReturnValue"));
				const int32 Length = ReturnProperty != nullptr
					? ReturnProperty->GetPropertyValue_InContainer(TextBuffer.GetData())
					: -1;
				bStructCall &= Length == 11;
				UE_LOG(LogRureal, Log, TEXT("Script types: TextLen=%d."), Length);
				TextLen->DestroyStruct(TextBuffer.GetData());
			}

			if (EchoText != nullptr)
			{
				TArray<uint8> TextBuffer;
				TextBuffer.SetNumZeroed(EchoText->GetStructureSize());
				EchoText->InitializeStruct(TextBuffer.GetData());
				if (FTextProperty* ValueProperty = FindFProperty<FTextProperty>(EchoText, TEXT("Value")))
				{
					ValueProperty->SetPropertyValue_InContainer(TextBuffer.GetData(), FText::FromString(TEXT("Echo")));
				}
				Actor->ProcessEvent(EchoText, TextBuffer.GetData());
				FTextProperty* ReturnProperty = FindFProperty<FTextProperty>(EchoText, TEXT("ReturnValue"));
				const FString Echoed = ReturnProperty != nullptr
					? ReturnProperty->GetPropertyValue_InContainer(TextBuffer.GetData()).ToString()
					: FString();
				bStructCall &= Echoed == TEXT("Echo");
				UE_LOG(LogRureal, Log, TEXT("Script types: EchoText='%s'."), *Echoed);
				EchoText->DestroyStruct(TextBuffer.GetData());
			}

			if (Utf8Len != nullptr && EchoUtf8 != nullptr)
			{
				TArray<uint8> Utf8Buffer;
				Utf8Buffer.SetNumZeroed(Utf8Len->GetStructureSize());
				Utf8Len->InitializeStruct(Utf8Buffer.GetData());
				Actor->ProcessEvent(Utf8Len, Utf8Buffer.GetData());
				FIntProperty* LengthProperty = FindFProperty<FIntProperty>(Utf8Len, TEXT("ReturnValue"));
				const int32 Length = LengthProperty != nullptr
					? LengthProperty->GetPropertyValue_InContainer(Utf8Buffer.GetData())
					: -1;
				bStructCall &= Length == 9;
				UE_LOG(LogRureal, Log, TEXT("Script types: Utf8Len=%d."), Length);
				Utf8Len->DestroyStruct(Utf8Buffer.GetData());

				TArray<uint8> EchoBuffer;
				EchoBuffer.SetNumZeroed(EchoUtf8->GetStructureSize());
				EchoUtf8->InitializeStruct(EchoBuffer.GetData());
				if (FUtf8StrProperty* ValueProperty = FindFProperty<FUtf8StrProperty>(EchoUtf8, TEXT("Value")))
				{
					ValueProperty->SetPropertyValue_InContainer(
						EchoBuffer.GetData(),
						FUtf8String(UTF8TEXT("Echo")));
				}
				Actor->ProcessEvent(EchoUtf8, EchoBuffer.GetData());
				FUtf8StrProperty* ReturnProperty = FindFProperty<FUtf8StrProperty>(EchoUtf8, TEXT("ReturnValue"));
				const FString Echoed = ReturnProperty != nullptr
					? FString(UTF8_TO_TCHAR(ReturnProperty->GetPropertyValue_InContainer(EchoBuffer.GetData()).GetCharArray().GetData()))
					: FString();
				bStructCall &= Echoed == TEXT("Echo");
				UE_LOG(LogRureal, Log, TEXT("Script types: EchoUtf8='%s'."), *Echoed);
				EchoUtf8->DestroyStruct(EchoBuffer.GetData());
			}

			if (AssignText != nullptr)
			{
				TArray<uint8> TextBuffer;
				TextBuffer.SetNumZeroed(AssignText->GetStructureSize());
				AssignText->InitializeStruct(TextBuffer.GetData());
				FTextProperty* ValueProperty = FindFProperty<FTextProperty>(AssignText, TEXT("Value"));
				if (ValueProperty != nullptr)
				{
					ValueProperty->SetPropertyValue_InContainer(TextBuffer.GetData(), FText::FromString(TEXT("Before")));
				}
				Actor->ProcessEvent(AssignText, TextBuffer.GetData());
				const FString Assigned = ValueProperty != nullptr
					? ValueProperty->GetPropertyValue_InContainer(TextBuffer.GetData()).ToString()
					: FString();
				bStructCall &= Assigned == TEXT("Rureal Text");
				UE_LOG(LogRureal, Log, TEXT("Script types: AssignText='%s'."), *Assigned);
				AssignText->DestroyStruct(TextBuffer.GetData());
			}

			if (SoftObjectProperty != nullptr && SoftObjectNull != nullptr)
			{
				SoftObjectProperty->SetPropertyValue_InContainer(Actor, FSoftObjectPtr(FSoftObjectPath(TEXT("/Game/TestAsset.TestAsset"))));
				TArray<uint8> SoftBuffer;
				SoftBuffer.SetNumZeroed(SoftObjectNull->GetStructureSize());
				SoftObjectNull->InitializeStruct(SoftBuffer.GetData());
				Actor->ProcessEvent(SoftObjectNull, SoftBuffer.GetData());
				FBoolProperty* ReturnProperty = FindFProperty<FBoolProperty>(SoftObjectNull, TEXT("ReturnValue"));
				const bool bNull = ReturnProperty == nullptr
					|| ReturnProperty->GetPropertyValue_InContainer(SoftBuffer.GetData());
				bStructCall &= !bNull;
				SoftObjectNull->DestroyStruct(SoftBuffer.GetData());
			}

			if (EchoSoftPath != nullptr)
			{
				TArray<uint8> SoftBuffer;
				SoftBuffer.SetNumZeroed(EchoSoftPath->GetStructureSize());
				EchoSoftPath->InitializeStruct(SoftBuffer.GetData());
				if (FSoftObjectProperty* ValueProperty = FindFProperty<FSoftObjectProperty>(EchoSoftPath, TEXT("Value")))
				{
					ValueProperty->SetPropertyValue_InContainer(SoftBuffer.GetData(), FSoftObjectPtr(FSoftObjectPath(TEXT("/Game/Echo.Echo"))));
				}
				Actor->ProcessEvent(EchoSoftPath, SoftBuffer.GetData());
				FSoftObjectProperty* ReturnProperty = FindFProperty<FSoftObjectProperty>(EchoSoftPath, TEXT("ReturnValue"));
				const FString Echoed = ReturnProperty != nullptr
					? ReturnProperty->GetPropertyValue_InContainer(SoftBuffer.GetData()).ToString()
					: FString();
				bStructCall &= Echoed == TEXT("/Game/Echo.Echo");
				EchoSoftPath->DestroyStruct(SoftBuffer.GetData());
			}

			if (EchoSoftClass != nullptr)
			{
				TArray<uint8> SoftBuffer;
				SoftBuffer.SetNumZeroed(EchoSoftClass->GetStructureSize());
				EchoSoftClass->InitializeStruct(SoftBuffer.GetData());
				if (FSoftObjectProperty* ValueProperty = FindFProperty<FSoftObjectProperty>(EchoSoftClass, TEXT("Value")))
				{
					ValueProperty->SetPropertyValue_InContainer(SoftBuffer.GetData(), FSoftObjectPtr(FSoftObjectPath(TEXT("/Script/Engine.Actor"))));
				}
				Actor->ProcessEvent(EchoSoftClass, SoftBuffer.GetData());
				FSoftObjectProperty* ReturnProperty = FindFProperty<FSoftObjectProperty>(EchoSoftClass, TEXT("ReturnValue"));
				const FString Echoed = ReturnProperty != nullptr
					? ReturnProperty->GetPropertyValue_InContainer(SoftBuffer.GetData()).ToString()
					: FString();
				bStructCall &= Echoed == TEXT("/Script/Engine.Actor");
				EchoSoftClass->DestroyStruct(SoftBuffer.GetData());
			}

			auto CallBoolFunction = [Actor](UFunction* Function) -> bool
			{
				if (Function == nullptr)
				{
					return false;
				}

				const int32 Size = Function->GetStructureSize();
				TArray<uint8> Buffer;
				if (Size > 0)
				{
					Buffer.SetNumZeroed(Size);
					Function->InitializeStruct(Buffer.GetData());
				}
				Actor->ProcessEvent(Function, Buffer.GetData());
				FBoolProperty* ReturnProperty = FindFProperty<FBoolProperty>(Function, TEXT("ReturnValue"));
				const bool Value = ReturnProperty != nullptr
					&& ReturnProperty->GetPropertyValue_InContainer(Buffer.GetData());
				if (Size > 0)
				{
					Function->DestroyStruct(Buffer.GetData());
				}
				return Value;
			};

			if (OptionalCounterSet != nullptr && SetOptionalCounter != nullptr && ClearOptionalCounter != nullptr)
			{
				const bool bBefore = CallBoolFunction(OptionalCounterSet);

				TArray<uint8> SetBuffer;
				SetBuffer.SetNumZeroed(SetOptionalCounter->GetStructureSize());
				SetOptionalCounter->InitializeStruct(SetBuffer.GetData());
				if (FIntProperty* ValueProperty = FindFProperty<FIntProperty>(SetOptionalCounter, TEXT("Value")))
				{
					ValueProperty->SetPropertyValue_InContainer(SetBuffer.GetData(), 42);
				}
				Actor->ProcessEvent(SetOptionalCounter, SetBuffer.GetData());
				SetOptionalCounter->DestroyStruct(SetBuffer.GetData());

				const bool bAfter = CallBoolFunction(OptionalCounterSet);
				uint8* Data = OptionalCounter->ContainerPtrToValuePtr<uint8>(Actor);
				FIntProperty* Inner = CastField<FIntProperty>(OptionalCounter->GetValueProperty());
				const bool bSet = OptionalCounter->IsSet(Data);
				const int32 InnerValue = Inner != nullptr ? Inner->GetPropertyValue(Data) : -1;
				bStructCall &= !bBefore && bAfter && bSet && InnerValue == 42;

				TArray<uint8> ClearBuffer;
				const int32 ClearSize = ClearOptionalCounter->GetStructureSize();
				if (ClearSize > 0)
				{
					ClearBuffer.SetNumZeroed(ClearSize);
					ClearOptionalCounter->InitializeStruct(ClearBuffer.GetData());
				}
				Actor->ProcessEvent(ClearOptionalCounter, ClearBuffer.GetData());
				if (ClearSize > 0)
				{
					ClearOptionalCounter->DestroyStruct(ClearBuffer.GetData());
				}
				bStructCall &= !CallBoolFunction(OptionalCounterSet);
			}

			if (GameplayTagProperty != nullptr && GameplayTagLen != nullptr)
			{
				FNameProperty* TagNameProperty = FindFProperty<FNameProperty>(GameplayTagProperty->Struct, TEXT("TagName"));
				if (TagNameProperty != nullptr)
				{
					TagNameProperty->SetPropertyValue(
						GameplayTagProperty->ContainerPtrToValuePtr<uint8>(Actor),
						FName(TEXT("GameplayTags.Test")));
				}

				TArray<uint8> TagBuffer;
				TagBuffer.SetNumZeroed(GameplayTagLen->GetStructureSize());
				GameplayTagLen->InitializeStruct(TagBuffer.GetData());
				Actor->ProcessEvent(GameplayTagLen, TagBuffer.GetData());
				FIntProperty* ReturnProperty = FindFProperty<FIntProperty>(GameplayTagLen, TEXT("ReturnValue"));
				const int32 Length = ReturnProperty != nullptr
					? ReturnProperty->GetPropertyValue_InContainer(TagBuffer.GetData())
					: -1;
				bStructCall &= Length == 17;
				UE_LOG(LogRureal, Log, TEXT("Script types: GameplayTagLen=%d."), Length);
				GameplayTagLen->DestroyStruct(TagBuffer.GetData());
			}

			if (FieldPathProperty != nullptr && FieldPathLen != nullptr)
			{
				if (FProperty* TargetProperty = FindFProperty<FProperty>(ScriptClass, TEXT("Counter")))
				{
					FieldPathProperty->SetPropertyValue_InContainer(Actor, FFieldPath(TargetProperty));
				}

				TArray<uint8> PathBuffer;
				PathBuffer.SetNumZeroed(FieldPathLen->GetStructureSize());
				FieldPathLen->InitializeStruct(PathBuffer.GetData());
				Actor->ProcessEvent(FieldPathLen, PathBuffer.GetData());
				FIntProperty* ReturnProperty = FindFProperty<FIntProperty>(FieldPathLen, TEXT("ReturnValue"));
				const int32 Length = ReturnProperty != nullptr
					? ReturnProperty->GetPropertyValue_InContainer(PathBuffer.GetData())
					: -1;
				bStructCall &= Length > 0;
				UE_LOG(LogRureal, Log, TEXT("Script types: FieldPathLen=%d."), Length);
				FieldPathLen->DestroyStruct(PathBuffer.GetData());
			}

			if (OptionalNameSet != nullptr && SetOptionalName != nullptr)
			{
				TArray<uint8> SetBuffer;
				SetBuffer.SetNumZeroed(SetOptionalName->GetStructureSize());
				SetOptionalName->InitializeStruct(SetBuffer.GetData());
				if (FNameProperty* ValueProperty = FindFProperty<FNameProperty>(SetOptionalName, TEXT("Value")))
				{
					ValueProperty->SetPropertyValue_InContainer(SetBuffer.GetData(), FName(TEXT("OptionalTag")));
				}
				Actor->ProcessEvent(SetOptionalName, SetBuffer.GetData());
				SetOptionalName->DestroyStruct(SetBuffer.GetData());

				const bool bAfter = CallBoolFunction(OptionalNameSet);
				uint8* Data = OptionalName->ContainerPtrToValuePtr<uint8>(Actor);
				FNameProperty* Inner = CastField<FNameProperty>(OptionalName->GetValueProperty());
				const bool bSet = OptionalName->IsSet(Data);
				const FString InnerValue = Inner != nullptr ? Inner->GetPropertyValue(Data).ToString() : FString();
				bStructCall &= bAfter && bSet && InnerValue == TEXT("OptionalTag");
			}

			if (EchoOptional != nullptr && OptionalParamSet != nullptr && OptionalOut != nullptr)
			{
				FOptionalProperty* EchoValue = FindFProperty<FOptionalProperty>(EchoOptional, TEXT("Value"));
				FOptionalProperty* EchoReturn = FindFProperty<FOptionalProperty>(EchoOptional, TEXT("ReturnValue"));
				FIntProperty* EchoReturnValue = EchoReturn != nullptr
					? CastField<FIntProperty>(EchoReturn->GetValueProperty())
					: nullptr;

				bool bEcho = EchoValue != nullptr && EchoReturn != nullptr && EchoReturnValue != nullptr;
				if (bEcho)
				{
					TArray<uint8> EchoBuffer;
					EchoBuffer.SetNumZeroed(EchoOptional->GetStructureSize());
					EchoOptional->InitializeStruct(EchoBuffer.GetData());

					uint8* ValueData = EchoValue->ContainerPtrToValuePtr<uint8>(EchoBuffer.GetData());
					EchoValue->MarkSetAndGetInitializedValuePointerToReplace(ValueData);
					if (FIntProperty* Inner = CastField<FIntProperty>(EchoValue->GetValueProperty()))
					{
						Inner->SetPropertyValue(ValueData, 55);
					}

					Actor->ProcessEvent(EchoOptional, EchoBuffer.GetData());
					uint8* ReturnData = EchoReturn->ContainerPtrToValuePtr<uint8>(EchoBuffer.GetData());
					const bool bReturnSet = EchoReturn->IsSet(ReturnData);
					const int32 ReturnValue = bReturnSet
						? EchoReturnValue->GetPropertyValue(ReturnData)
						: -1;
					bEcho = bReturnSet && ReturnValue == 55;
					EchoOptional->DestroyStruct(EchoBuffer.GetData());
				}

				if (bEcho)
				{
					TArray<uint8> SetBufferOpt;
					SetBufferOpt.SetNumZeroed(OptionalParamSet->GetStructureSize());
					OptionalParamSet->InitializeStruct(SetBufferOpt.GetData());
					FOptionalProperty* ValueProperty = FindFProperty<FOptionalProperty>(OptionalParamSet, TEXT("Value"));
					FBoolProperty* ReturnProperty = FindFProperty<FBoolProperty>(OptionalParamSet, TEXT("ReturnValue"));
					if (ValueProperty != nullptr && ReturnProperty != nullptr)
					{
						uint8* ValueData = ValueProperty->ContainerPtrToValuePtr<uint8>(SetBufferOpt.GetData());
						ValueProperty->MarkUnset(ValueData);
						Actor->ProcessEvent(OptionalParamSet, SetBufferOpt.GetData());
						bEcho &= !ReturnProperty->GetPropertyValue_InContainer(SetBufferOpt.GetData());

						ValueProperty->MarkSetAndGetInitializedValuePointerToReplace(ValueData);
						if (FIntProperty* Inner = CastField<FIntProperty>(ValueProperty->GetValueProperty()))
						{
							Inner->SetPropertyValue(ValueData, 9);
						}
						Actor->ProcessEvent(OptionalParamSet, SetBufferOpt.GetData());
						bEcho &= ReturnProperty->GetPropertyValue_InContainer(SetBufferOpt.GetData());
					}
					else
					{
						bEcho = false;
					}
					OptionalParamSet->DestroyStruct(SetBufferOpt.GetData());
				}

				if (bEcho)
				{
					TArray<uint8> OutBuffer;
					OutBuffer.SetNumZeroed(OptionalOut->GetStructureSize());
					OptionalOut->InitializeStruct(OutBuffer.GetData());
					FOptionalProperty* ValueProperty = FindFProperty<FOptionalProperty>(OptionalOut, TEXT("Value"));
					if (ValueProperty != nullptr)
					{
						uint8* ValueData = ValueProperty->ContainerPtrToValuePtr<uint8>(OutBuffer.GetData());
						ValueProperty->MarkUnset(ValueData);
						Actor->ProcessEvent(OptionalOut, OutBuffer.GetData());
						bEcho &= !ValueProperty->IsSet(ValueData);
					}
					else
					{
						bEcho = false;
					}
					OptionalOut->DestroyStruct(OutBuffer.GetData());
				}

				bStructCall &= bEcho;
				UE_LOG(LogRureal, Log, TEXT("Script types: optionalEcho=%s."), bEcho ? TEXT("ok") : TEXT("failed"));
			}

			const bool bClassProbe = ClassProbe != nullptr && CallBoolFunction(ClassProbe);
			const bool bLoadClassProbe = LoadClassProbe != nullptr && CallBoolFunction(LoadClassProbe);
			const bool bExecutorProbe = ExecutorProbe != nullptr && CallBoolFunction(ExecutorProbe);
			const bool bGameThreadProbe = GameThreadProbe != nullptr && CallBoolFunction(GameThreadProbe);
			const bool bNewObjectProbe = NewObjectProbe != nullptr && CallBoolFunction(NewObjectProbe);
			const bool bNameSemanticsProbe = NameSemanticsProbe != nullptr && CallBoolFunction(NameSemanticsProbe);
			const bool bGeneratedContainerProbe = GeneratedContainerProbe != nullptr
				&& CallBoolFunction(GeneratedContainerProbe);
			const bool bSpawnProbe = SpawnProbe != nullptr && CallBoolFunction(SpawnProbe);
			bStructCall &= bClassProbe && bLoadClassProbe && bExecutorProbe && bGameThreadProbe
				&& bNewObjectProbe && bSpawnProbe && bNameSemanticsProbe && bGeneratedContainerProbe;
			UE_LOG(LogRureal, Log, TEXT("Script types: classProbe=%s loadClass=%s executor=%s gameThread=%s newObject=%s nameSemantics=%s generatedContainers=%s spawn=%s."),
				bClassProbe ? TEXT("ok") : TEXT("failed"),
				bLoadClassProbe ? TEXT("ok") : TEXT("failed"),
				bExecutorProbe ? TEXT("ok") : TEXT("failed"),
				bGameThreadProbe ? TEXT("ok") : TEXT("failed"),
				bNewObjectProbe ? TEXT("ok") : TEXT("failed"),
				bNameSemanticsProbe ? TEXT("ok") : TEXT("failed"),
				bGeneratedContainerProbe ? TEXT("ok") : TEXT("failed"),
				bSpawnProbe ? TEXT("ok") : TEXT("failed"));

			if (WideSum != nullptr)
			{
				if (FInt64Property* BigProperty = FindFProperty<FInt64Property>(ScriptClass, TEXT("BigCounter")))
				{
					BigProperty->SetPropertyValue_InContainer(Actor, 1);
				}
				if (FUInt64Property* WideProperty = FindFProperty<FUInt64Property>(ScriptClass, TEXT("WideCounter")))
				{
					WideProperty->SetPropertyValue_InContainer(Actor, 2);
				}
				if (FInt16Property* SmallProperty = FindFProperty<FInt16Property>(ScriptClass, TEXT("SmallCounter")))
				{
					SmallProperty->SetPropertyValue_InContainer(Actor, -3);
				}
				if (FUInt16Property* MediumProperty = FindFProperty<FUInt16Property>(ScriptClass, TEXT("MediumCounter")))
				{
					MediumProperty->SetPropertyValue_InContainer(Actor, 4);
				}
				if (FInt8Property* TinyProperty = FindFProperty<FInt8Property>(ScriptClass, TEXT("TinyCounter")))
				{
					TinyProperty->SetPropertyValue_InContainer(Actor, 5);
				}

				TArray<uint8> WideBuffer;
				WideBuffer.SetNumZeroed(WideSum->GetStructureSize());
				WideSum->InitializeStruct(WideBuffer.GetData());
				Actor->ProcessEvent(WideSum, WideBuffer.GetData());
				FInt64Property* WideReturn = FindFProperty<FInt64Property>(WideSum, TEXT("ReturnValue"));
				const int64 Value = WideReturn != nullptr
					? WideReturn->GetPropertyValue_InContainer(WideBuffer.GetData())
					: 0;
				bStructCall &= Value == 9;
				UE_LOG(LogRureal, Log, TEXT("Script types: WideSum=%lld."), Value);
				WideSum->DestroyStruct(WideBuffer.GetData());
			}

			if (SliceProbe != nullptr)
			{
				if (FArrayProperty* NumbersProperty = FindFProperty<FArrayProperty>(ScriptClass, TEXT("Numbers")))
				{
					if (FIntProperty* Inner = CastField<FIntProperty>(NumbersProperty->Inner))
					{
						FScriptArrayHelper Helper(NumbersProperty, NumbersProperty->ContainerPtrToValuePtr<void>(Actor));
						Helper.EmptyValues();
						Helper.Resize(3);
						Inner->SetPropertyValue(Helper.GetRawPtr(0), 10);
						Inner->SetPropertyValue(Helper.GetRawPtr(1), 20);
						Inner->SetPropertyValue(Helper.GetRawPtr(2), 30);
					}
				}

				TArray<uint8> SliceBuffer;
				SliceBuffer.SetNumZeroed(SliceProbe->GetStructureSize());
				SliceProbe->InitializeStruct(SliceBuffer.GetData());
				Actor->ProcessEvent(SliceProbe, SliceBuffer.GetData());
				FIntProperty* ReturnProperty = FindFProperty<FIntProperty>(SliceProbe, TEXT("ReturnValue"));
				const int32 Value = ReturnProperty != nullptr
					? ReturnProperty->GetPropertyValue_InContainer(SliceBuffer.GetData())
					: -1;
				bStructCall &= Value == 60;
				UE_LOG(LogRureal, Log, TEXT("Script types: SliceProbe=%d."), Value);
				SliceProbe->DestroyStruct(SliceBuffer.GetData());
			}

			if (BroadcastSingleTest != nullptr && SingleDelegateHits != nullptr)
			{
				if (SingleDelegateProperty != nullptr && SingleDelegateProperty->SignatureFunction != nullptr)
				{
					UFunction* Signature = SingleDelegateProperty->SignatureFunction;
					TArray<uint8> Params;
					Params.SetNumZeroed(Signature->GetStructureSize());
					Signature->InitializeStruct(Params.GetData());
					if (FIntProperty* ValueProperty = FindFProperty<FIntProperty>(Signature, TEXT("Value")))
					{
						ValueProperty->SetPropertyValue_InContainer(Params.GetData(), 321);
					}

					if (FScriptDelegate* Delegate = SingleDelegateProperty->GetPropertyValuePtr(
						SingleDelegateProperty->ContainerPtrToValuePtr<uint8>(Actor)))
					{
						if (Delegate->IsBound())
						{
							Delegate->ProcessDelegate<UObject>(Params.GetData());
						}
					}
					Signature->DestroyStruct(Params.GetData());
				}

				TArray<uint8> HitsBuffer;
				HitsBuffer.SetNumZeroed(SingleDelegateHits->GetStructureSize());
				SingleDelegateHits->InitializeStruct(HitsBuffer.GetData());
				Actor->ProcessEvent(SingleDelegateHits, HitsBuffer.GetData());
				FIntProperty* ReturnProperty = FindFProperty<FIntProperty>(SingleDelegateHits, TEXT("ReturnValue"));
				const int32 Hits = ReturnProperty != nullptr
					? ReturnProperty->GetPropertyValue_InContainer(HitsBuffer.GetData())
					: 0;
				bStructCall &= Hits == 1;
				SingleDelegateHits->DestroyStruct(HitsBuffer.GetData());
			}

			if (GetAccessorCounter != nullptr && SetAccessorCounter != nullptr)
			{
				TArray<uint8> SetBuffer;
				SetBuffer.SetNumZeroed(SetAccessorCounter->GetStructureSize());
				SetAccessorCounter->InitializeStruct(SetBuffer.GetData());
				if (FIntProperty* ValueProperty = FindFProperty<FIntProperty>(SetAccessorCounter, TEXT("Value")))
				{
					ValueProperty->SetPropertyValue_InContainer(SetBuffer.GetData(), 55);
				}
				Actor->ProcessEvent(SetAccessorCounter, SetBuffer.GetData());
				SetAccessorCounter->DestroyStruct(SetBuffer.GetData());

				TArray<uint8> GetBuffer;
				GetBuffer.SetNumZeroed(GetAccessorCounter->GetStructureSize());
				GetAccessorCounter->InitializeStruct(GetBuffer.GetData());
				Actor->ProcessEvent(GetAccessorCounter, GetBuffer.GetData());
				FIntProperty* ReturnProperty = FindFProperty<FIntProperty>(GetAccessorCounter, TEXT("ReturnValue"));
				const int32 Value = ReturnProperty != nullptr
					? ReturnProperty->GetPropertyValue_InContainer(GetBuffer.GetData())
					: -1;
				bStructCall &= Value == 55;
				GetAccessorCounter->DestroyStruct(GetBuffer.GetData());
			}

			if (SumArray != nullptr && PushArray != nullptr)
			{
				TArray<uint8> SumBuffer;
				SumBuffer.SetNumZeroed(SumArray->GetStructureSize());
				SumArray->InitializeStruct(SumBuffer.GetData());
				if (FArrayProperty* ValuesProperty = FindFProperty<FArrayProperty>(SumArray, TEXT("Values")))
				{
					FScriptArrayHelper Helper(ValuesProperty, ValuesProperty->ContainerPtrToValuePtr<uint8>(SumBuffer.GetData()));
					Helper.Resize(3);
					if (FIntProperty* Inner = CastField<FIntProperty>(ValuesProperty->Inner))
					{
						Inner->SetPropertyValue(Helper.GetRawPtr(0), 1);
						Inner->SetPropertyValue(Helper.GetRawPtr(1), 2);
						Inner->SetPropertyValue(Helper.GetRawPtr(2), 3);
					}
				}
				Actor->ProcessEvent(SumArray, SumBuffer.GetData());
				FIntProperty* ReturnProperty = FindFProperty<FIntProperty>(SumArray, TEXT("ReturnValue"));
				const int32 Sum = ReturnProperty != nullptr
					? ReturnProperty->GetPropertyValue_InContainer(SumBuffer.GetData())
					: -1;
				bStructCall &= Sum == 6;
				UE_LOG(LogRureal, Log, TEXT("Script types: SumArray=%d."), Sum);
				SumArray->DestroyStruct(SumBuffer.GetData());

				TArray<uint8> PushBuffer;
				PushBuffer.SetNumZeroed(PushArray->GetStructureSize());
				PushArray->InitializeStruct(PushBuffer.GetData());
				FArrayProperty* PushValues = FindFProperty<FArrayProperty>(PushArray, TEXT("Values"));
				if (PushValues != nullptr)
				{
					FScriptArrayHelper Helper(PushValues, PushValues->ContainerPtrToValuePtr<uint8>(PushBuffer.GetData()));
					Helper.Resize(2);
					if (FIntProperty* Inner = CastField<FIntProperty>(PushValues->Inner))
					{
						Inner->SetPropertyValue(Helper.GetRawPtr(0), 1);
						Inner->SetPropertyValue(Helper.GetRawPtr(1), 2);
					}
				}
				if (FIntProperty* ValueProperty = FindFProperty<FIntProperty>(PushArray, TEXT("Value")))
				{
					ValueProperty->SetPropertyValue_InContainer(PushBuffer.GetData(), 3);
				}
				Actor->ProcessEvent(PushArray, PushBuffer.GetData());
				if (PushValues != nullptr)
				{
					FScriptArrayHelper Helper(PushValues, PushValues->ContainerPtrToValuePtr<uint8>(PushBuffer.GetData()));
					FIntProperty* Inner = CastField<FIntProperty>(PushValues->Inner);
					bStructCall &= Helper.Num() == 3 && Inner != nullptr && Inner->GetPropertyValue(Helper.GetRawPtr(2)) == 3;
					UE_LOG(LogRureal, Log, TEXT("Script types: PushArray len=%d last=%d."), Helper.Num(), Inner != nullptr ? Inner->GetPropertyValue(Helper.GetRawPtr(2)) : -1);
				}
				PushArray->DestroyStruct(PushBuffer.GetData());
			}

			if (SumOptionalArray != nullptr && OptionalArraySum != nullptr)
			{
				auto PopulateOptionalArray = [](FArrayProperty* ArrayProperty, uint8* ArrayData)
				{
					if (ArrayProperty == nullptr || ArrayData == nullptr)
					{
						return;
					}

					FScriptArrayHelper Helper(ArrayProperty, ArrayData);
					Helper.Resize(3);
					FOptionalProperty* Optional = CastField<FOptionalProperty>(ArrayProperty->Inner);
					FIntProperty* Inner = Optional != nullptr ? CastField<FIntProperty>(Optional->GetValueProperty()) : nullptr;
					if (Optional == nullptr || Inner == nullptr)
					{
						return;
					}

					uint8* First = static_cast<uint8*>(Optional->MarkSetAndGetInitializedValuePointerToReplace(Helper.GetRawPtr(0)));
					Inner->SetPropertyValue(First, 10);
					Optional->MarkUnset(Helper.GetRawPtr(1));
					uint8* Third = static_cast<uint8*>(Optional->MarkSetAndGetInitializedValuePointerToReplace(Helper.GetRawPtr(2)));
					Inner->SetPropertyValue(Third, 30);
				};

				if (FArrayProperty* OptionalNumbersProperty = FindFProperty<FArrayProperty>(ScriptClass, TEXT("OptionalNumbers")))
				{
					PopulateOptionalArray(
						OptionalNumbersProperty,
						OptionalNumbersProperty->ContainerPtrToValuePtr<uint8>(Actor));
				}
				TArray<uint8> PropertyBuffer;
				PropertyBuffer.SetNumZeroed(OptionalArraySum->GetStructureSize());
				OptionalArraySum->InitializeStruct(PropertyBuffer.GetData());
				Actor->ProcessEvent(OptionalArraySum, PropertyBuffer.GetData());
				FIntProperty* ReturnProperty = FindFProperty<FIntProperty>(OptionalArraySum, TEXT("ReturnValue"));
				const int32 PropertySum = ReturnProperty != nullptr
					? ReturnProperty->GetPropertyValue_InContainer(PropertyBuffer.GetData())
					: -1;
				bStructCall &= PropertySum == 40;
				UE_LOG(LogRureal, Log, TEXT("Script types: OptionalArraySum=%d."), PropertySum);
				OptionalArraySum->DestroyStruct(PropertyBuffer.GetData());

				TArray<uint8> ParamBuffer;
				ParamBuffer.SetNumZeroed(SumOptionalArray->GetStructureSize());
				SumOptionalArray->InitializeStruct(ParamBuffer.GetData());
				if (FArrayProperty* ValuesProperty = FindFProperty<FArrayProperty>(SumOptionalArray, TEXT("Values")))
				{
					PopulateOptionalArray(
						ValuesProperty,
						ValuesProperty->ContainerPtrToValuePtr<uint8>(ParamBuffer.GetData()));
				}
				Actor->ProcessEvent(SumOptionalArray, ParamBuffer.GetData());
				ReturnProperty = FindFProperty<FIntProperty>(SumOptionalArray, TEXT("ReturnValue"));
				const int32 ParamSum = ReturnProperty != nullptr
					? ReturnProperty->GetPropertyValue_InContainer(ParamBuffer.GetData())
					: -1;
				bStructCall &= ParamSum == 40;
				UE_LOG(LogRureal, Log, TEXT("Script types: SumOptionalArray=%d."), ParamSum);
				SumOptionalArray->DestroyStruct(ParamBuffer.GetData());
			}

			if (bMapSetParam)
			{
				// 映射参数：构造 {1:10, 2:20} 并验证返回值求和。
				TArray<uint8> MapSumBuffer;
				MapSumBuffer.SetNumZeroed(SumMap->GetStructureSize());
				SumMap->InitializeStruct(MapSumBuffer.GetData());
				if (FMapProperty* ValuesProperty = FindFProperty<FMapProperty>(SumMap, TEXT("Values")))
				{
					FScriptMapHelper Helper(ValuesProperty, ValuesProperty->ContainerPtrToValuePtr<uint8>(MapSumBuffer.GetData()));
					FIntProperty* KeyProperty = CastField<FIntProperty>(ValuesProperty->KeyProp);
					FIntProperty* ValueProperty = CastField<FIntProperty>(ValuesProperty->ValueProp);
					if (KeyProperty != nullptr && ValueProperty != nullptr)
					{
						for (int32 Entry = 0; Entry < 2; ++Entry)
						{
							void* Key = KeyProperty->AllocateAndInitializeValue();
							void* Value = ValueProperty->AllocateAndInitializeValue();
							KeyProperty->SetPropertyValue(static_cast<uint8*>(Key), Entry + 1);
							ValueProperty->SetPropertyValue(static_cast<uint8*>(Value), (Entry + 1) * 10);
							Helper.AddPair(Key, Value);
							KeyProperty->DestroyAndFreeValue(Key);
							ValueProperty->DestroyAndFreeValue(Value);
						}
					}
				}
				Actor->ProcessEvent(SumMap, MapSumBuffer.GetData());
				FIntProperty* MapReturn = FindFProperty<FIntProperty>(SumMap, TEXT("ReturnValue"));
				const int32 MapSumValue = MapReturn != nullptr ? MapReturn->GetPropertyValue_InContainer(MapSumBuffer.GetData()) : -1;
				bStructCall &= MapSumValue == 30;
				UE_LOG(LogRureal, Log, TEXT("Script types: SumMap=%d."), MapSumValue);
				SumMap->DestroyStruct(MapSumBuffer.GetData());

				// 集合参数：构造 {1,2,3} 并验证返回值求和。
				TArray<uint8> SetSumBuffer;
				SetSumBuffer.SetNumZeroed(SumSet->GetStructureSize());
				SumSet->InitializeStruct(SetSumBuffer.GetData());
				if (FSetProperty* ValuesProperty = FindFProperty<FSetProperty>(SumSet, TEXT("Values")))
				{
					FScriptSetHelper Helper(ValuesProperty, ValuesProperty->ContainerPtrToValuePtr<uint8>(SetSumBuffer.GetData()));
					if (FIntProperty* ElementProperty = CastField<FIntProperty>(ValuesProperty->ElementProp))
					{
						for (int32 Value = 1; Value <= 3; ++Value)
						{
							void* Element = ElementProperty->AllocateAndInitializeValue();
							ElementProperty->SetPropertyValue(static_cast<uint8*>(Element), Value);
							Helper.AddElement(Element);
							ElementProperty->DestroyAndFreeValue(Element);
						}
					}
				}
				Actor->ProcessEvent(SumSet, SetSumBuffer.GetData());
				FIntProperty* SetReturn = FindFProperty<FIntProperty>(SumSet, TEXT("ReturnValue"));
				const int32 SetSumValue = SetReturn != nullptr ? SetReturn->GetPropertyValue_InContainer(SetSumBuffer.GetData()) : -1;
				bStructCall &= SetSumValue == 6;
				UE_LOG(LogRureal, Log, TEXT("Script types: SumSet=%d."), SetSumValue);
				SumSet->DestroyStruct(SetSumBuffer.GetData());

				// 可变映射参数：清空后验证长度为零。
				TArray<uint8> MapClearBuffer;
				MapClearBuffer.SetNumZeroed(ClearMapParam->GetStructureSize());
				ClearMapParam->InitializeStruct(MapClearBuffer.GetData());
				FMapProperty* ClearValues = FindFProperty<FMapProperty>(ClearMapParam, TEXT("Values"));
				if (ClearValues != nullptr)
				{
					FScriptMapHelper Helper(ClearValues, ClearValues->ContainerPtrToValuePtr<uint8>(MapClearBuffer.GetData()));
					FIntProperty* KeyProperty = CastField<FIntProperty>(ClearValues->KeyProp);
					FIntProperty* ValueProperty = CastField<FIntProperty>(ClearValues->ValueProp);
					if (KeyProperty != nullptr && ValueProperty != nullptr)
					{
						void* Key = KeyProperty->AllocateAndInitializeValue();
						void* Value = ValueProperty->AllocateAndInitializeValue();
						KeyProperty->SetPropertyValue(static_cast<uint8*>(Key), 1);
						ValueProperty->SetPropertyValue(static_cast<uint8*>(Value), 2);
						Helper.AddPair(Key, Value);
						KeyProperty->DestroyAndFreeValue(Key);
						ValueProperty->DestroyAndFreeValue(Value);
					}
				}
				Actor->ProcessEvent(ClearMapParam, MapClearBuffer.GetData());
				if (ClearValues != nullptr)
				{
					FScriptMapHelper Helper(ClearValues, ClearValues->ContainerPtrToValuePtr<uint8>(MapClearBuffer.GetData()));
					bStructCall &= Helper.Num() == 0;
					UE_LOG(LogRureal, Log, TEXT("Script types: ClearMapParam len=%d."), Helper.Num());
				}
				ClearMapParam->DestroyStruct(MapClearBuffer.GetData());

				// 可变集合参数：插入 3 后验证元素存在。
				TArray<uint8> SetInsertBuffer;
				SetInsertBuffer.SetNumZeroed(InsertSetParam->GetStructureSize());
				InsertSetParam->InitializeStruct(SetInsertBuffer.GetData());
				FSetProperty* InsertValues = FindFProperty<FSetProperty>(InsertSetParam, TEXT("Values"));
				if (InsertValues != nullptr)
				{
					FScriptSetHelper Helper(InsertValues, InsertValues->ContainerPtrToValuePtr<uint8>(SetInsertBuffer.GetData()));
					if (FIntProperty* ElementProperty = CastField<FIntProperty>(InsertValues->ElementProp))
					{
						for (int32 ValueIndex = 1; ValueIndex <= 2; ++ValueIndex)
						{
							void* Element = ElementProperty->AllocateAndInitializeValue();
							ElementProperty->SetPropertyValue(static_cast<uint8*>(Element), ValueIndex);
							Helper.AddElement(Element);
							ElementProperty->DestroyAndFreeValue(Element);
						}
					}
				}
				if (FIntProperty* ValueProperty = FindFProperty<FIntProperty>(InsertSetParam, TEXT("Value")))
				{
					ValueProperty->SetPropertyValue_InContainer(SetInsertBuffer.GetData(), 3);
				}
				Actor->ProcessEvent(InsertSetParam, SetInsertBuffer.GetData());
				if (InsertValues != nullptr)
				{
					FScriptSetHelper Helper(InsertValues, InsertValues->ContainerPtrToValuePtr<uint8>(SetInsertBuffer.GetData()));
					bStructCall &= Helper.Num() == 3;
					UE_LOG(LogRureal, Log, TEXT("Script types: InsertSetParam len=%d."), Helper.Num());
				}
				InsertSetParam->DestroyStruct(SetInsertBuffer.GetData());
			}

			if (TranslatePoint != nullptr && PointParameter != nullptr && DeltaParameter != nullptr)
			{
				TArray<uint8> TranslateBuffer;
				TranslateBuffer.SetNumZeroed(TranslatePoint->GetStructureSize());
				TranslatePoint->InitializeStruct(TranslateBuffer.GetData());

				const bool bTranslateInputs =
					SetPointFields(Struct, PointParameter->ContainerPtrToValuePtr<uint8>(TranslateBuffer.GetData()), 1.0f, 1.0f)
					&& SetPointFields(Struct, DeltaParameter->ContainerPtrToValuePtr<uint8>(TranslateBuffer.GetData()), 2.0f, 3.0f);

				Actor->ProcessEvent(TranslatePoint, TranslateBuffer.GetData());

				const uint8* PointData = PointParameter->ContainerPtrToValuePtr<uint8>(TranslateBuffer.GetData());
				FFloatProperty* PointX = FindFProperty<FFloatProperty>(Struct, TEXT("X"));
				FFloatProperty* PointY = FindFProperty<FFloatProperty>(Struct, TEXT("Y"));
				if (bTranslateInputs && PointX != nullptr && PointY != nullptr)
				{
					const float X = PointX->GetPropertyValue(PointX->ContainerPtrToValuePtr<uint8>(PointData));
					const float Y = PointY->GetPropertyValue(PointY->ContainerPtrToValuePtr<uint8>(PointData));
					bStructCall &= FMath::IsNearlyEqual(X, 3.0f) && FMath::IsNearlyEqual(Y, 4.0f);
					UE_LOG(LogRureal, Log, TEXT("Script types: TranslatePoint updated (%g, %g)."), X, Y);
				}
				else
				{
					bStructCall = false;
				}

				TranslatePoint->DestroyStruct(TranslateBuffer.GetData());
			}

			Actor->Destroy();
		}
		else
		{
			bStructCall = false;
		}
	}
	bPassed &= bStructCall;

	UE_LOG(LogRureal, Log,
		TEXT("Script types: userEnum=%s displayNames=%s values=%s userStruct=%s guid=%s status=%s structParams=%s outStruct=%s nameProperty=%s classProperty=%s textProperty=%s softProperty=%s optionalProperty=%s singleDelegate=%s accessorProperty=%s arrayParam=%s mapSetParam=%s scs=%s call=%s passed=%s."),
		bEnumDefined ? TEXT("ok") : TEXT("missing"),
		bEnumNames ? TEXT("ok") : TEXT("missing"),
		bEnumValues ? TEXT("ok") : TEXT("bad"),
		bStructDefined ? TEXT("ok") : TEXT("missing"),
		bStructGuid ? TEXT("ok") : TEXT("invalid"),
		bStructStatus ? TEXT("ok") : TEXT("bad"),
		bStructParameters ? TEXT("ok") : TEXT("missing"),
		bOutStructParameter ? TEXT("ok") : TEXT("missing"),
		bNameProperty ? TEXT("ok") : TEXT("missing"),
		bClassProperty ? TEXT("ok") : TEXT("missing"),
		bTextProperty ? TEXT("ok") : TEXT("missing"),
		bSoftProperty ? TEXT("ok") : TEXT("missing"),
		bOptionalProperty ? TEXT("ok") : TEXT("missing"),
		bSingleDelegate ? TEXT("ok") : TEXT("missing"),
		bAccessorProperty ? TEXT("ok") : TEXT("missing"),
		bArrayParam ? TEXT("ok") : TEXT("missing"),
		bMapSetParam ? TEXT("ok") : TEXT("missing"),
		bOwningBlueprintScs ? TEXT("ok") : TEXT("missing"),
		bStructCall ? TEXT("ok") : TEXT("failed"),
		bPassed ? TEXT("true") : TEXT("false"));

	UE_LOG(LogRureal, Log, TEXT("Script type smoke complete: %s."), bPassed ? TEXT("PASSED") : TEXT("FAILED"));
}

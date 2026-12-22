#include "Types/RsScriptStruct.h"
#include "RsHandleRegistry.h"

#include "CoreGlobals.h"
#include "UObject/FieldIterator.h"
#include "UObject/UObjectIterator.h"
#include "UObject/TextProperty.h"
#include "UObject/UnrealType.h"

void URsScriptStruct::InitializeStruct(void* Dest, int32 ArrayDim) const
{
	// 用户定义的基类在存在捕获的默认实例时会拷贝该实例，
	// 无论哪种情况都会使内存保持已初始化状态。
	Super::InitializeStruct(Dest, ArrayDim);
	ApplyDefaults(Dest, ArrayDim);
}

void URsScriptStruct::InitializeScriptStruct()
{
#if WITH_EDITOR
	PrimaryStruct = this;
#endif

	InitializeStructDefaults();
	UpdateStructFlags();
}

void URsScriptStruct::InitializeStructDefaults()
{
	const int32 Size = FMath::Max(GetStructureSize(), 1);
	StructDefaults = MakeUnique<uint8[]>(Size);
	InitializeStructIgnoreDefaults(StructDefaults.Get());
	ApplyDefaults(StructDefaults.Get(), 1);

	DefaultStructInstance = FUserStructOnScopeIgnoreDefaults(this, StructDefaults.Get());
	DefaultStructInstance.SetPackage(GetOutermost());
}

void URsScriptStruct::ApplyDefaults(void* Dest, int32 ArrayDim) const
{
	const int32 StructureSize = GetStructureSize();
	if (Dest == nullptr || StructureSize <= 0)
	{
		return;
	}

	for (int32 Index = 0; Index < ArrayDim; ++Index)
	{
		uint8* Element = static_cast<uint8*>(Dest) + Index * StructureSize;
		for (TFieldIterator<FProperty> It(this); It; ++It)
		{
			FProperty* Property = *It;
			uint8* Data = Property->ContainerPtrToValuePtr<uint8>(Element);
			const FName PropertyName = Property->GetFName();

			if (const double* DefaultValue = NumericDefaults.Find(PropertyName))
			{
				if (FIntProperty* IntProperty = CastField<FIntProperty>(Property))
				{
					IntProperty->SetPropertyValue(Data, static_cast<int32>(*DefaultValue));
				}
				else if (FUInt32Property* UInt32Property = CastField<FUInt32Property>(Property))
				{
					UInt32Property->SetPropertyValue(Data, static_cast<uint32>(*DefaultValue));
				}
				else if (FFloatProperty* FloatProperty = CastField<FFloatProperty>(Property))
				{
					FloatProperty->SetPropertyValue(Data, static_cast<float>(*DefaultValue));
				}
				else if (FDoubleProperty* DoubleProperty = CastField<FDoubleProperty>(Property))
				{
					DoubleProperty->SetPropertyValue(Data, *DefaultValue);
				}
				else if (FBoolProperty* BoolProperty = CastField<FBoolProperty>(Property))
				{
					BoolProperty->SetPropertyValue(Data, *DefaultValue != 0.0);
				}
				else if (FByteProperty* ByteProperty = CastField<FByteProperty>(Property))
				{
					ByteProperty->SetPropertyValue(Data, static_cast<uint8>(*DefaultValue));
				}
				else if (FInt16Property* Int16Property = CastField<FInt16Property>(Property))
				{
					Int16Property->SetPropertyValue(Data, static_cast<int16>(*DefaultValue));
				}
				else if (FUInt16Property* UInt16Property = CastField<FUInt16Property>(Property))
				{
					UInt16Property->SetPropertyValue(Data, static_cast<uint16>(*DefaultValue));
				}
				else if (FInt8Property* Int8Property = CastField<FInt8Property>(Property))
				{
					Int8Property->SetPropertyValue(Data, static_cast<int8>(*DefaultValue));
				}
				else if (FEnumProperty* EnumProperty = CastField<FEnumProperty>(Property))
				{
					if (FNumericProperty* Underlying = EnumProperty->GetUnderlyingProperty())
					{
						Underlying->SetIntPropertyValue(Data, static_cast<int64>(*DefaultValue));
					}
				}
			}
			else if (const FString* DefaultString = StringDefaults.Find(PropertyName))
			{
				if (FStrProperty* StringProperty = CastField<FStrProperty>(Property))
				{
					StringProperty->SetPropertyValue(Data, *DefaultString);
				}
				else if (FNameProperty* NameProperty = CastField<FNameProperty>(Property))
				{
					NameProperty->SetPropertyValue(Data, FName(**DefaultString));
				}
				else if (FTextProperty* TextProperty = CastField<FTextProperty>(Property))
				{
					TextProperty->SetPropertyValue(Data, FText::FromString(*DefaultString));
				}
				else if (FSoftObjectProperty* SoftProperty = CastField<FSoftObjectProperty>(Property))
				{
					SoftProperty->SetPropertyValue(Data, FSoftObjectPtr(FSoftObjectPath(*DefaultString)));
				}
				else if (FUtf8StrProperty* Utf8Property = CastField<FUtf8StrProperty>(Property))
				{
					const FTCHARToUTF8 Utf8(**DefaultString);
					Utf8Property->SetPropertyValue(Data, FUtf8String(reinterpret_cast<const UTF8CHAR*>(Utf8.Get())));
				}
			}
			else if (FStructProperty* StructProperty = CastField<FStructProperty>(Property))
			{
				if (URsScriptStruct* ScriptStruct = Cast<URsScriptStruct>(StructProperty->Struct))
				{
					ScriptStruct->ApplyDefaults(Data, 1);
				}
			}
		}
	}
}

void URsScriptStruct::SetFieldDefaults(const TMap<FName, double>& InNumericDefaults, const TMap<FName, FString>& InStringDefaults)
{
	NumericDefaults = InNumericDefaults;
	StringDefaults = InStringDefaults;
}

#if WITH_EDITOR
void URsScriptStruct::PrepareForRecompile()
{
	Rureal::Internal::BumpAllRsHandleReflectionEpochs();
	if (GetStructureSize() == 0)
	{
		return;
	}

	// 现有属性在其宿主对象重建（reinstance）期间必须保留旧布局。该快照的形状与
	// 当前结构体一致，并保持存活，直到所有依赖字段都已重新指向。
	const FName DuplicateName = MakeUniqueObjectName(GetTransientPackage(), GetClass(),
		*FString::Printf(TEXT("STRUCT_REINST_%s"), *GetName()));
	const TGuardValue DuplicatingGuard(GIsDuplicatingClassForReinstancing, true);
	URsScriptStruct* Duplicate = CastChecked<URsScriptStruct>(
		StaticDuplicateObject(this, GetTransientPackage(), DuplicateName, ~RF_Transactional));
	Duplicate->RemoveFromRoot();
	Duplicate->Guid = Guid;
	Duplicate->PrimaryStruct = this;
	Duplicate->Status = UDSS_Duplicate;
	Duplicate->SetFlags(RF_Transient);
	Duplicate->Bind();
	Duplicate->StaticLink(true);
	Duplicate->DefaultStructInstance.Recreate(Duplicate);
	Duplicate->CopyScriptStruct(Duplicate->DefaultStructInstance.GetStructMemory(), GetDefaultInstance());

	TSet<UStruct*> Owners;
	for (TAllFieldsIterator<FStructProperty> It(RF_NoFlags); It; ++It)
	{
		FStructProperty* Property = *It;
		if (Property->Struct == this)
		{
			Property->Struct = Duplicate;
			Owners.Add(Property->GetOwnerStruct());
		}
	}

	for (UStruct* Owner : Owners)
	{
		Owner->CollectBytecodeAndPropertyReferencedObjects();
	}
}
#endif

#include "Runtime/RsFieldNotifyAdapterBinding.h"

#include "INotifyFieldValueChanged.h"
#include "Interop/RsInterop.h"
#include "Types/RsClass.h"
#include "UObject/UnrealType.h"

bool URsFieldNotifyAdapterBinding::Install(URsClass& Owner,
	const Rureal::Interop::FRsScriptClassDescriptor& Descriptor, FString& OutError)
{
	using namespace Rureal::Interop;
	OutError.Reset();
	// Only inspect newly declared interfaces. A genuine implementation on a native super
	// is not the same thing as adding a zero-offset interface to a dynamic UClass.
	for (const FImplementedInterface& Interface : Owner.Interfaces)
	{
		if (Interface.Class && Interface.Class->IsChildOf(UNotifyFieldValueChanged::StaticClass()))
		{
			OutError = TEXT("dynamic script classes cannot declare the native INotifyFieldValueChanged interface; use URsFieldNotifyAdapter.");
			return false;
		}
	}
	// A fresh policy also invalidates adapters that predate an in-place class rebuild.
	Owner.DynamicBindingObjects.RemoveAll([](const UDynamicBlueprintBinding* Entry)
	{
		return Entry != nullptr && Entry->IsA<URsFieldNotifyAdapterBinding>();
	});
	URsFieldNotifyAdapterBinding* Policy = nullptr;
	for (int32 Index = 0; Index < Descriptor.PropertyCount; ++Index)
	{
		const FRsScriptPropertyDescriptor& Property = Descriptor.Properties[Index];
		if ((Property.Flags & static_cast<uint32>(EScriptPropertyFlags::BlueprintVisible)) == 0)
		{
			continue;
		}
		const auto Kind = static_cast<EScriptTypeKind>(Property.Kind);
		if (Kind != EScriptTypeKind::Int32 && Kind != EScriptTypeKind::Int64 && Kind != EScriptTypeKind::Bool
			&& Kind != EScriptTypeKind::String && Kind != EScriptTypeKind::Name)
		{
			continue;
		}
		// Free-form metadata alone never authorizes dispatch. Do not turn it into a raw
		// storage route on platforms that strip metadata, either.
		bool bAmbiguous = false;
		for (int32 MetaIndex = 0; MetaIndex < Property.MetadataCount; ++MetaIndex)
		{
			const ANSICHAR* Key = Property.Metadata[MetaIndex].Key;
			if (Key && (FCStringAnsi::Stricmp(Key, "BlueprintGetter") == 0 || FCStringAnsi::Stricmp(Key, "BlueprintSetter") == 0))
			{
				bAmbiguous = true;
				break;
			}
		}
		const bool bHasAccessors = Property.Getter != nullptr || Property.Setter != nullptr;
		if (bAmbiguous || (bHasAccessors && (Kind != EScriptTypeKind::Int32 || !Property.Getter || !Property.Setter)))
		{
			continue;
		}
		if (Policy == nullptr)
		{
			Policy = NewObject<URsFieldNotifyAdapterBinding>(&Owner, NAME_None, RF_Transient);
			Owner.DynamicBindingObjects.Add(Policy);
		}
		FRsFieldNotifyAdapterRoute& Route = Policy->Fields.Add(FName(UTF8_TO_TCHAR(Property.Name)));
		if (bHasAccessors)
		{
			Route.Getter = FName(UTF8_TO_TCHAR(Property.Getter));
			Route.Setter = FName(UTF8_TO_TCHAR(Property.Setter));
		}
	}
	return true;
}

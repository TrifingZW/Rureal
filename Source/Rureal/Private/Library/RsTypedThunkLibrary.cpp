#include "Library/RsTypedThunkLibrary.h"

#include "Kismet/BlueprintMapLibrary.h"
#include "Kismet/BlueprintSetLibrary.h"
#include "Kismet/KismetArrayLibrary.h"
#include "UObject/Class.h"
#include "UObject/GarbageCollection.h"
#include "UObject/Script.h"
#include "UObject/UObjectGlobals.h"
#include "UObject/UnrealType.h"

namespace Rureal::TypedThunk
{
	// Generic* 使用传入的属性解释内存。只取本库当前声明的具体属性，不持有跨代指针，
	// 也不使用引擎 CustomThunk 上看似同型的占位属性或调用其 C++ 桩。
	template <typename TProperty, typename TContainer>
	const TProperty* FindContainer(FName FunctionName, FName ParameterName)
	{
		if (!IsInGameThread() || IsGarbageCollecting())
		{
			return nullptr;
		}

		UClass* const Library = URsTypedThunkLibrary::StaticClass();
		UFunction* const Function = Library->FindFunctionByName(FunctionName);
		if (!IsValid(Function) || Function->GetOuterUClass() != Library
			|| !Function->HasAllFunctionFlags(FUNC_Native | FUNC_Static)
			|| Function->HasAnyFunctionFlags(FUNC_Net | FUNC_Event | FUNC_BlueprintEvent | FUNC_Delegate | FUNC_MulticastDelegate))
		{
			return nullptr;
		}

		const TProperty* const Property = FindFProperty<TProperty>(Function, ParameterName);
		return Property != nullptr && Property->GetClass() == TProperty::StaticClass()
			&& Property->HasAllPropertyFlags(CPF_Parm) && !Property->HasAnyPropertyFlags(CPF_ReturnParm)
			&& Property->ArrayDim == 1 && Property->GetSize() == static_cast<int32>(sizeof(TContainer))
			? Property : nullptr;
	}

	template <typename TProperty>
	bool IsLeaf(const FProperty* Property)
	{
		return Property != nullptr && Property->ArrayDim == 1 && Property->GetClass() == TProperty::StaticClass()
			&& Property->GetSize() == static_cast<int32>(sizeof(typename TProperty::TCppType));
	}

	template <typename TInner>
	const FArrayProperty* FindArray(FName FunctionName)
	{
		const FArrayProperty* const Array = FindContainer<FArrayProperty, TArray<typename TInner::TCppType>>(
			FunctionName, TEXT("TargetArray"));
		return Array != nullptr && IsLeaf<TInner>(Array->Inner) ? Array : nullptr;
	}
}

int32 URsTypedThunkLibrary::ArrayAddInt(TArray<int32>& TargetArray, int32 NewItem)
{
	const FArrayProperty* const Array = Rureal::TypedThunk::FindArray<FIntProperty>(
		GET_FUNCTION_NAME_CHECKED(URsTypedThunkLibrary, ArrayAddInt));
	return Array != nullptr ? UKismetArrayLibrary::GenericArray_Add(&TargetArray, Array, &NewItem) : INDEX_NONE;
}

int32 URsTypedThunkLibrary::ArrayAddUniqueInt(TArray<int32>& TargetArray, int32 NewItem)
{
	const FArrayProperty* const Array = Rureal::TypedThunk::FindArray<FIntProperty>(
		GET_FUNCTION_NAME_CHECKED(URsTypedThunkLibrary, ArrayAddUniqueInt));
	return Array != nullptr ? UKismetArrayLibrary::GenericArray_AddUnique(&TargetArray, Array, &NewItem) : INDEX_NONE;
}

int32 URsTypedThunkLibrary::ArrayAddUniqueString(TArray<FString>& TargetArray, const FString& NewItem)
{
	const FArrayProperty* const Array = Rureal::TypedThunk::FindArray<FStrProperty>(
		GET_FUNCTION_NAME_CHECKED(URsTypedThunkLibrary, ArrayAddUniqueString));
	return Array != nullptr ? UKismetArrayLibrary::GenericArray_AddUnique(&TargetArray, Array, &NewItem) : INDEX_NONE;
}

int32 URsTypedThunkLibrary::ArrayFindInt(const TArray<int32>& TargetArray, int32 ItemToFind)
{
	const FArrayProperty* const Array = Rureal::TypedThunk::FindArray<FIntProperty>(
		GET_FUNCTION_NAME_CHECKED(URsTypedThunkLibrary, ArrayFindInt));
	return Array != nullptr ? UKismetArrayLibrary::GenericArray_Find(&TargetArray, Array, &ItemToFind) : INDEX_NONE;
}

bool URsTypedThunkLibrary::ArrayRemoveItemInt(TArray<int32>& TargetArray, int32 Item)
{
	const FArrayProperty* const Array = Rureal::TypedThunk::FindArray<FIntProperty>(
		GET_FUNCTION_NAME_CHECKED(URsTypedThunkLibrary, ArrayRemoveItemInt));
	return Array != nullptr && UKismetArrayLibrary::GenericArray_RemoveItem(&TargetArray, Array, &Item);
}

bool URsTypedThunkLibrary::MapFindIntString(const TMap<int32, FString>& TargetMap, int32 Key, FString& Value)
{
	using namespace Rureal::TypedThunk;
	const FMapProperty* const Map = FindContainer<FMapProperty, TMap<int32, FString>>(
		GET_FUNCTION_NAME_CHECKED(URsTypedThunkLibrary, MapFindIntString), TEXT("TargetMap"));
	FString Found;
	const bool bFound = Map != nullptr && IsLeaf<FIntProperty>(Map->KeyProp) && IsLeaf<FStrProperty>(Map->ValueProp)
		&& UBlueprintMapLibrary::GenericMap_Find(&TargetMap, Map, &Key, &Found);
	Value = MoveTemp(Found);
	return bFound;
}

bool URsTypedThunkLibrary::SetContainsInt(const TSet<int32>& TargetSet, int32 ItemToFind)
{
	using namespace Rureal::TypedThunk;
	const FSetProperty* const Set = FindContainer<FSetProperty, TSet<int32>>(
		GET_FUNCTION_NAME_CHECKED(URsTypedThunkLibrary, SetContainsInt), TEXT("TargetSet"));
	return Set != nullptr && IsLeaf<FIntProperty>(Set->ElementProp)
		&& UBlueprintSetLibrary::GenericSet_Contains(&TargetSet, Set, &ItemToFind);
}

#include "Misc/AutomationTest.h"

#if WITH_DEV_AUTOMATION_TESTS && WITH_EDITOR

#include "Interop/RsInterop.h"
#include "Kismet/KismetArrayLibrary.h"
#include "Library/RsTypedThunkLibrary.h"
#include "Misc/ScopeExit.h"
#include "UObject/Class.h"
#include "UObject/Script.h"
#include "UObject/UnrealType.h"

namespace Bind_UReflection
{
	int32 DescribeCallFrameV1(const void* Function, const ANSICHAR* const* Names, int32 Count, int32* Out);
	void* CreateOwnedCallFrameV1(const void* Function, int32 Size, int32 Alignment, uint64* OutId);
	void ReleaseOwnedCallFrameV1(uint64 Id);
	int32 OwnedCallFrameContainerMatchV1(uint64 Id, const void* Params, int32 Index, int32 Kind, int32 First, int32 Second);
	bool InvokeStaticFunction(UClass* Class, UFunction* Function, uint8* Params, uint8* ReturnAddress);
}

namespace Bind_RsScript
{
	int32 GetParamArrayLength(uint8* Params, void* Function, int32 ParamIndex);
	uint64 GetParamArrayBits(uint8* Params, void* Function, int32 ParamIndex, int32 ElementIndex, uint32 Kind);
}

IMPLEMENT_SIMPLE_AUTOMATION_TEST(FRsTypedThunkArrayFrameTest, "Rureal.Interop.TypedThunk.ArrayFrame",
	EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

bool FRsTypedThunkArrayFrameTest::RunTest(const FString& Parameters)
{
	(void)Parameters;
	if (!TestTrue(TEXT("Inspect reflected adapters on the game thread"), IsInGameThread()))
	{
		return false;
	}

	// Inspect the real wildcard metadata, but never describe, allocate or invoke its placeholder frame.
	UFunction* const Original = UKismetArrayLibrary::StaticClass()->FindFunctionByName(
		GET_FUNCTION_NAME_CHECKED(UKismetArrayLibrary, Array_AddUnique));
	UClass* const Library = URsTypedThunkLibrary::StaticClass();
	UFunction* const Adapter = Library->FindFunctionByName(
		GET_FUNCTION_NAME_CHECKED(URsTypedThunkLibrary, ArrayAddUniqueInt));
	UFunction* const Other = Library->FindFunctionByName(
		GET_FUNCTION_NAME_CHECKED(URsTypedThunkLibrary, ArrayAddUniqueString));
	if (!TestNotNull(TEXT("Engine wildcard"), Original) || !TestNotNull(TEXT("Integer adapter"), Adapter)
		|| !TestNotNull(TEXT("String adapter"), Other))
	{
		return false;
	}
	TestEqual(TEXT("Original array pin"), Original->GetMetaData(TEXT("ArrayParm")), FString(TEXT("TargetArray")));
	TestEqual(TEXT("Original dependent pin"), Original->GetMetaData(TEXT("ArrayTypeDependentParams")), FString(TEXT("NewItem")));
	const FString Source = Original->GetOuterUClass()->GetPathName() + TEXT("::") + Original->GetName();
	// 具体的真实 UE 节点是原节点路径的唯一来源，不能只靠本库声明自证。
	TestEqual(TEXT("Integer adapter names the reflected original"),
		Adapter->GetMetaData(TEXT("RurealTypedThunk")), Source);
	TestEqual(TEXT("String adapter names the reflected original"),
		Other->GetMetaData(TEXT("RurealTypedThunk")), Source);

	// 七个公开适配入口均须是普通静态原生函数，且不得携带通配/自定义 thunk 元数据。
	struct FAdapterContract
	{
		const TCHAR* Name;
		const TCHAR* Source;
	};
	const FAdapterContract Contracts[] = {
		{TEXT("ArrayAddInt"), TEXT("/Script/Engine.KismetArrayLibrary::Array_Add")},
		{TEXT("ArrayAddUniqueInt"), TEXT("/Script/Engine.KismetArrayLibrary::Array_AddUnique")},
		{TEXT("ArrayAddUniqueString"), TEXT("/Script/Engine.KismetArrayLibrary::Array_AddUnique")},
		{TEXT("ArrayFindInt"), TEXT("/Script/Engine.KismetArrayLibrary::Array_Find")},
		{TEXT("ArrayRemoveItemInt"), TEXT("/Script/Engine.KismetArrayLibrary::Array_RemoveItem")},
		{TEXT("MapFindIntString"), TEXT("/Script/Engine.BlueprintMapLibrary::Map_Find")},
		{TEXT("SetContainsInt"), TEXT("/Script/Engine.BlueprintSetLibrary::Set_Contains")},
	};
	TestEqual(TEXT("Every declared adapter is covered"), static_cast<int32>(UE_ARRAY_COUNT(Contracts)), 7);
	for (const FAdapterContract& Contract : Contracts)
	{
		const UFunction* const Function = Library->FindFunctionByName(FName(Contract.Name));
		if (!TestNotNull(Contract.Name, Function))
		{
			return false;
		}
		TestEqual(*FString::Printf(TEXT("%s marker"), Contract.Name),
			Function->GetMetaData(TEXT("RurealTypedThunk")), FString(Contract.Source));
		if (!TestTrue(*FString::Printf(TEXT("%s is a plain static native function"), Contract.Name),
			Function->HasAllFunctionFlags(FUNC_Static | FUNC_Native)
			&& !Function->HasAnyFunctionFlags(FUNC_Net | FUNC_Event | FUNC_BlueprintEvent | FUNC_Delegate | FUNC_MulticastDelegate)
			&& !Function->HasMetaData(TEXT("CustomThunk"))
			&& !Function->HasMetaData(TEXT("ArrayParm")) && !Function->HasMetaData(TEXT("ArrayTypeDependentParams"))
			&& !Function->HasMetaData(TEXT("MapParam")) && !Function->HasMetaData(TEXT("MapKeyParam"))
			&& !Function->HasMetaData(TEXT("MapValueParam")) && !Function->HasMetaData(TEXT("SetParam"))
			&& !Function->HasMetaData(TEXT("CustomStructureParam")) && !Function->HasMetaData(TEXT("Wildcard"))))
		{
			return false;
		}
	}

	const FArrayProperty* const Array = FindFProperty<FArrayProperty>(Adapter, TEXT("TargetArray"));
	const FIntProperty* const Item = FindFProperty<FIntProperty>(Adapter, TEXT("NewItem"));
	const FIntProperty* const Result = CastField<FIntProperty>(Adapter->GetReturnProperty());
	if (!TestTrue(TEXT("Array is a mutable integer reference"), Array != nullptr
		&& CastField<FIntProperty>(Array->Inner) != nullptr
		&& Array->HasAllPropertyFlags(CPF_Parm | CPF_OutParm | CPF_ReferenceParm)
		&& !Array->HasAnyPropertyFlags(CPF_ConstParm))
		|| !TestNotNull(TEXT("Integer value input"), Item) || !TestNotNull(TEXT("Integer index return"), Result))
	{
		return false;
	}

	using namespace Bind_UReflection;
	const ANSICHAR* Names[] = {"TargetArray", "NewItem"};
	int32 Layout[3 + UE_ARRAY_COUNT(Names)] = {};
	if (!TestEqual(TEXT("Describe adapter slots in declaration order"),
		DescribeCallFrameV1(Adapter, Names, UE_ARRAY_COUNT(Names), Layout), 0)
		|| !TestEqual(TEXT("Return slot matches UHT"), Layout[2], Result->GetOffset_ForInternal()))
	{
		return false;
	}

	uint64 Id = 0;
	uint8* const Data = static_cast<uint8*>(CreateOwnedCallFrameV1(Adapter, Layout[0], Layout[1], &Id));
	ON_SCOPE_EXIT
	{
		if (Id != 0)
		{
			ReleaseOwnedCallFrameV1(Id);
		}
	};
	if (!TestNotNull(TEXT("Owned static call frame"), Data))
	{
		return false;
	}
	using Rureal::Interop::EScriptTypeKind;
	constexpr int32 ArrayKind = static_cast<int32>(EScriptTypeKind::Array);
	constexpr int32 IntKind = static_cast<int32>(EScriptTypeKind::Int32);
	constexpr int32 FloatKind = static_cast<int32>(EScriptTypeKind::Float);
	TestEqual(TEXT("Reject same-width wrong element even when empty"),
		OwnedCallFrameContainerMatchV1(Id, Data, 0, ArrayKind, FloatKind, 0), 0);
	if (!TestEqual(TEXT("Admit concrete integer array"), OwnedCallFrameContainerMatchV1(Id, Data, 0, ArrayKind, IntKind, 0), 1))
	{
		return false;
	}
	Item->SetPropertyValue_InContainer(Data, 41);
	uint8* const ReturnAddress = Data + Layout[2];
	TestFalse(TEXT("An owned frame cannot be reused for another specialization"),
		InvokeStaticFunction(Library, Other, Data, ReturnAddress));
	TestFalse(TEXT("Missing return address prevents invocation"), InvokeStaticFunction(Library, Adapter, Data, nullptr));
	TestEqual(TEXT("Rejected calls leave the array empty"), Bind_RsScript::GetParamArrayLength(Data, Adapter, 0), 0);
	if (!TestTrue(TEXT("Dispatch via the host's CDO path"), InvokeStaticFunction(Library, Adapter, Data, ReturnAddress))
		|| !TestEqual(TEXT("First insertion index"), Result->GetPropertyValue_InContainer(Data), 0)
		|| !TestEqual(TEXT("InOut array grew"), Bind_RsScript::GetParamArrayLength(Data, Adapter, 0), 1))
	{
		return false;
	}
	TestEqual(TEXT("Read back through the production array codec"),
		Bind_RsScript::GetParamArrayBits(Data, Adapter, 0, 0, IntKind), uint64(41));
	TestTrue(TEXT("Duplicate still dispatches"), InvokeStaticFunction(Library, Adapter, Data, ReturnAddress));
	TestEqual(TEXT("Kismet duplicate sentinel, not the existing index"), Result->GetPropertyValue_InContainer(Data), INDEX_NONE);
	TestEqual(TEXT("Duplicate is not appended"), Bind_RsScript::GetParamArrayLength(Data, Adapter, 0), 1);
	return true;
}

IMPLEMENT_SIMPLE_AUTOMATION_TEST(FRsTypedThunkContainersTest, "Rureal.Interop.TypedThunk.Containers",
	EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

bool FRsTypedThunkContainersTest::RunTest(const FString& Parameters)
{
	(void)Parameters;
	if (!TestTrue(TEXT("Container adapters run on the game thread"), IsInGameThread()))
	{
		return false;
	}

	TArray<int32> EdgeValues;
	TestEqual(TEXT("Find in an empty array"), URsTypedThunkLibrary::ArrayFindInt(EdgeValues, 0), INDEX_NONE);
	TestFalse(TEXT("Remove from an empty array"), URsTypedThunkLibrary::ArrayRemoveItemInt(EdgeValues, 0));
	TestEqual(TEXT("First add stores zero at index zero"), URsTypedThunkLibrary::ArrayAddInt(EdgeValues, 0), 0);
	TestEqual(TEXT("INDEX_NONE is a valid item"), URsTypedThunkLibrary::ArrayAddUniqueInt(EdgeValues, INDEX_NONE), 1);
	TestEqual(TEXT("Find returns the index, not the item"), URsTypedThunkLibrary::ArrayFindInt(EdgeValues, INDEX_NONE), 1);
	TestEqual(TEXT("Reject duplicate zero"), URsTypedThunkLibrary::ArrayAddUniqueInt(EdgeValues, 0), INDEX_NONE);
	TestTrue(TEXT("Duplicate preserves contents and order"), EdgeValues == TArray<int32>{0, INDEX_NONE});

	TArray<int32> Numbers = {7, -3};
	TestEqual(TEXT("Add permits duplicates"), URsTypedThunkLibrary::ArrayAddInt(Numbers, 7), 2);
	TestTrue(TEXT("Add appends the duplicate"), Numbers == TArray<int32>{7, -3, 7});
	TestEqual(TEXT("Find returns the first index"), URsTypedThunkLibrary::ArrayFindInt(Numbers, 7), 0);
	TestTrue(TEXT("Remove all matching entries"), URsTypedThunkLibrary::ArrayRemoveItemInt(Numbers, 7));
	TestTrue(TEXT("Keep non-matching entries"), Numbers == TArray<int32>{-3});
	TestEqual(TEXT("Find miss"), URsTypedThunkLibrary::ArrayFindInt(Numbers, 7), INDEX_NONE);
	TestFalse(TEXT("Remove miss"), URsTypedThunkLibrary::ArrayRemoveItemInt(Numbers, 7));
	TestTrue(TEXT("Repeated removal leaves the array unchanged"), Numbers == TArray<int32>{-3});

	TArray<FString> Labels;
	FString Label = FString::ChrN(120, TEXT('x')) + TEXT("中文");
	const FString Expected = Label;
	TestEqual(TEXT("Add nontrivial string"), URsTypedThunkLibrary::ArrayAddUniqueString(Labels, Label), 0);
	Label.Reset();
	TestTrue(TEXT("Array owns its string"), Labels.Num() == 1 && Labels[0] == Expected);
	TestEqual(TEXT("Reject duplicate string"), URsTypedThunkLibrary::ArrayAddUniqueString(Labels, Expected), INDEX_NONE);
	TestEqual(TEXT("No duplicate string"), Labels.Num(), 1);
	TestEqual(TEXT("Append an empty string"), URsTypedThunkLibrary::ArrayAddUniqueString(Labels, FString()), 1);
	TestEqual(TEXT("Reject duplicate empty string"), URsTypedThunkLibrary::ArrayAddUniqueString(Labels, FString()), INDEX_NONE);
	TestTrue(TEXT("Keep exactly one empty string"), Labels == TArray<FString>{Expected, FString()});

	const TMap<int32, FString> Values = {{-2, Expected}, {0, FString()}};
	FString Value = TEXT("sentinel");
	TestFalse(TEXT("Find in an empty map"), URsTypedThunkLibrary::MapFindIntString({}, 0, Value));
	TestTrue(TEXT("Empty map clears previous output"), Value.IsEmpty());
	TestTrue(TEXT("Find string by integer key"), URsTypedThunkLibrary::MapFindIntString(Values, -2, Value));
	TestEqual(TEXT("Copy the hit"), Value, Expected);
	TestFalse(TEXT("Missing key"), URsTypedThunkLibrary::MapFindIntString(Values, 9, Value));
	TestTrue(TEXT("Miss resets pure Out"), Value.IsEmpty());
	Value = TEXT("sentinel");
	TestTrue(TEXT("Present but empty is a hit"), URsTypedThunkLibrary::MapFindIntString(Values, 0, Value));
	TestTrue(TEXT("Empty hit overwrites previous output"), Value.IsEmpty());

	const TSet<int32> Items = {0, -3};
	TestFalse(TEXT("Empty set does not contain zero"), URsTypedThunkLibrary::SetContainsInt({}, 0));
	TestTrue(TEXT("Set contains stored zero"), URsTypedThunkLibrary::SetContainsInt(Items, 0));
	TestTrue(TEXT("Set hit"), URsTypedThunkLibrary::SetContainsInt(Items, -3));
	TestFalse(TEXT("Set miss"), URsTypedThunkLibrary::SetContainsInt(Items, 3));
	return true;
}

#endif // WITH_DEV_AUTOMATION_TESTS && WITH_EDITOR

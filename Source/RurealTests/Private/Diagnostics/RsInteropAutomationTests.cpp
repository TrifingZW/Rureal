#include "Misc/AutomationTest.h"
#include "RsTestFixture.h"

#include "Components/ActorComponent.h"
#include "Containers/UnrealString.h"
#include "Editor.h"
#include "Engine/DataTable.h"
#include "Engine/World.h"
#include "GameFramework/Actor.h"
#include "HAL/UnrealMemory.h"
#include "Internationalization/Text.h"
#include "Internationalization/TextKey.h"
#include "Interop/RsInterop.h"
#include "Interop/RsValueCodec.h"
#include "Misc/Guid.h"
#include "Misc/ScopeExit.h"
#include "RsKeyedBinding.h"
#include "Runtime/RsObjectId.h"
#include "Runtime/RsRuntimeHost.h"
#include "Rureal.h"
#include "Types/RsClass.h"
#include "Types/RsFunction.h"
#include "UObject/PropertyOptional.h"
#include "UObject/Stack.h"
#include "UObject/UnrealType.h"

namespace
{
	/** 按脚本函数布局分配并初始化一次调用帧。 */
	struct FScopedScriptParams
	{
		explicit FScopedScriptParams(UFunction* InFunction)
			: Function(InFunction)
		{
			const int32 Size = FMath::Max<int32>(1, Function->ParmsSize);
			const int32 Alignment = FMath::Max<int32>(16, Function->GetMinAlignment());
			Data = static_cast<uint8*>(FMemory::Malloc(Size, Alignment));
			FMemory::Memzero(Data, Size);
			Function->InitializeStruct(Data);
		}

		~FScopedScriptParams()
		{
			Function->DestroyStruct(Data);
			FMemory::Free(Data);
		}

		UFunction* Function = nullptr;
		uint8* Data = nullptr;
	};

	UClass* FixtureClass()
	{
		return FRurealModule::Get().GetRuntimeHost().FindScriptClass(FName(TestFixtureActorName()));
	}

	UWorld* FixtureWorld()
	{
		return GEditor != nullptr ? GEditor->GetEditorWorldContext().World() : nullptr;
	}

	AActor* SpawnFixtureActor(FAutomationTestBase& Test)
	{
		FRurealRuntimeHost& Host = FRurealModule::Get().GetRuntimeHost();
		URsClass* ScriptClass = Host.FindScriptClass(FName(TestFixtureActorName()));
		if (!Test.TestNotNull(TEXT("test fixture actor is registered"), ScriptClass))
		{
			return nullptr;
		}

		UWorld* World = FixtureWorld();
		if (!Test.TestNotNull(TEXT("Editor world is available"), World))
		{
			return nullptr;
		}

		FActorSpawnParameters Parameters;
		Parameters.SpawnCollisionHandlingOverride = ESpawnActorCollisionHandlingMethod::AlwaysSpawn;
		AActor* Actor = World->SpawnActor<AActor>(ScriptClass, FTransform::Identity, Parameters);
		Test.TestNotNull(TEXT("Fixture actor spawns"), Actor);
		return Actor;
	}

	UFunction* RequireFunction(FAutomationTestBase& Test, UClass* Class, const TCHAR* Name)
	{
		UFunction* Function = Class != nullptr ? Class->FindFunctionByName(Name) : nullptr;
		Test.TestNotNull(FString::Printf(TEXT("%s is generated"), Name), Function);
		return Function;
	}

	template <typename TInnerProperty, typename TValue>
	void TestWideOptionalRoundtrip(FAutomationTestBase& Test, AActor* Actor, const TCHAR* Name, TValue Sample)
	{
		UFunction* Function = RequireFunction(Test, Actor->GetClass(), Name);
		if (Function == nullptr)
		{
			return;
		}

		const FString Label = FString(Name) + TEXT(": ");
		FOptionalProperty* Value = FindFProperty<FOptionalProperty>(Function, TEXT("Value"));
		FOptionalProperty* Return = FindFProperty<FOptionalProperty>(Function, TEXT("ReturnValue"));
		const TInnerProperty* ValueInner = Value != nullptr ? CastField<TInnerProperty>(Value->GetValueProperty()) : nullptr;
		const TInnerProperty* ReturnInner = Return != nullptr ? CastField<TInnerProperty>(Return->GetValueProperty()) : nullptr;
		if (!Test.TestNotNull(Label + TEXT("optional input has the expected integer type"), ValueInner)
			|| !Test.TestNotNull(Label + TEXT("optional return has the expected integer type"), ReturnInner))
		{
			return;
		}

		FScopedScriptParams Params(Function);
		uint8* ValueData = Value->ContainerPtrToValuePtr<uint8>(Params.Data);
		uint8* ReturnData = Return->ContainerPtrToValuePtr<uint8>(Params.Data);
		ValueInner->SetPropertyValue(Value->MarkSetAndGetInitializedValuePointerToReplace(ValueData), Sample);
		Actor->ProcessEvent(Function, Params.Data);
		if (Test.TestTrue(Label + TEXT("Some returns a set value"), Return->IsSet(ReturnData)))
		{
			// Compare the full-width value without relying on an unsigned TestEqual overload.
			Test.TestTrue(Label + TEXT("Some preserves every integer bit"),
				ReturnInner->GetPropertyValue(Return->GetValuePointerForRead(ReturnData)) == Sample);
		}

		Value->MarkUnset(ValueData);
		Actor->ProcessEvent(Function, Params.Data);
		Test.TestFalse(Label + TEXT("None clears the previous return value"), Return->IsSet(ReturnData));
	}

	/** 直接经宿主登记的 Rust 跳板调用，验证真实 ABI 参数帧。 */
	bool InvokeScript(UObject* Object, UFunction* Function, uint8* Params, bool& bOutSuccess)
	{
		URsFunction* ScriptFunction = Cast<URsFunction>(Function);
		if (ScriptFunction == nullptr || ScriptFunction->RustBinding == nullptr
			|| ScriptFunction->RustBinding->Invoke == nullptr)
		{
			bOutSuccess = false;
			return false;
		}

		Rureal::Interop::FRsScriptCallContext Context;
		Context.Params = Params;
		Context.ParamOffsets = ScriptFunction->RustBinding->ParamOffsets.GetData();
		Context.ReturnAddress = Function->ReturnValueOffset != MAX_uint16
			? Params + Function->ReturnValueOffset
			: nullptr;
		Context.Function = Function;

		bOutSuccess = ScriptFunction->RustBinding->Invoke(
			Rureal::Interop::MakeObjectId(Object),
			&Context) == 0;
		return bOutSuccess;
	}

	constexpr uint32 ReverseFrameWrittenValue = 0x12345678u;
	constexpr uint32 ReverseFrameWrittenReturn = 0x87654321u;
	constexpr int32 ReverseFrameError = 77;

	struct FReverseFrameProbe
	{
		int32 Calls = 0;
		uint32 InitialValue = 0;
		bool bWroteReturn = false;
	};

	FReverseFrameProbe* ActiveReverseFrameProbe = nullptr;

	template <int32 Status>
	int32 WriteReverseFrame(uint64, const Rureal::Interop::FRsScriptCallContext* Context)
	{
		++ActiveReverseFrameProbe->Calls;
		uint32& Value = *reinterpret_cast<uint32*>(Context->Params + Context->ParamOffsets[0]);
		ActiveReverseFrameProbe->InitialValue = Value;
		Value = ReverseFrameWrittenValue;
		if (Context->ReturnAddress != nullptr)
		{
			*reinterpret_cast<uint32*>(Context->ReturnAddress) = ReverseFrameWrittenReturn;
			ActiveReverseFrameProbe->bWroteReturn = true;
		}
		return Status;
	}
}

IMPLEMENT_SIMPLE_AUTOMATION_TEST(
	FRsDataTableRowAutomationTest,
	"Rureal.DataTableRow",
	EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

bool FRsDataTableRowAutomationTest::RunTest(const FString& Parameters)
{
	(void)Parameters;
	AActor* Actor = SpawnFixtureActor(*this);
	if (Actor == nullptr)
	{
		return false;
	}
	ON_SCOPE_EXIT { if (IsValid(Actor)) { Actor->Destroy(); } };

	FRurealRuntimeHost& Host = FRurealModule::Get().GetRuntimeHost();
	UScriptStruct* RowStruct = Host.FindScriptStruct(FName(TestFixturePointStructName()));
	if (!TestNotNull(TEXT("test fixture struct is registered"), RowStruct))
	{
		return false;
	}

	UDataTable* Table = NewObject<UDataTable>(GetTransientPackage(), FName(TEXT("RurealRowFixture")), RF_Transient);
	Table->RowStruct = RowStruct;
	const TArray<FString> Errors = Table->CreateTableFromCSVString(TEXT("Name,X,Y\nRow,1.5,2.5\n"));
	if (!TestTrue(TEXT("CSV row imports"), Errors.IsEmpty()))
	{
		AddError(FString::Join(Errors, TEXT("; ")));
		return false;
	}

	UFunction* ReadRow = RequireFunction(*this, FixtureClass(), TestFixtureFunctionName(ERsTestProbe::ReadPointRow));
	if (ReadRow == nullptr)
	{
		return false;
	}

	FObjectProperty* TableParam = FindFProperty<FObjectProperty>(ReadRow, TEXT("Table"));
	FFloatProperty* Return = FindFProperty<FFloatProperty>(ReadRow, TEXT("ReturnValue"));
	if (!TestNotNull(TEXT("ReadPointRow takes a data table"), TableParam)
		|| !TestNotNull(TEXT("ReadPointRow returns a float"), Return))
	{
		return false;
	}

	FScopedScriptParams Params(ReadRow);
	TableParam->SetObjectPropertyValue_InContainer(Params.Data, Table);
	bool bInvoked = false;
	InvokeScript(Actor, ReadRow, Params.Data, bInvoked);
	TestTrue(TEXT("ReadPointRow thunk succeeds"), bInvoked);
	TestEqual(TEXT("ReadPointRow reads the verified row layout"), Return->GetPropertyValue_InContainer(Params.Data), 4.0f);

	// 同大小异类型：另一个 8 字节结构体但路径不同，必须拒绝。
	UScriptStruct* AltStruct = Host.FindScriptStruct(FName(TestFixturePointAltStructName()));
	if (!TestNotNull(TEXT("test fixture alt struct is registered"), AltStruct))
	{
		return false;
	}
	UDataTable* OtherTable = NewObject<UDataTable>(GetTransientPackage(), FName(TEXT("RurealRowWrongType")), RF_Transient);
	OtherTable->RowStruct = AltStruct;
	const TArray<FString> OtherErrors = OtherTable->CreateTableFromCSVString(TEXT("Name,X,Y\nRow,1,2\n"));
	if (TestTrue(TEXT("wrong-type row imports"), OtherErrors.IsEmpty()))
	{
		FScopedScriptParams OtherParams(ReadRow);
		TableParam->SetObjectPropertyValue_InContainer(OtherParams.Data, OtherTable);
		bool bOtherInvoked = false;
		InvokeScript(Actor, ReadRow, OtherParams.Data, bOtherInvoked);
		TestTrue(TEXT("ReadPointRow thunk succeeds for the wrong-type table"), bOtherInvoked);
		TestEqual(
			TEXT("same-size different-type rows are rejected"),
			Return->GetPropertyValue_InContainer(OtherParams.Data),
			-1.0f);
	}

	// 缺行：类型正确但没有 Row 行，必须拒绝而不是返回默认值。
	UDataTable* EmptyTable = NewObject<UDataTable>(GetTransientPackage(), FName(TEXT("RurealRowMissing")), RF_Transient);
	EmptyTable->RowStruct = RowStruct;
	const TArray<FString> EmptyErrors = EmptyTable->CreateTableFromCSVString(TEXT("Name,X,Y\nOther,1.0,2.0\n"));
	if (TestTrue(TEXT("missing-row table imports"), EmptyErrors.IsEmpty()))
	{
		FScopedScriptParams EmptyParams(ReadRow);
		TableParam->SetObjectPropertyValue_InContainer(EmptyParams.Data, EmptyTable);
		bool bEmptyInvoked = false;
		InvokeScript(Actor, ReadRow, EmptyParams.Data, bEmptyInvoked);
		TestTrue(TEXT("ReadPointRow thunk succeeds for the missing-row table"), bEmptyInvoked);
		TestEqual(
			TEXT("missing rows are rejected"),
			Return->GetPropertyValue_InContainer(EmptyParams.Data),
			-1.0f);
	}

	return true;
}

IMPLEMENT_SIMPLE_AUTOMATION_TEST(
	FRsRuntimeLifecycleAutomationTest,
	"Rureal.RuntimeLifecycle",
	EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

bool FRsRuntimeLifecycleAutomationTest::RunTest(const FString& Parameters)
{
	(void)Parameters;

	const uint64 Capabilities = Rureal::Interop::GetHostCapabilities();
	TestTrue(
		TEXT("Structured errors are advertised"),
		(Capabilities & Rureal::Interop::Capabilities::StructuredErrors) != 0);
	TestTrue(
		TEXT("Reentrancy guard is advertised"),
		(Capabilities & Rureal::Interop::Capabilities::ReentrancyGuard) != 0);
	TestTrue(
		TEXT("Task diagnostics are advertised"),
		(Capabilities & Rureal::Interop::Capabilities::TaskDiagnostics) != 0);

	TestTrue(TEXT("Task lifecycle self-test passes"), Rureal::Interop::RunTaskLifecycleSelfTest());
	TestTrue(TEXT("Fast-path self-test passes"), Rureal::Interop::RunFastPathSelfTest());
	TestEqual(TEXT("No stale script tasks remain"), Rureal::Interop::GetPendingTaskCount(), 0);

	return true;
}

IMPLEMENT_SIMPLE_AUTOMATION_TEST(
	FRsInteropWideIntegerAutomationTest,
	"Rureal.InteropWideIntegers",
	EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

bool FRsInteropWideIntegerAutomationTest::RunTest(const FString& Parameters)
{
	(void)Parameters;
	AActor* Actor = SpawnFixtureActor(*this);
	if (Actor == nullptr)
	{
		return false;
	}
	ON_SCOPE_EXIT { if (IsValid(Actor)) { Actor->Destroy(); } };

	UClass* Class = FixtureClass();
	TestTrue(TEXT("Spawned actor uses the script class directly"), Actor->GetClass() == Class);
	UFunction* Ping = RequireFunction(*this, Class, TestFixtureFunctionName(ERsTestProbe::Ping));
	if (Ping != nullptr)
	{
		FScopedScriptParams PingParams(Ping);
		FIntProperty* PingReturn = FindFProperty<FIntProperty>(Ping, TEXT("ReturnValue"));
		bool bPingInvoked = false;
		InvokeScript(Actor, Ping, PingParams.Data, bPingInvoked);
		TestTrue(TEXT("Ping thunk succeeds"), bPingInvoked);
		if (PingReturn != nullptr)
		{
			TestEqual(TEXT("Spawned actor dispatches Ping"), PingReturn->GetPropertyValue_InContainer(PingParams.Data), 1);
		}
	}

	UFunction* EchoWide = RequireFunction(*this, Class, TestFixtureFunctionName(ERsTestProbe::EchoWide));
	if (EchoWide != nullptr)
	{
		TestTrue(TEXT("EchoWide is native"), EchoWide->HasAnyFunctionFlags(FUNC_Native));
		TestNotNull(TEXT("EchoWide has a native thunk"), EchoWide->GetNativeFunc());
		TestTrue(
			TEXT("EchoWide uses the parameter thunk"),
			EchoWide->GetNativeFunc() == &URsFunction::InvokeRust_Params);
		TestTrue(TEXT("EchoWide has no event graph fast path"), EchoWide->EventGraphFunction == nullptr);
		TestTrue(
			TEXT("EchoWide callspace is local"),
			(Actor->GetFunctionCallspace(EchoWide, nullptr) & FunctionCallspace::Local) != 0);
		TestTrue(
			TEXT("Spawned actor resolves the same UFunction"),
			Actor->GetClass()->FindFunctionByName(TestFixtureFunctionName(ERsTestProbe::EchoWide)) == EchoWide);
	}
	UFunction* EchoUnsigned = RequireFunction(*this, Class, TestFixtureFunctionName(ERsTestProbe::EchoUnsigned));
	UFunction* SumWide = RequireFunction(*this, Class, TestFixtureFunctionName(ERsTestProbe::SumWide));
	UFunction* MapRoundtrip = RequireFunction(*this, Class, TestFixtureFunctionName(ERsTestProbe::MapRoundtrip));
	URsFunction* BumpAdjacentWideMapKeys = Cast<URsFunction>(RequireFunction(*this, Class, TestFixtureFunctionName(ERsTestProbe::BumpAdjacentWideMapKeys)));
	URsFunction* ColorArray = Cast<URsFunction>(RequireFunction(*this, Class, TestFixtureFunctionName(ERsTestProbe::ColorArray)));
	if (EchoWide == nullptr || EchoUnsigned == nullptr || SumWide == nullptr || MapRoundtrip == nullptr
		|| !TestTrue(TEXT("BumpAdjacentWideMapKeys has a real Rust invoke binding"),
			BumpAdjacentWideMapKeys != nullptr && BumpAdjacentWideMapKeys->RustBinding != nullptr
			&& BumpAdjacentWideMapKeys->RustBinding->Invoke != nullptr)
		|| !TestTrue(TEXT("ColorArray has a real Rust invoke binding"),
			ColorArray != nullptr && ColorArray->RustBinding != nullptr && ColorArray->RustBinding->Invoke != nullptr))
	{
		return false;
	}

	{
		FScopedScriptParams Params(EchoWide);
		FInt64Property* Value = FindFProperty<FInt64Property>(EchoWide, TEXT("Value"));
		FInt64Property* Return = FindFProperty<FInt64Property>(EchoWide, TEXT("ReturnValue"));
		if (TestNotNull(TEXT("EchoWide has a 64-bit parameter and return"), Value)
			&& TestNotNull(TEXT("EchoWide exposes a 64-bit return slot"), Return))
		{
			for (const int64 Sample : {int64(9007199254740993LL), int64(0x7FFFFFFFFFFFFFFFLL), int64(-9007199254740993LL)})
			{
				Value->SetPropertyValue_InContainer(Params.Data, Sample);
				bool bInvoked = false;
				InvokeScript(Actor, EchoWide, Params.Data, bInvoked);
				TestTrue(TEXT("EchoWide thunk succeeds"), bInvoked);
				TestEqual(
					FString::Printf(TEXT("EchoWide preserves %lld"), static_cast<long long>(Sample)),
					Return->GetPropertyValue_InContainer(Params.Data),
					Sample);
			}
		}
	}

	{
		FScopedScriptParams Params(EchoUnsigned);
		FUInt64Property* Value = FindFProperty<FUInt64Property>(EchoUnsigned, TEXT("Value"));
		FUInt64Property* Return = FindFProperty<FUInt64Property>(EchoUnsigned, TEXT("ReturnValue"));
		if (TestNotNull(TEXT("EchoUnsigned has a u64 parameter and return"), Value)
			&& TestNotNull(TEXT("EchoUnsigned exposes a u64 return slot"), Return))
		{
			for (const uint64 Sample : {uint64(0xFFFFFFFFFFFFFFFFull), uint64(9007199254740993ull)})
			{
				Value->SetPropertyValue_InContainer(Params.Data, Sample);
				bool bInvoked = false;
				InvokeScript(Actor, EchoUnsigned, Params.Data, bInvoked);
				TestTrue(TEXT("EchoUnsigned thunk succeeds"), bInvoked);
				TestEqual(
					FString::Printf(TEXT("EchoUnsigned preserves %llu"), static_cast<unsigned long long>(Sample)),
					Return->GetPropertyValue_InContainer(Params.Data),
					Sample);
			}
		}
	}

	{
		FScopedScriptParams Params(SumWide);
		FArrayProperty* Value = FindFProperty<FArrayProperty>(SumWide, TEXT("Values"));
		FInt64Property* Return = FindFProperty<FInt64Property>(SumWide, TEXT("ReturnValue"));
		if (TestNotNull(TEXT("SumWide takes an i64 array"), Value)
			&& TestNotNull(TEXT("SumWide returns i64"), Return))
		{
			FScriptArrayHelper Helper(Value, Value->ContainerPtrToValuePtr<uint8>(Params.Data));
			for (const int64 Sample : {int64(4503599627370497LL), int64(4503599627370497LL)})
			{
				const int32 Index = Helper.AddValue();
				CastFieldChecked<FInt64Property>(Value->Inner)
					->SetPropertyValue(Helper.GetRawPtr(Index), Sample);
			}
			bool bInvoked = false;
			InvokeScript(Actor, SumWide, Params.Data, bInvoked);
			TestTrue(TEXT("SumWide thunk succeeds"), bInvoked);
			TestEqual(
				TEXT("SumWide adds values above the f64 exact range"),
				Return->GetPropertyValue_InContainer(Params.Data),
				int64(9007199254740994LL));
		}
	}

	{
		FScopedScriptParams Params(MapRoundtrip);
		FMapProperty* Value = FindFProperty<FMapProperty>(MapRoundtrip, TEXT("Values"));
		if (TestNotNull(TEXT("MapRoundtrip takes a string/i64 map"), Value))
		{
			TestTrue(TEXT("MapRoundtrip parameter is a mutable reference"), Value->HasAnyPropertyFlags(CPF_OutParm | CPF_ReferenceParm));
			FScriptMapHelper Helper(Value, Value->ContainerPtrToValuePtr<uint8>(Params.Data));
			const int64 Wide = 9007199254740993LL;
			FString Key(TEXT("Wide"));
			Helper.AddPair(&Key, &Wide);
			bool bInvoked = false;
			InvokeScript(Actor, MapRoundtrip, Params.Data, bInvoked);
			TestTrue(TEXT("MapRoundtrip thunk succeeds"), bInvoked);

			FScriptMapHelper Result(Value, Value->ContainerPtrToValuePtr<uint8>(Params.Data));
			TestEqual(TEXT("MapRoundtrip keeps one entry"), Result.Num(), 1);
			bool bFound = false;
			for (int32 Index = 0; Index < Result.Num(); ++Index)
			{
				const int32 Internal = Result.FindInternalIndex(Index);
				if (Internal == INDEX_NONE)
				{
					continue;
				}
				FStrProperty* KeyProperty = CastField<FStrProperty>(Result.GetKeyProperty());
				FInt64Property* ValueProperty = CastField<FInt64Property>(Result.GetValueProperty());
				if (KeyProperty != nullptr && ValueProperty != nullptr)
				{
					const FString ReturnedKey = KeyProperty->GetPropertyValue(Result.GetKeyPtr(Internal));
					const int64 ReturnedValue = ValueProperty->GetPropertyValue(Result.GetValuePtr(Internal));
					if (ReturnedKey == Key)
					{
						bFound = true;
						TestEqual(TEXT("MapRoundtrip preserves the wide value"), ReturnedValue, Wide);
					}
				}
			}
			TestTrue(TEXT("MapRoundtrip preserves the string key"), bFound);
		}
	}

	TGuardValue<bool> AllowScriptExecution(GAllowActorScriptExecutionInEditor, true);
	{
		FScopedScriptParams Params(BumpAdjacentWideMapKeys);
		FMapProperty* Values = FindFProperty<FMapProperty>(BumpAdjacentWideMapKeys, TEXT("Values"));
		FInt64Property* Key = Values != nullptr ? CastField<FInt64Property>(Values->KeyProp) : nullptr;
		FIntProperty* Value = Values != nullptr ? CastField<FIntProperty>(Values->ValueProp) : nullptr;
		if (TestTrue(TEXT("BumpAdjacentWideMapKeys takes a mutable i64/i32 map"),
			Key != nullptr && Value != nullptr && Values->HasAllPropertyFlags(CPF_Parm | CPF_OutParm | CPF_ReferenceParm)
			&& !Values->HasAnyPropertyFlags(CPF_ConstParm)))
		{
			// These distinct integers have the same representation if rounded through a double.
			constexpr int64 LowKey = 9007199254740992LL;
			constexpr int64 HighKey = LowKey + 1;
			constexpr int32 LowValue = 10;
			constexpr int32 HighValue = 20;
			FScriptMapHelper Map(Values, Values->ContainerPtrToValuePtr<uint8>(Params.Data));
			Map.AddPair(&LowKey, &LowValue);
			Map.AddPair(&HighKey, &HighValue);
			TestEqual(TEXT("Caller map starts with both adjacent keys"), Map.Num(), 2);

			FRsRustFunctionBinding& Binding = *BumpAdjacentWideMapKeys->RustBinding;
			const int32 InvokeCountBefore = Binding.InvokeCount;
			TGuardValue<int32> RestoreInvokeCount(Binding.InvokeCount, InvokeCountBefore);
			Actor->ProcessEvent(BumpAdjacentWideMapKeys, Params.Data);
			TestEqual(TEXT("Wide-key map call succeeds once"), Binding.InvokeCount - InvokeCountBefore, 1);
			TestEqual(TEXT("Wide-key map retains two entries"), Map.Num(), 2);

			bool bFoundLow = false;
			bool bFoundHigh = false;
			for (int32 Index = 0; Index < Map.GetMaxIndex(); ++Index)
			{
				if (!Map.IsValidIndex(Index))
				{
					continue;
				}
				const int64 ReturnedKey = Key->GetPropertyValue(Map.GetKeyPtr(Index));
				const int32 ReturnedValue = Value->GetPropertyValue(Map.GetValuePtr(Index));
				if (ReturnedKey == LowKey)
				{
					bFoundLow = true;
					TestEqual(TEXT("Rust updates the value for 2^53"), ReturnedValue, LowValue + 1);
				}
				else if (ReturnedKey == HighKey)
				{
					bFoundHigh = true;
					TestEqual(TEXT("Rust updates the value for 2^53 + 1"), ReturnedValue, HighValue + 2);
				}
			}
			TestTrue(TEXT("Wide-key map preserves the key 2^53"), bFoundLow);
			TestTrue(TEXT("Wide-key map preserves the key 2^53 + 1"), bFoundHigh);
		}
	}

	{
		FScopedScriptParams Params(ColorArray);
		FArrayProperty* Value = FindFProperty<FArrayProperty>(ColorArray, TEXT("Colors"));
		if (TestNotNull(TEXT("ColorArray takes an enum array"), Value))
		{
			TestTrue(TEXT("ColorArray parameter is a mutable reference"),
				Value->HasAllPropertyFlags(CPF_Parm | CPF_OutParm | CPF_ReferenceParm)
				&& !Value->HasAnyPropertyFlags(CPF_ConstParm));
			FEnumProperty* Inner = CastField<FEnumProperty>(Value->Inner);
			if (TestNotNull(TEXT("ColorArray element is an enum"), Inner))
			{
				FScriptArrayHelper Helper(Value, Value->ContainerPtrToValuePtr<uint8>(Params.Data));
				const int32 Index = Helper.AddValue();
				Inner->GetUnderlyingProperty()->SetIntPropertyValue(Helper.GetRawPtr(Index), int64(1));
				bool bInvoked = false;
				InvokeScript(Actor, ColorArray, Params.Data, bInvoked);
				TestTrue(TEXT("ColorArray thunk succeeds"), bInvoked);
				FScriptArrayHelper Result(Value, Value->ContainerPtrToValuePtr<uint8>(Params.Data));
				TestEqual(TEXT("ColorArray keeps the length"), Result.Num(), 1);
				if (Result.Num() > 0)
				{
					TestEqual(
						TEXT("ColorArray preserves the enum value"),
						Inner->GetUnderlyingProperty()->GetSignedIntPropertyValue(Result.GetRawPtr(0)),
						int64(1));
				}

				FScopedScriptParams RejectedParams(ColorArray);
				FScriptArrayHelper Caller(Value, Value->ContainerPtrToValuePtr<uint8>(RejectedParams.Data));
				constexpr int64 UnknownColor = 127;
				const int64 CallerColors[] = {1, UnknownColor, 2};
				FNumericProperty* Underlying = Inner->GetUnderlyingProperty();
				for (const int64 Color : CallerColors)
				{
					Underlying->SetIntPropertyValue(Caller.GetRawPtr(Caller.AddValue()), Color);
				}

				FRsRustFunctionBinding& Binding = *ColorArray->RustBinding;
				const int32 InvokeCountBefore = Binding.InvokeCount;
				TGuardValue<int32> RestoreInvokeCount(Binding.InvokeCount, InvokeCountBefore);
				AddExpectedError(TEXT("Rust script function 'ColorArray' failed with code -1."),
					EAutomationExpectedErrorFlags::Contains, 1);
				Actor->ProcessEvent(ColorArray, RejectedParams.Data);

				TestEqual(TEXT("ColorArray rejects the unknown discriminant"), Binding.InvokeCount - InvokeCountBefore, 0);
				if (TestEqual(TEXT("Rejected ColorArray preserves the caller array length"), Caller.Num(), static_cast<int32>(UE_ARRAY_COUNT(CallerColors))))
				{
					for (int32 Slot = 0; Slot < Caller.Num(); ++Slot)
					{
						TestEqual(FString::Printf(TEXT("Rejected ColorArray preserves caller slot %d"), Slot),
							Underlying->GetSignedIntPropertyValue(Caller.GetRawPtr(Slot)), CallerColors[Slot]);
					}
				}
			}
		}
	}

	return true;
}

IMPLEMENT_SIMPLE_AUTOMATION_TEST(
	FRsInteropOptionalRoundtripAutomationTest,
	"Rureal.InteropOptionalRoundtrip",
	EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

bool FRsInteropOptionalRoundtripAutomationTest::RunTest(const FString& Parameters)
{
	(void)Parameters;
	AActor* Actor = SpawnFixtureActor(*this);
	if (Actor == nullptr)
	{
		return false;
	}
	ON_SCOPE_EXIT { Actor->Destroy(); };
	TGuardValue<bool> AllowScriptExecution(GAllowActorScriptExecutionInEditor, true);

	TestWideOptionalRoundtrip<FInt64Property>(*this, Actor, TEXT("EchoOptionalWide"), int64(-9007199254740993LL));
	TestWideOptionalRoundtrip<FUInt64Property>(*this, Actor, TEXT("EchoOptionalUnsigned"), uint64(MAX_uint64 - 2));

	URsFunction* Function = Cast<URsFunction>(RequireFunction(*this, Actor->GetClass(), TestFixtureFunctionName(ERsTestProbe::OptionalColorRoundtrip)));
	if (!TestTrue(TEXT("OptionalColorRoundtrip has a real Rust invoke binding"),
		Function != nullptr && Function->RustBinding != nullptr && Function->RustBinding->Invoke != nullptr))
	{
		return false;
	}

	FOptionalProperty* Value = FindFProperty<FOptionalProperty>(Function, TEXT("Value"));
	FOptionalProperty* Return = FindFProperty<FOptionalProperty>(Function, TEXT("ReturnValue"));
	const FEnumProperty* ValueEnum = Value != nullptr ? CastField<FEnumProperty>(Value->GetValueProperty()) : nullptr;
	const FEnumProperty* ReturnEnum = Return != nullptr ? CastField<FEnumProperty>(Return->GetValueProperty()) : nullptr;
	const UEnum* Color = FRurealModule::Get().GetRuntimeHost().FindScriptEnum(FName(TestFixtureColorEnumName()));
	if (!TestTrue(TEXT("OptionalColorRoundtrip input and return wrap ETestRustColor"),
		Color != nullptr && ValueEnum != nullptr && ValueEnum->GetEnum() == Color
		&& ReturnEnum != nullptr && ReturnEnum->GetEnum() == Color))
	{
		return false;
	}

	const FNumericProperty* ValueInner = ValueEnum->GetUnderlyingProperty();
	const FNumericProperty* ReturnInner = ReturnEnum->GetUnderlyingProperty();
	FScopedScriptParams Params(Function);
	uint8* ValueData = Value->ContainerPtrToValuePtr<uint8>(Params.Data);
	uint8* ReturnData = Return->ContainerPtrToValuePtr<uint8>(Params.Data);
	FRsRustFunctionBinding& Binding = *Function->RustBinding;
	const int32 InvokeCountBefore = Binding.InvokeCount;
	TGuardValue<int32> RestoreInvokeCount(Binding.InvokeCount, InvokeCountBefore);

	ValueInner->SetIntPropertyValue(Value->MarkSetAndGetInitializedValuePointerToReplace(ValueData), int64(0));
	Actor->ProcessEvent(Function, Params.Data);
	if (TestTrue(TEXT("Some(Red) is set even though its discriminant is zero"), Return->IsSet(ReturnData)))
	{
		TestEqual(TEXT("Some(Red) preserves discriminant zero"),
			ReturnInner->GetSignedIntPropertyValue(Return->GetValuePointerForRead(ReturnData)), int64(0));
	}

	Value->MarkUnset(ValueData);
	Actor->ProcessEvent(Function, Params.Data);
	TestFalse(TEXT("Enum None clears the previous return value"), Return->IsSet(ReturnData));
	TestEqual(TEXT("Both valid enum calls reach Rust successfully"), Binding.InvokeCount - InvokeCountBefore, 2);

	constexpr int64 UnknownColor = 127;
	constexpr int64 ReturnSeed = 2; // Blue
	ValueInner->SetIntPropertyValue(Value->MarkSetAndGetInitializedValuePointerToReplace(ValueData), UnknownColor);
	ReturnInner->SetIntPropertyValue(Return->MarkSetAndGetInitializedValuePointerToReplace(ReturnData), ReturnSeed);
	const int32 InvokeCountBeforeRejection = Binding.InvokeCount;
	AddExpectedError(TEXT("Rust script function 'OptionalColorRoundtrip' failed with code -1."),
		EAutomationExpectedErrorFlags::Contains, 1);
	Actor->ProcessEvent(Function, Params.Data);

	TestEqual(TEXT("Unknown optional enum discriminant is rejected"), Binding.InvokeCount - InvokeCountBeforeRejection, 0);
	if (TestTrue(TEXT("Rejected call leaves the caller return set"), Return->IsSet(ReturnData)))
	{
		TestEqual(TEXT("Rejected call preserves the caller return discriminant"),
			ReturnInner->GetSignedIntPropertyValue(Return->GetValuePointerForRead(ReturnData)), ReturnSeed);
	}
	return true;
}

IMPLEMENT_SIMPLE_AUTOMATION_TEST(
	FRsInteropArrayReturnAutomationTest,
	"Rureal.InteropArrayReturn",
	EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

bool FRsInteropArrayReturnAutomationTest::RunTest(const FString& Parameters)
{
	(void)Parameters;
	AActor* Actor = SpawnFixtureActor(*this);
	if (Actor == nullptr)
	{
		return false;
	}
	ON_SCOPE_EXIT { if (IsValid(Actor)) { Actor->Destroy(); } };

	UFunction* Numbers = RequireFunction(*this, Actor->GetClass(), TestFixtureFunctionName(ERsTestProbe::Numbers));
	FArrayProperty* Return = Numbers != nullptr
		? FindFProperty<FArrayProperty>(Numbers, TEXT("ReturnValue")) : nullptr;
	FIntProperty* Inner = Return != nullptr ? CastField<FIntProperty>(Return->Inner) : nullptr;
	if (!TestNotNull(TEXT("Numbers returns an array"), Return)
		|| !TestNotNull(TEXT("Numbers returns an int32 array"), Inner))
	{
		return false;
	}

	FScopedScriptParams Params(Numbers);
	bool bInvoked = false;
	InvokeScript(Actor, Numbers, Params.Data, bInvoked);
	TestTrue(TEXT("Numbers thunk succeeds"), bInvoked);

	FScriptArrayHelper Helper(Return, Return->ContainerPtrToValuePtr<uint8>(Params.Data));
	if (TestEqual(TEXT("Numbers publishes both entries"), Helper.Num(), 2))
	{
		TestEqual(TEXT("Numbers publishes the first entry"),
			Inner->GetPropertyValue(Helper.GetRawPtr(0)), 3);
		TestEqual(TEXT("Numbers publishes the second entry"),
			Inner->GetPropertyValue(Helper.GetRawPtr(1)), 5);
	}
	return true;
}

IMPLEMENT_SIMPLE_AUTOMATION_TEST(
	FRsInteropContainerReturnAutomationTest,
	"Rureal.InteropContainerReturn",
	EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

bool FRsInteropContainerReturnAutomationTest::RunTest(const FString& Parameters)
{
	(void)Parameters;
	AActor* Actor = SpawnFixtureActor(*this);
	if (Actor == nullptr)
	{
		return false;
	}
	ON_SCOPE_EXIT { if (IsValid(Actor)) { Actor->Destroy(); } };

	UFunction* Labels = RequireFunction(*this, Actor->GetClass(), TestFixtureFunctionName(ERsTestProbe::Labels));
	FMapProperty* MapReturn = Labels != nullptr
		? FindFProperty<FMapProperty>(Labels, TEXT("ReturnValue")) : nullptr;
	if (TestNotNull(TEXT("Labels returns a map"), MapReturn))
	{
		FScopedScriptParams MapParams(Labels);
		bool bInvoked = false;
		InvokeScript(Actor, Labels, MapParams.Data, bInvoked);
		TestTrue(TEXT("Labels thunk succeeds"), bInvoked);

		FScriptMapHelper Helper(MapReturn, MapReturn->ContainerPtrToValuePtr<uint8>(MapParams.Data));
		FStrProperty* KeyProperty = CastField<FStrProperty>(MapReturn->KeyProp);
		FIntProperty* ValueProperty = CastField<FIntProperty>(MapReturn->ValueProp);
		int32 Seen = 0;
		if (KeyProperty != nullptr && ValueProperty != nullptr)
		{
			for (int32 Index = 0; Index < Helper.GetMaxIndex(); ++Index)
			{
				if (!Helper.IsValidIndex(Index))
				{
					continue;
				}
				++Seen;
				TestEqual(TEXT("Map key round-trips"),
					KeyProperty->GetPropertyValue(Helper.GetKeyPtr(Index)), FString(TEXT("Alpha")));
				TestEqual(TEXT("Map value round-trips"),
					ValueProperty->GetPropertyValue(Helper.GetValuePtr(Index)), 1);
			}
		}
		TestEqual(TEXT("Labels publishes one entry"), Seen, 1);
	}

	UFunction* Tags = RequireFunction(*this, Actor->GetClass(), TestFixtureFunctionName(ERsTestProbe::Tags));
	FSetProperty* SetReturn = Tags != nullptr
		? FindFProperty<FSetProperty>(Tags, TEXT("ReturnValue")) : nullptr;
	if (TestNotNull(TEXT("Tags returns a set"), SetReturn))
	{
		FScopedScriptParams SetParams(Tags);
		bool bInvoked = false;
		InvokeScript(Actor, Tags, SetParams.Data, bInvoked);
		TestTrue(TEXT("Tags thunk succeeds"), bInvoked);

		FScriptSetHelper Helper(SetReturn, SetReturn->ContainerPtrToValuePtr<uint8>(SetParams.Data));
		FStrProperty* ElementProperty = CastField<FStrProperty>(SetReturn->ElementProp);
		int32 Seen = 0;
		if (ElementProperty != nullptr)
		{
			for (int32 Index = 0; Index < Helper.GetMaxIndex(); ++Index)
			{
				if (!Helper.IsValidIndex(Index))
				{
					continue;
				}
				++Seen;
				TestEqual(TEXT("Set element round-trips"),
					ElementProperty->GetPropertyValue(Helper.GetElementPtr(Index)),
					FString(TEXT("Beta")));
			}
		}
		TestEqual(TEXT("Tags publishes one element"), Seen, 1);
	}
	return true;
}

IMPLEMENT_SIMPLE_AUTOMATION_TEST(
	FRsInteropStructFieldAutomationTest,
	"Rureal.InteropStructFields",
	EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

bool FRsInteropStructFieldAutomationTest::RunTest(const FString& Parameters)
{
	(void)Parameters;
	AActor* Actor = SpawnFixtureActor(*this);
	if (Actor == nullptr)
	{
		return false;
	}
	ON_SCOPE_EXIT { if (IsValid(Actor)) { Actor->Destroy(); } };

	FStructProperty* Wide = FindFProperty<FStructProperty>(FixtureClass(), TEXT("wide"));
	UScriptStruct* WideStruct = Wide != nullptr ? Wide->Struct : nullptr;
	if (!TestNotNull(TEXT("wide struct property is reflected"), Wide)
		|| !TestNotNull(TEXT("wide struct resolves FTestRustWide"), WideStruct))
	{
		return false;
	}

	FInt64Property* Signed = FindFProperty<FInt64Property>(WideStruct, TEXT("Signed"));
	FUInt64Property* Unsigned = FindFProperty<FUInt64Property>(WideStruct, TEXT("Unsigned"));
	UFunction* ReadWide = RequireFunction(*this, FixtureClass(), TestFixtureFunctionName(ERsTestProbe::ReadWide));
	UFunction* ReadWideUnsigned = RequireFunction(*this, FixtureClass(), TestFixtureFunctionName(ERsTestProbe::ReadWideUnsigned));
	if (Signed == nullptr || Unsigned == nullptr || ReadWide == nullptr || ReadWideUnsigned == nullptr)
	{
		return false;
	}

	const int64 SignedSample = 9007199254740993LL;
	const uint64 UnsignedSample = 0xFFFFFFFFFFFFFFFFull;
	uint8* WideData = Wide->ContainerPtrToValuePtr<uint8>(Actor);
	Signed->SetPropertyValue_InContainer(WideData, SignedSample);
	Unsigned->SetPropertyValue_InContainer(WideData, UnsignedSample);

	{
		FScopedScriptParams Params(ReadWide);
		FInt64Property* Return = FindFProperty<FInt64Property>(ReadWide, TEXT("ReturnValue"));
		if (TestNotNull(TEXT("ReadWide returns i64"), Return))
		{
			bool bInvoked = false;
			InvokeScript(Actor, ReadWide, Params.Data, bInvoked);
			TestTrue(TEXT("ReadWide thunk succeeds"), bInvoked);
			TestEqual(
				TEXT("struct field synchronization preserves 64-bit signed values"),
				Return->GetPropertyValue_InContainer(Params.Data),
				SignedSample);
		}
	}

	{
		FScopedScriptParams Params(ReadWideUnsigned);
		FUInt64Property* Return = FindFProperty<FUInt64Property>(ReadWideUnsigned, TEXT("ReturnValue"));
		if (TestNotNull(TEXT("ReadWideUnsigned returns u64"), Return))
		{
			bool bInvoked = false;
			InvokeScript(Actor, ReadWideUnsigned, Params.Data, bInvoked);
			TestTrue(TEXT("ReadWideUnsigned thunk succeeds"), bInvoked);
			TestEqual(
				TEXT("struct field synchronization preserves 64-bit unsigned values"),
				Return->GetPropertyValue_InContainer(Params.Data),
				UnsignedSample);
		}
	}

	return true;
}

IMPLEMENT_SIMPLE_AUTOMATION_TEST(
	FRsInteropUnsigned32AutomationTest,
	"Rureal.InteropUnsigned32",
	EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

bool FRsInteropUnsigned32AutomationTest::RunTest(const FString& Parameters)
{
	(void)Parameters;
	AActor* Actor = SpawnFixtureActor(*this);
	if (Actor == nullptr)
	{
		return false;
	}
	ON_SCOPE_EXIT { if (IsValid(Actor)) { Actor->Destroy(); } };

	FUInt32Property* Counter = FindFProperty<FUInt32Property>(FixtureClass(), TEXT("counter32"));
	if (!TestNotNull(TEXT("counter32 is reflected as uint32"), Counter))
	{
		return false;
	}

	UFunction* ReadCounter = RequireFunction(*this, FixtureClass(), TestFixtureFunctionName(ERsTestProbe::ReadCounter32));
	UFunction* EchoU32 = RequireFunction(*this, FixtureClass(), TestFixtureFunctionName(ERsTestProbe::EchoU32));
	UFunction* BumpU32 = RequireFunction(*this, FixtureClass(), TestFixtureFunctionName(ERsTestProbe::BumpU32));
	UFunction* WriteOutU32 = RequireFunction(*this, FixtureClass(), TestFixtureFunctionName(ERsTestProbe::WriteOutU32));
	if (ReadCounter == nullptr || EchoU32 == nullptr || BumpU32 == nullptr || WriteOutU32 == nullptr)
	{
		return false;
	}

	const uint32 Maximum = 0xFFFFFFFFu;
	Counter->SetPropertyValue_InContainer(Actor, Maximum);
	{
		FScopedScriptParams Params(ReadCounter);
		FUInt32Property* Return = FindFProperty<FUInt32Property>(ReadCounter, TEXT("ReturnValue"));
		if (TestNotNull(TEXT("ReadCounter32 returns uint32"), Return))
		{
			bool bInvoked = false;
			InvokeScript(Actor, ReadCounter, Params.Data, bInvoked);
			TestTrue(TEXT("ReadCounter32 thunk succeeds"), bInvoked);
			TestEqual(
				TEXT("uint32 property synchronizes without narrowing"),
				Return->GetPropertyValue_InContainer(Params.Data),
				Maximum);
		}
	}

	{
		FScopedScriptParams Params(EchoU32);
		FUInt32Property* Value = FindFProperty<FUInt32Property>(EchoU32, TEXT("Value"));
		FUInt32Property* Return = FindFProperty<FUInt32Property>(EchoU32, TEXT("ReturnValue"));
		if (TestNotNull(TEXT("EchoU32 takes uint32"), Value)
			&& TestNotNull(TEXT("EchoU32 returns uint32"), Return))
		{
			for (const uint32 Sample : {uint32(0), uint32(0xDEADBEEFu), Maximum})
			{
				Value->SetPropertyValue_InContainer(Params.Data, Sample);
				bool bInvoked = false;
				InvokeScript(Actor, EchoU32, Params.Data, bInvoked);
				TestTrue(TEXT("EchoU32 thunk succeeds"), bInvoked);
				TestEqual(
					FString::Printf(TEXT("EchoU32 preserves %u"), Sample),
					Return->GetPropertyValue_InContainer(Params.Data),
					Sample);
			}
		}
	}

	{
		FScopedScriptParams Params(BumpU32);
		FUInt32Property* Value = FindFProperty<FUInt32Property>(BumpU32, TEXT("Value"));
		if (TestNotNull(TEXT("BumpU32 takes a uint32 reference"), Value))
		{
			Value->SetPropertyValue_InContainer(Params.Data, Maximum);
			bool bInvoked = false;
			InvokeScript(Actor, BumpU32, Params.Data, bInvoked);
			TestTrue(TEXT("BumpU32 thunk succeeds"), bInvoked);
			TestEqual(
				TEXT("uint32 reference wraps and writes back"),
				Value->GetPropertyValue_InContainer(Params.Data),
				uint32(0));
		}
	}

	{
		FScopedScriptParams Params(WriteOutU32);
		FUInt32Property* Value = FindFProperty<FUInt32Property>(WriteOutU32, TEXT("Value"));
		if (TestNotNull(TEXT("WriteOutU32 takes a uint32 out parameter"), Value))
		{
			TestTrue(TEXT("pure out parameter is marked out"), Value->HasAnyPropertyFlags(CPF_OutParm));
			TestFalse(
				TEXT("pure out parameter is not a reference parameter"),
				Value->HasAnyPropertyFlags(CPF_ReferenceParm));
			Value->SetPropertyValue_InContainer(Params.Data, 0x12345678u);
			bool bInvoked = false;
			InvokeScript(Actor, WriteOutU32, Params.Data, bInvoked);
			TestTrue(TEXT("WriteOutU32 thunk succeeds"), bInvoked);
			TestEqual(
				TEXT("pure out parameter publishes the produced value"),
				Value->GetPropertyValue_InContainer(Params.Data),
				0xA5A5A5A5u);
		}
	}

	return true;
}

IMPLEMENT_SIMPLE_AUTOMATION_TEST(
	FRsInteropReverseFrameAutomationTest,
	"Rureal.InteropReverseFrameStaging",
	EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

bool FRsInteropReverseFrameAutomationTest::RunTest(const FString& Parameters)
{
	(void)Parameters;
	if (!TestTrue(TEXT("Reverse frame test runs on the game thread"), IsInGameThread()))
	{
		return false;
	}

	AActor* Actor = SpawnFixtureActor(*this);
	if (Actor == nullptr)
	{
		return false;
	}
	ON_SCOPE_EXIT { if (IsValid(Actor)) { Actor->Destroy(); } };

	struct FCase
	{
		const TCHAR* Name;
		const TCHAR* Label;
		bool bOut;
		bool bRef;
		bool bReturn;
		EPropertyFlags ExtraFlags;
		uint32 ExpectedInput;
	};
	constexpr uint32 LocalsSeed = 11;
	constexpr uint32 OutSeed = 22;
	constexpr uint32 ReturnSeed = 33;
	const FCase Cases[] = {
		{TEXT("WriteOutU32"), TEXT("pure out"), true, false, false, CPF_None, 0},
		{TEXT("BumpU32"), TEXT("mutable out ref"), true, true, false, CPF_None, OutSeed},
		{TEXT("EchoU32"), TEXT("value"), false, false, true, CPF_None, LocalsSeed},
		{TEXT("EchoU32"), TEXT("const out without ref"), false, false, true, CPF_OutParm | CPF_ConstParm, OutSeed},
		{TEXT("EchoU32"), TEXT("ref without out"), false, false, true, CPF_ReferenceParm, LocalsSeed},
	};

	for (const FCase& Case : Cases)
	{
		URsFunction* Function = Cast<URsFunction>(RequireFunction(*this, Actor->GetClass(), Case.Name));
		if (!TestTrue(FString::Printf(TEXT("%s has an invoke binding"), Case.Name),
			Function != nullptr && Function->RustBinding != nullptr && Function->RustBinding->Invoke != nullptr))
		{
			continue;
		}

		FRsRustFunctionBinding& Binding = *Function->RustBinding;
		FUInt32Property* Value = FindFProperty<FUInt32Property>(Function, TEXT("Value"));
		FProperty* Return = Function->GetReturnProperty();
		if (!TestTrue(FString::Printf(TEXT("%s has the expected uint32 frame layout"), Case.Name),
			Value != nullptr && Value->HasAllPropertyFlags(CPF_Parm)
			&& !Value->HasAnyPropertyFlags(CPF_ConstParm | CPF_ReturnParm)
			&& Value->HasAnyPropertyFlags(CPF_OutParm) == Case.bOut
			&& Value->HasAnyPropertyFlags(CPF_ReferenceParm) == Case.bRef
			&& (Case.bReturn ? CastField<FUInt32Property>(Return) != nullptr : Return == nullptr)
			&& Binding.ParamOffsets.Num() == 1 && Binding.ParamOffsets[0] == Value->GetOffset_ForInternal()))
		{
			continue;
		}

		if (Case.ExtraFlags == CPF_None)
		{
			// The editor's exception handler may log the intentionally injected error.
			AddExpectedError(FString::Printf(TEXT("Rust script function '%s' failed with code %d."),
				Case.Name, ReverseFrameError), EAutomationExpectedErrorFlags::Contains, 0);
		}
		TGuardValue<int32> RestoreInvokeCount(Binding.InvokeCount, Binding.InvokeCount);
		// Use the same frame layout to probe raw flags not emitted by these fixture descriptors.
		TGuardValue<EPropertyFlags> RestoreFlags(Value->PropertyFlags, Value->PropertyFlags | Case.ExtraFlags);

		for (const bool bSuccess : {false, true})
		{
			if (!bSuccess && Case.ExtraFlags != CPF_None)
			{
				continue;
			}
			FScopedScriptParams Locals(Function);
			Value->SetPropertyValue_InContainer(Locals.Data, LocalsSeed);
			uint32 CallerOut = OutSeed;
			uint32 CallerReturn = ReturnSeed;
			FOutParmRec OutParm{};
			OutParm.Property = Value;
			OutParm.PropAddr = reinterpret_cast<uint8*>(&CallerOut);

			// Separate caller destinations from Locals to exercise native out/ref routing.
			FFrame Stack(Actor, Function, Locals.Data, nullptr, Function->ChildProperties);
			Stack.Code = nullptr;
			// A record alone must not reroute a ref-only property without CPF_OutParm.
			Stack.OutParms = Case.bOut || Case.ExtraFlags != CPF_None ? &OutParm : nullptr;
			const int32 InvokeCountBefore = Binding.InvokeCount;
			FReverseFrameProbe Probe;
			{
				TGuardValue<FReverseFrameProbe*> ObserveCall(ActiveReverseFrameProbe, &Probe);
				TGuardValue<Rureal::Interop::FScriptInvokeFn> ReplaceInvoke(Binding.Invoke,
					bSuccess ? &WriteReverseFrame<0> : &WriteReverseFrame<ReverseFrameError>);
				Function->Invoke(Actor, Stack, Case.bReturn ? &CallerReturn : nullptr);
			}

			const FString Label = FString::Printf(TEXT("%s (%s)"), Case.Label, bSuccess ? TEXT("success") : TEXT("error"));
			TestEqual(Label + TEXT(": callback runs once"), Probe.Calls, 1);
			TestEqual(Label + TEXT(": callback sees the staged input"), Probe.InitialValue, Case.ExpectedInput);
			TestEqual(Label + TEXT(": callback writes the return slot when present"), Probe.bWroteReturn, Case.bReturn);
			TestTrue(Label + TEXT(": stack locals are restored"), Stack.Locals == Locals.Data);
			TestEqual(Label + TEXT(": caller locals are unchanged"), Value->GetPropertyValue_InContainer(Locals.Data), LocalsSeed);
			TestEqual(Label + TEXT(": caller out/ref slot"), CallerOut, bSuccess && Case.bOut ? ReverseFrameWrittenValue : OutSeed);
			TestEqual(Label + TEXT(": caller return slot"), CallerReturn, bSuccess && Case.bReturn ? ReverseFrameWrittenReturn : ReturnSeed);
			TestEqual(Label + TEXT(": InvokeCount delta"), Binding.InvokeCount - InvokeCountBefore, bSuccess ? 1 : 0);
		}
	}

	Actor->Destroy();
	return true;
}

IMPLEMENT_SIMPLE_AUTOMATION_TEST(
	FRsInteropProcessEventArrayWritebackAutomationTest,
	"Rureal.InteropProcessEventArrayWriteback",
	EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

bool FRsInteropProcessEventArrayWritebackAutomationTest::RunTest(const FString& Parameters)
{
	(void)Parameters;
	if (!TestTrue(TEXT("ProcessEvent array write-back runs on the game thread"), IsInGameThread()))
	{
		return false;
	}

	AActor* Actor = SpawnFixtureActor(*this);
	if (Actor == nullptr)
	{
		return false;
	}
	ON_SCOPE_EXIT { Actor->Destroy(); };

	URsFunction* Function = Cast<URsFunction>(RequireFunction(*this, Actor->GetClass(), TestFixtureFunctionName(ERsTestProbe::ProbeArrayWriteback)));
	if (!TestTrue(TEXT("ProbeArrayWriteback has a real Rust invoke binding"),
		Function != nullptr && Function->RustBinding != nullptr && Function->RustBinding->Invoke != nullptr))
	{
		return false;
	}

	FArrayProperty* Values = FindFProperty<FArrayProperty>(Function, TEXT("Values"));
	FStrProperty* Element = Values != nullptr ? CastField<FStrProperty>(Values->Inner) : nullptr;
	FBoolProperty* Fail = FindFProperty<FBoolProperty>(Function, TEXT("Fail"));
	FIntProperty* Return = CastField<FIntProperty>(Function->GetReturnProperty());
	if (!TestTrue(TEXT("ProbeArrayWriteback takes a mutable FString array, a bool, and returns int32"),
		Element != nullptr && Values->HasAllPropertyFlags(CPF_Parm | CPF_OutParm | CPF_ReferenceParm)
		&& !Values->HasAnyPropertyFlags(CPF_ConstParm) && Fail != nullptr && Return != nullptr))
	{
		return false;
	}

	const TCHAR* const CallerValues[] = {TEXT("caller-first"), TEXT("caller-second"), TEXT("caller-third")};
	const TCHAR* const WrittenValues[] = {TEXT("first"), TEXT("second")};
	constexpr int32 CallerReturn = -42;
	constexpr int32 WrittenReturn = 73;
	FRsRustFunctionBinding& Binding = *Function->RustBinding;
	TGuardValue<int32> RestoreInvokeCount(Binding.InvokeCount, Binding.InvokeCount);
	TGuardValue<bool> AllowScriptExecution(GAllowActorScriptExecutionInEditor, true);

	for (const bool bFail : {false, true})
	{
		FScopedScriptParams Params(Function);
		FScriptArrayHelper Array(Values, Values->ContainerPtrToValuePtr<uint8>(Params.Data));
		for (const TCHAR* Seed : CallerValues)
		{
			Element->SetPropertyValue(Array.GetRawPtr(Array.AddValue()), FString(Seed));
		}
		Fail->SetPropertyValue_InContainer(Params.Data, bFail);
		Return->SetPropertyValue_InContainer(Params.Data, CallerReturn);

		if (bFail)
		{
			// The Rust codec writes element zero, then rejects the NUL in element one.
			AddExpectedError(TEXT("Rust script function 'ProbeArrayWriteback' failed with code -1."),
				EAutomationExpectedErrorFlags::Contains, 1);
		}
		const int32 InvokeCountBefore = Binding.InvokeCount;
		Actor->ProcessEvent(Function, Params.Data);

		const FString Label = bFail ? TEXT("NUL write-back failure: ") : TEXT("successful write-back: ");
		TestEqual(Label + TEXT("successful invoke count delta"), Binding.InvokeCount - InvokeCountBefore, bFail ? 0 : 1);
		TestEqual(Label + TEXT("caller return"), Return->GetPropertyValue_InContainer(Params.Data),
			bFail ? CallerReturn : WrittenReturn);
		const int32 ExpectedNum = bFail ? UE_ARRAY_COUNT(CallerValues) : UE_ARRAY_COUNT(WrittenValues);
		if (TestEqual(Label + TEXT("caller array length"), Array.Num(), ExpectedNum))
		{
			const TCHAR* const* Expected = bFail ? CallerValues : WrittenValues;
			for (int32 Index = 0; Index < ExpectedNum; ++Index)
			{
				TestEqual(Label + FString::Printf(TEXT("caller array element %d"), Index),
					Element->GetPropertyValue(Array.GetRawPtr(Index)), FString(Expected[Index]));
			}
		}
	}

	return true;
}

IMPLEMENT_SIMPLE_AUTOMATION_TEST(
	FRsInteropProcessEventAssociativeWritebackAutomationTest,
	"Rureal.InteropProcessEventAssociativeWriteback",
	EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

bool FRsInteropProcessEventAssociativeWritebackAutomationTest::RunTest(const FString& Parameters)
{
	(void)Parameters;
	if (!TestTrue(TEXT("ProcessEvent associative write-back runs on the game thread"), IsInGameThread()))
	{
		return false;
	}

	AActor* Actor = SpawnFixtureActor(*this);
	if (Actor == nullptr)
	{
		return false;
	}
	ON_SCOPE_EXIT { Actor->Destroy(); };
	TGuardValue<bool> AllowScriptExecution(GAllowActorScriptExecutionInEditor, true);

	struct FWritebackCase
	{
		const TCHAR* Label;
		bool bFail;
		bool bEmpty;
	};
	const FWritebackCase Cases[] = {
		{TEXT("nonempty write-back"), false, false},
		{TEXT("clear to empty"), false, true},
		{TEXT("NUL rejection"), true, false},
	};
	const auto RunCases = [&](const TCHAR* Name, const auto& CheckValues)
	{
		URsFunction* Function = Cast<URsFunction>(RequireFunction(*this, Actor->GetClass(), Name));
		const FString Prefix = FString(Name) + TEXT(": ");
		if (!TestTrue(Prefix + TEXT("has a real Rust invoke binding"),
			Function != nullptr && Function->RustBinding != nullptr && Function->RustBinding->Invoke != nullptr))
		{
			return false;
		}

		FProperty* Values = FindFProperty<FProperty>(Function, TEXT("Values"));
		FBoolProperty* Fail = FindFProperty<FBoolProperty>(Function, TEXT("Fail"));
		FBoolProperty* Empty = FindFProperty<FBoolProperty>(Function, TEXT("Empty"));
		FIntProperty* Return = CastField<FIntProperty>(Function->GetReturnProperty());
		if (!TestTrue(Prefix + TEXT("takes a mutable reference and two bools, and returns int32"),
			Values != nullptr && Values->HasAllPropertyFlags(CPF_Parm | CPF_OutParm | CPF_ReferenceParm)
			&& !Values->HasAnyPropertyFlags(CPF_ConstParm) && Fail != nullptr && Empty != nullptr && Return != nullptr))
		{
			return false;
		}

		constexpr int32 ReturnSeed = -42;
		FRsRustFunctionBinding& Binding = *Function->RustBinding;
		TGuardValue<int32> RestoreInvokeCount(Binding.InvokeCount, Binding.InvokeCount);
		for (const FWritebackCase& Case : Cases)
		{
			FScopedScriptParams Params(Function);
			Fail->SetPropertyValue_InContainer(Params.Data, Case.bFail);
			Empty->SetPropertyValue_InContainer(Params.Data, Case.bEmpty);
			Return->SetPropertyValue_InContainer(Params.Data, ReturnSeed);
			const FString Label = Prefix + Case.Label + TEXT(": ");
			const auto Invoke = [&]
			{
				if (Case.bFail)
				{
					AddExpectedError(FString::Printf(TEXT("Rust script function '%s' failed with code -1."), Name),
						EAutomationExpectedErrorFlags::Contains, 1);
				}
				const int32 InvokeCountBefore = Binding.InvokeCount;
				Actor->ProcessEvent(Function, Params.Data);
				TestEqual(Label + TEXT("successful invoke count delta"), Binding.InvokeCount - InvokeCountBefore, Case.bFail ? 0 : 1);
				TestEqual(Label + TEXT("caller return slot"), Return->GetPropertyValue_InContainer(Params.Data), Case.bFail ? ReturnSeed : 73);
			};
			if (!CheckValues(Values, Params.Data, Label, Case, Invoke))
			{
				return false;
			}
		}
		return true;
	};

	const auto RunMap = [&](const TCHAR* Name, const FFieldClass* KeyClass, const auto& Seeds, const auto& Written)
	{
		return RunCases(Name, [&](FProperty* Values, uint8* Params, const FString& Label, const FWritebackCase& Case, const auto& Invoke)
		{
			FMapProperty* Property = CastField<FMapProperty>(Values);
			FStrProperty* Value = Property != nullptr ? CastField<FStrProperty>(Property->ValueProp) : nullptr;
			if (!TestTrue(Label + TEXT("map has the expected key type and FString values"),
				Value != nullptr && Property->KeyProp->GetClass() == KeyClass))
			{
				return false;
			}

			FScriptMapHelper Map(Property, Property->ContainerPtrToValuePtr<uint8>(Params));
			for (const auto& Entry : Seeds)
			{
				Map.AddPair(&Entry.Key, &Entry.Value);
			}
			TestEqual(Label + TEXT("seeded map size"), Map.Num(), int32(UE_ARRAY_COUNT(Seeds)));
			Invoke();

			const auto* Expected = Case.bFail ? Seeds : Written;
			const int32 ExpectedNum = Case.bFail ? UE_ARRAY_COUNT(Seeds) : UE_ARRAY_COUNT(Written);
			TestEqual(Label + TEXT("caller map size"), Map.Num(), Case.bEmpty ? 0 : ExpectedNum);
			if (!Case.bEmpty)
			{
				for (int32 Index = 0; Index < ExpectedNum; ++Index)
				{
					const auto& Entry = Expected[Index];
					const FString EntryLabel = Label + FString::Printf(TEXT("expected map entry %d"), Index);
					if (const uint8* Data = Map.FindValueFromHash(&Entry.Key); TestNotNull(EntryLabel, Data))
					{
						TestEqual(EntryLabel + TEXT(" value"), Value->GetPropertyValue(Data), Entry.Value);
					}
				}
			}
			return true;
		});
	};

	const FString Seed = TEXT("seed-\U0001f680");
	const FString Unicode = TEXT("\u6587\U0001f680");
	using FStringEntry = TPair<FString, FString>;
	const FStringEntry StringSeeds[] = {FStringEntry(Seed, TEXT("old-\u00e9")), FStringEntry(TEXT("kept"), TEXT("unchanged"))};
	const FStringEntry StringWritten[] = {
		FStringEntry(FString(), TEXT("old-\u00e9-\u6587\U0001f680")),
		FStringEntry(Unicode, FString()), FStringEntry(TEXT("kept"), TEXT("unchanged")),
	};
	const bool bStringMapTested = RunMap(TestFixtureFunctionName(ERsTestProbe::ProbeStringMapWriteback), FStrProperty::StaticClass(), StringSeeds, StringWritten);

	const bool bStringSetTested = RunCases(TestFixtureFunctionName(ERsTestProbe::ProbeStringSetWriteback),
		[&](FProperty* Values, uint8* Params, const FString& Label, const FWritebackCase& Case, const auto& Invoke)
	{
		FSetProperty* Property = CastField<FSetProperty>(Values);
		if (!TestTrue(Label + TEXT("set has FString elements"),
			Property != nullptr && CastField<FStrProperty>(Property->ElementProp) != nullptr))
		{
			return false;
		}

		FScriptSetHelper Set(Property, Property->ContainerPtrToValuePtr<uint8>(Params));
		const FString Kept = TEXT("kept");
		Set.AddElement(&Seed);
		Set.AddElement(&Kept);
		Invoke();

		TestEqual(Label + TEXT("caller set size"), Set.Num(), Case.bEmpty ? 0 : Case.bFail ? 2 : 3);
		if (!Case.bEmpty)
		{
			TestTrue(Label + TEXT("keeps the untouched element"), Set.FindElementIndexFromHash(&Kept) != INDEX_NONE);
			TestEqual(Label + TEXT("contains the old non-BMP element"), Set.FindElementIndexFromHash(&Seed) != INDEX_NONE, Case.bFail);
			if (!Case.bFail)
			{
				const FString EmptyString;
				TestTrue(Label + TEXT("contains the empty string"), Set.FindElementIndexFromHash(&EmptyString) != INDEX_NONE);
				TestTrue(Label + TEXT("contains the new Unicode element"), Set.FindElementIndexFromHash(&Unicode) != INDEX_NONE);
			}
		}
		return true;
	});

	using FWideEntry = TPair<uint64, FString>;
	const FWideEntry WideSeeds[] = {FWideEntry(MAX_uint64 - 1, TEXT("A")), FWideEntry(MAX_uint64, TEXT("B"))};
	const FWideEntry WideWritten[] = {FWideEntry(MAX_uint64 - 1, TEXT("A-low")), FWideEntry(MAX_uint64, TEXT("B-high"))};
	const bool bWideMapTested = RunMap(TestFixtureFunctionName(ERsTestProbe::ProbeUnsignedMapWriteback), FUInt64Property::StaticClass(), WideSeeds, WideWritten);
	return bStringMapTested && bStringSetTested && bWideMapTested;
}

IMPLEMENT_SIMPLE_AUTOMATION_TEST(
	FRsInteropProcessEventEnumContainersAutomationTest,
	"Rureal.InteropProcessEventEnumContainers",
	EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

bool FRsInteropProcessEventEnumContainersAutomationTest::RunTest(const FString& Parameters)
{
	(void)Parameters;
	if (!TestTrue(TEXT("ProcessEvent enum containers run on the game thread"), IsInGameThread()))
	{
		return false;
	}
	AActor* Actor = SpawnFixtureActor(*this);
	if (Actor == nullptr)
	{
		return false;
	}
	ON_SCOPE_EXIT { Actor->Destroy(); };
	TGuardValue<bool> AllowScriptExecution(GAllowActorScriptExecutionInEditor, true);

	const UEnum* Color = FRurealModule::Get().GetRuntimeHost().FindScriptEnum(FName(TestFixtureColorEnumName()));
	constexpr int32 Red = 0;
	constexpr int32 Blue = 2;
	constexpr int32 UnknownColor = 127;
	constexpr int32 ReturnSeed = -42;
	if (!TestTrue(TEXT("ETestRustColor declares zero and nonzero, but not the rejection value"),
		Color != nullptr && Color->IsValidEnumValue(Red) && Color->IsValidEnumValue(Blue)
		&& !Color->IsValidEnumValue(UnknownColor)))
	{
		return false;
	}

	const auto FindBoundFunction = [&](const TCHAR* Name) -> URsFunction*
	{
		URsFunction* Function = Cast<URsFunction>(RequireFunction(*this, Actor->GetClass(), Name));
		return TestTrue(FString(Name) + TEXT(": has a real Rust invoke binding"),
			Function != nullptr && Function->RustBinding != nullptr && Function->RustBinding->Invoke != nullptr)
			? Function : nullptr;
	};
	URsFunction* ReadCount = FindBoundFunction(TEXT("EnumContainerBodyCount"));
	FUInt32Property* CountReturn = ReadCount != nullptr ? CastField<FUInt32Property>(ReadCount->GetReturnProperty()) : nullptr;
	if (!TestNotNull(TEXT("EnumContainerBodyCount returns uint32"), CountReturn))
	{
		return false;
	}
	int32& ReadInvokeCount = ReadCount->RustBinding->InvokeCount;
	TGuardValue<int32> RestoreReadCount(ReadInvokeCount, ReadInvokeCount);
	const auto ReadBodyCount = [&]
	{
		FScopedScriptParams Params(ReadCount);
		const int32 Before = ReadInvokeCount;
		Actor->ProcessEvent(ReadCount, Params.Data);
		TestEqual(TEXT("Body counter ProcessEvent succeeds"), ReadInvokeCount - Before, 1);
		return CountReturn->GetPropertyValue_InContainer(Params.Data);
	};
	const auto IsColor = [&](const FProperty* Property, bool bNeedsHash)
	{
		const FEnumProperty* Enum = CastField<FEnumProperty>(Property);
		return Enum != nullptr && Enum->GetEnum() == Color
			&& CastField<FByteProperty>(Enum->GetUnderlyingProperty()) != nullptr
			&& (!bNeedsHash || (Enum->HasAnyPropertyFlags(CPF_HasGetValueTypeHash)
				&& Enum->GetUnderlyingProperty()->HasAnyPropertyFlags(CPF_HasGetValueTypeHash)));
	};

	const auto RunCases = [&](const TCHAR* Name, int32 ExpectedReturn, const auto& CheckValues)
	{
		URsFunction* Function = FindBoundFunction(Name);
		if (Function == nullptr)
		{
			return false;
		}
		const FString Prefix = FString(Name) + TEXT(": ");
		FProperty* Values = FindFProperty<FProperty>(Function, TEXT("Values"));
		FIntProperty* Return = CastField<FIntProperty>(Function->GetReturnProperty());
		if (!TestTrue(Prefix + TEXT("takes a mutable reference and returns int32"),
			Values != nullptr && Values->HasAllPropertyFlags(CPF_Parm | CPF_OutParm | CPF_ReferenceParm)
			&& !Values->HasAnyPropertyFlags(CPF_ConstParm) && Return != nullptr))
		{
			return false;
		}

		int32& InvokeCount = Function->RustBinding->InvokeCount;
		TGuardValue<int32> RestoreInvokeCount(InvokeCount, InvokeCount);
		for (const bool bReject : {false, true})
		{
			FScopedScriptParams Params(Function);
			Return->SetPropertyValue_InContainer(Params.Data, ReturnSeed);
			const FString Label = Prefix + (bReject ? TEXT("unknown discriminant: ") : TEXT("known discriminants: "));
			const auto Invoke = [&]
			{
				const uint32 BodyCountBefore = ReadBodyCount();
				const int32 InvokeCountBefore = InvokeCount;
				if (bReject)
				{
					AddExpectedError(FString::Printf(TEXT("Rust script function '%s' failed with code -1."), Name),
						EAutomationExpectedErrorFlags::Contains, 1);
				}
				Actor->ProcessEvent(Function, Params.Data);
				TestEqual(Label + TEXT("successful invoke count delta"), InvokeCount - InvokeCountBefore, bReject ? 0 : 1);
				TestTrue(Label + TEXT("Rust body entry count delta"), ReadBodyCount() - BodyCountBefore == (bReject ? 0u : 1u));
				TestEqual(Label + TEXT("caller return slot"), Return->GetPropertyValue_InContainer(Params.Data),
					bReject ? ReturnSeed : ExpectedReturn);
			};
			if (!CheckValues(Values, Params.Data, Label, bReject, Invoke))
			{
				return false;
			}
		}
		return true;
	};

	const auto RunMap = [&](const TCHAR* Name, bool bEnumKey, int32 ExpectedReturn)
	{
		return RunCases(Name, ExpectedReturn,
			[&](FProperty* Values, uint8* Params, const FString& Label, bool bReject, const auto& Invoke)
		{
			FMapProperty* Property = CastField<FMapProperty>(Values);
			if (!TestTrue(Label + TEXT("map has the expected color and int32 properties (and enum key hash if applicable)"),
				Property != nullptr && IsColor(bEnumKey ? Property->KeyProp : Property->ValueProp, bEnumKey)
				&& CastField<FIntProperty>(bEnumKey ? Property->ValueProp : Property->KeyProp) != nullptr))
			{
				return false;
			}

			const int32 SecondColor = bReject ? UnknownColor : Blue;
			FScriptMapHelper Map(Property, Property->ContainerPtrToValuePtr<uint8>(Params));
			if (bEnumKey)
			{
				const uint8 Keys[] = {static_cast<uint8>(Red), static_cast<uint8>(SecondColor)};
				const int32 Entries[] = {7, 19};
				const FIntProperty* ValueStorage = CastField<FIntProperty>(Property->ValueProp);
				if (!TestNotNull(Label + TEXT("int32 map value"), ValueStorage))
				{
					return false;
				}
				for (int32 Index = 0; Index < UE_ARRAY_COUNT(Keys); ++Index)
				{
					Map.AddPair(&Keys[Index], &Entries[Index]);
				}
				TestEqual(Label + TEXT("seeded map size"), Map.Num(), 2);
				Invoke();
				TestEqual(Label + TEXT("caller map size"), Map.Num(), bReject ? 2 : 0);
				if (bReject)
				{
					for (int32 Index = 0; Index < UE_ARRAY_COUNT(Keys); ++Index)
					{
						const FString EntryLabel = Label + FString::Printf(TEXT("preserves caller key %d"), Keys[Index]);
						if (const uint8* Data = Map.FindValueFromHash(&Keys[Index]); TestNotNull(EntryLabel, Data))
						{
							TestEqual(EntryLabel + TEXT(" and value"), ValueStorage->GetPropertyValue(Data), Entries[Index]);
						}
					}
				}
			}
			else
			{
				const int32 Keys[] = {11, 22};
				const uint8 Entries[] = {static_cast<uint8>(Red), static_cast<uint8>(SecondColor)};
				const FEnumProperty* ValueEnum = CastField<FEnumProperty>(Property->ValueProp);
				const FByteProperty* ValueStorage = ValueEnum != nullptr
					? CastField<FByteProperty>(ValueEnum->GetUnderlyingProperty()) : nullptr;
				if (!TestNotNull(Label + TEXT("byte-backed enum map value"), ValueStorage))
				{
					return false;
				}
				for (int32 Index = 0; Index < UE_ARRAY_COUNT(Keys); ++Index)
				{
					Map.AddPair(&Keys[Index], &Entries[Index]);
				}
				TestEqual(Label + TEXT("seeded map size"), Map.Num(), 2);
				Invoke();
				TestEqual(Label + TEXT("caller map size"), Map.Num(), bReject ? 2 : 0);
				if (bReject)
				{
					for (int32 Index = 0; Index < UE_ARRAY_COUNT(Keys); ++Index)
					{
						const FString EntryLabel = Label + FString::Printf(TEXT("preserves caller key %d"), Keys[Index]);
						if (const uint8* Data = Map.FindValueFromHash(&Keys[Index]); TestNotNull(EntryLabel, Data))
						{
							TestEqual(EntryLabel + TEXT(" and value"),
								static_cast<int32>(ValueStorage->GetPropertyValue(Data)), static_cast<int32>(Entries[Index]));
						}
					}
				}
			}
			return true;
		});
	};

	const bool bMapKeyTested = RunMap(TestFixtureFunctionName(ERsTestProbe::ProbeEnumMapKey), true, 719);
	const bool bMapValueTested = RunMap(TestFixtureFunctionName(ERsTestProbe::ProbeEnumMapValue), false, 11);
	const bool bSetTested = RunCases(TestFixtureFunctionName(ERsTestProbe::ProbeEnumSetElement), 5,
		[&](FProperty* Values, uint8* Params, const FString& Label, bool bReject, const auto& Invoke)
	{
		FSetProperty* Property = CastField<FSetProperty>(Values);
		if (!TestTrue(Label + TEXT("set has hashable color elements"), Property != nullptr && IsColor(Property->ElementProp, true)))
		{
			return false;
		}

		FScriptSetHelper Set(Property, Property->ContainerPtrToValuePtr<uint8>(Params));
		const uint8 RedColor = static_cast<uint8>(Red);
		const uint8 SecondColor = static_cast<uint8>(bReject ? UnknownColor : Blue);
		Set.AddElement(&RedColor);
		Set.AddElement(&SecondColor);
		TestEqual(Label + TEXT("seeded set size"), Set.Num(), 2);
		Invoke();
		TestEqual(Label + TEXT("caller set size"), Set.Num(), bReject ? 2 : 0);
		if (bReject)
		{
			TestTrue(Label + TEXT("preserves caller Red"), Set.FindElementIndexFromHash(&RedColor) != INDEX_NONE);
			TestTrue(Label + TEXT("preserves caller unknown element"), Set.FindElementIndexFromHash(&SecondColor) != INDEX_NONE);
		}
		return true;
	});
	return bMapKeyTested && bMapValueTested && bSetTested;
}

IMPLEMENT_SIMPLE_AUTOMATION_TEST(
	FRsInteropProcessEventContainerPropertyWritebackAutomationTest,
	"Rureal.InteropProcessEventContainerPropertyWriteback",
	EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

bool FRsInteropProcessEventContainerPropertyWritebackAutomationTest::RunTest(const FString& Parameters)
{
	(void)Parameters;
	if (!TestTrue(TEXT("ProcessEvent container property write-back runs on the game thread"), IsInGameThread()))
	{
		return false;
	}

	AActor* Actor = SpawnFixtureActor(*this);
	if (Actor == nullptr)
	{
		return false;
	}
	ON_SCOPE_EXIT { Actor->Destroy(); };
	TGuardValue<bool> AllowScriptExecution(GAllowActorScriptExecutionInEditor, true);

	FMapProperty* MapProperty = FindFProperty<FMapProperty>(Actor->GetClass(), TEXT("WritebackMap"));
	FTextProperty* MapValue = MapProperty != nullptr ? CastField<FTextProperty>(MapProperty->ValueProp) : nullptr;
	FSetProperty* SetProperty = FindFProperty<FSetProperty>(Actor->GetClass(), TEXT("WritebackSet"));
	if (!TestTrue(TEXT("WritebackMap is a reflected Map<int32, FText> property"),
		MapValue != nullptr && CastField<FIntProperty>(MapProperty->KeyProp) != nullptr)
		|| !TestTrue(TEXT("WritebackSet is a reflected Set<FString> property"),
			SetProperty != nullptr && CastField<FStrProperty>(SetProperty->ElementProp) != nullptr))
	{
		return false;
	}

	struct FWritebackCase
	{
		const TCHAR* Label;
		bool bFail;
		bool bEmpty;
	};
	const FWritebackCase Cases[] = {
		{TEXT("NUL rejection"), true, false},
		{TEXT("nonempty replacement"), false, false},
		{TEXT("empty replacement"), false, true},
	};
	const auto RunCases = [&](const TCHAR* Name, const auto& CheckProperty)
	{
		URsFunction* Function = Cast<URsFunction>(RequireFunction(*this, Actor->GetClass(), Name));
		const FString Prefix = FString(Name) + TEXT(": ");
		if (!TestTrue(Prefix + TEXT("has a real Rust invoke binding"),
			Function != nullptr && Function->RustBinding != nullptr && Function->RustBinding->Invoke != nullptr))
		{
			return false;
		}

		FBoolProperty* Fail = FindFProperty<FBoolProperty>(Function, TEXT("Fail"));
		FBoolProperty* Empty = FindFProperty<FBoolProperty>(Function, TEXT("Empty"));
		FIntProperty* Output = FindFProperty<FIntProperty>(Function, TEXT("Output"));
		FIntProperty* Return = CastField<FIntProperty>(Function->GetReturnProperty());
		if (!TestTrue(Prefix + TEXT("takes two bools and a pure int32 out, and returns int32"),
			Fail != nullptr && Empty != nullptr && Return != nullptr && Output != nullptr
			&& Output->HasAllPropertyFlags(CPF_Parm | CPF_OutParm)
			&& !Output->HasAnyPropertyFlags(CPF_ReferenceParm | CPF_ConstParm | CPF_ReturnParm)))
		{
			return false;
		}

		constexpr int32 OutSeed = -41;
		constexpr int32 ReturnSeed = -42;
		FRsRustFunctionBinding& Binding = *Function->RustBinding;
		TGuardValue<int32> RestoreInvokeCount(Binding.InvokeCount, Binding.InvokeCount);
		for (const FWritebackCase& Case : Cases)
		{
			FScopedScriptParams Params(Function);
			Fail->SetPropertyValue_InContainer(Params.Data, Case.bFail);
			Empty->SetPropertyValue_InContainer(Params.Data, Case.bEmpty);
			Output->SetPropertyValue_InContainer(Params.Data, OutSeed);
			Return->SetPropertyValue_InContainer(Params.Data, ReturnSeed);

			if (Case.bFail)
			{
				AddExpectedError(FString::Printf(TEXT("Rust script function '%s' failed with code -1."), Name),
					EAutomationExpectedErrorFlags::Contains, 1);
			}
			const int32 InvokeCountBefore = Binding.InvokeCount;
			Actor->ProcessEvent(Function, Params.Data);

			const FString Label = Prefix + Case.Label + TEXT(": ");
			TestEqual(Label + TEXT("successful invoke count delta"), Binding.InvokeCount - InvokeCountBefore, Case.bFail ? 0 : 1);
			TestEqual(Label + TEXT("caller out slot"), Output->GetPropertyValue_InContainer(Params.Data), Case.bFail ? OutSeed : 0x5A5A);
			TestEqual(Label + TEXT("caller return slot"), Return->GetPropertyValue_InContainer(Params.Data), Case.bFail ? ReturnSeed : 73);
			CheckProperty(Label, Case);
		}
		return true;
	};

	FScriptMapHelper Map(MapProperty, MapProperty->ContainerPtrToValuePtr<uint8>(Actor));
	const int32 SharedKey = 11;
	const int32 StaleKey = 33;
	const FText OldShared = FText::FromString(TEXT("old-first"));
	const FText OldStale = FText::FromString(TEXT("old-stale"));
	Map.AddPair(&SharedKey, &OldShared);
	Map.AddPair(&StaleKey, &OldStale);
	const bool bMapTested = RunCases(TestFixtureFunctionName(ERsTestProbe::ProbeMapPropertyWriteback), [&](const FString& Label, const FWritebackCase& Case)
	{
		TestEqual(Label + TEXT("actor map size"), Map.Num(), Case.bEmpty ? 0 : 2);
		if (!Case.bEmpty)
		{
			const auto CheckEntry = [&](int32 Key, const TCHAR* Expected)
			{
				const uint8* Value = Map.FindValueFromHash(&Key);
				const FString EntryLabel = Label + FString::Printf(TEXT("actor map key %d"), Key);
				if (TestNotNull(EntryLabel, Value))
				{
					TestEqual(EntryLabel + TEXT(" value"), MapValue->GetPropertyValue(Value).ToString(), FString(Expected));
				}
			};
			CheckEntry(SharedKey, Case.bFail ? TEXT("old-first") : TEXT("first"));
			CheckEntry(Case.bFail ? StaleKey : 22, Case.bFail ? TEXT("old-stale") : TEXT("second"));
		}
	});

	FScriptSetHelper Set(SetProperty, SetProperty->ContainerPtrToValuePtr<uint8>(Actor));
	const FString OldFirst(TEXT("old-first"));
	const FString OldSecond(TEXT("old-second"));
	Set.AddElement(&OldFirst);
	Set.AddElement(&OldSecond);
	const bool bSetTested = RunCases(TestFixtureFunctionName(ERsTestProbe::ProbeSetPropertyWriteback), [&](const FString& Label, const FWritebackCase& Case)
	{
		TestEqual(Label + TEXT("actor set size"), Set.Num(), Case.bEmpty ? 0 : 2);
		if (!Case.bEmpty)
		{
			const FString First = Case.bFail ? OldFirst : FString(TEXT("first"));
			const FString Second = Case.bFail ? OldSecond : FString(TEXT("second"));
			TestTrue(Label + TEXT("actor set contains ") + First, Set.FindElementIndexFromHash(&First) != INDEX_NONE);
			TestTrue(Label + TEXT("actor set contains ") + Second, Set.FindElementIndexFromHash(&Second) != INDEX_NONE);
		}
	});

	FStructProperty* StructProperty = FindFProperty<FStructProperty>(Actor->GetClass(), TEXT("WritebackStruct"));
	UScriptStruct* Struct = StructProperty != nullptr ? StructProperty->Struct : nullptr;
	FIntProperty* Number = Struct != nullptr ? FindFProperty<FIntProperty>(Struct, TEXT("Number")) : nullptr;
	FArrayProperty* Strings = Struct != nullptr ? FindFProperty<FArrayProperty>(Struct, TEXT("Strings")) : nullptr;
	FStrProperty* StringElement = Strings != nullptr ? CastField<FStrProperty>(Strings->Inner) : nullptr;
	if (!TestTrue(TEXT("WritebackStruct reflects an int32 followed by a FString array"),
		Number != nullptr && StringElement != nullptr))
	{
		return false;
	}

	uint8* StructData = StructProperty->ContainerPtrToValuePtr<uint8>(Actor);
	FScriptArrayHelper Array(Strings, Strings->ContainerPtrToValuePtr<uint8>(StructData));
	constexpr int32 OldNumber = -37;
	Number->SetPropertyValue_InContainer(StructData, OldNumber);
	const TCHAR* const OldStrings[] = {TEXT("old-first"), TEXT("old-second"), TEXT("old-third")};
	const TCHAR* const NewStrings[] = {TEXT("first"), TEXT("second")};
	for (const TCHAR* Seed : OldStrings)
	{
		StringElement->SetPropertyValue(Array.GetRawPtr(Array.AddValue()), FString(Seed));
	}
	const bool bStructTested = RunCases(TestFixtureFunctionName(ERsTestProbe::ProbeStructPropertyWriteback), [&](const FString& Label, const FWritebackCase& Case)
	{
		const int32 ExpectedNumber = Case.bFail ? OldNumber : (Case.bEmpty ? 29 : 17);
		TestEqual(Label + TEXT("actor struct Number"), Number->GetPropertyValue_InContainer(StructData), ExpectedNumber);
		const int32 ExpectedNum = Case.bFail ? UE_ARRAY_COUNT(OldStrings) : (Case.bEmpty ? 0 : UE_ARRAY_COUNT(NewStrings));
		if (TestEqual(Label + TEXT("actor struct Strings length"), Array.Num(), ExpectedNum))
		{
			const TCHAR* const* Expected = Case.bFail ? OldStrings : NewStrings;
			for (int32 Index = 0; Index < ExpectedNum; ++Index)
			{
				TestEqual(Label + FString::Printf(TEXT("actor struct Strings[%d]"), Index),
					StringElement->GetPropertyValue(Array.GetRawPtr(Index)), FString(Expected[Index]));
			}
		}
	});
	return bMapTested && bSetTested && bStructTested;
}

IMPLEMENT_SIMPLE_AUTOMATION_TEST(
	FRsInteropProcessEventTextRoundtripAutomationTest,
	"Rureal.InteropProcessEventTextRoundtrip",
	EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

bool FRsInteropProcessEventTextRoundtripAutomationTest::RunTest(const FString& Parameters)
{
	(void)Parameters;
	if (!TestTrue(TEXT("ProcessEvent text round-trip runs on the game thread"), IsInGameThread()))
	{
		return false;
	}

	AActor* Actor = SpawnFixtureActor(*this);
	if (Actor == nullptr)
	{
		return false;
	}
	ON_SCOPE_EXIT { Actor->Destroy(); };

	URsFunction* Function = Cast<URsFunction>(RequireFunction(*this, Actor->GetClass(), TestFixtureFunctionName(ERsTestProbe::ProbeTextRoundtrip)));
	if (!TestTrue(TEXT("ProbeTextRoundtrip has a real Rust invoke binding"),
		Function != nullptr && Function->RustBinding != nullptr && Function->RustBinding->Invoke != nullptr))
	{
		return false;
	}

	FTextProperty* Value = FindFProperty<FTextProperty>(Function, TEXT("Value"));
	FStrProperty* RustDisplay = FindFProperty<FStrProperty>(Function, TEXT("RustDisplay"));
	FTextProperty* Return = CastField<FTextProperty>(Function->GetReturnProperty());
	if (!TestTrue(TEXT("ProbeTextRoundtrip takes and returns FText and writes an FString out parameter"),
		Value != nullptr && Return != nullptr && RustDisplay != nullptr
		&& RustDisplay->HasAllPropertyFlags(CPF_Parm | CPF_OutParm)))
	{
		return false;
	}

	struct FTextCase
	{
		const TCHAR* Label;
		const TCHAR* Namespace;
		const TCHAR* Key;
		const TCHAR* Source;

		FText MakeInput() const
		{
			return Key != nullptr
				? FText::AsLocalizable_Advanced(FTextKey(Namespace), FTextKey(Key), Source)
				: FText::FromString(Source);
		}
	};
	const FTextCase Cases[] = {
		{TEXT("localized Unicode and delimiters: "), TEXT("Rureal.RFT2|\u754c"),
			TEXT("key:") TEXT("\x1f") TEXT("\u00e9"), TEXT("\u6587\u672c|:") TEXT("\x1f") TEXT("\U0001f680")},
		// A non-empty key and source let UE retain a localized identity with an empty namespace.
		{TEXT("empty namespace: "), TEXT(""), TEXT("Rureal.RFT2.EmptyNamespace"), TEXT("source|\u03bb")},
		// This literal is itself a valid RFT2 frame, but it must stay plain text.
		{TEXT("plain text resembling a complete frame: "), nullptr, nullptr,
			TEXT("\x1f") TEXT("RFT2") TEXT("\x1f") TEXT("00000002Ns00000003Key00000004fake00000004show")},
	};

	const auto CheckText = [this](const FString& Label, const FText& Output, const FTextCase& Case, const FString& ExpectedDisplay)
	{
		TestEqual(Label + TEXT("UE display"), Output.ToString(), ExpectedDisplay);
		const TOptional<FString> Namespace = FTextInspector::GetNamespace(Output);
		const TOptional<FString> Key = FTextInspector::GetKey(Output);
		if (Case.Key != nullptr)
		{
			if (TestTrue(Label + TEXT("UE has a namespace"), Namespace.IsSet()))
			{
				TestEqual(Label + TEXT("UE namespace"), Namespace.GetValue(), FString(Case.Namespace));
			}
			if (TestTrue(Label + TEXT("UE has a key"), Key.IsSet()))
			{
				TestEqual(Label + TEXT("UE key"), Key.GetValue(), FString(Case.Key));
			}
		}
		else
		{
			TestFalse(Label + TEXT("UE has no localized namespace"), Namespace.IsSet());
			TestFalse(Label + TEXT("UE has no localized key"), Key.IsSet());
		}
		const FString* Source = FTextInspector::GetSourceString(Output);
		if (TestNotNull(Label + TEXT("UE has a source string"), Source))
		{
			TestEqual(Label + TEXT("UE source"), *Source, FString(Case.Source));
		}
	};

	FRsRustFunctionBinding& Binding = *Function->RustBinding;
	TGuardValue<int32> RestoreInvokeCount(Binding.InvokeCount, Binding.InvokeCount);
	TGuardValue<bool> AllowScriptExecution(GAllowActorScriptExecutionInEditor, true);
	for (const FTextCase& Case : Cases)
	{
		const FString Label(Case.Label);
		const FText Input = Case.MakeInput();
		const FString ExpectedDisplay = Input.ToString();
		FScopedScriptParams Params(Function);
		Value->SetPropertyValue_InContainer(Params.Data, Input);
		const int32 InvokeCountBefore = Binding.InvokeCount;
		Actor->ProcessEvent(Function, Params.Data);

		TestEqual(Label + TEXT("successful Rust invoke count delta"), Binding.InvokeCount - InvokeCountBefore, 1);
		TestEqual(Label + TEXT("display read by Rust"), RustDisplay->GetPropertyValue_InContainer(Params.Data), ExpectedDisplay);
		CheckText(Label, Return->GetPropertyValue_InContainer(Params.Data), Case, ExpectedDisplay);
	}

	URsFunction* OptionalFunction = Cast<URsFunction>(RequireFunction(*this, Actor->GetClass(), TestFixtureFunctionName(ERsTestProbe::ProbeOptionalTextAndArray)));
	if (!TestTrue(TEXT("ProbeOptionalTextAndArray has a real Rust invoke binding"),
		OptionalFunction != nullptr && OptionalFunction->RustBinding != nullptr && OptionalFunction->RustBinding->Invoke != nullptr))
	{
		return false;
	}

	FOptionalProperty* OptionalValue = FindFProperty<FOptionalProperty>(OptionalFunction, TEXT("Value"));
	FOptionalProperty* OptionalReturn = CastField<FOptionalProperty>(OptionalFunction->GetReturnProperty());
	FArrayProperty* Texts = FindFProperty<FArrayProperty>(OptionalFunction, TEXT("Texts"));
	const FTextProperty* ValueInner = OptionalValue != nullptr ? CastField<FTextProperty>(OptionalValue->GetValueProperty()) : nullptr;
	const FTextProperty* ReturnInner = OptionalReturn != nullptr ? CastField<FTextProperty>(OptionalReturn->GetValueProperty()) : nullptr;
	const FTextProperty* Element = Texts != nullptr ? CastField<FTextProperty>(Texts->Inner) : nullptr;
	if (!TestTrue(TEXT("ProbeOptionalTextAndArray takes and returns Optional<FText> with a mutable FText array"),
		ValueInner != nullptr && ReturnInner != nullptr && Element != nullptr
		&& Texts->HasAllPropertyFlags(CPF_Parm | CPF_OutParm | CPF_ReferenceParm) && !Texts->HasAnyPropertyFlags(CPF_ConstParm)))
	{
		return false;
	}

	const FTextCase& LocalizedCase = Cases[0];
	const FTextCase& PlainCase = Cases[2];
	const FText Localized = LocalizedCase.MakeInput();
	const FText Plain = PlainCase.MakeInput();
	const FString LocalizedDisplay = Localized.ToString();
	const FString PlainDisplay = Plain.ToString();
	FScopedScriptParams Params(OptionalFunction);
	uint8* ValueData = OptionalValue->ContainerPtrToValuePtr<uint8>(Params.Data);
	uint8* ReturnData = OptionalReturn->ContainerPtrToValuePtr<uint8>(Params.Data);
	ValueInner->SetPropertyValue(OptionalValue->MarkSetAndGetInitializedValuePointerToReplace(ValueData), Localized);
	FScriptArrayHelper Array(Texts, Texts->ContainerPtrToValuePtr<uint8>(Params.Data));
	Element->SetPropertyValue(Array.GetRawPtr(Array.AddValue()), Localized);
	Element->SetPropertyValue(Array.GetRawPtr(Array.AddValue()), Plain);

	FRsRustFunctionBinding& OptionalBinding = *OptionalFunction->RustBinding;
	TGuardValue<int32> RestoreOptionalInvokeCount(OptionalBinding.InvokeCount, OptionalBinding.InvokeCount);
	const int32 InvokeCountBefore = OptionalBinding.InvokeCount;
	Actor->ProcessEvent(OptionalFunction, Params.Data);
	TestEqual(TEXT("Optional Some and array ref: successful Rust invoke count delta"), OptionalBinding.InvokeCount - InvokeCountBefore, 1);
	if (TestTrue(TEXT("Optional Some returns a set FText"), OptionalReturn->IsSet(ReturnData)))
	{
		CheckText(TEXT("Optional Some: "), ReturnInner->GetPropertyValue(OptionalReturn->GetValuePointerForRead(ReturnData)),
			LocalizedCase, LocalizedDisplay);
	}
	if (TestEqual(TEXT("Array ref preserves the number of elements"), Array.Num(), 2))
	{
		CheckText(TEXT("Array ref [0]: "), Element->GetPropertyValue(Array.GetRawPtr(0)), PlainCase, PlainDisplay);
		CheckText(TEXT("Array ref [1]: "), Element->GetPropertyValue(Array.GetRawPtr(1)), LocalizedCase, LocalizedDisplay);
	}

	OptionalValue->MarkUnset(ValueData);
	const int32 InvokeCountBeforeNone = OptionalBinding.InvokeCount;
	Actor->ProcessEvent(OptionalFunction, Params.Data);
	TestEqual(TEXT("Optional None: successful Rust invoke count delta"), OptionalBinding.InvokeCount - InvokeCountBeforeNone, 1);
	TestFalse(TEXT("Optional None clears the previous FText return"), OptionalReturn->IsSet(ReturnData));
	return true;
}

IMPLEMENT_SIMPLE_AUTOMATION_TEST(
	FRsInteropOptionalTextPropertyAutomationTest,
	"Rureal.InteropOptionalTextProperty",
	EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

bool FRsInteropOptionalTextPropertyAutomationTest::RunTest(const FString& Parameters)
{
	(void)Parameters;
	if (!TestTrue(TEXT("Optional text property test runs on the game thread"), IsInGameThread()))
	{
		return false;
	}

	AActor* Actor = SpawnFixtureActor(*this);
	if (Actor == nullptr)
	{
		return false;
	}
	ON_SCOPE_EXIT { Actor->Destroy(); };

	using namespace Rureal::Interop;
	using namespace Rureal::KeyedAbi;
	using FSetPropertyString = Bool (RUREAL_KEYED_CC *)(U64, Utf8, U32, U32, ValuePayload, ValueErrorOut);
	using FSetPathElementString = Bool (RUREAL_KEYED_CC *)(U64, AccessPath, I32, U32, U32, U32, ValuePayload, ValueErrorOut);
	const auto SetPropertyString = reinterpret_cast<FSetPropertyString>(FRsBindsRegistry::GetBoundFunction(
		"Bind_RsScript", "Bind_RsScript_ValueCodecReflectionPropertyWrite_v1_bool_u64_utf8_u32_u32_valuepayload_valueerrorout_c64",
		GetRurealFunctionSize(static_cast<FSetPropertyString>(nullptr))));
	const auto SetPathElementString = reinterpret_cast<FSetPathElementString>(FRsBindsRegistry::GetBoundFunction(
		"Bind_RsScript", "Bind_RsScript_ValueCodecReflectionPathWrite_v1_bool_u64_accesspath_i32_u32_u32_u32_valuepayload_valueerrorout_c64",
		GetRurealFunctionSize(static_cast<FSetPathElementString>(nullptr))));
	if (!TestTrue(TEXT("Both optional text setters are registered under their keyed ABI"),
		SetPropertyString != nullptr && SetPathElementString != nullptr))
	{
		return false;
	}

	constexpr ANSICHAR PropertyName[] = "OptionalText";
	FOptionalProperty* Optional = FindFProperty<FOptionalProperty>(Actor->GetClass(), FName(UTF8_TO_TCHAR(PropertyName)));
	const FTextProperty* Inner = Optional != nullptr ? CastField<FTextProperty>(Optional->GetValueProperty()) : nullptr;
	if (!TestNotNull(TEXT("OptionalText is a reflected Optional<FText> property"), Inner))
	{
		return false;
	}

	uint8* Data = Optional->ContainerPtrToValuePtr<uint8>(Actor);
	const uint64 ObjectId = MakeObjectId(Actor);
	const FRsScriptAccessPath Path{PropertyName};
	// The last field declares one byte of display text, but the payload is missing.
	constexpr ANSICHAR MalformedWire[] = "\x1f" "RFT2" "\x1f" "00000000000000000000000000000001";
	constexpr ANSICHAR EmptyWire[] = "\x1f" "RFT2" "\x1f" "00000000000000000000000000000000";
	const TCHAR* OldNamespace = TEXT("Rureal.RFT2.Property");
	const TCHAR* OldKey = TEXT("Keep");
	const TCHAR* OldSource = TEXT("old|:") TEXT("\x1f") TEXT("\U0001f680");
	const FText OldText = FText::AsLocalizable_Advanced(FTextKey(OldNamespace), FTextKey(OldKey), OldSource);
	const FString OldDisplay = OldText.ToString();

	const auto CheckSetter = [&](const FString& Label, const auto& SetWire)
	{
		TestFalse(Label + TEXT("starts unset"), Optional->IsSet(Data));
		TestFalse(Label + TEXT("rejects a truncated frame on unset storage"), SetWire(MalformedWire));
		TestFalse(Label + TEXT("bad frame leaves unset storage unset"), Optional->IsSet(Data));

		Inner->SetPropertyValue(Optional->MarkSetAndGetInitializedValuePointerToReplace(Data), OldText);
		TestFalse(Label + TEXT("rejects a truncated frame on set storage"), SetWire(MalformedWire));
		if (TestTrue(Label + TEXT("bad frame leaves set storage set"), Optional->IsSet(Data)))
		{
			const FText Actual = Inner->GetPropertyValue(Optional->GetValuePointerForRead(Data));
			const TOptional<FString> Namespace = FTextInspector::GetNamespace(Actual);
			const TOptional<FString> Key = FTextInspector::GetKey(Actual);
			const FString* Source = FTextInspector::GetSourceString(Actual);
			TestEqual(Label + TEXT("preserves old display"), Actual.ToString(), OldDisplay);
			TestTrue(Label + TEXT("preserves old namespace"), Namespace.IsSet() && Namespace.GetValue() == OldNamespace);
			TestTrue(Label + TEXT("preserves old key"), Key.IsSet() && Key.GetValue() == OldKey);
			TestTrue(Label + TEXT("preserves old source"), Source != nullptr && *Source == OldSource);
		}

		Optional->MarkUnset(Data);
		TestTrue(Label + TEXT("accepts a valid empty frame"), SetWire(EmptyWire));
		if (TestTrue(Label + TEXT("empty frame sets Some rather than None"), Optional->IsSet(Data)))
		{
			TestTrue(Label + TEXT("Some contains empty text"), Inner->GetPropertyValue(Optional->GetValuePointerForRead(Data)).IsEmpty());
		}
		Optional->MarkUnset(Data);
	};

	CheckSetter(TEXT("By name: "), [&](const ANSICHAR* Wire)
	{
		Rureal::Interop::ValueCodec::FRsValuePayload Payload;
		Payload.Text = Wire;
		Rureal::Interop::ValueCodec::FRsValueError Error;
		return SetPropertyString(
			ObjectId,
			PropertyName,
			static_cast<uint32>(EScriptTypeKind::Text),
			static_cast<uint32>(Rureal::Interop::ValueCodec::EValueMode::Text),
			&Payload,
			&Error);
	});
	CheckSetter(TEXT("By path: "), [&](const ANSICHAR* Wire)
	{
		Rureal::Interop::ValueCodec::FRsValuePayload Payload;
		Payload.Text = Wire;
		Rureal::Interop::ValueCodec::FRsValueError Error;
		return SetPathElementString(
			ObjectId,
			&Path,
			0,
			static_cast<uint32>(EScriptTypeKind::Text),
			PathSide::Value,
			static_cast<uint32>(Rureal::Interop::ValueCodec::EValueMode::Text),
			&Payload,
			&Error);
	});
	return true;
}

IMPLEMENT_SIMPLE_AUTOMATION_TEST(
	FRsInteropBitfieldAutomationTest,
	"Rureal.InteropBitfields",
	EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

bool FRsInteropBitfieldAutomationTest::RunTest(const FString& Parameters)
{
	(void)Parameters;
	TestTrue(
		TEXT("adjacent bool bitfields preserve neighbouring bits"),
		Rureal::Interop::RunBitfieldSelfTest());
	return true;
}

IMPLEMENT_SIMPLE_AUTOMATION_TEST(
	FRsUnloadSafetyAutomationTest,
	"Rureal.UnloadSafety",
	EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

bool FRsUnloadSafetyAutomationTest::RunTest(const FString& Parameters)
{
	(void)Parameters;
	FRurealRuntimeHost& Host = FRurealModule::Get().GetRuntimeHost();
	AActor* Actor = SpawnFixtureActor(*this);
	if (Actor == nullptr)
	{
		return false;
	}

	TestTrue(TEXT("a live script instance exists"), Host.GetNumLiveScriptInstances() > 0);
	const int32 LiveBefore = Host.GetNumLiveScriptInstances();
	const int32 LoadedBefore = Host.GetNumLoadedModules();
	TestFalse(TEXT("reload is refused while script instances are alive"), Host.ReloadModules());
	TestEqual(TEXT("refused reload keeps modules resident"), Host.GetNumLoadedModules(), LoadedBefore);

	if (UFunction* Ping = RequireFunction(*this, Actor->GetClass(), TestFixtureFunctionName(ERsTestProbe::Ping)))
	{
		FScopedScriptParams Params(Ping);
		bool bInvoked = false;
		InvokeScript(Actor, Ping, Params.Data, bInvoked);
		TestTrue(TEXT("refused reload preserves the original Rust binding"), bInvoked);
	}

	const TWeakObjectPtr<AActor> WeakActor(Actor);
	TestTrue(TEXT("destroying the fixture actor succeeds"), Actor->Destroy());
	CollectGarbage(GARBAGE_COLLECTION_KEEPFLAGS);
	TestFalse(TEXT("the fixture actor is invalid after garbage collection"), WeakActor.IsValid());
	TestTrue(
		TEXT("destroying the actor removes at least one live instance"),
		Host.GetNumLiveScriptInstances() < LiveBefore);
	TestEqual(TEXT("modules remain resident after the refused reload"), Host.GetNumLoadedModules(), LoadedBefore);

	return true;
}

IMPLEMENT_SIMPLE_AUTOMATION_TEST(
	FRsInteropInterfaceAutomationTest,
	"Rureal.InteropInterfaceDispatch",
	EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

bool FRsInteropInterfaceAutomationTest::RunTest(const FString& Parameters)
{
	(void)Parameters;
	AActor* Actor = SpawnFixtureActor(*this);
	if (Actor == nullptr)
	{
		return false;
	}
	ON_SCOPE_EXIT { if (IsValid(Actor)) { Actor->Destroy(); } };

	FRurealRuntimeHost& Host = FRurealModule::Get().GetRuntimeHost();
	UClass* InterfaceClass = Host.FindScriptInterface(FName(TestFixtureInterfaceName()));
	if (!TestNotNull(TEXT("test fixture interface is registered"), InterfaceClass))
	{
		return false;
	}

	UFunction* Probe = FixtureClass()->FindFunctionByName(TestFixtureFunctionName(ERsTestProbe::ProbeValue));
	if (!TestNotNull(TEXT("ProbeValue is compiled on the implementing class"), Probe))
	{
		return false;
	}

	FIntProperty* Counter = FindFProperty<FIntProperty>(FixtureClass(), TEXT("counter"));
	if (!TestNotNull(TEXT("counter is reflected"), Counter))
	{
		return false;
	}

	FScopedScriptParams Params(Probe);
	FIntProperty* Value = FindFProperty<FIntProperty>(Probe, TEXT("Value"));
	FIntProperty* Return = FindFProperty<FIntProperty>(Probe, TEXT("ReturnValue"));
	if (!TestNotNull(TEXT("ProbeValue takes an int"), Value)
		|| !TestNotNull(TEXT("ProbeValue returns an int"), Return))
	{
		return false;
	}

	TGuardValue<bool> AllowScriptExecution(GAllowActorScriptExecutionInEditor, true);
	Counter->SetPropertyValue_InContainer(Actor, 0);
	Value->SetPropertyValue_InContainer(Params.Data, 5);
	Actor->ProcessEvent(Probe, Params.Data);
	TestEqual(TEXT("interface dispatch reaches the Rust implementation"), Return->GetPropertyValue_InContainer(Params.Data), 5);

	Counter->SetPropertyValue_InContainer(Actor, 7);
	Value->SetPropertyValue_InContainer(Params.Data, 5);
	Actor->ProcessEvent(Probe, Params.Data);
	TestEqual(TEXT("interface dispatch observes current instance state"), Return->GetPropertyValue_InContainer(Params.Data), 12);

	return true;
}

IMPLEMENT_SIMPLE_AUTOMATION_TEST(
	FRsDynamicInterfaceCallAutomationTest,
	"Rureal.Interop.DynamicInterfaceCall",
	EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

bool FRsDynamicInterfaceCallAutomationTest::RunTest(const FString& Parameters)
{
	(void)Parameters;
	AActor* Caller = SpawnFixtureActor(*this);
	AActor* Target = SpawnFixtureActor(*this);
	if (Caller == nullptr || Target == nullptr)
	{
		return false;
	}
	ON_SCOPE_EXIT
	{
		if (IsValid(Caller)) { Caller->Destroy(); }
		if (IsValid(Target)) { Target->Destroy(); }
	};

	UFunction* Call = RequireFunction(*this, FixtureClass(), TestFixtureFunctionName(ERsTestProbe::CallInterfaceOn));
	FIntProperty* Counter = FindFProperty<FIntProperty>(FixtureClass(), TEXT("counter"));
	FUInt64Property* TargetProperty = Call != nullptr ? FindFProperty<FUInt64Property>(Call, TEXT("Target")) : nullptr;
	FIntProperty* Value = Call != nullptr ? FindFProperty<FIntProperty>(Call, TEXT("Value")) : nullptr;
	FIntProperty* Return = Call != nullptr ? FindFProperty<FIntProperty>(Call, TEXT("ReturnValue")) : nullptr;
	if (!TestNotNull(TEXT("CallInterfaceOn is generated"), Call)
		|| !TestNotNull(TEXT("counter is reflected"), Counter)
		|| !TestNotNull(TEXT("CallInterfaceOn takes an object id"), TargetProperty)
		|| !TestNotNull(TEXT("CallInterfaceOn takes an int"), Value)
		|| !TestNotNull(TEXT("CallInterfaceOn returns an int"), Return))
	{
		return false;
	}

	TGuardValue<bool> AllowScriptExecution(GAllowActorScriptExecutionInEditor, true);
	FScopedScriptParams Params(Call);
	bool bInvoked = false;

	TargetProperty->SetPropertyValue_InContainer(Params.Data, Rureal::Interop::MakeObjectId(Target));
	Counter->SetPropertyValue_InContainer(Target, 7);
	Value->SetPropertyValue_InContainer(Params.Data, 5);
	InvokeScript(Caller, Call, Params.Data, bInvoked);
	TestTrue(TEXT("the dynamic interface call succeeds"), bInvoked);
	TestEqual(TEXT("the interface result reaches the Rust implementation"),
		Return->GetPropertyValue_InContainer(Params.Data), 12);

	// Registering a type bumps the reflection generation and clears host caches.
	FRurealRuntimeHost& Host = FRurealModule::Get().GetRuntimeHost();
	const FString EnumName = FString::Printf(TEXT("ERsDynamicGen%s"),
		*FGuid::NewGuid().ToString(EGuidFormats::Digits));
	FTCHARToUTF8 EnumNameUtf8(*EnumName);
	const Rureal::Interop::FRsScriptEnumValueDescriptor Values[] = {
		{"Ready", 1, nullptr, 0},
	};
	Rureal::Interop::FRsScriptEnumDescriptor Enum;
	Enum.AbiVersion = Rureal::Interop::ScriptTypeAbiVersion;
	Enum.Size = sizeof(Enum);
	Enum.Name = EnumNameUtf8.Get();
	Enum.Values = Values;
	Enum.ValueCount = UE_ARRAY_COUNT(Values);
	if (!TestTrue(TEXT("a scratch enum bumps the reflection generation"), Host.RegisterScriptEnum(&Enum)))
	{
		return false;
	}

	Counter->SetPropertyValue_InContainer(Target, 4);
	Value->SetPropertyValue_InContainer(Params.Data, 3);
	InvokeScript(Caller, Call, Params.Data, bInvoked);
	TestTrue(TEXT("the dynamic interface call succeeds after a generation change"), bInvoked);
	TestEqual(TEXT("the interface resolves again after a generation change"),
		Return->GetPropertyValue_InContainer(Params.Data), 7);

	return true;
}

IMPLEMENT_SIMPLE_AUTOMATION_TEST(
	FRsInteropObjectLifetimeAutomationTest,
	"Rureal.InteropObjectLifetime",
	EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

bool FRsInteropObjectLifetimeAutomationTest::RunTest(const FString& Parameters)
{
	(void)Parameters;
	AActor* Actor = SpawnFixtureActor(*this);
	if (Actor == nullptr)
	{
		return false;
	}
	ON_SCOPE_EXIT { if (IsValid(Actor)) { Actor->Destroy(); } };

	UFunction* EchoWeak = RequireFunction(*this, FixtureClass(), TestFixtureFunctionName(ERsTestProbe::EchoWeak));
	UFunction* EchoLazy = RequireFunction(*this, FixtureClass(), TestFixtureFunctionName(ERsTestProbe::EchoLazy));
	UFunction* WeakAlive = RequireFunction(*this, FixtureClass(), TestFixtureFunctionName(ERsTestProbe::WeakAlive));
	UFunction* IdAlive = RequireFunction(*this, FixtureClass(), TestFixtureFunctionName(ERsTestProbe::IdAlive));
	if (EchoWeak == nullptr || EchoLazy == nullptr || WeakAlive == nullptr || IdAlive == nullptr)
	{
		return false;
	}

	UObject* First = NewObject<UDataTable>(GetTransientPackage(), FName(TEXT("RurealLifetimeFirst")), RF_Transient);
	UObject* Second = NewObject<UDataTable>(GetTransientPackage(), FName(TEXT("RurealLifetimeSecond")), RF_Transient);
	const uint64 SecondId = Rureal::Interop::MakeObjectId(Second);

	{
		FScopedScriptParams Params(EchoWeak);
		FWeakObjectProperty* Value = FindFProperty<FWeakObjectProperty>(EchoWeak, TEXT("Value"));
		FWeakObjectProperty* Return = FindFProperty<FWeakObjectProperty>(EchoWeak, TEXT("ReturnValue"));
		if (TestNotNull(TEXT("EchoWeak has weak parameter and return"), Value)
			&& TestNotNull(TEXT("EchoWeak exposes a weak return slot"), Return))
		{
			Value->SetObjectPropertyValue_InContainer(Params.Data, First);
			bool bInvoked = false;
			InvokeScript(Actor, EchoWeak, Params.Data, bInvoked);
			TestTrue(TEXT("EchoWeak thunk succeeds with the first object"), bInvoked);
			TestTrue(TEXT("EchoWeak returns the first object"), Return->GetObjectPropertyValue_InContainer(Params.Data) == First);

			Value->SetObjectPropertyValue_InContainer(Params.Data, Second);
			InvokeScript(Actor, EchoWeak, Params.Data, bInvoked);
			TestTrue(TEXT("EchoWeak returns the second object"), Return->GetObjectPropertyValue_InContainer(Params.Data) == Second);

			Value->SetObjectPropertyValue_InContainer(Params.Data, nullptr);
			InvokeScript(Actor, EchoWeak, Params.Data, bInvoked);
			TestTrue(TEXT("EchoWeak preserves null"), Return->GetObjectPropertyValue_InContainer(Params.Data) == nullptr);
		}
	}

	{
		FScopedScriptParams Params(EchoLazy);
		FLazyObjectProperty* Value = FindFProperty<FLazyObjectProperty>(EchoLazy, TEXT("Value"));
		FLazyObjectProperty* Return = FindFProperty<FLazyObjectProperty>(EchoLazy, TEXT("ReturnValue"));
		if (TestNotNull(TEXT("EchoLazy has lazy parameter and return"), Value)
			&& TestNotNull(TEXT("EchoLazy exposes a lazy return slot"), Return))
		{
			Value->SetObjectPropertyValue_InContainer(Params.Data, First);
			bool bInvoked = false;
			InvokeScript(Actor, EchoLazy, Params.Data, bInvoked);
			TestTrue(TEXT("EchoLazy thunk succeeds"), bInvoked);
			TestTrue(TEXT("EchoLazy preserves the resolved object"), Return->GetObjectPropertyValue_InContainer(Params.Data) == First);
		}
	}

	{
		FScopedScriptParams Params(WeakAlive);
		FWeakObjectProperty* Value = FindFProperty<FWeakObjectProperty>(WeakAlive, TEXT("Value"));
		FBoolProperty* Return = FindFProperty<FBoolProperty>(WeakAlive, TEXT("ReturnValue"));
		if (TestNotNull(TEXT("WeakAlive takes a weak reference"), Value)
			&& TestNotNull(TEXT("WeakAlive returns a bool"), Return))
		{
			Value->SetObjectPropertyValue_InContainer(Params.Data, First);
			bool bInvoked = false;
			InvokeScript(Actor, WeakAlive, Params.Data, bInvoked);
			TestTrue(TEXT("WeakAlive thunk succeeds for a live object"), bInvoked);
			TestTrue(TEXT("WeakAlive reports the live object"), Return->GetPropertyValue_InContainer(Params.Data));

			Value->SetObjectPropertyValue_InContainer(Params.Data, nullptr);
			InvokeScript(Actor, WeakAlive, Params.Data, bInvoked);
			TestFalse(TEXT("WeakAlive reports null as dead"), Return->GetPropertyValue_InContainer(Params.Data));
		}
	}

	{
		FScopedScriptParams Params(IdAlive);
		FUInt64Property* Value = FindFProperty<FUInt64Property>(IdAlive, TEXT("Value"));
		FBoolProperty* Return = FindFProperty<FBoolProperty>(IdAlive, TEXT("ReturnValue"));
		if (TestNotNull(TEXT("IdAlive takes an object id"), Value)
			&& TestNotNull(TEXT("IdAlive returns a bool"), Return))
		{
			Value->SetPropertyValue_InContainer(Params.Data, SecondId);
			bool bInvoked = false;
			InvokeScript(Actor, IdAlive, Params.Data, bInvoked);
			TestTrue(TEXT("IdAlive thunk succeeds before destruction"), bInvoked);
			TestTrue(TEXT("IdAlive reports the live object"), Return->GetPropertyValue_InContainer(Params.Data));

			Second->MarkAsGarbage();
			CollectGarbage(GARBAGE_COLLECTION_KEEPFLAGS);
			InvokeScript(Actor, IdAlive, Params.Data, bInvoked);
			TestTrue(TEXT("IdAlive thunk succeeds after destruction"), bInvoked);
			TestFalse(
				TEXT("a stale object id no longer resolves after garbage collection"),
				Return->GetPropertyValue_InContainer(Params.Data));
		}
	}

	return true;
}

IMPLEMENT_SIMPLE_AUTOMATION_TEST(
	FRsInteropObjectIdentityAutomationTest,
	"Rureal.InteropObjectIdentity",
	EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

bool FRsInteropObjectIdentityAutomationTest::RunTest(const FString& Parameters)
{
	(void)Parameters;
	AActor* Actor = SpawnFixtureActor(*this);
	if (Actor == nullptr)
	{
		return false;
	}
	ON_SCOPE_EXIT { if (IsValid(Actor)) { Actor->Destroy(); } };

	UFunction* EchoObject = RequireFunction(*this, FixtureClass(), TestFixtureFunctionName(ERsTestProbe::EchoObject));
	if (EchoObject == nullptr)
	{
		return false;
	}

	UObject* First = NewObject<UDataTable>(GetTransientPackage(), FName(TEXT("RurealIdentityFirst")), RF_Transient);
	UObject* Second = NewObject<UDataTable>(GetTransientPackage(), FName(TEXT("RurealIdentitySecond")), RF_Transient);

	FScopedScriptParams Params(EchoObject);
	FObjectProperty* Value = FindFProperty<FObjectProperty>(EchoObject, TEXT("Value"));
	FObjectProperty* Return = FindFProperty<FObjectProperty>(EchoObject, TEXT("ReturnValue"));
	if (!TestNotNull(TEXT("EchoObject has an object parameter and return"), Value)
		|| !TestNotNull(TEXT("EchoObject exposes an object return slot"), Return))
	{
		return false;
	}

	Value->SetObjectPropertyValue_InContainer(Params.Data, First);
	bool bInvoked = false;
	InvokeScript(Actor, EchoObject, Params.Data, bInvoked);
	TestTrue(TEXT("EchoObject thunk succeeds with the first object"), bInvoked);
	TestTrue(TEXT("EchoObject returns the first object"), Return->GetObjectPropertyValue_InContainer(Params.Data) == First);

	Value->SetObjectPropertyValue_InContainer(Params.Data, Second);
	InvokeScript(Actor, EchoObject, Params.Data, bInvoked);
	TestTrue(TEXT("EchoObject thunk succeeds with the second object"), bInvoked);
	TestTrue(TEXT("EchoObject returns the second object"), Return->GetObjectPropertyValue_InContainer(Params.Data) == Second);

	Value->SetObjectPropertyValue_InContainer(Params.Data, nullptr);
	InvokeScript(Actor, EchoObject, Params.Data, bInvoked);
	TestTrue(TEXT("EchoObject thunk succeeds with null"), bInvoked);
	TestTrue(TEXT("EchoObject preserves null"), Return->GetObjectPropertyValue_InContainer(Params.Data) == nullptr);

	return true;
}

IMPLEMENT_SIMPLE_AUTOMATION_TEST(
	FRsInteropParameterDirectionAutomationTest,
	"Rureal.InteropParameterDirections",
	EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

bool FRsInteropParameterDirectionAutomationTest::RunTest(const FString& Parameters)
{
	(void)Parameters;
	AActor* Actor = SpawnFixtureActor(*this);
	if (Actor == nullptr)
	{
		return false;
	}
	ON_SCOPE_EXIT { if (IsValid(Actor)) { Actor->Destroy(); } };

	UFunction* Translate = RequireFunction(*this, FixtureClass(), TestFixtureFunctionName(ERsTestProbe::TranslatePoint));
	UFunction* SumPoint = RequireFunction(*this, FixtureClass(), TestFixtureFunctionName(ERsTestProbe::SumPoint));
	if (Translate == nullptr || SumPoint == nullptr)
	{
		return false;
	}

	{
		FStructProperty* Point = FindFProperty<FStructProperty>(Translate, TEXT("Point"));
		if (TestNotNull(TEXT("TranslatePoint has a ref struct parameter"), Point))
		{
			TestTrue(
				TEXT("TranslatePoint parameter is out+reference"),
				Point->HasAnyPropertyFlags(CPF_OutParm | CPF_ReferenceParm));

			FScopedScriptParams Params(Translate);
			uint8* PointData = Point->ContainerPtrToValuePtr<uint8>(Params.Data);
			FFloatProperty* X = FindFProperty<FFloatProperty>(Point->Struct, TEXT("X"));
			FFloatProperty* Y = FindFProperty<FFloatProperty>(Point->Struct, TEXT("Y"));
			if (TestNotNull(TEXT("Point has X"), X) && TestNotNull(TEXT("Point has Y"), Y))
			{
				X->SetPropertyValue_InContainer(PointData, 4.0f);
				Y->SetPropertyValue_InContainer(PointData, 9.0f);
			}

			bool bInvoked = false;
			InvokeScript(Actor, Translate, Params.Data, bInvoked);
			TestTrue(TEXT("TranslatePoint thunk succeeds"), bInvoked);

			if (X != nullptr && Y != nullptr)
			{
				TestEqual(TEXT("Mutable ref writes X back"), X->GetPropertyValue_InContainer(PointData), 5.0f);
				TestEqual(TEXT("Mutable ref writes Y back"), Y->GetPropertyValue_InContainer(PointData), 8.0f);
			}
		}
	}

	{
		FStructProperty* Point = FindFProperty<FStructProperty>(SumPoint, TEXT("Point"));
		FFloatProperty* Return = FindFProperty<FFloatProperty>(SumPoint, TEXT("ReturnValue"));
		if (TestNotNull(TEXT("SumPoint has a const struct parameter"), Point)
			&& TestNotNull(TEXT("SumPoint returns a float"), Return))
		{
			TestTrue(TEXT("SumPoint parameter is const"), Point->HasAnyPropertyFlags(CPF_ConstParm));
			TestFalse(TEXT("SumPoint parameter is not an out parameter"), Point->HasAnyPropertyFlags(CPF_OutParm));

			FScopedScriptParams Params(SumPoint);
			uint8* PointData = Point->ContainerPtrToValuePtr<uint8>(Params.Data);
			FFloatProperty* X = FindFProperty<FFloatProperty>(Point->Struct, TEXT("X"));
			FFloatProperty* Y = FindFProperty<FFloatProperty>(Point->Struct, TEXT("Y"));
			if (TestNotNull(TEXT("SumPoint point has X"), X) && TestNotNull(TEXT("SumPoint point has Y"), Y))
			{
				X->SetPropertyValue_InContainer(PointData, 2.0f);
				Y->SetPropertyValue_InContainer(PointData, 3.0f);
			}

			bool bInvoked = false;
			InvokeScript(Actor, SumPoint, Params.Data, bInvoked);
			TestTrue(TEXT("SumPoint thunk succeeds"), bInvoked);
			TestEqual(TEXT("Const ref reads without writing"), Return->GetPropertyValue_InContainer(Params.Data), 5.0f);
		}
	}

	return true;
}

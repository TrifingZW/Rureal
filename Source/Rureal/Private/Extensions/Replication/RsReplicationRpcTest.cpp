#include "Runtime/RsRuntimeHost.h"

#if WITH_DEV_AUTOMATION_TESTS

#include "Misc/AutomationTest.h"
#include "Engine/NetDriver.h"
#include "Misc/Guid.h"
#include "Rureal.h"
#include "Types/RsClass.h"
#include "Types/RsFunction.h"
#include "UObject/CoreNet.h"
#include "UObject/Package.h"
#include "UObject/StrongObjectPtr.h"
#include "UObject/StructOnScope.h"
#include "UObject/UnrealType.h"

namespace Bind_UReflection
{
	bool InvokeRpc(UObject* Context, UFunction* Function, uint8* Params, uint8* ReturnAddress);
}

IMPLEMENT_SIMPLE_AUTOMATION_TEST(FRsReplicationRpcDeclarationTest,
	"Rureal.Replication.RpcDeclaration",
	EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

namespace
{
	using namespace Rureal::Interop;

	struct FRpcProbeCounters
	{
		int32 Server = 0;
		int32 Client = 0;
		int32 Multicast = 0;
		int32 Validated = 0;
		int32 LastValue = 0;
	};

	FRpcProbeCounters* ActiveRpcProbe = nullptr;

	int32 ReadFirstInt(const FRsScriptCallContext* Context)
	{
		if (Context == nullptr || Context->Params == nullptr || Context->ParamOffsets == nullptr)
		{
			return 0;
		}
		return *reinterpret_cast<const int32*>(Context->Params + Context->ParamOffsets[0]);
	}

	int32 InvokeRpcProbe(uint64, const FRsScriptCallContext* Context)
	{
		if (ActiveRpcProbe == nullptr || Context == nullptr || Context->Function == nullptr)
		{
			return 1;
		}
		const UFunction* const Function = static_cast<const UFunction*>(Context->Function);
		const FName Name = Function->GetFName();
		if (Name == FName(TEXT("ServerPing")))
		{
			++ActiveRpcProbe->Server;
		}
		else if (Name == FName(TEXT("ClientPing")))
		{
			++ActiveRpcProbe->Client;
		}
		else if (Name == FName(TEXT("MulticastPing")))
		{
			++ActiveRpcProbe->Multicast;
		}
		else if (Name == FName(TEXT("ValidatedServer")))
		{
			++ActiveRpcProbe->Validated;
		}
		else
		{
			return 1;
		}
		ActiveRpcProbe->LastValue = ReadFirstInt(Context);
		return 0;
	}

	int32 ValidateRpcProbe(uint64, const FRsScriptCallContext* Context)
	{
		const int32 Amount = ReadFirstInt(Context);
		return (Amount >= 1 && Amount <= 8) ? 0 : 1;
	}

	void CreateRpcProbeInstance(uint64) {}
	void DestroyRpcProbeInstance(uint64) {}

	struct FRpcFunctionFixture
	{
		FRsScriptParamDescriptor Params[1] = {};
		FRsScriptFunctionDescriptor Function = {};

		FRpcFunctionFixture(const ANSICHAR* InName, uint32 Flags, uint32 ParamFlags)
		{
			Params[0].Name = "Value";
			Params[0].Kind = static_cast<uint32>(EScriptTypeKind::Int32);
			Params[0].Flags = ParamFlags;
			Function.Name = InName;
			Function.Flags = static_cast<uint32>(EScriptFunctionFlags::Callable) | Flags;
			Function.Params = Params;
			Function.ParamCount = 1;
			Function.Invoke = &InvokeRpcProbe;
		}
	};
}

bool FRsReplicationRpcDeclarationTest::RunTest(const FString& Parameters)
{
	(void)Parameters;
	FRurealRuntimeHost& Host = FRurealModule::Get().GetRuntimeHost();
	const FString Suffix = FGuid::NewGuid().ToString(EGuidFormats::Digits);
	constexpr uint32 Server = static_cast<uint32>(EScriptFunctionFlags::Server);
	constexpr uint32 Client = static_cast<uint32>(EScriptFunctionFlags::Client);
	constexpr uint32 Multicast = static_cast<uint32>(EScriptFunctionFlags::NetMulticast);
	constexpr uint32 Reliable = static_cast<uint32>(EScriptFunctionFlags::Reliable);
	constexpr uint32 WithValidation = static_cast<uint32>(EScriptFunctionFlags::WithValidation);

	const auto Reject = [&](const TCHAR* Label, const TCHAR* Error, const ANSICHAR* FunctionName, uint32 Flags, uint32 ParamFlags)
	{
		const FString Name = FString::Printf(TEXT("URsReplicationBadRpc%s%s"), *Suffix, Label);
		FTCHARToUTF8 NameUtf8(*Name);
		FTCHARToUTF8 BaseUtf8(TEXT("/Script/CoreUObject.Object"));
		FRpcFunctionFixture Fixture(FunctionName, Flags, ParamFlags);
		FRsScriptClassDescriptor Descriptor{};
		Descriptor.AbiVersion = ScriptAbiVersion;
		Descriptor.Size = sizeof(Descriptor);
		Descriptor.ClassName = NameUtf8.Get();
		Descriptor.BaseClassPath = BaseUtf8.Get();
		Descriptor.Functions = &Fixture.Function;
		Descriptor.FunctionCount = 1;
		Descriptor.CreateInstance = &CreateRpcProbeInstance;
		Descriptor.DestroyInstance = &DestroyRpcProbeInstance;
		AddExpectedError(Error, EAutomationExpectedErrorFlags::Contains, 1);
		TestFalse(Label, Host.RegisterScriptClass(&Descriptor));
		TestNull(TEXT("Rejected RPC class is not published"), Host.FindScriptClass(FName(*Name)));
	};
	Reject(TEXT("Return"), TEXT("network RPCs cannot publish return values"),
		"ServerReturn", Server, static_cast<uint32>(EScriptParamFlags::Return));
	Reject(TEXT("Out"), TEXT("network RPCs cannot publish mutable or out parameters"),
		"ClientOut", Client, static_cast<uint32>(EScriptParamFlags::Out));
	Reject(TEXT("InOut"), TEXT("network RPCs cannot publish mutable or out parameters"),
		"MulticastInOut", Multicast,
		static_cast<uint32>(EScriptParamFlags::Out) | static_cast<uint32>(EScriptParamFlags::Reference));
	Reject(TEXT("Reference"), TEXT("network RPCs cannot publish mutable or out parameters"),
		"ServerReference", Server, static_cast<uint32>(EScriptParamFlags::Reference));

	const FString Name = FString::Printf(TEXT("URsReplicationRpc%s"), *Suffix);
	FTCHARToUTF8 NameUtf8(*Name);
	FTCHARToUTF8 BaseUtf8(TEXT("/Script/CoreUObject.Object"));
	FRpcFunctionFixture ServerPing("ServerPing", Server | Reliable, 0);
	FRpcFunctionFixture ClientPing("ClientPing", Client | Reliable, 0);
	FRpcFunctionFixture MulticastPing("MulticastPing", Multicast | Reliable, 0);
	FRpcFunctionFixture ValidatedServer("ValidatedServer", Server | WithValidation, 0);
	ValidatedServer.Function.Validate = &ValidateRpcProbe;
	FRsScriptFunctionDescriptor Functions[] = {
		ServerPing.Function,
		ClientPing.Function,
		MulticastPing.Function,
		ValidatedServer.Function,
	};
	FRsScriptClassDescriptor Descriptor{};
	Descriptor.AbiVersion = ScriptAbiVersion;
	Descriptor.Size = sizeof(Descriptor);
	Descriptor.ClassName = NameUtf8.Get();
	Descriptor.BaseClassPath = BaseUtf8.Get();
	Descriptor.Functions = Functions;
	Descriptor.FunctionCount = UE_ARRAY_COUNT(Functions);
	Descriptor.CreateInstance = &CreateRpcProbeInstance;
	Descriptor.DestroyInstance = &DestroyRpcProbeInstance;
	Descriptor.FeatureFlags = ScriptClassFeatures::DeclaredInstanceState;
	if (!TestTrue(TEXT("Three directions plus WithValidation register"), Host.RegisterScriptClass(&Descriptor)))
	{
		return false;
	}
	URsClass* const Class = Host.FindScriptClass(FName(*Name));
	if (!TestNotNull(TEXT("Decorated script class"), Class))
	{
		return false;
	}

	const auto CheckFlags = [&](const TCHAR* FunctionName, EFunctionFlags Expected, bool bReliable, bool bValidated)
	{
		URsFunction* const Function = Cast<URsFunction>(Class->FindFunctionByName(FunctionName));
		if (!TestNotNull(FunctionName, Function))
		{
			return;
		}
		EFunctionFlags OtherTargets = static_cast<EFunctionFlags>(0);
		if (Expected == FUNC_NetServer)
		{
			OtherTargets = static_cast<EFunctionFlags>(FUNC_NetClient | FUNC_NetMulticast);
		}
		else if (Expected == FUNC_NetClient)
		{
			OtherTargets = static_cast<EFunctionFlags>(FUNC_NetServer | FUNC_NetMulticast);
		}
		else
		{
			OtherTargets = static_cast<EFunctionFlags>(FUNC_NetServer | FUNC_NetClient);
		}
		TestTrue(TEXT("RPC is native and has exactly one network target"),
			Function->HasAllFunctionFlags(FUNC_Net | FUNC_Native | Expected)
			&& !Function->HasAnyFunctionFlags(OtherTargets));
		// RPCs must not be lowered into event or Blueprint-callable instance frames.
		TestFalse(TEXT("RPC is not an event"), Function->HasAnyFunctionFlags(FUNC_Event | FUNC_BlueprintEvent));
		TestEqual(TEXT("Reliable flag"), Function->HasAnyFunctionFlags(FUNC_NetReliable), bReliable);
		TestEqual(TEXT("Validation flag"), Function->HasAnyFunctionFlags(FUNC_NetValidate), bValidated);
		TestNull(TEXT("RPC has no return slot"), Function->GetReturnProperty());
		for (TFieldIterator<FProperty> It(Function, EFieldIteratorFlags::ExcludeSuper); It; ++It)
		{
			if (It->HasAnyPropertyFlags(CPF_Parm))
			{
				TestFalse(TEXT("RPC parameters stay input-only"),
					It->HasAnyPropertyFlags(CPF_OutParm | CPF_ReturnParm | CPF_ReferenceParm));
			}
		}
		TestNotNull(TEXT("RPC keeps its Rust binding"), Function->RustBinding);
		TestEqual(TEXT("Validation callback presence"), Function->RustBinding != nullptr
			&& Function->RustBinding->Validate != nullptr, bValidated);
	};
	CheckFlags(TEXT("ServerPing"), FUNC_NetServer, true, false);
	CheckFlags(TEXT("ClientPing"), FUNC_NetClient, true, false);
	CheckFlags(TEXT("MulticastPing"), FUNC_NetMulticast, true, false);
	CheckFlags(TEXT("ValidatedServer"), FUNC_NetServer, false, true);

	TStrongObjectPtr<UObject> Instance(NewObject<UObject>(GetTransientPackage(), Class));
	Host.OnScriptInstanceCreated(Instance.Get());
	if (!TestNotNull(TEXT("Script instance"), Instance.Get())
		|| !TestTrue(TEXT("Instance state committed"), Host.HasScriptInstanceState(Instance.Get())))
	{
		return false;
	}

	FRpcProbeCounters Counters;
	ActiveRpcProbe = &Counters;
	const auto Dispatch = [&](const TCHAR* FunctionName, int32 Value, bool bExpected)
	{
		URsFunction* const Function = Cast<URsFunction>(Class->FindFunctionByName(FunctionName));
		if (Function == nullptr)
		{
			return false;
		}
		FStructOnScope Frame(Function);
		uint8* const Data = Frame.GetStructMemory();
		FIntProperty* const ValueProperty = FindFProperty<FIntProperty>(Function, TEXT("Value"));
		if (Data == nullptr || ValueProperty == nullptr)
		{
			return false;
		}
		ValueProperty->SetPropertyValue_InContainer(Data, Value);
		const bool bResult = Bind_UReflection::InvokeRpc(Instance.Get(), Function, Data, nullptr);
		TestEqual(FunctionName, bResult, bExpected);
		return bResult;
	};

	// Each direction takes the local callspace it owns; this is a source-level dispatch
	// check, not evidence that a remote peer received the RPC.
	Dispatch(TEXT("ServerPing"), 11, true);
	Dispatch(TEXT("ClientPing"), 22, true);
	Dispatch(TEXT("MulticastPing"), 33, true);
	TestEqual(TEXT("Server receiver once"), Counters.Server, 1);
	TestEqual(TEXT("Client receiver once"), Counters.Client, 1);
	TestEqual(TEXT("Multicast receiver once"), Counters.Multicast, 1);
	TestEqual(TEXT("Multicast payload"), Counters.LastValue, 33);

	// Host dispatch result is true even when local validation rejects; the contract is
	// explicit that it does not report validation success.
	RPC_ResetLastFailedReason();
	Dispatch(TEXT("ValidatedServer"), 9, true);
	TestEqual(TEXT("Rejected input never enters the receiver"), Counters.Validated, 0);
	const TCHAR* const Reason = RPC_GetLastFailedReason();
	TestTrue(TEXT("Rejection records a stable function-specific reason"),
		Reason != nullptr && FString(Reason).Contains(TEXT("ValidatedServer")));
	Dispatch(TEXT("ValidatedServer"), 7, true);
	TestEqual(TEXT("Accepted input enters the receiver once"), Counters.Validated, 1);
	TestEqual(TEXT("Validated payload"), Counters.LastValue, 7);

	ActiveRpcProbe = nullptr;
	return true;
}

#endif // WITH_DEV_AUTOMATION_TESTS

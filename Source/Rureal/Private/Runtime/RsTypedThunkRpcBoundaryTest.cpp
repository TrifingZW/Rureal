#include "Misc/AutomationTest.h"

#if WITH_DEV_AUTOMATION_TESTS && WITH_EDITOR

#include "GameFramework/PlayerController.h"
#include "Types/RsDelegateTest.h"
#include "UObject/Class.h"
#include "UObject/Script.h"
#include "UObject/StrongObjectPtr.h"
#include "UObject/StructOnScope.h"
#include "UObject/UObjectGlobals.h"
#include "UObject/UnrealType.h"

namespace Bind_UReflection
{
	bool InvokeRpc(UObject* Context, UFunction* Function, uint8* Params, uint8* ReturnAddress);
}

IMPLEMENT_SIMPLE_AUTOMATION_TEST(FRsTypedThunkRpcBoundaryTest, "Rureal.Interop.RpcCallspaceExclusions",
	EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

bool FRsTypedThunkRpcBoundaryTest::RunTest(const FString& Parameters)
{
	(void)Parameters;
	if (!TestTrue(TEXT("RPC reflection runs on the game thread"), IsInGameThread()))
	{
		return false;
	}

	// Real UHT controls. Do not send an RPC on a CDO or pretend a local call proves delivery.
	UClass* const Controller = APlayerController::StaticClass();
	const UFunction* const Server = Controller->FindFunctionByName(TEXT("ServerRestartPlayer"));
	const UFunction* const Client = Controller->FindFunctionByName(TEXT("ClientMessage"));
	if (!TestNotNull(TEXT("ServerRestartPlayer"), Server) || !TestNotNull(TEXT("ClientMessage"), Client))
	{
		return false;
	}
	TestTrue(TEXT("Server RPC has a native network target and no return"),
		Server->HasAllFunctionFlags(FUNC_Net | FUNC_Native | FUNC_NetServer) && Server->GetReturnProperty() == nullptr);
	TestTrue(TEXT("Client RPC has a native network target and no return"),
		Client->HasAllFunctionFlags(FUNC_Net | FUNC_Native | FUNC_NetClient) && Client->GetReturnProperty() == nullptr);
	const FStrProperty* const Message = FindFProperty<FStrProperty>(Client, TEXT("S"));
	TestTrue(TEXT("ClientMessage string is input-only"), Message != nullptr && Message->HasAllPropertyFlags(CPF_Parm)
		&& !Message->HasAnyPropertyFlags(CPF_OutParm | CPF_ReturnParm));

	// UHT rejects synchronous outputs on replicated declarations. Link transient signatures
	// instead and verify that the host never even asks the probe for its local callspace.
	TStrongObjectPtr<URsDelegateTestListener> Probe(NewObject<URsDelegateTestListener>());
	int32 CallspaceQueries = 0;
	Probe->OnRpcProbeCallspace.BindLambda([&CallspaceQueries] { ++CallspaceQueries; });
	const auto CheckDispatch = [&](const TCHAR* Label, EFunctionFlags Flags, EPropertyFlags SlotFlags, bool bExpected)
	{
		TStrongObjectPtr<UFunction> Function(NewObject<UFunction>(Probe->GetClass()));
		Function->FunctionFlags = Flags;
		auto* Slot = new FIntProperty(Function.Get(), TEXT("Payload"));
		Slot->SetPropertyFlags(CPF_Parm | SlotFlags);
		Function->AddCppProperty(Slot);
		Function->StaticLink(true);
		FStructOnScope Frame(Function.Get());
		uint8* const Data = Frame.GetStructMemory();
		if (!TestNotNull(TEXT("Linked RPC frame"), Data))
		{
			return;
		}
		Slot->SetPropertyValue_InContainer(Data, 73);
		uint8* const Return = Slot->HasAnyPropertyFlags(CPF_ReturnParm) ? Slot->ContainerPtrToValuePtr<uint8>(Data) : nullptr;
		Probe->RpcProbeFunction = Function.Get();
		TestEqual(Label, Bind_UReflection::InvokeRpc(Probe.Get(), Function.Get(), Data, Return), bExpected);
		Probe->RpcProbeFunction = nullptr;
		TestEqual(TEXT("Input storage unchanged"), Slot->GetPropertyValue_InContainer(Data), 73);
	};
	constexpr EFunctionFlags NativeServer = FUNC_Net | FUNC_Native | FUNC_NetServer;
	constexpr EFunctionFlags NativeClient = FUNC_Net | FUNC_Native | FUNC_NetClient;
	constexpr EFunctionFlags NativeMulticast = FUNC_Net | FUNC_Native | FUNC_NetMulticast;
	struct FRejectedRpc
	{
		const TCHAR* Label;
		EFunctionFlags Flags;
		EPropertyFlags SlotFlags;
	};
	const FRejectedRpc Rejected[] = {
		{TEXT("No native network entry"), FUNC_Net | FUNC_Event | FUNC_NetServer, CPF_None},
		{TEXT("Non-native client Out"), FUNC_Net | FUNC_Event | FUNC_NetClient, CPF_OutParm},
		{TEXT("Non-native multicast InOut"), FUNC_Net | FUNC_Event | FUNC_NetMulticast, CPF_OutParm | CPF_ReferenceParm},
		{TEXT("Native RPC return"), NativeServer, CPF_OutParm | CPF_ReturnParm},
		{TEXT("Native client Out"), NativeClient, CPF_OutParm},
		{TEXT("Native multicast InOut"), NativeMulticast, CPF_OutParm | CPF_ReferenceParm},
		{TEXT("Mutable reference without Out"), NativeServer, CPF_ReferenceParm},
		{TEXT("Contradictory const Out"), NativeClient, CPF_OutParm | CPF_ReferenceParm | CPF_ConstParm},
		{TEXT("Contradictory output flag"), NativeServer | FUNC_HasOutParms, CPF_None},
		{TEXT("Missing Net"), FUNC_Native | FUNC_NetClient, CPF_None},
		{TEXT("Missing target"), FUNC_Native | FUNC_Net, CPF_None},
		{TEXT("Multiple targets"), NativeClient | FUNC_NetServer, CPF_None},
		{TEXT("Static RPC"), NativeServer | FUNC_Static, CPF_None},
		{TEXT("Delegate"), NativeClient | FUNC_Delegate, CPF_None},
		{TEXT("Multicast delegate"), NativeMulticast | FUNC_MulticastDelegate, CPF_None},
		{TEXT("Service request"), NativeServer | FUNC_NetRequest, CPF_None},
		{TEXT("Service response"), NativeClient | FUNC_NetResponse, CPF_None},
	};
	AddExpectedMessagePlain(TEXT("Rureal RPC call rejected unsupported dispatch"), ELogVerbosity::Warning,
		EAutomationExpectedMessageFlags::Contains, UE_ARRAY_COUNT(Rejected));
	for (const FRejectedRpc& Case : Rejected)
	{
		CheckDispatch(Case.Label, Case.Flags, Case.SlotFlags, false);
	}
	TestEqual(TEXT("Rejected before callspace selection"), CallspaceQueries, 0);
	TestEqual(TEXT("No local fallback"), Probe->RpcProbeLocalDispatches, 0);
	TestEqual(TEXT("No remote send"), Probe->RpcProbeRemoteDispatches, 0);

	// Rust declarations lower shared borrows to Const alone; UHT can also mark Reference.
	CheckDispatch(TEXT("Declared const input"), NativeServer, CPF_ConstParm, true);
	CheckDispatch(TEXT("Native const reference"), NativeClient, CPF_ReferenceParm | CPF_ConstParm, true);
	Probe->OnRpcProbeCallspace.Unbind();
	TestEqual(TEXT("Both inputs reached callspace"), CallspaceQueries, 2);
	TestEqual(TEXT("Both followed the local probe callspace"), Probe->RpcProbeLocalDispatches, 2);
	TestEqual(TEXT("Local probe never sends remotely"), Probe->RpcProbeRemoteDispatches, 0);
	return true;
}

#endif // WITH_DEV_AUTOMATION_TESTS && WITH_EDITOR

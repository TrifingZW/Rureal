#include "Types/RsDelegateTest.h"
#include "Binds/RsBindTestSupport.h"

#include "Misc/AutomationTest.h"
#include "UObject/StrongObjectPtr.h"
#include "UObject/UnrealType.h"

#if WITH_DEV_AUTOMATION_TESTS

IMPLEMENT_SIMPLE_AUTOMATION_TEST(FRsOwnedRpcCallFrameTest, "Rureal.Interop.OwnedRpcCallFrame",
	EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

bool FRsOwnedRpcCallFrameTest::RunTest(const FString& Parameters)
{
	using namespace Bind_UReflection::OwnedFrameTestSupport;
	(void)Parameters;
	TStrongObjectPtr<URsDelegateTestListener> Context(NewObject<URsDelegateTestListener>());
	TStrongObjectPtr<UFunction> Function(NewObject<UFunction>(Context->GetClass()));
	Function->FunctionFlags = FUNC_Native | FUNC_Net | FUNC_NetServer;
	auto* String = new FStrProperty(Function.Get(), TEXT("Input"));
	String->SetPropertyFlags(CPF_Parm);
	Function->AddCppProperty(String);
	Function->StaticLink(true);
	Context->RpcProbeFunction = Function.Get();

	int32 PlanSize = 0;
	int32 PlanAlignment = 0;
	int32 PlanParams = 0;
	if (!TestTrue(TEXT("Build a one-string RPC frame without a return slot"),
		TestBuildCallFramePlan(Function.Get(), PlanSize, PlanAlignment, PlanParams)
		&& PlanParams == 1))
	{
		return false;
	}

	uint64 ControlId = 0;
	uint8* ControlParams = TestCreateOwnedCallFrame(Function.Get(), PlanSize, PlanAlignment, &ControlId);
	if (!TestNotNull(TEXT("Allocate the control frame"), ControlParams))
	{
		return false;
	}
	TestTrue(TEXT("A live frame dispatches locally"), TestInvokeRpc(Context.Get(), Function.Get(), ControlParams));
	TestEqual(TEXT("One local dispatch"), Context->RpcProbeLocalDispatches, 1);
	TestReleaseOwnedCallFrame(ControlId);

	uint64 Id = 0;
	uint8* Params = TestCreateOwnedCallFrame(Function.Get(), PlanSize, PlanAlignment, &Id);
	if (!TestNotNull(TEXT("Allocate the frame to retire"), Params))
	{
		return false;
	}
	*String->ContainerPtrToValuePtr<FString>(Params) = FString::ChrN(128, TEXT('x'));
	const uint64 Before = TestGetDestroyedOwnedStringSlots();
	bool bQueriedCallspace = false;
	Context->OnRpcProbeCallspace.BindLambda([&]
	{
		bQueriedCallspace = true;
		TestBumpReflectionGeneration();
		TestTrue(TEXT("Retirement keeps the frame registered during callspace lookup"), TestOwnedFramesContains(Id));
		TestEqual(TEXT("Destruction waits until InvokeRpc unwinds"), TestGetDestroyedOwnedStringSlots(), Before);
	});
	TestFalse(TEXT("Retiring the frame during callspace lookup rejects the RPC"),
		TestInvokeRpc(Context.Get(), Function.Get(), Params));
	Context->OnRpcProbeCallspace.Unbind();
	TestTrue(TEXT("Callspace was queried"), bQueriedCallspace);
	TestEqual(TEXT("Retired frame did not dispatch locally"), Context->RpcProbeLocalDispatches, 1);
	TestEqual(TEXT("No remote dispatch"), Context->RpcProbeRemoteDispatches, 0);
	TestFalse(TEXT("The retired frame is removed on return"), TestOwnedFramesContains(Id));
	TestEqual(TEXT("The retired string slot is destroyed once"), TestGetDestroyedOwnedStringSlots(), Before + 1);
	TestReleaseOwnedCallFrame(Id);
	TestEqual(TEXT("Releasing the retired ID does not destroy again"), TestGetDestroyedOwnedStringSlots(), Before + 1);
	return true;
}
#endif

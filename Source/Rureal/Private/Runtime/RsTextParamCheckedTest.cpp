#include "Binds/RsScriptAccess.h"

#include "Internationalization/Text.h"
#include "Misc/AutomationTest.h"
#include "Misc/ScopeExit.h"
#include "RsKeyedBinding.h"
#include "Rureal.h"

#if WITH_DEV_AUTOMATION_TESTS

namespace
{
	using FSetTextParam = bool (RUREAL_KEYED_CC *)(uint8*, const ANSICHAR*);

	template <typename T>
	T ResolveTextBinding(const ANSICHAR* Key)
	{
		return reinterpret_cast<T>(FRsBindsRegistry::GetBoundFunction("Bind_UReflection", Key,
			GetRurealFunctionSize(static_cast<T>(nullptr))));
	}
}

IMPLEMENT_SIMPLE_AUTOMATION_TEST(FRsTextParamCheckedTest, "Rureal.Runtime.TextParamChecked",
	EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

bool FRsTextParamCheckedTest::RunTest(const FString& Parameters)
{
	(void)Parameters;
	const FSetTextParam SetText = ResolveTextBinding<FSetTextParam>(
		"Bind_UReflection_SetTextParamChecked_v1_bool_bytes_utf8_c64");
	if (!TestNotNull(TEXT("The checked text binding is registered"), SetText))
	{
		return false;
	}

	alignas(FText) uint8 Slot[sizeof(FText)];
	FText* const Text = new (Slot) FText(FText::FromString(TEXT("Keep")));
	ON_SCOPE_EXIT { Text->~FText(); };

	// Malformed wire must abort dispatch without replacing the existing slot value.
	TestFalse(TEXT("Malformed RFT2 wire is rejected"), SetText(Slot, "not-rft2"));
	TestEqual(TEXT("A rejected value leaves the slot unchanged"), Text->ToString(), TEXT("Keep"));

	ANSICHAR Wire[512];
	const int32 Length = Rureal::Script::CopyTextWire(FText::FromString(TEXT("Hello")), Wire,
		UE_ARRAY_COUNT(Wire));
	if (!TestTrue(TEXT("The fixture produced a valid RFT2 frame"), Length > 0))
	{
		return false;
	}

	TestTrue(TEXT("Valid RFT2 wire is accepted"), SetText(Slot, Wire));
	TestEqual(TEXT("The accepted value replaces the slot"), Text->ToString(), TEXT("Hello"));
	TestFalse(TEXT("A missing slot is rejected"), SetText(nullptr, Wire));
	TestFalse(TEXT("A missing wire is rejected"), SetText(Slot, nullptr));
	return true;
}

#endif // WITH_DEV_AUTOMATION_TESTS

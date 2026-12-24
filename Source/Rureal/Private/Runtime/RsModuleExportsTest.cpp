#include "Interop/RsHostAbi.h"

#include "Containers/Array.h"
#include "Containers/UnrealString.h"
#include "Misc/AutomationTest.h"
#include "Misc/CString.h"

#if WITH_DEV_AUTOMATION_TESTS

IMPLEMENT_SIMPLE_AUTOMATION_TEST(
	FRsModuleExportsTest,
	"Rureal.Runtime.ModuleExportResolution",
	EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

namespace
{
	extern "C" int32 RsExportTestAbiVersion()
	{
		return 6;
	}

	extern "C" int32 RsExportTestEntry(const Rureal::Interop::FRsHostTable* Host)
	{
		return Host != nullptr ? 0 : -1;
	}

	extern "C" int32 RsExportTestSelfTest(uint32 Op, uint64 Arg)
	{
		return Op == 7 && Arg == 0x100000002ull ? 42 : -1;
	}
}

bool FRsModuleExportsTest::RunTest(const FString& Parameters)
{
	(void)Parameters;
	using namespace Rureal::Interop;
	static_assert(std::is_same_v<FAbiVersionFn, decltype(&RsExportTestAbiVersion)>);
	static_assert(std::is_same_v<FEntryFn, decltype(&RsExportTestEntry)>);
	static_assert(std::is_same_v<FSelfTestFn, decltype(&RsExportTestSelfTest)>);

	FRsModuleExports Exports;
	TArray<FString> Lookups;
	bool bHasProbe = false;
	bool bHasEntry = false;
	const auto Lookup = [&](const TCHAR* Name) -> void*
	{
		Lookups.Emplace(Name);
		if (bHasProbe && FCString::Strcmp(Name, TEXT("rureal_abi_version")) == 0)
		{
			return reinterpret_cast<void*>(&RsExportTestAbiVersion);
		}
		if (bHasEntry && FCString::Strcmp(Name, TEXT("rureal_entry")) == 0)
		{
			return reinterpret_cast<void*>(&RsExportTestEntry);
		}
		if (FCString::Strcmp(Name, TEXT("rureal_self_test")) == 0)
		{
			return reinterpret_cast<void*>(&RsExportTestSelfTest);
		}
		return nullptr;
	};
	const auto TestLookups = [&](const TCHAR* Label, const TArray<FString>& Expected)
	{
		TestTrue(Label, Lookups == Expected);
		Lookups.Reset();
	};

	const TCHAR* Missing = Exports.Resolve<EModuleExportPhase::Probe>(Lookup);
	TestTrue(TEXT("missing probe is rejected"), Missing && FString(Missing) == TEXT("rureal_abi_version"));
	TestLookups(TEXT("only the version probe is looked up before the ABI check"), {TEXT("rureal_abi_version")});

	bHasProbe = true;
	TestNull(TEXT("version probe found"), Exports.Resolve<EModuleExportPhase::Probe>(Lookup));
	TestEqual(TEXT("probe has the ABI 6 return type"), Exports.AbiVersion ? Exports.AbiVersion() : -1, 6);
	TestLookups(TEXT("the successful probe does not look up other symbols"), {TEXT("rureal_abi_version")});

	Missing = Exports.Resolve<EModuleExportPhase::BeforeEntry>(Lookup);
	TestTrue(TEXT("missing entry is rejected"), Missing && FString(Missing) == TEXT("rureal_entry"));
	TestLookups(TEXT("missing entry stops resolution"), {TEXT("rureal_entry")});

	bHasEntry = true;
	TestNull(TEXT("entry does not require shutdown or token"), Exports.Resolve<EModuleExportPhase::BeforeEntry>(Lookup));
	TestTrue(TEXT("only the entry address is present"), Exports.Entry && !Exports.Shutdown && !Exports.ModuleToken);
	TestLookups(TEXT("only entry and rollback hooks are looked up before entry"),
		{TEXT("rureal_entry"), TEXT("rureal_shutdown"), TEXT("rureal_module_token")});

	TestNull(TEXT("post-entry exports are all optional"), Exports.Resolve<EModuleExportPhase::AfterEntry>(Lookup));
	TestTrue(TEXT("missing diagnostic and active-call hooks stay null"), !Exports.SelfTestPanic && !Exports.ActiveCalls && !Exports.Fingerprint);
	TestEqual(TEXT("self-test passes a full-width argument"), Exports.SelfTest ? Exports.SelfTest(7, 0x100000002ull) : -1, 42);
	TestLookups(TEXT("diagnostic and active-call hooks are looked up after entry"),
		{TEXT("rureal_generated_abi_fingerprint"), TEXT("rureal_self_test_panic"), TEXT("rureal_self_test"), TEXT("rureal_active_calls")});
	return true;
}

#endif // WITH_DEV_AUTOMATION_TESTS

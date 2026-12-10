#include "Runtime/RsRuntimeHost.h"

#include "Misc/AutomationTest.h"

#if WITH_DEV_AUTOMATION_TESTS

IMPLEMENT_SIMPLE_AUTOMATION_TEST(
	FRsManifestDependencyTest,
	"Rureal.Runtime.ManifestDependencies",
	EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

bool FRsManifestDependencyTest::RunTest(const FString& Parameters)
{
	(void)Parameters;

	FRsManifestEntry Manifest;
	Manifest.Name = TEXT("Child");
	Manifest.Dependencies = {TEXT("Parent"), TEXT("Sibling")};

	TSet<FString> Loaded;
	FString Missing;

	TestFalse(TEXT("a missing dependency is rejected"),
		FRurealRuntimeHost::AreDependenciesLoaded(Manifest, Loaded, Missing));
	TestTrue(TEXT("the first missing dependency is reported"), Missing == TEXT("Parent"));

	Loaded.Add(TEXT("Parent"));
	TestFalse(TEXT("the second missing dependency is still rejected"),
		FRurealRuntimeHost::AreDependenciesLoaded(Manifest, Loaded, Missing));
	TestTrue(TEXT("the second missing dependency is reported"), Missing == TEXT("Sibling"));

	Loaded.Add(TEXT("Sibling"));
	TestTrue(TEXT("all loaded dependencies are accepted"),
		FRurealRuntimeHost::AreDependenciesLoaded(Manifest, Loaded, Missing));
	TestTrue(TEXT("success clears the missing dependency"), Missing.IsEmpty());

	FRsManifestEntry NoDependencies;
	NoDependencies.Name = TEXT("Standalone");
	TestTrue(TEXT("a module without dependencies is accepted"),
		FRurealRuntimeHost::AreDependenciesLoaded(NoDependencies, Loaded, Missing));

	return true;
}

#endif // WITH_DEV_AUTOMATION_TESTS

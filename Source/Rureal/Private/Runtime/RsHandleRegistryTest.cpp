#include "Runtime/RsModuleFingerprint.h"
#include "Types/RsHandleRegistry.h"

#include "Misc/AutomationTest.h"

#if WITH_DEV_AUTOMATION_TESTS

IMPLEMENT_SIMPLE_AUTOMATION_TEST(
	FRsHandleRegistryCoreTest,
	"Rureal.Runtime.HandleRegistry",
	EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

bool FRsHandleRegistryCoreTest::RunTest(const FString& Parameters)
{
	(void)Parameters;
	using namespace Rureal::Internal;

	FRsHandleRegistry Registry;
	FRsTypeHandle TypeA;
	FString Error;
	if (!TestTrue(TEXT("register class type"),
		Registry.RegisterType(TEXT("/Script/Test.ATestActor"), TEXT("ATestActor"),
			ERsTypeHandleKind::Class, nullptr, TypeA, Error, TEXT("ModA"))))
	{
		return false;
	}
	TestTrue(TEXT("registered handle validates"), Registry.ValidateTypeHandle(TypeA));

	FRsTypeHandle Duplicate;
	TestFalse(TEXT("duplicate canonical path is rejected across case"),
		Registry.RegisterType(TEXT("/script/test.atestactor"), TEXT("ATestActor"),
			ERsTypeHandleKind::Class, nullptr, Duplicate, Error, TEXT("ModA")));
	TestTrue(TEXT("duplicate diagnostic names the path"), Error.Contains(TEXT("duplicate canonical type path")));
	TestEqual(TEXT("duplicate did not allocate a type id"), Registry.GetNumTypes(), 1);

	FRsMemberHandle Health;
	TestTrue(TEXT("register property member"),
		Registry.RegisterMember(TypeA.TypeId, TEXT("Health"), ERsMemberHandleKind::Property, Health, Error));
	FRsMemberHandle DuplicateMember;
	TestFalse(TEXT("duplicate member is rejected across case"),
		Registry.RegisterMember(TypeA.TypeId, TEXT("health"), ERsMemberHandleKind::Property, DuplicateMember, Error));
	TestTrue(TEXT("duplicate member diagnostic names the type"), Error.Contains(TEXT("duplicate member")));
	FRsMemberHandle SameNameDifferentKind;
	TestTrue(TEXT("different member kinds may share a name"),
		Registry.RegisterMember(TypeA.TypeId, TEXT("Health"), ERsMemberHandleKind::Function, SameNameDifferentKind, Error));
	TestTrue(TEXT("member validates"), Registry.ValidateMemberHandle(Health));

	const uint64 BeforeEpoch = Registry.GetReflectionEpoch();
	Registry.BumpReflectionEpoch();
	TestTrue(TEXT("epoch advanced"), Registry.GetReflectionEpoch() != BeforeEpoch);
	TestFalse(TEXT("old type handle is invalid after epoch bump"), Registry.ValidateTypeHandle(TypeA));
	TestFalse(TEXT("old member handle is invalid after epoch bump"), Registry.ValidateMemberHandle(Health));

	FRsTypeHandle Resolved;
	TestTrue(TEXT("canonical path still resolves after epoch bump"),
		Registry.FindTypeByPath(TEXT("/Script/Test.ATestActor"), Resolved));
	TestEqual(TEXT("path re-resolution keeps the session type id"), Resolved.TypeId, TypeA.TypeId);
	TestTrue(TEXT("resolved handle uses the new epoch"), Resolved.ReflectionEpoch == Registry.GetReflectionEpoch());
	TestTrue(TEXT("resolved handle validates"), Registry.ValidateTypeHandle(Resolved));

	FRsTypeHandle TypeB;
	TestTrue(TEXT("register second module type"),
		Registry.RegisterType(TEXT("/Script/Test.BTestStruct"), TEXT("BTestStruct"),
			ERsTypeHandleKind::Struct, nullptr, TypeB, Error, TEXT("ModB")));
	FRsMemberHandle FieldB;
	TestTrue(TEXT("register second module field"),
		Registry.RegisterMember(TypeB.TypeId, TEXT("Value"), ERsMemberHandleKind::Field, FieldB, Error));

	TestEqual(TEXT("module cleanup removes only its own types"),
		Registry.RemoveModule(TEXT("ModA")), 1);
	TestEqual(TEXT("ModA entries are gone"), Registry.GetNumTypesForModule(TEXT("ModA")), 0);
	TestEqual(TEXT("ModB entries survive"), Registry.GetNumTypesForModule(TEXT("ModB")), 1);
	TestFalse(TEXT("removed type path no longer resolves"),
		Registry.FindTypeByPath(TEXT("/Script/Test.ATestActor"), Duplicate));
	TestFalse(TEXT("removed member no longer resolves"), Registry.FindMemberById(Health.MemberId, DuplicateMember));
	TestFalse(TEXT("ModB handle is invalidated by unload epoch bump"), Registry.ValidateTypeHandle(TypeB));

	FRsTypeHandle TypeBReloaded;
	TestTrue(TEXT("surviving module path resolves after unload"),
		Registry.FindTypeByPath(TEXT("/Script/Test.BTestStruct"), TypeBReloaded));
	TestEqual(TEXT("surviving type id is stable"), TypeBReloaded.TypeId, TypeB.TypeId);
	TestTrue(TEXT("re-resolved surviving handle validates"), Registry.ValidateTypeHandle(TypeBReloaded));
	TestTrue(TEXT("surviving field re-validates after epoch bump"),
		Registry.FindMemberById(FieldB.MemberId, DuplicateMember)
		&& Registry.ValidateMemberHandle(DuplicateMember));

	FRsTypeHandle Reregistered;
	TestTrue(TEXT("path can be registered again after module unload"),
		Registry.RegisterType(TEXT("/Script/Test.ATestActor"), TEXT("ATestActor"),
			ERsTypeHandleKind::Class, nullptr, Reregistered, Error, TEXT("ModA")));
	TestTrue(TEXT("re-registration allocates a new session type id"), Reregistered.TypeId != TypeA.TypeId);
	TestTrue(TEXT("re-registered handle validates"), Registry.ValidateTypeHandle(Reregistered));
	TestFalse(TEXT("old handle never matches the new registration"), Registry.ValidateTypeHandle(TypeA));

	Registry.ClearAll();
	TestEqual(TEXT("clear removes types"), Registry.GetNumTypes(), 0);
	TestEqual(TEXT("clear removes members"), Registry.GetNumMembers(), 0);
	return true;
}

IMPLEMENT_SIMPLE_AUTOMATION_TEST(
	FRsGeneratedAbiFingerprintHandshakeTest,
	"Rureal.Runtime.GeneratedAbiFingerprintHandshake",
	EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

bool FRsGeneratedAbiFingerprintHandshakeTest::RunTest(const FString& Parameters)
{
	(void)Parameters;
	using namespace Rureal::Internal;

	const FRsFingerprintVerification Matched = EvaluateGeneratedAbiFingerprint(
		true, "sha256:abc", true, "sha256:abc");
	TestTrue(TEXT("matching fingerprints are accepted"),
		Matched.IsAccepted() && Matched.Outcome == FRsFingerprintVerification::EOutcome::Matched);

	const FRsFingerprintVerification MissingExport = EvaluateGeneratedAbiFingerprint(
		true, "sha256:abc", false, nullptr);
	TestFalse(TEXT("missing module export is rejected when host glue exists"), MissingExport.IsAccepted());
	TestTrue(TEXT("missing export has rebuild hint"), MissingExport.Diagnostic.Contains(TEXT("rebuild and restage")));

	const FRsFingerprintVerification EmptyFingerprint = EvaluateGeneratedAbiFingerprint(
		true, "sha256:abc", true, "");
	TestFalse(TEXT("empty module fingerprint is rejected"), EmptyFingerprint.IsAccepted());
	TestTrue(TEXT("empty fingerprint has rebuild hint"), EmptyFingerprint.Diagnostic.Contains(TEXT("rebuild and restage")));

	const FRsFingerprintVerification Mismatch = EvaluateGeneratedAbiFingerprint(
		true, "sha256:abc", true, "sha256:def");
	TestFalse(TEXT("mismatched fingerprints are rejected"), Mismatch.IsAccepted());
	TestTrue(TEXT("mismatch diagnostic names both fingerprints"),
		Mismatch.Diagnostic.Contains(TEXT("mismatch")) && Mismatch.Diagnostic.Contains(TEXT("sha256:abc"))
		&& Mismatch.Diagnostic.Contains(TEXT("sha256:def")));

	const FRsFingerprintVerification HostLegacy = EvaluateGeneratedAbiFingerprint(
		false, nullptr, false, nullptr);
	TestTrue(TEXT("host without generated glue follows the legacy path"), HostLegacy.IsAccepted());
	TestTrue(TEXT("host legacy outcome is explicit"),
		HostLegacy.Outcome == FRsFingerprintVerification::EOutcome::HostGlueUnavailable);
	TestEqual(TEXT("host legacy has no module diagnostic"), HostLegacy.Diagnostic,
		FString(TEXT("host has no generated ABI glue fingerprint; using the legacy module handshake path.")));

	const FRsFingerprintVerification HostLegacyWithModule = EvaluateGeneratedAbiFingerprint(
		false, nullptr, true, "sha256:abc");
	TestTrue(TEXT("host legacy accepts old and new module exports"), HostLegacyWithModule.IsAccepted());
	return true;
}

#endif // WITH_DEV_AUTOMATION_TESTS

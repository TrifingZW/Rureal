#include "Runtime/RsRuntimeHost.h"

#if WITH_DEV_AUTOMATION_TESTS && WITH_EDITOR

#include "Misc/AutomationTest.h"
#include "Rureal.h"
#include "Types/RsClass.h"

IMPLEMENT_SIMPLE_AUTOMATION_TEST(FRsScsDescriptorValidationTest, "Rureal.Runtime.SCS.DescriptorValidation",
	EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

bool FRsScsDescriptorValidationTest::RunTest(const FString& Parameters)
{
	(void)Parameters;
	using namespace Rureal::Interop;

	FRurealRuntimeHost& Host = FRurealModule::Get().GetRuntimeHost();
	constexpr const ANSICHAR* SceneClass = "/Script/Engine.SceneComponent";
	constexpr const ANSICHAR* NonSceneClass = "/Script/Engine.RotatingMovementComponent";
	constexpr uint32 RootFlags = static_cast<uint32>(EScriptPropertyFlags::Component)
		| static_cast<uint32>(EScriptPropertyFlags::RootComponent);

	struct FProbe
	{
		TArray<ANSICHAR> Name;
		TArray<FRsScriptComponentDescriptor> Components;
		TArray<FRsScriptPropertyDescriptor> Properties;
		FRsScriptClassDescriptor Descriptor{};
	};
	auto Reject = [&](const TCHAR* Case, const TCHAR* Diagnostic, TArray<FRsScriptComponentDescriptor> Components,
		TArray<FRsScriptPropertyDescriptor> Properties = {}, const ANSICHAR* BasePath = "/Script/Engine.Actor")
	{
		const FString Name = FString(TEXT("ARsScsReject")) + FGuid::NewGuid().ToString(EGuidFormats::Digits);
		const FTCHARToUTF8 Utf8Name(*Name);
		// All other strings are literals. Keep the tables alive even on an unexpected queued success.
		FProbe* Probe = new FProbe();
		Probe->Name.Append(Utf8Name.Get(), Utf8Name.Length() + 1);
		Probe->Components = MoveTemp(Components);
		Probe->Properties = MoveTemp(Properties);
		FRsScriptClassDescriptor& Descriptor = Probe->Descriptor;
		Descriptor.AbiVersion = ScriptAbiVersion;
		Descriptor.Size = sizeof(Descriptor);
		Descriptor.ClassName = Probe->Name.GetData();
		Descriptor.BaseClassPath = BasePath;
		// 脚本父类要求子描述符同样声明分层契约，否则会在继承预检处提前失败。
		Descriptor.FeatureFlags = ScriptClassFeatures::DeclaredInstanceState;
		Descriptor.CreateInstance = [](uint64) {};
		Descriptor.DestroyInstance = [](uint64) {};
		Descriptor.Components = Probe->Components.GetData();
		Descriptor.ComponentCount = Probe->Components.Num();
		Descriptor.Properties = Probe->Properties.GetData();
		Descriptor.PropertyCount = Probe->Properties.Num();

		AddExpectedError(Diagnostic, EAutomationExpectedErrorFlags::Contains, 1);
		const bool bAccepted = Host.RegisterScriptClassV2(&Descriptor, Probe,
			[](void* Owner) { delete static_cast<FProbe*>(Owner); });
		if (!bAccepted)
		{
			delete Probe;
		}
		TestFalse(Case, bAccepted);
		TestNull(*FString::Printf(TEXT("%s: class not registered"), Case), Host.FindScriptClass(FName(*Name)));
	};

	FRsScriptPropertyDescriptor Root;
	Root.Name = "RootPart";
	Root.Kind = static_cast<uint32>(EScriptTypeKind::Object);
	Root.Flags = RootFlags;
	Root.TypePath = SceneClass;
	FRsScriptPropertyDescriptor SecondRoot = Root;
	SecondRoot.Name = "OtherPart";
	FRsScriptPropertyDescriptor NonSceneRoot = Root;
	NonSceneRoot.TypePath = NonSceneClass;

	// A parent with a real generated SCS root, used to reject a child that tries to
	// declare an explicit root in place of the inherited one.
	auto RegisterInheritedRootParent = [&]() -> URsClass*
	{
		const FString Name = FString(TEXT("ARsScsRootParent")) + FGuid::NewGuid().ToString(EGuidFormats::Digits);
		const FTCHARToUTF8 Utf8Name(*Name);
		FProbe* Probe = new FProbe();
		Probe->Name.Append(Utf8Name.Get(), Utf8Name.Length() + 1);
		Probe->Components.Add({"Anchor", SceneClass});
		FRsScriptPropertyDescriptor Anchor = Root;
		Anchor.Name = "Anchor";
		Probe->Properties.Add(Anchor);
		FRsScriptClassDescriptor& Descriptor = Probe->Descriptor;
		Descriptor.AbiVersion = ScriptAbiVersion;
		Descriptor.Size = sizeof(Descriptor);
		Descriptor.ClassName = Probe->Name.GetData();
		Descriptor.BaseClassPath = "/Script/Engine.Actor";
		Descriptor.FeatureFlags = ScriptClassFeatures::DeclaredInstanceState;
		Descriptor.CreateInstance = [](uint64) {};
		Descriptor.DestroyInstance = [](uint64) {};
		Descriptor.Components = Probe->Components.GetData();
		Descriptor.ComponentCount = Probe->Components.Num();
		Descriptor.Properties = Probe->Properties.GetData();
		Descriptor.PropertyCount = Probe->Properties.Num();
		if (!Host.RegisterScriptClassV2(&Descriptor, Probe, [](void* Owner) { delete static_cast<FProbe*>(Owner); }))
		{
			delete Probe;
			return nullptr;
		}
		return Host.FindScriptClass(FName(*Name));
	};
	URsClass* const InheritedRootParent = RegisterInheritedRootParent();
	if (!TestNotNull(TEXT("The inherited-root script parent is published"), InheritedRootParent))
	{
		return false;
	}
	const FTCHARToUTF8 InheritedRootPath(*InheritedRootParent->GetPathName());
	Reject(TEXT("Explicit root replacing an inherited SCS root"), TEXT("cannot replace an inherited scene root"),
		{{"RootPart", SceneClass}}, {Root}, InheritedRootPath.Get());

	Reject(TEXT("Non-Actor component declaration"), TEXT("default components require an Actor base class"),
		{{"Part", SceneClass}}, {}, "/Script/CoreUObject.Object");
	Reject(TEXT("Case-insensitive duplicate component name"), TEXT("invalid or duplicate component declaration"),
		{{"Part", SceneClass}, {"part", SceneClass}});
	Reject(TEXT("Non-component class"), TEXT("requires a concrete ActorComponent class"),
		{{"Part", "/Script/Engine.Actor"}});
	Reject(TEXT("Missing override target"), TEXT("invalid native component override"),
		{{"MissingPart", SceneClass, EScriptComponentFlags::Override}});
	Reject(TEXT("Incompatible native component class"), TEXT("invalid native component override"),
		{{"StaticMeshComponent", SceneClass, EScriptComponentFlags::Override}}, {}, "/Script/Engine.StaticMeshActor");
	Reject(TEXT("Native override cannot also attach"), TEXT("invalid native component override"),
		{{"StaticMeshComponent", "/Script/Engine.InstancedStaticMeshComponent", EScriptComponentFlags::Override, 0, "RootComponent"}},
		{}, "/Script/Engine.StaticMeshActor");
	Reject(TEXT("Two aliases of the same native subobject"), TEXT("invalid native component override"),
		{{"StaticMeshComponent", "/Script/Engine.StaticMeshComponent", EScriptComponentFlags::Override},
		 {"RootComponent", "/Script/Engine.StaticMeshComponent", EScriptComponentFlags::Override}}, {}, "/Script/Engine.StaticMeshActor");
	Reject(TEXT("User declaration cannot impersonate the fallback"), TEXT("reserved for the SCS fallback root"),
		{{"DefaultSceneRoot", SceneClass}});
	FRsScriptPropertyDescriptor Reserved{};
	Reserved.Name = "DefaultSceneRoot";
	Reserved.Kind = static_cast<uint32>(EScriptTypeKind::Int32);
	Reject(TEXT("Fallback cannot write to a user field"), TEXT("conflicts with the SCS fallback root"),
		{{"Movement", NonSceneClass}}, {Reserved});
	Reject(TEXT("Root property without a default component"), TEXT("has no local component declaration"), {}, {Root});
	Reject(TEXT("Non-scene root"), TEXT("invalid root component"), {{"RootPart", NonSceneClass}}, {NonSceneRoot});
	Reject(TEXT("Explicit root with attachment"), TEXT("invalid root component"),
		{{"RootPart", SceneClass, 0, 0, "OtherPart"}, {"OtherPart", SceneClass}}, {Root});
	Reject(TEXT("Two explicit roots"), TEXT("invalid root component"),
		{{"RootPart", SceneClass}, {"OtherPart", SceneClass}}, {Root, SecondRoot});
	Reject(TEXT("Explicit root replacing a native root"), TEXT("cannot replace an inherited scene root"),
		{{"RootPart", SceneClass}}, {Root}, "/Script/Engine.StaticMeshActor");
	Reject(TEXT("Unknown parent"), TEXT("is missing or not a scene component"),
		{{"Part", SceneClass, 0, 0, "MissingPart"}});
	Reject(TEXT("Non-scene parent"), TEXT("is missing or not a scene component"),
		{{"Part", SceneClass, 0, 0, "Movement"}, {"Movement", NonSceneClass}});
	Reject(TEXT("Self attachment"), TEXT("cannot attach to themselves"), {{"Part", SceneClass, 0, 0, "Part"}});
	Reject(TEXT("Local attachment cycle"), TEXT("is in a local attachment cycle"),
		{{"Part", SceneClass, 0, 0, "OtherPart"}, {"OtherPart", SceneClass, 0, 0, "Part"}});
	Reject(TEXT("Socket without a parent"), TEXT("sockets require a named parent"),
		{{"Part", SceneClass, 0, 0, nullptr, "MissingSocket"}});
	Reject(TEXT("Spring arm does not accept arbitrary socket names"), TEXT("does not exist on parent"),
		{{"Part", SceneClass, 0, 0, "Arm", "NotSpringEndpoint"}, {"Arm", "/Script/Engine.SpringArmComponent"}});
	Reject(TEXT("Socket absent on parent template"), TEXT("does not exist on parent"),
		{{"Part", SceneClass, 0, 0, "OtherPart", "MissingSocket"}, {"OtherPart", SceneClass}});
	return true;
}

#endif // WITH_DEV_AUTOMATION_TESTS && WITH_EDITOR

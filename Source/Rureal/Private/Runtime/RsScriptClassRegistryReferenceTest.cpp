#include "Runtime/RsRuntimeHost.h"

#include "Misc/AutomationTest.h"
#include "Misc/Guid.h"
#include "Rureal.h"

#if WITH_DEV_AUTOMATION_TESTS

IMPLEMENT_SIMPLE_AUTOMATION_TEST(FRsScriptClassRegistryReferenceTest, "Rureal.Runtime.ScriptClassRegistryReferences",
	EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

bool FRsScriptClassRegistryReferenceTest::RunTest(const FString& Parameters)
{
	(void)Parameters;
	using namespace Rureal::Interop;

	FRurealRuntimeHost& Host = FRurealModule::Get().GetRuntimeHost();
	constexpr const ANSICHAR* ActorBase = "/Script/Engine.Actor";

	struct FProbe
	{
		TArray<ANSICHAR> Name;
		TArray<FRsScriptComponentDescriptor> Components;
		TArray<FRsScriptPropertyDescriptor> Properties;
		FRsScriptClassDescriptor Descriptor;
	};

	struct FRegistration
	{
		FRsScriptClassDescriptor* Descriptor = nullptr;
		FString Name;
	};

	// 描述符在排队时保留借用指针；保持探针生命周期直到进程结束。
	static TArray<TUniquePtr<FProbe>> Probes;

	const auto MakeProbe = [&](TArray<FRsScriptComponentDescriptor> Components,
		TArray<FRsScriptPropertyDescriptor> Properties, const ANSICHAR* BasePath)
	{
		const FString Name = FString(TEXT("ARsRegistry")) + FGuid::NewGuid().ToString(EGuidFormats::Digits);
		const FTCHARToUTF8 Utf8Name(*Name);
		FProbe& Probe = *Probes.Add_GetRef(MakeUnique<FProbe>());
		Probe.Name.Append(Utf8Name.Get(), Utf8Name.Length() + 1);
		Probe.Components = MoveTemp(Components);
		Probe.Properties = MoveTemp(Properties);
		FRsScriptClassDescriptor& Descriptor = Probe.Descriptor;
		Descriptor.AbiVersion = ScriptAbiVersion;
		Descriptor.Size = sizeof(Descriptor);
		Descriptor.ClassName = Probe.Name.GetData();
		Descriptor.BaseClassPath = BasePath;
		Descriptor.Components = Probe.Components.GetData();
		Descriptor.ComponentCount = Probe.Components.Num();
		Descriptor.Properties = Probe.Properties.GetData();
		Descriptor.PropertyCount = Probe.Properties.Num();
		return FRegistration{&Descriptor, Name};
	};

	const auto Reject = [&](const TCHAR* Case, const TCHAR* Diagnostic,
		TArray<FRsScriptComponentDescriptor> Components, TArray<FRsScriptPropertyDescriptor> Properties = {},
		const ANSICHAR* BasePath = "/Script/Engine.Actor")
	{
		const FRegistration Registration = MakeProbe(MoveTemp(Components), MoveTemp(Properties), BasePath);
		AddExpectedError(Diagnostic, EAutomationExpectedErrorFlags::Contains, 1);
		TestFalse(Case, Host.RegisterScriptClass(Registration.Descriptor));
		TestNull(*FString::Printf(TEXT("%s: class not registered"), Case),
			Host.FindScriptClass(FName(*Registration.Name)));
	};

	const auto DelegateProperty = [](EScriptTypeKind Kind, const ANSICHAR* TypePath)
	{
		FRsScriptPropertyDescriptor Property;
		Property.Name = "Signal";
		Property.Kind = static_cast<uint32>(Kind);
		Property.TypePath = TypePath;
		return Property;
	};

	const auto ContainerProperty = [](EScriptTypeKind Kind, EScriptTypeKind ElementKind, const ANSICHAR* ElementPath)
	{
		FRsScriptPropertyDescriptor Property;
		Property.Name = "Signals";
		Property.Kind = static_cast<uint32>(Kind);
		if (Kind == EScriptTypeKind::Map)
		{
			Property.KeyKind = static_cast<uint32>(EScriptTypeKind::Name);
			Property.ValueKind = static_cast<uint32>(ElementKind);
			Property.ValueTypePath = ElementPath;
		}
		else
		{
			Property.InnerKind = static_cast<uint32>(ElementKind);
			Property.InnerTypePath = ElementPath;
		}
		return Property;
	};

	// 组件类引用：短类名或 /Package/Path.Package.Object 对象路径。
	Reject(TEXT("Null component class path"), TEXT("invalid component registry reference"),
		{{"Part", nullptr}});
	Reject(TEXT("Empty component class path"), TEXT("invalid component registry reference"),
		{{"Part", ""}});
	Reject(TEXT("None component class path"), TEXT("invalid component registry reference"),
		{{"Part", "None"}});
	Reject(TEXT("Whitespace component class path"), TEXT("invalid component registry reference"),
		{{"Part", "  "}});
	Reject(TEXT("Dotted short component name"), TEXT("invalid component registry reference"),
		{{"Part", "Unknown.Mesh"}});
	Reject(TEXT("Object path without a class name"), TEXT("invalid component registry reference"),
		{{"Part", "/Script/Engine"}});
	Reject(TEXT("Object path with an empty segment"), TEXT("invalid component registry reference"),
		{{"Part", "/Script//Engine.Mesh"}});
	Reject(TEXT("Object path with an empty package"), TEXT("invalid component registry reference"),
		{{"Part", "/Script/.Mesh"}});
	Reject(TEXT("Object path with an empty object name"), TEXT("invalid component registry reference"),
		{{"Part", "/Script/Engine."}});
	Reject(TEXT("Object path with an extra dot"), TEXT("invalid component registry reference"),
		{{"Part", "/Script/Engine.Mesh.Extra"}});
	Reject(TEXT("Object path with a dot before the final segment"), TEXT("invalid component registry reference"),
		{{"Part", "/Script/Mount.Extra/Engine.Mesh"}});

	// 委托签名引用：裸反射名且以 'F' 开头。
	Reject(TEXT("Null delegate reference"), TEXT("invalid delegate registry reference"),
		{}, {DelegateProperty(EScriptTypeKind::Delegate, nullptr)});
	Reject(TEXT("Empty delegate reference"), TEXT("invalid delegate registry reference"),
		{}, {DelegateProperty(EScriptTypeKind::Delegate, "")});
	Reject(TEXT("None delegate reference"), TEXT("invalid delegate registry reference"),
		{}, {DelegateProperty(EScriptTypeKind::Delegate, "None")});
	Reject(TEXT("Whitespace delegate reference"), TEXT("invalid delegate registry reference"),
		{}, {DelegateProperty(EScriptTypeKind::Delegate, "FSignal Extra")});
	Reject(TEXT("Delegate reference is an object path"), TEXT("invalid delegate registry reference"),
		{}, {DelegateProperty(EScriptTypeKind::Delegate, "/Script/Fixture.FSignal")});
	Reject(TEXT("Delegate reference lacks the 'F' prefix"), TEXT("invalid delegate registry reference"),
		{}, {DelegateProperty(EScriptTypeKind::Delegate, "Signal")});
	Reject(TEXT("Delegate reference is only the 'F' prefix"), TEXT("invalid delegate registry reference"),
		{}, {DelegateProperty(EScriptTypeKind::Delegate, "F")});
	Reject(TEXT("Delegate reference contains a dot"), TEXT("invalid delegate registry reference"),
		{}, {DelegateProperty(EScriptTypeKind::Delegate, "F.Signal")});
	Reject(TEXT("Delegate reference contains a slash"), TEXT("invalid delegate registry reference"),
		{}, {DelegateProperty(EScriptTypeKind::Delegate, "FSignal/Extra")});
	Reject(TEXT("Single delegate reference lacks the 'F' prefix"), TEXT("invalid delegate registry reference"),
		{}, {DelegateProperty(EScriptTypeKind::DelegateSingle, "Signal")});

	// 容器平铺字段与递归类型树中的委托槽位使用同一拼写规则。
	Reject(TEXT("Array element delegate reference"), TEXT("invalid delegate registry reference"),
		{}, {ContainerProperty(EScriptTypeKind::Array, EScriptTypeKind::Delegate, "Signal")});
	Reject(TEXT("Map value delegate reference"), TEXT("invalid delegate registry reference"),
		{}, {ContainerProperty(EScriptTypeKind::Map, EScriptTypeKind::Delegate, "Signal")});

	static FRsScriptTypeDescriptor DelegateTree;
	DelegateTree = {};
	DelegateTree.Kind = static_cast<uint32>(EScriptTypeKind::Delegate);
	DelegateTree.TypePath = "Signal";
	static FRsScriptTypeDescriptor ArrayTree;
	ArrayTree = {};
	ArrayTree.Kind = static_cast<uint32>(EScriptTypeKind::Array);
	ArrayTree.Inner = &DelegateTree;

	FRsScriptPropertyDescriptor TreeProperty;
	TreeProperty.Name = "Signals";
	TreeProperty.Kind = static_cast<uint32>(EScriptTypeKind::Array);
	TreeProperty.TypeTree = &ArrayTree;
	Reject(TEXT("Type tree delegate reference"), TEXT("invalid delegate registry reference"),
		{}, {TreeProperty});

	// 拼写合法的引用通过预检，随后仍由编译期解析决定结果。
	{
		const FRegistration Registration = MakeProbe(
			{{"Part", "/Script/Engine.SceneComponent"}}, {}, "/Script/CoreUObject.Object");
		AddExpectedError(TEXT("default components require an Actor base class"), EAutomationExpectedErrorFlags::Contains, 1);
		TestFalse(TEXT("A syntactically valid component class path reaches base-class planning"),
			Host.RegisterScriptClass(Registration.Descriptor));
		TestNull(TEXT("The class rejected during planning is not registered"),
			Host.FindScriptClass(FName(*Registration.Name)));
	}

	{
		const FRegistration Registration = MakeProbe(
			{}, {DelegateProperty(EScriptTypeKind::Delegate, "FUnregisteredSignal")}, ActorBase);
		AddExpectedError(TEXT("delegate signature not found"), EAutomationExpectedErrorFlags::Contains, 1);
		AddExpectedError(TEXT("has an unsupported declared type"), EAutomationExpectedErrorFlags::Contains, 1);
		TestFalse(TEXT("A syntactically valid delegate reference fails only at signature resolution"),
			Host.RegisterScriptClass(Registration.Descriptor));
		TestNull(TEXT("The class with an unresolved delegate signature is not registered"),
			Host.FindScriptClass(FName(*Registration.Name)));
	}

	// Unresolved object/interface references must be rejected instead of widening
	// the declared type to UObject/UInterface.
	{
		FRsScriptPropertyDescriptor ObjectProperty;
		ObjectProperty.Name = "Target";
		ObjectProperty.Kind = static_cast<uint32>(EScriptTypeKind::Object);
		ObjectProperty.TypePath = "/Script/Missing.MissingObject";
		const FRegistration Registration = MakeProbe({}, {ObjectProperty}, ActorBase);
		AddExpectedError(TEXT("object class not found"), EAutomationExpectedErrorFlags::Contains, 1);
		AddExpectedError(TEXT("has an unsupported declared type"), EAutomationExpectedErrorFlags::Contains, 1);
		TestFalse(TEXT("An unresolved object type path is rejected"),
			Host.RegisterScriptClass(Registration.Descriptor));
		TestNull(TEXT("The class with an unresolved object type is not registered"),
			Host.FindScriptClass(FName(*Registration.Name)));
	}
	{
		FRsScriptPropertyDescriptor InterfaceProperty;
		InterfaceProperty.Name = "Target";
		InterfaceProperty.Kind = static_cast<uint32>(EScriptTypeKind::Interface);
		InterfaceProperty.TypePath = "/Script/Missing.MissingInterface";
		const FRegistration Registration = MakeProbe({}, {InterfaceProperty}, ActorBase);
		AddExpectedError(TEXT("interface class not found"), EAutomationExpectedErrorFlags::Contains, 1);
		AddExpectedError(TEXT("has an unsupported declared type"), EAutomationExpectedErrorFlags::Contains, 1);
		TestFalse(TEXT("An unresolved interface type path is rejected"),
			Host.RegisterScriptClass(Registration.Descriptor));
		TestNull(TEXT("The class with an unresolved interface type is not registered"),
			Host.FindScriptClass(FName(*Registration.Name)));
	}

	return true;
}

#endif // WITH_DEV_AUTOMATION_TESTS

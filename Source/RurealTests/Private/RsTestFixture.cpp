#include "RsTestFixture.h"

#include "Rureal.h"
#include "Runtime/RsRuntimeHost.h"
#include "Misc/AutomationTest.h"
#include "Types/RsClass.h"
#include "UObject/Class.h"
#include "UObject/UnrealType.h"

namespace
{
	constexpr TCHAR ModuleName[] = TEXT("rureal_test_fixtures");
	constexpr TCHAR ActorName[] = TEXT("ATestRustActor");
	constexpr TCHAR NativeEventName[] = TEXT("ATestRustNativeEventProbe");
	constexpr TCHAR ComponentOverrideName[] = TEXT("ATestRustComponentOverride");
	constexpr TCHAR InterfaceName[] = TEXT("ITestRustProbe");
	constexpr TCHAR PointStructName[] = TEXT("FTestRustPoint");
	constexpr TCHAR PointAltStructName[] = TEXT("FTestRustPointAlt");
	constexpr TCHAR ColorEnumName[] = TEXT("ETestRustColor");
	constexpr TCHAR EnumPropertyClassName[] = TEXT("UEnumPropertyFixture");

	constexpr const TCHAR* FunctionName(ERsTestProbe Role)
	{
		switch (Role)
		{
		case ERsTestProbe::AddPoints: return TEXT("AddPoints");
		case ERsTestProbe::AddToCounter: return TEXT("AddToCounter");
		case ERsTestProbe::BumpAdjacentWideMapKeys: return TEXT("BumpAdjacentWideMapKeys");
		case ERsTestProbe::BumpI32: return TEXT("BumpI32");
		case ERsTestProbe::BumpU32: return TEXT("BumpU32");
		case ERsTestProbe::CallInterfaceOn: return TEXT("CallInterfaceOn");
		case ERsTestProbe::ClientMessage: return TEXT("ClientMessage");
		case ERsTestProbe::ColorArray: return TEXT("ColorArray");
		case ERsTestProbe::Create: return TEXT("Create");
		case ERsTestProbe::DoubleValue: return TEXT("DoubleValue");
		case ERsTestProbe::EchoColor: return TEXT("EchoColor");
		case ERsTestProbe::EchoLazy: return TEXT("EchoLazy");
		case ERsTestProbe::EchoObject: return TEXT("EchoObject");
		case ERsTestProbe::EchoU32: return TEXT("EchoU32");
		case ERsTestProbe::EchoUnsigned: return TEXT("EchoUnsigned");
		case ERsTestProbe::EchoWeak: return TEXT("EchoWeak");
		case ERsTestProbe::EchoWide: return TEXT("EchoWide");
		case ERsTestProbe::EnumPropertyBodyCalls: return TEXT("EnumPropertyBodyCalls");
		case ERsTestProbe::IdAlive: return TEXT("IdAlive");
		case ERsTestProbe::IsOutMarkerI32: return TEXT("IsOutMarkerI32");
		case ERsTestProbe::K2_DestroyActor: return TEXT("K2_DestroyActor");
		case ERsTestProbe::K2_GetActorLocation: return TEXT("K2_GetActorLocation");
		case ERsTestProbe::K2_GetActorRotation: return TEXT("K2_GetActorRotation");
		case ERsTestProbe::K2_ShouldCreateSubsystem: return TEXT("K2_ShouldCreateSubsystem");
		case ERsTestProbe::Labels: return TEXT("Labels");
		case ERsTestProbe::MapRoundtrip: return TEXT("MapRoundtrip");
		case ERsTestProbe::Numbers: return TEXT("Numbers");
		case ERsTestProbe::OptionalColorRoundtrip: return TEXT("OptionalColorRoundtrip");
		case ERsTestProbe::Ping: return TEXT("Ping");
		case ERsTestProbe::Probe: return TEXT("Probe");
		case ERsTestProbe::ProbeArrayReturnStaging: return TEXT("ProbeArrayReturnStaging");
		case ERsTestProbe::ProbeArrayWriteback: return TEXT("ProbeArrayWriteback");
		case ERsTestProbe::ProbeContainerOutputStaging: return TEXT("ProbeContainerOutputStaging");
		case ERsTestProbe::ProbeContainerReferenceRead: return TEXT("ProbeContainerReferenceRead");
		case ERsTestProbe::ProbeEnumMapKey: return TEXT("ProbeEnumMapKey");
		case ERsTestProbe::ProbeEnumMapValue: return TEXT("ProbeEnumMapValue");
		case ERsTestProbe::ProbeEnumSetElement: return TEXT("ProbeEnumSetElement");
		case ERsTestProbe::ProbeGeneratedArraySetDelegate: return TEXT("ProbeGeneratedArraySetDelegate");
		case ERsTestProbe::ProbeGeneratedEnumGetters: return TEXT("ProbeGeneratedEnumGetters");
		case ERsTestProbe::ProbeGeneratedMapDelegate: return TEXT("ProbeGeneratedMapDelegate");
		case ERsTestProbe::ProbeGeneratedMirrorReplacement: return TEXT("ProbeGeneratedMirrorReplacement");
		case ERsTestProbe::ProbeGeneratedReferenceDelegate: return TEXT("ProbeGeneratedReferenceDelegate");
		case ERsTestProbe::ProbeGeneratedReferenceDirectionDelegate: return TEXT("ProbeGeneratedReferenceDirectionDelegate");
		case ERsTestProbe::ProbeMapPropertyWriteback: return TEXT("ProbeMapPropertyWriteback");
		case ERsTestProbe::ProbeMapReturnStaging: return TEXT("ProbeMapReturnStaging");
		case ERsTestProbe::ProbeOptionalTextAndArray: return TEXT("ProbeOptionalTextAndArray");
		case ERsTestProbe::ProbeSetPropertyWriteback: return TEXT("ProbeSetPropertyWriteback");
		case ERsTestProbe::ProbeStringMapWriteback: return TEXT("ProbeStringMapWriteback");
		case ERsTestProbe::ProbeStringSetWriteback: return TEXT("ProbeStringSetWriteback");
		case ERsTestProbe::ProbeStructPropertyWriteback: return TEXT("ProbeStructPropertyWriteback");
		case ERsTestProbe::ProbeTextRoundtrip: return TEXT("ProbeTextRoundtrip");
		case ERsTestProbe::ProbeUnsignedMapWriteback: return TEXT("ProbeUnsignedMapWriteback");
		case ERsTestProbe::ProbeValue: return TEXT("ProbeValue");
		case ERsTestProbe::ProbeWideSetReturn: return TEXT("ProbeWideSetReturn");
		case ERsTestProbe::ReadCounter32: return TEXT("ReadCounter32");
		case ERsTestProbe::ReadEnumProperties: return TEXT("ReadEnumProperties");
		case ERsTestProbe::ReadPointRow: return TEXT("ReadPointRow");
		case ERsTestProbe::ReadWide: return TEXT("ReadWide");
		case ERsTestProbe::ReadWideUnsigned: return TEXT("ReadWideUnsigned");
		case ERsTestProbe::ReceiveBeginPlay: return TEXT("ReceiveBeginPlay");
		case ERsTestProbe::ReceiveTick: return TEXT("ReceiveTick");
		case ERsTestProbe::RurealK2ConstRefReverse: return TEXT("RurealK2ConstRefReverse");
		case ERsTestProbe::RurealK2Directions: return TEXT("RurealK2Directions");
		case ERsTestProbe::RurealK2Event: return TEXT("RurealK2Event");
		case ERsTestProbe::RurealK2Instance: return TEXT("RurealK2Instance");
		case ERsTestProbe::RurealK2Literal: return TEXT("RurealK2Literal");
		case ERsTestProbe::RurealK2ReferenceDirection: return TEXT("RurealK2ReferenceDirection");
		case ERsTestProbe::RurealK2Static: return TEXT("RurealK2Static");
		case ERsTestProbe::ServerRestartPlayer: return TEXT("ServerRestartPlayer");
		case ERsTestProbe::StaticMetadataProbe: return TEXT("StaticMetadataProbe");
		case ERsTestProbe::SumPoint: return TEXT("SumPoint");
		case ERsTestProbe::SumWide: return TEXT("SumWide");
		case ERsTestProbe::Tags: return TEXT("Tags");
		case ERsTestProbe::TranslatePoint: return TEXT("TranslatePoint");
		case ERsTestProbe::WeakAlive: return TEXT("WeakAlive");
		case ERsTestProbe::WriteOutI32: return TEXT("WriteOutI32");
		case ERsTestProbe::WriteOutU32: return TEXT("WriteOutU32");
		default: return TEXT("");
		}
	}

	FString MissingFixtureSummary()
	{
		FRurealRuntimeHost& Host = FRurealModule::Get().GetRuntimeHost();
		TArray<FString> Missing;
		if (FindTestFixtureActor(Host) == nullptr) { Missing.Add(ActorName); }
		if (FindTestFixtureNativeEvent(Host) == nullptr) { Missing.Add(NativeEventName); }
		if (FindTestFixtureComponentOverride(Host) == nullptr) { Missing.Add(ComponentOverrideName); }
		if (FindTestFixtureInterface(Host) == nullptr) { Missing.Add(InterfaceName); }
		if (FindTestFixturePointStruct(Host) == nullptr) { Missing.Add(PointStructName); }
		if (FindTestFixturePointAltStruct(Host) == nullptr) { Missing.Add(PointAltStructName); }
		if (FindTestFixtureColorEnum(Host) == nullptr) { Missing.Add(ColorEnumName); }
		if (FindTestFixtureEnumProperty(Host) == nullptr) { Missing.Add(EnumPropertyClassName); }
		return FString::Join(Missing, TEXT(", "));
	}

	FString FixtureActionHint()
	{
		return FString::Printf(
			TEXT("Test fixture module '%s' is incomplete (missing: %s). Build and stage fixtures with: "),
			ModuleName, *MissingFixtureSummary())
			+ TEXT("pwsh -NoProfile -File Build/Scripts/Test-RurealAutomation.ps1 -Filter Rureal");
	}
}

const TCHAR* TestFixtureModuleName() { return ModuleName; }
const TCHAR* TestFixtureActorName() { return ActorName; }
const TCHAR* TestFixtureNativeEventName() { return NativeEventName; }
const TCHAR* TestFixtureComponentOverrideName() { return ComponentOverrideName; }
const TCHAR* TestFixtureInterfaceName() { return InterfaceName; }
const TCHAR* TestFixturePointStructName() { return PointStructName; }
const TCHAR* TestFixturePointAltStructName() { return PointAltStructName; }
const TCHAR* TestFixtureColorEnumName() { return ColorEnumName; }
const TCHAR* TestFixtureEnumPropertyClassName() { return EnumPropertyClassName; }
const TCHAR* TestFixtureFunctionName(ERsTestProbe Role) { return FunctionName(Role); }

UFunction* FRsTestFixture::Function(ERsTestProbe Role) const
{
	return Actor != nullptr ? Actor->FindFunctionByName(TestFixtureFunctionName(Role)) : nullptr;
}

URsClass* FindTestFixtureActor(FRurealRuntimeHost& Host) { return Host.FindScriptClass(FName(ActorName)); }
URsClass* FindTestFixtureNativeEvent(FRurealRuntimeHost& Host) { return Host.FindScriptClass(FName(NativeEventName)); }
URsClass* FindTestFixtureComponentOverride(FRurealRuntimeHost& Host) { return Host.FindScriptClass(FName(ComponentOverrideName)); }
UClass* FindTestFixtureInterface(FRurealRuntimeHost& Host) { return Host.FindScriptInterface(FName(InterfaceName)); }
UScriptStruct* FindTestFixturePointStruct(FRurealRuntimeHost& Host) { return Host.FindScriptStruct(FName(PointStructName)); }
UScriptStruct* FindTestFixturePointAltStruct(FRurealRuntimeHost& Host) { return Host.FindScriptStruct(FName(PointAltStructName)); }
UEnum* FindTestFixtureColorEnum(FRurealRuntimeHost& Host) { return Host.FindScriptEnum(FName(ColorEnumName)); }
URsClass* FindTestFixtureEnumProperty(FRurealRuntimeHost& Host) { return Host.FindScriptClass(FName(EnumPropertyClassName)); }

URsClass* RequireTestFixtureActor(FAutomationTestBase& Test, FRurealRuntimeHost& Host)
{
	URsClass* Actor = FindTestFixtureActor(Host);
	if (Actor == nullptr)
	{
		Test.AddError(FixtureActionHint());
	}
	return Actor;
}

bool FRsTestFixture::Resolve(FAutomationTestBase& Test, FRurealRuntimeHost& Host)
{
	Actor = FindTestFixtureActor(Host);
	NativeEvent = FindTestFixtureNativeEvent(Host);
	ComponentOverride = FindTestFixtureComponentOverride(Host);
	Interface = FindTestFixtureInterface(Host);
	PointStruct = FindTestFixturePointStruct(Host);
	PointAltStruct = FindTestFixturePointAltStruct(Host);
	ColorEnum = FindTestFixtureColorEnum(Host);
	EnumProperty = FindTestFixtureEnumProperty(Host);
	const bool bComplete = Actor && NativeEvent && ComponentOverride && Interface
		&& PointStruct && PointAltStruct && ColorEnum && EnumProperty;
	if (!bComplete)
	{
		Test.AddError(FixtureActionHint());
	}
	return bComplete;
}

bool ResolveTestFixtures(FAutomationTestBase& Test, FRurealRuntimeHost& Host, FRsTestFixture& Out)
{
	return Out.Resolve(Test, Host);
}

bool RequireTestFixtures(FAutomationTestBase& Test, FRsTestFixture& Out)
{
	return Out.Resolve(Test, FRurealModule::Get().GetRuntimeHost());
}

#pragma once

#include "CoreMinimal.h"

class FAutomationTestBase;
class FRurealRuntimeHost;
class UClass;
class UEnum;
class UFunction;
class UScriptStruct;
class URsClass;

/** Identifies a script function requested from the versioned test fixture. */
enum class ERsTestProbe : uint8
{
	AddPoints,
	AddToCounter,
	BumpAdjacentWideMapKeys,
	BumpI32,
	BumpU32,
	CallInterfaceOn,
	ClientMessage,
	ColorArray,
	Create,
	DoubleValue,
	EchoColor,
	EchoLazy,
	EchoObject,
	EchoU32,
	EchoUnsigned,
	EchoWeak,
	EchoWide,
	EnumPropertyBodyCalls,
	IdAlive,
	IsOutMarkerI32,
	K2_DestroyActor,
	K2_GetActorLocation,
	K2_GetActorRotation,
	K2_ShouldCreateSubsystem,
	Labels,
	MapRoundtrip,
	Numbers,
	OptionalColorRoundtrip,
	Ping,
	Probe,
	ProbeArrayReturnStaging,
	ProbeArrayWriteback,
	ProbeContainerOutputStaging,
	ProbeContainerReferenceRead,
	ProbeEnumMapKey,
	ProbeEnumMapValue,
	ProbeEnumSetElement,
	ProbeGeneratedArraySetDelegate,
	ProbeGeneratedEnumGetters,
	ProbeGeneratedMapDelegate,
	ProbeGeneratedMirrorReplacement,
	ProbeGeneratedReferenceDelegate,
	ProbeGeneratedReferenceDirectionDelegate,
	ProbeMapPropertyWriteback,
	ProbeMapReturnStaging,
	ProbeOptionalTextAndArray,
	ProbeSetPropertyWriteback,
	ProbeStringMapWriteback,
	ProbeStringSetWriteback,
	ProbeStructPropertyWriteback,
	ProbeTextRoundtrip,
	ProbeUnsignedMapWriteback,
	ProbeValue,
	ProbeWideSetReturn,
	ReadCounter32,
	ReadEnumProperties,
	ReadPointRow,
	ReadWide,
	ReadWideUnsigned,
	ReceiveBeginPlay,
	ReceiveTick,
	RurealK2ConstRefReverse,
	RurealK2Directions,
	RurealK2Event,
	RurealK2Instance,
	RurealK2Literal,
	RurealK2ReferenceDirection,
	RurealK2Static,
	ServerRestartPlayer,
	StaticMetadataProbe,
	SumPoint,
	SumWide,
	Tags,
	TranslatePoint,
	WeakAlive,
	WriteOutI32,
	WriteOutU32,
};

/** Test-owned fixture identity; concrete names live only in this module and Tests/Fixtures. */
struct FRsTestFixture
{
	URsClass* Actor = nullptr;
	URsClass* NativeEvent = nullptr;
	URsClass* ComponentOverride = nullptr;
	UClass* Interface = nullptr;
	UScriptStruct* PointStruct = nullptr;
	UScriptStruct* PointAltStruct = nullptr;
	UEnum* ColorEnum = nullptr;
	URsClass* EnumProperty = nullptr;

	UFunction* Function(ERsTestProbe Role) const;
	bool Resolve(FAutomationTestBase& Test, FRurealRuntimeHost& Host);
};

const TCHAR* TestFixtureModuleName();
const TCHAR* TestFixtureActorName();
const TCHAR* TestFixtureNativeEventName();
const TCHAR* TestFixtureComponentOverrideName();
const TCHAR* TestFixtureInterfaceName();
const TCHAR* TestFixturePointStructName();
const TCHAR* TestFixturePointAltStructName();
const TCHAR* TestFixtureColorEnumName();
const TCHAR* TestFixtureFunctionName(ERsTestProbe Role);
const TCHAR* TestFixtureEnumPropertyClassName();

URsClass* FindTestFixtureActor(FRurealRuntimeHost& Host);
URsClass* RequireTestFixtureActor(FAutomationTestBase& Test, FRurealRuntimeHost& Host);
URsClass* FindTestFixtureNativeEvent(FRurealRuntimeHost& Host);
URsClass* FindTestFixtureComponentOverride(FRurealRuntimeHost& Host);
UClass* FindTestFixtureInterface(FRurealRuntimeHost& Host);
UScriptStruct* FindTestFixturePointStruct(FRurealRuntimeHost& Host);
UScriptStruct* FindTestFixturePointAltStruct(FRurealRuntimeHost& Host);
UEnum* FindTestFixtureColorEnum(FRurealRuntimeHost& Host);
URsClass* FindTestFixtureEnumProperty(FRurealRuntimeHost& Host);

bool ResolveTestFixtures(FAutomationTestBase& Test, FRurealRuntimeHost& Host, FRsTestFixture& Out);
bool RequireTestFixtures(FAutomationTestBase& Test, FRsTestFixture& Out);

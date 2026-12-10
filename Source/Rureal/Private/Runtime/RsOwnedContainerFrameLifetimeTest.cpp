#include "Misc/AutomationTest.h"

#if WITH_DEV_AUTOMATION_TESTS && WITH_EDITOR

#include "Binds/RsScriptAccess.h"
#include "Interop/RsInterop.h"
#include "RsKeyedBinding.h"
#include "UObject/Class.h"
#include "UObject/GarbageCollection.h"
#include "UObject/Package.h"
#include "UObject/StrongObjectPtr.h"
#include "UObject/UnrealType.h"

namespace
{
	template <typename TFunction>
	TFunction FindOwnedContainerFrameBinding(const ANSICHAR* Key)
	{
		return reinterpret_cast<TFunction>(FRsBindsRegistry::GetBoundFunction(
			"Bind_UReflection", Key, GetRurealFunctionSize(static_cast<TFunction>(nullptr))));
	}
}

IMPLEMENT_SIMPLE_AUTOMATION_TEST(FRsOwnedContainerFrameLifetimeTest, "Rureal.Interop.OwnedContainerFrameLifetime",
	EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

bool FRsOwnedContainerFrameLifetimeTest::RunTest(const FString& Parameters)
{
	(void)Parameters;
	using FDescribe = int32 (RUREAL_KEYED_CC *)(const void*, const ANSICHAR* const*, int32, int32*);
	using FCreate = void* (RUREAL_KEYED_CC *)(const void*, int32, int32, uint64*);
	using FRelease = void (RUREAL_KEYED_CC *)(uint64);
	using FLive = int32 (RUREAL_KEYED_CC *)(uint64, const void*, const void*);
	using FMatch = int32 (RUREAL_KEYED_CC *)(uint64, const void*, int32, int32, int32, int32);
	const auto Describe = FindOwnedContainerFrameBinding<FDescribe>("DescribeCallFrameV1_i32_ptr_utf8ptrarray_i32_i32ptr_c64");
	const auto Create = FindOwnedContainerFrameBinding<FCreate>("CreateOwnedCallFrameV1_ptr_ptr_i32_i32_u64ptr_c64");
	const auto Release = FindOwnedContainerFrameBinding<FRelease>("ReleaseOwnedCallFrameV1_void_u64_c64");
	const auto Live = FindOwnedContainerFrameBinding<FLive>("OwnedCallFrameLiveV1_i32_u64_ptr_ptr_c64");
	const auto Match = FindOwnedContainerFrameBinding<FMatch>("OwnedCallFrameContainerMatchV1_i32_u64_ptr_i32_i32_i32_i32_c64");
	if (!TestTrue(TEXT("The owned frame and container matcher bindings are registered"),
		Describe != nullptr && Create != nullptr && Release != nullptr && Live != nullptr && Match != nullptr))
	{
		return false;
	}

	TStrongObjectPtr<UFunction> Function(NewObject<UFunction>(GetTransientPackage()));
	auto* Values = new FArrayProperty(Function.Get(), TEXT("Values"));
	Values->AddCppProperty(new FIntProperty(Values, NAME_None));
	Values->SetPropertyFlags(CPF_Parm);
	Function->AddCppProperty(Values);
	Function->StaticLink(true);

	const ANSICHAR* Names[] = {"Values"};
	int32 Layout[4] = {};
	if (!TestEqual(TEXT("Describe the array parameter"), Describe(Function.Get(), Names, UE_ARRAY_COUNT(Names), Layout), 0))
	{
		return false;
	}

	using Rureal::Interop::EScriptTypeKind;
	const auto MatchArray = [Match](uint64 Id, const void* Params)
	{
		return Match(Id, Params, 0, static_cast<int32>(EScriptTypeKind::Array), static_cast<int32>(EScriptTypeKind::Int32), 0);
	};
	const uint64 Generation = Rureal::Script::GetReflectionGeneration();
	uint64 OldId = 0;
	const void* OldParams = Create(Function.Get(), Layout[0], Layout[1], &OldId);
	if (!TestNotNull(TEXT("Create the original owned array frame"), OldParams))
	{
		return false;
	}
	TestEqual(TEXT("The live array slot matches"), MatchArray(OldId, OldParams), 1);
	Release(OldId);
	TestEqual(TEXT("Releasing a frame does not change the reflection generation"),
		Rureal::Script::GetReflectionGeneration(), Generation);
	// Pass the old address only as an identity token to the checked matcher, never to a legacy reader.
	TestEqual(TEXT("The released frame no longer matches"), MatchArray(OldId, OldParams), 0);

	uint64 NewId = 0;
	const void* NewParams = Create(Function.Get(), Layout[0], Layout[1], &NewId);
	if (!TestNotNull(TEXT("Create a replacement array frame"), NewParams))
	{
		return false;
	}
	TestTrue(TEXT("The replacement frame gets a new ID"), NewId != OldId);
	TestEqual(TEXT("The replacement frame matches"), MatchArray(NewId, NewParams), 1);
	TestEqual(TEXT("The old ID cannot match the replacement slot"), MatchArray(OldId, NewParams), 0);
	TestEqual(TEXT("The replacement frame is live before GC"), Live(NewId, NewParams, Function.Get()), 1);

	const uint64 BeforeGc = Rureal::Script::GetReflectionGeneration();
	// Keep the function alive so GC retirement cannot be mistaken for a stale function.
	CollectGarbage(GARBAGE_COLLECTION_KEEPFLAGS, true);
	TestTrue(TEXT("GC advances the reflection generation"), Rureal::Script::GetReflectionGeneration() != BeforeGc);
	// The live query looks up the ID before comparing addresses. Never pass the retired address.
	constexpr int32 UnknownId = -5; // forward_frame_abi.inl
	TestEqual(TEXT("GC removes the idle frame ID"), Live(NewId, nullptr, Function.Get()), UnknownId);
	Release(NewId);

	if (!TestEqual(TEXT("Describe the array parameter after GC"), Describe(Function.Get(), Names, UE_ARRAY_COUNT(Names), Layout), 0))
	{
		return false;
	}
	uint64 PostGcId = 0;
	const void* PostGcParams = Create(Function.Get(), Layout[0], Layout[1], &PostGcId);
	if (!TestNotNull(TEXT("Create an owned array frame after GC"), PostGcParams))
	{
		return false;
	}
	TestTrue(TEXT("GC does not recycle the retired frame ID"), PostGcId != NewId);
	TestEqual(TEXT("The post-GC frame is live"), Live(PostGcId, PostGcParams, Function.Get()), 1);
	TestEqual(TEXT("The post-GC array slot matches"), MatchArray(PostGcId, PostGcParams), 1);
	TestEqual(TEXT("The GC-retired ID cannot match the post-GC slot"), MatchArray(NewId, PostGcParams), 0);
	Release(PostGcId);
	return true;
}

#endif

#include "Misc/AutomationTest.h"

#if WITH_DEV_AUTOMATION_TESTS

#include "Engine/Engine.h"
#include "Engine/World.h"
#include "RsKeyedBinding.h"
#include "TimerManager.h"

namespace RurealMultiPieWorldIsolationTest
{

namespace
{
	using FGetCurrentWorld = UObject* (RUREAL_KEYED_CC*)();
	using FSetWorldTimer = uint64 (RUREAL_KEYED_CC*)(UObject*, Rureal::KeyedAbi::PayloadCallback,
		Rureal::KeyedAbi::PayloadCallback, void*, float, bool);
	using FClearWorldTimer = bool (RUREAL_KEYED_CC*)(UObject*, uint64);

	template <typename T>
	T ResolveBinding(const ANSICHAR* Binder, const ANSICHAR* Key)
	{
		return reinterpret_cast<T>(FRsBindsRegistry::GetBoundFunction(Binder, Key,
			GetRurealFunctionSize(static_cast<T>(nullptr))));
	}

	struct FMultiPieTimerProbe
	{
		static void OnTimer(void* Payload) { ++static_cast<FMultiPieTimerProbe*>(Payload)->Calls; }
		static void OnDestroy(void* Payload) { ++static_cast<FMultiPieTimerProbe*>(Payload)->Destructions; }

		int32 Calls = 0;
		int32 Destructions = 0;
	};

	class FMultiPieWorldFixture final
	{
	public:
		~FMultiPieWorldFixture()
		{
			CleanUp();
		}

		bool Create(FAutomationTestBase& Test)
		{
			if (!Test.TestNotNull(TEXT("The engine is available for PIE world contexts"), GEngine))
			{
				return false;
			}

			First = CreateWorld(Test, EWorldType::PIE, TEXT("first PIE world"), bFirstContext);
			if (First == nullptr)
			{
				return false;
			}

			Second = CreateWorld(Test, EWorldType::PIE, TEXT("second PIE world"), bSecondContext);
			if (Second == nullptr)
			{
				return false;
			}

			Editor = CreateWorld(Test, EWorldType::Editor, TEXT("editor world"), bEditorContext);
			return Editor != nullptr;
		}

		void DestroyFirst()
		{
			DestroyWorld(First, bFirstContext);
		}

		void DestroySecond()
		{
			DestroyWorld(Second, bSecondContext);
		}

		UWorld* First = nullptr;
		UWorld* Second = nullptr;
		UWorld* Editor = nullptr;
		FMultiPieTimerProbe FirstProbe;
		FMultiPieTimerProbe SecondProbe;

	private:
		UWorld* CreateWorld(FAutomationTestBase& Test, EWorldType::Type Type, const TCHAR* Label, bool& bHasContext)
		{
			UWorld* World = UWorld::CreateWorld(Type, false);
			if (!Test.TestNotNull(FString::Printf(TEXT("The %s was created"), Label), World))
			{
				return nullptr;
			}

			GEngine->CreateNewWorldContext(Type).SetCurrentWorld(World);
			bHasContext = true;
			return World;
		}

		static void DestroyWorld(UWorld*& World, bool& bHasContext)
		{
			if (World == nullptr)
			{
				return;
			}

			World->DestroyWorld(false);
			if (bHasContext)
			{
				GEngine->DestroyWorldContext(World);
				bHasContext = false;
			}
			World = nullptr;
		}

		void CleanUp()
		{
			DestroyWorld(First, bFirstContext);
			DestroyWorld(Second, bSecondContext);
			DestroyWorld(Editor, bEditorContext);
		}

		bool bFirstContext = false;
		bool bSecondContext = false;
		bool bEditorContext = false;
	};

	bool HasGameOrPieWorld()
	{
		if (GEngine == nullptr)
		{
			return false;
		}

		for (const FWorldContext& Context : GEngine->GetWorldContexts())
		{
			if (Context.World() != nullptr
				&& (Context.WorldType == EWorldType::Game || Context.WorldType == EWorldType::PIE))
			{
				return true;
			}
		}

		return false;
	}
}

IMPLEMENT_SIMPLE_AUTOMATION_TEST(FRsMultiPieWorldIsolationTest, "Rureal.Runtime.MultiPIEWorldIsolation",
	EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

bool FRsMultiPieWorldIsolationTest::RunTest(const FString& Parameters)
{
	(void)Parameters;

	// The fixture adds PIE contexts, so an existing game or PIE session would make
	// the implicit-world assertions ambiguous for reasons outside this test.
	if (!TestFalse(TEXT("No game or PIE world exists before the fixture starts"), HasGameOrPieWorld()))
	{
		return false;
	}

	const FGetCurrentWorld GetCurrentWorld = ResolveBinding<FGetCurrentWorld>(
		"Bind_URurealWorldLifecycle", "Bind_URurealWorldLifecycle_GetCurrentWorld_v1_object_c64");
	const FSetWorldTimer SetTimer = ResolveBinding<FSetWorldTimer>("Bind_UReflection",
		"Bind_UReflection_SetWorldTimer_v1_u64_object_payloadcallback_payloadcallback_ptr_f32_bool_c64");
	const FClearWorldTimer ClearTimer = ResolveBinding<FClearWorldTimer>("Bind_UReflection",
		"Bind_UReflection_ClearWorldTimer_v1_bool_object_u64_c64");
	if (!TestTrue(TEXT("The world selection and timer bindings are registered"),
		GetCurrentWorld != nullptr && SetTimer != nullptr && ClearTimer != nullptr))
	{
		return false;
	}

	FMultiPieWorldFixture Fixture;
	if (!Fixture.Create(*this))
	{
		return false;
	}

	// An editor world is ignored, but two live PIE worlds are ambiguous. Rust async
	// loads fall back to same-thread synchronous loading instead of picking one.
	TestTrue(TEXT("Two PIE worlds prevent implicit async world selection"), GetCurrentWorld() == nullptr);

	const uint64 FirstId = SetTimer(Fixture.First, FMultiPieTimerProbe::OnTimer,
		FMultiPieTimerProbe::OnDestroy, &Fixture.FirstProbe, 1.0f, true);
	const uint64 SecondId = SetTimer(Fixture.Second, FMultiPieTimerProbe::OnTimer,
		FMultiPieTimerProbe::OnDestroy, &Fixture.SecondProbe, 1.0f, true);
	if (!TestTrue(TEXT("Both PIE worlds registered a timer"), FirstId != 0 && SecondId != 0))
	{
		return false;
	}

	TestFalse(TEXT("The second PIE world cannot clear the first PIE world's timer"),
		ClearTimer(Fixture.Second, FirstId));
	TestEqual(TEXT("The first PIE world's payload stays alive before teardown"),
		Fixture.FirstProbe.Destructions, 0);
	TestEqual(TEXT("The second PIE world's payload stays alive before teardown"),
		Fixture.SecondProbe.Destructions, 0);

	Fixture.DestroyFirst();
	TestEqual(TEXT("Destroying the first PIE world released only its timer payload"),
		Fixture.FirstProbe.Destructions, 1);
	TestEqual(TEXT("The first PIE world's timer never fired"), Fixture.FirstProbe.Calls, 0);
	TestEqual(TEXT("The second PIE world's payload survived the first teardown"),
		Fixture.SecondProbe.Destructions, 0);
	TestTrue(TEXT("The remaining PIE world becomes the implicit world"),
		GetCurrentWorld() == Fixture.Second);

	// The surviving world keeps its registered payload across the first teardown.
	TestEqual(TEXT("The surviving PIE world's timer payload stays alive"),
		Fixture.SecondProbe.Destructions, 0);
	TestEqual(TEXT("The looping timer retained its payload after firing"),
		Fixture.SecondProbe.Destructions, 0);

	Fixture.DestroySecond();
	TestEqual(TEXT("Destroying the second PIE world released its timer payload once"),
		Fixture.SecondProbe.Destructions, 1);
	TestEqual(TEXT("The first PIE world's payload was not released again"),
		Fixture.FirstProbe.Destructions, 1);
	TestTrue(TEXT("An editor world alone does not become the implicit world"), GetCurrentWorld() == nullptr);
	return true;
}

} // namespace RurealMultiPieWorldIsolationTest
#endif // WITH_DEV_AUTOMATION_TESTS

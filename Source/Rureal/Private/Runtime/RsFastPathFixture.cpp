#include "Interop/RsInterop.h"

#include "Binds/RsScriptAccess.h"
#include "RsKeyedBinding.h"
#include "Rureal.h"
#include "Runtime/RsObjectId.h"

#include "Components/SceneComponent.h"
#include "Engine/World.h"
#include "GameFramework/Actor.h"
#include "GameFramework/DefaultPawn.h"
#include "GameFramework/PawnMovementComponent.h"
#include "Misc/EngineVersion.h"
#include "Misc/ScopeExit.h"
#include "UObject/GarbageCollection.h"
#include "UObject/UObjectGlobals.h"

#if WITH_DEV_AUTOMATION_TESTS
#include "Async/Async.h"
#include "Misc/AutomationTest.h"

namespace Bind_URurealFastPath
{
	bool RejectsMismatchedActorReturn(uint64 Id, uint64 Generation);
}
#endif

namespace Rureal::FastPathFixture
{
	using namespace ::Rureal::KeyedAbi;

	// 独立固定旧 DLL 的请求，不能从当前清单推导，否则键改名会让两端一起漂移。
	using FAbi6Reader = bool (RUREAL_KEYED_CC *)(void*, double*, double*, double*);
	static_assert(GetRurealFunctionSize(static_cast<FAbi6Reader>(nullptr)) == 32);

	FAbi6Reader ResolveAbi6(const ANSICHAR* Key)
	{
		return reinterpret_cast<FAbi6Reader>(FRsBindsRegistry::GetBoundFunction("Bind_URurealFastPath", Key, 32));
	}

	/** 夹具也通过实际注册表按完整 c64 键和参数字节数取入口，不直接调用内部实现。 */
	struct FBindings
	{
#pragma push_macro("RUREAL_KEYED_BINDING")
#undef RUREAL_KEYED_BINDING
#define RUREAL_KEYED_BINDING(Binder, Name, Key, Result, ...) \
		using F##Name = ::Rureal::KeyedAbi::Result (RUREAL_KEYED_CC *)(__VA_ARGS__); \
		F##Name Name = reinterpret_cast<F##Name>(FRsBindsRegistry::GetBoundFunction( \
			#Binder, Key, GetRurealFunctionSize(static_cast<F##Name>(nullptr))));
#include "../../../../Rust/crates/rureal-core/keyed_bindings_ururealfastpath.inl"
#pragma pop_macro("RUREAL_KEYED_BINDING")

		FAbi6Reader V1Location = ResolveAbi6("Bind_URurealFastPath_GetActorLocation_v1_bool_ptr_f64out_f64out_f64out_c64");
		FAbi6Reader V1Rotation = ResolveAbi6("Bind_URurealFastPath_GetActorRotation_v1_bool_ptr_f64out_f64out_f64out_c64");
		FAbi6Reader V1Scale = ResolveAbi6("Bind_URurealFastPath_GetActorScale3D_v1_bool_ptr_f64out_f64out_f64out_c64");
		FAbi6Reader V1Velocity = ResolveAbi6("Bind_URurealFastPath_GetVelocity_v1_bool_ptr_f64out_f64out_f64out_c64");
	};

	bool CheckAbi6(FAbi6Reader Reader, void* Address, const FVector* Expected = nullptr)
	{
		if (Reader == nullptr)
		{
			return false;
		}
		const FVector Sentinel(777.125, -849.25, 953.5);
		FVector Actual = Sentinel;
		const bool bRead = Reader(Address, &Actual.X, &Actual.Y, &Actual.Z);
		return Expected != nullptr ? bRead && Actual.Equals(*Expected, 1.e-6) : !bRead && Actual == Sentinel;
	}

	using FReader = FBindings::FGetActorLocation;

	/** 只有成功才允许改写任何输出；失败不能用零值冒充读到了世界原点。 */
	bool Check(FReader Reader, uint64 Id, uint64 Generation, int32 Status, const FVector& Expected = FVector::ZeroVector)
	{
		const FVector Sentinel(777.125, -849.25, 953.5);
		FVector Actual = Sentinel;
		return Reader != nullptr && Reader(Id, Generation, &Actual.X, &Actual.Y, &Actual.Z) == Status
			&& (Status == 1 ? Actual.Equals(Expected, 1.e-6) : Actual == Sentinel);
	}

	/** 同一个真实实例、同一组非默认分量；每次读取同时断言值与计数增量。 */
	bool CheckValues(const FBindings& Api, AActor* Actor, USceneComponent* Root, uint64 Id, uint64 Generation, double Factor)
	{
		const FVector Position(123.125 * Factor, -58.75, 91.5);
		const FRotator Rotation(13.25, -36.5 * Factor, 72.75);
		const FVector Scale(1.125, 2.5 * Factor, 3.75);
		const FVector Velocity(-17.5, 62.25, 49.875 * Factor);
		Root->SetWorldTransform(FTransform(Rotation, Position, Scale));
		Root->ComponentVelocity = Velocity;

		struct FCase
		{
			const TCHAR* Name;
			FReader Direct;
			FReader Reflected;
			FAbi6Reader Legacy;
			FVector Expected;
		};
		const FCase Cases[] = {
			{TEXT("Location"), Api.GetActorLocation, Api.ReflectActorLocation, Api.V1Location, Position},
			{TEXT("Rotation"), Api.GetActorRotation, Api.ReflectActorRotation, Api.V1Rotation,
				FVector(Rotation.Pitch, Rotation.Yaw, Rotation.Roll)},
			{TEXT("Scale3D"), Api.GetActorScale3D, Api.ReflectActorScale3D, Api.V1Scale, Scale},
			{TEXT("Velocity"), Api.GetVelocity, Api.ReflectVelocity, Api.V1Velocity, Velocity},
		};
		// 独立固定普通 AActor 的版本预期，避免将意外的直绑未命中当成正常回退。
		const FEngineVersion& Version = FEngineVersion::Current();
		const bool bExpectDirectHit = Version.GetMajor() == 5 && Version.GetMinor() == 8;
		for (const FCase& Case : Cases)
		{
			// v1 在不适用时必须尝试直绑一次，再通过反射返回正确值。
			const uint64 BeforeLegacyHits = Interop::GetFastPathHits();
			const uint64 BeforeLegacyAttempts = Interop::GetFastPathAttempts();
			if (!CheckAbi6(Case.Legacy, Actor, &Case.Expected)
				|| Interop::GetFastPathHits() - BeforeLegacyHits != (bExpectDirectHit ? 1 : 0)
				|| Interop::GetFastPathAttempts() - BeforeLegacyAttempts != 1)
			{
				UE_LOG(LogRureal, Error, TEXT("Fast path fixture: ABI 6 v1 %s value or route mismatch."), Case.Name);
				return false;
			}
			for (bool bDirect : {false, true})
			{
				const uint64 BeforeHits = Interop::GetFastPathHits();
				const uint64 BeforeAttempts = Interop::GetFastPathAttempts();
				const int32 ExpectedStatus = bDirect && !bExpectDirectHit ? 0 : 1;
				const uint64 ExpectedHits = bDirect && bExpectDirectHit ? 1 : 0;
				const uint64 ExpectedAttempts = bDirect ? 1 : 0;
				const bool bReadMatches = Check(bDirect ? Case.Direct : Case.Reflected, Id, Generation, ExpectedStatus, Case.Expected);
				const uint64 Hits = Interop::GetFastPathHits() - BeforeHits;
				const uint64 Attempts = Interop::GetFastPathAttempts() - BeforeAttempts;
				if (!bReadMatches || Hits != ExpectedHits || Attempts != ExpectedAttempts)
				{
					UE_LOG(LogRureal, Error, TEXT("Fast path fixture: %s.%s (%s) expected status %d, read matched=%d, hits=%llu/%llu, attempts=%llu/%llu (actual/expected)."),
						*Actor->GetName(), Case.Name, bDirect ? TEXT("direct") : TEXT("reflected"), ExpectedStatus, bReadMatches ? 1 : 0,
						static_cast<unsigned long long>(Hits), static_cast<unsigned long long>(ExpectedHits),
						static_cast<unsigned long long>(Attempts), static_cast<unsigned long long>(ExpectedAttempts));
					return false;
				}
			}
		}
		return true;
	}

	bool Run()
	{
		if (!IsInGameThread() || IsGarbageCollecting() || IsIncrementalReachabilityAnalysisPending())
		{
			return false;
		}
		// 不向当前编辑器地图或任一 PIE 世界添加 Actor。所有提前退出都销毁这个世界。
		UWorld* World = UWorld::CreateWorld(EWorldType::Game, false);
		if (World == nullptr)
		{
			return false;
		}
		ON_SCOPE_EXIT { World->DestroyWorld(false); };
		FActorSpawnParameters Spawn;
		Spawn.ObjectFlags = RF_Transient;
		Spawn.SpawnCollisionHandlingOverride = ESpawnActorCollisionHandlingMethod::AlwaysSpawn;
		AActor* Actor = World->SpawnActor<AActor>(AActor::StaticClass(), FTransform::Identity, Spawn);
		if (!IsValid(Actor))
		{
			return false;
		}
		USceneComponent* Root = NewObject<USceneComponent>(Actor, NAME_None, RF_Transient);
		if (!IsValid(Root) || !Actor->SetRootComponent(Root))
		{
			return false;
		}
		Root->RegisterComponent();

		const FBindings Api;
		const uint64 Generation = Script::GetReflectionGeneration();
		const uint64 Id = Interop::MakeObjectId(Actor);
		const uint64 Other = Interop::MakeObjectId(Root);
		const uint64 Stale = Generation ^ (uint64(1) << 63);
		uint64 UnrelatedStorage = 0;
		if (!Api.ActorIdForAddress || !Id || !Other || !Generation
			|| !CheckAbi6(Api.V1Location, nullptr) || !CheckAbi6(Api.V1Location, Root)
			|| !CheckAbi6(Api.V1Location, &UnrelatedStorage)
			|| Api.ActorIdForAddress(Actor, Generation) != Id || Api.ActorIdForAddress(Root, Generation) != 0
			|| Api.ActorIdForAddress(&Api, Generation) != 0 || Api.ActorIdForAddress(Actor, Stale) != 0
			|| !CheckValues(Api, Actor, Root, Id, Generation, 1.0)
			|| !CheckValues(Api, Actor, Root, Id, Generation, 2.0))
		{
			return false;
		}

		// 同样的否定用例必须在两个入口都被拒绝，且不触碰输出；零代际与陈旧代际同属失败。
		const uint64 BeforeHits = Interop::GetFastPathHits();
		const uint64 BeforeAttempts = Interop::GetFastPathAttempts();
		for (FReader Reader : {Api.ReflectActorLocation, Api.GetActorLocation})
		{
			double X = 11.25;
			double Y = -14.75;
			if (!Check(Reader, 0, Generation, -1) || !Check(Reader, Other, Generation, -1)
				|| !Check(Reader, Id & MAX_uint32, Generation, -1)
				|| !Check(Reader, Id ^ (uint64(1) << 32), Generation, -1)
				|| !Check(Reader, Id, Stale, -1) || !Check(Reader, Id, 0, -1)
				|| Reader(Id, Generation, &X, &Y, nullptr) != -1 || Reader(Id, Generation, &X, &Y, &X) != -1
				|| X != 11.25 || Y != -14.75)
			{
				return false;
			}
		}
		if (Interop::GetFastPathHits() != BeforeHits || Interop::GetFastPathAttempts() - BeforeAttempts != 8)
		{
			return false;
		}

#if WITH_DEV_AUTOMATION_TESTS
		if (!Bind_URurealFastPath::RejectsMismatchedActorReturn(Id, Generation))
		{
			return false;
		}
		// 只传递数值、待比较的地址和已解析的入口；工作线程不能访问对象或解析注册表。
		if (!Async(EAsyncExecution::Thread, [Api, Id, Generation, Address = static_cast<void*>(Actor)]
		{
			return CheckAbi6(Api.V1Location, Address)
				&& Check(Api.GetActorLocation, Id, Generation, -1)
				&& Check(Api.ReflectActorLocation, Id, Generation, -1);
		}).Get())
		{
			return false;
		}
#endif

		// 让 APawn 的虚实现与 AActor 的根组件速度不同，避免两个零值掩盖错误派发。
		APawn* Pawn = World->SpawnActor<APawn>(ADefaultPawn::StaticClass(), FTransform::Identity, Spawn);
		UPawnMovementComponent* Movement = IsValid(Pawn) ? Pawn->GetMovementComponent() : nullptr;
		if (!IsValid(Movement) || !IsValid(Pawn->GetRootComponent()))
		{
			return false;
		}
		const FVector PawnVelocity(13.5, -24.75, 35.125);
		Movement->Velocity = PawnVelocity;
		const uint64 PawnId = Interop::MakeObjectId(Pawn);
		const uint64 BeforePawnHits = Interop::GetFastPathHits();
		const uint64 BeforePawnAttempts = Interop::GetFastPathAttempts();
		return Pawn->GetVelocity() == PawnVelocity && Pawn->GetRootComponent()->GetComponentVelocity() != PawnVelocity
			&& Check(Api.GetVelocity, PawnId, Generation, 0)
			&& Check(Api.ReflectVelocity, PawnId, Generation, 1, PawnVelocity)
			&& CheckAbi6(Api.V1Velocity, Pawn, &PawnVelocity)
			// 两次直绑尝试都在派发前被拒且不计命中；v1 兼容桥仍按既有契约回退一次反射。
			&& Interop::GetFastPathHits() == BeforePawnHits
			&& Interop::GetFastPathAttempts() - BeforePawnAttempts == 2
			&& Actor->Destroy() && CheckAbi6(Api.V1Location, Actor)
			&& Check(Api.GetActorLocation, Id, Generation, -1)
			&& Check(Api.ReflectActorLocation, Id, Generation, -1);
	}
}

namespace Rureal::Interop
{
	bool RunFastPathSelfTest()
	{
		const uint64 BeforeHits = GetFastPathHits();
		const uint64 BeforeAttempts = GetFastPathAttempts();
		const bool bPassed = FastPathFixture::Run();
		UE_LOG(LogRureal, Log, TEXT("Fast path parity fixture: %s (%llu direct hits / %llu attempts, including intentional misses)."),
			bPassed ? TEXT("PASSED") : TEXT("FAILED"),
			static_cast<unsigned long long>(GetFastPathHits() - BeforeHits),
			static_cast<unsigned long long>(GetFastPathAttempts() - BeforeAttempts));
		return bPassed;
	}
}

#if WITH_DEV_AUTOMATION_TESTS
IMPLEMENT_SIMPLE_AUTOMATION_TEST(FRsFastPathParityTest, "Rureal.Interop.FastPathParity",
	EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

bool FRsFastPathParityTest::RunTest(const FString& Parameters)
{
	(void)Parameters;
	return TestTrue(TEXT("Checked Actor reads agree with the owned-frame path and reject unsafe calls"),
		Rureal::Interop::RunFastPathSelfTest());
}
#endif

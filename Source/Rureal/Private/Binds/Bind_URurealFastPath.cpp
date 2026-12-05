#include "RsBindsRegistry.h"

#include "Rureal.h"
#include "Runtime/RsRuntimeHost.h"

#include "Engine/Engine.h"
#include "Engine/World.h"
#include "GameFramework/Actor.h"

#include <atomic>

/** 高频引擎读取函数的直接绑定；缺失时生成代码会回退到反射调用。 */
DECLARE_RUREAL_BINDER(Bind_URurealFastPath)
{
	std::atomic<uint64> GFastPathHits{0};
	std::atomic<uint64> GFastPathAttempts{0};

	AActor* ResolveActor(void* Object)
	{
		if (Object == nullptr)
		{
			return nullptr;
		}

		AActor* Actor = Cast<AActor>(static_cast<UObject*>(Object));
		return IsValid(Actor) ? Actor : nullptr;
	}

	bool GetActorLocation(void* Object, double* OutX, double* OutY, double* OutZ)
	{
		++GFastPathAttempts;
		AActor* Actor = ResolveActor(Object);
		if (Actor == nullptr || OutX == nullptr || OutY == nullptr || OutZ == nullptr)
		{
			return false;
		}

		const FVector Location = Actor->GetActorLocation();
		++GFastPathHits;
		*OutX = Location.X;
		*OutY = Location.Y;
		*OutZ = Location.Z;
		return true;
	}

	bool GetActorRotation(void* Object, double* OutPitch, double* OutYaw, double* OutRoll)
	{
		++GFastPathAttempts;
		AActor* Actor = ResolveActor(Object);
		if (Actor == nullptr || OutPitch == nullptr || OutYaw == nullptr || OutRoll == nullptr)
		{
			return false;
		}

		const FRotator Rotation = Actor->GetActorRotation();
		++GFastPathHits;
		*OutPitch = Rotation.Pitch;
		*OutYaw = Rotation.Yaw;
		*OutRoll = Rotation.Roll;
		return true;
	}

	bool GetActorScale3D(void* Object, double* OutX, double* OutY, double* OutZ)
	{
		++GFastPathAttempts;
		AActor* Actor = ResolveActor(Object);
		if (Actor == nullptr || OutX == nullptr || OutY == nullptr || OutZ == nullptr)
		{
			return false;
		}

		const FVector Scale = Actor->GetActorScale3D();
		++GFastPathHits;
		*OutX = Scale.X;
		*OutY = Scale.Y;
		*OutZ = Scale.Z;
		return true;
	}

	bool GetVelocity(void* Object, double* OutX, double* OutY, double* OutZ)
	{
		++GFastPathAttempts;
		AActor* Actor = ResolveActor(Object);
		if (Actor == nullptr || OutX == nullptr || OutY == nullptr || OutZ == nullptr)
		{
			return false;
		}

		const FVector Velocity = Actor->GetVelocity();
		++GFastPathHits;
		*OutX = Velocity.X;
		*OutY = Velocity.Y;
		*OutZ = Velocity.Z;
		return true;
	}

	BIND_RUREAL_FUNCTION(GetActorLocation)
	BIND_RUREAL_FUNCTION(GetActorRotation)
	BIND_RUREAL_FUNCTION(GetActorScale3D)
	BIND_RUREAL_FUNCTION(GetVelocity)
}

namespace Rureal::Interop
{
	uint64 GetFastPathHits()
	{
		return Bind_URurealFastPath::GFastPathHits.load(std::memory_order_relaxed);
	}

	uint64 GetFastPathAttempts()
	{
		return Bind_URurealFastPath::GFastPathAttempts.load(std::memory_order_relaxed);
	}

	bool RunFastPathSelfTest()
	{
		if (GEngine == nullptr)
		{
			UE_LOG(LogRureal, Error, TEXT("Fast path self-test failed: GEngine is unavailable."));
			return false;
		}

		UWorld* World = nullptr;
		for (const FWorldContext& Context : GEngine->GetWorldContexts())
		{
			if (Context.World() == nullptr)
			{
				continue;
			}
			if (Context.WorldType == EWorldType::Game || Context.WorldType == EWorldType::PIE)
			{
				World = Context.World();
				break;
			}
			if (Context.WorldType == EWorldType::Editor && World == nullptr)
			{
				World = Context.World();
			}
		}

		if (World == nullptr)
		{
			UE_LOG(LogRureal, Error, TEXT("Fast path self-test failed: no game, PIE or editor world is available."));
			return false;
		}

		// 自检只读取坐标；用 Transient 标记避免在编辑器世界中留下事务记录或弄脏地图。
		FActorSpawnParameters SpawnParameters;
		SpawnParameters.ObjectFlags |= RF_Transient;
		AActor* Actor = World->SpawnActor<AActor>(
			AActor::StaticClass(),
			FTransform::Identity,
			SpawnParameters);
		if (Actor == nullptr)
		{
			UE_LOG(LogRureal, Error, TEXT("Fast path self-test failed: could not spawn a transient actor."));
			return false;
		}

		double X = 0.0;
		double Y = 0.0;
		double Z = 0.0;
		bool bPassed = Bind_URurealFastPath::GetActorLocation(Actor, &X, &Y, &Z);
		bPassed &= Bind_URurealFastPath::GetActorRotation(Actor, &X, &Y, &Z);
		bPassed &= Bind_URurealFastPath::GetActorScale3D(Actor, &X, &Y, &Z);
		bPassed &= Bind_URurealFastPath::GetVelocity(Actor, &X, &Y, &Z);

		Actor->Destroy();

		UE_LOG(LogRureal, Log, TEXT("Fast path self-test: %s (%llu hit / %llu attempt)."),
			bPassed ? TEXT("PASSED") : TEXT("FAILED"),
			static_cast<unsigned long long>(GetFastPathHits()),
			static_cast<unsigned long long>(GetFastPathAttempts()));
		return bPassed;
	}
}

#include "Diagnostics/RsBenchmark.h"

#include "Rureal.h"
#include "RurealEditor.h"
#include "Runtime/RsRuntimeHost.h"
#include "Types/RsClass.h"

#include "Editor.h"
#include "Engine/World.h"
#include "GameFramework/Actor.h"
#include "HAL/FileManager.h"
#include "HAL/PlatformTime.h"
#include "Misc/EngineVersion.h"
#include "Misc/FileHelper.h"
#include "Misc/Paths.h"
#include "UObject/UObjectGlobals.h"
#include "UObject/UObjectHash.h"

namespace
{
	constexpr int32 BenchmarkIterations = 10000;
	constexpr int32 BenchmarkWarmup = 100;

	double MeasureDispatch(UObject* Object, UFunction* Function)
	{
		if (Object == nullptr || Function == nullptr)
		{
			return -1.0;
		}

		for (int32 Index = 0; Index < BenchmarkWarmup; ++Index)
		{
			Object->ProcessEvent(Function, nullptr);
		}

		const double Start = FPlatformTime::Seconds();
		for (int32 Index = 0; Index < BenchmarkIterations; ++Index)
		{
			Object->ProcessEvent(Function, nullptr);
		}
		return (FPlatformTime::Seconds() - Start) * 1.0e9 / BenchmarkIterations;
	}

	double MeasureNative(AActor* Actor)
	{
		if (Actor == nullptr)
		{
			return -1.0;
		}

		FVector Accumulator = FVector::ZeroVector;
		for (int32 Index = 0; Index < BenchmarkWarmup; ++Index)
		{
			Accumulator += Actor->GetActorLocation();
		}

		const double Start = FPlatformTime::Seconds();
		for (int32 Index = 0; Index < BenchmarkIterations; ++Index)
		{
			Accumulator += Actor->GetActorLocation();
		}
		const double Elapsed = (FPlatformTime::Seconds() - Start) * 1.0e9 / BenchmarkIterations;

		// 保持原生循环可观测，避免被优化器消除。
		UE_LOG(LogRurealEditor, Verbose, TEXT("Stack benchmark native checksum: %s"), *Accumulator.ToString());
		return Elapsed;
	}

	FString FormatRow(const TCHAR* Name, double Nanoseconds)
	{
		return Nanoseconds < 0.0
			? FString::Printf(TEXT("| %s | N/A | N/A |\n"), Name)
			: FString::Printf(TEXT("| %s | %.2f | %.0f |\n"), Name, Nanoseconds, Nanoseconds > 0.0 ? 1.0e9 / Nanoseconds : 0.0);
	}
}

void RurealRunStackBenchmark()
{
	if (GEditor == nullptr)
	{
		UE_LOG(LogRurealEditor, Error, TEXT("Stack benchmark: GEditor unavailable."));
		return;
	}

	UWorld* World = GEditor->GetEditorWorldContext().World();
	if (World == nullptr)
	{
		UE_LOG(LogRurealEditor, Error, TEXT("Stack benchmark: editor world unavailable."));
		return;
	}

	FRurealRuntimeHost& Host = FRurealModule::Get().GetRuntimeHost();
	FActorSpawnParameters SpawnParameters;
	SpawnParameters.SpawnCollisionHandlingOverride = ESpawnActorCollisionHandlingMethod::AlwaysSpawn;
	SpawnParameters.ObjectFlags = RF_Transient;

	AActor* NativeActor = World->SpawnActor<AActor>(AActor::StaticClass(), FTransform::Identity, SpawnParameters);

	URsClass* RustClass = Host.FindScriptClass(TEXT("ATestRustActor"));
	AActor* RustActor = RustClass != nullptr
		? World->SpawnActor<AActor>(RustClass, FTransform::Identity, SpawnParameters)
		: nullptr;
	UFunction* RustFunction = RustClass != nullptr ? RustClass->FindFunctionByName(TEXT("BenchmarkNoop")) : nullptr;

	UClass* SharpClass = FindObject<UClass>(nullptr, TEXT("/Script/ManagedRurealTemplate.TestSharpActor_C"));
	if (SharpClass == nullptr)
	{
		SharpClass = FindFirstObject<UClass>(TEXT("TestSharpActor_C"));
	}
	if (SharpClass == nullptr)
	{
		SharpClass = FindObject<UClass>(nullptr, TEXT("/Script/ManagedRurealTemplate.ATestSharpActor_C"));
	}
	if (SharpClass == nullptr)
	{
		SharpClass = FindFirstObject<UClass>(TEXT("ATestSharpActor_C"));
	}
	AActor* SharpActor = SharpClass != nullptr
		? World->SpawnActor<AActor>(SharpClass, FTransform::Identity, SpawnParameters)
		: nullptr;
	UFunction* SharpFunction = SharpClass != nullptr ? SharpClass->FindFunctionByName(TEXT("BenchmarkNoOp")) : nullptr;
	if (SharpClass == nullptr || SharpFunction == nullptr)
	{
		UE_LOG(LogRurealEditor, Warning, TEXT("Stack benchmark: C# actor=%s function=%s"),
			SharpClass != nullptr ? *SharpClass->GetPathName() : TEXT("missing"),
			SharpFunction != nullptr ? TEXT("found") : TEXT("missing"));
	}

	UClass* BlueprintClass = LoadObject<UClass>(nullptr, TEXT("/Game/RurealTemplate/BP_TestSharpActor.BP_TestSharpActor_C"));
	AActor* BlueprintActor = BlueprintClass != nullptr
		? World->SpawnActor<AActor>(BlueprintClass, FTransform::Identity, SpawnParameters)
		: nullptr;
	UFunction* BlueprintFunction = BlueprintClass != nullptr ? BlueprintClass->FindFunctionByName(TEXT("BenchmarkNoOp")) : nullptr;

	const double NativeNs = MeasureNative(NativeActor);
	const double RustNs = MeasureDispatch(RustActor, RustFunction);
	const double SharpNs = MeasureDispatch(SharpActor, SharpFunction);
	const double BlueprintNs = MeasureDispatch(BlueprintActor, BlueprintFunction);

	FString Report;
	Report += TEXT("# Rureal Script Stack Benchmark\n\n");
	Report += FString::Printf(TEXT("- Engine: %s\n"), *FEngineVersion::Current().ToString());
	Report += FString::Printf(TEXT("- Iterations: %d (warmup %d)\n"), BenchmarkIterations, BenchmarkWarmup);
	Report += TEXT("- Metric: ProcessEvent dispatch for a no-op UFunction; native baseline is a direct GetActorLocation call.\n\n");
	Report += TEXT("| Stack | ns/op | ops/s |\n|---|---:|---:|\n");
	Report += FormatRow(TEXT("Native C++"), NativeNs);
	Report += FormatRow(TEXT("Rust script"), RustNs);
	Report += FormatRow(TEXT("C# script"), SharpNs);
	Report += FormatRow(TEXT("Blueprint class dispatch"), BlueprintNs);

	const FString ReportDir = FPaths::Combine(FPaths::ProjectSavedDir(), TEXT("Rureal"));
	const FString ReportPath = FPaths::Combine(ReportDir, TEXT("Benchmark.md"));
	IFileManager::Get().MakeDirectory(*ReportDir, true);
	if (FFileHelper::SaveStringToFile(Report, *ReportPath))
	{
		UE_LOG(LogRurealEditor, Log, TEXT("Stack benchmark: wrote %s"), *ReportPath);
	}
	else
	{
		UE_LOG(LogRurealEditor, Error, TEXT("Stack benchmark: failed to write %s"), *ReportPath);
	}

	UE_LOG(LogRurealEditor, Log, TEXT("Stack benchmark: native=%.2fns rust=%.2fns sharp=%.2fns blueprint=%.2fns"),
		NativeNs, RustNs, SharpNs, BlueprintNs);

	for (AActor* Actor : { NativeActor, RustActor, SharpActor, BlueprintActor })
	{
		if (Actor != nullptr)
		{
			Actor->Destroy();
		}
	}
}

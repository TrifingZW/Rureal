#include "Diagnostics/RsBenchmark.h"
#include "Diagnostics/RsBenchmarkNativeActor.h"

#include "Misc/AutomationTest.h"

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
#include "UObject/Class.h"
#include "UObject/UnrealType.h"
#include "UObject/UObjectGlobals.h"

namespace
{
	constexpr int32 BenchmarkIterations = 1000;
	constexpr int32 BenchmarkWarmup = 200;
	constexpr int32 BenchmarkSamples = 11;
	constexpr int32 BenchmarkInput = 7;
	constexpr int32 BenchmarkOutMarker = 0x5A5A;
	constexpr const TCHAR* BenchmarkStringInputs[] = {
		TEXT("rureal-fstring-ascii"),
		TEXT("rureal-fstring-\u6587\U0001F680"),
	};
	constexpr const TCHAR* SharpUnavailable = TEXT("no equivalent UnrealSharp benchmark fixture supplied");
	constexpr const TCHAR* BlueprintUnavailable = TEXT("no equivalent Blueprint benchmark fixture supplied");

	enum class EBenchmarkWorkload : uint8
	{
		Noop,
		Int32Identity,
		Int32Ref,
		Int32Out,
	};

	struct FSampleStats
	{
		double P50 = -1.0;
		double P95 = -1.0;
		bool bValid = false;
	};

	struct FBenchmarkResult
	{
		FSampleStats Stats;
		const TCHAR* UnavailableReason = nullptr;
	};

	struct FScopedFunctionParams
	{
		explicit FScopedFunctionParams(UFunction* Function)
		{
			if (Function->ParmsSize > 0)
			{
				// Only validated, trivial int32 parameters use this buffer. Do not initialize
				// a whole UFunction struct, which can include locals beyond ParmsSize.
				const int32 Alignment = FMath::Max<int32>(1, Function->GetMinAlignment());
				Data = static_cast<uint8*>(FMemory::Malloc(Function->ParmsSize, Alignment));
				FMemory::Memzero(Data, Function->ParmsSize);
			}
		}

		~FScopedFunctionParams()
		{
			FMemory::Free(Data);
		}

		FScopedFunctionParams(const FScopedFunctionParams&) = delete;
		FScopedFunctionParams& operator=(const FScopedFunctionParams&) = delete;
		uint8* Data = nullptr;
	};

	// Only the two validated parameter slots live in each frame, not any UFunction locals.
	struct FScopedStringFunctionParams
	{
		FScopedStringFunctionParams(UFunction* Function, const FStrProperty& Value, const FStrProperty& Return)
			: ValueProperty(Value), ReturnProperty(Return)
		{
			const int32 Alignment = FMath::Max<int32>(alignof(FString), Function->GetMinAlignment());
			FrameStride = Align(int32(Function->ParmsSize), Alignment);
			const SIZE_T Size = SIZE_T(FrameStride) * BenchmarkIterations;
			Data = static_cast<uint8*>(FMemory::Malloc(Size, Alignment));
			FMemory::Memzero(Data, Size);
			for (int32 Index = 0; Index < BenchmarkIterations; ++Index)
			{
				ValueProperty.InitializeValue_InContainer(GetFrame(Index));
				ReturnProperty.InitializeValue_InContainer(GetFrame(Index));
			}
		}

		~FScopedStringFunctionParams()
		{
			for (int32 Index = 0; Index < BenchmarkIterations; ++Index)
			{
				ReturnProperty.DestroyValue_InContainer(GetFrame(Index));
				ValueProperty.DestroyValue_InContainer(GetFrame(Index));
			}
			FMemory::Free(Data);
		}

		FScopedStringFunctionParams(const FScopedStringFunctionParams&) = delete;
		FScopedStringFunctionParams& operator=(const FScopedStringFunctionParams&) = delete;

		uint8* GetFrame(int32 Index) const
		{
			return Data + SIZE_T(Index) * FrameStride;
		}

	private:
		const FStrProperty& ValueProperty;
		const FStrProperty& ReturnProperty;
		int32 FrameStride = 0;
		uint8* Data = nullptr;
	};

	constexpr int32 PercentileIndex(int32 Count, int32 Percent)
	{
		return (Count * Percent + 99) / 100 - 1;
	}

	static_assert(PercentileIndex(1, 95) == 0);
	static_assert(PercentileIndex(11, 50) == 5 && PercentileIndex(11, 95) == 10);

	FSampleStats MakeStats(const TArray<double>& Samples)
	{
		if (Samples.IsEmpty())
		{
			return {};
		}

		TArray<double> Sorted = Samples;
		Sorted.Sort();
		return {
			Sorted[PercentileIndex(Sorted.Num(), 50)],
			Sorted[PercentileIndex(Sorted.Num(), 95)],
			true,
		};
	}

	bool IsScalarIntParam(const FIntProperty* Property, const UFunction* Function)
	{
		return Property != nullptr && Property->ArrayDim == 1
			&& Property->GetOffset_ForUFunction() >= 0
			&& Property->GetOffset_ForUFunction() % alignof(int32) == 0
			&& Property->GetOffset_ForUFunction() <= int32(Function->ParmsSize) - int32(sizeof(int32));
	}

	FBenchmarkResult MeasureDispatch(
		UClass* FixtureClass,
		AActor* Actor,
		FName FunctionName,
		EBenchmarkWorkload Workload)
	{
		if (FixtureClass == nullptr)
		{
			return {{}, TEXT("fixture class unavailable")};
		}
		if (Actor == nullptr)
		{
			return {{}, TEXT("fixture actor could not be spawned")};
		}

		UFunction* Function = FixtureClass->FindFunctionByName(FunctionName, EIncludeSuperFlag::ExcludeSuper);
		if (Function == nullptr)
		{
			return {{}, TEXT("fixture function not declared on the class")};
		}

		const FIntProperty* Value = nullptr;
		const FIntProperty* Return = nullptr;
		if (Workload == EBenchmarkWorkload::Noop)
		{
			if (Function->NumParms != 0 || Function->ParmsSize != 0)
			{
				return {{}, TEXT("expected void()")};
			}
		}
		else
		{
			Value = FindFProperty<FIntProperty>(Function, TEXT("Value"));
			if (!IsScalarIntParam(Value, Function) || !Value->HasAnyPropertyFlags(CPF_Parm)
				|| Value->HasAnyPropertyFlags(CPF_ConstParm | CPF_ReturnParm))
			{
				return {{}, TEXT("expected a scalar int32 Value parameter")};
			}

			if (Workload == EBenchmarkWorkload::Int32Identity)
			{
				Return = CastField<FIntProperty>(Function->GetReturnProperty());
				if (Function->NumParms != 2 || !IsScalarIntParam(Return, Function)
					|| Value->HasAnyPropertyFlags(CPF_OutParm | CPF_ReferenceParm)
					|| !Return->HasAllPropertyFlags(CPF_Parm | CPF_OutParm | CPF_ReturnParm)
					|| Return->HasAnyPropertyFlags(CPF_ConstParm | CPF_ReferenceParm)
					|| Return->GetOffset_ForUFunction() == Value->GetOffset_ForUFunction())
				{
					return {{}, TEXT("expected int32(int32 Value) by value")};
				}
			}
			else
			{
				const bool bRef = Workload == EBenchmarkWorkload::Int32Ref;
				if (Function->NumParms != 1 || Function->GetReturnProperty() != nullptr
					|| !Value->HasAnyPropertyFlags(CPF_OutParm)
					|| Value->HasAnyPropertyFlags(CPF_ReferenceParm) != bRef)
				{
					return {{}, bRef ? TEXT("expected void(int32& Value) in/out")
						: TEXT("expected void(int32& Value) pure out")};
				}
			}
		}

		FScopedFunctionParams Params(Function);
		const auto SeedParams = [&](int32 Seed)
		{
			if (Value != nullptr)
			{
				Value->SetPropertyValue_InContainer(Params.Data, Seed);
			}
			if (Return != nullptr)
			{
				Return->SetPropertyValue_InContainer(Params.Data, ~Seed);
			}
		};
		const auto CheckResult = [&](int32 Seed, int32 Calls)
		{
			switch (Workload)
			{
			case EBenchmarkWorkload::Int32Identity:
				return Return->GetPropertyValue_InContainer(Params.Data) == Seed;
			case EBenchmarkWorkload::Int32Ref:
				return Value->GetPropertyValue_InContainer(Params.Data) == Seed + Calls;
			case EBenchmarkWorkload::Int32Out:
				return Value->GetPropertyValue_InContainer(Params.Data) == BenchmarkOutMarker;
			case EBenchmarkWorkload::Noop:
				return true;
			}
			return false;
		};

		if (Value != nullptr)
		{
			for (int32 Probe : { -13, BenchmarkInput })
			{
				SeedParams(Probe);
				Actor->ProcessEvent(Function, Params.Data);
				if (!CheckResult(Probe, 1))
				{
					return {{}, TEXT("result check failed before warmup")};
				}
			}
		}

		SeedParams(BenchmarkInput);
		for (int32 Index = 0; Index < BenchmarkWarmup; ++Index)
		{
			Actor->ProcessEvent(Function, Params.Data);
		}
		if (!CheckResult(BenchmarkInput, BenchmarkWarmup))
		{
			return {{}, TEXT("warmup result check failed")};
		}

		TArray<double> Samples;
		Samples.Reserve(BenchmarkSamples);
		for (int32 Sample = 0; Sample < BenchmarkSamples; ++Sample)
		{
			// The ref value carries across calls, but not across samples. The pure-out
			// slot starts each sample at a sentinel so stale output cannot pass.
			SeedParams(BenchmarkInput);
			const double Start = FPlatformTime::Seconds();
			for (int32 Index = 0; Index < BenchmarkIterations; ++Index)
			{
				Actor->ProcessEvent(Function, Params.Data);
			}
			const double Elapsed = FPlatformTime::Seconds() - Start;
			if (!CheckResult(BenchmarkInput, BenchmarkIterations))
			{
				return {{}, TEXT("timed sample result check failed")};
			}
			Samples.Add(Elapsed * 1.0e9 / BenchmarkIterations);
		}
		return {MakeStats(Samples)};
	}

	bool IsScalarStringParam(const FStrProperty* Property, const UFunction* Function)
	{
		return Property != nullptr && Property->ArrayDim == 1
			&& Property->GetOffset_ForUFunction() >= 0
			&& Property->GetOffset_ForUFunction() % alignof(FString) == 0
			&& Property->GetOffset_ForUFunction() <= int32(Function->ParmsSize) - int32(sizeof(FString));
	}

	FBenchmarkResult MeasureStringDispatch(UClass* FixtureClass, AActor* Actor, FName FunctionName)
	{
		if (FixtureClass == nullptr)
		{
			return {{}, TEXT("fixture class unavailable")};
		}
		if (Actor == nullptr)
		{
			return {{}, TEXT("fixture actor could not be spawned")};
		}

		UFunction* Function = FixtureClass->FindFunctionByName(FunctionName, EIncludeSuperFlag::ExcludeSuper);
		if (Function == nullptr)
		{
			return {{}, TEXT("fixture function not declared on the class")};
		}

		const FStrProperty* Value = FindFProperty<FStrProperty>(Function, TEXT("Value"));
		const FStrProperty* Return = CastField<FStrProperty>(Function->GetReturnProperty());
		if (!Function->HasAnyFunctionFlags(FUNC_Native) || Function->HasAnyFunctionFlags(FUNC_Static | FUNC_Net)
			|| Function->NumParms != 2 || !IsScalarStringParam(Value, Function) || !IsScalarStringParam(Return, Function)
			|| !Value->HasAnyPropertyFlags(CPF_Parm)
			|| Value->HasAnyPropertyFlags(CPF_ConstParm | CPF_OutParm | CPF_ReferenceParm | CPF_ReturnParm)
			|| !Return->HasAllPropertyFlags(CPF_Parm | CPF_OutParm | CPF_ReturnParm)
			|| Return->HasAnyPropertyFlags(CPF_ConstParm | CPF_ReferenceParm)
			|| FMath::Abs(Value->GetOffset_ForUFunction() - Return->GetOffset_ForUFunction()) < int32(sizeof(FString)))
		{
			return {{}, TEXT("expected an instance thunk for FString(FString Value) by value")};
		}

		FScopedStringFunctionParams Params(Function, *Value, *Return);
		const FString Inputs[] = { BenchmarkStringInputs[0], BenchmarkStringInputs[1] };
		const FString Sentinel(TEXT("untouched-return"));
		const auto SeedFrames = [&](int32 Count)
		{
			for (int32 Index = 0; Index < Count; ++Index)
			{
				uint8* Frame = Params.GetFrame(Index);
				*Value->ContainerPtrToValuePtr<FString>(Frame) = Inputs[Index % UE_ARRAY_COUNT(Inputs)];
				*Return->ContainerPtrToValuePtr<FString>(Frame) = Sentinel;
			}
		};
		const auto Dispatch = [&](int32 Count)
		{
			for (int32 Index = 0; Index < Count; ++Index)
			{
				Actor->ProcessEvent(Function, Params.GetFrame(Index));
			}
		};
		const auto CheckFrames = [&](int32 Count)
		{
			for (int32 Index = 0; Index < Count; ++Index)
			{
				const uint8* Frame = Params.GetFrame(Index);
				const FString& Expected = Inputs[Index % UE_ARRAY_COUNT(Inputs)];
				if (!Value->ContainerPtrToValuePtr<FString>(Frame)->Equals(Expected, ESearchCase::CaseSensitive)
					|| !Return->ContainerPtrToValuePtr<FString>(Frame)->Equals(Expected, ESearchCase::CaseSensitive))
				{
					return false;
				}
			}
			return true;
		};

		constexpr int32 ProbeCount = UE_ARRAY_COUNT(BenchmarkStringInputs);
		SeedFrames(ProbeCount);
		Dispatch(ProbeCount);
		if (!CheckFrames(ProbeCount))
		{
			return {{}, TEXT("FString input or return check failed before warmup")};
		}

		SeedFrames(BenchmarkWarmup);
		Dispatch(BenchmarkWarmup);
		if (!CheckFrames(BenchmarkWarmup))
		{
			return {{}, TEXT("FString input or return check failed after warmup")};
		}

		TArray<double> Samples;
		Samples.Reserve(BenchmarkSamples);
		for (int32 Sample = 0; Sample < BenchmarkSamples; ++Sample)
		{
			// Separate sentinel-seeded frames let the untimed check catch any individual missed write.
			SeedFrames(BenchmarkIterations);
			const double Start = FPlatformTime::Seconds();
			Dispatch(BenchmarkIterations);
			const double Elapsed = FPlatformTime::Seconds() - Start;
			if (!CheckFrames(BenchmarkIterations))
			{
				return {{}, TEXT("FString input or return check failed after timed sample")};
			}
			Samples.Add(Elapsed * 1.0e9 / BenchmarkIterations);
		}
		return {MakeStats(Samples)};
	}

	FString FormatRow(const TCHAR* Name, const FBenchmarkResult& Result, const TCHAR* Note)
	{
		if (!Result.Stats.bValid)
		{
			return FString::Printf(TEXT("| %s | N/A | N/A | %s |\n"), Name, Result.UnavailableReason);
		}
		return FString::Printf(
			TEXT("| %s | %.2f | %.2f | %s |\n"),
			Name,
			Result.Stats.P50,
			Result.Stats.P95,
			Note);
	}
}

void ARsBenchmarkNativeActor::BenchmarkNoop()
{
}

int32 ARsBenchmarkNativeActor::BenchmarkValue(int32 Value)
{
	return Value;
}

void ARsBenchmarkNativeActor::BumpI32(int32& Value)
{
	++Value;
}

void ARsBenchmarkNativeActor::WriteOutI32(int32& Value)
{
	Value = BenchmarkOutMarker;
}

FString ARsBenchmarkNativeActor::BenchmarkString(FString Value)
{
	return Value;
}

IMPLEMENT_SIMPLE_AUTOMATION_TEST(
	FRsBenchmarkAutomationTest,
	"Rureal.Benchmark",
	EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

bool FRsBenchmarkAutomationTest::RunTest(const FString& Parameters)
{
	(void)Parameters;
	const FString ReportPath = FPaths::Combine(FPaths::ProjectSavedDir(), TEXT("Rureal"), TEXT("Benchmark.md"));
	IFileManager::Get().Delete(*ReportPath, false, true, true);
	RurealRunStackBenchmark();
	const bool bWritten = TestTrue(TEXT("benchmark report is written"), FPaths::FileExists(ReportPath));
	if (bWritten)
	{
		FString Report;
		if (TestTrue(TEXT("benchmark report is readable"), FFileHelper::LoadFileToString(Report, *ReportPath)))
		{
			for (const TCHAR* Name : { TEXT("Native C++ no-op"), TEXT("Rust no-op"),
				TEXT("Native C++ arg+return"), TEXT("Rust arg+return"),
				TEXT("Native C++ int32 ref"), TEXT("Rust int32 ref"),
				TEXT("Native C++ int32 out"), TEXT("Rust int32 out"),
				TEXT("Native C++ FString identity"), TEXT("Generated Rust FString identity") })
			{
				TestTrue(FString::Printf(TEXT("report contains %s"), Name),
					Report.Contains(FString::Printf(TEXT("| %s | "), Name)));
				TestFalse(FString::Printf(TEXT("%s has timings"), Name),
					Report.Contains(FString::Printf(TEXT("| %s | N/A |"), Name)));
			}
			TestTrue(TEXT("UnrealSharp no-op is explicitly unavailable"), Report.Contains(
				TEXT("| UnrealSharp no-op | N/A | N/A | no equivalent UnrealSharp benchmark fixture supplied |")));
			TestTrue(TEXT("UnrealSharp identity is explicitly unavailable"), Report.Contains(
				TEXT("| UnrealSharp arg+return | N/A | N/A | no equivalent UnrealSharp benchmark fixture supplied |")));
			TestTrue(TEXT("Blueprint no-op is explicitly unavailable"), Report.Contains(
				TEXT("| Blueprint no-op | N/A | N/A | no equivalent Blueprint benchmark fixture supplied |")));
			TestTrue(TEXT("Blueprint identity is explicitly unavailable"), Report.Contains(
				TEXT("| Blueprint arg+return | N/A | N/A | no equivalent Blueprint benchmark fixture supplied |")));
		}
	}
	return true;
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

	// 编辑器世界默认阻止 Actor 脚本执行；基准必须显式放行才能走真实 thunk。
	TGuardValue<bool> AllowScriptExecution(GAllowActorScriptExecutionInEditor, true);

	FRurealRuntimeHost& Host = FRurealModule::Get().GetRuntimeHost();
	UE_LOG(LogRurealEditor, Display, TEXT("Stack benchmark: starting."));
	FActorSpawnParameters SpawnParameters;
	SpawnParameters.SpawnCollisionHandlingOverride = ESpawnActorCollisionHandlingMethod::AlwaysSpawn;
	SpawnParameters.ObjectFlags = RF_Transient;

	UClass* NativeClass = ARsBenchmarkNativeActor::StaticClass();
	AActor* NativeActor = World->SpawnActor<AActor>(NativeClass, FTransform::Identity, SpawnParameters);

	URsClass* RustClass = Host.FindScriptClass(TEXT("ATestRustActor"));
	AActor* RustActor = RustClass != nullptr
		? World->SpawnActor<AActor>(RustClass, FTransform::Identity, SpawnParameters)
		: nullptr;

	const FName NoopName = GET_FUNCTION_NAME_CHECKED(ARsBenchmarkNativeActor, BenchmarkNoop);
	const FName ValueName = GET_FUNCTION_NAME_CHECKED(ARsBenchmarkNativeActor, BenchmarkValue);
	const FBenchmarkResult NativeNoop = MeasureDispatch(NativeClass, NativeActor, NoopName, EBenchmarkWorkload::Noop);
	const FBenchmarkResult RustNoop = MeasureDispatch(RustClass, RustActor, NoopName, EBenchmarkWorkload::Noop);
	const FBenchmarkResult NativeValue = MeasureDispatch(NativeClass, NativeActor, ValueName, EBenchmarkWorkload::Int32Identity);
	const FBenchmarkResult RustValue = MeasureDispatch(RustClass, RustActor, ValueName, EBenchmarkWorkload::Int32Identity);
	const FName RefName = GET_FUNCTION_NAME_CHECKED(ARsBenchmarkNativeActor, BumpI32);
	const FName OutName = GET_FUNCTION_NAME_CHECKED(ARsBenchmarkNativeActor, WriteOutI32);
	const FBenchmarkResult NativeRef = MeasureDispatch(NativeClass, NativeActor, RefName, EBenchmarkWorkload::Int32Ref);
	const FBenchmarkResult RustRef = MeasureDispatch(RustClass, RustActor, RefName, EBenchmarkWorkload::Int32Ref);
	const FBenchmarkResult NativeOut = MeasureDispatch(NativeClass, NativeActor, OutName, EBenchmarkWorkload::Int32Out);
	const FBenchmarkResult RustOut = MeasureDispatch(RustClass, RustActor, OutName, EBenchmarkWorkload::Int32Out);

	const FName StringName = GET_FUNCTION_NAME_CHECKED(ARsBenchmarkNativeActor, BenchmarkString);
	FBenchmarkResult NativeString = MeasureStringDispatch(NativeClass, NativeActor, StringName);
	FBenchmarkResult RustString = MeasureStringDispatch(RustClass, RustActor, StringName);
	if (NativeString.Stats.bValid && !RustString.Stats.bValid)
	{
		NativeString = {{}, TEXT("matched generated Rust FString result unavailable")};
	}
	else if (RustString.Stats.bValid && !NativeString.Stats.bValid)
	{
		RustString = {{}, TEXT("matched native C++ FString result unavailable")};
	}

	FString Report;
	Report += TEXT("# Rureal Script Stack Benchmark\n\n");
	Report += FString::Printf(TEXT("- Engine: %s\n"), *FEngineVersion::Current().ToString());
	Report += FString::Printf(
		TEXT("- Samples: %d × %d iterations (warmup %d)\n"),
		BenchmarkSamples,
		BenchmarkIterations,
		BenchmarkWarmup);
	Report += TEXT("- Metric: warm `ProcessEvent` calls, including thunk and callable body. P50/P95 are nearest-rank percentiles of sample means, in ns/call.\n");
	Report += FString::Printf(TEXT("- Workloads: `void BenchmarkNoop()` and `int32 BenchmarkValue(int32 Value)` returning `Value` (timed input: %d).\n"), BenchmarkInput);
	Report += TEXT("- `BumpI32` increments a mutable int32 reference, reusing the updated value on the next call.\n");
	Report += FString::Printf(TEXT("- `WriteOutI32` writes `0x%04X` to a pure int32 out parameter. Both ref and out slots start each sample at %d.\n"),
		static_cast<uint32>(BenchmarkOutMarker), BenchmarkInput);
	Report += FString::Printf(TEXT("- `FString BenchmarkString(FString Value)` returns its by-value input unchanged. Warm reverse `ProcessEvent` calls alternate the nonempty inputs `%s` and `%s`, each in its own preseeded frame. Every input and return is checked outside timing.\n"),
		BenchmarkStringInputs[0], BenchmarkStringInputs[1]);
	Report += TEXT("- Class and function lookup, spawn, parameter setup, and result checks are outside the timed loops. Cold resolution is not measured. No separate Rureal fast-path comparison is configured.\n\n");
	Report += TEXT("| Scenario | P50 ns/op | P95 ns/op | Note |\n|---|---:|---:|---|\n");
	Report += FormatRow(TEXT("Native C++ no-op"), NativeNoop, TEXT("native UFUNCTION thunk"));
	Report += FormatRow(TEXT("Rust no-op"), RustNoop, TEXT("Rureal Rust thunk"));
	Report += FormatRow(TEXT("UnrealSharp no-op"), {{}, SharpUnavailable}, nullptr);
	Report += FormatRow(TEXT("Blueprint no-op"), {{}, BlueprintUnavailable}, nullptr);
	Report += FormatRow(TEXT("Native C++ arg+return"), NativeValue, TEXT("native UFUNCTION thunk"));
	Report += FormatRow(TEXT("Rust arg+return"), RustValue, TEXT("Rureal Rust thunk"));
	Report += FormatRow(TEXT("UnrealSharp arg+return"), {{}, SharpUnavailable}, nullptr);
	Report += FormatRow(TEXT("Blueprint arg+return"), {{}, BlueprintUnavailable}, nullptr);
	Report += FormatRow(TEXT("Native C++ int32 ref"), NativeRef, TEXT("native UFUNCTION thunk"));
	Report += FormatRow(TEXT("Rust int32 ref"), RustRef, TEXT("Rureal Rust thunk"));
	Report += FormatRow(TEXT("UnrealSharp int32 ref"), {{}, SharpUnavailable}, nullptr);
	Report += FormatRow(TEXT("Blueprint int32 ref"), {{}, BlueprintUnavailable}, nullptr);
	Report += FormatRow(TEXT("Native C++ int32 out"), NativeOut, TEXT("native UFUNCTION thunk"));
	Report += FormatRow(TEXT("Rust int32 out"), RustOut, TEXT("Rureal Rust thunk"));
	Report += FormatRow(TEXT("UnrealSharp int32 out"), {{}, SharpUnavailable}, nullptr);
	Report += FormatRow(TEXT("Blueprint int32 out"), {{}, BlueprintUnavailable}, nullptr);
	Report += FormatRow(TEXT("Native C++ FString identity"), NativeString, TEXT("native UFUNCTION thunk; by-value input and return"));
	Report += FormatRow(TEXT("Generated Rust FString identity"), RustString, TEXT("generated Rureal Rust thunk; includes FString/String marshaling"));
	Report += FormatRow(TEXT("UnrealSharp FString identity"), {{}, SharpUnavailable}, nullptr);
	Report += FormatRow(TEXT("Blueprint FString identity"), {{}, BlueprintUnavailable}, nullptr);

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

	for (AActor* Actor : { NativeActor, RustActor })
	{
		if (Actor != nullptr)
		{
			Actor->Destroy();
		}
	}
}

#include "Diagnostics/RsBenchmark.h"
#include "Diagnostics/RsBenchmarkNativeActor.h"
#include "Diagnostics/RsBenchmarkWorkloads.h"

#include "Editor.h"
#include "Engine/Blueprint.h"
#include "Engine/World.h"
#include "HAL/FileManager.h"
#include "HAL/PlatformMisc.h"
#include "HAL/PlatformProcess.h"
#include "Interop/RsInterop.h"
#include "Misc/App.h"
#include "Misc/AutomationTest.h"
#include "Misc/CommandLine.h"
#include "Misc/EngineVersion.h"
#include "Misc/FileHelper.h"
#include "Misc/Parse.h"
#include "Misc/Paths.h"
#include "Misc/ScopeExit.h"
#include "RsPaths.h"
#include "Rureal.h"
#include "RurealEditor.h"
#include "Runtime/RsRuntimeHost.h"
#include "Types/RsClass.h"
#include "UObject/StrongObjectPtr.h"
#include "UObject/UObjectIterator.h"

namespace Rureal::Benchmark
{
	namespace
	{
		constexpr const TCHAR* Header = TEXT("identity\tworkload\timplementation\tphase\tsamples\titerations\tp50_ns\tp95_ns\tallocs_per_call\tbytes_copied_per_call\tstatus\treason");
		constexpr const TCHAR* SharpUnavailable = TEXT("no equivalent UnrealSharp benchmark fixture supplied");
		constexpr const TCHAR* BlueprintUnclassified = TEXT("Blueprint comparability is not classified for this workload");
		constexpr const TCHAR* FastPathUnavailable = TEXT("RustFastPath has no UE or UnrealSharp peer; fastpath::read_actor is covered by Rust route tests, not a ProcessEvent workload");
		constexpr const TCHAR* AllocationUnavailable = TEXT("per-call allocation/copy counters unavailable: no whole-call ProcessEvent probe can be attributed under the current ABI");

		struct FScenario
		{
			EWorkload Workload;
			FName FunctionName;
			const TCHAR* Key;
			const TCHAR* Title;
			bool bLegacyRust;
			bool bBlueprint;
		};

		TConstArrayView<FScenario> Scenarios()
		{
			// 有可观测结果的探针先于无参对照，确保同一个 Actor 上确实能够执行脚本。
			static const FScenario Cases[] = {
				{EWorkload::Int32Identity, GET_FUNCTION_NAME_CHECKED(ARsBenchmarkNativeActor, BenchmarkValue),
					TEXT("i32_identity"), TEXT("arg+return"), true, true},
				{EWorkload::Noop, GET_FUNCTION_NAME_CHECKED(ARsBenchmarkNativeActor, BenchmarkNoop),
					TEXT("noop"), TEXT("no-op"), true, true},
				{EWorkload::Int32Ref, GET_FUNCTION_NAME_CHECKED(ARsBenchmarkNativeActor, BumpI32),
					TEXT("i32_ref"), TEXT("int32 ref"), true, false},
				{EWorkload::Int32Out, GET_FUNCTION_NAME_CHECKED(ARsBenchmarkNativeActor, WriteOutI32),
					TEXT("i32_out"), TEXT("int32 out"), true, true},
				{EWorkload::StringIdentity, GET_FUNCTION_NAME_CHECKED(ARsBenchmarkNativeActor, BenchmarkString),
					TEXT("fstring_identity"), TEXT("FString identity"), true, true},
				{EWorkload::StringOut, GET_FUNCTION_NAME_CHECKED(ARsBenchmarkNativeActor, BenchmarkStringOut),
					TEXT("fstring_out"), TEXT("FString out"), false, true},
				{EWorkload::Mixed, GET_FUNCTION_NAME_CHECKED(ARsBenchmarkNativeActor, BenchmarkMixed),
					TEXT("i32_mixed"), TEXT("int32 in+ref+out+return"), false, false},
				{EWorkload::Matrix, GET_FUNCTION_NAME_CHECKED(ARsBenchmarkNativeActor, BenchmarkMatrix),
					TEXT("matrix_identity"), TEXT("FMatrix identity"), false, false},
				{EWorkload::Strings, GET_FUNCTION_NAME_CHECKED(ARsBenchmarkNativeActor, BenchmarkStrings),
					TEXT("string_array_ref"), TEXT("FString array reverse"), false, false},
				{EWorkload::Batch, GET_FUNCTION_NAME_CHECKED(ARsBenchmarkNativeActor, BenchmarkBatch),
					TEXT("batch_i32_ref_64"), TEXT("int32 batch x64"), false, false},
			};
			// 新增场景必须显式归入“有 K2 图”或“有不可比较原因”，不能静默落到统一文案。
			for (const FScenario& Case : Cases)
			{
				const TCHAR* Reason = BlueprintUnavailableReason(Case.Workload);
				checkf(Case.bBlueprint ? Reason == nullptr : (Reason != nullptr && *Reason),
					TEXT("Scenario %s must either expose a K2 graph or carry a non-empty Blueprint reason."), Case.Key);
			}
			return MakeArrayView(Cases);
		}

		struct FFixture
		{
			EImplementation Kind;
			const TCHAR* Key;
			const TCHAR* Title;
			const TCHAR* Thunk;
			UClass* Class;
			const TCHAR* Unavailable;
			AActor* Actor = nullptr;
			bool bIdentityObserved = false;
		};

		/** 不依赖 UnrealSharp 模块，也不加载任意资产。只接受已注册的、名称唯一的 UCSClass。 */
		UClass* FindSharpClass(const TCHAR*& Unavailable)
		{
			UClass* Found = nullptr;
			for (TObjectIterator<UClass> It; It; ++It)
			{
				if ((It->GetFName() != TEXT("RurealSharpBenchmarkActor_C")
					&& It->GetFName() != TEXT("RurealBenchmarks_RurealSharpBenchmarkActor_C"))
					|| It->GetClass()->GetPathName() != TEXT("/Script/UnrealSharpCore.CSClass"))
				{
					continue;
				}
				if (Found)
				{
					Unavailable = TEXT("ambiguous UnrealSharp benchmark fixture classes");
					return nullptr;
				}
				Found = *It;
			}
			return Found;
		}

		const TCHAR* Architecture()
		{
#if defined(_M_ARM64EC)
			return TEXT("arm64ec");
#elif defined(_M_ARM64) || defined(__aarch64__)
			return TEXT("arm64");
#elif defined(_M_X64) || defined(__x86_64__)
			return TEXT("x86_64");
#elif defined(_M_IX86) || defined(__i386__)
			return TEXT("x86");
#else
			return nullptr;
#endif
		}

		/** suite=2 用分号分隔字段；拒绝不可区分的占位名，不能清洗后合并两个目标。 */
		bool IsIdentityPart(const FString& Value)
		{
			if (Value.IsEmpty() || Value.TrimStartAndEnd() != Value || Value.Contains(TEXT(";")))
			{
				return false;
			}
			for (const TCHAR* Placeholder : {TEXT("-"), TEXT("?"), TEXT("n/a"), TEXT("na"), TEXT("none"),
				TEXT("null"), TEXT("unknown"), TEXT("notrun"), TEXT("nan"), TEXT("absent")})
			{
				if (Value.Equals(Placeholder, ESearchCase::IgnoreCase))
				{
					return false;
				}
			}
			for (TCHAR Ch : Value)
			{
				if (Ch < 0x20 || (Ch >= 0x7f && Ch <= 0x9f) || Ch == 0x2028 || Ch == 0x2029 || Ch == 0xfeff)
				{
					return false;
				}
			}
			return true;
		}

		FString MakeIdentity(const TCHAR* RustFixture)
		{
			const FString Machine = FPlatformProcess::ComputerName();
			const FString Engine = FEngineVersion::Current().ToString();
			const FString Platform = FPlatformProcess::GetBinariesSubdirectory();
			const FString Configuration = RsPaths::GetRuntimeConfigurationName();
			const FString TargetType = RsPaths::GetRuntimeTargetTypeName();
			const FString Project = FApp::GetProjectName();
			if (!Architecture() || !IsIdentityPart(Machine) || !IsIdentityPart(Engine) || !IsIdentityPart(Platform)
				|| !IsIdentityPart(Configuration) || !IsIdentityPart(TargetType) || !IsIdentityPart(Project))
			{
				return {};
			}
			return FString::Printf(
				TEXT("machine=%s;ue=%s;platform=%s;arch=%s;configuration=%s;target=%s;project=%s;rust=%s;suite=2"),
				*Machine, *Engine, *Platform, Architecture(), *Configuration, *TargetType, *Project, RustFixture);
		}

		/** TSV 使用字面小数点。不能将无法表示的正耗时舍入成一次零耗时测量。 */
		FString FormatNanoseconds(double Value)
		{
			if (!FMath::IsFinite(Value) || Value <= 0 || Value >= 1.0e15)
			{
				return {};
			}
			const int64 Picoseconds = FMath::RoundToInt64(Value * 1000.0);
			if (Picoseconds <= 0 || Picoseconds >= 1'000'000'000'000'000'000LL)
			{
				return {};
			}
			return LexToString(Picoseconds / 1000) + FString::Printf(TEXT(".%03d"), int32(Picoseconds % 1000));
		}

		constexpr int32 PercentileIndex(int32 Count, int32 Percent)
		{
			return (Count * Percent + 99) / 100 - 1;
		}

		static_assert(PercentileIndex(1, 95) == 0);
		static_assert(PercentileIndex(11, 50) == 5 && PercentileIndex(11, 95) == 10);

		struct FReport
		{
			explicit FReport(const FString& InIdentity) : Identity(InIdentity)
			{
				Tsv = FString(Header) + TEXT("\n");
				Markdown = TEXT("# Rureal Script Stack Benchmark\n\n");
				Markdown += FString::Printf(TEXT("- Engine: %s\n- Identity: `%s`\n"), *FEngineVersion::Current().ToString(), *Identity);
				Markdown += FString::Printf(TEXT("- Samples: %d × %d iterations (warmup %d)\n"), SampleCount, Iterations, Warmup);
				const FString FrameReuse = FPlatformMisc::GetEnvironmentVariable(TEXT("RUREAL_FRAME_REUSE"));
				Markdown += FString::Printf(TEXT("- Frame reuse opt-in (`RUREAL_FRAME_REUSE`): %s. A cache or reuse hit is not a timing result.\n"),
					FrameReuse.IsEmpty() ? TEXT("off") : *FrameReuse);
				Markdown += TEXT("- Hot: warm `ProcessEvent` including thunk/VM and body. Nearest-rank P50/P95 and range of sample means, ns/call. Actor spawn, layout, frame setup, probes and checks excluded.\n");
				Markdown += FString::Printf(TEXT("- `BenchmarkNoop()` is empty; `BenchmarkValue(%d)` returns its input. `BumpI32` carries the incremented reference across calls starting at %d per sample; `WriteOutI32` writes 0x%04X to a fresh pure out slot.\n"), Input, Input, uint32(OutMarker));
				Markdown += FString::Printf(TEXT("- `BenchmarkString` (return) and `BenchmarkStringOut` (pure out) echo alternating by-value `%s` and `%s`; `BenchmarkStrings` reverses both with an empty middle element in one array ref.\n"), StringInputs[0], StringInputs[1]);
				Markdown += TEXT("- `BenchmarkMixed`: XOR input into ref, complement into out, XOR input with out for return. `BenchmarkMatrix`: identity on 16 distinct doubles.\n");
				Markdown += FString::Printf(TEXT("- `BenchmarkBatch`: increment all %d int32 elements in one array ref. One iteration is one whole batch, not one element.\n"), BatchSize);
				Markdown += TEXT("- Cold: first function lookup and fresh checked slot layout per case in this run (1 × 1). Already loaded classes; not a cache flush, process startup, JIT or first-call timing.\n");
				Markdown += TEXT("- Record UE Build ID, compiler options, Cargo profile/features, C# configuration/JIT, DLL revisions and deployment receipts separately; this report does not prove matching optimization levels.\n");
				Markdown += TEXT("- Coverage: `noop`/`i32_identity`/`i32_ref`/`i32_out`/`i32_mixed` are small frames; `fstring_identity`/`fstring_out` cover return and pure out strings; `matrix_identity` is a 16-double value struct; `string_array_ref`/`batch_i32_ref_64` are container refs. Each pair has a cold and a hot phase. K2 has five expressible graphs (`noop`, `i32_identity`, `i32_out`, `fstring_identity`, `fstring_out`); `fstring_identity` uses the Blueprint event `BenchmarkString(const FString&)`, so its reference parameter is an approximate K2 expression, not byte-equivalent to native by-value `BenchmarkString(FString)`.\n");
				Markdown += TEXT("- Allocation and copy counters are not written into the TSV (blank cells with a per-row unavailable reason, not zero). UE/Core has no safe per-call allocator hook for one `ProcessEvent`; replacing `GMalloc`, reading process-level memory deltas, or reusing `MarshalStats` would be unattributable or would omit host `URsFunction::InvokeRust_Params`, UE and CLR allocations.\n");
				Markdown += TEXT("- Build/package cost and matching toolchain optimization profiles require separate evidence. N/A is not a pass.\n");
				Markdown += TEXT("- `RustFastPath` rows stay N/A: there is no equivalent UnrealSharp/Blueprint/UE peer, and `fastpath::read_actor` is exercised by Rust route tests (default `Reflected`; `PreferDirect`/`DirectOnly` are explicit; fallbacks are accounted as reflected, not direct hits).\n\n");
				Markdown += TEXT("## Non-comparable Blueprint workloads\n\n| Workload | Implementation | Reason |\n|---|---|---|\n");
				for (const FScenario& Case : Scenarios())
				{
					if (const TCHAR* Reason = Case.bBlueprint ? nullptr : BlueprintUnavailableReason(Case.Workload))
					{
						Markdown += FString::Printf(TEXT("| %s | Blueprint | %s |\n"), Case.Key, Reason);
					}
				}
				Markdown += TEXT("\nThese Blueprint rows have no equivalent K2 expression. Their `N/A`/`NotRun` entries are not coverage and cannot satisfy a comparison or budget gate. UnrealSharp and RustFastPath rows remain N/A for the separate reasons above.\n\n");
				Markdown += TEXT("## Hot dispatch\n\n| Scenario | P50 ns/op | P95 ns/op | Allocs/call | Bytes/call | Note |\n|---|---:|---:|---:|---:|---|\n");
				Cold = TEXT("\n## Cold layout resolution\n\n| Scenario | P50 ns/op | P95 ns/op | Allocs/call | Bytes/call | Note |\n|---|---:|---:|---:|---:|---|\n");
			}

			bool Add(const FScenario& Scenario, const FFixture& Fixture, const FResult& Result, bool bCold)
			{
				const bool bGeneratedString = Fixture.Kind == EImplementation::Rust && Scenario.Workload == EWorkload::StringIdentity;
				const FString Title = FString::Printf(TEXT("%s %s"), bGeneratedString ? TEXT("Generated Rust") : Fixture.Title, Scenario.Title);
				FString& Table = bCold ? Cold : Markdown;
				Tsv += FString::Printf(TEXT("%s\t%s\t%s\t%s\t"), *Identity, Scenario.Key, Fixture.Key, bCold ? TEXT("cold") : TEXT("hot"));
				const TCHAR* Reason = Result.Reason;
				if (!Reason && Result.HotSamples.Num() != SampleCount)
				{
					Reason = TEXT("incomplete samples");
				}
				FString P50, P95;
				if (!Reason)
				{
					P50 = FormatNanoseconds(bCold ? Result.ResolutionNs : Result.HotSamples[PercentileIndex(SampleCount, 50)]);
					P95 = bCold ? P50 : FormatNanoseconds(Result.HotSamples[PercentileIndex(SampleCount, 95)]);
					if (P50.IsEmpty() || P95.IsEmpty())
					{
						Reason = TEXT("duration outside positive fixed-point timer range");
					}
				}
				if (Reason)
				{
					Table += FString::Printf(TEXT("| %s | N/A | N/A | N/A | N/A | %s |\n"), *Title, Reason);
					Tsv += FString::Printf(TEXT("\t\t\t\t\t\tNotRun\t%s\n"), Reason);
					return false;
				}
				const FString Note = bCold ? Scenario.FunctionName.ToString() : FString::Printf(TEXT("%s; range %.2f–%.2f"),
					Fixture.Thunk, Result.HotSamples[0], Result.HotSamples.Last());
				Table += FString::Printf(TEXT("| %s | %s | %s | N/A | N/A | %s |\n"), *Title, *P50, *P95, *Note);
				Tsv += FString::Printf(TEXT("%d\t%d\t%s\t%s\t\t\tMeasured\t%s\n"),
					bCold ? 1 : SampleCount, bCold ? 1 : Iterations, *P50, *P95, AllocationUnavailable);
				return true;
			}

			FString Identity;
			FString Markdown;
			FString Cold;
			FString Tsv;
		};

		FString ReportPath(const TCHAR* Filename)
		{
			return FPaths::Combine(FPaths::ProjectSavedDir(), TEXT("Rureal"), Filename);
		}

		bool Publish(const FString& Path, const FString& Contents)
		{
			IFileManager& Files = IFileManager::Get();
			const FString Temp = Path + TEXT(".") + FGuid::NewGuid().ToString(EGuidFormats::Digits) + TEXT(".tmp");
			if (!FFileHelper::SaveStringToFile(Contents, *Temp, FFileHelper::EEncodingOptions::ForceUTF8WithoutBOM)
				|| !Files.Move(*Path, *Temp, false))
			{
				Files.Delete(*Temp, false, true);
				return false;
			}
			UE_LOG(LogRurealEditor, Log, TEXT("Stack benchmark: wrote %s"), *Path);
			return true;
		}

		FResult MeasureFixture(FFixture& Fixture, const FScenario& Scenario)
		{
			if (Fixture.Unavailable)
			{
				return FResult::NotRun(Fixture.Unavailable);
			}
			if (Fixture.Kind == EImplementation::Blueprint && !Scenario.bBlueprint)
			{
				const TCHAR* Reason = BlueprintUnavailableReason(Scenario.Workload);
				return FResult::NotRun(Reason ? Reason : BlueprintUnclassified);
			}
			if (Scenario.Workload == EWorkload::Noop && !Fixture.bIdentityObserved)
			{
				return FResult::NotRun(TEXT("no observable identity dispatch on this actor"));
			}
			FResult Result = Measure(Fixture.Actor, Fixture.Kind, Scenario.Workload, Scenario.FunctionName);
			if (Scenario.Workload == EWorkload::Int32Identity)
			{
				Fixture.bIdentityObserved = !Result.Reason;
			}
			return Result;
		}

		/** 控制台与自动化共用一次采集。调用失败时不能让上一次的 TSV 冒充新结果。 */
		bool Run(FAutomationTestBase* Test)
		{
			static bool bRunning = false;
			if (!IsInGameThread() || bRunning)
			{
				UE_LOG(LogRurealEditor, Error, TEXT("Stack benchmark requires exclusive execution on the game thread."));
				return false;
			}
			TGuardValue<bool> Running(bRunning, true);
			const FString TsvPath = ReportPath(TEXT("Benchmark.tsv"));
			const FString MarkdownPath = ReportPath(TEXT("Benchmark.md"));
			IFileManager& Files = IFileManager::Get();
			Files.MakeDirectory(*FPaths::GetPath(TsvPath), true);
			if (!Files.DirectoryExists(*FPaths::GetPath(TsvPath)) || !Files.Delete(*TsvPath, false) || !Files.Delete(*MarkdownPath, false))
			{
				UE_LOG(LogRurealEditor, Error, TEXT("Stack benchmark: cannot prepare output directory or retire previous reports."));
				return false;
			}

			UWorld* World = GEditor ? GEditor->GetEditorWorldContext().World() : nullptr;
			if (!IsValid(World))
			{
				UE_LOG(LogRurealEditor, Error, TEXT("Stack benchmark: editor world unavailable."));
				return false;
			}
			// 编辑器世界默认阻止 Actor 脚本执行，离开作用域即还原。先编译蓝图，再解析所有类。
			TGuardValue<bool> AllowScriptExecution(GAllowActorScriptExecutionInEditor, true);
			TStrongObjectPtr<UBlueprint> Blueprint(CreateBlueprintFixture());
			FRurealRuntimeHost& Host = FRurealModule::Get().GetRuntimeHost();
			// 身份记录本轮选定的目标，成功注册和实际执行另由各行状态证明。
			const bool bRequireDedicatedRust = FParse::Param(FCommandLine::Get(), TEXT("RurealBenchmarkRequireRust"));
			const TCHAR* RustFixture = TEXT("ARurealBenchmarkActor");
			URsClass* Rust = Host.FindScriptClass(RustFixture);
			const bool bDedicatedRust = Rust != nullptr;
			if (!Rust && !bRequireDedicatedRust)
			{
				Rust = Host.FindScriptClass(TEXT("ATestRustActor"));
				if (Rust)
				{
					RustFixture = TEXT("ATestRustActor");
				}
			}
			const TCHAR* SharpError = nullptr;
			UClass* Sharp = FindSharpClass(SharpError);
			const bool bRequireSharp = Sharp || SharpError
				|| FParse::Param(FCommandLine::Get(), TEXT("RurealBenchmarkRequireSharp"));
			if (!Sharp && !SharpError)
			{
				SharpError = SharpUnavailable;
			}
			if (Test && !bDedicatedRust)
			{
				if (bRequireDedicatedRust)
				{
					Test->AddError(TEXT("Required ARurealBenchmarkActor is not registered."));
				}
				else
				{
					Test->AddInfo(TEXT("Dedicated Rust fixture absent; only the legacy Rust workloads are required."));
				}
			}
			const FString Identity = MakeIdentity(RustFixture);
			if (Identity.IsEmpty())
			{
				UE_LOG(LogRurealEditor, Error, TEXT("Stack benchmark: incomplete or invalid machine/build identity."));
				return false;
			}
			// 直绑计数只用于确认本轮没有在通用行里偷带快路命中；不存在快路夹具。
			const uint64 FastPathHitsBefore = Rureal::Interop::GetFastPathHits();
			const uint64 FastPathAttemptsBefore = Rureal::Interop::GetFastPathAttempts();
			FReport Report(Identity);
			FFixture Fixtures[] = {
				{EImplementation::Native, TEXT("Native"), TEXT("Native C++"), TEXT("native UFUNCTION thunk"),
					ARsBenchmarkNativeActor::StaticClass(), nullptr},
				{EImplementation::Rust, TEXT("Rust"), TEXT("Rust"), TEXT("generated Rureal Rust thunk"),
					Rust, Rust ? nullptr : TEXT("selected ARurealBenchmarkActor fixture not registered")},
				{EImplementation::UnrealSharp, TEXT("UnrealSharp"), TEXT("UnrealSharp"), TEXT("UnrealSharp managed thunk"),
					Sharp, SharpError},
				{EImplementation::Blueprint, TEXT("Blueprint"), TEXT("Blueprint"), TEXT("K2 bytecode"),
					Blueprint.Get() ? Blueprint->GeneratedClass.Get() : nullptr, Blueprint.Get() ? nullptr : TEXT("K2 fixture construction or compile failed")},
				{EImplementation::FastPath, TEXT("RustFastPath"), TEXT("Rust fast path"), nullptr, nullptr, FastPathUnavailable},
			};
			ON_SCOPE_EXIT
			{
				for (const FFixture& Fixture : Fixtures)
				{
					if (IsValid(Fixture.Actor))
					{
						Fixture.Actor->Destroy();
					}
				}
			};
			FActorSpawnParameters Spawn;
			Spawn.SpawnCollisionHandlingOverride = ESpawnActorCollisionHandlingMethod::AlwaysSpawn;
			Spawn.ObjectFlags = RF_Transient;
			Spawn.bTemporaryEditorActor = true;
			for (FFixture& Fixture : Fixtures)
			{
				if (!Fixture.Unavailable)
				{
					if (!IsValid(Fixture.Class) || !Fixture.Class->IsChildOf(AActor::StaticClass())
						|| Fixture.Class->HasAnyClassFlags(CLASS_Abstract | CLASS_Deprecated | CLASS_NewerVersionExists))
					{
						Fixture.Unavailable = TEXT("fixture is not a current concrete actor class");
						continue;
					}
					Fixture.Actor = World->SpawnActor<AActor>(Fixture.Class, FTransform::Identity, Spawn);
					if (!IsValid(Fixture.Actor) || Fixture.Actor->GetClass() != Fixture.Class)
					{
						Fixture.Unavailable = TEXT("fixture actor could not be spawned on the exact class");
					}
				}
			}

			for (const FScenario& Scenario : Scenarios())
			{
				TMap<EImplementation, FResult> Results;
				for (FFixture& Fixture : Fixtures)
				{
					Results.Add(Fixture.Kind, MeasureFixture(Fixture, Scenario));
				}
				// 保留既有字符串配对门槛，且任何对端都不以缺失的原生对照申报可比数据。
				FResult& Native = Results.FindChecked(EImplementation::Native);
				if (Scenario.Workload == EWorkload::StringIdentity && !Native.Reason && Results.FindChecked(EImplementation::Rust).Reason)
				{
					Native = FResult::NotRun(TEXT("matched generated Rust FString result unavailable"));
				}
				for (const FFixture& Fixture : Fixtures)
				{
					FResult& Result = Results.FindChecked(Fixture.Kind);
					if (Native.Reason && !Result.Reason)
					{
						Result = FResult::NotRun(TEXT("matched native C++ result unavailable"));
					}
					const bool bColdMeasured = Report.Add(Scenario, Fixture, Result, true);
					const bool bHotMeasured = Report.Add(Scenario, Fixture, Result, false);
					const bool bRequired = Fixture.Kind == EImplementation::Native
						|| (Fixture.Kind == EImplementation::Rust && (bDedicatedRust || Scenario.bLegacyRust))
						|| (Fixture.Kind == EImplementation::Blueprint && Scenario.bBlueprint)
						|| (Fixture.Kind == EImplementation::UnrealSharp && bRequireSharp);
					if (Test && bRequired)
					{
						Test->TestTrue(FString::Printf(TEXT("%s %s cold/hot measured: %s"), Fixture.Key, Scenario.Key,
							Result.Reason ? Result.Reason : TEXT("see Benchmark.tsv")), bColdMeasured && bHotMeasured);
					}
				}
			}
			Report.Markdown += Report.Cold;
			const uint64 FastPathHits = Rureal::Interop::GetFastPathHits() - FastPathHitsBefore;
			const uint64 FastPathAttempts = Rureal::Interop::GetFastPathAttempts() - FastPathAttemptsBefore;
			const bool bFastPathObserved = FastPathHits != 0 || FastPathAttempts != 0;
			Report.Markdown += FString::Printf(
				TEXT("\n## Fast-path route evidence\n\n- Direct hits during capture: %llu; attempts: %llu.\n")
				TEXT("- No generated direct binding is measured here, so generic and fast-path cost are not compared; an un-attributed hit invalidates this run rather than being folded into a generic row.\n"),
				static_cast<unsigned long long>(FastPathHits), static_cast<unsigned long long>(FastPathAttempts));
			if (bFastPathObserved)
			{
				UE_LOG(LogRurealEditor, Error,
					TEXT("Stack benchmark: observed un-attributed fast-path activity (%llu hit(s), %llu attempt(s)); no fast-path row can claim it."),
					static_cast<unsigned long long>(FastPathHits), static_cast<unsigned long long>(FastPathAttempts));
				if (Test)
				{
					Test->AddError(TEXT("Fast-path counters changed without a fast-path workload; generic rows cannot claim that activity."));
				}
				Report.Markdown += TEXT("- **Invalid capture:** direct fast-path activity was observed outside a fast-path row.\n");
			}
			if (!Publish(MarkdownPath, Report.Markdown) || !Publish(TsvPath, Report.Tsv))
			{
				UE_LOG(LogRurealEditor, Error, TEXT("Stack benchmark: report publication failed."));
				return false;
			}
			if (Test)
			{
				FString Markdown, Tsv;
				Test->TestTrue(TEXT("Markdown contains this run's complete tables"),
					FFileHelper::LoadFileToString(Markdown, *MarkdownPath) && Markdown == Report.Markdown);
				Test->TestTrue(TEXT("TSV contains this run's complete matrix"),
					FFileHelper::LoadFileToString(Tsv, *TsvPath) && Tsv == Report.Tsv);
				Test->AddInfo(TEXT("Optional NotRun rows are not coverage. See Benchmark.tsv; this checks dispatch, not the performance budget."));
			}
			return !bFastPathObserved;
		}
	}
}

IMPLEMENT_SIMPLE_AUTOMATION_TEST(
	FRsBenchmarkAutomationTest,
	"Rureal.Benchmark",
	EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

bool FRsBenchmarkAutomationTest::RunTest(const FString& Parameters)
{
	(void)Parameters;
	using namespace Rureal::Benchmark;
	if (!TestTrue(TEXT("current reports published"), Rureal::Benchmark::Run(this)))
	{
		return false;
	}
	FString Tsv;
	if (!TestTrue(TEXT("read structured benchmark"), FFileHelper::LoadFileToString(Tsv, *ReportPath(TEXT("Benchmark.tsv")))))
	{
		return false;
	}
	TArray<FString> Lines;
	Tsv.ParseIntoArrayLines(Lines);
	if (!TestEqual(TEXT("two phases for each scenario and implementation"), Lines.Num(), 1 + 2 * 5 * Scenarios().Num()))
	{
		return false;
	}
	TestEqual(TEXT("M6-02 header"), Lines[0], FString(Header));
	TSet<FString> Keys;
	for (int32 Index = 1; Index < Lines.Num(); ++Index)
	{
		TArray<FString> Fields;
		Lines[Index].ParseIntoArray(Fields, TEXT("\t"), false);
		if (!TestEqual(TEXT("TSV column count including empty fields"), Fields.Num(), 12))
		{
			return false;
		}
		const FString Key = Fields[1] + TEXT("/") + Fields[2] + TEXT("/") + Fields[3];
		TestFalse(TEXT("unique case and phase"), Keys.Contains(Key));
		Keys.Add(Key);
		const bool bCold = Fields[3] == TEXT("cold");
		TestTrue(Key, !Fields[0].IsEmpty() && (bCold || Fields[3] == TEXT("hot")));
		if (Fields[10] == TEXT("NotRun"))
		{
			TestTrue(Key, Fields[4].IsEmpty() && Fields[5].IsEmpty() && Fields[6].IsEmpty() && Fields[7].IsEmpty() && !Fields[11].IsEmpty());
		}
		else
		{
			const double P50 = FCString::Atod(*Fields[6]);
			const double P95 = FCString::Atod(*Fields[7]);
			const bool bCountersBlank = Fields[8].IsEmpty() && Fields[9].IsEmpty();
			const bool bCountersNumeric = !Fields[8].IsEmpty() && !Fields[9].IsEmpty()
				&& Fields[8].IsNumeric() && Fields[9].IsNumeric()
				&& FCString::Atoi64(*Fields[8]) >= 0 && FCString::Atoi64(*Fields[9]) >= 0;
			const bool bCountersValid = bCountersBlank ? !Fields[11].IsEmpty() : bCountersNumeric;
			TestTrue(Key, Fields[10] == TEXT("Measured") && bCountersValid
				&& Fields[4] == FString::FromInt(bCold ? 1 : SampleCount) && Fields[5] == FString::FromInt(bCold ? 1 : Iterations)
				&& P50 > 0 && P95 >= P50 && FMath::IsFinite(P95) && (!bCold || P50 == P95));
		}
	}
	return !HasAnyErrors();
}

void RurealRunStackBenchmark()
{
	Rureal::Benchmark::Run(nullptr);
}

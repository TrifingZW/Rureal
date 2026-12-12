# M6-01：同语义 Editor 调度与配套成本采集

这是采集入口，不是性能结论。不要从不同机器、不同目标、不同优化设置或不同负载的绝对耗时推导桥接开销。所有命令均供后续显式采集使用。

## 接入夹具

- **原生与 K2**：随 `RurealEditor` 正常走 UHT/UBT。`ARsBenchmarkNativeActor` 不允许派生蓝图。基准在瞬态包中为另一个父类 `ARsBenchmarkBlueprintBase` 创建函数图并编译，不保存资产，不使用原生转发节点。需要能创建临时 Actor 的编辑器世界。不要与 PIE、热重载或另一次采集并发。
- **Rust**：[`../Fixtures/Benchmark/Cargo.toml`](../Fixtures/Benchmark/Cargo.toml) 是可选的独立 `cdylib`，[`lib.rs`](../Fixtures/Benchmark/lib.rs) 使用正式 `#[entry]`、`#[uclass]`、`#[ufunction]`。先完成目标的 UHT 导出，再从插件 `Rust/` 工作目录对同一项目投放，例如当前项目的 Win64 x64 Development Editor：

  ```text
  rtk proxy cargo xtask stage --manifest ../Build/Fixtures/Benchmark/Cargo.toml --package rureal_benchmark --project ../../.. --target RurealExampleEditor --target-type Editor --configuration Development --platform Win64 --architecture x86_64 --versioned
  ```

  更换项目必须相应更换目标；需要显式指定语料时用 `RUREAL_REFLECTION_DIR` 指向该目标的实际分片目录。沿用生产清单、架构、收据、ABI 与加载顺序规则，不手工复制 DLL 或改清单。只投放到基准用的 Editor 项目。完整重新启动后优先选择 `ARurealBenchmarkActor`。只有未指定 `-RurealBenchmarkRequireRust` 且专用类未注册时才允许整类回退到已注册的 `ATestRustActor`，不按函数混用实例。身份的 `rust` 是本轮选定的目标类名，不证明类已加载；没有可用类时仍以专用类为目标，所有 Rust 行写 `NotRun` 和原因。
- **UnrealSharp**：在项目已有的 UnrealSharp 游戏脚本 `.csproj` 中，用 `Compile Include` 链接插件的 [`RurealSharpBenchmarkActor.cs`](../Fixtures/Benchmark/RurealSharpBenchmarkActor.cs)，路径相对该 `.csproj`。不要加入 `Rureal.Automation.csproj`。按项目正常的 UnrealSharp 生成、编译、部署、加载流程启动。只查找已加载且唯一的 `UCSClass`：`RurealSharpBenchmarkActor_C` 或启用命名空间后的 `RurealBenchmarks_RurealSharpBenchmarkActor_C`；还要求函数确实是 `UCSFunctionBase`。没有可用程序集时记录 `NotRun`，采样器不会创建或修改托管工程。
- 插件忽略规则只放行 `Build/Fixtures/Benchmark/` 下的 `Cargo.toml`、`lib.rs` 和 `RurealSharpBenchmarkActor.cs`，不放行该目录中的锁文件、编译输出或缓存。

## 调度报告

控制台 `rureal.BenchmarkScriptStacks` 与自动化 `Rureal.Benchmark` 共用采集实现。自动化要求原生、四组已提供 K2 以及旧 Rust 五组均有数据；专用 Rust 或 UnrealSharp 类出现后相应十组均要求实测。严格采集时给编辑器传入 `-RurealBenchmarkRequireRust -RurealBenchmarkRequireSharp`，使缺失的专用程序集也成为自动化错误。自动化检查报告和调度正确性，不给未覆盖的场景或性能预算发放通过结论。

| TSV workload | 每次 `ProcessEvent` 的语义 | 旧 Rust | K2 图 |
|---|---|---|---|
| `noop` | `BenchmarkNoop()`；要求同一实例有成功的恒等调用 | 有 | 有 |
| `i32_identity` | `BenchmarkValue(7)` 原样返回，K2 重写父事件保留返回方向 | 有 | 有 |
| `i32_ref` | `BumpI32` 从 7 开始，引用跨调用累加，样本间重置 | 有 | — |
| `i32_out` | `WriteOutI32` 纯 out 写 `0x5A5A` | 有 | 有 |
| `fstring_identity` | `BenchmarkString` 按值传入、原样返回 | 有 | — |
| `fstring_out` | `BenchmarkStringOut` 按值传入，写到独立纯 out | — | 有 |
| `i32_mixed` | `BenchmarkMixed` 将输入异或到引用，按位取反写 out，再把输入与 out 异或返回 | — | — |
| `matrix_identity` | `BenchmarkMatrix` 按值往返 16 个不同的 double；不是含对象引用的任意结构体 | — | — |
| `string_array_ref` | `BenchmarkStrings` 反转含两种非空文本和空串的数组引用 | — | — |
| `batch_i32_ref_64` | `BenchmarkBatch` 一次调用原位递增 64 个整数；单位为整批，不是每元素 | — | — |

`Native`、专用 `Rust`、`UnrealSharp` 提供十组同名实例方法。输入、回写槽、返回值和 Rust 跳板成功计数在计时外检查。字符串在 ASCII 与含中文及补充平面字符的文本间交替；原有 `fstring_identity` 仍要求原生和 Rust 配对成功。无参空函数本身无可观察结果，原生、C# 和 K2 没有逐调用体内计数。K2 没有等价图的条目、缺失或签名不符的夹具、检查失败及无法独立观测的 `RustFastPath` 均保留 `NotRun` 和原因。不拿直接绑定的其它函数作替代。

- `cold` 为本轮该端该函数的首次类内查找及新建槽布局检查，1 样本 × 1 次，P50=P95。类已加载，不清除 UE 内部缓存，不代表进程冷启动、程序集加载、JIT 或首次函数体执行。
- `hot` 先探测再预热 200 次，11 样本 × 1000 次。P50/P95 是每样本平均 ns/call 的最近秩分位数，Markdown 同列范围。计时包含循环、`ProcessEvent`、跳板或 VM、编组和函数体，不含夹具生成、参数准备、布局解析和结果核对。
- 同一次写出 `Saved/Rureal/Benchmark.md` 和最后发布的 `Saved/Rureal/Benchmark.tsv`（UTF-8、字面制表符、保留末尾空列）。每次运行会替换上次报告，跨进程需串行并立即归档。`identity` 精确顺序为 `machine=…;ue=…;platform=…;arch=…;configuration=…;target=…;project=…;rust=…;suite=2`。`--suite2-identity` 使用事先确认的完整值，不能从候选筛选场景。10 个负载 × 5 种实现 × `cold`/`hot` 共 100 行，缺测也要保留对应键。
- `Measured` 只表示该阶段确有可用计时，不表示达标。没有覆盖 UE/Rust/CLR 的分配与实际复制跟踪时两列留空；不把参数大小、内存净变化或预分配帧数当成真实计数。预算端应保留缺失项的阻断，不能删除 `NotRun` 行或把未知值填成 0。
- 固定并另存 UE Build ID、编译器选项、Cargo profile/feature/环境覆盖、C# 配置与 JIT 策略、两库修订、投放收据和日志。`Development Editor` 不保证三端优化一致；现有 `xtask` 为该目标选 debug/dev，不允许 `--release` 配 `Development`。没有同优化级别证据前不要给出横向性能结论。

## 可选成本采集

[`MeasureBenchmarkCosts.py`](MeasureBenchmarkCosts.py) 复用同目录 [M6-02](RurealBenchmarkBudget.zh-CN.md) 的 TSV 列定义、格式解析与 `suite=2` 清单，不调用冻结或比较入口。需要 Python 3.10+、已缓存依赖、工作区 `Cargo.lock`、`rustfmt`、可用的 MSVC 工具链和全新输出目录。显式入口为 `rtk proxy python -B Build/Scripts/MeasureBenchmarkCosts.py`（插件根目录），参数：

- `--project`：当前插件所在项目的 `.uproject`。先在同机完成上述专用 Rust 基准，不重用旧捕获。
- `--reflection`：对应已投放 `rureal_benchmark` 的 Editor UHT 分片目录。脚本核对清单身份、DLL 哈希、分片集合及聚合哈希，将分片复制到独立证据目录。不要在采集中改动源码、包体、配置或部署。
- `--source-revision`：调用方记录的完整小写源码提交 ID（40/64 位十六进制）。脚本不替调用方证明工作树干净，亦不能从时间戳证明进程实际加载了某份 DLL。
- `--output`：项目与 Cook 报告目录之外的全新目录；每次使用不同目录，不清理原有缓存。
- `--cook-report`：同项目、同 UE 版本和配置的配套 **Game** `cook-package-evidence.json`，由现有 `Invoke-Win64CookPackageEvidence.ps1` 生成，且归档仍在原位。核对成功状态、目标、可执行文件、清单、脚本库和内容归档哈希后统计整个目标归档的逻辑文件字节数，包括符号及其它随包文件。不是压缩下载体积、Editor 包或插件增量大小。缺失或不匹配时成本行 `NotRun`，退出非零，不编造包体。游戏项目未提供配套打包证据时仍可查看已采集步骤。

每轮在成本采集开始时记录 `run_id` 和 UTC 秒。`--run` 的两个输入是同一目录的 `Benchmark.tsv` 和 `Cost.tsv`（单数）。保留原始基准字节及其 SHA-256，包括 BOM 和换行；不规范化、不删行。接受合规的 `NotRun` 和空计数器供记录，不将其视作预算通过。预检失败可能没有成本收据，不能沿用上轮文件。

**当前仅能采集部分成本，`Cost.tsv` 为 `NotRun`，退出码 2。** 可用的空输出绑定生成时间写入 `generate_full_ms`，核对过的配套 Game 归档大小写入 `package_bytes`。以相同输入再次 `xtask generate` 和 Cargo `fresh=true` 只说明无变化复跑；首次 `cargo build -p rureal-engine` 还包含 build.rs 重复生成。三者的实际墙钟区间、命令、日志摘要、退出码仅作 `Evidence.json` 旁证，`generate_incremental_ms`、`compile_full_ms` 和 `compile_incremental_ms` 留空。需要规定同一真实增量编辑并分离生成与编译区间后才可补齐，不能填零或相减估算。脚本不运行 UBT、UHT、编辑器、投放或打包。

`Target.json` 和 `Evidence.json` 的文件摘要分别绑定目标与本轮旁证。自动采集的目标信息不能替代事先评审的电源策略、各端优化与运行时设置、增量编辑及打包范围。证据目录包含快照和隔离编译缓存，不作为源码入库。即使未来成本齐全，`RustFastPath` 等缺测行及小帧热调用分配未知仍会阻断预算。

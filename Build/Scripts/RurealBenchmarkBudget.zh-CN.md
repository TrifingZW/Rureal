# M6-02：冻结实测预算，检查新采样

[RurealBenchmarkBudget.py](RurealBenchmarkBudget.py) 仅用 Python 3.10+ 标准库，离线读取证据，不调用 UE、UBT、UAT、Cargo 或网络。它既不是采样器，也不附带任何实测值或预置性能预算。`freeze` 在优化前执行；`check` 不写预算，也不用候选数据重新估计噪声。

**当前接线状态：不能称为通过。** [M6-01 生产端](../../Source/RurealEditor/Private/Diagnostics/RsBenchmark.cpp) 的 `suite=2` 有留空的计数器和明确的 `NotRun`（例如尚无独立快路）。缺少小帧堆分配实测、等价夹具或下述成本记录时，应得到 `Blocked`，不是 `Passed`。不能用 Markdown、路线图中的一次结果、零填充或删除行补齐。此工具不改变 G2/G3 或发布状态。

## 工作流和接口

1. 先评审目标、场景、测量方法和采样轮数。固定机器、引擎、优化级别和输入；一次只测一个目标。在同一优化前源码版本上独立采集 **5–32 轮**。每轮保存原始 `Saved/Rureal/Benchmark.tsv` 的独立副本；同步生成独立的成本 TSV，另存原始证据。生产端会重写固定路径，下一轮前先归档。轮数是独立运行次数，不能将同一轮的内层样本拆成多轮。
2. `freeze --suite2-identity IDENTITY --budget FILE --run BENCHMARK COST ...`，每轮重复一对 `--run`。其他套件可用 `--plan PLAN` **代替** `--suite2-identity`。`IDENTITY` 来自事先确认的目标而非临时从候选推断。预算文件置于证据目录，不放在插件内。检查 `result`、每项实测序列、异常和 `budget_sha256`，将摘要连同工具版本、目标、基线版本和评审记录固定在候选无权修改的位置。**不要在检查时对收到的预算临时求摘要充当已批准值。**
3. 冻结后再优化。同一目标、同一测量方法、同一候选源码版本独立重采 **3–32 轮**。`check --budget FILE --budget-sha256 APPROVED_SHA256 --run BENCHMARK COST ...`。候选阶段不再传清单或宽限值。只在退出码为 0 且本次 `mode=check, result=Passed` 时接受本范围的比较；另存本次 stdout JSON、原始 TSV 与旁证。每个组合单独冻结，不能混合 Editor 与 Game、不同配置或不同优化级别的结果。

从项目根使用 PowerShell 的调用示意（仅说明，未执行）。约定已设置环境变量 `RUREAL_EVIDENCE`（现有证据目录）、`RUREAL_BENCHMARK_IDENTITY`（完整身份）和检查阶段的 `RUREAL_APPROVED_BUDGET_SHA256`（外部已批准摘要）。下列子目录名只是归档约定；没有自动扫描或挑选较快的轮次。`rtk proxy` 只透传命令，解析报告时保留原始 stdout 和退出码。

```powershell
$tool = 'Plugins/Rureal/Build/Scripts/RurealBenchmarkBudget.py'
$root = $env:RUREAL_EVIDENCE
$budget = Join-Path $root 'BenchmarkBudget.json'
$before = foreach ($n in 1..5) {
    '--run'; (Join-Path $root "before/$n/Benchmark.tsv"); (Join-Path $root "before/$n/Cost.tsv")
}
rtk proxy python -B $tool freeze --suite2-identity $env:RUREAL_BENCHMARK_IDENTITY --budget $budget @before
```

```powershell
# 另一个阶段：重新设置上面的 $tool、$root、$budget，使用评审固定的摘要。
$after = foreach ($n in 1..3) {
    '--run'; (Join-Path $root "after/$n/Benchmark.tsv"); (Join-Path $root "after/$n/Cost.tsv")
}
rtk proxy python -B $tool check --budget $budget --budget-sha256 $env:RUREAL_APPROVED_BUDGET_SHA256 @after
```

## 三种输入

均为严格 UTF-8，可带一个 BOM，LF 或 CRLF；下列首行的分隔符是实际 tab。区分大小写，不解释 CSV 引号，不容忍填充空白、控制字符、空行、额外列或重复键。每份 TSV 最多 256 KiB、1024 条数据行。数值使用 ASCII 十进制，禁止符号、指数、分组符、前导零、`NaN`、`Inf`、`N/A` 或区域化小数。定点数最多 15 位整数和 9 位小数；次数为正整数，最大 `2^31-1`。未知数留空，不写 0。`Measured` 的 `reason` 必须为空（保留末尾 tab）；未执行写 `NotRun` 及具体原因，不能据此放行。

### M6-01：每轮一份原始 Benchmark.tsv

```tsv
identity	workload	implementation	phase	samples	iterations	p50_ns	p95_ns	allocs_per_call	bytes_copied_per_call	status	reason
```

- `identity` 全文逐行相等。每个 `(workload, implementation)` 必须同时有且仅有一条 `cold` 和一条 `hot`，均为 `Measured`。冷解析为 `1 × 1`，`P50 = P95 > 0`，不混入热预算。热调用 `0 < P50 ≤ P95`，样本数、每样本调用次数必须精确符合清单；P95 是生产端每次运行的样本均值的最近秩分位数，不是跨轮重新拼接的百分位数。批量以一整批为一次调用。
- `allocs_per_call`、`bytes_copied_per_call` 已测时必须非负。每个 `small` 热行必须实测 `allocs_per_call`，覆盖预热后所有计时调用的额外堆分配；计数范围、预热和排除项固定，**只有精确零次才能报零**。不能用内存净增长、帧大小估算、减去另一个实现的分配量或将微小正数四舍五入为零。需要 M6-01 补齐计数器及其证据。
- 冷行分配、非小帧分配及拷贝量不是本项的阈值。它们留空时在 `unknownCounters` 中列出 `[workload, implementation, phase, counter]`，不视为测得或通过；两阶段任何一轮改变计数覆盖都阻断。`contextOnly` 标明不设预算的上下文，不能用这里的 `Passed` 代替 M6-01 完整度验收。

### 范围：内置 suite=2 或优化前评审的 Plan.tsv

`--suite2-identity` 接受 `machine=…;ue=…;platform=…;arch=…;configuration=…;target=…;project=…;rust=…;suite=2` 的原始单字段值。内置清单为 `Native / Rust / UnrealSharp / Blueprint / RustFastPath` 与以下 10 个工作负载的笛卡尔积，热采样 `11 × 1000`，共 100 条冷/热记录。未提供等价实现须单列 `NotRun`，也会阻断冻结。新场景或实际快路命中必须先由采样端确认语义并同步更新清单，不能把未命中快路的回退记为快路实测。

- `small`：`noop`、`i32_identity`、`i32_ref`、`i32_out`、`i32_mixed`。
- `other`：`fstring_identity`、`fstring_out`、`matrix_identity`、`string_array_ref`、`batch_i32_ref_64`。

自定义清单必须事先审定完整分母，不能从“这轮测到了哪些”推导：

```tsv
identity	workload	implementation	frame	hot_samples	hot_iterations
```

每个场景一行（最多 512），`frame=small|other` 同负载一致，至少一个小帧，已知小帧不能降级。热样本数至少 11，每样本至少 1000 次。`suite=2` 用自定义文件也必须覆盖同一矩阵和分类。其他套件的身份为非空、非占位的稳定目标标识，调用者负责核查清单的语义与完整性。只对该清单声明结果，不外推。

### 独立成本：每轮一份 Cost.tsv，精确一行数据

```tsv
identity	target_sha256	source_revision	run_id	captured_utc	benchmark_sha256	evidence_sha256	generate_full_ms	generate_incremental_ms	compile_full_ms	compile_incremental_ms	package_bytes	status	reason
```

由构建/打包采集方写，不修改原始 Benchmark.tsv。不能把一次构建复制到多轮，也不能从运行时计时推算。来源记录和计时区间必须在采样前确定：

| 字段 | 记录规范 |
| --- | --- |
| `identity` | 原样绑定本轮 Benchmark.tsv 的目标身份和清单。 |
| `target_sha256` | 所有轮相同。对固定目标说明文件原始字节做 SHA-256。说明中固定机器/OS/CPU/电源策略、UE Build ID/UHT、平台架构、模块和工具链、Cargo target/profile/features、各实现优化/运行时设置、等价夹具与输入、预热、计数口径、线程数、缓存与清理策略、增量编辑、打包目标和文件范围。排除本轮 ID、时间、被优化的源码版本。若 Editor 采样关联 Game 归档，明确固定这一对目标及理由，不把 Editor 结果当成 Game 性能。 |
| `source_revision` | 干净源码快照的完整 40 或 64 位十六进制提交 ID；每阶段内部必须相同，可跨阶段改变。多仓库的其余版本及构建产物摘要写进旁证。 |
| `run_id`, `captured_utc` | 每轮独立分配非零 32 位十六进制 ID；开始采集时记录 UTC 秒 `YYYY-MM-DDTHH:MM:SSZ`，时钟同步。时间不得重复、未来或跨错阶段：基线开始时间严格早于冻结，候选开始时间严格晚于冻结；边界预留整秒。 |
| `benchmark_sha256` | 同轮原始 Benchmark.tsv 的 SHA-256，包含 BOM 和换行，工具实际核对。 |
| `evidence_sha256` | 每轮独立的原始证据清单文件 SHA-256。随附清单绑定本轮 ID、时间、版本、目标、Benchmark.tsv 摘要、命令、原始日志及哈希、退出码、单调时钟区间、计数器证据和包文件清单；不包含 Cost.tsv 自身以免循环引用。所有摘要和 ID 均为小写非全零十六进制，SHA-256 长度 64。 |
| `generate_full_ms`, `generate_incremental_ms` | 正毫秒。分别记录从规定空输出开始的全量 UHT/绑定生成，及同一规定编辑后的增量生成墙钟时间。固定起止命令和缓存状态，不把 no-op、跳过或失败记为 0。 |
| `compile_full_ms`, `compile_incremental_ms` | 正毫秒。相应生成后固定 UBT/Cargo 编译及链接范围，从命令开始至成功退出的墙钟时间；用同样的全量初态和增量编辑。分段记录避免与生成重复计时，不累加并行子任务 CPU 时间。若 `compile_full_ms` 无法与 build.rs/UBT 生成隔离，必须留空并阻断；**不能把含生成的全量构建时间当作编译成本**。 |
| `package_bytes` | 成功打包后全新交付目录内所有交付文件的逻辑字节数之和（含可执行文件、库、容器和清单；不跟随链接、不重复计数，按固定策略处理符号/调试文件）。附排序的相对路径、字节数和摘要。正整数、最大 `2^63-1`，不是文件数、磁盘占用、DLL 大小或 `.pak` 单项。 |
| `status`, `reason` | 任一环节缺失或不成功则 `NotRun` 并说明原因。仅全部真实完成才可写 `Measured`，所有成本均为必填。现有 [Cook/Package 证据](Win64CookPackageEvidence.md) 可供定位产物，不等于已采集上述指标。 |

工具检查标识、目标摘要的一致性及证据摘要的格式/唯一性，**不读取或认证外部目标文件、构建日志、堆栈和包清单**。采集方与评审必须核实原件、版本、同语义、时间及独立性。摘要不是签名。工具还拒绝重复的原始基准摘要和经去除 BOM、排序、数值规范化后的整组热 P50/P95 相同的轮次（即使只改了冷数据、成本或 ID）；精度不足以区分独立轮次时需改进采样，不要手改数字。复测无状态，不跨不同 `check` 调用登记历史；发布方需保存和核对当次证据。

## 预算算法和报告

- **每个热场景分别**取各轮 P95；四项生成/编译耗时也分别处理。令 `m = median(x)`，`MAD = median(|x − m|)`。全距超过 `m × 0.05` 视为基线不稳定，整组阻断、排查后重采。这个 5% 是拒收嘈杂输入的上界，**绝不是允许回退 5%**。冻结上限为 `min(max(x), m + MAD)`，噪声为上限减 `m`；只取一份未经放大的实测中位绝对偏差，零波动没有保底宽限，单次慢离群值不能直接成为预算。该规则是保守门槛，不是置信区间或显著性检验。
- **包体**要求基线字节数一致，上限即该值。**小帧**上限始终为零，不从基线分配量学习额度。基线已分配时仍可保存带债务的优化前证据，明确 `FrozenWithDebt`、非零退出，复测必须消除。缺测不属于可保存的债务。
- 使用十进制定点比较，每轮、每指标均须 `实际值 ≤ 上限`；不平均抵消、不跨实现比较、不剔除慢轮。`metrics` 的数组顺序分别对应按时间排序的基线和候选 `runs`；测量以十进制字符串发布，避免 JSON 浮点损失。超限 `issues` 给出定位、轮次、实测、阈值、差额、原因、`nextAction` 及 `requiredEvidence`；热行附同轮 `hotContext`。`requiredEvidence` 只是定位瓶颈所需的外部材料清单（分配堆栈、缓存未命中、编组热点、重生成理由、编译单元、包体清单），不是已采集证据，工具也不核实这些原件；不得用总耗时断言根因。超支需关联 M6-03/M6-04 后续工作，不勾选 M6-02。无债务的既有预算不因该字段改变；带 `issues` 的预算需按本版重新冻结后才能比较。
- 预算文件包含原始清单及全部基线 TSV、摘要、策略版本、冻结时间和派生指标。读入时先核对外部固定摘要，再从原文重算并逐字节比对规范 JSON，拒绝编辑阈值、重复键、换策略或注入字段。`freeze` 使用同目录临时文件和硬链接原子创建（需支持硬链接的本地文件系统，目录预先存在；预算上限 64 MiB）。同路径相同输入重跑复用原时间，不改写；不同内容拒绝覆盖。目标、方法或范围变化需单独评审并建立新基线，不因候选过慢临时重冻。

| 退出码 | 结果 | 含义 |
| --- | --- | --- |
| 0 | `Frozen` / `Passed` | 前者仅表示预算已冻结；后者才是本次新采样在指定范围内达标。 |
| 1 | `FrozenWithDebt` / `Regressed` | 已记录但存在小帧基线债务，或候选任一轮超限；均不是通过。 |
| 2 | `Blocked` | 缺失、不可比、格式/身份/完整性不符、采样不足、噪声失稳或 I/O 失败。命令行用法错误由 argparse 在 stderr 报告；不可把缺少本次报告当通过。 |

[离线用例源码](test_RurealBenchmarkBudget.py) 仅用 `unittest`、临时目录和合成数据；未来获准后可从项目根用 `rtk proxy python -B Plugins/Rureal/Build/Scripts/test_RurealBenchmarkBudget.py` 单独执行。它不提供可发布证据，不启动编辑器或构建。

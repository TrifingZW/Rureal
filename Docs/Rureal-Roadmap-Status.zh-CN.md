# Rureal 路线图状态与剩余计划

- 更新时间：2026-12-14
- 适用目标：Win64 / UE 5.8.4 Development Editor
- 项目范围：当前目标是跑通；只支持 Windows x64（Win64），其它平台不在计划之内。
- 事实源：[Rureal 互操作层与代码生成路线图](Rureal-Interop-Codegen-Roadmap.zh-CN.md) 及其 §4 验收记录
- 本文是状态汇总，不是第二套认证或版本事实源；结论以路线图 §4、`Docs/Baseline.zh-CN.md` 和实际运行日志为准。

## 0. 项目范围决定（2026-12-14）

- 当前交付目标是**跑通**：Win64 构建、加载、脚本执行、网络、PIE、卸载/重载和内容链路可运行。
- 支持平台：**Windows x64（Win64）**。
- Mac、Linux、LinuxArm64、Arm64（含 Windows Arm64）均**不在计划之内**，记为 `OutOfScope`；不再作为 `M5-05` 的阻塞项，也不宣称支持。
- Win64 Client/Server 仍是 Win64 目标，保留在 `M5-05` 的范围内。
- 其它 UE 版本仍为 `NotRun`，不因 Win64 结果外推。

## 1. 当前已验证状态

以下均在该工作树上实际运行，但构建身份必须区分：Editor 175 项、三轮 Benchmark、成本采集与 Cook 证据使用 15:20/15:26 重建的 `M601` 构建（先恢复 562 个 Editor UHT 分片并重新投放 `rureal_benchmark`）；PIE smoke、隔离 Shutdown/Reload、三进程网络和 `RurealCat07` 内容 Catalog 来自此前构建，尚未在该重建上复跑，不能作为最新构建证明。

| 验证 | 结果 | 证据 |
|---|---|---|
| 宿主无关 Rust | 548 passed / 1 ignored（36 suites） | `cargo test --locked --workspace`；`cargo fmt --all -- --check` 通过 |
| Editor 全量自动化 | 175/175，无 `Result={Fail}`/`{Error}`，无 `Invalid capture` | `Saved/Logs/RurealUnifiedValidation20261214M601Cost.log`（15:42，重建后的 M601 构建） |
| 三进程网络场景 | 7/7 PASS：`Delivery`、`Validation`、`Conditions`、`Loss`、`Disconnect`、`ComponentSubobjects`、`DeclaredRpc` | 运行 ID 见路线图 §4 |
| 真实 PIE smoke | PASSED，`instances=1 beginPlay=1 tick=148`，计时器释放，`PIE smoke: PASSED.` | `Saved/Logs/RurealPIESmoke20261214-final2.log` 与 `.evidence.json` |
| 真实 DLL 卸载 × World 销毁 | Shutdown 隔离用例通过，Windows Loader 确认 DLL 消失 | `RO-b4939600dc904fba93606584f45708ae`，`su/result.json` |
| 完整卸载后重新加载/再注册 | PASSED，模块 entry `1 -> 2`、反射世代 `6 -> 7` | `RO-de26b8fc13244f469cdb84657d202745`，`rl/result.json` |
| 内容 catalog 独立夹具 | PASSED，四阶段 Cook，12 次 `generated`、12 次 `unchanged`，`40`–`44` 负控命中 | `C:\Users\TrifingZW\AppData\Local\Temp\RurealCat07` |
| 发布契约预检 | 通过（只读源码/Git 索引） | `Build/Scripts/Test-RurealReleaseContract.ps1` |

已关闭的路线图主项：`M3-06`、`M4-03`、`M4-04`、`M4-05`、`M4-06`、`M5-04`、`M5-05`（Win64-only 范围）。
仍开放：`M6-01`～`M6-06`。G2 的 Win64 范围已随 `M5-05` 收口；G3 未开始。

**当前进度：** `M6-01` 内部可自动部分已完成（三轮采样、全量 175/175、成本实测 `generate_full_ms`/`package_bytes`）；`M6-02` 草案已备但**未批准**；外部 UnrealSharp/RustFastPath 对照、`compile_full_ms`/增量成本、每调用分配/拷贝仍开放；G3 未开始。

## 2. 未完成检查点（共 12 个）

### 2.1 `M5-05` 标准构建、Cook/Package 与冷启动（已按 Win64 收口）

| 检查点 | 结果 | 证据 |
|---|---|---|
| Win64 Editor/Game Development/Shipping | `Passed` | 既有 `D:/Evidence/RurealM505Final3` |
| Win64 Client/Server | `Unsupported` | UBT：`Client/Server targets are not currently supported from this engine distribution.`；`Saved/Logs/AgentBuildClientDev.log`、`Saved/Logs/AgentBuildServerDev.log` |
| Editor Shipping | `Unsupported` | UE 不支持 Editor Shipping |
| Editor Cook/Package | `NotApplicable` | Editor 不是打包目标 |
| Mac/Linux/Arm64 | `OutOfScope` | 2026-12-14 项目范围决定 |

`RurealReleaseTargetMatrix.ps1` 与 `Test-RurealTargetSupport.ps1` 已按这些状态更新并通过。

### 2.2 `M6-01` 完整性能基线

| 检查点 | 缺口 | 阻塞类型 |
|---|---|---|
| `M6-01` 主项 | 同机、同 UE、同函数和值、同优化级别的完整基线 | 外部对照 + 实测 |
| 子项 | UnrealSharp 等价实现、冷/热分层、out/ref、字符串、容器、复杂结构、批量、增量构建与包体成本 | 外部工程 + 测量设计 |
| 子项 | C++/Rust 已同 `ProcessEvent` 计时；Blueprint 已覆盖 5/10，缺 `i32_ref`、`i32_mixed`、`matrix_identity`、`string_array_ref`、`batch_i32_ref_64`；UnrealSharp/快路仍为 N/A | 部分夹具缺失 + 外部工程 |

现有基准只覆盖部分原生/Rust 调度负载，不能据此推导完整开销或性能上限。

**2026-12-14 报告实测缺口（`Saved/Rureal/Benchmark.md`）：**

| 维度 | 已覆盖 | 仍缺 |
|---|---|---|
| Native / Rust | 10 个负载的冷/热 P50/P95 | 冷解析仅 1 样本；不构成启动/缓存刷新结论 |
| Blueprint | `noop`、`i32_identity`、`i32_out`、`fstring_identity`、`fstring_out` | `i32_ref`、`i32_mixed`（K2 无法等价写回 ref）、`matrix_identity`（`FMatrix` 不是 BlueprintType）、`string_array_ref`、`batch_i32_ref_64`（无可证明等价的 K2 数组变更夹具） |
| UnrealSharp | 无 | 全部 10 个负载 N/A；需外部工程/构建 |
| RustFastPath | 无 | 全部 N/A；需同语义 `ProcessEvent` 负载 |
| 每调用分配/拷贝 | 无 | `allocs_per_call`、`bytes_copied_per_call` 为空列 |
| 构建/包体 | `MeasureBenchmarkCosts.py` 已实测：`generate_full_ms=11809.284`、`package_bytes=1112687327` | `compile_full_ms` 无隔离区间；`generate_incremental_ms`/`compile_incremental_ms` 缺可证明无效化的追加编辑。收据 `Saved/Evidence/M601/CostRun3`：`Cost.tsv` `824d45771d9230d48580a628e7f8bbdeaf37af64b433134453bb2aac4067278f`、`Target.json` `f0fdb8ee24eef26f16344937b31f5ee3d9c423f68fd5ac195ff032189f3b9f60`、`Evidence.json` `485c22e776f8dfbe0467e6eab9effe2fd1d6df8054f5e04120ed4587181eebf9` |

**多轮采样（2026-12-14，重建后的 M601 构建）：** 串行运行 3 轮 `Rureal.Benchmark`（每轮 11×1000 热样本，冷样本固定 1），日志 `Saved/Logs/RurealBenchmarkRound{1,2,3}.log`，归档与完整逐负载表 `Saved/Evidence/M601/Rounds.md`（`e46eb9463801e21b008f0c45373acaf021cddf66345782ab08608ccdca8203c2`）/`Rounds.json`（`f8dfec07177c9c96e082d74565fa189ede26849f02c80d16146e4268b25ba421`）。代表合并值：Native no-op 173.1–178.8/180.5–196.3 ns、Rust no-op 640.7–656.1/682.5–732.8 ns、Native i32_identity 189.1–191.6/203.6–302.6 ns、Rust i32_identity 795.9–837.0/851.0–929.5 ns、Blueprint fstring_identity 456.6–483.9/466.8–562.4 ns（每轮 P50/P95 的合并范围）；冷样本轮间只作 1 样本分布，不是进程冷启动。

**成本采集：** `MeasureBenchmarkCosts.py` 实跑成功（`run_id=18986f97489c46b6951e0eb8f11f4182`，退出码 2 = 无增量编辑对时的契约结果），收据 `Saved/Evidence/M601/CostRun3`；`Cost.tsv`/`Target.json`/`Evidence.json` SHA-256 分别为 `824d45771d9230d48580a628e7f8bbdeaf37af64b433134453bb2aac4067278f`、`f0fdb8ee24eef26f16344937b31f5ee3d9c423f68fd5ac195ff032189f3b9f60`、`485c22e776f8dfbe0467e6eab9effe2fd1d6df8054f5e04120ed4587181eebf9`。实测 `generate_full_ms=11809.284`、`package_bytes=1112687327`（Game Cook 报告 `D:/Evidence/RurealM601CostCook6/cook-package-evidence.json`，`cookPackage=Passed`、`uatExitCode=0`）。`compile_full_ms` 按契约保持空白；`generate_incremental_ms`/`compile_incremental_ms` 因 UHT 分片是不可追加扩展的单个 JSON 文档而未采集（追加空白 `content unchanged`、追加非空白 `trailing characters`，证据 `CostRun3/IncrementalProbe.log`）。未填 0/估算值。此前 `CostRun2` 的“缺 `rureal_benchmark` 清单”原因已不成立，仅作为历史记录。

第一个 `M6-01` 内部切片已完成：Blueprint `FString identity` 已补入并实测。三轮报告（`Saved/Evidence/M601/Rounds.md`/`Rounds.json`，identity `rust=ARurealBenchmarkActor`）的 Blueprint `fstring_identity` 合并 P50/P95 为 **456.6–483.9 / 466.8–562.4 ns**；该 K2 事件使用 `BenchmarkString(const FString&)`，是近似表达，不记为逐字节等价。其余 5 项保留不可比较，不强行造等价。分配/拷贝两列保持空白并逐行记录原因：UE/Core 没有可安全归因到单次 `ProcessEvent` 的分配/拷贝钩子，`MarshalStats`、进程内存差和全局 `GMalloc` 替换都不能冒充整次调用。成本采集已给出 `generate_full_ms` 与 `package_bytes` 实测值，增量生成/编译列因分片格式不可追加而保留空白。下一个切片是外部 UnrealSharp 对照与 FastPath 同语义负载。

### 2.3 `M6-02` 性能预算

| 检查点 | 缺口 | 阻塞类型 |
|---|---|---|
| `M6-02` 主项 | 稳定基线后的噪声带、P95 非回退阈值、小帧零额外分配和构建/包体预算尚未冻结 | 先有基线 + 人工批准阈值 |

**草案（未批准 / 非冻结）：** 已按既有 `derive()` 口径（`m=median`、`MAD`、全距、5% 稳定判定、上限 `min(max, m+MAD)`）从三轮 `Saved/Evidence/M601/Rounds.json`（`f8dfec07…`）生成 `Saved/Evidence/M601/BudgetDraft/M6-02-BudgetDraft-DRAFT-UNAPPROVED.zh-CN.md`。25 个**已测**热场景 = Native/Rust 10 个 workload × 2 实现（20 个严格对端）+ Blueprint 5 个图；其中 `fstring_identity/Blueprint` 是 K2 近似（`BenchmarkString(const FString&)` 与按值 `BenchmarkString(FString)` 不逐字节等价），故**严格等价对端 24 个**。仅 3 个 P95 在 5% 内（`i32_out/Rust` 912.6、`noop/Blueprint` 418.9、`i32_out/Blueprint` 451.6，均为草案上限且可能低于某轮实测基线），**22 个标为“基线不稳定 / 需重采”、不给阈值**。`hot p50_ns` 属 `CONTEXT_ONLY`，仅参考、不进入冻结上限、不因 P50 波动阻断（3 轮下另有 7 个场景 P50 全距超 5%，仅观察）。小帧零分配目标因 `allocs_per_call`/`bytes_copied_per_call` 空白标为未测/阻断；`package_bytes=1112687327` 仅作单项基线。3 轮低于 `freeze` 最低 5 轮（允许 5–32），**未调用 `freeze`/`check`、未生成 `budget_sha256`、未写 Frozen/Passed**；阈值与例外均待开发者批准，`M6-02` 仍未勾选。

**重采样计划（草案 / 未批准）：** `Saved/Evidence/M601/BudgetDraft/M6-02-ResamplePlan-DRAFT-UNAPPROVED.zh-CN.md`。要求至少 5 轮（允许 5–32）、串行低干扰、同一构建身份、每轮立即归档并配独立成本收据，且需重采**全部 22 个**不稳定场景（任一 P95 全距 > `m×5%` 即整组 `Blocked`）；冻结命令只写模板、未执行，轮数与 CPU/电源策略等列为待批项。

### 2.4 `M6-03` 优化

| 检查点 | 缺口 | 阻塞类型 |
|---|---|---|
| `M6-03` 主项 | 调用计划缓存、小帧复用、减少编组分配、容器批量处理；零拷贝借用仍未开放 | 先有基线/预算 + 安全证明 |

现有源码已有部分批量参数与缓存上界，但没有完整收益证明，零拷贝借用缺少连续性/不可重分配证明。

### 2.5 `M6-04` 显式直绑/快路

| 检查点 | 缺口 | 阻塞类型 |
|---|---|---|
| `M6-04` 主项 | 只对实测有收益的高频接口生成直绑或批处理；启用/关闭两态复用同一行为夹具 | 先有基准 + 设计决策 |
| 子项 | 已移除按 Actor 方法名自动注入直绑；自动快路须有完整签名检查和同语义基准后再接入 | 基准证据 |

### 2.6 `M6-05` 版本迁移与发布检查

| 检查点 | 缺口 | 阻塞类型 |
|---|---|---|
| `M6-05` 主项 | 一次明确的 ABI/IR/重复 codec/临时分支迁移与旧产物淘汰尚未执行 | 发布/兼容性决策 |
| 子项 | 发布检查与实际目标产物仍待验收 | 依赖 `M5-05` 目标产物 |

文档、模板和 ABI 契约可以提前整理，但真正的破坏性版本迁移需要明确发布决定。

### 2.7 `M6-06` 三轮独立复核

| 检查点 | 缺口 | 阻塞类型 |
|---|---|---|
| `M6-06` 主项 | 声明→生成/宿主、真实 UE 失败→诊断/回滚、全清理构建→产物/清单三轮尚未执行 | 独立 reviewer + 冻结流水线证据 |

读取器和合成夹具存在，不等于真实三轮复核完成；同一代理重复运行不能自证独立。

## 3. 执行顺序

```text
阶段 0（决策）
  → 阶段 1（M5-05 Win64 剩余项）
  → 阶段 2（M6-01 完整基线）
  → 阶段 3（M6-02 预算）
  → 阶段 4（M6-03 优化）
  → 阶段 5（M6-04 快路）
  → 阶段 6（M6-05 迁移）
  → 阶段 7（M6-06 三轮复核）
```

严格遵循路线图的 G2 → G3 门禁；M6 结果不能在 G2 收口前作为达标结论。

### 阶段 0：先做范围决策（不写代码）

1. **`M5-05` 认证范围（已决定）**
   - 仅支持 Win64；Mac/Linux/Arm64 为 `OutOfScope`，不再作为阻塞；
   - Win64 Client/Server 仍需实际构建和运行取证。
2. **确认 Editor Cook/Package 是否适用。**
   - 若引擎不支持 Editor 作为独立 Cook/Package 客户端，记录 `Unsupported/NotApplicable` 及依据，不伪造 `Passed`。
3. **确认 M6 外部输入。**
   - 是否授权使用 `D:/UnrealProjects/RurealTemplate` 与 UnrealSharp 构建等价基准；
   - 是否允许一次破坏性 ABI/IR 迁移；
   - 谁批准性能预算/噪声带；
   - 三轮独立复核的 reviewer 与冻结证据由谁提供。

### 阶段 1：`M5-05` Win64 剩余项

1. Win64 Client Development：构建、Cook、Package、冷启动、模块/脚本类加载回执。
2. Win64 Server Development：专用服务器构建、Cook、Package、启动与网络加载回执。
3. 若声明支持，补 Client/Server Shipping 同身份产物与冷启动。
4. 确认 Editor Cook/Package 的适用性；不适用则给出引擎依据。
5. 非 Windows 平台记为 `OutOfScope`，不再要求环境或取证；不从 Win64 外推。
6. 收口条件：声明支持的 Win64 组合都有实际产物、清单和冷启动证据；其它平台有明确状态/范围说明。

### 阶段 2：`M6-01` 完整基线

1. 补 Blueprint 等价夹具（当前工程可做）。
2. 在外部工程补 UnrealSharp 等价夹具（需授权/构建）。
3. 补显式直绑快路的同语义负载。
4. 扩展冷/热、无参、`int32` 入参+返回、out/ref、字符串、容器、复杂结构、批量。
5. 增加每调用分配次数、拷贝字节、增量构建与包体成本统计。
6. 同机、同 UE、同配置、串行低噪声运行多轮，报告 P50/P95、样本范围和分配/拷贝。
7. 收口条件：每个可比负载有真实结果或明确“不可比较”依据。

### 阶段 3：`M6-02` 预算

1. 用多轮基线确定噪声带。
2. 定义每个热调用场景的 P95 非回退阈值。
3. 定义简单小帧预热后零额外堆分配目标。
4. 定义构建/包体不增长预算。
5. 由负责人批准阈值和例外项。
6. 收口条件：预算绑定基线修订、配置和哈希，并有批准记录。

### 阶段 4：`M6-03` 优化

1. 缓存调用计划。
2. 复用小型调用帧。
3. 减少编组分配。
4. 容器批量处理。
5. 零拷贝借用最后做，必须具备连续性、类型兼容、不可重分配和生命周期证明。
6. 每项改动做 A/B 实测，区分“未走快路”和“快路本身”的收益。
7. 收口条件：不劣于 `M6-02` 预算；失败项有瓶颈证据和后续条目。

### 阶段 5：`M6-04` 快路

1. 从基线中选择真实高频接口。
2. 只生成显式、带完整版本/签名/线程/对象/代际检查的直绑或批处理。
3. 开关两态复用同一行为夹具。
4. 默认回退必须是语义等价的反射路径。
5. 只有实测收益且不违反预算才勾选。

### 阶段 6：`M6-05` 迁移

1. 确定一次明确的 ABI/IR 版本迁移。
2. 淘汰旧 ABI/IR、重复 codec、临时分支和过期产物。
3. 旧 DLL/快照明确提示重建。
4. 同步中英文 README、模板、诊断和 ABI 契约。
5. 过渡入口写明期限、移除条件和唯一替代入口。
6. 用 `M5-05` 实际目标产物执行发布检查。
7. 收口条件：发布检查通过，实际目标产物已重建/投放，不是只有源码预检。

### 阶段 7：`M6-06` 独立复核

1. 冻结一条干净的 `M5-05` 流水线目录。
2. 第一轮：UHT/宏声明 → 生成代码 → 宿主编组。
3. 第二轮：真实 UE 失败 → 诊断/回滚。
4. 第三轮：全清理构建 → 快照/ABI/描述符/Cargo 产物/打包清单。
5. 三轮使用不同命令、同一修订/引擎/Editor 身份。
6. 复查工作树只含预期源码/夹具/文档；所有差集有去向；旧路径和临时开关有移除证据。
7. 由独立 reviewer/负责人确认 `Reviewed`。

## 4. 自动化与外部前置

### 可继续自动推进

- Win64 Client/Server 构建、Cook、Package、冷启动脚本与证据。
- `M6-01` 的 Blueprint 夹具、测量维度扩展与多轮采样；分配/拷贝探针已评估为当前 ABI 下不可安全归因，继续保留空白。
- `M6-01` 的成本采集已给出 `generate_full_ms`/`package_bytes` 实测；仍缺 `compile_full_ms` 隔离区间与可证明无效化的增量编辑（UHT 分片不可追加扩展）。
- `M6-02` 的预算工具和报告草案。
- `M6-03`/`M6-04` 的代码优化和 A/B 基准。
- `M6-05` 的文档和迁移脚本草案。
- `M6-06` 的读取器、证据组装和回执校验。

### 必须人工或外部提供

- 可比较的 UnrealSharp 同目标工程与构建配置。
- 性能预算、噪声带、可接受回归的最终批准。
- 是否进行破坏性 ABI/IR 迁移的发布决策。
- 三轮独立复核的独立 reviewer 和冻结证据。

Mac/Linux/Arm64 已移出项目计划，不是待准备项。

## 5. 最短收口路径

1. 已决定：`M5-05` 只按 Win64 收口，其它平台 `OutOfScope`。**已完成。**
2. **`M6-01` 内部基线已完成可自动部分：** Blueprint `FString identity`、三轮串行采样、报告与分配/拷贝不可测边界已归档；成本采集已实测 `generate_full_ms` 与 `package_bytes`，其余成本列有明确不可采原因。
3. **下一步：** 补外部 UnrealSharp 等价工程与 RustFastPath 同语义负载；如脚本支持分片内部改写，再补增量生成/编译成本。
4. 批准 `M6-02` 预算。
5. 在预算内完成 `M6-03`/`M6-04`。
6. 执行一次明确迁移，完成 `M6-05`。
7. 冻结证据并安排独立三轮复核，完成 `M6-06`。

当前硬阻塞是外部 UnrealSharp 对照、`compile_full_ms` 的隔离区间、增量编辑的脚本支持与独立三轮复核输入；Mac/Linux/Arm64 已移出项目计划。

## 6. 边界

- 所有结论仅限 Win64 / UE 5.8.4 Development Editor；Mac/Linux/Arm64 为 `OutOfScope`，其它 UE 版本为 `NotRun`/`Unsupported`。
- `M6-01`～`M6-06` 关闭前，不宣称 G3；G2 已按 Win64 范围完成。
- 不使用旧日志、旧运行 ID、源码存在或未运行夹具代替实际证据。
- 本文不新增认证组合，不替代路线图 §4、Baseline 或 ABI 契约。
- 当前改动未提交 Git。

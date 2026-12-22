# Rureal 测试夹具解耦与测试分层重构方案

> 本文保留夹具解耦的原始方案和阶段记录。当前项目进度与开发顺序统一见 [开发路线](../Roadmap.zh-CN.md)。

> 起草时的状态：方案稿，尚未实施。本文只定义目标架构、迁移步骤与验收门禁，不改变当前源码、ABI 或既有测试断言。

## 1. 背景与问题

当前核心插件与底层测试存在依赖方向错误：核心库/插件源码与自动化测试直接引用具体示例/测试夹具名称（`ATestRustActor`、`rureal_template`、`ITestRustProbe`、`FTestRustPoint`、`ATestRustNativeEventProbe` 及各 `Probe*` 函数），而这些夹具并非由测试基础设施版本化管理。

直接后果：

- 在未加载外部夹具模块的工程中，测试直接失败或无法执行；"全量 177 项 UE 夹具自动化"变成核心库的隐含验收条件。
- 示例工程实现与测试夹具缺失被混成"环境延期项"，掩盖了测试架构缺陷。
- 夹具依赖手工恢复、手工投放和隐式加载顺序，不可重复、不可审计。
- smoke 与 benchmark 层也被具体实现名绑定：`RsScriptSmoke.cpp` 硬编码 `ATestRustActor`，`RsBenchmark.cpp` 在缺少专用基准夹具时回退到 `ATestRustActor`。

这不是测试环境缺失，而是**核心代码/测试夹具的依赖倒置问题**：测试可以通过测试专用夹具验证生产接口，但生产代码和测试基础设施不应当依赖某个示例工程的具体 actor、接口或模块。

## 2. 现状盘点（2026-12-19）

### 2.1 生产运行时耦合

| 文件 | 耦合内容 | 影响 |
| --- | --- | --- |
| `Source/Rureal/Private/Runtime/RsScriptSmoke.cpp` | `FRurealRuntimeHost::RunScriptActorSmokeTest()`、`RunScriptTypeSmokeTest()` 直接查找 `ATestRustActor`、`FTestRustPoint` | 生产运行时源码包含具体夹具名称；`Rureal.cpp` 命令入口会调用这些 smoke 方法 |
| `Source/Rureal/Public/Runtime/RsRuntimeHost.h` | 暴露上述 smoke 方法 | 运行时公开面携带测试专用入口 |
| `Source/RurealEditor/Private/Diagnostics/RsBenchmark.cpp` | 专用基准夹具缺失时回退查找 `ATestRustActor` 作为 Rust 实现 | 基准 harness 依赖具体示例实现，污染基准身份与结果可比性 |

### 2.2 插件自动化测试与诊断/基准耦合

以下文件直接引用 `ATestRustActor`、`rureal_template`、`ITestRustProbe`、`FTestRustPoint`、`ATestRustNativeEventProbe` 或特定 `Probe*` 函数，共 29 个 C++ 测试/诊断源文件：

- `Source/Rureal/Private/Runtime/`：`RsDescriptorValidationTests.cpp`、`RsFailedEntryReflectionTest.cpp`、`RsGeneratedArraySetDelegateTest.cpp`、`RsGeneratedMirrorGetterTest.cpp`、`RsGeneratedProcessEventArrayReturnStagingTest.cpp`、`RsGeneratedProcessEventContainerOutputStagingTest.cpp`、`RsGeneratedProcessEventContainerReferenceReadTest.cpp`、`RsGeneratedProcessEventMapReturnStagingTest.cpp`、`RsGeneratedProcessEventWideSetReturnTest.cpp`、`RsScriptEnumPropertyContainersTest.cpp`、`RsScriptInheritanceGeneratedParentTest.cpp`
- `Source/Rureal/Private/Types/`：`RsDelegateTest.cpp`（夹具引用 13 处）
- `Source/RurealEditor/Private/Diagnostics/`：`RsAutomationTests.cpp`、`RsBlueprintSmoke.cpp`、`RsGeneratedNativeEventOverrideTest.cpp`、`RsInteropAutomationTests.cpp`、`RsK2AutomationTests.cpp`、`RsK2ContainerOutputStagingAutomationTests.cpp`、`RsK2InterfaceMessageAutomationTests.cpp`、`RsK2InterfaceMessageTargetInvalidationTest.cpp`、`RsK2InterfaceMessageWorldIsolationTest.cpp`、`RsK2MapReverseSlotAutomationTests.cpp`、`RsK2StructRefOutReturnAutomationTests.cpp`、`RsK2StructWritebackFailureAutomationTests.cpp`、`RsNativeEventOverrideDispatchTest.cpp`、`RsPIESmoke.cpp`、`RsScsGeneratedInstanceAutomationTests.cpp`

### 2.3 未入库/外部夹具来源

| 夹具 | 当前来源 | 问题 |
| --- | --- | --- |
| `rureal_template` 模块（`ATestRustActor`、`ITestRustProbe`、`FTestRustPoint`、`ATestRustNativeEventProbe`、各 `Probe*` 函数/属性/结构体/接口） | 仓库中不存在可构建源码；测试期望外部工程/历史流水线已投放该模块 | 不可重复、不可版本化审计；缺夹具时 37 项测试直接失败 |
| `ARurealBenchmarkActor` 基准夹具 | 本次临时从 git 历史恢复到 `Saved/BenchmarkFixture`，手工 `xtask stage` 投放 | 非版本控制；文档引用不可重复；`RsBenchmark.cpp` 还会回退到 `ATestRustActor` |
| `Saved/ubt-run.log` 等投放物 | 临时运行产物 | 测试前置条件不可由源码直接恢复 |

说明：`Rust/xtask/tests/` 中的 `rureal_template` 仅作为 staging 测试的占位模块名，不构成工程实现依赖；仅在收尾时做术语清理，不列入核心问题。

### 2.4 文档中的错误表述

- `Docs/Plans/Type-Safety-Implementation-Plan.zh-CN.md` §10 将 37 项失败记为"未加载夹具的延期环境项"。
- `Docs/Abi-Contract.zh-CN.md`、`README*.md` 和根工程 `Docs/Rureal-Example-Progress.zh-CN.md` 延续了"177 项完整夹具环境"的表述。

这些表述应改为：示例工程无夹具导致的失败不是库行为失败，也不是可接受的发布前置；库验收必须基于自包含测试夹具；示例工程套件单独统计。

## 3. 目标与非目标

### 3.1 目标

1. **生产代码零夹具引用**：`Source/Rureal`、`Source/RurealBinds`、`Source/RurealUtilities` 等运行时模块的生产编译单元不包含 `ATestRustActor`、`rureal_template`、`ITestRustProbe` 等具体夹具名；smoke/benchmark 不再自行猜测或回退到某个示例 actor。
2. **自包含、版本化的测试夹具**：测试所需的生成脚本类型、探测函数、结构体、接口、枚举与原生事件探针由插件测试目录内受版本控制的夹具 crate 提供；基准夹具同样版本化，不再依赖 `Saved/BenchmarkFixture` 或未跟踪目录。
3. **显式测试分层**：纯 Rust 测试、插件自包含 UE 自动化、示例工程集成/冒烟、基准验证各自独立运行与报告，不再混用"177 项夹具队列"作为核心库验收。
4. **测试基础设施承担夹具解析**：测试模块只通过集中式夹具解析 helper 获取夹具类/函数/结构体，不再在各测试中散落硬编码名称；缺夹具时由测试脚本保证前置，手工缺少时报告明确错误。
5. **夹具生命周期可控**：测试脚本自动构建、投放、运行并在结束时清理临时夹具 DLL/清单；夹具不进入示例工程源码、不随发布包分发。
6. **契约防回归**：只读发布预检能阻止具体夹具名回流到生产源码或核心 crate。

### 3.2 非目标

- 不重构类型系统、ABI、codec、句柄、描述符布局或提升 `host/class/type/schema/IR` 版本。
- 不删除需要宏生成脚本类的测试覆盖；这些测试迁移到自包含夹具后应保留同等断言能力。
- 不为"任意夹具动态加载"新增通用生产运行时机制或插件发现协议；测试夹具由测试脚本控制生命周期。
- 不把示例工程 `RurealExample` 中的真实业务/示例烟测改造成通用库测试；它们保留独立集成测试身份。
- 不要求第一阶段一次性重命名所有 `Probe*` 符号；先解决依赖方向和自包含性，命名清理可作为后续独立改动。

## 4. 目标架构

```text
Rust 底层 crate（rureal-core / rureal-ir / rureal-codegen / rureal-sys）
    ↑ 只依赖 Rust 语言与生成契约，无 UE/夹具引用
Source/Rureal（Runtime：类型注册、绑定、生命周期、句柄、codec）
    ↑ 通用 API；无具体夹具名、无测试专用 smoke 入口
Source/RurealEditor（Diagnostics：编辑器命令、基准 harness、UI 集成）
    ↑ 基准/诊断只接受显式夹具参数或专用基准夹具模块

Source/RurealTests（Editor-only 测试模块，新增）
    ├─ 集中式测试夹具解析：FRsTestFixture / RequireTestFixtures
    └─ 所有需要脚本夹具的自动化测试

Plugins/Rureal/Tests/Fixtures/Rust/rureal_test_fixtures（测试夹具 crate）
Plugins/Rureal/Tests/Fixtures/Rust/rureal_benchmark（基准夹具 crate）
    ↑ 由 Build/Scripts/Test-RurealAutomation.ps1 构建、投放、清理
```

依赖规则：

- `Source/Rureal` 仅暴露通用运行时/注册/绑定 API；不引用任何测试模块、测试类名或夹具 crate。
- `Source/RurealTests` 是唯一允许引用 `rureal_test_fixtures` 模块名及具体测试类/探测函数名的 UE 模块。
- 夹具 crate 只依赖发布到插件工作区的 `rureal`/`rureal-engine` crate，不依赖 `RurealExample/Rust/my-module` 或 `Saved/`。
- 测试脚本负责将夹具模块投放到 `Binaries/Rust/Win64/` 并写出清单，运行结束后在 `finally` 中清理；默认编辑器启动不会留下测试夹具物。
- `rureal_benchmark` 夹具模块名与 `ARurealBenchmarkActor` 保留，以保证既有基准文档与数据可比；仅把来源从临时 `Saved/BenchmarkFixture` 迁入受版本控制测试目录。

## 5. 工作包分解

### RF-0：依赖清单与分类基线

**目标**：完整列出每个测试对夹具的符号依赖，建立重构可追踪清单。

工作内容：

- 扫描 `Source/Rureal`、`Source/RurealEditor` 与已有测试，产出文件 → 测试名 → 夹具模块/类/函数/属性/结构体/接口/枚举/委托符号的映射表。
- 将测试分为三类：
  - A 类：不需要脚本夹具，可直接使用引擎类型或临时描述符注册完成。
  - B 类：需要宏生成的脚本类或探测函数，必须使用自包含测试夹具模块。
  - C 类：示例工程集成/冒烟/基准，不属于核心库测试。
- 记录当前 `Rureal.` 自动化测试名称、默认前置条件与 37 项失败的具体归属。
- 不修改行为；只提交清单与迁移映射（可写入本文附录或 `Docs/Test-Fixture-Inventory.zh-CN.md`）。

验收：清单覆盖所有 29 个引用文件与 `RsScriptSmoke.cpp`/`RsBenchmark.cpp`；后续工作包可按清单逐项勾销。

### RF-1：生产运行时与基准 harness 去夹具化

**目标**：从生产编译单元移除具体夹具名称和隐式回退。

工作内容：

- 将 `RsScriptSmoke.cpp` 中的 `RunScriptActorSmokeTest()`、`RunScriptTypeSmokeTest()` 从 `FRurealRuntimeHost` 移出：
  - 迁移到 `Source/RurealEditor` 诊断模块或新 `Source/RurealTests`，接受显式目标类/模块/类型参数；
  - `Rureal.cpp` 的命令入口若保留 smoke 能力，必须从命令行/显式配置取得目标，缺参数时输出用法并返回明确错误，不猜测 `ATestRustActor`；
  - 同步清理 `RsRuntimeHost.h` 的测试专用公开方法。
- 修改 `Source/RurealEditor/Private/Diagnostics/RsBenchmark.cpp`：
  - 删除 `ATestRustActor` 回退；Rust 实现对端只允许来自显式 `-RurealBenchmarkRust=<Class>` 或专用 `ARurealBenchmarkActor`/基准夹具元数据；
  - 缺基准夹具时报告 `selected ARurealBenchmarkActor fixture not registered`，不静默替换实现；
  - 保留现有 `ARurealBenchmarkActor`、`ARsBenchmarkNativeActor`、`RurealBenchmarkRequireRust` 语义。
- 将 `Source/RurealEditor` 中与 smoke 相关的纯测试类（如 `RsBlueprintSmoke.cpp`、`RsPIESmoke.cpp`）中夹具依赖迁移到通用解析 helper（与 RF-3 同步）。

验收：

- `Source/Rureal` 与 `Source/RurealBinds` 的生产源码中搜索不到 `ATestRustActor`、`rureal_template`、`ITestRustProbe`、`FTestRustPoint` 等夹具名。
- UBT 构建通过；不带夹具启动编辑器时，不出现对夹具的自动查找；smoke/benchmark 通过显式参数或专用夹具运行。
- 新增/调整的 smoke/benchmark 自动化测试在测试夹具存在时通过，缺失时给出可操作错误。

### RF-2：受版本控制的测试夹具 crate

**目标**：用测试自己拥有的模块替代外部 `rureal_template` 与 `Saved/BenchmarkFixture`。

工作内容：

- 新建 `Plugins/Rureal/Tests/Fixtures/Rust/rureal_test_fixtures/`：
  - 独立 `[workspace]`（不加入插件默认 workspace，不参与 UBT `stage --all` 或发布打包）；
  - 覆盖当前夹具引用清单所需的脚本类/函数/属性/结构体/接口/枚举/委托/原生事件探针（`ATestRustActor`、`ITestRustProbe`、`FTestRustPoint`、`ATestRustNativeEventProbe`、所需 `Probe*` 函数等）；
  - 保留 `rureal_generated_abi_fingerprint` 链接导出所需的 `#[used]` 静态绑定；
  - crate 仅依赖当前插件版本的 `rureal`/`rureal-engine` 路径，不依赖示例工程。
- 新建 `Plugins/Rureal/Tests/Fixtures/Rust/rureal_benchmark/`：
  - 从 `Saved/BenchmarkFixture` 迁入受版本控制源码；
  - 保留模块名 `rureal_benchmark`、actor `ARurealBenchmarkActor` 与指纹导出；
  - 提供明确的构建/投放说明，不再依赖 git 历史恢复。
- 夹具 crate 统一由测试/基准脚本以显式 `--manifest` 调用 `xtask stage`，不修改 `Rureal.uplugin` 的 release 构建链路。

验收：

- 组件和基准夹具都能在干净工作区仅凭仓库源码重新构建、通过 ABI 指纹握手并完成注册。
- `Saved/BenchmarkFixture` 不再作为运行前提；`Binaries/Rust/Win64/rureal_benchmark*` 与 `rureal_test_fixtures*` 仅作为测试运行产物，运行后清理。
- 任一夹具源码改动无需手工复制文件或猜测缓存目标。

### RF-3：统一测试夹具解析与运行入口

**目标**：将夹具解析集中到测试基础设施，提供一键可重复运行与清理。

工作内容：

- 新增 Editor-only UE 模块 `Source/RurealTests`（加入 `Rureal.uplugin` 的 `Modules`，仅测试/编辑器使用；同步 `Build.cs`、UBT 目标与用户文档）：
  - 定义 `FRsTestFixture`（包含夹具 actor、原生事件类、接口、结构体、枚举及按角色/名称取得的探针函数）；
  - 定义 `FRsTestFixture::Resolve(FRurealRuntimeHost&)`、`RequireTestFixtures(FAutomationTestBase&)` 等 helper；
  - 集中维护夹具模块名与符号常量；测试不再各自查找字符串。
  - 将测试专用 UObject 类（如 `RsDelegateTest.h/.cpp` 中的 listener 夹具）迁入测试模块或测试专用目录，保持运行时模块无测试类型。
- 测试脚本 `Build/Scripts/Test-RurealAutomation.ps1`：
  - 参数至少包含项目、目标、配置、测试过滤器、是否保留夹具；
  - 先构建并 stage `rureal_test_fixtures`（需要时 `rureal_benchmark`）；
  - 使用 `UnrealEditor-Cmd.exe -ExecCmds="Automation RunTests <filter>;quit"` 执行；
  - 在 `try/finally` 中清理临时投放的夹具 DLL/manifest，并汇总每项的 `Success/Fail` 与退出码；
  - 明确禁止把夹具投放到发布目录或提交到版本库。
- 可选：把夹具分析/清单检查纳入契约脚本或独立脚本，作为 RF-5 的前置。

验收：

- 任意干净工程执行脚本可完成"构建夹具 → 测试 → 清理"，无需手工恢复 `rureal_template` 或 `Saved/BenchmarkFixture`。
- 测试代码中仅 `Source/RurealTests` 的集中夹具定义文件可出现具体夹具符号名；其余测试通过 helper 访问。
- 缺少夹具时，脚本失败于构建/投放阶段并给出明确原因；手工运行 UE 时，测试给出统一可操作错误，不产生歧义。

### RF-4：迁移测试并消除隐式夹具依赖

**目标**：将 29 个文件中的夹具依赖迁移到测试模块与自包含夹具，同时保留覆盖。

工作内容：

- 将 B 类测试从 `Source/Rureal/Private/Runtime/`、`Source/Rureal/Private/Types/`、`Source/RurealEditor/Private/Diagnostics/` 迁移到 `Source/RurealTests`（保留原自动化测试名称以便历史报告对照；如需改名，提供迁移映射并同步文档）。
- A 类测试优先改为：
  - 使用引擎内置类型（`AActor`、`FVector` 等）与临时构造的描述符注册，不依赖脚本夹具；
  - 例如 `RsDescriptorValidationTests` 中仅验证描述符校验的用例改为临时描述符，只有真正验证宏生成脚本类型/探测函数的用例保留夹具要求。
- 所有 B 类测试通过 `FRsTestFixture` 取得：
  - 类：`ATestRustActor` 等（名称由集中常量提供）；
  - 函数：各 `Probe*` 函数；
  - 类型：`FTestRustPoint`、`ITestRustProbe`、枚举、委托等；
  - 不再在测试体中散落 `FindScriptClass(FName(TEXT("ATestRustActor")))` 或模块名 `rureal_template` 字面量。
- 核对迁移后的测试断言不弱化；不得以删除测试或跳过断言作为解耦手段。
- 基准测试 `Rureal.Benchmark` 通过 `rureal_benchmark` 版本化夹具运行；`RurealExample` 自身示例冒烟保留在示例工程侧，不纳入核心插件测试模块。

验收：

- 29 个文件中的生产/测试硬编码夹具引用清零；`Source/Rureal` 与 `Source/RurealEditor` 不再包含具体夹具名（仅测试模块集中定义处和夹具 crate 源码允许）。
- 迁移后的 B 类测试在自包含夹具下全部通过；A 类测试在无夹具条件下也可通过。
- 现有测试覆盖不减少；测试名称迁移有清单；不把未运行夹具测试报告为通过。

### RF-5：契约、文档与验收口径更新

**目标**：让规则可执行、文档不再把夹具缺失当作库验收项。

工作内容：

- 更新 `Build/Scripts/Test-RurealReleaseContract.ps1`：
  - 禁止生产目录（`Source/Rureal`、`Source/RurealBinds`、`Source/RurealUtilities` 的非测试代码，及 `Rust/crates/rureal-*` 库 crate）出现具体夹具名；
  - 检查 `Plugins/Rureal/Tests/Fixtures/Rust/...` 与 `Source/RurealTests` 存在（若未创建则失败）；
  - 检查 `Rureal.uplugin` / `Build.cs` 的测试模块接线且未把夹具 crate 放入发布 `stage --all` 路径；
  - 确认 `Saved/` 不是任何测试/文档的前置路径。
- 更新文档：
  - `Docs/Plans/Type-Safety-Implementation-Plan.zh-CN.md` §10：将 37 项失败从"延期环境项"改为"测试夹具耦合架构缺陷"，记录 RF 进度；拆分核心插件自包含测试与 `RurealExample` 集成测试的验收状态；
  - `Docs/Abi-Contract.zh-CN.md`、`README*.md`、根 `Docs/Rureal-Example-Progress.zh-CN.md`：替换"177 项夹具全量"作为核心库门槛的表述，明确各层命令与结果适用范围；
  - 基准文档 `Docs/Type-Safety-Benchmarks.zh-CN.md`：记录版本化 `rureal_benchmark` 夹具来自仓库测试目录而非 `Saved/BenchmarkFixture`（如基准数据身份不变，保持 `module=rureal_benchmark` 和 `ARurealBenchmarkActor` 名称）。
- 可选：清理 `Rust/xtask/tests/` 中纯占位的 `rureal_template` 字样为中性测试模块名（不改变 staging 功能）。

验收：

- `pwsh -NoProfile -File Build/Scripts/Test-RurealReleaseContract.ps1` 通过，并能对人为注入的生产夹具名/缺失测试夹具目录报错（使用临时副本验证，不修改工作树）。
- 文档中的验收命令、测试队列计数与分层说明与脚本一致。
- 未完成的夹具迁移项如实保留为待办，不通过改文档宣称完成。

## 6. 迁移顺序与依赖

```text
RF-0 基线清单
  ├─ RF-1 生产 smoke/benchmark 去夹具化
  ├─ RF-2 版本化夹具 crate
  └─ RF-3 测试模块与 runner（依赖 RF-2）
          └─ RF-4 迁移 29 个测试文件（依赖 RF-1/RF-2/RF-3）
                  └─ RF-5 契约与文档更新
```

建议每个阶段保持可构建：

1. RF-0 只增文档/清单。
2. RF-2 先建立新夹具 crate，独立验证 stage/load，不改测试。
3. RF-3 建立 `RurealTests` 与 runner，先迁 1–2 个代表测试验证链路。
4. RF-4 按模块分批迁移测试并删除旧引用。
5. RF-1 可在 RF-2/RF-3 期间独立完成，但 `RsScriptSmoke.cpp` 的迁移目标应落在测试/诊断模块。
6. RF-5 最后锁定契约；任何阶段不得把测试跳过或把失败改记为通过。

## 7. 验证与验收矩阵

| 验证项 | 命令/方式 | 通过标准 |
| --- | --- | --- |
| 纯 Rust | `cargo test -p rureal-ir -p rureal-core -p rureal-macros -p rureal-codegen -p rureal-sys --offline --quiet` | 全通过；核心 crate 无夹具名 |
| 工作区与示例检查 | `cargo check -p rureal --offline`、示例模块 `cargo check` | 通过；示例模块不被核心测试夹具依赖 |
| UBT | `Build.bat RurealExampleEditor Win64 Development -Project=<project> -WaitMutex -FromMsBuild` | `Result: Succeeded`，新测试模块编译链接 |
| 夹具构建/投放 | 运行 `Build/Scripts/Test-RurealAutomation.ps1 -Filter Rureal.`（名称以实现为准） | 自动构建并投放两个夹具，ABI 指纹握手通过，运行后临时 DLL/清单清理 |
| 插件自包含自动化 | 上述脚本运行 `Rureal.` 测试 | 所有 A/B 类测试通过；不依赖 `RurealExample/Rust/my-module` 或 `Saved/` |
| 无夹具模式 | 不带夹具清单启动编辑器运行非夹具测试 | 非夹具测试通过；夹具测试给出明确错误/跳过语义，不崩溃、不混入假通过 |
| 示例工程集成 | 在 `RurealExample` 中单独运行项目集成/冒烟与 `Rureal.Benchmark` | 结果独立报告；夹具来源为仓库测试目录，非 `Saved/BenchmarkFixture` |
| 契约预检 | `pwsh -NoProfile -File Build/Scripts/Test-RurealReleaseContract.ps1` | 通过；注入违规夹具名时失败 |
| 发布隔离 | 运行 `xtask stage --all --versioned` 并检查投放清单 | 生产投放不含测试夹具 crate/DLL/清单 |

## 8. 风险与缓解

| 风险 | 缓解 |
| --- | --- |
| 迁移 29 个文件导致大量改动与测试遗漏 | RF-0 清单逐项勾销；先迁代表性测试；每批迁移后运行对应过滤器；保留测试名称与断言对照 |
| 夹具模块加载破坏默认编辑器行为 | runner 仅在测试生命周期投放并在 `finally` 清理；版本化夹具 crate 不加入发布 `stage --all`；CI 使用干净检出/隔离工作区 |
| 夹具 crate 依赖反射快照与生成宏，构建耗时或失败 | 使用与现有测试/基准相同的 `xtask stage --manifest ... --ubt-metadata ... --versioned --offline`；夹具源码只依赖插件 crate；失败信息由脚本原样输出 |
| 新旧测试模块/UBT 链接顺序问题 | 新建 Editor-only `RurealTests` 模块并在 UBT 首次独立构建验证；不将测试模块作为 Runtime 依赖 |
| 测试模块或夹具名称与现有文档/历史测试名称漂移 | 保留 `Rureal.*` 测试路径与 `rureal_benchmark`/`ARurealBenchmarkActor` 兼容名；变更项记录在 RF-0 映射表并同步文档 |
| 现有未提交改动与新文件冲突 | 不覆盖用户 `Rust/my-module`；重构以新增测试目录/新模块为主，逐文件小步迁移，保留当前 UBT/基准证据 |
| 把解耦误做成"删测试"或"隐藏失败" | 验收要求 A/B 类断言等价保留；契约脚本检查测试/夹具存在；报告真实失败与未运行项 |

## 9. 待确认决策（实施前）

1. 测试模块名：建议 `RurealTests`（Editor-only），是否接受？若希望减小 UBT 改动，也可将测试放回 `RurealEditor` 的 `Private/Tests`，但隔离度较低，不推荐。
2. 测试夹具模块名：建议 `rureal_test_fixtures`（受版本控制，替代 `rureal_template`）；基准夹具保留 `rureal_benchmark` 以保持既有基准数据与文档身份连续。是否接受新测试模块名？
3. 夹具投放清理策略：建议 runner 默认自动清理，仅 `-KeepFixtures` 保留调试；是否需要在 CI 中支持隔离目标目录？
4. 测试类/探测函数符号是否立即改中性名称：建议第一阶段保留 `ATestRustActor` 等测试夹具符号以降低迁移噪声，仅在集中定义处收敛；第二阶段再评估改名。
5. `RsScriptSmoke` 的保留方式：建议迁到 `RurealEditor` 诊断命令并接受显式参数；如果不再需要手工 smoke，另一选项是删除运行时 smoke 入口，只保留测试自动化。需确认对外命令/文档承诺。

## 10. 阶段实施记录（2026-12-19）

- **RF-1 完成**：删除生产运行时 `RsScriptSmoke.cpp` 及其 `RunScriptActorSmokeTest`/`RunScriptTypeSmokeTest` 与 `rureal.TestScriptTypes`/`rureal.SpawnScriptActor` 命令；`RsBenchmark.cpp` 移除 `ATestRustActor` 回退并支持显式 `-RurealBenchmarkRust=<Class>`，只接受专用基准夹具；契约预检禁止生产目录出现具体夹具名与已退役 smoke 入口。
- **RF-2 完成**：测试夹具从历史恢复并迁入 `Tests/Fixtures/Rust/rureal_test_fixtures`（937 行级夹具源码，适配当前类型安全 API 并移除重复基准 actor）；基准夹具迁入 `Tests/Fixtures/Rust/rureal_benchmark`；两者为独立 `[workspace]`，不进入发布 `stage --all`。
- **RF-3 部分完成**：集中夹具常量头 `Source/Rureal/Public/Types/RsTestFixture.h` 与 `Build/Scripts/Test-RurealAutomation.ps1` 已完成，脚本自动构建、投放、运行并在 `finally` 中清理夹具 DLL/清单；尚未实际新建/迁移到独立的 `Source/RurealTests` UE 模块，测试源仍位于 `Source/Rureal/Private/**Test*.cpp` 与 `Source/RurealEditor/Private/Diagnostics/*Test*.cpp`（仅在测试/诊断编译范围引用集中夹具常量）。
- **RF-4 部分完成**：29 个文件的夹具类/模块/结构体/接口字面量已收敛到 `RsTestFixture` 常量（生产目录零字面量），并修复迁移引入的 `param::read_object` 未传递 `Params` 缺陷；`Test-RurealAutomation.ps1 -Filter Rureal` 实测 192 项启动、191 项 `Success`、0 项 `Fail`、1 项既有 `Rureal.UnloadSafety` 崩溃（`UObjectArray::IndexToObject: Index >= 0`，历史基线已复现）。物理迁移至独立测试模块与 Probe/探测函数名的进一步集中仍待后续。
- **RF-5 部分完成**：契约脚本已要求版本化夹具与 runner 文件存在，并在 `Source/Rureal`/`Source/RurealEditor` 中禁止具体夹具类/模块字面量；README、实施计划 §10、Abi 契约、基准文档已记录新运行方式、结果与既有崩溃；完整文档验收口径拆分（177 历史队列 vs 自包含 192 队列）已在计划 §10.3 更新。

## 11. 附录：建议的测试夹具解析示例

以下仅表达目标接口形状，不是最终签名：

```cpp
// Source/RurealTests/Private/RsTestFixture.h（测试模块内部）
struct FRsTestFixture
{
    URsClass* ActorClass = nullptr;
    URsClass* NativeEventClass = nullptr;
    UClass* InterfaceClass = nullptr;
    UScriptStruct* PointStruct = nullptr;
    UEnum* ProbeEnum = nullptr;

    template <typename FnType>
    FnType* Function(FAutomationTestBase& Test, const TCHAR* Name) const;
};

bool ResolveRsTestFixture(FRurealRuntimeHost& Host, FRsTestFixture& Out);
```

测试调用 `ResolveRsTestFixture` 或 `RequireTestFixture` 后只操作返回值，不再直接拼 `ATestRustActor`/`rureal_template`/`Probe*` 字面量；夹具模块名与类/函数名只出现在 `RsTestFixture.cpp` 与夹具 crate 源码中。

# Cargo 绑定重构 P3 记录（2026-12-23）

> **P6 历史标注**：本记录为 P3 执行时的历史记录，保留当时内容；文中涉及的旧单文件 `generated.rs`、`rureal-engine/build.rs`/`rureal-engine` crate、`OUT_DIR/generated.rs`、`cargo xtask generate --legacy`、`Rust/target/rureal/generated.rs` 检查副本与过渡根级别名等旧链路径/命令已在 P6 删除或迁移，当前默认链见 [Cargo-Bindings-P6.zh-CN.md](Cargo-Bindings-P6.zh-CN.md)。

本记录对应 [Cargo 绑定重构方案](Cargo-Bindings-Refactoring-Plan.zh-CN.md) §9 P3、§1.1/§4/§5、§6.2 与 §7.4。执行时工作树基线为提交 `81d14b55`（`docs: record type-safety baseline, contract and roadmap`）；保留全部未提交改动，未提交 Git，未进入 P4+。

## 1. 结论与范围

P3 三项任务均在**隔离输出目录 + 合成 UHT 快照**上实现并由直接证据验证：

- 新增 `planning.rs` 与 `workspace.rs`，生成目标级 Cargo Workspace、独立 Package、模块索引 `RurealBindings.json` 和 `ue`（`rureal-bindings`）门面。UHT 模块清单仍是模块归属唯一事实来源；引擎模块合并到一个引擎节点/包，项目和项目插件模块默认独立包，循环依赖按强连通分量合并；引擎合并环记录触发反向依赖的完整类型路径。
- 迁移隔离工作区的手写扩展：支持相对 `#[path]` 模块、类型唯一归属（`owns_type_paths`）和提供者槽位登记，真实 `rureal-engine/src/plane.rs` 与合成 `vector_ext`/`delta_ext`/`custom_ext` 在该工作区编译通过；重复归属或提供者槽位被拒绝。
- 生成工作区的 Cargo 图由 `cargo metadata`/`cargo check` 验证无环、直接依赖与计划一致、唯一 `rureal-core` 运行时来源、生成包不依赖门面；跨模块继承、容器、手写方法和跨包类型身份在生成包及消费 crate 中编译通过。
- 同一合成输入打乱分片/模块清单顺序后，生成树逐文件字节一致。
- 清除 SDK 工具链启动阶段依赖：`Rust/Cargo.toml` 增加 `default-members`（仅 `rureal-sys`、`rureal-ir`、`rureal-codegen`、`xtask`），不带 `-p` 的 SDK 工具构建不再触发 `rureal-engine/build.rs` 或读取项目生成目录；带 `-p`/`--workspace` 的既有构建不受影响。

**未宣称**：生产默认生成入口未切换；生产快照仍为成对 schema 4 / IR 3（`RurealSchema.json` SHA256 `5f6523da...`、`RurealModules.json` `7f8fed00...`），生产 `generated.rs` 仍为 `13b5dccfc8a77e770a89762fdf51162470aa44f3c6b7e0689e55f8dad97a02c0`（196,727,531 字节）；未运行生产 `xtask generate`/UBT/PostBuild/UE 运行时自动化，未做真实工程重导出，未验证整体或发布验收，未进入 P4+。

## 2. 代码改动

| 文件 | 改动 |
| --- | --- |
| `Rust/crates/rureal-codegen/src/analysis.rs` | `Analysis` 携带按名称排序的 UHT 会话模块声明（含空模块），供包规划使用。 |
| `Rust/crates/rureal-codegen/src/names.rs` | 新增模块作用域名称分配 `build_scoped`：不同 UE 模块同名类型各自保留原名；同模块内冲突按完整路径稳定后缀消歧；保留全局索引路径/短名解析和稳定 FNV-1a 后缀；导出按索引查询。 |
| `Rust/crates/rureal-codegen/src/render/types.rs` | `TypeContext` 增加类型作用域；跨模块引用先生成 `__RUREAL_TYPE_REF_<n>__` 占位符，同模块引用在包内使用 `crate::<module>::Type`；父类与接口引用改走作用域解析；旧单文件/隔离 P1 行为保持（`scope=None`）。 |
| `Rust/crates/rureal-codegen/src/render/workspace.rs` | 新增工作区布局准备与源码渲染：模块/类型文件 stem 分配（Windows 保留名、关键字、大小写不敏感去重）、类型体渲染、占位符替换（同包 `crate::` / 跨包 crate 路径）、模块入口、包 `lib.rs`、`ue` 门面、`bindings/src/abi.rs`；所有层级 `foo.rs + foo/`，无 `mod.rs`。 |
| `Rust/crates/rureal-codegen/src/planning.rs` | 新增模块依赖分析（扫描渲染后类型体占位符 + 手写扩展声明依赖）、引擎节点合并、Kosaraju 强连通分量、引擎合并环证据、确定性包名/目录/直接依赖、包图 DAG 验证（`[package_dependency_cycle]` 拒绝）。 |
| `Rust/crates/rureal-codegen/src/providers.rs` | 新增 `register_workspace_providers`：跳过手写归属类型的生成提供者并登记手写 `type-definition`；支持扩展声明的额外方法/trait/能力槽位并保持逐槽位唯一。 |
| `Rust/crates/rureal-codegen/src/workspace.rs` | 新增公共隔离入口 `generate_workspace`、`WorkspaceExtension`/`WorkspaceProvidedSlot`、报告类型：扩展校验、唯一归属/提供者、工作区清单（Rust 2024、`resolver = "3"`、workspace 继承、相对 SDK path）、`RurealBindings.json` 模块/类型/包/文件摘要索引、只在内容变化时写盘、按上一份可信索引删除过期受管文件与空目录。 |
| `Rust/crates/rureal-codegen/src/lib.rs` | 导出 P3 隔离 API；生产默认 `generate`、xtask、`rureal-engine/build.rs`、UBT/PostBuild 未接入 `generate_workspace`（测试静态断言）。 |
| `Rust/Cargo.toml` | 增加 `default-members` 工具子集，解除 SDK 工具链默认启动对 `rureal-engine/build.rs` 与项目生成目录的依赖。 |
| `Rust/crates/rureal-codegen/tests/p3_workspace.rs` | 新增 5 项隔离验证：合成工作区完整编译/契约、独立 Game 目标图检查、分片顺序确定性、重复类型归属/提供者拒绝、生产入口未接入静态断言。 |

### 2.1 包规划规则

- 活动模块来自已生成类型（含手写归属类型）与扩展所在模块；空模块或无绑定模块仍保留在索引/模块清单中但不创建空 Package。
- 所有 `isPartOfEngine` 模块先合并为 `@engine` 节点；项目/项目插件模块各占一个节点；合并后的边去掉自引用后运行 SCC。
- 包含引擎节点的分量整体并入 `rureal-engine` 包，列出触发环的 `From -> To via 类型 -> 目标类型` 完整路径；其余单模块分量形成 `rureal-bindings-<kebab>` 独立包，多模块分量形成依赖排序模块名摘要命名的 `rureal-bindings-group-<digest>` 包。
- 包名/目录大小写不敏感去重；每个包只写实际直接包依赖；SDK 依赖为相对生成的 SDK crate path（同一份 `rureal-core`），扩展源可读且使用 `rureal_sys` 时才加入 `rureal-sys`。
- 类型文件唯一归属：手写扩展 `owns_type_paths` 必须在本次 UHT 声明中存在且属于同一模块；同一类型只能有一个定义提供者，重复归属/提供者槽位在写盘前拒绝。

## 3. 隔离验证证据

所有合成快照使用 schema 5 / IR 4 / `RurealGlue/0.3.0`（当前严格读取器），测试在 `Rust/crates/rureal-codegen/target/rureal-codegen-p3/*` 临时目录创建，`Drop` 清理。

### 3.1 工具链启动不依赖 `rureal-engine/build.rs`/项目生成目录

```text
# 在无项目生成目录的临时目标目录、显式指向不存在的反射/项目目录运行
RUREAL_REFLECTION_DIR=C:/Users/TrifingZW/AppData/Local/Temp/RurealP3Toolchain/missing-reflection \
RUREAL_PROJECT_ROOT=C:/Users/TrifingZW/AppData/Local/Temp/RurealP3Toolchain/missing-project \
CARGO_TARGET_DIR=C:/Users/TrifingZW/AppData/Local/Temp/RurealP3Toolchain/target \
CARGO_NET_OFFLINE=true CARGO_INCREMENTAL=0 \
cargo check --manifest-path D:/UnrealProjects/RurealExample/Plugins/Rureal/Rust/Cargo.toml --offline --locked
```

- 退出码 **0**（5.06s）；编译/检查的 crate 只有 `rureal-sys`、`rureal-ir`、`rureal-codegen`、`xtask`，未触发 `rureal-engine/build.rs` 或 `rureal-core`；临时目录已清理。

### 3.2 定向离线测试、格式与契约

| 命令 | 结果 |
| --- | --- |
| `cargo test -p rureal-codegen --test p3_workspace --offline` | 退出码 **0**；**5 passed / 0 failed / 0 ignored**（含嵌套生成的 `cargo metadata`/`cargo check` 与消费 crate 检查）。 |
| `cargo test -p rureal-ir -p rureal-codegen -p xtask --offline --locked --no-fail-fast` | 退出码 **0**；44 个测试结果行汇总 **320 passed / 0 failed / 1 ignored**（既有 UE 5.8 快照忽略用例仍为唯一忽略）。 |
| `cargo fmt --all -- --check` | 退出码 **0**。 |
| `pwsh -NoProfile -File Build/Scripts/Test-RurealReleaseContract.ps1` | 退出码 **0**；`host ABI v6, class ABI v24, type ABI v9, schema v5, IR v4, exporter RurealGlue/0.3.0, max container depth 4, schema identity RurealSchema.json; script types 31, capability bits 15, capability kinds 31`；`Source/index precheck only`。 |
| `pwsh -NoProfile -File Build/Scripts/Test-RurealPathEncoding.ps1` | 退出码 **0**；`Path encoding vectors passed: 8 (exporter + Build.cs)`。 |

### 3.3 合成快照覆盖与生成树/包图

合成快照包含 13 个 UHT 模块：引擎 `CoreUObject`、`Engine`；项目/插件 `PluginEcho`、`Alpha`、`Beta`、`Gamma`、`Delta`、`First`、`Second`、`Keywords`、`Custom`、`PluginTemp` 与空模块 `EmptyModule`。覆盖：

- `A -> B -> C -> A`：`Alpha -> Beta -> Gamma -> Alpha` 属性引用闭合成环，合并为 1 个 group 包 `rureal-bindings-group-ec87d2605198f3c7`，模块仍在包内保留独立 `alpha`/`beta`/`gamma` Rust 模块命名空间。
- 引擎合并后成环：`Engine -> PluginEcho`（`/Script/Engine.EngineCycle -> /Script/PluginEcho.Echo`）与 `PluginEcho -> Engine`（`/Script/PluginEcho.Echo -> /Script/Engine.Actor`）使 `PluginEcho` 并入 `rureal-engine`，报告列出两条完整环路径。
- 跨模块继承：`UAlphaActor` 继承 `AActor`（group -> engine）；`UDelta` 继承 `UAlphaActor`（delta -> group）；生成包依赖 `delta -> [group, engine]`、`group -> [engine]`。
- 容器与跨包类型引用：`UContainerHolder::Items`、`UAlphaActor::Points`、`UDelta::Vectors` 使用 `rureal_core::RsArray<rureal_engine::core_uobject::FVector>`；`UDelta` 父类引用跨包 `rureal_bindings_group_...::alpha::UAlphaActor`。
- 手写扩展：真实 `rureal-engine/src/plane.rs` 经相对 `#[path]` 接入 `engine` 包（`CoreUObject` 模块），合成 `vector_ext` 补充 `FVector` 方法，合成 `delta_ext` 为项目包生成类添加 `custom_ping()`；合成 `custom_ext` 提供 `UCustomType` 类型定义（索引 `owner=handwritten:Custom:custom_ext`、`file=null`）及 `inherent:marker` 槽位。
- 关键字/Windows 保留名/路径：`Keywords` 模块生成 `keywords/enum.rs`、`keywords/type.rs`、`keywords/con_.rs`，模块入口为 `mod r#enum; mod r#type; mod con_;`；全部路径相对且无 `mod.rs`。
- 跨模块同名类型：`/Script/First.Thing` 与 `/Script/Second.Thing` 均公开 `UThing`，分别位于独立包 `rureal-bindings-first`、`rureal-bindings-second`，消费 crate 同时使用 `ue::first::UThing`/`ue::second::UThing` 编译通过。
- 空模块：`EmptyModule` 保留在索引模块表（`empty=true`、`package=null`、`hasBindings=false`），不创建空 Package。
- 删除模块/插件：首次生成包含 `PluginTemp`（包 `rureal-bindings-plugin-temp`），删除该分片并重新生成到同一目录后，包目录与受管文件删除，`Cargo.toml` 成员/工作区依赖、`RurealBindings.json` 与后续 `cargo metadata` 均无 `PluginTemp`/`plugin_temp` 残留，包图仍无环。

生成工作区实际树（删除 `PluginTemp` 后；`Cargo.lock` 3 个测试扩展源由验证过程写入，非生成器产物）：

```text
Cargo.toml
RurealBindings.json
engine/Cargo.toml
engine/src/{lib.rs, core_uobject.rs, core_uobject/{plane.rs, vector.rs}, engine.rs, engine/{actor.rs, container_holder.rs, engine_cycle.rs}, plugin_echo.rs, plugin_echo/echo.rs}
bindings/Cargo.toml
bindings/src/{lib.rs, abi.rs}
modules/custom/{Cargo.toml, src/{lib.rs, custom.rs}}
modules/delta/{Cargo.toml, src/{lib.rs, delta.rs, delta/delta.rs}}
modules/first/{Cargo.toml, src/{lib.rs, first.rs, first/thing.rs}}
modules/group-ec87d2605198f3c7/{Cargo.toml, src/{lib.rs, alpha.rs, alpha/alpha_actor.rs, beta.rs, beta/beta.rs, gamma.rs, gamma/gamma.rs}}
modules/keywords/{Cargo.toml, src/{lib.rs, keywords.rs, keywords/{con_.rs, enum.rs, type.rs}}}
modules/second/{Cargo.toml, src/{lib.rs, second.rs, second/thing.rs}}
```

- 生成器输出 **45 个文件**（44 个清单/源码负载 + `RurealBindings.json` 索引；索引内 `files` 记录 44 个负载文件 SHA256），16 个类型（含 1 个手写归属类型），0 个 `mod.rs`。
- 包图摘要（索引与 `cargo metadata` 一致）：
  - `rureal-engine`（engine）：模块 `CoreUObject, Engine, PluginEcho`，内部依赖，无生成包依赖；SDK 直接依赖 `rureal-core, rureal-sys`（`plane.rs` 使用 `rureal_sys`）。
  - `rureal-bindings-group-ec87d2605198f3c7`（group）：模块 `Alpha, Beta, Gamma`，直接依赖 `rureal-engine`。
  - `rureal-bindings-delta`（module）：模块 `Delta`，直接依赖 `rureal-bindings-group-ec87d2605198f3c7, rureal-engine`。
  - `rureal-bindings-first`、`rureal-bindings-second`、`rureal-bindings-keywords`、`rureal-bindings-custom`（module）：各 1 个模块，无生成包依赖。
  - `rureal-bindings`（门面）：直接依赖全部生成包 + `rureal-core`；生成包均不反向依赖门面。
- `cargo metadata --offline --format-version 1`：所有生成包 manifest 位于工作区内；`rureal-core` 仅 1 份且指向 SDK；`rureal-engine` 仅 1 份且为生成包；所有生成包的直接依赖集合与计划逐项相等；resolve 图无环。
- `cargo check --offline --quiet`：生成工作区本身退出码 **0**；消费 crate（仅依赖 `ue` facade）退出码 **0**，编译覆盖 `ue::alpha::UAlphaActor -> &ue::engine::AActor` 与 `ue::delta::UDelta -> &ue::alpha::UAlphaActor` 的跨包 `Deref` 类型身份、`UContainerHolder::items()`/`UDelta::vectors()` 容器访问、`FPlane::new`/`normal`/`plane_dot` + `FVector::new`/`dot` 手写方法、`UDelta::custom_ping` 项目扩展、`UCustomType::default().marker()` 手写归属类型、同名 `UThing` 与关键字模块类型。
- 独立 Game 目标：同一合成快照改为 `target=RurealExample`、`targetType=Game` 后生成独立工作区，索引身份为 Game，`cargo metadata`（无环）与 `cargo check` 均退出码 **0**。

### 3.4 确定性

- `shuffled_shard_order_produces_identical_workspace`：同一快照两份反射目录，第二份反转分片写入顺序、反转 `RurealSchema.json` 的 `shards` 数组与 `RurealModules.json` 的 `modules` 数组，生成到同深度两个工作区；逐相对路径比较全部生成文件内容完全一致（退出码 0）。
- 重复生成同一输入 `changed=false`，不重写未变化文件（综合测试断言）。
- 所有包名、目录、模块/类型文件 stem、类型文件内容、索引和清单均按排序后的键/路径生成，不依赖遍历顺序或时间戳。

## 4. 清理与生产哈希核对

- 测试临时目录 `crates/rureal-codegen/target/rureal-codegen-p3/*` 已由 `Drop` 清理（验证审查用的保留副本也已删除）。
- 工具链验证临时目录 `C:/Users/TrifingZW/AppData/Local/Temp/RurealP3Toolchain` 与测试/契约/路径日志副本在记录后删除。
- 生产关键文件未改：`Rust/target/rureal/generated.rs` SHA256 `13b5dccfc8a77e770a89762fdf51162470aa44f3c6b7e0689e55f8dad97a02c0`（196,727,531 字节）；`Intermediate/Rureal/Reflection/RurealSchema.json` SHA256 `5f6523daaab646f9485db821521881cc09577bfb4aa996f7c074836adcfb3d20`；`RurealModules.json` SHA256 `7f8fed0074d3d795e07375bef11b392c6ebc85e3c8e673d89a666cbca4b36497`。
- 未修改生产默认入口/运行时/API/ABI/生产 `generated.rs`/`my-module`/`Rureal.Build.cs`/`Target.cs`/xtask `generate`/UBT/PostBuild；未提交 Git。

## 5. 完成判定、复选框与仍开放项

- **P3 复选框据直接证据勾选**：
  1. 模块依赖分析、SCC 合并、名称/路径分配、Workspace/Package/索引/`ue` 门面：`planning.rs`/`workspace.rs`/`render/workspace.rs` 与合成生成树、包图、`cargo metadata`/`cargo check` 证据。
  2. 迁移手写扩展、唯一类型归属/提供者、清除 SDK 工具链启动依赖：真实 `plane.rs` + 合成扩展编译、归属/槽位重复拒绝、`default-members` 工具链启动命令退出 0。
  3. 开发/独立目标 Cargo 图检查与打乱分片顺序确定性：Editor 合成目标与 Game 独立目标 `cargo metadata`/`cargo check` 退出 0、无环直接依赖逐项核对、分片顺序反转输出一致。
- **完成条件（Cargo 独立加载生成工作区、依赖图无环、跨模块继承和手写扩展可编译、所有包只引用同一份运行时类型）**在隔离合成范围内由直接证据满足。
- **仍开放/未验证（不宣称完成）**：
  - 生产默认链未切换，生产仍为 schema 4 / IR 3 配套快照与旧单文件 `generated.rs`；本轮未在生产或真实 UE 目标上重导/构建 P3 工作区，未运行 UBT/PostBuild/UE 运行时/自动化。
  - P4+ 未开始：入口宏、部署、热重载、DLL 指纹单次导出、目标选择集成与隔离验证均未实现；不宣称整体或发布验收通过。
  - 真实手写文件中的 `transform.rs`/`hit_result.rs`/`input.rs`/`math.rs` 等完整迁移未在本轮全部接入隔离工作区；P1 记录的手写枚举替换生成定义能力缺口仍开放；本轮真实扩展验证为 `plane.rs`（补方法/trait）与合成 owned 类型/项目扩展。
  - 扩展的跨包依赖仍需显式声明 `dependency_type_paths`；未扫描任意扩展源码推断未声明的跨包引用。
  - 未验证真实项目插件 `.uplugin`/外部 manifest/目标切换/锁文件/热重载场景（属 P4/P5），未做性能基准或峰值内存测量，未验证 Miri、UE 5.8 快照与发布复核。

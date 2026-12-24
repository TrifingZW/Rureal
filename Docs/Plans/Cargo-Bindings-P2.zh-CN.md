# Cargo 绑定重构 P2 记录（2026-12-23）

> **P6 历史标注**：本记录为 P2 执行时的历史记录，保留当时内容；文中涉及的旧单文件 `generated.rs`、`rureal-engine/build.rs`/`rureal-engine` crate、`OUT_DIR/generated.rs`、`cargo xtask generate --legacy`、`Rust/target/rureal/generated.rs` 检查副本与过渡根级别名等旧链路径/命令已在 P6 删除或迁移，当前默认链见 [Cargo-Bindings-P6.zh-CN.md](Cargo-Bindings-P6.zh-CN.md)。

## 1. 结论与范围

本轮在 `D:/UnrealProjects/RurealExample/Plugins/Rureal` 执行 [Cargo 绑定重构方案](Cargo-Bindings-Refactoring-Plan.zh-CN.md) §9 P2，保留未提交改动，未提交 Git，未进入 P3+，未修改用户脚本导入、运行时、公开 API/ABI、生产 `generated.rs`、`my-module`、默认生成入口、生产目标规则，也未拆分 `generated.rs` 或生成生产 Cargo 工作区。

P2 四项任务与完成条件均由源码、定向测试和仓库外隔离构建直接验证：

- 导出器与 `rureal-ir` 现在输出完整声明归属（`module`/`package`/`binding`）、全部会话模块记录（含空模块契约）、完整结构体声明与稳定的无法绑定原因；版本升级为 **Schema 5 / IR 4 / 导出器 `RurealGlue/0.3.0`**，旧版 Schema 4 / IR 3 被新读取器成对拒绝。
- Struct 镜像资格从收集过程移到独立的安全分析阶段（`AnalyzeStructs` / `AnalyzeStruct`）；现有 25 个白名单/夹具结构体继续产出布局证明与原有能力，新增声明默认按证据决定，缺少证据时仅保留元数据并关闭按值绑定能力。
- 隔离副本中接入新导出器、严格读取器、胶水生成与 `Build.cs` 路径，完成真实 Editor UBT 构建；UHT 会话清单与导出模块清单逐项一致，全部外部引用按原因码解释；正式（生产）构建未切换默认入口，生产产物保持原有配套快照与 `generated.rs` 基线。
- 文档与契约测试同步更新；P2 完成条件满足，重构方案中 P2 复选框据直接证据勾选。

## 2. 清单 / IR 契约变化与版本配套

### 2.1 版本升级

| 项 | 变更前 | 变更后 | 源码 |
| --- | --- | --- | --- |
| `reflection-schema` | 4 | **5** | `Source/RurealGlue/Exporter/ReflectionSpecs.cs`、`Rust/crates/rureal-ir/src/lib.rs` |
| `reflection-ir` | 3 | **4** | 同上 |
| `exporterVersion` | `RurealGlue/0.2.0` | **`RurealGlue/0.3.0`** | `ReflectionSpecs.cs` |
| 模块归属清单 | 已有文件，无严格模型/读取器 | `RurealModules.json` 严格模型与校验 | `Rust/crates/rureal-ir/src/module_manifest.rs`、`rureal-codegen/src/corpus.rs` |

新旧版本必须成对使用：新读取器 `parse_snapshot` / `parse_module_manifest` 对 Schema 4 / IR 3 或更早版本返回 `incompatible_version` 与重建提示；新导出器只写 Schema 5 / IR 4。`RurealSchema.json`、`RurealModules.json` 与分片内 `engine` 身份逐字段交叉核对，缺失或混用任一文件都会在进入生成前停止。

### 2.2 分片声明字段

每个 `TypeDef`（Class/Struct/Enum/Interface/Delegate/Builtin）新增必需字段：

- `module`：所属 UHT 模块短名；校验必须与完整反射路径 `/Script/<Module>.<Type>` 的模块段一致。
- `package`：所属 UHT 包 `SourceName`（如 `/Script/Engine`）；校验必须与反射路径的包前缀一致。
- `binding`：`{ "status": "Generated" }` 或 `{ "status": "MetadataOnly", "reasonCode": "...", "reason": "..." }`。`Generated` 不允许携带原因；`MetadataOnly` 必须同时提供非空稳定原因码与说明。

精确类型改为：

- `ExternalTypeDef` 新增 `reasonCode`：`ExportedInOtherModule` / `NotInUhtSession` / `UnnamedDeclaration`，与原有 `reason`、`origin`、`capabilities` 一起说明缺失来源；校验要求目标确实存在于其他分片（对 `ExportedInOtherModule`），且不得把同分片内声明误报为外部类型。
- 结构化体（`StructDef`）：`Generated` 必须携带 `layout.mirrorable = true` 的布局证明；`MetadataOnly` 不得声明镜像证明，且其能力清单不得开启 `hashable`/`valueParam`/`outParam`/`constRefParam`/`returnValue`；默认能力由证据决定（无证据扩展体默认全关闭，旧导出能力字段仍保留在明确清单中）。
- 诊断诊断补充 `struct_mirror_evidence_missing`、`struct_mirror_fixture_invalid`、`unnamed_struct_field`、`fixed_array_field`、`bitfield_field`、`nested_struct_unproven`、`unsupported_field_shape`、`unbindable_member_type`、`unbindable_signature_type`、`unrepresentable_enum_variant`、`unnamed_property_skipped` 等稳定代码；每个诊断保留 `typeKey` 与可选 `member`。

### 2.3 模块清单契约

`RurealModules.json` 由 UHT 导出器继续作为唯一会话事实来源输出（不引入第二套发现逻辑），并新增严格读取与校验：

- 顶层 `schemaVersion`/`irVersion`/`exporterVersion`/`identity`/`modules`；
- 每个模块记录 `name`、`moduleType`（枚举校验，仅允许 Epic `UHTModuleType` 值）、`isPartOfEngine`、`packages`、`empty`、`shard`、`hash`；
- 拒绝重复模块名、重复包归属、非法分片名或摘要、缺失清单；`rureal-codegen` 严格核对 `RurealSchema.json` 与 `RurealModules.json` 身份一致、分片集合一一对应、每个分片 `engine.module` 与模块记录一致、声明包属于对应模块的 `packages`、分片声明数为空时 `empty` 必须为真（保留空模块记录）。

## 3. 导出器与安全分析改动

`Source/RurealGlue/Exporter/ReflectionExporter.cs`：

- 收集阶段遍历全部 `Session.Modules` 的包与嵌套类型，输出全部 705/698 等会话模块的分片；结构体不再在 `Walk` 阶段按白名单过滤，全部带反射名的结构体进入声明集合，补齐被引用但未直接遍历的声明，保证跨分片引用闭合。
- 新增安全分析阶段 `AnalyzeStructs` / `AnalyzeStruct`：在白名单 `MirroredStructNames` 或 `RurealMirrorFixture` 元数据证据下继续计算既有布局证明（字段大小/对齐/偏移与强制对齐完全沿用），否则输出 `MetadataOnly` 与具体原因；对位域、定长数组、匿名字段、不可镜像字段形状、嵌套未证明结构体、基类未证明等逐项产生诊断。现有可镜像类型仍产出 `layout` 与原有能力；新增声明默认 `MetadataOnly` 且 `valueParam`/`outParam`/`constRefParam`/`returnValue`/`hashable` 全为 false。
- 所有声明写入 `module`/`package`/`binding`；外部引用通过全局类型目录分类为 `ExportedInOtherModule`（给出所属模块与分片名）或未在 UHT 会话/无反射名原因；对引用 `MetadataOnly` 结构体的属性/函数/委托签名关闭能力并记录原因诊断；枚举未解析或无符号负值变体记录 `unrepresentable_enum_variant` 而不静默丢失处理结果。
- 空模块按会话模块仍写入分片（`types`/`externalTypes`/`diagnostics` 为空数组与完整 `engine` 身份）并在 `RurealModules.json` 中记录 `empty: true`；本次隔离会话中旧的 25 个生产“空模块”因完整声明导出而确实拥有结构体声明，因而变为非空，空模块记录/校验由新增合成契约测试覆盖。

`Rust/crates/rureal-codegen/src/`：

- `adapter.rs` 使用声明的 `module` 与 `package`（并校验与路径一致），`StructDef` 携带 `mirrorable` 与绑定原因。
- `render/module.rs` 与 `render/summary.rs` 只生成经 IR 布局证明为可镜像的结构体；`MetadataOnly` 声明保留在语料和诊断中但不进入 Rust 绑定，引用它的成员按原限制隔离。
- `corpus.rs` 强制读取并校验 `RurealModules.json`，与 `RurealSchema.json`、分片摘要、会话模块身份和声明包归属交叉核对。
- `rureal-ir/src/validate.rs` 校验声明归属/绑定、结构与能力一致性、外部原因码；隔离成员允许保留不可按值绑定的形状（不强求哈希位置），但可调用/可读写成员仍拒绝不可绑定类型。

## 4. 测试与证据

### 4.1 定向离线 Rust 测试与格式

```text
cd D:/UnrealProjects/RurealExample/Plugins/Rureal/Rust
cargo test -p rureal-ir -p rureal-codegen -p xtask --offline --locked
cargo fmt --all -- --check
```

- 退出码 **0**；汇总 **313 passed / 0 failed / 1 ignored**（43 个测试目标/结果行；其中 `rureal-ir` 新增 `module_manifest` 4 项与校验规则 10 项，`rureal-codegen` 新增 `p2_contract` 4 项等）。日志 `Saved/Logs/P2Isolated-20261223-rust-tests.log`（SHA256 `90a7f20f47d82c4e206f3437366be36f9a9605ce85480f5395ef87cae4e6d085`）。
- `cargo fmt --all -- --check` 退出码 **0**（格式化后复查）。
- 关键契约测试覆盖：旧 Schema 4 / IR 3 样本被拒绝；缺失 `package`/`binding` 被严格拒绝；`MetadataOnly` 结构体默认关闭能力、若能力开启或属性可读写则拒绝；Generated 结构体缺布局证明被拒绝；`RurealModules.json` 缺失/重复模块/未知 moduleType/重复包/身份混用/空模块标志错误/覆盖缺失被拒绝；`RurealSchema.json` 与模块清单/分片身份混用被拒绝；元数据声明保留但不进入生成。

### 4.2 契约预检与跨语言路径样本

```text
pwsh -NoProfile -File Plugins/Rureal/Build/Scripts/Test-RurealReleaseContract.ps1
pwsh -NoProfile -File Plugins/Rureal/Build/Scripts/Test-RurealPathEncoding.ps1
```

- 发布契约预检退出码 **0**：`host ABI v6, class ABI v24, type ABI v9, schema v5, IR v4, exporter RurealGlue/0.3.0, max container depth 4, schema identity RurealSchema.json; script types 31, capability bits 15, capability kinds 31`；`Source/index precheck only`。同时把脚本中 P1 拆分后的渲染契约检查更新到 `render/summary.rs`、`render/module.rs` 并加入 `module_manifest.rs` / `MODULE_MANIFEST_FILE` 检查。日志 `Saved/Logs/P2Isolated-20261223-release-contract.log`（SHA256 `a6854c9dd22c8e646dd1c51a8b3cf019b445a75ea200920c0c5311772bb8a986`）。
- 路径编码跨语言样本退出码 **0**：`Path encoding vectors passed: 8 (exporter + Build.cs)`，覆盖空格、Unicode、`%`、空串 `%00`、`x.y` 等；日志 `Saved/Logs/P2Isolated-20261223-path-encoding.log`（SHA256 `99e4a9d450f6f304dbd0b87c20a4c7bd73df29fd21f00bbb7b5f21664d20d611`）。

### 4.3 隔离环境真实 Editor UBT（新导出器/读取器/胶水/Build.cs）

在仓库外临时副本 `C:/Users/TrifingZW/AppData/Local/Temp/RurealP2Isolated-20261223`（17MB，复制 `Source`/`Config`/`RurealExample.uproject`/`Plugins/Rureal` 源码与 Rust 源码，复制新构建的 `xtask.exe`，不包含生产 `Intermediate`/`Binaries`/Cargo 目标缓存）执行真实 Editor UBT。为隔离副本移除 `RurealTests` 模块与 `Plugins/UnrealSharp`（前者非 unity 构建暴露既有 `RsTestFixture.h` 未显式包含问题，后者为 6 个非 P2 模块；均未修改生产源码），并设置 `CARGO_TARGET_DIR=<隔离副本>/Plugins/Rureal/Rust/target` 使生成器镜像不写入生产路径。

```text
CARGO_TARGET_DIR=<ISO>/Plugins/Rureal/Rust/target \
RUREAL_GENERATOR_TOOL=<ISO>/Plugins/Rureal/Rust/target/debug/xtask.exe \
dotnet "C:/Users/TrifingZW/Epic Games/UE_5.9/Engine/Binaries/DotNET/UnrealBuildTool/UnrealBuildTool.dll" \
  RurealExampleEditor Win64 Development -WaitMutex \
  -Project=<ISO>/RurealExample.uproject -Log=<ISO>/Saved/Logs/P2Isolated-Editor-UBT8.log
```

- 隔离 UBT 最终退出码 **0**：UHT `RurealExampleEditor` 处理 **31.1166816s**，新 `RurealGlue` 导出全部会话分片与 `RurealModules.json`/`RurealSchema.json`，新 `rureal-codegen` 生成 `generated.rs` 镜像与全部模块/聚合胶水，UBT 编译 `RsGeneratedGlue.cpp` 并链接 `UnrealEditor-Rureal.dll`；`Referenced directory` warning 计数 **0**。日志：`Saved/Logs/P2Isolated-20261223-UBT7.log`（SHA256 `ef454c0d051e5409fab80b12f8e87d426b84807234107d74f1c64ade88ad8f04`，完整 UHT/首次构建）、`...-UBT8.log`（`3e0a3c7a49ba9adbc16a649aab803a89afbd40a50767a312165d2a374c5f7978`）、`...-UBT8.console.log`（`6eae743b83d73047010d7048bc95f52784821d486c8f305a06bed72e0bae2e5b`）。独立再次运行 `xtask generate --project <ISO>`（带 `CARGO_TARGET_DIR`）退出码 **0**。
- **UHT 会话与导出清单**：隔离 UHT manifest `RurealExampleEditor.uhtmanifest` 列出 **698** 个模块，`RurealModules.json` 记录 **698** 个模块（0 空模块），缺失 **0**、多余 **0**；`RurealSchema.json` 列出 698 个分片且与模块清单哈希/身份一一匹配。生产原会话 705 模块 = 本隔离 698 + 未复制 UnrealSharp 6 模块 + 移除 RurealTests 1 模块；生产旧导出中被跳过的 25 个“空模块”在新完整声明中各有 1–25 个结构体声明（如 `AudioSynesthesiaCore` 5、`AutomationMessages` 25），因此 `empty: true` 计数变为 0，空模块契约由合成 `p2_contract::empty_module_is_recorded_and_cross_checked` 验证。
- **完整声明与无法绑定原因**（`Saved/Logs/P2Isolated-20261223-evidence.txt`，SHA256 `4872c5761eb9abb51c96e239b752c23ec2a4ee57b7359f4c496dbb2a423ee334`）：698 分片共 **24,389** 个声明（Class 10,275 / Struct 10,144 / Enum 3,590 / Interface 380）；`binding` 计数 `Generated = 14,270`、`MetadataOnly = 10,119`（全部 `reasonCode = struct_mirror_evidence_missing`）；诊断计数 `struct_mirror_evidence_missing 10,119`、`unbindable_member_type 6,072`、`unbindable_signature_type 5,951`、`unsupported_callable_signature 5,955`、`unrepresentable_enum_variant 1,223`、`unsupported_member_shape 67`。所有声明具备 `module`/`package`/`binding`，包归属、路径模块、绑定与能力不一致计数为 0。
- **缺失引用原因逐项解释**：全部分片外部引用 **8,206** 条，`reasonCode = ExportedInOtherModule` 8,206；`NotInUhtSession = 0`、`UnnamedDeclaration = 0`。逐条检查外部目标均在同会话另一模块的导出声明中存在，原因文案中所述模块与目标声明模块一致，目标缺失/同分片误报/原因码不匹配计数均为 0（`externalTargetsMissing=0`、`externalReasonModuleMismatch=0`、`structuralErrors=0`）。
- **产物与哈希**：`RurealSchema.json` SHA256 `47dc39f23def334e75fed1b4179b00c856ec621e55d1417ae4b808ab99e5497d`（聚合 `hash sha256:0501ab51eaa6238315467d21a66d583948bb35efacd85cd3c085636a592e6b2c`），`RurealModules.json` SHA256 `6d318b6fcf01402790971e3da619a0eed0d727cb16669ae1103cddee5c54901d`；聚合胶水 `Intermediate/Rureal/Generated/RurealExampleEditor/RurealGeneratedGlue.inl` SHA256 `345c6deb5b09839cd117ba1c1fb2bf9ea8c2c8728cbdc92b7727e85ab305fb3e`，指针 `sha256:5d50d7a18e48e4666335018c91f00e8f4b61864c1125c448541732237c3ae3a9`，`ModuleCount = 698`，模块胶水 698 个；`UnrealEditor-Rureal.dll` SHA256 `89f679a7e0741efba40e6f6679fd1be0c09e58e5c4b4c914e8dcdd8bee93e0e7`（2,882,048 字节）含聚合指纹 **1** 次；`.rureal-generated` 内容 `RurealExampleEditor`；`Rureal.Shared.rsp` 含两个 `Intermediate/Rureal/Generated` 包含根，`RsGeneratedGlue.cpp.dep.json` 含 **699** 个 `RurealGeneratedGlue.inl`（聚合 + 698 模块）；隔离 `generated.rs` 镜像 SHA256 `d125c1be877aa9096655283f4b12234ffb4abf7afb8ce61a218841f29275731b`（195,675,755 字节）。证据文件 `Saved/Logs/P2Isolated-20261223-evidence.txt` 与日志清单 `Saved/Logs/P2Isolated-20261223-evidence.sha256`。
- **隔离副作用与恢复**：一次未设置 `CARGO_TARGET_DIR` 的手工隔离 `xtask generate` 曾把镜像写到生产 `Plugins/Rureal/Rust/target/rureal/generated.rs`；已从 Cargo OUT_DIR 的既有只读副本恢复，恢复后生产文件大小 196,727,531 字节、SHA256 `13b5dccfc8a77e770a89762fdf51162470aa44f3c6b7e0689e55f8dad97a02c0`（与 P0/P1 基线一致），后续隔离运行均显式设置 `CARGO_TARGET_DIR`。生产 `Intermediate/Rureal/Reflection` 未重新生成，保持原有 schema 4 / IR 3 配套快照；生产 `generated.rs`、`my-module`、默认生成入口与生产目标规则未改。

## 5. 完成条件、复选框与仍开放项

- **本次 UHT 会话所有模块均有记录**：隔离 UHT manifest 698 模块与导出模块清单 698 条一一对应（缺失 0、多余 0）；空模块记录与 `empty` 一致性由 `p2_contract` 覆盖。
- **每个声明可追溯**：24,389 个声明全部带 `module`/`package`/`binding`，`MetadataOnly` 10,119 个各有稳定原因码；诊断与外部引用原因码完整，结构错误 0。
- **损坏或混用快照无法进入生成**：旧版本/缺失样式/损坏模块清单/身份混用/空标志重复/分片缺失/包归属错误测试与隔离构建均确认拒绝。
- **新旧版本成对导出器/读取器**：Schema 5 / IR 4 / `RurealGlue/0.3.0` 同步升级；新读取器拒绝 Schema 4 / IR 3 之前的旧样本，隔离导出与严格读取成对通过。
- P2 三项复选框据上述直接证据勾选；未进入 P3+。
- **仍开放/未宣称**：未运行生产工程完整构建（生产仍保持旧 schema 4 快照与 `generated.rs` 基线，需在新代码正式构建时成对重跑 UHT/生成）；未实现 §7.3 生产 Cargo 分包工作区（P3）、默认入口切换（P4）、模板/脚本迁移（P5）、旧路径移除（P6）；未验证 Game/Shipping、PIE、热重载、Cook/Package、完整 workspace 测试、Miri/UE 5.8 快照或发布验收；隔离副本移除的 `RurealTests`/UnrealSharp 不代表生产模块支持范围；不宣称类型安全整体验收通过。直接并发 UHT 的既有不安全限制保持开放。

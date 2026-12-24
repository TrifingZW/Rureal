# Rureal ABI 契约与反射快照迁移

本文件与 [`README.zh-CN.md`](../README.zh-CN.md)、[`Templates/Blank/README.md`](../Templates/Blank/README.md)、[`Templates/RustOnly/README.md`](../Templates/RustOnly/README.md) 及 `Build/Scripts/Test-RurealReleaseContract.ps1` 互相校验。版本号的唯一来源是源码常量；本文只做镜像，不构成第二套事实来源。

## 当前 ABI 与反射版本

| 版本线 | 当前值 | 源码声明 | 用途 |
|---|---|---|---|
| `host-abi` | `6` | `Rust/crates/rureal-sys/host_abi.inl`（`RUREAL_HOST_VERSION`） | 宿主表、`FRsHostTable` 与 DLL 握手 |
| `class-abi` | `24` | `Rust/crates/rureal-sys/src/script.rs`（`SCRIPT_ABI_VERSION`）、`Source/Rureal/Public/Interop/RsInterop.h`（`ScriptAbiVersion`） | 脚本类描述符头部 |
| `type-abi` | `9` | `Rust/crates/rureal-sys/src/descriptor.rs`（`SCRIPT_TYPE_ABI_VERSION`）、`Source/Rureal/Public/Interop/RsInterop.h`（`ScriptTypeAbiVersion`） | 枚举、结构体、接口与委托描述符头部 |
| `reflection-schema` | `5` | `Source/RurealGlue/Exporter/ReflectionSpecs.cs`（`SchemaVersion`）、`Rust/crates/rureal-ir/src/lib.rs`（`SCHEMA_VERSION`） | UHT JSON 的 `schemaVersion` |
| `reflection-ir` | `4` | `Source/RurealGlue/Exporter/ReflectionSpecs.cs`（`IrVersion`）、`Rust/crates/rureal-ir/src/lib.rs`（`IR_VERSION`） | 每个反射分片独立必填的 `irVersion` |

导出器版本为 `RurealGlue/0.3.0`，容器最大嵌套深度为 `4`，分片身份文件为 `RurealSchema.json`，模块归属清单为 `RurealModules.json`。快照身份由 UBT 写入的 `BuildRequest.json` 显式传入（`targetName`、`targetType`、`configuration`、`platform`、`architecture`），导出器与 UHT Manifest 的 `TargetName`/`IsGameTarget` 交叉核对，不从宿主进程、命令行或目录名推断。`RurealSchema.json` 写入完整 `identity`（含 `targetType`）、聚合 `hash` 与全部分片摘要；缺失、损坏、分片不一致或混合身份的语料会被 `rureal-codegen`、`xtask` 与 `RurealGlue` 拒绝（旧单文件 `rureal-engine/build.rs` 生成链已在 P6 移除）。能力位清单（`Rust/crates/rureal-sys/capabilities.inl`、`type_capabilities.inl`）与投放清单格式是独立契约，不随上表数字自动变化。

## 生成链与 ABI 指纹

- `RurealGlue` 先为每个模块写出 `Intermediate/Rureal/Reflection/*.rureal.json` 与模块清单 `RurealModules.json`，最后写出 `RurealSchema.json`；空模块同样生成分片并进入清单，使空模块增删改变 schema 哈希。分片包含 `schemaVersion`、`irVersion`、`exporterVersion` 及引擎身份（含 `targetType`）。
- `rureal-ir` 严格解析当前 `schemaVersion 5 / irVersion 4`；`parse_snapshot` 与模块清单读取器对其它版本（包括旧 schema 4 / IR 3、schema v3 / IR v2 与 v2 / v1）返回 `incompatible_version` 诊断并给出迁移提示；新旧导出器/读取器必须成对使用。`rureal-codegen` 不再包含 legacy 适配器、旧格式分支或单文件 `generated.rs` 生成入口；消费前强制校验 `RurealSchema.json`、`RurealModules.json`、分片摘要、模块覆盖（含空模块）与共同身份，生产输入必须由当前 `RurealGlue` 重新导出。
- 每个声明记录 `module`、`package` 与 `binding`（`Generated` 或带稳定 `reasonCode`/`reason` 的 `MetadataOnly`）；结构体镜像资格在收集后的安全分析阶段按显式布局证据决定，元数据声明的能力默认关闭按值绑定，外部引用以 `reasonCode`（`ExportedInOtherModule` / `NotInUhtSession` / `UnnamedDeclaration`）解释缺失来源。
- 每个分片计算受保护的 ABI 指纹（`sha256:...`），输入覆盖 schema/IR 版本、引擎身份、规范化类型与布局证明、外部类型声明、能力清单、`host-abi`、`type-abi` 与 `rureal-codegen` 版本。完整输入集的指纹在单分片时取自身，多分片时对排序后的分片指纹做域分隔 SHA-256（域前缀 `rureal-artifact-abi-v1`）。
- 目标工作区 `bindings/src/abi.rs` 包含 `RUREAL_ABI_FINGERPRINT`、`RUREAL_TARGET_TYPE` 及 `RUREAL_CODEGEN_VERSION`、`RUREAL_SCHEMA_VERSION`、`RUREAL_IR_VERSION`、`RUREAL_HOST_ABI_VERSION`、`RUREAL_DESCRIPTOR_ABI_VERSION` 常量与 NUL 结尾静态字节；脚本入口宏 `#[entry]`（或 `#[entry(bindings = ue)]`）在每个 cdylib 中导出恰好一次 `#[unsafe(no_mangle)] extern "C" fn rureal_generated_abi_fingerprint() -> *const c_char`（返回 NUL 结尾的静态 `sha256:` 字符串）。生成 C++ 胶水输出到 `Intermediate/Rureal/Generated/<Target>/<Module>/RurealGeneratedGlue.inl`，并写出聚合文件 `Intermediate/Rureal/Generated/<Target>/RurealGeneratedGlue.inl`；模块文件与聚合文件都定义 `RurealGeneratedAbiFingerprint`。固定源码 `Source/Rureal/Private/RsGeneratedGlue.cpp` 与 `Source/Rureal/Public/Interop/RsGeneratedGlue.h` 在生成物存在时包含聚合文件并暴露 `Rureal::Generated::HasGeneratedGlue()` / `GetGeneratedAbiFingerprint()`。
- 生成快照自带的 `abiFingerprint` 若存在但与计算结果不一致，codegen 返回 `[abi_fingerprint_mismatch]` 并提示用当前 `RurealGlue` 重新导出；这是生成期拒绝。`static_assert` 在 `RUREAL_EXPECTED_ABI_FINGERPRINT`、`RUREAL_EXPECTED_HOST_ABI_VERSION`、`RUREAL_EXPECTED_CLASS_ABI_VERSION`、`RUREAL_EXPECTED_DESCRIPTOR_ABI_VERSION` 已定义时校验生成胶水。宿主在模块加载的 Probe 阶段先解析 `rureal_abi_version` 并拒绝 ABI 不匹配的库；随后由 `Source/Rureal/Private/Runtime/RsModuleFingerprint.cpp` 在宿主含生成胶水时直接解析 `rureal_generated_abi_fingerprint` 并与 `Rureal::Generated::GetGeneratedAbiFingerprint()` 比较：缺失、空或 `sha256:` 不一致会在进入模块前拒绝加载；宿主没有生成胶水时记录 `HostGlueUnavailable` 并走旧路径。类与反射描述符在注册时逐个校验头部 ABI/尺寸，类型/成员句柄由 `Source/Rureal/Private/Types/RsHandleRegistry.cpp` 维护反射世代。
- 目标绑定工作区位于 `Intermediate/Rureal/Bindings/`，索引 `RurealBindings.json` 记录完整目标身份（`target`/`targetType`/`configuration`/`platform`/`architecture`）、`snapshotHash`、`abiFingerprint`、包/模块/类型映射、冲突诊断（`rootAliases.conflicts`，不再导出根级别名）以及全部受管文件的 SHA-256 清单。`bindings/src/abi.rs` 保存版本常量与 NUL 结尾指纹字节；脚本使用 `ue = { package = "rureal-bindings", path = ".../Intermediate/Rureal/Bindings/bindings" }` 与 `#[entry(bindings = ue)]`，每个 cdylib 恰好导出一次 `rureal_generated_abi_fingerprint`。`ue::fastpath` 门面重导出 `ActorHandle` 与读取函数；类型只通过规范路径 `ue::<module>::<Type>` 访问，P6 已移除过渡根级别名（无生产/模板/夹具/示例迁移依赖，仅更新了原本断言别名的测试；旧清单仍指向插件 `rureal-engine` 的用户必须显式迁移 Cargo 依赖，`cargo xtask migrate` 只读检查并提供 `--diff` 差异，仅加 `pub use` 无法修复失效路径）。部署与自动化检查按工作区文件清单与目标身份核对；P6 已删除单文件 `generated.rs` 渲染入口、`OUT_DIR/generated.rs` 引入、`target/rureal/generated.rs` 检查副本与 `cargo xtask generate --legacy`，默认构建链只保留目标工作区生成。
- 生成胶水与其他生成物不得进入版本库；`.gitignore` 与 `Test-RurealReleaseContract.ps1` 负责拦截已追踪生成物。
- 迁移只读检查：`cargo xtask migrate --project <Project>`（加 `--diff` 查看差异，默认不改写任何文件）。

## 发布检查

在插件根目录执行只读预检；它只检查源码声明与 Git 索引，不构建、不投放、不认证目标：

```text
pwsh -NoProfile -File Build/Scripts/Test-RurealReleaseContract.ps1
```

成功时输出一条 `Release declarations:` 摘要和 `Source/index precheck only` 提示；任何版本漂移、缺失文档/脚本、损坏链接或已追踪生成物都会以非零退出码失败。

发布复核是独立的证据步骤，读取冻结流水线目录中的 `release-review.json`，只打开文件，不启动 Unreal、不运行 Cargo、不清理目录，也不执行报告中记录的命令：

```text
pwsh -NoProfile -File Build/Scripts/Test-RurealReleaseReview.ps1 -PipelineDirectory <冻结流水线目录>
```

其三轮证据、交叉引用覆盖、预期工作树及退役路径/临时开关布局见 [`Interop-Alignment.zh-CN.md`](Interop-Alignment.zh-CN.md)。

### 保留的过渡入口

每项在所需证据到位前保持 `Present / Not removed`；预检拒绝删除、重复或标记为已移除但仍列出未满足证据的行。它们必须在下次宿主 ABI 破坏性发布前结束，不构成第二套版本声明。

已完成收口并从过渡表移除（预检脚本拒绝这些旧路径或标记重新出现）：`ir-legacy-schema-v2`（已删除 `rureal-ir` legacy 适配器与 codegen 旧格式分支，旧版本输入以 `incompatible_version` 拒绝）、`core-legacy-conversion-api`（已删除 `script/convert.rs`、`script/access.rs`、`script/array.rs` 的 legacy 模块与旧默认返回/按名包装，公开调用点改用 `try_*`/句柄路径）、`objectptr-raw`（`ObjectPtr::raw()` 已收窄为 crate 私有，公开身份使用 `id()`/`handle()` 与 `UObj`/`UObjView`）、`path-hot-path`（具名 `Path::new` 仅限显式 `script/dynamic.rs` 动态边界与 `script/handle.rs` 类型化句柄内部存储；宏/属性/生产 StructSync 路径使用 `PropertyHandle<T>`/`PropertyPathHandle<T>` 与 `try_*`/句柄路径，`Rust/crates/rureal-core/tests/path_hot_path.rs` 审计测试覆盖，预检拒绝宏生产源码中的独立 `Path::new(`）、`bind-rsscript-per-kind-exports`（旧按类型 C 导出与 `keyed_bindings_rsscript*` 按类型行已移除，属性/结构体/路径/参数帧/容器/委托调用迁移到通用 `FRsValueCodec` 原语与 `ValueCodec*` cell/container/delegate/path 句柄原语；`Rust/crates/rureal-core/keyed_bindings_rsscript_{containers,delegates,structs}.inl`、`reflection_bindings_structs.inl` 与 `Source/Rureal/Private/Binds/Bind_RsScript_Structs.cpp` 已删除；`RurealInteropAutomationTests` 与相关 C++ 测试改用通用绑定并通过构建/定向 UE 测试）。

当前过渡表为空：所有保留的过渡入口均已完成收口并从表中移除，不再有 `Present / Not removed` 项。`Build/Scripts/RurealLegacyPerKindBaseline.txt` 现为空基线（零条 legacy per-kind 行）；`Build/Scripts/Test-RurealReleaseContract.ps1` 扫描 `keyed_bindings_rsscript*.inl` 与 `Bind_RsScript*.cpp` 的按类型宏行，把 `ValueCodec*`、`GetHandleRegistry*`、`Resolve*Handle`、`Validate*Handle`、`RegisterScript*` 与 `GetReflectionGeneration`/`InvokeParent`/`CallInterfaceFunction`/`ReplacePathValue` 这些非按类型注册或通用辅助入口排除在 legacy 分类之外；任何新增、重复或漂移的按类型导出/绑定都会以非零退出码失败并指出源码位置、绑定器、符号与键，更新基线必须经过显式评审。

当前通用 codec 生命周期与 cell 原语相关 additive keyed bindings 包含 `ValueCodecComposeContainerOwned`、`ValueCodecComposeStructOwned`、`ValueCodecDescribe` 及 `ValueCodecReflection*`/`ValueCodecFrame*` 系列；它们不提升任何 ABI/协议版本、不新增能力位，不属于旧 per-kind 导出。

### 迁移步骤

1. **停止并备份。** 关闭编辑器、游戏、watch/热重载与构建进程；备份源码、Cargo 清单/锁、资产、配置与回滚集；在任何投放前记录各目标的平台、架构、配置、feature、模块依赖与卸载策略。
2. **隔离失效产物。** 优先使用干净检出与独立 Cargo 目标目录；否则仅移出归属明确的旧输出：`Intermediate/Rureal/Reflection/*.rureal.json`、`RurealSchema.json`、`Intermediate/Rureal/Generated/`、`Intermediate/Rureal/Bindings/` 中本目标的受管工作区文件、UE 宿主/导出器中间物与收据、`Binaries/Rust/<Platform>/` 中同一身份的清单/顺序文件/库/收据。核对 `RUREAL_REFLECTION_DIR` 与 `CARGO_TARGET_DIR` 覆盖值；不要清空共享目录或删除其它目标。旧单文件 `OUT_DIR/generated.rs` 与 `target/rureal/generated.rs` 检视副本已在 P6 移除，不再产生。
3. **逐目标重建。** 用 UBT/UHT 重建插件与目标以重新导出；共享目录时每完成一个目标的投放再切换目标，或使用隔离工作区。`stage` 优先使用显式 `RUREAL_REFLECTION_DIR`；存在 `Reflection/Targets/` 时只接受对应目标的 `RurealSchema.json`。Editor 与 Game 分别重建，不能把 Editor 分片或库用于发行包。
4. **生成、构建、投放。** 项目 post-build 步骤调用 `cargo xtask stage --all --versioned` 时按其实际目标参数投放；未被投放的 crate 从插件 `Rust/` 目录执行 `cargo xtask stage`，显式填写 `--project`、`--manifest`、`--versioned`、`--target`、`--target-type`、`--configuration`、`--platform`、`--architecture` 及适用的 `--dependency`、`--features`、`--not-unloadable`/`--unloadable`。使用 `--load-order` 时在最后一次投放指定。目标工作区通过默认 `cargo xtask generate`（`--workspace` 仍接受）准备，脚本清单显式迁移为 `ue = { package = "rureal-bindings", path = ".../Intermediate/Rureal/Bindings/bindings" }` 并将入口改为 `#[entry(bindings = ue)]`（无参数 `#[entry]` 现默认解析 `ue`）；`cargo xtask migrate --diff` 只读列出待迁移清单与源码差异。目标工作区是唯一受支持的生成链；`cargo xtask generate --legacy`、单文件 `generated.rs`、`OUT_DIR/generated.rs` 引入与 `rureal-engine/build.rs` 已在 P6 删除。
5. **回收前核对。** 对照 `<module>.<Configuration>.<TargetType>.RurealLoad.json` 的身份、分片/库哈希、依赖与库路径，检查 `.target`、`TargetMetadata.json`、冷启动日志与 `Saved/Rureal/Startup.txt`；Game 重新 Cook/Package。确认所有清单、顺序文件、收据、暂存包与回滚集都不再需要旧版本后才回收。失败时整套回滚。
6. **逐目标重新投放。** 不复制或改名其它目标的清单、顺序文件或库；旧清单只可提供迁移设置，不能作为运行时回退。

### 验证与范围

- 只读契约预检：`pwsh -NoProfile -File Build/Scripts/Test-RurealReleaseContract.ps1`。
- 独立证据复核：`pwsh -NoProfile -File Build/Scripts/Test-RurealReleaseReview.ps1 -PipelineDirectory <冻结目录>`。
- **历史验证记录（2026-12-19）** 当日执行了 Win64 / UE 5.8 Development Editor UBT 构建（含夹具解耦后重建，结果 `Succeeded` 并投放 `my-module`），并使用 `Build/Scripts/Test-RurealAutomation.ps1` 构建/临时投放版本化夹具后运行全量 `Rureal` UE 自动化。该轮共启动 192 项，191 项 `Success`，0 项 `Fail`，仅既有 `Rureal.UnloadSafety` 触发 `UObjectArray::IndexToObject: Index >= 0` 断言崩溃（历史基线已复现），夹具在运行后自动清理。同日在先前最终迁移构建上采集了单次 `Rureal.Benchmark` 真实宿主侧基准（EXIT 0，见 [`Type-Safety-Benchmarks.zh-CN.md`](Type-Safety-Benchmarks.zh-CN.md) §2.1/§4.1/§6）。当时尚未运行 Game 目标、PIE/热重载/Cook/Package、Miri 与完整发布验收。各工作包当时的实现情况、离线 Rust 验证、UE 构建/测试记录与延期项汇总见 [`Plans/Type-Safety-Implementation-Plan.zh-CN.md`](Plans/Type-Safety-Implementation-Plan.zh-CN.md) §10。

当前项目进度、验收状态与开发顺序仅在 [`Roadmap.zh-CN.md`](Roadmap.zh-CN.md) 中维护。

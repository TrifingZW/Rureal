# Rureal 互操作对齐快照

本快照记录生成 IR、C++ 胶水、ABI 指纹、描述符构建器、宿主/模块端口与发布复核证据布局的当前对齐关系。版本数字以源码常量为准，见 [`Abi-Contract.zh-CN.md`](Abi-Contract.zh-CN.md)。各工作包的历史实现记录与当时尚未验证的 UE/UBT/Miri 项见 [`Plans/Type-Safety-Implementation-Plan.zh-CN.md`](Plans/Type-Safety-Implementation-Plan.zh-CN.md) §10。

当前项目进度、验收状态与开发顺序仅在 [`Roadmap.zh-CN.md`](Roadmap.zh-CN.md) 中维护。

## 当前对齐

- **IR 与生成物**：`RurealGlue` 输出 `schemaVersion 5 / irVersion 4` 分片、`RurealModules.json` 与 `RurealSchema.json`（含完整身份、`targetType` 与分片摘要）；`rureal-ir` 严格解析当前版本并校验布局证明/能力清单；`rureal-codegen` 校验快照后计算分片 ABI 指纹与完整输入集 `abiFingerprint`，在生成的 Rust 代码中写入 `RUREAL_ABI_FINGERPRINT`、`RUREAL_TARGET_TYPE`、`RUREAL_CODEGEN_VERSION`、`RUREAL_SCHEMA_VERSION`、`RUREAL_IR_VERSION`、`RUREAL_HOST_ABI_VERSION`、`RUREAL_DESCRIPTOR_ABI_VERSION`。
- **C++ 胶水**：标准布局下写出 `Intermediate/Rureal/Generated/<Target>/<Module>/RurealGeneratedGlue.inl` 与聚合文件 `Intermediate/Rureal/Generated/<Target>/RurealGeneratedGlue.inl`（非标准反射目录回落到 `<reflection_dir>/Generated/`；路径组件对 `[A-Za-z0-9_-]` 以外字节做 `%XX` 编码）。模块和聚合文件包含 `RurealGeneratedAbiFingerprint`，模块文件另含 `RurealGeneratedModuleAbiFingerprint`、版本常量与 `ReflectedTypes` 表；聚合文件定义 `Rureal::Generated::ActiveTarget`。`Rureal.Build.cs` 将生成根目录与目标目录加入 `PrivateIncludePaths` 并登记为外部依赖。固定源码 `Source/Rureal/Private/RsGeneratedGlue.cpp` / `Source/Rureal/Public/Interop/RsGeneratedGlue.h` 负责按 `__has_include("RurealGeneratedGlue.inl")` 包含聚合文件，并暴露 `Rureal::Generated::HasGeneratedGlue()`、`GetGeneratedAbiFingerprint()`。
- **指纹拒绝语义**：快照自带 `abiFingerprint` 与计算值不同会被 codegen 以 `[abi_fingerprint_mismatch]` 拒绝；版本不在当前 schema/IR（包括 schema v2 / IR v1）时返回 `[incompatible_version]` 与迁移提示，不再包含 legacy 适配器。脚本入口宏 `#[entry]`（无参数默认 `ue`，或显式 `#[entry(bindings = ue)]`）在每个 cdylib 中恰好导出一次 `#[unsafe(no_mangle)] extern "C" fn rureal_generated_abi_fingerprint()`，返回 `bindings/src/abi.rs` 提供的 NUL 结尾静态 `sha256:` 字符串。C++ 胶水在定义 `RUREAL_EXPECTED_ABI_FINGERPRINT` / `RUREAL_EXPECTED_HOST_ABI_VERSION` / `RUREAL_EXPECTED_CLASS_ABI_VERSION` / `RUREAL_EXPECTED_DESCRIPTOR_ABI_VERSION` 时编译期校验。宿主运行期先解析 `rureal_abi_version` 并拒绝 ABI 6 不匹配的库；随后 `Source/Rureal/Private/Runtime/RsModuleFingerprint.cpp` 在宿主含生成胶水时通过 `FPlatformProcess::GetDllExport` 直接解析模块的 `rureal_generated_abi_fingerprint` 并与 `Rureal::Generated::GetGeneratedAbiFingerprint()` 比较：缺失、空或不一致会拒绝加载，宿主无胶水时记录 `HostGlueUnavailable` 并走旧路径。描述符注册逐个校验 8 字节头部的 ABI/尺寸，类型/成员句柄由 `Source/Rureal/Private/Types/RsHandleRegistry.cpp` 的 `FRsHandleRegistry` 维护反射世代。
- **描述符构建器与 codec**：Rust 宏通过 `rureal_core::script::descriptor` 的强类型构建器（`TypeDescriptor`、`ClassDescriptor`、`FunctionDescriptor`、`PropertyDescriptor`、`ComponentDescriptor`、`EnumDescriptor`、`StructDescriptor`、`InterfaceDescriptor`、`DelegateDescriptor` 及 `ParamDescriptor` 等）生成静态描述符，并在 `descriptor.rs` 内提供结构校验；宿主侧 `Source/Rureal/Private/Runtime/RsScriptClasses.cpp`、`RsScriptDescriptors.cpp` 和 `Source/Rureal/Private/Types/` 负责 ABI/尺寸、类标志、组件图与注册回滚校验。数据导向值 codec 位于 `Source/Rureal/Public/Interop/RsValueCodec.h` 与 `Source/Rureal/Private/Types/RsValueCodec.cpp`（`FRsValueCodec`、`FRsValueCodecArena` 及通用读写原语）。codec arena 按 owner 归属（宿主共享 fallback、按 module token 的 module arena、无 token 模块按 entry scope 的 entry arena）；模块卸载/entry 失败只释放对应 owner，宿主 `Shutdown` 释放该宿主全部，`ValueCodecResetRegistry` 保留 host-wide 兼容重置。过期 codec 经成员归属校验后返回 `EResult::EntryFailed`（`codec handle expired or owner module unloaded`），Rust 映射为 `ScriptErrorCode::Rejected`，元数据访问仅读缓存。通用原语与反射 cell 原语通过 additive keyed bindings `ValueCodecComposeContainerOwned`、`ValueCodecComposeStructOwned`、`ValueCodecDescribe` 及 `ValueCodecReflection*`/`ValueCodecFrame*` 系列暴露，不提升版本或能力位；这些 additive 通用绑定不属于旧 per-kind 导出。
- **端口与能力**：宿主/模块边界定义在 `Source/Rureal/Public/Interop/RsHostAbi.h` 与 `RsInterop.h`；`capabilities.inl` 当前定义 15 个能力位（`TaskSchedulerV2`、`ModuleDependencies`、`LoadOrderFile`、`UnloadableModules`、`TaskDiagnostics`、`ReentrancyGuard`、`HostDiagnostics`、`StructuredErrors`、`ClassModuleInfo`、`DescriptorExtensions`、`DirectBindings`、`TypedHandles`、`DataCodecV2`、`ReflectionEpoch`、`GeneratedAbiFingerprint`）；宿主通过 `Rureal::Interop::GetHostCapabilities()` 暴露能力集。模块导出清单 `module_exports.inl` 分 `Probe`（`rureal_abi_version` 必需）、`BeforeEntry`（`rureal_entry` 必需，`rureal_shutdown`、`rureal_module_token` 可选）与 `AfterEntry`（`rureal_self_test_panic`、`rureal_self_test`、`rureal_active_calls` 可选）三阶段解析；`rureal_generated_abi_fingerprint` 由宿主在 ABI 探测后单独解析。
- **过渡项收口**：过渡表当前为空。`bind-rsscript-per-kind-exports` 已收口：`Bind_RsScript` 旧按类型 C 导出与 `keyed_bindings_rsscript*` 按类型行已移除，属性、结构体字段、路径元素、参数帧、返回帧、容器与委托调用迁移到通用 `FRsValueCodec` 原语及 `ValueCodec*` cell/container/delegate/path 原语；`Build/Scripts/RurealLegacyPerKindBaseline.txt` 为零行基线，`Build/Scripts/Test-RurealReleaseContract.ps1` 将 `ValueCodec*`、句柄、`RegisterScript*` 与 `GetReflectionGeneration`/`InvokeParent`/`CallInterfaceFunction`/`ReplacePathValue` 识别为非按类型入口，并拒绝任何新增/重复/漂移的按类型绑定。已收口项不再保留：legacy schema v2/IR v1 适配器及旧格式分支已删除；`rureal-core` 的 legacy `convert`/`access`/`array` 按名与默认返回模块已删除；公开 `ObjectPtr::raw()` 已收窄为 crate 私有；`path-hot-path` 已收口（具名 `Path::new` 仅限显式 `script/dynamic.rs` 动态边界与 `script/handle.rs` 类型化句柄内部存储，宏/UClass/StructSync 生产路径使用 `PropertyHandle<T>`/`PropertyPathHandle<T>` 与 `try_*` 路径，`Rust/crates/rureal-core/tests/path_hot_path.rs` 审计测试覆盖）。清单与替代入口见 [`Abi-Contract.zh-CN.md`](Abi-Contract.zh-CN.md) 的发布检查表。

## 发布复核证据布局

`Build/Scripts/Test-RurealReleaseReview.ps1` 读取一个冻结的 M5-05 流水线目录，要求目录中存在 `release-review.json`。读取器只打开根目录内被引用的文件，不写文件、不执行报告中的任何命令，也不启动 Unreal 或 Cargo。

### `release-review.json` 结构

```json
{
  "schemaVersion": 1,
  "pipeline": "M5-05",
  "frozen": true,
  "rounds": [
    {
      "id": "declaration-to-generated",
      "sources": [{ "path": "round1/declarations.txt", "sha256": "sha256:..." }],
      "generated": [{ "path": "round1/RurealBindings.json", "sha256": "sha256:..." }],
      "hostMarshaling": [{ "path": "round1/host_marshaling.cpp", "sha256": "sha256:..." }]
    },
    {
      "id": "failure-to-rollback",
      "failures": [{ "path": "round2/failures.log", "sha256": "sha256:..." }],
      "diagnostics": [{ "path": "round2/diagnostics.log", "sha256": "sha256:..." }],
      "rollback": [{ "path": "round2/rollback.log", "sha256": "sha256:..." }]
    },
    {
      "id": "clean-build-to-package",
      "build": [{ "path": "round3/build.log", "sha256": "sha256:..." }],
      "targetSnapshots": [{ "path": "round3/snapshot.json", "sha256": "sha256:..." }],
      "abiDescriptors": [{ "path": "round3/abi.json", "sha256": "sha256:..." }],
      "cargoArtifacts": [{ "path": "round3/cargo.txt", "sha256": "sha256:..." }],
      "packagingManifests": [{ "path": "round3/manifest.json", "sha256": "sha256:..." }]
    }
  ],
  "crossReferences": [
    {
      "id": "declaration-generated-marshaling",
      "round": "declaration-to-generated",
      "source": { "path": "round1/declarations.txt", "sha256": "sha256:..." },
      "target": { "path": "round1/host_marshaling.cpp", "sha256": "sha256:..." },
      "difference": "描述本轮声明与宿主编组之间发现的差异",
      "destination": { "path": "destinations/round1.md", "sha256": "sha256:..." }
    }
  ],
  "worktree": {
    "expected": ["Docs/Abi-Contract.zh-CN.md"],
    "observed": ["Docs/Abi-Contract.zh-CN.md"]
  },
  "retiredPaths": [
    {
      "path": "Source/Old/RetiredFile.cpp",
      "removed": true,
      "evidence": { "path": "evidence/removed.txt", "sha256": "sha256:..." }
    }
  ],
  "temporarySwitches": [
    {
      "name": "RUREAL_TEMP_SWITCH",
      "removed": true,
      "evidence": { "path": "evidence/switch.txt", "sha256": "sha256:..." }
    }
  ]
}
```

### 校验规则

1. 目录、`release-review.json` 及所有引用路径都必须位于冻结目录内；拒绝绝对路径、`..` 段、指向目录的引用和符号链接/重解析点。
2. 每个证据引用 `{ "path", "sha256" }` 的文件必须存在，且 SHA-256 必须与清单中的 `sha256:<64 位小写十六进制>` 一致。
3. `rounds` 必须恰好包含上述三个 `id`，字段名固定；每个类别的证据列表必须非空；不同轮次之间不得复用同一证据文件。
4. `crossReferences` 必须覆盖全部三个轮次；每项的 `round` 必须是已知轮次，`source` 和 `target` 必须是该轮次引用过的证据文件，`difference` 非空，`destination` 是存在的证据引用。
5. `worktree.expected` 与 `worktree.observed` 必须集合相等，代表预期工作树之外没有改动；`retiredPaths` 与 `temporarySwitches` 中每项的 `removed` 必须严格为 `true` 且提供存在的证据引用；退役路径不得出现在 `worktree.observed` 中。
6. `frozen` 必须严格为 `true`，`pipeline` 必须为 `M5-05`，`schemaVersion` 必须为 `1`。

**范围声明**：复核成立只表示证据索引结构与冻结文件一致，不等于 G3 或发布通过，不会把目标提升为 `Passed`，也不会更新路线图复选框。合成正反例可在临时目录构造（计算真实文件 SHA-256）以验证通过/拒绝路径，测试结束后需清理临时目录。

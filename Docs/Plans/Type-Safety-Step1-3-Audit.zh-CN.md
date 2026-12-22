# 类型安全第 1 步第 3 小点审计记录

> 2026-12-21，范围仅限 `RurealExample/Plugins/Rureal` 的 Rust 与 C++ 源码及现有测试。当前进度和后续顺序以 [Roadmap](../Roadmap.zh-CN.md) 为准。本记录不构成类型安全整体验收或发布验收。

## 1. 已覆盖

| 范围 | 结论与证据 |
| --- | --- |
| 类型身份 | `rureal-ir` 以规范路径为主身份并拒绝重复定义（`Rust/crates/rureal-ir/src/model.rs:54-59`、`validate.rs:126-147`、`1180-1223`）；`rureal-codegen` 按路径分配唯一 Rust 名称并保留同名后缀（`names.rs:58-99`） |
| 对象所有权 | `UObj` 以 `acquire`/`try_clone` 持有强引用，`Drop` 释放；`UObjView` 为非拥有视图（`binding/object.rs:44-149`、`177-186`）；引用池通过 `AddReferencedObjects` 保活（`Source/Rureal/Public/Runtime/RsReferencePool.h:19-23`、`RsReferencePool.cpp:65-90`） |
| 帧与容器借用 | `CallBuffer` 以 `PhantomData<Rc<()>>` 禁止 `Send/Sync`，并通过 token、live 和世代检查约束访问（`binding/engine.rs:878-890`、`1014-1108`）；`TypedCallFrame` 校验计划和布局（`script/types.rs:4469-4742`）；`cell.rs` 只做同步 FFI 转发 |
| 句柄与失效 | 宿主注册表对路径规范化并校验 `TypeId`、成员归属和 `ReflectionEpoch`（`Source/Rureal/Private/Types/RsHandleRegistry.cpp:148-251`、`307-333`）；Rust 句柄在访问前调用 `ensure_epoch`（`script/handle.rs:136-216`、`331-402`、`1077-1122`、`1306-1350`） |
| GC 与卸载 | 模块卸载调用 `Shutdown`、实例删除回调、`RemoveModule`、属性缓存重置和 codec arena 清理（`Source/Rureal/Private/Runtime/RsRuntimeHost.cpp:1193-1214`）；引用池仅在强引用计数非零时保活（`RsReferencePool.cpp:115-133`） |
| 错误传播（部分） | 句柄层、加载层和 codec 层已有 `ScriptResult` 路径；`Try` 写回和生成调用先暂存再提交（`rureal-codegen/src/render.rs:3579-3604`） |
| 双向编组（部分） | `TypedCallPlan`、`ScriptFrameValue`、`ParamArray`/`ParamMap`/`ParamSet` 和 `FRsValueCodec` 已有双向路径；`#[ustruct]`、`#[uclass]` 生成路径已覆盖多数类型 |

## 2. 本批修复的 Rust 侧缺口

### 2.1 显式路径不再回退短名（`rureal-codegen/src/names.rs:129-151`）

`resolve_class`、`resolve_struct`、`resolve_enum` 原先在 `TypeName.path` 存在但精确路径未命中时仍回退到短名表，可能把其他模块的同名类型绑定到当前生成类型。现在显式路径只允许精确路径命中，仅无路径的短名引用使用短名表。新增 `names.rs:351` 断言：导出 `/Script/First.Test` 与 `/Script/Second.Test` 后，`/Script/Other.Test` 必须解析为 `None`。

### 2.2 类句柄解析失败不再污染宿主注册表（`rureal-core/src/script/handle.rs:136-153`）

`ClassHandle::resolve_cow` 原先先调用宿主 `resolve_type`，再调用本地 `UClass::from_path`；本地失败时宿主已注册的类型条目可能残留。现在先完成本地类校验，再解析宿主类型句柄。新增 `handle.rs:3680` 测试：未知类路径返回 `NotFound`，宿主 mock 的 `types_by_path` 保持为空。原有宿主错误测试保留，并改用存在的类路径验证 `DuplicateConflict` 仍被传播。

### 2.3 无反射绑定时 `ObjectPtr` 容器键不再全部折叠（`rureal-core/src/script/container.rs:180-205`）

`RurealKey for ObjectPtr` 原先只使用 `ObjectPtr::id()`；没有反射绑定时 `id()` 恒为 0，两个不同指针会被当作同一键。现在优先使用宿主 id，id 为 0 时退回原始指针身份。`container.rs:784` 测试覆盖两个不同非空指针在无绑定情况下可作为两个不同 map 键。

### 2.4 `HandleCache` 命中前校验宿主条目仍有效（`rureal-core/src/script/handle.rs:109-117`、`1643-1684`）

`EpochScoped` 增加带默认实现的 `validate_cached` 钩子，六类句柄实现均调用各自的 `ensure_epoch`。缓存命中不再只比较 epoch：若宿主删除条目但未提升 epoch，校验失败后丢弃旧句柄并重新解析。新增 `handle_cache_revalidates_when_host_removes_entry_without_epoch_change` 测试，模拟删除成员条目且 epoch 不变，确认缓存返回新的成员句柄并通过 `ensure_epoch`。

### 2.5 路径读取、容器查询和属性读取传播宿主失败（`rureal-core/src/script/access.rs`、`convert.rs`、`cell.rs`、`value.rs`、`optional.rs`、`param.rs`、`binding/engine.rs`、`types.rs`）

`access.rs` 的 optional 状态、元素数值/对象/字符串探测和容器长度/状态查询检查 `ok`，宿主失败返回 `None`。`cell.rs` 新增 `try_read_property`、`try_write_property`、`try_read_struct_field`、`try_write_struct_field`、`try_read_path`、`try_write_path`、`try_frame_read`、`try_frame_write`、`try_frame_container_op` 等内部错误路径，使用 `codec_failure` 保留宿主 `EResult`、消息和索引。`convert.rs` 的数值、位、对象、字符串和结构体字段读取通过内部错误路径传播宿主失败。`RurealValue::try_read_property` 默认返回 `None`，标量、整数、布尔、字符串和对象/弱对象类型显式提供可失败读取；legacy `read_property` 保持旧默认行为。`Option<T>::try_read_property` 通过 `checked_container_state` 区分未设置、已设置和内层读取失败。`param.rs` 的容器长度查询检查 `frame_container_op` 的 `ok`；`binding/engine.rs` 新增 checked 长度查询并在 `types.rs` 的数组/映射/集合读取中使用，公开长度方法保持原有返回类型。

新增/更新的测试覆盖：`path_reads_and_container_queries_report_host_failure`、`checked_property_and_struct_reads_propagate_host_failure`、`legacy_compat` 的 checked 标量失败断言，以及容器/属性读取回归测试。

### 2.6 手动 `RurealValue` 类型补齐 checked 读取

`FName`、`FFieldPath`、`FGuid`、`FIntPoint`、`FIntVector`、`FMatrix`/`FMatrix44f`、`FTopLevelAssetPath`、`FPrimaryAssetType`/`FPrimaryAssetId`、`GameplayTag`、`FKey`、`FKeyEvent`、`FMargin` 实现 `try_read_property`，通过子字段的可失败读取组合；legacy `read_property` 不变。各文件补充合法零值/空值与宿主失败正反例测试。

### 2.7 `UObj`/`UObjView` 线程边界已实施

`UObj` 与 `UObjView` 增加私有 `PhantomData<Rc<()>>`，显式成为 `!Send + !Sync`，公开字段、构造方式和 API 签名保持不变。rustdoc 说明游戏线程约束、跨线程传 id 后在游戏线程重新 `acquire` 的方式，并增加 `thread::spawn`、`run_on_background` 和 `thread::scope` 的 `compile_fail` doctest。工作区内真实消费者 `runtime/selftest.rs` 的 `Mutex<Option<UObj>>` 迁移为游戏线程局部 `RefCell<Option<UObj>>`，不改变获取/释放语义。该公开 API 收紧已在基线冻结前完成。

### 2.8 参数帧容器元素读取 checked 路径

`binding/engine.rs` 为数组、映射、集合和返回值的数值/位/对象/字符串元素读取新增内部 checked 路径，使用 `cell::try_frame_read` / `cell::try_frame_container_op` 保留宿主 `EResult`、消息和索引；`param_array_numbers_into`、`bits_into`、`objects_into` 的 checked 版本检查长度查询和逐元素读取。公开方法保持原签名和旧返回行为并委托 checked 版本。`script/types.rs` 的数组/映射/集合参数与返回值元素读取全部改用 checked 路径，失败返回 `ScriptResult` 错误，合法 `0`、空字符串和空容器仍成功。`frame_tests.rs` 新增宿主 `ok=false` 但帧 current、批量逐元素失败和合法空值/零值正反例。

### 2.9 `#[ustruct]` 与内建 `StructSync` checked 同步

`rureal-macros` 的 `checked_property_read` / `checked_property_write` 覆盖标量、字符串/Name/Text/FieldPath、对象/弱对象/Lazy/Interface/Class/Soft、枚举、容器、可选、嵌套结构体和 metadata 字段；`#[ustruct]` 生成的 `try_sync_from_host` / `try_sync_to_host` 逐字段传播失败，合法零值、空字符串、空容器和未设置可选仍成功。`rureal-core` 为全部内建手写 `StructSync` 实现补充 checked 同步路径（`guid.rs`、`int_vector.rs`、`asset_path.rs`、`gameplay_tag.rs`、`gameplay_tag_container.rs`、`key.rs`、`input_event.rs`、`matrix.rs`、`primary_asset.rs`、`random_stream.rs`、`soft_object_path.rs`、`vector4.rs` 等），新增内部 checked 写入辅助并保留旧 `sync_from_host` / `sync_to_host` 行为。`StructSync` 默认回退仅保留给未覆写的自定义类型，`rureal-engine` 的 `FHitResult` 等仍留待后续。

### 2.10 引擎侧 `StructSync` 与 `cell.rs` 剩余 checked 入口

`rureal-engine` 为 `FHitResult`、`FLatentActionInfo`、`FInputActionValue`、`FPlane`、`FTransform` 实现 `try_sync_from_host` / `try_sync_to_host`，逐字段传播失败，全部读取成功后才提交，保留旧同步方法和公开 API。`cell.rs` 为 `frame_element_schema`、`container_element_read`、`container_op`、`delegate_op`、`path_container_op`、`path_insert`、`param_offset` 新增内部 `try_*` 路径并保留宿主 `EResult`/消息/索引；`access.rs` 与 `convert.rs` 的内部路径已优先使用 checked 版本。新增 rejecting/accepting mock 正反例测试。

### 2.11 对象强引用值与结构体 checked 解码

`ScriptValue::Object` 公开枚举/ABI 不变，`From<UObj<T>>` 保留 id-only 兼容行为并明确文档；新增 `OwnedScriptObject`（持有 `ObjectId` 和 `UObj<()>` 强引用，支持 `TryFrom<UObj<T>>`/`TryFrom<&UObj<T>>`、`value`、`to_ref`）以及 `ScriptValue::acquire_object`，让需要存活的拥有式路径可显式持有强引用，借用转换仍不额外增加引用。新增测试覆盖源 `UObj` 释放后拥有式值仍有效、消费式转换转移引用、借用转换不增加强引用计数。

`ScriptStructRef::decode` 保留既有签名和仅校验 FFI 布局的兼容行为；新增 `ScriptStructType`（关联常量 `TYPE_ID`）与 `ScriptStructRef::decode_typed<T>`，通过私有 `decode_checked` 先校验 TypeId（不匹配返回 `TypeMismatch` 且不产生值）再校验布局。新增匹配成功、TypeId 不匹配优先于坏字节、字节不足返回 `ConversionFailed`、旧 `decode` 兼容行为的测试。

### 2.12 异步加载 world 生命周期

`Loader` 不再跨 poll 保存非拥有原始 `ObjectPtr`，改为保存 `WorldContext`（`Absent`/`Id`/`Unresolved`）。带 world 时每次 poll 通过 `ObjectPtr::from_id(world_id)` 重新解析并校验 `is_null`/`is_valid`，失效时返回 `NotFound` 并只取消一次已启动请求，不再把过期指针传给宿主；首次 poll 后绑定可用时将 `Unresolved` 解析为 id 并丢弃原始指针。空 world 保留同步 `LoadObject` 退化路径，取消/销毁/无锁唤醒语义保持不变。新增正常带 world、首次 poll 后 world 失效/销毁、首次 poll 前无效 world、提前销毁/取消不重复释放、空 world 同步退化测试。

### 2.13 `SubclassOf` 与软指针 checked 读取

全量核对手写 `impl RurealValue` 后，除 `SubclassOf<T>` 与宏生成的 `SoftObjectPtr<T>`/`SoftClassPtr<T>` 外，生产实现均已提供 `try_read_property`（测试夹具除外）。`SubclassOf` 通过 `access::try_get_element_object` 区分合法空 id、合法非空 id 和宿主失败；软指针通过 `access::try_get_element_string` 区分合法空路径、非空路径和宿主失败。旧 `read_property` 兼容回退、写入和编码行为不变，新增两模块正反例测试。

### 2.14 模块关闭本地状态清理

`shutdown_impl` 保留原有静态变量清理、宿主回调注销和 shutdown shard 顺序，之后调用 `cleanup_local_state()`：`executor::cleanup()` 关闭队列并丢弃 pending 任务/Future，`instance::cleanup()` 清空 `LIFECYCLE`/`INSTANCES`，`selftest::cleanup()` 清空 `TEST_HANDLE` 并释放 `UObj`，`codec::cleanup()` 仅清本模块 metadata 缓存（不调用 `reset_registry`）。清理函数幂等，关闭后迟到 waker 不再入队或调度，`run_pending` 不恢复旧任务；实例/自检清理遵循游戏线程前提。新增执行器关闭/迟到唤醒、幂等、实例析构、测试句柄释放、codec 本地缓存与共享重置隔离测试。

## 3. 仍开放的 Rust 侧缺口（未在本批修改）

以下为审计确认、但本批未修改的缺口；需在后续小批中结合公开 API/ABI 约束处理：

| 优先级 | 缺口 | 证据 |
| --- | --- | --- |
| 中 | 手写 `RurealValue` 生产实现已全部覆盖 `try_read_property`（含 `SubclassOf` 与软指针）；仅测试夹具未实现 | `script/class_ref.rs`、`script/soft_ptr.rs` |
| 中 | `cell.rs` 新 `try_*` 已提供，但仍有部分旧兼容入口只返回 bool/元组，尚未全部切换到错误细节路径 | `script/cell.rs`、`script/access.rs` |
| 中 | 自定义类型仍保留 `StructSync` 默认回退；`rureal-engine` 手写类型已补齐 checked 覆写 | `script/class.rs`、`Rust/crates/rureal-engine/src/` |
| 中高 | `From<UObj<T>> for ScriptValue`、`ScriptValueRef` 和 `ToOwnedScriptValue for UObj` 仍为 id-only 兼容路径；拥有式存活需使用新增 `OwnedScriptObject` 或 `ScriptValue::acquire_object` | `script/dynamic_value.rs`、`script/value.rs` |
| 中 | `#[uclass(path = "...")]` 自定义路径未进入类描述符，宿主仍使用固定 `/Script/RurealGenerated` 路径 | `rureal-macros/src/macros/uclass.rs:70-72`、`Rust/crates/rureal-sys/script_descriptors.inl:174-197`、`Source/Rureal/Private/Runtime/RsScriptClasses.cpp:1145-1156` |
| 中 | `AsyncObject`/`AsyncPrimaryAsset` world 生命周期已在 `async_load.rs` 修复；其余审计缺口保留 | `runtime/async_load.rs` |
| 中 | 模块关闭时执行器、实例表、测试句柄和 codec metadata 清理已接入 `shutdown_impl`；剩余宿主/线程前提需真实宿主验证 | `lib.rs`、`runtime/executor.rs`、`runtime/instance.rs`、`runtime/selftest.rs`、`script/codec.rs` |
| 中 | 宿主缺少生成胶水或宿主指纹为空时仍走 `HostGlueUnavailable` 旧路径，产品策略待确认 | `RsModuleFingerprint.cpp` |

本轮已在 §7 关闭原“真实 DLL 指纹门禁验证未完成”缺口：不改生产运行时/公开 API/ABI/生成器输出契约，新增四个独立 `[workspace]` 夹具 crate 并扩展 `xtask --temporary-fixture` 白名单与测试；真实 UE 5.9 宿主逐次验证缺失、为空、不匹配均拒绝且入口标记未写入、匹配对照通过并写入入口标记、移除变体并重投对照后重启恢复，日志路径与关键行号见 §7。上表剩余的 `HostGlueUnavailable` 策略仍未确认。

## 4. 仅能由真实宿主验证

1. 指纹门禁：`RsModuleFingerprint.cpp:20-108` 与 `RsRuntimeHost.cpp:1035-1053` 已在真实 UE 5.9 宿主用四个独立 DLL 变体逐次冷启动验证：缺失、为空和不匹配均在 `rureal_entry` 前拒绝并输出对应诊断，入口标记未写入且 `my-module` 正常加载；匹配对照通过并写入入口标记；移除变体并重新投放对照后重启恢复加载。真实宿主自动化脚本集成已并入 `Build/Scripts/Test-RurealFingerprintGate.ps1`（见 §7）：脚本参数化 Project、Editor/Engine、Target、Configuration、Platform、Architecture、LogDir、MarkerDir 等，复用四个夹具与 `xtask stage --temporary-fixture`，依次冷启动并断言拒绝/匹配行为，在 finally 清理临时 DLL/清单、校验 `Binaries/Rust/Win64` 无 `rureal_fingerprint_*` 残留、校验目标收据前后 SHA256 一致，清理后再执行一次无夹具冷启动仅加载 `my-module`。宿主存在胶水但指纹为空时仍走 `HostGlueUnavailable`，产品策略待确认，保持开放。
2. 宿主 `ResolveTypeHandle` 的短名回退与别名注册、模块归属、GC/purge 后 `ReflectionObject` 失效、两个世代计数同步、并行 GC 清扫和真实 DLL 卸载后的原始指针生命周期，均需 UE 5.9 夹具验证。
3. 跨模块同名类型在真实双模块/热重载场景中的拒绝、回滚和重新注册，需要 UE 自动化；Rust mock 只能验证句柄层。

## 5. 启动诊断

- 现有 `RurealExample/Saved/Logs` 中保留 `UE59-ReceiptCheck-20261221-Full.log:1883-1895` 和 `Rureal-UE59-Cold-NoFixtures-20261221-InteropBitfields.log:1885-1897`，各有 13 条 `Condition failed`。日志文本来源与引擎 `LowLevelTestAdapter.h:135` 的 `CHECK` 宏一致，出现在 `FAutomationTestFramework::RunSmokeTests()` 启动阶段附近；尚未能确定具体失败的 Smoke 测试或 13 个 CHECK，不能断言已定位或与 Rureal 无关。
- `Rureal-UE59-Cold-NoFixtures-20261221-InteropBitfields.log:1835` 的 `LogFab: Error: EOS is not initialized.` 与同一命令行的 `-NoEOS` 和禁用 `OnlineSubsystemEOS`/`EOSShared` 参数对应；`FabAuthentication.cpp:204,288` 在 EOS 未初始化时输出。正常 EOS 启动日志没有该条错误。
- 复现条件：启动 UE 5.9 编辑器/命令件，分别保留正常 EOS 与 `-NoEOS` 禁用插件参数；收集启动阶段 Smoke 测试名称和 `LowLevelTestAdapter` 输出。影响：当前仅为启动日志诊断，未观察到对 Rureal 模块加载或冒烟测试结果的影响；后续需在 UE 宿主重建轮次复验。

## 6. 兼容接口核对

本批保留 `OwnedScriptValue`/`ToOwnedScriptValue`、`CallBuffer` 主体、旧反射回调、`RurealValue::read_property`/`write_property`、`Base::object` 与 `ObjectPtr::from_id`。这些接口仍被容器/属性编码、生成代码、宏参数同步、宿主帧编组或兼容测试调用；在替代路径和回归证据齐备前不删除。

## 7. 本批验证

- 完整 Rust 工作区按 crate 验证（`CARGO_INCREMENTAL=0 CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0`，离线锁定）：9 个成员全部完成，共 **903 passed / 0 failed / 1 ignored**（`rureal-sys` 24、`rureal-core` 475、`rureal-ir` 27、`rureal-codegen` 133 + 1 ignored、`rureal-macros` 65、`rureal` 23、`rureal-engine` 34、`xtask` 120、`rureal-benchmarks` 2）。日志：`Saved/Logs/Rust-workspace-round13.log` 与 `Rust-workspace-round13/`。
- UE 5.9 宿主重建：`Build.bat RurealExampleEditor Win64 Development -WaitMutex` 成功，`Result: Succeeded`；日志 `Saved/Logs/Verify-20261221-UBT.log`。
- 无夹具冷启动：仅加载 `my-module`，类注册和实例创建成功，`Rureal.InteropBitfields` 1/1 通过，退出码 0；日志 `Saved/Logs/Verify-20261221-Cold-NoFixtures.log`。
- 全量夹具自动化：192/192 通过，0 失败/跳过/崩溃，四个重点用例及 Benchmark 通过；临时夹具已清理；两份目标收据前后 SHA256 一致；日志 `Saved/Logs/Verify-20261221-AutomationFixtures.log` 及 before/after 记录。
- 启动诊断：无夹具冷启动复现 13 条 `Condition failed`（1819–1831）和 `-NoEOS` 下 `LogFab: EOS is not initialized.`（1769）；全量自动化复现 13 条 `Condition failed`（1868–1880），无 EOS 错误。具体失败 Smoke 测试仍未定位，不据此断言与 Rureal 无关。
- **2026-12-22 真实 DLL 指纹门禁（本轮最小改动，不改生产运行时/公开 API/ABI/生成器契约）**：新增四个独立 `[workspace]` 夹具 crate：`Tests/Fixtures/Rust/rureal_fingerprint_missing`、`rureal_fingerprint_empty`、`rureal_fingerprint_mismatch`、`rureal_fingerprint_match`；每个仅导出 `rureal_abi_version()->6`、最小 `rureal_entry` 存根及对应的指纹导出变体，入口写 `RUREAL_FINGERPRINT_MARKER_DIR/<crate>.entry` 并输出 `RUREAL_FINGERPRINT_ENTRY:<crate>`。校验扩展：`Rust/xtask/src/stage.rs` 的 `--temporary-fixture` 白名单加入上述四个夹具包名并继续校验清单必须位于 `Tests/Fixtures/Rust/<package>/Cargo.toml`；`Rust/xtask/tests/stage.rs` 新增变体接受/拒绝与夹具隔离契约测试。
  - 命令：`cargo test -p xtask --offline` 通过 **121 passed / 0 failed**（57 单元 + 6 + 5 + 0 + 6 + 14 + 4 + 4 + 25 集成）；`cargo fmt --all -- --check` 及四个独立夹具的 `cargo fmt -- --check` 通过；`pwsh -NoProfile -File Build/Scripts/Test-RurealReleaseContract.ps1` 退出码 0，输出 `Source/index precheck only`。
  - 实际投放命令（每个变体逐次执行，`<variant>` 为 `missing|empty|mismatch|match`）：在 `RurealExample/Plugins/Rureal/Rust` 运行 `cargo run --offline -p xtask -- stage --manifest ../Tests/Fixtures/Rust/rureal_fingerprint_<variant>/Cargo.toml --project D:/UnrealProjects/RurealExample/RurealExample.uproject --target RurealExampleEditor --target-type Editor --configuration Development --platform Win64 --architecture x86_64 --ubt-metadata D:/UnrealProjects/RurealExample/Intermediate/Build/Win64/x64/RurealExampleEditor/Development/TargetMetadata.json --versioned --offline --temporary-fixture`。
  - 实际宿主命令（每次冷启动，`<Variant>` 为 `Missing|Empty|Mismatch|Match`）：`RUREAL_FINGERPRINT_MARKER_DIR=D:/UnrealProjects/RurealExample/Saved/Logs/FingerprintGate-markers-<variant> "C:/Users/TrifingZW/Epic Games/UE_5.9/Engine/Binaries/Win64/UnrealEditor-Cmd.exe" "D:/UnrealProjects/RurealExample/RurealExample.uproject" -ExecCmds="Automation RunTests Rureal.InteropBitfields;quit" -unattended -nullrhi -nosplash -nosound -NoCrashDialog -NoSaveConfig -NoLiveCoding -NoP4 -NoEpicPortal -NoAnalytics -NoSendAnalytics -NoEOS -NoSteam -NoHttp -http=Null -DDC=NoShared -DisablePlugins=UdpMessaging,TcpMessaging,OnlineSubsystemEOS,EOSShared -log -abslog=D:/UnrealProjects/RurealExample/Saved/Logs/Verify-20261222-Fingerprint-<Variant>.log`（终端输出另存同前缀 `.console.log`，退出码均为 0）。
  - 缺失导出 `rureal_fingerprint_missing`：`Saved/Logs/Verify-20261222-Fingerprint-Missing.log:1761-1764` 记录 `my-module` 加载、`Rureal module 'rureal_fingerprint_missing'`: `missing export 'rureal_generated_abi_fingerprint'` 拒绝、仅 1 个模块加载和启动拒绝诊断；`:2548/:2554` 记录 `Rureal.InteropBitfields` `Success` 与 `EXIT CODE: 0`。`Saved/Logs/FingerprintGate-markers-missing` 为空（入口未调用）。
  - 空指纹 `rureal_fingerprint_empty`：`Saved/Logs/Verify-20261222-Fingerprint-Empty.log:1761-1764` 记录 `export 'rureal_generated_abi_fingerprint' returned an empty fingerprint` 拒绝、`my-module` 加载、仅 1 个模块加载和启动拒绝诊断；`:2544/:2550` 为 `Success`/`EXIT CODE: 0`。`Saved/Logs/FingerprintGate-markers-empty` 为空（入口未调用）。
  - 不匹配指纹 `rureal_fingerprint_mismatch`：`Saved/Logs/Verify-20261222-Fingerprint-Mismatch.log:1746-1749` 记录 `generated ABI fingerprint mismatch (host 'sha256:37d2117f...e04e8b', module 'sha256:0000...0000')` 拒绝、`my-module` 加载、仅 1 个模块加载和启动拒绝诊断；`:2529/:2535` 为 `Success`/`EXIT CODE: 0`。`Saved/Logs/FingerprintGate-markers-mismatch` 为空（入口未调用）。
  - 匹配对照 `rureal_fingerprint_match`：`Saved/Logs/Verify-20261222-Fingerprint-Match.log:1746-1748` 记录 `my-module` 和 `rureal_fingerprint_match` 均加载、`2 module(s) loaded`（`rureal_fingerprint_match` 加载行 `:1747`）；`:2528/:2534` 为 `Success`/`EXIT CODE: 0`。`Saved/Logs/FingerprintGate-markers-match/rureal_fingerprint_match.entry` 存在，内容为 `rureal_entry invoked`（入口已调用）。
  - 恢复与清理：移除 `rureal_fingerprint_mismatch` 的 DLL/清单并重新投放当前宿主匹配的对照模块后，重启即恢复加载（上述 Match 轮为 2 个模块加载）；最终移除全部临时 DLL/清单后再重启，`Saved/Logs/Verify-20261222-Cold-NoFixtures-AfterFingerprintGate.log:1760-1761/:2542/:2548` 显示仅加载 `my-module`、`Success`、退出码 0。本轮未单独执行 `rureal.Reload` 控制台命令，恢复方式为重启。`Binaries/Rust/Win64` 最终仅保留项目模块产物 `my_module-74e635b2c69c008f.dll`、`my_module-78a2072dd53019f5.dll`、`my-module.Development.Editor.RurealLoad.json`（SHA256 分别为 `74e635b2c69c008f92c04914700a193aae21e36025c5033e3f97cdcbb9f040d3`、`78a2072dd53019f543d91baeff71b9396eaee0d12daa851917f4c130e222e060`、`e66299ee1bb1f707c85cc1d0c65f9d9268b9b5b9b6563eb8ec0335d109cd1bfb`），无 `rureal_fingerprint_*` 残留。
  - 收据前后 SHA256：`RurealExample/Binaries/Win64/RurealExampleEditor.target` 前后均为 `b07e3042c7c4cf7c2930c6e6deb77ac10e6dcc4d93de20716c46de6febc93594`；`RurealExample/Intermediate/Build/Win64/x64/RurealExampleEditor/Development/TargetMetadata.json` 前后均为 `63538f36a50dc163668a7043a535f0d666213d940538730ab383473138be4ec5`。
  - 启动诊断：上述 2026-12-22 各轮日志同样各记录 13 条 `Condition failed` 和 `-NoEOS` 下 1 条 `LogFab: Error: EOS is not initialized.`，具体 Smoke 测试来源仍未定位，保持开放，不据此断言与 Rureal 无关。
  - 真实宿主自动化脚本集成（2026-12-22，已并入）：新增 `Build/Scripts/Test-RurealFingerprintGate.ps1`，参数化 `Project`、`Editor`/`Engine`、`Target`、`Configuration`、`Platform`、`Architecture`、`SmokeFilter`、`LogDir`、`MarkerDir`、`RunId`、`TimeoutSeconds`；未改生产运行时/公开 API/ABI/生成器输出契约/示例布局，未把指纹夹具加入 `Rust/Cargo.toml`。脚本复用四个独立夹具与 `cargo xtask stage --temporary-fixture`，逐次投放并真实冷启动 `UnrealEditor-Cmd.exe` 运行 `Rureal.InteropBitfields`，对 missing/empty/mismatch 断言对应 `RsModuleFingerprint` 诊断、入口标记不存在、`my-module` 正常加载、`Rureal.InteropBitfields` `Success`、退出码 0；对 match 断言门禁通过、入口标记存在且记录 `rureal_entry invoked`、`2 module(s) loaded`、`Success`、退出码 0；finally 清理本轮投放的临时 DLL/清单并校验 `Binaries/Rust/Win64` 无 `rureal_fingerprint_*` 残留，记录并校验 `RurealExampleEditor.target` 与 `TargetMetadata.json` 前后 SHA256，清理后执行一次无夹具冷启动校验仅加载 `my-module`。
  - 自动化脚本实际运行证据（runId `20261222-174839`，退出码 0，`RESULT: SUCCESS ... variants=4 noFixtures=1 residue=0`）：脚本命令 `pwsh -NoProfile -File Plugins/Rureal/Build/Scripts/Test-RurealFingerprintGate.ps1`；预检 `activeEditors=0`、`preexistingFingerprintFixtures=0`；脚本输出/摘要 `Saved/Logs/FingerprintGate-20261222-174839-summary.log` 与 `Saved/Logs/FingerprintGate-automation-script.console.log`（SHA256 均为 `de2d2a30453d3ba3dc09fe01c387d4b12ba8bcc5f37e6dcc0651e0df8bd03ed3`）；收据 JSON `Saved/Logs/FingerprintGate-20261222-174839-receipt.json`（SHA256 `8886e51931f1993d940c8de3e849387445ff73ba2dd88aa2b070b0773fee309a`）。
    - missing：`FingerprintGate-20261222-174839-missing.log:1747` 为 `missing export 'rureal_generated_abi_fingerprint'` 拒绝诊断，`:1746` 为 `my-module` 加载，`:1748` 为 `1 module(s) loaded`，`:2528` 为 `Rureal.InteropBitfields` `Success`，`:2534` 为 `EXIT CODE: 0`；入口标记不存在。
    - empty：`FingerprintGate-20261222-174839-empty.log:1764` 为 `export 'rureal_generated_abi_fingerprint' returned an empty fingerprint` 拒绝诊断，`:1763` 为 `my-module` 加载，`:1765` 为 `1 module(s) loaded`，`:2545` 为 `Success`，`:2551` 为 `EXIT CODE: 0`；入口标记不存在。
    - mismatch：`FingerprintGate-20261222-174839-mismatch.log:1747` 为 `generated ABI fingerprint mismatch (host 'sha256:37d2117f...e04e8b', module 'sha256:0000...0000')` 拒绝诊断，`:1746` 为 `my-module` 加载，`:1748` 为 `1 module(s) loaded`，`:2530` 为 `Success`，`:2536` 为 `EXIT CODE: 0`；入口标记不存在。
    - match：`FingerprintGate-20261222-174839-match.log:1762-1764` 记录 `my-module` 与 `rureal_fingerprint_match` 加载及 `2 module(s) loaded`，`:2544` 为 `Success`，`:2550` 为 `EXIT CODE: 0`；入口标记 `Saved/Logs/FingerprintGate-markers-20261222-174839/match/rureal_fingerprint_match.entry` 存在且内容为 `rureal_entry invoked`；`FingerprintGate-20261222-174839-match.console.log:17` 记录 `RUREAL_FINGERPRINT_ENTRY:rureal_fingerprint_match`。
    - 清理与无夹具冷启动：共移除 4 个临时 DLL 与 4 个清单（见收据 `artifacts.removed`），清理后 `Binaries/Rust/Win64` 仅保留 `my_module-74e635b2c69c008f.dll`、`my_module-78a2072dd53019f5.dll`、`my-module.Development.Editor.RurealLoad.json`，`rureal_fingerprint_*` 残留为 0；随后 `FingerprintGate-20261222-174839-no-fixtures.log:1762` 为 `my-module` 加载、`:1763` 为 `1 module(s) loaded`、`:2544` 为 `Success`、`:2550` 为 `EXIT CODE: 0`，日志无 `rureal_fingerprint_` 引用，标记目录为空。
    - 收据哈希：`RurealExampleEditor.target` 运行前/清理后/无夹具冷启动后均为 `b07e3042c7c4cf7c2930c6e6deb77ac10e6dcc4d93de20716c46de6febc93594`；`TargetMetadata.json` 运行前/清理后/无夹具冷启动后均为 `63538f36a50dc163668a7043a535f0d666213d940538730ab383473138be4ec5`，收据字段 `match=true`。
    - 启动诊断：脚本五轮日志仍各记录 13 条 `Condition failed` 与 1 条 `-NoEOS` 下 `LogFab: Error: EOS is not initialized.`，具体来源仍未定位，保持开放；`HostGlueUnavailable` 产品策略仍开放。复跑 `cargo test -p xtask --offline` 121 passed / 0 failed，`cargo fmt --all -- --check` 与四个夹具格式检查通过，`Test-RurealReleaseContract.ps1` 退出码 0 并输出 `Source/index precheck only`。
- `rtk cargo fmt --all -- --check`：通过。
- `rtk pwsh -NoProfile -File Build/Scripts/Test-RurealReleaseContract.ps1`：通过，仅源码与 Git 索引预检。


### 2026-12-22 第 1 步收尾回归补充

- 完整 9 成员 Rust 工作区（低调试信息、离线锁定）：**904 passed / 0 failed / 1 ignored**；相对 2026-12-21 的 903 passed / 1 ignored，仅 `xtask` 120→121，新增 `fingerprint_fixture_crates_are_isolated_and_export_minimal_contract`（`Rust/xtask/tests/stage.rs`）。唯一忽略 `production_uht_typed_adapters_and_player_controller_rpc` 仍因需要 UE 5.8 目标反射快照。日志 `Saved/Logs/Rust-workspace-round16.log` 及 `Rust-workspace-round16/`。
- `cargo fmt --all -- --check` 通过；`Test-RurealReleaseContract.ps1` 通过，仅源码与 Git 索引预检。
- UE 5.9 `RurealExampleEditor` Win64 Development 增量 UBT 构建 `Result: Succeeded`（`Saved/Logs/Round16-UBT.log`）；无夹具冷启动仅加载 `my-module`、`Rureal.InteropBitfields` Success、退出码 0（`Round16-Cold-NoFixtures.log`）。
- 临时夹具全量自动化 192/192 通过，0 失败/跳过/崩溃；临时夹具清理无残留；`RurealExampleEditor.target` 与 `TargetMetadata.json` 运行前后 SHA256 一致（`Round16-AutomationFixtures.log`、`Round16-Automation-before/after.sha256`）。
- 启动诊断：无夹具冷启动复现 13 条 `Condition failed`（1817–1829）及 `-NoEOS` 下 `LogFab: EOS is not initialized.`（1767）；全量自动化复现 13 条 `Condition failed`（1884–1896）且无 EOS 错误；具体 Smoke 测试来源仍未定位。
- 未验证：Game/Shipping、PIE、热重载（含 `ReloadModules`/`rureal.Reload`）、Cook、打包；类型安全整体验收与发布验收仍开放。

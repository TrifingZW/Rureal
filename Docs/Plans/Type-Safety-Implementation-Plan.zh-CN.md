# Rureal 类型安全现代化实施计划

> 本文保留原实施计划和截至 2026-12-21 的验证记录。当前项目进度与开发顺序统一见 [开发路线](../Roadmap.zh-CN.md)。

原计划落实 [`Type-Safety-Modernization.zh-CN.md`](Type-Safety-Modernization.zh-CN.md) 的设计，按“先收紧真相源，再替换热路径，最后收口所有权与清理旧 ABI”的顺序推进。每个阶段产出可独立验证的增量，不进行一次性重写。

## 1. 实施原则

1. **增量可回退**：每个阶段保留兼容层，旧生成路径在新路径未完全验证前不删除；单个阶段失败时只回退本阶段代码并重建生成物。
2. **生成物不入库**：生成文件继续输出到 `OUT_DIR` 或 `Intermediate/Rureal/Generated/`，不提交生成结果；验证通过生成器输入与快照测试保证。
3. **测试先行门禁**：每个工作包必须包含正向与负向测试；涉及 ABI/描述符布局的变更必须同时更新 Rust 布局测试、C++ `static_assert` 与发布契约检查。
4. **输出与输入同时设计**：IR 字段、Rust 生成代码、C++ 生成代码、宿主校验四者必须使用同一语义；任何一方单独加字段或加分支都视为未完成。
5. **跨 DLL 只走 C ABI**：任何 Rust trait、泛型、`String` 或 trait 对象只存在于脚本模块内部；跨模块接口全部是 `#[repr(C)]` 结构或窄 C 原语。
6. **失败显式化**：新 API 不允许把缺失成员、类型不匹配或转换失败静默变为默认值；生成代码不出现可恢复路径上的 `expect`/`unwrap`。
7. **不扩大平台范围**：计划围绕当前支持的 Win64 / UE 5.8 Development Editor 与 Game Development/Shipping 验证，其他平台保持既有策略。

## 2. 工作流与写入域

为避免多线并行冲突，按写入域划分工作流：

| 工作流 | 负责范围 | 主要文件 |
| --- | --- | --- |
| A. 导出与 IR | UHT 导出、IR domain model、校验、指纹 | `Source/RurealGlue/Exporter/`、`Rust/crates/rureal-ir/` |
| B. 代码生成与宏 | Rust/C++ 生成、宏类型约束、格式化 | `Rust/crates/rureal-codegen/`、`Rust/crates/rureal-macros/`、`Rust/crates/rureal-engine/` |
| C. 运行时与语言契约 | trait、句柄、错误、对象句柄、转换 | `Rust/crates/rureal-core/`、`Rust/crates/rureal/` |
| D. 宿主与 C++ 胶水 | 描述符校验、codec 注册表、窄 ABI、生成胶水接入 | `Source/Rureal/`、`Source/RurealBinds/`、`Rureal.Build.cs` |
| E. 契约与验证 | 测试基础设施、发布契约、文档与审查脚本 | `Rust/crates/*/tests/`、`Build/Scripts/`、`Docs/` |

同步检查点：

- 阶段 1 前：工作流 A/B 先冻结 IR v2 字段与版本常量；工作流 C/D 只读取该契约。
- 阶段 2 前：工作流 C 冻结 `ScriptError`/句柄 ABI 形状；工作流 D 按此实现宿主校验；工作流 A/B 更新生成代码。
- 阶段 3 前：工作流 B/D 冻结 `ScriptFfi` 与 `FRsValueCodec` 的对应关系表（由 `type_capabilities.inl` 生成）。

## 3. 工作分解结构

### 阶段 0：基线、快照与测试基础设施

**目标**：让后续每一阶段都有可比较的行为与生成物基线，且测试基础设施可以表达负向约束。

| 编号 | 任务 | 主要改动 | 验证 | 依赖 |
| --- | --- | --- | --- | --- |
| P0-1 | 记录并固定现有构建/测试基线 | 记录 `rureal-codegen/tests/generated_*.rs`、`rureal/tests/*.rs` 与 177 项 UE 自动化测试的通过结果；记录生成耗时与产物清单 | 基线全绿；生成物输入不变时输出稳定 | 无 |
| P0-2 | 为 codegen 增加确定性与快照测试 | 在 `rureal-codegen` 引入快照测试（`insta` 或仓库自有的固定 fixture + 字节比较）；固定代表性强、便于审阅的生成样本 | 两次生成字节一致；成员顺序变化会导致显式快照差异 | P0-1 |
| P0-3 | 引入编译失败与属性测试设施 | 在 `rureal-macros` / 相关 crate 配置 `trybuild` 或等价编译失败测试；为纯 Rust codec/转换逻辑引入 `proptest`（若依赖策略不允许新增，先用等价内置测试夹具） | 一个预期失败的宏测试能捕获编译错误文本；属性测试可运行 | P0-1 |
| P0-4 | 补充纯 Rust 内存安全验证入口 | 为不依赖真实 UE FFI 的缓冲/编组单元测试规划 `cargo miri` 运行步骤；纯 Rust 测试不触碰宿主指针 | 指定测试在 Miri 下通过；依赖 FFI 的测试有明确排除标记 | P0-1 |
| P0-5 | 扩展生成物契约检查 | 扩展 `Build/Scripts/Test-RurealReleaseContract.ps1` 或新增检查脚本：检查生成器版本常量、schema/IR 版本与生成物来源；记录生成文件清单 | 脚本在干净工作区通过；缺失/陈旧生成物能被检测 | P0-1 |

**退出条件**

- 现有 Rust 测试、`rureal-codegen/tests/generated_*.rs` 与 UE 自动化测试全部通过。
- 生成器在相同输入下输出字节级一致，快照覆盖典型类型（类、结构体、枚举、标量、容器、委托）。
- 负向测试基础设施可用；生成物契约检查已接入现有脚本。

---

### 阶段 1：`rureal-ir` 与 IR v2 单一真相源

**目标**：让 `RurealGlue` 导出、codegen 校验与宏类型解析共享唯一 IR，并彻底移除命名推断。

| 编号 | 任务 | 主要改动 | 验证 | 依赖 |
| --- | --- | --- | --- | --- |
| P1-1 | 新增 `rureal-ir` crate | 在 `Rust/Cargo.toml` workspace 增加 `crates/rureal-ir` 与 workspace 依赖；实现强类型 `RurealSnapshot`、`TypeDef`、`TypeKey`、`TypeRef`/`TypeShape`、`PropertyDef`、`FunctionDef`、`ParamDef`、`LayoutProof`、`ExportDiagnostic`；使用 `serde` 严格反序列化，同版本拒绝未知字段 | IR 单元测试覆盖字段解析与版本检查 | P0-2 |
| P1-2 | 定义 IR v2 校验器 | 实现设计文档 4.6 的校验规则：重复路径、未知引用、容器嵌套、Map/Set 哈希能力、方向与能力冲突、布局证明、诊断完整性；输出带源文件/类型/成员/原因码的错误 | 每条规则有独立负向测试；校验错误不 panic | P1-1 |
| P1-3 | IR 规范化与指纹计算 | 实现确定性序列化（键/类型/成员排序、无时间戳/本机绝对路径）与 `abiFingerprint` 计算；输入包含 schema/IR 版本、引擎身份、descriptor 布局、host ABI、能力清单、codegen 版本 | 同一输入指纹稳定；任一受保护字段变化会改变指纹 | P1-1 |
| P1-4 | 兼容旧 schema 的 legacy 适配器 | 在 `rureal-ir` 内提供只读 v2/v1 适配器，转换为当前 domain model 并在报告中标注废弃；适配器不渗透进渲染器 | 旧 fixture 可转换且报告标记 deprecated；无旧结构分支出现在渲染路径 | P1-1 |
| P1-5 | 更新 `RurealGlue` 导出器 | 修改 `ReflectionExporter.cs`、`ReflectionSpecs.cs`、`TypeMapping.cs`，输出 `schemaVersion 3`/`irVersion 2`、规范路径、`TypeShape`、显式能力、布局证明（复用并导出 `IsMirrorableStruct` 结果）、诊断列表与引擎/指纹源数据 | UBT 导出 JSON 通过 `rureal-ir` 校验；现有类别（类/结构体/枚举/委托）字段完整 | P1-1..P1-4 |
| P1-6 | `rureal-codegen` 切换到 `rureal-ir` | 删除或迁移 `rureal-codegen/src/model.rs` 的私有解析模型；`parse.rs` 只做反序列化与渲染前转换；`generator.rs` 使用 `rureal-ir` 报告诊断与隔离项；保持 `rureal-engine/build.rs` 调用签名不变 | `cargo test -p rureal-codegen` 全绿；快照更新仅为预期类型化改动；`rureal-engine` 可重新生成 | P1-1..P1-5 |
| P1-7 | 生成类型能力清单 | 新增 `type_capabilities.inl`（或由 IR 生成等价清单），由 `rureal-sys/build.rs` 生成 Rust 具名接口与常量、C++ 头文件声明、C# exporter 读取规则；删除 `type_rules.rs` 中 `traits & 2`/`& 4096` 等手写常数与 `TypeMapping.cs` 的 `256`/`512`/`64` | 三端对同一类型打印/断言的能力一致；生成清单变更需通过契约测试 | P1-1 |
| P1-8 | 移除宏命名推断 | `rureal-macros/src/types.rs` 删除 `object_type_path`、`engine_enum_path`、`engine_struct_path`、`is_enum_ident`；宏通过生成类型的 `ScriptType::PATH`/类型元数据获取路径；无法映射时发出带类型名与标注建议的编译错误 | `trybuild`/等价编译失败测试覆盖未映射类型、非 Engine 模块类型；现有宏测试全部通过 | P1-6, P1-7 |
| P1-9 | 脚本类型描述符强类型化 | 为 `#[uclass]`/`#[ustruct]`/`#[uenum]`/`#[udelegate]`/`#[uinterface]` 提供强类型描述符 builder，替代宏直接拼裸描述符指针/数组；宿主按 schema/尺寸/能力校验并拒绝部分注册 | 描述符布局测试、现有脚本类/结构体/枚举/委托/接口测试全绿 | P1-1, P1-7 |

**退出条件**

- `rureal-ir` 成为唯一 IR 解析与校验入口；`rureal-codegen` 不保留重复解析逻辑。
- 全仓库无按命名约定推断引擎路径的实现。
- 未映射或非法类型在生成或编译阶段失败，诊断包含完整来源信息。
- 新旧生成结果除预期的类型化改动外行为一致；现有测试全部通过。

---

### 阶段 2：句柄化、统一错误模型与对象语义收口

**目标**：消除属性路径构造与静默失败；类型、属性、函数通过带反射世代的句柄访问；对象所有权与借用分离。

| 编号 | 任务 | 主要改动 | 验证 | 依赖 |
| --- | --- | --- | --- | --- |
| P2-1 | 统一错误模型 | 在 `rureal-core/src/error.rs` 中引入 `ScriptErrorCode`、`ScriptError`（带可选错误路径上下文）与 `ScriptResult`；保留 `RurealError`/`RurealResult` 的兼容别名/转换；对齐 `rureal-sys/host.rs` 的 `ERROR_CATEGORY_*`/`ERROR_CODE_*` 和 `StructuredErrors` capability；实现 `Display`/`Error` | 错误码/分类映射测试；旧代码兼容编译；成功路径无上下文分配（测试或基准可观测） | P0-3 |
| P2-2 | 引入 `TypeId`、`ReflectionEpoch` 与句柄类型 | 在 `rureal-core/src/script/handle.rs` 实现 `TypeId`、`ReflectionEpoch`、`PropertyHandle<T>`、`FunctionHandle`、`StructFieldHandle`、`ClassHandle`；注册时由宿主分配并向模块返回句柄；句柄携带 `ReflectionEpoch` 校验 | 句柄解析/失效/错误类型/重复注册测试 | P2-1, P1-8 |
| P2-3 | 宿主句柄注册与世代接口 | 在 `Source/Rureal/Private/Types/` 实现类型/成员句柄注册表；复用现有宿主反射世代机制；必要时按 ABI 流程扩展 `RsHostAbi.h`/`RsInterop.h` 与 `rureal-sys` 绑定 | Rust 布局/C++ `static_assert` 测试；世代变化后旧句柄返回错误；模块卸载清理测试 | P2-2 |
| P2-4 | 生成属性句柄访问器 | `rureal-codegen/src/render.rs` 为属性生成 `PropertyHandle<T>` 常量/解析函数与类型化 getter/setter；删除热路径中的 `Path::new("...")`；`script/convert.rs` 新 API 返回 `ScriptResult`，旧默认返回函数移入 `legacy` | 属性读写矩阵测试（标量、字符串、对象、容器、Optional、结构体）；生成物审计无热路径字符串查找 | P2-2, P2-3 |
| P2-5 | 函数调用计划句柄化 | 将 `FunctionLayout` 的字符串三元组入口保留为内部/动态解析，生成调用使用已解析的 `FunctionHandle`/计划；按名查找迁入 `dynamic` 模块；保持现有反射世代缓存与失效语义 | 调用布局缓存/世代变化测试；动态调用场景回归；生成代码无按名查找 | P2-2, P2-3 |
| P2-6 | 对象所有权语义拆分 | 在 `binding/object.rs` 实现拥有强引用且非空的 `UObj<T>` 与非拥有 `UObjView<T>`；移除拥有句柄的 `Default` 与隐式变空 `Clone`，提供 `try_clone/acquire -> ScriptResult`；`ObjectPtr` 内部化并收窄 `raw()`；`Base<T>` 保留为脚本基类别名或迁移到 `UObjView` | 对象 acquire/clone/drop/失效测试；现有 `FHitResult`、`SoftObjectPtr`、`WeakObjectPtr`、生成绑定全量测试 | P2-1 |
| P2-7 | 值类型对象字段迁移策略 | 审查 `rureal-engine/src/hit_result.rs`、`latent_action` 与生成结构体字段：按 UE 生命周期选择 `UObjView`（绑定到值/调用作用域）或 `WeakObjectPtr<T>`，不改变 GC 行为 | 结构体值编组测试；对象生命周期/GC 回归测试 | P2-6 |
| P2-8 | 旧转换 API 兼容层与审计 | 将 `script/convert.rs`、`script/access.rs`、`script/array.rs` 中的按名/默认值接口收口到 `legacy` 模块并标注 `deprecated`；增加测试断言生成代码路径不调用 legacy；可选插桩统计热路径按名解析次数 | 兼容层行为与旧测试一致；生成代码审计通过 | P2-4, P2-5 |

**退出条件**

- 新生成的属性/函数路径在热路径中无字符串成员解析；按名解析只存在于显式 `dynamic`/`legacy` 模块。
- 所有新 API 失败返回带错误码与上下文的 `ScriptError`，生成代码无成员解析 panic。
- `UObj<T>` 与 `UObjView<T>` 语义清晰，拥有句柄不会静默变空；现有脚本与绑定测试通过。

---

### 阶段 3：Rust trait 类型契约与 C++ 数据导向 codec

**目标**：让类型编解码能力归属到类型 trait 与数据导向 codec，大幅缩减手写 C 导出面。

| 编号 | 任务 | 主要改动 | 验证 | 依赖 |
| --- | --- | --- | --- | --- |
| P3-1 | 实现核心类型 trait | 新增 `rureal-core/src/script/types.rs`：`ScriptType`、`ScriptFfi`、`ScriptShape`、`ScriptArg`、`ScriptReturn`、`ToScript`、`FromScript`；使用私有 `sealed` supertrait（核心边界 sealed，值转换开放）；为标量、字符串、对象、枚举、结构体、数组/映射/集合、Optional 提供实现或由 codegen 生成 | trait 单元测试、sealed 编译失败测试、GAT 借用测试 | P2-1, P2-2 |
| P3-2 | 动态值借贷视图 | 在 `script/value.rs` 引入 `ScriptValueRef<'a>` / `ScriptValue`（覆盖全部标量宽度）；替代 `OwnedScriptValue` 的静态路径使用；动态反射/变参/委托保留类型擦除，但转换失败返回 `ScriptErrorCode::ConversionFailed` | 动态调用/委托测试；标量覆盖矩阵；转换错误测试 | P3-1 |
| P3-3 | codegen 生成 trait 实现与调用编解码 | `rureal-codegen/src/render.rs` 从 IR 生成 `ScriptType`/`ScriptFfi` 实现与 typed call plan；静态路径不再经过 `OwnedScriptValue`；Rust 生成代码对错误路径使用 `ScriptResult` | 快照更新；现有绑定编译与测试全绿；生成代码无 `Path::new` | P3-1, P1-6 |
| P3-4 | C++ 数据导向 codec 注册表 | 在 `Source/Rureal/Private/Types/` 定义 `FRsValueCodec` 函数表、静态内置 codec 表、容器指针组合与描述符 arena；新增通用原语入口（`ReadValue`/`WriteValue`/`CloneValue`/`GetValueSize`/`ContainerOp`）；保留旧 `Bind_RsScript` 导出作为 legacy 包装 | C++ 单元/自动化测试；codec 树完整性校验；小/空/嵌套容器边界测试 | P1-7, P2-3 |
| P3-5 | 替换 per-kind C 导出 | 将 `Bind_RsScript.cpp` 中标量/字符串/对象/容器的按形状导出迁移到通用原语 + codec 选择；对照 Rust `ScriptFfi` 与 C++ codec 的能力映射做对拍测试；旧符号标记 legacy，契约检查禁止新增 | 双向编组矩阵（所有标量、字符串、对象/类/接口/弱/软引用、枚举、结构体、容器、Optional）；C++/Rust 能力一致性测试 | P3-4 |
| P3-6 | 生成 C++ 胶水接入构建 | 新增 `rureal-codegen/src/render_cpp.rs` 生成 `Intermediate/Rureal/Generated/<Target>/<Module>/RurealGeneratedGlue.inl`；新增 `Source/Rureal/Private/RsGeneratedGlue.cpp` 固定包含；更新 `Rureal.Build.cs` 私有包含路径与外部依赖；生成文件携带 `abiFingerprint` 校验 | 干净构建成功；生成文件与 IR 指纹不匹配时构建/入口拒绝；重新生成幂等 | P3-5 |
| P3-7 | codegen 格式化与输出分片 | 将 Rust 代码生成逐步迁移到 `quote`/`proc_macro2` + `prettyplease`（或等价稳定格式化）；按目标/模块拆分输出文件；移除对 `rustfmt` 外部进程的依赖；保持快照稳定 | 无 `rustfmt` 环境生成仍稳定；分片后增量编译/耗时对照；快照通过 | P1-6 |
| P3-8 | 调用性能测量与 thunk 决策门 | 建立主要属性读写/函数调用/容器编组基准；比较旧路径与新 codec 路径；若 indirection 达到阈值，再评估为热点成员生成 per-function C++ thunk | 基准报告无显著回归；是否生成 thunk 的结论有数据记录 | P3-3, P3-5 |

**退出条件**

- 新类型契约覆盖所有已支持反射类型并通过双向编组矩阵测试。
- C++ 侧不再需要为新增标量/容器组合手写导出函数；旧导出仅存在于 legacy 包装。
- 生成 C++ 胶水可随目标/模块干净构建，且指纹不一致可显式失败。
- 基准测试显示新路径无显著性能回归。

---

### 阶段 4：ABI 指纹、描述符校验收口与旧路径清理

**目标**：用生成清单统一 ABI 版本、能力协商与布局校验，完成兼容层与旧 ABI 的清理。

| 编号 | 任务 | 主要改动 | 验证 | 依赖 |
| --- | --- | --- | --- | --- |
| P4-1 | 生成 ABI 指纹与能力协商 | 在生成 Rust/C++ 代码中嵌入 `abiFingerprint`；宿主握手/模块加载校验；在 `capabilities.inl` 增加新协议能力位（如 `TypedHandles`、`DataCodecV2`、`ReflectionEpoch`）并实现显式拒绝/回退；同步提升相关 ABI 版本（`host-abi`/`class-abi`/`type-abi`/`schema`/`IR`）与 README 契约 | ABI 指纹不匹配拒绝测试；能力位协商测试；Rust/C++ 布局断言；契约脚本通过 | P1-3, P3-6 |
| P4-2 | 脚本类型描述符 builder 收口 | 将阶段 1 的强类型描述符 builder 与宿主注册校验收口为唯一入口；移除旧的手工描述符装配路径；错误通过结构化错误上报 | 脚本类型注册/失败回滚测试；热重载重新注册测试 | P1-9, P4-1 |
| P4-3 | 移除旧兼容层与旧格式适配 | 按 README ABI 迁移流程移除 `legacy` 转换函数的公开暴露、废弃的 per-kind C 导出、schema v2/IR v1 适配器以及废弃的 `ObjectPtr::raw()`/旧 `Path` 热路径；更新所有调用点 | 全仓库无废弃 API 引用；旧 ABI 模块被明确拒绝并提示；测试与示例更新 | P3-2..P3-8, P4-1, P4-2 |
| P4-4 | 文档与发布检查更新 | 更新 `README.md`、`Docs/Abi-Contract.zh-CN.md`、发布审查脚本与模板；确保 ABI 升级步骤、限制说明与代码一致 | 文档中的契约表与检查脚本一致；发布契约检查通过 | P4-3 |

**退出条件**

- 生成物、宿主与脚本模块使用统一 ABI 指纹与能力协商；不一致明确失败，无部分加载。
- 公开 API 完成对象句柄、错误模型和类型契约收口，旧兼容层按契约移除。
- Editor/Game 目标重新构建、生成、打包与热重载验证通过；UE 自动化测试全绿。

## 4. 任务依赖视图

```text
P0-1 ─┬─ P0-2 ─┬─ P1-1 ─┬─ P1-2 ─ P1-3 ─ P1-4 ─ P1-5 ─ P1-6 ─ P1-8 ─ P1-9
      │        │        ├─ P1-7 ─────────────────────────────┘
      │        │
      │        └─ P0-3 / P0-4 / P0-5
      │
      └─ P2-1 ─ P2-2 ─┬─ P2-3 ─┬─ P2-4 ─ P2-5 ─ P2-8
                      │        │
                      └────────┴─ P2-6 ─ P2-7
P1-7 + P2-3 ─ P3-1 ─ P3-2 ─ P3-3 ─┬─ P3-4 ─ P3-5 ─ P3-8
                                   └────────────── P3-6 ─ P4-1 ─ P4-2 ─ P4-3 ─ P4-4
P1-6 ─ P3-7（可与 P3-4..P3-6 并行）
```

## 5. 关键实施细节

### 5.1 构建与生成接线

- `rureal-engine/build.rs` 继续调用 `rureal_codegen::generate(&reflection_dir, &output)`；IR 解析改由 `rureal-ir` 完成，生成器输出路径先保持不变，降低接线风险。
- `RurealGlue` 导出仍落到 `Intermediate/Rureal/Reflection/*.rureal.json`；`RurealSchema.json` 包含当前 schema/IR 版本与指纹输入。
- C++ 生成胶水输出到 `Intermediate/Rureal/Generated/<Target>/<Module>/RurealGeneratedGlue.inl`；`Source/Rureal/Private/RsGeneratedGlue.cpp` 固定包含，`Rureal.Build.cs` 增加 `PrivateIncludePaths` 与 `ExternalDependencies`，保证 UBT 感知生成文件变化。
- `Source/Rureal/Private/Types/` 管理描述符校验、句柄注册与 codec arena。codec 节点按 owner 归属：宿主共享 fallback arena、按模块 token 的 module arena、无 token 模块按 entry scope 的 entry arena；组合归属按活动 entry scope module token → 调用方 owner token → entry scope id → 宿主共享 fallback 选择。模块卸载与 entry 失败回滚只释放对应 owner 的 arena，不影响其它仍加载模块；宿主 `Shutdown` 释放该宿主全部 arena，`ValueCodecResetRegistry` 保留 host-wide 兼容重置语义。过期 codec 在成员归属校验后以 `EResult::EntryFailed`（`codec handle expired or owner module unloaded`）显式失败，Rust 映射为 `ScriptErrorCode::Rejected`，元数据访问仅读缓存。
- 通用 codec/handle 原语采用 additive keyed bindings（含 `ValueCodecComposeContainerOwned`、`ValueCodecComposeStructOwned`、`ValueCodecDescribe`），不提升版本或新增能力位；旧 `Bind_RsScript` per-kind 导出/绑定继续保留并由 `Build/Scripts/RurealLegacyPerKindBaseline.txt` 防增长，与通用原语并存。

### 5.2 类型与宏接线

- `rureal-macros` 不再持有任何引擎模块路径表；`ScriptType::PATH` 与生成类型元数据由 `rureal-engine` 的生成代码和用户类型宏输出提供。
- `rureal-ir` 只描述“引擎反射 IR”；Rust 脚本类型由 `#[uclass]`/`#[ustruct]`/`#[uenum]`/`#[udelegate]`/`#[uinterface]` 的强类型 builder 生成宿主描述符，两者共享 `TypeShape`/能力 vocabulary，但不把用户类型混入引擎 IR。
- 错误码表由 `Docs` 中的错误分类与 `rureal-sys/host.rs` 常量对齐；新增错误码必须同时更新 Rust 映射、宿主日志与契约测试。

### 5.3 ABI 版本提升检查清单

每次改变 `RsHostTable`、描述符布局、类型能力位或生成协议时：

1. 更新对应版本常量与生成清单；不得手改数字或绕过校验。
2. 同步 `README.md` 的 ABI 表与 `Docs/Abi-Contract.zh-CN.md` 发布检查。
3. 更新 Rust 布局测试、C++ `static_assert`、契约脚本与快照。
4. 按 README 的迁移流程：停止 Editor/Game/watch 进程，隔离旧输出，逐目标重建，重新生成/构建/部署，回收前检查。

## 6. 验证矩阵与门禁

### 6.1 每个工作包的最低门禁

- 编译通过：覆盖受影响的 Rust crate 与 UE 模块。
- 单元测试：新增/修改代码有正向与负向测试。
- 生成器快照：生成结果变化必须显式审阅，不允许无意格式漂移。
- 跨端一致性：IR 字段、Rust 生成代码、C++ 胶水与宿主校验字段一致。
- 文档/契约：涉及 ABI、能力、错误码或构建路径时，文档与检查脚本同步更新。
- 无新增未说明 `unsafe`：新增 `unsafe` 必须写明安全前置条件与不变量。

### 6.2 阶段测试命令参考

具体命令沿用仓库现有入口；本地验证通常包含：

- `cargo test -p rureal-codegen`：IR 校验、快照、生成结果相关测试。
- `cargo test -p rureal-core`：错误、句柄、trait、转换与容器测试。
- `cargo test -p rureal`：脚本类、继承、复制、委托、继承等集成测试（按仓库需要设置 `RUREAL_REFLECTION_DIR`/项目根）。
- UE 编辑器自动化测试沿用原计划 177 项基线，当前队列见 §10。另核对 smoke/Blueprint/PIE/热重载各场景。
- `pwsh -NoProfile -File Build/Scripts/Test-RurealReleaseContract.ps1`：发布契约只读检查。
- 性能基准：目录调用、属性读写、容器编组与结构体传递，对比基线并记录环境与版本。

### 6.3 负向测试清单

- 未知/未映射类型：codegen 或 Rust 编译失败，错误包含类型名与来源。
- 冲突/缺失字段：IR 校验失败，列出来源与成员。
- 方向错误：`Out`/返回值/借用误用在编译期失败，不用运行时断言替代。
- 能力不满足：不可镜像结构体、不可哈希 Map key/Set 元素被拒绝。
- 句柄/世代错误：失效句柄、类型不匹配、跨模块错误引用返回明确错误码。
- 对象生命周期：安全句柄不会隐式变空；无拥有权的视图不能越界存活。
- ABI/能力不匹配：旧模块/旧生成物被拒绝并给出迁移提示，不部分加载。

## 7. 交付与回滚策略

| 阶段 | 可独立交付的产物 | 回滚方式 |
| --- | --- | --- |
| 阶段 0 | 快照/负向测试、基线记录、契约检查扩展 | 仅测试与脚本改动，直接回退提交 |
| 阶段 1 | `rureal-ir`、IR v2、代码生成切换、宏去推断、能力清单生成 | 保留旧 schema/IR 适配与旧快照；回退工作流 A/B 改动并重新导出 |
| 阶段 2 | 统一错误、句柄、属性/函数句柄化、对象语义拆分 | `legacy` 兼容层保留旧 API；按工作包回退并重建生成物 |
| 阶段 3 | trait 类型契约、动态值视图、C++ codec 与生成胶水 | 旧 per-kind 导出在现场作为 legacy 包装；新协议能力位可关闭以走旧路径 |
| 阶段 4 | ABI 指纹/能力协商、旧路径清理、文档与契约 | 通过 ABI 版本完整回退一整套宿主/生成物/脚本模块，不单点回退 |

## 8. 风险跟踪与决策点

| 风险/决策点 | 触发条件 | 处理方式 | 负责工作流 |
| --- | --- | --- | --- |
| `rureal-ir` 与导出器版本漂移 | UHT 升级或 exporter 改动 | IR 校验失败即拒绝生成；CI/发布契约对照版本常量 | A |
| 宏无法取得用户类型路径 | 用户新增类型或非 Engine 模块类型 | 要求实现生成 `ScriptType`/显式提供类型描述符，给出编译错误，不回落猜测 | B |
| 句柄与反射世代失效延迟 | 蓝图重编译、热重载、模块卸载 | 所有句柄访问校验 `ReflectionEpoch`；补充卸载/重载自动化测试 | C/D |
| C++ codec 组合错误 | 容器/结构体嵌套边界 | 注册期 codec 树完整性校验；编组矩阵 + 属性测试；内存/对齐断言 | D |
| 生成代码体积/编译时间上升 | 生成 C++/Rust 后编译耗时增加 | 按模块拆分生成、仅生成已使用入口；热点 thunk 由阶段 3 基准决定 | B |
| 对象语义拆分破坏现有代码 | `UObj`/`ObjectPtr` 变更影响生成绑定与用户代码 | 先引入新类型与兼容别名，生成绑定先切换，公共 API 最后移除 | C |
| `bytemuck`/`zerocopy` 等可选依赖不符合约束 | 依赖策略或离线构建限制 | 先用布局证明 + 测试 + 生成安全封装，不作为阶段阻塞项 | C |
| 旧 ABI 用户升级成本 | 兼容层移除时 | 提供迁移提示与错误诊断；保留一个发布窗口的过渡说明；按契约执行 | E |

## 9. 里程碑验收清单

> 以下为验收标准清单，保持未勾选直到对应证据（尤其 UE 构建、自动化与实机行为）齐备；当时逐工作包实现、离线验证与延期项见 §10。

### M0（阶段 0 结束）

- [ ] 测试与生成物基线固定，快照/负向测试基础设施可用。
- [ ] 生成物契约检查接入现有脚本并可在干净工作区通过。

### M1（阶段 1 结束）

- [ ] `RurealGlue` 输出 schema v3 / IR v2，完整通过 `rureal-ir` 校验。
- [ ] `rureal-codegen` 只消费 `rureal-ir` domain model。
- [ ] 宏中无任何引擎路径命名推断；未映射类型在编译期失败。
- [ ] 能力清单由单一来源生成，Rust/C++/C# 无手写 traits 数字。

### M2（阶段 2 结束）

- [ ] 生成路径无热路径字符串成员查找。
- [ ] 新 API 统一返回 `ScriptError`/`ScriptResult`，默认返回仅存在于 `legacy`。
- [ ] 句柄携带 `ReflectionEpoch`，世代变化/卸载后失效行为可测试。
- [ ] `UObj<T>` 与 `UObjView<T>` 语义完成拆分并通过全量测试。

### M3（阶段 3 结束）

- [ ] `ScriptType`/`ScriptFfi`/`ScriptArg`/`ScriptReturn` 覆盖所有支持类型。
- [ ] C++ 使用数据导向 `FRsValueCodec`，主要 per-kind 导出已迁移。
- [ ] 生成 C++ 胶水接入 UBT 并可按目标/模块构建。
- [ ] 双向编组矩阵、能力对拍与性能基准通过。

### M4（阶段 4 结束）

- [ ] ABI 指纹与能力协商在宿主握手/模块加载时生效。
- [ ] 脚本类型描述符强类型 builder 收口完成。
- [ ] 旧兼容层、旧 schema/IR 适配器与废弃导出按流程清理。
- [ ] Editor/Game 构建、生成、打包、热重载、UE 自动化测试与发布契约全部通过。

## 10. 实施状态快照（2026-12-21）

> UE 5.9.0 Win64 Development Editor 构建成功。无夹具冷启动仅加载 `my-module`，`Rureal.InteropBitfields` 1/1 通过。使用 `xtask stage --temporary-fixture` 临时投放后，全量 `Rureal` 自动化 192/192 通过。两次退出码均为 0，两份收据逐字节不变，无夹具残留。Rust 工作区 830 通过、0 失败、1 忽略，58 个文件仍有既有格式差异。`Build/Scripts/Test-RurealReleaseContract.ps1` 只读预检通过。发布尚未验收，见 §10.3。

### 10.1 逐工作包状态

| 工作包 | 状态 | 离线证据/已完成内容 | 未验证/延期 |
| --- | --- | --- | --- |
| P0-1 | 部分完成 | Rust 测试与生成确定性基线已固定。UE 5.9 Editor 无夹具冒烟及全量 192 项通过，`UnloadSafety` 与 `EditorIntegration` 均已复验 | 未重新记录完整生成耗时与产物清单，格式检查未通过 |
| P0-2 | 离线完成 | 生成器字节确定性与顺序无关测试；代表性类型生成测试覆盖类/结构体/枚举/标量/容器/委托 | — |
| P0-3 | 离线完成 | 宏编译失败夹具（等价 `trybuild`）；`compile_fail` 独立复验 3 项通过。无外部依赖的确定性属性/边界测试 | — |
| P0-4 | 延期 | 纯 Rust 编解码测试按 Miri 友好方式组织，不触碰宿主指针/FFI | 当前 stable Win64 工具链无 Miri 组件，`cargo miri` 未运行；真实 UE FFI 仍需 UE 环境 |
| P0-5 | 离线完成 | `Build/Scripts/Test-RurealReleaseContract.ps1` 检查版本/能力清单/链接/追踪生成物并已通过 | — |
| P1-1 | 离线完成 | 新增 `rureal-ir` domain model、严格版本化反序列化、单元与负向测试 | — |
| P1-2 | 离线完成 | IR v2 校验器：重复路径、未知引用、嵌套/哈希能力、方向/能力冲突、布局证明、诊断完整性 | — |
| P1-3 | 离线完成 | 规范 JSON 输出、确定性排序、`abiFingerprint` 计算与敏感性测试 | — |
| P1-4 | 完成（已移除） | schema v2 / IR v1 只读适配器与旧格式分支已删除（`ir-legacy-schema-v2`）；旧版本信封由 `parse_snapshot` 以 `incompatible_version` 与迁移提示拒绝，负向测试覆盖 | — |
| P1-5 | 实现（插件编译通过，导出待复验） | `RurealGlue` 导出 schema v3/IR v2、规范路径、`TypeRef`、能力、布局证明、诊断与引擎/指纹源数据；Editor UBT 构建成功，`RurealGlue` C# 插件编译通过，现有 `Intermediate/Rureal/Reflection` v3 分片可由 Rust 消费 | 尚未在干净目标上重新执行完整 UHT 导出并抽样对照 |
| P1-6 | 离线完成 | `rureal-codegen` 删除旧手写解析器，统一消费 `rureal-ir`；旧格式适配与 legacy 分支已彻底删除；真实 562 分片可生成 | — |
| P1-7 | 实现（UBT 插件编译通过） | `type_capabilities.inl` 单一清单生成 Rust 常量/方法、C++ `RsInterop.h` 规则、C# `TypeMapping` 读取；无手写 traits 数字；Editor UBT 构建中插件 C#/C++ 规则编译通过 | 运行期能力对拍仍待验证 |
| P1-8 | 离线完成（UE 编译待完成构建确认） | 宏删除 `object_type_path`/engine 路径推断/`is_enum_ident`；`ScriptTypeMeta` 元数据、显式编译错误、手写包装元数据补齐；示例模块可检查 | 示例模块在 UBT post-build 中随构建投放 |
| P1-9 | 实现（UBT 编译通过） | `script/descriptor.rs` 强类型 builder，宏描述符组装迁移到 builder；宿主描述符严格校验代码已接入；修复了严格校验自动化测试中的无效字符串转换（已用 `ActorBase` 替代错误的 `FTCHARToUTF8` 构造）。UE 5.9 已通过 `Rureal.Descriptor*` 六项，见 P4-2 | 仅覆盖现有队列 |
| P2-1 | 离线完成 | `ScriptError`/`ScriptErrorCode`/`ScriptResult`、上下文、与 `RurealError` 和宿主错误分类/码映射及测试 | — |
| P2-2 | 离线完成 | `TypeId`、`ReflectionEpoch`、`ClassHandle`/`FunctionHandle`/`PropertyHandle`/`StructFieldHandle`、缓存刷新与测试 | — |
| P2-3 | 实现（UBT 编译通过 + 定向 UE 通过） | `FRsHandleRegistry`、宿主类型/成员 ID 分配、懒注册/校验/卸载清理绑定与 Rust 句柄按宿主 ID/epoch 解析；`Rureal.Runtime.HandleRegistry` 与 `Rureal.ScriptFunctionSlotValidation` 通过；C++ 绑定/句柄测试源已随插件编译链接 | 完整反射懒注册/卸载夹具回归未运行 |
| P2-4 | 离线完成 | 生成属性句柄覆盖标量/字符串/对象/枚举/结构体/容器/委托/UTF-8/FieldPath/soft/weak/lazy；生成源码无 `Path::new` 热路径；generated_handles 审计通过 | — |
| P2-5 | 离线完成（定向 UE 通过） | `FunctionHandle::layout_with_directions` 单次解析校验；生成调用使用句柄与前向计划；`Rureal.Interop.ForwardFrameTypedLookup`、`Rureal.Interop.FastPathParity` 通过 | UE 5.9 全量队列已通过，直连命中分支待 UE 5.8 复测 |
| P2-6 | 离线完成（定向 UE 通过） | 移除 `UObj` `Default`/`Clone`；规范 `acquire/try_clone/into_owned -> ScriptResult`；`UObjView` 拆分及非拥有访问器/子系统返回拥有句柄；SoftObjectPtr/load_object/异步输出改 `ScriptResult`；`Rureal.Runtime.ReferencePoolDeferredDeletion`、`Rureal.Runtime.InstanceTableDeferredDeletion` 通过 | `RuntimeLifecycle`、`UnloadSafety` 已通过，完整 GC/卸载矩阵待验证 |
| P2-7 | 离线完成（定向 UE 通过） | `FHitResult`/`FLatentActionInfo`/`fastpath::ActorHandle` 使用 `WeakObjectPtr` 非拥有字段，值结构体复制/丢弃不改变 GC 引用计数 | `Rureal.EngineExtensions` 通过；完整 GC 夹具回归未运行 |
| P2-8 | 完成（P4-3 收口） | `core-legacy-conversion-api` 完成：删除 `script/array.rs` 与 `script/convert.rs`/`script/access.rs` 中的 `legacy` 模块及旧默认返回/按名公开包装；所有调用点改用 `try_*`/显式失败 API，`property.rs` 在旧按名边界用 `try_*` 显式折叠默认值；负向审计测试确认旧模块/包装不再存在 | 宏/UClass 字段同步使用 `HandleCache<PropertyHandle<T>>`/`PropertyPathHandle<T>` 与 `try_*`/dynamic 边界，生产热路径无具名 `Path::new`；`RurealValue::read_property`/`write_property` 兼容桥保留 |
| P3-1 | 离线完成 | `ScriptType`/`ScriptFfi`/`ScriptArg`/`ScriptReturn` 核心契约，sealed 边界与生成实现入口、标量/字符串/容器/Option/元组实现与测试 | — |
| P3-2 | 离线完成 | `ScriptValueRef<'a>`/`ScriptValue` 动态值视图/拥有值、类型化访问与转换、错误码测试 | — |
| P3-3 | 实现（UBT 编译通过 + 定向 UE 通过） | 生成 `ScriptType`/`ScriptFfi`/`ScriptArg`/`ScriptReturn`、`TypedCallPlan`、`TypedCallFrame` 与 `try_* -> ScriptResult`；静态调用体使用类型化桥接，delegate 生成路径有 fallible handle/checked 路径；`Rureal.Interop.OwnedStringCallFrame`、`Rureal.Interop.ForwardFrameTypedLookup`、`Rureal.Interop.FastPathParity` 通过，新 `my-module` 在 Editor 加载并注册 `ANewRustActor`/`UProbeWorldSubsystem` | 兼容 `ToOwnedScriptValue` 实现与 `Option` 公共包装保留用于旧动态路径；已通过现有夹具队列，完整编组矩阵待验证 |
| P3-4 | 实现（UBT 编译通过 + 定向 UE 通过） | `FRsValueCodec` 数据导向表、静态内置表、容器组合、arena、通用原语与 `FRsValueCodecRust` 双向布局镜像/静态断言；codec arena 按 host/module token/entry scope 归属并支持模块卸载/entry 回滚/兼容 host-wide reset；C++ 通过 Editor UBT 编译链接；`Rureal.Interop.ValueCodec`、`Rureal.Interop.PathOptionalMutation`、`Rureal.Interop.PropertyAccess`、`Rureal.Interop.ReplacePathValue` 通过 | 跨模块 owner 卸载与完整双向编组夹具自动化未运行 |
| P3-5 | 完成（UBT 编译通过 + 定向 UE 通过） | 旧 `Bind_RsScript*` per-kind 导出及 `.inl` 按类型行已移除：属性/结构体/路径元素、参数/返回帧、容器与委托兼容路径迁移到通用 `FRsValueCodec` 原语与 `ValueCodecReflection*`/`ValueCodecFrame*` cell/container/delegate/path 原语；`keyed_bindings_rsscript_{containers,delegates,structs}.inl`、`reflection_bindings_structs.inl` 与 `Bind_RsScript_Structs.cpp` 已删除；`Build/Scripts/RurealLegacyPerKindBaseline.txt` 清零，契约预检豁免非按类型注册/辅助入口并拒绝任何按类型行回归；Editor UBT 编译链接与 54 项 `Rureal.Interop` 可运行自动化 + 6 项定向测试通过 | 完整双向编组矩阵与 Rust↔C++ 能力对拍夹具自动化未运行 |
| P3-6 | 实现（UBT 编译通过） | `render_cpp.rs` 生成目标/模块 `RurealGeneratedGlue.inl` 与聚合文件；`RsGeneratedGlue.*` 固定翻译单元、`Rureal.Build.cs` 接线、生成物确定性/格式测试与指纹常量；向 UBT 暴露并修复了生成胶水静态断言引用的版本常量（宿主侧宏改为 `Rureal::Interop::AbiVersion`） | Editor UBT 构建与 post-build 投放成功；干净目标强制重建/Game 目标待验证 |
| P3-7 | 离线完成 | codegen 进程内词法感知确定性格式化替代 `rustfmt` 外部进程；幂等、字符串/注释保护与无进程源扫描测试通过 | — |
| P3-8 | 离线完成 + 最终构建真实宿主侧单次基准 | 无外部依赖的 `rureal-benchmarks` 覆盖纯 Rust 槽编解码/动态转换/容器/句柄/合成调用路径；`Docs/Type-Safety-Benchmarks.zh-CN.md` 已在最终迁移构建上重新采集真实 UE 宿主侧 `Rureal.Benchmark`（Hot/Cold 表与 §5.7–§5.10 分析）：生成 Rust 通用路径比 Native C++ 慢约 4.2–53.6 倍，容器/批处理主导；§6 形成最终决策：当前不启用 per-function C++ thunk（无 thunk 对照路径/测量，未证明收益；给出 ≥20% 中位收益且无显著回退等重启门槛） | UnrealSharp fixture 缺失（全部 NotRun）、RustFastPath 无对等路径、无安全单次调用分配/拷贝计数、无属性句柄成功路径基准、thunk 对照路径未实现/未测量、单次运行与无全量夹具环境基准 |
| P4-1 | 实现（UBT 编译通过 + 定向 UE 通过） | 生成 Rust `RUREAL_ABI_FINGERPRINT`/版本常量与 C 导出 `rureal_generated_abi_fingerprint`；生成 C++ 指纹/静态断言；宿主 `RsModuleFingerprint` 在加载前对比指纹并拒绝缺失/不一致；能力位 11–14 已登记（ABI 版本保持 host 6/class 24/type 9/schema 3/IR 2，无布局变化）；C++ 生成胶水通过静态断言编译，`Rureal.Runtime.GeneratedAbiFingerprintHandshake` 通过；新 `my_module-b5dee8ce52ed3897.dll` 经指纹握手成功加载 | 真实拒绝/重投放演练未在夹具环境运行 |
| P4-2 | 实现（UBT 编译通过 + 定向 UE 通过） | 强类型脚本描述符 builder 收口宏路径；宿主严格校验类/函数/属性/枚举/结构体/接口/委托头部、标志、方向、容器/类型树、重复成员与元数据，失败前拒绝部分注册；修复 `FPendingScriptClass::ReleaseDescriptor` 定义/声明返回类型不一致与严格校验测试字符串转换；`Rureal.DescriptorStrictRejections`、`DescriptorRejections`、`DescriptorHeaderRejections`、`DescriptorPayloadRejections`、`DescriptorFunctionTableRejections` 和 `Rureal.DescriptorValidation` 均通过（前一轮全量日志第 4874–4958 行） | 仅覆盖现有队列 |
| P4-3 | 完成（5/5；过渡表为空，经 UBT 与定向 UE 验证） | 已完成并从过渡表移除：`ir-legacy-schema-v2`（删除 `rureal-ir` legacy 适配器、旧格式分支与 `ExternalOrigin::LegacySchema`，旧版本以 `incompatible_version` 拒绝）、`core-legacy-conversion-api`（删除 `convert`/`access`/`array` legacy 模块与旧默认返回/按名包装，调用点改用 `try_*`）、`objectptr-raw`（`ObjectPtr::raw()` 收窄为 crate 私有）、`path-hot-path`（具名 `Path::new` 仅限显式 `script/dynamic.rs` 动态边界与 `script/handle.rs` 类型化句柄内部存储；宏/UClass/StructSync 生产路径使用 `PropertyHandle<T>`/`PropertyPathHandle<T>` 与 `try_*` 路径，`RsScriptClasses.cpp` 规范类路径为 `/Script/RurealGenerated.%s_C`，`Rust/crates/rureal-core/tests/path_hot_path.rs` 审计测试覆盖）、`bind-rsscript-per-kind-exports`（旧按类型 C 导出与 `keyed_bindings_rsscript*` 按类型行已移除，属性/结构体/路径/参数帧/容器/委托调用迁移到通用 `FRsValueCodec` 与 `ValueCodec*` cell/container/delegate/path 原语；基线清零，契约脚本锁定退役文件/按类型行与宏生产 `Path::new` 不得回归） | 保留的非按类型注册/辅助入口（`RegisterScript*`、`GetReflectionGeneration`、`InvokeParent`、`CallInterfaceFunction`、`ReplacePathValue`）由契约显式豁免、不计 legacy per-kind；内部兼容面（旧 reflection 回调、`CallBuffer`、`UObj::from_id`、`Base::object`、`ObjectPtr::handle`、`OwnedScriptValue`/`ToOwnedScriptValue`、`SoftClassPtr::load`/`AsyncClass` 的 Option 折叠）仍保留但不构成过渡表条目 |
| P4-4 | 离线完成（Editor 构建与定向 UE 已验证） | README/README.zh-CN、`Abi-Contract`、`Interop-Alignment`、`Type-Safety-Benchmarks`、`MeasureBenchmark`、Templates、Win64 证据/复制夹具文档、发布契约与复核脚本、`Rust/xtask` 链接修正与本状态章节已同步；契约脚本更新为校验已退役过渡项不得回归、零基线并按非按类型入口豁免并通过；最终迁移收口 Editor UBT 构建、54+6 项可运行 UE 自动化与最终修订 `Rureal.Benchmark` 单次真实基准记录已回写 | UE 5.9 夹具队列已通过，真实 M5-05 冻结流水线、Game/PIE/Cook/Package 与完整发布验收待完成 |

### 10.2 里程碑状态

| 里程碑 | 当时状态 | 说明 |
| --- | --- | --- |
| M0 | Editor 队列通过，基线部分验证 | 快照/负向契约基础设施可用，UE 5.9 无夹具冒烟 1/1、全量 192/192。生成耗时与产物清单待补，Miri 延期 |
| M1 | 离线条件通过，UE 运行验证部分补齐 | `rureal-ir` 单一真相源、codegen 切换、宏去名称推断、能力清单单一来源均已实现并通过 Rust/契约检查；`RurealGlue` C# 插件随 UBT 编译，描述符严格校验与句柄注册定向 UE 测试通过；现有夹具队列通过，干净目标完整 UHT 重导出与能力对拍待验证 |
| M2 | 离线条件通过，实机部分验证 | 生成路径无热 `Path::new` 成员字面量查找；新路径错误显式化、句柄带反射世代、`UObj`/`UObjView` 拆分、legacy 转换公开层移除及离线测试完成；C++ 通过 Editor UBT 编译，句柄/引用池/属性/可选值/调用帧定向 UE 测试通过；完整 GC/模块生命周期夹具与 `RurealValue` 兼容桥仍待后续；`path-hot-path` 与 `bind-rsscript-per-kind-exports` 均已收口（具名 `Path::new` 仅限显式 `script/dynamic.rs` 动态边界与 `script/handle.rs` 类型化句柄内部存储；旧按类型导出/行已移除，兼容路径迁移到通用 cell/codec 原语） |
| M3 | 离线条件通过，实机部分验证 | 类型契约、动态值、typed call-frame 桥接、C++ 数据导向 codec、模块 owner arena、生成胶水、离线基准与最终修订真实 UE 宿主侧单次基准完成；C++ 组件通过 Editor UBT 编译链接，生成胶水指纹握手/ValueCodec/属性与调用帧定向 UE 测试通过；真实宿主编组矩阵的完整夹具、能力对拍与 per-function thunk 对照路径/收益未验证（§6 明确当前不启用，未将未测项写成已验证） |
| M4 | 实现完成部分，验收未通过 | P4-1/P4-2 代码与契约文档/脚本完成并通过 Editor UBT 编译与定向 UE 自动化；P4-3 完成 5/5（IR legacy、核心 legacy 转换 API、`ObjectPtr::raw`、`path-hot-path`、`bind-rsscript-per-kind-exports`），过渡表为空；UE 5.9 Editor 全量夹具队列已通过，Game 目标、打包、热重载与真实目标验收仍待完成 |

### 10.3 已知过渡项与延期验证

- **过渡表与迁移状态**：`Docs/Abi-Contract.zh-CN.md` 过渡表当前为空，无 `Present / Not removed` 项。`Build/Scripts/RurealLegacyPerKindBaseline.txt` 为零行基线；`Bind_RsScript` 下仅保留非按类型注册入口（`RegisterScript*`）与 `GetReflectionGeneration`/`InvokeParent`/`CallInterfaceFunction`/`ReplacePathValue` 通用辅助入口，契约脚本显式豁免这些非按类型行，并拒绝任何新增/重复/漂移的按类型导出或绑定。
- **保留的内部兼容面（非过渡表条目）**：旧 reflection 回调、`CallBuffer`、`UObj::from_id`、`Base::object`、`ObjectPtr::handle`、生成兼容桥中的 `OwnedScriptValue`/`ToOwnedScriptValue` 实现，以及 `SoftClassPtr::load`/`AsyncClass` 的 `Option` 错误折叠仍保留，尚未作为过渡条目锁定。
- **已移除的旧路径（由预检锁定）**：`rureal-ir` schema v2/IR v1 适配器与旧格式分支、`script/convert.rs`/`script/access.rs`/`script/array.rs` 的 legacy 模块与默认返回公开包装、公开 `ObjectPtr::raw()`、`path-hot-path` 的生产具名 `Path::new` 热路径（仅保留显式 `script/dynamic.rs` 动态边界与 `script/handle.rs` 类型化句柄内部存储；宏/UClass/StructSync 使用 `PropertyHandle<T>`/`PropertyPathHandle<T>` 与 `try_*`/dynamic 路径，`Rust/crates/rureal-core/tests/path_hot_path.rs` 审计测试覆盖，预检拒绝宏生产源码中的独立 `Path::new(`）、`bind-rsscript-per-kind-exports` 的旧按类型 C 导出与 `keyed_bindings_rsscript*` 按类型行（属性/结构体/路径元素/参数帧/容器/委托迁移到 `FRsValueCodec` 与 `ValueCodecReflection*`/`ValueCodecFrame*` 通用原语；`keyed_bindings_rsscript_{containers,delegates,structs}.inl`、`reflection_bindings_structs.inl`、`Bind_RsScript_Structs.cpp` 已删除，零行基线与预检防增长约束）。
- **延期验证环境项**　本次未复测 UE 5.8，仍待验证 ABI 拒绝与重投放、冻结发布流水线、Game 目标构建与投放、真实 PIE/热重载/模块卸载、Cook/Package、打包冷启动、Miri（当前工具链无组件）、真实宿主编组矩阵与 codec/handle 全生命周期夹具、UnrealSharp 基准 fixture、属性句柄成功路径基准与 per-function thunk 对照路径/量化评估；上述均不得报告为已通过。
- **2026-12-19 夹具解耦前 UE 构建与自动化记录（历史）**：
  - UBT：`Build.bat RurealExampleEditor Win64 Development -Project=<project> -WaitMutex -FromMsBuild` 结果 `Succeeded`（总耗时 1514.60 s）；修复了生成胶水静态断言引用 `HostAbi::AbiVersion`（应为 `Rureal::Interop::AbiVersion`）、unity 构建下 `Bind_RsScript` 内 `ValueCodec` 命名空间别名冲突（统一为 `ValueCodecNs`）、`FPendingScriptClass::ReleaseDescriptor` 返回类型声明/定义不一致、严格校验测试中错误的 `FTCHARToUTF8` 构造；post-build `cargo xtask stage --all --versioned` 成功投放 `Binaries/Rust/Win64/my_module-b5dee8ce52ed3897.dll` 及新清单。
  - 自动化：逐项执行并通过 25 项定向测试：`Rureal.DescriptorStrictRejections`、`DescriptorRejections`、`DescriptorHeaderRejections`、`DescriptorPayloadRejections`、`DescriptorFunctionTableRejections`、`Rureal.Runtime.HandleRegistry`、`GeneratedAbiFingerprintHandshake`、`ScriptDelegateSignatureReference`、`ScriptExtensionOwnership`、`OwnedScriptClassDescriptor`、`ShutdownRegistration`、`HotReloadFiles`、`InstanceTableDeferredDeletion`、`ReferencePoolDeferredDeletion`、`RuntimeLifecycle`、`Rureal.EngineExtensions`、`Rureal.ScriptStructLayoutValidation`、`ScriptFunctionSlotValidation`、`Rureal.Interop.ValueCodec`、`PathOptionalMutation`、`PropertyAccess`、`ReplacePathValue`、`FastPathParity`、`ForwardFrameTypedLookup`、`OwnedStringCallFrame`。运行日志中确认新 `my-module` 被加载且 `ANewRustActor`/`UProbeWorldSubsystem` 成功注册。
- **2026-12-19 迁移收口构建与自动化记录（历史）**：
  - UBT：`Build.bat RurealExampleEditor Win64 Development -Project=<project> -WaitMutex -FromMsBuild` 结果 `Succeeded`（总耗时 1475.30 s，其中 `cargo xtask stage` 24m01s），投放 `Binaries/Rust/Win64/my_module-0e206f7498bf9df0.dll` 及新清单；此前 `path-hot-path` 迁移后构建亦成功并投放 `my_module-9a3965cb65f830d9.dll`。当时记录 C++ 编译链接与 Rust 投放完成，无构建错误（仅有既有 `PLATFORM_64BITS`/`GIsRequestingExit` 弃用警告及 `REFLECTION_CONTAINER_OP_RESIZE` 未使用警告）。 工程根 `Saved/ubt-run.log` 后续 22:52 记录缺少 `Result:` 行，不能据此确认该次构建成功。
  - UE 自动化：`Rureal.Interop` 选择器下 54 项 `Success`、37 项 `Fail`（全部因本工程未加载 `ATestRustActor`/`rureal_template`/原生事件夹具，日志如 `Saved/Logs/RurealVerify_Interop2.log`）；另 6 项定向测试通过：`Rureal.RuntimeLifecycle`、`Rureal.EngineExtensions`、`Rureal.ScriptStructLayoutValidation`、`Rureal.ScriptFunctionSlotValidation`、`Rureal.Runtime.HandleRegistry`、`Rureal.DescriptorStrictRejections`。未将 37 项夹具失败或未运行的全量 177 项报告为通过。
  - 真实宿主侧基准：在最终迁移构建上重新投放基准夹具（`rureal_benchmark-44f085960d750dbb.dll`，sha256 `44f085...`）并运行 `Rureal.Benchmark`，EXIT CODE 0，日志 `Saved/Logs/RurealBenchmarkWithRust3.log`（日志打开 12:55:48 至 TEST COMPLETE 12:56:07，约 19 s），原始结果 `Saved/Rureal/Benchmark.tsv`（sha256 `86a11b...`）与 `Saved/Rureal/Benchmark.md`（sha256 `f328355...`）；结果与 §6 最终决策写入 `Docs/Type-Safety-Benchmarks.zh-CN.md` §1/§2.1/§4.1/§5–§7（生成 Rust 通用路径相对 Native C++ 约 4.2–53.6 倍，容器/批处理主导；当前不启用 per-function thunk，无 thunk 对照测量；临时基准 DLL/清单已清理）。
  - 夹具解耦实施验证：`Tests/Fixtures/Rust/rureal_test_fixtures` 与 `rureal_benchmark` 已版本化，`Test-RurealAutomation.ps1` 自动构建/投放/清理；`param::read_object` 修复传递 `Params` 后，全量 `Rureal` 自动化 192 项启动、191 项 `Success`、0 项 `Fail`，仅既有 `Rureal.UnloadSafety` 断言崩溃未完成；生产运行时 `Source/Rureal` / `Source/RurealEditor` 不含具体夹具名（契约预检强制），`RsScriptSmoke.cpp` 已退役。基准数据来自最近一次 `my_module-0e206f7498bf9df0.dll` 构建，夹具解耦后重建为 `my_module-59e0ee03387829f1.dll`，尚未重采集真实基准。
  - 迁入 `Source/RurealTests` 后，22:41 的 `Saved/Logs/RurealAutomationFixtures.log` 发现 192 项，启动 163 项，162 项成功、0 项失败，在 `EditorIntegration` 的 `TCommands::Get()` 断言处中断，未运行到 `UnloadSafety`。随后补入跨模块命令声明与定义。
- **历史离线验证记录**（2026-12-19，`CARGO_TARGET_DIR=C:/rureal-target CARGO_INCREMENTAL=0 --offline`）：`cargo test -p rureal-ir -p rureal-core -p rureal-macros -p rureal-codegen -p rureal-sys --offline --quiet` 全部通过；`cargo check -p rureal --offline` 与 `cargo check --manifest-path D:/UnrealProjects/RurealExample/Rust/my-module/Cargo.toml --offline --quiet` 通过；`pwsh -NoProfile -File Build/Scripts/Test-RurealReleaseContract.ps1` 通过并输出版本摘要与 `Source/index precheck only`。旧 legacy 转换模块的 deprecation warnings 已随对应模块删除。
- **2026-12-21 前一轮复验**（`Saved/` 相对工程根）
  - `Saved/Logs/UBT-UE59-Editor-Unbounded-20261221-124730.log` 第 93、105 行记录 `my_module-74e635b2c69c008f.dll` 投放和构建成功。`Saved/Logs/Rureal-Full-UE59-20261221-FastPathRebuilt.log` 第 1767、1772、1788 行确认 `my-module`、`rureal_benchmark`、`rureal_test_fixtures` 加载。发现、启动、完成、成功各 192 项，失败、跳过、崩溃均为 0，UE 退出码 0（5318）。临时夹具 DLL 和清单已清理。
  - `Rureal.Interop.FastPathParity`（3046）、`Rureal.EditorIntegration`（4964）、`Rureal.RuntimeLifecycle`（5242）、`Rureal.UnloadSafety`（5311）均为 `Success`。`RsInteropAutomationTests.cpp` 移除 GC 后访问裸指针的退出清理，改用弱引用断言失效。`RsFastPathFixture.cpp` 仍要求 UE 5.8 直连命中，UE 5.9 验证直连不适用与反射回退，生产限制不变。
  - `Saved/Logs/Rust-workspace-f29r8yor/workspace.log` 记录 `rtk cargo test --workspace --offline --locked` 通过 828 项，失败 0 项，显式忽略 1 项（`production_uht_typed_adapters_and_player_controller_rpc` 需要 UE 5.8 的 UHT 分片）。同目录 `compile_fail.log` 独立复验 3 项通过，不重复计数。`rtk cargo fmt --all -- --check` 因既有差异退出 1（`fmt.log`），未改 Rust。
- **2026-12-21 最新复验**（`Saved/` 相对工程根）
  - `Saved/Logs/Rureal-UE59-Cold-NoFixtures-20261221-InteropBitfields.log` 第 1811–1814 行确认仅加载 `my-module`，第 2039–2040 行注册 `UProbeWorldSubsystem` 和 `ANewRustActor`，第 2370 行创建 `BP_NewRustActor_C_1`。`Rureal.InteropBitfields` 1/1 通过（2614），退出码 0（2620）。
  - `Saved/Logs/UE59-ReceiptCheck-20261221-UBT.log` 第 82、96、108 行记录元数据写入、项目 DLL 投放及构建成功。UBT 重新生成 `RurealExampleEditor.target` 和 `TargetMetadata.json`。`xtask stage --temporary-fixture` 隔离临时投放，`Saved/Logs/UE59-ReceiptCheck-20261221-Audit.log` 第 10–12 行确认两份收据运行前后逐字节相同，夹具残留为 0。
  - `Saved/Logs/UE59-ReceiptCheck-20261221-Full.log` 第 2646 行发现 192 项，启动、完成、成功各 192 项，失败、跳过、崩溃均为 0，退出码 0（5335）。`FastPathParity`（3061）、`EditorIntegration`（4981）、`RuntimeLifecycle`（5259）、`UnloadSafety`（5328）均通过。
  - 两份日志在测试启动前各有 13 条来源未明的 `Condition failed`。冷启动禁用 EOS 时，`LogFab` 另报 EOS 未初始化。见冷启动日志第 546、1835 行。
  - `Saved/Logs/Rust-workspace-_q8usen8/workspace.log` 记录 `rtk cargo test --workspace --offline --locked` 830 通过、0 失败、1 显式忽略。`rtk cargo fmt --all -- --check` 退出 1。同目录 `comparison.json` 和两轮逐字节相同的 `fmt.log` 确认 58 个文件的格式差异均为既有差异，本轮未新增。
- **工作树状态**：改动均未提交、未创建分支；生成物与 `target` 不入库。

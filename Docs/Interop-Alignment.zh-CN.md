# 互操作对齐快照（M0-04）

本快照记录代表夹具的候选、策略与证据，不冒充全引擎逐调用证明。目标身份见
[Baseline.zh-CN.md](Baseline.zh-CN.md)。

| UE 能力 | 清单 ID | 候选夹具 | 策略 | 导出 / IR | 发射 | 编译 | 行为验证 |
| --- | --- | --- | --- | --- | --- | --- | --- |
| 标量参数/返回 | `M3-04` | `EchoWide`、`EchoUnsigned`、`EchoU32` | 反射参数帧 + 精确载荷 | 函数描述符 / schema v2 | `CallBuffer` / 生成的 `write_*` | `cargo test`、`cargo check` | `Rureal.InteropWideIntegers`、`Rureal.InteropUnsigned32` |
| 容器参数 | `M3-05` | `SumWide`、`MapRoundtrip`、`ColorArray` | 数组/映射/集合逐元素 codec | `TypeTree` | `param_array_bits` / `param_map_*` | 同上 | 同上 + 方向测试 |
| 对象身份 | `M1-01` | `EchoObject`、`EchoWeak`、`EchoLazy`、`IdAlive` | 宿主按实际 `FProperty` 做 id 转换 | `SCRIPT_TYPE_OBJECT` / `WEAK` / `LAZY` | typed property | 同上 | `Rureal.InteropObjectIdentity`、`Rureal.InteropObjectLifetime` |
| ref / const ref / 纯 out | `M4-02` | `TranslatePoint`、`SumPoint`、`BumpU32`、`WriteOutU32`/`WriteOutI32` | 方向标志 + 调用方存储复制；`#[out]` 只发布输出 | `Out/Reference/Const` | 参数帧写回 | 同上 | `Rureal.InteropParameterDirections`、`Rureal.InteropUnsigned32`、`Rureal.K2Graph` |
| 结构体值 | `M2-05` | `FTestRustPoint`、`FTestRustWide` | 已证 `repr(C)` 镜像；字段同步走精确 bits | `ustruct` 字段偏移 | 字节镜像 + `StructSync` | 同上 | `Rureal.InteropStructFields` |
| 枚举 | `M3-04` | `ETestRustColor` | 底层 `i32` + 元数据 | `uenum` | typed enum | 同上 | `Rureal.ScriptTypes` |
| DataTable 行 | `M2-05` | `ReadPointRow` | 行结构路径完全匹配后逐字节复制 | struct path | `row<T>` | 同上 | `Rureal.DataTableRow` |
| 默认组件 / 组件覆盖 | `M4-04` | `ATestRustActor.Mesh`、`ATestRustComponentOverride` | 描述符 + Blueprint 组件重写 | 组件描述符 | 宿主组件创建 | 同上 | `Rureal.ComponentOverrides`、`Rureal.Runtime.SCS.*` |
| 异步动作 / 委托属性 | `M4-06` | `UTestRustAsyncCounter` | 异步基类 + 多播委托签名 | `udelegate` + class delegates | K2 节点识别 | 同上 | `Rureal.AsyncActions` |
| 委托 | `M4-03` | 单播/多播/稀疏属性 | UHT `delegateSignature` + 方向校验 | schema v2 委托类型与签名 | bind/unbind/contains/execute/broadcast | `cargo test`、`cargo check` | `Rureal.Interop.DelegateBindingSignature`、`Rureal.Interop.DelegateRemoval`；稀疏经 `FSparseDelegateStorage`；单播返回值/纯出参/标量字符串 InOut/对象类接口参数经 `delegate::execute_indexed`，非嵌套数组、Map、Set 与生成委托容器已由 `RurealUnifiedValidation.log` 的 `Interop.GeneratedMapDelegate`、`Interop.GeneratedArraySetDelegate`、`Interop.GeneratedDelegateContainerAdmission`、`Interop.DelegateContainerFrame` 实际执行覆盖；嵌套容器仍拒绝 |
| 属性与接口 | `M3-03` | 生成类属性、只读访问器、接口包装 | `FProperty` flags、getter/setter 与 `Bases` 接口路径 | schema v2 属性/接口数组 | 类型化 getter/setter、接口视图、继承 `Deref` | `cargo check` | 只读与命名访问器拒绝由生成器覆盖 |
| `FText` 身份 | `M2-05` | 本地化文本属性/参数 | 命名空间、键、源字符串与显示文本编码 | v2 `text` 种类 | 带标记的 UTF-8 载荷 | `cargo test`、`cargo check` | `FText` 往返回归；容器共用编码，持有式帧仍拒绝 |
| 特殊调用入口 | `M3-06` | Blueprint/原生事件、七个 `RsTypedThunkLibrary` 入口 | 事件标志 + `ProcessEvent`；具体适配器核对参数名、顺序、方向、类型与返回槽 | v2 `blueprint_event` / `RurealTypedThunk` | `CallBuffer::invoke_event` / 静态原生入口 | `cargo test`、`cargo check` | 事件返回槽与 RPC 仍隔离；`generated_typed_thunk` 与 `generated_thunk_wildcard_boundary` 覆盖七个入口和伪造标记拒绝（Rust 侧源码回归通过：cargo `7 passed, 1 ignored`，忽略项为 `production_uht_typed_adapters_and_player_controller_rpc`；未在 UE 中运行） |
| 宽整数容器/返回 | `M1-02` | 生成绑定 | 逐函数隔离；容器返回按元素写入 | schema v2 | 不支持的签名带原因码跳过 | `cargo check` | `Rureal.InteropArrayReturn`、`Rureal.InteropContainerReturn` |
| 位域 / 隐藏布局结构 | `M2-05` | `FHitResult` 相邻 bool 位域 | 只写目标位；隐藏布局仍明确排除 | 反射 `FProperty` | 位掩码写入 | `cargo check` | `Rureal.InteropBitfields` |
| 网络 RPC | `M4-05` | 原生网络函数、脚本声明 RPC | 原生标志 + callspace + `ProcessEvent`；脚本 RPC 生成输入-only `rpc_<method>` 发送器 | 标志与 callspace 保留 | `CallBuffer::invoke_rpc` / `invoke_declared_rpc` | `cargo test`、`cargo check` | 2026-12-14 七独立场景 `Delivery`/`Validation`/`Conditions`/`Loss`/`Disconnect`/`ComponentSubobjects`/`DeclaredRpc` 均 PASS；`Validation` 以一次性拒绝连接加干净幸存连接验证 `ObjectReplicatorReceivedBunchFail`、零实现进入与非所有者排除。`Rureal.Replication.RpcDeclaration` 已在 175 项审计通过，`DeclaredRpc` 三进程结果也已通过。非原生 RPC 的返回/出参是明确排除（`rpc-non-native`、`rpc-sync-*`），不是未实现能力 |
| K2 图执行 | `M1-03` | `Rureal.K2Graph` 函数图与自定义事件图 | 真实 K2 bytecode → Rust thunk → 下一节点 | 函数描述符 | BP 帧 + `EX_EndFunctionParms` | `cargo check`、UE 自动化 | `Rureal.K2Graph` |

## 与 UnrealSharp 的差集去向

本表按 [UnrealSharp 组成分析](UnrealSharp-Component-Analysis.zh-CN.md) 的「边界情况全集」逐项给出 Rureal 的去向，不以代表夹具代替全量覆盖。**「支持」仅指 Win64 / UE 5.8 上已有测试或回执证据的路径**；「待实现」表示当前无可用路径或无目标证据；「排除」必须附设计约束或 UE 不公开接口的依据。平台结论见 [Baseline.zh-CN.md](Baseline.zh-CN.md)，最新验收记录见 [路线图 §4](Rureal-Interop-Codegen-Roadmap.zh-CN.md)。

补充：属性访问器、枚举/flags、类型化引用、委托与容器由 codegen 从 schema v2 快照发射，当前要求独立 `irVersion` 标记（见 [ABI 契约](Abi-Contract.zh-CN.md)），未支持的组合按原因码隔离；`u32` 拥有独立 `SCRIPT_TYPE_UINT32`，覆盖属性、参数、ref 与纯 out，但 Blueprint 引脚仍只支持 int32/int64，K2 方向链使用 i32。

| 领域 | UnrealSharp 清单项 | 清单 ID | Rureal 去向与证据 |
| --- | --- | --- | --- |
| 构建/平台 | Editor / Game / Client / Server / UncookedOnly | `M5-05` | **Win64 收口。** Win64 Editor/Development、Game/Development、Game/Shipping 已认证；Win64 Client/Server 为 `Unsupported`（安装版引擎不分发该 TargetType）；Editor Shipping 为 `Unsupported`；Editor Cook/Package 为 `NotApplicable`；`UncookedOnly` 是模块种类，不是 UE TargetType。项目只支持 Win64。 |
| 构建/平台 | UE 5.6 / 5.7 / 5.8 条件编译 | `M5-05` | **部分支持。** 仅 UE 5.8 认证；版本矩阵源码只把 5.8 标为 `Passed`，5.6/5.7 为 `NotRun`，需重新导出/生成/验证。 |
| 构建/平台 | `ForceAsEngineGlue` / `SkipGlueGeneration` / `ExtendModule` / `AdditionalExtensionFolder` | `M5-01` | **排除（UnrealSharp 专有）。** Rureal 由 UHT 导出器 + `cargo xtask stage` 决定生成与投放，无同名开关。 |
| 构建/平台 | 源码版 vs 安装版（`UnrealSharpBuild.flag`） | `M5-03` | **排除（设计约束）。** 不修改引擎安装；插件随项目源码构建（§1）。 |
| 构建/平台 | 自包含 vs 共享 .NET；`DOTNET_ROOT`、PATH、bundled、Linux well-known、shim | `M5-03` | **排除（无托管运行时）。** Rureal 使用原生 Rust 动态库，不存在 .NET 宿主解析。 |
| 构建/平台 | Win64 / Mac / Linux / LinuxArm64；X64 / Arm64 | `M5-05` | **仅支持 Win64。** Win64/X64 已认证；Mac、Linux、LinuxArm64、Arm64 为 `OutOfScope`（2026-12-14 项目范围决定），不在计划内，不宣称支持。 |
| 构建/平台 | `global.json`、SDK 版本、`net10.0` / `netstandard2.0` | `M5-01` | **排除（无 .NET）。** 版本耦合由 Rust toolchain、ABI/IR 版本线承担（[Baseline](Baseline.zh-CN.md)）。 |
| 构建/平台 | 输出目录、`UseDefaultOutputPath`、launchSettings | `M5-03` | **排除（.NET 专有）。** Rureal 投放目录固定为 `Binaries/Rust/<Platform>`，清单按 `<Configuration>.<TargetType>` 命名。 |
| 构建/平台 | 循环程序集依赖、缺失程序集、加载顺序 | `M5-03` | **支持。** Rust crate 依赖 + `RurealLoadOrder.json`；`Rureal.Runtime.ManifestDependencies` 与 `Runtime.DuplicateModuleLoad` 通过。 |
| 构建/平台 | 增量 Glue：头文件时间戳、旧文件清理、引擎 Glue 迁移 | `M5-02` | **部分支持。** 快照按内容哈希增量、原子发布、删除/重命名清理（`M5-02`）；以头文件时间戳驱动的 Glue 迁移不适用。 |
| 构建/平台 | UHT 并行会话锁 | `M5-02` | **部分支持（进程内串行，跨进程未验证）。** `ReflectionExporter.Export` 用进程内静态锁串行化共享输出写入，未覆盖多个 UHT 进程并发；本次未运行。 |
| 类型/命名 | A/U/I/F/E 前缀 | `M3-02` | **支持。** 保留反射路径/名字，Rust 侧做确定性名称分配（`M3-02`）。 |
| 类型/命名 | `b`/`In` 前缀、关键字、数字开头、冲突、接口函数、`K2_`/`BP_`、`_Implementation`、`_DEPRECATED` | `M3-02` | **支持。** `M3-02` 命名回归覆盖后缀碰撞、内置方法遮蔽与大小写差异。 |
| 类型/命名 | 命名空间支持开/关；全局包名冲突 | `M3-01` | **支持。** `M3-01` 拒绝跨分片重复类型路径并报告两处来源。 |
| 类型/命名 | `ScriptName`/`ScriptMethod`/`DisplayName` 元数据 | `M3-02` | **支持。** `M3-01`/`M3-02` 保留元数据并参与名称分配。 |
| 类型/命名 | 抽象类只能用 `ClassFlags.Abstract` | `M3-03` | **部分支持（按反射 flags）。** 宿主按实际 `FProperty`/类 flags 分派；无独立 UnrealSharp 形状对照夹具。 |
| 类型/命名 | UEnum 必须 byte | `M3-04` | **支持且更宽。** 保留实际底层类型与未知值 newtype；`FByteProperty` 顶层枚举导出为 `u8`（`Rureal.ScriptTypes`、`Interop.NumericEnumWrite`）。 |
| 类型/命名 | UProperty 在类中必须是属性 | `M4-01` | **支持。** 宿主描述符预检拒绝不属于属性槽的声明（`Rureal.DescriptorRejections`）。 |
| 类型/命名 | UInterface 属性/参数必须是 `[UInterface]` | `M4-03` | **支持。** 宿主校验接口路径（`Rureal.InteropInterfaceDispatch`、`Interop.DynamicInterfaceCall`）。 |
| 类型/命名 | 静态 UFunction lambda 禁止 | `M4-01` | **排除（Rust 无托管 lambda）。** `#[ufunction]` 只接受具名函数/方法。 |
| 类型/命名 | DefaultComponent 必须是 UActorComponent 且有 setter | `M4-04` | **支持。** 默认组件与组件覆盖由描述符生成（`Rureal.ComponentOverrides`）。 |
| 类型/命名 | 原生交错签名禁止 bool/char | `M2-05` | **部分支持。** 相邻 `bool` 位域已支持（`Rureal.InteropBitfields`）；其它交错布局按签名隔离。 |
| 属性/结构体/容器 | Bool 位域 | `M1-02` | **支持。** `Rureal.InteropBitfields` 只写目标位。 |
| 属性/结构体/容器 | Enum underlying type | `M3-04` | **支持。** `Rureal.ScriptTypes`、`Interop.NumericEnumWrite`。 |
| 属性/结构体/容器 | Blittable / 原生可拷贝 / 手写结构体 | `M2-05` | **部分支持。** 只对已证 `repr(C)` 镜像做字节复制；其余走逐字段 codec 或原生持有（`Interop.StructFields`）。 |
| 属性/结构体/容器 | 过对齐类型只能按指针 | `M2-03` | **待实现。** 过对齐/隐藏布局当前按 `struct-layout` 隔离，不提供指针式访问。 |
| 属性/结构体/容器 | `TObjectPtr` / `UObjectWrapper` | `M1-01` | **支持。** 强/类/弱/软/惰性引用分型（`Rureal.InteropObjectIdentity`、`Interop.LoadedRequiredTypedBind.*`）。 |
| 属性/结构体/容器 | Soft/Weak/SubclassOf/Interface/FieldPath | `M3-03` | **支持。** `InteropObjectLifetime`、`OwnedReferenceSlot`、`field_path` 生成路径。 |
| 属性/结构体/容器 | Array 参数按引用传递 | `M2-06` | **支持。** 参数帧方向标志 + 调用方存储复制（`InteropParameterDirections`）。 |
| 属性/结构体/容器 | Map key 必须可哈希 | `M3-05` | **部分支持。** 支持受支持的整数键；浮点键按签名隔离（`M3-01` 原因码）。 |
| 属性/结构体/容器 | Optional 仅 UE 5.6+ | `M3-05` | **支持（5.8 基线）。** `InteropOptionalRoundtrip`、`ParamOptional*Checked`；嵌套 `Optional` 容器帧仍拒绝。 |
| 属性/结构体/容器 | 容器只读/拷贝/可观察 | `M3-05` | **部分支持。** 只读与拷贝路径已覆盖；「可观察」（容器变更通知）无专用证据，待实现。 |
| 属性/结构体/容器 | 字符串空值/UTF-16/终止符/UTF8 | `M2-05` | **支持。** `InteropProcessEventTextRoundtrip`、`OwnedStringCallFrame`；`FText` 保留命名空间/键/源串。 |
| 属性/结构体/容器 | 结构体默认值、构造器、运算符、析构 | `M2-05` | **部分支持。** 默认值与逐字段同步支持；非平凡构造/析构与隐藏布局不镜像。 |
| 属性/结构体/容器 | 自定义 getter/setter 属性 → `TCSGetterSetterProperty` | `M4-01` | **支持。** 宿主校验同类已注册函数与签名（`Rureal.Interop.PropertyAccess`、`M4-01`）。 |
| 函数/委托/复制 | 普通/静态/网络/BlueprintEvent/Native | `M3-06` | **部分支持。** 普通、静态/CDO、`ProcessEvent` 事件与原生 RPC 已覆盖；七个具体 TypedThunk 适配入口、通配/自定义 thunk 拒绝、默认值便捷入口与 callspace 一致性均有源码回归，其中 `generated_typed_thunk` 与 `generated_thunk_wildcard_boundary` 为 Rust 侧回归通过（cargo `7 passed, 1 ignored`）；`Rureal.Interop.TypedThunk.ArrayFrame`、`Rureal.Interop.TypedThunk.Containers` 与 `Rureal.Interop.RpcCallspaceExclusions` 已在 2026-12-14 175 项审计通过；非原生 RPC 返回/出参按 `rpc-non-native`、`rpc-sync-*` 明确排除。 |
| 函数/委托/复制 | Out/Ref/返回值/默认值 | `M3-06` | **支持。** `InteropParameterDirections`、`K2StructRefOutReturn`、默认值便捷入口（`M3-06`）。 |
| 函数/委托/复制 | 自定义结构体参数特化 | `M3-07` | **支持。** `M3-07` 真实 UHT 语料驱动 IR/生成/编译。 |
| 函数/委托/复制 | 单播/多播/稀疏委托 | `M4-03` | **支持。** `Interop.NativeDelegateBindings.{Singlecast,InlineMulticast,SparseMulticast}` 通过。 |
| 函数/委托/复制 | 委托目标必须是 UObject | `M4-03` | **支持。** `Interop.DelegateBindingSignature` 拒绝非 UObject/未知/空目标。 |
| 函数/委托/复制 | BlueprintAssignable/RepNotify/LifetimeCondition | `M4-05` | **支持。** BlueprintAssignable 与 RepNotify 已验收（三进程 `Delivery`）；`Rureal.Replication.LifetimeConditions` 覆盖条件映射与多实例动态条件，已在 2026-12-14 175 项审计通过；三进程 `Conditions` 与 `Loss` 已通过。 |
| 函数/委托/复制 | 非 Actor UObject 复制（`UCSReplicatedObject`） | `M4-05` | **支持。** `ComponentSubobjects` 三进程场景已通过；`Rureal.Replication.SubobjectLifecycle` 覆盖直接/组件/嵌套 Outer、登记注销、tear-off 与远端销毁，`Rureal.Replication.SubobjectProperties` 覆盖属性同步，均已在 2026-12-14 175 项审计通过。 |
| 函数/委托/复制 | 网络 callspace / remote function | `M4-05` | **支持。** 原生 RPC 的 callspace 与双端接收已验收（`Delivery`/`Validation`）；脚本 `rpc_<method>` 发送器、`Rureal.Replication.RpcDeclaration` 与三进程 `DeclaredRpc` 均已通过；非原生 RPC 返回/出参按设计排除。 |
| 对象/生命周期 | CDO 延迟创建 | `M4-04` | **支持。** 脚本类在引擎初始化后编译挂接，CDO/默认值路径由 `M4-04` 覆盖。 |
| 对象/生命周期 | 骨架类 / 生成类 / PIE 复制 | `M4-04` | **支持。** `Rureal.Runtime.SCS.GeneratedInstanceReinstance`、`Async.RustDerivedSecondPIEIsolation`。 |
| 对象/生命周期 | Blueprint 子类 / 重新实例化 | `M4-04` | **支持。** `SCS.GeneratedInstanceReinstance` 实际执行。 |
| 对象/生命周期 | 接口包装 | `M4-03` | **支持。** `InteropInterfaceDispatch`、`DynamicInterfaceCall`、`NativeInterfaceInvocation`。 |
| 对象/生命周期 | UObject 删除监听 / UniqueID 复用 | `M1-01` | **支持。** `Rureal.InteropObjectLifetime` 校验序列号/失效引用。 |
| 对象/生命周期 | ALC 卸载 / 调试器持有引用 | `M1-06` | **排除（无 ALC）。** 等价模块卸载由 `Rureal.UnloadSafety`、`Runtime.ShutdownRegistration` 覆盖。 |
| 对象/生命周期 | 世界上下文栈 | `M4-06` | **支持。** `Runtime.MultiPIEWorldIsolation`、`WorldAsyncLoadCleanupIsolation`。 |
| 对象/生命周期 | 子系统激活/反激活 | `M4-06` | **支持。** `SubsystemLifecycleActivation` 与 `EditorSubsystemActivation` 已在 144 项审计中通过；`Rureal.Runtime.PIESubsystemActivation` 使用 PIE 类型 World 与独立 WorldContext，已在 2026-12-14 175 项审计通过。专用进程 `rureal.TestPIE` 进一步实际启动 Standalone PIE，日志与 evidence 确认 World/GameInstance/LocalPlayer 的 initialize/begin/deinitialize 次序、`instances=1 beginPlay=1 tick=148`、计时器释放与 `PIE smoke: PASSED.`（`Saved/Logs/RurealPIESmoke20261214-final2.log`）。 |
| 对象/生命周期 | DLL 完整卸载后重新加载/再次注册 | `M4-06` | **支持。** 隔离 `Rureal.Isolated.ScriptModuleUnload.Reload` 在 `RO-de26b8fc13244f469cdb84657d202745` 通过：卸载后类/绑定/清单清除且 Windows Loader 确认 DLL 消失，重新初始化后模块 entry `1 -> 2`、反射世代 `6 -> 7`、类就地重建、`Ping` 绑定再次经真实 `ProcessEvent` 返回 42，第二次 shutdown 后 DLL 再次消失；`result.json` 为 `Passed`、`dllReloadEvidence: WindowsLoaderReload`。 |
| 对象/生命周期 | DeveloperSettings 注册 | `M4-06` | **部分支持。** `ReflectableExtensionMatrix` 已在 144 项审计中通过；`Rureal.Runtime.DeveloperSettingsRegistrationAndIni` 覆盖真实设置页注册、重复/外来页保护、独立 ini 保存/回读与非配置字段隔离，已在 2026-12-14 175 项审计通过。 |
| 对象/生命周期 | CheatManager 扩展 | `M4-06` | **部分支持。** `ReflectableExtensionMatrix` 已在 144 项审计中通过，覆盖 CheatManager 反射表面；真实扩展注册与 Added/Removed/Exec 生命周期由 `Rureal.Runtime.CheatManagerExtensionLifecycle` 在 2026-12-14 175 项审计通过。 |
| 对象/生命周期 | GameplayTag 注册/卸载 | `M5-04` | **支持。** `ContentSnapshotGameplayTags` 与 `ContentSnapshotCatalogExport` 已通过；2026-12-14 独立夹具 `RurealCat07` 的四阶段 Cooked Game 探针均 PASS，`40`–`44` 负控全部命中，Cook 后 `is_registered()` 查询已覆盖。 |
| 默认组件/SCS | 根组件/多根/无根 | `M4-04` | **部分支持。** 打包回执只覆盖单根网格（`D:/Evidence/RurealG2-M4-04-Dev3`）；`Rureal.Runtime.SCS.RootMatrix` 覆盖空根、单回退根、多自由场景与双显式根拒绝，已在 2026-12-14 175 项审计通过；该结果是编辑器自动化，不是 Cook/Package 证据。 |
| 默认组件/SCS | 附件组件/插槽 | `M4-04` | **支持。** 打包探针验证本地弹簧臂 socket 挂接。 |
| 默认组件/SCS | 原生父组件 | `M4-04` | **支持。** 打包探针验证继承原生根挂接。 |
| 默认组件/SCS | 继承组件/模板组件 | `M4-04` | **支持。** `rureal.MigrateScsOverride` 重建继承覆盖（`rewritten=1 saved=1`）。 |
| 默认组件/SCS | 默认场景根替换 | `M4-04` | **部分支持。** `Rureal.Runtime.SCS.DefaultRootReplacement` 覆盖默认根提升、重挂接、结构重编译与替换，已在 2026-12-14 175 项审计通过；该结果是编辑器自动化，不是 Cook 证据。 |
| 默认组件/SCS | 组件类变化 | `M4-04` | **部分支持。** `Rureal.Runtime.SCS.InheritedClassChange` 覆盖父 SCS 模板类型变化后子覆盖重建，已在 2026-12-14 175 项审计通过；不代表自动迁移用户编辑。 |
| 热重载 | 项目自启动/上次完整重载后的首次修改必须完整重载 | `M1-06` | **部分支持（等价语义）。** Rureal 不做原地补丁，始终重建并排队至活实例销毁；不迁移旧库状态（§1）。完整卸载后的重新初始化与再次注册已由 `Rureal.Isolated.ScriptModuleUnload.Reload` 覆盖（`M4-06`）；正常热重载首次修改仍无独立回执。 |
| 热重载 | EnC 限制（构造函数/模块类/特性/泛型/隐藏成员等） | `M1-06` | **排除（无 EnC）。** 设计上不提供托管 EnC 式补丁。 |
| 热重载 | PIE/SIE 中只能原地补丁 | `M1-06` | **排除（设计约束）。** 存在活脚本实例时拒绝/排队重载，不原地补丁。 |
| 热重载 | 删除/新增文件 | `M1-06` | **支持。** `Rureal.Runtime.HotReloadFiles` 通过。 |
| 热重载 | RuntimeGlue 变更延迟 | `M1-06` | **排除（无 RuntimeGlue）。** Rureal 无托管 RuntimeGlue 概念。 |
| 热重载 | 编译失败/弹窗 | `M1-06` | **部分支持。** 编译失败会上报并阻止加载；无弹窗行为证据。 |
| 热重载 | 新类型检测/放置模式刷新 | `M4-04` | **部分支持。** 类注册与热重载后广播放置模式过滤变更；`Rureal.Runtime.EditorPlacementRefresh` 直接核对两个广播，已在 2026-12-14 175 项审计通过。 |
| 热重载 | 结构体刷新/蓝图动作刷新/Dependent Blueprint 重编译 | `M2-04` | **部分支持。** 成功重载后 `RefreshAll` 蓝图动作库、广播放置模式并重编译全部脚本蓝图子类（不再只处理脏类），其中 `Rureal.Runtime.EditorScriptTypeMenuRefresh` 与 `Rureal.Runtime.EditorScriptBlueprintRecompile` 已在 2026-12-14 175 项审计通过；仅使用脚本结构体、但没有脚本祖先的蓝图未做专门的结构体重实例化，仍无独立运行回执。 |
| 异步 | Task / Task<T> / ValueTask / ValueTask<T> / void | `M4-06` | **支持（等价语义）。** Rust Future/任务句柄提供等价行为，不要求模仿托管类型（`Rureal.AsyncActions`）。 |
| 异步 | CancellationToken 移除 | `M4-06` | **支持（等价语义）。** 取消唤醒回归与 `Async.CancellationReentry` 通过。 |
| 异步 | 静态/实例工厂 | `M4-06` | **支持。** `Rureal.AsyncActions` 覆盖静态与实例入口。 |
| 异步 | DefaultToSelf | `M4-06` | **部分支持。** `Source/RurealAsyncBlueprint/Private/RsAsyncDefaultToSelfTests.cpp` 的 `Rureal.Async.DefaultToSelf` 覆盖声明参数注入、显式覆盖上下文和未知参数诊断，已在 2026-12-14 175 项审计通过。 |
| 异步 | 异常/取消/失败/完成 | `M4-06` | **支持。** `Rureal.AsyncActions`、`Async.CancellationReentry`。 |
| 异步 | PIE 结束取消 | `M4-06` | **支持。** `Async.RustDerivedSecondPIEIsolation` 通过。 |
| 异步 | 卸载前等待活动任务 | `M1-06` | **支持。** `Rureal.UnloadSafety`、`Runtime.ShutdownRegistration`。 |
| 异步 | 世界上下文失效 | `M4-06` | **支持。** `Runtime.WorldAsyncLoadCleanupIsolation` 通过。 |

**归类说明：** 上表中「排除」均给出设计约束或「无托管运行时/无对应概念」的依据；「待实现（无证据）」不是排除，仍计入差集分母，必须补齐测试或实现后才能勾选对应路线图条目。仅 UnrealSharp 内部实现细节（ALC、EnC、.NET SDK、RuntimeGlue）不构成 Rureal 的行为缺口，但保留在表中以避免从分母静默移除。

## M6-06：统一验收的离线证据索引（待运行）

[入口](../Build/Scripts/Test-RurealReleaseReview.ps1)只读文件，不启动引擎、构建、清理或执行记录里的命令。第一表的「UE 能力」是代表路径键，第二表以「领域＋清单项」和原分析的核对清单逐字对齐（未勾选也计入）；清单 ID 为主要追踪入口，不是勾选结果。表格每行一项，不在单元格内使用竖线。新增对照项必须同时归类，不能用相同总数掩盖漏项或重复。**部分支持、待实现均保留为开放项**；没有目标证据的版本、平台、方向不是设计排除。排除要写明约束类别和理由，依据是否充分仍需人工核对。入口脚本与合成正反例已入库，但三轮真实证据仍需独立运行；本节不更新路线图验收状态。

以下仅为获得授权后的入口示例，PowerShell 7，工作目录为插件根。`InventoryOnly` 只列范围和差集；完整模式要求独立给定修订、引擎版本和本次收集目录。不从历史报告、文档或最近一次运行推断身份。

```powershell
$reader = './Build/Scripts/Test-RurealReleaseReview.ps1'
$scope = & $reader -InventoryOnly
& './Build/Scripts/Test-RurealReleaseReviewFixtures.ps1'  # 合成正反例，不是 UE 验收
& $reader -EvidenceDirectory $pipelineRoot -SourceRevision $revision -EngineBuild $engineBuild |
    ConvertTo-Json -Depth 16
```

完整模式直接读取 [M5-05 聚合流水线](../Build/Scripts/Win64ReleasePipelineEvidence.md) 的 schema v3 **原输出目录**，保留聚合报告、子报告、构建日志、冻结目录、归档、启动副本和回执。`-SourceRevision` 同流水线；`-EngineBuild` 是 `Build.version` 的 `Major.Minor.Patch-Changelist` 紧接 `BranchName`，不是 `.target` 的 `Version.BuildId`。后者与每一行各自的 `identity.ueBuildId` 对照，不要求不同目标的 BuildId 相同。

默认期望 `RurealTemplate` / `rureal_template`、Win64/x86_64、Editor + Game。其他组合由调用方独立指定 `-ProjectName`（不含 `.uproject`）、`-Module`、`-Platform`、`-Architecture`、`-TargetType`（Game、Client、Server 三选一），不可用报告反推期望值。每次只关联一组平台、架构和打包角色，文件名、triple、profile 和归档布局由[矩阵](../Build/Scripts/RurealReleaseTargetMatrix.ps1)及[投放工具](../Build/Scripts/RurealReleaseTargetDeployment.ps1)解析。`declaredStatus` 是历史声明，既不能替代本次结果，也不阻止单独关联新采集的目标；本次执行行必须为 `Passed`，不会因关联而更新认证。

### 三轮独立记录

仅将额外复核材料放到本次流水线建立的 `review/`，不覆盖其中的目标目录；根下另放 UTF-8 `release-review.json`。它只索引流水线没有的复核上下文，不再维护目标矩阵、差集副本或 ABI 版本表。根字段 `pipelineSha256` 是 `release-pipeline-evidence.json` 原字节摘要；`trace`、`behavior`、`delivery` 各是一个对象。三者都填唯一 `reviewId`、互不相同的 `command`、`sourceRevision`、`engineBuild`、`target`（所选项目的 Editor 名）、`configuration`（`Development`）、`editorManifestSha256`、数值 `exitCode: 0` 和人工 `status: Reviewed`。轮次引用 Editor；若另记 `platform`、`architecture`、`targetTriple`、`module`、`targetType` 或 `ueBuildId`，也必须匹配该 Editor。摘要均为小写 SHA-256 十六进制。不得在未执行、跳过、失败或仅看过文档时填 `Reviewed`。具体组装见[合成夹具源码](../Build/Scripts/Test-RurealReleaseReviewFixtures.ps1)；临时目录里的模拟文件不能充当实测回执。

1. **声明到编组**：`trace.rows` 对 `$scope.candidates` 每个键恰好一行。填 `candidate`、`status: Reviewed`、`origin`（`UHT` 或 `Macro`，整批两者都要有）、`member`（完整 `/Script/包.类型.成员 种类及含方向的签名`）、`declaration`、`generated`、`marshal`。后三者格式为 `相对文件#区分大小写的原文片段`，分别相对 `review/declarations/`（实际 `.h` 或 `.rs`）、`review/generated/`（当次生成绑定或宏展开 `.rs`）、本插件根（`Source/` 中的 `.cpp` 或 `.h`）。用可辨识的声明、生成调用和宿主编组点，不把生成器本身或手写适配器当产物；同一声明或同一个生成锚点在整批内只允许出现一次。记录实际生成/编译命令。索引返回原件摘要，不自动证明片段语义、所有签名或所有方向。
2. **UE 失败反查**：`behavior.command` 记录独立 Editor Automation 调用，在 `review/behavior.log` 保留整份日志，`behavior.logSha256` 固定其字节。只运行 `$scope.requiredBehavior`，严格按完整 Path 核对每项一次开始、一次 `Success`、一次匹配总数的队列结束，以及此前加载的 Editor 版本化 DLL。成功指负向断言成立，不是把失败的测试算过。沿返回的用例文件、对照、错误和恢复断言反查：真实 K2 NUL 拒绝后结构值保留、out/返回不发布且后续节点执行；生成 `ProcessEvent` 容器晚失败保留调用方 ref/out/返回；模块 entry 失败撤销本批登记而保留先前提交。UE 可能消费预期错误，必须看测试里的原因码和结果断言，不从日志关键词推断回滚，不承诺撤销用户副作用。
3. **全清理交付**：另起 Editor 进程只执行 `$scope.requiredAbi`，`delivery.command`、`delivery.logSha256` 对应 `review/abi.log`，不复用行为日志；关联共享 ABI/描述符定义、真实键查找与错误头拒绝。核对四个清理根、UBT 结果和投放、Development/Shipping 两份 Cook/Package 与冷启动链。Editor Shipping 只接受无执行证据的 `Unsupported`。内容探针仅适用 Game，未请求时保留 `NotRun`；请求时两个配置各自关联不同运行 ID 和回执。

M5-05 的 UBT 子脚本在下一次构建前自动写入 `review/<TargetType>-<Configuration>/`。`targets[].deployment` 和 `buildMatrix[].provenance.deployment` 的原件路径指向项目，`capture.directory` 才指向冻结目录；复核从后者对应的固定位置读收据、投放清单、版本化库、`<profile>/` 的独立 Cargo 库及 `Reflection/` 分片，不从当前项目重新取件。对照 [xtask](../Rust/xtask/src/artifact.rs) 的目标、配置和 triple 路径以及各级摘要。`capture.publishedIdentity` 记录是否附带 `RurealSchema.json`；只核对实际发布的字段，`snapshotIdentity` 缺失或不完整时，分片哈希不能补证导出身份。Cook 的 `buildDeployment` 是打包前重读的投放，不要求 `capture`。启动子报告以绝对路径指向 Cook 报告，聚合行按流水线目录相对引用；两个子报告都引用同一 Cook 归档，各自的可执行文件、清单与库路径则相对各自子目录。旧报告缺少冻结记录需重新采集。

`delivery.checks` 另有以下五条记录，每种 `kind` 恰好一次，各填 `command`、`exitCode: 0`、`status`、`evidence`（相对 `review/` 的 `文件#完整原文行`）、`sha256`。实测范围和删除对象由审阅者对照 PR 逐项确认，不把单个删除行当作全库旧路径消失。

- `clean` / `Empty`：补记构建前 `Saved/Cooked`、`Saved/StagedBuilds`、`Rust/target`、`Plugins/Rureal/Rust/target`，每行项目相对目录、Tab、实测顶层项数 `0`；不存在按空计，不可读要阻断。M5-05 已观察项目和插件的 `Intermediate`、`Binaries`，不重复填。并不证明引擎、共享 DDC 或外部自定义缓存为空。
- `worktree` / `ExpectedOnly`：插件工作树 `status --porcelain=v1 --branch --no-renames --untracked-files=all` 原文（关闭路径转义），引用 `## ` 分支行。`expectedPaths` 为预先批准的相对源码、夹具和文档路径数组，干净树填 `[]`；预期路径仍受 M6-05 的生成物/证据路径规则约束，不支持冲突、引号转义路径。还要人工对照项目夹具仓库和提交范围。
- `legacy`、`switches` / `Removed`：分别引用 Git `.diff` 中实际删掉的旧路径、临时开关原行（含 `-`）；保留完整差异供逐项反查。仍保留过渡入口时记录期限和替代入口但不得标记已移除。
- `versions` / `Reviewed`：引用同一修订 [M6-05](../Build/Scripts/Test-RurealReleaseContract.ps1) 成功输出的唯一 `Release declarations:` 整行。按 [Get-ReleaseVersions](../Build/Scripts/RurealReleaseContract.ps1) 返回的有序声明匹配，不另设版本常量或固定绑定数；不从此摘要推断目标通过，也不代跑 Git 索引检查。

材料不完整、状态不符或目标不匹配会抛错，不产出完整索引。`EvidenceLinked` 只表示关联成立，`alignmentStatus: Open` 仍有未闭合差集；不认证输入来源或审阅者独立性，不代替逐项语义审查、其它真实 UE 场景、同目标 UnrealSharp 行为对照、性能预算或 G1/G2/G3 放行。本节不更新路线图验收状态。

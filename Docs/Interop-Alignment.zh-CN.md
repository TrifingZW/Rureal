# 互操作对齐快照（M0-04）

本快照记录代表夹具的候选、策略与证据，不冒充全引擎逐调用证明。目标身份见
[Baseline.zh-CN.md](Baseline.zh-CN.md)。

| UE 能力 | 候选夹具 | 策略 | 导出 / IR | 发射 | 编译 | 行为验证 |
| --- | --- | --- | --- | --- | --- | --- |
| 标量参数/返回 | `EchoWide`、`EchoUnsigned`、`EchoU32` | 反射参数帧 + 精确载荷 | 函数描述符 / schema v2 | `CallBuffer` / 生成的 `write_*` | `cargo test`、`cargo check` | `Rureal.InteropWideIntegers`、`Rureal.InteropUnsigned32` |
| 容器参数 | `SumWide`、`MapRoundtrip`、`ColorArray` | 数组/映射/集合逐元素 codec | `TypeTree` | `param_array_bits` / `param_map_*` | 同上 | 同上 + 方向测试 |
| 对象身份 | `EchoObject`、`EchoWeak`、`EchoLazy`、`IdAlive` | 宿主按实际 `FProperty` 做 id 转换 | `SCRIPT_TYPE_OBJECT` / `WEAK` / `LAZY` | typed property | 同上 | `Rureal.InteropObjectIdentity`、`Rureal.InteropObjectLifetime` |
| ref / const ref / 纯 out | `TranslatePoint`、`SumPoint`、`BumpU32`、`WriteOutU32`/`WriteOutI32` | 方向标志 + 调用方存储复制；`#[out]` 只发布输出 | `Out/Reference/Const` | 参数帧写回 | 同上 | `Rureal.InteropParameterDirections`、`Rureal.InteropUnsigned32`、`Rureal.K2Graph` |
| 结构体值 | `FTestRustPoint`、`FTestRustWide` | 已证 `repr(C)` 镜像；字段同步走精确 bits | `ustruct` 字段偏移 | 字节镜像 + `StructSync` | 同上 | `Rureal.InteropStructFields` |
| 枚举 | `ETestRustColor` | 底层 `i32` + 元数据 | `uenum` | typed enum | 同上 | `Rureal.ScriptTypes` |
| DataTable 行 | `ReadPointRow` | 行结构路径完全匹配后逐字节复制 | struct path | `row<T>` | 同上 | `Rureal.DataTableRow` |
| 默认组件 / 组件覆盖 | `ATestRustActor.Mesh`、`ATestRustComponentOverride` | 描述符 + Blueprint 组件重写 | 组件描述符 | 宿主组件创建 | 同上 | `Rureal.InteropWideIntegers` / `ComponentOverrides` |
| 异步动作 / 委托属性 | `UTestRustAsyncCounter` | 异步基类 + 多播委托签名 | `udelegate` + class delegates | K2 节点识别 | 同上 | `Rureal.AsyncActions` |
| 委托 | 单播/多播/稀疏属性 | UHT `delegateSignature` + 方向校验 | schema v2 委托类型与签名 | bind/unbind/contains/execute/broadcast | `cargo test`、`cargo check` | `Rureal.Interop.DelegateBindingSignature`、`Rureal.Interop.DelegateRemoval`；稀疏经 `FSparseDelegateStorage`；单播返回值/纯出参/标量字符串 InOut/对象类接口参数经 `delegate::execute_indexed`，非嵌套数组、Map、Set 与生成委托容器已由 `RurealUnifiedValidation.log` 的 `Interop.GeneratedMapDelegate`、`Interop.GeneratedArraySetDelegate`、`Interop.GeneratedDelegateContainerAdmission`、`Interop.DelegateContainerFrame` 实际执行覆盖；嵌套容器仍拒绝 |
| 属性与接口 | 生成类属性、只读访问器、接口包装 | `FProperty` flags、getter/setter 与 `Bases` 接口路径 | schema v2 属性/接口数组 | 类型化 getter/setter、接口视图、继承 `Deref` | `cargo check` | 只读与命名访问器拒绝由生成器覆盖 |
| `FText` 身份 | 本地化文本属性/参数 | 命名空间、键、源字符串与显示文本编码 | v2 `text` 种类 | 带标记的 UTF-8 载荷 | `cargo test`、`cargo check` | `FText` 往返回归；容器共用编码，持有式帧仍拒绝 |
| 特殊调用入口 | Blueprint/原生事件 | 事件标志 + `ProcessEvent` | v2 `blueprint_event` | `CallBuffer::invoke_event` | `cargo test`、`cargo check` | 事件返回槽与 RPC 仍隔离 |
| 宽整数容器/返回 | 生成绑定 | 逐函数隔离；容器返回按元素写入 | schema v2 | 不支持的签名带原因码跳过 | `cargo check` | `Rureal.InteropArrayReturn`、`Rureal.InteropContainerReturn` |
| 位域 / 隐藏布局结构 | `FHitResult` 相邻 bool 位域 | 只写目标位；隐藏布局仍明确排除 | 反射 `FProperty` | 位掩码写入 | `cargo check` | `Rureal.InteropBitfields` |
| 网络 RPC | 原生网络函数 | 原生标志 + callspace + `ProcessEvent` | 标志与 callspace 保留 | `CallBuffer::invoke_rpc` | `cargo test`、`cargo check` | 原生 RPC 的双端接收、owner-only RepNotify、校验拒绝与非所有者排除已由三进程 `Delivery`/`Validation` 覆盖；非原生 RPC 返回/出参与双端接收证据仍未覆盖 |
| K2 图执行 | `Rureal.K2Graph` 函数图与自定义事件图 | 真实 K2 bytecode → Rust thunk → 下一节点 | 函数描述符 | BP 帧 + `EX_EndFunctionParms` | `cargo check`、UE 自动化 | `Rureal.K2Graph` |

## 与 UnrealSharp 的差集去向

本表按 [UnrealSharp 组成分析](UnrealSharp-Component-Analysis.zh-CN.md) 的「边界情况全集」逐项给出 Rureal 的去向，不以代表夹具代替全量覆盖。**「支持」仅指 Win64 / UE 5.8 上已有测试或回执证据的路径**；「待实现」表示当前无可用路径或无目标证据；「排除」必须附设计约束或 UE 不公开接口的依据。平台结论见 [Baseline.zh-CN.md](Baseline.zh-CN.md)，最新验收记录见 [路线图 §4](Rureal-Interop-Codegen-Roadmap.zh-CN.md)。

补充：属性访问器、枚举/flags、类型化引用、委托与容器由 codegen 从 schema v2 快照发射，当前要求独立 `irVersion` 标记（见 [ABI 契约](Abi-Contract.zh-CN.md)），未支持的组合按原因码隔离；`u32` 拥有独立 `SCRIPT_TYPE_UINT32`，覆盖属性、参数、ref 与纯 out，但 Blueprint 引脚仍只支持 int32/int64，K2 方向链使用 i32。

| 领域 | UnrealSharp 清单项 | Rureal 去向与证据 |
| --- | --- | --- |
| 构建/平台 | Editor / Game / Client / Server / UncookedOnly | **部分支持。** Win64 Editor/Development、Game/Development、Game/Shipping 已认证；Client、Server、UncookedOnly 为 `NotRun`（`D:/Evidence/RurealM505Final3/release-pipeline-evidence.json`）。 |
| 构建/平台 | UE 5.6 / 5.7 / 5.8 条件编译 | **排除（范围外）。** 仅 UE 5.8 认证；其它版本需重新导出/生成/验证，当前 `NotRun`。 |
| 构建/平台 | `ForceAsEngineGlue` / `SkipGlueGeneration` / `ExtendModule` / `AdditionalExtensionFolder` | **排除（UnrealSharp 专有）。** Rureal 由 UHT 导出器 + `cargo xtask stage` 决定生成与投放，无同名开关。 |
| 构建/平台 | 源码版 vs 安装版（`UnrealSharpBuild.flag`） | **排除（设计约束）。** 不修改引擎安装；插件随项目源码构建（§1）。 |
| 构建/平台 | 自包含 vs 共享 .NET；`DOTNET_ROOT`/PATH/bundled/Linux well-known/shim | **排除（无托管运行时）。** Rureal 使用原生 Rust 动态库，不存在 .NET 宿主解析。 |
| 构建/平台 | Win64 / Mac / Linux / LinuxArm64；X64 / Arm64 | **部分支持。** Win64/X64 已认证；Mac、Linux、LinuxArm64、Arm64 `NotRun`。 |
| 构建/平台 | `global.json`、SDK 版本、`net10.0` / `netstandard2.0` | **排除（无 .NET）。** 版本耦合由 Rust toolchain、ABI/IR 版本线承担（[Baseline](Baseline.zh-CN.md)）。 |
| 构建/平台 | 输出目录、`UseDefaultOutputPath`、launchSettings | **排除（.NET 专有）。** Rureal 投放目录固定为 `Binaries/Rust/<Platform>`，清单按 `<Configuration>.<TargetType>` 命名。 |
| 构建/平台 | 循环程序集依赖、缺失程序集、加载顺序 | **支持。** Rust crate 依赖 + `RurealLoadOrder.json`；`Rureal.Runtime.ManifestDependencies` 与 `Runtime.DuplicateModuleLoad` 通过。 |
| 构建/平台 | 增量 Glue：头文件时间戳、旧文件清理、引擎 Glue 迁移 | **部分支持。** 快照按内容哈希增量、原子发布、删除/重命名清理（`M5-02`）；以头文件时间戳驱动的 Glue 迁移不适用。 |
| 构建/平台 | UHT 并行会话锁 | **待实现（无证据）。** 当前无并行 UHT 会话锁的测试或实现说明。 |
| 类型/命名 | A/U/I/F/E 前缀 | **支持。** 保留反射路径/名字，Rust 侧做确定性名称分配（`M3-02`）。 |
| 类型/命名 | `b`/`In` 前缀、关键字、数字开头、冲突、接口函数、`K2_`/`BP_`、`_Implementation`、`_DEPRECATED` | **支持。** `M3-02` 命名回归覆盖后缀碰撞、内置方法遮蔽与大小写差异。 |
| 类型/命名 | 命名空间开/关；全局包名冲突 | **支持。** `M3-01` 拒绝跨分片重复类型路径并报告两处来源。 |
| 类型/命名 | `ScriptName`/`ScriptMethod`/`DisplayName` 元数据 | **支持。** `M3-01`/`M3-02` 保留元数据并参与名称分配。 |
| 类型/命名 | 抽象类只能用 `ClassFlags.Abstract` | **支持（按反射 flags）。** 宿主按实际 `FProperty`/类 flags 分派；无独立 UnrealSharp 形状对照夹具。 |
| 类型/命名 | UEnum 必须 byte | **支持且更宽。** 保留实际底层类型与未知值 newtype；`FByteProperty` 顶层枚举导出为 `u8`（`Rureal.ScriptTypes`、`Interop.NumericEnumWrite`）。 |
| 类型/命名 | UProperty 在类中必须是属性 | **支持。** 宿主描述符预检拒绝不属于属性槽的声明（`Rureal.DescriptorRejections`）。 |
| 类型/命名 | UInterface 属性/参数必须是 `[UInterface]` | **支持。** 宿主校验接口路径（`Rureal.InteropInterfaceDispatch`、`Interop.DynamicInterfaceCall`）。 |
| 类型/命名 | 静态 UFunction lambda 禁止 | **排除（Rust 无托管 lambda）。** `#[ufunction]` 只接受具名函数/方法。 |
| 类型/命名 | DefaultComponent 必须是 UActorComponent 且有 setter | **支持。** 默认组件与组件覆盖由描述符生成（`Rureal.ComponentOverrides`）。 |
| 类型/命名 | 原生交错签名禁止 bool/char | **部分支持。** 相邻 `bool` 位域已支持（`Rureal.InteropBitfields`）；其它交错布局按签名隔离。 |
| 属性/结构体/容器 | Bool 位域 | **支持。** `Rureal.InteropBitfields` 只写目标位。 |
| 属性/结构体/容器 | Enum underlying type | **支持。** `Rureal.ScriptTypes`、`Interop.NumericEnumWrite`。 |
| 属性/结构体/容器 | Blittable / 原生可拷贝 / 手写结构体 | **部分支持。** 只对已证 `repr(C)` 镜像做字节复制；其余走逐字段 codec 或原生持有（`Interop.StructFields`）。 |
| 属性/结构体/容器 | 过对齐类型只能按指针 | **待实现。** 过对齐/隐藏布局当前按 `struct-layout` 隔离，不提供指针式访问。 |
| 属性/结构体/容器 | `TObjectPtr` / `UObjectWrapper` | **支持。** 强/类/弱/软/惰性引用分型（`Rureal.InteropObjectIdentity`、`Interop.LoadedRequiredTypedBind.*`）。 |
| 属性/结构体/容器 | Soft/Weak/SubclassOf/Interface/FieldPath | **支持。** `InteropObjectLifetime`、`OwnedReferenceSlot`、`field_path` 生成路径。 |
| 属性/结构体/容器 | Array 参数按引用传递 | **支持。** 参数帧方向标志 + 调用方存储复制（`InteropParameterDirections`）。 |
| 属性/结构体/容器 | Map key 必须可哈希 | **部分支持。** 支持受支持的整数键；浮点键按签名隔离（`M3-01` 原因码）。 |
| 属性/结构体/容器 | Optional 仅 UE 5.6+ | **支持（5.8 基线）。** `InteropOptionalRoundtrip`、`ParamOptional*Checked`；嵌套 `Optional` 容器帧仍拒绝。 |
| 属性/结构体/容器 | 容器只读/拷贝/可观察 | **部分支持。** 只读与拷贝路径已覆盖；「可观察」（容器变更通知）无专用证据，待实现。 |
| 属性/结构体/容器 | 字符串空值/UTF-16/终止符/UTF8 | **支持。** `InteropProcessEventTextRoundtrip`、`OwnedStringCallFrame`；`FText` 保留命名空间/键/源串。 |
| 属性/结构体/容器 | 结构体默认值、构造器、运算符、析构 | **部分支持。** 默认值与逐字段同步支持；非平凡构造/析构与隐藏布局不镜像。 |
| 属性/结构体/容器 | 自定义 getter/setter 属性 | **支持。** 宿主校验同类已注册函数与签名（`Rureal.Interop.PropertyAccess`、`M4-01`）。 |
| 函数/委托/复制 | 普通/静态/网络/BlueprintEvent/Native | **部分支持。** 普通、静态、`ProcessEvent` 事件与原生 RPC 已覆盖（`GeneratedNativeEventOverride`、`invoke_rpc`）；CustomThunk、通配签名、非原生 RPC 返回/出参待实现（`M3-06`）。 |
| 函数/委托/复制 | Out/Ref/返回值/默认值 | **支持。** `InteropParameterDirections`、`K2StructRefOutReturn`、默认值便捷入口（`M3-06`）。 |
| 函数/委托/复制 | 自定义结构体参数特化 | **支持。** `M3-07` 真实 UHT 语料驱动 IR/生成/编译。 |
| 函数/委托/复制 | 单播/多播/稀疏委托 | **支持。** `Interop.NativeDelegateBindings.{Singlecast,InlineMulticast,SparseMulticast}` 通过。 |
| 函数/委托/复制 | 委托目标必须是 UObject | **支持。** `Interop.DelegateBindingSignature` 拒绝非 UObject/未知/空目标。 |
| 函数/委托/复制 | BlueprintAssignable/RepNotify/LifetimeCondition | **部分支持。** BlueprintAssignable 与 RepNotify 已验收（三进程 `Delivery`）；LifetimeCondition 无单列证据。 |
| 函数/委托/复制 | 非 Actor UObject 复制（`UCSReplicatedObject`） | **部分支持。** `M4-05` 的 `ComponentSubobjects` 三进程场景已通过（`eab5ffe456ce45d3af5efb81b48b6e5b`）；仍需销毁/tear-off 与嵌套 outer 覆盖。 |
| 函数/委托/复制 | 网络 callspace / remote function | **部分支持。** 原生 RPC 的 callspace 与双端接收已验收（`Delivery`/`Validation`）；非原生 RPC 返回/出参待实现。 |
| 对象/生命周期 | CDO 延迟创建 | **支持。** 脚本类在引擎初始化后编译挂接，CDO/默认值路径由 `M4-04` 覆盖。 |
| 对象/生命周期 | 骨架类 / 生成类 / PIE 复制 | **支持。** `Rureal.Runtime.SCS.GeneratedInstanceReinstance`、`Async.RustDerivedSecondPIEIsolation`。 |
| 对象/生命周期 | Blueprint 子类 / 重新实例化 | **支持。** `SCS.GeneratedInstanceReinstance` 实际执行。 |
| 对象/生命周期 | 接口包装 | **支持。** `InteropInterfaceDispatch`、`DynamicInterfaceCall`、`NativeInterfaceInvocation`。 |
| 对象/生命周期 | UObject 删除监听 / UniqueID 复用 | **支持。** `Rureal.InteropObjectLifetime` 校验序列号/失效引用。 |
| 对象/生命周期 | ALC 卸载 / 调试器持有引用 | **排除（无 ALC）。** 等价模块卸载由 `Rureal.UnloadSafety`、`Runtime.ShutdownRegistration` 覆盖。 |
| 对象/生命周期 | 世界上下文栈 | **支持。** `Runtime.MultiPIEWorldIsolation`、`WorldAsyncLoadCleanupIsolation`。 |
| 对象/生命周期 | 子系统激活/反激活 | **部分支持。** `SubsystemLifecycleActivation` 与 `EditorSubsystemActivation` 已在 144 项审计中通过；真实 PIE 会话仍待验证。 |
| 对象/生命周期 | DeveloperSettings 注册 | **部分支持。** `ReflectableExtensionMatrix` 已在 144 项审计中通过，覆盖具体化/配置名/不自动注册设置页；ini 保存回读与设置页注册未验证。 |
| 对象/生命周期 | CheatManager 扩展 | **部分支持。** `ReflectableExtensionMatrix` 已在 144 项审计中通过，覆盖 CheatManager 反射表面；真实扩展注册未验证。 |
| 对象/生命周期 | GameplayTag 注册/卸载 | **部分支持。** `ContentSnapshotGameplayTags` 与 `ContentSnapshotCatalogExport` 已通过；`M5-04` 的 Cook 后 `is_registered()` 探针仍未运行。 |
| 默认组件/SCS | 根组件/多根/无根 | **部分支持。** 单根网格打包回执通过（`D:/Evidence/RurealG2-M4-04-Dev3`）；多根/无根待专用证据。 |
| 默认组件/SCS | 附件组件/插槽 | **支持。** 打包探针验证本地弹簧臂 socket 挂接。 |
| 默认组件/SCS | 原生父组件 | **支持。** 打包探针验证继承原生根挂接。 |
| 默认组件/SCS | 继承组件/模板组件 | **支持。** `rureal.MigrateScsOverride` 重建继承覆盖（`rewritten=1 saved=1`）。 |
| 默认组件/SCS | 默认场景根替换 | **待实现（无证据）。** `M4-04` 仍开放。 |
| 默认组件/SCS | 组件类变化 | **待实现（无证据）。** `M4-04` 仍开放。 |
| 热重载 | 项目自启动/上次完整重载后的首次修改必须完整重载 | **部分支持（等价语义）。** Rureal 不做原地补丁，始终重建并排队至活实例销毁；不迁移旧库状态（§1）。无独立的首次修改回执。 |
| 热重载 | EnC 限制（构造函数/模块类/特性/泛型/隐藏成员等） | **排除（无 EnC）。** 设计上不提供托管 EnC 式补丁。 |
| 热重载 | PIE/SIE 中只能原地补丁 | **排除（设计约束）。** 存在活脚本实例时拒绝/排队重载，不原地补丁。 |
| 热重载 | 删除/新增文件 | **支持。** `Rureal.Runtime.HotReloadFiles` 通过。 |
| 热重载 | RuntimeGlue 变更延迟 | **排除（无 RuntimeGlue）。** Rureal 无托管 RuntimeGlue 概念。 |
| 热重载 | 编译失败/弹窗 | **部分支持。** 编译失败会上报并阻止加载；无弹窗行为证据。 |
| 热重载 | 新类型检测/放置模式刷新 | **待实现（无证据）。** 当前无对应测试。 |
| 热重载 | 结构体刷新/蓝图动作刷新/Dependent Blueprint 重编译 | **待实现（无证据）。** 当前无对应测试。 |
| 异步 | Task / Task<T> / ValueTask / ValueTask<T> / void | **支持（等价语义）。** Rust Future/任务句柄提供等价行为，不要求模仿托管类型（`Rureal.AsyncActions`）。 |
| 异步 | CancellationToken 移除 | **支持（等价语义）。** 取消唤醒回归与 `Async.CancellationReentry` 通过。 |
| 异步 | 静态/实例工厂 | **支持。** `Rureal.AsyncActions` 覆盖静态与实例入口。 |
| 异步 | DefaultToSelf | **待实现（无证据）。** 当前无声明的 `DefaultToSelf` 参数注入测试。 |
| 异步 | 异常/取消/失败/完成 | **支持。** `Rureal.AsyncActions`、`Async.CancellationReentry`。 |
| 异步 | PIE 结束取消 | **支持。** `Async.RustDerivedSecondPIEIsolation` 通过。 |
| 异步 | 卸载前等待活动任务 | **支持。** `Rureal.UnloadSafety`、`Runtime.ShutdownRegistration`。 |
| 异步 | 世界上下文失效 | **支持。** `Runtime.WorldAsyncLoadCleanupIsolation` 通过。 |

**归类说明：** 上表中「排除」均给出设计约束或「无托管运行时/无对应概念」的依据；「待实现（无证据）」不是排除，仍计入差集分母，必须补齐测试或实现后才能勾选对应路线图条目。仅 UnrealSharp 内部实现细节（ALC、EnC、.NET SDK、RuntimeGlue）不构成 Rureal 的行为缺口，但保留在表中以避免从分母静默移除。

# Rureal 互操作层与代码生成：最高上限迭代方案

本文是可跟踪的实施清单，不是现状声明。依据 [Rureal README](../README.md)、[UnrealSharp 组成分析](UnrealSharp-Component-Analysis.zh-CN.md) 与源码审查快照（Rureal `1ed4120`、UnrealSharp `a7bdb8d1`）。UnrealSharp 定义 UE 能力基线；gdext 仅作为 Rust 所有权、借用和类型 API 的参考。

**当前状态：** 仅 Win64 / UE 5.8 已认证：Development Editor（2026-12-10 的 144 项自动化全部通过；2026-12-14 当前工作树统一复跑为 175 项全部通过）、Game Development 与 Game Shipping（Cook/Package/冷启动）均通过；Editor Shipping 因引擎不支持而 `Unsupported`。Mac、Linux、Arm64 已由项目范围决定为 `OutOfScope`，其它平台不在计划之内；Win64 Client/Server 由安装版 UE 5.8 以 `Unsupported` 记录；其它 UE 版本仍为 `NotRun`。不能从 Win64 结论外推。Win64 / UE 5.8 Development Editor 已通过 G1；G2 的硬门槛（打包 SCS、真实内容三阶段、Win64 clean pipeline）已完成，`M5-05` 也已按 Win64-only 范围收口，G3 未开始。2026-12-14 统一验收结果见 [§4](#统一验收2026-12-14win64--ue-58-development-editor)：Rust 548 通过 / 1 忽略，Editor 175/175 通过，独立网络场景 7/7 通过（含以一次性拒绝连接重写的 `Validation`），内容 catalog 独立夹具、真实 PIE smoke 与真实 DLL 卸载/重载交叉也通过；`M4-06` 与 `M5-05` 主项已收口。未勾选项不因源码存在而视为通过。剩余项、依赖与执行顺序见 [状态文档](Rureal-Roadmap-Status.zh-CN.md)。

## 1. 目标、约束与达标定义

**目标是：UE 反射能表达、UnrealSharp 在同一目标上提供、且不违反下列约束的行为，Rureal 均能通过可发现、类型正确、可维护的 Rust API 使用。** 追平的是行为，不是 C# API 形状、生成文件数或绑定函数数。达到行为基线后，再降低实际工作负载下的分配、拷贝、调用与构建成本。

- 不修改引擎安装，不接管任意非反射 C++ 虚表，不引入托管运行时；允许随插件构建的 UHT 导出器和使用 UE 支持接口的原生适配器。底层生成调用仍由运行中的 UE 校验反射身份与签名，不把 UE 私有布局或符号地址固化进 Rust。
- 游戏线程拥有 UE 访问权。普通 Rust 安全 API 不泄露可脱离对象、帧、模块或线程寿命的裸指针；对象强引用、弱引用、可失效 ID 和短期借用语义分开。原生句柄由创建它的模块或宿主释放。
- 复杂 UE 类型可以由原生拥有，或经逐字段转换；禁止未证明的字节镜像。`Copy`、总大小相同、一次 echo 成功都不是布局或类型证明。
- 不迁移旧 DLL 的活 Rust 状态，不追求 EnC 式原地补丁。热重载可以排队、拒绝或要求重启，但不得遗留可调用旧指针，也不得谎报成功。生成代码、目标反射快照和部署产物仍不入库；可入库的是源码、手写小夹具和测试断言。
- 基线比较分两层：能力矩阵按「属性读/写、入参、const ref、ref、纯 out、返回、委托、接口」分别计；原生 API 覆盖按同 UE 版本、启用模块、平台、目标和配置对齐。手写类型安全适配器可以满足其明确列出的行为，但不得计入自动生成覆盖。UnrealSharp 本身排除、UE 公开接口不提供、或与上述设计冲突的项可分类排除；必须附依据，不能把 Rureal 尚未实现的项从分母删掉。

| 放行门槛 | 所需证据 |
| --- | --- |
| G0：结果可重复 | 固定目标与基线快照；能从源码生成、编译并启动非空夹具；运行结果能区分「通过、失败、未执行」。 |
| G1：互操作可信 | M1、M2 的安全与正确性项完成；已发布的路径不丢值、不误报、不越过所有权。尚未支持的路径有可定位的拒绝；未知或部分失败不得发布成可调用接口。 |
| G2：达到基线 | M3 至 M5 完成。目标内能力矩阵没有未解释缺口；逐项比较可调用的 API 表面和实际行为，并保留生成、编译、UE 执行与打包证据。只对已验证的目标组合宣称达标。 |
| G3：达到当前设计上限 | G2 后，M6 的等价负载基准、性能预算与防回退措施通过。公开剩余瓶颈和保留通用路径的原因；不把一次基准视为绝对上限。 |

**实施顺序：** M0 → M1 → M2；M3 和 M4 可在 M2 冻结类型及调用契约后并行。M5 的目标快照和 CI 夹具可随 M0/M3 开工，完整交付须接上 M3/M4。最后用 M6 关闭性能与版本迁移。M1 的止血修复可带独立回归先合入，不等完整架构改造。每个条目只在实现、正例、必要反例和要求的目标证据齐全后勾选。

## 2. 可执行清单

### M0：建立真实夹具和基线（G0）

入口：[Rust CI](../.github/workflows/rust.yml)、[UE CI](../.github/workflows/ue.yml)、[现有 UE 自动化](../Source/RurealEditor/Private/Diagnostics/RsAutomationTests.cpp)。当前外置 CI 工程不能作为唯一前提。先将可跑的夹具作为源码纳入仓库，复用现有 template、脚本 smoke 和测试命令，不再新增互不相通的测试入口。

- [x] `M0-01` 冻结比较配置：记录两库提交、UE Build ID 与 UHT 版本、Win64/UE 5.8 首发参考目标、启用模块、Cargo features/target/profile、测试入口与产物标识。其它平台和版本独立列出「必测、待验证或不支持」，不得借用 Win64 结论。
- [x] `M0-02` 建一个可重建的最小 UE 宿主夹具，包含 C++ 反射类型、Rust 脚本模块及可编译的 K2 调用图。`UBT/UHT → Cargo → 投放 → 加载 → 测试` 任一步缺失均失败；至少断言一个已加载模块、实例、注册回调和实际完成的 UE 用例，零模块、零回调不能绿灯。
- [x] `M0-03` 以同一组值和可观察副作用验证三条调用链：生成的 Rust→原生、原生 `ProcessEvent`→Rust、真实 K2→Rust。覆盖有参/无参、静态/实例、纯 out/ref/const ref、独立返回槽和下一 K2 节点；测试计数在方法成功执行之后增加。
  - [x] `Rureal.K2Graph` 同时构建函数图与自定义事件图，验证入口→Ping→AddToCounter→AddToCounter、静态 Probe→AddToCounter、const ref→AddToCounter、纯 out→标记函数→AddToCounter，并断言 BP 子类继承默认组件与修改后的 CDO 默认值。
  - [x] 原生帧路径由 `Rureal.InteropParameterDirections`、`Rureal.InteropObjectIdentity`、`Rureal.InteropObjectLifetime`、`Rureal.InteropUnsigned32` 覆盖 ref/const ref/对象/弱引用/过期 id。Blueprint 的 ref 引脚为纯输入，写回语义由原生帧用例覆盖。
- [x] `M0-04` 建对齐快照：以完整 UE 路径、成员种类和签名标识候选，记录「候选 → 策略排除及原因 → 可导出 → IR → 发射 → 编译 → 行为验证」。对齐 UnrealSharp 实际导出/手写能力，并列个体差集；用代表夹具锁语义，不冒充全引擎逐个调用的证据。
- [x] `M0-05` 接入宿主无关 PR 检查与 UE runner。前者跑 Rust 单测、宏编译成功/失败、生成源码编译；后者跑新鲜 UHT、UE Automation/K2。把 PIE、双端网络、打包启动及性能分到可追踪的夜间/发布任务；需要引擎但未执行时保留明确状态和原因。

### M1：修复现有边界的正确性（G1，先于扩覆盖）

入口：[宿主加载与卸载](../Source/Rureal/Private/Runtime/RsRuntimeHost.cpp)、[反向 thunk](../Source/Rureal/Private/Types/RsFunction.cpp)、[Rust 参数编组](../Rust/crates/rureal-core/src/script/param.rs)、[引擎调用帧](../Rust/crates/rureal-core/src/binding/engine.rs)。

- [x] `M1-01` 经宿主按实际 `FProperty` 做对象身份转换。修复直接对象入参/ref/返回和委托广播的 ID/地址混用；Class、Interface、Weak/Lazy 和普通对象不共享未经验证的槽位读写。验收用不同来源对象比身份和存活、交换 ref，并检查 null、过期 serial/复用槽；不能用原样 echo 替代。
  - [x] 反向调用的对象参数/返回改为宿主按实际 `FProperty` 校验种类并做 ID 转换；委托广播不再把 ID 当指针。原生与编辑器目标均编译通过。
  - [x] `Rureal.InteropObjectIdentity` 与 `Rureal.InteropObjectLifetime` 用不同来源对象、交换、null、弱/懒引用槽和 GC 后过期 id 验证身份与存活；`Rureal.InteropInterfaceDispatch` 验证接口实现函数分派。
- [x] `M1-02` 保证容器 Map/Set 写入期间字符串所有者存活并由宿主同步拷贝或显式接管。移除属性、擦除值和容器的宽整数 `f64` 中转；未实现的枚举宽度、位域槽或 `Copy` 未证布局必须先拒绝。验证字符串键和值、全宽整数的相邻键、枚举未知值、位域相邻位不被改写。
  - [x] 在 Rust 的普通 Map、复杂值 Map 和 Set 写入边界借用拥有式字符串；宿主无关测试验证空串与 Unicode ABI 缓冲区。
  - [x] `Rureal.InteropWideIntegers` 验证字符串键 Map、宽整数数组与枚举数组；`Rureal.InteropStructFields` 用 `FTestRustWide` 验证 i64/u64 字段同步不经过 `f64`；`Rureal.InteropBitfields` 验证相邻 bool 位域互不改写。
  - [x] 直接、Optional 与反向调用容器中的脚本枚举拒绝未知数值；宏与宿主拒绝超出有符号 32 位存储的声明。Optional `i64/u64` 编组使用精确整数通道。宿主无关测试验证直接枚举拒绝和 Optional/容器的解码规则；真实 UE `ProcessEvent` 验证宽整数 Optional、脚本枚举 Optional 与枚举数组，见第 4 节。属性和结构字段的脚本枚举读取已改为可失败通道，未知判别值不再回退到默认变体；`GetPathElementBitsChecked`/`GetStructFieldBitsChecked` 区分缺值、种类不匹配与合法零值（旧宿主回退非检查读取）。`xtask check` 现按宏相同规则遍历 `#[uenum]` 变体，拒绝非整数字面量、重复判别值和超出有符号 32 位的显式/隐式值；宿主新增 `MAX_int32 + 1` 拒绝回归（ABI 6 已验收）。
  - [x] `RsScriptAccess.cpp` 的 `Number` 读取对超出安全整数区间（有符号 `±(2^53−1)`、无符号 `0..2^53−1`）的宽整数及宽枚举返回 `NaN`，不再返回舍入结果。`Number` / `Bits` 枚举写入按实际底层存储校验：脚本 `URsEnum` 只接受已声明的有符号 32 位判别值（不含 UE 合成的 `MAX`）；原生枚举允许存储可表示的未知值。Optional 数字写入失败不发布 `Some` 或覆盖旧值；`Rureal.Interop.WideNumberWrite`、`Rureal.Interop.NumericEnumWrite` 通过。
  - [x] 已发布的属性、结构字段、容器、访问路径及参数/返回 `Number` 通道拒绝宽整数选择器或实际 64 位整数存储（含宽底层枚举）；即使值为零或在安全整数区间也拒绝。读取返回 `NaN`，写入返回 `false` 且不改变原值或 Optional 状态；精确值走 `Bits`。Rust 擦除值构造也拒绝给宽整数填 `Number`。`Rureal.Interop.WideNumberWrite` 和 `Rureal.Interop.NumericEnumWrite` 在 Win64 Editor 通过。
  - [x] 宏与 `xtask check` 拒绝显式标量 `i64/u64` 默认值，省略时仍零初始化；原生描述符拒绝能区分于省略的载荷。脚本类枚举的非零默认值经受检 codec 校验并写入，`Rureal.Runtime.ScriptEnumDefaults` 通过。描述符不能区分显式数字零与省略；两者保留既有行为。
  - [x] 安全 Map/Set 插入改用 `OwnedScriptValue`，原始帧插入及未经完整证明的字节结构体复制显式为 `unsafe`。生成属性 getter 已迁入可失败读取；`Rureal.Interop.GeneratedMirrorGetter` 在真实 UHT 枚举镜像上验证合法零值、空容器、开放枚举未知原始值保留及读取失败返回 `None`。
- [x] `M1-03` 复核 UE 对目标 K2 节点的 `FFrame` 契约，修正被调函数解析、参数终止标记消费和 native lookup/`Bind` 的选路。Blueprint VM 与原生帧分开处理；检查尺寸、对齐、out/ref 源地址和初始化/析构次数。真实图必须收到非默认值、回写到调用方并走完后续节点。
  - [x] 原生跳板从 `Stack.CurrentNativeFunction` 取被调函数；Blueprint 调用按完整 `PropertiesSize` 分配帧，并消费 `EX_EndFunctionParms`。`Rureal.K2Graph` 证明真实 K2 节点收到非默认值、回写并从下一节点继续执行。
- [x] `M1-04` 统一 thunk 结果：区分执行成功、缺实例/错类型、重入、校验拒绝、编组失败、unwind panic；静态与实例路径一致，外层不得吞内层错误。失败不把默认值伪装成成功结果；只在通过验证的路径发布输出，不承诺回滚用户已经产生的副作用。覆盖创建/析构、任务取消、world cleanup 和模块回调的边界；明示 `panic=abort` 不可由宿主恢复。
  - [x] 静态与实例 thunk 都向宿主返回真实状态；门面集成测试直接调用注册回调，覆盖成功、panic、缺实例和重入，确认失败不写返回槽。
- [x] `M1-05` 模块加载采用可撤销的登记与最后发布：按模块记录临时/待编译类型、实例、绑定、监听器及任务；失败撤销或隔离不可回滚的 UE 对象，并确认无可调用指针后才能释放 DLL。验证 startup 失败、注册半途失败、引擎尚未初始化时的待编译登记和依赖失败。
  - [x] 加载时核对依赖实际成功；失败入口撤销本次新增的待编译类、扩展、类绑定及枚举、结构体、接口和委托签名登记。类通知、子系统激活及委托实现绑定延迟到入口成功后。既有反射回滚用例已通过下方 Win64 Editor 验证；已就地重建的 UE 对象仍不能恢复旧布局。主机现有加载循环在载入每个模块前核对 `dependencies` 均已实际成功，缺失时跳过并报告首个缺失项；`Rureal.Runtime.ManifestDependencies` 覆盖首个缺失、后续缺失与全部满足。`Rureal.Runtime.FailedEntryReflection` 覆盖待编译类与模块扩展回滚；`Rureal.Runtime.FailedEntryScriptClass` 覆盖已编译类与函数绑定回滚；`Rureal.Runtime.EntryClassNotification` 证明失败入口不广播类注册、成功入口只广播一次，而子系统激活位于同一 `PublishScriptClass` 成功路径。
  - [x] 同步入口注册的实例删除监听器按入口归属，回滚和正常卸载只移除本入口拥有的监听器。同步入口在游戏线程提交的游戏线程任务与后台任务待成功后派发；失败只销毁本次暂存载荷。入口不得等待暂存任务完成才返回。`Rureal.Runtime.FailedEntryListeners` 与失败入口任务回归已在 Win64 Editor 自动化通过。工作线程提交的任务现带模块令牌，失败入口只取消本模块尚未开始的任务并报告已在执行的数量；运行中的任务无法撤销。计时器、延迟回调和流送加载暂不参与入口事务，改为在同步入口、回滚和卸载排空期间拒绝新注册；失败 DLL 继续保留到进程退出。
- [x] `M1-06` 将编辑器、控制台、最终 shutdown 统一到同一卸载协议：先关新调用和任务入口，撤销或失效排队工作，等待在途调用、背景任务及显式借用归零，注销回调，再按逆依赖顺序释放。超时、活实例或不可卸载模块时拒绝卸载，保留库并报告阻塞项；进程退出也不得强制卸载仍在执行的库，不让等待者依赖被阻塞的游戏线程来完成。
  - [x] `Shutdown` 在任务排空失败、存在不可卸载模块或在途调用时拒绝卸载并保留库；编辑器热重载、控制台重载与最终关闭均使用该结果，失败分支不再释放 DLL。
  - [x] `Rureal.UnloadSafety` 在存在活实例时拒绝重载并保留模块，销毁实例后允许继续重试；`Rureal.RuntimeLifecycle` 覆盖任务排空、取消与超时自检。
  - [x] 本轮将编辑器和控制台的拒绝条件移入宿主卸载入口，在拒绝时保留旧类绑定和宿主。拒绝后重新调用旧绑定的回归断言已在 Win64 Editor 自动化通过。热重载备份和恢复逐文件检查结果；备份失败不卸载，恢复失败不加载不完整的暂存目录，尚未注入失败验证。`Rureal.Runtime.HotReloadFiles` 覆盖逐文件备份/恢复、冗余文件清理、备份目录不可创建、恢复目标不可写且保留备份；`Rureal.Runtime.HotReloadBackupRefusal` 注入备份失败并确认模块保持加载。备份/恢复改用二进制文件读写，并在创建后显式验证目录存在。
- [x] `M1-07` 修正 `DataTable::row<T>` 的 `CopyRow` 注册/查找契约和实际行结构身份验证，处理缺绑定/缺行/类型错误的区别；不允许只改字节和就放开任意 `T`。补真实读取、同大小异类型拒绝与非平凡行生命周期测试。
  - [x] `CopyRow` 的参数宽度改为与实际签名一致；读取前校验反射行结构路径与 `T::ENGINE_PATH` 完全相等。
  - [x] `Rureal.DataTableRow` 覆盖真实读取、同大小异路径拒绝与缺行拒绝；非平凡行不进入 blittable 白名单，按设计拒绝。
- [x] `M1-08` 收紧所有已知静默出口：缺槽不回退到偏移 0，frame 只接受自己的布局；动态接口不忽略参数写入失败，暂不支持的出参和返回显式拒绝；强引用取得失败不能退化为借用并返回成功。未具备可靠代际失效的缓存不可对外保证跨 reinstance 有效。
  - [x] 动态接口在参数写入失败或返回类型无法表达时返回失败，真正 `void` 与未知结果分开；Rust 单测覆盖，并区分整数 `bits` 与浮点 `number` 载荷。
  - [x] 动态接口的 UE 侧往返与缓存代际失效仍待专用自动化。`Rureal.Interop.DynamicInterfaceCall` 由 Rust 经 `UInterface::call` 调用另一实例的反射接口，并在注册新类型触发反射世代递增后重试，两次均得到正确结果；同时修复了 `DelegateValue::{I32,Bool,U8}` 只写 `number` 未写宿主实际读取的 `Bits` 导致整数参数变为零的真实缺陷，新增 Rust 回归锁定 `Bits` 载荷。
  - [x] Rust 帧校验覆盖未解析槽位、其他函数的布局、越界返回槽和无返回值。

### M2：收敛 ABI、帧与类型契约（G1）

入口：[C ABI 描述符](../Source/Rureal/Public/Interop/RsInterop.h)、[原生 Binder](../Source/RurealBinds/Public/RsBindsRegistry.h)、[Rust Sys](../Rust/crates/rureal-sys)、[Rust Binder](../Rust/crates/rureal-core/src/binding/binds.rs)。ABI 握手、脚本描述符和 UHT 快照是不同版本线，不绑定同一个版本号。

- [x] `M2-01` 每条跨 DLL ABI 只声明一次，派生 Rust/C++ 声明、必需/可选清单和校验。签名校验含返回、参数类型/顺序、调用约定、指针宽度与载荷布局；所有权、可空性和释放方式作为契约校验。以 C++ `static_assert`、Rust 布局测试及实际加载做独立验证，不再将同名+总字节数当成兼容。拒绝错误版本、过短表、缺必需项或同宽异类型。
  - [x] `RsHostTable` / `FRsHostTable` 已有对应的 Rust 编译期断言与 C++ `static_assert`：设 `P` 为指针宽度（字节），总大小为 `8 + 5P`、对齐为 `P`；七个字段 `abi_version`、`size`、`engine_version`、`project_dir`、`log`、`report_error`、`get_bound_function` 的偏移依次为 `0`、`4`、`8`、`8 + P`、`8 + 2P`、`8 + 3P`、`8 + 4P`。宿主表布局未变；必需绑定表面变化使宿主 ABI 升至 6。
    - [x] 枚举、枚举值、结构体、结构体字段、委托和接口注册描述符有对应的 64 位 Rust/C++ 编译期大小、对齐及字段偏移断言；ABI 6 Win64 构建与 Rust 验收已覆盖编译，类型 ABI 与布局未变。
  - [x] 宿主表握手检查版本、大小和必需登记绑定。[共享脚本行](../Rust/crates/rureal-core/keyed_bindings_rsscript.inl) 派生六个必需登记键及 Rust 查找（Class、Enum、Struct、Interface、Delegate、DelegateImpl）；缺失或只有同宽异型键时入口失败。共享 canonical/published 行和[前向帧清单](../Rust/crates/rureal-core/forward_frame_abi.inl) 的八条键均通过两端构建检查：C++ 核对真实函数指针类型与参数字节数，Rust 从共享声明生成类型与查找键；早期 published 键保留原拼写。`ForwardFrameTypedLookup` 用真实注册表核对 `DescribeCallFrameV1` 的地址并拒绝错误大小和大小写；不把这一用例当作八条键逐一进行的运行测试。类型描述符、访问路径与路径段、类型擦除的 `RsScriptValue` / `FRsScriptValue`（含 `Bits`）有两端布局断言。脚本类 ABI 24 的类、函数、参数、属性、组件与元数据描述符大小依次为 160、64、48、144、56、16 字节，对齐均为 8 字节，并核对逐字段偏移。
  - [x] [`keyed_binding_policy.inl`](../Rust/crates/rureal-core/keyed_binding_policy.inl) 派生 Rust 的必需注册、启动及延迟反射绑定表与反射可选策略。`RegisterScriptClassV2` 额外核对描述符指针、头部和释放回调；拒绝时不转移所有权。`RegisterScriptExtensionsV2` 核对借用表的数量、可空性和对齐，不保留未知载荷。既有 DLL 缺键和四个隔离用例在本轮复跑通过。
  - [x] `RsHostTable` / `FRsHostTable`、导出、回调、描述符正文和指针字段契约均由共享 schema 派生；运行时校验访问路径、扩展和模块信息的非空／计数配对，描述符侧保留既有专用检查。`Nullable` 与借用/所有权/释放列仍为描述性契约，未添加运行时契约指纹。
- [x] `M2-02` 把可选项变成可单独探测的能力；必需表未就绪则 entry 失败，缺可选能力只关闭对应功能并留下诊断。统一错误码和上下文（目标、类路径、成员、参数序号、实际/期望类型），区分调用成功的 null/空值与调用失败。共享 ABI 中的定宽标量、文本长度、结构对齐和分配/释放规则记录在 [ABI 契约](Abi-Contract.zh-CN.md)；`InvokeEvent`、`InvokeRpc`、方向查询与精确整数读取等可选绑定已按能力协商，capability 位定义由 `capabilities.inl` 同时生成 C++ 与 Rust 常量。引擎布局拒绝与帧槽拒绝现分别以 `ERROR_CODE_LAYOUT_REJECTED`、`ERROR_CODE_FRAME_SLOT_REJECTED` 上报结构化错误，携带类、成员、参数/方向、帧 id、偏移、尺寸、对齐和原因码；宿主 Verbose 日志同时记录实际槽属性名、`FProperty` 类型与请求的种类/宽度。
  - [x] 前向帧布局携带生成时的类/函数名，帧被宿主拒绝或刷新后失效时，诊断可直接定位到成员与帧尺寸；结构体/对象槽查询失败仍只返回布尔结果。`CallBuffer` 以无分配的 `&'static str` 保存生成期类/函数名；V1 槽查询在失败时返回共享的负向原因码并在宿主 Verbose 日志中记录函数路径、槽属性名、偏移与帧尺寸；Rust 在失败时记录帧 id、尺寸、对齐、偏移和解码后的原因。`Rureal.Interop.OwnedEnumCallFrame`、`OwnedStringCallFrame`、`OwnedSlotValidation` 已改为断言具体原因码，Win64 Editor 自动化通过；Rust 新增原因表稳定性回归。可选绑定 `InvokeEvent`、`InvokeRpc`、`GetParamFlags`、`GetPathElementBitsChecked`、`GetStructFieldBitsChecked` 缺失时各自记录一次告警，并只关闭对应功能。
- [x] `M2-03` 在宿主解析 `UFunction/FProperty` 后建立可核验的调用计划，槽位包含精确类型、偏移、大小、对齐、方向、ArrayDim 和 bool 语义；验证签名和实际返回槽，拒绝不成立的布局。按实际 `ParmsSize` 和最小对齐分配，通过 UE 构造、拷贝和析构；零参、超内联、过对齐、失败中断、重复作用域及嵌套调用都有检查，不用静默截断参数数目的方式兜底。
  - [x] 前向帧核对反射参数顺序、槽边界、对齐与返回槽，拒绝固定数组和位域槽。帧由宿主分配、初始化，并持有独立的析构描述；Rust 仅在游戏线程按不复用的 ID 释放。GC、反射失效和关闭时，空闲帧立即回收，在途帧等调用或委托分派退出再析构，结果不再发布。已补 `Rureal.Interop.OwnedStringCallFrame`、`Rureal.Interop.OwnedDelegateCallFrame` 及 Rust 的失效访问与释放回归，已在 Win64 Editor 自动化通过。当前持有式协议接纳已支持的标量、字符串、名称、位域 bool、接口及其可独立析构的容器；顶层枚举槽使用独立的整数存储描述，不依赖原 `UEnum` 析构。容器内枚举、委托值与 `FText` 槽仍拒绝创建；顶层结构体仅在宿主按完整路径与镜像大小核验后才可读写。普通对象与类引用在写入前由可选 `ValidateFrameObject` 校验完整反射路径、`IsA`/子类关系与 `CPF_NonNullable`；接口写入由 `WriteFrameInterface` 校验完整路径与接口实现。旧宿主缺少对应绑定时回退或拒绝。带参数方向预期的布局通过 `GetParamFlags` 核对实际 Out/Reference/Const 方向；缺少该绑定时拒绝此类布局，不再跳过校验。未声明方向预期的底层布局及零参数布局不依赖该绑定。
  - [x] 标量读写先向宿主核验槽位偏移、种类和宽度；同宽异类型、槽内偏移、非平凡槽和失效 ID 均拒绝。生成调用的容器返回在读取前先确认帧仍可读，不再把失效帧报成空容器。顶层结构体按完整反射路径和镜像大小核验后才按字节读写；缺失该可选绑定只关闭结构体参数，短名或缺失导出按 `struct-layout` 隔离该成员。普通对象与类引用按槽位种类核验后写入或读取八字节指针；接口、弱/懒/软引用仍拒绝。脚本结构体重建前先失效已建帧。旧宿主缺少必需槽位校验绑定时不创建帧。`Rureal.Interop.OwnedSlotValidation` 覆盖 `FVector` 结构体与对象/类槽、同宽异路径、错误大小和反向槽位查询，已在 Win64 Editor 自动化通过。
- [x] `M2-04` 用反射身份、签名与宿主代际管理缓存。Blueprint 重编译/reinstance、Live Coding 或模块生命周期使相关计划失效；旧计划无法解引用，未就绪/未找到的缓存允许在时机变化后重新解析。游戏线程或受限的 guard 统一检查查找、调用、读写与引用维护；背景接口仅接受可交付数据，不提供任意 UE 借用。
- [x] `M2-05` 将类型通道分开：已证值类型校验 `repr(C)`、大小、对齐、字段偏移和 Rust 有效位模式；原生持有的值以 UE 构造/拷贝/析构和 RAII 管理；逐字段值以类型化 codec 转换，不覆写不可见数据。使用 `FProperty` 语义区分位域与原生 bool、不同对象槽位、`FString`/UTF-8、`FName` 与保留本地化身份的 `FText`。
  - [x] 标量、字符串、名称、顶层枚举、顶层结构体和普通对象/类槽已按 `FProperty` 种类校验；位域 bool 现以独立槽种类经宿主 `FBoolProperty` 访问器读写，只修改目标位，不再整字节覆写。镜像结构体的 `assert_layouts` 现逐字段比对 Rust `offset_of!` 与宿主反射偏移，并校验总大小与 `align_of!` 对齐。`FText` 在 host ABI 5 使用长度定界的 RFT2 UTF-8 载荷传递命名空间、键、源字符串和显示文本。属性、参数、Optional、容器元素与返回值共用编码；普通文本也加帧，无帧和畸形输入不作为合法线载荷。具备本地化身份的文本在 UE 侧按当前本地化环境重建，不序列化完整 `FText` 历史。持有式调用帧显式拒绝 `FText`，因为其析构可能运行用户代码。
- [x] `M2-06` 用同一套类型分类、方向和 capability 规则供导出、发射、宏和运行时验证；只共享语义，不把 IR、C ABI 和 Rust 公共类型做成同一表示。构建期能判断的错误在生成/编译期拒绝，只有运行中的 UE 才能验证的条件由宿主拒绝。原生借用视图与拥有式复制是不同 API；容器视图不可越过结构变更、GC、帧或模块寿命。
  - [x] host ABI 6 删除 `array::with_pod_slice<T: Copy>` 和宿主 `GetArrayRawData` 实现及注册键，不再把裸属性数组借用交给调用方。生成属性继续走拥有式 Array/Map/Set 读取和整值替换；帧返回走与帧关联的解码器和拥有式复制。现有证据包含 GC 使旧容器帧失效、Rust 帧借用的编译反例以及隔离宿主关闭回收闲置帧，不把它们当成结构变更、在途调用或真实 DLL 卸载下的全面寿命证明。
  - [x] 生成的委托在分派前用可选的 `MatchFrameReference` 对照宿主帧的精确对象/类/接口槽种类及完整 `PropertyClass`、`MetaClass`、`InterfaceClass` 路径。`Rureal.Interop.GeneratedReferenceDelegate` 用真实生成包装器和 UE 槽验证精确匹配、错误路径／槽型拒绝、监听器零调用和无绑定执行。
  - [x] [`script_types.inl`](../Rust/crates/rureal-sys/script_types.inl) 共享类型标签、拼写与槽位准入，供导出器、生成器、宏和宿主预检使用；方向码与 capability 位继续独立共享。前向帧准入由共享 trait 位同时驱动生成器和 `CanDetachFrameProperty`；K2 步进与反向回写由 `ue_param_directions.inl` 派生。`Rureal.K2ConstRefReverse` 与 `Rureal.Interop.OwnedFrameDetachAdmission` 覆盖 `const_ref` 和准入拒绝；剩余差异只是生成期键／元数据约束和宿主实况布局检查的分层补充。
  - [x] 生成的单播、多播和稀疏委托调用传入完整的非返回参数名称和共享方向码。分派前依次核对反射参数数量和顺序、`GetParamFlags` 归一化后的方向，以及具名槽与索引槽是否一致；不匹配或非零参签名缺少方向查询能力时，在分配帧、写入或分派前拒绝。零参仍核对数量，但不需要方向查询；原始委托接口保持原行为，生成的出参与返回值仍在全部解码成功后才发布。本项不覆盖其他类型与 capability 规则的收敛或借用寿命。
    - [x] 生成的单播、多播和稀疏委托显式传入返回槽预期。复用 `DescribeCallFrameV1` 的返回偏移：void 必须为 `-1`，有返回值必须为帧内偏移；两者不匹配就在分配帧前拒绝。分配后、写入实参和分派前，核验受支持标量的槽类型和宽度或有效跨度（`i32`、`f32`、`f64`、`u8`、`bool`、`FString`），位域 `bool` 还要求宿主读取能力；容器返回用现有活帧查询核对 `Array` / `Map` / `Set` 及元素或键值类型，缺少查询时拒绝。生成路径复用预检偏移，不依赖可选 `GetReturnOffset`，无需变更 C ABI；原始路径保留旧行为。未新增返回类型。
        - [x] 分配活帧后、任何实参写入与分派前，生成调用按已核对的非返回参数顺序预检 `In`、`ConstRef`、纯 `Out` 和 `InOut`。标量与 `FString` 复用返回槽的类型、宽度或有效跨度检查；位域 `bool` 按方向要求读取和/或写入绑定。容器复用活帧查询检查 `Array` / `Map` / `Set` 及元素或键值标签；查询缺失或类型不匹配即拒绝，不把空容器当作验证成功。对象、类和接口仍使用原有输入路径、身份与空值校验以及输出读取，不把纯出参纳入新的身份或空值预检。原始委托接口、输出暂存与 C ABI 不变。

### M3：引擎绑定生成达到基线（G2）

入口：[UHT 导出、规格和类型映射](../Source/RurealGlue/Exporter)、[Rust IR、解析及生成](../Rust/crates/rureal-codegen/src)、[Cargo 构建入口](../Rust/crates/rureal-engine/build.rs)。目标是扩宽类型安全覆盖，不扩大字节镜像白名单来掩盖语义缺失。

- [x] `M3-01` 严格校验版本化 IR：记录完整类型路径/模块、继承/接口、成员 flags、实际枚举底层类型、形参方向、默认值和相关元数据。错型字段、重复身份、缺依赖明确报错；类型合法但当前不支持的成员按稳定原因码隔离，不让单个普通成员使整批失败。
  - [x] 拒绝缺失或错型的必填数组及错型参数标志，诊断保留 JSON 文件及成员上下文。
  - [x] 拒绝跨分片的重复 UE 类型路径，报告两处来源；Rust 单测覆盖 ASCII 大小写差异和异包同短名。
  - [x] 未知类型种类只排除所在函数并记录带类路径与函数名的构建警告，不再中止整批；浮点键 Map 等不支持签名同样逐函数隔离。
- [x] `M3-02` 为类型、模块、属性、函数、参数和生成 helper 使用确定性名称分配。保留原 UE 路径/名字用于反射，处理 `ScriptName` 等元数据、关键字、大小写、前缀剥离、继承遮蔽、同名类型及后备后缀再次相撞；测试输入重排、新增同名项和局部变量遮蔽。不因简单的命名碰撞生成不可编译 Rust。
  - [x] 为生成方法、参数和布局函数分配不重复的 Rust 名称；宿主无关回归覆盖后缀碰撞、内置方法与局部名遮蔽。
- [x] `M3-03` 生成类属性、只读/可写访问器、类继承和接口包装。按实际 flags/访问器走属性语义，不绕过只读、UE getter/setter 或对象约束。用类型化对象/类引用代替普遍 `ObjectPtr`，显式区分强、弱、软、惰性、接口和 FieldPath 能力，支持经 UE 验证的父类借用/向上转型。
  - [x] 生成器和宿主共同限制只读、访问器和对象赋值；已支持的标量走原生访问器，无法分派的 Blueprint 访问器不生成绕过路径。UHT 导出已提供类属性 flags、getter/setter、继承与 `Bases` 接口路径，生成器据此发射类型化 getter/setter、父类 `Deref` 与接口视图；宿主 `IsPropertyDirectionAllowed`/`FScopedPropertyValue` 拒绝只读写入、命名访问器和不可写类型，对象赋值按反射类约束校验。回归入口：`Rureal.Interop.PropertyAccess` 与 `Rureal.Interop.PropertyObjectConstraint`。
- [x] `M3-04` 补齐离散值与结构体：整数含 `u32`、明确 signedness/width 的 enum/flags，保留合法未知枚举数值而不构造非法 Rust 枚举值；用完整路径选择已证镜像、原生持有或逐字段 codec。验证同名异包、字节/宽枚举、未知标志、过对齐/隐藏字段和非平凡结构体析构。
  - [x] `u32` 拥有独立 `SCRIPT_TYPE_UINT32`，贯通描述符、属性、参数帧、宏与 codegen；`Rureal.InteropUnsigned32` 覆盖满范围、ref 与纯 out。
  - [x] 引擎枚举生成保持未知值的透明 newtype（`renders_engine_enums_as_unknown_preserving_newtypes`）；结构体只接受已证镜像，隐藏布局/非平凡析构按 `struct-layout` 隔离。
- [x] `M3-05` 补齐 Array/Map/Set/Optional 和单播/多播/稀疏委托，按各使用位置逐格验收。键与元素需符合 UE 哈希、相等及生命周期契约；支持 UE 合法的组合，不接受无法表达的任意嵌套。UHT 准入与 Rust 能力表必须一致；浮点键等边界以目标 UHT+UE 实测决定支持或明确排除。Win64 / UE 5.8 Development Editor 审计 `Saved/Logs/RurealUnifiedValidation.log` 的 144/144 项包含 `Interop.GeneratedArraySetDelegate`、`Interop.GeneratedMapDelegate`、`Interop.GeneratedDelegateContainerAdmission`、`Interop.GeneratedReferenceDelegate`、`Interop.GeneratedReferenceDirectionDelegate`、`Interop.DelegateContainerFrame` 与 `Interop.NativeDelegateBindings.{Singlecast,InlineMulticast,SparseMulticast}`，均 `Result={Success}`。仍按设计不接受嵌套容器与 `Optional` 容器帧，浮点 Map 键继续隔离。
  - [x] 对象、类和接口参数的预检覆盖单播的 `In`、`ConstRef`、`InOut` 和纯 `Out`，以及多播和稀疏委托已准入的输入方向。纯 `Out` 只检查声明及读取能力，不写入占位值，也不把尚未填充的空值当作输入校验。输出仍在解码成功后统一发布；本项不增加引用返回值或含引用的容器准入，也不校验回调产出的对象值是否符合声明。`Rureal.Interop.GeneratedReferenceDelegate`、`Rureal.Interop.GeneratedReferenceDirectionDelegate` 与 `Rureal.Interop.DelegateContainerFrame` 已在 `Saved/Logs/RurealUnifiedValidation.log` 中实际执行并通过。
  - [x] 生成器支持单播、多播和稀疏委托的受支持 `Array`、`Map`、`Set` 输入，以及单播的容器返回值、纯出参与 `InOut`。输出读取核对活帧中的容器和元素类型，区分合法空值与类型错误；全部读取成功后才回写 Rust 出参，不回滚 UE 回调的副作用。多播与稀疏委托仅支持输入；嵌套容器、`Optional` 和不满足键/元素语义的组合仍拒绝。生成调用在分派前核对受支持的容器输入、单播纯 `Out`、`InOut` 和返回槽的容器及元素/键值标签，即使容器为空也执行查询；输出解码仍查活帧。此检查不扩展容器准入。已补生成器的纯出参和 `InOut` 槽预期回归源码，并保留 Rust 返回偏移、同宽异类型回归和原生帧夹具；本轮的 Map 夹具在临时测试类上链接 `FDelegateProperty`，以反射函数 `EchoMap` 为签名，经 `FindDelegate`、`AddDelegate` 和 `BroadcastDelegate` 使用宿主持有的调用帧，覆盖错误键值类型、回调次数及返回条目。另补独立的 Rust 编译夹具源码 `single_cast_map_delegate_generated_module_compiles`，经生产 schema 解析与生成流程产出完整模块，并用类型化方法引用要求单播 `Map<int32, FString>` 包装器同时支持 `ConstRef`、`InOut`、纯 `Out` 和返回值。该编译夹具为 Rust 侧独立覆盖，本轮 UE 审计日志未单独列名；其覆盖的生产生成路径已由 `Rureal.Interop.GeneratedMapDelegate` 端到端验证。另补使用模拟宿主调用生产 `execute_checked` 的 Rust 回归：返回槽意外存在、Map 返回值类型不符或纯 `Out` 的 Map 键类型不符时，参数写入与分派计数均须为零；匹配签名须各执行一次，并检查调用帧分配与释放。该回归同属 Rust 侧覆盖，端到端行为以 `Rureal.Interop.GeneratedMapDelegate` 与 `Rureal.Interop.GeneratedArraySetDelegate` 的 UE 执行为准。另补 `Rureal.Interop.GeneratedMapDelegate`：项目 Rust 夹具从固定 schema 经生产生成器生成包装器，并通过临时 `MapQuery` 委托属性验证空输入、两条记录的往返，以及过期返回签名被拒绝时监听器未被调用。同一用例还覆盖 Map `InOut` 保留、更新和新增条目，纯 `Out` 替换调用方的哨兵值，以及拒绝过期返回签名时两张调用方 Map 保持不变。该夹具已在 `Saved/Logs/RurealUnifiedValidation.log` 的 `Rureal.Interop.GeneratedMapDelegate` 中实际执行并通过，不验证 UHT 对临时委托属性的导出。
- [x] `M3-06` 生成普通/静态/BlueprintEvent/原生/RPC 调用的正确入口，匹配 CDO、`ProcessEvent`、native invoke 与网络 callspace。完整区分纯 out/ref/const ref/return，保留默认值元数据，能保真解释的值生成便捷参数入口；不能解释的默认值保留显式参数。CustomThunk/通配签名仅经明确的类型安全适配器公开并计入独立覆盖，不把任意 thunk 当普通参数帧允许。
  - [x] 普通实例和静态/CDO 路径保留。Blueprint/原生事件现由 `CallBuffer::invoke_event` 经宿主 `ProcessEvent` 分派；原生 RPC 由 `CallBuffer::invoke_rpc` 复用同一 `ProcessEvent` callspace 逻辑。三进程夹具实测原生 RPC 的双端接收与 owner-only RepNotify；2026-12-14 `Validation` 以一次性拒绝连接加干净幸存连接通过（运行 ID `1e33032aad2e4693ad95806fcb249157`），验证 UE 校验拒绝、零实现进入、连接关闭与非所有者排除。
  - [x] 本轮源码补齐七个具体 `RsTypedThunkLibrary` 适配入口及生成分派/默认值回归；`function_entry` 统一静态、实例、事件、RPC 与 CDO 的接收者、布局和返回槽检查，`rpc_entry` 按 callspace 与唯一网络目标拒绝静态、服务请求/响应、返回值、Out/InOut/Reference 及非原生 RPC，并写入 `rpc_exclusions`。无法保真解释的默认值仍保留显式参数。2026-12-14 Editor 175 项审计已实际执行 `Interop.TypedThunk.{ArrayFrame,Containers}`、`Interop.RpcCallspaceExclusions`、`Interop.OwnedRpcCallFrame` 与 `Replication.RpcDeclaration`，主项已勾选。
- [x] `M3-07` 用真实 UHT 小语料驱动 IR、生成和 Cargo 编译；结构化正反例覆盖冲突、漏路径、方向、可选能力和跳过诊断。对同目标对齐后的 `UnrealSharp − Rureal` 差集逐项验收或归入有证据的约束排除；不要用 `warm_up`、生成条数或单纯的文本快照宣称完整覆盖。
  - [x] 代表性 schema 与命名冲突 schema 经生产解析器、生成器和独立 Cargo 工程实际类型检查；纯 Rust 夹具不依赖 UHT。

### M4：脚本生成、反向调用与 UE 行为达到基线（G2）

入口：[用户宏](../Rust/crates/rureal-macros/src)、[脚本描述符注册](../Source/Rureal/Private/Runtime/RsScriptDescriptors.cpp)、[脚本类编译](../Source/Rureal/Private/Runtime/RsScriptClasses.cpp)、[Blueprint 编译器](../Source/RurealEditor/Private/Compiler)。

- [x] `M4-01` 宏/静态诊断使用共享的类型和签名规则，覆盖 `uclass/ustruct/uenum/uinterface/udelegate/ufunction/uapi`、属性、命名、实例/静态、重复登记、元数据和自定义 getter/setter。对可确定问题给源码 span；跨模块和反射签名由宿主预检，错误不得注册成缺字段或缺方法的类型。收敛 `xtask check` 与实际宏规则，逐步去掉文本猜测。Win64 / UE 5.8 Development Editor 审计 `Saved/Logs/RurealUnifiedValidation.log` 的 144/144 项包含 `Rureal.DescriptorRejections`、`Rureal.DescriptorHeaderRejections`、`Rureal.DescriptorPayloadRejections`、`Rureal.DescriptorValidation` 与 `Rureal.Runtime.ScriptClassRegistryReferences`，均 `Result={Success}`。
  - [x] 宿主在创建 UE 对象前拒绝枚举重复值/数值、结构体空或重复字段及不支持字段、接口重复函数或参数、委托重复参数；脚本属性声明的 getter/setter 必须指向同类的已注册实例函数，且签名与属性类型一致。`Rureal.DescriptorRejections` 已在 Win64 Editor 自动化通过。`xtask check` 改用 `syn` 语法树解析，名称可回退到 `impl` 自类型，并按 UE 名称语义忽略大小写检测重复反射名；新增枚举值名与 `#[uproperty(name = ...)]` 字段名的大小写不敏感重复诊断，宏侧 `#[uenum]` 同步拒绝枚举重复值名。避免 `#[uclass] impl` 未写 `name` 的误报，相关单元与集成测试通过。getter/setter 的静态引用检查因可能引用 `#[ufunction(name = ...)]` 的 UE 名称而暂不加入 `xtask check`，继续由宿主注册期校验。
  - [x] 宏和 `xtask check` 共享反射名称、枚举值、参数碰撞、`#[out]`、RPC 与部分属性声明规则；函数属性参数共用解析器，覆盖裸标志、名称与返回类覆盖、元数据快捷写法与列表、枚举路径及默认值。块级和方法级的非法选项使用同一诊断。`#[uenum]` 与 `xtask check` 使用同一规则检查枚举和变体上的独立 `#[meta(...)]`/`#[metadata(...)]`，非法声明不再被宏静默忽略。宿主预检还拒绝不支持的签名种类及与描述符不一致的类型树。访问器名称的语法可静态诊断，实际名称解析与签名匹配仍由宿主完成。`#[ustruct]`、`#[uenum]`、`#[uinterface]`、`#[udelegate]` 的类型级选项也由宏和 `xtask check` 共用解析器；离线检查以解析后的名称进行前缀与重复检查，选项无效时不登记回退名称。`#[uclass]` 和 `#[uproperty]` 也与离线检查共用选项解析器，保留默认值、列表累加与元数据覆盖顺序。解析失败的类和属性不参与名称登记，避免由回退名称引发重复诊断。四种类型宏与离线检查还共用反射名称前缀和描述符路径末段核对；类宏与离线检查共用类名前缀、命名字段及 `custom_replication` 拒绝规则。离线检查先报告不匹配的声明种类，并区分 Rureal 属性与无关的限定属性。宏与离线检查在合并块级和方法级 RPC 选项后识别实际配对的 `validate_*` 伴随方法，避免将其误登记为独立反射函数，且不依赖声明顺序。共享预检诊断可静态确定的缺少接收者、参数个数不符和无返回值；条件编译使形状不确定时不猜测，参数类型、接收者兼容性和返回类型别名仍由 rustc 判定。离线检查的可选 Map 键规则只检查反射属性和方法签名，沿受支持的反射容器递归，不检查普通字段、类型别名或方法体中的类型。UE 注册表引用（含组件与委托路径）已由 `Rureal.Runtime.ScriptClassRegistryReferences` 覆盖并在 `RurealUnifiedValidation.log` 中通过；访问器的反射签名由宿主注册期校验，`Rureal.Interop.PropertyAccess` 与 `Rureal.Interop.PropertyObjectConstraint` 通过。
  - [x] `M4-02` 让反向帧消费与正向一致的 codec 和方向。明确纯 out 声明、非平凡 ref/return、容器返回、Optional `Some/None` 与结构值；定义何时初始化、何时复制、失败时不发布哪些输出。反向参数读写不再通过 Rust 名字猜父签名；普通函数和覆盖函数均核对每个参数及返回类型。
    - [x] 反向容器可变引用、纯出参和数组返回值同时暂存；`Rureal.Interop.GeneratedProcessEventContainerOutputStaging` 验证成功发布三者，返回数组晚失败时三者均保留调用方旧值。
  - [x] 宿主拒绝重复或不完整的函数描述符；覆盖按父反射参数槽检查类型、方向和返回，不按 Rust 参数名查偏移。反向调用暂存返回和 out/ref，仅在 thunk 成功后写回；标量、字符串、名称、对象与结构体出参、Optional 和容器输出、以及返回值在槽位缺失或宿主拒绝写入时均传回失败，不再把默认值当成功。数组、Map 与 Set 返回值现逐元素写入返回值槽，`Rureal.InteropArrayReturn` 与 `Rureal.InteropContainerReturn` 已通过；可选嵌套返回仍按宏检查拒绝。`Rureal.InteropReverseFrameStaging` 已通过。真实 K2 与非平凡槽、逐元素容器写入失败状态已由 `Saved/Logs/RurealUnifiedValidation.log` 的 `Rureal.Interop.K2StructRefOutReturn`、`Rureal.Interop.K2StructWritebackFailure`、`Rureal.Interop.GeneratedProcessEventContainerOutputStaging`、`Rureal.Interop.GeneratedProcessEventArrayReturnStaging` 与 `Rureal.Interop.GeneratedProcessEventMapReturnStaging` 实际执行并通过。
- [x] `M4-03` 区分 Blueprint 继承脚本、Rust 继承 Rust 和显式原生虚事件桥。Rust 派生场景为父方法保留其声明类状态和可定位的分派，不用对派生实例做父类型强制转换。覆盖匹配以 UE 身份与签名为准；接口验证实际 UE 接口消息，委托验证单播和多播签名方向、重复绑定、解绑和失效对象。
  - [x] 双 World 委托隔离：`Rureal.Interop.NativeDelegateWorldIsolation` 验证重复绑定幂等、删除顺序、单播替换、失效目标拒绝、跨 World 不干扰及单播清除哨兵。
  - [x] 委托绑定按属性的反射签名校验目标函数：拒绝返回值或参数不兼容、静态函数、未知函数和空目标。移除单播或已绑定多播时只接受完全匹配的对象/函数对；未匹配时返回失败且保留原绑定。Rust 脚本类之间的派生现由 `DeclaredInstanceState`、逐层实例挂接和 `invoke_parent` 支持；缺少成对回调、旧分片、同名/跨种类遮蔽、错误 Super、非事件对象及 RPC/委托目标仍在注册期拒绝，蓝图可继续派生但不夹在两层 Rust 之间。新增 `Rureal.Interop.DelegateBindingSignature`、`Rureal.Interop.DelegateRemoval`、`Runtime.ScriptClassParentDispatch` 与派生拒绝回归；重复绑定、解绑顺序和失效对象的双端场景已在 2026-12-14 Editor 审计通过。
- [x] `M4-04` 核对 CDO、骨架/生成类、Blueprint 子类/reinstance、父默认值及 SCS。验收根/多根/无根、本地和继承父组件、socket、组件覆盖和模板修改；Cook 后验证实际生成实例的组件类型和挂接。FieldNotify/访问器要验证真实订阅、取值和写入行为，不能只查编辑器元数据。
  - [x] SCS 构造前校验组件类型、重复声明、本地或继承父组件、根、socket 和挂接环；新增拒绝非法描述符的 UE 回归源码（`Rureal.Runtime.SCS.DescriptorValidation` 通过）。动态脚本类无法实现原生 `INotifyFieldValueChanged`，因此请求 `FieldNotify` 的生成属性在注册阶段明确拒绝；原生适配器路径由 `Rureal.Runtime.FieldNotifyAdapter` 验证真实订阅、取值和写入（详见 `Docs/FieldNotify-Adapter.md`）。实际挂接、覆盖与模板修改、reinstance 和 Cook 实例行为已由 `D:/Evidence/RurealG2-M4-04-Dev3` 的打包回执 `A1B2C3D4E5F60718293A4B5C6D7E8F90.txt` 覆盖：`PASS: packaged Rust SCS mesh root, inherited native root attachment, and local spring arm socket attachment`；`Startup.txt` 记录 `pending=5 → pending=0 failed=0 modules=1 [rureal_template]`。
    - [x] 多根/无根构造、默认场景根替换、组件类变化及多 PIE 下的 SCS 行为已由 `Rureal.Runtime.SCS.RootMatrix`、`DefaultRootReplacement`、`InheritedClassChange`、`MultiPIEInstances`、`NativeOverrideWithoutScs` 与 `GeneratedInstanceReinstance` 在 2026-12-14 Editor 审计实际执行并通过；打包回执仍覆盖单根网格、继承原生根挂接与本地弹簧臂 socket。
- [x] `M4-05` 验证真实联网行为：Server/Client/Multicast、Reliable、校验失败、RepNotify、LifetimeCondition 和 custom condition，按被复制实例获取状态，不用类对象 ID 冒充实例。以双端进程断言接收方、次数、值与拒绝原因；同时验证可支持的非 Actor UObject 复制扩展和多个实例的不同条件。2026-12-14 独立场景 `Delivery`、`Validation`、`Conditions`、`Loss`、`Disconnect`、`ComponentSubobjects`、`DeclaredRpc` 均通过；`Validation` 以一次性拒绝连接加干净幸存连接验证 UE 校验拒绝、零实现进入、连接关闭与非所有者排除。本轮源码新增 `ComponentSubobjects`（组件托管的非 Actor UObject 复制）、`DeclaredRpc`（Rust 声明的 reliable Client RPC，输入-only）与 `Disconnect`（显式断线原因）场景，并扩展 `Loss` 重传后恢复断言；这些场景已在 Win64 / UE 5.8 Development Editor 三进程夹具实际通过。宿主注册期现拒绝带返回值或 out/inout 的脚本 RPC。Rust 声明 RPC 的 `T::rpc_<method>(&UObj<T>, ...) -> bool` 发送包装器与实例级 `custom_replication_state` 钩子已由宏、描述符和宿主注册路径实现。
  - [x] 三进程 Win64 Development 夹具实测 `Delivery`：可靠 Server/Client/Multicast、owner-only 与无条件 RepNotify、非所有者排除和精确次数；`Validation`：应用无效值被原生 `WithValidation` 拒绝、零实现进入、非所有者对照。证据为 `Saved/Rureal/NetworkFixture/01e31c72962445c494876e41ef3bfe2a` 和 `5a11b0cc79954983b87a04ac0d09156b`；第四轮 `Loss` 通过（`Saved/Rureal/NetworkFixture/8696bc1d389a4edd8bab0d3068ac92f2`，`NetEmulation` console command）。不覆盖丢包重传、断线原因、custom／多实例条件、非 Actor 复制或 Rust 声明 RPC。
  - [x] 两个同类实例的 different dynamic／custom condition 三进程回归：`Conditions` 场景通过（`Saved/Rureal/NetworkFixture/6ba1b56ec52443d99dc123e58f178db2`），所有者与非所有者预期值、计数和 custom 活动状态均匹配。
  - [x] 类对象冒充实例的 custom condition 回调已移除：只有直接继承 `/Script/Rureal.RsReplicationActor` 的 `#[uclass(custom_replication)]` 可声明掩码，描述符回调用同一个带序列号的对象 ID 按实例同步查询；借用或查询失败返回零，更深的派生类不能另设掩码，未声明钩子的 Custom 字段不进入复制布局。`Rureal.Runtime.Replication.InstanceConditions` 与 `Rureal.Replication.LifetimeConditions` 已在 2026-12-14 Editor 审计通过。
  - [x] 新场景已运行并通过：`ComponentSubobjects`、`DeclaredRpc`、`Disconnect` 与 `Loss` 扩展；`Subobjects`、`SubobjectNotify` 复跑通过（`92ca81dbe29443d999ab5739987b7dfa`、`976fd5495ab14c2b989f9b7d9819d7d1`）。运行入口见 `Build/Run-RurealNetworkFixture.ps1`。
  - [x] `Validation` 场景已通过：2026-12-14 以 owner 1 的一次性连接发送无效 `Receipt`，服务器记录 `Rureal RPC 'Receipt' failed validation`、该探针 `ReceiptCount` 保持 1、连接以 `ObjectReplicatorReceivedBunchFail` 关闭；owner 2 的干净连接完成有效 step 2 回执，验证 owner-only 与 multicast 传递，非所有者探针保持零计数。运行 ID `1e33032aad2e4693ad95806fcb249157`，其余六场景在同一构建上新跑 `549c79ecd66643a9b4f1d310789882dc`、`4212d706f06f4ed0943ff54337ac85c8`、`6548963a3fec4ebbb8f753b2c5f7b606`、`b4f6fb67c4e044cc995c8ba1491c2adb`、`d6f334c2cb7f4a81b3dce53e7ff05287`、`858b545a1224413484b249d3e35a1d12`。
- [x] `M4-06` 验证用 Blueprint 表达的异步、生命周期与扩展行为：世界上下文（含嵌套调用与多 PIE World）、子系统激活、流送、延时/计时器、任务成功/失败/取消、世界销毁和模块卸载。按基线矩阵逐项对照开发者设置、数据资产、标签及其它公开可反射扩展；允许 Rust Future/任务句柄提供等价语义，不要求模仿 Task/ValueTask 类型。
  - [x] `Rureal.Runtime.MultiPIEWorldIsolation` 验证多个 PIE World 时隐式选择回退、跨 World 定时器清除拒绝、销毁只释放本 World 载荷、剩余 PIE World 成为隐式世界，编辑器世界不被隐式选择。
  - [x] 可取消 Blueprint 异步动作的 `ReceiveCancel` 每实例最多分派一次，并先执行 UE 原生取消；`Rureal.Async.CancellationReentry` 已在 144 项审计中执行，本轮 `Rureal.Async.CancellablePerInstance` 覆盖同进程两个实例的隔离与重入抑制并在 2026-12-14 Editor 175 项审计通过。Rust 派生、第二 PIE、世界销毁/流送、World/Engine/Editor 子系统激活、计时器状态、异步加载结果、World×模块卸载交叉与可反射扩展矩阵（`RustDerivedCancellableAction`、`RustDerivedSecondPIEIsolation`、`RustDerivedWorldStreamDestroy`、`SubsystemLifecycleActivation`、`EditorSubsystemActivation`、`TimerStateMatrix`、`AsyncLoadOutcomeStates`、`WorldModuleUnloadCrossing`、`ReflectableExtensionMatrix`）已在最终审计中通过。无显式世界时，仅当恰好一个 Game/PIE 世界存在才自动选用；多个世界并存时退回同步加载，避免绑定到错误世界。
  - [x] 循环计时器在回调中取消时，载荷延后到回调退出再释放；流送请求登记后才启动，Rust Future 可接收同步完成与取消通知。`Rureal.Runtime.TimerSelfCancellation` 与 Rust 取消唤醒回归均通过。
  - [x] 真实 DLL 卸载 × World 销毁交叉已通过：隔离 `Rureal.Isolated.ScriptModuleUnload.Shutdown` 在 UE 5.8 Editor（BuildId `55116800`）通过，证据根 `C:\Users\TrifingZW\AppData\Local\Temp\RO-b4939600dc904fba93606584f45708ae`；`su/result.json` 为 `Passed`、`exitCode 0`、`dllUnloadEvidence: WindowsLoader`，`su/Editor.log` 记录 `World -> DLL -> World, pending callbacks=0` 与 `Windows loader confirmed DLL absent`。同一轮 175 项审计还通过了 `Rureal.Runtime.PIESubsystemActivation`（PIE 类型 World 与独立 WorldContext）、`Rureal.Runtime.DeveloperSettingsRegistrationAndIni`（真实设置页与独立 ini 保存/回读）、`Rureal.Runtime.EditorPlacementRefresh`、`Rureal.Runtime.EditorScriptTypeMenuRefresh`、`Rureal.Runtime.EditorScriptBlueprintRecompile` 与 `Rureal.Replication.*` 本地回归。该隔离用例本身不覆盖 PIE 会话或重载后再次注册；二者分别由下方专用 PIE smoke 与 `Reload` 用例覆盖。
  - [x] 真实启动 PIE 会话中的子系统激活已通过：专用无人值守进程 `rureal.TestPIE`（`-unattended -NoWrite -ExecCmds="rureal.TestPIE"`，Editor BuildId `55116800`）实际启动 Standalone PIE，日志 `Saved/Logs/RurealPIESmoke20261214-final2.log` 与 evidence `Saved/Logs/RurealPIESmoke20261214-final2.evidence.json` 记录 `PIE smoke: PIE instance=0`、World/GameInstance/LocalPlayer 的 observe/shutdown 两轮 dispatch（World `initialize=1 begin=1 deinitialize=1`，GameInstance/LocalPlayer `initialize=1 begin=0 deinitialize=1`，`outOfOrder=0`）、`instances=1 beginPlay=1 tick=148`、`timer fired=0 released=1 cancel=1 unregistered=1` 与恰好一次 `PIE smoke: PASSED.`。该 smoke 是专用进程，不属于 175 项 Automation 队列。完整卸载后重新加载并再次注册已由隔离 `Rureal.Isolated.ScriptModuleUnload.Reload` 通过（证据根 `C:\Users\TrifingZW\AppData\Local\Temp\RO-de26b8fc13244f469cdb84657d202745`，`rl/result.json` 为 `Passed`、`exitCode 0`、`dllReloadEvidence: WindowsLoaderReload`、`dllUnloadEvidence: WindowsLoaderSecondShutdown`；`rl/Editor.log` 记录 `module entry 1 -> 2, class rebuilt in place, generation 6 -> 7, pending tasks=0` 与 `DLL reloaded and class re-registered`，第二次 shutdown 后 DLL 消失）。`Shutdown` 隔离回归同时通过（`RO-b4939600dc904fba93606584f45708ae`）。

### M5：构建、投放和内容 Glue 可重建（G2）

入口：[UHT 写出](../Source/RurealGlue/Exporter/ReflectionExporter.cs)、[Cargo](../Rust/crates/rureal-engine/build.rs)、[xtask 投放](../Rust/xtask/src/stage.rs)、[UAT 命令](../Build/Scripts/BuildCommands)、[插件构建入口](../Rureal.uplugin)。

- [x] `M5-01` 显式传递同一构建身份：UE Build ID、平台/架构、TargetName/Type、Configuration、模块/特性与 schema。每个目标的 UHT 语料独立；发布完整分片清单、内容哈希和身份后 Cargo 才消费。任一分片丢失或身份不符都失败，不回退到其它配置的目录。
- [x] `M5-02` 生成确定性、可原子发布的快照和绑定。用清单作为提交点，不让读者消费写到一半的文件集；并发进程和删除/重命名模块不互相清理。按内容做增量及无变化写入，固定生成格式策略；用不同目录 clean rebuild、Editor/Game 并行、写入中断、无变化重跑和删除变更验证不混读、不遗留陈旧 API。
  - [x] 格式化器同时读写标准管道；以 20,000 个独立函数验证输出完整，避免大生成物阻塞。
- [x] `M5-03` UBT、UAT、手动和 hot reload 复用同一构建/投放入口；传递实际 UE 目标到 Cargo，而不是按构建宿主猜平台。用 Cargo 的实际 `compiler-artifact` 选产物并验证架构、profile 和 feature；发布精确运行库/依赖清单，比较加载顺序、缺依赖、循环、优先级、不可卸载及失败回滚。不要把 Cargo 源码依赖直接等同于动态加载依赖。投放清单按 `<Configuration>.<TargetType>` 命名并由宿主按运行时身份筛选，post-build 投放后修补 UBT `.target` 收据与 `TargetMetadata.json`，使新 DLL/清单进入 staged 集合并移除同模块旧条目。版本化库不在投放中自动删除，避免 UBT 收据仍引用被清理的文件；由全清理/重建流程回收。
- [x] `M5-04` 为资产 ID/类型、Gameplay Tags、String Tables 和碰撞通道/配置生成可引用的 Rust 表面。编辑器或可重复的 headless 导出先产内容快照，Cargo 只消费快照，不依赖打开编辑器；运行时查询保留其用途，不计作生成覆盖。验证重命名/删除、新增、冲突、失效路径、无变化不写以及 Cook 后读取。
  - [x] 主资产、Gameplay Tags、资产型 String Tables 和碰撞通道/配置均有编辑器快照导出、Cargo 生成入口及回归源码。四类导出已改为 `RurealContentSnapshot` 可调用 API；`Rureal.ContentSnapshot{Collision,GameplayTags,StringTables,PrimaryAssets}` 在 `Saved/Logs/RurealUnifiedValidation20261214Final.log` 中均 `Result={Success}` 并实际产出 `Intermediate/Rureal/Content/*.tsv`，`cargo xtask content` 生成对应 `.rs` 且四者均通过独立 `rustc` 编译。主资产与资产型 String Tables 的重命名/删除、非空真实语料及 Cook 后读取已由 `D:/Evidence/RurealM504Chain16` 覆盖（见下）；Gameplay Tags 与碰撞通道/配置的真实语料、新增、重命名、删除、冲突处理与 Cook 后查询已由 2026-12-14 独立夹具 `RurealCat07` 覆盖：四阶段 `baseline`/`add`/`rename`/`delete`，每阶段均执行真实导出、两次 `xtask content`（首次 `generated`、再次 `unchanged`）和 Cooked Game 探针，`catalog-evidence.json` 为 `status=Passed`、`cookRequested=true`，sidecar `catalog-evidence.json.sha256` 为 `ce06fad94ac5dbfd58e4f2101119e925d780096e0d6e33c086f908629cc915a6`。
  - [x] 当前源码将四类导出入口的返回值与文件发布结果绑定。`Rureal.ContentSnapshotPublish` 已在 `Saved/Logs/RurealUnifiedValidation20261214Final.log` 中通过（无变化不写、替换删除旧记录及失败清理路径），`Rureal.ContentSnapshotFixture` 同时覆盖基线/改名/删除三个阶段目录。主机 `content` 与 `content_catalogs` 的 cargo 回归已补规范索引、槽位冲突与字符串键/路径拒绝用例；本次独立夹具 `RurealCat07` 内 `content`/`content_catalogs`/`content_catalog_compile` 分别为 6/5/6 通过、0 失败。
  - [x] `rureal.CaptureSnapshotFixture <32-hex-digit run ID> <baseline|rename|delete>` 通过生产导出器采集真实已保存的非空 String Table 和 Map 主资产。一次性项目下，在 `/Game/RurealSnapshotFixture` 创建 `KeepTable`（`KeepKey`）、`OldTable`（`ChangeKey`）、`KeepMap`、`OldMap`，并使 Asset Manager 的非 editor-only `Map` 规则扫描该目录。采集基线后把 `OldTable`、`OldMap` 改名为 `NewTable`、`NewMap`，再删除后两者；每次改动后保存、修复重定向并重启编辑器，用同一 ID 采集三阶段。阶段通过才写 `Passed.tsv`，不替代 Cook 后查询。Win64 / UE 5.8 Development Editor 审计 `Rureal.ContentSnapshotFixture` 实际写出 `baseline`/`rename`/`delete` 三阶段产物并 `Result={Success}`；真实资产链由 `D:/Evidence/RurealM504Chain16` 的 `chain-evidence.json` 记录 `Status: PASS`（`CaptureRunId 11112222333344445555666677778899`，三阶段均 `PASS`，各阶段 `PrimaryAssets.tsv` 与 `StringTables.tsv` 齐全）。
  - [x] 独立的仅源码夹具 [`Invoke-RurealContentCatalogFixture.ps1`](../Build/Scripts/Invoke-RurealContentCatalogFixture.ps1) 覆盖 Gameplay Tags 与碰撞通道/配置：先按一次性项目配置预检，删除旧的生成快照后由生产导出器重发，校验真实行，再执行两次 `rtk cargo xtask content`，要求首次 `generated`、再次 `unchanged`，并对快照、生成模块和日志写入 SHA-256 报告与 sidecar。该独立夹具已在 2026-12-14 实跑并通过：输出目录 `C:\Users\TrifingZW\AppData\Local\Temp\RurealCat07`，`catalog-evidence.json` 为 `status=Passed`、`cookRequested=true`，133 条文件 SHA-256 与 sidecar 一致；四阶段共 12 次 `generated`、12 次 `unchanged`，冲突 Tag/通道/Profile 均按预期失败并保留旧字节，`40`–`44` 负控全部命中。说明见 [`RurealContentCatalogFixture.md`](../Build/Scripts/RurealContentCatalogFixture.md)。
    - [x] 打包探针需显式启用：构建 Rust 夹具时将 `RUREAL_CONTENT_PROBE_CAPTURE` 指向同一次采集的 `baseline`、`rename` 或 `delete` 阶段目录。`rename` 须有同级 `baseline`；`delete` 须有同级 `baseline` 和 `rename`。构建消费当前及前置每一阶段的 `Passed.tsv`、`PrimaryAssets.tsv` 与 `StringTables.tsv`，核对阶段夹具并取得实际退役的 Map 主资产 ID，而不从文件名猜测。每个阶段按对应的资产状态 Cook，将该阶段仍应存在的夹具纳入 Cook，并用同一目标和配置构建、投放及打包；启动时传入 `-RurealPackagedContentProbe=<新的 32 位十六进制运行 ID>`。各阶段均使用生成的标识符加载 `KeepTable`、检查已注册的 `KeepKey`，并经 Asset Manager 解析 `KeepMap` 后在预期路径加载 `UWorld`；`baseline` 另检查 `OldTable/ChangeKey` 与 `OldMap`，`rename` 另检查 `NewTable/ChangeKey` 与 `NewMap`。`rename` 对旧夹具、`delete` 对旧名及新名夹具，要求退役 Map ID 查不到路径、退役 Map 和 String Table 路径加载不到对象，且旧表 ID 不在运行时表注册表中。查询经重定向仍返回路径或对象也算失败；查询未命中不证明不存在重定向记录，也不证明 Cook 归档内无旧包。只认该次运行在 `Saved/Rureal/PackagedContentProbe/<运行 ID>.txt` 写出的、与预期阶段相符的 `PASS:`；缺少回执或仅匹配路径不算通过。Win64 / UE 5.8 的主资产/字符串表链已由 `D:/Evidence/RurealM504Chain16` 的 `baseline`/`rename`/`delete` 三阶段与 3 份打包探针回执覆盖（`Status: PASS`）。
- [x] `M5-05` 验收标准构建、Cook/Package 和冷启动：从空 `Intermediate`/部署目录开始，按目标明确所需运行库与清单，运行产物验证实际加载而非只查文件。当前项目只为 **Win64** 取证：Win64 Editor/Game Development/Shipping 已有通过证据；Win64 Client/Server 由安装版 UE 5.8 以 `Unsupported` 记录；Editor Cook/Package 为 `NotApplicable`（Editor 不是打包目标）；Mac/Linux/Arm64 为 `OutOfScope`。首次认证 Win64/UE 5.8，不宣称跨平台或全 UE 版本基线达标。
  - [x] Win64 / UE 5.8 Development：`BuildCookRun -cook -allmaps -build -stage -pak -archive` **BUILD SUCCESSFUL**（2 分钟，578 包）；打包进程冷启动加载清单指向的 `rureal_template-81e6053f2240cb51.dll`，注册 `ATestRustActor`、`UTestRustAsyncCounter`、`ATestRustComponentOverride` 3 个脚本类。日志：项目 `Saved/Logs/RurealColdStart.log`。2026-12-10 复核 `D:/Evidence/RurealM505Final3/release-pipeline-evidence.json`（`schemaVersion 2`）：Editor/Development、Game/Development、Game/Shipping 均 `Passed`；Game Development 的 Cook/Package 与冷启动均 `Passed`（`contentProbe: NotRun`），Dev 产物为 `rureal_template-6c155e19419999b8.dll`。
  - [x] Win64 / UE 5.8 Shipping：`BuildCookRun -clientconfig=Shipping -cook -allmaps -build -stage -pak -archive` **BUILD SUCCESSFUL**（578 包）；归档仅含 `rureal_template.Shipping.Game.RurealLoad.json` 与 release DLL，身份为 Shipping/Game/release；冷启动入口探针写入成功，宿主 `Startup.txt` 记录 `pending=3 failed=0`。证据副本：项目 `Saved/Logs/RurealShippingStartup.txt`。2026-12-10 复核 `D:/Evidence/RurealM505Final3`：Shipping 构建、Cook/Package 与冷启动均 `Passed`（`contentProbe: NotRun`）。
  - [x] Win64 Client/Server 记录为 `Unsupported`：`RurealExampleClient Win64 Development` 与 `RurealExampleServer Win64 Development` 均在 UBT 启动阶段返回 `Client/Server targets are not currently supported from this engine distribution.`，证据为 `Saved/Logs/AgentBuildClientDev.log`、`Saved/Logs/AgentBuildServerDev.log`。Mac/Linux/Arm64 已由项目决定为 `OutOfScope`；Editor Shipping 为 `Unsupported`；Editor Cook/Package 为 `NotApplicable`（Editor 不是打包目标）；Win64 Editor/Game Development/Shipping 保持既有 `Passed`。`Test-RurealTargetSupport.ps1` 在这些声明下通过。

### M6：量化性能上限并完成迁移（G3）

入口：[当前基准](../Source/RurealEditor/Private/Diagnostics/RsBenchmark.cpp)、[现有直绑快路](../Rust/crates/rureal-core/src/binding/fastpath.rs)。暂无等价负载数据；不从 no-op `ProcessEvent` 和直接 `GetActorLocation` 的异质比较推导开销结论。

- [ ] `M6-01` 用同机、同 UE、同函数和值、同构建优化级别建立基准：UE 原生参考、UnrealSharp 等价实现、Rureal 通用路径及可选快路。分别统计冷启动/布局解析、热调用、双向 out/ref、字符串、容器、复杂结构、批量场景和 UHT/Cargo 增量；报告样本范围、P50/P95、每调用分配、拷贝量与生成/编译/包体成本。
  - [x] 已建立可重复的 P50/P95 调度基准：原生参考、Rust 无参与 int32 入参+返回；报告写入 `Saved/Rureal/Benchmark.md`。
  - [ ] UnrealSharp 等价实现、冷/热分层、out/ref、字符串、容器、复杂结构、批量、增量构建与包体成本仍待补齐。
  - [ ] 新基准让 C++ 与 Rust 走同一 `ProcessEvent` 计时循环，分别比较无参和 `int32` 恒等调用；缺少等价的 Blueprint、UnrealSharp 或快路夹具时明确记为不可比较。2026-12-14 在当前 M601 构建（15:20/15:26 重建 `RurealExampleEditor Win64 Development`，恢复 562 个 Editor UHT 分片后重新投放 `rureal_benchmark`）上串行运行 3 轮（`Saved/Logs/RurealBenchmarkRound{1,2,3}.log`，identity `machine=TRIFINGZW;ue=5.8.4-58902052+++UE5+Release-5.8;platform=Win64;arch=x86_64;configuration=Development;target=Editor;project=RurealExample;rust=ARurealBenchmarkActor;suite=2`，11 样本 × 1000；完整逐负载表 `Saved/Evidence/M601/Rounds.md`/`Rounds.json`）。合并 P50/P95 范围：Native no-op 173.1–178.8/180.5–196.3 ns、Rust no-op 640.7–656.1/682.5–732.8 ns、Native i32_identity 189.1–191.6/203.6–302.6 ns、Rust i32_identity 795.9–837.0/851.0–929.5 ns；Blueprint `fstring_identity` 456.6–483.9/466.8–562.4 ns，是 K2 近似（`BenchmarkString(const FString&)`），不当作逐字节等价。冷样本每轮 1 次，只给轮间分布，不作为跨进程结论；UnrealSharp/快路对端仍为 N/A。

  本轮源码在报告中记录 `RUREAL_FRAME_REUSE` 状态和直绑命中/尝试计数；采集期间出现未归属直绑活动时，报告仍写出但自动化失败并标记 `Invalid capture`。成本脚本新增成对 `--incremental-edit`/`--incremental-append`，要求生成哈希变化且 Cargo 实际重编译；`compile_full_ms` 仍无隔离区间。2026-12-14 成本采集已实测可用列：同项目 Game Cook 报告 `D:/Evidence/RurealM601CostCook6/cook-package-evidence.json`（`cookPackage=Passed`、`uatExitCode=0`）与收据 `Saved/Evidence/M601/CostRun3`（`generate_full_ms=11809.284`、`package_bytes=1112687327`；`Cost.tsv`/`Target.json`/`Evidence.json` SHA-256 见状态文档）。`compile_full_ms`、`generate_incremental_ms`、`compile_incremental_ms` 仍空白：前者的原因已写入收据，后两者因为 UHT 分片是不可追加扩展的单个 JSON 文档（追加空白 `content unchanged`，追加非空白 `trailing characters`，证据 `CostRun3/IncrementalProbe.log`），没有可证明无效化的追加输入；未填 0 或估值。
- [ ] `M6-02` 在采集稳定基线后、优化前确定预算。每个可比热调用场景检查 P95 是否不劣于基线（以实测噪声带判定，不任意放宽）；简单小帧以预热后零额外堆分配为目标。无法同语义比较的项单列；超预算须有瓶颈证据与后续条目，不打勾。构建与包体不能因局部快路无预算增长。

  本轮源码在预算问题中输出 `requiredEvidence`（热派发追踪、布局缓存命中/未命中、分配栈、重生成/编译/包体清单），并保持“超限不等于可保存债务”；未运行任何采集或冻结。

  **预算草案（2026-12-14，未批准 / 非冻结）：** `Saved/Evidence/M601/BudgetDraft/M6-02-BudgetDraft-DRAFT-UNAPPROVED.zh-CN.md` 按既有 `derive()` 口径用三轮 `Rounds.json`（`f8dfec07…`）计算：25 个**已测**热场景 = Native/Rust 10 个 workload × 2 实现（20 个严格对端）+ Blueprint 5 个图；其中 `fstring_identity/Blueprint` 是 K2 近似（`BenchmarkString(const FString&)` 与按值 `BenchmarkString(FString)` 不逐字节等价），故严格等价对端 24 个。仅 3 个 P95 在 5% 内（草案上限 `i32_out/Rust` 912.6 ns、`noop/Blueprint` 418.9 ns、`i32_out/Blueprint` 451.6 ns，且可低于某轮实测基线，如 R1 945.5 / 419.7），22 个标为“基线不稳定 / 需重采”且不给阈值；`hot p50_ns` 属 `CONTEXT_ONLY`，仅参考、不进入冻结上限。小帧零分配因计数器空白标“未测/阻断”，`package_bytes=1112687327` 仅作单项基线。3 轮低于 `freeze` 最低 5 轮（允许 5–32），未调用 `freeze`/`check`、未生成 `budget_sha256`；阈值与例外均待开发者批准，`M6-02` 仍未勾选。

  **重采样计划（草案 / 未批准）：** `Saved/Evidence/M601/BudgetDraft/M6-02-ResamplePlan-DRAFT-UNAPPROVED.zh-CN.md`。至少 5 轮（允许 5–32）、串行、同一构建身份、每轮立即归档并配独立成本收据；需重采全部 22 个不稳定场景（任一 hot P95 全距 > `m×5%` 即 `derive()` 整组 `Blocked`，不是只缺该项阈值）。`freeze` 命令只写模板、未执行；轮数、CPU/电源策略、包体口径、分配/拷贝探针与外部输入均为待批项；当前工作树有未提交改动，`source_revision` 不代表实际字节，需另行批准提交或补丁绑定。
- [ ] `M6-03` 顺序实施缓存调用计划、复用小帧、减少编组分配，再优化容器批量处理；复杂值使用 UE 的批量/逐项构造复制语义。仅对已证连续、类型兼容且不可被重分配的存储开放受生命周期约束的零拷贝借用。基准必须区分未走到快路和快路本身的性能。

  本轮源码新增 `CallBuffer::set_param_array_{numbers,bits_bulk,objects}` 与 `param_array_{numbers,bits,objects}_into`：一次调整长度、逐项宿主校验，不借用或保存 UE 元素地址；空字符串读取在局部暂存路径上不再为探测缓冲区分配。`FrameReuseStats::saturating_since` 只用于计时区间外观测。零拷贝借用仍不开放，因为当前绑定不返回容器首地址，也没有连续性/不可重分配证明。
- [ ] `M6-04` 只对数据证明有收益的高频接口生成直绑或批处理；启用和关闭都复用同一行为夹具。版本、签名、线程、对象及代际检查不得为性能移除；默认回退只能到语义等价的通用路径，不能把 RPC、虚事件或特殊属性改成本地无语义检查调用。
  - [ ] 移除了生成器按 Actor 方法名自动注入的直绑。显式手写直绑入口保留，自动快路须有完整签名检查和同语义基准后再接入。

  本轮源码为 `Route` 增加 `is_direct`/`is_reflected`/`is_fallback`，为 `Stats` 增加只读差值；`DirectOnly` 对不可用接收者同样拒绝而不是走反射。基准把回退计入通用路径，不把它当快路收益；仍未按名称自动启用或生成直绑。
- [ ] `M6-05` 同步更新中英文 README、示例、模板和诊断。以一次明确的版本迁移淘汰旧 ABI/IR、重复 codec、临时分支和过期产物，旧 DLL/快照提示重建；若不得不保留过渡入口，写明期限、移除条件和唯一替代入口。发布检查拒绝文档超前、生成物入库或保留两套永久事实来源。
  - [ ] 当前宿主/类/类型 ABI 分别为 6/24/9，反射 schema 2 要求独立 `irVersion: 1`。中英文 README 与模板说明清理、重建和部署顺序；旧反射解析分支已删除，生产生成不再接收旧 IR。发布检查约束版本一致性、生成物和裸名注册；发布检查和实际目标产物仍待验收。

  本轮源码同步两份 README、两个模板、ABI 契约和对齐快照，明确旧 DLL/快照必须重建、过渡入口的期限与替代路径，以及文档不是第二套版本事实来源；`Test-RurealReleaseContract.ps1`、`Test-RurealReleaseReview.ps1` 及其合成夹具只读源码/Git 索引/冻结证据，未运行。

## 3. 测试矩阵与全局复核

测试按风险选组合，不做盲目笛卡尔积；每种公开的类型/方向要有正确行为或明确拒绝的证据，并固定以下交叉场景。一次测试所覆盖的路径和目标随结果保存。

| 维度 | 必测交叉场景与断言 | 清单入口 |
| --- | --- | --- |
| ABI、线程与失败 | 同宽异类型签名、必需/可选能力缺失、错线程/过期代际、无参数/超大/过对齐帧、带析构输入和失败中止；错误、初始化/析构次数和实际输出可观测。 | `M1-02`、`M1-04`、`M1-08`、`M2-01` 至 `M2-06` |
| 值、属性与方向 | `2^53` 附近及两端的宽整数、位域相邻值、窄/宽枚举、空/Unicode/长文本和本地化身份、非空容器/可选值、结构体字段与隐藏布局。逐格验证属性、入参、const、ref、纯 out 与返回。 | `M1-02`、`M1-07`、`M2-05`、`M3-03` 至 `M3-06`、`M4-02` |
| 对象、回调与生命周期 | 不同非空对象交换、null、弱引用过期/ID 复用，委托/接口真实派发、同实例重入、失效实例、模块部分加载、排空超时和反射 reinstance；确认不会调用旧回调，不只检查日志。 | `M1-01`、`M1-04` 至 `M1-06`、`M2-04`、`M4-03`、`M4-06` |
| UE 行为 | 真实 K2 的后续节点、Blueprint 子类、CDO/SCS、FieldNotify、PIE 多 World、双端 RPC/复制、Cook 后冷启动与组件挂接；不得用手造帧、直接 validator 或元数据形状替代。 | `M0-03`、`M1-03`、`M4-03` 至 `M4-06`、`M5-05` |
| 生成和交付 | schema 错型、缺依赖、同名异包、名称清洗冲突、默认值和多目标并发；完整语料生成的代码可编译，无变化重跑不改内容，投放与清单绑定到实际构建产物。 | `M0-04`、`M3-01`、`M3-02`、`M3-06`、`M3-07`、`M5-01` 至 `M5-04` |
| 性能与发布 | 同语义冷/热路径、可选快路两态、攒批与非平凡值、全量/增量构建和包体；按同目标记录结果和预算，不从单个直绑 getter 外推。 | `M6-01` 至 `M6-05` |

**勾选规则：** PR 或发布记录用清单 ID 关联源码改动、正例/反例、执行命令、目标身份、结果和产物摘要。失败、跳过、无运行环境不能当作通过；未支持项须给出诊断和排除依据，且不从对照差集静默移除。没有 G1 不开放新增编组表面，没有 G2 不宣称 UnrealSharp 基线，没有 G3 不宣称已达到设计上限。

- [ ] `M6-06` 发布前做三轮独立复核：先从 UHT/宏声明逐项追踪到生成代码和宿主编组，再从真实 UE 行为失败反查诊断及回滚，最后从全清理构建核对目标快照、ABI/描述符、Cargo 产物和打包清单。复查工作树只含预期源码/夹具/文档，所有对照差集条目有去向，已切换的旧路径和临时开关有移除证据。

  本轮源码补入 [`Test-RurealReleaseReview.ps1`](../Build/Scripts/Test-RurealReleaseReview.ps1) 及其[合成正反例](../Build/Scripts/Test-RurealReleaseReviewFixtures.ps1)：读取器只打开冻结流水线目录和 `release-review.json`，不启动引擎/Cargo/Git 清理，也不执行报告中的命令；要求三轮使用不同命令、同一修订/引擎/Editor 身份，并核对 `clean`、`worktree`、`legacy`、`switches`、`versions` 差异。脚本与夹具存在不等于已完成真实复核，本次未运行，三项均未标记 `Reviewed`。

**首批实施单元：** 先做 `M0-02`/`M0-03` 的最小 UE 夹具，同时提交 `M1-01`（对象/委托身份）、`M1-04`（结果码）和 `M1-05`/`M1-06`（加载回滚与拒卸载）的小步回归。按风险单独落地并评审，不将止血和全量 ABI 或生成器迁移挤进同一变更。

## 4. 验收记录（最新在前）

### M6-01 内部采样与成本（2026-12-14）

- **构建与分片：** 15:20/15:26 重建 `RurealExampleEditor Win64 Development`（`Saved/Logs/AgentBuildM601Round7.log`、`AgentBuildM601Round8.log`），恢复 562 个 Editor UHT 分片并重新投放 `rureal_benchmark`（`rureal_benchmark-25449634766fd7cc.dll`，清单 `schemaHash=sha256:5b16e0bd…`，库与清单字节未变，仅刷新 mtime）。此前 14:57 的 Game 构建按 `ReflectionExporter.cs` 的“删除本轮未导出分片”规则只留下 244 个 Game 分片，是首轮成本采集在分片集合校验处失败的真实原因；未手改清单或时间戳。
- **多轮采样：** 重建后在当前构建上串行运行 3 轮 `Rureal.Benchmark`（`-RurealBenchmarkRequireRust`，每轮 11×1000 热样本，均 `Result={Success}`、无 `Invalid capture`）；日志 `Saved/Logs/RurealBenchmarkRound{1,2,3}.log`，归档 `Saved/Evidence/M601/R1..R3`（`Benchmark.tsv` SHA-256 依次 `68e8003d…`、`5b29d290…`、`9326ab36…`），汇总 `Rounds.md`（SHA-256 `e46eb9463801e21b008f0c45373acaf021cddf66345782ab08608ccdca8203c2`）与 `Rounds.json`（`f8dfec07177c9c96e082d74565fa189ede26849f02c80d16146e4268b25ba421`）。identity 为 `machine=TRIFINGZW;ue=5.8.4-58902052+++UE5+Release-5.8;platform=Win64;arch=x86_64;configuration=Development;target=Editor;project=RurealExample;rust=ARurealBenchmarkActor;suite=2`。合并 P50/P95 范围见状态文档与 Rounds.md；冷样本每轮 1 次，仅作轮间分布。
- **全量回归：** `UnrealEditor-Cmd ... -ExecCmds="Automation RunTests Rureal" -TestExit="Automation Test Queue Empty"` 输出 `Saved/Logs/RurealUnifiedValidation20261214M601Cost.log`：`Automation Test Queue Empty 175 tests performed`，175 次 `Result={Success}`，0 `Fail`/`Error`，0 `Invalid capture`。
- **K2：** 五张可表达图（`noop`、`i32_identity`、`i32_out`、`fstring_identity`、`fstring_out`）；`fstring_identity` 的 Blueprint 签名是 `BenchmarkString(const FString&)`，为近似表达，不写逐字节等价。
- **分配/拷贝：** 两列保持空白并逐行写 `per-call allocation/copy counters unavailable...`；没有安全的单次 `ProcessEvent` 分配/拷贝钩子，未用 `MarshalStats`、进程内存差或 `GMalloc` 替换冒充。
- **成本采集：** `MeasureBenchmarkCosts.py` 实跑（`run_id=18986f97489c46b6951e0eb8f11f4182`，`captured_utc=2026-12-14T07:33:56Z`，退出码 2 = 无增量编辑对时的契约结果），收据 `Saved/Evidence/M601/CostRun3`：`Cost.tsv` SHA-256 `824d45771d9230d48580a628e7f8bbdeaf37af64b433134453bb2aac4067278f`、`Target.json` `f0fdb8ee24eef26f16344937b31f5ee3d9c423f68fd5ac195ff032189f3b9f60`、`Evidence.json` `485c22e776f8dfbe0467e6eab9effe2fd1d6df8054f5e04120ed4587181eebf9`。实测 `generate_full_ms=11809.284`、`package_bytes=1112687327`（Cook 报告 `D:/Evidence/RurealM601CostCook6/cook-package-evidence.json`，`cookPackage=Passed`、`uatExitCode=0`，归档在原位）。`compile_full_ms`、`generate_incremental_ms`、`compile_incremental_ms` 仍空白：后者因 UHT 分片是不可追加扩展的单个 JSON 文档（实测追加空白 `content unchanged`、追加非空白 `trailing characters`，`CostRun3/IncrementalProbe.log`），没有可证明无效化的追加输入，未填 0/估值。本轮还修正脚本两处工具链布局选择（同名 lib/bin 目标、Cargo `build/<pkg>/<hash>/out`），计时口径与阈值未改。
- **状态：** `M6-01` 主项仍开放，`M6-01`～`M6-06` 均未勾选；G3 未开始。剩余外部输入为 UnrealSharp 等价工程、RustFastPath 同语义负载、预算批准与独立复核。

### M5-05 Win64 收口（2026-12-14）

- **Win64 Client/Server：** `RurealExampleClient Win64 Development` 与 `RurealExampleServer Win64 Development` 均在 UBT 启动阶段返回 `Client/Server targets are not currently supported from this engine distribution.`；证据 `Saved/Logs/AgentBuildClientDev.log`、`Saved/Logs/AgentBuildServerDev.log`。记录为 `Unsupported`，不冒充项目编译 Passed。
- **Editor Cook/Package：** 记录为 `NotApplicable`，Editor 不是打包目标；Editor Shipping 仍为引擎 `Unsupported`。
- **非 Windows 平台：** Mac/Linux/LinuxArm64/Arm64（含 Win64 arm64）按项目决定为 `OutOfScope`，不在计划内、不作为阻塞。
- **矩阵与预检：** `Build/Scripts/RurealReleaseTargetMatrix.ps1`、`Build/Scripts/Test-RurealTargetSupport.ps1` 已更新为上述状态并通过；Win64 Editor/Game Development/Shipping 保持既有 `Passed`。`M5-05` 仅在 Win64 Editor/Game 范围内关闭，不宣称跨平台。

### M4-06 收口（2026-12-14，Win64 / UE 5.8.4 Development Editor）

- **真实启动 PIE 会话：** 命令为 `UnrealEditor-Cmd.exe <Project>.uproject -unattended -NoWrite -nop4 -nosplash -nullrhi -ExecCmds="rureal.TestPIE"`，专用新用户目录与绝对日志。Editor BuildId `55116800`；日志 `Saved/Logs/RurealPIESmoke20261214-final2.log`，evidence `Saved/Logs/RurealPIESmoke20261214-final2.evidence.json`，脚本 `Build/Scripts/Invoke-Win64PIESmoke.ps1` 退出码 0、`status=Passed`。关键记录：`PIE smoke: PIE instance=0`；World/GameInstance/LocalPlayer 的 observe/shutdown 两轮 dispatch（World `initialize=1 begin=1 deinitialize=1`，GameInstance/LocalPlayer `initialize=1 begin=0 deinitialize=1`，`outOfOrder=0`）；`PIE smoke: instances=1 beginPlay=1 tick=148.`；`PIE smoke: timer fired=0 released=1 cancel=1 unregistered=1.`；恰好一次 `PIE smoke: PASSED.`。该 smoke 是专用进程，不属于 175 项 Automation 队列。
- **完整卸载后重新加载并再次注册：** 隔离 `Rureal.Isolated.ScriptModuleUnload.Reload` 通过，证据根 `C:\Users\TrifingZW\AppData\Local\Temp\RO-de26b8fc13244f469cdb84657d202745`；`rl/result.json` 为 `status: Passed`、`exitCode: 0`、`test: Rureal.Isolated.ScriptModuleUnload.Reload`、`dllReloadEvidence: WindowsLoaderReload`、`dllUnloadEvidence: WindowsLoaderSecondShutdown`；`rl/Editor.log` 记录 `module entry 1 -> 2, class rebuilt in place, generation 6 -> 7, pending tasks=0` 与 `DLL reloaded and class re-registered`，第二次 shutdown 后 `Windows loader confirmed DLL absent`，`Result={Success}` 与 `1 tests performed`。现有 `Shutdown` 隔离回归同轮通过（`RO-b4939600dc904fba93606584f45708ae`，`dllUnloadEvidence: WindowsLoader`）。
- **边界：** 仅 Win64 / UE 5.8.4 Development Editor；PIE smoke 不是 175 项队列的一部分；Reload 是隔离进程证据，不是热重载证据。`M4-06` 关闭不代表 G2/G3 放行；`M5-05` 已按 Win64-only 范围收口，`M6-01`～`M6-06` 仍开放。

### 统一验收（2026-12-14，Win64 / UE 5.8 Development Editor）

- **构建与投放：** `RurealExampleEditor Win64 Development` 构建成功，强制刷新 UHT 后生成 562 个分片（9487 类、11816 函数、20 结构体），最终投放 `rureal_template-67e8f1d26f8608ac.dll` 与 Development/Editor 清单；175 项最终复核见 `Saved/Logs/RurealUnifiedValidation20261214M406Final2.log`。
- **宿主无关 Rust：** `cargo test --locked --workspace` **548 passed / 1 ignored（36 suites）**；`cargo fmt --all -- --check` 通过。
- **Editor 全量：** `Saved/Logs/RurealUnifiedValidation20261214Final.log` 发现并执行 **175 项，175 项 `Result={Success}`**，队列汇总 `...Automation Test Queue Empty 175 tests performed.`；最终复核 `Saved/Logs/RurealUnifiedValidation20261214M406Final2.log` 仍为 175/175、无 `Result={Fail}`。覆盖 `Interop.TypedThunk.{ArrayFrame,Containers}`、`Interop.RpcCallspaceExclusions`、`Interop.OwnedRpcCallFrame`、`Interop.DelegateBindingSignature`、`Interop.DelegateRemoval`、`Interop.NativeDelegate{Signature,Removal,EndpointLifecycle}`、`Runtime.ScriptClassParentDispatch`、`Runtime.ScriptInheritanceGeneratedParent`、`Runtime.ScriptParentCallNativeEvent`、`Runtime.SCS.{RootMatrix,DefaultRootReplacement,InheritedClassChange,MultiPIEInstances,NativeOverrideWithoutScs,GeneratedInstanceReinstance}`、`Runtime.FieldNotifyAdapter{Safety,InterfaceRejection}`、`Async.CancellablePerInstance`、`Runtime.PIESubsystemActivation`、`Runtime.SubsystemLifecycleActivation`、`Runtime.DeveloperSettingsRegistrationAndIni`、`Runtime.EditorPlacementRefresh`、`Runtime.EditorScriptTypeMenuRefresh`、`Runtime.EditorScriptBlueprintRecompile`、`Replication.{LifetimeConditions,RpcDeclaration,SubobjectLifecycle,SubobjectProperties}`。
- **三进程网络（独立场景）：** 同一构建上七个场景全部 PASS：`Validation`（`RR-1e33032aad2e4693ad95806fcb249157`）、`Delivery`（`RR-549c79ecd66643a9b4f1d310789882dc`）、`Conditions`（`RR-4212d706f06f4ed0943ff54337ac85c8`）、`Loss`（`RR-6548963a3fec4ebbb8f753b2c5f7b606`）、`Disconnect`（`RR-b4f6fb67c4e044cc995c8ba1491c2adb`）、`ComponentSubobjects`（`RR-d6f334c2cb7f4a81b3dce53e7ff05287`）、`DeclaredRpc`（`RR-858b545a1224413484b249d3e35a1d12`）。每个场景有独立运行 ID、READY/PASS、配对的 LOCAL/RECEIPT/REMOTE 回执。
  - **`Validation` 通过：** owner 1 的一次性连接只发送一次无效 `Receipt`；服务器记录 `Rureal RPC 'Receipt' failed validation`，该探针 `ReceiptCount` 保持 1，UE 以 `ObjectReplicatorReceivedBunchFail` 关闭连接；owner 2 的干净连接完成有效 step 2 回执，验证 owner-only 与 multicast 传递，非所有者探针保持零计数。拒绝发生在一段一次性连接上，幸存校验发生在另一进程的另一条连接上。
- **真实 DLL 卸载 × World 销毁交叉：** `Rureal.Isolated.ScriptModuleUnload.Shutdown` 在隔离 UE 5.8 Editor（BuildId `55116800`，PID `14160`，退出码 0）通过，证据根 `C:\Users\TrifingZW\AppData\Local\Temp\RO-bb62569704c746659f65ed937f168920`；`su/result.json` 为 `status: Passed`、`dllUnloadEvidence: WindowsLoader`，`su/Editor.log:2233-2234` 记录 `World -> DLL -> World, pending callbacks=0, resident releases=5, Rust replies=2` 与 `Windows loader confirmed DLL absent`，`:2239` 为 `Result={Success}`、`:2243` 为 `1 tests performed`。该用例不是 PIE 会话证据，也不覆盖热重载后再次注册。
- **内容 catalog 独立夹具：** `Invoke-RurealContentCatalogFixture.ps1` 在 Win64 / UE 5.8.4 / Development 下实跑通过，证据目录 `C:\Users\TrifingZW\AppData\Local\Temp\RurealCat07`；`catalog-evidence.json` 为 `status=Passed`、`cookRequested=true`，sidecar SHA-256 为 `ce06fad94ac5dbfd58e4f2101119e925d780096e0d6e33c086f908629cc915a6`，133 条文件摘要一致。四阶段 `baseline`/`add`/`rename`/`delete` 共 12 次 `generated`、12 次 `unchanged`，冲突 Tag/通道/Profile 均保留旧字节，`40`–`44` 负控全部命中，四阶段 Cook 与 Game 探针均 PASS；夹具内 `content`/`content_catalogs`/`content_catalog_compile` 为 6/5/6 通过、0 失败。
- **本轮修复（均由统一构建与上述运行复验）：** `FUNC_NetValidate` 只排除独立 `_Validate` 回调、保留已声明的发送函数；委托签名匹配排除无函数体的委托声明目标；`MatchesReflectedSignature` 文档同步；网络夹具独立场景化、multicast 载荷公式、`UActorComponent` 抽象替换为 `USceneComponent`、客户端退出后的服务器连接竞态、静态运行表和弱句柄清理；编辑器动作库刷新测试改为检查脚本派生 Blueprint 条目；子系统测试改为按实例计数；Lifetime/派生拒绝/覆盖准入夹具的保留名与日志计数修正；`GIsRequestingExit` 时跳过已关闭对象系统上的编辑器扩展/类绑定清理，保留热重载路径。
- **关闭项：** `M3-06`、`M4-03`（含委托绑定子项）、`M4-04`（含 SCS 根矩阵子项）、`M4-05` 主项与全部子项（七场景含 `Validation`）、`M4-06` 主项（真实 PIE smoke、真实 DLL 卸载/重载、可取消量子项）、`M5-04` 主项与 Gameplay Tags/碰撞/Cook 子项、`M5-05` 主项（Win64 Editor/Game；Client/Server 与 Editor Cook 按引擎/范围记录）。
- **仍开放：** `M6-01` 至 `M6-06`（分配/拷贝插桩、预算冻结、UnrealSharp 等价对照、三轮复核）。Mac/Linux/Arm64 为 `OutOfScope`，不是阻塞。上述结果不外推到其它平台、配置或 UE 版本，也不宣称 G3 完成。

### 本轮源码补齐（2026-12-14，第二轮，待统一验收）

本节只记录工作树新增或收紧的源码、夹具与文档，**不构成通过**，也不改变任何主项复选框。本轮未运行 Cargo、宏、UHT、UBT、UE Automation、K2/PIE、三进程网络、Cook/Package、性能基准、发布预检或三轮复核。

- **`M3-06` 调用入口**：`rureal-codegen` 新增 `FUNC_NET_VALIDATE` 常量并显式并入 `FUNC_NETWORK`；`rpc_entry` 在 `rpc-service` 之前拒绝带该位的验证回调（原因码 `rpc-validate:`），避免把 `_Validate` 函数生成为第二个可调用 RPC。新增 `generated_rpc_boundary` 反例、`rpc_targets_must_match_the_declared_callspace` 与 `CallBuffer::invoke_event/invoke_rpc` 路由回归；`RsTypedThunkLibraryTest` 扩展为逐条核对七个适配器的原节点标记与 flag/元数据；默认值夹具补布尔便捷入口与不可解释默认值保留显式参数。宿主 `InvokeRpc` 现也拒绝 `FUNC_NetValidate`，并在 RPC 边界用例中加入该反例。
- **`M4-03` 委托与派生**：`CanBindDelegateTarget` 与发布键 `MatchesTarget` 统一走 `URsFunction::MatchesReflectedSignature`，并拒绝静态、多播委托、非委托属性、未知/空目标与空函数名；移除/包含查询要求 `FScriptDelegate::IsBound()` 且只接受完全匹配的对象/函数对，未匹配保留原绑定。新增参数类型/方向、空指针函数名、未解析对与拒绝后保留绑定的正反例。Rust→Rust 派生、父链回滚、`invoke_parent` 与注册期拒绝的用例已核对，无需重写。
- **`M4-04` SCS/FieldNotify**：修正 `DescriptorValidation` 通用描述符缺少 `DeclaredInstanceState` 与成对回调导致“继承根替换”断言不可达的问题；补 `Packaged-Scs-Fixture.md` 的用例归属与 `NativeOverrideWithoutScs` 行；`FieldNotify-Adapter.md` 补类策略替换失效。其余根矩阵、默认根替换、继承类变化、多 PIE、重实例化用例已存在。
- **`M4-05` 复制/RPC**：实例条件探针补齐 `DeclaredInstanceState`、对象 ID 高 32 位序列号断言与“未声明钩子的 Custom 字段不进入复制布局”的负控；LifetimeCondition 映射补 `ReplayOrOwner`、`ReplayOnly`、`SimulatedOnlyNoReplay`、`SimulatedOrPhysicsNoReplay`、`SkipReplay`；新增非 Actor `Rureal.Replication.SubobjectProperties` 的 `FRepLayout` 往返；Rust 新增“成功查询不写回”。新增 `Build/Run-RurealNetworkFixture.ps1` 转发入口。本节记录的是补齐时状态；2026-12-14 已将三进程夹具独立场景化，提供 `Delivery`/`Validation`/`Conditions`/`Loss`/`Disconnect`/`ComponentSubobjects`/`DeclaredRpc` 开关，`WithValidation` 方向与拒绝后断线语义已由本轮 `Validation` 场景实测。
- **`M4-06` 异步/生命周期**：新增 `Rureal.Runtime.EditorScriptTypeMenuRefresh`（移除后从零重建 Blueprint 动作库并只广播一次放置变更）与 `Rureal.Runtime.EditorScriptBlueprintRecompile`（干净跳过、脏标记重建、完整重建）；`PIESubsystemActivation` 增加“PIE World 销毁不得反初始化编辑器 World”的断言。可取消动作、DeveloperSettings ini、World×模块卸载与排空用例已存在。
- **`M5-04` 内容 catalog**：`RsContentCatalogProbe` 改用计划中的 Tag/通道/Profile 名称直接查询实时注册表，替换为未注册名称分别返回 `41`/`42`/`43` 而非一律 `40`；新增容忍命令行引号/空白的计划读取。导出端与 `xtask` 的规范索引、重复槽位、畸形键拒绝、无变化不写与 `40`–`44` 失败码用例已存在。独立夹具仍只覆盖声明与结构，未运行。
- **`M5-05` 发布目标**：目标矩阵为每行新增 `cookPackageReason`、`coldStartReason`、`coldStartKind`（Editor 非打包、Server 专用服务器、Game/Client 打包客户端）；`Assert-RurealReleaseTargetMatrix` 增加 UBT 架构、冷启动种类与分步原因校验；`Test-RurealTargetSupport.ps1` 增加纯内存正反例（Server 冒用 Game、LinuxArm64 错平台、Mac arm64 缺子目录、库前缀、归档后缀、重复行等）；投放脚本独立复算运行目录并收紧库前缀/扩展。所有 Client/Server、Mac/Linux/Arm64 行仍为 `NotRun`。
- **`M6-01`/`M6-02` 基准与预算**：逐项核对后未发现源码缺口，未改动。现有基线覆盖十个同语义负载、冷/热分层、UnrealSharp/Blueprint 夹具、增量成本与预算 `requiredEvidence`；每调用分配/拷贝仍为空列，`compile_full_ms` 无隔离区间，`RustFastPath` 与部分 Blueprint 负载保留 `NotRun`。
- **`M6-03`/`M6-04` 调用计划与快路**：`read_utf8` 改用栈上探测缓冲，空串在确认帧存活后直接返回空 `String`，`with_utf8` 空串使用静态 `c""`；布局缓存 `insert` 增加目标/世代/上限校验，新增参数换序、长度分隔、方向、绑定身份、世代、上限与槽位冲突反例，`FrameReuseStats` 未启用返回 `None`；字符串批量补“每次一次 resize”计数。`Route`/`Stats`/`DirectOnly` 与显式直绑入口已存在，默认仍为 `Reflected`，零拷贝借用未开放。
- **`M6-05`/`M6-06` 文档与发布检查**：`Test-RurealReleaseContract.ps1` 新增“规范文档以外的已跟踪 Markdown 只允许镜像同一版本值且每键至多一行”的检查，并补正反例；`Abi-Contract.zh-CN.md` 与两份 README 同步该规则。三轮复核读取器、版本契约与模板步骤已存在。
- **统一验证时需确认的源码观察（2026-12-14 更新）**：`M3-06` 的 `_Validate` 形态与 `M4-05` 独立场景/`WithValidation` 已由本轮 175 项审计和七场景确认；`M5-04` 的三套 `--test` 已在独立夹具内以 6/5/6 通过；其余仍开放项为 `M6-01` 分配/拷贝插桩与 `compile_full_ms`、`M6-03` 的性能结论（legacy 布局缓存已加上界），以及 `M6-06` 三轮真实复核。历史运行 ID 与旧 `Saved/Rureal/NetworkFixture` 回执仍不在检出中，不能据此复核。

### 本轮源码交付（2026-12-14，待统一验收）

本节只记录工作树中的源码、夹具和文档，**不构成通过**。未运行 Rust/宏回归、Cargo/UHT、UE Automation、K2/PIE、双端网络、SCS、内容、性能基准、发布预检或三轮复核；对应的主项与下级复选框保持未勾选，待统一验证后按实际结果更新。

- **互操作与生成（`M3-06`、`M4-03`）**：`function_entry` 统一静态/CDO、实例、`ProcessEvent` 事件和 RPC 的接收者、返回槽与 callspace 检查；`rpc_entry` 增加 callspace/唯一目标一致性和静态拒绝，`rpc_exclusions` 保留完整身份与原因。七个 `RsTypedThunkLibrary` 适配入口、默认值便捷入口和通配/自定义 thunk 隔离均有生成器与编译夹具。Rust 脚本类之间的派生走 `DeclaredInstanceState` 分层实例、父链登记、逆序回滚和 `invoke_parent`；同名、跨种类遮蔽、旧分片、错误 Super 与非事件/RPC/委托目标在注册期拒绝。单播清除哨兵、精确移除、签名/方向校验和双 World 隔离有宿主与 Rust 回归。
- **UE 行为（`M4-04`、`M4-05`、`M4-06`）**：SCS 源码夹具覆盖多根/无根、默认场景根替换、继承组件类变化、多 PIE、原生覆盖无 SCS 与重实例化；FieldNotify 适配器补多类型、成对访问器、重入、失效策略与重复解绑。网络侧新增 `Rureal.Replication.{RpcDeclaration,LifetimeConditions,SubobjectLifecycle}` 与 Rust `replication.rs`/`replication_network.rs`，覆盖三方向 RPC 描述符、LifetimeCondition 映射、非 Actor 子对象的嵌套 Outer/销毁/tear-off 和实例级 custom condition；三进程结果仍待运行。异步与生命周期新增 `Rureal.Async.CancellablePerInstance` 和 `Rureal.Runtime.PIESubsystemActivation`；DeveloperSettings 有真实设置页与独立 ini 保存/回读夹具；类注册和热重载后刷新蓝图动作库、放置模式并重编译全部脚本蓝图子类。
- **交付与内容（`M5-04`、`M5-05`）**：内容 catalog 的生产导出与 C++/Rust 消费端同时拒绝非规范索引、重复槽位和畸形 Tag/Profile/键；独立夹具增加新鲜度/默认快照检查与 `40`–`44` 失败码负控。发布目标矩阵参数化 Win64/Mac/Linux/LinuxArm64，并补 LinuxArm64 的 post-build 投放；不改变任何 `NotRun`/`Unsupported` 认证状态。
- **性能与发布（`M6-01`–`M6-06`）**：基准报告记录 `RUREAL_FRAME_REUSE` 状态、直绑命中/尝试计数并拒绝把未归属快路活动混入通用行；预算工具输出 `requiredEvidence`，增量编辑必须成对提供并验证生成/编译确有变化。`CallBuffer` 增加数组批量数值/位载荷/对象读写（一次调整长度、逐项宿主校验，不借出 UE 存储），`fastpath::Route`/`Stats` 区分直绑、反射与回退。零拷贝借用、自动快路和收益结论仍以实测为前提，未启用。发布契约以版本声明为唯一来源并检查 Git 索引，三轮复核读取器只关联冻结证据；两者均未运行。
- **统一验证建议顺序**：`cargo test -p rureal -p rureal-codegen -p rureal-core -p rureal-macros -p rureal-sys -p xtask` → 新鲜 UHT 与 `xtask stage` → UE Automation（含 `Rureal.Runtime.EditorPlacementRefresh`、`Rureal.Runtime.PIESubsystemActivation`、`Rureal.Replication.*`、`Rureal.Async.CancellablePerInstance`、`Saved/Logs/RurealUnifiedValidation.log` 全量）→ 三进程网络 → SCS/内容/打包 → `Build/Scripts/Test-RurealReleaseContract.ps1` 与 `Test-RurealReleaseReview.ps1` → 性能基准与预算冻结。

### G2 最终审计（2026-12-10，Win64 / UE 5.8）

- **Editor 全量：** `Saved/Logs/RurealUnifiedValidation.log` 发现并执行 **144/144** 项，全部 `Result={Success}`（`...Automation Test Queue Empty 144 tests performed.`）。覆盖 `Runtime.FieldNotifyAdapter`（原生适配器注册 `URsFieldNotifyAdapterFixture` 并通过真实订阅/取值/写入）、`Interop.GeneratedNativeEventOverride`、`Interop.GeneratedReferenceDirectionDelegate`、`Interop.K2StructRefOutReturn`、`Async.RustDerivedSecondPIEIsolation`、`Runtime.ScriptClassRegistryReferences`、`Interop.GeneratedMapDelegate`、`Interop.GeneratedArraySetDelegate`、`Interop.GeneratedDelegateContainerAdmission`、`Interop.DelegateContainerFrame`、`Interop.NativeDelegateBindings.{Singlecast,InlineMulticast,SparseMulticast}`、`Interop.ParamOptional*/ParamElement*Checked`，`ContentSnapshot{Collision,Fixture,GameplayTags,PrimaryAssets,Publish,StringTables}`，以及本轮新增的 `Runtime.{SubsystemLifecycleActivation,EditorSubsystemActivation,TimerStateMatrix,AsyncLoadOutcomeStates,WorldModuleUnloadCrossing,ReflectableExtensionMatrix,ScriptClassParentDispatch,ScriptClassDerivationRejections}`、`Interop.K2ContainerOutputStaging`、`Interop.NativeDelegateEndpointLifecycle`。
- **网络夹具：** `ComponentSubobjects`（`eab5ffe456ce45d3af5efb81b48b6e5b`）、`DeclaredRpc`（`4d12727c25794e96b58229f7b8dbd9a6`）、`Disconnect`（`c408c0d4597d495d837d43b17ed98237`）、扩展 `Loss`（`8312f93cde1c4b47b780a12a01cd10ba`）、`Subobjects`（`92ca81dbe29443d999ab5739987b7dfa`）与 `SubobjectNotify`（`976fd5495ab14c2b989f9b7d9819d7d1`）均 `PASS`。
- **打包 SCS：** `D:/Evidence/RurealG2-M4-04-Dev3` 的打包回执 `A1B2C3D4E5F60718293A4B5C6D7E8F90.txt` 为 `PASS: packaged Rust SCS mesh root, inherited native root attachment, and local spring arm socket attachment`；`Startup.txt` 记录 `pending=5 → pending=0 failed=0 modules=1 [rureal_template]`。
- **真实内容三阶段：** `D:/Evidence/RurealM504Chain16/chain-evidence.json`（`rureal-content-probe-chain-evidence-v1`）`Status: PASS`，`baseline`/`rename`/`delete` 三阶段均 `PASS`（`CaptureRunId 11112222333344445555666677778899`），各阶段 `PrimaryAssets.tsv`、`StringTables.tsv` 与三份打包探针回执齐全。
- **Win64 发布流水线：** `D:/Evidence/RurealM505Final3/release-pipeline-evidence.json`（`schemaVersion 2`，`result: Passed`）：Editor/Development、Game/Development、Game/Shipping 构建 `Passed`；Game Development/Shipping 的 Cook/Package 与冷启动均 `Passed`（`contentProbe: NotRun`）。Editor/Shipping 为 `Unsupported`（`Unreal Engine does not support the Editor Shipping configuration.`）；`Client`、`Server`、`Mac`、`Linux`、`Arm64`、Editor Cook/Package 与冷启动均在范围外 `NotRun`。
- **结论：** G2 的 Win64/UE 5.8 硬门槛（打包 SCS、真实内容三阶段、Win64 clean pipeline）与本轮 144 项 Editor 审计均已完成，G2 第四轮记录的「未运行」项已被上述证据取代。仍开放的能力见 §2 未勾选项：`M3-06` CustomThunk/通配类型安全适配器与非原生 RPC 返回/出参；`M4-03` Rust 继承 Rust 与双端委托生命周期；`M4-04` 多根/无根、默认场景根替换、组件类变化与多 PIE SCS；`M4-05` Rust 声明 RPC 的 typed call-site wrapper 与 custom condition 实例钩子的双端结果；`M4-06` 真实 PIE 子系统、真实 DLL 卸载交叉与 DeveloperSettings ini 回读；`M5-04` GameplayTags/碰撞 catalog 独立夹具与 Cook 后查询、新增/冲突；`M5-05` Client/Server 与 Mac/Linux/Arm64；以及 `M6` 性能与同目标 UnrealSharp 行为差集。**2026-12-14 统一验收已关闭 `M3-06`、`M4-03`、`M4-04`、`M4-05` 主项与全部子项（含 `Validation`）、`M5-04` 主项、`M4-06` 主项（专用 PIE smoke 与完整卸载后 `Reload` 均通过），以及 `M5-05` 的 Win64-only 范围（Win64 Client/Server 与 Editor Cook/Package 按引擎/范围记录，非 Windows 平台 `OutOfScope`）；仅 `M6-01`～`M6-06` 开放。**（此结论保留 2026-12-10 的历史验收状态；其中 CustomThunk/通配适配器、脚本 RPC 包装器、实例级 custom condition、`Validation` 一次性连接、真实 PIE smoke 与隔离 Reload 均已在 2026-12-14 完成统一运行。）

### G2 第四轮并行实现与验收（2026-12-09）

- Rust 24 套、411 项通过；Editor `Saved/Logs/RurealG2Round4Final.log` 加载 `rureal_template-3419ae16891ba4cd.dll`，126/126 通过。新增 `GeneratedArraySetDelegate`、`K2StructWritebackFailure`、`K2InterfaceMessageTargetInvalidation`、`RustDerivedWorldStreamDestroy` 实际执行。**本轮 126 项为历史记录，已被上方 G2 最终审计的 144 项取代。**
- **`M4-04` 已验收：** `rureal.MigrateScsOverride` 重建 `/Game/BP_Test` 继承覆盖并保存（`rewritten=1 saved=1`）。临时禁用 UnrealSharp 后完成 Win64 Development Game Cook/Package（`D:/Evidence/RurealG2-M4-04-Dev3`）；打包探针回执 `A1B2C3D4E5F60718293A4B5C6D7E8F90.txt` 为 `PASS`。
- 网络 `Loss` 已通过（`Saved/Rureal/NetworkFixture/8696bc1d389a4edd8bab0d3068ac92f2`），修正为用 `NetEmulation` console command 而非不存在的 cvar。`Subobjects`、`SubobjectNotify` 仍为此前通过记录。
- 隔离 5/5（`RO-54a385d32eab492488471a29f0f818d5`、`RO-98550925135444f5b6fef97c63a448b7`）。
- ~~未运行：打包 SCS 探针、真实资产三阶段/Cook、Game 打包冷启动。~~ **已被 2026-12-10 最终证据取代：** 打包 SCS 探针 `D:/Evidence/RurealG2-M4-04-Dev3` 通过；真实资产三阶段/打包探针 `D:/Evidence/RurealM504Chain16` 通过；Win64 Game Development/Shipping Cook/Package/冷启动 `D:/Evidence/RurealM505Final3` 通过。

### G2 第三轮并行实现与验收（2026-12-09）

- Rust 24 套、404 项通过；Editor `Saved/Logs/RurealG2Round3Final.log` 加载 `rureal_template-7fdf6f2340120dc4.dll`，123/123 通过。新增 `GeneratedArraySetDelegate`、`K2MapReverseSlot`、`K2InterfaceMessageWorldIsolation`、`RustDerivedCancellableAction` 实际执行。
- 网络新增 `SubobjectNotify` 通过（`Saved/Rureal/NetworkFixture/e0bd5f2e01ec43859394e6a837d3713c`）；`Subobjects` 通过（`Saved/Rureal/NetworkFixture/a46fac90325f43ba9a5e16b426e6cb42`）。
- 修复本轮编译/测试：`ReflectionNames` 手写 `Default`；异步测试改为派生类 friend 调用；`array-set-delegate-fixture` 路径与类名一致；K2 双 World 测试改为确认 Actor 已脱离被销毁 World，而非依赖 GC 时序。
- 未运行：打包 SCS 探针、真实资产三阶段/Cook、Game 打包冷启动。此为第三轮历史状态，后续已由 G2 最终审计关闭。

### G2 第二轮并行实现与验收（2026-12-09）

- Rust 23 套、395 项通过；Editor `Saved/Logs/RurealG2Round2Full.log` 加载 `rureal_template-70e53f2dc36de148.dll`，119/119 通过。新用例 `GeneratedDelegateContainerAdmission`、`NativeEventOverrideDispatch`、`ScriptFunctionSlotValidation`、`WorldStreamCancellationReentry` 实际执行。
- 隔离 5/5（`RO-f189d9ed40d144a59c327d854827f7ca`、`RO-5eb9ab862b154503a388c3d89cf4efd2`）；网络 `Subobjects` 通过（`Saved/Rureal/NetworkFixture/a46fac90325f43ba9a5e16b426e6cb42`）。
- 未运行：打包 SCS 探针、真实资产三阶段/Cook、Game 打包冷启动。此为第二轮历史状态，后续已由 G2 最终审计关闭。

### G2 并行源码统一验收（2026-12-09，Win64 / UE 5.8 Development Editor）

- **Rust：** 22 套、391 项通过；新生成编译、默认值、访问器预检和反向容器输出回归均在列。
- **Editor 全量：** `Saved/Logs/RurealG2BatchFinal.log` 实际加载 `rureal_template-9162a7a3f7c20fad.dll`，发现并执行 115 项、全部成功；含生成委托引用槽、反向容器输出、双 World 委托隔离和多 PIE World 隔离。
- **网络：** `Conditions` 三进程场景通过（`Saved/Rureal/NetworkFixture/6ba1b56ec52443d99dc123e58f178db2`），修正了脚本对非所有者 custom 计数的错误期望。此前 `Delivery` 与 `Validation` 仍为通过记录。
- **未验收：** 打包 SCS 探针、真实资产三阶段、Win64 Game Cook/Package 冷启动和性能未运行；对应条目保持开放。**（2026-12-10 更新：前三项已由 G2 最终审计关闭；性能仍开放。）**

### G2 并行源码（待统一验收）

- **`M3-05`：** 新增生成编译回归，覆盖生成单播委托的 Object/Class/Interface 在 In、ConstRef、InOut、纯 Out 的槽与输出读取，多播／稀疏仅输入，以及引用返回、引用容器、多播 Out 等明确拒绝。仅测试源码。
- **`M3-06`：** 普通调用默认值 `CPP_Default_*` 枚举名／数字可无歧义解析为便捷入口；未知、歧义、`TEXT` 和无法解释的表达式仍保留显式参数。新增加固集成测试。
- **`M4-01`：** 宏与 `xtask check` 共用访问器形状静态预检（实例函数、getter 无参非空返回、setter 单参数无返回）；跨文件／反射类型仍由宿主解析。
- **`M4-02`：** 新增反向调用容器可变引用、纯出参和数组返回值同时暂存，以及返回数组晚失败时不发布三者的真实 `ProcessEvent` 回归。
- **`M4-03`：** 新增双世界、双所有者委托绑定／解绑／失效目标隔离回归，覆盖重复绑定、删除顺序、单播清除哨兵和跨 World 不干扰。
- **`M4-04`：** 新增打包进程 SCS 探针，检查脚本 Actor 的网格根、SCS 弹簧臂和 socket 挂接，并写每运行回执。需要下次 UHT 生成。
- **`M4-05`：** 三进程夹具新增 `Conditions` 场景：两个同类实例的不同 dynamic／custom 条件、所有者与非所有者预期值和精确计数。
- **`M4-06`：** 新增多 PIE World 隔离回归：多 World 时隐式选择回退、定时器跨 World 拒绝、销毁只释放本 World 载荷。
- **`M5-04`：** 强化真实资产三阶段采集链：拒绝全零 run ID、回读前置阶段、保留 Map ID 恒定、重复／额外表行和预置 ID 复用。
- **`M5-05`：** 冷启动证据入口新增可选打包内容探针，按 phase 匹配 `PASS:` 回执；无回执、无效参数或阶段不符分别报告 `NotRun`／`Blocked`／`Failed`。
- **状态：** 以上为源码和夹具，本轮未运行构建、测试、UHT、网络、Cook 或冷启动。需先统一验证，再勾选对应条目。**（2026-12-10 更新：相关条目已由上方 G2 最终审计逐项勾选或保留开放。）**

### G2 进行中：真实网络（2026-12-09，Win64 / UE 5.8 Development Editor）

- 三进程夹具的 `Delivery` 和 `Validation` 均返回 `PASS`，覆盖可靠 Server/Client/Multicast、owner-only 与无条件 RepNotify、非所有者排除、精确次数、原生校验拒绝和零实现进入。
- **未完成：** G2 的内容快照／Cook、Development 与 Shipping 打包冷启动、联网剩余边界及同目标 UnrealSharp 行为差集验收。G3 尚未开始。**状态更新（2026-12-10）：** 内容快照／Cook 与 Development/Shipping 打包冷启动已由上方 G2 最终审计关闭；联网剩余边界、差集验收与 G3 仍开放。

### G1 放行（2026-12-09，Win64 / UE 5.8 Development Editor 首发目标）

- **证据：** 宿主无关 Rust 21 套、384 项通过；强制刷新 UHT、重建并投放成功。`Saved/Logs/RurealG1FinalAll.log` 确认实际加载 `rureal_template-3257949d984c0126.dll`，发现并执行 112 项、全部成功。四项所有权隔离用例通过（`%LOCALAPPDATA%/Temp/RO-5f5fa1756df346aab084613b31d7d3ba`）；`ScriptModuleUnload` 通过（`%LOCALAPPDATA%/Temp/RO-feab4e825a66465082e212737a254f71/su/result.json`，`dllUnloadEvidence: "WindowsLoader"`）。
- **放行范围：仅 Win64 / UE 5.8 Development Editor 首发目标。** `M1-02`、`M2-01`、`M2-06` 及其已列子项已按上述证据勾选。M2-01 的 `Nullable`、借用、所有权和释放列仍为描述性契约，未添加运行时契约指纹；M2-06 的生成期键／元数据约束与宿主实况布局检查为分层补充，不属于对同一输入的不同准入结论。
- **未包含：** 双端网络、真实资产采集、Cook/Package、打包冷启动、其他平台或配置、性能预算和 G3。这些不因本放行而通过，下一阶段为 G2。

### G1 第六轮收敛与最终候选（2026-12-09，Win64 / UE 5.8 Development Editor）

- **构建与全量：** 宿主无关 Rust 21 套、376 项通过。修复生成源码编译夹具的并行临时目录碰撞后，并行复跑稳定。强制刷新 UHT、重建和投放成功（`Saved/Logs/RurealG1DefaultsBuild.log`）。`Saved/Logs/RurealG1FinalFull.log` 确认实际加载 `rureal_template-a8b8efafcc65f1b0.dll`，发现并执行 109 项、全部成功。
- **`M2-01` 载荷 SSOT：** 组件、枚举值、结构字段、类型、路径段、访问路径、调用上下文、擦除值、属性值节点、扩展记录和模块信息均已迁入 `script_descriptors.inl`；除已记录的描述符头部外无手写载荷镜像。新增字段默认值行恢复 `SubtreeSize = 1` 与 `SchemaVersion = 1`，避免聚合初始化叶子节点非法；尺寸、对齐、偏移及 ABI 24/9/6 不变。
- **`M2-06`：** K2 新增 `Rureal.K2ConstRefReverse`，用真实 `URsFunction`、真实 Rust 绑定和真实 Blueprint 图验证 `const_ref` 输入可见、调用方不写回、后续节点继续执行。生成回写门禁与真实 DLL 卸载证据同时通过。
- **隔离复验：** 四项所有权用例通过（`%LOCALAPPDATA%/Temp/RO-9cb0484a22c4421d9e32a6ad1438579c`）；`ScriptModuleUnload` 通过（`%LOCALAPPDATA%/Temp/RO-7a13d528e37541a9bc37c99f0c79b6a6/su/result.json`，`dllUnloadEvidence: "WindowsLoader"`）。
- **待放行审计：** 生成委托的引用槽预检已由 `MatchFrameReference` 路径实现，但需确认其正反例证据是否足以按原标准勾选；其余路径不再有已知手写描述符载荷。未启动 G2 或 G3。

### G1 第五轮并行实施与复验（2026-12-09，Win64 / UE 5.8 Development Editor）

- **最终构建与全量：** 宿主无关 Rust 21 套、376 项通过；强制刷新 UHT、重建和投放成功（`Saved/Logs/RurealG1PayloadRebuild.log`）。`Saved/Logs/RurealG1PayloadFull.log` 确认实际加载 `rureal_template-ac81f552e144acc7.dll`，发现并执行 108 项、全部成功，含 `Rureal.DescriptorPayloadRejections` 和 `Rureal.K2ReferenceDirection`。
- **`M2-01` 载荷：** 元数据、参数、函数和属性描述符载荷已由 `script_descriptors.inl` 同源生成；注册先校验计数与指针配对、元数据表、创建/销毁回调配对和 `Validate`/`WithValidation` 配对，再读取嵌套数据。仍有组件、枚举值、结构字段、类型、路径、调用上下文、擦除值、属性值节点、扩展等手写载荷。
- **`M2-06` 方向：** 反向调用按共享方向码一次分类，K2 纯出参以空目标步进，`inout` 走调用方地址，`const_ref` 和仅 `ReferenceParm` 不写回；`K2ReferenceDirection` 用真实反射函数和真实 K2 图验证 `inout` 从 41 写回 42。脚本夹具仍不产生 K2 `const_ref` 组合。
- **隔离复验：** 四项所有权用例通过（`%LOCALAPPDATA%/Temp/RO-f27d18ec6b484a82a0062bee21520863`）；`ScriptModuleUnload` 通过（`%LOCALAPPDATA%/Temp/RO-89f732394d01436c96c29accf2d32abf/su/result.json`，`dllUnloadEvidence: "WindowsLoader"`）。
- **放行结论：G1 仍开放。** 其余手写载荷及指针释放责任尚未全部并入共享 schema，K2 `const_ref` 尚无端到端覆盖。未启动 G2 或 G3。

### G1 第四轮并行实施与复验（2026-12-09，Win64 / UE 5.8 Development Editor）

- **最终构建与全量：** 宿主无关 Rust 21 套、376 项通过；强制刷新 UHT、重建并投放成功（`Saved/Logs/RurealG1WritebackBuild.log`）。`Saved/Logs/RurealG1WritebackFull.log` 确认实际加载 `rureal_template-8821083ff3c56b3b.dll`，发现并执行 106 项、全部成功，含新的 `Rureal.Interop.GeneratedCallbackWritebackInvalidation`。
- **`M2-01` 描述符头部：** `script_descriptors.inl` 同源声明五类顶层描述符的固定头部与正文，生成 Rust 和 C++ 布局并强制 ABI 家族与精确尺寸；原生注册先复制 8 字节头部，匹配后才读正文。参数描述符载荷也已迁入同一 schema，48 字节、对齐 8，字段偏移和可空/借用规则有源码测试。函数、属性、组件、元数据、类型、路径、调用上下文等载荷仍手写，指针字段的完整所有权与释放责任尚未全部收敛。
- **`M2-06` 生成回写：** thunk 在进入后、首次写回前比较反射代际，变化则返回 `RESULT_INVALID_ARGUMENT` 且不触碰参数/返回槽；宿主在 `DispatchRust` 前后再次核对，变化时跳过所有拷贝回写。`GeneratedCallbackWritebackInvalidation` 验证稳定代际发布两个输出，在途失效时两者保留调用方旧值且函数体仍执行一次。无新上下文字段或 ABI 变化。
- **真实卸载复验：** `Rureal.Isolated.ScriptModuleUnload.Shutdown` 再次通过；`%LOCALAPPDATA%/Temp/RO-f21b0c843df946c69c1837d5f3678402/su/result.json` 为 `Passed`、退出码 0、`dllUnloadEvidence: "WindowsLoader"`。原四项隔离用例也通过，回执位于 `%LOCALAPPDATA%/Temp/RO-3ee4a3be751a4c8b81aa6344264a9a36`。
- **放行结论：G1 仍开放。** 尚需把其余描述符/指针载荷及释放责任并入共享契约，并统一 K2 步进与反向回写的方向规则；本轮未启动 G2 或 G3。

### G1 第三轮并行实施与复验（2026-12-09，Win64 / UE 5.8 Development Editor）

- **最终构建与全量：** 宿主无关 Rust 21 套、370 项通过；强制刷新 UHT、重建并投放成功（`Saved/Logs/RurealG1RemainingBuild.log`）。`Saved/Logs/RurealG1RemainingFull.log` 确认实际加载 `rureal_template-f51e00be7b2b680b.dll`，发现并执行 105 项、全部成功，含 `Rureal.Runtime.ModuleExportResolution`、`ScriptEnumPropertyContainers` 和 `OwnedContainerEventInvalidation`。
- **`M2-01` DLL 导出：** `module_exports.inl` 同源生成七个导出符号、签名、调用约定、查找阶段及必需性；宿主先核对 ABI 探测，再按同一行解析其余导出。`ModuleExportResolution` 通过，ABI 6 和旧线格式不变。这不是任意同版本 DLL 的签名证明，也不覆盖描述符正文和全部载荷。
- **`M1-02` / `M2-06` 容器形状：** 生产 UHT 快照不包含运行时 Rust `#[uenum]`，因此未改生成引擎镜像和原生开放枚举。脚本属性受检读取先用新可选绑定核对容器种类、Map 键值、注册枚举身份及 Optional 状态；合法空容器与 `Some(None)` 成功，错误形状、身份或路径失败。真实 UE 专项通过。
- **`M2-06` 真实卸载：** 新增 `Rureal.Isolated.ScriptModuleUnload.Shutdown`。隔离进程经正常清单加载专用 Rust DLL，调用公共 `Shutdown()` 后检查脚本类已不存在、保留的反射函数绑定已清空，并由 Windows 加载器确认 DLL 不在进程中。回执 `%LOCALAPPDATA%/Temp/RO-5ef938c69122477486f3dd020be2ef28/su/result.json` 为 `Passed`、退出码 0、`dllUnloadEvidence: "WindowsLoader"`。该用例不调用旧地址，也不覆盖生成 Rust 回写或双端网络。
- **隔离复跑：** 原四项均通过，回执位于 `%LOCALAPPDATA%/Temp/RO-8285b3b817454be38128d2c85c5c66d9`。
- **放行结论：G1 仍开放。** 描述符固定头部与正文仍未由单一契约派生；剩余跨 DLL 载荷的布局、可空性、借用和释放责任尚未全部核验；生成 Rust 回调在在途失效后的回写拒绝证据仍缺。未启动 G2 或 G3。

### G1 第二轮并行实施与复验（2026-12-09，Win64 / UE 5.8 Development Editor）

- **最终构建：** 宿主无关 Rust 21 套、370 项通过；强制刷新 UHT 并重建、重新投放成功（`Saved/Logs/RurealG1ClosureReviewBuild.log`）。`Saved/Logs/RurealG1ClosureReviewFull.log` 确认实际加载 `rureal_template-7ef9de11da70724d.dll`，发现并执行 104 项、全部成功。四个隔离用例复跑通过，回执位于 `%LOCALAPPDATA%/Temp/RO-47086290a3ce4d9a8fbb981352b06951`。
- **`M1-02` 脚本枚举属性：** 宏生成的脚本属性同步经可失败读取导入含脚本枚举的 Array、Map、Set。`Rureal.Runtime.ScriptEnumPropertyContainers` 在真实 UE 属性上验证了声明零值和空容器可用、未知判别值或叶读取失败拒绝进入 Rust 函数体且不发布输出。不把该用例算作反射镜像 getter、空容器叶类型检查或 Optional 路径状态的证据。
- **`M2-01` 宿主表：** `host_abi.inl` 同源生成宿主表、入口前缀和宿主回调签名及必需性，ABI 6 布局不变。入口校验版本、尺寸、对齐及必需回调，Rust 同步复制元数据字符串；不证明剩余 DLL 导出和描述符均由同一契约生成。
- **`M2-06` 前向调用：** 普通生成调用复用活帧容器匹配，首个写入前检查输入、纯出参和返回值；模拟宿主验证错型不写入、不分派并释放帧。生成器明确排除缺失保真键编码的 FName 哈希槽。`Rureal.Interop.NativeInterfaceInvocation` 验证实际原生接口分派及不兼容接收者拒绝；`Rureal.Interop.OwnedContainerEventInvalidation` 验证真实事件在途失效拒绝发布、退出后旧令牌移除及新帧仍可用。这不是生成 Rust 回写或真实 DLL 卸载证据。
- **放行结论：G1 仍开放。** 剩余描述符和导出的共享 ABI 契约、反射镜像与容器特殊位置的检查、以及真实模块卸载后的回调失效尚未完成或验收。本轮未启动 G2 或 G3。

### G1 并行实施与复验（2026-12-09，Win64 / UE 5.8 Development Editor）

- **最终 Rust 与 Editor：** 宿主无关 Rust 21 套、365 项通过；`Saved/Logs/RurealG1ParallelReviewBuild.log` 记录强制刷新 UHT 后的构建。`Saved/Logs/RurealG1ParallelReviewFull.log` 确认实际加载 `rureal_template-782f049afa6a7c03.dll`，发现并成功执行 101 项，含宽整数、枚举默认值、拥有式帧容器叶类型和真实字节枚举槽分派的回归。
- **隔离运行：** 四项均通过，日志及结果见 `%LOCALAPPDATA%/Temp/RO-3164f5858bbe46fe84da21a916bae8df`。这不是在途调用和真实模块卸载的综合寿命证明。
- **前向准入：** 生成器与宿主共同使用 `script_types.inl` 的可脱离标量叶规则；不能脱离成拥有式帧的引用容器不生成调用。新鲜 UHT 快照将 `URadialForceComponent::AddObjectTypeToAffect` 的 `TEnumAsByte` 槽导出为 `uint8`，原生专项验证一字节槽并实际分派；没有直接从 UE 执行该生成 Rust 包装器。字节结构体复制的生成方法显式为 `unsafe`，需要调用方证明布局、位有效性和复制语义。
- **放行结论：G1 仍开放。** 宽整数 `Number` 通道的缺口已关闭；仍须收口不可失败的脚本枚举容器读路径、统一其余跨 DLL 载荷及所有权契约，以及补齐前向容器预检、跨层准入与在途调用/模块卸载寿命证据。未启动 G2 或 G3。

### G1 既有验收：host ABI 6（Win64 / UE 5.8 Development Editor）

- **Rust 与完整 Editor 运行：** 宿主无关 Rust 21 套、346 项通过；`entry_handshake` 验证 ABI 5 宿主表和仅有固定头部的短表返回 ABI 不匹配，且不调用宿主回调。项目 `Saved/Logs/RurealG1PublishedBindingsBuild.log` 记录构建成功。`Saved/Logs/RurealG1PublishedBindingsFull.log` 记录实际加载 `rureal_template-fb453e0be8ddc3ee.dll`；带受限字段及独立绑定夹具运行 `Automation RunTests Rureal`，发现 97 项，97 项均记录 `Success`，队列汇总确认执行 97 项。包括 `WideNumberWrite`、`NumericEnumWrite`、`ForwardFrameTypedLookup`、`LoadedRequiredTypedBind.MissingRegistration` 和 `LoadedRequiredTypedBind.SameSizeRegistrationMismatch`，以及关联容器、位域、Optional 和帧代际回归。
- **最终隔离 4/4：** `%LOCALAPPDATA%/Temp/RO-2b3ffb321176426ba437657adf572ae3` 中的 `ia`（闲置容器帧关闭）、`qc`（描述符队列取消）、`qs`（队列成功编译）、`er`（失败入口回滚）的 `result.json` 均为 `Passed`、退出码 0。队列和回滚用例不证明该 DLL 已经由宿主成功卸载。
- **真实旧 DLL 反例：** `%LOCALAPPDATA%/Temp/G1-7cb23492f3f5422c85407a5a1fbf7ada/Editor.log:1649` 记录 ABI 6 宿主在查找或调用入口前拒绝 `rureal_template-1f90f8e5006ce779.dll`（ABI 5）；下一行报告加载 0 个模块。进程 100 秒后由外部停止，只计作观察到拒绝，不计作正常退出的冷启动或自动化通过。
- **放行结论：G1 未关闭。** `M1-02` 仍有已发布 `Number` 选择器接受安全区间的宽整数；`M2-01` 仍缺统一载荷/所有权契约及完整的必需/可选策略派生；`M2-06` 已移除裸属性数组借用，但仍缺端到端共享准入和未覆盖路径的寿命证据。没有把本次结果外推到联网、Cook/Package、打包冷启动、其他目标或性能预算。

### G1 统一验收（历史：2026-12-08，Win64 / UE 5.8 Development Editor）

- **最终源码：** 宿主无关 Rust 21 套、346 项通过。修复 `#[ufunction]` 为 `&mut String` 生成不可变局部变量的问题；纯出参仍不读取输入。`ScriptStructBlittable` 改为有明确布局与位有效性要求的 `unsafe` 契约，`Copy` 和 `#[ustruct]` 不再自动准入；不透明 `FInstancedStruct` 宿主快照不得直接写回。旧 `Number` 写入在超出安全整数范围、非有限值或小数时拒绝 `i64/u64`，且不改变旧值或 Optional 状态；全宽值继续走 `Bits`。
- **构建与全量运行：** 强制刷新 UHT、重建并投放受限字段夹具成功，见项目 `Saved/Logs/RurealG1FinalBuild.log`。最终 Editor 进程实际加载 `rureal_template-077eeab6333ae825.dll`，`Saved/Logs/RurealG1FinalFull.log` 记录 95 项实际执行、95 项成功，含生成反向容器引用、Array/Map/Set 返回、K2 输出暂存、空容器检查、同宽异型键拒绝、GC 帧失效及 `Rureal.Interop.WideNumberWrite`。
- **隔离运行：** 最终 Editor 与独立 Rust 夹具 DLL 的四项用例均通过：闲置帧关闭、描述符队列取消、队列成功编译、失败入口回滚。隔离启动器缩短临时缓存路径；队列成功夹具在隔离进程先关闭空 Editor 宿主，再将进程级帧钩子交给测试宿主。最终回执目录为 `%LOCALAPPDATA%/Temp/RO-58b69cd592f24fd29d20ede5d7c9b9d3`，各用例有独立日志和 `result.json`。
- **放行结论：G1 未关闭。** `M1-02` 的旧宽整数 Number 读取仍可能舍入，通用枚举写入尚未统一验证存储与值域；`M2-01` 的同宽反例覆盖精确键缺失拒绝，不等于生产查找验证完整的签名、布局与所有权；`M2-06` 的裸属性数组切片仍是由调用方承担寿命责任的 `unsafe` 路径，不能用持有式调用帧的证据证明其可跨 UE 重入。第三至第十四批中适用上述目标和用例的行为已执行；联网、Cook/Package、冷启动和基准不在本次结果中。

### 第十四批源码（统一验收范围见上）

- **`M1-02` / `M4-02` 反向空标量容器：** 空 Array、Map、Set 在返回前也核对其受支持的标量或枚举叶类型与 Optional 形状。新键 `CheckParamElementScalarSchema` 只查询反射元数据；类型、形状不符或缺少所需绑定时返回 `InvalidArgument`，不把错误槽位当作合法空容器。
- **`M1-02` / `M4-02` 非空容器中的未设置 Optional：** 标量和文本 Optional 元素在返回 `None` 前也执行叶类型及形状检查。匹配的未设置值仍读为 `None`，设置后的值继续走原载荷读取路径。已有键与类型准入保持不变；旧宿主缺少所需检查时拒绝相应读取。已补 Rust 回归源码，并扩充 `Rureal.Interop.ParamOptionalStateChecked` 和 `Rureal.Interop.ParamElementTextChecked`。
- **验收状态：** 本批未运行构建、测试、诊断或脚本。第三至第十四批待统一验收，G1 至 G3 仍开放。

### 第十三批源码（待统一验收）

- **`M1-02` / `M4-02` 反向空文本容器：** 反向读取 `String`、`FName`、`FText` 容器时，空容器原本不会执行逐元素类型检查。新版 Rust 通过独立的 `CheckParamElementTextSchema` 绑定核对实际叶属性及 Optional 形状；缺少绑定或类型不符时返回 `InvalidArgument`，而不是成功返回空容器。旧键、非空读取和类型准入不变。已补 Rust 空数组与 UE 空 Map 键值的回归源码；不覆盖标量空容器或非空容器中未设置的 Optional 元素。
- **`M4-04` FieldNotify 仍开放：** `Rureal.DescriptorRejections` 已覆盖脚本属性请求 `FieldNotify` 时的注册拒绝、专门诊断以及不发布该类。当前没有供 Rureal 使用的原生 `INotifyFieldValueChanged` 桥接，无法据此验证订阅、访问器和通知投递。本轮未新增重复用例，也未开放该能力。
- **验收状态：** 本批未运行构建、测试、诊断或证据脚本。第三至第十三批待统一验收，G1 至 G3 仍开放。

### 第十二批源码（待统一验收）

- **`M2-01` 同宽异型绑定：** `Rureal.Interop.LoadedRequiredTypedBind.SameSizeRegistrationMismatch` 经真实 Rust DLL 入口请求枚举注册键，夹具解析器只在正对照中解析参数字节数相同的结构体注册键，不把该地址交给 Rust，也不调用它。用例要求入口报告失败、不尝试替代键或裸名、不运行用户初始化。此用例不修改在线注册表，也不覆盖生产清单加载器。
- **`M4-05` RPC 校验拒绝：** 三进程联网夹具新增独立 `-Scenario Validation`。所有者通过既有 Rust `CallBuffer` 路径提交夹具定义的无效值；验收要求服务器记录一次校验拒绝、零次 RPC 实现进入，并取得非所有者的对照回执。所有者断线不作为通过证据。默认 `Delivery` 场景仍独立验收正向投递与非所有者排除。
- **验收状态：** 本批未运行构建、测试、联网脚本或 UE 进程。第三至第十二批待统一验收，G1 至 G3 保持开放。

### 第十一批源码（待统一验收）

- **`M2-01` 模块入口回滚：** `Rureal.Interop.LoadedRequiredTypedBind.OwnedClassEntryRollback` 在全新的未初始化宿主上执行生产 `RunModuleEntry`。实际 Rust DLL 提交有效的拥有式类描述符后返回失败；用例要求入队时类未发布且分配未归还，回滚清空队列并在 DLL 的失败入口关闭回调前恰好归还一次。仅开发自动化能访问私有测试入口，生产行为不变。[隔离启动器](../Build/Scripts/Win64IsolatedOwnershipTests.md) 以 `-Case OwnedClassEntryRollback` 选择该用例；DLL 保留至隔离进程退出，不覆盖生产清单加载或宿主管理的 DLL 卸载。
- **`M6-01` 字符串热调用：** [基准](../Source/RurealEditor/Private/Diagnostics/RsBenchmark.cpp) 增加原生 C++ 和生成 Rust 逆向跳板的 `FString` 值传入、原样返回对照。两侧走同一预热后的 `ProcessEvent` 路径，交替使用相同的非空 ASCII 和 Unicode 输入；计时外检查反射签名及往返结果，两侧检查都通过才报告该对照的耗时。不覆盖冷解析、UnrealSharp 对照或分配统计。
- **验收状态：** 本批未运行构建、测试、隔离启动器或基准。第三至第十一批待统一验收，G1 至 G3 仍开放。

### 第十批源码（待统一验收）

- **`M5-05` IoStore 归档核对：** [Win64 打包入口](../Build/Scripts/Win64CookPackageEvidence.md) 记录 `RurealTemplate/Content/Paks` 下 `.utoc`、`.ucas` 的归档相对路径和 SHA-256。[冷启动入口](../Build/Scripts/Win64PackagedStartupEvidence.md) 在 `-PackageReport` 模式下拒绝副本中缺失、额外、改名、空或内容变更的文件。旧报告仅在副本没有 IoStore 文件时可省略该清单；直接归档模式保持不变。此检查不验证 IoStore 的配对、格式或运行时读取。
- **`M2-01` / `M2-06` 隔离验收门槛：** [Win64 隔离启动器](../Build/Scripts/Win64IsolatedOwnershipTests.md) 除检查退出码外，还要求本次日志中只有指定用例的一次开始和一次成功完成，之后必须恰好出现一条队列已清空且实际执行 1 项的汇总。缺少汇总或额外启动用例不能通过。
- **`M2-01` 入口回滚仍开放：** 现有隔离夹具不能通过公开 API 在本地宿主上触发实际的模块入口失败回滚；模块入口执行器是私有的，已注册的生产绑定指向 Editor 模块宿主。现有原生描述符回滚用例和真实 Rust DLL 队列取消用例分别覆盖不同路径，不能据此声称已验证 DLL 分配在入口回滚时的归还顺序。
- **验收状态：** 本批未运行构建、测试、证据脚本、打包或冷启动。第三至第十批待统一验收，G1 至 G3 仍开放。

### 第九批源码（待统一验收）

- **`M4-02` K2 失败不发布输出：** `Rureal.Interop.K2ArrayReturn` 用同一张已编译的 Blueprint 图分别执行成功与拒绝路径。拒绝路径用第二个数组元素中的嵌入 NUL 触发编组失败，要求恰好报告一次 `InvalidArgument`、成功调用计数不增加；下游节点仍执行，且只能读到 Blueprint 初始化的空字符串和空数组，不得读到暂存的纯出参或部分数组。不验证可写引用回写。
- **`M5-05` 归档内容核对：** [Win64 打包入口](../Build/Scripts/Win64CookPackageEvidence.md) 新增内部 Game 可执行文件的 SHA-256，以及按归档相对路径排序的 `.pak` 路径与摘要清单。[冷启动入口](../Build/Scripts/Win64PackagedStartupEvidence.md) 在 `-PackageReport` 模式下启动前核对副本：可执行文件摘要不符，或 `RurealTemplate/Content/Paks` 下有缺失、变更或额外的 `.pak`，均拒绝启动。清单和 Rust DLL 的既有核对保留；旧报告仍可使用 `-ArchiveDirectory`。这不认证报告来源，不覆盖 `.utoc`、`.ucas` 或其他归档文件，也不证明运行时实际读取 `.pak`。
- **验收状态：** 本批未运行构建、测试、证据脚本、打包或冷启动。第三至第九批待统一验收，G1 至 G3 仍开放。

### 第八批源码（待统一验收）

- **`M2-06` Rust 帧借用：** `Frame::return_container` 增加正例和 `compile_fail` 文档测试。正例先读取数组长度，只保留复制出的整数，再销毁帧；反例要求编译器拒绝销毁帧后继续使用借用该帧的解码器。这只约束 Rust 借用，不证明 GC、宿主失效、原生容器变更或模块卸载时的行为。
- **`M4-02` K2 非平凡输出：** `Rureal.Interop.K2ArrayReturn` 编译并执行 Blueprint 调用图，走已有的 `ProbeArrayReturnStaging` Rust 跳板。用例要求跳板成功执行一次，图收到纯出参 `written-out` 与按序返回的 `first`、`second`，并继续执行后续节点，将计数从 `10` 改为 `17`。引用引脚只作为输入，不验证引用回写或失败路径。
- **验收状态：** 本批未运行构建、Rust 文档测试或 UE 自动化。第三至第八批待统一验收，G1 至 G3 仍开放。

### 第七批源码（待统一验收）

- **`M2-01` 队列编译成功：** `Rureal.Interop.LoadedRequiredTypedBind.OwnedClassQueueSuccess` 由独立 Rust DLL 分配描述符，在隔离宿主中排队。初始化前要求类未发布且未归还分配；生产初始化处理队列后，要求类已发布、DLL 回调和释放计数各增加一次。随后关闭宿主不得重复归还。该用例不覆盖模块入口回滚或宿主管理的 DLL 卸载顺序。
- **`M2-01` / `M2-06` 隔离验收：** [Win64 隔离用例启动入口](../Build/Scripts/Win64IsolatedOwnershipTests.md) 为闲置帧关闭、队列取消和队列编译成功各创建独立临时项目，使用匹配的预构建 Editor 插件副本，不投放 Rust 运行库。每个进程有独立日志和超时，只有零退出码及该次日志中的指定用例成功记录才算通过。两项队列用例另需传入独立 Rust DLL。
- **`M4-02` 宽整数 Set 返回：** `Rureal.Interop.GeneratedProcessEventWideSetReturn` 经真实 `ProcessEvent` 调用生成的 Rust 跳板，要求两个转为 `f64` 后不可区分的相邻 `u64` 仍作为不同元素替换调用方的原集合，空返回值能清除原集合。两次调用均核对可写引用和纯出参；不覆盖 Set 返回中途失败或 K2。
- **验收状态：** 本批未运行构建、测试或证据脚本。第三至第七批待统一验收，G1 至 G3 仍开放。

### 第六批源码（待统一验收）

- **`M2-01` 排队取消：** `Rureal.Interop.LoadedRequiredTypedBind.OwnedClassQueueCancellation` 复用独立 Rust DLL 的描述符分配和归还计数。用例要求宿主接收待编译描述符时不发布类、不提前调用释放回调；实际关闭后回调恰好归还一次分配，类仍未发布。该用例仅在临时 `RurealOwnedClassQueueFixture.uproject` 的独占、无人值守 Win64 进程中运行，要求无已投放 Rust 运行库，不关闭 Editor 模块宿主。它不覆盖队列成功编译、模块入口回滚或宿主管理的 DLL 卸载顺序。
- **`M4-02` Map 返回提交：** `Rureal.Interop.GeneratedProcessEventMapReturnStaging` 通过真实 `ProcessEvent` 调用生成的 Rust 跳板。成功时提交 `RsMap<i32, String>` 返回值、可写引用和纯出参；已有一对键值进入暂存帧后，次项的嵌入 NUL 导致编组失败时，三个调用方槽均保持原值。仅覆盖现有 Map codec，不扩展类型准入，也不覆盖 K2。
- **`M5-05` 归档与启动证据：** [Win64 打包入口](../Build/Scripts/Win64CookPackageEvidence.md) 同时记录清单和 DLL 的 SHA-256。[冷启动入口](../Build/Scripts/Win64PackagedStartupEvidence.md) 可用 `-PackageReport` 绑定已通过的同配置 Win64 Game 报告，在启动前核对复制后的可执行文件、清单和 DLL 路径，以及清单和 DLL 的摘要。直接归档模式保留；报告匹配不认证报告来源，不校验 exe 或 `.pak` 内容，也不替代新鲜启动回执和实际 DLL 加载证据。
- **验收状态：** 本批未运行构建、测试、证据脚本、Cook、Package 或冷启动。第三至第六批待统一验收，G1 至 G3 仍开放。

### 第五批源码（待统一验收）

- **`M2-01` 注册拒绝：** `Rureal.Interop.LoadedRequiredTypedBind.OwnedClassRejection` 通过真实 `RegisterScriptClassV2` 发布一个 Rust DLL 分配的类描述符，再以同名的新描述符触发重复注册拒绝。用例要求原类身份不变、宿主不调用新描述符的释放回调，而且 Rust 调用方恰好回收一次新分配。需重新构建独立夹具 DLL 并通过 `-RurealRequiredTypedBindDll=<绝对路径>` 启用；不覆盖延迟注册或退出。
- **`M4-02` 非平凡输出提交：** `Rureal.Interop.GeneratedProcessEventArrayReturnStaging` 经真实 `ProcessEvent` 调用生成的 Rust 跳板。正常路径要求 `FString` 可写引用、纯出参和数组返回值全部提交。第二个数组元素因嵌入 NUL 无法编组时，要求两个字符串和原返回数组都不变，成功调用计数不增加；不覆盖 K2。
- **`M5-05` 构建与归档：** [Win64 Cook/Package 证据入口](../Build/Scripts/Win64CookPackageEvidence.md) 对 Development 或 Shipping Game 运行 `RunUAT.bat BuildCookRun`，用新的暂存与归档目录收集日志，并核对内部可执行文件、非空 `.pak`、配置匹配的清单和 Rust DLL 哈希。报告的 `archiveDirectory` 交给独立冷启动入口。新输出目录不等于全清理构建，归档检查不证明实际加载。
- **验收状态：** 本批只改源码和文档，未运行构建、测试、Cook、Package 或冷启动。第三至第五批待统一验收，G1 至 G3 仍开放。

### 第四批源码（待统一验收）

- **`M2-01` 跨 DLL 归还：** `Rureal.Interop.LoadedRequiredTypedBind.OwnedClassRelease` 使用 `-RurealRequiredTypedBindDll=<绝对路径>` 装载独立 Rust DLL，通过真实 `RegisterScriptClassV2` 注册由 DLL 分配的描述符。用例要求类已发布、DLL 的释放回调在同步注册返回前恰好调用一次，并确实释放该分配。延迟注册、拒绝和退出路径上的实际 DLL 归还仍待验收。
- **`M2-06` 宿主关闭：** `Rureal.Isolated.OwnedContainerFrameShutdown.IdleArray` 仅在系统临时目录下的 `RurealOwnedFrameShutdownFixture.uproject`、无已投放 Rust 运行库和活跃 Rust 状态的隔离进程中启用。启动须带 `-RurealOwnedFrameShutdownFixture -unattended -nullrhi`，`-ExecCmds="Automation RunTests Rureal.Isolated.OwnedContainerFrameShutdown.IdleArray"`，以及 `-TestExit="Automation Test Queue Empty"`。用例调用真实宿主关闭，要求帧入口关闭，并在宿主重新初始化后仅用旧令牌确认帧已移除。它不覆盖在途调用或已加载模块的卸载。
- **`M5-05` 启动回执：** [Win64 启动证据入口](../Build/Scripts/Win64PackagedStartupEvidence.md) 用独立的 `-userdir` 收集 UE 宿主回执，同时从归档副本收集 Rust 入口回执，避免 Shipping 将两份回执写到不同位置时误判。本批未运行构建、测试、Cook、Package 或冷启动；G1 至 G3 仍开放。

### 第三批源码（待统一验收）

- **`M2-06` 帧代际：** `Rureal.Interop.OwnedContainerFrameLifetime` 增加完整 GC 场景。用例要求 GC 前容器帧有效，GC 后反射代际推进且旧令牌返回 `UnknownId`；查询不传入退役地址，随后建立的新帧必须可用。这不覆盖调用中的帧或模块卸载后的借用。
- **`M1-02` / `M4-02` 生成反向调用：** `Rureal.Interop.GeneratedProcessEventContainerReferenceRead` 经真实 `ProcessEvent` 调用生成的 Rust 跳板，检查 Map 的类键及对象值身份、已设置的空引用、未设置值和空容器，并在返回值编组被拒时确认两个出参和返回槽保留调用前的值。不扩展类型准入，也不替代其余类型或方向的矩阵证据。
- **`M5-05` 打包冷启动：** [Win64 启动证据入口](../Build/Scripts/Win64PackagedStartupEvidence.md) 从独立副本启动已提供的 Development 或 Shipping Game 归档，要求本次 Rust 入口与宿主登记回执，同时核对进程中实际加载的配置匹配 DLL。脚本不运行 UBT、Cook 或 Package，不以启动结果替代其证据。
- **仍开放：** 真实 Rust DLL 分配的动态类描述符在拒绝、接收和退出路径上的归还证据尚未补齐。本批未运行构建、测试或冷启动，上一批结果不覆盖本批源码，G1 至 G3 状态不变。

### Win64 / UE 5.8 Development Editor 第二批验收（2026-12-08）

- **宿主无关 Rust：** 使用本节上一轮相同的 `cargo test --locked` 命令，20 套、335 项通过。编译时发现反向引用宏的 `KIND` 同时匹配入参和返回值 trait，已显式选用 `ParamElement::KIND` 后复跑。K2 夹具的断言调用和联网夹具的局部变量遮蔽问题已修正，`RurealTemplateEditor Win64 Development` 强制刷新 UHT 后构建通过（`Saved/Logs/RurealG1Batch2Rebuild.log`）。
- **投放与运行：** 重新投放受限字段夹具，专项和全量进程均实际加载 `rureal_template-82b58243cee8d815.dll`。独立的 Win64 Rust 夹具 `rureal_required_typed_bind_fixture.dll` 通过 `-RurealRequiredTypedBindDll` 显式传入。`Automation RunTests Rureal.Interop` 发现、执行并通过 47 项（`Saved/Logs/RurealG1Batch2Interop.log`）；`Automation RunTests Rureal` 发现、执行并通过 86 项（`Saved/Logs/RurealG1Batch2Full.log`），均无其他测试结果。
- **新增覆盖：** `LoadedRequiredTypedBind.MissingRegistration` 验证实际 DLL 入口在缺少必需类型化注册绑定时拒绝初始化；不经过生产清单加载器。`OwnedContainerFrameLifetime` 验证释放后拒绝旧帧 ID；不覆盖容器结构变更、GC 或模块卸载。`ProcessEventContainerReferenceRead` 以原生回调验证受检容器引用读取及失败不发布出参与返回；不替代生成 Rust 回调或完整类型矩阵。`GeneratedMapDelegate` 验证生产生成的单播解绑可重复调用且不会再次触发监听器；`K2InterfaceMessage`、`DescriptorRejections` 和 `WorldAsyncLoadCleanupIsolation` 均通过。
- **证据边界：** G1 尚有跨 DLL 所有权、借用寿命和逐类型编组待验收。三进程联网、真实资产三阶段、Cook、Package、打包冷启动和基准本批均未运行；G1 至 G3 保持开放。

### Win64 / UE 5.8 Development Editor 验收（2026-12-08）

- **宿主无关 Rust：** 在插件 `Rust` 目录运行 `rtk cargo test --locked -p rureal -p rureal-sys -p rureal-core -p rureal-macros -p rureal-codegen -p xtask`，19 套、332 项通过。
- **构建与投放：** UE `5.8.4-58902052`，`RurealTemplateEditor Win64 Development` 经 UBT 强制刷新 UHT 快照并构建成功；SCS 夹具修正后再次构建。用本节受限字段夹具的 `cargo xtask stage` 命令重新投放，最终运行实际加载 `rureal_template-526d4b4c64f2963a.dll`。构建日志：项目 `Saved/Logs/RurealG1Build.log`、`RurealG1Rebuild.log`。
- **Editor 自动化：** 初次 `Automation RunTests Rureal.Interop` 42 项通过（`Saved/Logs/RurealG1Interop.log`）。首轮全量仅 `Rureal.Runtime.SCS.GeneratedInstanceReinstance` 失败：夹具把继承组件覆盖写在生成类上，重编译未保留该设置。夹具改为在 Blueprint 资产上设置覆盖，并在实例替换期间为临时 World 登记上下文；断言未删减。SCS 专项复跑通过（`Saved/Logs/RurealG1SCS.log`）；最终以 `-RurealMirrorReplacementFixture` 执行 `Automation RunTests Rureal`，日志 `Saved/Logs/RurealG1FullFinal.log` 实际发现、执行并成功完成 80 项，包括受检容器文本、引用槽、三种原生委托绑定、生成 Map 委托、受限字段、SCS、K2 和双 World 计时器隔离。
- **证据边界：** 原生单播解绑用例不替代生成 `unbind_*` 的端到端回归；反向容器读取未逐类型、逐槽证明。ABI 布局断言编译成功不等于所有跨 DLL 载荷、所有权或借用寿命已通过验收。未执行双端网络、Cook、Package、打包冷启动或性能基准；G1 至 G3 保持开放。

### `M6-06` 第一轮：本轮源码追踪（见上方验收范围）

以 [英文 README](../README.md#abi-and-reflection-snapshot-migration)、[中文 README](../README.zh-CN.md#abi-与反射快照升级)、[ABI 契约](Abi-Contract.zh-CN.md) 和 [UnrealSharp 组成分析](UnrealSharp-Component-Analysis.zh-CN.md) 对照本清单。UnrealSharp 的 UHT/用户类型生成、编组、Blueprint/SCS、复制、RuntimeGlue 与投放链路提供对照项，不是 Rureal 同目标覆盖或性能的证据。本轮只读入口和调用关系；未运行 Rust/UE 用例、诊断、基准、构建、Cook 或发布检查，也未生成产物。第二轮 UE 行为失败及回滚反查、第三轮全清理产物核对均未做，`M6-06` 不勾选。

- **反向容器文本（`M1-02` / `M4-02`）：** 宏生成的反向读取经 [`script/param.rs`](../Rust/crates/rureal-core/src/script/param.rs) 解析 [`GetParamElementTextChecked`](../Rust/crates/rureal-core/keyed_bindings_rsscript.inl)，进入 [`Bind_RsScript.cpp`](../Source/Rureal/Private/Binds/Bind_RsScript.cpp)，按实际属性和访问侧读取 Array 元素、Map 键/值、Set 元素及受支持位置的 Optional `Some` 文本。合法空载荷与失败分开；Rust 检查复制结果、UTF-8 和相应 `FText` RFT2 解码，缺键或读取失败不回退到旧入口。宿主回归为 `Rureal.Interop.ParamElementTextChecked`，另有 Rust 读取回归；这不是容器对象、返回槽或写入覆盖。
- **生成委托引用出参（`M2-06` / `M4-03`）：** [`render.rs`](../Rust/crates/rureal-codegen/src/render.rs) 将预期引用槽种类和完整类型路径带入 [`delegate.rs`](../Rust/crates/rureal-core/src/script/delegate.rs)；[`engine.rs`](../Rust/crates/rureal-core/src/binding/engine.rs) 按方向检查能力，经 [`Bind_UReflection.cpp`](../Source/Rureal/Private/Binds/Bind_UReflection.cpp) 的 `MatchFrameReference` 预检，并以可选 `ReadFrameReference` 读取 Object/Class/Interface 输出。读取重新核验活帧、偏移、种类及声明路径，合法空引用与拒绝不同。生成端先暂存 out/ref，再读返回值，全部成功才修改 Rust 调用方的 out/ref；不回滚委托已经发生的副作用。原始委托接口不因此获得生成路径的检查。
- **扩展 ABI 与共享语法（`M2-01` / `M4-01`）：** 扩展记录的实际线类型名是 [`RsScriptExtension` / `RsModuleInfoExtension`](../Rust/crates/rureal-sys/src/script.rs) 与 [`FRsScriptExtension` / `FRsModuleInfoExtension`](../Source/Rureal/Public/Interop/RsInterop.h)，不是 `RsScriptExtensionRecord`。两端增加大小、对齐及字段偏移断言（指针宽度为 `P` 时大小分别为 `16 + 2P`、`8 + 2P`）。契约仍是 `RegisterScriptExtensionsV2` 调用期借用、整批校验后复制已知字符串；模块作用域 `ModuleInfo` 检查最小尺寸和 schema 1，不要求载荷对齐，不读取未知载荷或保留调用方指针。宏 [`args.rs`](../Rust/crates/rureal-macros/src/args.rs) 与 [`xtask check`](../Rust/xtask/src/check.rs) 共用 [`syntax.rs`](../Rust/crates/rureal-sys/src/syntax.rs) 的 `ComponentSpec` / `DelegateSpec` 及 `components`、`override_components`、`delegates`、`single_delegates` 解析；UE 路径解析和反射签名仍由宿主负责。
- **默认值（`M3`）：** [`render.rs` 的 `default_expr`](../Rust/crates/rureal-codegen/src/render.rs) 在把原始 `CPP_Default` 解释为标量前拒绝歧义的多位纯数字前导零（含 `+` / `-`，也适用于浮点形参），例如 `010` 不推断成八进制或十进制。保留默认值说明并要求显式传参，不把该限制扩展到已具类型的 IR 值。
- **委托清单与集成缺口（`M4-03`）：** [`keyed_bindings_rsscript_delegates.inl`](../Rust/crates/rureal-core/keyed_bindings_rsscript_delegates.inl) 拆出 `BroadcastDelegate`、`AddDelegate`、`RemoveDelegate`、`ContainsDelegate`，保留四个已发布 `Bind_RsScript_*_v1_*_c64` 键；Rust [`build.rs`](../Rust/crates/rureal-core/build.rs) 同时消费两份清单，[`Bind_RsScript_Delegates.cpp`](../Source/Rureal/Private/Binds/Bind_RsScript_Delegates.cpp) 注册 `Bind_RsScript::NativeDelegates` 实现。首个 `#include "RsScriptAccess.h"` 与头文件同目录；旧 [`Bind_RsScript.cpp`](../Source/Rureal/Private/Binds/Bind_RsScript.cpp) 不再从主清单注册这四个键，但仍保留旧操作代码，且新 `BroadcastDelegate` 复用旧帧分派、Add 复用 `CanBindDelegateTarget`，不能说旧路径已删除。`Rureal.Interop.NativeDelegateBindings` 按 Singlecast、InlineMulticast、SparseMulticast 直接通过发布键覆盖绑定、移除和目标寿命；多播修改走属性 API，稀疏委托不绕过属性的绑定标记。
  - **单播清除（待验收）：** `render.rs` 发射的无参单播 `unbind_*` 调用 `script::delegate::remove(owner, property, 0, "")`。宿主仅在可写单播槽接受目标 ID 为 `0` 且函数名为非空指针指向的空字符串，将现有绑定清除；槽已为空时也成功。部分哨兵、空指针和多播槽拒绝该操作，普通目标仍要求对象与函数精确匹配。`Rureal.Interop.NativeDelegateBindings` 已补发布键上的清除和拒绝回归源码；尚未运行，也不替代生成包装器的端到端证据。
- **实例与世界（`M4-04` / `M4-06`）：** [`Rureal.Runtime.SCS.GeneratedInstanceReinstance`](../Source/RurealEditor/Private/Diagnostics/RsScsGeneratedInstanceAutomationTests.cpp) 追踪实际 Blueprint 子实例在编译后是否被替换、采用当前生成类并保留预期组件行为；不是 Cook 证明。[`Rureal.Runtime.WorldTimerCleanupIsolation`](../Source/Rureal/Private/Runtime/RsWorldTimerCleanupTest.cpp) 走已注册计时器绑定，检查跨 World 清除被拒、一侧销毁仅释放该侧载荷、另一侧继续触发并在其销毁时释放；不是多 PIE 或模块卸载证明。
- **网络夹具（`M4-05`）：** 项目级 [`Build/Run-RurealNetworkFixture.ps1`](../../../Build/Run-RurealNetworkFixture.ps1) 只启动已构建、已投放的 Development Editor 夹具；显式选择 Entry 的 `RurealNetworkFixtureMode` 并给回环 dedicated server 和客户端传同一个 `-RurealNetworkFixture=<run ID>`。证据采集及 GameMode 生成夹具 Actor 需要有效令牌；Rust [`network_fixture`](../../../Rust/crates/rureal_template/src/network_fixture.rs) 在夹具 `lib.rs` 中常规编入，不需要额外 Cargo opt-in，默认游戏不选择该 GameMode，不能把运行期 opt-in 写成默认不编译。`URurealNetworkFixtureBridge` 经 Rust 生成的引擎调用进入 [原生 Actor](../../../Source/RurealTemplate/RurealNetworkFixture.h) 的 Reliable Server/Client/NetMulticast RPC；`ProbeValue` 用 `COND_OwnerOnly` 并经 `OnRep_ProbeValue` 观测。启动器按同一令牌、不同 PID、正确端、值与恰好一次的观测验收；单客户端不能证明非 owner 不接收，也不覆盖 Rust 自声明 RPC/复制、校验拒绝或非 Actor 复制。
- **内容与 UBT（`M5-04` / `M5-05`）：** [`rureal.CaptureSnapshotFixture`](../Source/RurealEditor/Private/Diagnostics/RsContentSnapshotTests.cpp) 采集后，[`packaged_content_probe_build.rs`](../../../Rust/crates/rureal_template/packaged_content_probe_build.rs) 只在显式绝对路径 `RUREAL_CONTENT_PROBE_CAPTURE` 下读取所选阶段及同一采集目录的全部前置阶段；**每阶段**均读并核对 `Passed.tsv`、`PrimaryAssets.tsv`、`StringTables.tsv`，检查实际资产/表/键和退役 Map ID，不能只交前置回执和资产表。另需 [打包进程入口](../../../Source/RurealTemplate/RurealPackagedContentProbe.cpp) 的新运行 ID 和对应阶段回执，两类回执不能互代。[`Build/Scripts/Invoke-Win64ReleaseEvidence.ps1`](../Build/Scripts/Invoke-Win64ReleaseEvidence.ps1) 仅收集 Win64 / UE 5.8 的 Editor/Game、Development/Shipping UBT 矩阵，不替调用方清理输出，不执行 UAT、Cook、Package 或冷启动，不覆盖其它目标。
- **热调用与迁移（`M6-01` / `M6-05`）：** [`RsBenchmark.cpp`](../Source/RurealEditor/Private/Diagnostics/RsBenchmark.cpp) 以 `ATestRustActor` 查找与原生对照同名的 `BumpI32` / `WriteOutI32`。项目 Rust 夹具 [`lib.rs`](../../../Rust/crates/rureal_template/src/lib.rs) 已有 `bump_i32(&mut i32)` 和 `write_out_i32(#[out] &mut i32)`，分别递增和写 `0x5A5A`，无需补声明；反射方向和结果仍由基准运行时核验。仅测预热 `ProcessEvent`（含 thunk 和函数体），查找、生成实例和结果检查不计时；没有等价 UnrealSharp/Blueprint 样本或独立快路对照。两版 README 同列 ABI 5/24/9、schema 2 / IR 1（当前工作树已为 6/24/9，本段保留第一轮历史追踪）；ABI 4 和 5 双向不兼容，普通及空 `FText` 也须用 RFT2，应重建并投放 DLL、重导出快照，不手改版本或复用旧生成 Rust。`stage` 读取旧清单的设置不是兼容旧 ABI/IR。

**未闭合依赖：**

| 门槛 | 为什么源码追踪不足以关闭 |
| --- | --- |
| G1 | 当前结论见本节开头的 ABI 6 验收与 `M1-02`、`M2-01`、`M2-06`；历史 74 项及后续分批结果只证明各自构建和用例。 |
| G2 | 依赖 G1；即使新增用例后续通过，也要完成同目标 UnrealSharp 差集的逐项归属、真实 K2/重实例化/多 World/网络行为或有证据的排除，并按目标证明内容重命名、删除、Cook 与打包冷启动。UBT 结果不能替代投放收据或打包探针。 |
| G3 | 依赖 G2；在同机、同 UE/配置和同负载补齐 UnrealSharp 等价样本，分开冷/热、双向编组、分配与拷贝，再制定预算和回归阈值。最后完成 `M6-06` 的 UE 行为与全清理产物两轮追溯，以及差集和旧路径去向复核；目前没有性能结论或发布结论。 |

### 既有证据与待验收项

**结构体逐字段准入（`M2-06`）：** UHT 为镜像结构体字段输出可选的 `readOnly` 和 `propertyReplacementUnsupported` 布尔标记。生成器保留镜像布局和读取；直接替换已有结构体时省略只读字段，由宿主保留旧值。Array、Map、Set 和 Optional 可能构造新元素，遇到只读字段时不生成整值 setter；非只读字段明确不支持替换时也不生成 setter。生成镜像的旧无返回值写入入口走同一检查，不回退到逐字段写入。快照版本和镜像布局白名单不变。

`cargo test --locked -p rureal-codegen` 通过，包括字段标记解析、生成准入和 `mirror_write_capabilities_generated_module_compiles`。强制刷新 UE 5.8 UHT 后，完整 `rureal-engine` 消费 597 个分片并通过 `cargo check`（`Saved/Logs/RurealEngineStructFieldAdmissionCargo.log`，仍有生成警告）。该次快照的 61 个镜像字段均未命中这两个标记；通用 Editor 套件不能替代受限字段的端到端证据。

**真实 UHT 夹具（Win64 / UE 5.8 Development Editor 已验收）：** `RurealTemplateEditor` 导出两个仅含 `int32` 的项目结构体；特例按精确反射路径匹配，不扩大通用镜像白名单。夹具分别覆盖 `BlueprintReadOnly` 和阻止直接写入的 `BlueprintSetter` 元数据；后者不代表原生 setter 或可调用的 Blueprint setter。Rust 夹具直接从 UHT 分片读取两个标记，缺失或类型不符即拒绝构建。生成源码断言四个 getter 均存在，只有直接只读字段镜像同时提供 `set_*` 与 `try_set_*`。

1. 强制刷新 `RurealTemplateEditor Win64 Development` 的 UHT 快照，使用 `-ForceHeaderGeneration`。
2. 从插件的 `Rust` 目录运行 `cargo xtask stage --project <Project> --package rureal_template --versioned --editor --target RurealTemplateEditor --target-type Editor --configuration Development --features mirror-replacement-fixture`。
3. 用 `UnrealEditor-Cmd` 启动该项目，传入 `-RurealMirrorReplacementFixture`、`-ExecCmds="Automation RunTests Rureal.Interop.GeneratedMirrorReplacement"` 和 `-TestExit="Automation Test Queue Empty"`。验收须在日志中看到 `Rureal.Interop.GeneratedMirrorReplacement.RestrictedFields` 实际执行且成功；未发现用例不能算通过。用例检查生成 setter 保留只读原值，以及宿主拒绝显式写入任一受限字段时不提交其可写兄弟字段。

本次强制 UHT 刷新、带 `mirror-replacement-fixture` 的 Rust 生成与投放均成功。`Saved/Logs/RurealRoadmapMirrorFixture.log` 确认实际加载 `rureal_template-e46e3d58e3d79722.dll`，并逐项记录 61 项 `Success`，含恰好一次 `Rureal.Interop.GeneratedMirrorReplacement.RestrictedFields`。这批证据只覆盖该目标和夹具声明的两种字段约束，不替代借用寿命或跨 DLL 所有权验收。

下表列出仍待验收的范围。当前结果不替代未执行目标或场景的证据。

**RPC 调用帧寿命（`M2-01` / `M2-06`，Win64 / UE 5.8 Development Editor 已验收）：** `InvokeRpc` 在可重入的 `GetFunctionCallspace` 查询之前保护宿主持有的参数帧，并持有上下文对象和 `UFunction` 的强引用。查询期间退役的帧在退出调用时释放，且不进入本地或远端分派。旧的调用方自有帧契约与 ABI 不变。`Rureal.Interop.OwnedRpcCallFrame` 验证活帧正常本地分派；查询期间使反射失效时，分派次数不变，`FString` 槽在退出时只析构一次，重复释放旧 ID 无副作用。专项日志为 `Saved/Logs/RurealOwnedRpcCallFrame.log`。重建 Editor 并投放专项脚本后，`Saved/Logs/RurealRoadmapRpcFrame.log` 确认实际加载 `rureal_template-e46e3d58e3d79722.dll`，逐项记录 62 项 `Success`，其中 RPC 帧与受限字段专项各执行一次。该用例不联网，不替代双端 RPC 或其余借用寿命与所有权验收。

**帧令牌与描述符头部（`M2-01` / `M2-06`，Win64 / UE 5.8 Development Editor 已验收）：** 新增共享绑定 `OwnedCallFrameLiveV1`，在游戏线程核对帧 ID、登记地址和 `UFunction` 身份；同代退役、调用中、错误身份、GC 或反射失效均不通过，零参数帧也能校验。新版 Rust 在分配帧前要求此绑定，向旧指针接口传递帧地址前检查代际及存活状态，不回退到未检查路径；已携带令牌的槽接口仍由宿主核验。查询不是固定帧，分派期间仍由宿主持有帧。枚举、结构体、接口和委托注册统一先读固定的 8 字节头部，只在当前 `type-abi` 与完整尺寸精确匹配后读取正文。现有 ABI 版本及描述符布局不变。

本轮在修改扩展注册前验收了帧令牌与描述符头部：`cargo test --locked -p rureal-core` 通过 134 项；重建 Win64 Development Editor 并投放受限字段夹具后，`Saved/Logs/RurealRoadmapLiveFrames.log` 确认加载 `rureal_template-542cec3cfb70b3f6.dll`，逐项记录 63 项 `Success`。描述符短头部与旧版拒绝、RPC 帧寿命和受限字段专项均通过。

**脚本扩展所有权（`M2-01`，Win64 / UE 5.8 Development Editor 已验收）：** 宿主校验整批后才发布自有诊断记录，同步复制 `OwnerPath` 和 `ModuleInfo` 名称、版本；未知扩展只记录诊断头和所有者，不保留 `Data` 或复制不透明载荷。新版 Rust 通过独立的 `RegisterScriptExtensionsV2` 键传递调用期借用，缺键时跳过诊断登记，不退回旧键。旧绑定和全局 ABI 保留。宿主无关 Rust 测试与严格 Clippy 通过。`Saved/Logs/RurealRoadmapExtensionOwnership.log` 确认加载 `rureal_template-bbe3e5501f464c5d.dll`，并逐项记录 64 项 `Success`。其中 `Rureal.Runtime.ScriptExtensionOwnership` 覆盖调用者覆盖原始数据、未对齐载荷、未知种类、混合批拒绝及失败入口回滚；启动日志另确认脚本调用新入口完成模块信息登记。

**类注册与卸载（`M1-05` / `M1-06` / `M2-01`）：** 宿主在调用导出前拒绝已持有的同路径 DLL 或同一平台句柄，防止第二次登记触发已发布模块的关闭回调。关机期间关闭注册入口；排空并复核成功后，先撤销待编译描述符借用，再运行实例和模块关闭回调。拒绝关机时保留队列并恢复注册。无需装配函数或接口表的类直接使用模块静态描述符。`Saved/Logs/RurealRoadmapUnloadRegistration.log` 确认实际加载 `rureal_template-a332905be53d144a.dll`，启用受限字段夹具后 66 项 `Success`，包括 `Rureal.Runtime.DuplicateModuleLoad` 和 `Rureal.Runtime.ShutdownRegistration`。前者覆盖同路径重复加载，不覆盖路径别名；后者覆盖拒绝关机和恢复注册，不覆盖成功排空后的完整卸载。

**编译类回调与 Windows DLL 引用（`M2-01`，Win64 / UE 5.8 Development Editor 已验收）：** 已编译类按值保存实例创建和销毁回调地址，不再借用完整描述符。Windows 加载使用绝对路径和 `LoadLibraryExW` 取得可明确释放的引用；依赖搜索使用 DLL 同目录及 Windows 默认安全目录，不执行 UE 私有目录预加载。`Saved/Logs/RurealRoadmapOwnedModuleRef.log` 确认加载 `rureal_template-a2d617694cde659f.dll`，含受限字段夹具共 66 项 `Success`。`Rureal.Runtime.FailedEntryScriptClass` 验证源回调字段清空后宿主仍持有原地址；别名、私有依赖和显式卸载的独立证据见下方隔离夹具。

**动态类描述符所有权（`M1-05` / `M1-06` / `M2-01`，Win64 / UE 5.8 Development Editor 已验收）：** 新版 Rust 使用 `RegisterScriptClassV2` 转移动态装配的描述符及其函数、接口表的归还责任。宿主拒绝时由 Rust 回收；接受后宿主在同步编译完成、队列最终处理、入口回滚或正常关闭清理时归还一次。仅需静态描述符的类继续使用 v1；需要 v2 但宿主缺少该键时，在发布类型前明确拒绝。全局 ABI 与描述符布局不变。`cargo test --locked -p rureal-core` 通过 137 项。重建 Editor 并重新投放受限字段夹具后，`Saved/Logs/RurealRoadmapClassDescriptorV2Final.log` 确认加载 `rureal_template-135b49099cf17b68.dll`，逐项记录 67 项 `Success`，其中 `Rureal.Runtime.OwnedScriptClassDescriptor` 和受限字段专项各通过一次。队列清理用例不等于真实 DLL 卸载。

**隔离 DLL 生命周期（`M1-05` / `M1-06` / `M2-01`，Win64 / UE 5.8 Development Editor 已验收）：** [Win64 隔离所有权测试脚本](../Build/Scripts/Invoke-Win64IsolatedOwnershipTests.ps1) 使用预构建插件和临时项目，不替换原项目投放清单。实测 `LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR` 对 UE 生成的正斜杠路径返回 Windows 错误 126；宿主传入 Windows 原生路径后，使用 x64 MSVC 编译的夹具通过三组隔离冷启动：同目录私有依赖实际返回 `45`；缺依赖时报错 126，且无夹具回调；硬链接经预检确认为同一 `HMODULE`，Editor 拒绝别名的二次登记。正例和别名场景均确认任务先排空、再执行模块关闭回调，最后各收到一次 `lpReserved == NULL` 的显式卸载信号；仅随进程终止不计通过。通过的隔离运行已清理其临时工作区。修正宿主后，`Saved/Logs/RurealRoadmapNativeDllPath.log` 确认加载 `rureal_template-aadf21fb87678980.dll`，含受限字段夹具共 67 项 `Success`。复验从 x64 MSVC Developer Command Prompt 运行脚本，提供匹配的 `UnrealEditor-Cmd.exe` 和项目外已有的临时工作区父目录。这些证据不覆盖其他平台、Shipping 或打包目标。

- **宿主无关 Rust：** `cargo test --locked -p rureal -p rureal-sys -p rureal-core -p rureal-macros -p rureal-codegen -p xtask` 通过，包含脚本调用上下文布局、宏 thunk 状态、委托输出暂存和生成源码编译。模板 `cargo check --locked --offline -p rureal_template` 亦通过；发布检查入口为 [`Invoke-Win64ReleaseEvidence.ps1`](../Build/Scripts/Invoke-Win64ReleaseEvidence.ps1)。
- **Win64 / UE 5.8 Development Editor：** `RurealTemplateEditor` 构建与投放成功，C++ `FRsScriptCallContext` 的大小、对齐及字段偏移断言通过编译。`UnrealEditor-Cmd` 实际加载 host ABI 5 的 `rureal_template-329e098486ee55cc.dll`；`Saved/Logs/RurealRoadmapStructFieldAdmission.log` 逐项记录 60 项 `Success`、无其他结果。该轮包含共享属性准入、结构体字段准入和委托引用生成修正。此轮不是清理后重建，也不覆盖双端网络或打包运行。
- **`M1-02` / `M1-04`：** Array、Map 和 Set 在首个编组或宿主写入失败时停止，生成的 thunk 返回 `RESULT_INVALID_ARGUMENT`。宿主无关回归覆盖有序写入、内嵌 NUL、数组参数索引超界和三类容器的宿主拒绝。`Rureal.InteropProcessEventArrayWriteback` 验证真实 UE 调用失败不提交临时帧中的数组出参与返回值，不承诺回滚脚本的其他副作用。`Rureal.InteropWideIntegers` 验证拒绝未知枚举数组元素且保留原槽，以及 `2^53` 和 `2^53 + 1` 两个 Map 键能独立读取和写回。容器回写修复不改变 C ABI；自定义 Rust `ParamElement` 实现须通过 `write_param_element` 的 `bool` 返回值报告结果。`Rureal.InteropOptionalRoundtrip` 验证了真实 UE 参数帧中的 `Option<i64>`、`Option<u64>` 精确往返和清除，以及脚本枚举合法零值、未设置和未知值拒绝；失败不改写预填返回槽。
- **`M2-01`：** 同一 ABI 5 Editor 宿主在两个隔离冷进程中加载真实 ABI 5 DLL、在查询入口前拒绝真实 ABI 4 DLL（`Saved/Logs/RurealAbiCold5.log`、`Saved/Logs/RurealAbiCold4.log`）。独立 Win64 进程调用实际 ABI 5 DLL 的 `rureal_entry`，确认 ABI 4 表和 8 字节短表返回 `-2`，空指针返回 `-1`，不调用宿主回调；未重建历史 ABI 4 UE 宿主。宿主无关 `entry_handshake` 测试可复现 Rust 入口门禁，不依赖历史二进制。`Rureal.Runtime.FailedEntryReflection` 另验证脚本类注册在引擎未就绪时仅读取描述符固定头部，实际只提供 8 字节的短表或旧版描述符立即拒绝、不入队。
- **`M2-06` 整属性准入：** `script_types.inl` 分开声明整值替换和哈希位置的类型权限，由 UHT、Rust 生成器、宏、`xtask check` 和宿主消费。UHT 在能判定整值写入不支持时输出可选否定标记 `propertyReplacementUnsupported`；生成器据此省略整值 setter，保留原本可读的访问器。脚本宏与 `xtask check` 共用源码诊断；UE 仍核对实际 `FProperty` 与哈希能力。Win64 Editor 强制刷新后，真实快照含 597 个分片；完整 `rureal-engine` 对该快照的 `cargo check` 通过（`Saved/Logs/RurealEnginePropertyAdmissionCargo.log`，仍有生成警告）。这不覆盖所有结构体字段、借用寿命或每个生成成员的运行语义。
- **`M2-06` 委托签名：** 生成的单播委托通过 `CheckedSignature` 将参数名称、方向、槽类型和返回形状交给 Rust 运行时。反射校验先于写入与分派，输出全部解码后才写回。对象、类和接口委托参数的生成源码编译回归通过。

**关联容器与枚举读取（`M1-02`，Win64 / UE 5.8 Development Editor 已验收）：** 新版 Rust 使用 `GetParamElementBitsChecked` 区分反向调用中合法的枚举零值与宿主读取失败。Array、Map 键、Map 值和 Set 元素共用该检查；缺少此绑定或读取失败时拒绝调用，不回退到旧零值接口。旧入口和 host ABI 版本不变，宿主与脚本应同步更新。Optional 的既有存在性查询仍为布尔值，不在此变更中重新定义。`Rureal.InteropProcessEventAssociativeWriteback` 覆盖字符串键和值、字符串 Set、`u64::MAX - 1` 与 `u64::MAX` 相邻键，以及清空与内嵌 NUL 拒绝后保留调用方输出。`Rureal.InteropProcessEventEnumContainers` 分别验证 Map 枚举键、Map 枚举值、Set 枚举元素的合法判别值，以及未知值在进入 Rust 函数体前被拒绝且原容器和返回槽保持不变。`cargo test --locked -p rureal-core --lib script::param::tests` 通过 10 项，包含合法零值、负值、未知值、读取失败和索引越界。枚举专项补齐 Editor World 的脚本执行开关后，重建并投放受限字段夹具，`Saved/Logs/RurealRoadmapAssociativeContainersFinal.log` 确认加载 `rureal_template-e732495d5e638ddb.dll`，逐项记录 69 项 `Success`，两项专项各通过一次。这些结果不覆盖 Optional 存在性查询或其他目标。

**反向 Optional 参数状态（`M1-02`，Win64 / UE 5.8 Development Editor 已验收）：** `GetParamOptionalStateChecked` 在游戏线程区分无效槽位或条目（`-1`）、未设置（`0`）和已设置（`1`），不修改参数帧。新版 Rust 跳板使用它读取顶层非宽整数 Optional；反向 Array、Map 值和 Set 中的 Optional 元素也使用同一入口。缺少绑定或读到无效状态时拒绝调用，不回退到旧布尔查询；顶层 `i64/u64` 继续使用既有的状态与精确位合一读取，纯 out 不读。旧入口及 host ABI 版本不变。`cargo test --locked -p rureal-core -p rureal-macros` 通过；重建并投放受限字段夹具后，`Saved/Logs/RurealRoadmapOptionalState.log` 确认加载 `rureal_template-e82ca22c915dd24c.dll`，70 项 `Success`，含 `Rureal.Interop.ParamOptionalStateChecked` 和 `Rureal.InteropOptionalRoundtrip`。

**顶层 Optional 枚举载荷（`M1-02`，Win64 / UE 5.8 Development Editor 已验收）：** `GetParamOptionalEnumChecked` 在读取状态前先验证实际槽位是 Optional、其内层为带枚举元数据的 `FEnumProperty`，且底层为有符号 32 位整数。无效或未设置时不写输出；已设置时返回符号扩展后的精确整数。Rust 拒绝超界及未知判别值，缺少绑定时不回退到旧数值路径。`cargo test --locked -p rureal-core -p rureal-macros` 通过；重建并投放受限字段夹具后，`Saved/Logs/RurealRoadmapOptionalEnum.log` 确认加载 `rureal_template-d3e8be9e2f22f338.dll`，逐项记录 71 项 `Success`，含 `Rureal.Interop.ParamOptionalEnumChecked` 和 `Rureal.InteropOptionalRoundtrip`。

**顶层 Optional 标量载荷（`M1-02`，Win64 / UE 5.8 Development Editor 已验收）：** `GetParamOptionalScalarChecked` 对 `i8/u8/i16/u16/i32/u32/bool/f32/f64` 先核对实际叶属性，再区分失败、未设置和已设置；失败或未设置不写输出。整数和浮点走精确位通道，布尔通过 `FBoolProperty` 读取。生成跳板用于输入和可写引用，缺键时拒绝调用，纯 out 不读；原 `i64/u64`、枚举和旧接口保持不变。`cargo test --locked -p rureal-core -p rureal-macros` 通过（144 项 core、32 项宏测试）。重建并投放受限字段夹具后，`Saved/Logs/RurealRoadmapOptionalScalar.log` 确认载入 `rureal_template-914449aa75926759.dll`，逐项记录 72 项 `Success`，含 `Rureal.Interop.ParamOptionalScalarChecked`。

**顶层 Optional 文本载荷（`M1-02`，Win64 / UE 5.8 Development Editor 已验收）：** `GetParamOptionalTextChecked` 在检查设置状态前核对实际属性种类。顶层 `String`、`FName`、`FText`、`FUtf8String` 和软对象/软类引用的生成读取区分 `None`、合法空值和读取失败，不回退到旧接口。Rust 校验复制结果、UTF-8 和 `FText` 的 RFT2 载荷；软引用只读取路径，不解析或加载目标。纯 out 不读，旧接口和 host ABI 不变。`cargo test --locked -p rureal-core -p rureal-macros` 通过。修正 `FName` 测试断言后，重建并投放受限字段夹具；`Saved/Logs/RurealRoadmapOptionalText.log` 确认加载 `rureal_template-8f6db9cd86f2c064.dll`，逐项记录 73 项 `Success`，包括 `Rureal.Interop.ParamOptionalTextChecked` 和 `Rureal.InteropProcessEventTextRoundtrip`。

**顶层 Optional 对象引用（`M1-02`，Win64 / UE 5.8 Development Editor 已验收）：** `GetParamOptionalObjectChecked` 精确核对 Object、Class、Interface、Weak 和 Lazy 的槽型；失败或 `None` 不写输出，合法 `Some` 只返回空引用或读取时有效的对象 ID。可空槽可区分 `None` 与 `Some(0)`；使用 UE 内嵌空值标记的非空 Object/Class 槽以空指针表示 `None`。已设置但过期或未解析的弱、惰性引用沿原语义读作 `Some(0)`，不把旧身份推断为活对象。ID 不延长对象寿命。生成跳板不回退到旧读接口，纯 out 不读，host ABI 不变。`cargo test --locked -p rureal-core -p rureal-macros` 通过。将专项夹具的抽象 `UObject` 换成具体的 `USceneComponent` 后，重建并投放受限字段夹具；`Saved/Logs/RurealRoadmapOptionalObjectFinal.log` 确认加载 `rureal_template-232102fc276a72aa.dll`，逐项记录 74 项 `Success`，其中 `Rureal.Interop.ParamOptionalObjectChecked` 执行一次并通过。

**反向容器标量载荷（`M1-02`，待验收）：** `GetParamElementBitsCheckedV2` 用实际 `FProperty` 类型校验 Array 元素、Map 键和值及 Set 元素的标量读取，包括受支持位置的 `Some` 载荷。拒绝同宽异型，合法零值不等于失败；布尔经反射访问，浮点保留原始位模式。新版读取缺键或宿主拒绝时返回 `InvalidArgument`，不回退；旧键与 host ABI 不变。已添加 Rust 与 UE 回归，覆盖合法零、负零、错型、缺绑定和 v1 兼容；只做了源码复核，前述 74 项不覆盖本改动。容器文本、对象、返回槽及写入不在本轮范围内。

| 验收层 | 入口及证据 |
| --- | --- |
| 主机 | 六个宿主无关 crate 的严格 Clippy 已通过；`RurealGlue.ubtplugin.csproj` 已针对 UE 5.8 独立构建成功。`cargo fmt --all -- --check` 仍报告格式差异；当前 ABI/IR 的完整契约对照仍待验收。 |
| 文本编组 | RFT2 Rust 回归覆盖旧协议碰撞、空字段、UTF-8 和畸形帧。`Rureal.InteropProcessEventTextRoundtrip` 验证直接参数、Optional 返回和 Array 引用回写；`Rureal.InteropOptionalTextProperty` 验证按名和按路径的属性写入在畸形帧下保留 `None` 或旧值，合法空文本写为 `Some`。其它文本容器及结构体属性通道尚未逐格验收。 |
| 整属性回写 | `Rureal.Interop.ReplacePathValue` 验证宿主按真实 `FProperty` 暂存、拒绝错误子树及重复键/元素；覆盖宽整数、嵌套 Map/Array、Optional 与稀疏 Struct。`Rureal.InteropProcessEventContainerPropertyWriteback` 验证真实 `#[uclass]` Map、Set 和 `#[ustruct]` 的合法替换、清空及拒绝，且失败保留旧属性与调用方输出。生成的受检 setter 和 thunk 不回退至旧增量路径。显式增量 API 不承诺整容器回滚；仍需对齐所有宿主、UHT、生成器和宏的准入，并补未经验证的值种类与生命周期。 |
| Win64 UE | 按 [ABI 契约](Abi-Contract.zh-CN.md) 清理过期产物并重建宿主和脚本；执行描述符、真实 K2、委托容器、SCS/reinstance、异步与多 World 回归。 |
| 内容 | `Rureal.ContentSnapshotFixture` 用合成快照覆盖三阶段采集断言，以及孤立键与退役 ID 反例。真实非空资产仍由 `rureal.CaptureSnapshotFixture` 取证；使用 `M5-04` 的打包探针从运行时加载保留资产；编辑器采集和打包探针分别取证。 |
| 网络与交付 | 使用双端进程及 NetDriver 验收 RPC、校验失败、RepNotify 和复制条件。按目标和配置分别记录 Cook/Package 与冷启动；Client/Server、Mac/Linux/Arm64 由对应 runner 取证，不外推 Win64。 |
| 性能与发布 | 建立同目标 UnrealSharp 对照和稳定基准后，再设预算并决定快路；按 `M6-06` 独立复核源码链路、UE 行为及全清理产物。 |

## 5. 历史验证

### 宿主无关 Rust

`cargo test -p rureal -p rureal-core -p rureal-macros -p rureal-codegen -p rureal-sys -p xtask` **通过**：rureal 6、rureal-core 107、rureal-codegen 48 + 生成源码编译 3、rureal-macros 16、xtask 15 + 内容 6 + 目录 4 + 投放 16，其余 crate 全部通过。`cargo fmt --all` 已执行。`xtask check` 新增 `uenum` 判别值范围/重复/非字面量诊断、大小写不敏感枚举值名与字段名重复诊断及对应单元与脚本扫描回归；`xtask stage` 新增按身份命名清单、宿主身份筛选与 UBT 收据修补回归。本轮还覆盖 schema v2 导出器、`FText` 身份往返、事件/RPC 的 `ProcessEvent` 入口、稀疏委托与单播返回值/纯出参/InOut/对象类接口参数、参数方向核验、位域 bool 帧槽、对象/接口槽校验、结构化错误、共享 ABI 声明、内容快照构建期接入与脚本枚举措界回归。

### Win64 / UE 5.8 Development Editor

| 验证 | 命令与结果 |
| --- | --- |
| 编辑器构建与投放 | `Build.bat RurealTemplateEditor Win64 Development -Project=… -WaitMutex` **Succeeded**；后置 `xtask stage` 生成并部署版本化 DLL 与 schema 2 清单。 |
| UE 自动化 | `Automation RunTests Rureal`：**49 项全部通过**，包括令牌任务回滚、依赖实际加载校验、前向帧具体失败原因、动态接口跨世代往返、热重载备份/恢复成功与失败注入、待编译类/模块扩展/已编译类绑定回滚、类通知延迟、四类内容快照导出、受限帧槽位/结构体/对象校验、数组/Map/Set 返回值、描述符与访问器拒绝、空/重复类函数与属性及不支持属性类型拒绝、枚举判别值越界拒绝、委托签名/移除、属性访问、K2 图、失败入口回填和卸载安全。日志：项目 `Saved/Logs/RurealRoadmapVerify33.log`。 |
| Win64 Shipping 打包与冷启动 | `BuildCookRun -clientconfig=Shipping -cook -allmaps -build -stage -pak -archive` **BUILD SUCCESSFUL**（578 包）；归档 manifest 身份 Shipping/Game/release；冷启动入口探针与宿主 `Startup.txt` 均确认模块加载且 `pending=3 failed=0`。证据：项目 `Saved/Logs/RurealShippingStartup.txt`。 |
| 无界面 PIE | `rureal.TestPIE`：**PASSED**，`instances=1 beginPlay=1 tick=147`。日志：项目 `Saved/Logs/RurealRoadmapPIE2.log`。 |

本轮验证中修正的真实缺陷：`BuildCallFramePlan` 不再依赖属性链顺序，并以槽位最大对齐代替宿主函数的不可靠 `GetMinAlignment`；委托移除夹具改用具体内联多播属性与实例函数；`DelegateValue::{I32,Bool,U8}` 现同时写入宿主实际读取的 `Bits` 载荷；类属性诊断文本不再与结构体字段诊断重叠；投放清单按目标/配置隔离并在投放后修补 UBT 收据，解决 Editor 与 Shipping 共用清单导致的错 DLL 打包；脚本类注册新增 `OnFEngineLoopInitComplete` 后备入口，覆盖 `OnPostEngineInit` 早于模块启动的打包时序；热重载备份/恢复改用二进制文件读写，并在 `MakeDirectory` 后显式验证目录；四类内容导出改为初始化后的可调用 API，避开 `-ExecCmds` 启动阶段不执行导出的问题。未执行 Client/Server、Mac/Linux/Arm64、双端网络与 UnrealSharp 性能对照。

### 历史验证：Win64 / UE 5.8 Development Editor

> 本节结果早于后续的 ABI、生成器、宏与宿主校验改动，**不能作为当前工作树的验证证据**。当前工作树必须先重新生成绑定、构建并重跑同一套用例。

| 验证 | 命令与结果 |
| --- | --- |
| 宿主无关 Rust | `cargo test -p rureal -p rureal-core -p rureal-macros -p rureal-codegen -p rureal-sys -p xtask` 通过，包含生成源码编译与内容快照生成回归。 |
| 编辑器构建与投放 | `Build.bat RurealTemplateEditor Win64 Development -Project=… -WaitMutex` 通过；验证中先用 `-ForceHeaderGeneration` 刷新 UHT，修复编译问题后重建。启动日志确认加载 `rureal_template-e2ea80a0167b8796.dll`。 |
| UE 自动化 | `Automation RunTests Rureal`：**27 项全部通过**，包括真实 K2 图、反向帧失败不写回、失败入口反射回滚、属性访问、SCS 描述符校验、取消重入和拒绝卸载。日志：项目 `Saved/Logs/RurealRoadmapFinal.log`。 |
| 无界面 PIE | `rureal.TestPIE`：**PASSED**，`instances=1 beginPlay=1 tick=145`。日志：项目 `Saved/Logs/RurealRoadmapPIE.log`。 |

上述结果只覆盖所列目标与用例。未重新执行 Cook/Package、Shipping、双端网络、其它平台或等价 UnrealSharp 性能对照；`Rureal.Benchmark` 自动化通过不代表性能预算达标。G1–G3 的未完成条目不变。

### 历史验证记录

以下为改动前的历史验证记录，不代表本轮实现已通过。记录环境为 Windows x86_64、Rust 1.100.1、UE 5.8；结果只覆盖所列命令与目标。

| 验证 | 命令与结果 |
| --- | --- |
| Rust 格式与静态检查 | `cargo fmt --all -- --check`；`cargo clippy -p rureal -p rureal-codegen -p rureal-core -p rureal-macros -p rureal-sys -p xtask --all-targets -- -D warnings`，均通过。 |
| 宿主无关测试 | `cargo test -p rureal -p rureal-codegen -p rureal-core -p rureal-macros -p rureal-sys -p xtask`：**147 项通过**（rureal 1、codegen 32、codegen 生成物编译 3、core 82、macros 12、xtask 17）。 |
| 生成物类型检查 | `cargo test -p rureal-codegen --test generated_compile`：v1 兼容 schema 与 v2 枚举/属性/容器/委托/方向/默认值/命名冲突 schema 在独立 Cargo 工程中通过 `cargo check`；真实 Win64/UE 5.8 反射语料（518 分片、9119 类、11089 函数）生成的绑定通过 `cargo check -p rureal-engine`。 |
| UE 夹具与投放 | `Rust/crates/rureal_template` 由理想构建身份投放为 `Binaries/Rust/Win64/rureal_template-<hash>.dll` 与 schema 2 清单；UE 启动日志确认模块、类、实例和默认组件加载。 |
| UE 自动化 | `UnrealEditor-Cmd.exe ... -ExecCmds="Automation RunTests Rureal; Quit" -unattended -nop4 -nosplash -nullrhi`：**21 项全部通过**，覆盖类型注册、元数据、组件覆盖、异步动作、宽整数/容器、u32、位域、结构体宽字段、对象/弱/懒引用与过期 id、接口实现分派、ref/const ref/纯 out、DataTable 行、K2 图、卸载安全、调度基准、任务生命周期与自检。 |
| 调度基准 | `Rureal.Benchmark` **通过**：11 样本 × 1000 迭代、P50/P95；本次 Win64 Development 结果：原生 `GetActorLocation` 5.40 ns/op、Rust 无参 3288.70/3432.00 ns/op、Rust int32 入参+返回 3330.90/3811.60 ns/op；报告写入 `Saved/Rureal/Benchmark.md`。Blueprint/UnrealSharp 对照类未加载，记为 N/A。 |
| PIE 生命周期 | `UnrealEditor-Cmd.exe ... -ExecCmds="rureal.TestPIE" ...`：**PASSED**，`instances=1 beginPlay=1 tick=147`。 |
| Cook / Package | `RunUAT BuildCookRun -platform=Win64 -clientconfig=Development -cook -allmaps -build -stage -pak -archive`：**BUILD SUCCESSFUL**，578 个包、IoStore/Pak 生成成功；打包进程启动日志确认 `rureal_template-2f378eb79caec1ac.dll` 加载、3 个脚本类注册。为绕过与本插件无关的 UnrealSharp `BuildUserSolution` 冲突，Cook 时临时禁用了 UnrealSharp 插件；项目描述符已恢复。 |
| 编辑器模块构建 | `Build.bat RurealTemplateEditor Win64 Development -Project=...`：**Succeeded**，覆盖 `Rureal`、`RurealEditor`、清单 v2 读取与投放。 |

| K2 图 | `Rureal.K2Graph` **通过**：函数图与自定义事件图均能执行 Rust 实例/静态调用，Ping 返回值进入后续 AddToCounter、const ref 与纯 out 结果进入后续节点；BP 子类继承脚本默认组件与修改后的 CDO 默认值。修复点包括 `Stack.CurrentNativeFunction` 取被调函数、按 `PropertiesSize` 分配 BP 帧、消费 `EX_EndFunctionParms`。 |

**尚未执行：** 双端网络复制、Shipping Cook/Package、Mac/Linux/Arm64、完整性能预算与同目标 UnrealSharp 对照。这些条目不得因上述编译、自动化、PIE、基准或 Cook 通过而勾选。

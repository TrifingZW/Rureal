[English](README.md) | 简体中文

<!-- PROJECT LOGO -->
<br />
<div align="center">
  <a href="https://github.com/TrifingZW/Rureal">
    <img src="Resources/Icon.png" alt="Logo" width="128" height="128">
  </a>

  <h1 align="center">Rureal</h1>
</div>

# 关于

Rureal 是一个面向 Unreal Engine 5 的 Rust 脚本方案。它希望在不侵入引擎内部实现的前提下，让 Rust 站到 C++ 与蓝图之间：既保留引擎反射、蓝图和资源系统的能力，又提供接近现代 Rust 生态的开发体验。

## 哲学

Rureal 以 [UnrealSharp](https://github.com/UnrealSharp/UnrealSharp)（Unreal 侧的 C# 脚本方案）作为能力基线，以 [gdext](https://github.com/godot-rust/gdext)（Godot 的 Rust 绑定）作为 API 人体工程学参考。它不试图逐行复刻某一种既有实现，而是把托管运行时的成熟能力，翻译为适合 Rust 所有权模型的原生机制。

## 特性

Rureal 以脚本类型为中心组织能力。

- **脚本类型**：支持从引擎类派生脚本类，并允许蓝图继续派生脚本类。脚本类可以声明属性、函数、默认组件、组件覆盖、复制规则、远程调用和生命周期行为，设计者可以在蓝图层调整默认值与组件配置。
- **反射契约**：支持脚本结构体、枚举、接口和委托。结构体可用于字段级同步和按值调用；枚举可进入属性与函数签名；接口和委托可用于蓝图与 Rust 之间的契约表达。类型在编译期生成描述符，在模块加载时注册到引擎反射系统。
- **引擎调用**：支持引擎函数的反射调用。调用参数通过参数帧编组，对象、字符串、容器、结构体和基础数值按各自的安全路径读写；调用结果与输出参数回填到 Rust 值。函数布局按需解析并缓存，使脚本无需在编译期绑定具体引擎符号。
- **值模型**：支持常用容器、可选值、对象引用、类引用、软引用、弱引用和懒引用。对象引用区分拥有与非拥有语义；软引用可按路径解析；容器与可选值通过统一的路径访问模型处理。
- **调度与生命周期**：支持异步动作、延迟、计时器、静态变量和游戏线程调度。异步加载通过引擎流式加载系统完成，世界清理和模块卸载会回收相关回调与载荷，避免跨动态库边界悬挂。脚本任务由宿主跟踪；模块卸载会拒绝新任务、销毁排队载荷，并等待已开始的后台任务完成后再释放动态库。
- **编辑器集成**：脚本类可参与蓝图编译，资产可打开对应脚本源码，类型和项目可通过向导创建，热重载可重新构建并加载脚本模块，诊断命令可转储脚本类型与宿主绑定。
- **构建工具链**：引擎反射元数据导出、Rust 绑定生成、脚本模块构建与投放、按目标类型和构建配置选择运行档位。可选的编辑器快照可生成主资产、Gameplay Tags、资产型 String Tables 和碰撞通道及配置的 Rust 标识。Cargo 读取快照时无需启动引擎；生成的标识只描述快照内容，不保证任意内容已进入 Cook。在 Win64 / UE 5.8 上，Game Development 与 Shipping 已完成构建、Cook、Package 和打包后冷启动；生成结果不进入源码版本库。
- **验证体系**：Rust 单元测试、宏与类型系统测试、编辑器自动化、蓝图与 PIE 冒烟、调用栈基准。当前 Win64 / UE 5.8 编辑器审计执行 144 项自动化测试。验证覆盖仍在扩展，当前结论只代表已测试范围。

## 行为

1. **构建阶段**：UBT/UHT 运行 `RurealGlue` 导出器，按模块写出反射快照。存在 `<Project>/Rust/Cargo.toml` 时，插件的构建后步骤读取快照，生成绑定，并为当前 Unreal 目标构建和投放项目脚本模块的动态库及清单。外部脚本 crate 可在导出后单独投放。
2. **加载阶段**：宿主扫描运行目录中的模块描述，优先读取完整的 `RurealLoadOrder.json`；否则按依赖顺序加载动态库，并在每一批就绪模块内按优先级/名称排序。投放清单按构建身份命名（`<module>.<Configuration>.<TargetType>.RurealLoad.json`），使 Editor 与打包目标可以共存；宿主只选择与当前可执行文件身份匹配的清单。每个模块在入口处注册枚举、结构体、委托、接口和脚本类；结构体按依赖关系重试注册，脚本类在引擎初始化后完成编译与挂接。注册失败会记录明确诊断，而不会让宿主静默崩溃；启动摘要写入 `Saved/Rureal/Startup.txt`，包含待处理与失败的脚本类计数。
3. **运行阶段**：脚本调用从对象进入 Rust 实例。调用前后按需同步脚本属性；引擎函数通过反射参数帧执行，输出参数与返回值回填。脚本 panic 在动态库边界被捕获并上报，不会穿透到引擎调用栈。对象销毁、世界清理和模块卸载会按各自的边界回收实例、引用、计时器、延迟任务和异步载荷。
4. **编辑器阶段**：脚本类参与蓝图编译与父类解析；资产动作、源码导航、类型向导和项目模板把脚本开发接入既有编辑器工作流。热重载会重新构建并加载模块；存在存活脚本实例时，请求进入队列，待实例销毁后再执行，以避免把旧动态库中的 Rust 状态迁移到新库。
5. **调度**：脚本执行保持在游戏线程；异步加载、计时器和延迟任务通过宿主调度回到游戏线程。对象引用以“索引加序列号”表达，弱引用解析时校验序列号；实例存储使用占用计数，使销毁期间的活跃访问可以安全完成。

## 布局

Rureal 安装后会同时占用插件自身目录与项目级的脚本、构建和缓存目录。

```text
<Project>/
├─ Plugins/Rureal/         插件本体
├─ Rust/                   项目级 Rust 脚本模块
├─ Binaries/Rust/          按平台投放的脚本动态库与加载描述
├─ Intermediate/Rureal/    反射描述、绑定生成与编译中间物
└─ Saved/                  日志、缓存与基准输出
```

插件本体内部按职责划分：

- 宿主与运行时：对象生命周期、反射注册、参数编组、模块加载。
- 绑定与扩展：对象引用、容器、字符串、数学类型和引擎能力封装。
- 编辑器集成：蓝图编译、资产动作、源码导航、热重载、向导与诊断。
- Rust 工作区：运行时核心、过程宏、代码生成器、引擎绑定与构建工具。
- 模板与资源：项目模板、插件模板、图标与插件内容。
- 构建自动化：面向 Unreal 构建与打包流程的脚本源码。

构建自动化源码属于插件源码；其编译产物和中间记录属于生成物。生成物不应进入版本库，清理后可由标准构建重新产生。

项目级目录只承载业务脚本、生成绑定、投放产物和编辑器状态，不修改引擎安装目录。构建中间物与投放产物都可以删除并重建；业务脚本工作区是唯一应当纳入版本管理的项目级脚本资产。

## ABI 与反射快照升级

| 版本线 | 当前值 | 用途 |
|---|---|---|
| `host-abi` | `6` | 宿主表、DLL 握手与必需绑定 |
| `class-abi` | `24` | 脚本类描述符 |
| `type-abi` | `9` | 脚本枚举、结构体、接口与委托描述符 |
| `reflection-schema` | `2` | 已有 UHT JSON 模式（`schemaVersion`） |
| `reflection-ir` | `1` | 导出器与生成器必须匹配的标记（`irVersion`） |

这些版本与投放清单格式、各绑定键版本及宿主可选能力相互独立。当前快照版本不代表所有反射签名都受支持。

1. 关闭编辑器和正在运行的游戏。同版更新 Rureal 宿主与 Rust 依赖，包括外部脚本 crate 使用的依赖。
2. 清理过期生成物：`<Project>/Intermediate/Rureal/Reflection`、受影响的 Cargo 构建产物（含生成绑定），以及 `<Project>/Binaries/Rust/<Platform>` 下受影响的动态库及 `*.RurealLoad.json` 清单。若有过期的生成版 `RurealLoadOrder.json`，也一并清理。保留脚本源码，删除清单等产物前记录模块依赖、卸载策略和 feature 设置。
3. 清理并重建所需的 Unreal 目标，让 UBT 重新运行 UHT 和当前的 `RurealGlue` 导出器。UHT 将 `*.rureal.json` 写入 `<Project>/Intermediate/Rureal/Reflection`。取消设置 `RUREAL_REFLECTION_DIR` 以使用该目录，或将其指向同一目标新导出的快照目录。该变量只覆盖 Cargo 和投放工具的读取路径，不改变 UHT 的输出路径。
4. 由构建后步骤重建并投放项目脚本模块。对于 Unreal 构建未投放的外部 crate，从 `<Project>/Plugins/Rureal/Rust` 运行 `cargo xtask stage`：`--project` 传入项目目录的绝对路径，`--manifest` 传入外部 crate 的 `Cargo.toml` 绝对路径，`--versioned --target <Name> --target-type <Type> --configuration <Configuration> --platform <Platform>` 与本次 Unreal 构建对应。传入 `--manifest` 时，若未显式选包，投放工具从该文件读取包名。`--target-type Editor` 启用编辑器脚本分支；`--editor` 仍可用于简写编辑器模式，但不能替代完整构建身份。参见 [C++/Rust 模板](Templates/Blank/README.md)和 [纯 Rust 模板](Templates/RustOnly/README.md)。
5. 投放时恢复原设置：按需重复传入 `--dependency <Module>`，用 `--not-unloadable` 或 `--unloadable` 明确卸载策略，并按需传入 `--features`。若需要为本次构建重新生成 `RurealLoadOrder.json`，在最后一次投放时加上 `--load-order`。对所需目标和配置逐一重新导出、构建并投放，再按需用新产物打包。这是源码构建流程，不代表已验证 Cook、Package 或打包后冷启动。

宿主 ABI 6 移除了必需绑定 `GetArrayRawData`。ABI 5 与 ABI 6 的宿主和脚本 DLL 双向不兼容。宿主在调用入口前检查 DLL 导出的版本，Rust 入口在使用绑定前检查宿主表版本。ABI 5 引入的 RFT2 协议不变，普通和空 `FText` 仍须加帧。

schema v1 快照，以及 `irVersion` 缺失或不匹配的 schema v2 快照，均会被拒绝。应重新构建并投放 DLL、重新导出不兼容的快照，不要手改版本字段或复用过期的生成 Rust 代码。旧式 `<Module>.RurealLoad.json` 在被 `<Module>.<Configuration>.<TargetType>.RurealLoad.json` 取代前，仍可供 `stage` 读取模块依赖和卸载设置；这不代表兼容旧 ABI 或 IR。参见 [ABI 契约与发布清单](Docs/Abi-Contract.zh-CN.md)。

Rust 源码迁移：

- **宽整数**：旧 `Number` 通道不再接受 `i64`、`u64` 或底层为 64 位整数的枚举，即使值很小且能精确表示，读取仍返回 `NaN`，写入仍失败。请改用精确的 `Bits` 接口或强类型整数访问器。
- **声明默认值**：`#[uclass]` 的标量 `i64`/`u64` 属性和 `#[ustruct]` 的同类字段不接受显式 `default`，包括 `0`。省略后隐式为零；需要非零值时，在运行时通过强类型接口设置。
- **Map 与 Set 插入**：安全的属性接口 `map::add` 和 `set::add` 改为接收 `&OwnedScriptValue`，不再接收 `&ScriptValue`（Map 的键和值都要转换）。可使用 `ToOwnedScriptValue` 或拥有式构造函数。`CallBuffer` 和委托 `ContainerInputs` 的原始帧方法 `add_param_map_value`、`add_param_set_value` 仍接收 `&ScriptValue`，且为 `unsafe`：非空字符串指针必须指向可读、以 NUL 结尾的 UTF-8，且内容在调用返回前始终有效、不变。生成的容器包装函数在内部维持这些缓冲区的生命周期。
- **结构体按字节复制**：对顶层结构体参数或返回值做按字节复制的生成调用包装函数（含其 `_with_defaults` 变体）现在是 `unsafe`。加入 `unsafe` 调用前，请核实并记录如何满足生成的 `# Safety` 契约：字段偏移与表示须匹配运行时布局，所需字节须已初始化且有效，复制须满足不重叠和所有权要求。`Copy`、槽位路径与大小检查以及 `assert_layouts` 都不足以证明兼容。
- **字节存储的枚举**：顶层调用帧中以 `FByteProperty` 存储的枚举可能导出为 `uint8`（Rust 中为 `u8`），即使枚举声明的底层类型更宽。请以重新生成的签名为准，不要假定参数或返回值仍使用枚举新类型。

## 限制

Rureal 仍在成长阶段，当前不适合被描述为 UnrealSharp 或 C++ 的完整替代品。

- **类型覆盖**：生成绑定已覆盖函数调用，以及强类型枚举/flags、属性访问器、已证结构体、常用容器、类型化单播/多播/稀疏委托操作（含单播返回值、纯出参、标量/字符串 InOut 与对象/类/接口参数），并可通过 `ProcessEvent` 分派 Blueprint/原生事件。原生 RPC 复用 `ProcessEvent` 的 callspace 逻辑，远端发送与本地执行遵循引擎规则。暂不支持的签名（例如元素类型不支持的委托容器、带返回值或出参的非原生 RPC、CustomThunk 或通配签名、调用帧中的 Optional/Weak/Lazy 参数、浮点 Map 键和嵌套容器帧）按成员隔离并保留稳定原因码，不再使整批失败；这些成员仍不会出现在绑定结果中。委托源码路径支持部分非嵌套数组、Map、Set 的输入以及单播的输出和返回；Map 键和 Set 元素限于受支持的整数类型。这不代表这些组合已通过 Unreal 运行时或打包验证。 `FText` 值在暴露显示文本的同时保留本地化命名空间、键与源字符串。
- **调用与复制**：生成的前向调用支持普通原生函数（含静态调用）以及上文所述的事件和 RPC 路径。帧支持按签名和槽位核验；弱引用和懒引用槽不受支持。脚本类暂不能从另一个脚本类派生；此类声明在注册阶段被明确拒绝并提示改用引擎基类，因为派生实例不包含父脚本的 Rust 状态。脚本函数可返回数组、Map、Set 和单值，Optional 容器仍通过出参发布。Blueprint/原生事件与原生 RPC 走 `ProcessEvent` callspace 分派；带返回值或出参的非原生 RPC、通配签名和 CustomThunk 仍需类型安全适配器。动态脚本类无法实现原生 `INotifyFieldValueChanged`，请求 `FieldNotify` 的生成属性在注册阶段拒绝；`FieldNotify` 可通过手写原生适配器（`RsFieldNotifyAdapter`）使用，并由 `Rureal.Runtime.FieldNotifyAdapter` 验证。生成类没有实例级自定义复制条件钩子；`custom_replication` 在生成期拒绝，此类字段保留本地访问，但不进入复制布局。
- **结构体布局**：结构体镜像只覆盖经过验证的定长值类型。含引用、容器、位域或隐藏布局的结构体不会被按字节镜像，以避免内存错位；脚本结构体字段使用精确整数路径，不再经过 `f64` 中转。部分常用引擎能力仍需手写适配器。
- **热重载**：没有托管运行时级别的原地补丁能力。存在存活脚本实例时，重载会排队等待实例销毁；标记为不可卸载的模块会阻止热重载；后台任务必须在模块释放前排空。这是安全取舍，不是完整的即时热更新。
- **平台支持**：当前仅认证 Win64。Win64 / UE 5.8 已验证 Editor Development（144 项自动化）、Game Development 与 Game Shipping（构建、Cook、Package 及打包后冷启动）。Editor Shipping 因引擎不支持该配置而标记为 `Unsupported`。Mac、Linux、Arm64、Client/Server、其它目标及其它 UE 版本均为 `NotRun`，不能从 Win64 构建推断其行为。
- **模块与打包**：跨模块依赖可在加载清单中声明，并由宿主排序；自动推断和跨平台构建仍在完善。Win64 Game Development 与 Shipping 已在夹具项目上端到端通过构建、Cook、Package 和打包后冷启动；Editor 打包、Client/Server 和跨平台打包仍为 `NotRun`，需要持续覆盖。
- **性能**：反射调用比静态绑定多一层布局解析与参数帧开销。高频调用、海量容器和大型结构体需要谨慎评估；生成代码的缓存、编组和批处理仍有优化空间。
- **版本耦合**：Rureal 与引擎版本、反射元数据和动态库 ABI 存在耦合。升级引擎或改变构建配置时，需要重新生成反射与绑定，并重新验证脚本模块。
- **工具链**：诊断、代码生成测试和编辑器反馈仍在补齐。当前能力适合验证方向、开发原型和受控项目，不应被理解为已经具备成熟产品的全部边界。

## 来源与致谢

Rureal 的能力边界来自 [UnrealSharp](https://github.com/UnrealSharp/UnrealSharp)。它提供了一个成熟的 C# 方案作为参照：如何用反射暴露引擎类型，如何组织脚本类与用户类型，如何把编译、生成、编辑器集成和打包串成一条工程链路。Rureal 研究这些领域模型，并以 Rust 的方式独立实现对应能力，而不是复制其托管运行时。

Rureal 的 API 人体工程学来自 [gdext](https://github.com/godot-rust/gdext)。它展示了 Rust 绑定可以如何尊重所有权、借用和错误边界，如何用自然的 Rust 表达方式承载引擎对象、容器和值类型。Rureal 借鉴这些设计取舍，但不把面向对象的 C# 习惯直接翻译成 Rust。

Rureal 自身采用 MIT 或 Apache-2.0 双许可。UnrealSharp 采用 MIT 许可，gdext 采用 MPL-2.0 许可。当前 Rureal 仅参考二者的公开领域模型、API 设计与工程取舍，不包含二者的源码；若未来引入或修改其源码，相关文件将继续保留原许可与版权声明，并单独列出第三方声明。

> [!IMPORTANT]
>
> 感谢 UnrealSharp 与 gdext 的维护者和贡献者，感谢 Unreal Engine 与 Rust 社区，以及所有提出问题、提交代码、分享经验的人。开源社区的每一份馈赠，都让这个项目得以继续。

## 参与贡献

欢迎参与改进。功能建议、问题反馈与代码改动都可以通过 Issue 或 Pull Request 提出；参与前请阅读仓库的 [`CODE_OF_CONDUCT.md`](CODE_OF_CONDUCT.md)。

1. 复刻（Fork）本仓库
2. 创建功能分支（`git checkout -b feature/your-feature`）
3. 提交改动（`git commit -m 'Add your feature'`）
4. 推送分支（`git push origin feature/your-feature`）
5. 发起 Pull Request

如果只是想提出建议，也可以直接创建带 `enhancement` 标签的 Issue。

### 贡献者

<a href="https://github.com/TrifingZW/Rureal/graphs/contributors">
  <img src="https://contrib.rocks/image?repo=TrifingZW/Rureal" alt="贡献者" />
</a>

## 许可

本项目采用双许可，可在 MIT 与 Apache-2.0 之间选择。仓库根目录的 [`LICENSE-MIT`](LICENSE-MIT) 与 [`LICENSE-APACHE`](LICENSE-APACHE) 分别为对应许可文本；`Rust/Cargo.toml` 中的工作区声明为 `MIT OR Apache-2.0`。

## 联系

维护者：TrifingZW

- 邮箱：<TrifingZW@gmail.com>
- 仓库：[https://github.com/TrifingZW/Rureal](https://github.com/TrifingZW/Rureal)
- 问题反馈：优先使用仓库的 Issues

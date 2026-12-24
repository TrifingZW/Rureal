# Rureal 代码生成重构方案

> 本方案为待实施设计，按路线安排启用。当前项目进度与开发顺序统一见 [开发路线](../Roadmap.zh-CN.md)。

> 方案稿，尚未实施。适用范围为 UE 5.9、Win64 x64、Rust 2024。文中的新目录、命令参数和宏参数均为设计示例。现有构建命令在各阶段通过验收后再切换。

## 1. 写脚本时应该看到什么

开发者在 Zed 里输入 `ue::`，能看到当前 Unreal Target 中有公开 Rust 绑定的模块。跳转到 `AActor` 会打开 `engine/actor.rs`。启用原生插件并重新构建后，插件的反射类型出现在相应模块下。禁用插件后，引用这些类型的脚本会在编译时收到明确错误。

```rust
use rureal::prelude::*;
use ue::core_uobject::FVector;
use ue::engine::{AActor, SystemLibrary};
use ue::umg::UUserWidget;
use ue::rureal::URsBlueprint;
```

`rureal` 提供脚本宏、对象引用、容器和运行时。`ue` 是生成包 `rureal-bindings` 的 Cargo 依赖别名。`ue::rureal` 对应插件中的原生 UE 模块 `Rureal`。普通 Rust 脚本包 `my-module` 仍然由用户维护，构建为 `cdylib`。

本次保留 `AActor`、`FVector`、`SystemLibrary` 等现有公开名称和调用方式。继续沿用现有对象有效性检查、强弱引用、借用、错误返回和参数编组。类型改名、重新设计 UObject 所有权以及补齐所有结构体的按值调用分别立项。

### 1.1 已确定的组织规则

| 对象 | 生成方式 |
| --- | --- |
| 本次 UHT 会话 | 一份完整的模块清单和按模块分片的反射数据 |
| 引擎及引擎插件模块 | 集中编入 `rureal-engine`，每个 UE 模块有自己的 Rust 模块 |
| 项目及项目插件的原生模块 | 每个有绑定的模块默认一个 Cargo Package，循环依赖的模块合并编译 |
| 有 Rust 定义的反射类型 | 每个类型一个源文件，所属模块显式重导出 |
| 所有公开模块 | 由 `rureal-bindings` 统一导出，导入路径独立于内部分包 |
| 脚本模块 | 按现有脚本发现规则构建和部署，生成包不参与 DLL 发现 |

生成器源码和生成物统一使用 **`engine.rs` 与 `engine/actor.rs`** 的现代 Rust 模块布局。所有层级均禁止生成 `mod.rs`。Rust 的 `mod` 声明照常使用。Workspace 沿用项目的 `edition = "2024"` 和 `resolver = "3"`。

## 2. 现有链路和基线

下文源码路径默认相对 `Plugins/Rureal/`。`<Project>` 指 `.uproject` 所在目录。

| 位置 | 现有行为 | 本次改动 |
| --- | --- | --- |
| [ReflectionExporter.cs](../../Source/RurealGlue/Exporter/ReflectionExporter.cs) | 遍历 UHT 会话，结构体收集受镜像条件限制，空分片跳过 | 持久化模块归属，将声明收集与绑定支持分开 |
| [ReflectionSpecs.cs](../../Source/RurealGlue/Exporter/ReflectionSpecs.cs) 和 [TypeMapping.cs](../../Source/RurealGlue/Exporter/TypeMapping.cs) | 定义导出契约及类型映射 | 补全模块身份、声明和布局证据的表达 |
| `rureal-codegen/src/generator.rs`（P6 已删除，基线记录） | 汇总所有分片，扁平化后写单文件和 C++ 胶水 | 保留全局解析能力，增加模块与包规划 |
| [render.rs](../../Rust/crates/rureal-codegen/src/render.rs) | 一个字符串包含所有类型、布局检查、调用计划和导出符号 | 分离类型输出、模块索引、目标级汇总和 DLL 导出 |
| `rureal-engine/build.rs` 和 `rureal-engine/src/lib.rs`（P6 已删除，基线记录） | 在 `OUT_DIR` 生成并包含 `generated.rs`，同时装配手写扩展 | 在脚本 Cargo 解析前准备好源码和清单，保留手写扩展 |
| [generate.rs](../../Rust/xtask/src/generate.rs) | 额外输出供检查的单文件副本 | 直接准备开发和构建实际使用的工作区 |
| [stage.rs](../../Rust/xtask/src/stage.rs) 和 [artifact.rs](../../Rust/xtask/src/artifact.rs) | 选择快照并调用 Cargo | 构建前验证目标、生成清单、宿主指纹和 Cargo 图 |

在本机 `RurealExampleEditor / Development / Win64 / x64` 的 UE 5.9.0 样本中，UHT 清单有 705 个模块，现有导出产生 680 个分片，其中 670 个为引擎侧，10 个为项目侧。分片里有 10,368 个类、383 个接口、25 个结构体和 3,595 个枚举。脚本实际使用的 `generated.rs` 为 196,727,440 字节，3,987,648 个换行符。

当前分片中有 3,243 个被引用、在全部分片中找不到定义的不同结构体路径。它们需要逐项分类。这个数字不能直接当作 UHT 漏导数量。清单与分片相差的 25 个模块也需要通过模块清单区分空模块、仅含未支持声明和导出失败。

这些数字只描述一个样本。验收以同次 UHT 会话和同一份快照为依据，避免把样本数固化成规则。README 中的 UE 5.8 自动化结果不能代替本次 UE 5.9 验证。

### 2.1 参考实现

- UnrealSharp 的 [ModuleUtilities.cs](../../../UnrealSharp/Source/UnrealSharpManagedGlue/Utilities/ModuleUtilities.cs) 从 UHT Session 发现包并分析引用。[PackageUtilities.cs](../../../UnrealSharp/Source/UnrealSharpManagedGlue/Utilities/PackageUtilities.cs) 使用模块归属信息。[UnrealSharp.csproj](../../../UnrealSharp/Managed/UnrealSharp/UnrealSharp/UnrealSharp.csproj) 集中编译引擎生成代码。Rureal 沿用这个分组思路，保留所有声明的处理结果。
- 同工作区的 `gdext/godot-codegen/src/generator/classes.rs` 按类输出并统一重导出。Rureal 借鉴类型和固有方法同 crate 编译的做法，文件布局按本项目的 `foo.rs + foo/` 约定执行。

## 3. UHT 负责决定生成范围

### 3.1 导出顺序

1. 遍历 `Factory.Session.Modules`，为每个模块记录 UHT 模块名、引擎归属、模块类型和关联包。保留没有反射声明的模块。引擎插件随 `IsPartOfEngine` 分类，项目插件随项目侧分类。
2. 遍历包和嵌套声明，按 UHT 给出的真实所属关系记录类、接口、枚举、结构体、委托签名、属性和函数。成员保留声明者，继承来的成员通过父类型关联。接口的多种 C++ 表示按 UHT 关系关联，避免生成重复身份。
3. 先登记声明，再解析父类、接口、字段、参数、返回值、委托和容器中的引用。遍历时使用已访问集合，支持前向引用和递归关系。
4. 单独收集布局、字段偏移、编组能力和诊断。现有结构体镜像条件移到这一层。缺少布局证据时仍保留声明和引用。不能表达的字段形状保留原始类别、所属成员及原因。
5. 稳定排序后写分片。每个模块要么有分片记录，要么明确标记为空。快照独立发布，生成工作区的发布见第 8 节。

导出者先在目标私有暂存区写分片、清单和摘要，校验通过后在目标锁内切换到完整的新一代快照。读取者在同一锁内选定代次、校验并读完所需文件，旧代次仅在没有读者使用后回收。失败时保留上次成功结果并向 UBT 返回失败。禁止用旧快照为失败的本轮构建签发成功记录。调用外部生成工具前释放发布锁并传递预期代次，防止子进程等待父进程持有的锁。

Rust 端只读取 UHT 已发布的清单和它列出的分片。禁止通过扫描 `Source/`、`.Build.cs`、插件目录、Rust `use` 或 Cargo features 增减反射范围。UE 的可选内容快照继续单独处理，不参与原生模块发现。

### 3.2 快照契约

沿用 `RurealSchema.json` 作为一次导出的入口。基线时（2026-12-22，P0 记录，P6 已移除相关旧路径）[导出器](../../Source/RurealGlue/Exporter/ReflectionExporter.cs#L1797) 的清单未写入完整目标身份，[EngineIdentity](../../Rust/crates/rureal-ir/src/model.rs) 也缺少 TargetType。现有 [identity.rs](../../Rust/xtask/src/identity.rs) 允许缺少清单的输入，`rureal-codegen/src/generator.rs`（P6 已删除）还会独立枚举目录。新契约下 `generate`、`stage` 和 codegen 共用严格的快照读取器，缺少清单、身份或分片表时拒绝输入。P1 的历史样本读取器只供对照测试使用。

| 信息 | 来源和校验 |
| --- | --- |
| TargetName | UBT 请求与 UHT Manifest 核对 |
| TargetType、Configuration、Platform、Architecture | 在 UHT 执行前由该次 UBT 请求显式传入，P0 验证具体传递方式。禁止从宿主进程、目录名或 PostBuild 参数推断 |
| 引擎版本、模块和声明 | 来自本次引擎与 UHT 会话。UBT 请求只标识本次构建，模块归属与类型范围仍以 UHT 为准 |
| Rust triple、profile | `xtask` 从构建请求确定。Win64 x64 对应 `x86_64-pc-windows-msvc`，只在明确的字段映射中转换 `x64` 与 `x86_64` |

正式构建逐项核对请求、清单与所有分片的共同身份字段。拒绝未知值或冲突值。UHT 被跳过时也要校验复用的快照与本次请求匹配。下表中的字段名为建议名，落地时对齐 `rureal-ir` 与 C# 序列化定义。

| 记录 | 必需信息 | 用途 |
| --- | --- | --- |
| 目标 | 引擎版本、Target 名和类型、Platform、Architecture、Configuration | 防止跨目标混用 |
| 快照 | Schema、IR、导出器版本、分片摘要及聚合摘要 | 校验输入完整性与兼容性 |
| 模块 | UHT 原名、`isPartOfEngine`、`moduleType`、包路径列表、空状态或分片引用 | 生成归属与覆盖报告 |
| 声明 | 完整反射路径、种类、源名称、所属包、成员、元数据和可用的布局证据 | 类型解析、文档与安全检查 |
| 引用 | 目标身份、引用发生处、引用类别 | 查找依赖和解释失败 |
| 诊断 | 稳定原因码、严重程度、声明路径、成员及参数位置 | 从生成报告追溯到 UHT 声明 |

以 UHT 完整类型路径作为主键，例如 `/Script/Engine.Actor`。验证声明种类和所属模块。成员以声明者和 UHT 成员身份区分。不要用短名、文件名、显示名或 Rust 别名查找类型。

旧分片中的 `externalTypes` 只说明本分片没有定义。先跨全部分片查找，随后才能判定是否缺失。若完整类型路径在两个分片中重复定义、模块归属冲突、分片丢失、摘要错误或目标身份不一致，停止生成，列出源分片和冲突位置。

设计基线契约为 Schema 3、IR 2（P2 已升级并实施为 Schema 5 / IR 4）。模块归属变为必需字段和声明表达改变时，按 [ABI 契约](../Abi-Contract.zh-CN.md) 同步升级导出器、IR、校验器、测试数据和文档。旧快照缺失这些信息时提示重新运行 UHT。单纯拆文件无需改变 Host ABI、Class ABI 和 Type ABI 的版本。若改变二进制契约，按各自规则另行升级。

### 3.3 每个声明都能查到处理结果

| 处理结果 | 示例或条件 | 允许的输出 |
| --- | --- | --- |
| 自动生成 | `AActor`、已验证的 `FVector` | 类型、可用的方法和相应的 trait 实现 |
| 手写适配 | 已有的 `FTransform`、`FHitResult` 等适配器 | 复用唯一实现，并验证与当前声明相符 |
| 仅记录元数据 | 缺乏布局证据的结构体 | 保留类型身份及诊断，禁止直接按值读写 |
| 成员受限 | 某个参数或容器无法安全编组 | 保留所属类型和其他可用成员，记录具体签名和原因 |
| 空模块 | 会话中存在且没有反射声明 | 保留清单记录，无需创建空 Package |

适配器注册表按完整路径关联实现，只能描述已发现声明的映射方式。适配器目标在本次 UHT 中不存在时，不生成对应 UE 类型。运行时自身提供的通用辅助类型继续由 SDK 管理。对缺失引用禁止猜测布局、补造类型、默认降为裸指针或悄悄移除参数。

## 4. 目录与 Cargo 依赖

### 4.1 三类目录的所有权

| 目录 | 维护者 | 规则 |
| --- | --- | --- |
| `Plugins/Rureal/Rust/` | 插件开发者 | 固定 SDK、宏、IR、生成器、xtask 与手写扩展，清空项目中间目录后依然能构建生成工具 |
| `<Project>/Intermediate/Rureal/` | UHT 和生成器 | 按目标生成的快照、绑定工作区、胶水和清单，可以重建 |
| `<Project>/Rust/` 及外部脚本包 | 用户 | 保持独立 Package 或原有 Workspace，保留清单、锁文件、profile、features 和运行时元数据 |

`Binaries/Rust/` 继续存放脚本 DLL、部署清单及加载顺序。生成绑定包只作为 Rust library 链接。不要将生成工作区放到脚本自动发现目录下。

### 4.2 一个目标的生成工作区

下文以 `<Bindings>` 表示已选目标的工作区根。示例省略未列出的模块。

```text
<Bindings>/
├── Cargo.toml
├── engine/
│   ├── Cargo.toml
│   └── src/
│       ├── lib.rs
│       ├── core_uobject.rs
│       ├── core_uobject/
│       │   ├── object.rs
│       │   └── vector.rs
│       ├── engine.rs
│       ├── engine/
│       │   ├── actor.rs
│       │   ├── character.rs
│       │   └── kismet_system_library.rs
│       ├── umg.rs
│       └── umg/
│           └── user_widget.rs
├── modules/
│   ├── rureal/
│   │   ├── Cargo.toml
│   │   └── src/
│   │       ├── lib.rs
│   │       ├── rureal.rs
│   │       └── rureal/
│   │           └── rs_blueprint.rs
│   └── rureal_tests/
│       ├── Cargo.toml
│       └── src/
│           ├── lib.rs
│           ├── rureal_tests.rs
│           └── rureal_tests/
├── bindings/
│   ├── Cargo.toml
│   └── src/
│       ├── lib.rs
│       └── abi.rs
└── RurealBindings.json
```

每个包使用相同的 `src/lib.rs → src/<module>.rs → src/<module>/<type>.rs` 结构，便于以后把多个模块合并到同一个包。根清单显式列出本次计划的成员和共享依赖。所有包 `publish = false`，通过规范化后的相对 `path` 依赖同一份 SDK。生成包之间只使用真实的直接依赖。

下面的清单只展示 `RurealTests` 对 `Rureal` 的引用。其他依赖由实际输出决定。

```toml
[package]
name = "rureal-bindings-rureal-tests"
version.workspace = true
edition.workspace = true
publish.workspace = true

[dependencies]
rureal-core.workspace = true
rureal-engine.workspace = true
rureal-bindings-rureal.workspace = true
```

`engine/src/lib.rs` 声明模块。`engine/src/engine.rs` 组织类型。叶子文件只显式导入需要的类型。

```rust
// engine/src/lib.rs
pub mod core_uobject;
pub mod engine;
pub mod umg;
```

```rust
// engine/src/engine.rs
mod actor;
mod character;
mod kismet_system_library;

pub use actor::AActor;
pub use character::ACharacter;
pub use kismet_system_library::SystemLibrary;
```

```rust
// bindings/src/lib.rs
pub use rureal_engine::{core_uobject, engine, umg};
pub use rureal_bindings_rureal::rureal;
pub use rureal_bindings_rureal_tests::rureal_tests;
```

平时通过 `ue` 使用所有公开模块。门面会依赖本目标的全部绑定包，因此使用门面会让 Cargo 解析并检查全部依赖。先记录实际编译成本。只依赖部分包属于后续优化，不能改变 UHT 的发现范围。

### 4.3 命名和冲突

- UE 模块名转为 `snake_case`，如 `CoreUObject → core_uobject`、`UMG → umg`。Package 名使用 kebab-case。为常见缩写、连续大写字母和数字固定测试用例。
- 类型文件名优先使用 UHT 提供的引擎名称，如 `Actor → actor.rs`。`KismetSystemLibrary` 的文件为 `kismet_system_library.rs`，公开名继续使用 `SystemLibrary`。只在已知前缀语义下移除前缀。
- Rust 关键字在允许的位置使用原始标识符。`self`、`super`、`crate` 等受限名称、Windows 保留名和非法路径字符使用稳定转义。禁止路径逃逸。
- 在各自的模块、类型、成员和文件作用域分别检测冲突。文件比较覆盖 Windows 大小写和尾部字符规则。可消歧项按完整 UE 身份生成稳定后缀，在报告中列出最终映射。避免按遍历顺序编号。无法唯一映射时在写盘前报错。
- 不同 UE 模块的同名类型各自保留原名。对外只导出确定的公开项。新增插件不得改变无关模块内现有类型的命名。

## 5. 如何决定哪些模块一起编译

### 5.1 先解析类型，再划分包

生成器保留两份关系。第一份记录反射中出现的全部类型引用，供覆盖检查和诊断。第二份记录 Rust 源码确实需要引用的类型和实现，用于生成 Cargo 依赖。两份关系都由同一批 UHT 事实推导。

1. 加载并验证快照，创建全局 `TypeRegistry`。为每个完整类型路径登记所属 UE 模块、绑定方式、公开名和源位置。
2. 分析可生成的类型和成员，得到带类型身份的 Rust 表达。父类字段、接口实现、trait 约束、泛型实参、委托、容器、返回值、输出参数、调用计划和手写扩展都计入。仅在运行时用作查找键的字符串无需 Cargo 边。
3. 对模块建立 `使用方 → 定义方` 的有向边，保留引入该边的成员位置。使用完整路径解析。遇到必需却缺失的实现，按第 3 节限制该成员或报告不可生成的类型。
4. 将所有引擎模块先合成一个节点。每个有绑定的项目模块先各占一个节点。重建边并去掉自引用。
5. 对合并后的整张图运行 Tarjan 或 Kosaraju 强连通分量算法。每个分量形成一个编译包。若分量包含引擎节点，则合入引擎包并报告触发反向依赖的完整路径。项目模块仍保留独立 Rust 命名空间。禁止直接删除反向边。
6. 按缩点后的有向无环图生成直接依赖。多模块项目组用排序后成员身份的稳定摘要命名。组名只用于内部包。门面按模块分别重导出。稳定排序后验证每个类型只有一个定义、每条边都有目标、所有包均能拓扑排序。
7. 渲染时根据最终归属选择 `crate::engine::AActor` 或 `rureal_engine::engine::AActor`。生成包内部不反向引用 `ue`。以 `cargo metadata` 的 `resolve` 图和实际编译共同验证计划。

### 5.2 本项目可以直接复现的情况

- `Engine.PlayerController` 的参数使用 `UMG.UserWidget`。`UMG.ListView` 和 `UMG.Viewport` 又使用 `Engine.Actor`。同一个引擎包里的 Rust 模块能够直接互相引用。
- `/Script/Rureal.RsBlueprint` 的父类为 `/Script/Engine.Blueprint`。生成的 `URsBlueprint` 应直接引用引擎包里的 `UBlueprint`。测试基类构造、`Deref` 和对象身份是否保持一致。
- 当前快照中 `RurealTests → Rureal`、`UnrealSharpEditor → UnrealSharpCore` 是项目侧候选边。只有确实进入 Rust 类型表达的边才写入 Cargo 清单。
- 另建小型测试数据覆盖 `A → B → C → A`、引擎合并后才出现的环、仅字符串引用、空模块和删除插件后的拆组。合并前后 `ue::a`、`ue::b`、`ue::c` 的路径保持稳定。

## 6. 生成器内部改造

保留 `rureal-ir` 的反射契约和现有安全校验。在 `rureal-codegen` 内按职责拆分。下列名称用于说明边界，可按现有源码组织逐步提取。

```text
src/
├── lib.rs
├── generator.rs
├── registry.rs
├── analysis.rs
├── planning.rs
├── planning/
│   ├── dependencies.rs
│   ├── packages.rs
│   └── workspace.rs
├── emit.rs
├── emit/
│   ├── cargo.rs
│   ├── module.rs
│   ├── class.rs
│   ├── structure.rs
│   ├── enumeration.rs
│   ├── interface.rs
│   ├── function.rs
│   ├── property.rs
│   └── call_plan.rs
├── render_cpp.rs
└── output.rs
```

| 阶段 | 输入和输出 | 可独立验证的行为 |
| --- | --- | --- |
| 加载 | 清单与分片 → 已验证快照 | 目标、版本、摘要、声明归属一致 |
| 索引 | 快照 → `TypeRegistry` | 唯一身份、跨分片解析、名称冲突 |
| 分析 | 索引与现有编组规则 → 类型和成员的生成决定 | 所有跳过项有原因，保留继承与现有安全约束 |
| 规划 | 生成决定 → `WorkspacePlan` | 包、模块、文件、依赖、重导出和目标级入口已确定 |
| 渲染 | 计划 → 单个文件的内容 | 不在渲染阶段临时增加依赖，不重复决定支持能力 |
| 发布 | 文件内容与上次产物清单 → 本次清单 | 只写变化文件，可恢复中断，严格限定清理范围 |

`WorkspacePlan` 只保存索引、路径和生成决定。逐个文件渲染、计算摘要并写入暂存区，避免在内存中同时保留整个目标的源代码和格式化副本。保留 `GenerateReport` 已有的数量、排除项和指纹，增加模块、包、变更文件、移除文件和未支持原因的统计。

### 6.1 每个类型文件的内容

将类型定义、文档、元数据 trait、继承、属性、函数、布局缓存、句柄和 typed call plan 放在所属类型文件。共享计划以声明者为准，只生成一次。私有符号在所属作用域内命名。保留当前 `try_*` 方法、错误边界、默认值、RPC 排除和 typed thunk 规则。

类型级布局检查和预热函数由模块级函数汇总，再由包和门面汇总。保留现有调用方需要的公开函数与统计语义。检查必须遍历所有项，避免短路后遗漏错误。确实需要进一步拆分时使用 `actor.rs` 加 `actor/properties.rs`、`actor/functions.rs`，类型仍在同一个 crate。

### 6.2 手写扩展如何保留

每个完整 UE 路径分别登记类型定义、固有方法、各项 trait 实现和可用编组能力。每项只能有一个提供者，同一类型可组合使用生成代码和手写代码。P1 先在单 crate 里验证下列边界，P3 再迁移到各自的包。

| 反例 | 需要保留的行为 |
| --- | --- |
| `FPlane` | 保留生成的结构体及手写方法、`StructSync`、`RurealValue`、`ScriptStructInfo`。替换 `render.rs` 的短名判断，验证其他模块同名类型不会误命中，避免重复 trait 实现 |
| [EInputActionValueType](../../Rust/crates/rureal-engine/src/input.rs) | 核对手写 `repr(u8)`、`from_i32()` 与生成调用要求的 `from_raw()`、`raw()` 及 trait。覆盖未知值，禁止把任意整数直接转为 Rust 枚举 |
| [ETraceTypeQuery](../../Rust/crates/rureal-engine/src/hit_result.rs) | 核对 `i32` 包装、`new()`、`VISIBILITY`、`CAMERA` 和反射底层表示。验证往返转换及超范围值。若旧辅助类型与反射类型语义不同，分开命名并显式转换 |

若实现无法满足生成调用所需的全部能力，按成员报告受限原因，并在旧 API 对照中列出影响。原有可用调用退化时先解决再切换。

[math.rs](../../Rust/crates/rureal-engine/src/math.rs) 和 [plane.rs](../../Rust/crates/rureal-engine/src/plane.rs) 为生成类型定义固有方法，因此必须跟对应类型一起编译。`pub use` 无法改变类型归属。

1. 盘点 `math.rs`、`plane.rs`、`transform.rs`、`hit_result.rs`、`input.rs`、`fastpath.rs` 的自有类型、扩展、别名和依赖。按完整 UE 路径确定唯一实现，特别检查 `UPhysicalMaterial` 等重名导出。
2. 插件继续维护手写源文件。生成包通过相对 `#[path]` 模块声明引入与当前目标相符的手写实现，便于 Zed 跳转到原始文件。只为这些受控源文件允许跨出生成目录的只读引用。普通生成模块使用常规 `mod`。
3. 逐步把 `use crate::FVector` 等根级引用改为稳定的包内模块路径。适配器引用其他类型时，将该关系登记到规划阶段。新增结构体自动支持前先检查已有适配器。
4. 跨 crate 的扩展需求使用本地扩展 trait 或显式包装类型。现有脚本无需承担额外对象所有权。通过跨包编译测试验证同一类型可以赋值、传参和用于相同的泛型约束。

> **2026-12-23 手写扩展迁移追加注记（工作树未提交）**：§6.2 盘点中的 `hit_result.rs`/`input.rs`/`transform.rs`/`test_support.rs` 已迁移为默认工作区手写扩展，完整记录见 [Cargo-Bindings-P6.zh-CN.md](Cargo-Bindings-P6.zh-CN.md) §7。实现要点：`WorkspaceExtension` 支持 `test_only`/`crate_root`（`test_support.rs` 仅 crate 根 `cfg(test)`）；拥有类型抑制生成定义，metadata-only 拥有结构体不进入生成字节镜像/属性句柄（保留布局语义与 P6 隔离行为）；拥有的枚举必须显式声明转换契约——兼容 `from_raw`+`raw` 或可失败 `from_i32`/`from_i64`，被属性/生成成员引用时还需 `trait:RurealValue`，拥有类型不再登记生成默认 trait 槽位以避免重复定义/重复 trait impl；手写枚举补齐生成调用所需 `ScriptType/ScriptFfi/ToScript/FromScript/ScriptArg/ScriptReturn/ScriptFrameValue/ScriptEnum/RurealValue/ToOwnedScriptValue`，`EInputActionValueType` 保持未知值拒绝、`ETraceTypeQuery` 保持开放 `i32` 往返并补 `from_raw`/`raw`。原 P1/P3 缺口记录保留为历史状态，由本轮补齐。验收证据见 P6 文档 §7 与 `Saved/Logs/P6-Handwritten-20261223/`；P5 Zed UI 缺口仍未验证，不宣称 P5 完成，未进入第 4 步。

### 7.1 先解决全新构建的顺序

[当前 Build.cs](../../Source/Rureal/Rureal.Build.cs) 只在胶水已经存在时配置相关路径。[RsGeneratedGlue.cpp](../../Source/Rureal/Private/RsGeneratedGlue.cpp) 编译时根据头文件存在性选择实现。[RsModuleFingerprint.cpp](../../Source/Rureal/Private/Runtime/RsModuleFingerprint.cpp) 在没有胶水时允许走旧握手。当前 PostBuild 触发的 Rust 构建可能晚于宿主编译。清空中间目录后的第一次构建是必须单独验证的场景。

目标执行顺序如下。

```text
UBT 确定目标和输出路径
  → UHT 发布该目标的反射快照
  → 生成器从同一快照生成 C++ 胶水和绑定工作区
  → UBT 编译含本轮胶水的 C++ 宿主
  → xtask stage 校验快照、绑定与宿主构建记录
  → Cargo 构建用户脚本并检查导出
  → 部署脚本 DLL 和加载清单
```

- 生成工具自身从插件静态 Workspace 构建。先移除工具链对项目生成物的启动依赖。首次验证使用独立工具输出目录，防止外层 Cargo 持锁时递归调用相同构建。
- 在 UE 5.9 上优先验证由 UHT exporter 完成导出后同步调用已准备好的生成工具，并让 UBT 在生成文件不存在时也能确定 include 路径和输入依赖。禁止在 `ModuleRules` 构造函数里启动 Cargo。验证 exporter 可用的输出位置、UBT 对产物的跟踪方式和退出码传播。
- 若 UE 5.9 的 exporter 对外部写入或时序有限制，改用可声明输入输出的 UBT 生成步骤，实测它确实发生在 UHT 之后和宿主编译之前。还要覆盖 UHT 未重跑但工具版本、手写适配器或胶水发生变化的情况。若现有接入点无法满足顺序，先解决构建接入，再切换默认路径。
- PostBuild 保留部署职责。对要求完整指纹的目标，缺失、过期或混用胶水要明确失败，不能以再次构建作为成功条件。纯工具构建、项目文件生成和没有脚本的工程分别验证，保留可用的插件安装流程。

**宿主构建记录。** 完整模式下缺少胶水应在编译期报错。宿主链接成功后、`stage` 部署前，由构建集成步骤提交记录，绑定完整目标身份、引擎 BuildId、实际宿主二进制标识、生成代次和编入该二进制的 ABI 指纹。P0 验证如何从实际产物取得指纹，并覆盖 Editor 模块和 Game 可执行文件。[receipt.rs](../../Rust/xtask/src/receipt.rs) 中的 receipt 和磁盘上最新的 `.inl` 都无法单独证明已编入的值。仅重新生成胶水、替换宿主或缺少有效记录时，拒绝未经验证的部署。热重载还要直接核对运行中宿主返回的身份与指纹。

部署前检查构建记录和脚本产物。加载 DLL 前检查部署清单与文件身份。现有 [RsRuntimeHost.cpp](../../Source/Rureal/Private/Runtime/RsRuntimeHost.cpp) 在取得 DLL 句柄后、执行脚本入口前检查导出指纹。完整模式下，宿主缺少胶水或 DLL 缺失导出都应拒绝进入脚本。

### 7.2 按目标隔离产物

建议用 `<Project>/Intermediate/Rureal/Targets/<TargetName>/<TargetType>/<Platform>-<Architecture>/<Configuration>/` 作为一个目标的根目录。每个根目录包含 `Reflection/`、`Generated/` 和该目标的构建记录。绑定工作区的实际位置见第 7.3 节。路径使用现有安全编码规则。引擎版本及快照摘要写入记录，切换版本使旧记录失效。

由构建入口显式传递目标根、快照代次、绑定根和胶水根。固定聚合文件为 `<目标根>/Generated/RurealGeneratedGlue.inl`，模块文件为 `<目标根>/Generated/<编码模块名>/RurealGeneratedGlue.inl`。`Build.cs` 注册同一 `Generated/` 为 include 根。同步调整 `stage.rs` 的旧 `Reflection/Targets/` 规则与 [render_cpp.rs](../../Rust/crates/rureal-codegen/src/render_cpp.rs) 追加目标名的逻辑（原 `generator.rs` 的 `generated_root()` 已随 P6 删除迁移到 `render_cpp.rs`）。用相同测试数据对照 C# 与 Rust 的路径编码、目录层级和 include 解析。外部快照目录只作为输入，胶水输出不得由输入路径反推。

UBT 向导出器传递本轮目标身份，`xtask generate`、`stage`、`watch` 和编辑器热重载使用同一解析函数。保留显式 `RUREAL_REFLECTION_DIR`，校验覆盖目录的实际身份。用户指定的目录无效或版本不兼容时停止，避免回退到其他目标。`--manifest` 只选择脚本包。

### 7.3 让用户清单保持稳定

Cargo 需要在执行依赖的 `build.rs` 前解析整个依赖图。普通 `path` 无法根据环境变量切换目标。为此，开发入口和其他目标的构建入口分开处理。

**日常开发。** 项目选定一个默认开发目标，示例为 `RurealExampleEditor / Editor / Win64-x64 / Development`。直接将该目标的生成工作区放在固定的 `<Project>/Intermediate/Rureal/Bindings/`，作为该目标 `Bindings/` 的实际落点。目标根目录的构建记录指向此处，避免再复制一份同身份的包。只有显式设置的开发目标能更新该目录。切换默认目标需要显式重新生成并刷新 rust-analyzer。

`<Project>/Rust/my-module/Cargo.toml` 的依赖示例如下。

```toml
[dependencies]
rureal = { path = "../../Plugins/Rureal/Rust/crates/rureal" }
ue = { package = "rureal-bindings", path = "../../Intermediate/Rureal/Bindings/bindings" }
```

初次克隆时先运行 UE 构建或使用已有正确快照执行生成工具。脚本 Cargo 解析前必须已有该路径。首次发现脚本时只定位清单文件，待工作区可用后再运行需要完整依赖解析的命令。生成工具本身可在没有脚本和开发入口时运行。

**Game、Shipping 和其他目标。** 优先验证每个并行目标使用独立工作树，同一工作树内只选一个活动目标。各自保持相同的 `Intermediate/Rureal/Bindings/` 相对路径和原始清单结构。无 Editor 的独立 Game 构建直接选择 Game 作为该工作树的活动目标。每个工作树内，只有活动目标可写固定入口。共享源码目录需要同时支持多个目标时，先验证隔离构建目录能否完整保留相对关系。禁止构建过程改写用户清单、全局 Cargo 配置或其他目标的入口。

**最小实验的结果。** 在 Rust 2024、resolver 3 的离线临时工程中，分包、`ue` 别名、`workspace.dependencies` 继承、含空格路径和 `engine.rs` 布局均通过。Game 引用 Editor 独有类型按预期失败。临时清单将 `[lib].path` 指回原始 `lib.rs` 时，`env!("CARGO_MANIFEST_DIR")` 仍指向临时清单目录。用 `include_bytes!` 读取同名资源会读到另一份文件。因此仅重定向源文件的临时清单不能作为通用方案。该实验未验证真实 SDK 或 UE 构建。

P0 还需在真实工程验证以下场景。

1. 独立包、继承工作区、外部 `--manifest`、重命名依赖和未提交的脚本修改都应选中预期源码。隔离工作树的源码版本和资源必须与请求匹配，不能只依赖 Git HEAD。
2. 对照库目标、build script、features、target 专属依赖、path 依赖、profile、patch、锁文件、`.cargo/config.toml`、工作目录和相对资源。检查项目外脚本及绝对路径依赖是否意外指回 Editor。无法保证一致时报告具体路径并停止该目标的构建。
3. 比较 `cargo metadata` 的实际包来源、依赖图、编译产物与部署记录。每张图只允许一份 SDK 类型来源。独立设置各目标的 Cargo 输出目录。验证目标切换时的 `Cargo.lock` 变化及 `--locked` 行为，工具不得静默放宽锁文件约束。
4. 独立工作树的准备成本、构建时序和外部插件路径仍待验证。现有脚本场景未通过前，保留原构建流程。

### 7.4 每个脚本 DLL 只导出一次指纹

- 保留完整 Target 的反射指纹计算和现有宿主比较语义。Rust 和 C++ 使用同一个生成计划的结果。文件分组、目录绝对路径和写入时间不能引入新的 ABI 差异。版本或契约变化按现有规则参与指纹。
- `bindings/src/abi.rs` 保存唯一的目标指纹常量、版本常量及 NUL 结尾的静态字节。各叶子包只记录增量生成所需的内容摘要，避免每个文件嵌入完整目标指纹。
- 在最终 `cdylib` 的入口宏中生成一次 `rureal_generated_abi_fingerprint`，返回门面提供的静态指针。[entry.rs](../../Rust/crates/rureal-macros/src/macros/entry.rs) 在基线时忽略属性参数（P4/P5 已实现参数解析与默认 `ue`）。新模式默认 `#[entry]` 使用 `ue`，重命名依赖时显式解析 `#[entry(bindings = 别名)]`。测试未知参数、重复参数和重复导出。[benchmark](../../Tests/Fixtures/Rust/rureal_benchmark/lib.rs) 已使用 `#[entry]`；P5/P6 已将其迁移为 `#[entry(bindings = ue)]` 与 `ue` 依赖，旧显式 `rureal_engine::rureal_generated_abi_fingerprint` 引用已移除。
- 迁移期旧生成器和新入口宏互斥。验证最终 DLL 导出表，同名符号必须恰好一个。保留描述符大小检查和第 7.1 节的分阶段校验。

| 值 | 输入与变化预期 |
| --- | --- |
| 快照完整性摘要 | 规范化的目标身份、版本、模块及归属、空模块、分片名和内容摘要。排除摘要自身和临时路径。仅空模块变化也能识别 |
| ABI 指纹 | 在现有 [IR 指纹](../../Rust/crates/rureal-ir/src/fingerprint.rs) 和 [分片聚合](../../Rust/crates/rureal-codegen/src/fingerprint.rs) 基础上，随契约升级纳入 TargetType。保留版本、类型、布局、能力和受保护的 ABI 输入。分包、空模块和纯诊断变化不单独改变 ABI。Class ABI 仍按独立描述符契约校验 |
| 生成缓存键 | 快照摘要、生成器实现版本、适配器内容、输出规则和有效配置。手写文件变化触发重新分析，涉及 ABI 的变化同步更新受保护的契约版本 |

### 7.5 部署和热重载

当前 `Binaries/Rust/` 中部署清单文件名包含 Configuration 和 TargetType，缺少 TargetName。`RurealLoadOrder.json` 也由同一运行时目录共享。并行构建优先使用独立部署根。复用旧目录时，对同目录发布串行加锁，核对完整目标身份，拒绝覆盖其他目标的清单、顺序文件或 receipt。备份、恢复和清理使用相同边界。若修改运行时目录布局，必须同步更新宿主查找、UBT 暂存和打包测试。

[当前热重载](../../Source/RurealEditor/Private/HotReload/RsHotReload.cpp) 会先关闭宿主再调用 Cargo。新流程把候选构建与发布分开。先用运行中宿主的完整身份准备候选 DLL，在私有目录完成构建与兼容性检查。切换前再次检查 PIE、存活实例、异步任务、卸载策略和宿主指纹。此时之前的失败应保持旧模块运行。进入卸载后若切换失败，恢复备份并尝试重新加载旧版本。明确报告恢复结果，不能承诺保留原 Rust 实例状态。

## 8. 增量生成、并发与失败恢复

`RurealBindings.json` 记录目标身份、输入清单摘要、生成工具版本、包成员、模块到包的映射、类型到文件的映射、受管文件相对路径及内容摘要。该文件属于生成结果，可以从 UHT 快照重建。

1. 按目标获取生成锁，读取一次完整快照并校验。开发入口另有互斥保护。生成前后复核快照身份，避免混入下一轮导出。
2. 在暂存区生成变化文件，比较内容，仅替换有变化的文件。新文件、删除文件、清单和旧文件备份记入本轮事务记录。稳定排序，不将时间戳写进 Rust 源码。
3. 生成和脚本构建遵循同一目标的读写互斥。先发布叶子文件，再发布模块索引和 Cargo 清单，最后发布完成记录。多个文件逐个替换并不具备目录级原子性。构建入口看到未完成记录时必须恢复或等待。并发编辑器读取出现中间状态时，完成后刷新工作区。
4. 仅删除上一轮清单中明确归属本目标、且本轮已经消失的文件。校验根目录、相对路径和符号链接，保护手写文件、用户文件及其他目标。首次在空目录生成时创建清单。已有冲突文件且无可信清单时停止覆盖并报告路径。显式切换活动目标时，按上一份可信清单核实旧入口的归属，持锁完成交接，禁止把其他目标的文件当成本轮残余删除。
5. 生成失败恢复上一版文件及清单，保留失败诊断。下次运行先处理未完成事务。旧产物可供检查，不能冒充本轮成功结果去部署。脚本部署和热重载按第 7.5 节区分切换前失败与卸载后的恢复。

首版允许每轮重新分析完整快照，先保证未变化文件不重写。引入跨轮分析缓存前，至少覆盖父类变动、名称冲突、适配器变动和分组变化引起的间接失效。

| 变更 | 预期影响 |
| --- | --- |
| 输入、工具和配置均未变 | 零个生成源码或清单被重写 |
| 一个类增加普通方法 | 该类型文件、确有变化的汇总、指纹和生成记录更新 |
| 新增一个类型 | 新类型文件及所属模块索引更新，必要时增加依赖 |
| 删除插件 | 移除该插件的受管包、导出、失效依赖，报告脚本中残留的引用 |
| 项目模块形成或解除环 | 重算受影响的包和引用，门面继续按原 UE 模块名导出 |
| 切换 Game 目标 | Editor 的生成文件和开发入口保持不变 |

## 9. 迁移步骤

每一步应有单独的可验证结果。全量切换前保留可运行的旧构建，使用独立输出目录做对照。新旧生成物不得同时链接进同一个脚本 DLL。

### P0　记录基线并验证构建前提

> **2026-12-22 复验与接入修正（工作树，未提交 Git）**：已在 [Cargo-Bindings-P0.zh-CN.md](Cargo-Bindings-P0.zh-CN.md) §10 记录最小 P0 接入与复验：UBT 请求文件→UHT 显式身份（含 `targetType`）、schema 4/IR 3、严格快照清单/摘要/混合身份拒绝、空模块分片与模块清单、UHT 同步预构建生成工具与外部依赖登记、无条件 Generated 包含根；定向 Rust 测试 350 passed/1 ignored、格式、发布契约与路径双端向量通过；生产增量 UHT/宿主编译链接成功且 DLL 指纹与胶水一致，但 PostBuild 196MB `generated.rs` Cargo 30 分钟超时；临时干净副本全新 UBT 92.9s 成功且指纹一致；空模块增删/适配器变化触发 UHT/UBT；真实 Game 包构建被既有目标规则/installed engine 阻塞，完整 workspace 测试因磁盘满失败。P0 完成条件仍未全部满足，未进入 P1+。
>
> **2026-12-22 执行记录（基线 `81d14b55`，未通过完成条件）**：详细命令、结果、哈希、阻塞与建议接入方案见 [Cargo-Bindings-P0.zh-CN.md](Cargo-Bindings-P0.zh-CN.md)。摘要：基线采集、Editor 宿主指纹与仅更新胶水未重编宿主拒绝路径、§7.3 最小离线工作区通过；UHT 身份不完整（缺 `TargetType/Configuration/Platform/Architecture`）、丢失清单/混合快照被接受、25/705 空模块被跳过、全新构建先链接宿主后由 PostBuild 生成胶水、未触发 UHT 增量不采用新胶水，干净构建完整完成被 Cargo 编译 196MB `generated.rs` 超过 30 分钟超时阻塞。P0 完成条件未满足，未进入 P1+；待按记录 §3.1/§8 先修正 UHT 身份/构建接入与严格快照读取后再复验。
>
> **2026-12-22 23:07–23:46 收尾复验（工作树，未提交 Git）**：见 [Cargo-Bindings-P0.zh-CN.md](Cargo-Bindings-P0.zh-CN.md) §10.6。生产 Editor 完整 UBT 退出码 0（50.967s，UHT 26.696s/705 分片/PostBuild 0.12s，宿主因已最新未重链但指纹/清单/收据一致）；隔离 Game 副本仅临时 V8 后真实 UBT 退出码 0（1267.135s，UHT 28.272s/293 分片/可执行文件链接/PostBuild Cargo 19m17s），schema `targetType=Game`、DLL/清单/收据一致，但 `Intermediate/Rureal/Generated` 在 makefile 阶段不存在导致 UBT 丢弃包含路径，可执行文件未编入胶水指纹（`RUREAL_GENERATED_GLUE_AVAILABLE=0`，`HostGlueUnavailable` 仍未关闭）；并发双 UHT 导出 1/2 退出 6（共享 `.gen.cpp.tmp` 冲突），串行导出与双读者校验通过；真实 SDK 临时工作区独立包/继承工作区/外部 `--manifest`（含真实 `xtask stage --manifest`）/含空格路径/`--locked`/`patch` 通过；临时副本/夹具已清理，生产关键文件哈希不变。**P0 完成条件仍未满足**（生产 Game 目标仍阻塞、clean 构建宿主/胶水不一致、单次生产 UBT 未重链宿主），未进入 P1+、未提交 Git。

- [x] 验证 UBT 在 UHT 之前传递完整身份，固定跨语言路径样本。验证并发读取、丢失清单、导出中断与仅空模块变化。（直接证据：`Cargo-Bindings-P0.zh-CN.md` §10.1–§10.3、§10.6、§13.4；导出中断以“混合分片+旧清单/缺失清单”残留态直接验证拒绝，未做进程中途 kill 实测；并发直接 UHT 的限制见 §13.4）
- [x] 验证实际宿主指纹的取得方式，覆盖只更新胶水而未重编宿主的拒绝路径。（直接证据：§4.1/§4.2、§12 指纹门禁、§13.2 Game exe 二进制指纹扫描）

- [x] 保存本次 UHT 目标身份、分片摘要、旧版导出 API 清单、跳过原因、手写类型清单、宿主和 DLL 指纹。基线生成物只放在临时目录。（直接证据：§5、§13.2/§13.5；基线生成物临时目录已清理，摘要与哈希保留在记录）
- [x] 用最小工作区验证第 7.3 节的独立包、继承工作区、外部插件和无 Editor 的 Game 构建。确认采用的目标选择方式及其限制。（直接证据：§6、§10.6；限制：共享 `Intermediate/Rureal/Reflection` 单活动目标、切换触发 Cargo 重编，见 §13.3）
- [x] 用 UE 5.9 全新构建验证第 7.1 节的生成时序，并覆盖未触发 UHT 的增量构建。（直接证据：§11.3 增量胶水变化/UHT 跳过/缺失胶水拒绝；§13.2–§13.3 生产 clean Editor/Game 单次构建指纹匹配）

完成条件为清空中间产物后能启动工具、一次构建得到匹配的宿主胶水，且两个目标能独立选择正确的包。任一原型失败时优先修正接入方案。

> **2026-12-23 P0 收尾**：上述三项完成条件已由生产直接证据满足（见 [Cargo-Bindings-P0.zh-CN.md](Cargo-Bindings-P0.zh-CN.md) §13）：生产 Game Target 以最小 `V7→V8` 修正解除阻塞，生产 clean Editor/Game 单次完整 UBT/PostBuild 得到匹配宿主/胶水/`generated.rs`/包，Editor 与 Game 各自选择正确清单/库；正常 BuildMode `-WaitMutex` 串行化避免 `.gen.cpp.tmp` 竞争，直接并发 UHT 不安全已正式记录限制。P1+ 未开始；`HostGlueUnavailable`、§7.3 生产分包工作区、Game 运行/Cook/Package/Shipping 等后续验证保持开放。

### P1　建立类型索引和按类型输出

> **2026-12-23 P1 执行记录（工作树，未提交 Git）**：详细设计、布局摘要、§6.2 对照、API 差异、命令/哈希与未覆盖项见 [Cargo-Bindings-P1.zh-CN.md](Cargo-Bindings-P1.zh-CN.md)。已从 `generator.rs` 提取快照加载/校验（`snapshot.rs`）、全局 `TypeRegistry`（`registry.rs`）与语料分析（`analysis.rs`）；`render.rs` 拆为 `render/types.rs`、`render/summary.rs`、`render/module.rs`；新增隔离入口 `generate_split_files`（按 `foo.rs + foo/` 每类型独立文件、无 `mod.rs`、无巨型聚合源码，仅测试/验证调用）。当前 schema 4/IR 3 下默认 `xtask generate` 输出哈希前后一致（`13b5dccf...`）；`cargo test -p rureal-codegen --offline` 154 passed / 0 failed / 1 ignored，`cargo fmt --all -- --check` 退出 0；真实快照隔离布局 smoke 生成 14371 类型/15052 文件/680 模块且重复不重写（临时文件已清理）；§6.2 覆盖 `FPlane` 真实手写扩展接入、两个手写枚举能力缺口对照与跨模块同名类型唯一提供者。**2026-12-23 补齐第 4 项**：仓库外隔离临时目录（已清理）用真实快照与未改动 `Rust/my-module`/插件源码完成旧单文件 vs 新 `generate_split_files` 布局全量 Cargo 对照（相同依赖/features/默认 dev profile/`--offline --locked`/`CARGO_INCREMENTAL=0`，独立冷目标目录）：`cargo check` 旧 212s / 新 245s 均退出 0，`cargo build` 旧 1790s / 新 510s 均退出 0；新布局首次编译暴露并修复仅 split 渲染的关键字类型模块标识符未转义（`render/module.rs` + `p1_layout` 回归测试），两侧 DLL 均含 `sha256:31d0...` 指纹，默认 `generated.rs` 哈希保持 `13b5dccf...`；证据见 P1 文档 §6–§7。**P1 四项已按直接证据全部勾选、完成条件满足，P1 完成；P2 尚未开始，未提交 Git。**

- [x] 从 `generator.rs` 提取快照加载、全局解析和分析。先使用现有 Schema 3 / IR 2 样本进行等价测试，保留现有可生成范围。（以当前 schema 4 / IR 3 语料与夹具验证；提取 `snapshot.rs`/`registry.rs`/`analysis.rs`，默认输出哈希前后一致，证据见 P1 文档 §1–§4/§6）
- [x] 将 `render.rs` 拆为类型、模块与汇总输出。先在一个测试 crate 内按模块写独立文件。迁移 `compile_fixture.rs`、`render_tests.rs` 中对整段字符串的断言。（`render/{types,summary,module}.rs`；`compile_files` 多文件编译；`render_tests.rs` 断言视图与真实多文件编译；证据见 P1 文档 §2–§3/§6）
- [x] 基线覆盖类型、函数、常量、模块和 trait。按第 6.2 节对照 `FPlane`、两个手写枚举和跨模块同名类型。（`p1_layout`/`p1_extensions`/`providers`；FPlane 真实 `plane.rs` 编译通过，两个手写枚举缺口与唯一提供者记录；证据见 P1 文档 §5–§6）
- [x] 覆盖布局断言、预热、typed call plan、属性句柄、接口、委托、RPC 和 typed thunk。对已有 `my-module` 和测试夹具进行编译对照。（布局断言/预热/typed call plan/属性句柄/接口/委托/RPC/typed thunk 覆盖与测试夹具、my-module 使用面夹具编译对照已完成；2026-12-23 补齐真实 `Rust/my-module` 旧/新布局隔离全量 `cargo check`（旧 212s / 新 245s）与 `cargo build`（旧 1790s / 新 510s）均退出 0；修复 split-only 关键字模块标识符转义并新增回归测试；证据见 P1 文档 §6–§7）

完成条件为新布局无巨型聚合源码、无旧式目录入口文件，旧 API 的签名和能力差异均能解释。此阶段不需要提前修改用户导入。

### P2　补全 UHT 清单并升级 IR

> **2026-12-22 P0 接入注记**：为 P0 复验已先落地最小身份/快照接入：`ReflectionExporter` 输出全部 UHT 模块分片（含空模块）、`RurealModules.json` 模块归属/空状态与 `RurealSchema.json` 完整身份/分片摘要，`EngineIdentity` 增加 `targetType` 并升级 schema 4/IR 3，严格读取器拒绝缺失/损坏/混合快照；完整声明/无法绑定原因与结构体镜像资格迁移仍未完成，P2 复选框保持未勾选。
>
> **2026-12-23 P2 执行记录（工作树，未提交 Git）**：详细证据、哈希与命令见 [Cargo-Bindings-P2.zh-CN.md](Cargo-Bindings-P2.zh-CN.md)。升级 Schema 5 / IR 4 / `RurealGlue/0.3.0`：声明增加 `module`/`package`/`binding`（`Generated` 或带稳定原因码的 `MetadataOnly`），`ExternalTypeDef` 增加 `reasonCode`；`RurealModules.json` 新增严格模型/读取/与 `RurealSchema.json`、分片摘要、空模块和包归属的交叉校验，旧 Schema 4/IR 3 与新读取器不配套被拒绝。Struct 镜像资格移至收集后的 `AnalyzeStructs`/`AnalyzeStruct` 安全分析阶段：现有白名单/夹具继续布局证明，新增声明默认无证据即 `MetadataOnly` 且能力全关；全部结构体声明与不可绑定原因输出。定向离线测试 313 passed/0 failed/1 ignored、`cargo fmt --all -- --check`、契约预检（schema v5/IR v4/exporter 0.3.0）与 8 条路径编码样本退出 0。隔离副本（省略 UnrealSharp/移除 RurealTests 以避开既有非 unity 包含问题）真实 Editor UBT 退出 0（UHT 31.1167s、698 模块分片 698 模块记录、24,389 个声明、10,119 个 `MetadataOnly`、8,206 条外部引用全部 `ExportedInOtherModule` 且目标/模块解释 0 不一致，聚合胶水 698 模块文件，宿主 DLL 含唯一指纹 `sha256:5d50d7a1...`）；生产产物与 `generated.rs` 基线（`13b5dccf...`）未改，未进入 P3+。**P2 完成条件已由直接证据满足，以下三项复选框已勾选；仍开放项见 P2 文档 §5。**

- [x] 修改 `Source/RurealGlue/Exporter/` 和 `Rust/crates/rureal-ir/`，输出模块归属、空模块、完整声明及无法绑定的原因。同步更新版本与契约测试。（Schema 5/IR 4/`RurealGlue/0.3.0`，声明 `module`/`package`/`binding`、外部 `reasonCode`、严格 `RurealModules.json` 读取与 `p2_contract`/`module_manifest` 测试；见 P2 文档 §2–§3/§4.1）
- [x] 把 Struct 镜像资格从收集过程移到安全分析阶段。现有可镜像类型继续运行布局证明。新增声明默认按证据决定能力。（`Collect` 全收声明，`AnalyzeStructs`/`AnalyzeStruct` 按白名单/`RurealMirrorFixture` 证据证明布局；`MetadataOnly` 能力全关并输出稳定原因；隔离导出 10,119 个元数据声明与 25 个既有镜像结构体证明保留；见 P2 文档 §3/§4.3）
- [x] 在隔离环境中同步接入新导出器、严格读取器、胶水生成与 `Build.cs` 路径，验证跨语言路径样本。比较 UHT 会话与导出清单，按原因逐项解释缺失引用。正式构建先保留配套的旧链路。（隔离 Editor UBT 退出 0、UHT 698 模块与导出 698 模块一致、24,389 声明/8,206 外部引用原因 0 不一致、聚合胶水/宿主 DLL 指纹一致；路径编码 8 向量与契约预检退出 0；生产 `generated.rs`/默认入口/目标规则未改；见 P2 文档 §4.3/§5）

完成条件为本次会话内的所有模块均有记录，每个声明均可追溯，损坏或混用快照无法进入生成。新旧版本需要配套的导出器和读取器。

### P3　生成 Cargo Workspace 和稳定模块入口

> **2026-12-23 P3 执行记录（隔离工作区，工作树，未提交 Git，基线 `81d14b55`）**：详细实现、命令、生成树、包图、确定性与清理见 [Cargo-Bindings-P3.zh-CN.md](Cargo-Bindings-P3.zh-CN.md)。新增 `planning.rs`/`workspace.rs`/`render/workspace.rs` 与隔离入口 `generate_workspace`（按模块作用域原名、引擎节点合并、Kosaraju SCC、确定性包名/目录、显式直接依赖、包图 DAG 检查、`ue` 门面、`abi.rs`、`RurealBindings.json` 索引、按可信索引清理过期受管文件）；手写扩展支持相对 `#[path]`、`owns_type_paths` 唯一归属与提供者槽位，真实 `rureal-engine/src/plane.rs` + 合成扩展编译通过；`Rust/Cargo.toml` 增加工具 `default-members`，工具链在缺失反射/项目目录与显式指向不存在目录时 `cargo check` 退出 0（只构建 `rureal-sys`/`rureal-ir`/`rureal-codegen`/`xtask`）。定向离线测试 `cargo test -p rureal-ir -p rureal-codegen -p xtask --offline --locked` 退出 0：**320 passed / 0 failed / 1 ignored**；`cargo fmt --all -- --check`、发布契约预检与 8 条路径编码向量退出 0。合成快照覆盖 `A→B→C→A` 项目环、引擎合并环（报告完整触发路径）、跨模块继承、容器、手写扩展/归属类型、空模块、删除模块/插件、关键字/Windows 保留名与跨模块同名类型；生成工作区 `cargo metadata` 无环且直接依赖逐项一致、仅一份 `rureal-core`/`rureal-engine`，`cargo check` 与消费 crate（跨包 `AActor`/容器/手写方法/类型身份）退出 0；独立 Game 目标元数据与 check 退出 0；打乱分片/清单顺序输出逐文件一致。**P3 三项已按直接证据勾选，完成条件在隔离合成范围内满足；生产仍为 schema 4/IR 3 旧单文件默认链（`generated.rs` SHA256 `13b5dccf...` 不变），未切生产入口、未运行生产 UBT/PostBuild、未进入 P4+、未提交 Git，不宣称整体或发布验收完成；真实扩展全套迁移、P4+ 集成与真实目标验证保持开放。**

- [x] 加入模块依赖分析、强连通分量合并、名称和路径分配。生成 Workspace、Package、模块索引和 `ue` 门面。（`planning.rs`/`workspace.rs`/`render/workspace.rs`；合成快照删除前 13 模块/8 包、删除后 12 模块/7 包图，`cargo metadata`/`cargo check` 退出 0，证据见 P3 文档 §2–§3.3）
- [x] 迁移手写扩展，确认唯一类型归属。清除 SDK 工具链启动时对 `rureal-engine/build.rs` 和项目生成目录的依赖。（真实 `plane.rs` + 合成项目/归属扩展编译，重复归属/槽位拒绝，`providers::register_workspace_providers`；`Rust/Cargo.toml` `default-members` 工具子集在缺失反射/项目目录下 `cargo check --offline --locked` 退出 0，证据见 P3 文档 §2–§3.2）
- [x] 为开发目标和独立目标运行完整 Cargo 图检查。对同一输入打乱分片顺序，输出必须一致。（Editor 合成目标与独立 Game 目标 `cargo metadata` 无环/直接依赖逐项一致/`cargo check` 退出 0；消费 crate `cargo check` 退出 0；反转分片与清单顺序输出树逐文件相等，证据见 P3 文档 §3.3–§3.4）

完成条件为 Cargo 能独立加载生成工作区，依赖图无环，跨模块继承和手写扩展可以编译，所有包只引用同一份运行时类型。（以上条件已在**隔离合成工作区**由直接证据满足；生产默认链切换、真实 UE 构建/运行验证与 P4+ 不在本轮范围，保持未验证。）

### P4　接通构建、入口宏与部署并作隔离验证

> **2026-12-23 P4 执行记录（工作树，未提交 Git）**：详细设计、改动文件、命令/结果与未验证清单见 [Cargo-Bindings-P4.zh-CN.md](Cargo-Bindings-P4.zh-CN.md)。在显式隔离模式中以合成 Schema 5/IR 4 项目件验证整条新链：`xtask generate --workspace` 生成并校验可用工作区，`stage --bindings-workspace` 校验后构建部署版本化库/清单/加载顺序，`#[entry(bindings = ue)]` 在两个脚本 `cdylib` 中各恰好导出一个 `rureal_generated_abi_fingerprint`（`objdump -p` 计数 1）；重复导出构建被拒绝，旧默认 `generate` 只写 `generated.rs` 镜像；`--preflight`/期望指纹/目标不匹配在部署前停止，缺失工作区在解析脚本 Cargo 图前停止。Rust 定向测试 **936 passed / 0 failed / 1 ignored**、`cargo fmt --all -- --check`、发布契约预检与路径 8 向量均退出 0；生产 `generated.rs` 哈希保持 `13b5dccf...`，生产默认入口/配置/反射快照未切换。**未执行真实 UE 5.9 编译/运行、UBT/PostBuild/真实热重载、既有两个夹具重建（仅静态检查兼容）、完整手写扩展真实工程、运行时/性能/发布验证，不宣称这些通过；P4 完成限定在上述隔离范围，下一开放项 P5。**

- [x] 使用已迁移的示例和夹具副本验证整条新链路。保留旧用户的默认入口，待 P5 同步迁移调用方后再切换默认配置。（隔离合成项目 + 两个 `#[entry(bindings = ue)]` 脚本 `cdylib` 构建/导出计数/指纹、`stage --all`/`--manifest`/`watch` 与 `p4_pipeline`/`p4_bindings` 测试；旧默认 `generate` 镜像与夹具静态回归保持；见 P4 文档 §3.1–§3.3）

- [x] 统一 `Rust/xtask/src/generate.rs`、`stage.rs`、`artifact.rs`、`identity.rs` 的目标选择、生成和验证入口。`generate` 生成可直接使用的工作区。`stage` 只在准备完成后解析脚本 Cargo 图。（`xtask/src/bindings.rs` 统一身份/语料/工作区/指纹校验；`generate --workspace` 生成后立即校验；`stage`/`watch` 在 `resolve_stage_targets` 前 `prepare`；缺失工作区在损坏脚本 Cargo.toml 下仍先报工作区未准备；见 P4 文档 §2.1/§3.3）
- [x] 接通 `Rureal.uplugin`、`Source/Rureal/Rureal.Build.cs`、[StageRureal.cs](../../Build/Scripts/BuildCommands/StageRureal.cs) 和 [RsHotReload.cpp](../../Source/RurealEditor/Private/HotReload/RsHotReload.cpp)。热重载发现宿主指纹已过期时提示重新构建 UE 目标，禁止只更新脚本强行加载。（四文件与导出器接入显式工作区/预检/期望指纹；Rust `stage --preflight`/目标与指纹不匹配在部署前停止测试通过；`RsHotReload.cpp` 运行中宿主指纹预检与拒绝路径仅源码接入与静态核对，未在真实 UE 编译/运行，见 P4 文档 §4）
- [x] 迁移 `rureal-macros` 的 DLL 导出，检查普通脚本、未直接调用生成类型的脚本和两个测试夹具。保留部署元数据、版本化库、加载顺序及卸载安全检查。（`#[entry(bindings = ...)]` 解析未知/重复参数并生成单次导出，`module_exports.inl` 增补 `Fingerprint`；工作区 `abi.rs` 仅保留常量/NUL 静态字节；两个脚本形式 `cargo build` + `objdump` 导出计数 1、重复导出构建失败；版本化库/清单/加载顺序/收据路径测试通过；既有两夹具静态检查保持旧链但未重建，见 P4 文档 §3.2/§4）

完成条件为开发构建、`--all`、`--manifest`、watch 和编辑器热重载使用相同绑定选择逻辑，目标不匹配时在部署前停止。（开发/`--all`/`--manifest`/watch 由 Rust 隔离测试直接覆盖；编辑器热重载共用同一 `stage` 选择/预检参数但未在真实 UE 运行；生产默认未切换、未提交 Git）

### P5　迁移脚本、模板和测试

> **2026-12-23 P5 执行记录（工作树，未提交 Git，基线 `81d14b55`）**：详细迁移决策、改动文件、命令/退出码/日志/哈希与未验证项见 [Cargo-Bindings-P5.zh-CN.md](Cargo-Bindings-P5.zh-CN.md)。实现与真实验证：生产 UE 5.9 UHT 重导出升级为成对 Schema 5 / IR 4 / `RurealGlue/0.3.0`（705 分片，身份 `RurealExampleEditor/Editor/Development/Win64/x64/5.9.0`，旧 Schema 4/IR 3 被新读取器以 `incompatible_version` 拒绝）；`cargo xtask generate --workspace` 生成生产 `Intermediate/Rureal/Bindings`（11 包/705 模块/14,371 类型/15,078 文件；`RurealBindings.json` 身份/受管文件摘要/`snapshotHash`/`abiFingerprint` 与 `bindings/src/abi.rs` 一致；SDK `math.rs`/`plane_ext`/`fastpath.rs` 扩展接入）；真实构建 `Rust/my-module`、`rureal_test_fixtures`、`rureal_benchmark` 均退出 0（修复 FPlane `RurealValue` 手写扩展缺口与 Windows 260 字符 `LNK1104` 路径问题）；真实生产 UBT/PostBuild 退出 0（新默认链默认 `--workspace --output Intermediate/Rureal/Bindings` 并在 PostBuild 预检/部署 `my_module-044b5652...dll`）；宿主/胶水/产物指纹一致 `sha256:972516a4...`；无夹具冷启动仅加载 `my-module` 且 `Rureal.InteropBitfields` Success；指纹门禁 4 变体 + 无夹具 `residue=0`；`Test-RurealAutomation.ps1` 真实执行工作区身份/清单/ABI 校验并 **192/192** 通过；`Test-RurealReleaseContract.ps1` 与路径 8 向量退出 0；Rust 定向全量 **947 passed / 0 failed / 1 ignored**，`cargo fmt --all -- --check` 退出 0。**默认构建链与默认 `#[entry]` 已在真实 UE 验证通过后切换**：`xtask generate` 默认生成/校验工作区并保留 `--legacy` 旧单文件镜像，导出器/`Rureal.Build.cs`/`Rureal.uplugin` 默认目标工作区，无参数 `#[entry]` 默认解析 `ue`；旧单文件路径、`OUT_DIR/generated.rs` 引入、`target/rureal/generated.rs` 检查副本（切换前后 `d98bf452...`）与过渡根级别名均保留至 P6。**未完成/唯一缺口**：Zed 从脚本跳转到生成类型/手写扩展与禁用插件后自动补全无过期模块未验证（无 UI 自动化，Zed CLI 仅能打开文件/窗口，未以源码/索引冒充）；Game/Shipping/Cook/Package/真实热重载、Miri/性能/发布复核未运行；**P5 完成条件未全部满足，下一开放项为 Zed 两项真实编辑器验证，P6 未开始、未提交 Git。**

- [x] 更新 [scaffold.rs](../../Rust/xtask/src/scaffold.rs)、`Templates/Blank/`、`Templates/RustOnly/`、测试夹具和示例工程。区分项目与项目插件脚本的相对路径。保持 [modules.rs](../../Rust/xtask/src/modules.rs) 对独立包及可选工作区的支持。（项目/插件清单相对路径与入口已迁移；`scaffold`/`modules` 测试与 `p5_consumers` 隔离构建通过；**真实生产工作区构建 `Rust/my-module`、`rureal_test_fixtures`、`rureal_benchmark` 均退出 0**；见 P5 文档 §3.3）
- [x] 为过渡期生成明确的旧根级别名，限无歧义的既有类型，记录冲突及迁移路径。旧清单仍指向插件 `rureal-engine` 的用户需显式迁移依赖。仅添加 `pub use` 无法修复失效的 Cargo 路径。提供只读迁移检查和可审阅的差异，默认不改写用户文件。（`plan_root_aliases`/`rootAliases` 导出与冲突；`cargo xtask migrate --diff` 只读且显式迁移 `ue = { package = "rureal-bindings", ... }`；codegen/xtask P5 测试通过，示例工程检查 0 proposal/0 issue；见 P5 文档 §2.2/§3）
- [x] 增加公开入口迁移检查。`new_rust_actor.rs` 的 `rureal_engine::assert_layouts()` 迁移为 `ue::assert_layouts()`。`ue::warm_up()` 和布局检查均覆盖整个 Target，每项只汇总一次。为现有版本常量、`fastpath::ActorHandle` 和读取函数提供门面重导出，并逐项检查旧公开模块。迁移完成后切换默认构建和入口宏。（入口/导入迁移、`rootAliases`/`fastpath`/版本常量门面重导出、汇总计数测试与旧公开模块盘点通过；**真实 UE 验证通过后已切换默认构建链（`xtask generate` 默认工作区、导出器/Build.cs/uplugin 默认目标工作区/预检）与默认 `#[entry]`（无参数默认 `ue`），`--legacy` 与旧单文件路径保留至 P6**；见 P5 文档 §3.4–§3.5）
- [x] 更新 `Build/Scripts/Test-RurealAutomation.ps1`、`Test-RurealReleaseContract.ps1`、双语 README 和 ABI 文档。将单文件产物检查改成工作区文件清单和目标身份检查。（**真实 `Test-RurealAutomation.ps1` 执行 `Assert-BindingsWorkspacePrepared` 工作区身份/受管文件摘要/ABI 指纹/`bindings/src/abi.rs` 校验并 192/192 通过**；发布契约 `Assert-BindingsWorkspaceManifest`、文档/源码契约断言与只读预检退出 0；路径 8 向量退出 0；P6 删除项未动；见 P5 文档 §3.2–§3.4）

以 `<Project>/Rust/my-module/src/object_ref_probe.rs` 为例，依赖清单按第 7.3 节调整，导入变更如下。

```diff
-use rureal_engine::SystemLibrary;
+use ue::engine::SystemLibrary;
```

完成条件为新建脚本、插件模板、已有示例和独立夹具都能构建。Zed 能从脚本跳转到生成类型及手写扩展，禁用插件后自动补全中不再出现过期模块。（**构建部分已由真实生产工作区/UE 5.9 验证满足**：新建脚本/插件模板隔离构建通过，`Rust/my-module`、`rureal_test_fixtures`、`rureal_benchmark` 真实构建退出 0，真实 UBT/PostBuild/宿主加载/自动化 192/192 通过；**Zed 跳转/禁用插件补全因无 UI 自动化且 Zed CLI 仅能打开文件而保持未验证，未用源码/索引冒充**；因此 P5 完成条件仍未全部满足，P6 未开始）

### P6　移除旧生成路径

> **2026-12-23 P6 执行记录（工作树，未提交 Git，基线 `81d14b55`）**：详细改动文件、旧路径清理、别名依赖搜索、验收命令/退出码/日志/哈希与未验证项见 [Cargo-Bindings-P6.zh-CN.md](Cargo-Bindings-P6.zh-CN.md)。删除单文件渲染入口（`rureal-codegen/src/generator.rs`、`render/summary.rs`、`rureal_codegen::generate`、`xtask generate --legacy`）与 `rureal-engine/build.rs` 的 `OUT_DIR/generated.rs` 引入（删除 `crates/rureal-engine/{build.rs,Cargo.toml,src/lib.rs}` 并从 `Rust/Cargo.toml` 成员移除），删除 `Rust/target/rureal/generated.rs`（196,727,531 字节 `d98bf452...`）；C++ 胶水写入迁入 `generate_workspace`（`render_cpp::write_outputs`），默认链只保留目标级工作区。确认手写扩展迁移：`math.rs`、`plane.rs`、`fastpath.rs` 已经默认工作区接入并由真实工作区构建使用；`hit_result.rs`、`input.rs`、`transform.rs`、`test_support.rs` 保留为未迁移手写源（P1/P3 已记录的能力缺口），无脚本/模板/夹具/示例依赖旧 crate，未删除这些源文件（后续手写扩展迁移追加轮已按 P6 文档 §7 迁移并接入默认工作区；此处为 P6 当时状态）。搜索确认根级别名无生产/模板/夹具/示例迁移依赖（唯一引用为 `p5_migration` 测试，已改为规范路径），移除 `ue` 门面根级别名导出，`RurealBindings.json` 仅保留 `rootAliases.conflicts` 冲突诊断与 `fastpath` 显式模块导出。模板/夹具/示例/README/ABI 文档/自动化/契约与测试同步更新；历史 P0–P5 与旧计划记录保留原版本并标记 P6 删除内容。验收：Rust 定向 `944 passed / 0 failed / 1 ignored`（76 个结果行；删除 `generator.rs` 3 个单元测试，注册表重复路径覆盖保留）、`cargo fmt --all -- --check` 退出 0、发布契约与路径 8 向量退出 0；生产工作区生成 11 包/705 模块/14,371 类型/15,078 文件（ABI `sha256:972516a4...`，`RurealBindings.json` `2db599a9...`，胶水 `82b43130...`）；删除受管中间产物（`Intermediate/Rureal/Bindings` 230MB/15,078 文件与 `Intermediate/Rureal/Generated/RurealExampleEditor` 7.8MB，备份后移除）再运行默认 `cargo xtask generate` 退出 0，15,078 个文件与胶水逐项哈希一致，随后 Editor UBT/PostBuild 退出 0；真实 Editor UBT/PostBuild（退出 0，本地执行器 127.01s；受管产物清理重建后 293.75s，PostBuild 预检 `sha256:972516a4...`、部署 `my_module-48b43e508c62abdb.dll`，宿主/产物指纹一致）、Game UBT/PostBuild（退出 0，390.07s，UHT 55.82963s，5 包/296 模块/8,674 类型/8,971 文件，ABI `sha256:3c03acba...`，exe `ea6bd7d4...` 与 DLL `30d2ee51...` 指纹一致）、最终 Editor 恢复（退出 0，371.28s）、无夹具冷启动（退出 0，仅 `my-module`，`Rureal.InteropBitfields` Success）、指纹门禁（`variants=4 noFixtures=1 residue=0`，退出 0）与自动化（`success=192 fail=0 exit=0`）均通过。**P6 三项复选框已按直接证据勾选，受管生成链完成条件满足；P5 的 Zed UI 跳过/自动补全验证缺口仍保持未验证，不宣称 P5 完成；未运行 Game Shipping/Cook/Package、真实热重载/PIE、Miri、性能、发布复核及完全清空全部 UE/Cargo 缓存的零起点 clean 构建，均保持未验证；未提交 Git。**

- [x] 删除单文件渲染入口、`OUT_DIR/generated.rs` 的引入和 `target/rureal/generated.rs` 检查副本。清理旧工作区成员及脚本引用前，确认手写实现已经迁移。（`generator.rs`/`render/summary.rs`/`rureal_codegen::generate`/`xtask --legacy` 删除；`rureal-engine/build.rs`/`OUT_DIR` 引入删除且旧 crate 移出工作区成员；`target/rureal/generated.rs` 删除；`math.rs`/`plane.rs`/`fastpath.rs` 已由默认工作区接入并真实验证，其余手写源在 P6 当时保留并记录为 P1/P3 未迁移边界，后续 §7 追加轮已迁移；见 P6 文档 §1–§2、§7）
- [x] 搜索源码、模板、自动化脚本和文档中的旧行为假设。历史记录明确标记版本。无迁移依赖后再移除临时根级别名。（全仓搜索旧路径/旧命令/根别名依赖；唯一根别名迁移依赖为 P5 测试已更新；移除门面根别名导出并保留 `rootAliases.conflicts`；P0–P5 历史记录保留并显式标记 P6 已删除旧路径；见 P6 文档 §2–§3）
- [x] 运行完整验收矩阵，保存同一版本、同一 Target、相同环境的基线与结果。（Rust 定向 944/0/1、fmt、发布契约、路径 8 向量、生产工作区生成、受管中间产物删除后重建哈希一致、真实 Editor/Game UBT/PostBuild、无夹具冷启动、指纹门禁 4 变体、自动化 192/192；日志/退出码/哈希见 P6 文档 §4–§6 与 `Saved/Logs/P6-20261223/`；Shipping/Cook/Package/热重载/Miri/性能/发布复核/Zed UI/零起点全清构建保持未验证）

完成条件为从全新工程到脚本部署只有一条受支持的生成链路，删除受管中间产物后可完整重建。（**P6 直接证据**：旧单文件入口/workspace 成员/脚本引用已移除，默认链只保留目标级工作区生成；删除 `Intermediate/Rureal/Bindings` 与 Editor 生成胶水后备份→重新生成 15,078 个文件与胶水哈希逐项一致，随后真实 Editor UBT/PostBuild 成功；**保持未验证**：完全清空工程全部 `Intermediate/Binaries/Cargo` 缓存的零起点 clean 构建、Game Shipping/Cook/Package、真实热重载/PIE、Miri、性能与发布复核、P5 Zed UI 两项验证；**不宣称 P5 完成**。）

## 10. 测试和验收

### 10.1 离线测试

使用最小合成快照固定边界情况，再用本机真实快照验证规模。测试数据应包含同名类型、大小写冲突、Rust 关键字、缩写、递归结构、委托、嵌套容器、未知布局、缺失父类、重复路径、错误摘要、跨项目引用和循环依赖。

| 检查 | 通过条件 |
| --- | --- |
| 类型覆盖 | 每个 UHT 模块有清单记录，每个声明有处理结果，未解释丢失为零 |
| API 等价 | 旧版可用 API 的路径迁移有映射，签名、错误类型、参数方向、继承和可用性没有意外变化 |
| 模块布局 | 每个生成类型有唯一文件，模块入口只负责组织和必要汇总，所有层级采用 `foo.rs + foo/` |
| Cargo 图 | `cargo metadata` 可解析，包依赖与计划一致，无循环、无重复 SDK 类型来源、无追溯依赖门面 |
| 类型一致性 | 跨包传递 `AActor`，派生类转父类，`FVector` 调用手写方法，容器与 trait 约束可用 |
| 失败恢复 | 模拟写入失败、文件占用和中断，原有用户文件及其他目标保持完整，恢复后可以再次生成 |
| 可重复性 | 相同输入连续两轮生成无写入，打乱分片顺序后结果一致，删除模块后无过期依赖 |
| 兼容性 | 用户工作区、独立包、外部脚本、路径含空格、离线模式和当前的 profile、features 选择均有覆盖 |

以下为实施后的建议检查顺序。先从插件 `Rust/` 运行工具测试，再从目标生成工作区运行 Cargo 检查，最后在脚本包验证真实消费者。实际生成目标由第 7 节的构建记录确定。

```sh
rtk cargo test -p rureal-ir -p rureal-codegen -p xtask
```

```sh
rtk cargo metadata --format-version 1
rtk cargo check --workspace
```

```sh
rtk cargo check
rtk cargo build
```

### 10.2 UE 5.9 真实构建与运行

1. 在隔离工程里移除本轮可重建的中间产物。第一次完整 UBT 构建后核对 UHT 输入、C++ 胶水、Rust 常量、DLL 导出和宿主日志。记录是否发生旧握手回退。
2. 分别构建 Win64 x64 的 Editor Development、Game Development 和 Game Shipping。检查 Game 的实际 UHT 清单。用仅 Editor 存在的类型做反向编译测试，并验证未引用该类型的正常脚本可构建。
3. 用测试工程切换一个项目插件。验证出现和消失的模块、类型、包、Cargo 依赖与 UHT 变化一致。保留无关模块文件时间戳。恢复测试工程原有插件配置。
4. 检查每个 DLL 恰有一个指纹导出。测试错误目标、旧指纹、缺失符号和不兼容描述符，确认失败发生在脚本注册之前。
5. 编辑器启动后通过 Unreal MCP 发现自动化测试并运行反射、对象引用、调用编组、继承、脚本加载、热重载和 PIE 相关测试。核对成功、失败、跳过及崩溃。真实运行的结果单独记录，已有 `Rureal.UnloadSafety` 历史问题单列。
6. 只修改脚本方法后热重载，确认无反射变更时不会全量重新生成。再修改一个原生反射声明，验证热重载拒绝过期宿主，重新构建目标后恢复。覆盖 PIE 活跃与有存活实例时的拒绝路径。
7. 对 Game 执行 Cook、Package 和冷启动，核对实际部署目录只包含预期脚本产物，不额外部署绑定 DLL。
8. 并行准备 Editor 和 Game，另测同类型同配置但不同 TargetName。确认 DLL、顺序文件、清单与 receipt 各自归属正确，共享目录冲突应明确拒绝。分别制造脚本编译失败和卸载后新模块加载失败，核对旧模块持续运行或恢复结果。

### 10.3 性能记录

使用同一机器、工具链、快照、Cargo profile、并发度和构建缓存条件。分别记录首次生成、重复生成、首次 `cargo check`、脚本单文件修改、项目模块单字段修改、引擎声明修改的耗时、峰值内存、写入文件数量和重新编译的包。记录 Zed 加载、自动补全和跳转行为。冷缓存和热缓存分开统计。

拆文件可以直接改善源文件定位。引擎仍在一个 crate 中，首次编译的耗时和 rust-analyzer 内存需要实测。若集中编译仍然是主要瓶颈，再根据真实 Rust 依赖图评估拆分引擎包，保持 `ue::模块::类型` 的公开路径稳定。

## 11. 回退与交付

- P0 至 P3 使用独立输出目录做新旧对照。默认实现切换前，旧脚本继续使用与旧导出器、旧 IR 配套的构建链。
- P4 以后需要回退时，恢复配套的导出器、生成器、宏、宿主、脚本依赖和部署记录，再对同一个目标重新生成、编译并部署。不要拼接来自不同版本的快照、胶水和 DLL。
- 保存每轮目标身份、工具版本、生成报告、Cargo 依赖图、公开 API 差异、ABI 检查、UE 测试结果和性能数据。只将实现、模板、必要的小型测试数据和文档纳入源码管理。
- 最终交付以用户能在干净工程完成一次构建、直接在 Zed 中浏览模块和类型、独立构建脚本、正确切换 Editor 与 Game 并通过宿主校验为准。任何未实际运行的测试均标注未验证。

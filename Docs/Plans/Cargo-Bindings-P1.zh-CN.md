# Cargo 绑定重构 P1 记录（2026-12-23）

> **P6 历史标注**：本记录为 P1 执行时的历史记录，保留当时内容；文中涉及的旧单文件 `generated.rs`、`render/summary.rs`、`rureal-engine/build.rs`/`rureal-engine` crate、`OUT_DIR/generated.rs`、`cargo xtask generate --legacy`、`Rust/target/rureal/generated.rs` 检查副本与过渡根级别名等旧链路径/命令已在 P6 删除或迁移，当前默认链见 [Cargo-Bindings-P6.zh-CN.md](Cargo-Bindings-P6.zh-CN.md)。

本记录对应 [Cargo 绑定重构方案](Cargo-Bindings-Refactoring-Plan.zh-CN.md) §9 P1、§4.2/§4.3、§6/§6.1/§6.2 与 §10.1。使用当前 schema 4 / IR 3；本轮未进入 P2，未提交 Git，未修改生产默认生成入口、xtask、UBT、PostBuild、用户导入、脚本 API、运行时、公开 API、ABI、`Source/Target.cs` 或生产构建规则。所有临时生成目录、编译夹具与 `rureal_fingerprint_*` 已清理（见 §8）。

## 1. 结论与范围

- **已完成**：
  - 从 `generator.rs` 提取快照加载/校验（`snapshot.rs`）、全局 UE 类型索引（`registry.rs`）、语料分析与确定性生成输入（`analysis.rs`）；默认 `generate` 输出与基线哈希一致。
  - 将 `render.rs` 按职责拆为类型/成员渲染与安全校验（`render/types.rs`）、旧单文件汇总（`render/summary.rs`）、隔离按类型文件布局（`render/module.rs`）；`render.rs` 仅保留模块门面。
  - 新增隔离新文件输出入口 `generate_split_files`（`split.rs`，仅测试/验证调用），按 Rust 2024 `foo.rs + foo/` 布局为每个生成类型写独立源文件，不生成 `mod.rs`，不产生巨型聚合源码。
  - 扩展 `compile_fixture` 支持多文件树与附加依赖编译；`render_tests.rs` 的整段字符串断言迁移为文件树断言视图并执行真实多文件编译；新增布局、等价、typed thunk、手写扩展与 my-module 使用面对照测试。
  - 按 §6.2 对照 `FPlane`、`EInputActionValueType`、`ETraceTypeQuery` 与跨模块同名类型，登记唯一提供者，记录能力与旧 API 差异。
- **P1 第 4 项补齐（2026-12-23）**：在仓库外隔离临时目录（已清理）复制未改动 `Rust/my-module` 与插件 Rust 源码，用当前真实 UHT 快照（705 分片，schema 4 / IR 3）分别生成旧单文件与新 `generate_split_files` 布局，执行相同依赖/features/默认 dev profile/`--offline --locked`/`CARGO_INCREMENTAL=0` 的独立冷目标目录全量 `cargo check` 与 `cargo build` 对照。两侧均退出码 0；新布局通过根级兼容导入全量编译，并修复了 split 布局对类型短名 `Enum`/`Struct` 生成的 `mod enum;`/`mod struct;` 未转义缺陷（仅 `render/module.rs`，新增 `p1_layout` 回归测试）；默认旧单文件输出哈希保持 `13b5dccf...` 不变。证据见 §6/§7。P1 完成条件满足，P1 完成。
- **未完成/未虚报**：两个手写枚举在隔离布局中直接替换生成定义的能力缺口已报告，尚未实现适配/抑制（见 §5）；跨模块同名类型仍沿用旧全局后缀，留待 P3/P5。新布局尚未接入 Cargo Workspace/构建/部署/默认链（P3–P6），本轮未开始 P2，未提交 Git。

## 2. 代码拆分与职责

新增/拆分（均在 `Rust/crates/rureal-codegen`）：

| 文件 | 职责 |
| --- | --- |
| `src/snapshot.rs` | 单分片版本校验、`parse_snapshot` 加载、ABI 摘要校验、诊断格式化与警告输出 |
| `src/registry.rs` | 全局 `TypeRegistry`：完整 UE 路径大小写不敏感唯一登记（种类/模块/来源），重复路径双方来源报错 |
| `src/analysis.rs` | 读取已验证语料、加载/适配分片、登记全局索引、排序、组合 ABI 指纹、提取 C++ 胶水输入；保留现有安全校验与跳过原因输出 |
| `src/providers.rs` | §6.2 唯一提供者登记：类型定义、固有方法、各 trait 实现、编组能力逐槽位唯一；提供生成提供者注册与缺失能力查询 |
| `src/output.rs` | 内容变化才写盘的原子替换工具 |
| `src/generator.rs` | 保持默认 `generate` 行为与报告字段；调用 `analysis` 与旧 `render_with_stats`；测试保留格式化/无外部 rustfmt/重复路径约束 |
| `src/render/types.rs` | 原 `render.rs` 的类型、成员、委托、属性句柄、布局/预热/调用计划代码生成与安全校验（逐字保留） |
| `src/render/summary.rs` | 旧单文件汇总输出、ABI 常量与指纹导出（默认 `generate` 使用） |
| `src/render/module.rs` | 隔离按类型文件布局：模块/文件规划、碰撞消歧、叶子文件导入、模块入口与根汇总 |
| `src/render.rs` | 门面：声明 `types`/`summary`/`module` 与测试模块，重导出内部入口 |
| `src/split.rs` | 新文件输出公共入口 `generate_split_files`、报告与手写扩展声明校验（不接入默认链） |
| `src/compile_fixture.rs` | 保留 `compile_module`；新增 `compile_files`/`compile_files_with_deps` 编译完整多文件树与附加依赖 |

默认 `generate`/`xtask generate`/`rureal-engine/build.rs` 代码路径未调用 `generate_split_files` 或 `render_split_with_stats`（测试中有静态断言）。

## 3. 新布局与输出摘要

`generate_split_files(reflection_dir, output_dir, extensions)` 只写 `output_dir`，不写 C++ 胶水、不触碰默认 `generated.rs`：

```text
output_dir/
├── lib.rs                    # 汇总：模块声明、唯一类型根级重导出、ABI 常量/指纹导出、
│                             # assert_layouts / warm_up / validate_call_plans / __rureal_typed_call_plans
├── <module>.rs               # 模块入口：mod、pub use 类型、汇总函数、调用计划聚合
└── <module>/
    ├── <type>.rs             # 每个生成类型独立文件
    └── ...
```

- **命名**：模块名由 UE 模块名转 `snake_case`；类型文件名由 UE 路径短名移除已知类型前缀（`U/A/F/E`）后转 `snake_case`，例如：
  - `CoreUObject.Plane → core_uobject/plane.rs`（公开名 `FPlane`）
  - `Engine.Actor → engine/actor.rs`
  - `Engine.KismetSystemLibrary → engine/kismet_system_library.rs`（公开名继续由 `ScriptName` 得到 `SystemLibrary`）
  - `Engine.ETraceTypeQuery → engine/trace_type_query.rs`
  - `EnhancedInput.EInputActionValueType → enhanced_input/input_action_value_type.rs`
- **冲突/路径安全**：同模块大小写不敏感文件名冲突使用完整 UE 路径稳定 FNV-1a 后缀；仍冲突时按路径排序确定性消歧；Windows 保留名追加 `_`；禁止路径逃逸。模块入口仅 `mod`、`pub use`、扩展 `#[path]`、汇总函数与计划聚合，不定义类型。
- **叶子文件**：只包含该类型定义、文档、元数据/编组 trait、继承、属性、函数、布局缓存、句柄、typed call plan；显式导入所引用的生成类型（`use crate::<module>::<Type>;`）与 `rureal_core::engine::ObjectPtr`/布局断言函数，不使用根级通配 `use`。
- **汇总语义**：
  - 每个结构体文件提供 `pub(crate) fn __rureal_assert_layout() -> bool`，逐项 `ok &= ...` 不短路；模块 `assert_layouts()` 汇总该模块全部结构体；根 `assert_layouts()` 汇总全部模块。
  - 每个类文件提供 `pub(crate) fn __rureal_warm_up() -> usize` 统计自身布局函数；模块/根 `warm_up()` 逐级求和，保持公开函数与计数语义。
  - 每个类文件的 typed call plan 位于该文件 `pub mod __rureal_typed_call_plans`，并提供该文件的 `validate_call_plans()`；模块与根聚合，同时根级 `__rureal_typed_call_plans` 重导出各模块计划，保持旧根级计划路径可用。仅当存在计划时生成 `validate_call_plans`，与旧行为一致。
- **手写扩展**：`HandwrittenExtension { module, name, path }` 在对应模块入口生成受控相对 `#[path = "..."] mod <name>;`；路径必须为相对路径（拒绝绝对路径/空路径/NUL），普通生成模块仍用常规 `mod`。`compile_fixture` 中的夹具路径同样拒绝绝对或 `..` 逃逸。
- **确定性**：模块/类型/文件按路径排序；生成两轮第二遍 `changed=false`；打乱快照类型顺序输出文件完全一致（测试覆盖）。

真实快照隔离布局 smoke（临时测试，已清理）：10751 class、25 struct、3595 enum、15251 function，共 14371 个类型文件，15052 个输出文件，680 个模块；首次 71.53s，重复生成不重写（`changed=false`，总测试 140.28s）；无 `mod.rs` 字面文件名、无大小写不敏感重复文件路径。测试临时文件已删除。

## 4. 默认入口与旧/新 API 差异

- **默认入口不变**：`cargo run --offline --package xtask -- generate` 退出码 0，输出 `generated 10751 class(es), 25 struct(s), 15251 function(s)`、`content unchanged`；生产默认输出 `Rust/target/rureal/generated.rs`（196,727,531 字节）改动前后 SHA256 均为 `13b5dccfc8a77e770a89762fdf51162470aa44f3c6b7e0689e55f8dad97a02c0`。默认链仍为单文件 `generated.rs`，rureal-engine/xtask/UBT/PostBuild 未改。
- **新入口隔离**：`generate_split_files` 仅由 codegen 测试/验证调用；无生产调用点；新旧生成物在不同临时目录/测试 crate 编译，未链接同一 DLL。
- **签名与能力差异逐项**：
  1. 根级公开类型名、`try_*`/兼容 `Option` 方法、属性句柄、`assert_layouts()`、`warm_up()`、`validate_call_plans()`、`RUREAL_*` 常量与 `rureal_generated_abi_fingerprint` 导出保持；`my-module` 使用面夹具在旧/新布局下以相同根级导入编译通过。
  2. 新增模块路径（`engine::AActor`、`core_uobject::FPlane` 等）与模块级 `assert_layouts`/`warm_up`/`validate_call_plans`/`__rureal_typed_call_plans`；根级 `__rureal_typed_call_plans` 通过重导出保留旧路径。
  3. 类型文件模块为私有（`mod actor; pub use actor::AActor;`），仅公开类型与模块汇总对外；叶子内部 `layout_*` 仍为私有，`__rureal_assert_layout`/`__rureal_warm_up` 为 `pub(crate)`，不扩大公开 API。
  4. 类型签名/能力无退化：布局、预热、typed call plan、属性句柄、接口视图、委托、RPC、typed thunk 均在隔离布局测试中生成并编译；`typed_thunk_adapters`、`rpc_exclusions` 统计与旧报告一致。
  5. 旧单文件 `generated.rs` 与旧 `render_with_stats` 保留；新布局文件不聚合类型定义，`lib.rs` 只含模块声明、根级重导出、ABI 常量与汇总函数。
  6. `compile_fixture` 新增 `compile_files`/`compile_files_with_deps`；旧 `compile_module` 行为保持（内部改用同一树编译路径）。
  7. 未切换默认链、未迁移用户导入/脚本 API、未修改手写扩展源文件。

## 5. §6.2 手写扩展与边界对照

提供者登记（`providers.rs`）按完整 UE 路径分槽位登记：类型定义、固有方法（`inherent:*`）、trait 实现（`trait:*`）、编组能力（`capability:*`）；同一槽位重复由双方来源报错。生成提供者由 `register_generated_providers` 从全局 `TypeRegistry` 登记并在 `generate_split_files` 中校验。

| 类型 | 生成代码提供 | 手写代码提供 | 对照结论 |
| --- | --- | --- | --- |
| `FPlane` | `#[repr(C, align(16))] pub struct FPlane { x,y,z,w: f64 }`；`ScriptTypeMeta`、`ScriptType`、`ScriptFfi`、`ScriptArg`、`ScriptReturn`、`ScriptFrameValue`；**不**生成 `RurealValue`/`StructSync`/`ScriptStructInfo`（沿用 `RUNTIME_VALUE_STRUCTS` 规则） | `plane.rs`：`new`/`from_point_and_normal`/`normal`/`dot`/`plane_dot`/`distance_to_point`/`normalized`/`flip`/`is_valid`，`StructSync`、`RurealValue`、`ScriptStructInfo` | 唯一提供者无重复定义/trait impl；真实 `rureal-engine/src/plane.rs` 通过相对 `#[path]` 接入隔离夹具并编译通过（另加最小 `FVector` 扩展文件）。生成定义未包含手写 trait impl。 |
| `EInputActionValueType` | 新类型 `#[repr(transparent)] pub struct EInputActionValueType(pub u8)`；`from_raw(u8)`/`raw()`/`is_known()`；开放未知值保存（`ScriptEnum::from_i64` 经 `from_raw`）；常量 `EInputActionValueType__Boolean...`；全套 `ScriptTypeMeta`/`ScriptType`/`ScriptFfi`/`ToScript`/`FromScript`/`ScriptArg`/`ScriptReturn`/`ScriptFrameValue`/`ScriptEnum`/`RurealValue`/`ToOwnedScriptValue` | `input.rs`：`#[repr(u8)] pub enum`（Boolean=0/Axis1D=1/Axis2D=2/Axis3D=3），`from_i32(i32) -> Option<Self>`（未知值 `_ => None`），仅 `ScriptTypeMeta` | 语义不同：手写枚举禁止任意整数强转并拒绝未知值；生成调用所需 `from_raw`/`raw`、`ScriptEnum`/`ScriptArg`/`ScriptFrameValue` 等在手写类型上缺失（`providers` 测试列出缺失槽位）。未在隔离布局中用其替换生成定义；旧默认链行为未改。 |
| `ETraceTypeQuery` | 新类型 `pub struct ETraceTypeQuery(pub i32)`（反射底层 `Int32`）；`from_raw(i32)`/`raw()`/`is_known()`（0..64）、`TraceTypeQuery1..` 常量、全套 trait | `hit_result.rs`：`pub struct ETraceTypeQuery(pub i32)`、`VISIBILITY=0`、`CAMERA=1`、`new(index)`/`index()`，仅 `ScriptTypeMeta`；未实现 `from_raw`/`raw`/生成 trait | `i32` 包装与常量语义一致（0/1），`new`/`index` 为恒等往返且未运行时检查文档范围；手写类型缺少生成调用 trait 与 `from_raw`/`raw`，能力缺口已记录；未替换生成定义。 |
| 跨模块同名类型 | 两个完整路径各生成独立文件（如 `first/thing.rs`、`second/thing.rs`）；`providers` 按完整路径独立登记；全局 `TypeNames` 沿用既有后缀消歧（`UThing`/`UThing_2`） | 无 | 独立文件、无重复定义/trait impl；根级重导出为唯一 Rust 名。模块内局部原名策略留待 P3/P5（避免改变现有公开名）。 |

`FPlane` 编译对照：`p1_extensions::real_plane_written_extension_composes_with_generated_definition` 使用真实 `plane.rs` 内容经相对 `#[path]` 接入，生成文件不包含 `RurealValue for FPlane`/`StructSync for FPlane`/`ScriptStructInfo for FPlane`，编译通过。

## 6. 测试与证据

命令均在插件 `Rust/` 或 codegen crate 下执行；隔离对照命令在仓库外临时目录（`<tmp>`，已删除）执行：

| 检查 | 命令 | 结果 |
| --- | --- | --- |
| codegen 全量测试 | `cargo test -p rureal-codegen --offline` | 退出码 0，39s（首次 41s）；**154 passed / 0 failed / 1 ignored**（23 个 test 二进制；唯一既有忽略为需 UE 5.8 反射快照的 `production_uht_typed_adapters_and_player_controller_rpc`）；新增 `p1_layout::split_layout_escapes_keyword_type_module_identifiers`（`p1_layout` 5 项）。 |
| 格式 | `cargo fmt --all -- --check` | 退出码 0（1s） |
| 默认生成哈希 | 生产 `Rust/target/rureal/generated.rs` 前后 `sha256sum` | 改动前/后均 `13b5dccfc8a77e770a89762fdf51162470aa44f3c6b7e0689e55f8dad97a02c0`，196,727,531 字节；本轮未改默认入口/未重跑生产 `xtask generate`；隔离旧 `generate` 输出同哈希 |
| 真实快照隔离生成对照 | `p1-generate old <snapshot>/Reflection <tmp>/out_old/generated.rs` 与 `p1-generate split <snapshot>/Reflection <tmp>/out_new`（真实 705 分片，schema 4/IR 3，复制自 `Intermediate/Rureal/Reflection`） | 旧：退出码 0，19.836s（修复前；修复后重复 25.355s），196,727,531 字节，SHA256 `13b5dccfc8a77e770a89762fdf51162470aa44f3c6b7e0689e55f8dad97a02c0`；新：退出码 0，77.521s（修复前）/75.875s（修复后），15,052 文件 / 14,371 类型文件 / 680 模块 / 0 `mod.rs`，总 204,421,454 字节，排序逐文件 SHA256 清单哈希 `0e23ee8c3707e3db11e5e06da5b4bfadc050fab8f2551b11d9d92b07349ab723`，`lib.rs` `7ca28fa932476d14e57e7d6a89f21a9e2b57b22768ef1040139ddcbacea7f353`，修复后 `core_uobject.rs` `b5c97eda0fb304a6f8a07416c027b05489808323e428618e2314be320eafc80d`；两侧 ABI 指纹均 `sha256:31d020932a28e210dd55cd9ed200afaf078d4bb6494a758b0acfdf4e1dd179b2`；报告 10751 class / 25 struct / 3595 enum / 15251 function / 7 adapters / 0 rpc_exclusions 一致。 |
| 真实 `my-module` 隔离检查（旧 vs 新） | `cargo check --offline --locked --manifest-path <tmp>/<side>/Rust/my-module/Cargo.toml`（两侧均 `CARGO_INCREMENTAL=0`、默认 dev profile/features、独立冷 `CARGO_TARGET_DIR`、`RUREAL_REFLECTION_DIR` 指向各侧真实快照副本；my-module 拷贝未改动） | 旧侧退出码 0，212s（Cargo `3m 32s`）；新侧退出码 0，245s（Cargo `4m 05s`，含 split 生成 75.875s）。新布局首次编译暴露 `core_uobject.rs` 5 处 `enum`/`struct` 关键字语法错误（退出码 101，231s）；仅临时转义验证通过（185s）后落地 `render/module.rs` 修复并重跑，最终两侧全量通过。旧侧日志 17 行 warning；新侧 11,311 条 `rureal-engine` warning（未使用 `super::*`/未使用 `mut` 等，无 error）/合计 11,328 行 warning。 |
| 真实 `my-module` 隔离构建（旧 vs 新） | 同上改用 `cargo build --offline --locked ...`，每侧独立冷 `CARGO_TARGET_DIR` | 旧侧退出码 0，1790s（Cargo `29m 49s`）：`my_module.dll` 1,503,744 字节 SHA256 `7fc12689d1e6ddf549b087db6b5f227346c76ec71fd4dcadf28517167da952b0`，`my_module.pdb` 304,107,520 字节 `f6b4fbab866b7f10f05eb6939912e1e05dd3d0703bd1dfa37006668f8e6bd64b`，OUT_DIR `generated.rs` `13b5dccf...`。新侧退出码 0，510s（Cargo `8m 29s`）：`my_module.dll` 1,542,144 字节 SHA256 `7722eed81714108c0cbf5378f2df39f3ff2c53a09d61754bf6bbb874d8857bc8`，`my_module.pdb` 362,606,592 字节 `eb732ff475822be6eb19720a1287a4aea95f6e5c00c6e86dcc1ffa50ee1dbf0c`，生成树哈希 `0e23ee8c...`（与独立生成一致）。两侧 `Rust/my-module` 副本 `diff -qr` 退出码 0；DLL 均含 `sha256:31d0...` 指纹 1 次。 |
| 旧/新等价 | `p1_layout::default_generate_remains_single_file_and_split_is_isolated`、`p1_api_compare::my_module_style_surface_matches_between_legacy_and_split_layout`、`render_tests::split_layout_assertions_are_file_scoped_and_compile` | 报告计数/ABI 指纹一致；同一使用面在旧单文件与新布局下均编译通过；旧单文件仍无新布局文件 |
| 布局/确定性/编译 | `p1_layout`（布局、每类型独立文件、无 `mod.rs`、模块入口只组织/重导出、顺序打乱一致、重复生成 `changed=false`、跨模块同名、关键字类型模块标识符） | 5/5 通过；编译夹具 `compile_files` 通过 |
| typed thunk/RPC/委托/接口/句柄/布局/预热/计划 | `p1_layout` + `p1_typed_thunk` + 迁移后的 `render_tests`（全部走文件树视图并真实编译） | 通过；7 个 typed thunk adapter、7 个函数计划、布局/预热/句柄/接口视图/委托/RPC 断言通过 |
| 手写扩展/§6.2 | `p1_extensions` + `providers` 单元测试 + `render_tests::split_layout...` | 3/3 通过；唯一提供者、重复拒绝、FPlane 真实 `plane.rs` 编译、两个手写枚举能力缺口均覆盖 |
| 真实快照隔离布局 smoke（历史） | 临时 `cargo test -p rureal-codegen --test _p1_real_smoke --offline -- --nocapture`（测试后已删除） | 退出码 0；10751 class/25 struct/3595 enum/14371 类型文件/15052 文件/680 模块；首次 71.53s，重复生成 `changed=false`；无 `mod.rs` 字面文件、无重复路径；输出与测试文件已清理 |
| `my-module` 使用面编译对照 | `p1_api_compare`（`AActor`/`USceneComponent`/`SystemLibrary`/`UWorldSubsystem`/`UBlueprint`/`URsBlueprint`/`FVector`，旧/新根级导入消费者） | 旧/新布局均编译通过，签名逐项一致；另已由上方真实 `Rust/my-module` 隔离全量 check/build 对照补齐 |

隔离新布局侧的临时 `rureal-engine` 壳使用 `#[path = "generated/lib.rs"] mod generated; pub use generated::*;` 恢复根级兼容导入，并把 `fastpath`/`hit_result`/`input`/`math`/`plane`/`transform` 作为同 crate 独立模块挂载；旧 `rureal-engine` 对手写枚举/结构体的根级覆盖未在新布局恢复（§5 已记录的能力缺口，未改动 `my-module` 且未引用这些覆盖类型）。该壳只在临时目录使用，未改生产 `rureal-engine` 或默认链。

## 7. P1 完成判定与未覆盖项

- P1 复选框：
  1. ✔ 快照加载/全局索引/分析提取与等价测试（使用当前 schema 4 / IR 3；默认输出哈希前后一致）。
  2. ✔ `render.rs` 拆为类型/模块/汇总；隔离测试 crate 按模块写独立文件；`compile_fixture.rs` 与 `render_tests.rs` 整段字符串断言迁移为文件树视图/多文件编译。
  3. ✔ 类型/函数/常量/模块/trait 基线覆盖；§6.2 `FPlane`、两个手写枚举与跨模块同名类型对照、唯一提供者检查。
  4. ✔（2026-12-23 补齐）：布局断言、预热、typed call plan、属性句柄、接口、委托、RPC、typed thunk 均已覆盖，测试夹具与 my-module 使用面夹具均完成旧/新编译对照；真实 `Rust/my-module` 未改动源码在隔离环境中分别对旧单文件与新 `generate_split_files` 布局完成冷目标目录全量 `cargo check`（旧 212s / 新 245s，均退出 0）与 `cargo build`（旧 1790s / 新 510s，均退出 0）对照，新布局通过根级兼容导入全量编译（证据见 §6）。首次新布局编译发现并仅修复 split 渲染关键字模块标识符未转义缺陷，默认输出哈希保持 `13b5dccf...`。
- **P1 完成判定**：完成条件（新布局无巨型聚合源码、无旧式目录入口文件、旧 API 签名与能力差异均能解释）已满足；**P1 标记完成**，不宣称整体/发布验收；下一开放项 P2 尚未开始。
- 未覆盖/后续：
  - 两个手写枚举在隔离布局中替换生成定义（需要按能力补齐 `from_raw`/`raw`/编组 trait 或适配器）；当前仅报告缺口，不切换。
  - 跨模块同名类型保留旧全局唯一后缀（`UThing_2`），未改为模块内原名；后续 P3/P5 处理。
  - 新布局尚未接入 Cargo Workspace/包划分（P3）、UHT 清单/IR 完整声明（P2）、构建入口/部署/热重载（P4）、模板/脚本迁移（P5）、旧路径移除（P6）。
  - 新布局全量编译产生 11,311 条 `rureal-engine` warning（未使用 import/`mut` 等，无 error），作为后续代码质量清理项，不构成 API/ABI 差异；本轮未做峰值内存等性能测量。
  - 未重跑 UE UBT/运行时/自动化/发布检查；默认链未改但本轮也未重跑完整 workspace `cargo test`、Miri 或 UE 5.8 快照用例。
  - 隔离新布局侧临时 `rureal-engine` 壳未恢复旧 `rureal-engine` 对手写枚举/结构体的根级覆盖（§5 已记录）；未改生产 `rureal-engine`/用户导入/默认链，`my-module` 未引用这些覆盖类型。

## 8. 清理

- 本轮仓库外隔离目录 `C:/rp1cmp`（含 old/new 源码副本、真实快照副本、`gen/out_old*`、`gen/out_new`、`tools` 生成器、harness target、四套冷 `target-check`/`target-build`、日志与哈希清单）已整体删除；`C:/rp1cmp` 不存在。
- 历史临时真实快照 smoke 测试文件 `tests/_p1_real_smoke.rs` 与 `target/p1-real-smoke` 已删除；本轮临时生成树/日志/target 已清理；P1 测试使用 `Scratch` 的 `Drop` 清理隔离目录、`compile_fixture` 清理临时 crate/target，运行后 `target/rureal-codegen-p1` 与 `target/rureal-generated-compile` 无残留。
- 已核对 `Binaries/Rust/Win64` 与插件 `Binaries` 无 `rureal_fingerprint_*`/临时 DLL/清单残留；未提交 Git；原有未提交改动与生产文件保留（仅新增/更新 split-only `render/module.rs` 关键字转义与 `p1_layout.rs` 回归测试）；生产 `Rust/target/rureal/generated.rs` 前后 SHA256 仍为 `13b5dccf...`（196,727,531 字节）。

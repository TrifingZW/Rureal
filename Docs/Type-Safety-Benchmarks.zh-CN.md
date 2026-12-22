# Rureal 类型安全微基准与 Thunk 决策

> 范围：P3-7 进程内确定性格式化的配套验证，P3-8 对属性访问、函数调用与容器编组的无宿主依赖微基准，以及最终迁移后构建的真实 UE 宿主侧对照微基准（单次运行）。本文记录真实运行环境、命令、观测结果与每函数 C++ thunk 最终决策。

## 1. 结论摘要

- `rureal-codegen` 已移除对 `rustfmt` 外部进程的依赖；生成源码由进程内、词法感知的确定性规范化器处理，同一输入重复生成的字节输出稳定，且不依赖外部命令或网络。
- 新增 `rureal-benchmarks` crate，无外部依赖，使用 `std::hint::black_box` 与 `Instant` 测量 Rust 侧槽位编解码、动态值转换、属性路径与句柄校验错误路径、合成调用参数打包。
- 这些 Rust 侧结果都是**无 Unreal 宿主的 Rust 侧下界**，不是 UE 属性/函数调用真实耗时。宿主反射查找、`CallBuffer` 分派、GC 与容器内存布局未包含在内。
- **真实 UE 宿主侧基准已在最终迁移构建上采集（单次运行，Win64 Development Editor）**：同一 `ARurealBenchmarkActor` suite=2 上 hot P50 的生成 Rust 通用宿主路径比 Native C++ 慢约 4.2–5.3 倍（`noop` 715.200 vs 171.400、`i32_identity` 897.800 vs 183.000 ns/call），FString 约 5.6–6.3 倍，FString 数组反转约 18.4 倍（3315.900 vs 180.400 ns/call），64 元素 i32 批处理约 53.6 倍（10822.900 vs 202.100 ns/call）；容器/批处理编组占主导。Blueprint 在可表达的简单标量/字符串图上快于生成 Rust（`i32_identity` 385.600 vs 897.800、`noop` 378.900 vs 715.200 ns/call），但覆盖不等价。UnrealSharp 无等价 fixture（全部 `NotRun`）、RustFastPath 无对等路径（全部 `NotRun`），且无安全的单次调用分配/拷贝计数（N/A，非 0）。
- **Thunk 决策：不启用每函数 C++ thunk（最终决策）**。基于最终构建的真实宿主侧数据，生成 Rust 通用路径与 Native C++ 之间仍有显著端到端差距，尤其容器与批处理；但当前没有候选每函数 thunk 路径的实现或同函数同构建对照测量，无法量化 thunk 收益。因此本轮不新增、不启用每函数 C++ thunk，继续使用现有通用生成的宿主路径；将来只有满足 §6 的量化门槛（同函数同构建中位端到端收益 ≥ 20%，且无显著回退与不可接受的生成/构建成本）才重启评估。

## 2. 运行环境

| 项目 | 值 |
| --- | --- |
| 日期 | 2026-12-18 |
| 操作系统 / 架构 | Windows x64 MSVC（`x86_64-pc-windows-msvc`） |
| 编译器 | `rustc 1.100.1 (20ddd0171 2026-11-25)` |
| LLVM | `23.1.5` |
| 依赖 | 仅工作区路径依赖（`rureal-core`、`rureal-sys`），无外部 benchmark crate |
| 构建配置 | `CARGO_TARGET_DIR=C:/rureal-target CARGO_INCREMENTAL=0`，`--offline` |
| 发布基准 profile | `--release`（统计口径：每样本 20,000 次，5 个样本，warmup 2,000 次） |

使用的命令：

```sh
CARGO_TARGET_DIR=C:/rureal-target CARGO_INCREMENTAL=0 cargo test -p rureal-codegen --offline
CARGO_TARGET_DIR=C:/rureal-target CARGO_INCREMENTAL=0 cargo test -p rureal-benchmarks --offline
CARGO_TARGET_DIR=C:/rureal-target CARGO_INCREMENTAL=0 cargo run -p rureal-benchmarks --offline
CARGO_TARGET_DIR=C:/rureal-target CARGO_INCREMENTAL=0 cargo run -p rureal-benchmarks --offline --release
```

### 2.1 真实 UE 宿主侧运行

| 项目 | 值 |
| --- | --- |
| 日期 | 2026-12-19（日志打开时间 12/19/26 12:55:48；日志事件时间戳为 2026.12.19-04.55.x 至 04.56.x；文件系统时间 12:55:48–12:56:07 +08:00，约 19 s） |
| 引擎 / 配置 | `5.8.4-58902052+++UE5+Release-5.8`（`Build: ++UE5+Release-5.8-CL-58902052`），`Development`，Win64 Development Editor（`RurealExampleEditor.target`），`UnrealEditor-Cmd.exe`，项目 `RurealExample` |
| 操作系统 / 架构 | Windows 11 (26H2) [10.0.26300.10251]，x64；CPU `Intel(R) Core(TM) Ultra 9 275HX`、GPU `NVIDIA GeForce RTX 5060 Laptop GPU`（UE 日志元数据） |
| 测试路径 | 自动化测试 `Rureal.Benchmark`，日志 `Test Completed. Result={Success}`、`TEST COMPLETE. EXIT CODE: 0`；该测试检查分派而非性能预算 |
| 夹具 | 项目内脚本类 `ARurealBenchmarkActor`，`module=rureal_benchmark version=0.1.0`，10 个导出函数，`suite=2`；Benchmark.md identity `machine=TRIFINGZW;ue=5.8.4-58902052+++UE5+Release-5.8;platform=Win64;arch=x86_64;configuration=Development;target=Editor;project=RurealExample;rust=ARurealBenchmarkActor;suite=2` |
| 统计口径 | Hot：11 个样本 × 1000 次迭代（warmup 200），暖 thunk/VM + 函数体的 `ProcessEvent`；排除 actor spawn、布局、帧设置、探针与检查；`RUREAL_FRAME_REUSE` 关闭（缓存/复用命中不是计时结果）。Cold：本次运行内每个用例首次函数查找/新检查槽位布局（1×1）；类已加载，不是 cache flush、进程启动、JIT 或首次调用计时 |
| 夹具来源 | 本次数据采集时基准模块从 git 历史恢复至 `Saved/BenchmarkFixture` 后暂存；现已迁入受版本控制的 `Tests/Fixtures/Rust/rureal_benchmark`（由 `Build/Scripts/Test-RurealAutomation.ps1` 临时投放/清理）。该 fixture 需显式导出 ABI 指纹才能通过宿主加载：`#[used] static _RUREAL_BENCHMARK_FINGERPRINT_LINK: extern "C" fn() -> *const ::core::ffi::c_char = rureal_engine::rureal_generated_abi_fingerprint;` |
| 原始结果 | `Saved/Rureal/Benchmark.tsv`（sha256 `86a11b2f8eb89f7c07a491abbad38b6decbe856baea7ebde8f7a507be8e7da00`）、`Saved/Rureal/Benchmark.md`（sha256 `f328355f3955044b3a77fa1a08fcddcdd215ffbbbe5745fd1d9fa6f07d77fe86`）；运行日志 `Saved/Logs/RurealBenchmarkWithRust3.log`（sha256 `98e62bce55a2f09dd5b83378778d963aa9f28edd601afb4f185c93d28dc94701`） |
| 采集构建节点 | 最终迁移后的 Win64 Development Editor 构建（`path-hot-path` 与 `bind-rsscript-per-kind-exports` cell/container/delegate/path 迁移完成后）；Editor UBT `Saved/ubt-run.log` 为 `Result: Succeeded`（总耗时 1475.30 s），宿主模块 `my_module-0e206f7498bf9df0.dll`（sha256 `0e206f7498bf9df0f5fc3e93c17cbe840472b440a1bc2638e990d4d08c3f0548`），基准模块 `rureal_benchmark-44f085960d750dbb.dll`（sha256 `44f085960d750dbbdaaa44de470d7193ec61f362c20a2c8b6ce4987b24a71983`） |

使用的命令（日志 `ExecutableName`、`Command Line` 与 `commandline` 元数据）：

```sh
UnrealEditor-Cmd.exe D:/UnrealProjects/RurealExample/RurealExample.uproject -ExecCmds="Automation RunTests Rureal.Benchmark;quit" -unattended -nullrhi -nosplash -log -abslog=D:/UnrealProjects/RurealExample/Saved/Logs/RurealBenchmarkWithRust3.log
```

## 3. 基准方法

实现位于 `Rust/crates/rureal-benchmarks/`：

- `src/lib.rs`：计时框架与全部基准例程。每个基准先执行 warmup，再运行多个样本；每个样本记录 `Instant::now()` 到循环结束的总耗时，除以迭代次数得到 `ns/op`，输出样本中位数、最小值和最大值，同时累计校验和以确认工作未被优化器消除。
- `src/main.rs`：命令行入口，按固定顺序输出人类可读结果，包含单位（`ns/op`）、迭代数与样本数。
- 迭代控制：默认 20,000 次/样本、5 个样本、2,000 次 warmup；`--quick` 使用 2,000 次/样本、3 个样本、200 次 warmup；也可用环境变量 `RUREAL_BENCH_ITERS`、`RUREAL_BENCH_SAMPLES`、`RUREAL_BENCH_WARMUP` 覆盖，便于 CI 快速运行。
- 所有测量在同一进程、无宿主绑定状态下执行；`property.legacy`、`property.handle`、`call.handle` 测量的是无绑定时的快速失败/校验路径，而不是成功的宿主访问路径。
- 表格数值为 release 构建下的中位数（`min–max` 为中位数双侧样本范围）；分配密集的用例波动较大，数值仅用于比较数量级与定位瓶颈，不构成统计显著性声明。

## 4. Release 测量结果

单位均为 `ns/op`。

| 分组 | 基准 | 中位数 | 最小–最大 | 说明 |
| --- | --- | ---: | ---: | --- |
| codec.scalar | `scalar_i32_slot_encode` | 4.9 | 4.8–4.9 | `ScriptFfi::clone_to_ptr` 写 4 字节槽位 |
| codec.scalar | `scalar_i32_slot_decode` | 4.6 | 4.6–4.6 | `ScriptFfi::from_ptr` 读槽位 |
| codec.scalar | `scalar_i32_slot_roundtrip` | 9.4 | 9.4–9.9 | 编码后再解码 |
| codec.scalar | `scalar_i32_legacy_owned_decode` | 9.7 | 9.6–9.8 | `OwnedScriptValue` 到 `ScriptValue` 动态解码 |
| codec.scalar | `scalar_i32_legacy_dynamic_extract` | 3.3 | 3.3–3.3 | `ScriptValue::as_i32` |
| codec.string | `string_slot_encode` | 10.0 | 9.6–10.6 | 29 字节 UTF-8 字符串槽位写入 |
| codec.string | `string_slot_decode` | 40.3 | 40.3–41.4 | 槽位解码并分配返回 `String` |
| codec.string | `string_borrowed_arg_encode` | 9.6 | 9.6–10.2 | `String::as_arg` 借用表示写入，无克隆 |
| codec.string | `string_legacy_owned_encode` | 33.8 | 33.2–34.2 | `ToOwnedScriptValue` 构造 `CString` |
| codec.string | `string_legacy_owned_decode` | 43.5 | 43.5–43.9 | `OwnedScriptValue` 解码为 `ScriptValue` |
| codec.option | `option_string_slot_encode` | 153.7 | 153.3–154.0 | `Option<String>` 带帧槽位编码与临时分配 |
| codec.option | `option_string_slot_decode` | 78.9 | 78.6–80.8 | `Option<String>` 槽位解码 |
| codec.option | `option_i32_legacy_dynamic_extract` | 30.6 | 30.6–31.4 | 构造并拆解 `ScriptValue::Optional` |
| codec.vec | `vec_i32_slot_encode` | 1582.1 | 1392.3–1704.8 | 16 个 `i32` 逐帧编码 |
| codec.vec | `vec_i32_slot_decode` | 633.2 | 627.1–684.9 | 16 个 `i32` 解码 |
| codec.vec | `vec_string_slot_encode` | 497.7 | 423.7–533.1 | 4 个字符串数组编码 |
| codec.vec | `vec_string_slot_decode` | 312.1 | 246.1–317.8 | 4 个字符串数组解码 |
| codec.struct | `tuple_struct_slot_encode` | 203.4 | 194.4–237.6 | `(i32, String)` 聚合槽位（结构体形状替代） |
| codec.struct | `tuple_struct_slot_decode` | 115.5 | 115.0–133.8 | 聚合槽位解码 |
| codec.struct | `struct_bytes_typed_decode` | 37.5 | 37.5–37.7 | `ScriptStructRef::decode::<i32>` 校验并解码 |
| codec.struct | `struct_bytes_dynamic_to_owned` | 28.6 | 28.5–29.2 | 动态结构体视图转拥有值 |
| container.dynamic | `rsarray_i32_to_dynamic` | 40.7 | 40.6–41.2 | `RsArray<i32>` 转 `ScriptValue::Array` |
| container.dynamic | `dynamic_to_rsarray_i32` | 202.1 | 202.0–202.9 | `ScriptValue` 数组转 `RsArray<i32>` |
| container.dynamic | `dynamic_vec_to_ref` | 5.3 | 5.3–5.4 | `ScriptValue` 借用视图 |
| property.legacy | `legacy_get_i32` | 1.3 | 1.3–1.3 | 无宿主绑定时的名称路径读取短路 |
| property.legacy | `legacy_set_i32` | 1.9 | 1.9–2.0 | 无宿主绑定时的名称路径写入短路 |
| property.legacy | `legacy_get_string` | 2.0 | 2.0–2.0 | 同上，字符串路径 |
| property.legacy | `legacy_set_string` | 1.5 | 1.5–1.5 | 同上，字符串路径 |
| property.legacy | `path_build` | 172.6 | 172.3–173.0 | `Path::new` + 容器段 + 字段路径构造 |
| property.handle | `handle_resolve_error_path` | 261.1 | 258.3–372.6 | `PropertyHandle::resolve` 校验与无宿主错误构造 |
| property.handle | `handle_value_read_error_path` | 200.9 | 200.8–201.7 | `HandleValue::read_property` 无宿主错误构造 |
| call.slot | `pack_scalar_args` | 11.4 | 11.4–11.6 | i32/f64/bool 三个参数依次写槽 |
| call.slot | `pack_mixed_args` | 904.9 | 795.1–909.9 | i32 + 借用字符串 + 8 元素 `Vec<i32>` |
| call.slot | `unpack_returns` | 33.8 | 32.5–43.8 | i32 + String 返回值槽位解码 |
| call.handle | `function_handle_resolve_error_path` | 263.2 | 261.9–265.9 | `FunctionHandle::resolve` 无宿主错误构造 |
| call.handle | `class_handle_resolve_error_path` | 166.1 | 165.5–173.6 | `ClassHandle::resolve` 无宿主错误构造 |
| call.handle | `function_handle_invalid_identifier` | 193.5 | 165.9–197.5 | 标识符校验先于绑定的错误路径 |

### 4.1 真实 UE 宿主侧微基准（单次运行）

来源：最终迁移构建运行生成的 `Saved/Rureal/Benchmark.tsv` 与 `Saved/Rureal/Benchmark.md`；环境、命令与构建身份见 §2.1。单位均为 `ns/call`。Hot 表为 11 样本 × 1000 次迭代（warmup 200）的 P50 / P95（样本均值范围）；每次迭代为一次 `ProcessEvent` 调用（含暖 thunk/VM 与函数体），`batch_i32_ref_64` 的一次迭代是整批 64 元素而非单个元素。

| 工作负载 | Native C++ P50 / P95（范围） | 生成 Rust P50 / P95（范围） | Blueprint P50 / P95（范围） | UnrealSharp | RustFastPath |
| --- | ---: | ---: | ---: | --- | --- |
| `noop` | 171.400 / 177.700（169.30–177.70） | 715.200 / 721.800（709.50–721.80） | 378.900 / 408.300（370.70–408.30） | NotRun | NotRun |
| `i32_identity` | 183.000 / 226.400（181.20–226.40） | 897.800 / 932.100（881.90–932.10） | 385.600 / 392.000（381.70–392.00） | NotRun | NotRun |
| `i32_ref` | 174.000 / 176.800（173.20–176.80） | 919.600 / 943.500（894.70–943.50） | N/A | NotRun | NotRun |
| `i32_out` | 178.300 / 191.000（174.80–191.00） | 890.200 / 896.200（875.10–896.20） | 383.700 / 404.300（372.30–404.30） | NotRun | NotRun |
| `i32_mixed` | 186.400 / 260.300（184.80–260.30） | 965.400 / 1032.900（950.50–1032.90） | N/A | NotRun | NotRun |
| `fstring_identity` | 230.200 / 253.500（228.30–253.50） | 1454.600 / 1521.800（1433.50–1521.80） | 424.000 / 482.500（414.30–482.50） | NotRun | NotRun |
| `fstring_out` | 256.500 / 425.200（240.00–425.20） | 1438.800 / 1659.000（1397.10–1659.00） | 423.700 / 430.100（412.50–430.10） | NotRun | NotRun |
| `matrix_identity` | 184.500 / 190.300（181.90–190.30） | 944.300 / 1260.200（933.90–1260.20） | N/A | NotRun | NotRun |
| `string_array_ref` | 180.400 / 183.100（177.80–183.10） | 3315.900 / 3820.000（3280.90–3820.00） | N/A | NotRun | NotRun |
| `batch_i32_ref_64` | 202.100 / 261.000（198.70–261.00） | 10822.900 / 11849.800（10624.20–11849.80） | N/A | NotRun | NotRun |

Cold 表为本次运行内首次函数查找/新检查槽位布局的 P50（1×1，P95=P50；类已加载，不是 cache flush、进程启动、JIT 或首次调用计时）：

| 工作负载 | Native C++ | 生成 Rust | Blueprint | UnrealSharp | RustFastPath |
| --- | ---: | ---: | ---: | --- | --- |
| `noop` | 2100.000 | 1000.000 | 300.000 | NotRun | NotRun |
| `i32_identity` | 4500.000 | 2000.000 | 2500.000 | NotRun | NotRun |
| `i32_ref` | 800.000 | 400.000 | N/A | NotRun | NotRun |
| `i32_out` | 500.000 | 100.000 | 200.000 | NotRun | NotRun |
| `i32_mixed` | 1700.000 | 600.000 | N/A | NotRun | NotRun |
| `fstring_identity` | 400.000 | 200.000 | 2700.000 | NotRun | NotRun |
| `fstring_out` | 2200.000 | 4200.000 | 2200.000 | NotRun | NotRun |
| `matrix_identity` | 7800.000 | 800.000 | N/A | NotRun | NotRun |
| `string_array_ref` | 900.000 | 1300.000 | N/A | NotRun | NotRun |
| `batch_i32_ref_64` | 2300.000 | 900.000 | N/A | NotRun | NotRun |

`N/A`/`NotRun` 均非 0 也非覆盖：UnrealSharp 全部 `NotRun`（未提供等价 benchmark fixture，无法比较）；RustFastPath 全部 `NotRun`（无 UE 或 UnrealSharp 对等路径；`Benchmark.md` 数值列显示 `N/A`）；Blueprint 无等价 K2 表达时为 `N/A`（TSV 状态 `NotRun`）。分配/拷贝计数 `Allocs/call`、`Bytes/call`（TSV 字段 `allocs_per_call`、`bytes_copied_per_call`）为空白/`N/A`，**不是 0**：当前 ABI 下没有可安全归因于单次 `ProcessEvent` 的分配/拷贝计数器；替换 `GMalloc`、读取进程级内存差值或复用 `MarshalStats` 会不可归因或漏计宿主 `URsFunction::InvokeRust_Params`、UE 与 CLR 分配。

## 5. 观测与分析

1. **标量与字符串槽位路径成本低。** 标量槽位编解码各约 4.6–4.9 ns；字符串写入约 10 ns，借用 `ScriptStr` 与拥有 `String` 写入接近。旧式 `OwnedScriptValue` 字符串路径需要 `CString` 构造（约 33.8 ns）或拥有字符串克隆（约 43.5 ns），说明 typed FFI 路径在无宿主侧已具备成本优势。
2. **容器编组是 Rust 侧主要成本。** `Vec<i32>` 槽位编码约 1.58 µs，明显高于逐元素 4 字节拷贝本身；当前核心实现对每个元素调用编码路径时会分配临时对齐缓冲区，容器越大分配次数越多。本次任务不改动 `rureal-core`，该观测可作为后续优化（复用 scratch 或批量写入）的依据。动态容器转换 `ScriptValue` 到 `RsArray<i32>` 约 202 ns，也比反向转换（约 40.7 ns）更重，因为需要逐元素转换与错误上下文路径。
3. **属性句柄错误路径包含错误上下文分配。** 无宿主时 `PropertyHandle::resolve` 约 261 ns、`HandleValue::read_property` 约 201 ns，主要用于标识符校验、错误码与目标/成员上下文构造。旧式名称路径在无绑定时直接短路返回，只有 1–2 ns，因此不能用它推断真实宿主访问成本。`Path` 构造仍需约 172.6 ns（`CString` 与段数组分配），说明旧式按名路径每次访问都有可观的 Rust 侧准备成本。
4. **合成调用帧下界。** 三个标量参数写槽仅约 11.4 ns；混合参数（含字符串与 8 元素数组）约 904.9 ns，主要由容器槽位编码贡献；返回槽解码约 33.8 ns。句柄解析错误路径约 166–263 ns，反映校验与错误对象成本。
5. **结构体基准的边界。** `ScriptType` 由私有 `sealed` 模块封闭，外部 benchmark crate 无法声明自定义结构体的完整 `ScriptType`/`ScriptFfi` 实现。因此使用 `(i32, String)` 元组覆盖带帧的聚合槽位形状，并用 `ScriptStructRef::decode::<i32>` 覆盖结构体字节校验解码路径；这不是生成结构体镜像的完整基准。
6. **波动说明。** 涉及堆分配的用例（`vec_i32_slot_encode`、`vec_string_slot_decode`、`handle_resolve_error_path`）在样本间存在可见抖动；中位数用于横向比较，最小/最大值用于提示波动范围。
7. **真实 UE 宿主侧：生成 Rust 通用路径显著慢于 Native C++，容器编组主导差距。** 最终迁移构建的单次 Win64 Development Editor 运行 hot P50（§4.1）：生成 Rust / Native C++ 比值在 `noop` 约 4.2 倍、`i32_identity` 约 4.9 倍、`i32_ref` 约 5.3 倍、`i32_out` 约 5.0 倍、`i32_mixed` 约 5.2 倍、`matrix_identity` 约 5.1 倍，`fstring_identity` 约 6.3 倍、`fstring_out` 约 5.6 倍，`string_array_ref` 约 18.4 倍，`batch_i32_ref_64` 约 53.6 倍。对应单次调用绝对差值从标量/字符串约 0.54–1.22 µs 增至字符串数组反转约 3.14 µs、64 元素批处理约 10.62 µs（批处理一次迭代为整批），支持容器/数组编组是 host 侧主要成本；该数值仍混合反射分派、编组与 GC/拷贝等成本，未分解为单项。
8. **Blueprint 在可表达简单图上快于生成 Rust，但不是等价对照覆盖。** hot P50 中 Blueprint 在 `noop`（378.900 vs 715.200）、`i32_identity`（385.600 vs 897.800）、`i32_out`（383.700 vs 890.200）、`fstring_identity`（424.000 vs 1454.600）、`fstring_out`（423.700 vs 1438.800）均快于生成 Rust；但 `i32_ref`、`i32_mixed`、`matrix_identity`、`string_array_ref`、`batch_i32_ref_64` 无等价 K2 表达，且 `fstring_identity` 的 Blueprint 事件使用 `const FString&` 引用参数，是近似 K2 表达，不与 native 按值 `FString` 字节等价。因此不能由这些结果推断 Blueprint 在所有函数调用/容器/引用回写场景可替代生成 Rust。
9. **Cold 段仅为本次运行内首次查找/新槽位布局，不可外推为启动或稳态成本。** 每用例仅 1×1，类已加载，不是 cache flush、进程启动、JIT 或首次调用计时；数值呈非单调波动（如 `i32_identity` Native 4500、Rust 2000、Blueprint 2500 ns/call；`fstring_identity` Native 400、Rust 200、Blueprint 2700 ns/call；`matrix_identity` Native 7800、Rust 800 ns/call；`batch_i32_ref_64` Native 2300、Rust 900 ns/call），只作为本次运行原始记录，不用于性能结论或预算门禁。
10. **宿主侧测量的边界与缺口。** 本次为最终迁移构建上的单次运行（日志会话约 19 s）；UnrealSharp（无等价 fixture）与 RustFastPath（无对等路径）全部 `NotRun`；无安全单次 `ProcessEvent` 分配/拷贝计数（N/A 非 0）；`rureal_benchmark` fixture 未随项目发布（本次从 git 历史恢复并暂存，且需显式 ABI 指纹导出；临时投放的基准 DLL/清单已清理）；匹配优化/编译 profile 元数据仍缺单独证据；没有每函数 thunk 对照路径或测量。详见 §6、§7。

## 6. 每函数 C++ Thunk 决策

**决策：不启用每函数 C++ thunk（最终决策）。当前继续使用通用生成的宿主路径；本轮不新增或默认开启每函数 thunk。**

理由：

1. 最终迁移构建的真实 UE 宿主侧测量（Win64 Development Editor，§4.1）显示当前生成 Rust 通用宿主路径在 hot 标量/纯调用基准上约为 Native C++ 的 4.2–5.3 倍，FString 约 5.6–6.3 倍，FString 数组反转约 18.4 倍，64 元素 i32 批处理约 53.6 倍。这证明宿主侧通用路径存在显著端到端差距，尤其容器/批处理编组，但没有证明该差距可由 thunk 消除。
2. 当前没有实现或测量候选每函数 C++ thunk 路径，因此没有“同一函数、同一构建/优化口径下通用路径 vs thunk”的对照数据；无法量化 thunk 收益，也不能区分差距中有多少来自可被 thunk 消除的分派/编组、多少来自 GC/拷贝/引擎反射本身。本次决策不是“thunk 已测得无效”，而是基于现有证据不足以证明收益大于成本。
3. 每函数 thunk 会为每个导出函数生成额外 C++ 胶水，增加模块体积、构建时间与 ABI 维护面；在没有同条件收益证据前不启用。

将来重启评估的量化门槛：

- 在同一真实 UE 构建与优化口径下，为同一组代表性函数（纯标量、字符串、数组/Map 输入输出、结构体/矩阵、批处理）实现候选每函数 C++ thunk，并与当前通用路径对比 hot P50/P95；
- 仅当代表性热点负载集合的中位端到端耗时收益达到 **≥ 20%**，且收益主要来自宿主侧分派/编组而非仅 Rust 侧变化、其它已测负载无超过 **5%** 的回退、额外生成代码体积与编译/模块加载时间增量可接受时，才在 IR 中显式对对应类型启用 thunk 生成；否则继续使用当前通用路径；
- 评估同时需要容器元素读写、反射分发、宿主参数验证与 GC/返回值拷贝的占比，单次调用分配/拷贝计数（当前无安全探针），以及匹配的优化/编译 profile 与构建/包体成本证据。

## 7. 仍未覆盖的缺口

以下为最终迁移构建单次 `Rureal.Benchmark` 运行（§2.1、§4.1）后仍真实不可得或未测的项目，不代表已通过：

- **UnrealSharp 对照缺失。** 未提供等价 UnrealSharp benchmark fixture，`UnrealSharp` 行全部 `NotRun`，不能比较。
- **RustFastPath 对照不可用。** 没有等价 UE 或 UnrealSharp 对等路径；`fastpath::read_actor` 由 Rust 路由测试覆盖（默认 `Reflected`；`PreferDirect`/`DirectOnly` 为显式选项；回退记作 reflected 而非 direct hits）。本次捕获 Direct hits 0、attempts 0，未测量生成 direct binding，故不比较 generic 与 fast-path 成本。
- **每函数 thunk 对照未实现/未测量。** 本次只测当前通用生成宿主路径、Native C++、Blueprint 等；没有候选每函数 C++ thunk 路径与同条件结果，§6 的“不启用”决策基于缺少收益证据与实现成本，不是 thunk 实测对比结论。
- **属性句柄成功读写未由本次运行覆盖。** 本次为 `ARurealBenchmarkActor` 的 UFUNCTION `ProcessEvent` 基准，不含属性句柄成功访问路径。
- **无安全单次调用分配/拷贝计数。** `Allocs/call`、`Bytes/call`（TSV `allocs_per_call`、`bytes_copied_per_call`）为空白/`N/A`，不是 0。当前 ABI 下没有可安全归因于单次 `ProcessEvent` 的分配/拷贝计数器；替换 `GMalloc`、读取进程级内存差值或复用 `MarshalStats` 会不可归因或漏计宿主 `URsFunction::InvokeRust_Params`、UE 与 CLR 分配。
- **Blueprint K2 无法等价表达部分工作负载。** `i32_ref` 的 K2 ref pin 为纯输入，无等价回写；`i32_mixed` 的 ref+out+return 组合回写无法等价表达；`matrix_identity` 因 `FMatrix` 非 `BlueprintType` 不能按值传/返；`string_array_ref` 无等价 K2 原地 FString 数组反转 fixture；`batch_i32_ref_64` 无等价 64 元素 int32 批处理增量 fixture。`fstring_identity` 使用 Blueprint 事件 `BenchmarkString(const FString&)`，引用参数是近似 K2 表达，不与 native 按值 `BenchmarkString(FString)` 字节等价。这些 `N/A`/`NotRun` 不是覆盖，不能用于比较或预算门禁。
- **基准 fixture 与构建节点。** `rureal_benchmark` 已迁入受版本控制的 `Tests/Fixtures/Rust/rureal_benchmark`，由 `Build/Scripts/Test-RurealAutomation.ps1` 构建、临时投放并在 `finally` 中清理；本次数据采集时使用同内容的临时恢复版本（`rureal_benchmark-44f085960d750dbb.dll`）。数据对应 `my_module-0e206f7498bf9df0.dll` 构建；此后夹具解耦与 `param::read_object` 修复产生的当前构建 `my_module-59e0ee03387829f1.dll` 尚未重新采集真实基准。该 fixture 仍需显式 ABI 指纹导出才能在宿主加载。
- **匹配的优化/编译 profile 元数据与构建/打包成本仍缺独立证据。** `Benchmark.md` 要求单独记录 UE Build ID、编译选项、Cargo profile/features、C# 配置/JIT、DLL 修订与部署凭据；本次记录确认 `Development` 配置、UE 构建号、`UnrealEditor-Cmd.exe`、宿主/基准模块哈希与 UBT `Saved/ubt-run.log`，但本报告不证明优化级别匹配，构建/打包成本亦未测量，仍需单独取证。
- **Cold 段与运行次数限制。** Cold 为本次运行内首次函数查找/新检查槽位布局（1×1），类已加载，不是 cache flush、进程启动、JIT 或首次调用计时；整体为单次运行，不构成统计显著性或多环境验证。
- **生成结构体镜像编解码未直接基准。** 受 `ScriptType` sealed 设计限制，外部 crate 只能覆盖元组/结构体字节路径；若后续提供可在测试中稳定生成的基准 fixture，应补充生成结构体的完整槽位编解码测量。
- **进程内格式化边界。** 新格式化器不重新缩进、不重排复杂表达式、不展开宏调用；它保证 LF 换行、去除代码行尾空白、空块/花括号前导空格、过长函数签名参数换行与末尾换行，并保持字符串、原始字符串、字符字面量与注释字节不变。生成代码的可读性由 `render.rs` 自身排版与上述保守规范化共同保证，不再依赖外部 `rustfmt` 版本差异。

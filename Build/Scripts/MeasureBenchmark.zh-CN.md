# 帧复用与性能采样说明

本说明对应 README 限制章节中 `RUREAL_FRAME_REUSE` 的测量边界。缓存命中或单次耗时不能直接当作发布性能结论。

## 开关与语义

- 默认关闭。必须在进程启动前显式设置环境变量 `RUREAL_FRAME_REUSE=1`，Rust 与 UE 宿主分别读取同一开关；运行中切换不保证生效。
- 开启后允许有界布局/计划缓存与符合条件的小帧存储复用；缓存按反射绑定身份与反射世代校验，帧 ID 永不复用，旧的地址/令牌不能授权新帧或新计划。
- 关闭时仍使用旧式固定容量布局缓存，但同样受容量与世代校验约束，不会无界增长。

## 可观测入口

- Rust 侧：`Rust/crates/rureal-core/src/binding/engine/reuse.rs` 定义 `FrameReuseStats` 与 `frame_reuse_stats()`；`binding/engine.rs` 在调用路径上维护命中/复用计数，单元测试位于 `reuse_tests.rs`。
- UE 宿主侧：`Source/Rureal/Private/Binds/Bind_UReflection.cpp` 的 `Bind_UReflection::FrameReuse::Snapshot()` 提供计划/帧命中与失效统计；自动化测试位于 `Source/Rureal/Private/Runtime/RsFrameReuseTest.cpp`，包含 `Rureal.Interop.FrameReuse.Native`、`Reentry`、`Bounds`、`PlanLimits`。

## 采样建议

1. 固定目标、配置、平台/架构、Rust profile、feature、模块集合与引擎版本，并记录是否设置 `RUREAL_FRAME_REUSE=1`。
2. 对同一组场景分别采集关闭/开启两组数据；至少覆盖空帧、小帧复用、嵌套/容器帧拒绝、世代变化与重入路径。
3. 记录实际命中次数、计划数量、帧数量、耗时分布与环境信息；不要只报告单次最快值。缓存命中不证明具体业务调用变快，必须同时报告端到端调用耗时和样本量。
4. 生成物与基准输出不要提交到版本库；结论只适用于实际采集的修订、目标与用例。需要长期保存的基准结果应放入冻结证据目录并使用 `release-review.json` 索引（见 [`Docs/Interop-Alignment.zh-CN.md`](../../Docs/Interop-Alignment.zh-CN.md)）。

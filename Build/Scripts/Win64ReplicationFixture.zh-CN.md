# Win64 复制夹具说明

本文对应 README 限制章节中的自定义复制与子对象复制行为，列出当前仓库中可核对的正向/负向测试与源码入口。

## 约束来源

- 原生基类：`Source/Rureal/Public/Extensions/Replication/RsReplicationActor.h`（`ARsReplicationActor`，要求脚本类显式声明 `base = "/Script/Rureal.RsReplicationActor"` 与 `custom_replication`）。
- 可复制子对象基类：`Source/Rureal/Public/Extensions/Replication/RurealReplicatedObject.h`（`URurealReplicatedObject`，提供 `DestroyObject`、`DestroyOnRemotePeers`、`TearOffOnRemotePeers`、`GetOwningActor` 与 `ReplicationState`）。
- 脚本配置与回滚：`Source/Rureal/Private/Types/RsClass.cpp` 的 `URsClass::ConfigureCustomReplication` / `ApplyReplicationConditions` 校验直接派生、字段顺序、回调成对与 `Custom` 生命周期，并在失败或卸载时清理绑定。

## 夹具与测试入口

- Rust 回调测试：`Rust/crates/rureal/tests/replication.rs`，直接驱动生成的 `RsScriptClassDescriptor.get_custom_replication_state` 与 `custom_replication_mask`，覆盖逐实例、`SkipOwner`/`COND_Custom` 过滤、失败关闭与重复清理。
- Rust 网络场景声明：`Rust/crates/rureal/tests/replication_network.rs`，定义 `ARsReplicationFixture`（`NetworkProbe`）供集成测试与可选 replication-fixture cdylib 共用，包含 RPC、通知与逐轮次验证方法。
- 宿主自动化测试：`Source/Rureal/Private/Extensions/Replication/RsReplicationConditionsTest.cpp`、`RsReplicationLifetimeTest.cpp`、`RsReplicationRpcTest.cpp`，以及 `Source/RurealTests/Private/Extensions/Replication/RsReplicationSubobjectTest.cpp`；覆盖配置拒绝/幂等、生命周期清理、RPC 分派与子对象远端销毁/剥离。
- 可选网络夹具源码：`Source/RurealTests/Private/Extensions/Replication/RsReplicationNetworkFixture.cpp`，在 `WITH_DEV_AUTOMATION_TESTS` 下提供 `rureal.ReplicationFixture` 控制台入口，由外部网络夹具按 GUID 与场景名驱动；它不是默认自动化门禁的一部分。

## 边界

- 自定义复制条件按实例整体生效，不按连接筛选接收方；位 0–31 只跟随声明顺序中的 `#[uproperty(replicated, lifetime = "Custom")]` 字段。
- `DestroyOnRemotePeers` / `TearOffOnRemotePeers` 仅在服务器权威且子对象已登记时成功，并会移除本端登记；不得把 `true` 理解为所有远端已经确认。
- 本次文档与契约检查未启动 Unreal 或执行上述夹具；具体目标上的运行结果需按发布流程重新取证。

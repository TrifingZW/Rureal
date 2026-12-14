# Win64 三进程复制与委托夹具

适用于 UE 5.8 Win64 x64 Development Editor、PowerShell 7 x64。请在插件根目录显式运行。需要同一编辑器 BuildId 的预编译插件，包含本轮 RsReplicationActor、脚本类注册、InvokeRpc、NetCore 和 WITH_DEV_AUTOMATION_TESTS 下的复制场景入口。运行器不编译插件或 Rust，也不改项目清单。

## 场景与入口

每次运行只选择一个场景，并生成独立运行 ID。`-Scenario` 必填，未知值在参数校验阶段直接拒绝；C++ 侧也会拒绝缺失或未知的 `-RurealNetworkScenario=`，不会退回到混合场景。可重复执行，但每次使用新的运行 ID、日志目录和回执。

|场景|服务端准备|客户端断言|专属回执|
|---|---|---|---|
|`Delivery`|两个复制探针，可靠 Client 与 Multicast 各一次|所有者收到 Client 一次，非所有者零次；两端 Multicast 各一次且载荷精确|`delivery;c1/c2;m1/m2;p1/p2`|
|`Validation`|同一脚本 RPC 的 `WithValidation` 校验器只接受本轮合法值；拒绝时 UE 以 `ObjectReplicatorReceivedBunchFail` 关闭该连接|owner 1 在 step 1 合法回执后经同一连接发送一次非法值，随后不再发送有效回执，直到 UE 断开（`disconnected=1 reason=validation`）；owner 2 的干净连接完成 step 2 合法回执，服务端确认 `ReceiptCount` 2 与 owner-only/multicast 字段，且被拒绝探针的 `ReceiptCount` 保持 1|`validation;ready;invalid=sent;valid=1`、`validation;ready;invalid=none;valid=1`、`validation;survivor=1;c2=1;m2=1;p2=201` 与 `validation;rejected=1;invalid_receipts=1;survivor=1`|
|`Conditions`|两个同类实例设置不同 Custom/dynamic 掩码，按轮次切换|第一轮互斥值、第二轮交换、OwnerOnly 更新、第三轮全关后保留旧值与 RepNotify 次数|`conditions;round;f1;s1;n1;f2;s2;n2;o1;o2`|
|`Loss`|服务端将 `NetEmulation` 出向丢包设为 100%，发送可靠 RPC 后保持 1.5 秒再清零|丢包窗口内不产生回执；恢复后可靠重传恰好各到达一次|`loss;window=1;pktloss=100`、`loss;reset=1;pktloss=0` 与 `loss;c1/c2;m1/m2;pktloss=1`|
|`Disconnect`|两个客户端就绪后，服务端对第二个连接调用带原因的 `UNetConnection::Close`|被断开的客户端读到 `NMT_CloseReason` 与 `RUREAL_DISCONNECT_<run>`；存活端继续完成一次回执，服务端只剩一个连接|`disconnect;closed=1;remaining=1;reason=...`、`disconnect;disconnected=1;reason=...`|
|`ComponentSubobjects`|在脚本 Actor 上创建组件宿主，并把 `URsReplicationTestObject` 注册为组件托管的非 Actor 子对象|两个客户端分别在就绪步和更新步读到 `ProbeValue` 101/201 与 102/202|`subobject;step;sub1;sub2`|
|`DeclaredRpc`|校验 Rust 声明的 `ReceiveOwner` 为 reliable Client RPC，无返回、无 out/inout/reference|每一步都复核 `rpc=ReceiveOwner;reliable=1;input_only=1`，并验证所有者单播与两端 Multicast|`declared;rpc;reliable;input_only;c1/c2;m1/m2`|

~~~powershell
rtk proxy cargo build --manifest-path Rust/replication-fixture/Cargo.toml --target-dir Rust/replication-fixture/target --profile dev --target x86_64-pc-windows-msvc
rtk proxy pwsh -NoProfile -File Build/Scripts/Invoke-Win64ReplicationFixture.ps1 -EditorExecutable "C:/Program Files/Epic Games/UE_5.8/Engine/Binaries/Win64/UnrealEditor-Cmd.exe" -FixtureDll Rust/replication-fixture/target/x86_64-pc-windows-msvc/debug/rureal_replication_fixture.dll -Scenario Delivery
~~~

插件根目录的 `Build/Run-RurealNetworkFixture.ps1` 是同一入口的参数转发包装，`-Scenario` 同样必填。

**旧的 release 路径不能继续使用。** UE Development 对应 Cargo dev 构建、debug 输出目录和清单 profile。可自定 target-dir，但须直接提供其下 x86_64-pc-windows-msvc/debug/rureal_replication_fixture.dll。运行器检查目录、文件名及编辑器、插件和夹具的 AMD64 PE 头；PE 头不能证明 Cargo profile 或工具链来源，请勿将其他产物改名或移入该目录。

## 加载器身份

三份临时工程都叫 RurealReplicationFixture.uproject，只有目录不同。共享 UnrealEditor 的 -server 和 -game 是运行角色，不改变 FApp 的编译目标。对无代码工程，标准共享 Editor 由宿主按项目名加 Editor 解析目标名。运行器复用同目录 RurealReleaseTargetMatrix.ps1 的 Get-RurealReleaseTarget 和 RurealReleaseTargetDeployment.ps1 的文件与摘要工具，三端统一投放如下：

|项目|预期值|
|---|---|
|清单|Binaries/Rust/Win64/rureal_replication_fixture.Development.Editor.RurealLoad.json|
|schemaVersion、name、identity.module|2、rureal_replication_fixture、rureal_replication_fixture|
|targetName、targetType、configuration|RurealReplicationFixtureEditor、Editor、Development|
|platform、arch、targetTriple、profile|Win64、x86_64、x86_64-pc-windows-msvc、debug|
|libraryHash、library|sha256: 加实际 DLL 的 64 位小写十六进制摘要；rureal_replication_fixture-加摘要前 16 位再加 .dll|

先复制并核对库的完整摘要，最后写清单。ueBuildId 取自与插件匹配的 UnrealEditor.modules。使用正常的宿主清单扫描和加载路径；不使用卸载夹具例外，也不为其他配置、独立 Server 或 Client 投放候选清单。若宿主注册了不同的自定义 UBT 目标名，应按加载器的身份错误处理，不尝试改名重试。

可用 -PluginDirectory 指定另一份预编译插件根目录。默认使用本脚本所属插件。-Scenario 必填；-Port 默认 17777，需本机空闲 UDP 端口；并发调用使用不同端口。-TimeoutSeconds 默认 360，覆盖三个进程的启动、联网和退出。引擎内另外限制等待世界 120 秒、驱动 180 秒。首次构建可能需要 Cargo 注册表访问；运行时使用本机回环连接。

脚本在系统临时目录新建 RR-加本次 32 位十六进制 GUID 的目录。Server、ClientA、ClientB 各用独立项目、日志、用户目录和 DDC，投放同一 SHA-256 的 DLL 及 schema 2 Development/Editor 清单。专服使用 /Engine/Maps/Entry，脚本看到该进程的 READY 后才连接两个客户端。不要用常规项目或 PIE 代替。工程文件名、显式 -ExecCmds=rureal.ReplicationFixture、-RurealReplicationAuto、-RurealNetworkFixture=本轮GUID 与 -RurealNetworkScenario=场景名 共同限定自动模式。普通编辑器没有启动钩子，加载 DLL 只注册类。

## 运行阶段

两名玩家各拥有一个复制探针，两端都观察两个探针。配对键是本轮 GUID、场景名、复制的 ProbeId 和 step；本地对象 ID 只在同一进程内检查稳定性。step 1 是就绪回执，之后的每个 step 只验证服务端在上一步之后准备的一个动作。

服务端只有在需要的探针都收到当前 step 的回执后才进入下一步：它先确认 `ReceiptCount`、`ReceiptPayload` 与回执中的 `check=` 完全等于场景期望，再向所有者复制 `ConfirmedTicket` 并准备下一步。客户端只在所有者探针读到对应 `ConfirmedTicket` 后才执行断言；观察未完成时继续等待，超时才算失败。`Validation` 例外：被拒绝的连接在 UE 关闭后不再等待任何后续回执，只有幸存连接推进 step 2。

回执详情以 `run=<GUID> pid=<client PID> role=Client actor=<name> id=<object id> phase=<step-1> passed=1 check=<tokens> delta=...` 记录。`check=` 使用分号分隔的 `key=value`（裸标记用于场景名/阶段名），例如 `delivery;c1=1;c2=0;m1=1;m2=1;p1=101;p2=201`。服务端把每个客户端的原文写入 `REMOTE`，运行器逐字比较客户端 `RECEIPT` 与服务端 `REMOTE`，缺一不可。

`Loss` 由服务端 `SetPacketSimulationSettings` 打开 100% 出向丢包，驱动可靠 Client 与 Multicast 后等待 1.5 秒，再清零设置；客户端在丢包窗口内不产生回执，恢复后只接受一次投递。`Disconnect` 使用 `ENetCloseResult::Extended` 与 `RUREAL_DISCONNECT_<run>` 作为显式原因；被断开的客户端必须在其日志中出现 `NMT_CloseReason` 与该原因，存活端完成最后一个回执后服务端才报告剩余连接数。

## 结果与限制

result.json 中 `scenario` 是本次场景，`manifestIdentity` 是预期身份，`deployments` 是各端实际投放的路径和摘要；`peers` 中的 `loadedLibrary` 取自该进程的宿主加载日志，必须对应它自己的版本化 DLL。进程结束后再次核对 DLL 与清单摘要。独立夹具没有 UHT 语料或项目 UBT 回执，不生成替代数据，也不把发布矩阵中的历史状态计入网络结果。

以运行器成功退出且 result.json 的 status 为 Passed 为准。要求三个不同 PID、两位不同所有者、三份正确的 READY 和 PASS、正常退出，以及场景要求的全部配对回执。缺步、重步、乱序、身份变化、场景断言不符、丢包窗口未发生、断线原因缺失、超时、非零退出均失败。失败时查看 error 和各自的 Peer.log。脚本只清理本次创建的进程，保留临时工程和证据，归档后可自行删除该次 RR 目录。

这是同机 Development Editor 的专服与两个游戏客户端，非独立 Server/Client 构建、Shipping、跨机器或真实互联网丢包测试。回执用于受控测试，GUID 不是身份认证。一个场景的运行不会生成其他场景的证据；需要多项证据时分别运行对应场景并保留各自的 result.json。

## 源码级回归

以下自动化测试只核对本进程内的描述符、注册与分派路径，不替代上面的三进程联网证据，也不在本轮运行：

- `Rureal.Runtime.Replication.InstanceConditions`：只有直接继承 `/Script/Rureal.RsReplicationActor` 的类可声明 Custom 掩码；回调用带序列号的对象 ID 按实例查询，两个实例独立开合；借用或查询失败返回零；更深派生类、重复字段、超过 32 个字段和缺失生命周期回调在配置期拒绝；未声明钩子的 Custom 字段在链接时退出复制布局并清除 RepNotify；`PreReplication` 只刷新已存在的跟踪器。
- `Rureal.Replication.RpcDeclaration`：三个方向的脚本 RPC 各自只保留一个网络目标、`FUNC_Native`、按声明设置 Reliable/WithValidation，且没有返回槽、不降级为 `FUNC_Event`；带返回值或 Out/InOut/Reference 输入的描述符在注册期被拒绝。`InvokeRpc` 的本地校验失败不进入实现，并让 `RPC_GetLastFailedReason` 记录函数相关的拒绝原因；宿主改为保留静态诊断缓冲，因为 UE 只保存指针。测试核对原因内容，而非仅核对非空。
- `Rureal.Replication.LifetimeConditions`：`None`/`InitialOnly`/`OwnerOnly`/`SkipOwner`/`SimulatedOnly`/`AutonomousOnly`/`SimulatedOrPhysics`/`InitialOrOwner`/`ReplayOrOwner`/`ReplayOnly`/`SimulatedOnlyNoReplay`/`SimulatedOrPhysicsNoReplay`/`SkipReplay`/`Dynamic`/`Never` 的条件映射与生命周期列表；同类两个实例保持不同的动态条件；未知条件在注册期失败。
- `Rureal.Replication.SubobjectLifecycle`：直接挂在 Actor、挂在组件以及更深嵌套 Outer 的非 Actor 子对象都能解析所属 Actor/World；登记后的 tear-off 与远端销毁分别移除 Actor/组件登记；`DestroyObject` 先注销再标记垃圾；未登记或没有 NetDriver 时明确失败。`Rureal.Replication.SubobjectProperties` 为非 Actor 脚本 UObject 构建真实 `FRepLayout`，并在一对实例间完成复制属性往返。
- Rust `replication.rs`/`replication_network.rs`：生成的 `T::rpc_<method>(&UObj<T>, ...) -> bool` 只接受输入且无返回值，目标为空或宿主缺失时返回 `false` 且不进入本地接收体；RPC 描述符保留 native 接收入口但不变成事件，`rpc_*` 包装器不再次反射；custom replication 描述符携带实例回调与成对生命周期回调，成功查询只读取实例而不回写属性。

仍须真实联网或 NetDriver 才能给出的证据：双端 `Server`/`Client`/`NetMulticast` 的接收方、次数、值与拒绝原因，custom condition 回调在客户端的最终布局结果，以及 `SubobjectNotify`/断线原因的实际传输路径。本节的本地断言不能替代这些结果。

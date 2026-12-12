# Win64 三进程复制与委托夹具

适用于 UE 5.8 Win64 x64 Development Editor、PowerShell 7 x64。请在插件根目录显式运行。需要同一编辑器 BuildId 的预编译插件，包含本轮 RsReplicationActor、脚本类注册、InvokeRpc、NetCore 和 WITH_DEV_AUTOMATION_TESTS 下的六阶段委托端点。运行器不编译插件或 Rust，也不改项目清单。

## 投放与入口

Rust/replication-fixture 是独立 workspace，lib.rs 通过 Rust 模块路径直接使用 Rust/crates/rureal/tests/replication_network.rs。仅 DLL 入口和模块声明独立；探针没有第二份实现。不要把这个 crate 加入游戏工作区或默认的投放清单。

~~~powershell
rtk proxy cargo build --manifest-path Rust/replication-fixture/Cargo.toml --target-dir Rust/replication-fixture/target --profile dev --target x86_64-pc-windows-msvc
rtk proxy pwsh -NoProfile -File Build/Scripts/Invoke-Win64ReplicationFixture.ps1 -EditorExecutable "C:/Program Files/Epic Games/UE_5.8/Engine/Binaries/Win64/UnrealEditor-Cmd.exe" -FixtureDll Rust/replication-fixture/target/x86_64-pc-windows-msvc/debug/rureal_replication_fixture.dll
~~~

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

可用 -PluginDirectory 指定另一份预编译插件根目录。默认使用本脚本所属插件。-Port 默认 17777，需本机空闲 UDP 端口；并发调用使用不同端口。-TimeoutSeconds 默认 360，覆盖三个进程的启动、联网和退出。引擎内另外限制等待世界 120 秒、驱动 180 秒。首次构建可能需要 Cargo 注册表访问；运行时使用本机回环连接。

脚本在系统临时目录新建 RR-加本次 32 位十六进制 GUID 的目录。Server、ClientA、ClientB 各用独立项目、日志、用户目录和 DDC，投放同一 SHA-256 的 DLL 及 schema 2 Development/Editor 清单。专服使用 /Engine/Maps/Entry，脚本看到该进程的 READY 后才连接两个客户端。不要用常规项目或 PIE 代替。工程文件名、显式 -ExecCmds=rureal.ReplicationFixture、-RurealReplicationAuto 和 -RurealNetworkFixture=本轮GUID 共同限定自动模式。普通编辑器没有启动钩子，加载 DLL 只注册类。

## 网络阶段

两名玩家各拥有一个复制 Actor，两端都观察两个 Actor。配对键是本轮 GUID、复制的 ProbeId（1 或 2）和 ticket；本地对象 ID 只在同一进程内检查稳定性。每个客户端只在自己拥有的 Actor 上调用 Advance，服务端为两个 Actor 分别保留端点。委托及监听对象不跨进程复制。

|票号|阶段|推进条件|委托操作|
|---|---|---|---|
|1|0|第一轮互斥 Custom 值、OwnerOnly 和通知次数|绑定、重复绑定、非法签名拒绝|
|2|1|第一轮可靠 Client 和 Multicast 收件|仅服务端删 A 并替换单播|
|3|2|第二轮交换 Custom 条件|客户端删 B 并替换单播|
|4|3|第二轮 RPC 收件|临时目标失效与恢复|
|5|4|第三轮全关，旧值和通知次数不变|清空、重复清空|
|6|5|第三轮 RPC 收件|重绑及所有者失效|

客户端把 Advance 原文随有校验的 Reliable Server RPC 发回。服务端收齐两个 Actor 的当前票才执行本端阶段，记录 REMOTE 并向各自所有者复制 ConfirmedTicket。自动模式下客户端还须收到第六次确认并复核最终快照才报告成功。脚本读取两个已退出客户端的日志后才在专服临时项目写本轮 .release 文件，让专服释放 Actor 并退出。文件不推进网络阶段。仅手动诊断时，可在带同一有效 GUID 的三个已连接进程中执行控制台命令；无自动开关时不等待退出文件、不自动退出，不算汇总证据。

## 结果与限制

result.json 中 manifestIdentity 是预期身份，deployments 是各端实际投放的路径和摘要；peers 中的 loadedLibrary 取自该进程的宿主加载日志，必须对应它自己的版本化 DLL。进程结束后再次核对 DLL 与清单摘要。独立夹具没有 UHT 语料或项目 UBT 回执，不生成替代数据，也不把发布矩阵中的历史状态计入网络结果。

以运行器成功退出且 result.json 的 status 为 Passed 为准。要求三个不同 PID、两位不同所有者、三份正确的 READY 和 PASS、正常退出，以及 12 组配对。每组保留 server、client、received，后两份须逐字一致。缺票、重票、乱序、身份变化、委托增量错误、超时、非零退出均失败。失败时查看 error 和各自的 Peer.log。脚本只清理本次创建的进程，保留临时工程和证据，归档后可自行删除该次 RR 目录。

这是同机 Development Editor 的专服与两个游戏客户端，非独立 Server/Client 构建、Shipping、跨机器或丢包测试。回执用于受控测试，GUID 不是身份认证。该场景验证复制对象上的本地委托生命周期，不传输委托指针，也不单独证明 Rust 父子类方法分派。

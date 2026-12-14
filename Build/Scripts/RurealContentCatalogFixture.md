# Gameplay Tags / Collision catalog 独立夹具（M5-04）

[入口](Invoke-RurealContentCatalogFixture.ps1)只依赖插件源码和 UE、Rust 工具链，不读取外部 Template、项目 Rust DLL、旧快照或已有归档。**本文描述待运行的源码，不是验收记录。** 生产 [`xtask content`](../../Rust/xtask/GAMEPLAY_TAGS.md) 和普通插件加载不启动本脚本。

## 运行条件

- Windows x64、PowerShell 7.4+、UE 5.8 的 `Engine` 目录（`-EngineRoot` 也接受其上一级安装根目录）、Win64 C++/SDK、Rust 2024 edition 工具链及 `rtk proxy`。需要能构建插件的完整源码树（包括隐藏 `.cargo` 目录、UHT 工程、ABI `.inl`、Cargo 工作区和锁文件），不是预编译插件包。首次运行 Cargo/UBT 可能下载依赖或更新机器缓存。
- 指定**不存在**的短绝对本地输出目录，放在工程、插件和引擎外，不使用空格、重解析点或 shell 特殊字符。每次换新目录，留足 4 份 stage/archive 空间。只从可信源码启动，不要并行运行会争用同一引擎 UBT/UAT 的任务。
- 脚本用插件 `xtask new --game RsCatalog` 生成一次性宿主，只将 `.uproject`、`Source`、`Config` 放入新工程，样例 `Rust` 工作区留在 `scaffold`，不触发项目脚本的 post-build stage。仅改副本配置，既不清理也不覆盖原工程的 `Config`、`Intermediate` 或 `Saved`。整个输出目录保留，包括失败现场。初始路径错误可能无法写报告。

以下是**将来**在插件根目录运行的示例，路径仅为示例：

```powershell
# 主机回归、Editor 真导出、冲突、消费端编译；不声明任何 Cook 结果。
& .\Build\Scripts\Invoke-RurealContentCatalogFixture.ps1 `
    -EngineRoot 'D:\UE_5.8\Engine' -OutputDirectory 'D:\E\cat01'

# 在同一次采集内，为每个正向阶段另做 BuildCookRun 和 Game 查询。
& .\Build\Scripts\Invoke-RurealContentCatalogFixture.ps1 `
    -EngineRoot 'D:\UE_5.8\Engine' -OutputDirectory 'D:\E\cat02' `
    -Cook -Configuration Development
```

可换新目录指定 `-Configuration Shipping`，Editor 始终使用 Development。`-StartupTimeoutSeconds`（默认 600）限制每个 Editor/Game；`-BuildTimeoutSeconds`（默认 3600）限制每个外部构建/工具调用。启动器仅停止自己拉起的进程树。`rtk proxy` 透传 Cargo、rustc、批处理和消费端的原始输出，避免压缩后的日志丢失判据；UE 进程直接用 `ProcessStartInfo` 启动，以便跟踪真实 PID、保留 UE 原生命令行引号并控制超时。

## 数据与判据

新工程中每个键 `K` 表示一个 `Rureal.Catalog.K`、一对 `RurealCatalogKObject` / `RurealCatalogKTrace` 和一个 `RurealCatalogKProfile`。Profile 使用该对象类型，按该 Trace 配置 `Overlap`。生成配置见 [Cases](RurealContentCatalogCases.ps1)。槽位来自 `DefaultEngine.ini` 的 `ECC_GameTraceChannelN`，查询枚举值由引擎解析，不用 `N` 推算；`DefaultGameplayTags.ini` 开启配置导入。

| 阶段 | 应存在 | 要求查询未命中 | 目的 |
| --- | --- | --- | --- |
| `baseline` | Keep、Old | — | 非空基线，包含隐式父 Tag |
| `add` | Keep、Old、Added | — | 纯新增，不借删除掩盖旧项丢失 |
| `rename` | Keep、New、Added | Old | New 复用 Old 的两条通道槽，退休按名称判断 |
| `delete` | Keep、Added | Old、New | 删除改名项，保留新增项，重新解析其查询索引 |

1. `host-tests.log` 必须记录 `content`、`content_catalogs`、`content_catalog_compile` 三套非空 Cargo 测试通过。主机测试中的手工 TSV 不替代真实导出。
2. 每阶段换新 Editor 进程和用户目录。`Rureal.ContentSnapshotCatalogExport -RurealCatalogCapture=<新 32 位非零十六进制 ID>` 使用生产导出器，写入该用户目录下的 `Intermediate/Rureal/Content/Catalog/<id>/`，不依赖工程默认快照。启动 Editor 前脚本删除同名 capture 目录以及该用户目录内的默认 `GameplayTags.tsv` / `Collision.tsv`，非冲突阶段还要求两个文件由本次进程新建（创建时间不早于启动时间），并确认显式 capture 没有意外生成默认快照。只接受恰好一次测试开始、对应 `Result={Success}` 和单测试队列结束。第二次导出须保持内容和设置到 2000 年的时间戳。脚本检查命名空间内精确行集、父 Tag、配置和两种映射，并把快照复制到阶段目录。
3. 基线从空输出开始，以后每阶段先复制上一个成功阶段的真实模块。对 `gameplay-tags`、`collision` 及联合命令 `catalogs` 分别执行两次 `cargo xtask content`，要求 `generated` → `unchanged`，比对 SHA-256 和哨兵时间戳。联合文件 `catalogs.rs` 是两类 Rust 表面的单文件提交点；输入目录必须在生成期间冻结。单类文件不提供跨文件事务。
4. 用 `rustc --edition=2024` 编译并运行[独立消费端](../../Rust/xtask/tests/content_catalog_consumer.rs)。它 `include!` 当前和前置模块，以类型化常量生成 `plan.txt`，使用最后仍存在的 **add/Old**、**rename/New** 模块取得退役名称。脚本从真实 TSV 独立构造同一清单并逐项比对。负编译要求当期确实缺少已退役或尚未出现的 Tag、Object、Trace 和 Profile 四个常量，不能用任意编译失败代替。
5. 三个负例 `conflict-tag`、`conflict-channel`、`conflict-profile` 分别从 `delete` 配置加入 `Clash-Id` 与 `Clash_Id`。两个不同的 UE 名称应映射到同一个 Rust 常量。将上次合格快照复制到隔离目录，并附加 `-RurealCatalogConflict=tag|channel|profile`；生产导出必须失败并保留旧字节和时间戳。只把同一生产采集器的冲突原文放在 `Rejected/`，复制到负例目录作为 **无效输入**，不能当作成功快照。脚本确认两条真实冲突记录存在；单类及联合生成均须明确诊断预期常量且不触碰预置的合格模块。两种 Collision 负例同时新增合法 Tag `Uncommitted`，即便第一份输入可以生成变更也不能提前发布。负例不打包。

## Cook 后查询和回执

`-Cook` 在每次正向导出、编译成功且尚未改下一阶段配置时，用该工程执行 `BuildCookRun -platform=Win64 -build -cook -map=/Engine/Maps/Entry -stage -pak -archive`。要求零退出码、独立 archive 中的内部 Game 可执行文件以及非空 `.pak`，记录 `.pak/.utoc/.ucas` 摘要。接着用新用户目录和新的小写非零 32 位十六进制运行 ID 启动内部 Game：

```text
-RurealContentCatalogProbe=<run> -RurealCatalogPlan=<plan.txt 的完整单行内容>
```

[探针](../../Source/Rureal/Private/Runtime/RsContentCatalogProbe.cpp)通过私有 `UGameInstanceSubsystem` 在 Cooked Game 显式请求时创建，不在 Editor、PIE、Commandlet、Server 或无参数的 Game 查询，不需要额外启动钩子。它只接受固定阶段及完整行序（Keep、Old、Added、New，按阶段截取），不接受调用者指定的文件路径。实时查询 Tag 注册及父级匹配、通道名称与槽位、Object/Trace 查询空间及反向映射、Profile 的实际对象类型和自定义响应。计划中的名称直接用于实时查询；替换成未注册名称会分别落入 `41`–`43`，而名称是否等于固定夹具由脚本的独立计划比对负责。退役项按前置生成标识查询；只要相应 API 仍返回有效值就失败，包括被这些 API 解析到的别名。未命中不证明根本没有重定向记录或归档中没有旧文件。

回执只认本次 `game-user/Saved/Rureal/ContentCatalogProbe/<run>.txt` 的完整 UTF-8 无 BOM 单行（含末尾 LF），同时保存 `receipt.txt`。不接受其他阶段、配置、计划、旧运行 ID、缺失或仅日志中的 PASS：

```text
PASS: catalog-v1 <run> <Development|Shipping> <完整 plan>
FAIL: catalog-v1 <run> <代码> row=<一基行号；计划级错误为 0>
```

`rename` 的正向 PASS 后，还要在**同一归档**用独立用户目录和新运行 ID 运行五个失败码负控。每个负控都从该阶段的真实计划派生，只接受对应目录内本次运行写出的精确 `FAIL`，记录 `cases.rename.controls.<code>.probe=RejectedAsExpected`；其他错误或意外 PASS 均不能通过，不替代四份正向回执。

| 负控 | 修改 | 期望回执 |
| --- | --- | --- |
| `40` | 截断计划（只保留 stage 与 Keep 行） | `FAIL: catalog-v1 <run> 40 row=0` |
| `41` | Keep Tag 改成未注册名称 | `FAIL: catalog-v1 <run> 41 row=1` |
| `42` | Keep Object 通道改成未注册名称 | `FAIL: catalog-v1 <run> 42 row=1` |
| `43` | Keep Profile 改成未注册名称 | `FAIL: catalog-v1 <run> 43 row=1` |
| `44` | 把 `rename` 改成 `delete` 并把仍存在的 New 标为已退役 | `FAIL: catalog-v1 <run> 44 row=4` |

`44` 同时保留为 `rename/retirement-control/receipt.txt` 与 `cases.rename.control`，兼容既有说明；`40`–`43` 分别在 `rename/failure-<code>/`。`40` 验证计划/阶段/行数解析，`41`–`43` 分别验证 Tag/父级、通道/查询映射和 Profile 解析分支，不把任意编译或进程失败当作负控通过。

`40` 计划非法或不完整；`41` Tag/父级；`42` 通道、查询索引或方向；`43` 配置解析、对象类型或响应；`44` 退役名称仍可用。无效运行 ID、无法落盘或未进入探针可能没有回执，同样失败。Game 成功由精确回执裁决，不能凭进程退出码、路径或包内文件推断。此链是**主机 Rust 消费端 → 查询清单 → Cooked Game 原生 UE 注册表**，不声称在 Game 内加载了 Rust DLL，也不替代 Map/String Table 的 `RUREAL_CONTENT_PROBE_CAPTURE` 或 M5-05 发布矩阵。

保留 `catalog-evidence.json` 和 `catalog-evidence.json.sha256`，连同各阶段配置、快照、生成模块、日志及回执。全链验收需 `status=Passed`、`cookRequested=true`、四个正向 `cook/probe=Passed`、上述 `40`–`44` 五个失败码负控均 `RejectedAsExpected` 和三个冲突负例 `status=Passed`；未指定 `-Cook` 时只代表非打包步骤，`cook/probe=NotRun`。摘要用于核对字节，不是签名、归档认证或跨平台证明。

# Rureal 共享 ABI 与帧契约

本文件描述宿主与脚本模块之间稳定可核验的跨 DLL 约定。它只记录已实现的
语义；新增不兼容形状必须引入新的版本化键，不能静默改变现有键。

## 版本与能力

| 版本线 | 当前值 | 用途 |
|---|---|---|
| `host-abi` | `6` | 宿主表、动态库握手与必需绑定 |
| `class-abi` | `24` | 脚本类描述符 |
| `type-abi` | `9` | 枚举、结构体、接口及委托描述符 |
| `reflection-schema` | `2` | 已有 UHT JSON 格式（`schemaVersion`） |
| `reflection-ir` | `1` | 当前快照必须携带的生成器兼容标记（`irVersion`） |

投放清单的 `schemaVersion`、单项绑定键版本及宿主 capability 位不是上述版本线。
动态库握手、类描述符、类型描述符都要求当前版本；类描述符还要求完整大小。
旧 DLL 应用同版插件源码重新构建和投放。schema v1 或缺少当前 IR 标记的 v2
快照必须由当前 UHT 导出器重新生成，不保留生产兼容入口，也不允许手改标记。
完整清理顺序见[迁移说明](../README.zh-CN.md#abi-与反射快照升级)。

- `host-abi` 6 移除了必需绑定 `GetArrayRawData`，与 ABI 5 双向不兼容。宿主检查 DLL 导出的 `rureal_abi_version`，版本不匹配时不查找或调用 `rureal_entry`；Rust 模块入口先核对宿主表开头固定长度的 `AbiVersion` 与 `Size`，再读取函数指针。旧 DLL 必须重建并重新投放。
- 共享绑定键只在握手成功后解析，不用于协商或回退 FText 载荷版本。必需查找缺失时入口失败，可选能力只关闭对应功能。
- capability 位定义由 `capabilities.inl` 单一声明：C++ 生成 `Capabilities`
  常量与控制台标签，Rust `build.rs` 生成 `CAPABILITY_*` 常量。
- 脚本描述符使用独立的 `SCRIPT_ABI_VERSION`，与宿主表、UHT 快照和
  `RUREAL_*` 版本化绑定键互不共用版本号。
- 目录、清单和内容快照按构建身份隔离；加载失败时报告缺失项并跳过，
  不回退到其它配置的目录。
- `keyed_bindings_rsscript.inl` 派生六个无条件必需的脚本登记项；首个缺失项即终止入口预检。`keyed_binding_policy.inl` 派生独立的启动必需组与惰性反射组：启动组缺必需项则入口失败，反射组缺必需项只关闭反射。反射组内的可选项（如事件/RPC、方向查询及精确读取）独立查找，缺失时记录告警并保留为 `None`。两个旧的不带状态的整数读取键仍仅参加反射预检；检查读取不回退到这些键。
- `RegisterScriptClassV2` 只在模块含动态装配描述符时必需；缺失则在提交登记前失败。`RegisterScriptExtensionsV2` 缺失只跳过模块扩展登记。两者均不回退到 v1。
- 版本化绑定以 `keyed_bindings_*.inl`、`reflection_bindings_*.inl` 或
  `forward_frame_abi.inl` 中的对应声明为准，同一 binder 的同一逻辑入口不应
  并行声明两次。C++ 注册及 Rust 查找使用共享声明，不回退到旧的裸函数名。
  - 版本键不能替代对签名、大小、所有权与运行时行为的核验。早期反射清单保留已发布的键和参数字节数；
  `RUREAL_PUBLISHED_BINDING` 与新键共用类型表和解析器，并在 C++ 与 Rust 两侧核对参数字节数。
  注册表对这些已发布键和 canonical c64 键都拒绝未受检登记、歧义、大小写或参数宽度不匹配，也不回退到裸名。
  早期键未编码完整签名；任何不兼容类型变化都必须使用新键，不能复用旧键。
- 五个顶层脚本描述符（类、委托、接口、枚举、结构体）的固定头部和正文由
  [`script_descriptors.inl`](../Rust/crates/rureal-sys/script_descriptors.inl) 单一声明：
  C++ [`RsInterop.h`](../Source/Rureal/Public/Interop/RsInterop.h) 展开结构体、精确 ABI 家族及
  64 位大小、对齐和逐字段偏移断言；Rust `build.rs` 生成同名结构体与布局断言。
  固定前缀均为 `AbiVersion`（偏移 0）与 `Size`（偏移 4）；宿主注册只复制这 8 字节，
  只在当前描述符的 `class-abi` 24 或 `type-abi` 9 与完整尺寸同时精确匹配后才读取正文。
  元数据、参数、函数、属性、组件、枚举值、结构体字段、类型描述、路径段、
  访问路径、调用上下文、类型擦除值、属性值节点、扩展记录与模块信息载荷也由同一
  清单的 `RUREAL_SCRIPT_PAYLOAD` 段落派生：C++ 与 Rust 展开同一组固定尺寸
  （16、24、32、40、48、56、64、72、144 字节；除路径段按 4 字节对齐外均为 8 字节
  对齐）及逐字段偏移断言，载荷本身没有 `AbiVersion` / `Size` 头部，由所属描述符或
  调用边界在读取前完成 ABI、尺寸与可空性校验。该迁移不改变 `class-abi` 24、
  `type-abi` 9、任何线格式或绑定键。
  表计数与表指针成对校验：负计数，或正计数配空表时，登记在读取嵌套数据前拒绝；
  计数为零时不读取表，允许非空的空表指针。元数据表遵循同一规则；访问路径也要求
  段计数为正时提供段表。生成端始终发出 null/0 的无表组合。表内字符串、类型树和
  元数据条目只在登记或调用期间借用，宿主同步复制所需内容后不保留、不释放。
- 类登记还要求 `CreateInstance` 与 `DestroyInstance` 同时为空或同时非空；函数的
  `Invoke` 对类函数不可为空，`Validate` 必须恰好在声明 `WithValidation` 时非空。
  参数、函数、属性、组件、枚举值、结构体字段和接口函数的元数据计数同样在登记时
  按上述规则核对，不能以声明长度替代对实际内存、对齐和寿命的保证。
- 四个脚本回调类型（`ScriptInvokeFn`、`ScriptValidateFn`、
  `ScriptCustomReplicationFn`、`ScriptInstanceFn`）由
  [`script_callbacks.inl`](../Rust/crates/rureal-sys/script_callbacks.inl) 单一声明：
  C++ 展开原生别名，Rust `build.rs` 生成同名别名与 `SCRIPT_CALLBACK_CONTRACTS`，
  描述符中的 `fn_<RustAlias>` 键在构建期核对。
  [`script_pointer_contracts.inl`](../Rust/crates/rureal-sys/script_pointer_contracts.inl)
  为每个指针字段声明可空性、借用期、所有权、释放责任，以及配对字段的 Rust/原生字段名；
  构建期要求指针字段与契约一一对应，并核对计数配对为标量、存在性配对为指针。
  Rust 生成 `SCRIPT_POINTER_CONTRACTS` 与字段文档；C++ 由同一批行生成编译期
  指针类型/计数类型断言和运行期校验表。类、枚举、结构体、接口与委托登记在读取
  嵌套表或字符串前执行这些校验：`NonNull` 拒绝空指针，`CountPaired` 拒绝负计数
  或正计数配空表（零计数允许非空表指针且不读取），`Paired` 要求两个回调同时为空
  或同时非空。访问路径在解析和绑定入口校验 `property`/`segments`；扩展与模块信息
  在 `RegisterScriptExtensions` 校验 `owner_path`/`data`/`module_name`。
  `Nullable`、借用期、所有权与 `HostMustNotFree` 仍为描述性契约；
  非空检查不证明指针可读、长度正确、对齐正确或寿命足够。该扩展只增加校验，
  不改变 `class-abi` 24、`type-abi` 9、ABI 6、结构体布局或任何线格式，也不需要
  运行时契约指纹。

### ABI 6 宿主表入口

- [`host_abi.inl`](../Rust/crates/rureal-sys/host_abi.inl) 是版本、固定头部、表字段、三个回调签名及必需/可选状态的唯一声明。C++ [`RsHostAbi.h`](../Source/Rureal/Public/Interop/RsHostAbi.h) 展开实际声明；Cargo 生成 `RsHostHeader`、`RsHostTable` 与 Rust 回调类型。两端编译时核对字段偏移、表大小和对齐：固定头部为 8 字节，完整表为 `8 + 5P` 字节、`P` 字节对齐（`P` 为指针宽度）。`GetBoundFunction` 历史 C++ 返回类型为 `void*`，Rust 为 `*const c_void`；两端都把它当作不可写、不可释放的借用地址。
- C++ 加载器先校验自己构造的表；DLL 版本不符时仍在查找入口前拒绝。Rust 入口对 null 返回 `InvalidArgument`，对版本或尺寸不符（包括过长）返回 `AbiMismatch`；只有在前缀完全匹配且地址按表对齐时才复制正文。完整表缺 `GetBoundFunction` 时返回 `EntryFailed`，可用 `ReportError` 报告；`Log`、`ReportError` 与两个元数据指针均可为空。此后仍按已有策略预检必需绑定。
- 表地址只借用到 `rureal_entry` 返回，当前 Rust 入口同步复制 `EngineVersion` 和 `ProjectDir`，不保留宿主字符串指针。原生宿主仍为旧 ABI 6 模块保留原有缓冲区生命周期。回调地址和查找结果必须在模块可能调用它们期间有效；传给回调的非空文本是仅限调用期借用的 NUL 结尾 UTF-8，回调不保留。查找失败返回 null。
- 入口是 Rust `unsafe extern "C"` 边界，符号与机器调用 ABI 不变。检查不探测映射内存：调用方必须提供可读前缀，且匹配的对齐表必须完整有效；不能运行时证明任意非空指针的来源、可读性、NUL 终止或实际函数签名。此清单不生成 DLL 导出、结果码、脚本描述符或绑定注册表，也不引入运行时签名指纹。

## 数值与文本

- 定宽标量按声明宽度读写：`i8/u8` 1 字节，`i16/u16` 2 字节，
  `i32/u32/f32` 4 字节，`i64/u64/f64` 8 字节，`bool` 只接受原生
  1 字节布尔；位域 bool 使用独立槽种类并经 `FBoolProperty`
  访问器读写，只修改目标位。
- 脚本枚举使用有符号 32 位反射存储；合法判别值限制在
  `[MIN_int32, MAX_int32]`，未知数值不被窄化或替换为默认变体。
  引擎枚举保留实际底层宽度与未知值。
- `#[uclass]` 属性和 `#[ustruct]` 字段的标量 `i64/u64` 不支持显式
  `#[uproperty(default = ...)]`（包括 `0`）；省略 `default` 时仍按零初始化。
  类和结构体描述符的数值默认值都是 `double`，没有默认值存在标记，也没有精确
  整数通道。宿主登记时拒绝这两类标量的非零数值（包括非有限值）或非空指针的
  字符串默认值。正零且字符串指针为 null 与省略的表示相同，仍然接受；宿主也将
  `-0.0` 视为零。此限制不影响运行时读写宽整数，也不改变 ABI 布局。
- 字符串、名称、UTF-8 字符串、软引用与字段路径沿 UTF-8 通道传输，
  长度按字节计，调用期间由宿主同步拷贝，不保留 Rust 侧指针。
- `FText` 自宿主 ABI 5 起一律使用 RFT2 帧，ABI 6 不改变该协议；空文本和普通文本也不例外。
  前缀是 `US` + `RFT2` + `US`（`US` 为 U+001F），随后依次为命名空间、键、源字符串和显示文本。
  每个字段由恰好 8 个小写 ASCII 十六进制数字表示的 UTF-8 字节数紧接字段正文，空字段长度为 `00000000`，正文不转义。帧不允许尾部附加数据或嵌入 NUL，最多 `INT32_MAX - 1` 字节，不含 C 通道的末尾 NUL。
  现有 FText 属性、参数、Optional、容器元素与返回值共用该编码；不接受 RFT1 或无帧输入。
  宿主拒绝畸形帧；带状态的写入返回失败，旧有无返回状态的直接参数写入保留原槽。Rust 无错误返回的读取接口仍使用空 `FText` 作为失败默认值。
  写回 UE 时有身份的文本按命名空间、键和源字符串重建，显示由 UE 的本地化系统决定；无身份时用显示字段构建普通文本。帧不是任意 `FText` 历史的序列化格式。
浮点 Map 键、嵌套容器帧、调用帧中的 Optional、Weak/Lazy 槽仍按稳定
  原因码拒绝，不静默降级。

## 结构体

- 只有已证 `#[repr(C)]` 固定大小值类型允许逐字节镜像；宿主校验完整反射
  路径、总大小、对齐和逐字段偏移。隐藏字段、位域、引用与非平凡析构
  结构体不进入镜像白名单。
- 非镜像结构体只能经显式手写 codec 或原生持有路径使用，不以同大小
  字节复制冒充布局证明。

## 帧与所有权

- 宿主按实际 `FProperty` 链构造调用计划，记录参数顺序、偏移、大小、
  对齐、方向、返回槽、`ArrayDim` 与 `bool` 语义；固定数组槽拒绝。
  生成布局通过 `GetParamFlags` 核对每个参数的实际 Out/Reference/Const
  方向；缺少该查询时，声明了方向预期的布局拒绝创建。不声明方向预期的
  底层布局和零参布局不依赖该查询。
- 调用帧由宿主分配、初始化并持有析构描述；Rust 只在游戏线程按不复用
  的 ID 使用和释放。空闲帧立即回收，在途帧等调用或委托分派退出后析构。
- 新版 Rust 分配持有式帧前要求 `OwnedCallFrameLiveV1`。宿主版本相同但缺少此键时，拒绝创建帧，不回退。向旧指针入口传递帧地址前须确认反射代际仍匹配，且存活查询恰好返回 `1`；零参数帧也执行查询。查询不延长借用寿命，分派期间仍由宿主固定帧。
- 普通原生调用走 `InvokeFunction`/`InvokeStaticFunction`；Blueprint 或
  原生事件走 `InvokeEvent` → `ProcessEvent`；原生 RPC 走 `InvokeRpc` →
  `ProcessEvent` 的 callspace 逻辑，远端发送与本地执行遵循引擎规则。
  事件与 RPC 均不接受返回槽；被完全吸收的 RPC 报告失败，带返回值或
  出参的非原生 RPC 由生成期隔离。
- 对象引用以索引加 serial 表达；强、弱、懒、接口和类槽按实际
  `FProperty` 种类校验后转换。字符串与容器写入前由宿主同步复制。
  `FInterfaceProperty` 槽按 `FScriptInterface` 读写，并在写入时校验目标对象实现
  声明的接口；生成调用在写入带完整路径的普通对象/类参数前调用可选
  `ValidateFrameObject`，核验反射路径、`IsA`/子类关系与 `CPF_NonNullable`；
  接口写入由 `WriteFrameInterface` 完成路径与实现校验。缺少检查绑定时，
  对应的检查读写失败，不重试未检查的读写。

### 整属性替换

- `ReplacePathValue` 使用独立的 `v1` 键，不提高 `host-abi`。匹配 ABI 但缺少此键时，受检写入失败，不回退到清空后逐项插入；宿主与脚本应一并更新并重新投放。旧脚本仍可能使用原增量路径。
- 调用方借出非空路径与连续的 `FRsPropertyValueNode` 数组，节点及其引用的 NUL 结尾 UTF-8 文本仅需在本次调用期间有效。64 位节点为 56 字节、8 字节对齐。根为第 1 层，最大深度 32；`ChildCount` 为直接子节点数，`SubtreeSize` 包含本节点。节点按先序排列；仅直接结构体字段带反射名，Map 按键、值交替，Optional 以零或一个子节点区分 `None` 和 `Some`。数字复用 `FRsScriptValue` 的精确位与浮点通道。
- 宿主只在游戏线程、非 GC 阶段按真实 `FProperty` 解码进暂存值。拒绝固定数组、类型不符、越界子树、重复字段及按 UE 判等重复的键或元素。目标是已有结构体时保留未提供的字段；新容器元素从 UE 初始化状态构造。完整解码成功才提交目标属性，不回滚其它已提交属性或脚本副作用。显式增量操作不提供整值原子性。

### 已发布反射绑定的指针契约

| 绑定 | 所有权、有效期与可空性 |
|---|---|
| `InvokeEvent` / `InvokeRpc` | `Context`、`Function` 是非空、存活的引擎借用。`Params` 必须非空、已初始化并符合调用计划的大小与对齐，即使没有参数。`ReturnAddress` 必须为空。这些地址不转移所有权。 |
| `GetParamFlags` / `GetReturnOffset` | `Function` 是引擎借用；空函数分别返回 `0` / `-1`。`GetParamFlags` 的 `ParamName` 是仅在调用期间借用的 NUL 结尾 UTF-8；空指针返回 `0`。 |
| `ValidateFrameObject` / `ReadFrameBool` / `WriteFrameBool` / `ReadFrameInterface` / `WriteFrameInterface` | `Params` 是非空的宿主所有帧地址，必须与仍存活的帧 ID 匹配；不能由调用方释放。读取输出指针必须指向非空、对齐且可写的调用方存储，仅在成功时写入。`ExpectedPath` 必须是非空指针且内容非空的 NUL 结尾 UTF-8，仅借用到调用返回。接口的对象 ID `0` 表示空接口；对象/类校验是否允许 ID `0` 由槽的可空约束决定。 |
| `GetPathElementBitsChecked` / `GetStructFieldBitsChecked` | 路径描述符及其引用的字符串和段数组，或属性名与字段名，均由调用方持有，仅在本次调用中借用。路径及根属性名、结构字段名称均不可为空指针；可选路径成员按描述符规则传递。输出为非空、对齐的可写 `u64`，仅在成功时有效。 |
| `RegisterScriptClass` | 描述符不得为空。调用方至少提供可读的 8 字节 `AbiVersion` / `Size` 头部；宿主验证当前 `class-abi` 与完整尺寸后才读取其余字段或排队。匹配的描述符及其引用的表、字符串和回调由脚本模块持有；宿主可能延迟处理，不能使用仅存活到注册调用返回的存储。声明的尺寸不能替代调用方对实际内存、对齐和寿命的保证。 |
| `OwnedCallFrameLiveV1` | ID 必须匹配游戏线程上仍存活且空闲的帧。`Params` 和 `Function` 只与登记身份比较，不解引用、不保留。成功返回 `1`；关闭帧入口、正在失效、GC、错误身份或退役均不通过。查询不转移所有权，也不是分派期间的固定。 |
| `RegisterScriptEnum` / `RegisterScriptStruct` / `RegisterScriptInterface` / `RegisterScriptDelegate` | 调用方至少提供可读的 8 字节 `AbiVersion` / `Size` 头部。宿主只在 `type-abi` 与完整尺寸均匹配后读取正文；匹配不免除调用方对正文及其引用数据的内存、对齐和寿命保证。 |
| `RegisterScriptClassV2` | 复用 `class-abi` 描述符布局；受检登记适配器要求描述符非空且 8 字节对齐、`Release` 非空，并在转交宿主前读取 8 字节头部，核对 class ABI 24 和 160 字节完整尺寸。`Owner` 是可为空、原样传回的调用方令牌。返回 `false` 不调用 `Release`，存储仍由调用方负责。返回 `true` 后，宿主在同步编译完成时，或在排队项编译、最终失败、回滚或关闭清理时，在游戏线程调用 `Release(Owner)` 恰好一次；同步归还可能发生在注册返回前。调用方保持描述符及其引用的数据有效直到归还。宿主不再经正文读取已复制的实例回调；实例与函数回调的代码寿命仍由模块卸载协议保证。新版 Rust 动态装配需要此键，缺失时拒绝注册，不回退至长期借用。 |
| `RegisterScriptExtensionsV2` | 表及其已知载荷仅在调用期间借用；登记适配器拒绝负计数和 `Count > 0` 时为空或未按 8 字节对齐的表。`Count == 0` 时允许空表，不读取表。`OwnerPath` 和已知 `ModuleInfo` 的名称、可空版本均为 NUL 结尾的 UTF-8。宿主验证整批后才发布自有诊断记录；未知种类只记录诊断头和所有者，不读取或保留 `Data`。脚本不解析旧键替代此契约；旧键仍为已投放模块保留。 |
| `RegisterDeletionCallback` / `UnregisterDeletionCallback` | 已发布参数仍为不透明指针，实际承载 C ABI 的 `void(uint64, void*)` 函数指针。空回调不注册。宿主保留非空回调地址；模块必须保持代码可调用，直至注销或宿主移除该模块的回调。 |
| `Attach` / `Find` / `Detach` | `Attach` 拒绝空存储指针。成功后宿主保留不透明地址，Rust 仍负责析构；不得覆盖仍需清理的映射。`Find` 返回借用地址或空，不转移清理责任。`Detach` 移除映射并返回地址或空；若非空，由接收方清理，而非由删除回调再次清理。 |
| `ReportErrorV2` | 名称、消息及上下文为仅在调用期间借用的 NUL 结尾 UTF-8，均可为空指针。空名称使用默认名称；空消息或上下文按空文本处理。 |
| `RoundTripFName` / `RoundTripString` | 输入为非空、NUL 结尾的 UTF-8 借用；输出为调用方提供的非空可写缓冲区。容量包含末尾 NUL。空指针、非正容量或容量不足返回 `-1`，不保留地址。 |

`RegisterScriptExtensionsV2` 拒绝负计数。每条记录的 `OwnerPath` 和 `Data` 均不可为 null，即使种类未知且 `DataSize == 0`；非空不表示宿主读取或接管未知载荷。

模块作用域的 `ModuleInfo` 要求 `DataSize` 至少为 `sizeof(FRsModuleInfoExtension)`，且 `SchemaVersion == 1`。宿主按字段偏移读取已知字段，不要求 `Data` 按结构体对齐，也不按 `DataSize` 复制尾部。`ModuleName` 不可为 null；`ModuleVersion` 为 null 表示未提供版本。宿主在返回前复制所需字符串，不释放调用方内存。

## 失败模型

- `EResult` 区分成功、无效参数、ABI 不匹配、入口失败、panic 与注册失败；
  结构化错误类别区分运行时、ABI、注册、调用、任务、模块与 panic。
- 诊断携带目标、类路径、成员和槽位上下文；失败不写返回槽，也不把
  默认值伪装成成功结果。已经发生的用户副作用不回滚。
- 引擎调用布局与帧槽拒绝使用 `ERROR_CODE_LAYOUT_REJECTED`、
  `ERROR_CODE_FRAME_SLOT_REJECTED` 上报结构化错误，上下文包含类、成员、
  参数/方向、帧 id、偏移、尺寸、对齐和原因码；Verbose 日志同时记录实际
  槽属性名、`FProperty` 类型与请求的种类/宽度。
- 同一宽度但不同类型的槽位、过期帧 ID、错误世代和未解析绑定均拒绝；
  匹配 ABI 的宿主缺少版本化可选绑定时只关闭对应能力。属性与结构字段的精确整数
  读取提供 `GetPathElementBitsChecked`/`GetStructFieldBitsChecked` 检查通道，
  区分缺值、种类不匹配和合法零值。

## 已知边界

- 两条 V2 登记契约的共享行固定直接目标的大小、对齐及调用边界规则。入口 ABI、类 ABI、类型 ABI 和键版本未变。适配器拒绝时不调用真实入口，也不接管或释放调用方数据；允许调用后，类所有权交接及扩展深拷贝仍由已有宿主实现完成。地址、声明大小和计数不能证明内存实际可读、数组足够长、嵌套指针有效或回调会遵守协议。
- 注册表不能独立识别受信宿主把错误地址挂到同一版本键且参数总大小相同的情况，也不进行跨 DLL 的运行时契约指纹协商。`script_pointer_contracts.inl` 的 80 行现由 C++ 编译期断言与运行期表覆盖：39 行产生运行期约束（16 行 `NonNull`、21 行 `CountPaired`、2 行 `Paired`），其中 34 行接入类、枚举、结构体、接口和委托的登记前校验，另 5 行在访问路径解析/绑定入口和 `RegisterScriptExtensions` 边界执行；其余 41 行为 `Nullable` 文档行。登记路径不读取空指针、负计数或计数为零的表；非空/计数检查不能证明指针可读、数组足够长、对齐正确、字符串 NUL 终止或寿命足够。调用上下文的 4 行均为 `Nullable`，仍为文档约束。扩展与其余反射绑定的其它载荷细节、可空性和释放规则仍未全部并入登记前校验，数值槽绑定和前向帧清单不在本次迁移范围。

## 发布检查

发布前核对三条 ABI 版本在 Rust/C++ 对应、快照版本在 exporter/codegen
对应、两个 README 与本契约的版本表一致。确认未跟踪生成绑定、反射快照、
部署及构建产物，共享清单没有重复的绑定逻辑项或键、非版本键或旧式注册调用。
小型手写测试夹具仍可追踪。修改 ABI 或 IR 时更新对应声明及文档，
不要恢复旧查找或另加一套生效声明。

在插件的 `Rust` 目录运行 `cargo test --locked -p rureal --test entry_handshake`。
Rust 夹具验证完整的 ABI 5 与 ABI 4 宿主表在调用宿主回调或用户初始化前返回
`RESULT_ABI_MISMATCH`，并保留当前 ABI 短表和空指针的拒绝检查。

版本表检查不能验证自然语言中的能力声明。发布审核仍需拒绝超出源码或证据的
声明，核对 UHT 导出 → 生成 → Cargo 编译 → UE 行为 → 打包冷启动的独立证据，
并分别标明已验证的目标/平台/配置。委托数组、Map、Set 的有限源码覆盖、可选能力位
以及 schema v2 元数据，都不能代替行为验证。未验证的配置不得标为受支持。

### Win64 旧 DLL 冷启动拒绝

1. 在独立项目副本中使用已构建的 ABI 6 Win64 Development Editor 宿主。关闭该副本的所有进程，准备同平台的原始 ABI 5 脚本 DLL 及其依赖，不修改 DLL 或 ABI 导出。
2. 在该副本的 `Binaries/Rust/Win64` 中，用匹配 `Development` / `Editor` 的隔离清单指向旧 DLL 的文件名。确保该模块只有一份生效清单，不依赖其他脚本模块；移走旧的 `RurealLoadOrder.json`，避免加载顺序文件掩盖这个夹具。
3. 启动一个新的 `UnrealEditor-Cmd.exe` 进程，传入该副本的 `.uproject` 和 `-unattended -nop4 -nullrhi -abslog=<独立日志绝对路径>`。核对目标 DLL 路径对应的 `ABI mismatch (host 6, library 5); refusing to load`，且该模块没有 `entry failed` 或 `Rureal module loaded` 记录。缺文件、缺依赖或缺导出不算通过。
4. 退出进程，移除隔离夹具，恢复正常 ABI 6 投放。Rust 握手测试不替代此宿主冷启动证据。

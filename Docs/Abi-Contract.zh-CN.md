# Rureal 共享 ABI 与帧契约

本文件描述宿主与脚本模块的跨 DLL 约定。新增不兼容形状必须引入新的版本化键，不能静默改变现有键。

**证据范围**：本文新增的分层实例、网络、适配器、帧复用、快路和目标投放约束来自当前源码，本次未编译、未运行。既有 UE 5.8 / Win64 x86_64 的 Editor Development、Game Development 与 Shipping 认证范围不变，不为新增路径背书。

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
完整清理顺序见[迁移说明](../README.zh-CN.md#abi-与反射快照升级)。本文、两份 README、[Baseline](Baseline.zh-CN.md) 和模板只镜像源码声明，不构成第二套版本事实来源。

- `host-abi` 6 移除了必需绑定 `GetArrayRawData`，与 ABI 5 双向不兼容。宿主检查 DLL 导出的 `rureal_abi_version`，版本不匹配时不查找或调用 `rureal_entry`；Rust 模块入口先核对宿主表开头固定长度的 `AbiVersion` 与 `Size`，再读取函数指针。旧 DLL 必须重建并重新投放。
- 共享绑定键只在握手成功后解析，不用于协商或回退 FText 载荷版本。必需查找缺失时入口失败，可选能力只关闭对应功能。
- capability 位定义由 `capabilities.inl` 单一声明：C++ 生成 `Capabilities`
  常量与控制台标签，Rust `build.rs` 生成 `CAPABILITY_*` 常量。
- 脚本描述符使用独立的 `SCRIPT_ABI_VERSION`，与宿主表、UHT 快照和
  `RUREAL_*` 版本化绑定键互不共用版本号。
- 正常加载要求按配置和目标类型命名的 schema 2 投放清单，且完整目标身份匹配。`stage` 可读取旧清单的迁移设置，不代表宿主接受无身份投放。共享反射或内容快照目录时，跨目标切换须重新导出，或使用隔离工作区。
- `keyed_bindings_rsscript.inl` 派生六个无条件必需的脚本登记项；首个缺失项即终止入口预检。`keyed_binding_policy.inl` 派生独立的启动必需组与惰性反射组：启动组缺必需项则入口失败，反射组缺必需项只关闭反射。反射组内的可选项（如事件/RPC、方向查询及精确读取）独立查找，缺失时记录告警并保留为 `None`。两个旧的不带状态的整数读取键仍仅参加反射预检；检查读取不回退到这些键。
- `RegisterScriptClassV2` 只在模块含动态装配描述符时必需；缺失则在提交登记前失败。`RegisterScriptExtensionsV2` 缺失只跳过模块扩展登记。两者均不回退到 v1。
- 版本化绑定以 `keyed_bindings_*.inl`、`reflection_bindings_*.inl` 或
  `forward_frame_abi.inl` 中的对应声明为准，同一 binder 的同一逻辑入口不应
  并行声明两次。新代码的 C++ 注册及 Rust 查找使用共享声明，不回退到裸函数名。仅供存量 ABI 6 DLL 使用的 Actor 指针键由宿主单独保留，见下文「Actor 读取与旧键」。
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
- `CreateInstance` 与 `DestroyInstance` 必须成对；仅未声明 `DeclaredInstanceState` 的独立类允许两者均为空。类函数的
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

### 脚本继承与实例挂接

- `class-abi` 仍为 24。新 `#[uclass]` 分片在类描述符 `FeatureFlags` 中置 `DeclaredInstanceState`（`SCRIPT_CLASS_FEATURE_DECLARED_INSTANCE_STATE = 1 << 1`）。它不同于 `ModuleInfo` 和宿主能力位。`script_class_shard!` 仅为已置位且回调成对的分片建立声明作用域，不给旧分片补位或补回调。未置位的同 ABI 分片可独立使用，但不能作为 Rust 继承链的父层或子层；须重建并重新投放整条链。
- Rust 直接继承 Rust 时，每层均须满足上述条件，父类须解析到已登记的原类。不可拿 PIE/REINST 副本充当声明，也不可跨中间蓝图继承；蓝图可继续派生而不增加 Rust 状态。先登记父类，跨库依赖显式写入投放清单。不得遮蔽继承的字段、普通函数或覆盖 RPC。只有可覆盖事件才能按相同反射签名和正确的 Super 关系重写。
- **登记类不等于挂接实例。** 游戏线程对有效非 CDO、非原型对象，按同一个带序列号的 UObject ID 从基类到派生类逐层创建独立 Rust 值，阻止同 ID 重复或重入挂接。全链就绪才发布实例和对象映射，再按最终方法签名挂接声明的委托。构造失败经现有异常通道报告；失败或对象、声明链失效时，从当前尝试层开始反向清理，不触碰尚未开始的层。正常销毁先撤销映射，再从派生类到基类逐层幂等清理。
- 实例方法只借用其声明类型的状态。`invoke_parent` / `InvokeParent` 仅在游戏线程的有效 Rust 实例分派内接受同一接收者，从**当前声明类**的父类向上查找，同名时须命中实际 Super。目标必须是无参、无返回的 Rust 实例方法或已反射的原生蓝图事件；静态、私有、网络、委托目标及普通 C++ 虚函数不走此入口。带参数的继承方法仍须走完整调用帧。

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
- 浮点 Map 键、嵌套容器帧、生成的前向调用帧中的 Optional、Weak/Lazy 槽仍按稳定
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
  的 ID 使用和释放。释放时退役 ID；在途帧须等调用或委托分派退出后才能清理。默认不保留空闲帧。
- 新版 Rust 分配持有式帧前要求 `OwnedCallFrameLiveV1`。宿主版本相同但缺少此键时，拒绝创建帧，不回退。向旧指针入口传递帧地址前须确认反射代际仍匹配，且存活查询恰好返回 `1`；零参数帧也执行查询。查询不延长借用寿命，分派期间仍由宿主固定帧。
- 普通原生调用走 `InvokeFunction`/`InvokeStaticFunction`；Blueprint 或
  原生事件走 `InvokeEvent` → `ProcessEvent`；`InvokeRpc` 通过 `ProcessEvent` 的 callspace 决定发送或本地执行。两条专用入口均不接受返回槽；被完全吸收的 RPC 报告失败。前向生成要求 `FUNC_Native`、`FUNC_Net` 和唯一网络目标，隔离非原生 RPC、服务请求/响应、返回值及 Out/InOut 等不合规签名。
- 对象引用以索引加 serial 表达；对象、接口和类槽按实际
  `FProperty` 种类校验后转换。字符串与容器写入前由宿主同步复制。
  `FInterfaceProperty` 槽按 `FScriptInterface` 读写，并在写入时校验目标对象实现
  声明的接口；生成调用在写入带完整路径的普通对象/类参数前调用可选
  `ValidateFrameObject`，核验反射路径、`IsA`/子类关系与 `CPF_NonNullable`；
  接口写入由 `WriteFrameInterface` 完成路径与实现校验。缺少检查绑定时，
  对应的检查读写失败，不重试未检查的读写。

### 脚本 RPC 与复制条件

- 脚本 Server、Client、NetMulticast 方法的发送端是生成的类型化包装器 `T::rpc_<方法名>(&target, ...) -> bool`，目标为 `&UObj<T>`。直接调用 Rust 方法体只执行本地代码。包装器按接收描述符的同一组输入核对布局和方向，使用受检帧进入 `InvokeRpc`，不跨分派持有实例借用。`true` 仅表示宿主分派，不保证远端收到或 `WithValidation` 通过。
- 接收方法为同步、非泛型的安全实例方法。只接受可编码的值或只读输入，包括标量、字符串/名称、枚举、受检对象/类/接口和部分扁平 `RsArray`；不接收可变引用、出参或同步返回值。需要结果时另设响应 RPC。
- 原生 `URurealReplicatedObject` 基类提供 `DestroyObject`、`DestroyOnRemotePeers` 和 `TearOffOnRemotePeers`。远端变体仅在服务器权威且对象已登记时接受；成功后移除本端登记，未登记或没有权威时明确失败，不伪装成本地销毁。
- 仅直接继承原生适配器的 `#[uclass(base = "/Script/Rureal.RsReplicationActor", custom_replication)]` 可声明掩码。普通 `impl` 提供无副作用的 `fn custom_replication_state(&self) -> u32`，按声明顺序只计 1–32 个 `#[uproperty(replicated, lifetime = "Custom")]` 字段，首个占第 0 位。条件用于初始状态与 `PreReplication`，按实例而非连接查询。Rust 借用、同步或查询失败时掩码为零；更深的派生类不能另设掩码。见[复制夹具说明](../Build/Scripts/Win64ReplicationFixture.zh-CN.md)。

### 类型化适配器

- 原始 `CustomThunk` 和通配占位签名仍被隔离。`/Script/Rureal.RsTypedThunkLibrary` 的七个具体静态入口为 `ArrayAddInt`、`ArrayAddUniqueInt`、`ArrayAddUniqueString`、`ArrayFindInt`、`ArrayRemoveItemInt`、`MapFindIntString`、`SetContainsInt`。`RurealTypedThunk` 仅标明原节点；生成器还核对所属库、目标、参数名、顺序、方向、类型和返回槽，不改写原节点或放宽普通帧准入。
- 动态类不能声明原生 `INotifyFieldValueChanged` 或直接标记 `FieldNotify` 属性。独立 `URsFieldNotifyAdapter` 在游戏线程以自身身份发布一个字段，弱引用已挂接的非模板对象。`BindToField` 只接受符合声明策略的蓝图可见、实例可写、非复制字段：`int32`、`int64`、`bool`、`FString`、`FName`。只有 `int32` 可另用成对的脚本 getter/setter。适配器写入后仅在可观察值确实变化时广播；其它写入不自动通知，可显式调用 `NotifyFieldChanged`。

### 帧复用与失效

默认关闭。启动前显式设置 `RUREAL_FRAME_REUSE=1`，才启用 Rust 模块的具名布局缓存和宿主的有界计划缓存。计划命中不等于存储复用：仅符合槽类型、尺寸及对齐限制的小帧可保留空闲存储，不保留对象、结构体、枚举、容器或位域掩码。每次仍须校验代际和签名，使用新帧 ID；在途帧不能借给重入调用。缓存命中不是性能结论，见[采样说明](../Build/Scripts/MeasureBenchmark.zh-CN.md)。

### Actor 读取与旧键

- 生成器不按方法名自动选快路。`fastpath::read_actor` 默认 `Reflected`，使用独立的受检 `Reflect*` 键。可选直绑 v2 限 UE 5.8 的 Actor 位置、旋转、缩放和速度读取，不绕过事件、RPC 或子类虚派发。两条路径都要求游戏线程、有效非模板 Actor 的带序列号 ID、预期反射代际、匹配的完整签名和三个互不别名的可写 `double` 输出，输出地址仅借用到调用返回。
- `1` 表示提交结果，直绑 `0` 表示派发前不适用（例如子类的虚 `GetVelocity`）。只有 `PreferDirect` 在直绑键缺失或上述 `0` 时允许一次等价反射回退。`DirectOnly` 不回退；`-1`、未知状态、代际变化或派发后失败均不得重试。按实际 `Read::route` 区分命中与回退。
- `Bind_URurealFastPath::Abi6` 单独保留四个旧 `v1_bool_ptr` 键供存量 DLL 调用；它们不是新 Rust 端的回退键。旧地址只能与当前存活 Actor 比较，不能排除调用前的地址复用。现有 Rust `ObjectPtr` 便捷入口也有此限制，新调用应保留原始 ID。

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

### 只读源码预检（M6-05）

在**插件根目录**用 PowerShell 7 分别调用下列入口。第一条是[规则正反例](../Build/Scripts/Test-RurealReleaseContractFixtures.ps1)，第二条是[发布预检](../Build/Scripts/Test-RurealReleaseContract.ps1)；均复用[同一套规则](../Build/Scripts/RurealReleaseContract.ps1)。任一非零退出码都应阻断后续发布，不能把缺输入或未执行记为通过。

```powershell
pwsh -NoProfile -File Build/Scripts/Test-RurealReleaseContractFixtures.ps1
pwsh -NoProfile -File Build/Scripts/Test-RurealReleaseContract.ps1
```

- 预检读取工作树声明，**不**从文档、生成文件或脚本内的固定版本元组反推。宿主从 `rureal-sys/host_abi.inl` 取值，核对 `RsHostAbi.h` 宏投影、Rust 构建脚本、`OUT_DIR` 引入和入口宏。类/类型以 `RsInterop.h` 与 `rureal-sys/src/{script,descriptor}.rs` 互校，检查 C++ 描述符家族宏和 `rureal-macros` 的 `abi_version` 投影；类还核对 `keyed_binding_policy.inl` 中 `RegisterScriptClassV2` 的载荷版本。反射以 `ReflectionSpecs.cs`、`ReflectionExporter.cs` 和 `rureal-codegen/src/model.rs` 互校，检查生成和投放使用 `check_snapshot_version`。两个 README、本契约、Blank 和 RustOnly 模板的五行版本表各须唯一且相符。其它已跟踪 Markdown（含 [Baseline](Baseline.zh-CN.md)）只能以五行表格行或行内 `` `键` 值 `` 摘要镜像同一值，且每个版本键至多一行；重复、超前或格式不符即失败。两个 README 和两个模板各保留一条单行的外部 crate 投放示例；预检对照 `xtask/src/options.rs` 中的选项名，要求显式传入目标身份，不执行示例或推断参数值是否可用。
- 将 `rureal-core/build.rs` 引用的绑定清单与磁盘清单、原生 `Private/Binds` 引入点对照。按忽略大小写的 `binder.function` 及 wire key 跨清单判重；必需登记行、已发布键和前向帧也参加。已发布的 `_vN` 键不强加 `_c64`；新键须编码版本及签名。原生源码和模板不新增 `BIND_RUREAL_FUNCTION`、直接注册表调用或绕开共享行的新键。既有注册表声明/实现、宏展开和隔离反例只按具体形式放行。宿主单独登记的四个旧 Actor 键仍需与预检规则对齐，不能因此豁免整个文件或恢复裸名查找。
- 预检可传 `-PluginRoot`。需要 Git 和插件自身的索引（子模块须已检出）；`git ls-files -z --cached` 检查已追踪路径，`git grep --cached` 查带生成器标头的 Rust 文件。不得追踪 `Intermediate/`、`Binaries/`、Cargo `target/`、C# 输出、反射与内容快照、生成绑定、部署库、清单及目标收据等。不要把整个 `Build/` 当成产物。小型夹具用手写源码、内联数据或非保留文件名，不把实际导出目录当夹具。发现误入库时人工复核归属及索引变更；工具不删除文件，也不改索引。
- 预检同时拒绝发布报告、复核日志和评审差异进入索引，并拒绝任何文档成为第二套版本声明：约定文档的五行表每键恰好一行，其它已跟踪 Markdown 的表格行或行内摘要每键至多一行，且都必须等于源码声明。预检不把文档、报告或生成物当作回退输入，也不执行报告中的命令。
- 这是**声明和常见调用形式的文本检查**，不是 C++ 预处理器或 Rust 编译器。改动声明语法需同步调整规则与正反例。仅覆盖插件，不覆盖父项目或其它子模块；发布时应使用与索引一致的干净工作树，单独审核父项目及示例。不能据此证明 ABI 布局、快照内容、动态注册、自然语言能力声明或目标产物可用。

### 迁移、回收与兼容期限

按[中文](../README.zh-CN.md#abi-与反射快照升级)或[英文](../README.md#abi-and-reflection-snapshot-migration)顺序操作。停用旧进程并备份设置，隔离确认归属的失效产物，再逐目标执行 **UBT/UHT 导出 → `cargo xtask stage` 生成/编译/投放 → 核对清单和收据 → 适用的 Cook/Package 与冷启动**。优先在干净副本重建；不要清空用户工作区、共享缓存或整个平台目录。`RurealLoadOrder.json` 默认在同一运行目录不按配置分文件；不要跨目标复用。版本化库可能仍被其它清单、`.target`、`TargetMetadata.json`、已打包版本或回滚集引用；逐一解除引用后再由所有者回收，不按时间或文件名批量删除。

UE 5.8 构建后步骤向 `stage` 传入本轮 `--ubt-metadata`；手动调用传明目标名、目标类型、配置、平台及架构（如 `--platform Win64 --architecture x64`）。`stage` 优先使用显式 `RUREAL_REFLECTION_DIR`；否则在 `Intermediate/Rureal/Reflection/` 下，如果已存在 `Targets/`，需要 `Targets/<platform>/<arch>/<targetName>/<configuration>/<targetType>/RurealSchema.json`（规范架构如 `x86_64`），缺失时报错而非尝试共享分片。未启用该布局时，使用共享目录须串行导出和投放；共享目录的 `RurealSchema.json` 可选。身份文件不能替代每片 JSON 内的两条版本，也不能据此推断所有导出器均已按目标发布。

**跨目标必须重新投放。** 每次只构建一种架构。`Binaries/Rust/` 下，x64 使用 `Win64/`、`Mac/` 或 `Linux/`；ARM64 使用 `Win64/arm64/`、`Mac/arm64/` 或独立 UE 平台 `LinuxArm64/`。详见[目录和目标矩阵](../Build/Scripts/Win64ReleaseEvidence.md)。

正常加载先按 `<module>.<Configuration>.<TargetType>.RurealLoad.json` 选择文件，再核对投放 schema 2 及 `identity` 的模块、目标名、目标类型、配置、平台、架构、目标三元组和 profile。缺失、无身份或跨目标的清单不能用改名补救；同后缀不同目标名须隔离投放。版本化库名须匹配 `libraryHash` 的 SHA-256 前 16 位十六进制数字；存在其它目标同包清单时，无版本库名有歧义。文件名检查不替代对库内容的独立哈希核验。逐目标重新投放全部模块和依赖后再生成该目标的加载顺序，不能用顺序文件覆盖身份检查。

以下是**迁移约束和移除门槛**，不是已完成移除的声明。所有过渡项的期限统一为下一次宿主 ABI 破坏性发布前（不设日历日期；发布计划未定时不得以此延期），届时须给出下表退出证据再移除，缺证据则阻断该迁移验收，不静默延续或恢复回退。每行同时给出唯一替代入口和额外移除条件。

| 过渡项 | 唯一迁移路径与移除条件 |
|---|---|
| 旧投放清单的元数据继承 | 仅 `stage` 可从可解析的 v1 清单迁移依赖和卸载策略，正常运行时不回退。备份设置并隔离有冲突的旧文件，用同目标 `cargo xtask stage --versioned` 重新投放；所有发行模块及回滚集迁移、拒绝和冷启动取证后再退役旧元数据读取。 |
| 旧 Actor 指针键 | 迁至 `fastpath::read_actor` 的带序列号 ID 路径。待存量 ABI 6 调用方及回滚集退出、缺键和虚派发行为取证后再移除原生兼容桥。 |
| 旧裸名宏及未受检注册接口 | 迁入共享版本化行，由受检宏注册、生成的 Rust 绑定查找；不新增裸名调用。确认外部 binder 已迁移、歧义及错误签名仍有独立反例后再移除旧入口。已发布的版本化反射键不是裸名。 |
| 旧整数探测键和扩展登记 v1 | 整数读取分别使用 `GetPathElementBitsChecked`、`GetStructFieldBitsChecked`，扩展使用 `RegisterScriptExtensionsV2`。待旧预检依赖和旧模块退出、缺能力及失败语义有证据后协调移除。不要把仍属无条件必需组的 `RegisterScriptClass` 当作可删回退。 |
| 旧反射 schema/IR 分支与重复 codec | 生产生成只接受 `schemaVersion: 2` 加独立 `irVersion: 1`，由共享 `check_snapshot_version` 在消费分片前拒绝旧输入；旧的反射解析分支已删除。宽整数和枚举只走精确整数/`Bits` 通道，旧 `Number`/`f64` 中转、旧布尔探测和重复类型映射不得保留调用者。移除条件：所有发布模块及回滚集已用当前导出器重生成，缺/错 `irVersion`、同宽异型和精确整数通道均有独立负例，且 M6-06 `legacy` 差异显示旧分支确已删除。 |
| 临时分支与兼容开关 | 不为旧 ABI/IR 增加按版本号分叉的临时路径。测试专用开关（例如 `-RurealMirrorReplacementFixture`、`-RurealRequiredTypedBindDll`、`RUREAL_CONTENT_PROBE_CAPTURE`）不得成为生产默认，也不得被当作能力协商。确需保留过渡入口时，写明期限、移除条件和唯一替代入口；移除证据由 M6-06 `switches` 差异逐行核对。 |
| 过期 DLL、快照、收据与打包产物 | 旧 DLL 和旧快照必须重建或重导出，不能改名、复制或手改版本。仅在全部清单、`RurealLoadOrder.json`、`.target`、`TargetMetadata.json`、暂存包和回滚集解除引用后，按目标成组回收；跨目标或共享目录不得整目录清空。 |

宿主 ABI、描述符版本或完整尺寸不匹配，以及旧反射 schema/IR，**不做兼容回退**。同版描述符缺少分层状态位是能力限制，不是版本不匹配。发生 `ABI mismatch`、`descriptor ABI/size mismatch` 或 `incompatible reflection snapshot` 时，保留原始诊断并按上面顺序重建；不修补 DLL、快照版本号或手工复制生成绑定。

### 三轮复核入口（M6-06）

[`Test-RurealReleaseReview.ps1`](../Build/Scripts/Test-RurealReleaseReview.ps1) 及其[合成正反例](../Build/Scripts/Test-RurealReleaseReviewFixtures.ps1)提供三轮只读复核：UHT/宏声明到生成代码及宿主编组、真实 UE 行为失败到诊断与回滚、全清理构建到目标快照与交付产物。读取器从冻结的 M5-05 流水线目录打开文件，不启动引擎、Cargo 或 Git 清理，也不执行报告中的命令。完整字段与 `release-review.json` 布局见[对齐快照](Interop-Alignment.zh-CN.md)。入口脚本和合成夹具存在不等于已完成真实复核；未运行、跳过或仅阅读文档时不得填 `Reviewed`，也不更新路线图复选框。

### 发布验收另行取证

以下为**待执行入口**，不表示本次已运行。在插件 `Rust/` 工作区分别执行：

```text
cargo test --locked -p rureal --test entry_handshake
cargo test --locked -p rureal-codegen --test generated_compile stale_snapshots_require_regeneration
cargo test --locked -p xtask --test stage
```

握手夹具要求完整 ABI 5 与 ABI 4 宿主表在调用宿主回调或用户初始化前返回 `RESULT_ABI_MISMATCH`，并覆盖当前 ABI 短表和空指针。生成与投放夹具分别覆盖旧快照拒绝和分片身份等约束。另须核对新鲜快照的生成及编译、UE 行为、实际投放及打包冷启动；可复用 [Win64 证据流水线](../Build/Scripts/Win64ReleasePipelineEvidence.md)，不能用源码预检替代。按修订、UE 版本、目标、平台、架构、配置保存命令、结果和产物摘要；既有证据不自动适用于此次变更。人工审核中英说明、示例和模板，拒绝超出证据的声明；委托容器的有限源码覆盖、可选能力位或 schema v2 元数据均不代表运行时验证。

### Win64 旧 DLL 冷启动拒绝

1. 在独立项目副本中使用已构建的 ABI 6 Win64 Development Editor 宿主。关闭该副本的所有进程，准备同平台的原始 ABI 5 脚本 DLL 及其依赖，不修改 DLL 或 ABI 导出。
2. 在该副本的 `Binaries/Rust/Win64` 中，准备符合上述 schema 2、完整身份和库名规则的隔离清单，目标为该副本的 Development Editor。清单指向原始 ABI 5 DLL，版本化文件名与实际库哈希一致。只保留该模块的一份生效清单，不依赖其它脚本模块；隔离旧 `RurealLoadOrder.json`。清单或库名先被拒绝不能证明 ABI 拒绝。
3. 启动一个新的 `UnrealEditor-Cmd.exe` 进程，传入该副本的 `.uproject` 和 `-unattended -nop4 -nullrhi -abslog=<独立日志绝对路径>`。核对目标 DLL 路径对应的 `ABI mismatch (host 6, library 5); refusing to load`，且该模块没有 `entry failed` 或 `Rureal module loaded` 记录。缺文件、缺依赖或缺导出不算通过。
4. 退出进程，移除隔离夹具，恢复正常 ABI 6 投放。Rust 握手测试不替代此宿主冷启动证据。

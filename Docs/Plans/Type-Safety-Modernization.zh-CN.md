# Rureal 类型安全现代化设计方案

> 本文保留类型安全迁移的设计与初始诊断。当前项目进度与开发顺序统一见 [开发路线](../Roadmap.zh-CN.md)。

> 目标：把 Rureal 的类型身份从“运行时字符串路径 + `u32 kind` + 手写分派”迁移为“强类型反射 IR + 编译期类型契约 + 注册期句柄化 + 最小稳定 ABI”。
>
> 说明：本文档描述目标设计与初始诊断；§1、§9.1 中出现的“现状”为迁移前基线。截至 2026-12-21 的逐工作包实现状态、离线验证证据与延期项见 [`Type-Safety-Implementation-Plan.zh-CN.md`](Type-Safety-Implementation-Plan.zh-CN.md) §10。

## 1. 背景与现状诊断

Rureal 已经完成了脚本类注册、反射调用、容器编组、热重载边界、打包与编辑器集成的闭环。当前主要瓶颈不是“能不能跑”，而是类型约束主要存在于开发者约定中，代码结构没有把约定变成编译期错误。

### 1.1 当前的具体问题

| 问题 | 典型位置 | 后果 |
| --- | --- | --- |
| 宏按命名约定推断类型和反射路径 | `Rust/crates/rureal-macros/src/types.rs:209-292` 的 `object_type_path`、`engine_enum_path`、`engine_struct_path`、`is_enum_ident` | 非 `Engine` 模块类型、名字相近类型、用户类型容易被猜错，错误延迟到运行期 |
| 属性路径按字符串构造；函数布局按字符串键惰性解析 | `rureal-codegen/src/render.rs:1511` 生成 `Path::new("Property")`；`rureal-core/src/script/array.rs:12` 按名字查数组；`rureal-core/src/binding/engine.rs:488-615` 的 `FunctionLayout` 已缓存并校验反射世代，但入口仍是 `(class_path, function_name, param_names)` 字符串三元组 | 属性访问持续构造路径；函数首次/世代变化后仍需按名查找；拼写错误或成员缺失表现为运行期失败 |
| 类型规则是手填的 `tag + traits` 位掩码 | `rureal-sys/script_types.inl:1-44`；`rureal-sys/src/type_rules.rs:37-106` 中的 `traits & 2`、`& 4096`、`& 16384` 等；`RurealGlue/Exporter/TypeMapping.cs` 中的 `256`/`512`/`64` | 新增类型或能力需要同时修改多张表、多个 bit 常量，漏改后行为静默退化 |
| 跨边界值完全类型擦除 | `rureal-core/src/script/value.rs:94-121` 的 `OwnedScriptValue { kind, number, bits, string, object }` | 类型信息只剩 `u32` 与 `f64`/`u64` 载荷，错误无法在类型层拦截 |
| 转换失败返回默认值 | `rureal-core/src/script/convert.rs:10-118` 的 `read_number` / `read_string` / `read_object` 在绑定缺失、转换失败或名字不合法时返回 `0.0`、`""`、`0` | 调用方无法区分“默认值”与“属性不存在/类型不匹配”，问题被吞掉 |
| C++ 导出按“类型 × 形状”铺开 | `Source/Rureal/Private/Binds/Bind_RsScript.cpp` 中的 `GetReturnSetElementNumber` / `_String` / `_Bits` / `_Object` 等；`rureal-core/src/binding/binds.rs:3-4` 明确 legacy registry 只检查参数总字节数 | C API 表面积大，新增类型需要手写多个函数与分支；错误边界依赖人工保持同步 |
| 对象所有权与借用混在同一类型，并暴露裸指针 | `rureal-core/src/binding/object.rs:15-112` 的 `UObj<T> { id, owned, marker }`；`Default` 返回 `id=0`，`Clone` 在 `try_clone` 失败时变成空；`binding/engine.rs:43-78` 的 `ObjectPtr` 持有 `*mut c_void` 并公开 `raw()` | 空值、悬空引用、所有权语义错误不能靠类型系统拦截；用户可绕过宿主校验直接操作裸指针 |
| ABI 与描述符版本手工对齐 | `rureal-sys/src/script.rs:8`、`rureal-sys/src/descriptor.rs:17,173-176`、README 的 host-abi 6 / class-abi 24 / type-abi 9 / schema 2 / IR 1 | 每次改动需要人工核对多个常量、`static_assert` 与契约文档 |

### 1.2 参照结论

- **UnrealSharp**：一种反射类型由一个 translator/factory 拥有；类型映射、marshaller、默认值、生成代码在生成期确定；无法导出的类型在生成阶段拒绝；名称查找集中到生成的静态初始化并缓存。
- **gdext**：类型通过 trait 描述自身（`GodotType` / `GodotConvert` / `GodotFfi` / `GodotShape`），引擎表示由关联类型与实现决定；错误返回 `Result`；对象引用用类型化智能指针而不是裸 ID；类身份用 `ClassId` 而不是反复比较字符串。
- **Rureal 应保留的优势**：UHT 反射能力基线、Cargo 离线构建、独立脚本 crate、模块动态加载与卸载、热重载时拒绝不安全迁移、编辑器/蓝图集成。

### 1.3 设计判断

Rureal 不需要引入新的重型 FFI 框架，也不应绕过 UE 反射系统。最现代的出路是把**反射信息前移为编译期的单一真相源**，让 Rust 与 C++ 两侧都从它生成强类型胶水；运行期只保留动态反射、生命周期和边界检查。

## 2. 设计目标与非目标

### 2.1 目标

1. **单一真相源**：UHT 导出的 `RurealIR` 是引擎类型、成员、布局、参数方向、能力的唯一权威描述；Rust 脚本类型使用同一套类型形状/能力 schema，通过强类型 builder 生成给宿主的描述符。
2. **编译期类型身份**：宏不再猜测路径或类型；未映射/不支持的类型在 codegen 或 Rust 编译期报错。
3. **热路径零字符串查找**：类型、属性、函数在模块注册或首次解析时得到句柄/ID，生成访问器持有句柄并校验 `ReflectionEpoch`。
4. **错误显式化**：新 API 返回 `Result<_, ScriptError>`；转换失败、属性缺失、类型不匹配不再伪装成默认值；错误路径之外不分配错误上下文。
5. **一种类型一个 owner**：类型编解码能力由类型 trait 或生成的 codec/translator 描述，不再散落在多个手写 switch 与 C 导出函数中。
6. **ABI 与能力可治理**：ABI 清单、能力位、描述符布局由同一份清单生成，Rust/C++ 使用同一份校验结果。
7. **现代 Rust 安全边界**：sealed trait、方向隔离、无隐式空值、无 panic 的生成代码、所有跨 DLL 数据保持 C ABI。
8. **增量可迁移**：旧 API 保留受控兼容层，分阶段替换并始终维护现有测试与发布契约。

### 2.2 非目标

- 不替换 UE 反射、蓝图、编辑器与 GC 体系。
- 不追求“所有引擎调用都在编译期绑定”的纯静态 ABI；动态函数、蓝图事件、反射成员必须保留回退路径。
- 不引入需要修改引擎源码或改变 UBT 工作流的依赖。
- 不扩大平台矩阵；继续遵循当前 Windows x64 支持范围。
- 不在本方案中重新设计热重载策略、网络复制语义或编辑器 UI。

## 3. 目标架构总览

### 3.1 分层图

```text
                         UHT (EpicGames.UHT 强类型模型)
                                      │
                           RurealGlue Exporter (UBT 插件)
                                      │ 生成 RurealIR（JSON，schema v3 / ir v2）
                                      ▼
┌──────────────────────────── rureal-ir ───────────────────────────────────┐
│ 强类型 domain model + 反序列化 + 校验 + 规范化 + 能力/布局查询           │
│ （独立 crate；rureal-codegen 与测试/工具共享，不再内嵌在 codegen 私有模块）│
└───────────────────────────────────────────────────────────────────────────┘
                                      │
                           rureal-codegen（渲染与报告）
             ┌────────────────────────┴────────────────────────┐
             ▼                                                 ▼
  Rust：类型实现、句柄常量、typed codec/调用计划      C++：描述符表、codec 元数据、可选 thunk
             │                                                 │
             ▼                                                 ▼
┌──────────────────────── Rust 脚本模块 ─────────────┐  ┌──────────── UNREAL 宿主 ─────────────┐
│ rureal-core: ScriptType / ScriptFfi / ScriptShape  │  │ Rureal Module                        │
│              ScriptArg / ScriptReturn              │  │  - 模块加载与注册校验                │
│              PropertyHandle / FunctionHandle       │  │  - 描述符 → UClass/UStruct/UEnum     │
│              ScriptError / ScriptResult            │  │  - codec 注册表 / 通用原语           │
│ 脚本类型描述符: 强类型 builder → C ABI 描述符      │  │  - 生命周期、GC、异步、热重载        │
│ rureal-sys: 窄 C ABI 原语 + 共享布局常量           │  │  - 结构化错误上报与反射世代          │
└────────────────────────────────────────────────────┘  └───────────────────────────────────────┘
             ▲                                                  ▲
             └───────────────── 唯一稳定 C ABI 边界 ─────────────┘
```

### 3.2 架构不变量

1. **运行期不解析 UHT/JSON**：`rureal-core` 与宿主只消费生成好的描述符、句柄和类型表；动态按名查找仅存在于明确的 `dynamic` fallback 模块。
2. **生成代码不猜类型**：所有反射路径、类型身份、字段偏移、参数方向来自 IR；宏只负责展开调用与注册，不负责推断引擎类型。
3. **类型能力在 codegen 决定**：某个成员是否可调用、可读写、可替换、可作为调用帧槽位，由 IR 中的显式能力和校验规则决定；运行时只做防御性校验。
4. **动态边界显式**：`ScriptValue` 这类类型擦除表示只允许出现在反射 fallback、动态委托、变参调用等必须动态的边界；静态生成路径直接使用强类型 FFI 表示。
5. **跨界只传 C ABI**：Rust trait、关联类型、`String`、泛型类型绝不会跨越 DLL/模块边界；必须跨越时转换为 `#[repr(C)]` 描述符或窄原语。
6. **兼容层隔离**：旧 `Path`/kind 接口保留在 `legacy` 模块中，新生成代码不允许调用它们；删除前必须经过 ABI 与发布契约流程。

## 4. RurealIR 设计

### 4.1 版本策略

目标版本定义为：

- `schemaVersion = 3`：UHT 导出的结构模式版本，对应导出的 `RurealSchema.json` 校验。
- `irVersion = 2`：语义模型版本，新增类型身份、能力、布局证明、参数归一化与 ABI 指纹。
- 导出器、`rureal-ir`/`rureal-codegen`、所有脚本 crate 必须一起升级。
- `rureal-ir` 提供严格的版本化反序列化：同一版本内拒绝未知字段；跨版本只在 `legacy` 适配器中转换，转换后的 domain model 不携带旧格式的隐式分支。
- JSON 采用规范化输出（键顺序、数组排序、无时间戳/本机路径），使同一引擎/IR 输入产生字节级稳定输出与稳定指纹。

### 4.2 顶层结构

```text
RurealSnapshot
├─ schemaVersion: u64
├─ irVersion: u64
├─ exporterVersion: string
├─ engine: EngineIdentity            # 引擎版本、目标平台/架构、构建配置、模块名
├─ abiFingerprint: string            # 规范化 IR + 宿主 ABI + 描述符布局 + codegen 版本的哈希
├─ capabilities: CapabilityManifest  # 类型/成员能力清单（与宿主/模块能力分离）
├─ types: [TypeDef]                  # 以下各类的并集，按规范路径唯一
│  ├─ BuiltinDef
│  ├─ EnumDef
│  ├─ StructDef
│  ├─ ClassDef
│  ├─ InterfaceDef
│  └─ DelegateDef
└─ diagnostics: [ExportDiagnostic]   # 导出阶段的隔离原因与位置，不静默丢弃
```

说明：

- 现有 `rureal-sys/capabilities.inl` 负责**宿主/模块能力**（任务调度、加载顺序、结构化错误等），保留原有作用。
- `type_capabilities.inl`（或由 IR 生成的等价清单）负责**类型与成员能力**（可读写、可替换、可哈希、可作调用帧槽位等），与宿主能力分开治理，避免把两种语义混在同一个位域里。

### 4.3 类型身份与引用

```rust
// 反序列化阶段的 IR 模型；运行期生成代码使用 &'static 常量形式。
pub struct TypeKey {
    pub path: CanonicalTypePath,   // "/Script/Module.Name"；用户类型使用生成模块路径
    pub short_name: String,        // 仅用于 Rust 标识符与诊断，不用于解析
    pub kind: TypeKind,            // Class / Struct / Enum / Interface / Delegate（只有名义类型携带 TypeKey）
}

/// 复合/内置类型只描述形状；只有名义类型（类、结构体、枚举、接口、委托）携带 TypeKey。
pub struct TypeRef {
    pub shape: TypeShape,
}

pub enum TypeShape {
    Scalar(ScalarKind),
    String { encoding: StringEncoding }, // Utf8 / Ansi / Name / Text / Utf8String
    Object { class: Option<TypeKey>, reference: ObjectRefKind }, // Object / Class / Interface / Weak / Lazy / SoftObject / SoftClass
    Struct { key: TypeKey, layout: Option<LayoutProof> },
    Enum { key: TypeKey, underlying: IntegerWidth, flags: bool },
    Interface { key: TypeKey },
    Delegate { key: Option<TypeKey>, kind: DelegateKind },
    Array(Box<TypeRef>),
    Set(Box<TypeRef>),
    Map { key: Box<TypeRef>, value: Box<TypeRef> },
    Optional(Box<TypeRef>),
    Unsupported { code: UnsupportedCode, reason: String },
}
```

约定：

- **规范路径是全局身份**：跨模块、跨 DLL 的类型匹配只使用 `TypeKey.path`，大小写按 UE 规则归一化后唯一；短名不参与解析。
- **生成代码不携带堆字符串**：生成的 Rust 常量暴露 `const PATH: &'static str`，`TypeShape` 以 `static` 常量/描述符表形式存在；只有 IR 反序列化与动态边界使用拥有所有权的 `String`。
- **标签仍可出现在线上 ABI**：为兼容 `script_types.inl` 的紧凑表示，语义 kind 与线上 tag 保留映射，但映射由同一份清单生成，不在运行时逻辑中手写 `match 14 => ...`。
- **`Unsupported` 必须携带原因码**：导出器遇到当前不支持的类型时，保留成员身份与原因，由 codegen 决定隔离整个成员或产出明确编译错误，而不是把成员当作可调用处理。

### 4.4 成员与能力描述

属性、参数、结构体字段、函数调用帧都使用显式结构，而不是“若干布尔标志经运行时拼装”：

```text
PropertyDef
├─ name: UE 名称
├─ source_name: 生成标识符使用
├─ type_ref: TypeRef
├─ flags: 属性标志（编辑、蓝图可见、复制、FieldNotify...）
├─ capabilities: { readable, writable, replaceable, hashable, frameSlot, containerElement }
└─ metadata: { specifiers, tooltip, category, ... }

FunctionDef
├─ name / source_name
├─ flags: 调用、事件、RPC、BlueprintPure、Static...
├─ params: [ParamDef]
│  ├─ name
│  ├─ type_ref
│  ├─ direction: In | Out | InOut | ConstRef
│  ├─ offset / size / alignment（来自 UHT/宿主布局查询）
│  └─ default: Option<DefaultValue>
├─ return: Option<ParamDef>
└─ capabilities: { callable, event, rpc, frameLayoutVerified, thunkKind }
```

`direction` 由导出器归一化（复用当前 `ParamDirection` 语义：`in` / `out` / `inout` / `const_ref`），不再由运行时根据 `out`/`ref`/`const` 三个布尔位重新推断。

### 4.5 布局证明

对“可按值镜像”的结构体，IR 必须携带导出器生成的布局证明：

- 字段类型固定宽度、无位域、无引用、无容器、无隐藏布局；
- 每个字段的偏移与大小；
- 递归嵌套结构体也满足同样条件；
- `mirrorable: bool` 是导出器验证的结论，不是运行时根据 kind 位掩码重新推断。

不满足证明的结构体走结构体描述符路径，不尝试按字节镜像。这样 `TypeMapping.cs` 中的 `IsMirrorField` 与 `ReflectionExporter.cs` 中的 `IsMirrorableStruct` 等规则与运行时解释保持一致，且验证结果可以被测试直接断言。

### 4.6 校验规则（`rureal-ir` 阶段失败）

| 规则 | 失败行为 |
| --- | --- |
| 相同规范路径重复声明 | 生成错误，列出两个来源文件与成员 |
| 类型引用指向未知/未导出类型 | 生成错误；动态来源必须显式声明并说明来源，不能隐式落入猜测路径 |
| 数组/映射/集合嵌套层级超出支持能力 | 生成错误，或按 IR 能力隔离该成员并记录报告 |
| Map key 或 Set 元素不满足哈希能力 | 生成错误，不生成运行时必然失败的绑定 |
| 参数方向与类型能力冲突 | 生成错误 |
| 结构体布局证明不完整却声明为 `mirrorable` | 生成错误 |
| `abiFingerprint` 与宿主/描述符清单不一致 | 拒绝生成，要求重建目标与重新导出 |
| 成员能力与函数标志冲突（如 RPC 含不支持的方向） | 生成错误，或明确隔离并记录原因码 |
| 扫描到旧 schema/IR 版本 | 只允许通过显式 legacy 适配器转换；无法转换时拒绝并提示重新导出 |

### 4.7 脚本类型元数据方向（Rust → 宿主）

除了“引擎类型 → Rust 绑定”，Rust `#[uclass]`/`#[ustruct]`/`#[uenum]` 生成的脚本类型描述符也必须使用同一套类型形状与能力词汇：

- 宏与 derive 不直接拼裸 `RsScriptClassDescriptor` 指针/数组；改为调用 `rureal-core` 提供的强类型描述符 builder（底层仍是 `#[repr(C)]` 结构）。
- 描述符在模块注册时由宿主按 schema/尺寸/能力逐项校验；校验失败返回结构化错误并中止该类型注册，不产生部分注册。
- 生成的脚本类型在编译期即满足本模块可用的 capability；需要动态决定的字段（如组件覆盖、接口实现）在注册期校验并记录原因。
- 引擎类型引用通过 `ScriptType::PATH`/`TypeRef` 获得，不通过宏的命名推断。

### 4.8 IR 示例

```json
{
  "schemaVersion": 3,
  "irVersion": 2,
  "exporterVersion": "0.1.0",
  "engine": {
    "version": "5.8",
    "target": "RurealExampleEditor",
    "configuration": "Development",
    "platform": "Win64",
    "architecture": "x64",
    "module": "Example"
  },
  "abiFingerprint": "sha256:...",
  "types": [
    {
      "kind": "Class",
      "key": { "path": "/Script/Engine.Actor", "shortName": "Actor" },
      "super": { "path": "/Script/CoreUObject.Object", "shortName": "Object" },
      "properties": [
        {
          "name": "Tags",
          "sourceName": "tags",
          "type": {
            "shape": {
              "kind": "Array",
              "element": {
                "shape": { "kind": "String", "encoding": "Name" }
              }
            }
          },
          "capabilities": { "readable": true, "writable": true, "replaceable": true }
        }
      ],
      "functions": [
        {
          "name": "K2_GetActorLocation",
          "sourceName": "k2_get_actor_location",
          "params": [],
          "return": {
            "type": {
              "shape": {
                "kind": "Struct",
                "key": { "path": "/Script/CoreUObject.Vector", "shortName": "Vector" },
                "layout": { "size": 24, "align": 8, "mirrorable": true }
              }
            }
          },
          "capabilities": { "callable": true, "frameLayoutVerified": true }
        }
      ]
    }
  ],
  "diagnostics": []
}
```

## 5. Rust 类型契约设计

### 5.1 核心 trait

目标是把“类型 → 引擎表示 → FFI 槽读写 → 注册元数据”集中到类型自身的实现中，同时保持 trait 数量克制、语义不重叠：核心边界 trait（`ScriptType`/`ScriptFfi`/`ScriptArg`/`ScriptReturn`）sealed，值转换 trait（`ToScript`/`FromScript`）对用户开放并可由 derive 生成：

```rust
/// 可出现在脚本反射边界的静态类型。sealed::Sealed 为私有 supertrait。
pub trait ScriptType: 'static + sealed::Sealed {
    /// 规范反射路径；由生成代码提供 &'static str，不使用带 String 的常量结构。
    const PATH: &'static str;

    /// 该类型的 FFI 表示（如 i64、FString、ObjectId、StructBytes）。
    type Ffi: ScriptFfi;

    /// 属性、参数、返回值的静态描述（来自 IR，不手工拼装）。
    fn shape() -> &'static ScriptShape;
}

/// 一个值如何在引擎内存槽与 Rust 值之间转换。
/// unsafe trait + sealed：仅由库与生成代码实现，调用者必须满足槽位与方向契约。
pub unsafe trait ScriptFfi: Sized + sealed::Sealed {
    fn ffi_type() -> FfiType;

    /// 从引擎槽读取；失败必须返回错误，不返回默认值。
    unsafe fn from_ptr(ptr: *const c_void, ctx: &CallContext) -> ScriptResult<Self>;

    /// 写入引擎槽；失败必须返回错误。
    unsafe fn into_ptr(self, ptr: *mut c_void, ctx: &CallContext) -> ScriptResult<()>;

    /// 复制/克隆到目标槽（用于 InOut 与容器元素）。
    unsafe fn clone_to_ptr(&self, ptr: *mut c_void, ctx: &CallContext) -> ScriptResult<()>;
}

/// 类型 ↔ FFI 表示的安全转换。
/// 值转换契约对用户开放（可手写或用 derive），但 Self 必须实现 ScriptType。
pub trait ToScript: ScriptType {
    fn to_script(&self) -> ScriptResult<Self::Ffi>;
}
pub trait FromScript: ScriptType {
    fn from_script(ffi: Self::Ffi) -> ScriptResult<Self>;
}

/// 参数方向：允许借用已有值，使用 GAT 表达生命周期，避免无意义复制。
pub trait ScriptArg: ScriptType + sealed::Sealed {
    type Repr<'a>: ScriptFfi where Self: 'a;
    fn as_arg<'a>(&'a self) -> ScriptResult<Self::Repr<'a>>;
}

/// 返回值方向：要求拥有值并移动到返回槽。
pub trait ScriptReturn: ScriptType + sealed::Sealed {
    fn into_return(self) -> ScriptResult<Self::Ffi>;
}
```

设计要点：

- `ScriptType` 只描述静态身份与形状（sealed）；`ScriptFfi` 只负责槽读写（sealed）；`ToScript`/`FromScript` 负责值转换（可手写或用 derive）；`ScriptArg`/`ScriptReturn` 负责方向与借用策略（sealed，由生成/blanket impl 提供）。四组职责不混在同一个 trait 中。
- `ScriptArg`/`ScriptReturn` 分离使方向错误在编译期被 trait bound 拒绝：例如纯返回位置不能使用借用的参数表示，可变/Out 参数不能伪装成返回值。
- 与 gdext 类似的关联类型设计：传递参数时允许借用已有值，返回时要求所有权，避免无意义的克隆与引用计数抖动。
- 这些 trait **不跨越 DLL 边界**：它们只存在于脚本模块内部；跨界数据转换为 `rureal-sys` 的 `#[repr(C)]` 结构或窄 C ABI 原语。
- 可镜像 POD 结构体可作为可选优化使用 `bytemuck`/`zerocopy` 进行安全字节视图转换；前提是生成代码给出布局证明并通过编译期断言，不引入运行时猜测。

### 5.2 错误模型

在现有 `rureal-core/src/error.rs` 的 `RurealError` 基础上演进：最终对外只保留一套错误语义（`ScriptError` 为其演进后的公开类型），迁移期保留 `RurealError`/`RurealResult` 的兼容别名与转换，不同时维护两套错误体系：

```rust
/// 稳定的错误分类/代码，用于宿主日志、诊断与跨模块上报。
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ScriptErrorCode {
    BindingsUnavailable,
    InvalidUtf8,
    NotFound,
    InvocationFailed,
    InvalidArgument,
    NotGameThread,
    UnsupportedType,
    Rejected,
    TypeMismatch,
    MissingMember,
    ConversionFailed,
    HostReported(i32), // 对应现有 ERROR_CODE_* / ERROR_CATEGORY_*
}

/// 对外错误：轻量错误码 + 仅在错误路径分配的上下文。
#[non_exhaustive]
#[derive(Debug)]
pub struct ScriptError {
    pub code: ScriptErrorCode,
    pub context: Option<Box<ScriptErrorContext>>,
}

#[derive(Debug, Default)]
pub struct ScriptErrorContext {
    pub category: Option<i32>,
    pub message: String,
    pub target: Option<String>,
    pub member: Option<String>,
    pub expected: Option<String>,
    pub actual: Option<String>,
}

pub type ScriptResult<T> = core::result::Result<T, ScriptError>;

impl ScriptError {
    /// 仅在错误路径追加诊断上下文；成功路径不会调用。
    pub fn with_context(mut self, message: impl Into<String>) -> Self {
        let context = *self.context.take().unwrap_or_default();
        self.context = Some(Box::new(ScriptErrorContext {
            message: message.into(),
            ..context
        }));
        self
    }
}
```

行为约定：

- 成功路径不分配 `ScriptErrorContext`；错误路径才构造上下文并上报宿主日志。错误类型实现 `Display` 与 `std::error::Error`。
- 保留 `RurealError`/`RurealResult` 作为兼容别名或转换源，现有公开 re-export 在过渡期不中断。
- 不再出现“反射绑定缺失时返回 `0.0` / `""` / `false`”的静默默认值。
- 对确实语义上可缺失的读取提供显式 API，例如 `try_get() -> ScriptResult<Option<T>>`，而不是用默认值掩盖失败。
- 与现有 `rureal-sys/host.rs` 的 `ERROR_CATEGORY_*`/`ERROR_CODE_*` 及 `StructuredErrors` capability 对齐，避免两套错误编号体系。

### 5.3 动态值边界

`OwnedScriptValue` 改为明确区分借用视图与拥有值：

```rust
/// 变参调用/反射参数读取的借用视图，不克隆字符串/容器。
pub enum ScriptValueRef<'a> {
    Bool(bool),
    Int8(i8),
    Int16(i16),
    Int32(i32),
    Int64(i64),
    UInt8(u8),
    UInt16(u16),
    UInt32(u32),
    UInt64(u64),
    Float(f32),
    Double(f64),
    String(&'a str),
    Name(&'a FName),
    Text(&'a FText),
    Object(ObjectId),
    Struct(ScriptStructRef<'a>),
    Array(ScriptArrayRef<'a>),
    Map(ScriptMapRef<'a>),
    Set(ScriptSetRef<'a>),
    Optional(Option<&'a ScriptValueRef<'a>>),
    Delegate(DelegateValueRef<'a>),
}

/// 动态边界的拥有值（返回值、动态数组存储、委托载荷等）。
pub enum ScriptValue {
    Bool(bool),
    Int8(i8),
    Int16(i16),
    Int32(i32),
    Int64(i64),
    UInt8(u8),
    UInt16(u16),
    UInt32(u32),
    UInt64(u64),
    Float(f32),
    Double(f64),
    String(String),
    Name(FName),
    Text(FText),
    Object(ObjectId),
    Struct { type_id: TypeId, bytes: Box<[u8]> },
    Array(Vec<ScriptValue>),
    Map(Vec<(ScriptValue, ScriptValue)>),
    Set(Vec<ScriptValue>),
    Optional(Option<Box<ScriptValue>>),
    Delegate(DelegateValue),
}
```

- 静态生成的属性访问、函数调用、结构体字段访问直接使用 `ScriptFfi`，不经过 `ScriptValue`。
- 只有动态反射、变参、`call_by_name`、委托派发等确实未知类型的路径使用 `ScriptValueRef`/`ScriptValue`。
- 动态值转换失败返回 `ScriptErrorCode::ConversionFailed`，不返回空/零值。
- `ScriptValue::Struct` 携带 `TypeId` 与对齐字节；对外提供按 `ScriptType` 校验的类型化访问器，禁止直接 `transmute`。

## 6. 句柄与注册期解析

### 6.1 身份层次

```text
CanonicalTypePath  ── 全局稳定的类型身份（字符串，可跨模块比较）
        │
        ▼  运行期注册时由宿主解析
TypeId + ReflectionEpoch ── 会话内不透明小整数 + 反射世代，用于句柄校验
        │
        ├─ ClassId / UClass* / UStruct* / UEnum*  宿主反射对象
        └─ PropertyId / FunctionId / FieldId     成员句柄

ObjectId           ── 实例身份（现有 index + serial；只作为内部类型，不暴露给用户 API）
        │
        ▼
UObj<T> / UObjView<T> / WeakObjectPtr<T> / SoftObjectPtr<T>  类型化对象引用
```

### 6.2 注册与解析流程

1. 脚本模块入口注册生成的描述符与类型表（沿用现有入口流程，但使用强类型描述符）。
2. 宿主校验描述符的 ABI、尺寸、规范路径与能力字段；重复注册或冲突立即上报结构化错误。
3. 宿主为每个类型分配会话内 `TypeId`，并记录当前 `ReflectionEpoch`；为属性/函数/字段分配成员句柄。
4. 生成代码在模块注册阶段取得类/成员句柄；若成员不存在或类型不符，注册失败或返回 `ScriptResult` 错误，不在生成代码中 `expect`/panic。
5. 动态路径调用 `host.resolve_property_by_name(...)` 时显式返回 `ScriptResult<PropertyId>`，调用方自行决定回退或报错。
6. 与现有 `FunctionLayout` 一致：所有句柄在校验/调用前检查 `ReflectionEpoch` 是否仍与宿主一致；蓝图重编译、热重载、模块卸载使旧句柄失效并返回明确错误。

### 6.3 句柄示例

生成代码目标形态：

```rust
// 由 IR 生成；解析失败返回错误，不 panic。
static HEALTH: OnceLock<PropertyHandle<f32>> = OnceLock::new();

fn health() -> ScriptResult<&'static PropertyHandle<f32>> {
    if let Some(handle) = HEALTH.get() {
        return Ok(handle);
    }
    let handle = PropertyHandle::resolve("/Script/Example.MyActor", "Health")
        .map_err(|error| error.with_context("resolving generated property Health"))?;
    Ok(HEALTH.get_or_init(|| handle))
}

impl MyActor {
    pub fn health(&self) -> ScriptResult<f32> {
        health()?.get(self.view())
    }

    pub fn try_set_health(&self, value: f32) -> ScriptResult<()> {
        health()?.set(self.view(), value)
    }
}
```

旧路径对比：

```rust
// 当前生成风格：每次构造字符串路径，失败返回默认值。
<f32 as RurealValue>::try_write_property(&value, self.raw().id(), &Path::new("Health"));
```

生成代码从 IR 获得路径常量与类型断言；失败信息在注册期或首次解析时就能定位到具体 IR 条目。对于已确认静态存在的成员，codegen 也可以生成注册期一次性解析的初始化表，使运行时只剩句柄读取与 `ReflectionEpoch` 校验。

### 6.4 热重载与 DLL 边界

- 句柄属于**模块会话**：模块卸载时由宿主注销该模块注册的句柄与实例；不允许旧 DLL 的句柄穿透到新 DLL。
- 生成代码中的句柄缓存随模块卸载销毁；重新加载时重新注册、重新解析。
- 宿主持久化的只有规范路径、宿主反射对象与世代计数，不是 Rust 侧句柄。
- 测试必须覆盖：旧句柄卸载后不泄露、重新注册后路径解析到新 `TypeId`、世代变化后旧句柄返回错误、同一路径重复注册冲突检测。

## 7. C++ 胶水与窄 ABI

### 7.1 两层边界

把现有 C ABI 分为两类，只让第一类保持手写与版本化：

**第一类：窄稳定原语（手写，保持很小）**

- 模块入口/退出、日志、错误上报、回调表获取。
- 对象 ID 与指针互转、加载/卸载生命周期、反射世代读取。
- 反射描述符注册与校验。
- 通用内存/字符串/容器基础操作（带错误码与上下文）。
- 动态名称解析（fallback 用）。

**第二类：类型/成员胶水（生成，替代手写扩展）**

- Rust 侧生成：每个引擎类/结构体/枚举的类型实现、属性访问器、函数调用桩、句柄常量。
- C++ 侧生成：描述符表、属性/函数工厂数据、codec 注册信息（可选生成热路径 thunk）。
- 运行时保留通用执行器，但它只按照已校验的 `CallPlan` / `PropertyPlan` / `FRsValueCodec` 描述执行，不再包含按类型名猜条件的逻辑。

### 7.2 C++ 侧数据导向 codec

C++ 侧使用不可变的函数表描述符，由宿主在注册期构建并按类型缓存，避免每次读写引入虚表分派、堆分配或引用计数：

```cpp
// 概念示意，不是最终签名。
struct FRsValueCodec {
    EScriptTypeKind Kind;
    int32 Size;
    bool (*Read)(const FRsValueContext&, FRsValueSlot&, FRsError&);
    bool (*Write)(const FRsValueContext&, const FRsValueSlot&, FRsError&);
    bool (*Clone)(const FRsValueContext&, const FRsValueSlot&, FRsValueSlot&, FRsError&);
    const FRsValueCodec* Element;
    const FRsValueCodec* Key;
};
```

- 标量、字符串、对象、结构体、容器、Optional 各自有唯一 codec；容器 codec 通过 `Element`/`Key` 指针组合，不构造虚对象。
- 内置 codec 表为静态常量或 `constinit` 初始化，按值/只读引用传递；不产生每调用堆分配、`TSharedPtr` 引用计数或 RTTI。
- 结构体/容器 codec 节点按 owner 归属到宿主或模块/entry arena：宿主共享 fallback arena、按模块 token 归属的 module arena、无 token 模块按 entry scope 归属的 entry arena；组合归属优先级为活动 entry scope 的 module token、调用方 owner token、entry scope id、宿主共享 fallback。模块卸载或 entry 失败回滚只释放对应 owner 的 arena，不影响其它仍加载模块；宿主 `Shutdown` 释放该宿主全部 arena，`ValueCodecResetRegistry` 保留 host-wide 兼容重置语义（该宿主共享及全部 module/entry arena）。
- 跨模块组合的生命周期规则：子 codec 所属 owner 存活期间可被引用；任一 owner 卸载后，访问或后续组合在成员归属校验后显式失败，不解引用过期指针。过期 codec 返回 `EResult::EntryFailed`（消息 `codec handle expired or owner module unloaded`），Rust 映射为 `ScriptErrorCode::Rejected`；元数据访问仅读取创建时缓存，不触碰宿主指针。
- 通用 codec/handle 与反射 cell 原语通过 additive keyed bindings 暴露（含 `ValueCodecComposeContainerOwned`、`ValueCodecComposeStructOwned`、`ValueCodecDescribe` 及 `ValueCodecReflection*`/`ValueCodecFrame*` 系列），不提升 ABI/协议版本或新增能力位；旧 `Bind_RsScript` per-kind 导出/绑定已按 P4-3 移除，`Build/Scripts/RurealLegacyPerKindBaseline.txt` 为零行基线，契约预检仅豁免非按类型注册/通用辅助入口并拒绝按类型行回归。
- 宿主根据 `FunctionDef`/`PropertyDef` 中的 `TypeRef` 选择 codec；如果 `TypeRef` 标为 `Unsupported`，注册期就拒绝，而不是调用时才发现没有实现。
- Rust 侧 `ScriptFfi` 与 C++ 侧 `FRsValueCodec` 都由 IR 生成/校验，双方对同一语义 kind 的理解必须一致（测试对拍）。

### 7.3 生成 C++ 胶水的落点

为了不改动 UBT 工作流：

- `RurealGlue` 导出 IR 到 `Intermediate/Rureal/Reflection/`（沿用现有布局）。
- `rureal-codegen` 增加 `render_cpp` 输出到 `Intermediate/Rureal/Generated/<Target>/<Module>/RurealGeneratedGlue.inl`，内容为生成描述符表与编译期常量。
- `Source/Rureal/Private/RsGeneratedGlue.cpp` 作为固定翻译单元 `#include "RurealGeneratedGlue.inl"`；`Rureal.Build.cs` 把生成的中间目录加入 `PrivateIncludePaths` 和 `ExternalDependencies`。
- 生成文件的 `abiFingerprint` 与 IR 匹配；不匹配时编译期 `static_assert` 或入口校验直接报错，避免旧生成文件与新 DLL 错配。
- 如果后续性能测量显示 indirection 成本明显，再为热点成员生成 per-function C++ thunk；框架预留入口，但第一阶段不生成大量 thunk，避免编译时间与二进制膨胀。
- Rust 侧生成代码长期应从字符串拼接迁移到 `quote`/`proc_macro2` 令牌或 AST 生成，再用 `prettyplease` 等内建格式化输出；这能消除标识符转义错误、格式漂移和对 `rustfmt` 外部进程的依赖，并使生成结果可作为快照稳定比较。
- 生成器应按目标/模块拆分输出文件，避免单个超大文件导致所有内容重复编译与格式化成本。

### 7.4 与现有 API 的兼容策略

| 旧能力 | 新路径 | 过渡方式 |
| --- | --- | --- |
| `get_property_number(id, name, kind)` | `PropertyHandle<T>` + `ScriptFfi` | 兼容层保留函数，内部转为 name→handle 缓存，标注 `deprecated` |
| `Path::new("Field")` | 生成代码直接持有句柄/路径常量 | 旧 `Path` 仅用于动态 fallback |
| `Bind_RsScript` per-kind exports | `FRsValueCodec` 注册表 + 通用 cell/container/delegate/path 入口 | 已退役：旧 per-kind 导出/绑定已移除并迁移到通用原语；零行基线与预检阻止按类型行回退；仅保留非按类型注册与通用辅助入口并被显式豁免 |
| `script_types.inl` 手填 traits | IR 生成 `TypeCapabilities` 与位掩码常量 | 由生成器统一输出 Rust/C++/C# 规则，不手改数字 |
| `UObj::from_id` / 公开 `ObjectPtr::raw()` | `UObj<T>` 拥有句柄 + `UObjView<T>` 借用视图 | 旧 API 迁入 `legacy` 并收窄为 `pub(crate)` 内部原语 |

## 8. ABI、能力与版本治理

### 8.1 单一清单生成

现状中 `script_types.inl`、`host_abi.inl`、`script_descriptors.inl`、`script_callbacks.inl`、`module_exports.inl`、`capabilities.inl` 已经采用共享清单生成 Rust/C++ 声明，这是正确基础，应继续保持并增强：

- 保留现有 `capabilities.inl` 作为**宿主/模块能力**清单（`TaskSchedulerV2`、`ModuleDependencies`、`StructuredErrors` 等）。
- 新协议能力通过同一清单显式协商（例如 `TypedHandles`、`DataCodecV2`、`ReflectionEpoch`），旧宿主或旧模块缺少能力位时走明确的兼容路径或拒绝加载，而不是靠版本号猜测。
- 新增 `type_capabilities.inl`（或由 IR 生成）作为**类型/成员能力**唯一定义。
- `rureal-sys/build.rs` 同时生成 Rust `TypeCapabilities` 常量/具名方法、C++ 头文件中的同名常量/方法、C# exporter 读取的规则表；
- 删除 `type_rules.rs` 中硬编码的 `traits & 32`、`& 4096`、`& 16384` 等数字，改成生成的具名接口（即使底层仍是位，也不再手写常数）；
- `RurealGlue/Exporter/TypeMapping.cs` 的 `256`/`512`/`64` 从同一份清单读取，不在 C# 里维护第二套数字。

### 8.2 ABI 指纹与校验

- IR 中的 `abiFingerprint` 由规范化内容计算：引擎身份、schema/IR 版本、descriptor 布局、host ABI 版本、能力清单内容、codegen 版本。
- 生成 Rust/C++ 代码中嵌入该指纹；模块加载与宿主表握手时校验，不一致要求整体重建，不允许部分替换。
- 新协议若改变宿主表或描述符布局，按 README 的契约同步提升 `host-abi`/`class-abi`/`type-abi`/`schema`/`IR` 版本并走完整迁移，不手改数字或绕过版本校验。
- 现有 README 的 ABI 迁移流程继续有效：升级 host、exporter、所有脚本 crate 一起进行；`ABI mismatch`/`descriptor ABI/size mismatch` 仍然是整体重建信号。
- 手写 `static_assert`/Rust 布局测试保留，但它们使用生成常量，避免与清单漂移。
- 过渡期 `rureal-ir` 可保留一个 `legacy` 适配器把 schema v2/IR v1 转换为当前 domain model；适配器只读旧格式并在生成报告中标记废弃，不允许旧字段结构渗透进新渲染器。

## 9. 所有权、空值与错误边界

### 9.1 对象引用

迁移前现状（初始诊断）：`UObj<T>` 同时承载拥有与借用（`owned: bool`），并暴露 `from_id`/`Default`/`Clone` 和 `ObjectPtr::raw()`；目标是把这些语义拆开（当前实现状态见实施计划 §10）：

```text
ObjectId                 内部身份（index + serial）；跨边界以 u64 表示，Rust 公共 API 不直接暴露
  │
  ├─ UObj<T>             拥有强引用的 RAII 句柄；构造时非空；无 Default；无隐式变空的 Clone
  ├─ UObjView<'a, T>     非拥有借用视图；生命周期绑定到宿主/调用作用域；不能超出对象属主存活
  ├─ WeakObjectPtr<T>    不阻止回收；升级为 UObj<T> 时显式处理已失效
  ├─ SoftObjectPtr<T>    未加载/软引用；解析返回 Result
  ├─ LazyObjectPtr<T>    延迟解析引用
  └─ SubclassOf<T>       类引用
```

约定：

- `UObj<T>` 是拥有句柄，不能静默变空：移除 `Default`；提供 `try_clone() -> ScriptResult<Self>`，不实现会吞掉失败的 `Clone`；`acquire(id) -> ScriptResult<Self>`，失败带上下文。
- `UObjView<T>`（或保留 `Base<T>` 作为脚本基类专用名称）用于非拥有借用；通过守卫/作用域约束存活期，避免把 `owned: bool` 当作运行时模式开关。
- `ObjectPtr` 退入内部，不公开 `raw()`；生成绑定接收类型化句柄而不是裸指针或裸 ID。
- 现有对象 ID 的 index+serial 校验保留；`is_valid()` 的语义明确为“此刻存活”，需要跨调用稳定性时使用拥有句柄。
- 标记类型 `marker::AActor` 只提供编译期类型提示，运行时类检查由生成的绑定/宿主检查完成；`UObjView<T>` 的方法入口仍校验宿主类型兼容性。
- 值类型中的对象字段（如 `FHitResult.actor`）不能一律升级为拥有句柄，否则会改变 UE GC 行为；迁移时按引擎语义显式选择短生命周期借用视图（绑定到值/调用作用域）或 `WeakObjectPtr<T>`。

### 9.2 借用与参数传递

- 参数传递区分 `ByValue`、`ByRef`、`ByObject`（与 gdext 的 `ArgPassing` 思路一致），由 `ScriptArg` 的关联类型决定。
- `RsArray<T>`、`RsMap<K, V>`、`RsSet<T>`、`String` 等在不需要复制时以借用 FFI 表示传参，返回值使用拥有表示。
- 脚本实例访问继续使用现有 occupancy 计数与借用保护，并由 `ReentrancyGuard` capability 约束重入；新 API 将其包装成守卫类型，避免用户拿到可越界的裸借用。
- 跨线程限制与 game-thread 调度保持现有规则；类型系统不暗示可任意跨线程访问。

### 9.3 错误与 panic

- Rust panic 继续在最外层动态库边界捕获并转为宿主错误，不穿过 C ABI。
- 转换/反射错误使用统一 `ScriptError`，通过宿主日志与结构化错误字段上报；新 API 不吞错。
- 生成代码禁止使用 `expect`/`unwrap` 表示可恢复的成员解析失败；生成器的静态检查确保只有不变量才允许 `expect`。
- 旧兼容层中可以保留默认返回，但必须记录一次警告并带 `deprecated` 标记，便于逐步迁移。

## 10. 文件与 crate 落点

| 目录/文件 | 变更内容 |
| --- | --- |
| `Rust/crates/rureal-ir/`（新增 crate） | IR domain model、版本化反序列化、校验器、规范化与 ABI 指纹计算；依赖 `serde`，被 codegen/测试/工具共享 |
| `Source/RurealGlue/Exporter/ReflectionExporter.cs` | 输出 `schemaVersion 3` / `irVersion 2`；规范路径、`TypeRef`、布局证明、能力、诊断、`abiFingerprint` 源数据 |
| `Source/RurealGlue/Exporter/ReflectionSpecs.cs` | 版本常量集中管理；与 codegen/`rureal-ir` 常量由生成契约同步 |
| `Source/RurealGlue/Exporter/TypeMapping.cs` | 从共享能力清单读取 traits，不在 C# 内保留数字常量；导出稳定 code/reason |
| `Rust/crates/rureal-codegen/src/model.rs` | 迁移或删除私有模型，改为使用 `rureal-ir` 类型；保留生成报告数据 |
| `Rust/crates/rureal-codegen/src/parse.rs` | 拆分反序列化（委托 `rureal-ir`）与渲染前转换；错误带来源文件/类型/成员定位 |
| `Rust/crates/rureal-codegen/src/generator.rs` | 校验流程、确定性排序、`RenderReport`（隔离项与原因）、可选 C++ 生成阶段 |
| `Rust/crates/rureal-codegen/src/render.rs` | 生成强类型引擎绑定：`ScriptType`/`ScriptFfi` 实现、`PropertyHandle`/`FunctionHandle` 常量、typed call plan；不再生成 `Path::new("...")` 热路径 |
| `Rust/crates/rureal-codegen/src/render_cpp.rs`（新增） | 生成 C++ 描述符表/codec 元数据与可选 thunk |
| `Rust/crates/rureal-codegen/src/format.rs`（可选） | 使用 `prettyplease` 或规范输出替代运行时调用 `rustfmt` 进程 |
| `Rust/crates/rureal-codegen/src/names.rs` | 只负责 Rust 标识符合法化/去重，不包含引擎路径推断 |
| `Rust/crates/rureal-macros/src/types.rs` | 删除 `engine_struct_path` / `engine_enum_path` / `object_type_path` / 前缀推断；改为引用生成 `ScriptType::PATH` 或生成查找 trait；无法映射时发出明确编译错误 |
| `Rust/crates/rureal-macros/src/property.rs` / `function.rs` | 展开为 `ScriptType` 约束与强类型描述符 builder，不直接拼裸指针/数组 |
| `Rust/crates/rureal-sys/script_types.inl` | 保留 wire tag/aliases；traits 数字迁出到 `type_capabilities.inl`；与 C++/C# 共享 |
| `Rust/crates/rureal-sys/capabilities.inl` | 继续作为宿主/模块能力单一来源；不混入类型能力 |
| `Rust/crates/rureal-sys/build.rs` | 生成能力常量/具名方法、ABI 指纹常量、C++ 所需声明 |
| `Rust/crates/rureal-sys/src/` | 增加与 `ScriptErrorCode` 对齐的稳定错误码/分类映射、`TypeId`/`PropertyId`/`FunctionId` 的 ABI 新类型；保留旧布局过渡常量 |
| `Rust/crates/rureal-core/src/error.rs` | 演进统一 `ScriptError` / `ScriptResult`；保留 `RurealError`/`RurealResult` 兼容转换；对接 `ERROR_CATEGORY_*`/`ERROR_CODE_*` |
| `Rust/crates/rureal-core/src/script/types.rs`（新增） | `ScriptType`、`ScriptFfi`、`ScriptShape`、`ScriptArg`、`ScriptReturn`、`ToScript`、`FromScript`；核心边界 sealed，值转换开放 |
| `Rust/crates/rureal-core/src/script/handle.rs`（新增） | `TypeId` + `ReflectionEpoch`、`PropertyHandle<T>`、`FunctionHandle`、`StructFieldHandle`、`ClassHandle` |
| `Rust/crates/rureal-core/src/script/convert.rs` | 改为基于 `PropertyHandle<T>` 与 `ScriptFfi` 的实现；新 API 返回 `ScriptResult`，旧函数迁入兼容模块 |
| `Rust/crates/rureal-core/src/script/access.rs` | 通用容器路径访问改为 codec/句柄驱动；动态路径显式区分 |
| `Rust/crates/rureal-core/src/script/value.rs` | `Path` 仅用于动态 fallback；增加 `ScriptValueRef`/`ScriptValue`，静态路径不再使用类型擦除表示 |
| `Rust/crates/rureal-core/src/binding/object.rs` | 拆分 `UObj<T>`（拥有、非空）与 `UObjView<T>`（借用）；移除 `Default`/隐式空 `Clone`；收窄 `from_id` |
| `Rust/crates/rureal-core/src/binding/engine.rs` | `FunctionLayout` 继续使用现有反射世代缓存，并接入统一句柄/`ReflectionEpoch`；按名查找移入 `dynamic` 模块；收窄 `ObjectPtr::raw()` |
| `Rust/crates/rureal-core/src/binding/binds.rs` | 增加新的 keyed 绑定解析；legacy 解析路径仅保留兼容 |
| `Source/Rureal/Private/Binds/Bind_RsScript.cpp` | 拆分出通用原语与 `FRsValueCodec` 注册表；per-kind 导出已移除，仅保留非按类型注册与通用辅助入口 |
| `Source/Rureal/Private/Types/` | 描述符校验、句柄注册表、codec arena 工厂；模块卸载清理 |
| `Source/Rureal/Private/RsGeneratedGlue.cpp`（新增） | 固定翻译单元包含生成 C++ 胶水 |
| `Source/Rureal/Rureal.Build.cs` | 加入 `Intermediate/Rureal/Generated` 私有包含路径与依赖 |
| `Rust/crates/rureal-engine/src/lib.rs` | 继续作为生成绑定的展示层，导出新生成符号与类型别名 |
| `Build/Scripts/` 发布契约与审查脚本 | 检查新的 schema/IR/ABI 指纹、禁止手改生成常量、检查生成的 C++ 来源 |
| `Docs/`、`README.md`、`Docs/Abi-Contract.zh-CN.md` | 同步更新行为、限制、迁移步骤与发布检查 |

## 11. 分阶段实施计划

每个阶段都要求现有测试持续通过，并在阶段末增加对应的负向测试与契约检查；不允许在未完成迁移时删除旧路径。

### 阶段 0：基线、护栏与现代工具链

交付：

- 为现有 177 项自动化测试和 Rust 测试记录基线；
- 为 codegen 引入快照测试（如 `insta`）与确定性输出检查，固定生成物基线；
- 为宏/类型约束引入编译失败测试（如 `trybuild`）；
- 为纯 Rust codec/转换单元测试引入属性测试（`proptest`）与可选 Miri 运行（不涉及真实 UE FFI 的部分）；
- 定义 `ScriptError` 错误分类表与 IR v2 字段草案（先在文档/测试 fixture 验证）。

退出条件：

- 当前测试全绿；生成器在输入不变时输出字节级稳定；
- 能检测旧 `schemaVersion`/`irVersion` 并给出迁移错误。

### 阶段 1：IR 单一真相源与消灭宏猜测

交付：

- 新增 `rureal-ir` crate；`RurealGlue` 导出 schema v3 / IR v2，包含规范路径、`TypeRef`、能力、布局证明、诊断；
- `rureal-codegen` 使用 `rureal-ir` 校验，遇到未知/冲突/不完整直接失败；
- `rureal-macros/src/types.rs` 删除路径推断表，改为从生成 `ScriptType::PATH`/类型元数据取身份；
- `type_rules.rs` 的 traits 数字和 `TypeMapping.cs` 的规则常量由共享清单生成；现有 `capabilities.inl` 保持职责分离；
- 新增生成/编译失败测试：未知类型、非 Engine 模块类型、错误布局、重复路径、旧版本拒绝。

退出条件：

- 全仓库没有按命名约定推引擎路径的代码；
- 任意未映射类型在 codegen 或编译期报错，且错误信息包含来源与期望；
- 现有绑定生成结果除类型化改动外与旧测试行为一致。

### 阶段 2：句柄化、错误显式化与对象语义收口

交付：

- 新增 `TypeId` + `ReflectionEpoch`、`PropertyHandle<T>`、`FunctionHandle`、`StructFieldHandle`；
- 注册/首次解析阶段完成成员查找并缓存；生成代码使用句柄，不再构造 `Path::new("...")`；
- `script/convert.rs` 与新 API 返回 `ScriptResult`；旧默认值行为移入 `legacy` 兼容层；
- `error.rs` 演进为统一 `ScriptError`，保留 `RurealError` 转换；复用现有结构化错误码/分类；
- 拆开 `UObj<T>` 与 `UObjView<T>`，移除拥有句柄的隐式空值行为；`ObjectPtr` 内部化；
- 增加句柄失效/世代变化/类型不匹配/对象所有权测试。

退出条件：

- 新生成路径无字符串成员查找（代码审查 + 测试断言 + 可选计数插桩）；
- 所有新 API 失败返回明确错误，生成代码无成员解析 panic；
- 旧脚本代码在兼容层下仍能编译和运行，现有测试通过。

### 阶段 3：trait 类型系统与 C++ codec 收口

交付：

- 实现 `ScriptType` / `ScriptFfi` / `ScriptShape` / `ScriptArg` / `ScriptReturn` / `ToScript` / `FromScript`；
- codegen 为所有支持类型生成 trait 实现与 `ScriptValueRef`/`ScriptValue` 桥接；
- C++ 侧引入数据导向 `FRsValueCodec` 注册表与通用原语入口，替换标量/字符串/对象/容器的主要 `Bind_RsScript` per-kind 导出；
- 对不支持的类型保持显式隔离原因，并在注册期拒绝或按 capability 降级；
- 生成 C++ 描述符表胶水并接入 `Rureal.Build.cs`；
- 清理生成器对 `rustfmt` 的外部进程依赖（改用内建格式化或固定依赖）。

退出条件：

- 覆盖标量、字符串、对象/类/接口/弱引用/软引用、枚举、结构体、数组/映射/集合、Optional 的双向编组矩阵测试全部通过；
- 生成代码与 C++ codec 对同一 IR 条目的能力判断一致（测试对拍）；
- 旧 C 导出标记为 legacy，契约检查不允许新增同类手写导出；
- 基准测试显示热路径无堆分配/引用计数退化。

### 阶段 4：所有权完全收口、ABI 指纹与清理

交付：

- 公开 API 中对象引用完全收口到 `UObj<T>` / `UObjView<T>` / `Option<UObj<T>>` / 弱引用/软引用类型；
- 引入生成的 ABI 指纹与完整能力清单，更新宿主握手、模块加载校验、发布契约与文档；
- 按 README 的 ABI 迁移流程移除旧兼容层与废弃导出（含 schema v2/IR v1 适配器）；
- 更新 `README.md`、`Docs/Abi-Contract.zh-CN.md` 与审查脚本。

退出条件：

- 所有平台目标按契约重新构建并通过自动化测试；
- 旧 ABI 明确拒绝并给出清晰迁移提示；
- 热重载/卸载生命周期测试通过，旧句柄不跨越 DLL 生命周期。

## 12. 测试与验收

### 12.1 生成器与 IR

- `rureal-ir` 单元测试：缺失字段、未知 kind、重复路径、非法嵌套、错误方向、布局证明冲突、abiFingerprint 不一致。
- 确定性测试：同一输入两次生成输出一致，成员排序稳定（按规范路径/名称/方向）。
- 快照测试：用 `insta` 或等价机制固定典型生成输出，变更需显式审阅。
- 负向生成测试：旧 schema/IR、未知类型、不支持能力必须失败且诊断包含源文件、类型、成员和原因码。
- 输出审计：生成文件不包含手写路径字符串解析；旧 `Path::new` 只允许出现在 `legacy`/dynamic fixture。

### 12.2 编译期类型约束

- 宏负向测试（`trybuild` 或等价编译失败测试）：使用未映射类型的 `#[uproperty]` / `#[ufunction]` 必须失败；错误提示指向需要标注的类型。
- 方向约束测试：`Out` 参数用于返回值、返回值使用借用参数类型等必须在编译期失败。
- 结构体镜像约束测试：不可镜像结构体不能被当作 blittable 参数/字段使用，除非显式经描述符路径。

### 12.3 运行时与宿主

- 编组矩阵：每种标量、字符串、对象/类/接口/弱/软引用、枚举、结构体、嵌套容器、Optional，在参数（值/引用/InOut/Out/ConstRef）、返回值、属性读写、结构体字段路径上的往返一致性；用 `proptest` 扩展随机嵌套/边界值。
- 错误路径：属性不存在、函数不存在、类型不匹配、已销毁对象、非法容器索引、反射绑定缺失，必须返回对应 `ScriptErrorCode`，不再返回零值。
- ABI 测试：Rust 布局测试、C++ `static_assert`、共享清单一致性测试、生成指纹测试。
- 纯 Rust codec/值转换单元测试可在 `cargo miri` 下运行，验证无未定义行为与对齐问题；涉及真实 UE FFI 的测试仍在 UE 自动化环境执行。
- UE 自动化：现有 177 项测试、Blueprint 编译/PIE smoke test、编辑器属性读写、脚本类继承、RPC、复制、field notify、热重载拒绝条件与模块卸载清理。
- 性能：记录主要调用路径的基准（如 `criterion` 或现有基准基础设施）；新路径不得引入显著回归；单次调用不得出现按名查找。

### 12.4 契约与发布

- 更新 `Test-RurealReleaseContract.ps1` 与审查脚本，检查：
  - schema/IR/ABI 版本与生成清单一致；
  - 新生成代码/描述符来源可追溯；
  - 已移除旧导出/旧路径没有残留；
  - 文档中的契约表与源码一致。
- 每次 ABI 变更按 README 的“停止并备份 → 隔离旧输出 → 单目标重建 → 生成构建部署 → 回收前检查”执行。

## 13. 风险与缓解

| 风险 | 影响 | 缓解 |
| --- | --- | --- |
| 迁移范围大，旧功能回归 | 脚本项目无法构建或运行 | 分阶段 + 兼容层 + 每阶段全量测试与基线对比 |
| trait 抽象过度，API 难用/编译错误难读 | 用户学习成本上升，编译时间增加 | 限定四组 trait 职责、sealed、生成实现；用 `#[diagnostic::on_unimplemented]` 改善错误提示；避免公开内部泛型约束 |
| 热重载生命周期错误 | 旧句柄悬空/跨 DLL 使用 | 句柄绑定 `ReflectionEpoch` 与会话；宿主清理表；专门的重载测试 |
| 生成代码膨胀或编译变慢 | 编辑器/脚本构建体验下降 | 按目标/模块拆分生成文件；C++ 优先描述符/函数表，热点 thunk 按测量结果开启；移除不必要格式化进程 |
| IR 与宿主能力判断漂移 | 注册成功但调用失败 | 共享能力清单、生成指纹、Rust/C++ 对拍测试、注册期严格校验 |
| 破坏旧模块兼容 | 用户升级成本 | 严格 schema/IR/ABI 升级与加载拒绝提示；保留一个过渡版本的兼容层，按发布检查删除 |
| 数据导向 codec 组合错误 | 容器/结构体编组静默错误 | 注册期校验 codec 树完整性；矩阵测试 + 属性测试 + 对小/空/嵌套边界显式断言 |
| UHT 版本或引擎升级差异 | 类型/布局证明错误 | 导出器内保留 UHT 类型分类的唯一入口，IR 携带引擎身份与指纹；对不在白名单的布局失败而非猜测 |
| `UObj` 语义拆分的迁移成本 | 现有用户代码大面积改动 | 阶段 2 引入新类型别名与兼容转换；生成绑定先切换，公共 API 在阶段 4 完成移除 |

## 14. 开放问题与待决策

1. **C++ 热路径调用形态**：先使用“描述符 + 数据导向 codec + 通用执行器”，是否在性能不满足时为特定函数生成 C++ thunk？建议保留入口并在阶段 3 基准后决定。
2. **`TypeId` 分配方**：由宿主注册时分配并与 `ReflectionEpoch` 绑定；跨模块身份始终以规范路径为键。是否需要把 `TypeId` 暴露为轻量 `Copy` 句柄（类似 gdext `ClassId`）需在阶段 2 结合跨模块引用场景确认。
3. **旧兼容层保留时长**：建议保留至下一稳定发布窗口，覆盖一次完整构建/打包/热重载验证后再按 ABI 流程移除。
4. **结构体 POD 转换**：是否引入 `bytemuck`/`zerocopy` 作为可选依赖，还是保留现有布局测试 + 生成代码安全封装？建议先完成布局证明与测试，再按收益评估引入。
5. **`ScriptValue` 的去留**：建议长期保留作为动态边界类型，但禁止静态生成代码直接构造它，避免回到类型擦除热路径。
6. **生成代码分片粒度**：按模块、按类还是按类型生成独立文件，需要结合编译时间与增量构建结果评估。

## 15. 总结

本方案的短期收益是消除猜测与静默失败；中期收益是让类型、属性、函数的查找与编组集中在生成期和注册期；长期收益是让 Rureal 的 Rust/C++ 边界由**强类型描述 + 生成代码 + 显式错误边界 + 数据导向 codec**支撑，而不是依赖持续维护的手写表和约定。

实施顺序应始终坚持：先拥有唯一真相源，再替换热路径，最后收口所有权与清理旧 ABI；每一步都以现有测试、负向测试和生成物契约作为门禁。

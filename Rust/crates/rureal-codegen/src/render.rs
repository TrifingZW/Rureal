//! 为生成的绑定渲染 Rust 源码。
//!
//! 本模块按职责拆分：`types` 负责类型、成员与安全校验，`stats` 提供统计与
//! 隔离布局常量，`module` 负责 P1 隔离的按类型文件布局输出，`workspace`
//! 负责工作区按类型文件布局输出。渲染层把校验后仍可表达的成员转换为
//! Rust；不可表达的签名不进调用帧，但类、结构体或属性中的其余成员仍会生成。

mod module;
mod stats;
mod types;
pub(crate) mod workspace;

#[allow(unused_imports)]
use std::collections::{BTreeMap, BTreeSet};
#[allow(unused_imports)]
use std::fmt::Write as _;

#[allow(unused_imports)]
use crate::analysis::log_unsupported;
#[allow(unused_imports)]
use crate::fingerprint::{CODEGEN_VERSION, DESCRIPTOR_ABI_VERSION, HOST_ABI_VERSION};
#[allow(unused_imports)]
use crate::model::{
    CallSpace, ClassDef, DefaultValue, DelegateKind, EnumDef, FUNC_DELEGATE, FUNC_EVENT,
    FUNC_HAS_OUT_PARMS, FUNC_NATIVE, FUNC_NET, FUNC_NET_CLIENT, FUNC_NET_MULTICAST,
    FUNC_NET_REQUEST, FUNC_NET_RESPONSE, FUNC_NET_SERVER, FUNC_NET_TARGETS, FUNC_NETWORK,
    FUNC_STATIC, FunctionDef, FunctionKind, ParamDef, ParamDirection, PropertyDef, StructDef,
    TypeName, TypeRef, TypedThunkAdapter,
};
#[allow(unused_imports)]
use crate::names::{
    TypeNames, snake_case, strip_bool_prefix, strip_function_prefix, strip_type_prefix,
    unique_ident,
};
#[allow(unused_imports)]
use crate::typed_thunk;
#[allow(unused_imports)]
use rureal_ir::{IR_VERSION, SCHEMA_VERSION};

#[allow(unused_imports)]
pub(crate) use module::{LayoutFile, SplitRender, TypeFileEntry, render_split_with_stats};
#[allow(unused_imports)]
pub(crate) use stats::{RenderStats, render_abi_constants};
#[allow(unused_imports)]
pub(crate) use workspace::{
    ExtensionRender, FacadeModuleExport, RootAliasConflict, RootAliasPlan, WorkspaceModuleLayout,
    WorkspacePrepared, WorkspaceType, plan_root_aliases, prepare_workspace_split,
    render_workspace_sources,
};

#[cfg(test)]
pub(crate) use stats::TEST_ABI_FINGERPRINT;
#[allow(unused_imports)]
pub(crate) use types::*;

#[cfg(test)]
#[path = "render_tests.rs"]
mod tests;

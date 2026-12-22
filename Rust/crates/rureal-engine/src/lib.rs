//! 由 UHT 反射 JSON 生成的引擎绑定。
//!
//! 在 UBT 构建写出 `Intermediate/Rureal/Reflection/*.rureal.json` 之后，
//! 使用 `cargo xtask generate` 重新生成；不做手工编辑。
//!
//! 需要额外运算的值类型在 `math`/`plane`/`transform` 中为生成的镜像补齐方法。

#[allow(
    non_camel_case_types,
    non_snake_case,
    non_upper_case_globals,
    dead_code,
    unused_variables,
    clippy::all
)]
mod generated {
    include!(concat!(env!("OUT_DIR"), "/generated.rs"));
}

pub mod fastpath;
pub mod hit_result;
pub mod input;
pub mod math;
pub mod plane;
#[cfg(test)]
mod test_support;
pub mod transform;

pub use generated::*;
pub use hit_result::{ETraceTypeQuery, FHitResult, FLatentActionInfo, UPhysicalMaterial};
pub use input::{EInputActionValueType, FInputActionValue};
pub use transform::FTransform;

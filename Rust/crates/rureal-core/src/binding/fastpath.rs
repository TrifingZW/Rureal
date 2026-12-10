//! 高频引擎读取函数的直接绑定。
//!
//! 这些绑定是可选的；宿主未提供时返回 `None`；调用方可选择独立的反射 API。

use std::sync::OnceLock;

use crate::binding::binds::{KeyedBinding, keyed::Bind_URurealFastPath};
use crate::binding::engine::ObjectPtr;

type ActorVectorFn = Bind_URurealFastPath::GetActorLocationFn;

fn resolve(binding: KeyedBinding<ActorVectorFn>, name: &str) -> Option<ActorVectorFn> {
    let result = binding.resolve_optional();
    if result.is_none() {
        crate::log_warn(&format!("fastpath binding missing: Bind_URurealFastPath.{name}"));
    }
    result
}

fn invoke(function: Option<ActorVectorFn>, object: ObjectPtr) -> Option<(f64, f64, f64)> {
    let function = function?;
    let (mut x, mut y, mut z) = (0.0, 0.0, 0.0);
    // SAFETY: 宿主返回的对象指针在调用期间有效；输出指针指向本地变量。
    if unsafe { function(object.raw(), &mut x, &mut y, &mut z) } {
        Some((x, y, z))
    } else {
        None
    }
}

/// 直接读取 Actor 位置；绑定缺失或失败时返回 `None`。
pub fn actor_location(object: ObjectPtr) -> Option<(f64, f64, f64)> {
    static FUNCTION: OnceLock<Option<ActorVectorFn>> = OnceLock::new();
    invoke(
        *FUNCTION
            .get_or_init(|| resolve(Bind_URurealFastPath::GetActorLocation, "GetActorLocation")),
        object,
    )
}

/// 直接读取 Actor 旋转；返回 `(pitch, yaw, roll)`。
pub fn actor_rotation(object: ObjectPtr) -> Option<(f64, f64, f64)> {
    static FUNCTION: OnceLock<Option<ActorVectorFn>> = OnceLock::new();
    invoke(
        *FUNCTION
            .get_or_init(|| resolve(Bind_URurealFastPath::GetActorRotation, "GetActorRotation")),
        object,
    )
}

/// 直接读取 Actor 缩放。
pub fn actor_scale3d(object: ObjectPtr) -> Option<(f64, f64, f64)> {
    static FUNCTION: OnceLock<Option<ActorVectorFn>> = OnceLock::new();
    invoke(
        *FUNCTION.get_or_init(|| resolve(Bind_URurealFastPath::GetActorScale3D, "GetActorScale3D")),
        object,
    )
}

/// 直接读取 Actor 速度。
pub fn actor_velocity(object: ObjectPtr) -> Option<(f64, f64, f64)> {
    static FUNCTION: OnceLock<Option<ActorVectorFn>> = OnceLock::new();
    invoke(
        *FUNCTION.get_or_init(|| resolve(Bind_URurealFastPath::GetVelocity, "GetVelocity")),
        object,
    )
}

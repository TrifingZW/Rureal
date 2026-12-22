//! 显式 Actor 读取，不替换生成的方法。默认 [`Mode::Reflected`]；只有调用者选择
//! [`Mode::PreferDirect`] 才尝试直绑并允许同语义回退。使用原 ID，不从裸指针重建身份。
//!
//! 基准必须分别比较未启用直绑的通用路径和 [`Route::Direct`] 命中；
//! [`Route::is_fallback`] 为真的样本属于通用路径，不能算作快路收益。
//! [`Stats::saturating_since`] 只用于计时区间外的观测，不改变调用语义。

use crate::{FRotator, FVector};
pub use rureal_core::fastpath::{
    ActorGetter, Mode, Read, ReadError, Route, Stats, read_actor, stats,
};
use rureal_core::{WeakObjectPtr, api::marker};

/// 与 [`crate::FHitResult::actor`] 同型，非拥有并保留原始对象 ID；类型标记不能替代宿主的 Actor 检查。
pub type ActorHandle = WeakObjectPtr<marker::AActor>;

/// 读取世界坐标，保留实际命中路径。
pub fn actor_location(actor: &ActorHandle, mode: Mode) -> Result<Read<FVector>, ReadError> {
    read_actor(actor.id(), ActorGetter::Location, mode)
        .map(|read| read.map(|(x, y, z)| FVector::new(x, y, z)))
}

/// 读取世界旋转（度），不对角度做额外归一化。
pub fn actor_rotation(actor: &ActorHandle, mode: Mode) -> Result<Read<FRotator>, ReadError> {
    read_actor(actor.id(), ActorGetter::Rotation, mode)
        .map(|read| read.map(|(pitch, yaw, roll)| FRotator::new(pitch, yaw, roll)))
}

/// 读取世界缩放。
pub fn actor_scale3d(actor: &ActorHandle, mode: Mode) -> Result<Read<FVector>, ReadError> {
    read_actor(actor.id(), ActorGetter::Scale3D, mode)
        .map(|read| read.map(|(x, y, z)| FVector::new(x, y, z)))
}

/// 读取速度；子类的虚调用需使用通用帧或允许回退。
pub fn actor_velocity(actor: &ActorHandle, mode: Mode) -> Result<Read<FVector>, ReadError> {
    read_actor(actor.id(), ActorGetter::Velocity, mode)
        .map(|read| read.map(|(x, y, z)| FVector::new(x, y, z)))
}

#[cfg(test)]
mod tests {
    use crate::{FRotator, FVector, fastpath};
    use rureal_core::{WeakObjectPtr, api::marker, fastpath as binding};

    // 固定公开入口和 core 类型的对应关系，不能把同宽的旋转与向量互换。
    type Accessor<T> = fn(
        &WeakObjectPtr<marker::AActor>,
        binding::Mode,
    ) -> Result<binding::Read<T>, binding::ReadError>;
    const _: Accessor<FVector> = fastpath::actor_location;
    const _: Accessor<FRotator> = fastpath::actor_rotation;
    const _: Accessor<FVector> = fastpath::actor_scale3d;
    const _: Accessor<FVector> = fastpath::actor_velocity;

    #[test]
    fn public_handle_preserves_the_serial_and_direct_reads_are_opt_in() {
        let id = (23_u64 << 32) | 7;
        let actor = fastpath::ActorHandle::from_id(id);
        assert_eq!(actor.id(), id);
        assert_eq!(fastpath::Mode::default(), binding::Mode::Reflected);
    }
}

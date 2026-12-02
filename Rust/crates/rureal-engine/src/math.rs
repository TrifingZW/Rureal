//! 引擎数学类型的运算与几何辅助。
//!
//! 生成的镜像结构体只负责内存布局；本模块为它们补齐 `gdext` 风格的运算符、
//! 向量几何、旋转组合与颜色运算，使脚本无需再通过反射调用完成基础数学。

use core::ops::{Add, AddAssign, Div, DivAssign, Mul, MulAssign, Neg, Sub, SubAssign};

use crate::{FLinearColor, FQuat, FRotator, FVector, FVector2D};

impl FVector {
    /// 零向量。
    pub const ZERO: Self = Self::new(0.0, 0.0, 0.0);
    /// 全一分量。
    pub const ONE: Self = Self::new(1.0, 1.0, 1.0);
    /// 世界前向轴。
    pub const FORWARD: Self = Self::new(1.0, 0.0, 0.0);
    /// 世界右向轴。
    pub const RIGHT: Self = Self::new(0.0, 1.0, 0.0);
    /// 世界上向轴。
    pub const UP: Self = Self::new(0.0, 0.0, 1.0);

    /// 构造向量。
    pub const fn new(x: f64, y: f64, z: f64) -> Self {
        Self {
            x,
            y,
            z,
        }
    }

    /// 与另一个向量的点积。
    pub fn dot(self, other: Self) -> f64 {
        self.x * other.x + self.y * other.y + self.z * other.z
    }

    /// 与另一个向量的叉积。
    pub fn cross(self, other: Self) -> Self {
        Self::new(
            self.y * other.z - self.z * other.y,
            self.z * other.x - self.x * other.z,
            self.x * other.y - self.y * other.x,
        )
    }

    /// 长度的平方。
    pub fn length_squared(self) -> f64 {
        self.dot(self)
    }

    /// 向量长度。
    pub fn length(self) -> f64 {
        self.length_squared().sqrt()
    }

    /// 到另一个点的距离。
    pub fn distance(self, other: Self) -> f64 {
        (self - other).length()
    }

    /// 到另一个点的距离平方。
    pub fn distance_squared(self, other: Self) -> f64 {
        (self - other).length_squared()
    }

    /// 单位化向量；零向量返回零向量。
    pub fn normalized(self) -> Self {
        let length = self.length();
        if length > f64::EPSILON {
            self / length
        } else {
            Self::ZERO
        }
    }

    /// 向量是否接近零。
    pub fn is_near_zero(self) -> bool {
        self.length_squared() < f64::EPSILON
    }

    /// 逐分量最小值。
    pub fn min(self, other: Self) -> Self {
        Self::new(self.x.min(other.x), self.y.min(other.y), self.z.min(other.z))
    }

    /// 逐分量最大值。
    pub fn max(self, other: Self) -> Self {
        Self::new(self.x.max(other.x), self.y.max(other.y), self.z.max(other.z))
    }

    /// 逐分量绝对值。
    pub fn abs(self) -> Self {
        Self::new(self.x.abs(), self.y.abs(), self.z.abs())
    }

    /// 线性插值。
    pub fn lerp(self, other: Self, alpha: f64) -> Self {
        self + (other - self) * alpha
    }

    /// 把向量投影到另一个方向上。
    pub fn projected_on(self, direction: Self) -> Self {
        let normal = direction.normalized();
        normal * self.dot(normal)
    }

    /// 逐分量乘积。
    pub fn component_mul(self, other: Self) -> Self {
        Self::new(self.x * other.x, self.y * other.y, self.z * other.z)
    }
}

impl Add for FVector {
    type Output = Self;

    fn add(self, other: Self) -> Self {
        Self::new(self.x + other.x, self.y + other.y, self.z + other.z)
    }
}

impl Sub for FVector {
    type Output = Self;

    fn sub(self, other: Self) -> Self {
        Self::new(self.x - other.x, self.y - other.y, self.z - other.z)
    }
}

impl Mul<f64> for FVector {
    type Output = Self;

    fn mul(self, scale: f64) -> Self {
        Self::new(self.x * scale, self.y * scale, self.z * scale)
    }
}

impl Mul<FVector> for f64 {
    type Output = FVector;

    fn mul(self, value: FVector) -> FVector {
        value * self
    }
}

impl Div<f64> for FVector {
    type Output = Self;

    fn div(self, scale: f64) -> Self {
        Self::new(self.x / scale, self.y / scale, self.z / scale)
    }
}

impl Neg for FVector {
    type Output = Self;

    fn neg(self) -> Self {
        Self::new(-self.x, -self.y, -self.z)
    }
}

impl AddAssign for FVector {
    fn add_assign(&mut self, other: Self) {
        *self = *self + other;
    }
}

impl SubAssign for FVector {
    fn sub_assign(&mut self, other: Self) {
        *self = *self - other;
    }
}

impl MulAssign<f64> for FVector {
    fn mul_assign(&mut self, scale: f64) {
        *self = *self * scale;
    }
}

impl DivAssign<f64> for FVector {
    fn div_assign(&mut self, scale: f64) {
        *self = *self / scale;
    }
}

impl FVector2D {
    /// 零向量。
    pub const ZERO: Self = Self::new(0.0, 0.0);
    /// 全一分量。
    pub const ONE: Self = Self::new(1.0, 1.0);

    /// 构造二维向量。
    pub const fn new(x: f64, y: f64) -> Self {
        Self {
            x,
            y,
        }
    }

    /// 与另一个向量的点积。
    pub fn dot(self, other: Self) -> f64 {
        self.x * other.x + self.y * other.y
    }

    /// 二维叉积的标量结果。
    pub fn cross(self, other: Self) -> f64 {
        self.x * other.y - self.y * other.x
    }

    /// 长度的平方。
    pub fn length_squared(self) -> f64 {
        self.dot(self)
    }

    /// 向量长度。
    pub fn length(self) -> f64 {
        self.length_squared().sqrt()
    }

    /// 到另一个点的距离。
    pub fn distance(self, other: Self) -> f64 {
        (self - other).length()
    }

    /// 单位化向量；零向量返回零向量。
    pub fn normalized(self) -> Self {
        let length = self.length();
        if length > f64::EPSILON {
            self / length
        } else {
            Self::ZERO
        }
    }

    /// 逐分量最小值。
    pub fn min(self, other: Self) -> Self {
        Self::new(self.x.min(other.x), self.y.min(other.y))
    }

    /// 逐分量最大值。
    pub fn max(self, other: Self) -> Self {
        Self::new(self.x.max(other.x), self.y.max(other.y))
    }

    /// 线性插值。
    pub fn lerp(self, other: Self, alpha: f64) -> Self {
        self + (other - self) * alpha
    }
}

impl Add for FVector2D {
    type Output = Self;

    fn add(self, other: Self) -> Self {
        Self::new(self.x + other.x, self.y + other.y)
    }
}

impl Sub for FVector2D {
    type Output = Self;

    fn sub(self, other: Self) -> Self {
        Self::new(self.x - other.x, self.y - other.y)
    }
}

impl Mul<f64> for FVector2D {
    type Output = Self;

    fn mul(self, scale: f64) -> Self {
        Self::new(self.x * scale, self.y * scale)
    }
}

impl Div<f64> for FVector2D {
    type Output = Self;

    fn div(self, scale: f64) -> Self {
        Self::new(self.x / scale, self.y / scale)
    }
}

impl Neg for FVector2D {
    type Output = Self;

    fn neg(self) -> Self {
        Self::new(-self.x, -self.y)
    }
}

impl FRotator {
    /// 零旋转。
    pub const ZERO: Self = Self::new(0.0, 0.0, 0.0);

    /// 构造旋转（俯仰、偏航、翻滚，单位为度）。
    pub const fn new(pitch: f64, yaw: f64, roll: f64) -> Self {
        Self {
            pitch,
            yaw,
            roll,
        }
    }

    /// 将各分量卷绕到 `[-180, 180]`。
    pub fn normalized(self) -> Self {
        Self::new(wrap_degrees(self.pitch), wrap_degrees(self.yaw), wrap_degrees(self.roll))
    }

    /// 是否为零旋转。
    pub fn is_zero(self) -> bool {
        self.pitch == 0.0 && self.yaw == 0.0 && self.roll == 0.0
    }

    /// 转换为四元数。
    pub fn to_quat(self) -> FQuat {
        FQuat::from_rotator(self)
    }
}

fn wrap_degrees(angle: f64) -> f64 {
    let wrapped = angle.rem_euclid(360.0);
    if wrapped > 180.0 {
        wrapped - 360.0
    } else {
        wrapped
    }
}

impl Add for FRotator {
    type Output = Self;

    fn add(self, other: Self) -> Self {
        Self::new(self.pitch + other.pitch, self.yaw + other.yaw, self.roll + other.roll)
    }
}

impl Sub for FRotator {
    type Output = Self;

    fn sub(self, other: Self) -> Self {
        Self::new(self.pitch - other.pitch, self.yaw - other.yaw, self.roll - other.roll)
    }
}

impl Mul<f64> for FRotator {
    type Output = Self;

    fn mul(self, scale: f64) -> Self {
        Self::new(self.pitch * scale, self.yaw * scale, self.roll * scale)
    }
}

impl Div<f64> for FRotator {
    type Output = Self;

    fn div(self, scale: f64) -> Self {
        Self::new(self.pitch / scale, self.yaw / scale, self.roll / scale)
    }
}

impl Neg for FRotator {
    type Output = Self;

    fn neg(self) -> Self {
        Self::new(-self.pitch, -self.yaw, -self.roll)
    }
}

impl FQuat {
    /// 单位四元数。
    pub const IDENTITY: Self = Self::new(0.0, 0.0, 0.0, 1.0);

    /// 构造四元数。
    pub const fn new(x: f64, y: f64, z: f64, w: f64) -> Self {
        Self {
            x,
            y,
            z,
            w,
        }
    }

    /// 共轭四元数。
    pub fn conjugate(self) -> Self {
        Self::new(-self.x, -self.y, -self.z, self.w)
    }

    /// 四元数长度。
    pub fn length(self) -> f64 {
        (self.x * self.x + self.y * self.y + self.z * self.z + self.w * self.w).sqrt()
    }

    /// 单位化四元数；零四元数返回单位四元数。
    pub fn normalized(self) -> Self {
        let length = self.length();
        if length > f64::EPSILON {
            Self::new(self.x / length, self.y / length, self.z / length, self.w / length)
        } else {
            Self::IDENTITY
        }
    }

    /// 逆四元数。
    pub fn inverse(self) -> Self {
        let length_squared = self.x * self.x + self.y * self.y + self.z * self.z + self.w * self.w;
        if length_squared <= f64::EPSILON {
            return Self::IDENTITY;
        }

        let inverse_length_squared = 1.0 / length_squared;
        Self::new(
            -self.x * inverse_length_squared,
            -self.y * inverse_length_squared,
            -self.z * inverse_length_squared,
            self.w * inverse_length_squared,
        )
    }

    /// 按四元数旋转向量。
    pub fn rotate_vector(self, vector: FVector) -> FVector {
        let axis = FVector::new(self.x, self.y, self.z);
        let doubled_cross = axis.cross(vector) * 2.0;
        vector + doubled_cross * self.w + axis.cross(doubled_cross)
    }

    /// 从欧拉旋转构造四元数。
    pub fn from_rotator(rotator: FRotator) -> Self {
        let half_pitch = rotator.pitch.to_radians() * 0.5;
        let half_yaw = rotator.yaw.to_radians() * 0.5;
        let half_roll = rotator.roll.to_radians() * 0.5;

        let (sp, cp) = half_pitch.sin_cos();
        let (sy, cy) = half_yaw.sin_cos();
        let (sr, cr) = half_roll.sin_cos();

        Self::new(
            cr * sp * sy - sr * cp * cy,
            -cr * sp * cy - sr * cp * sy,
            cr * cp * sy - sr * sp * cy,
            cr * cp * cy + sr * sp * sy,
        )
    }

    /// 转换为欧拉旋转。
    pub fn to_rotator(self) -> FRotator {
        let quaternion = self.normalized();
        let (x, y, z, w) = (quaternion.x, quaternion.y, quaternion.z, quaternion.w);
        let singularity = z * x - w * y;
        let yaw_y = 2.0 * (w * z + x * y);
        let yaw_x = 1.0 - 2.0 * (y * y + z * z);

        if singularity < -0.499_999_5 {
            FRotator::new(-90.0, wrap_degrees(-2.0 * f64::atan2(x, w).to_degrees()), 0.0)
        } else if singularity > 0.499_999_5 {
            FRotator::new(90.0, wrap_degrees(2.0 * f64::atan2(x, w).to_degrees()), 0.0)
        } else {
            FRotator::new(
                (2.0 * singularity).clamp(-1.0, 1.0).asin().to_degrees(),
                f64::atan2(yaw_y, yaw_x).to_degrees(),
                f64::atan2(-2.0 * (w * x + y * z), 1.0 - 2.0 * (x * x + y * y)).to_degrees(),
            )
        }
    }
}

impl Mul for FQuat {
    type Output = Self;

    fn mul(self, other: Self) -> Self {
        Self::new(
            self.w * other.x + self.x * other.w + self.y * other.z - self.z * other.y,
            self.w * other.y - self.x * other.z + self.y * other.w + self.z * other.x,
            self.w * other.z + self.x * other.y - self.y * other.x + self.z * other.w,
            self.w * other.w - self.x * other.x - self.y * other.y - self.z * other.z,
        )
    }
}

impl Mul<FVector> for FQuat {
    type Output = FVector;

    fn mul(self, vector: FVector) -> FVector {
        self.rotate_vector(vector)
    }
}

impl Neg for FQuat {
    type Output = Self;

    fn neg(self) -> Self {
        Self::new(-self.x, -self.y, -self.z, -self.w)
    }
}

impl FLinearColor {
    /// 黑色。
    pub const BLACK: Self = Self::new(0.0, 0.0, 0.0, 1.0);
    /// 白色。
    pub const WHITE: Self = Self::new(1.0, 1.0, 1.0, 1.0);
    /// 透明。
    pub const TRANSPARENT: Self = Self::new(0.0, 0.0, 0.0, 0.0);

    /// 构造颜色。
    pub const fn new(r: f32, g: f32, b: f32, a: f32) -> Self {
        Self {
            r,
            g,
            b,
            a,
        }
    }

    /// 替换透明度。
    pub const fn with_alpha(self, alpha: f32) -> Self {
        Self {
            r: self.r,
            g: self.g,
            b: self.b,
            a: alpha,
        }
    }

    /// 逐分量乘积。
    pub fn component_mul(self, other: Self) -> Self {
        Self::new(self.r * other.r, self.g * other.g, self.b * other.b, self.a * other.a)
    }

    /// 线性插值。
    pub fn lerp(self, other: Self, alpha: f32) -> Self {
        self + (other - self) * alpha
    }

    /// 感知亮度。
    pub fn luminance(self) -> f32 {
        0.299 * self.r + 0.587 * self.g + 0.114 * self.b
    }
}

impl Add for FLinearColor {
    type Output = Self;

    fn add(self, other: Self) -> Self {
        Self::new(self.r + other.r, self.g + other.g, self.b + other.b, self.a + other.a)
    }
}

impl Sub for FLinearColor {
    type Output = Self;

    fn sub(self, other: Self) -> Self {
        Self::new(self.r - other.r, self.g - other.g, self.b - other.b, self.a - other.a)
    }
}

impl Mul<f32> for FLinearColor {
    type Output = Self;

    fn mul(self, scale: f32) -> Self {
        Self::new(self.r * scale, self.g * scale, self.b * scale, self.a * scale)
    }
}

impl Div<f32> for FLinearColor {
    type Output = Self;

    fn div(self, scale: f32) -> Self {
        Self::new(self.r / scale, self.g / scale, self.b / scale, self.a / scale)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vector_is(value: FVector, expected: FVector) -> bool {
        (value - expected).length() < 1.0e-9
    }

    #[test]
    fn vector_geometry_matches_expected_results() {
        let a = FVector::new(1.0, 2.0, 3.0);
        let b = FVector::new(4.0, 5.0, 6.0);

        assert!(vector_is(a + b, FVector::new(5.0, 7.0, 9.0)));
        assert!(vector_is(b - a, FVector::new(3.0, 3.0, 3.0)));
        assert!((a.dot(b) - 32.0).abs() < 1.0e-9);
        assert!(vector_is(FVector::FORWARD.cross(FVector::RIGHT), FVector::UP));
        assert!((FVector::new(3.0, 4.0, 0.0).length() - 5.0).abs() < 1.0e-9);
        assert!(vector_is(
            FVector::new(0.0, 5.0, 0.0).projected_on(FVector::FORWARD),
            FVector::ZERO
        ));
    }

    #[test]
    fn rotations_wrap_into_canonical_range() {
        let rotation = FRotator::new(370.0, -190.0, 540.0).normalized();
        assert!((rotation.pitch - 10.0).abs() < 1.0e-9);
        assert!((rotation.yaw - 170.0).abs() < 1.0e-9);
        assert!((rotation.roll - 180.0).abs() < 1.0e-9);
    }

    #[test]
    fn quaternion_round_trips_rotator() {
        for rotator in [
            FRotator::new(10.0, 20.0, 30.0),
            FRotator::new(0.0, 90.0, 0.0),
            FRotator::new(-45.0, 180.0, 15.0),
        ] {
            let round_trip = FQuat::from_rotator(rotator).to_rotator().normalized();
            let expected = rotator.normalized();
            assert!((round_trip.pitch - expected.pitch).abs() < 1.0e-6);
            assert!((round_trip.yaw - expected.yaw).abs() < 1.0e-6);
            assert!((round_trip.roll - expected.roll).abs() < 1.0e-6);
        }
    }

    #[test]
    fn quaternion_rotation_preserves_length() {
        let axis = FVector::UP;
        let half_angle = core::f64::consts::FRAC_PI_4;
        let rotation = FQuat::new(
            axis.x * half_angle.sin(),
            axis.y * half_angle.sin(),
            axis.z * half_angle.sin(),
            half_angle.cos(),
        );

        let rotated = rotation * FVector::FORWARD;
        assert!((rotated.length() - 1.0).abs() < 1.0e-9);
        assert!(vector_is(rotated, FVector::RIGHT));
        assert!(vector_is(
            (rotation * rotation.conjugate()).rotate_vector(FVector::FORWARD),
            FVector::FORWARD
        ));
    }

    #[test]
    fn color_operations_are_component_wise() {
        let color = FLinearColor::new(0.2, 0.4, 0.6, 1.0);
        let scaled = color * 2.0;
        assert!((scaled.r - 0.4).abs() < 1.0e-6);
        assert!((scaled.g - 0.8).abs() < 1.0e-6);
        assert!((scaled.b - 1.2).abs() < 1.0e-6);
        assert!((FLinearColor::WHITE.luminance() - 1.0).abs() < 1.0e-6);
        assert!((FLinearColor::TRANSPARENT.with_alpha(0.5).a - 0.5).abs() < 1.0e-6);
    }
}

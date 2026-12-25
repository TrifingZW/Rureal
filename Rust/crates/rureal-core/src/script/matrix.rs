//! `FMatrix` 与 `FMatrix44f` 的反射包装。
//!
//! 引擎以四个平面表示 4x4 矩阵；本模块保留平面布局，按字段名称同步，并提供
//! 矩阵乘法、转置、行列式、求逆与向量变换。

use core::ffi::c_char;
use core::ops::Mul;

use rureal_sys as sys;

use crate::script::class::StructSync;
use crate::script::dynamic;
use crate::script::structure::{ScriptStructBlittable, ScriptStructInfo};
use crate::script::value::{Path, PropertyValueEncoder, RurealValue};
use crate::script::vector4::{FVector4, FVector4f};

/// 反射的 Unreal `FMatrix`（双精度，16 字节对齐）。
#[derive(Clone, Copy, Debug, PartialEq)]
#[repr(C, align(16))]
pub struct FMatrix {
    pub x_plane: [f64; 4],
    pub y_plane: [f64; 4],
    pub z_plane: [f64; 4],
    pub w_plane: [f64; 4],
}

impl Default for FMatrix {
    fn default() -> Self {
        Self::ZERO
    }
}

impl FMatrix {
    /// 零矩阵。
    pub const ZERO: Self = Self {
        x_plane: [0.0; 4],
        y_plane: [0.0; 4],
        z_plane: [0.0; 4],
        w_plane: [0.0; 4],
    };

    /// 单位矩阵。
    pub const IDENTITY: Self = Self {
        x_plane: [1.0, 0.0, 0.0, 0.0],
        y_plane: [0.0, 1.0, 0.0, 0.0],
        z_plane: [0.0, 0.0, 1.0, 0.0],
        w_plane: [0.0, 0.0, 0.0, 1.0],
    };

    /// 由四行构造矩阵。
    pub const fn from_rows(rows: [[f64; 4]; 4]) -> Self {
        Self {
            x_plane: rows[0],
            y_plane: rows[1],
            z_plane: rows[2],
            w_plane: rows[3],
        }
    }

    /// 按行展开的 4x4 值。
    pub const fn to_rows(self) -> [[f64; 4]; 4] {
        [self.x_plane, self.y_plane, self.z_plane, self.w_plane]
    }

    /// 读取一个元素。
    pub fn get(self, row: usize, column: usize) -> Option<f64> {
        if row >= 4 || column >= 4 {
            return None;
        }

        Some(self.to_rows()[row][column])
    }

    /// 写入一个元素；越界时返回 `false`。
    pub fn set(&mut self, row: usize, column: usize, value: f64) -> bool {
        if row >= 4 || column >= 4 {
            return false;
        }

        match row {
            0 => self.x_plane[column] = value,
            1 => self.y_plane[column] = value,
            2 => self.z_plane[column] = value,
            _ => self.w_plane[column] = value,
        }
        true
    }

    /// 矩阵转置。
    pub fn transposed(self) -> Self {
        let rows = self.to_rows();
        let mut result = Self::ZERO;
        for (row, source) in rows.iter().enumerate() {
            for (column, value) in source.iter().enumerate() {
                let _ = result.set(column, row, *value);
            }
        }
        result
    }

    /// 矩阵行列式。
    pub fn determinant(self) -> f64 {
        let mut matrix = self.to_rows();
        let mut determinant = 1.0;
        for column in 0..4 {
            let pivot = (column..4).find(|row| matrix[*row][column].abs() > f64::EPSILON);
            let Some(pivot) = pivot else {
                return 0.0;
            };

            if pivot != column {
                matrix.swap(pivot, column);
                determinant = -determinant;
            }

            let pivot_value = matrix[column][column];
            determinant *= pivot_value;
            for row in (column + 1)..4 {
                let factor = matrix[row][column] / pivot_value;
                for index in column..4 {
                    matrix[row][index] -= factor * matrix[column][index];
                }
            }
        }
        determinant
    }

    /// 矩阵求逆；奇异矩阵返回 `None`。
    pub fn inverse(self) -> Option<Self> {
        let mut augmented = [[0.0; 8]; 4];
        let rows = self.to_rows();
        for row in 0..4 {
            augmented[row][..4].copy_from_slice(&rows[row]);
            augmented[row][4 + row] = 1.0;
        }

        for column in 0..4 {
            let pivot = (column..4).find(|row| augmented[*row][column].abs() > f64::EPSILON)?;
            if pivot != column {
                augmented.swap(pivot, column);
            }

            let pivot_value = augmented[column][column];
            for value in &mut augmented[column] {
                *value /= pivot_value;
            }

            for row in 0..4 {
                if row == column {
                    continue;
                }
                let factor = augmented[row][column];
                for index in 0..8 {
                    augmented[row][index] -= factor * augmented[column][index];
                }
            }
        }

        let mut result = Self::ZERO;
        for (row, values) in augmented.iter().enumerate() {
            let _ = result.set(row, 0, values[4]);
            let _ = result.set(row, 1, values[5]);
            let _ = result.set(row, 2, values[6]);
            let _ = result.set(row, 3, values[7]);
        }
        Some(result)
    }

    /// 将齐次向量按行向量约定变换（`V * M`）。
    pub fn transform_vector4(self, vector: FVector4) -> FVector4 {
        let rows = self.to_rows();
        let values = [vector.x, vector.y, vector.z, vector.w];
        let mut output = [0.0; 4];
        for (column, output_value) in output.iter_mut().enumerate() {
            *output_value = (0..4).map(|row| values[row] * rows[row][column]).sum();
        }
        FVector4::new(output[0], output[1], output[2], output[3])
    }

    /// 将位置点按行向量约定变换（`w = 1`，并执行透视除法）。
    pub fn transform_position(self, vector: FVector4) -> FVector4 {
        let transformed = self.transform_vector4(FVector4::new(vector.x, vector.y, vector.z, 1.0));
        if transformed.w.abs() > f64::EPSILON {
            transformed / transformed.w
        } else {
            transformed
        }
    }
}

impl Mul for FMatrix {
    type Output = Self;

    // 矩阵乘法需要同时索引左矩阵的行与右矩阵的列。
    #[allow(clippy::needless_range_loop)]
    fn mul(self, other: Self) -> Self {
        let left = self.to_rows();
        let right = other.to_rows();
        let mut result = Self::ZERO;
        for row in 0..4 {
            for column in 0..4 {
                let value = (0..4).map(|index| left[row][index] * right[index][column]).sum();
                let _ = result.set(row, column, value);
            }
        }
        result
    }
}

impl StructSync for FMatrix {
    fn sync_from_host(&mut self, object_id: u64, property_name: &str) {
        self.x_plane = dynamic_read_plane(object_id, property_name, "XPlane");
        self.y_plane = dynamic_read_plane(object_id, property_name, "YPlane");
        self.z_plane = dynamic_read_plane(object_id, property_name, "ZPlane");
        self.w_plane = dynamic_read_plane(object_id, property_name, "WPlane");
    }

    fn try_sync_from_host(&mut self, object_id: u64, property_name: &str) -> bool {
        let Some(x_plane) = dynamic_try_read_plane(object_id, property_name, "XPlane") else {
            return false;
        };
        let Some(y_plane) = dynamic_try_read_plane(object_id, property_name, "YPlane") else {
            return false;
        };
        let Some(z_plane) = dynamic_try_read_plane(object_id, property_name, "ZPlane") else {
            return false;
        };
        let Some(w_plane) = dynamic_try_read_plane(object_id, property_name, "WPlane") else {
            return false;
        };
        self.x_plane = x_plane;
        self.y_plane = y_plane;
        self.z_plane = z_plane;
        self.w_plane = w_plane;
        true
    }

    fn sync_to_host(&self, object_id: u64, property_name: &str) {
        dynamic_write_plane(object_id, property_name, "XPlane", self.x_plane);
        dynamic_write_plane(object_id, property_name, "YPlane", self.y_plane);
        dynamic_write_plane(object_id, property_name, "ZPlane", self.z_plane);
        dynamic_write_plane(object_id, property_name, "WPlane", self.w_plane);
    }

    fn try_sync_to_host(&self, object_id: u64, property_name: &str) -> bool {
        dynamic_try_write_plane(object_id, property_name, "XPlane", self.x_plane)
            && dynamic_try_write_plane(object_id, property_name, "YPlane", self.y_plane)
            && dynamic_try_write_plane(object_id, property_name, "ZPlane", self.z_plane)
            && dynamic_try_write_plane(object_id, property_name, "WPlane", self.w_plane)
    }
}

impl RurealValue for FMatrix {
    const KIND: u32 = sys::SCRIPT_TYPE_STRUCT;

    fn read_property(object_id: u64, path: &Path) -> Self {
        Self {
            x_plane: read_plane(object_id, path, "XPlane"),
            y_plane: read_plane(object_id, path, "YPlane"),
            z_plane: read_plane(object_id, path, "ZPlane"),
            w_plane: read_plane(object_id, path, "WPlane"),
        }
    }

    fn try_read_property(object_id: u64, path: &Path) -> Option<Self> {
        Some(Self {
            x_plane: try_read_plane(object_id, path, "XPlane")?,
            y_plane: try_read_plane(object_id, path, "YPlane")?,
            z_plane: try_read_plane(object_id, path, "ZPlane")?,
            w_plane: try_read_plane(object_id, path, "WPlane")?,
        })
    }

    fn write_property(&self, object_id: u64, path: &Path) {
        write_plane(object_id, path, "XPlane", self.x_plane);
        write_plane(object_id, path, "YPlane", self.y_plane);
        write_plane(object_id, path, "ZPlane", self.z_plane);
        write_plane(object_id, path, "WPlane", self.w_plane);
    }

    fn encode_property_value(&self, encoder: &mut PropertyValueEncoder) -> bool {
        encode_matrix(encoder, [&self.x_plane, &self.y_plane, &self.z_plane, &self.w_plane])
    }
}

impl ScriptStructInfo for FMatrix {
    const ENGINE_NAME: &'static str = "Matrix";
    const ENGINE_PATH: &'static str = "/Script/CoreUObject.Matrix";
    const ENGINE_PATH_PTR: *const c_char = c"/Script/CoreUObject.Matrix".as_ptr();
}

// SAFETY: Four contiguous f64 rows fill the 16-byte-aligned engine layout.
unsafe impl ScriptStructBlittable for FMatrix {}

/// 反射的 Unreal `FMatrix44f`（单精度，16 字节对齐）。
#[derive(Clone, Copy, Debug, PartialEq)]
#[repr(C, align(16))]
pub struct FMatrix44f {
    pub x_plane: [f32; 4],
    pub y_plane: [f32; 4],
    pub z_plane: [f32; 4],
    pub w_plane: [f32; 4],
}

impl Default for FMatrix44f {
    fn default() -> Self {
        Self::ZERO
    }
}

impl FMatrix44f {
    /// 零矩阵。
    pub const ZERO: Self = Self {
        x_plane: [0.0; 4],
        y_plane: [0.0; 4],
        z_plane: [0.0; 4],
        w_plane: [0.0; 4],
    };

    /// 单位矩阵。
    pub const IDENTITY: Self = Self {
        x_plane: [1.0, 0.0, 0.0, 0.0],
        y_plane: [0.0, 1.0, 0.0, 0.0],
        z_plane: [0.0, 0.0, 1.0, 0.0],
        w_plane: [0.0, 0.0, 0.0, 1.0],
    };

    /// 由四行构造矩阵。
    pub const fn from_rows(rows: [[f32; 4]; 4]) -> Self {
        Self {
            x_plane: rows[0],
            y_plane: rows[1],
            z_plane: rows[2],
            w_plane: rows[3],
        }
    }

    /// 按行展开的 4x4 值。
    pub const fn to_rows(self) -> [[f32; 4]; 4] {
        [self.x_plane, self.y_plane, self.z_plane, self.w_plane]
    }

    /// 设置 `row` 行、`column` 列的元素；下标越界时返回 `false`。
    pub fn set(&mut self, row: usize, column: usize, value: f32) -> bool {
        if row >= 4 || column >= 4 {
            return false;
        }

        match row {
            0 => self.x_plane[column] = value,
            1 => self.y_plane[column] = value,
            2 => self.z_plane[column] = value,
            _ => self.w_plane[column] = value,
        }
        true
    }

    /// 矩阵转置。
    pub fn transposed(self) -> Self {
        let rows = self.to_rows();
        let mut result = Self::ZERO;
        for (row, source) in rows.iter().enumerate() {
            for (column, value) in source.iter().enumerate() {
                match column {
                    0 => result.x_plane[row] = *value,
                    1 => result.y_plane[row] = *value,
                    2 => result.z_plane[row] = *value,
                    _ => result.w_plane[row] = *value,
                }
            }
        }
        result
    }

    /// 将齐次向量按行向量约定变换（`V * M`）。
    pub fn transform_vector4(self, vector: FVector4f) -> FVector4f {
        let rows = self.to_rows();
        let values = [vector.x, vector.y, vector.z, vector.w];
        let mut output = [0.0; 4];
        for (column, output_value) in output.iter_mut().enumerate() {
            *output_value = (0..4).map(|row| values[row] * rows[row][column]).sum();
        }
        FVector4f::new(output[0], output[1], output[2], output[3])
    }
}

impl Mul for FMatrix44f {
    type Output = Self;

    // 矩阵乘法需要同时索引左矩阵的行与右矩阵的列。
    #[allow(clippy::needless_range_loop)]
    fn mul(self, other: Self) -> Self {
        let left = self.to_rows();
        let right = other.to_rows();
        let mut result = Self::ZERO;
        for row in 0..4 {
            for column in 0..4 {
                let value = (0..4).map(|index| left[row][index] * right[index][column]).sum();
                let _ = result.set(row, column, value);
            }
        }
        result
    }
}

impl StructSync for FMatrix44f {
    fn sync_from_host(&mut self, object_id: u64, property_name: &str) {
        self.x_plane = dynamic_read_plane_f32(object_id, property_name, "XPlane");
        self.y_plane = dynamic_read_plane_f32(object_id, property_name, "YPlane");
        self.z_plane = dynamic_read_plane_f32(object_id, property_name, "ZPlane");
        self.w_plane = dynamic_read_plane_f32(object_id, property_name, "WPlane");
    }

    fn try_sync_from_host(&mut self, object_id: u64, property_name: &str) -> bool {
        let Some(x_plane) = dynamic_try_read_plane_f32(object_id, property_name, "XPlane") else {
            return false;
        };
        let Some(y_plane) = dynamic_try_read_plane_f32(object_id, property_name, "YPlane") else {
            return false;
        };
        let Some(z_plane) = dynamic_try_read_plane_f32(object_id, property_name, "ZPlane") else {
            return false;
        };
        let Some(w_plane) = dynamic_try_read_plane_f32(object_id, property_name, "WPlane") else {
            return false;
        };
        self.x_plane = x_plane;
        self.y_plane = y_plane;
        self.z_plane = z_plane;
        self.w_plane = w_plane;
        true
    }

    fn sync_to_host(&self, object_id: u64, property_name: &str) {
        dynamic_write_plane_f32(object_id, property_name, "XPlane", self.x_plane);
        dynamic_write_plane_f32(object_id, property_name, "YPlane", self.y_plane);
        dynamic_write_plane_f32(object_id, property_name, "ZPlane", self.z_plane);
        dynamic_write_plane_f32(object_id, property_name, "WPlane", self.w_plane);
    }

    fn try_sync_to_host(&self, object_id: u64, property_name: &str) -> bool {
        dynamic_try_write_plane_f32(object_id, property_name, "XPlane", self.x_plane)
            && dynamic_try_write_plane_f32(object_id, property_name, "YPlane", self.y_plane)
            && dynamic_try_write_plane_f32(object_id, property_name, "ZPlane", self.z_plane)
            && dynamic_try_write_plane_f32(object_id, property_name, "WPlane", self.w_plane)
    }
}

impl RurealValue for FMatrix44f {
    const KIND: u32 = sys::SCRIPT_TYPE_STRUCT;

    fn read_property(object_id: u64, path: &Path) -> Self {
        Self {
            x_plane: read_plane_f32(object_id, path, "XPlane"),
            y_plane: read_plane_f32(object_id, path, "YPlane"),
            z_plane: read_plane_f32(object_id, path, "ZPlane"),
            w_plane: read_plane_f32(object_id, path, "WPlane"),
        }
    }

    fn try_read_property(object_id: u64, path: &Path) -> Option<Self> {
        Some(Self {
            x_plane: try_read_plane_f32(object_id, path, "XPlane")?,
            y_plane: try_read_plane_f32(object_id, path, "YPlane")?,
            z_plane: try_read_plane_f32(object_id, path, "ZPlane")?,
            w_plane: try_read_plane_f32(object_id, path, "WPlane")?,
        })
    }

    fn write_property(&self, object_id: u64, path: &Path) {
        write_plane_f32(object_id, path, "XPlane", self.x_plane);
        write_plane_f32(object_id, path, "YPlane", self.y_plane);
        write_plane_f32(object_id, path, "ZPlane", self.z_plane);
        write_plane_f32(object_id, path, "WPlane", self.w_plane);
    }

    fn encode_property_value(&self, encoder: &mut PropertyValueEncoder) -> bool {
        encode_matrix(encoder, [&self.x_plane, &self.y_plane, &self.z_plane, &self.w_plane])
    }
}

impl ScriptStructInfo for FMatrix44f {
    const ENGINE_NAME: &'static str = "Matrix44f";
    const ENGINE_PATH: &'static str = "/Script/CoreUObject.Matrix44f";
    const ENGINE_PATH_PTR: *const c_char = c"/Script/CoreUObject.Matrix44f".as_ptr();
}

// SAFETY: Four contiguous f32 rows fill the 16-byte-aligned engine layout.
unsafe impl ScriptStructBlittable for FMatrix44f {}

fn encode_matrix<T: RurealValue>(encoder: &mut PropertyValueEncoder, planes: [&[T; 4]; 4]) -> bool {
    encoder.node(sys::SCRIPT_TYPE_STRUCT, |encoder| {
        ["XPlane", "YPlane", "ZPlane", "WPlane"].into_iter().zip(planes).all(|(name, plane)| {
            encoder.field(name, |encoder| {
                encoder.node(sys::SCRIPT_TYPE_STRUCT, |encoder| {
                    ["X", "Y", "Z", "W"].into_iter().zip(plane).all(|(name, component)| {
                        encoder.field(name, |encoder| encoder.value(component))
                    })
                })
            })
        })
    })
}

fn dynamic_read_plane(object_id: u64, property_name: &str, plane: &str) -> [f64; 4] {
    dynamic::with_field_path(property_name, plane, |path| {
        [
            f64::read_property(object_id, &path.with_field("X")),
            f64::read_property(object_id, &path.with_field("Y")),
            f64::read_property(object_id, &path.with_field("Z")),
            f64::read_property(object_id, &path.with_field("W")),
        ]
    })
}

fn dynamic_write_plane(object_id: u64, property_name: &str, plane: &str, values: [f64; 4]) {
    dynamic::with_field_path(property_name, plane, |path| {
        values[0].write_property(object_id, &path.with_field("X"));
        values[1].write_property(object_id, &path.with_field("Y"));
        values[2].write_property(object_id, &path.with_field("Z"));
        values[3].write_property(object_id, &path.with_field("W"));
    });
}

fn dynamic_try_read_plane(object_id: u64, property_name: &str, plane: &str) -> Option<[f64; 4]> {
    dynamic::with_field_path(property_name, plane, |path| {
        Some([
            f64::try_read_property(object_id, &path.with_field("X"))?,
            f64::try_read_property(object_id, &path.with_field("Y"))?,
            f64::try_read_property(object_id, &path.with_field("Z"))?,
            f64::try_read_property(object_id, &path.with_field("W"))?,
        ])
    })
}

fn dynamic_try_write_plane(
    object_id: u64,
    property_name: &str,
    plane: &str,
    values: [f64; 4],
) -> bool {
    dynamic::with_field_path(property_name, plane, |path| {
        dynamic::try_write_path_number(
            object_id,
            &path.with_field("X"),
            sys::SCRIPT_TYPE_DOUBLE,
            values[0],
        ) && dynamic::try_write_path_number(
            object_id,
            &path.with_field("Y"),
            sys::SCRIPT_TYPE_DOUBLE,
            values[1],
        ) && dynamic::try_write_path_number(
            object_id,
            &path.with_field("Z"),
            sys::SCRIPT_TYPE_DOUBLE,
            values[2],
        ) && dynamic::try_write_path_number(
            object_id,
            &path.with_field("W"),
            sys::SCRIPT_TYPE_DOUBLE,
            values[3],
        )
    })
}

fn dynamic_read_plane_f32(object_id: u64, property_name: &str, plane: &str) -> [f32; 4] {
    dynamic::with_field_path(property_name, plane, |path| {
        [
            f32::read_property(object_id, &path.with_field("X")),
            f32::read_property(object_id, &path.with_field("Y")),
            f32::read_property(object_id, &path.with_field("Z")),
            f32::read_property(object_id, &path.with_field("W")),
        ]
    })
}

fn dynamic_write_plane_f32(object_id: u64, property_name: &str, plane: &str, values: [f32; 4]) {
    dynamic::with_field_path(property_name, plane, |path| {
        values[0].write_property(object_id, &path.with_field("X"));
        values[1].write_property(object_id, &path.with_field("Y"));
        values[2].write_property(object_id, &path.with_field("Z"));
        values[3].write_property(object_id, &path.with_field("W"));
    });
}

fn dynamic_try_read_plane_f32(
    object_id: u64,
    property_name: &str,
    plane: &str,
) -> Option<[f32; 4]> {
    dynamic::with_field_path(property_name, plane, |path| {
        Some([
            f32::try_read_property(object_id, &path.with_field("X"))?,
            f32::try_read_property(object_id, &path.with_field("Y"))?,
            f32::try_read_property(object_id, &path.with_field("Z"))?,
            f32::try_read_property(object_id, &path.with_field("W"))?,
        ])
    })
}

fn dynamic_try_write_plane_f32(
    object_id: u64,
    property_name: &str,
    plane: &str,
    values: [f32; 4],
) -> bool {
    dynamic::with_field_path(property_name, plane, |path| {
        dynamic::try_write_path_number(
            object_id,
            &path.with_field("X"),
            sys::SCRIPT_TYPE_FLOAT,
            f64::from(values[0]),
        ) && dynamic::try_write_path_number(
            object_id,
            &path.with_field("Y"),
            sys::SCRIPT_TYPE_FLOAT,
            f64::from(values[1]),
        ) && dynamic::try_write_path_number(
            object_id,
            &path.with_field("Z"),
            sys::SCRIPT_TYPE_FLOAT,
            f64::from(values[2]),
        ) && dynamic::try_write_path_number(
            object_id,
            &path.with_field("W"),
            sys::SCRIPT_TYPE_FLOAT,
            f64::from(values[3]),
        )
    })
}

fn read_plane(object_id: u64, path: &Path, plane: &str) -> [f64; 4] {
    [
        f64::read_property(object_id, &path.with_field(plane).with_field("X")),
        f64::read_property(object_id, &path.with_field(plane).with_field("Y")),
        f64::read_property(object_id, &path.with_field(plane).with_field("Z")),
        f64::read_property(object_id, &path.with_field(plane).with_field("W")),
    ]
}

fn try_read_plane(object_id: u64, path: &Path, plane: &str) -> Option<[f64; 4]> {
    let plane = path.with_field(plane);
    Some([
        f64::try_read_property(object_id, &plane.with_field("X"))?,
        f64::try_read_property(object_id, &plane.with_field("Y"))?,
        f64::try_read_property(object_id, &plane.with_field("Z"))?,
        f64::try_read_property(object_id, &plane.with_field("W"))?,
    ])
}

fn write_plane(object_id: u64, path: &Path, plane: &str, values: [f64; 4]) {
    values[0].write_property(object_id, &path.with_field(plane).with_field("X"));
    values[1].write_property(object_id, &path.with_field(plane).with_field("Y"));
    values[2].write_property(object_id, &path.with_field(plane).with_field("Z"));
    values[3].write_property(object_id, &path.with_field(plane).with_field("W"));
}

fn read_plane_f32(object_id: u64, path: &Path, plane: &str) -> [f32; 4] {
    [
        f32::read_property(object_id, &path.with_field(plane).with_field("X")),
        f32::read_property(object_id, &path.with_field(plane).with_field("Y")),
        f32::read_property(object_id, &path.with_field(plane).with_field("Z")),
        f32::read_property(object_id, &path.with_field(plane).with_field("W")),
    ]
}

fn try_read_plane_f32(object_id: u64, path: &Path, plane: &str) -> Option<[f32; 4]> {
    let plane = path.with_field(plane);
    Some([
        f32::try_read_property(object_id, &plane.with_field("X"))?,
        f32::try_read_property(object_id, &plane.with_field("Y"))?,
        f32::try_read_property(object_id, &plane.with_field("Z"))?,
        f32::try_read_property(object_id, &plane.with_field("W"))?,
    ])
}

fn write_plane_f32(object_id: u64, path: &Path, plane: &str, values: [f32; 4]) {
    values[0].write_property(object_id, &path.with_field(plane).with_field("X"));
    values[1].write_property(object_id, &path.with_field(plane).with_field("Y"));
    values[2].write_property(object_id, &path.with_field(plane).with_field("Z"));
    values[3].write_property(object_id, &path.with_field(plane).with_field("W"));
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::CStr;
    use std::sync::LazyLock;

    use crate::binds::{ReflectionBinds, delegate_test_support::with_reflection};

    unsafe extern "C" fn path_read(
        object_id: u64,
        path: *const sys::RsScriptAccessPath,
        _: i32,
        kind: u32,
        _: u32,
        mode: u32,
        out: *mut sys::RsValuePayload,
        _: *mut sys::RsValueError,
    ) -> bool {
        if out.is_null()
            || path.is_null()
            || !matches!(kind, sys::SCRIPT_TYPE_FLOAT | sys::SCRIPT_TYPE_DOUBLE)
            || mode != sys::VALUE_MODE_NUMBER as u32
        {
            return false;
        }
        // SAFETY: The host lends a live path and writes only into the provided payload.
        unsafe {
            let path = &*path;
            let field = if path.field.is_null() {
                ""
            } else {
                match CStr::from_ptr(path.field).to_str() {
                    Ok(field) => field,
                    Err(_) => return false,
                }
            };
            let value = match object_id {
                1 => match field {
                    "XPlane.X" | "XPlane.Y" | "XPlane.Z" | "XPlane.W" | "YPlane.X" | "YPlane.Y"
                    | "YPlane.Z" | "YPlane.W" | "ZPlane.X" | "ZPlane.Y" | "ZPlane.Z"
                    | "ZPlane.W" | "WPlane.X" | "WPlane.Y" | "WPlane.Z" | "WPlane.W" => 0.0,
                    _ => return false,
                },
                2 => {
                    let Some((plane, component)) = field.split_once('.') else {
                        return false;
                    };
                    let plane_index = match plane {
                        "XPlane" => 0,
                        "YPlane" => 1,
                        "ZPlane" => 2,
                        "WPlane" => 3,
                        _ => return false,
                    };
                    let component_index = match component {
                        "X" => 0,
                        "Y" => 1,
                        "Z" => 2,
                        "W" => 3,
                        _ => return false,
                    };
                    (plane_index * 4 + component_index + 1) as f64
                }
                3 => {
                    if field == "WPlane.W" {
                        return false;
                    }
                    0.0
                }
                _ => return false,
            };
            (*out).number = value;
        }
        true
    }

    unsafe extern "C" fn path_write(
        object_id: u64,
        path: *const sys::RsScriptAccessPath,
        _: i32,
        kind: u32,
        _: u32,
        mode: u32,
        payload: *const sys::RsValuePayload,
        _: *mut sys::RsValueError,
    ) -> bool {
        if object_id != 2
            || path.is_null()
            || payload.is_null()
            || !matches!(kind, sys::SCRIPT_TYPE_FLOAT | sys::SCRIPT_TYPE_DOUBLE)
            || mode != sys::VALUE_MODE_NUMBER as u32
        {
            return false;
        }
        // SAFETY: The host lends a live path and reads only the provided payload.
        unsafe {
            let path = &*path;
            let field = if path.field.is_null() {
                ""
            } else {
                match CStr::from_ptr(path.field).to_str() {
                    Ok(field) => field,
                    Err(_) => return false,
                }
            };
            let Some((plane, component)) = field.split_once('.') else {
                return false;
            };
            matches!(plane, "XPlane" | "YPlane" | "ZPlane" | "WPlane")
                && matches!(component, "X" | "Y" | "Z" | "W")
        }
    }

    static REFLECTION: LazyLock<ReflectionBinds> = LazyLock::new(|| {
        let mut reflection = ReflectionBinds::unused_for_test();
        reflection.value_codec_reflection_path_read = path_read;
        reflection.value_codec_reflection_path_write = path_write;
        reflection
    });

    #[test]
    fn try_read_property_distinguishes_values_and_failures() {
        with_reflection(&REFLECTION, || {
            let path = Path::new("Matrix");
            assert_eq!(FMatrix::try_read_property(1, &path), Some(FMatrix::ZERO));
            assert_eq!(FMatrix44f::try_read_property(1, &path), Some(FMatrix44f::ZERO));

            let rows_f64 = [
                [1.0, 2.0, 3.0, 4.0],
                [5.0, 6.0, 7.0, 8.0],
                [9.0, 10.0, 11.0, 12.0],
                [13.0, 14.0, 15.0, 16.0],
            ];
            let rows_f32 = [
                [1.0, 2.0, 3.0, 4.0],
                [5.0, 6.0, 7.0, 8.0],
                [9.0, 10.0, 11.0, 12.0],
                [13.0, 14.0, 15.0, 16.0],
            ];
            assert_eq!(FMatrix::try_read_property(2, &path), Some(FMatrix::from_rows(rows_f64)));
            assert_eq!(
                FMatrix44f::try_read_property(2, &path),
                Some(FMatrix44f::from_rows(rows_f32))
            );

            assert_eq!(FMatrix::try_read_property(3, &path), None);
            assert_eq!(FMatrix44f::try_read_property(3, &path), None);
            assert_eq!(FMatrix::read_property(3, &path), FMatrix::ZERO);
            assert_eq!(FMatrix44f::read_property(3, &path), FMatrix44f::ZERO);
        });
    }

    #[test]
    fn checked_sync_accepts_zero_and_reports_host_failures() {
        with_reflection(&REFLECTION, || {
            let mut matrix = FMatrix::IDENTITY;
            assert!(matrix.try_sync_from_host(1, "Matrix"));
            assert_eq!(matrix, FMatrix::ZERO);
            assert!(matrix.try_sync_from_host(2, "Matrix"));
            assert_eq!(matrix.x_plane, [1.0, 2.0, 3.0, 4.0]);
            assert_eq!(matrix.w_plane, [13.0, 14.0, 15.0, 16.0]);
            let before = matrix;
            assert!(!matrix.try_sync_from_host(3, "Matrix"));
            assert_eq!(matrix, before);
            assert!(matrix.try_sync_to_host(2, "Matrix"));
            assert!(!matrix.try_sync_to_host(3, "Matrix"));

            let mut matrix32 = FMatrix44f::IDENTITY;
            assert!(matrix32.try_sync_from_host(1, "Matrix"));
            assert_eq!(matrix32, FMatrix44f::ZERO);
            assert!(matrix32.try_sync_from_host(2, "Matrix"));
            assert_eq!(matrix32.x_plane, [1.0, 2.0, 3.0, 4.0]);
            assert_eq!(matrix32.w_plane, [13.0, 14.0, 15.0, 16.0]);
            let before = matrix32;
            assert!(!matrix32.try_sync_from_host(3, "Matrix"));
            assert_eq!(matrix32, before);
            assert!(matrix32.try_sync_to_host(2, "Matrix"));
            assert!(!matrix32.try_sync_to_host(3, "Matrix"));
        });
    }

    #[test]
    fn identity_preserves_vectors() {
        let vector = FVector4::new(1.0, 2.0, 3.0, 1.0);
        assert_eq!(FMatrix::IDENTITY.transform_vector4(vector), vector);
        assert_eq!(
            FMatrix44f::IDENTITY.transform_vector4(FVector4f::new(1.0, 2.0, 3.0, 1.0)),
            FVector4f::new(1.0, 2.0, 3.0, 1.0)
        );
    }

    #[test]
    fn multiplication_and_transpose() {
        let mut translation = FMatrix::IDENTITY;
        assert!(translation.set(3, 0, 5.0));
        let point = FMatrix::IDENTITY.transform_position(FVector4::new(1.0, 2.0, 3.0, 0.0));
        let moved = translation.transform_position(point);
        assert_eq!(moved, FVector4::new(6.0, 2.0, 3.0, 1.0));

        let product = translation * FMatrix::IDENTITY;
        assert_eq!(product, translation);
        assert_eq!(product.transposed().transposed(), product);

        let left = FMatrix44f::from_rows([
            [1.0, 2.0, 3.0, 4.0],
            [5.0, 6.0, 7.0, 8.0],
            [9.0, 10.0, 11.0, 12.0],
            [13.0, 14.0, 15.0, 16.0],
        ]);
        let right = FMatrix44f::from_rows([
            [2.0, 0.0, 1.0, 0.0],
            [0.0, 3.0, 0.0, 1.0],
            [1.0, 0.0, 4.0, 0.0],
            [0.0, 1.0, 5.0, 1.0],
        ]);
        let single = left * right;
        assert_eq!(single.x_plane, [5.0, 10.0, 33.0, 6.0]);
        assert_eq!(single * FMatrix44f::IDENTITY, single);
        assert_eq!(single.transposed(), right.transposed() * left.transposed());
        assert_eq!(single.transposed().transposed(), single);
    }

    #[test]
    fn determinant_and_inverse() {
        let matrix = FMatrix::from_rows([
            [2.0, 0.0, 0.0, 0.0],
            [0.0, 3.0, 0.0, 0.0],
            [0.0, 0.0, 4.0, 0.0],
            [0.0, 0.0, 0.0, 1.0],
        ]);
        assert_eq!(matrix.determinant(), 24.0);
        let inverse = matrix.inverse().unwrap();
        assert_eq!(inverse.get(0, 0), Some(0.5));
        assert_eq!(inverse.get(1, 1), Some(1.0 / 3.0));
        assert_eq!(inverse.get(2, 2), Some(0.25));

        let singular = FMatrix::ZERO;
        assert_eq!(singular.determinant(), 0.0);
        assert!(singular.inverse().is_none());
    }

    #[test]
    fn layout_matches_engine_sizes() {
        assert_eq!(core::mem::size_of::<FMatrix>(), 128);
        assert_eq!(core::mem::align_of::<FMatrix>(), 16);
        assert_eq!(core::mem::size_of::<FMatrix44f>(), 64);
        assert_eq!(core::mem::align_of::<FMatrix44f>(), 16);
    }
}

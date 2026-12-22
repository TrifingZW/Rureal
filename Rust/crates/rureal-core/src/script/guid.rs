//! `FGuid` 的反射包装。
//!
//! 引擎以四个 `int32` 分量表示 GUID；本类型按字段名称同步，并提供标准的
//! 32 位十六进制与分组文本往返。

use core::ffi::c_char;
use core::fmt;
use core::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use rureal_sys as sys;

use crate::script::class::StructSync;
use crate::script::dynamic;
use crate::script::structure::{ScriptStructBlittable, ScriptStructInfo};
use crate::script::value::{Path, PropertyValueEncoder, RurealValue};

/// 反射的 Unreal `FGuid`。
#[derive(Clone, Copy, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[repr(C)]
pub struct FGuid {
    pub a: i32,
    pub b: i32,
    pub c: i32,
    pub d: i32,
}

static GUID_COUNTER: AtomicU64 = AtomicU64::new(0);

impl FGuid {
    /// 零 GUID。
    pub const ZERO: Self = Self::new(0, 0, 0, 0);

    /// 由四个分量构造 GUID。
    pub const fn new(a: i32, b: i32, c: i32, d: i32) -> Self {
        Self {
            a,
            b,
            c,
            d,
        }
    }

    /// 由分量数组构造 GUID。
    pub const fn from_parts(parts: [i32; 4]) -> Self {
        Self::new(parts[0], parts[1], parts[2], parts[3])
    }

    /// 分量数组视图。
    pub const fn to_parts(self) -> [i32; 4] {
        [self.a, self.b, self.c, self.d]
    }

    /// 是否为零 GUID。
    pub const fn is_valid(&self) -> bool {
        !(self.a == 0 && self.b == 0 && self.c == 0 && self.d == 0)
    }

    /// 生成新的 GUID。
    ///
    /// 引擎的 `FGuid::NewGuid` 依赖平台熵源；本实现在进程内使用单调计数器与
    /// 系统时间混合，保证同一进程内不重复。
    pub fn new_guid() -> Self {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |duration| duration.as_nanos() as u64);
        let counter = GUID_COUNTER.fetch_add(1, Ordering::Relaxed);
        let mut state = nanos ^ counter.wrapping_mul(0x9E37_79B9_7F4A_7C15);

        let mut next = || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state as u32 as i32
        };
        Self::new(next(), next(), next(), next())
    }

    /// 无分隔的 32 位十六进制文本。
    pub fn to_digits(self) -> String {
        format!(
            "{:08X}{:08X}{:08X}{:08X}",
            self.a as u32, self.b as u32, self.c as u32, self.d as u32
        )
    }

    /// 解析无分隔或带连字符的 32 位十六进制文本。
    pub fn parse(value: &str) -> Option<Self> {
        let digits: String = value.chars().filter(|ch| *ch != '-').collect();
        if digits.len() != 32 || !digits.chars().all(|ch| ch.is_ascii_hexdigit()) {
            return None;
        }

        let mut parts = [0i32; 4];
        for (index, part) in parts.iter_mut().enumerate() {
            let start = index * 8;
            *part = u32::from_str_radix(&digits[start..start + 8], 16).ok()? as i32;
        }
        Some(Self::from_parts(parts))
    }
}

impl fmt::Display for FGuid {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let b = self.b as u32;
        let c = self.c as u32;
        write!(
            formatter,
            "{:08X}-{:04X}-{:04X}-{:04X}-{:04X}{:08X}",
            self.a as u32,
            b >> 16,
            b & 0xFFFF,
            c >> 16,
            c & 0xFFFF,
            self.d as u32
        )
    }
}

impl fmt::Debug for FGuid {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_tuple("FGuid").field(&self.to_string()).finish()
    }
}

impl StructSync for FGuid {
    fn sync_from_host(&mut self, object_id: u64, property_name: &str) {
        self.a = dynamic::read_field(object_id, property_name, "A");
        self.b = dynamic::read_field(object_id, property_name, "B");
        self.c = dynamic::read_field(object_id, property_name, "C");
        self.d = dynamic::read_field(object_id, property_name, "D");
    }

    fn try_sync_from_host(&mut self, object_id: u64, property_name: &str) -> bool {
        let Some(a) = dynamic::try_read_field::<i32>(object_id, property_name, "A") else {
            return false;
        };
        let Some(b) = dynamic::try_read_field::<i32>(object_id, property_name, "B") else {
            return false;
        };
        let Some(c) = dynamic::try_read_field::<i32>(object_id, property_name, "C") else {
            return false;
        };
        let Some(d) = dynamic::try_read_field::<i32>(object_id, property_name, "D") else {
            return false;
        };
        self.a = a;
        self.b = b;
        self.c = c;
        self.d = d;
        true
    }

    fn sync_to_host(&self, object_id: u64, property_name: &str) {
        dynamic::write_field(object_id, property_name, "A", &self.a);
        dynamic::write_field(object_id, property_name, "B", &self.b);
        dynamic::write_field(object_id, property_name, "C", &self.c);
        dynamic::write_field(object_id, property_name, "D", &self.d);
    }

    fn try_sync_to_host(&self, object_id: u64, property_name: &str) -> bool {
        dynamic::try_write_field_bits(
            object_id,
            property_name,
            "A",
            sys::SCRIPT_TYPE_INT32,
            self.a as i64 as u64,
        ) && dynamic::try_write_field_bits(
            object_id,
            property_name,
            "B",
            sys::SCRIPT_TYPE_INT32,
            self.b as i64 as u64,
        ) && dynamic::try_write_field_bits(
            object_id,
            property_name,
            "C",
            sys::SCRIPT_TYPE_INT32,
            self.c as i64 as u64,
        ) && dynamic::try_write_field_bits(
            object_id,
            property_name,
            "D",
            sys::SCRIPT_TYPE_INT32,
            self.d as i64 as u64,
        )
    }
}

impl RurealValue for FGuid {
    const KIND: u32 = sys::SCRIPT_TYPE_STRUCT;

    fn read_property(object_id: u64, path: &Path) -> Self {
        Self::new(
            i32::read_property(object_id, &path.with_field("A")),
            i32::read_property(object_id, &path.with_field("B")),
            i32::read_property(object_id, &path.with_field("C")),
            i32::read_property(object_id, &path.with_field("D")),
        )
    }

    fn try_read_property(object_id: u64, path: &Path) -> Option<Self> {
        Some(Self::new(
            i32::try_read_property(object_id, &path.with_field("A"))?,
            i32::try_read_property(object_id, &path.with_field("B"))?,
            i32::try_read_property(object_id, &path.with_field("C"))?,
            i32::try_read_property(object_id, &path.with_field("D"))?,
        ))
    }

    fn write_property(&self, object_id: u64, path: &Path) {
        self.a.write_property(object_id, &path.with_field("A"));
        self.b.write_property(object_id, &path.with_field("B"));
        self.c.write_property(object_id, &path.with_field("C"));
        self.d.write_property(object_id, &path.with_field("D"));
    }

    fn encode_property_value(&self, encoder: &mut PropertyValueEncoder) -> bool {
        encoder.node(Self::KIND, |encoder| {
            encoder.field("A", |encoder| encoder.value(&self.a))
                && encoder.field("B", |encoder| encoder.value(&self.b))
                && encoder.field("C", |encoder| encoder.value(&self.c))
                && encoder.field("D", |encoder| encoder.value(&self.d))
        })
    }
}

impl ScriptStructInfo for FGuid {
    const ENGINE_NAME: &'static str = "Guid";
    const ENGINE_PATH: &'static str = "/Script/CoreUObject.Guid";
    const ENGINE_PATH_PTR: *const c_char = c"/Script/CoreUObject.Guid".as_ptr();
}

// SAFETY: repr(C) mirrors the four contiguous 32-bit GUID words; all bits are valid.
unsafe impl ScriptStructBlittable for FGuid {}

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
            || kind != sys::SCRIPT_TYPE_INT32
            || mode != sys::VALUE_MODE_BITS as u32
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
            let value: i64 = match object_id {
                1 => match field {
                    "A" => 0,
                    "B" => 0,
                    "C" => 0,
                    "D" => 0,
                    _ => return false,
                },
                2 => match field {
                    "A" => 1,
                    "B" => -2,
                    "C" => 3,
                    "D" => -4,
                    _ => return false,
                },
                3 => match field {
                    "A" | "B" | "C" => 0,
                    "D" => return false,
                    _ => return false,
                },
                _ => return false,
            };
            (*out).bits = value as u64;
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
            || kind != sys::SCRIPT_TYPE_INT32
            || mode != sys::VALUE_MODE_BITS as u32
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
            matches!(field, "A" | "B" | "C" | "D")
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
            let path = Path::new("Guid");
            assert_eq!(FGuid::try_read_property(1, &path), Some(FGuid::ZERO));
            assert_eq!(FGuid::try_read_property(2, &path), Some(FGuid::new(1, -2, 3, -4)));
            assert_eq!(FGuid::try_read_property(3, &path), None);
            assert_eq!(FGuid::read_property(3, &path), FGuid::ZERO);
        });
    }

    #[test]
    fn checked_sync_reports_host_failures_and_accepts_zero() {
        with_reflection(&REFLECTION, || {
            let mut guid = FGuid::new(9, 9, 9, 9);
            assert!(guid.try_sync_from_host(1, "Guid"));
            assert_eq!(guid, FGuid::ZERO);
            assert!(guid.try_sync_from_host(2, "Guid"));
            assert_eq!(guid, FGuid::new(1, -2, 3, -4));
            assert!(!guid.try_sync_from_host(3, "Guid"));
            assert_eq!(guid, FGuid::new(1, -2, 3, -4));
            assert!(guid.try_sync_to_host(2, "Guid"));
            assert!(!guid.try_sync_to_host(3, "Guid"));
        });
    }

    #[test]
    fn validity_tracks_zero() {
        assert!(!FGuid::default().is_valid());
        assert!(FGuid::new(1, 0, 0, 0).is_valid());
    }

    #[test]
    fn parts_round_trip() {
        let guid = FGuid::from_parts([1, -2, 3, -4]);
        assert_eq!(guid.to_parts(), [1, -2, 3, -4]);
    }

    #[test]
    fn display_and_parse_round_trip() {
        let guid =
            FGuid::new(0x1234_5678, 0x9ABC_DEF0u32 as i32, 0x0FED_CBA9, 0x8765_4321u32 as i32);
        let text = guid.to_string();
        assert_eq!(text, "12345678-9ABC-DEF0-0FED-CBA987654321");
        assert_eq!(FGuid::parse(&text), Some(guid));
        assert_eq!(FGuid::parse(&guid.to_digits()), Some(guid));
    }

    #[test]
    fn invalid_text_is_rejected() {
        assert_eq!(FGuid::parse("1234"), None);
        assert_eq!(FGuid::parse("Z23456789ABCDEF00FEDCBA987654321"), None);
    }

    #[test]
    fn new_guid_is_valid_and_unique() {
        let first = FGuid::new_guid();
        let second = FGuid::new_guid();
        assert!(first.is_valid());
        assert!(second.is_valid());
        assert_ne!(first, second);
    }

    #[test]
    fn layout_matches_engine_size() {
        assert_eq!(core::mem::size_of::<FGuid>(), 16);
    }
}

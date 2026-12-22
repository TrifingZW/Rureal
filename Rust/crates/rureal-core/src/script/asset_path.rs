//! `FTopLevelAssetPath` 的反射包装。
//!
//! 引擎以包名与资产名两个 `FName` 表示顶层资产路径；本类型按字段名称同步，
//! 不依赖引擎结构体的 Rust 内存布局。

use rureal_sys as sys;

use crate::script::class::StructSync;
use crate::script::dynamic;
use crate::script::name::FName;
use crate::script::value::{Path, PropertyValueEncoder, RurealValue};

/// 反射的 Unreal `FTopLevelAssetPath`。
#[derive(Clone, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct FTopLevelAssetPath {
    package_name: FName,
    asset_name: FName,
}

impl FTopLevelAssetPath {
    /// 由包名与资产名创建路径。
    pub fn new(package_name: impl Into<String>, asset_name: impl Into<String>) -> Self {
        Self {
            package_name: FName::new(package_name),
            asset_name: FName::new(asset_name),
        }
    }

    /// 由已解析的引擎名称创建路径。
    pub fn from_names(package_name: FName, asset_name: FName) -> Self {
        Self {
            package_name,
            asset_name,
        }
    }

    /// 包名。
    pub fn package_name(&self) -> &FName {
        &self.package_name
    }

    /// 资产名。
    pub fn asset_name(&self) -> &FName {
        &self.asset_name
    }

    /// 包名与资产名是否均非空。
    pub fn is_valid(&self) -> bool {
        !self.package_name.is_none() && !self.asset_name.is_none()
    }

    /// 是否为空路径。
    pub fn is_empty(&self) -> bool {
        !self.is_valid()
    }

    /// 解析 `Package.Asset` 文本；以最后一个点号分隔，缺少任一部分时返回 `None`。
    pub fn parse(value: &str) -> Option<Self> {
        let (package_name, asset_name) = value.rsplit_once('.')?;
        if package_name.is_empty() || asset_name.is_empty() {
            return None;
        }

        Some(Self::new(package_name, asset_name))
    }
}

impl core::fmt::Display for FTopLevelAssetPath {
    fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(formatter, "{}.{}", self.package_name, self.asset_name)
    }
}

impl core::fmt::Debug for FTopLevelAssetPath {
    fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        formatter
            .debug_tuple("FTopLevelAssetPath")
            .field(&self.package_name)
            .field(&self.asset_name)
            .finish()
    }
}

impl StructSync for FTopLevelAssetPath {
    fn sync_from_host(&mut self, object_id: u64, property_name: &str) {
        self.package_name = dynamic::read_field(object_id, property_name, "PackageName");
        self.asset_name = dynamic::read_field(object_id, property_name, "AssetName");
    }

    fn try_sync_from_host(&mut self, object_id: u64, property_name: &str) -> bool {
        let Some(package_name) =
            dynamic::try_read_field::<FName>(object_id, property_name, "PackageName")
        else {
            return false;
        };
        let Some(asset_name) =
            dynamic::try_read_field::<FName>(object_id, property_name, "AssetName")
        else {
            return false;
        };
        self.package_name = package_name;
        self.asset_name = asset_name;
        true
    }

    fn sync_to_host(&self, object_id: u64, property_name: &str) {
        dynamic::write_field(object_id, property_name, "PackageName", &self.package_name);
        dynamic::write_field(object_id, property_name, "AssetName", &self.asset_name);
    }

    fn try_sync_to_host(&self, object_id: u64, property_name: &str) -> bool {
        dynamic::try_write_field_string(
            object_id,
            property_name,
            "PackageName",
            sys::SCRIPT_TYPE_NAME,
            self.package_name.as_str(),
        ) && dynamic::try_write_field_string(
            object_id,
            property_name,
            "AssetName",
            sys::SCRIPT_TYPE_NAME,
            self.asset_name.as_str(),
        )
    }
}

impl RurealValue for FTopLevelAssetPath {
    const KIND: u32 = sys::SCRIPT_TYPE_STRUCT;

    fn read_property(object_id: u64, path: &Path) -> Self {
        Self::from_names(
            FName::read_property(object_id, &path.with_field("PackageName")),
            FName::read_property(object_id, &path.with_field("AssetName")),
        )
    }

    fn try_read_property(object_id: u64, path: &Path) -> Option<Self> {
        Some(Self::from_names(
            FName::try_read_property(object_id, &path.with_field("PackageName"))?,
            FName::try_read_property(object_id, &path.with_field("AssetName"))?,
        ))
    }

    fn write_property(&self, object_id: u64, path: &Path) {
        self.package_name.write_property(object_id, &path.with_field("PackageName"));
        self.asset_name.write_property(object_id, &path.with_field("AssetName"));
    }

    fn encode_property_value(&self, encoder: &mut PropertyValueEncoder) -> bool {
        encoder.node(Self::KIND, |encoder| {
            encoder.field("PackageName", |encoder| encoder.value(&self.package_name))
                && encoder.field("AssetName", |encoder| encoder.value(&self.asset_name))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::CStr;
    use std::sync::LazyLock;

    use crate::binds::{ReflectionBinds, delegate_test_support::with_reflection};
    use rureal_sys as sys;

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
            || kind != sys::SCRIPT_TYPE_NAME
            || mode != sys::VALUE_MODE_TEXT as u32
        {
            return false;
        }
        let text: &[u8] = {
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
                match (object_id, field) {
                    (1, "PackageName" | "AssetName") => b"",
                    (2, "PackageName") => b"/Game/Hero",
                    (2, "AssetName") => b"Hero",
                    (3, "PackageName") => b"/Game/Hero",
                    _ => return false,
                }
            }
        };
        // SAFETY: The host lends a writable payload whose out_text is backed by capacity bytes.
        unsafe {
            let out = &mut *out;
            if !out.out_text.is_null() {
                if out.capacity <= text.len() as i32 {
                    return false;
                }
                core::ptr::copy_nonoverlapping(
                    text.as_ptr(),
                    out.out_text.cast::<u8>(),
                    text.len(),
                );
            }
            out.text_length = text.len() as i32;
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
            || kind != sys::SCRIPT_TYPE_NAME
            || mode != sys::VALUE_MODE_TEXT as u32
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
            matches!(field, "PackageName" | "AssetName") && !(*payload).text.is_null()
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
            let path = Path::new("AssetPath");
            assert_eq!(
                FTopLevelAssetPath::try_read_property(1, &path),
                Some(FTopLevelAssetPath::default())
            );
            assert_eq!(
                FTopLevelAssetPath::try_read_property(2, &path),
                Some(FTopLevelAssetPath::new("/Game/Hero", "Hero"))
            );
            assert_eq!(FTopLevelAssetPath::try_read_property(3, &path), None);
            assert_eq!(
                FTopLevelAssetPath::read_property(3, &path),
                FTopLevelAssetPath::from_names(FName::new("/Game/Hero"), FName::default())
            );
        });
    }

    #[test]
    fn checked_sync_accepts_empty_names_and_reports_host_failures() {
        with_reflection(&REFLECTION, || {
            let mut path = FTopLevelAssetPath::new("Old", "Old");
            assert!(path.try_sync_from_host(1, "AssetPath"));
            assert_eq!(path, FTopLevelAssetPath::default());
            assert!(path.try_sync_from_host(2, "AssetPath"));
            assert_eq!(path, FTopLevelAssetPath::new("/Game/Hero", "Hero"));
            let before = path.clone();
            assert!(!path.try_sync_from_host(3, "AssetPath"));
            assert_eq!(path, before);
            assert!(path.try_sync_to_host(2, "AssetPath"));
            assert!(!path.try_sync_to_host(3, "AssetPath"));
        });
    }

    #[test]
    fn accessors_and_validity() {
        let path = FTopLevelAssetPath::new("/Game/Characters/Hero", "Hero");
        assert_eq!(path.package_name().as_str(), "/Game/Characters/Hero");
        assert_eq!(path.asset_name().as_str(), "Hero");
        assert!(path.is_valid());
        assert!(!path.is_empty());

        assert!(!FTopLevelAssetPath::default().is_valid());
        assert!(FTopLevelAssetPath::default().is_empty());
        assert!(!FTopLevelAssetPath::new("", "Hero").is_valid());
        assert!(!FTopLevelAssetPath::new("/Game/Hero", "").is_valid());
    }

    #[test]
    fn display_and_parse_round_trip() {
        let path = FTopLevelAssetPath::new("/Game/Characters/Hero", "Hero");
        assert_eq!(path.to_string(), "/Game/Characters/Hero.Hero");
        assert_eq!(FTopLevelAssetPath::parse("/Game/Characters/Hero.Hero"), Some(path));
    }

    #[test]
    fn parse_uses_the_last_separator() {
        let path = FTopLevelAssetPath::parse("/Game/Generated.Objects.Hero").unwrap();
        assert_eq!(path.package_name().as_str(), "/Game/Generated.Objects");
        assert_eq!(path.asset_name().as_str(), "Hero");
    }

    #[test]
    fn invalid_text_is_rejected() {
        assert_eq!(FTopLevelAssetPath::parse("NoSeparator"), None);
        assert_eq!(FTopLevelAssetPath::parse(".Hero"), None);
        assert_eq!(FTopLevelAssetPath::parse("/Game/Hero."), None);
    }
}

//! `FPrimaryAssetType` 与 `FPrimaryAssetId` 的反射包装。
//!
//! 两者都是带 `FName` 字段的引擎结构体；本类型按字段名称同步，不依赖引擎
//! 结构体的 Rust 内存布局。

use rureal_sys as sys;

use crate::script::class::StructSync;
use crate::script::dynamic;
use crate::script::name::FName;
use crate::script::value::{Path, PropertyValueEncoder, RurealValue};

/// 反射的 Unreal `FPrimaryAssetType`。
#[derive(Clone, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct FPrimaryAssetType {
    name: FName,
}

impl FPrimaryAssetType {
    /// 从类型名称创建值。
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: FName::new(name),
        }
    }

    /// 从引擎名称创建值。
    pub fn from_name(name: FName) -> Self {
        Self {
            name,
        }
    }

    /// 引擎名称视图。
    pub fn name(&self) -> &FName {
        &self.name
    }

    /// 类型名称的 UTF-8 视图。
    pub fn as_str(&self) -> &str {
        self.name.as_str()
    }

    /// 类型名称是否为空。
    pub fn is_empty(&self) -> bool {
        self.name.is_none()
    }

    /// 类型名称是否非空。
    pub fn is_valid(&self) -> bool {
        !self.is_empty()
    }
}

impl From<&str> for FPrimaryAssetType {
    fn from(value: &str) -> Self {
        Self::new(value)
    }
}

impl From<String> for FPrimaryAssetType {
    fn from(value: String) -> Self {
        Self::new(value)
    }
}

impl From<FName> for FPrimaryAssetType {
    fn from(value: FName) -> Self {
        Self::from_name(value)
    }
}

impl core::fmt::Display for FPrimaryAssetType {
    fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        formatter.write_str(self.name.as_str())
    }
}

impl AsRef<str> for FPrimaryAssetType {
    fn as_ref(&self) -> &str {
        self.name.as_str()
    }
}

impl core::ops::Deref for FPrimaryAssetType {
    type Target = str;

    fn deref(&self) -> &str {
        self.name.as_str()
    }
}

impl core::fmt::Debug for FPrimaryAssetType {
    fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        formatter.debug_tuple("FPrimaryAssetType").field(&self.name).finish()
    }
}

impl StructSync for FPrimaryAssetType {
    fn sync_from_host(&mut self, object_id: u64, property_name: &str) {
        self.name = dynamic::read_field(object_id, property_name, "Name");
    }

    fn try_sync_from_host(&mut self, object_id: u64, property_name: &str) -> bool {
        let Some(name) = dynamic::try_read_field::<FName>(object_id, property_name, "Name") else {
            return false;
        };
        self.name = name;
        true
    }

    fn sync_to_host(&self, object_id: u64, property_name: &str) {
        dynamic::write_field(object_id, property_name, "Name", &self.name);
    }

    fn try_sync_to_host(&self, object_id: u64, property_name: &str) -> bool {
        dynamic::try_write_field_string(
            object_id,
            property_name,
            "Name",
            sys::SCRIPT_TYPE_NAME,
            self.name.as_str(),
        )
    }
}

impl RurealValue for FPrimaryAssetType {
    const KIND: u32 = sys::SCRIPT_TYPE_STRUCT;

    fn read_property(object_id: u64, path: &Path) -> Self {
        Self::from_name(FName::read_property(object_id, &path.with_field("Name")))
    }

    fn try_read_property(object_id: u64, path: &Path) -> Option<Self> {
        FName::try_read_property(object_id, &path.with_field("Name")).map(Self::from_name)
    }

    fn write_property(&self, object_id: u64, path: &Path) {
        self.name.write_property(object_id, &path.with_field("Name"));
    }

    fn encode_property_value(&self, encoder: &mut PropertyValueEncoder) -> bool {
        encoder
            .node(Self::KIND, |encoder| encoder.field("Name", |encoder| encoder.value(&self.name)))
    }
}

/// 反射的 Unreal `FPrimaryAssetId`。
#[derive(Clone, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct FPrimaryAssetId {
    primary_asset_type: FPrimaryAssetType,
    primary_asset_name: FName,
}

impl FPrimaryAssetId {
    /// 由资产类型与资产名称创建标识。
    pub fn new(
        primary_asset_type: impl Into<FPrimaryAssetType>,
        primary_asset_name: impl Into<String>,
    ) -> Self {
        Self {
            primary_asset_type: primary_asset_type.into(),
            primary_asset_name: FName::new(primary_asset_name),
        }
    }

    /// 由已解析的引擎名称创建标识。
    pub fn from_parts(primary_asset_type: FPrimaryAssetType, primary_asset_name: FName) -> Self {
        Self {
            primary_asset_type,
            primary_asset_name,
        }
    }

    /// 资产类型。
    pub fn primary_asset_type(&self) -> &FPrimaryAssetType {
        &self.primary_asset_type
    }

    /// 资产名称。
    pub fn primary_asset_name(&self) -> &FName {
        &self.primary_asset_name
    }

    /// 类型与名称是否均非空。
    pub fn is_valid(&self) -> bool {
        self.primary_asset_type.is_valid() && !self.primary_asset_name.is_none()
    }

    /// 解析 `Type:Name` 文本；任一部分为空时返回 `None`。
    pub fn parse(value: &str) -> Option<Self> {
        let (primary_asset_type, primary_asset_name) = value.split_once(':')?;
        if primary_asset_type.is_empty() || primary_asset_name.is_empty() {
            return None;
        }

        Some(Self::new(primary_asset_type, primary_asset_name))
    }
}

impl core::fmt::Display for FPrimaryAssetId {
    fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(formatter, "{}:{}", self.primary_asset_type, self.primary_asset_name)
    }
}

impl core::fmt::Debug for FPrimaryAssetId {
    fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        formatter
            .debug_tuple("FPrimaryAssetId")
            .field(&self.primary_asset_type)
            .field(&self.primary_asset_name)
            .finish()
    }
}

impl StructSync for FPrimaryAssetId {
    fn sync_from_host(&mut self, object_id: u64, property_name: &str) {
        self.primary_asset_type.name =
            dynamic::read_field(object_id, property_name, "PrimaryAssetType.Name");
        self.primary_asset_name = dynamic::read_field(object_id, property_name, "PrimaryAssetName");
    }

    fn try_sync_from_host(&mut self, object_id: u64, property_name: &str) -> bool {
        let Some(type_name) =
            dynamic::try_read_field::<FName>(object_id, property_name, "PrimaryAssetType.Name")
        else {
            return false;
        };
        let Some(asset_name) =
            dynamic::try_read_field::<FName>(object_id, property_name, "PrimaryAssetName")
        else {
            return false;
        };
        self.primary_asset_type.name = type_name;
        self.primary_asset_name = asset_name;
        true
    }

    fn sync_to_host(&self, object_id: u64, property_name: &str) {
        dynamic::write_field(
            object_id,
            property_name,
            "PrimaryAssetType.Name",
            &self.primary_asset_type.name,
        );
        dynamic::write_field(
            object_id,
            property_name,
            "PrimaryAssetName",
            &self.primary_asset_name,
        );
    }

    fn try_sync_to_host(&self, object_id: u64, property_name: &str) -> bool {
        dynamic::try_write_field_string(
            object_id,
            property_name,
            "PrimaryAssetType.Name",
            sys::SCRIPT_TYPE_NAME,
            self.primary_asset_type.name.as_str(),
        ) && dynamic::try_write_field_string(
            object_id,
            property_name,
            "PrimaryAssetName",
            sys::SCRIPT_TYPE_NAME,
            self.primary_asset_name.as_str(),
        )
    }
}

impl RurealValue for FPrimaryAssetId {
    const KIND: u32 = sys::SCRIPT_TYPE_STRUCT;

    fn read_property(object_id: u64, path: &Path) -> Self {
        Self::from_parts(
            FPrimaryAssetType::from_name(FName::read_property(
                object_id,
                &path.with_field("PrimaryAssetType.Name"),
            )),
            FName::read_property(object_id, &path.with_field("PrimaryAssetName")),
        )
    }

    fn try_read_property(object_id: u64, path: &Path) -> Option<Self> {
        Some(Self::from_parts(
            FPrimaryAssetType::from_name(FName::try_read_property(
                object_id,
                &path.with_field("PrimaryAssetType.Name"),
            )?),
            FName::try_read_property(object_id, &path.with_field("PrimaryAssetName"))?,
        ))
    }

    fn write_property(&self, object_id: u64, path: &Path) {
        self.primary_asset_type
            .name
            .write_property(object_id, &path.with_field("PrimaryAssetType.Name"));
        self.primary_asset_name.write_property(object_id, &path.with_field("PrimaryAssetName"));
    }

    fn encode_property_value(&self, encoder: &mut PropertyValueEncoder) -> bool {
        encoder.node(Self::KIND, |encoder| {
            encoder.field("PrimaryAssetType", |encoder| encoder.value(&self.primary_asset_type))
                && encoder
                    .field("PrimaryAssetName", |encoder| encoder.value(&self.primary_asset_name))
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
                    (1, "Name" | "PrimaryAssetType.Name" | "PrimaryAssetName") => b"",
                    (2, "Name" | "PrimaryAssetType.Name") => b"Character",
                    (2, "PrimaryAssetName") => b"Hero",
                    (3, "PrimaryAssetType.Name") => b"Character",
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
            matches!(field, "Name" | "PrimaryAssetType.Name" | "PrimaryAssetName")
                && !(*payload).text.is_null()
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
            let path = Path::new("Asset");
            assert_eq!(
                FPrimaryAssetType::try_read_property(1, &path),
                Some(FPrimaryAssetType::default())
            );
            assert_eq!(
                FPrimaryAssetType::try_read_property(2, &path),
                Some(FPrimaryAssetType::new("Character"))
            );
            assert_eq!(FPrimaryAssetType::try_read_property(4, &path), None);
            assert_eq!(FPrimaryAssetType::read_property(4, &path), FPrimaryAssetType::default());

            assert_eq!(
                FPrimaryAssetId::try_read_property(1, &path),
                Some(FPrimaryAssetId::default())
            );
            assert_eq!(
                FPrimaryAssetId::try_read_property(2, &path),
                Some(FPrimaryAssetId::new("Character", "Hero"))
            );
            assert_eq!(FPrimaryAssetId::try_read_property(3, &path), None);
            assert_eq!(
                FPrimaryAssetId::read_property(3, &path),
                FPrimaryAssetId::new("Character", "")
            );
        });
    }

    #[test]
    fn checked_sync_accepts_empty_names_and_reports_host_failures() {
        with_reflection(&REFLECTION, || {
            let mut asset_type = FPrimaryAssetType::new("Old");
            assert!(asset_type.try_sync_from_host(1, "Asset"));
            assert_eq!(asset_type, FPrimaryAssetType::default());
            assert!(asset_type.try_sync_from_host(2, "Asset"));
            assert_eq!(asset_type, FPrimaryAssetType::new("Character"));
            assert!(!asset_type.try_sync_from_host(4, "Asset"));
            assert_eq!(asset_type, FPrimaryAssetType::new("Character"));
            assert!(asset_type.try_sync_to_host(2, "Asset"));
            assert!(!asset_type.try_sync_to_host(3, "Asset"));

            let mut id = FPrimaryAssetId::new("Old", "Old");
            assert!(id.try_sync_from_host(1, "Asset"));
            assert_eq!(id, FPrimaryAssetId::default());
            assert!(id.try_sync_from_host(2, "Asset"));
            assert_eq!(id, FPrimaryAssetId::new("Character", "Hero"));
            assert!(!id.try_sync_from_host(3, "Asset"));
            assert_eq!(id, FPrimaryAssetId::new("Character", "Hero"));
            assert!(id.try_sync_to_host(2, "Asset"));
            assert!(!id.try_sync_to_host(3, "Asset"));
        });
    }

    #[test]
    fn type_tracks_its_name() {
        let asset_type = FPrimaryAssetType::new("Character");
        assert_eq!(asset_type.as_str(), "Character");
        assert!(asset_type.is_valid());
        assert!(!FPrimaryAssetType::default().is_valid());
        assert_eq!(asset_type.to_string(), "Character");
    }

    #[test]
    fn id_accessors_and_validity() {
        let id = FPrimaryAssetId::new("Character", "Hero");
        assert_eq!(id.primary_asset_type().as_str(), "Character");
        assert_eq!(id.primary_asset_name().as_str(), "Hero");
        assert!(id.is_valid());

        assert!(!FPrimaryAssetId::default().is_valid());
        assert!(!FPrimaryAssetId::new("", "Hero").is_valid());
        assert!(!FPrimaryAssetId::new("Character", "").is_valid());
    }

    #[test]
    fn display_and_parse_round_trip() {
        let id = FPrimaryAssetId::new("Character", "Hero");
        assert_eq!(id.to_string(), "Character:Hero");
        assert_eq!(FPrimaryAssetId::parse("Character:Hero"), Some(id));

        assert_eq!(FPrimaryAssetId::parse("Character"), None);
        assert_eq!(FPrimaryAssetId::parse(":Hero"), None);
        assert_eq!(FPrimaryAssetId::parse("Character:"), None);
    }

    #[test]
    fn from_name_constructors_preserve_identity() {
        let asset_type = FPrimaryAssetType::from_name(FName::new("Weapon"));
        let id = FPrimaryAssetId::from_parts(asset_type.clone(), FName::new("Sword"));
        assert_eq!(id.primary_asset_type(), &asset_type);
        assert_eq!(id.primary_asset_name().as_str(), "Sword");
    }
}

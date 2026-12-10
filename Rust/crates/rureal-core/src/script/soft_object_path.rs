//! `FSoftObjectPath` 的反射包装。
//!
//! 引擎以顶层资产路径与可选子对象路径表示软引用；本类型按字段名称同步，并
//! 提供文本往返与同步解析。

use core::ffi::c_char;
use core::fmt;
use std::ffi::CString;

use rureal_sys as sys;

use crate::ObjectPtr;
use crate::script::asset_path::FTopLevelAssetPath;
use crate::script::class::StructSync;
use crate::script::structure::ScriptStructInfo;
use crate::script::value::{OwnedScriptValue, Path, PropertyValueEncoder, RurealValue};

/// 反射的 Unreal `FSoftObjectPath`。
#[derive(Clone, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct FSoftObjectPath {
    asset_path: FTopLevelAssetPath,
    sub_path: String,
}

impl FSoftObjectPath {
    /// 空软引用路径。
    pub fn new() -> Self {
        Self {
            asset_path: FTopLevelAssetPath::default(),
            sub_path: String::new(),
        }
    }

    /// 由顶层资产路径与子对象路径构造。
    pub fn from_asset_path(asset_path: FTopLevelAssetPath, sub_path: impl Into<String>) -> Self {
        Self {
            asset_path,
            sub_path: sub_path.into(),
        }
    }

    /// 解析 `/Package/Path.Asset[:SubPath]` 文本。
    pub fn parse(value: &str) -> Option<Self> {
        if value.is_empty() {
            return Some(Self::new());
        }

        let (asset_text, sub_path) = match value.split_once(':') {
            Some((asset, sub)) => (asset, sub.to_string()),
            None => (value, String::new()),
        };
        Some(Self::from_asset_path(FTopLevelAssetPath::parse(asset_text)?, sub_path))
    }

    /// 顶层资产路径。
    pub fn asset_path(&self) -> &FTopLevelAssetPath {
        &self.asset_path
    }

    /// 子对象路径。
    pub fn sub_path(&self) -> &str {
        &self.sub_path
    }

    /// 是否为空路径。
    pub fn is_null(&self) -> bool {
        self.asset_path.is_empty()
    }

    /// 是否指向顶层资产（无子对象）。
    pub fn is_asset(&self) -> bool {
        !self.asset_path.is_valid() || self.sub_path.is_empty()
    }

    /// 是否指向子对象。
    pub fn is_subobject(&self) -> bool {
        self.asset_path.is_valid() && !self.sub_path.is_empty()
    }

    /// 是否非空。
    pub fn is_valid(&self) -> bool {
        !self.is_null()
    }

    /// 同步加载路径指向的对象。
    pub fn resolve_object(&self) -> Option<ObjectPtr> {
        (!self.is_null()).then(|| ObjectPtr::load(&self.to_string())).flatten()
    }

    /// 同步加载路径指向的类。
    pub fn resolve_class(&self) -> Option<ObjectPtr> {
        (!self.is_null()).then(|| ObjectPtr::load_class(&self.to_string())).flatten()
    }
}

impl fmt::Display for FSoftObjectPath {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.asset_path.is_empty() {
            return Ok(());
        }

        write!(formatter, "{}", self.asset_path)?;
        if !self.sub_path.is_empty() {
            write!(formatter, ":{}", self.sub_path)?;
        }
        Ok(())
    }
}

impl fmt::Debug for FSoftObjectPath {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_tuple("FSoftObjectPath").field(&self.to_string()).finish()
    }
}

impl From<&str> for FSoftObjectPath {
    fn from(value: &str) -> Self {
        Self::parse(value).unwrap_or_default()
    }
}

impl StructSync for FSoftObjectPath {
    fn sync_from_host(&mut self, object_id: u64, property_name: &str) {
        let path = Path::new(property_name);
        self.asset_path =
            FTopLevelAssetPath::read_property(object_id, &path.with_field("AssetPath"));
        self.sub_path = String::read_property(object_id, &path.with_field("SubPathString"));
    }

    fn sync_to_host(&self, object_id: u64, property_name: &str) {
        let path = Path::new(property_name);
        self.asset_path.write_property(object_id, &path.with_field("AssetPath"));
        self.sub_path.write_property(object_id, &path.with_field("SubPathString"));
    }
}

impl RurealValue for FSoftObjectPath {
    const KIND: u32 = sys::SCRIPT_TYPE_STRUCT;

    fn read_property(object_id: u64, path: &Path) -> Self {
        Self {
            asset_path: FTopLevelAssetPath::read_property(object_id, &path.with_field("AssetPath")),
            sub_path: String::read_property(object_id, &path.with_field("SubPathString")),
        }
    }

    fn write_property(&self, object_id: u64, path: &Path) {
        self.asset_path.write_property(object_id, &path.with_field("AssetPath"));
        self.sub_path.write_property(object_id, &path.with_field("SubPathString"));
    }

    fn encode_property_value(&self, encoder: &mut PropertyValueEncoder) -> bool {
        encoder.node(Self::KIND, |encoder| {
            encoder.field("AssetPath", |encoder| encoder.value(&self.asset_path))
                && encoder.field("SubPathString", |encoder| {
                    // The reflected member is FUtf8String even though the Rust mirror uses String.
                    encoder.leaf(OwnedScriptValue::text(
                        sys::SCRIPT_TYPE_UTF8_STRING,
                        CString::new(self.sub_path.as_str()).ok(),
                    ))
                })
        })
    }
}

impl ScriptStructInfo for FSoftObjectPath {
    const ENGINE_NAME: &'static str = "SoftObjectPath";
    const ENGINE_PATH: &'static str = "/Script/CoreUObject.SoftObjectPath";
    const ENGINE_PATH_PTR: *const c_char = c"/Script/CoreUObject.SoftObjectPath".as_ptr();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_round_trip() {
        let path = FSoftObjectPath::parse("/Game/Hero.Hero:Mesh").unwrap();
        assert_eq!(path.to_string(), "/Game/Hero.Hero:Mesh");
        assert!(path.is_subobject());
        assert!(!path.is_asset());
        assert!(path.is_valid());

        let asset = FSoftObjectPath::parse("/Game/Hero.Hero").unwrap();
        assert!(asset.is_asset());
        assert!(!asset.is_subobject());
        assert_eq!(asset.sub_path(), "");
    }

    #[test]
    fn empty_path_behavior() {
        assert!(FSoftObjectPath::new().is_null());
        assert!(!FSoftObjectPath::new().is_valid());
        assert_eq!(FSoftObjectPath::new().to_string(), "");
        assert_eq!(FSoftObjectPath::parse("").unwrap(), FSoftObjectPath::new());
        assert!(FSoftObjectPath::parse("NoSeparator").is_none());
    }

    #[test]
    fn asset_path_accessors() {
        let path = FSoftObjectPath::parse("/Game/Hero.Hero:Sub").unwrap();
        assert_eq!(path.asset_path().package_name().as_str(), "/Game/Hero");
        assert_eq!(path.asset_path().asset_name().as_str(), "Hero");
        assert_eq!(path.sub_path(), "Sub");
    }
}
